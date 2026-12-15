//! 双轨应用的 VFS 客户端，每个运行实例持有经 `service-ipc-reg` 委托的代际 `EndpointHandle` 和按需分配的工作块（ADR-T4）。
//!
//! ADR-T10 多线程安全：同进程多个 1:1 内核线程共享单一 `app_fs::WORK_VA` 数据面与单进程 IPC `MessageQueue`；
//! 所有公开方法入口统一获取 4 字节零系统调用快路径用户态 [`crate::sync::rpc_lock`]，保证并发 VFS RPC 严格原子串行且不嵌套死锁。

use core::sync::atomic::{AtomicBool, Ordering};

use crate::{
    endpoint::EndpointHandle, mm_protocol::CMD_ALLOC, pm_protocol::MM_PID, sync::rpc_lock, syscall,
    vfs_protocol::*,
};
use shared::{app_fs, Error, Message};

/// 进程级 `app_fs::WORK_VA` 2 MiB 数据面块就绪标志（在 `rpc_lock()` 保护下全进程仅向 `service-mm` 申请一次，防止多线程多 `Client` 重复分配覆盖）。
static WORK_BLOCK_READY: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    pub kind: u64,
    pub size: u64,
    pub mtime: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OciIngestInfo {
    pub inode_count: u32,
    pub unique_clusters: u32,
    pub dedup_clusters: u32,
    pub manifest_bytes: u32,
    pub raw_data_bytes: u64,
}

pub struct Client {
    ep: EndpointHandle,
    reg_slot: Option<usize>,
    work_ready: bool,
}

impl Client {
    pub const fn new() -> Self {
        Self {
            ep: EndpointHandle::unbound(NAME_VFS),
            reg_slot: None,
            work_ready: false,
        }
    }

    fn ensure_ep(&mut self) -> Result<(), u32> {
        if !self.ep.is_bound() {
            self.ep
                .resolve_via_reg(&mut self.reg_slot)
                .map_err(err_code)?;
        }
        Ok(())
    }

    fn ensure_work_block(&mut self) -> Result<(), u32> {
        self.ensure_ep()?;
        if !self.work_ready {
            if !WORK_BLOCK_READY.load(Ordering::Acquire) {
                let mut alloc = Message::new();
                alloc.payload[0] = CMD_ALLOC;
                alloc.payload[8..16].copy_from_slice(&(app_fs::WORK_VA as u64).to_le_bytes());
                check(syscall::ipc_send(MM_PID, &alloc))?;
                let reply = receive(MM_PID, CMD_ALLOC)?;
                check(syscall::err_of(status(&reply) as usize))?;
                WORK_BLOCK_READY.store(true, Ordering::Release);
            }
            self.work_ready = true;
        }
        Ok(())
    }

    pub fn read(&mut self, path: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        let _g = rpc_lock();
        self.fetch(CMD_READ, path, 0, 0, out)
    }

    /// 从文件偏移处读取，遇到 EOF 返回实际长度。
    pub fn read_at(&mut self, path: &[u8], offset: u32, out: &mut [u8]) -> Result<usize, u32> {
        if out.is_empty() {
            return Ok(0);
        }
        let _g = rpc_lock();
        let len = out.len().min(app_fs::CAPACITY) as u32;
        self.fetch(CMD_READ, path, offset, len, out)
    }

    pub fn stat(&mut self, path: &[u8]) -> Result<Stat, u32> {
        let _g = rpc_lock();
        self.stat_unlocked(path)
    }

    fn stat_unlocked(&mut self, path: &[u8]) -> Result<Stat, u32> {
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
        let _g = rpc_lock();
        self.list_entries_unlocked(path, out)
    }

    fn list_entries_unlocked(&mut self, path: &[u8], out: &mut [u8]) -> Result<(usize, usize), u32> {
        let reply = self.request(CMD_LS, path, &[], 0, 0)?;
        let len = copy_work_data(&reply, out)?;
        let count = u64::from_le_bytes(reply.payload[16..24].try_into().unwrap()) as usize;
        Ok((len, count))
    }

    pub fn list(&mut self, path: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        self.list_entries(path, out).map(|(len, _)| len)
    }

