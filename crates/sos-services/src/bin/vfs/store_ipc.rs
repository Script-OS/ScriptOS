//! Dedicated VFS-owned Store DMA data plane (`StoreIpc`).
//!
//! Architectural decoupling:
//! - Uses `service-vfs`'s own 2 MiB `HEAP_ARENA_VA` block (`vfs_pool_hpa()`) at offset
//!   `VFS_STORE_IO_OFF = 0x17_0000` (`VFS_STORE_IO_CAP = 512 KiB`) rather than borrowing the
//!   client's `[0..0xC000)` `.text` segment!
//! - Completely eliminates `with_store_io` (96 KiB double volatile memcpy per store RPC) and
//!   `CLIENT_HPA` coupling, works during boot before any client request arrives, and lifts single
//!   file capacity on LoreFS from `48,640 B` to `384 KiB` (`VFS_LORE_FILE_MAX`).

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::Cell;

use lore_store::{BackendError as LoreBackendError, Error as LoreError, FsStore, Hash};
use shared::{Error, Message};
use sos_services::console::{klog as putstr, klog_dec as putdec};
use sos_services::mm_protocol::{
    CACHE_DROP_SELF, CACHE_OP_DROP, CACHE_OP_GET, CACHE_OP_PUT, CMD_MM_CACHE, PAGE_SIZE,
};
use sos_services::pm_protocol::MM_PID;
use sos_services::store_protocol::{
    decode_volume_usage_reply, VolumeUsageInfo, BRANCH_CREATE, BRANCH_SWITCH, CMD_BRANCH,
    CMD_BRANCH_TIP, CMD_CHECKOUT, CMD_COMMIT_FS_ROOT, CMD_CREATE_BRANCH_ROOT, CMD_CURRENT_BRANCH,
    CMD_FS_ROOT, CMD_INIT_TEMPLATE as STORE_CMD_INIT_TEMPLATE,
    CMD_LIST_BRANCHES as STORE_CMD_LIST_BRANCHES,
    CMD_LIST_SYNC_MARKERS as STORE_CMD_LIST_SYNC_MARKERS, CMD_PUT_DETACHED,
    CMD_RESTORE_TRASH as STORE_CMD_RESTORE_TRASH,
    CMD_SYNC_DELTA_FROM_WANT as STORE_CMD_SYNC_DELTA_FROM_WANT,
    CMD_SYNC_WANT_BUILD as STORE_CMD_SYNC_WANT_BUILD, CMD_VOLUME_USAGE as STORE_CMD_VOLUME_USAGE,
    ERR_BRANCH_EXISTS as STORE_ERR_BRANCH_EXISTS,
    ERR_BRANCH_NOT_FOUND as STORE_ERR_BRANCH_NOT_FOUND, ERR_NO_SPACE as STORE_ERR_NO_SPACE,
    ERR_SUCCESS as STORE_ERR_SUCCESS, ST_PID,
};
use sos_services::syscall;
use sos_services::vfs_protocol::{
    ERR_BADPATH, ERR_INVALID_ARG, ERR_NOSPC, ERR_STORE, VFS_STORE_IO_CAP, VFS_STORE_IO_OFF,
};

use super::ipc::{payload_u32, payload_u64, send_msg_mut, store_code_to_vfs, wait_service_reply};

const VFS_STORE_IO_VA: usize = sos_services::bump::HEAP_ARENA_VA + VFS_STORE_IO_OFF;

#[inline]
pub fn vfs_pool_hpa() -> usize {
    sos_services::bump::arena_block_gpa()
}

#[inline]
fn set_store_hpa_and_off(msg: &mut Message, len: usize) {
    msg.payload[4..12].copy_from_slice(&(vfs_pool_hpa() as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(len as u32).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&(VFS_STORE_IO_OFF as u32).to_le_bytes());
}

fn io_write(off: usize, bytes: &[u8]) {
    assert!(off + bytes.len() <= VFS_STORE_IO_CAP);
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), (VFS_STORE_IO_VA + off) as *mut u8, bytes.len());
    }
}

