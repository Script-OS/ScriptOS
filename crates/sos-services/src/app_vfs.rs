//! 双轨应用的 VFS 客户端，每个运行实例持有一个 SEND 句柄和按需分配的工作块。

use crate::{mm_protocol::CMD_ALLOC, pm_protocol::MM_PID, syscall, vfs_protocol::*};
use shared::{app_fs, Error, Message, HANDLE_RIGHT_SEND};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    pub kind: u64,
    pub size: u64,
    pub mtime: u64,
}

pub struct Client {
    slot: Option<usize>,
}

impl Client {
    pub const fn new() -> Self {
        Self { slot: None }
    }

    fn bind(&mut self) -> Result<usize, u32> {
        if let Some(slot) = self.slot {
            return Ok(slot);
        }
        let (err, slot) = syscall::handle_mint(VFS_PID, HANDLE_RIGHT_SEND);
        check(err)?;
        let mut alloc = Message::new();
        alloc.payload[0] = CMD_ALLOC;
        alloc.payload[8..16].copy_from_slice(&(app_fs::WORK_VA as u64).to_le_bytes());
        // MINT 可能复用本进程已有的同代槽。分配失败后下次仍复用该槽，退出时由内核释放。
        check(syscall::ipc_send(MM_PID, &alloc))?;
        let reply = receive(MM_PID, CMD_ALLOC)?;
        check(syscall::err_of(status(&reply) as usize))?;
        self.slot = Some(slot);
        Ok(slot)
    }

    pub fn read(&mut self, path: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        self.fetch(CMD_READ, path, 0, 0, out)
    }

    /// 从文件偏移处读取，遇到 EOF 返回实际长度。
    pub fn read_at(&mut self, path: &[u8], offset: u32, out: &mut [u8]) -> Result<usize, u32> {
        if out.is_empty() {
            return Ok(0);
        }
        let len = out.len().min(app_fs::CAPACITY) as u32;
        self.fetch(CMD_READ, path, offset, len, out)
    }

    pub fn stat(&mut self, path: &[u8]) -> Result<Stat, u32> {
        let reply = self.request(CMD_STAT, path, &[], 0, 0)?;
        Ok(Stat {
            kind: u64::from_le_bytes(reply.payload[8..16].try_into().unwrap()),
            size: u64::from_le_bytes(reply.payload[16..24].try_into().unwrap()),
            mtime: stat_mtime(&reply.payload),
        })
    }

    pub fn file_size(&mut self, path: &[u8]) -> Result<u64, u32> {
        self.stat(path).map(|st| st.size)
    }

    pub fn list_entries(&mut self, path: &[u8], out: &mut [u8]) -> Result<(usize, usize), u32> {
        let reply = self.request(CMD_LS, path, &[], 0, 0)?;
        let len = copy_work_data(&reply, out)?;
        let count = u64::from_le_bytes(reply.payload[16..24].try_into().unwrap()) as usize;
        Ok((len, count))
    }

    pub fn list(&mut self, path: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        self.list_entries(path, out).map(|(len, _)| len)
    }

    pub fn write(&mut self, path: &[u8], data: &[u8]) -> Result<usize, u32> {
        let reply = self.request(CMD_WRITE, path, data, 0, data.len() as u32)?;
        Ok(value(&reply))
    }

    pub fn mkdir(&mut self, path: &[u8]) -> Result<(), u32> {
        self.request(CMD_MKDIR, path, &[], 0, 0)?;
        Ok(())
    }

    pub fn remove(&mut self, path: &[u8]) -> Result<(), u32> {
        self.request(CMD_RM, path, &[], 0, 0)?;
        Ok(())
    }

    pub fn snapshot(&mut self, name: &[u8]) -> Result<u64, u32> {
        check_branch(name)?;
        let reply = self.send_request(CMD_SNAPSHOT, name, &[], 0, 0)?;
        Ok(value64(&reply, 8))
    }

    pub fn rollback(&mut self, name: &[u8]) -> Result<(), u32> {
        check_branch(name)?;
        self.send_request(CMD_ROLLBACK, name, &[], 0, 0)?;
        Ok(())
    }