    pub fn write(&mut self, path: &[u8], data: &[u8]) -> Result<usize, u32> {
        let _g = rpc_lock();
        let reply = self.request(CMD_WRITE, path, data, 0, data.len() as u32)?;
        Ok(value(&reply))
    }

    /// 按偏移原位写入（`offset == 0` 时不截断尾部既有内容）。
    pub fn write_at(&mut self, path: &[u8], offset: u32, data: &[u8]) -> Result<usize, u32> {
        if offset == WRITE_APPEND {
            return Err(ERR_INVALID_ARG);
        }
        let _g = rpc_lock();
        if offset == 0 {
            let (fd, _) = self.open_unlocked(path, VFS_OPEN_WRONLY | VFS_OPEN_CREAT)?;
            let res = self.write_fd_unlocked(fd, data).map(|(n, _)| n);
            let _ = self.close_unlocked(fd);
            return res;
        }
        let reply = self.request(CMD_WRITE, path, data, offset, data.len() as u32)?;
        Ok(value(&reply))
    }

    pub fn append(&mut self, path: &[u8], data: &[u8]) -> Result<usize, u32> {
        let _g = rpc_lock();
        let reply = self.request(CMD_WRITE, path, data, WRITE_APPEND, data.len() as u32)?;
        Ok(value(&reply))
    }

    pub fn mkdir(&mut self, path: &[u8]) -> Result<(), u32> {
        let _g = rpc_lock();
        self.request(CMD_MKDIR, path, &[], 0, 0)?;
        Ok(())
    }

    pub fn remove(&mut self, path: &[u8]) -> Result<(), u32> {
        let _g = rpc_lock();
        self.request(CMD_RM, path, &[], 0, 0)?;
        Ok(())
    }

    pub fn unlink(&mut self, path: &[u8]) -> Result<(), u32> {
        let _g = rpc_lock();
        self.request(CMD_UNLINK, path, &[], 0, 0)?;
        Ok(())
    }

    pub fn rmdir(&mut self, path: &[u8]) -> Result<(), u32> {
        let _g = rpc_lock();
        self.request(CMD_RMDIR, path, &[], 0, 0)?;
        Ok(())
    }

    pub fn truncate(&mut self, path: &[u8], size: u32) -> Result<(), u32> {
        let _g = rpc_lock();
        self.request(CMD_TRUNCATE, path, &[], size, 0)?;
        Ok(())
    }

    pub fn statfs(&mut self, path: &[u8]) -> Result<VfsStatFsWire, u32> {
        let _g = rpc_lock();
        self.request(CMD_STATFS, path, &[], 0, 0)?;
        let mut raw = [0u8; STATFS_WIRE_LEN];
        unsafe {
            core::ptr::copy_nonoverlapping(
                (app_fs::WORK_VA + DATA_OFF) as *const u8,
                raw.as_mut_ptr(),
                STATFS_WIRE_LEN,
            );
        }
        VfsStatFsWire::decode(&raw).ok_or(ERR_STORE)
    }

    pub fn rename(&mut self, src: &[u8], dst: &[u8]) -> Result<(), u32> {
        app_fs::check_path(src)?;
        app_fs::check_path(dst)?;
        if src.len() > app_fs::PATH_MAX || dst.len() > app_fs::PATH_MAX {
            return Err(ERR_NAMETOOLONG);
        }
        let _g = rpc_lock();
        self.ensure_work_block()?;
        unsafe {
            core::ptr::copy_nonoverlapping(
                src.as_ptr(),
                (app_fs::WORK_VA + PATH_OFF) as *mut u8,
                src.len(),
            );
            core::ptr::copy_nonoverlapping(
                dst.as_ptr(),
                (app_fs::WORK_VA + PATH2_OFF) as *mut u8,
                dst.len(),
            );
        }
        let mut msg = Message::new();
        msg.payload[0] = CMD_RENAME;
        msg.payload[16..20].copy_from_slice(&(src.len() as u32).to_le_bytes());
        msg.payload[24..28].copy_from_slice(&(dst.len() as u32).to_le_bytes());
        let reply = self.send_msg(CMD_RENAME, &msg)?;
        let _ = reply;
        Ok(())
    }