fn io_read(off: usize, out: &mut [u8]) {
    assert!(off + out.len() <= VFS_STORE_IO_CAP);
    unsafe {
        core::ptr::copy_nonoverlapping(
            (VFS_STORE_IO_VA + off) as *const u8,
            out.as_mut_ptr(),
            out.len(),
        );
    }
}

const DOMAIN_LORE_CHECKOUT: u64 = 0x4C4F_5245_434F_5554; // "LORECOUT"
const DOMAIN_OCI_CLUSTER: u64 = 0x4F43_4945_524F_4653; // "OCIEROFS"

#[inline]
fn cache_key_for(domain: u64, hash: &Hash) -> (u64, u64) {
    let b = hash.as_bytes();
    let w0 = u64::from_le_bytes(b[0..8].try_into().unwrap());
    let w1 = u64::from_le_bytes(b[8..16].try_into().unwrap());
    let w2 = u64::from_le_bytes(b[16..24].try_into().unwrap());
    let w3 = u64::from_le_bytes(b[24..32].try_into().unwrap());
    (
        w0 ^ domain.rotate_left(17) ^ w2.rotate_left(7),
        w1 ^ domain ^ w3.rotate_left(29),
    )
}

fn mm_cache_get(domain: u64, hash: &Hash) -> Option<usize> {
    let hpa = vfs_pool_hpa();
    if hpa == 0 {
        return None;
    }
    let (key_lo, key_hi) = cache_key_for(domain, hash);
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_MM_CACHE;
    msg.payload[1] = CACHE_OP_GET;
    msg.payload[2..4].copy_from_slice(&(PAGE_SIZE as u16).to_le_bytes());
    msg.payload[4..8].copy_from_slice(&(VFS_STORE_IO_OFF as u32).to_le_bytes());
    msg.payload[8..16].copy_from_slice(&(hpa as u64).to_le_bytes());
    msg.payload[16..24].copy_from_slice(&key_lo.to_le_bytes());
    msg.payload[24..32].copy_from_slice(&key_hi.to_le_bytes());
    if syscall::ipc_send(MM_PID, msg) != Error::Success {
        return None;
    }
    let rep = wait_service_reply(MM_PID, CMD_MM_CACHE);
    if payload_u32(&rep, 4) != 0 {
        return None;
    }
    let len = payload_u64(&rep, 8) as usize;
    (1..=PAGE_SIZE).contains(&len).then_some(len)
}

fn mm_cache_put(domain: u64, hash: &Hash, len: usize) {
    let hpa = vfs_pool_hpa();
    if hpa == 0 || !(1..=PAGE_SIZE).contains(&len) {
        return;
    }
    let (key_lo, key_hi) = cache_key_for(domain, hash);
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_MM_CACHE;
    msg.payload[1] = CACHE_OP_PUT;
    msg.payload[2..4].copy_from_slice(&(len as u16).to_le_bytes());
    msg.payload[4..8].copy_from_slice(&(VFS_STORE_IO_OFF as u32).to_le_bytes());
    msg.payload[8..16].copy_from_slice(&(hpa as u64).to_le_bytes());
    msg.payload[16..24].copy_from_slice(&key_lo.to_le_bytes());
    msg.payload[24..32].copy_from_slice(&key_hi.to_le_bytes());
    if syscall::ipc_send(MM_PID, msg) == Error::Success {
        let _ = wait_service_reply(MM_PID, CMD_MM_CACHE);
    }
}

pub fn mm_cache_drop_self() {
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_MM_CACHE;
    msg.payload[1] = CACHE_OP_DROP;
    msg.payload[2] = CACHE_DROP_SELF;
    if syscall::ipc_send(MM_PID, msg) == Error::Success {
        let _ = wait_service_reply(MM_PID, CMD_MM_CACHE);
    }
}

