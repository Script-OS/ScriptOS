//! `service-store` —— 内容寻址存储服务（固定 PID 4）。
//!
//! 职责：
//! - 启动时从本 Workspace 的 virtio-blk 追加段恢复对象和已发布索引；
//! - 向 `service-ipc-reg` 注册 `"stor"` 系统服务条目，随后通知 `service-pm` 就绪；
//! - 通过共享区块数据面提供 `commit` / `checkout` / `branch` / `history` / `fs_root`；
//! - 在 `checkout` 访问点向 `service-pm` 查询调用者 `CAP_STORE_READ` 权限。

#![no_std]
#![no_main]

extern crate alloc;

use core::arch::global_asm;
use alloc::collections::VecDeque;
use core::cell::{RefCell, UnsafeCell};
use core::panic::PanicInfo;

global_asm!(include_str!("../../entry.S"));

use lore_store::backend::BackendError;
use lore_store::segment::{SectorIo, SegmentBackend};
use lore_store::{Error as LoreError, Hash, Repo};
use shared::{Error, Message};
use sos_services::bump::BumpAllocator;
use sos_services::cap_protocol::{CAP_STORE_READ, CMD_CAP_QUERY};
use sos_services::console::{putdec, putstr};
use sos_services::blk_protocol::{
    BLK_PID, CMD_READ as BLK_READ, CMD_SIZE as BLK_SIZE, CMD_WRITE as BLK_WRITE,
    DISK_ID_OFF_RW, DISK_ID_OFF_SIZE, DISK_STORE,
};
use sos_services::mm_protocol::{CMD_MAP, PERM_R, PERM_RW};
use sos_services::pm_protocol::{IP_PID, MM_PID, PM_PID};
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::reg_protocol::CMD_REGISTER;
use sos_services::store_protocol::{
    BRANCH_CREATE, BRANCH_SWITCH, CMD_BRANCH, CMD_BRANCH_TIP, CMD_CHECKOUT, CMD_COMMIT,
    CMD_COMMIT_FS_ROOT, CMD_CURRENT_BRANCH, CMD_FS_ROOT, CMD_GO, CMD_HISTORY, CMD_PUT_DETACHED, CMD_SHUTDOWN,
    ERR_BACKEND, ERR_BRANCH_EXISTS, ERR_BRANCH_NOT_FOUND, ERR_BRANCH_TIP_EMPTY, ERR_CAP_DENIED,
    ERR_CAP_EXPIRED, ERR_HASH_MISMATCH, ERR_INVALID_ARG, ERR_MALFORMED_OBJECT,
    ERR_OBJECT_NOT_FOUND, ERR_REVISION_NOT_FOUND, ERR_SUCCESS, MAGIC_GO, MAGIC_STORE_READY,
    NAME_STOR, SCRATCH_VA, STORE_SECTOR_VA, ST_PID, CMD_LOAD_PACKAGES, CMD_SAVE_PACKAGES, ERR_NO_SPACE,
};
use sos_services::syscall;

#[path = "store/history.rs"]
mod history;
#[path = "store/package_selection.rs"]
mod store_packages;

#[global_allocator]
static ALLOC: BumpAllocator = BumpAllocator::new();

const BLOCK_SIZE: usize = 0x20_0000;
const CONTENT_MAX: usize = BLOCK_SIZE - 0x1000;

type StoreRepo = Repo<SegmentBackend<StoreDisk>>;
struct StoreDisk(u64);

impl StoreDisk {
    fn request(cmd: u8, lba: u64) -> Result<u64, BackendError> {
        let mut req = Message::new();
        req.payload[0] = cmd;
        let id_off = if cmd == BLK_SIZE {
            DISK_ID_OFF_SIZE
        } else {
            DISK_ID_OFF_RW
        };
        req.payload[4..12].copy_from_slice(&lba.to_le_bytes());
        req.payload[id_off..id_off + 4].copy_from_slice(&DISK_STORE.to_le_bytes());
        if syscall::ipc_send(BLK_PID, &req) != Error::Success {
            return Err(BackendError::new("CAS block service unavailable"));
        }
        let response = wait_reply(BLK_PID, cmd);
        if u32::from_le_bytes(response.payload[4..8].try_into().unwrap()) != 0 {
            return Err(BackendError::new("CAS device I/O failed"));
        }
        Ok(u64::from_le_bytes(response.payload[8..16].try_into().unwrap()))
    }
}

