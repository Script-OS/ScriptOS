//! IPC transport, client work-block access, PEP capability queries, and canonical error mapping
//! for `service-vfs`.

use core::cell::UnsafeCell;

use fs::vfs::VfsError;
use lore_store::{BackendError as LoreBackendError, Error as LoreError, FsError};
use shared::{Error, Message};
use sos_services::cap_protocol::{CMD_CAP_QUERY_SCOPED};
use sos_services::clean;
use sos_services::console::{klog as putstr, klog_dec as putdec, klog_hex as puthex};
use sos_services::grant::{decode_scoped_query_reply, encode_scoped_query_req, QueryScope};
use sos_services::mm_protocol::{CMD_MAP, PERM_RW};
use sos_services::pm_protocol::{IP_PID, MM_PID, PM_PID};
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::reg_protocol::CMD_REGISTER;
use sos_services::store_protocol::{
    ERR_BRANCH_EXISTS as STORE_ERR_BRANCH_EXISTS,
    ERR_BRANCH_NOT_FOUND as STORE_ERR_BRANCH_NOT_FOUND, ERR_INVALID_ARG as STORE_ERR_INVALID_ARG,
    ERR_NO_SPACE as STORE_ERR_NO_SPACE, ERR_SUCCESS as STORE_ERR_SUCCESS,
};
use sos_services::syscall;
use sos_services::vfs_protocol::{
    CMD_MOUNTS, CMD_PROC_EXIT, CMD_SHUTDOWN, ERR_BADF, ERR_BADPATH, ERR_CAP_DENIED, ERR_EXISTS,
    ERR_INVALID_ARG, ERR_ISDIR, ERR_MFILE, ERR_NAMETOOLONG, ERR_NOENT, ERR_NOSPC, ERR_NOTDIR,
    ERR_NOTEMPTY, ERR_ROFS, ERR_STORE, ERR_SUCCESS, ERR_XDEV, MOUNT_DISK, MOUNT_ROOT, MOUNT_SHADOW,
    MOUNT_TMP, MOUNT_TRASH, NAME_VFS, SCRATCH_VA,
};

struct RecvBuf(UnsafeCell<Message>);
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

struct ReplyBuf(UnsafeCell<Message>);
unsafe impl Sync for ReplyBuf {}
static REPLY: ReplyBuf = ReplyBuf(UnsafeCell::new(Message::new()));

const MAX_PENDING_EVENTS: usize = 64;

#[derive(Clone, Copy)]
pub enum VfsEvent {
    Request(Message),
    ProcExitAcked { exited_pid: usize, pkg_id: u32 },
}

struct EventRing {
    items: [Option<VfsEvent>; MAX_PENDING_EVENTS],
    head: usize,
    len: usize,
}

impl EventRing {
    const fn new() -> Self {
        Self {
            items: [None; MAX_PENDING_EVENTS],
            head: 0,
            len: 0,
        }
    }

    fn push(&mut self, ev: VfsEvent) -> bool {
        if self.len >= MAX_PENDING_EVENTS {
            return false;
        }
        let idx = (self.head + self.len) % MAX_PENDING_EVENTS;
        self.items[idx] = Some(ev);
        self.len += 1;
        true
    }

    fn pop(&mut self) -> Option<VfsEvent> {
        if self.len == 0 {
            return None;
        }
        let ev = self.items[self.head].take();
        self.head = (self.head + 1) % MAX_PENDING_EVENTS;
        self.len -= 1;
        ev
    }
}

struct PendingEvents(UnsafeCell<EventRing>);
unsafe impl Sync for PendingEvents {}
static PENDING_EVENTS: PendingEvents = PendingEvents(UnsafeCell::new(EventRing::new()));

fn push_pending_event(ev: VfsEvent) -> bool {
    unsafe { (&mut *PENDING_EVENTS.0.get()).push(ev) }
}