fn ipc_err(label: &str, err: Error) -> LoreError {
    putstr("[sos-services] service-vfs: store ");
    putstr(label);
    putstr(" failed err ");
    putdec(err as usize);
    putstr("\n");
    LoreError::Backend(LoreBackendError::new("vfs: store IPC send failed"))
}

fn store_reply_err(label: &str, code: u32) -> LoreError {
    if code != STORE_ERR_BRANCH_NOT_FOUND && code != STORE_ERR_BRANCH_EXISTS {
        putstr("[sos-services] service-vfs: store ");
        putstr(label);
        putstr(" reply err ");
        putdec(code as usize);
        putstr("\n");
    }
    match code {
        STORE_ERR_BRANCH_NOT_FOUND => LoreError::BranchNotFound {
            branch: String::new(),
        },
        STORE_ERR_BRANCH_EXISTS => LoreError::BranchExists {
            branch: String::new(),
        },
        STORE_ERR_NO_SPACE => LoreError::Backend(LoreBackendError::NoSpace),
        _ => LoreError::Backend(LoreBackendError::new("vfs: store reply error")),
    }
}

pub struct StoreIpc;

impl StoreIpc {
    #[inline]
    pub const fn new() -> Self {
        Self
    }

    fn commit_using(&mut self, content: &[u8], command: u8) -> Result<Hash, LoreError> {
        if content.len() > VFS_STORE_IO_CAP {
            return Err(LoreError::Backend(LoreBackendError::NoSpace));
        }
        io_write(0, content);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = command;
        set_store_hpa_and_off(msg, content.len());
        let err = syscall::ipc_send(ST_PID, msg);
        if err != Error::Success {
            return Err(ipc_err("commit send", err));
        }
        let rep = wait_service_reply(ST_PID, command);
        let reply_err = payload_u32(&rep, 4);
        if reply_err != STORE_ERR_SUCCESS {
            return Err(store_reply_err("commit", reply_err));
        }
        let mut raw = [0u8; 32];
        io_read(0, &mut raw);
        Ok(Hash::from(raw))
    }
}

impl FsStore for StoreIpc {
    fn current_branch(&self) -> Result<String, LoreError> {
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_CURRENT_BRANCH;
        let err = syscall::ipc_send(ST_PID, msg);
        if err != Error::Success {
            return Err(ipc_err("current branch send", err));
        }
        let response = wait_service_reply(ST_PID, CMD_CURRENT_BRANCH);
        let code = payload_u32(&response, 4);
        if code != STORE_ERR_SUCCESS {
            return Err(store_reply_err("current branch", code));
        }
        let len = response.payload[8] as usize;
        if len == 0 || len > 23 {
            return Err(LoreError::Backend(LoreBackendError::new(
                "vfs: invalid current branch reply length",
            )));
        }
        let name = core::str::from_utf8(&response.payload[9..9 + len]).map_err(|_| {
            LoreError::Backend(LoreBackendError::new("vfs: invalid current branch UTF-8"))
        })?;
        Ok(String::from(name))
    }

    fn commit_content(&mut self, content: &[u8]) -> Result<Hash, LoreError> {
        self.commit_using(content, CMD_PUT_DETACHED)
    }

    fn commit_root(&mut self, content: &[u8]) -> Result<Hash, LoreError> {
        self.commit_using(content, CMD_COMMIT_FS_ROOT)
    }

    fn checkout_content(&self, revision: &Hash) -> Result<Vec<u8>, LoreError> {
        if let Some(len) = mm_cache_get(DOMAIN_LORE_CHECKOUT, revision) {
            let mut out = vec![0u8; len];
            io_read(0, &mut out);
            return Ok(out);
        }
        io_write(0, revision.as_bytes());
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_CHECKOUT;
        set_store_hpa_and_off(msg, VFS_STORE_IO_CAP);
        let err = syscall::ipc_send(ST_PID, msg);
        if err != Error::Success {
            return Err(ipc_err("checkout send", err));
        }
        let rep = wait_service_reply(ST_PID, CMD_CHECKOUT);
        let reply_err = payload_u32(&rep, 4);
        if reply_err != STORE_ERR_SUCCESS {
            return Err(store_reply_err("checkout", reply_err));
        }
        let len = payload_u64(&rep, 8) as usize;
        if len > VFS_STORE_IO_CAP {
            return Err(LoreError::Backend(LoreBackendError::NoSpace));
        }
        let mut out = vec![0u8; len];
        io_read(0, &mut out);
        if (1..=PAGE_SIZE).contains(&len) {
            mm_cache_put(DOMAIN_LORE_CHECKOUT, revision, len);
        }
        Ok(out)
    }