impl SectorIo for StoreDisk {
    fn sectors(&self) -> u64 {
        self.0
    }

    fn read(&self, lba: u64, buf: &mut [u8; 512]) -> Result<(), BackendError> {
        Self::request(BLK_READ, lba)?;
        // The store service alone uses this page between block requests.
        unsafe {
            core::ptr::copy_nonoverlapping(STORE_SECTOR_VA as *const u8, buf.as_mut_ptr(), buf.len())
        };
        Ok(())
    }

    fn write(&self, lba: u64, buf: &[u8; 512]) -> Result<(), BackendError> {
        unsafe {
            core::ptr::copy_nonoverlapping(buf.as_ptr(), STORE_SECTOR_VA as *mut u8, buf.len())
        };
        Self::request(BLK_WRITE, lba)?;
        Ok(())
    }
}

struct RecvBuf(UnsafeCell<Message>);
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

struct ReplyBuf(UnsafeCell<Message>);
unsafe impl Sync for ReplyBuf {}
static REPLY: ReplyBuf = ReplyBuf(UnsafeCell::new(Message::new()));

#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err == Error::Success
            && msg.payload[0] == CMD_GO
            && u32::from_le_bytes(msg.payload[4..8].try_into().unwrap()) == MAGIC_GO
        {
            break;
        }
    }
    let sectors = StoreDisk::request(BLK_SIZE, 0).expect("CAS volume unavailable");
    let mut repo = StoreRepo::open(StoreDisk(sectors)).expect("CAS volume recovery failed");
    register_as_provider();
    sos_services::schema::publish_schema(NAME_STOR, ST_PID, sos_services::schema::STORE_OPS);

    // Notify PM only after the durable index and its block service are ready.
    let mut ready = Message::new();
    ready.payload[0..4].copy_from_slice(&MAGIC_STORE_READY.to_le_bytes());
    let _ = syscall::ipc_send(PM_PID, &ready);

    loop {
        let msg = next_request();
        match msg.payload[0] {
            CMD_COMMIT | CMD_COMMIT_FS_ROOT | CMD_PUT_DETACHED => handle_commit(&mut repo, msg),
            CMD_CHECKOUT => handle_checkout(&repo, msg),
            CMD_LOAD_PACKAGES | CMD_SAVE_PACKAGES => store_packages::package_selection(&mut repo, msg),
            CMD_BRANCH => handle_branch(&mut repo, msg),
            CMD_HISTORY => handle_history(&repo, msg),
            CMD_BRANCH_TIP => handle_branch_tip(&repo, msg),
            CMD_FS_ROOT => handle_fs_root(&repo, msg),
            CMD_CURRENT_BRANCH => handle_current_branch(&repo, msg),
            CMD_SHUTDOWN => {
                let mut req = Message::new();
                req.payload[0] = CMD_EXIT_REQUEST;
                let _ = syscall::ipc_send(PM_PID, &req);
                wait_exit_approval(&mut repo);
            }
            other => {
                putstr("[service-store] unknown command ");
                putdec(other as usize);
                putstr("\n");
            }
        }
    }
}

fn register_as_provider() {
    let mut req = Message::new();
    req.payload[0] = CMD_REGISTER;
    req.payload[4..8].copy_from_slice(&NAME_STOR.to_le_bytes());
    req.payload[8..12].copy_from_slice(&(ST_PID as u32).to_le_bytes());
    if syscall::ipc_send(IP_PID, &req) != Error::Success {
        putstr("[service-store] register send failed\n");
        loop {}
    }
    loop {
        let reply = recv_reply();
        if reply.payload[0] == CMD_REGISTER {
            let reply_err = u32::from_le_bytes(reply.payload[4..8].try_into().unwrap());
            if reply_err != 0 {
                putstr("[service-store] register failed\n");
                loop {}
            }
            break;
        }
    }
}