    /// 打开有状态文件描述符，返回 `(fd, initial_size)`。
    pub fn open(&mut self, path: &[u8], flags: u32) -> Result<(u32, u64), u32> {
        let _g = rpc_lock();
        self.open_unlocked(path, flags)
    }

    fn open_unlocked(&mut self, path: &[u8], flags: u32) -> Result<(u32, u64), u32> {
        let reply = self.request(CMD_OPEN, path, &[], flags, 0)?;
        Ok((value(&reply) as u32, value64(&reply, 16)))
    }

    pub fn close(&mut self, fd: u32) -> Result<(), u32> {
        let _g = rpc_lock();
        self.close_unlocked(fd)
    }

    fn close_unlocked(&mut self, fd: u32) -> Result<(), u32> {
        self.ensure_ep()?;
        let mut msg = Message::new();
        msg.payload[0] = CMD_CLOSE;
        msg.payload[12..16].copy_from_slice(&fd.to_le_bytes());
        self.send_msg(CMD_CLOSE, &msg)?;
        Ok(())
    }

    /// 从有状态 `fd` 当前游标读取最多 `out.len().min(CAPACITY)` 字节，返回 `(bytes_read, new_offset)`。
    pub fn read_fd(&mut self, fd: u32, out: &mut [u8]) -> Result<(usize, u64), u32> {
        let _g = rpc_lock();
        if out.is_empty() {
            return self.seek_fd_unlocked(fd, 0, VFS_SEEK_CUR).map(|off| (0, off));
        }
        self.ensure_work_block()?;
        let want = out.len().min(app_fs::CAPACITY) as u32;
        let mut msg = Message::new();
        msg.payload[0] = CMD_FD_READ;
        msg.payload[12..16].copy_from_slice(&fd.to_le_bytes());
        msg.payload[24..28].copy_from_slice(&want.to_le_bytes());
        let reply = self.send_msg(CMD_FD_READ, &msg)?;
        let n = copy_work_data(&reply, out)?;
        Ok((n, value64(&reply, 16)))
    }

    /// 向有状态 `fd` 当前游标写入单帧（`<= CAPACITY`），返回 `(bytes_written, new_offset)`。
    pub fn write_fd(&mut self, fd: u32, data: &[u8]) -> Result<(usize, u64), u32> {
        let _g = rpc_lock();
        self.write_fd_unlocked(fd, data)
    }

    fn write_fd_unlocked(&mut self, fd: u32, data: &[u8]) -> Result<(usize, u64), u32> {
        if data.len() > app_fs::CAPACITY {
            return Err(ERR_NOSPC);
        }
        self.ensure_work_block()?;
        if !data.is_empty() {
            unsafe {
                core::ptr::copy_nonoverlapping(
                    data.as_ptr(),
                    (app_fs::WORK_VA + DATA_OFF) as *mut u8,
                    data.len(),
                );
            }
        }
        let mut msg = Message::new();
        msg.payload[0] = CMD_FD_WRITE;
        msg.payload[12..16].copy_from_slice(&fd.to_le_bytes());
        msg.payload[24..28].copy_from_slice(&(data.len() as u32).to_le_bytes());
        let reply = self.send_msg(CMD_FD_WRITE, &msg)?;
        Ok((value(&reply), value64(&reply, 16)))
    }

    /// 自动按 `CAPACITY` 分帧向 `fd` 完整写入任意长度切片，返回最终游标偏移。
    pub fn write_all_fd(&mut self, fd: u32, data: &[u8]) -> Result<u64, u32> {
        if data.is_empty() {
            return self.write_fd(fd, &[]).map(|(_, off)| off);
        }
        let mut last_off = 0u64;
        for chunk in data.chunks(app_fs::CAPACITY) {
            let (written, off) = self.write_fd(fd, chunk)?;
            if written != chunk.len() {
                return Err(ERR_NOSPC);
            }
            last_off = off;
        }
        Ok(last_off)
    }

    pub fn seek_fd(&mut self, fd: u32, delta: i64, whence: u32) -> Result<u64, u32> {
        let _g = rpc_lock();
        self.seek_fd_unlocked(fd, delta, whence)
    }