    fn branch_create(&mut self, name: &str) -> Result<(), LoreError> {
        branch_op(BRANCH_CREATE, name, "branch create")
    }

    fn branch_switch(&mut self, name: &str) -> Result<(), LoreError> {
        branch_op(BRANCH_SWITCH, name, "branch switch")
    }

    fn branch_root(&self, name: &str) -> Result<Hash, LoreError> {
        if name.is_empty() || name.len() > 64 {
            return Err(LoreError::InvalidArg("branch name length"));
        }
        io_write(0, name.as_bytes());
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_FS_ROOT;
        msg.payload[1] = 1;
        set_store_hpa_and_off(msg, name.len());
        let err = syscall::ipc_send(ST_PID, msg);
        if err != Error::Success {
            return Err(ipc_err("fs root send", err));
        }
        let rep = wait_service_reply(ST_PID, CMD_FS_ROOT);
        let reply_err = payload_u32(&rep, 4);
        if reply_err != STORE_ERR_SUCCESS {
            return Err(store_reply_err("fs root", reply_err));
        }
        let mut raw = [0u8; 32];
        io_read(0, &mut raw);
        Ok(Hash::from(raw))
    }
}

/// Specialized `FsStore` adapter for `CMD_FORK_CHILD` that publishes the forked tree directly
/// onto a new child branch without advancing the parent branch tip.
pub struct ChildBranchStore<'a> {
    pub target: &'a str,
    pub seq: Cell<u64>,
}

impl FsStore for ChildBranchStore<'_> {
    fn current_branch(&self) -> Result<String, LoreError> {
        StoreIpc::new().current_branch()
    }

    fn commit_content(&mut self, content: &[u8]) -> Result<Hash, LoreError> {
        StoreIpc::new().commit_content(content)
    }

    fn commit_root(&mut self, content: &[u8]) -> Result<Hash, LoreError> {
        let nb = self.target.as_bytes();
        if nb.is_empty() || nb.len() > 24 {
            return Err(LoreError::InvalidArg("invalid branch name"));
        }
        let total = nb
            .len()
            .checked_add(content.len())
            .filter(|&t| t <= VFS_STORE_IO_CAP)
            .ok_or(LoreError::Backend(LoreBackendError::NoSpace))?;
        io_write(0, nb);
        io_write(nb.len(), content);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_CREATE_BRANCH_ROOT;
        set_store_hpa_and_off(msg, total);
        msg.payload[16..20].copy_from_slice(&(nb.len() as u32).to_le_bytes());
        let err = syscall::ipc_send(ST_PID, msg);
        if err != Error::Success {
            return Err(ipc_err("create branch root send", err));
        }
        let rep = wait_service_reply(ST_PID, CMD_CREATE_BRANCH_ROOT);
        let reply_err = payload_u32(&rep, 4);
        if reply_err != STORE_ERR_SUCCESS {
            return Err(store_reply_err("create branch root", reply_err));
        }
        self.seq.set(payload_u64(&rep, 8));
        let mut raw = [0u8; 32];
        io_read(0, &mut raw);
        Ok(Hash::from(raw))
    }

    fn checkout_content(&self, revision: &Hash) -> Result<Vec<u8>, LoreError> {
        StoreIpc::new().checkout_content(revision)
    }

    fn branch_create(&mut self, name: &str) -> Result<(), LoreError> {
        StoreIpc::new().branch_create(name)
    }

    fn branch_switch(&mut self, name: &str) -> Result<(), LoreError> {
        StoreIpc::new().branch_switch(name)
    }

    fn branch_root(&self, name: &str) -> Result<Hash, LoreError> {
        StoreIpc::new().branch_root(name)
    }
}