fn send_proc_exit_ack_inline() {
    let mut ack = Message::new();
    ack.payload[0] = CMD_PROC_EXIT;
    ack.payload[4..8].copy_from_slice(&ERR_SUCCESS.to_le_bytes());
    let _ = syscall::ipc_send(PM_PID, &ack);
}

/// Pop the next FIFO buffered VFS event (updating `RECV` so `own_pid()` / `current_sender()` match)
/// or block in `syscall::ipc_recv` when no buffered event is waiting.
pub fn next_vfs_event() -> VfsEvent {
    loop {
        if let Some(ev) = unsafe { (&mut *PENDING_EVENTS.0.get()).pop() } {
            if let VfsEvent::Request(ref m) = ev {
                let recv = recv_msg_mut();
                *recv = *m;
            }
            return ev;
        }
        let recv = recv_msg_mut();
        let err = syscall::ipc_recv(recv);
        if err != Error::Success {
            continue;
        }
        let mut owned = Message::new();
        owned.sender = unsafe { core::ptr::read_volatile(&recv.sender as *const u32) };
        owned.recver = unsafe { core::ptr::read_volatile(&recv.recver as *const u32) };
        for i in 0..32 {
            owned.payload[i] = unsafe { core::ptr::read_volatile(recv.payload.as_ptr().add(i)) };
        }
        return VfsEvent::Request(owned);
    }
}

#[inline]
pub fn send_msg_mut() -> &'static mut Message {
    unsafe { &mut *REPLY.0.get() }
}

#[inline]
pub fn recv_msg_mut() -> &'static mut Message {
    unsafe { &mut *RECV.0.get() }
}

#[inline]
pub fn own_pid() -> usize {
    unsafe {
        core::ptr::read_volatile(&(*(RECV.0.get() as *const Message)).recver as *const u32) as usize
    }
}

#[inline]
pub fn current_sender() -> usize {
    unsafe {
        core::ptr::read_volatile(&(*(RECV.0.get() as *const Message)).sender as *const u32) as usize
    }
}

/// Write bytes into the currently mapped client work block at `SCRATCH_VA + off` (8B volatile fast path).
pub fn block_write(off: usize, bytes: &[u8]) {
    let dst_base = SCRATCH_VA + off;
    let mut i = 0usize;
    if dst_base % 8 == 0 && (bytes.as_ptr() as usize) % 8 == 0 {
        while i + 8 <= bytes.len() {
            unsafe {
                let w = core::ptr::read_unaligned(bytes.as_ptr().add(i) as *const u64);
                core::ptr::write_volatile((dst_base + i) as *mut u64, w);
            }
            i += 8;
        }
    }
    while i < bytes.len() {
        unsafe {
            core::ptr::write_volatile((dst_base + i) as *mut u8, bytes[i]);
        }
        i += 1;
    }
}

/// Read bytes from the currently mapped client work block at `SCRATCH_VA + off` (8B volatile fast path).
pub fn block_read(off: usize, out: &mut [u8]) {
    let src_base = SCRATCH_VA + off;
    let mut i = 0usize;
    if src_base % 8 == 0 && (out.as_mut_ptr() as usize) % 8 == 0 {
        while i + 8 <= out.len() {
            unsafe {
                let w = core::ptr::read_volatile((src_base + i) as *const u64);
                core::ptr::write_unaligned(out.as_mut_ptr().add(i) as *mut u64, w);
            }
            i += 8;
        }
    }
    while i < out.len() {
        out[i] = unsafe { core::ptr::read_volatile((src_base + i) as *const u8) };
        i += 1;
    }
}