    pub fn commit_overlay(&mut self) -> Result<(u64, u64), u32> {
        let reply = self.request(CMD_COMMIT_OVERLAY, b"/", &[], 0, 0)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn discard_overlay(&mut self) -> Result<u64, u32> {
        let reply = self.request(CMD_DISCARD_OVERLAY, b"/", &[], 0, 0)?;
        Ok(value64(&reply, 8))
    }

    pub fn merge_branch(&mut self, name: &[u8]) -> Result<(u64, u64), u32> {
        check_import_branch(name)?;
        let reply = self.send_request(CMD_MERGE_BRANCH, name, &[], 0, 0)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn overlay_status(&mut self, branch_out: &mut [u8]) -> Result<(usize, u64, u64), u32> {
        let reply = self.request(CMD_OVERLAY_STATUS, b"/", &[], 0, 0)?;
        let cap = branch_out.len().min(32);
        let mut n = 0usize;
        while n < cap {
            // VFS 已经回包，本次实例独占工作块，从 DATA_OFF 读取 NUL 终止的分支名。
            let b = unsafe { core::ptr::read_volatile((app_fs::WORK_VA + DATA_OFF + n) as *const u8) };
            if b == 0 {
                break;
            }
            branch_out[n] = b;
            n += 1;
        }
        Ok((n, value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn list_branches(&mut self, trashed: bool, out: &mut [u8]) -> Result<(usize, usize), u32> {
        let reply = self.request(CMD_LIST_BRANCHES, b"/", &[], u32::from(trashed), 0)?;
        let len = copy_work_data(&reply, out)?;
        let count = value64(&reply, 16) as usize;
        Ok((len, count))
    }

    pub fn list_shadows(&mut self, out: &mut [u8]) -> Result<(usize, usize), u32> {
        let reply = self.request(CMD_LIST_BRANCHES, b"/", &[], 2, 0)?;
        let len = copy_work_data(&reply, out)?;
        let count = value64(&reply, 16) as usize;
        Ok((len, count))
    }

    pub fn init_template(
        &mut self,
        mode: u32,
        template: &[u8],
        target: &[u8],
        seed_prefix: &[u8],
    ) -> Result<(u64, u64), u32> {
        check_branch(template)?;
        check_branch(target)?;
        if !seed_prefix.is_empty() {
            app_fs::check_path(seed_prefix)?;
        }
        let mut buf = [0u8; 256];
        let total = template
            .len()
            .checked_add(1)
            .and_then(|v| v.checked_add(target.len()))
            .and_then(|v| v.checked_add(1))
            .and_then(|v| v.checked_add(seed_prefix.len()))
            .ok_or(ERR_INVALID_ARG)?;
        if total > buf.len() {
            return Err(ERR_NAMETOOLONG);
        }
        let mut pos = 0usize;
        buf[pos..pos + template.len()].copy_from_slice(template);
        pos += template.len();
        buf[pos] = 0;
        pos += 1;
        buf[pos..pos + target.len()].copy_from_slice(target);
        pos += target.len();
        buf[pos] = 0;
        pos += 1;
        buf[pos..pos + seed_prefix.len()].copy_from_slice(seed_prefix);
        let reply = self.send_request(CMD_INIT_TEMPLATE, b"/", &buf[..total], mode, total as u32)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn fork_child(&mut self, child: &[u8]) -> Result<(u64, u64), u32> {
        check_branch(child)?;
        let reply = self.send_request(CMD_FORK_CHILD, child, &[], 0, 0)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn handoff_file(
        &mut self,
        src_branch: &[u8],
        src_path: &[u8],
        dst_path: &[u8],
    ) -> Result<(u64, u64), u32> {
        if let Some(rest) = src_branch
            .strip_prefix(b"trash/")
            .or_else(|| src_branch.strip_prefix(b"shadow/"))
        {
            check_branch(rest)?;
        } else {
            check_branch(src_branch)?;
        }
        app_fs::check_path(src_path)?;
        app_fs::check_path(dst_path)?;
        let mut buf = [0u8; 384];
        let total = src_branch
            .len()
            .checked_add(1)
            .and_then(|v| v.checked_add(src_path.len()))
            .and_then(|v| v.checked_add(1))
            .and_then(|v| v.checked_add(dst_path.len()))
            .ok_or(ERR_INVALID_ARG)?;
        if total > buf.len() {
            return Err(ERR_NAMETOOLONG);
        }
        let mut pos = 0usize;
        buf[pos..pos + src_branch.len()].copy_from_slice(src_branch);
        pos += src_branch.len();
        buf[pos] = 0;
        pos += 1;
        buf[pos..pos + src_path.len()].copy_from_slice(src_path);
        pos += src_path.len();
        buf[pos] = 0;
        pos += 1;
        buf[pos..pos + dst_path.len()].copy_from_slice(dst_path);
        let reply = self.send_request(CMD_HANDOFF_FILE, b"/", &buf[..total], 0, total as u32)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn trash_branch(&mut self, name: &[u8]) -> Result<(), u32> {
        check_branch(name)?;
        self.send_request(CMD_TRASH_BRANCH, name, &[], 0, 0)?;
        Ok(())
    }

    pub fn restore_trash(&mut self, name: &[u8], dst: &[u8]) -> Result<(), u32> {
        check_branch(name)?;
        check_branch(dst)?;
        let mut buf = [0u8; 128];
        let total = name
            .len()
            .checked_add(1)
            .and_then(|v| v.checked_add(dst.len()))
            .ok_or(ERR_INVALID_ARG)?;
        if total > buf.len() {
            return Err(ERR_NAMETOOLONG);
        }
        buf[..name.len()].copy_from_slice(name);
        buf[name.len()] = 0;
        buf[name.len() + 1..total].copy_from_slice(dst);
        self.send_request(CMD_RESTORE_TRASH, b"/", &buf[..total], 0, total as u32)?;
        Ok(())
    }

    pub fn purge_trash(&mut self, name: &[u8]) -> Result<(), u32> {
        check_branch(name)?;
        self.send_request(CMD_PURGE_TRASH, name, &[], 0, 0)?;
        Ok(())
    }

    pub fn set_sync_class(&mut self, path: &[u8], local_only: bool) -> Result<(), u32> {
        let class = if local_only {
            app_fs::SYNC_CLASS_LOCAL_ONLY
        } else {
            app_fs::SYNC_CLASS_SYNC
        };
        self.request(CMD_SET_SYNC_CLASS, path, &[], class, 0)?;
        Ok(())
    }

    pub fn get_sync_class(&mut self, path: &[u8]) -> Result<bool, u32> {
        let reply = self.request(CMD_GET_SYNC_CLASS, path, &[], 0, 0)?;
        Ok(value64(&reply, 8) != 0)
    }

    pub fn list_sync_markers(&mut self, out: &mut [u8]) -> Result<(usize, usize), u32> {
        let reply = self.request(CMD_LIST_SYNC_MARKERS, b"/", &[], 0, 0)?;
        let len = copy_work_data(&reply, out)?;
        let count = value64(&reply, 16) as usize;
        Ok((len, count))
    }

    pub fn archive_export(&mut self, branch: &[u8], dst_path: &[u8]) -> Result<(u64, u64), u32> {
        if !branch.is_empty() {
            check_import_branch(branch)?;
        }
        app_fs::check_path(dst_path)?;
        let mut buf = [0u8; 256];
        let total = pack_pair(branch, dst_path, &mut buf)?;
        let reply = self.send_request(CMD_ARCHIVE_EXPORT, b"/", &buf[..total], 0, total as u32)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn archive_import(
        &mut self,
        src_path: &[u8],
        target_branch: &[u8],
    ) -> Result<(u64, u64), u32> {
        app_fs::check_path(src_path)?;
        check_import_branch(target_branch)?;
        let mut buf = [0u8; 256];
        let total = pack_pair(src_path, target_branch, &mut buf)?;
        let reply = self.send_request(CMD_ARCHIVE_IMPORT, b"/", &buf[..total], 0, total as u32)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn sync_export_delta(
        &mut self,
        src_branch: &[u8],
        base_branch: &[u8],
        dst_path: &[u8],
    ) -> Result<(u64, u64), u32> {
        check_import_branch(src_branch)?;
        if !base_branch.is_empty() {
            check_import_branch(base_branch)?;
        }
        app_fs::check_path(dst_path)?;
        let mut buf = [0u8; 256];
        let total = src_branch
            .len()
            .checked_add(1)
            .and_then(|v| v.checked_add(base_branch.len()))
            .and_then(|v| v.checked_add(1))
            .and_then(|v| v.checked_add(dst_path.len()))
            .ok_or(ERR_INVALID_ARG)?;
        if total > buf.len() {
            return Err(ERR_NAMETOOLONG);
        }
        let mut pos = 0usize;
        buf[pos..pos + src_branch.len()].copy_from_slice(src_branch);
        pos += src_branch.len();
        buf[pos] = 0;
        pos += 1;
        buf[pos..pos + base_branch.len()].copy_from_slice(base_branch);
        pos += base_branch.len();
        buf[pos] = 0;
        pos += 1;
        buf[pos..pos + dst_path.len()].copy_from_slice(dst_path);
        let reply = self.send_request(CMD_SYNC_EXPORT_DELTA, b"/", &buf[..total], 0, total as u32)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn sync_import_delta(
        &mut self,
        src_path: &[u8],
        target_branch: &[u8],
    ) -> Result<(u64, u64), u32> {
        app_fs::check_path(src_path)?;
        check_import_branch(target_branch)?;
        let mut buf = [0u8; 256];
        let total = pack_pair(src_path, target_branch, &mut buf)?;
        let reply = self.send_request(CMD_SYNC_IMPORT_DELTA, b"/", &buf[..total], 0, total as u32)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn drop_shadow(&mut self, name: &[u8]) -> Result<(), u32> {
        check_branch(name)?;
        self.send_request(CMD_DROP_SHADOW, name, &[], 0, 0)?;
        Ok(())
    }

    pub fn sync_build_adv(&mut self, branch: &[u8], out: &mut [u8]) -> Result<(usize, u64), u32> {
        if !branch.is_empty() {
            check_import_branch(branch)?;
        }
        let reply = self.send_request(CMD_SYNC_ADV_BUILD, branch, &[], 0, 0)?;
        let len = copy_work_data(&reply, out)?;
        Ok((len, value64(&reply, 16)))
    }

    pub fn sync_build_want(&mut self, adv: &[u8], out: &mut [u8]) -> Result<(usize, u64), u32> {
        if adv.is_empty() {
            return Err(ERR_INVALID_ARG);
        }
        let reply = self.send_request(CMD_SYNC_WANT_BUILD, b"/", adv, 0, adv.len() as u32)?;
        let len = copy_work_data(&reply, out)?;
        Ok((len, value64(&reply, 16)))
    }

    pub fn sync_build_delta(
        &mut self,
        branch: &[u8],
        want: &[u8],
        out: &mut [u8],
    ) -> Result<(usize, u64), u32> {
        if !branch.is_empty() {
            check_import_branch(branch)?;
        }
        if want.is_empty() {
            return Err(ERR_INVALID_ARG);
        }
        let reply = self.send_request(
            CMD_SYNC_DELTA_FROM_WANT,
            branch,
            want,
            0,
            want.len() as u32,
        )?;
        let len = copy_work_data(&reply, out)?;
        Ok((len, value64(&reply, 16)))
    }

    pub fn sync_apply_raw_delta(
        &mut self,
        target_branch: &[u8],
        delta: &[u8],
    ) -> Result<(u64, u64), u32> {
        check_import_branch(target_branch)?;
        if delta.is_empty() {
            return Err(ERR_INVALID_ARG);
        }
        let reply = self.send_request(
            CMD_SYNC_APPLY_RAW_DELTA,
            target_branch,
            delta,
            0,
            delta.len() as u32,
        )?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn gc_compact(&mut self) -> Result<GcCompactInfo, u32> {
        let reply = self.request(CMD_GC_COMPACT, b"/", &[], 0, 0)?;
        decode_gc_compact_reply(&reply.payload, CMD_GC_COMPACT).map_err(|_| ERR_STORE)
    }

    pub fn volume_usage(&mut self) -> Result<VolumeUsageInfo, u32> {
        let reply = self.request(CMD_VOLUME_USAGE, b"/", &[], 0, 0)?;
        decode_volume_usage_reply(&reply.payload, CMD_VOLUME_USAGE).map_err(|_| ERR_STORE)
    }

    /// ADR-T1：读取当前分支已提交的 Workspace Base 环境（规范 `count: u32 LE | K=V\0...`），返回 `(bytes_len, revision)`。
    pub fn ws_env_load(&mut self, out: &mut [u8]) -> Result<(usize, u32), u32> {
        let reply = self.request(CMD_WS_ENV_LOAD, b"/", &[], 0, 0)?;
        let len = copy_work_data(&reply, out)?;
        let rev = value64(&reply, 16) as u32;
        Ok((len, rev))
    }

    /// ADR-T1：按 `expected_rev` CAS 提交新的规范 Workspace Base 环境至 `/pkg/@env`；
    /// 成功返回 `Ok((new_rev, var_count))`，版本冲突返回 `Err((ERR_ENV_CONFLICT, actual_rev))`。
    pub fn ws_env_commit(
        &mut self,
        expected_rev: u32,
        packed: &[u8],
    ) -> Result<(u32, u32), (u32, u32)> {
        app_fs::check_path(b"/").map_err(|e| (e, 0))?;
        if packed.len() < 4 || packed.len() > shared::startup::ENV_SIZE {
            return Err((ERR_INVALID_ARG, 0));
        }
        let slot = self.bind().map_err(|e| (e, 0))?;
        unsafe {
            core::ptr::copy_nonoverlapping(b"/".as_ptr(), (app_fs::WORK_VA + PATH_OFF) as *mut u8, 1);
            core::ptr::copy_nonoverlapping(
                packed.as_ptr(),
                (app_fs::WORK_VA + DATA_OFF) as *mut u8,
                packed.len(),
            );
        }
        let mut msg = Message::new();
        msg.payload[0] = CMD_WS_ENV_COMMIT;
        msg.payload[16..20].copy_from_slice(&1u32.to_le_bytes());
        msg.payload[24..28].copy_from_slice(&(packed.len() as u32).to_le_bytes());
        msg.payload[28..32].copy_from_slice(&expected_rev.to_le_bytes());
        let mut send_err = syscall::handle_send(slot, &msg);
        if send_err == Error::InvalidPid {
            let _ = syscall::handle_drop(slot);
            self.slot = None;
            let (merr, fresh) = syscall::handle_mint(VFS_PID, HANDLE_RIGHT_SEND);
            check(merr).map_err(|e| (e, 0))?;
            self.slot = Some(fresh);
            send_err = syscall::handle_send(fresh, &msg);
        }
        check(send_err).map_err(|e| (e, 0))?;
        let reply = receive(VFS_PID, CMD_WS_ENV_COMMIT).map_err(|e| (e, 0))?;
        match status(&reply) {
            0 => Ok((value64(&reply, 8) as u32, value64(&reply, 16) as u32)),
            err => Err((err, value64(&reply, 16) as u32)),
        }
    }

    fn fetch(
        &mut self,
        op: u8,
        path: &[u8],
        offset: u32,
        len: u32,
        out: &mut [u8],
    ) -> Result<usize, u32> {
        let reply = self.request(op, path, &[], offset, len)?;
        copy_work_data(&reply, out)
    }

    fn request(
        &mut self,
        op: u8,
        path: &[u8],
        data: &[u8],
        offset: u32,
        len: u32,
    ) -> Result<Message, u32> {
        app_fs::check_path(path)?;
        self.send_request(op, path, data, offset, len)
    }

    fn send_request(
        &mut self,
        op: u8,
        path: &[u8],
        data: &[u8],
        offset: u32,
        len: u32,
    ) -> Result<Message, u32> {
        if path.len() > app_fs::PATH_MAX {
            return Err(ERR_NAMETOOLONG);
        }
        if data.len() > app_fs::CAPACITY {
            return Err(ERR_NOSPC);
        }
        let slot = self.bind()?;
        // 路径按显式长度传递，VFS 根据真实发送者定位同一个工作块。
        unsafe {
            core::ptr::copy_nonoverlapping(
                path.as_ptr(),
                (app_fs::WORK_VA + PATH_OFF) as *mut u8,
                path.len(),
            );
            core::ptr::copy_nonoverlapping(
                data.as_ptr(),
                (app_fs::WORK_VA + DATA_OFF) as *mut u8,
                data.len(),
            );
        }
        let mut msg = Message::new();
        msg.payload[0] = op;
        msg.payload[16..20].copy_from_slice(&(path.len() as u32).to_le_bytes());
        msg.payload[24..28].copy_from_slice(&len.to_le_bytes());
        msg.payload[28..32].copy_from_slice(&offset.to_le_bytes());
        let mut send_err = syscall::handle_send(slot, &msg);
        if send_err == Error::InvalidPid {
            let _ = syscall::handle_drop(slot);
            self.slot = None;
            let (merr, fresh) = syscall::handle_mint(VFS_PID, HANDLE_RIGHT_SEND);
            check(merr)?;
            self.slot = Some(fresh);
            send_err = syscall::handle_send(fresh, &msg);
        }
        check(send_err)?;
        let reply = receive(VFS_PID, op)?;
        match status(&reply) {
            0 => Ok(reply),
            err => Err(err),
        }
    }
}

fn check_branch(name: &[u8]) -> Result<(), u32> {
    if name.len() > app_fs::PATH_MAX {
        return Err(ERR_NAMETOOLONG);
    }
    if name.is_empty()
        || name.contains(&0)
        || name.contains(&b'/')
        || core::str::from_utf8(name).is_err()
    {
        return Err(ERR_BADPATH);
    }
    Ok(())
}

fn check_import_branch(name: &[u8]) -> Result<(), u32> {
    if let Some(rest) = name.strip_prefix(b"shadow/") {
        check_branch(rest)
    } else {
        check_branch(name)
    }
}

fn pack_pair(a: &[u8], b: &[u8], out: &mut [u8]) -> Result<usize, u32> {
    let total = a
        .len()
        .checked_add(1)
        .and_then(|v| v.checked_add(b.len()))
        .ok_or(ERR_INVALID_ARG)?;
    if total > out.len() {
        return Err(ERR_NAMETOOLONG);
    }
    out[..a.len()].copy_from_slice(a);
    out[a.len()] = 0;
    out[a.len() + 1..total].copy_from_slice(b);
    Ok(total)
}

fn copy_work_data(reply: &Message, out: &mut [u8]) -> Result<usize, u32> {
    let n = value(reply);
    let dest = out.get_mut(..n).ok_or(ERR_NOSPC)?;
    if n > app_fs::CAPACITY {
        return Err(ERR_NOSPC);
    }
    // VFS 已经回包，本次实例独占工作块，可读取其返回的有效前缀。
    unsafe {
        core::ptr::copy_nonoverlapping(
            (app_fs::WORK_VA + DATA_OFF) as *const u8,
            dest.as_mut_ptr(),
            n,
        )
    };
    Ok(n)
}

fn value64(msg: &Message, off: usize) -> u64 {
    u64::from_le_bytes(msg.payload[off..off + 8].try_into().unwrap())
}

fn value(msg: &Message) -> usize {
    value64(msg, 8) as usize
}

fn status(msg: &Message) -> u32 {
    u32::from_le_bytes(msg.payload[4..8].try_into().unwrap())
}

fn receive(pid: usize, op: u8) -> Result<Message, u32> {
    loop {
        let mut msg = Message::new();
        check(syscall::ipc_recv(&mut msg))?;
        if msg.sender as usize == pid && msg.payload[0] == op {
            return Ok(msg);
        }
    }
}

fn check(err: Error) -> Result<(), u32> {
    match err {
        Error::Success => Ok(()),
        Error::NoFreeSlot | Error::QueueFull | Error::NoSpace => Err(ERR_NOSPC),
        Error::CapDenied | Error::CapExpired => Err(ERR_CAP_DENIED),
        Error::InvalidArg => Err(ERR_INVALID_ARG),
        _ => Err(ERR_STORE),
    }
}