pub fn branch_op(action: u32, name: &str, label: &str) -> Result<(), LoreError> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 24 || bytes.contains(&0) {
        return Err(LoreError::InvalidArg("branch name length"));
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_BRANCH;
    msg.payload[1] = bytes.len() as u8;
    msg.payload[4..8].copy_from_slice(&action.to_le_bytes());
    msg.payload[8..8 + bytes.len()].copy_from_slice(bytes);
    let err = syscall::ipc_send(ST_PID, msg);
    if err != Error::Success {
        return Err(ipc_err(label, err));
    }
    let rep = wait_service_reply(ST_PID, CMD_BRANCH);
    let code = payload_u32(&rep, 4);
    if code == STORE_ERR_SUCCESS {
        Ok(())
    } else {
        Err(store_reply_err(label, code))
    }
}

pub fn branch_tip_seq(name: &str) -> Result<u64, u32> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 28 || bytes.contains(&0) {
        return Err(ERR_BADPATH);
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_BRANCH_TIP;
    msg.payload[1] = bytes.len() as u8;
    msg.payload[4..4 + bytes.len()].copy_from_slice(bytes);
    if syscall::ipc_send(ST_PID, msg) != Error::Success {
        return Err(ERR_STORE);
    }
    let rep = wait_service_reply(ST_PID, CMD_BRANCH_TIP);
    let code = payload_u32(&rep, 4);
    if code != STORE_ERR_SUCCESS {
        return Err(store_code_to_vfs(code));
    }
    Ok(payload_u64(&rep, 8))
}

pub fn store_list_branches() -> Result<Vec<String>, u32> {
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = STORE_CMD_LIST_BRANCHES;
    set_store_hpa_and_off(msg, VFS_STORE_IO_CAP);
    if syscall::ipc_send(ST_PID, msg) != Error::Success {
        return Err(ERR_STORE);
    }
    let rep = wait_service_reply(ST_PID, STORE_CMD_LIST_BRANCHES);
    let code = payload_u32(&rep, 4);
    if code != STORE_ERR_SUCCESS {
        return Err(store_code_to_vfs(code));
    }
    let len = payload_u64(&rep, 8) as usize;
    if len > VFS_STORE_IO_CAP {
        return Err(ERR_NOSPC);
    }
    let mut raw = vec![0u8; len];
    io_read(0, &mut raw);
    let text = core::str::from_utf8(&raw).map_err(|_| ERR_STORE)?;
    Ok(text
        .lines()
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect())
}

pub fn store_inline_branch_cmd(cmd: u8, name: &str) -> Result<(), u32> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 28 || bytes.contains(&0) {
        return Err(ERR_BADPATH);
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = cmd;
    msg.payload[1] = bytes.len() as u8;
    msg.payload[4..4 + bytes.len()].copy_from_slice(bytes);
    if syscall::ipc_send(ST_PID, msg) != Error::Success {
        return Err(ERR_STORE);
    }
    let rep = wait_service_reply(ST_PID, cmd);
    let code = payload_u32(&rep, 4);
    if code == STORE_ERR_SUCCESS {
        Ok(())
    } else {
        Err(store_code_to_vfs(code))
    }
}

pub fn store_restore_trash(name: &str, dst: &str) -> Result<(), u32> {
    let nb = name.as_bytes();
    let db = dst.as_bytes();
    let total = nb.len() + 1 + db.len();
    if nb.is_empty() || db.is_empty() || total > 256 {
        return Err(ERR_BADPATH);
    }
    let mut arg = [0u8; 256];
    arg[..nb.len()].copy_from_slice(nb);
    arg[nb.len()] = 0;
    arg[nb.len() + 1..total].copy_from_slice(db);
    io_write(0, &arg[..total]);
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = STORE_CMD_RESTORE_TRASH;
    set_store_hpa_and_off(msg, total);
    if syscall::ipc_send(ST_PID, msg) != Error::Success {
        return Err(ERR_STORE);
    }
    let rep = wait_service_reply(ST_PID, STORE_CMD_RESTORE_TRASH);
    let code = payload_u32(&rep, 4);
    if code == STORE_ERR_SUCCESS {
        Ok(())
    } else {
        Err(store_code_to_vfs(code))
    }
}