    fn seek_fd_unlocked(&mut self, fd: u32, delta: i64, whence: u32) -> Result<u64, u32> {
        self.ensure_ep()?;
        let mut msg = Message::new();
        msg.payload[0] = CMD_FD_SEEK;
        msg.payload[12..16].copy_from_slice(&fd.to_le_bytes());
        msg.payload[16..24].copy_from_slice(&delta.to_le_bytes());
        msg.payload[24..28].copy_from_slice(&whence.to_le_bytes());
        let reply = self.send_msg(CMD_FD_SEEK, &msg)?;
        Ok(value64(&reply, 8))
    }

    pub fn stat_fd(&mut self, fd: u32) -> Result<Stat, u32> {
        let _g = rpc_lock();
        self.ensure_ep()?;
        let mut msg = Message::new();
        msg.payload[0] = CMD_FD_STAT;
        msg.payload[12..16].copy_from_slice(&fd.to_le_bytes());
        let reply = self.send_msg(CMD_FD_STAT, &msg)?;
        Ok(Stat {
            kind: value64(&reply, 8),
            size: value64(&reply, 16),
            mtime: stat_mtime(&reply.payload),
        })
    }

    pub fn truncate_fd(&mut self, fd: u32, size: u64) -> Result<(), u32> {
        let _g = rpc_lock();
        self.ensure_ep()?;
        let mut msg = Message::new();
        msg.payload[0] = CMD_FD_TRUNCATE;
        msg.payload[12..16].copy_from_slice(&fd.to_le_bytes());
        msg.payload[16..24].copy_from_slice(&size.to_le_bytes());
        self.send_msg(CMD_FD_TRUNCATE, &msg)?;
        Ok(())
    }

    pub fn snapshot(&mut self, name: &[u8]) -> Result<u64, u32> {
        check_branch(name)?;
        let _g = rpc_lock();
        let reply = self.send_request(CMD_SNAPSHOT, name, &[], 0, 0)?;
        Ok(value64(&reply, 8))
    }

    pub fn rollback(&mut self, name: &[u8]) -> Result<(), u32> {
        check_branch(name)?;
        let _g = rpc_lock();
        self.send_request(CMD_ROLLBACK, name, &[], 0, 0)?;
        Ok(())
    }