/// Map caller `owner`'s work block (`hpa == 0` resolves caller's `BlockLease`) into `SCRATCH_VA`.
pub fn mm_map_client(hpa: usize, owner: usize) -> Result<usize, u32> {
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_MAP;
    msg.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    msg.payload[12..20].copy_from_slice(&(SCRATCH_VA as u64).to_le_bytes());
    msg.payload[20..28].copy_from_slice(&(PERM_RW as u64).to_le_bytes());
    msg.payload[28..32].copy_from_slice(&(owner as u32).to_le_bytes());
    let err = syscall::ipc_send(MM_PID, msg);
    if err != Error::Success {
        putstr("[sos-services] service-vfs: mm_map send failed err ");
        putdec(err as usize);
        putstr("\n");
        return Err(ERR_INVALID_ARG);
    }
    let rep = wait_service_reply(MM_PID, CMD_MAP);
    let reply_err = payload_u32(&rep, 4);
    if reply_err != 0 {
        putstr("[sos-services] service-vfs: mm_map HPA ");
        puthex(hpa);
        putstr(" -> err ");
        putdec(reply_err as usize);
        putstr("\n");
        if reply_err == Error::CapDenied as u32 || reply_err == Error::CapExpired as u32 {
            return Err(ERR_CAP_DENIED);
        }
        return Err(ERR_INVALID_ARG);
    }
    Ok(if hpa == 0 {
        payload_u64(&rep, 16) as usize
    } else {
        hpa
    })
}