pub fn store_init_template(mode: u32, raw_args: &[u8]) -> Result<(u64, u64), u32> {
    if raw_args.is_empty() || raw_args.len() > 256 {
        return Err(ERR_INVALID_ARG);
    }
    io_write(0, raw_args);
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = STORE_CMD_INIT_TEMPLATE;
    msg.payload[1] = mode as u8;
    set_store_hpa_and_off(msg, raw_args.len());
    if syscall::ipc_send(ST_PID, msg) != Error::Success {
        return Err(ERR_STORE);
    }
    let rep = wait_service_reply(ST_PID, STORE_CMD_INIT_TEMPLATE);
    let code = payload_u32(&rep, 4);
    if code == STORE_ERR_SUCCESS {
        Ok((payload_u64(&rep, 8), payload_u64(&rep, 16)))
    } else {
        Err(store_code_to_vfs(code))
    }
}

pub fn store_sync_path_cmd(cmd: u8, class_byte: u8, path: &str) -> Result<u64, u32> {
    let pb = path.as_bytes();
    if pb.is_empty() || pb.len() > 128 {
        return Err(ERR_BADPATH);
    }
    io_write(0, pb);
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = cmd;
    msg.payload[1] = class_byte;
    set_store_hpa_and_off(msg, pb.len());
    if syscall::ipc_send(ST_PID, msg) != Error::Success {
        return Err(ERR_STORE);
    }
    let rep = wait_service_reply(ST_PID, cmd);
    let code = payload_u32(&rep, 4);
    if code == STORE_ERR_SUCCESS {
        Ok(payload_u64(&rep, 8))
    } else {
        Err(store_code_to_vfs(code))
    }
}

pub fn store_list_sync_markers() -> Result<(Vec<u8>, u64), u32> {
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = STORE_CMD_LIST_SYNC_MARKERS;
    set_store_hpa_and_off(msg, VFS_STORE_IO_CAP);
    if syscall::ipc_send(ST_PID, msg) != Error::Success {
        return Err(ERR_STORE);
    }
    let rep = wait_service_reply(ST_PID, STORE_CMD_LIST_SYNC_MARKERS);
    let code = payload_u32(&rep, 4);
    if code != STORE_ERR_SUCCESS {
        return Err(store_code_to_vfs(code));
    }
    let len = payload_u64(&rep, 8) as usize;
    let count = payload_u64(&rep, 16);
    if len > VFS_STORE_IO_CAP {
        return Err(ERR_NOSPC);
    }
    let mut raw = vec![0u8; len];
    io_read(0, &mut raw);
    Ok((raw, count))
}