    pub fn commit_overlay(&mut self) -> Result<(u64, u64), u32> {
        let _g = rpc_lock();
        let reply = self.request(CMD_COMMIT_OVERLAY, b"/", &[], 0, 0)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn discard_overlay(&mut self) -> Result<u64, u32> {
        let _g = rpc_lock();
        let reply = self.request(CMD_DISCARD_OVERLAY, b"/", &[], 0, 0)?;
        Ok(value64(&reply, 8))
    }

    pub fn merge_branch(&mut self, name: &[u8]) -> Result<(u64, u64), u32> {
        check_import_branch(name)?;
        let _g = rpc_lock();
        let reply = self.send_request(CMD_MERGE_BRANCH, name, &[], 0, 0)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn overlay_status(&mut self, branch_out: &mut [u8]) -> Result<(usize, u64, u64), u32> {
        let _g = rpc_lock();
        let reply = self.request(CMD_OVERLAY_STATUS, b"/", &[], 0, 0)?;
        let cap = branch_out.len().min(32);
        let mut n = 0usize;
        while n < cap {
            let b =
                unsafe { core::ptr::read_volatile((app_fs::WORK_VA + DATA_OFF + n) as *const u8) };
            if b == 0 {
                break;
            }
            branch_out[n] = b;
            n += 1;
        }
        Ok((n, value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn list_branches(&mut self, trashed: bool, out: &mut [u8]) -> Result<(usize, usize), u32> {
        let _g = rpc_lock();
        let reply = self.request(CMD_LIST_BRANCHES, b"/", &[], u32::from(trashed), 0)?;
        let len = copy_work_data(&reply, out)?;
        let count = value64(&reply, 16) as usize;
        Ok((len, count))
    }

    pub fn list_shadows(&mut self, out: &mut [u8]) -> Result<(usize, usize), u32> {
        let _g = rpc_lock();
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
        let _g = rpc_lock();
        let reply = self.send_request(CMD_INIT_TEMPLATE, b"/", &buf[..total], mode, total as u32)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn fork_child(&mut self, child: &[u8]) -> Result<(u64, u64), u32> {
        check_branch(child)?;
        let _g = rpc_lock();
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
        let _g = rpc_lock();
        let reply = self.send_request(CMD_HANDOFF_FILE, b"/", &buf[..total], 0, total as u32)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn trash_branch(&mut self, name: &[u8]) -> Result<(), u32> {
        check_branch(name)?;
        let _g = rpc_lock();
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
        let _g = rpc_lock();
        self.send_request(CMD_RESTORE_TRASH, b"/", &buf[..total], 0, total as u32)?;
        Ok(())
    }

    pub fn purge_trash(&mut self, name: &[u8]) -> Result<(), u32> {
        check_branch(name)?;
        let _g = rpc_lock();
        self.send_request(CMD_PURGE_TRASH, name, &[], 0, 0)?;
        Ok(())
    }

    pub fn set_sync_class(&mut self, path: &[u8], local_only: bool) -> Result<(), u32> {
        let class = if local_only {
            app_fs::SYNC_CLASS_LOCAL_ONLY
        } else {
            app_fs::SYNC_CLASS_SYNC
        };
        let _g = rpc_lock();
        self.request(CMD_SET_SYNC_CLASS, path, &[], class, 0)?;
        Ok(())
    }

    pub fn get_sync_class(&mut self, path: &[u8]) -> Result<bool, u32> {
        let _g = rpc_lock();
        let reply = self.request(CMD_GET_SYNC_CLASS, path, &[], 0, 0)?;
        Ok(value64(&reply, 8) != 0)
    }

    pub fn list_sync_markers(&mut self, out: &mut [u8]) -> Result<(usize, usize), u32> {
        let _g = rpc_lock();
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
        let _g = rpc_lock();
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
        let _g = rpc_lock();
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
        let _g = rpc_lock();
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
        let _g = rpc_lock();
        let reply = self.send_request(CMD_SYNC_IMPORT_DELTA, b"/", &buf[..total], 0, total as u32)?;
        Ok((value64(&reply, 8), value64(&reply, 16)))
    }

    pub fn drop_shadow(&mut self, name: &[u8]) -> Result<(), u32> {
        check_branch(name)?;
        let _g = rpc_lock();
        self.send_request(CMD_DROP_SHADOW, name, &[], 0, 0)?;
        Ok(())
    }

    pub fn sync_build_adv(&mut self, branch: &[u8], out: &mut [u8]) -> Result<(usize, u64), u32> {
        if !branch.is_empty() {
            check_import_branch(branch)?;
        }
        let _g = rpc_lock();
        let reply = self.send_request(CMD_SYNC_ADV_BUILD, branch, &[], 0, 0)?;
        let len = copy_work_data(&reply, out)?;
        Ok((len, value64(&reply, 16)))
    }

    pub fn sync_build_want(&mut self, adv: &[u8], out: &mut [u8]) -> Result<(usize, u64), u32> {
        if adv.is_empty() {
            return Err(ERR_INVALID_ARG);
        }
        let _g = rpc_lock();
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
        let _g = rpc_lock();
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
        let _g = rpc_lock();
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
        let _g = rpc_lock();
        let reply = self.request(CMD_GC_COMPACT, b"/", &[], 0, 0)?;
        decode_gc_compact_reply(&reply.payload, CMD_GC_COMPACT).map_err(|_| ERR_STORE)
    }

    pub fn volume_usage(&mut self) -> Result<VolumeUsageInfo, u32> {
        let _g = rpc_lock();
        let reply = self.request(CMD_VOLUME_USAGE, b"/", &[], 0, 0)?;
        decode_volume_usage_reply(&reply.payload, CMD_VOLUME_USAGE).map_err(|_| ERR_STORE)
    }

    /// ADR-T1：读取当前分支已提交的 Workspace Base 环境（规范 `count: u32 LE | K=V\0...`），返回 `(bytes_len, revision)`。
    pub fn ws_env_load(&mut self, out: &mut [u8]) -> Result<(usize, u32), u32> {
        let _g = rpc_lock();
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
        let _g = rpc_lock();
        self.ensure_work_block().map_err(|e| (e, 0))?;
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
        let target_pid = self
            .ep
            .send_with_rebind(&mut self.reg_slot, &msg)
            .map_err(|e| (err_code(e), 0))?;
        let reply = receive(target_pid, CMD_WS_ENV_COMMIT).map_err(|e| (e, 0))?;
        match status(&reply) {
            0 => Ok((value64(&reply, 8) as u32, value64(&reply, 16) as u32)),
            err => Err((err, value64(&reply, 16) as u32)),
        }
    }

    /// E3：流式摄取 1..=8 层 OCI Tar 为 `.ocim` 自校验清单并将数据簇去重存入 `Lore CAS`。`flags` 使用 `OCI_INGEST_*`。
    pub fn oci_ingest(
        &mut self,
        dst_ocim: &[u8],
        layers: &[&[u8]],
        flags: u32,
    ) -> Result<OciIngestInfo, u32> {
        app_fs::check_path(dst_ocim)?;
        if layers.is_empty() || layers.len() > 8 {
            return Err(ERR_INVALID_ARG);
        }
        let mut buf = [0u8; 1024];
        buf[0] = layers.len() as u8;
        let mut pos = 1usize;
        for (i, layer) in layers.iter().enumerate() {
            app_fs::check_path(layer)?;
            let need = layer.len() + usize::from(i + 1 < layers.len());
            if pos + need > buf.len() {
                return Err(ERR_NAMETOOLONG);
            }
            buf[pos..pos + layer.len()].copy_from_slice(layer);
            pos += layer.len();
            if i + 1 < layers.len() {
                buf[pos] = 0;
                pos += 1;
            }
        }
        let _g = rpc_lock();
        let reply = self.send_request(CMD_OCI_INGEST, dst_ocim, &buf[..pos], flags, pos as u32)?;
        let v0 = value64(&reply, 8);
        let v1 = value64(&reply, 16);
        let raw_bytes = stat_mtime(&reply.payload);
        Ok(OciIngestInfo {
            inode_count: v0 as u32,
            unique_clusters: (v0 >> 32) as u32,
            dedup_clusters: v1 as u32,
            manifest_bytes: (v1 >> 32) as u32,
            raw_data_bytes: raw_bytes,
        })
    }

    /// E3：检视 `.ocim` 镜像头摘要与内部路径（`inner_path` 为空或 `b"/"` 时列根目录），返回 `(bytes_len, unique_clusters, dedup_clusters)`。
    pub fn oci_inspect(
        &mut self,
        ocim_path: &[u8],
        inner_path: &[u8],
        listing_only: bool,
        out: &mut [u8],
    ) -> Result<(usize, u32, u32), u32> {
        app_fs::check_path(ocim_path)?;
        if inner_path.len() > 255 || inner_path.contains(&0) {
            return Err(ERR_BADPATH);
        }
        let _g = rpc_lock();
        let reply = self.send_request(
            CMD_OCI_INSPECT,
            ocim_path,
            inner_path,
            u32::from(listing_only),
            inner_path.len() as u32,
        )?;
        let len = copy_work_data(&reply, out)?;
        let counts = value64(&reply, 16);
        Ok((len, counts as u32, (counts >> 32) as u32))
    }

    /// E3：按需稀疏读取 `.ocim` 内部普通文件 `[offset .. offset + out.len())`，返回 `(bytes_read, total_file_size)`。
    pub fn oci_cat(
        &mut self,
        ocim_path: &[u8],
        inner_path: &[u8],
        offset: u32,
        out: &mut [u8],
    ) -> Result<(usize, u64), u32> {
        app_fs::check_path(ocim_path)?;
        if ocim_path.len() > app_fs::PATH_MAX {
            return Err(ERR_NAMETOOLONG);
        }
        if inner_path.is_empty() || inner_path.len() > 255 || inner_path.contains(&0) {
            return Err(ERR_BADPATH);
        }
        let _g = rpc_lock();
        self.ensure_work_block()?;
        unsafe {
            core::ptr::copy_nonoverlapping(
                ocim_path.as_ptr(),
                (app_fs::WORK_VA + PATH_OFF) as *mut u8,
                ocim_path.len(),
            );
            core::ptr::copy_nonoverlapping(
                inner_path.as_ptr(),
                (app_fs::WORK_VA + PATH2_OFF) as *mut u8,
                inner_path.len(),
            );
        }
        let want = out.len().min(app_fs::CAPACITY) as u32;
        let mut msg = Message::new();
        msg.payload[0] = CMD_OCI_CAT;
        msg.payload[2] = inner_path.len() as u8;
        msg.payload[16..20].copy_from_slice(&(ocim_path.len() as u32).to_le_bytes());
        msg.payload[24..28].copy_from_slice(&want.to_le_bytes());
        msg.payload[28..32].copy_from_slice(&offset.to_le_bytes());
        let reply = self.send_msg(CMD_OCI_CAT, &msg)?;
        let n = copy_work_data(&reply, out)?;
        Ok((n, value64(&reply, 16)))
    }

    /// 受控运行时动态挂载（`/mnt/<name>` `ramfs` 或 `SubtreeFs` bind-mount，及 `/mnt/disk` `ro`/`rw` 重挂）。
    pub fn mount(&mut self, target: &[u8], bind_src: &[u8], flags: u32) -> Result<(), u32> {
        app_fs::check_path(target)?;
        if (flags & MOUNT_OPT_BIND) != 0 {
            app_fs::check_path(bind_src)?;
        }
        let _g = rpc_lock();
        self.send_request(CMD_MOUNT, target, bind_src, flags, bind_src.len() as u32)?;
        Ok(())
    }

    /// 受控运行时动态卸载（有活跃打开 FD 时返回 `ERR_NOTEMPTY`）。
    pub fn umount(&mut self, target: &[u8]) -> Result<(), u32> {
        app_fs::check_path(target)?;
        let _g = rpc_lock();
        self.send_request(CMD_UMOUNT, target, &[], 0, 0)?;
        Ok(())
    }

    /// 查询当前工作区活跃动态挂载表（`<mountpoint> <fstype> <ro|rw> <source>\n`）。
    pub fn list_mounts(&mut self, out: &mut [u8]) -> Result<(usize, usize), u32> {
        let _g = rpc_lock();
        let reply = self.request(CMD_LIST_MOUNTS, b"/", &[], 0, 0)?;
        let len = copy_work_data(&reply, out)?;
        let count = value64(&reply, 16) as usize;
        Ok((len, count))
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
        self.ensure_work_block()?;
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
        self.send_msg(op, &msg)
    }

    fn send_msg(&mut self, op: u8, msg: &Message) -> Result<Message, u32> {
        let target_pid = self
            .ep
            .send_with_rebind(&mut self.reg_slot, msg)
            .map_err(err_code)?;
        let reply = receive(target_pid, op)?;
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

fn err_code(err: Error) -> u32 {
    match check(err) {
        Ok(()) => 0,
        Err(c) => c,
    }
}

impl crate::wasm_wasi::WasiFdOps for Client {
    fn open(&mut self, path: &[u8], flags: u32) -> Result<(u32, u64), u32> {
        Client::open(self, path, flags)
    }

    fn close(&mut self, vfs_fd: u32) -> Result<(), u32> {
        Client::close(self, vfs_fd)
    }

    fn read_fd(&mut self, vfs_fd: u32, out: &mut [u8]) -> Result<(usize, u64), u32> {
        Client::read_fd(self, vfs_fd, out)
    }

    fn write_fd(&mut self, vfs_fd: u32, data: &[u8]) -> Result<(usize, u64), u32> {
        Client::write_fd(self, vfs_fd, data)
    }

    fn seek_fd(&mut self, vfs_fd: u32, delta: i64, whence: u32) -> Result<u64, u32> {
        Client::seek_fd(self, vfs_fd, delta, whence)
    }

    fn stat_fd(&mut self, vfs_fd: u32) -> Result<crate::wasm_wasi::WasiFileStat, u32> {
        Client::stat_fd(self, vfs_fd).map(|st| crate::wasm_wasi::WasiFileStat {
            kind: st.kind,
            size: st.size,
            mtime: st.mtime,
        })
    }
}