pub fn recv_one_reply() -> Message {
    let mut rep = Message::new();
    let err = syscall::ipc_recv(&mut rep);
    if err != Error::Success {
        putstr("[sos-services] service-vfs: reply recv failed err ");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
    let mut out = Message::new();
    out.sender = unsafe { core::ptr::read_volatile(&rep.sender as *const u32) };
    out.recver = unsafe { core::ptr::read_volatile(&rep.recver as *const u32) };
    for i in 0..32 {
        out.payload[i] = unsafe { core::ptr::read_volatile(rep.payload.as_ptr().add(i)) };
    }
    out
}

pub fn wait_service_reply(service: usize, cmd: u8) -> Message {
    loop {
        let rep = recv_one_reply();
        if rep.sender as usize == service && rep.payload[0] == cmd {
            return rep;
        }
        if rep.sender as usize == PM_PID && rep.payload[0] == CMD_SHUTDOWN {
            shutdown_flow();
        }
        if rep.sender as usize == PM_PID && rep.payload[0] == CMD_PROC_EXIT {
            // 立即使用栈上独立消息向 service-pm 回复 ACK（杜绝 VFS 在 pm_cap_query 等待 PM 时与 PM 互等死锁），
            // 并按严格 FIFO 顺序入队以在当前请求完成后安全回收该进程 FD 与临时挂载。
            send_proc_exit_ack_inline();
            let _ = push_pending_event(VfsEvent::ProcExitAcked {
                exited_pid: payload_u32(&rep, 4) as usize,
                pkg_id: payload_u32(&rep, 8),
            });
            continue;
        }
        if !push_pending_event(VfsEvent::Request(rep)) {
            let mut busy = Message::new();
            busy.payload[0] = rep.payload[0];
            busy.payload[4..8].copy_from_slice(&ERR_NOSPC.to_le_bytes());
            let _ = syscall::ipc_send(rep.sender as usize, &busy);
        }
    }
}

#[inline]
pub fn payload_u32(msg: &Message, off: usize) -> u32 {
    u32::from_le_bytes(msg.payload[off..off + 4].try_into().unwrap())
}

#[inline]
pub fn payload_u64(msg: &Message, off: usize) -> u64 {
    u64::from_le_bytes(msg.payload[off..off + 8].try_into().unwrap())
}

#[inline]
pub fn payload_i64(msg: &Message, off: usize) -> i64 {
    i64::from_le_bytes(msg.payload[off..off + 8].try_into().unwrap())
}

pub fn reply_to(target: usize, cmd: u8, code: u32, value0: u64, value1: u64, mtime: u64) {
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = cmd;
    msg.payload[4..8].copy_from_slice(&code.to_le_bytes());
    msg.payload[8..16].copy_from_slice(&value0.to_le_bytes());
    msg.payload[16..24].copy_from_slice(&value1.to_le_bytes());
    msg.payload[24..32].copy_from_slice(&mtime.to_le_bytes());
    let err = syscall::ipc_send(target, msg);
    if err != Error::Success {
        putstr("[sos-services] service-vfs: reply send failed err ");
        putdec(err as usize);
        putstr("\n");
    }
}

#[inline]
pub fn reply(cmd: u8, code: u32, value0: u64, value1: u64) {
    reply_to(current_sender(), cmd, code, value0, value1, 0);
}

#[inline]
pub fn reply_mtime(cmd: u8, code: u32, value0: u64, value1: u64, mtime: u64) {
    reply_to(current_sender(), cmd, code, value0, value1, mtime);
}

/// Query `service-pm` PDP (`GrantTable`) for `(cap_err, package_id, pkg_slot_plus_1, pkg_realm)`.
pub fn pm_cap_query(requester: usize, cap: u32, scope: QueryScope) -> (u32, u32, u8, u8) {
    if requester == PM_PID {
        return (Error::Success as u32, 0, 0, 0);
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    encode_scoped_query_req(&mut msg.payload, requester as u16, cap, &scope);
    let err = syscall::ipc_send(PM_PID, msg);
    if err != Error::Success {
        putstr("[sos-services] service-vfs: cap query send failed err ");
        putdec(err as usize);
        putstr("\n");
        return (Error::CapDenied as u32, 0, 0, 0);
    }
    let rep = wait_service_reply(PM_PID, CMD_CAP_QUERY_SCOPED);
    match decode_scoped_query_reply(&rep.payload) {
        Ok(id) => (
            Error::Success as u32,
            u32::from(id.principal.pkg_id),
            id.pkg_slot_plus_1,
            id.pkg_realm,
        ),
        Err(e) => (e as u32, 0, 0, 0),
    }
}

pub fn register_as_provider() {
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_REGISTER;
    msg.payload[4..8].copy_from_slice(&NAME_VFS.to_le_bytes());
    msg.payload[8..12].copy_from_slice(&(own_pid() as u32).to_le_bytes());
    let err = syscall::ipc_send(IP_PID, msg);
    if err != Error::Success {
        putstr("[sos-services] service-vfs: provider register send failed err ");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
    let rep = wait_service_reply(IP_PID, CMD_REGISTER);
    let reply_err = payload_u32(&rep, 4);
    if reply_err != 0 {
        putstr("[sos-services] service-vfs: provider register FAIL err ");
        putdec(reply_err as usize);
        putstr("\n");
        loop {}
    }
    if !clean() {
        putstr("[sos-services] service-vfs: registered provider 'vfs ' pid ");
        putdec(own_pid());
        putstr("\n");
    }
}

pub fn handle_mounts() {
    putstr("[sos-services] service-vfs: mounts -> / = ");
    putstr(MOUNT_ROOT);
    putstr(" (lore repo current branch tip; CoW tree commits), /tmp = ");
    putstr(MOUNT_TMP);
    putstr(" (volatile inode tree, excluded from snapshot), /mnt/disk = ");
    putstr(MOUNT_DISK);
    putstr(" (FAT32, virtio-blk disk_id=1), /app = appfs (read-only), /deps = depsfs (read-only), /bin = binfs (read-only), /pkg = pkgfs (read-only), /trash = ");
    putstr(MOUNT_TRASH);
    putstr(", /shadow = ");
    putstr(MOUNT_SHADOW);
    putstr(" (read-only branch views)\n");
    reply(CMD_MOUNTS, ERR_SUCCESS, 9, 0);
}

pub fn shutdown_flow() -> ! {
    if !clean() {
        putstr("[sos-services] service-vfs: shutdown received from pm — pm exit protocol\n");
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_EXIT_REQUEST;
    let _ = syscall::ipc_send(PM_PID, msg);
    loop {
        let m = recv_one_reply();
        if m.sender as usize == PM_PID && m.payload[0] == CMD_EXIT_REQUEST {
            syscall::process_exit();
        }
        let c = m.payload[0];
        if c == CMD_SHUTDOWN {
            if m.sender as usize != PM_PID {
                reply_to(m.sender as usize, CMD_SHUTDOWN, ERR_CAP_DENIED, 0, 0, 0);
            }
            continue;
        }
        reply_to(m.sender as usize, c, ERR_STORE, 0, 0, 0);
    }
}

pub fn vfs_err_code(e: &VfsError) -> u32 {
    match e {
        VfsError::NotFound => ERR_NOENT,
        VfsError::NotADirectory => ERR_NOTDIR,
        VfsError::IsADirectory => ERR_ISDIR,
        VfsError::AlreadyExists => ERR_EXISTS,
        VfsError::NotEmpty => ERR_NOTEMPTY,
        VfsError::NoSpace => ERR_NOSPC,
        VfsError::BadPath => ERR_BADPATH,
        VfsError::NameTooLong => ERR_NAMETOOLONG,
        VfsError::ReadOnly => ERR_ROFS,
        VfsError::CrossDevice => ERR_XDEV,
        VfsError::BadFd => ERR_BADF,
        VfsError::TooManyOpenFiles => ERR_MFILE,
        VfsError::PermissionDenied => ERR_CAP_DENIED,
        VfsError::Backend => ERR_STORE,
    }
}

pub fn fs_to_vfs(e: FsError) -> VfsError {
    match e {
        FsError::Store(LoreError::BranchNotFound { .. }) => VfsError::NotFound,
        FsError::Store(LoreError::BranchExists { .. }) => VfsError::AlreadyExists,
        FsError::Store(LoreError::Backend(LoreBackendError::NoSpace)) => VfsError::NoSpace,
        FsError::Store(_) => VfsError::Backend,
        FsError::NotFound { .. } => VfsError::NotFound,
        FsError::NotADirectory { .. } => VfsError::NotADirectory,
        FsError::IsADirectory { .. } => VfsError::IsADirectory,
        FsError::AlreadyExists { .. } => VfsError::AlreadyExists,
        FsError::NotEmpty { .. } => VfsError::NotEmpty,
        FsError::NoSpace => VfsError::NoSpace,
        FsError::BadPath { .. } => VfsError::BadPath,
    }
}

pub fn fs_err_code(e: &FsError) -> u32 {
    match e {
        FsError::Store(LoreError::BranchNotFound { .. }) => ERR_NOENT,
        FsError::Store(LoreError::BranchExists { .. }) => ERR_EXISTS,
        FsError::Store(LoreError::InvalidArg(_)) => ERR_INVALID_ARG,
        FsError::Store(LoreError::Backend(LoreBackendError::NoSpace)) => ERR_NOSPC,
        FsError::Store(_) => ERR_STORE,
        FsError::NotFound { .. } => ERR_NOENT,
        FsError::NotADirectory { .. } => ERR_NOTDIR,
        FsError::IsADirectory { .. } => ERR_ISDIR,
        FsError::AlreadyExists { .. } => ERR_EXISTS,
        FsError::NotEmpty { .. } => ERR_NOTEMPTY,
        FsError::NoSpace => ERR_NOSPC,
        FsError::BadPath { .. } => ERR_BADPATH,
    }
}

pub fn store_code_to_vfs(code: u32) -> u32 {
    match code {
        STORE_ERR_SUCCESS => ERR_SUCCESS,
        STORE_ERR_BRANCH_NOT_FOUND => ERR_NOENT,
        STORE_ERR_BRANCH_EXISTS => ERR_EXISTS,
        STORE_ERR_INVALID_ARG => ERR_INVALID_ARG,
        STORE_ERR_NO_SPACE => ERR_NOSPC,
        _ => ERR_STORE,
    }
}