pub fn store_export_bytes(store_cmd: u8, arg: &[u8]) -> Result<(Vec<u8>, u64), u32> {
    if arg.len() > 256 {
        return Err(ERR_INVALID_ARG);
    }
    if !arg.is_empty() {
        io_write(0, arg);
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = store_cmd;
    set_store_hpa_and_off(msg, arg.len());
    if syscall::ipc_send(ST_PID, msg) != Error::Success {
        return Err(ERR_STORE);
    }
    let rep = wait_service_reply(ST_PID, store_cmd);
    let code = payload_u32(&rep, 4);
    if code != STORE_ERR_SUCCESS {
        return Err(store_code_to_vfs(code));
    }
    let len = payload_u64(&rep, 8) as usize;
    let meta = payload_u64(&rep, 16);
    if len > VFS_STORE_IO_CAP {
        return Err(ERR_NOSPC);
    }
    let mut out = vec![0u8; len];
    io_read(0, &mut out);
    Ok((out, meta))
}

pub fn store_import_bytes(
    store_cmd: u8,
    target_branch: &str,
    bytes: &[u8],
) -> Result<(u64, u64), u32> {
    let tb = target_branch.as_bytes();
    let total = tb.len().saturating_add(bytes.len());
    if tb.is_empty() || tb.len() > 64 || bytes.is_empty() || total > VFS_STORE_IO_CAP {
        return Err(ERR_INVALID_ARG);
    }
    io_write(0, tb);
    io_write(tb.len(), bytes);
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = store_cmd;
    msg.payload[1] = tb.len() as u8;
    set_store_hpa_and_off(msg, bytes.len());
    if syscall::ipc_send(ST_PID, msg) != Error::Success {
        return Err(ERR_STORE);
    }
    let rep = wait_service_reply(ST_PID, store_cmd);
    let code = payload_u32(&rep, 4);
    if code != STORE_ERR_SUCCESS {
        return Err(store_code_to_vfs(code));
    }
    Ok((payload_u64(&rep, 8), payload_u64(&rep, 16)))
}

pub fn store_sync_want_build(adv_bytes: &[u8]) -> Result<(Vec<u8>, u64), u32> {
    if adv_bytes.is_empty() || adv_bytes.len() > VFS_STORE_IO_CAP {
        return Err(ERR_INVALID_ARG);
    }
    io_write(0, adv_bytes);
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = STORE_CMD_SYNC_WANT_BUILD;
    set_store_hpa_and_off(msg, adv_bytes.len());
    if syscall::ipc_send(ST_PID, msg) != Error::Success {
        return Err(ERR_STORE);
    }
    let rep = wait_service_reply(ST_PID, STORE_CMD_SYNC_WANT_BUILD);
    let code = payload_u32(&rep, 4);
    if code != STORE_ERR_SUCCESS {
        return Err(store_code_to_vfs(code));
    }
    let len = payload_u64(&rep, 8) as usize;
    let missing = payload_u64(&rep, 16);
    if len > VFS_STORE_IO_CAP {
        return Err(ERR_NOSPC);
    }
    let mut out = vec![0u8; len];
    io_read(0, &mut out);
    Ok((out, missing))
}

pub fn store_sync_delta_from_want(
    branch: &str,
    want_bytes: &[u8],
) -> Result<(Vec<u8>, u64), u32> {
    let bb = branch.as_bytes();
    let total = bb.len().saturating_add(want_bytes.len());
    if bb.len() > 64 || want_bytes.is_empty() || total > VFS_STORE_IO_CAP {
        return Err(ERR_INVALID_ARG);
    }
    if !bb.is_empty() {
        io_write(0, bb);
    }
    io_write(bb.len(), want_bytes);
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = STORE_CMD_SYNC_DELTA_FROM_WANT;
    msg.payload[1] = bb.len() as u8;
    set_store_hpa_and_off(msg, want_bytes.len());
    if syscall::ipc_send(ST_PID, msg) != Error::Success {
        return Err(ERR_STORE);
    }
    let rep = wait_service_reply(ST_PID, STORE_CMD_SYNC_DELTA_FROM_WANT);
    let code = payload_u32(&rep, 4);
    if code != STORE_ERR_SUCCESS {
        return Err(store_code_to_vfs(code));
    }
    let len = payload_u64(&rep, 8) as usize;
    let wanted = payload_u64(&rep, 16);
    if len > VFS_STORE_IO_CAP {
        return Err(ERR_NOSPC);
    }
    let mut out = vec![0u8; len];
    io_read(0, &mut out);
    Ok((out, wanted))
}

pub fn store_volume_usage() -> Option<VolumeUsageInfo> {
    let req = send_msg_mut();
    *req = Message::new();
    req.payload[0] = STORE_CMD_VOLUME_USAGE;
    if syscall::ipc_send(ST_PID, req) != Error::Success {
        return None;
    }
    let rep = wait_service_reply(ST_PID, STORE_CMD_VOLUME_USAGE);
    decode_volume_usage_reply(&rep.payload, STORE_CMD_VOLUME_USAGE).ok()
}

pub fn query_unified_catalog() -> sos_services::package_image::UnifiedCatalog<'static> {
    let dyn_table = sos_services::package_image::DynPkgTable::query_with(|req| {
        let msg = send_msg_mut();
        *msg = *req;
        if syscall::ipc_send(ST_PID, msg) != Error::Success {
            return None;
        }
        Some(wait_service_reply(ST_PID, req.payload[0]))
    });
    sos_services::package_image::UnifiedCatalog::new(
        sos_services::package_image::boot_catalog(),
        dyn_table,
    )
}