fn wait_exit_approval(repo: &mut StoreRepo) -> ! {
    loop {
        let msg = next_request();
        if msg.sender as usize == PM_PID && msg.payload[0] == CMD_EXIT_REQUEST {
            syscall::process_exit();
        }
        match msg.payload[0] {
            CMD_CHECKOUT => handle_checkout(&*repo, msg),
            CMD_COMMIT | CMD_COMMIT_FS_ROOT | CMD_PUT_DETACHED => handle_commit(&mut *repo, msg),
            CMD_LOAD_PACKAGES | CMD_SAVE_PACKAGES => store_packages::package_selection(repo, msg),
            CMD_BRANCH => handle_branch(&mut *repo, msg),
            CMD_BRANCH_TIP => handle_branch_tip(&*repo, msg),
            CMD_FS_ROOT => handle_fs_root(&*repo, msg),
            CMD_CURRENT_BRANCH => handle_current_branch(&*repo, msg),
            CMD_HISTORY => handle_history(&*repo, msg),
            _ => {}
        }
    }
}

fn handle_commit(repo: &mut StoreRepo, msg: &Message) {
    let command = msg.payload[0];
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    if len > CONTENT_MAX
        || (command == CMD_COMMIT_FS_ROOT && len > sos_services::vfs_protocol::FS_CONTENT_MAX)
    {
        reply(command, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if !mm_map(hpa, SCRATCH_VA, PERM_RW) {
        reply(command, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let content: &[u8] = unsafe { core::slice::from_raw_parts(SCRATCH_VA as *const u8, len) };
    let stored = if command == CMD_PUT_DETACHED {
        repo.put_detached(content).map(|revision| (revision, 0, 0))
    } else {
        let commit = if command == CMD_COMMIT_FS_ROOT {
            repo.commit_fs_root(content)
        } else {
            repo.commit(content)
        };
        commit.map(|o| (o.commit.address(), o.chunk_count as u64, o.chunks_deduplicated as u64))
    };
    let (revision, chunks, deduplicated) = match stored {
        Ok(values) => values,
        Err(e) => {
            let code = lore_err_to_code(&e);
            syscall::unmap_block(own_pid(msg), SCRATCH_VA);
            reply(command, code, 0, 0);
            return;
        }
    };
    unsafe {
        core::ptr::copy_nonoverlapping(
            revision.as_bytes().as_ptr(),
            SCRATCH_VA as *mut u8,
            32,
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(command, ERR_SUCCESS, chunks, deduplicated);
}

fn handle_checkout(repo: &StoreRepo, msg: &Message) {
    let requester = msg.sender as usize;
    let cap_err = pm_cap_query(requester, CAP_STORE_READ);
    if cap_err != shared::Error::Success as u32 {
        let code = if cap_err == shared::Error::CapExpired as u32 {
            ERR_CAP_EXPIRED
        } else {
            ERR_CAP_DENIED
        };
        reply(CMD_CHECKOUT, code, 0, 0);
        return;
    }

    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let caller_max = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    if !mm_map(hpa, SCRATCH_VA, PERM_R) {
        reply(CMD_CHECKOUT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut rev_raw = [0u8; 32];
    unsafe {
        core::ptr::copy_nonoverlapping(SCRATCH_VA as *const u8, rev_raw.as_mut_ptr(), 32);
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    let revision = Hash::from(rev_raw);
    let content = match repo.checkout(&revision) {
        Ok(content) => content,
        Err(e) => {
            reply(CMD_CHECKOUT, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    if content.len() > CONTENT_MAX || (caller_max != 0 && content.len() > caller_max) {
        reply(CMD_CHECKOUT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if !mm_map(hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_CHECKOUT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(content.as_ptr(), SCRATCH_VA as *mut u8, content.len());
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(CMD_CHECKOUT, ERR_SUCCESS, content.len() as u64, 0);
}

fn handle_branch(repo: &mut StoreRepo, msg: &Message) {
    let action = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
    let tag: [u8; 4] = msg.payload[8..12].try_into().unwrap();
    let name = branch_name(tag);
    let result = match action {
        BRANCH_CREATE => repo.create_branch(&name),
        BRANCH_SWITCH => repo.switch_branch(&name),
        _ => {
            reply(CMD_BRANCH, ERR_INVALID_ARG, 0, 0);
            return;
        }
    };
    match result {
        Ok(()) => reply(CMD_BRANCH, ERR_SUCCESS, 0, 0),
        Err(e) => reply(CMD_BRANCH, lore_err_to_code(&e), 0, 0),
    }
}

fn handle_branch_tip(repo: &StoreRepo, msg: &Message) {
    let tag: [u8; 4] = msg.payload[4..8].try_into().unwrap();
    let name = branch_name(tag);
    let tip = match repo.history_iter(&name).and_then(|mut history| history.next().transpose()) {
        Ok(Some(tip)) => tip,
        Ok(None) => {
            reply(CMD_BRANCH_TIP, ERR_BRANCH_TIP_EMPTY, 0, 0);
            return;
        }
        Err(e) => {
            reply(CMD_BRANCH_TIP, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    let tip_addr = tip.address();
    let addr = tip_addr.as_bytes();
    let prefix = u64::from_le_bytes(addr[0..8].try_into().unwrap());
    reply(CMD_BRANCH_TIP, ERR_SUCCESS, tip.seq, prefix);
}

fn handle_fs_root(repo: &StoreRepo, msg: &Message) {
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let tag: [u8; 4] = msg.payload[12..16].try_into().unwrap();
    let name = branch_name(tag);
    let root = match repo.fs_root(&name) {
        Ok(root) => root,
        Err(error) => {
            reply(CMD_FS_ROOT, lore_err_to_code(&error), 0, 0);
            return;
        }
    };
    if !mm_map(hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_FS_ROOT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(root.as_bytes().as_ptr(), SCRATCH_VA as *mut u8, 32);
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(CMD_FS_ROOT, ERR_SUCCESS, 0, 0);
}

fn handle_current_branch(repo: &StoreRepo, msg: &Message) {
    let name = repo.current_branch().as_bytes();
    if name.is_empty() || name.len() > 23 {
        reply(CMD_CURRENT_BRANCH, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let response = unsafe { &mut *REPLY.0.get() };
    *response = Message::new();
    response.payload[0] = CMD_CURRENT_BRANCH;
    response.payload[4..8].copy_from_slice(&ERR_SUCCESS.to_le_bytes());
    response.payload[8] = name.len() as u8;
    response.payload[9..9 + name.len()].copy_from_slice(name);
    let _ = syscall::ipc_send(msg.sender as usize, response);
}

fn handle_history(repo: &StoreRepo, msg: &Message) {
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let name = branch_name(msg.payload[12..16].try_into().unwrap());
    if !mm_map(hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_HISTORY, ERR_INVALID_ARG, 0, 0);
        return;
    }
    // MM maps exactly one 2 MiB block. No history entry may cross its boundary.
    let out = unsafe { core::slice::from_raw_parts_mut(SCRATCH_VA as *mut u8, BLOCK_SIZE) };
    let result = history::encode(repo, &name, out);
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    match result {
        Ok(count) => reply(CMD_HISTORY, ERR_SUCCESS, count as u64, 0),
        Err(history::HistoryError::NoSpace) => reply(CMD_HISTORY, ERR_NO_SPACE, 0, 0),
        Err(history::HistoryError::Store(e)) => reply(CMD_HISTORY, lore_err_to_code(&e), 0, 0),
    }
}

fn pm_cap_query(requester: usize, cap: u32) -> u32 {
    let mut req = Message::new();
    req.payload[0] = CMD_CAP_QUERY;
    req.payload[4..12].copy_from_slice(&(requester as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&cap.to_le_bytes());
    if syscall::ipc_send(PM_PID, &req) != Error::Success {
        return shared::Error::CapDenied as u32;
    }
    let reply = wait_reply(PM_PID, CMD_CAP_QUERY);
    u32::from_le_bytes(reply.payload[4..8].try_into().unwrap())
}

fn mm_map(hpa: usize, va: usize, perm: usize) -> bool {
    let mut req = Message::new();
    req.payload[0] = CMD_MAP;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..20].copy_from_slice(&(va as u64).to_le_bytes());
    req.payload[20..28].copy_from_slice(&(perm as u64).to_le_bytes());
    if syscall::ipc_send(MM_PID, &req) != Error::Success {
        return false;
    }
    let reply = wait_reply(MM_PID, CMD_MAP);
    u32::from_le_bytes(reply.payload[4..8].try_into().unwrap()) == 0
}

fn own_pid(msg: &Message) -> usize {
    msg.recver as usize
}

// A sector request may take several IPC turns. Concurrent file and package
// requests stay in arrival order until the current Repo operation finishes.
struct Requests(RefCell<VecDeque<Message>>);
// SAFETY: Only this single-threaded service accesses its pending requests.
unsafe impl Sync for Requests {}
static REQUESTS: Requests = Requests(RefCell::new(VecDeque::new()));

fn next_request() -> &'static Message {
    let queued = REQUESTS.0.borrow_mut().pop_front();
    let next = queued.unwrap_or_else(recv_reply);
    unsafe {
        *RECV.0.get() = next;
        &*RECV.0.get()
    }
}

fn wait_reply(sender: usize, cmd: u8) -> Message {
    loop {
        let msg = recv_reply();
        if msg.sender as usize == sender && msg.payload[0] == cmd {
            return msg;
        }
        REQUESTS.0.borrow_mut().push_back(msg);
    }
}

fn recv_reply() -> Message {
    let reply = unsafe { &mut *REPLY.0.get() };
    if syscall::ipc_recv(reply) != Error::Success {
        putstr("[service-store] reply recv failed\n");
        loop {}
    }
    unsafe { core::ptr::read_volatile(reply) }
}

fn reply(cmd: u8, code: u32, value0: u64, value1: u64) {
    let sender = unsafe { (&*RECV.0.get()).sender as usize };
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = cmd;
    reply.payload[4..8].copy_from_slice(&code.to_le_bytes());
    reply.payload[8..16].copy_from_slice(&value0.to_le_bytes());
    reply.payload[16..24].copy_from_slice(&value1.to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn lore_err_to_code(e: &LoreError) -> u32 {
    match e {
        LoreError::RevisionNotFound { .. } => ERR_REVISION_NOT_FOUND,
        LoreError::BranchNotFound { .. } => ERR_BRANCH_NOT_FOUND,
        LoreError::BranchExists { .. } => ERR_BRANCH_EXISTS,
        LoreError::BranchTipEmpty { .. } => ERR_BRANCH_TIP_EMPTY,
        LoreError::ObjectNotFound { .. } => ERR_OBJECT_NOT_FOUND,
        LoreError::HashMismatch { .. } => ERR_HASH_MISMATCH,
        LoreError::MalformedObject { .. } => ERR_MALFORMED_OBJECT,
        LoreError::Backend(_) => ERR_BACKEND,
    }
}

fn branch_name(tag: [u8; 4]) -> alloc::string::String {
    let end = tag
        .iter()
        .rposition(|b| *b != b' ' && *b != 0)
        .map(|i| i + 1)
        .unwrap_or(0);
    alloc::string::String::from_utf8_lossy(&tag[..end]).into_owned()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[service-store] PANIC: ");
    if let Some(loc) = info.location() {
        putstr(loc.file());
        putstr(":");
        putdec(loc.line() as usize);
    }
    putstr("\n");
    loop {}
}