pub fn store_checkout_bytes(rev: &[u8; 32]) -> Result<Vec<u8>, fs::vfs::VfsError> {
    StoreIpc::new()
        .checkout_content(&Hash::from(*rev))
        .map_err(|_| fs::vfs::VfsError::Backend)
}

impl oci_erofs::CasClusterStore for StoreIpc {
    fn put_cluster(&mut self, data: &[u8]) -> Result<(Hash, bool), oci_erofs::OciError> {
        let max_cluster = oci_erofs::MAX_PCLUSTER_BLKS * oci_erofs::EROFS_BLKSIZ;
        if data.is_empty() || data.len() > max_cluster || data.len() > VFS_STORE_IO_CAP {
            return Err(oci_erofs::OciError::QuotaExceeded(
                "CAS raw cluster exceeds 64 KiB cap",
            ));
        }
        io_write(0, data);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = sos_services::store_protocol::CMD_PUT_RAW_CHUNK;
        set_store_hpa_and_off(msg, data.len());
        if syscall::ipc_send(ST_PID, msg) != Error::Success {
            return Err(oci_erofs::OciError::CasBackend);
        }
        let rep = wait_service_reply(ST_PID, sos_services::store_protocol::CMD_PUT_RAW_CHUNK);
        let code = payload_u32(&rep, 4);
        if code != STORE_ERR_SUCCESS {
            return Err(if code == STORE_ERR_NO_SPACE {
                oci_erofs::OciError::QuotaExceeded("Lore CAS volume out of space")
            } else {
                oci_erofs::OciError::CasBackend
            });
        }
        let mut raw = [0u8; 32];
        io_read(0, &mut raw);
        Ok((Hash::from(raw), payload_u64(&rep, 8) != 0))
    }

    fn get_cluster(&self, hash: &Hash) -> Result<Vec<u8>, oci_erofs::OciError> {
        if let Some(len) = mm_cache_get(DOMAIN_OCI_CLUSTER, hash) {
            let mut out = vec![0u8; len];
            io_read(0, &mut out);
            return Ok(out);
        }
        let max_cluster = oci_erofs::MAX_PCLUSTER_BLKS * oci_erofs::EROFS_BLKSIZ;
        io_write(0, hash.as_bytes());
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = sos_services::store_protocol::CMD_GET_RAW_CHUNK;
        set_store_hpa_and_off(msg, max_cluster);
        if syscall::ipc_send(ST_PID, msg) != Error::Success {
            return Err(oci_erofs::OciError::CasBackend);
        }
        let rep = wait_service_reply(ST_PID, sos_services::store_protocol::CMD_GET_RAW_CHUNK);
        let code = payload_u32(&rep, 4);
        if code != STORE_ERR_SUCCESS {
            return Err(oci_erofs::OciError::CasBackend);
        }
        let len = payload_u64(&rep, 8) as usize;
        if len == 0 || len > max_cluster || len > VFS_STORE_IO_CAP {
            return Err(oci_erofs::OciError::CorruptManifest);
        }
        let mut out = vec![0u8; len];
        io_read(0, &mut out);
        if (1..=PAGE_SIZE).contains(&len) {
            mm_cache_put(DOMAIN_OCI_CLUSTER, hash, len);
        }
        Ok(out)
    }
}
