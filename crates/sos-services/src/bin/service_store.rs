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

use alloc::collections::VecDeque;
use core::cell::{Cell, RefCell, UnsafeCell};
use core::panic::PanicInfo;

use lore_store::backend::BackendError;
use lore_store::segment::{SectorIo, SegmentBackend};
use lore_store::{
    apply_delta, build_advertisement, compute_want_list, compute_want_list_against_branch,
    decode_advertisement, decode_blueprint, decode_policy, decode_want_list, encode_advertisement,
    encode_blueprint, encode_delta, encode_policy, encode_want_list, export_archive,
    import_archive, init_branch_from_template, normalize_marker_path, Error as LoreError, Hash,
    InitMode, PersistedDynPackage, Repo, SyncClass, BLUEPRINT_HEADER_LEN, POLICY_HEADER_LEN,
};
use shared::{Error, Message};
use sos_services::bin_protocol::IMAGE_CAP;
use sos_services::blk_protocol::{
    BLK_PID, CMD_READ as BLK_READ, CMD_SIZE as BLK_SIZE, CMD_WRITE as BLK_WRITE,
    DISK_ID_OFF_RW, DISK_ID_OFF_SIZE, DISK_STORE,
};
use sos_services::bump::BumpAllocator;
use sos_services::cap_protocol::{CAP_STORE_READ, CMD_CAP_QUERY_SCOPED};
use sos_services::console::{klog, klog_dec, putdec, putstr};
use sos_services::elf::{detect_format, BinaryFormat, ElfPlan, PIE_DEFAULT_BASE};
use sos_services::exec_protocol::EXEC_MODULE_MAX;
use sos_services::grant::{decode_scoped_query_reply, encode_scoped_query_req, QueryScope};
use sos_services::mm_protocol::{CMD_MAP, MM_MAP_OWNER_VERIFIED_PROXY, PERM_R, PERM_RW};
use sos_services::package_image::{
    boot_catalog, compute_content_digest, compute_dyn_pkg_revision, valid_dyn_pkg_flags, Carrier,
    DynPkgInstallHeader, DynPkgMeta, DynPkgTable, UnifiedCatalog, DYN_PKG_INSTALL_HDR_LEN,
    DYN_PKG_META_PARTS, DYN_PKG_SLOT_BASE, MAX_DYN_PACKAGES,
};
use sos_services::pm_protocol::{CMD_INJECT_FAULT, IP_PID, MM_PID, PM_PID};

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[export_name = "_start"]
pub extern "C" fn __service_entry() -> ! {
    rust_main()
}
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::reg_protocol::CMD_REGISTER;
use sos_services::store_protocol::{
    encode_gc_compact_reply, encode_volume_usage_reply, GcCompactInfo, VolumeUsageInfo,
    ASM_PID, BRANCH_CREATE, BRANCH_SWITCH, CMD_BRANCH, CMD_BRANCH_TIP, CMD_CHECKOUT, CMD_COMMIT,
    CMD_COMMIT_FS_ROOT, CMD_CREATE_BRANCH_ROOT, CMD_CURRENT_BRANCH, CMD_DELETE_BRANCH,
    CMD_DYN_PKG_INSTALL, CMD_DYN_PKG_QUERY, CMD_DYN_PKG_REMOVE, CMD_DYN_PKG_SET_FLAGS,
    CMD_EXPORT_ARCHIVE, CMD_FS_ROOT,
    CMD_GC_COMPACT, CMD_GET_RAW_CHUNK, CMD_GET_SYNC_CLASS, CMD_GO, CMD_HISTORY,
    CMD_IMPORT_ARCHIVE, CMD_INIT_TEMPLATE, CMD_LIST_BRANCHES, CMD_LIST_SYNC_MARKERS,
    CMD_LOAD_BLUEPRINT, CMD_LOAD_PACKAGES, CMD_LOAD_POLICY, CMD_PURGE_TRASH, CMD_PUT_DETACHED,
    CMD_PUT_RAW_CHUNK, CMD_RESTORE_TRASH, CMD_SAVE_BLUEPRINT, CMD_SAVE_PACKAGES, CMD_SAVE_POLICY,
    CMD_SET_SYNC_CLASS, CMD_SHUTDOWN, CMD_SYNC_ADV_BUILD,
    CMD_SYNC_APPLY_DELTA, CMD_SYNC_DELTA_FROM_WANT, CMD_SYNC_EXPORT_DELTA, CMD_SYNC_WANT_BUILD,
    CMD_TRASH_BRANCH, CMD_VOLUME_USAGE, ERR_BACKEND, ERR_BRANCH_EXISTS, ERR_BRANCH_NOT_FOUND,
    ERR_BRANCH_TIP_EMPTY, ERR_CAP_DENIED, ERR_CAP_EXPIRED, ERR_HASH_MISMATCH, ERR_INVALID_ARG,
    ERR_MALFORMED_OBJECT, ERR_NO_SPACE, ERR_OBJECT_NOT_FOUND, ERR_REVISION_NOT_FOUND, ERR_SUCCESS,
    MAGIC_GO, MAGIC_STORE_READY, NAME_STOR, SCRATCH_VA, STORE_SECTOR_VA, ST_PID,
};
use sos_services::syscall;
use sos_services::vfs_protocol::{VFS_STORE_IO_CAP, VFS_PID};

#[inline]
fn payload_io_off(msg: &Message) -> usize {
    u32::from_le_bytes(msg.payload[20..24].try_into().unwrap()) as usize
}

#[inline]
fn check_window(io_off: usize, len: usize) -> bool {
    io_off
        .checked_add(len)
        .is_some_and(|end| end <= BLOCK_SIZE)
}

#[path = "store/history.rs"]
mod history;
#[path = "store/package_selection.rs"]
mod store_packages;

#[global_allocator]
static ALLOC: BumpAllocator = BumpAllocator::new();

const BLOCK_SIZE: usize = 0x20_0000;
const CONTENT_MAX: usize = BLOCK_SIZE - 0x1000;

type StoreRepo = Repo<SegmentBackend<StoreDisk>>;
struct StoreDisk(Cell<u64>);

impl StoreDisk {
    fn new(sectors: u64) -> Self {
        Self(Cell::new(sectors))
    }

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
        if let Ok(live) = Self::request(BLK_SIZE, 0) {
            if live > 0 {
                self.0.set(live);
                return live;
            }
        }
        self.0.get()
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
    assert!(
        sos_services::bump::ensure_arena_block() != 0,
        "store heap arena alloc failed"
    );
    let sectors = StoreDisk::request(BLK_SIZE, 0).expect("CAS volume unavailable");
    let mut repo = StoreRepo::open(StoreDisk::new(sectors)).expect("CAS volume recovery failed");
    register_as_provider();
    sos_services::schema::publish_schema(NAME_STOR, ST_PID, sos_services::schema::STORE_OPS);
    klog("[service-store] ready (lore CAS, ");
    klog_dec(sectors as usize);
    klog(" sectors)\n");

    // Notify PM only after the durable index and its block service are ready.
    let mut ready = Message::new();
    ready.payload[0..4].copy_from_slice(&MAGIC_STORE_READY.to_le_bytes());
    let _ = syscall::ipc_send(PM_PID, &ready);

    loop {
        let msg = next_request();
        if msg.payload[0] == CMD_INJECT_FAULT && msg.sender as usize == PM_PID {
            unsafe {
                let _ = core::ptr::read_volatile(shared::USER_STACK_GUARD_VA as *const u8);
            }
        }
        if msg.payload[0] == CMD_SHUTDOWN {
            if msg.sender as usize != PM_PID {
                reply(CMD_SHUTDOWN, ERR_CAP_DENIED, 0, 0);
                continue;
            }
            let mut req = Message::new();
            req.payload[0] = CMD_EXIT_REQUEST;
            let _ = syscall::ipc_send(PM_PID, &req);
            wait_exit_approval(&mut repo);
        }
        if !dispatch_store_cmd(&mut repo, msg) {
            klog("[service-store] unknown command ");
            klog_dec(msg.payload[0] as usize);
            klog("\n");
        }
    }
}

fn dispatch_store_cmd(repo: &mut StoreRepo, msg: &Message) -> bool {
    match msg.payload[0] {
        CMD_COMMIT | CMD_COMMIT_FS_ROOT | CMD_PUT_DETACHED => handle_commit(repo, msg),
        CMD_CHECKOUT => handle_checkout(&*repo, msg),
        CMD_LOAD_PACKAGES | CMD_SAVE_PACKAGES => store_packages::package_selection(repo, msg),
        CMD_BRANCH => handle_branch(repo, msg),
        CMD_HISTORY => handle_history(&*repo, msg),
        CMD_BRANCH_TIP => handle_branch_tip(&*repo, msg),
        CMD_FS_ROOT => handle_fs_root(&*repo, msg),
        CMD_CURRENT_BRANCH => handle_current_branch(&*repo, msg),
        CMD_LIST_BRANCHES => handle_list_branches(&*repo, msg),
        CMD_DELETE_BRANCH => handle_delete_branch(repo, msg),
        CMD_TRASH_BRANCH => handle_trash_branch(repo, msg),
        CMD_RESTORE_TRASH => handle_restore_trash(repo, msg),
        CMD_PURGE_TRASH => handle_purge_trash(repo, msg),
        CMD_INIT_TEMPLATE => handle_init_template(repo, msg),
        CMD_CREATE_BRANCH_ROOT => handle_create_branch_root(repo, msg),
        CMD_SET_SYNC_CLASS => handle_set_sync_class(repo, msg),
        CMD_GET_SYNC_CLASS => handle_get_sync_class(&*repo, msg),
        CMD_LIST_SYNC_MARKERS => handle_list_sync_markers(&*repo, msg),
        CMD_EXPORT_ARCHIVE => handle_export_archive(repo, msg),
        CMD_IMPORT_ARCHIVE => handle_import_archive(repo, msg),
        CMD_SYNC_EXPORT_DELTA => handle_sync_export_delta(repo, msg),
        CMD_SYNC_APPLY_DELTA => handle_sync_apply_delta(repo, msg),
        CMD_LOAD_POLICY => handle_load_policy(&*repo, msg),
        CMD_SAVE_POLICY => handle_save_policy(repo, msg),
        CMD_LOAD_BLUEPRINT => handle_load_blueprint(&*repo, msg),
        CMD_SAVE_BLUEPRINT => handle_save_blueprint(repo, msg),
        CMD_SYNC_ADV_BUILD => handle_sync_adv_build(repo, msg),
        CMD_SYNC_WANT_BUILD => handle_sync_want_build(&*repo, msg),
        CMD_SYNC_DELTA_FROM_WANT => handle_sync_delta_from_want(repo, msg),
        CMD_GC_COMPACT => handle_gc_compact(repo, msg),
        CMD_VOLUME_USAGE => handle_volume_usage(repo, msg),
        CMD_PUT_RAW_CHUNK => handle_put_raw_chunk(repo, msg),
        CMD_GET_RAW_CHUNK => handle_get_raw_chunk(&*repo, msg),
        CMD_DYN_PKG_INSTALL => handle_dyn_pkg_install(repo, msg),
        CMD_DYN_PKG_REMOVE => handle_dyn_pkg_remove(repo, msg),
        CMD_DYN_PKG_QUERY => handle_dyn_pkg_query(&*repo, msg),
        CMD_DYN_PKG_SET_FLAGS => handle_dyn_pkg_set_flags(repo, msg),
        _ => return false,
    }
    true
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
        if msg.payload[0] == CMD_SHUTDOWN {
            if msg.sender as usize != PM_PID {
                reply(CMD_SHUTDOWN, ERR_CAP_DENIED, 0, 0);
            }
            continue;
        }
        let _ = dispatch_store_cmd(repo, msg);
    }
}

fn handle_commit(repo: &mut StoreRepo, msg: &Message) {
    let command = msg.payload[0];
    let sender = msg.sender as usize;
    let allowed = if command == CMD_PUT_DETACHED {
        matches!(sender, VFS_PID | ASM_PID)
    } else {
        sender == VFS_PID
    };
    if !allowed {
        reply(command, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    if len > CONTENT_MAX
        || (command == CMD_COMMIT_FS_ROOT && len > VFS_STORE_IO_CAP)
        || !check_window(io_off, len.max(32))
    {
        reply(command, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(command, code, 0, 0);
        return;
    }
    let content: &[u8] =
        unsafe { core::slice::from_raw_parts((SCRATCH_VA + io_off) as *const u8, len) };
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
            (SCRATCH_VA + io_off) as *mut u8,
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
    let io_off = payload_io_off(msg);
    if !check_window(io_off, 32) {
        reply(CMD_CHECKOUT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_R) {
        reply(CMD_CHECKOUT, code, 0, 0);
        return;
    }
    let mut rev_raw = [0u8; 32];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (SCRATCH_VA + io_off) as *const u8,
            rev_raw.as_mut_ptr(),
            32,
        );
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
    if content.len() > CONTENT_MAX
        || (caller_max != 0 && content.len() > caller_max)
        || !check_window(io_off, content.len())
    {
        reply(CMD_CHECKOUT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_CHECKOUT, code, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            content.as_ptr(),
            (SCRATCH_VA + io_off) as *mut u8,
            content.len(),
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(CMD_CHECKOUT, ERR_SUCCESS, content.len() as u64, 0);
}

fn handle_branch(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_BRANCH, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let action = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap());
    let Some(name) = inline_branch_name(msg, 8, 24) else {
        reply(CMD_BRANCH, ERR_INVALID_ARG, 0, 0);
        return;
    };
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
    let Some(name) = inline_branch_name(msg, 4, 28) else {
        reply(CMD_BRANCH_TIP, ERR_INVALID_ARG, 0, 0);
        return;
    };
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
    let io_off = payload_io_off(msg);
    if msg.payload[1] == 1 {
        let name_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
        if name_len == 0 || name_len > 64 || !check_window(io_off, name_len.max(32)) {
            reply(CMD_FS_ROOT, ERR_INVALID_ARG, 0, 0);
            return;
        }
        if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
            reply(CMD_FS_ROOT, code, 0, 0);
            return;
        }
        let mut raw_name = [0u8; 64];
        unsafe {
            core::ptr::copy_nonoverlapping(
                (SCRATCH_VA + io_off) as *const u8,
                raw_name.as_mut_ptr(),
                name_len,
            );
        }
        let Ok(name) = core::str::from_utf8(&raw_name[..name_len]) else {
            syscall::unmap_block(own_pid(msg), SCRATCH_VA);
            reply(CMD_FS_ROOT, ERR_INVALID_ARG, 0, 0);
            return;
        };
        let root = match repo.fs_root(name) {
            Ok(root) => root,
            Err(error) => {
                syscall::unmap_block(own_pid(msg), SCRATCH_VA);
                reply(CMD_FS_ROOT, lore_err_to_code(&error), 0, 0);
                return;
            }
        };
        unsafe {
            core::ptr::copy_nonoverlapping(
                root.as_bytes().as_ptr(),
                (SCRATCH_VA + io_off) as *mut u8,
                32,
            );
        }
        syscall::unmap_block(own_pid(msg), SCRATCH_VA);
        reply(CMD_FS_ROOT, ERR_SUCCESS, 0, 0);
        return;
    }

    if !check_window(io_off, 32) {
        reply(CMD_FS_ROOT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let tag: [u8; 4] = msg.payload[12..16].try_into().unwrap();
    let name = branch_name(tag);
    let root = match repo.fs_root(&name) {
        Ok(root) => root,
        Err(error) => {
            reply(CMD_FS_ROOT, lore_err_to_code(&error), 0, 0);
            return;
        }
    };
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_FS_ROOT, code, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            root.as_bytes().as_ptr(),
            (SCRATCH_VA + io_off) as *mut u8,
            32,
        );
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
    let Some(name) = inline_branch_name(msg, 12, 20) else {
        reply(CMD_HISTORY, ERR_INVALID_ARG, 0, 0);
        return;
    };
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_HISTORY, code, 0, 0);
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

fn handle_list_branches(repo: &StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_LIST_BRANCHES, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let max_bytes = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    let limit = if max_bytes == 0 || max_bytes > CONTENT_MAX {
        CONTENT_MAX
    } else {
        max_bytes
    };
    let branches = repo.list_branches();
    let mut out = alloc::vec::Vec::new();
    for b in &branches {
        out.extend_from_slice(b.as_bytes());
        out.push(b'\n');
    }
    if out.len() > limit || !check_window(io_off, out.len()) {
        reply(CMD_LIST_BRANCHES, ERR_NO_SPACE, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_LIST_BRANCHES, code, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(out.as_ptr(), (SCRATCH_VA + io_off) as *mut u8, out.len());
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(
        CMD_LIST_BRANCHES,
        ERR_SUCCESS,
        out.len() as u64,
        branches.len() as u64,
    );
}

fn handle_delete_branch(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_DELETE_BRANCH, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let Some(name) = strict_inline_name(msg, 4, 28) else {
        reply(CMD_DELETE_BRANCH, ERR_INVALID_ARG, 0, 0);
        return;
    };
    match repo.delete_branch(name) {
        Ok(()) => reply(CMD_DELETE_BRANCH, ERR_SUCCESS, 0, 0),
        Err(e) => reply(CMD_DELETE_BRANCH, lore_err_to_code(&e), 0, 0),
    }
}

fn handle_trash_branch(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_TRASH_BRANCH, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let Some(name) = strict_inline_name(msg, 4, 28) else {
        reply(CMD_TRASH_BRANCH, ERR_INVALID_ARG, 0, 0);
        return;
    };
    match repo.trash_branch(name) {
        Ok(_) => reply(CMD_TRASH_BRANCH, ERR_SUCCESS, 0, 0),
        Err(e) => reply(CMD_TRASH_BRANCH, lore_err_to_code(&e), 0, 0),
    }
}

fn handle_restore_trash(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_RESTORE_TRASH, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let arg_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    if arg_len == 0 || arg_len > 256 || !check_window(io_off, arg_len) {
        reply(CMD_RESTORE_TRASH, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_R) {
        reply(CMD_RESTORE_TRASH, code, 0, 0);
        return;
    }
    let mut buf = [0u8; 256];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (SCRATCH_VA + io_off) as *const u8,
            buf.as_mut_ptr(),
            arg_len,
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    let data = &buf[..arg_len];
    let Some(sep) = data.iter().position(|&b| b == 0) else {
        reply(CMD_RESTORE_TRASH, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(name), Ok(dst)) = (
        core::str::from_utf8(&data[..sep]),
        core::str::from_utf8(&data[sep + 1..]),
    ) else {
        reply(CMD_RESTORE_TRASH, ERR_INVALID_ARG, 0, 0);
        return;
    };
    match repo.restore_trash(name, dst) {
        Ok(()) => reply(CMD_RESTORE_TRASH, ERR_SUCCESS, 0, 0),
        Err(e) => reply(CMD_RESTORE_TRASH, lore_err_to_code(&e), 0, 0),
    }
}

fn handle_purge_trash(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_PURGE_TRASH, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let Some(name) = strict_inline_name(msg, 4, 28) else {
        reply(CMD_PURGE_TRASH, ERR_INVALID_ARG, 0, 0);
        return;
    };
    match repo.purge_trash(name) {
        Ok(()) => reply(CMD_PURGE_TRASH, ERR_SUCCESS, 0, 0),
        Err(e) => reply(CMD_PURGE_TRASH, lore_err_to_code(&e), 0, 0),
    }
}

fn handle_init_template(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_INIT_TEMPLATE, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let Some(mode) = InitMode::from_u32(msg.payload[1] as u32) else {
        reply(CMD_INIT_TEMPLATE, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let arg_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    if arg_len == 0 || arg_len > 256 || !check_window(io_off, arg_len) {
        reply(CMD_INIT_TEMPLATE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_R) {
        reply(CMD_INIT_TEMPLATE, code, 0, 0);
        return;
    }
    let mut buf = [0u8; 256];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (SCRATCH_VA + io_off) as *const u8,
            buf.as_mut_ptr(),
            arg_len,
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    let mut parts = buf[..arg_len].splitn(3, |&b| b == 0);
    let (Some(tpl_b), Some(dst_b), seed_b) = (parts.next(), parts.next(), parts.next()) else {
        reply(CMD_INIT_TEMPLATE, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(template), Ok(target), Ok(seed_raw)) = (
        core::str::from_utf8(tpl_b),
        core::str::from_utf8(dst_b),
        core::str::from_utf8(seed_b.unwrap_or(&[])),
    ) else {
        reply(CMD_INIT_TEMPLATE, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let seed = (!seed_raw.is_empty()).then_some(seed_raw);
    match init_branch_from_template(repo, template, target, mode, seed) {
        Ok(summary) => reply(
            CMD_INIT_TEMPLATE,
            ERR_SUCCESS,
            summary.copied_files as u64,
            summary.new_blobs,
        ),
        Err(e) => reply(CMD_INIT_TEMPLATE, lore_err_to_code(&e), 0, 0),
    }
}

fn handle_create_branch_root(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_CREATE_BRANCH_ROOT, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let total_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let name_len = u32::from_le_bytes(msg.payload[16..20].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    if name_len == 0
        || name_len > 24
        || total_len < name_len
        || total_len - name_len > VFS_STORE_IO_CAP
        || total_len > CONTENT_MAX
        || !check_window(io_off, total_len.max(32))
    {
        reply(CMD_CREATE_BRANCH_ROOT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_CREATE_BRANCH_ROOT, code, 0, 0);
        return;
    }
    let mut name_buf = [0u8; 24];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (SCRATCH_VA + io_off) as *const u8,
            name_buf.as_mut_ptr(),
            name_len,
        );
    }
    let Ok(child_name) = core::str::from_utf8(&name_buf[..name_len]) else {
        syscall::unmap_block(own_pid(msg), SCRATCH_VA);
        reply(CMD_CREATE_BRANCH_ROOT, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let tree_bytes = unsafe {
        core::slice::from_raw_parts(
            (SCRATCH_VA + io_off + name_len) as *const u8,
            total_len - name_len,
        )
    };
    let parent_branch = alloc::string::String::from(repo.current_branch());
    match repo.create_branch_from_tree(child_name, Some(&parent_branch), tree_bytes) {
        Ok(outcome) => {
            let revision = outcome.commit.address();
            unsafe {
                core::ptr::copy_nonoverlapping(
                    revision.as_bytes().as_ptr(),
                    (SCRATCH_VA + io_off) as *mut u8,
                    32,
                );
            }
            syscall::unmap_block(own_pid(msg), SCRATCH_VA);
            reply(CMD_CREATE_BRANCH_ROOT, ERR_SUCCESS, outcome.commit.seq, 0);
        }
        Err(e) => {
            syscall::unmap_block(own_pid(msg), SCRATCH_VA);
            reply(CMD_CREATE_BRANCH_ROOT, lore_err_to_code(&e), 0, 0);
        }
    }
}

fn read_scratch_str(
    msg: &Message,
    hpa: usize,
    io_off: usize,
    len: usize,
    max: usize,
) -> Option<alloc::string::String> {
    if len == 0 || len > max || !check_window(io_off, len) {
        return None;
    }
    if mm_map(msg, hpa, SCRATCH_VA, PERM_R).is_err() {
        return None;
    }
    let mut buf = alloc::vec![0u8; len];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (SCRATCH_VA + io_off) as *const u8,
            buf.as_mut_ptr(),
            len,
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    alloc::string::String::from_utf8(buf).ok()
}

fn handle_set_sync_class(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_SET_SYNC_CLASS, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let Some(class) = SyncClass::from_u8(msg.payload[1]) else {
        reply(CMD_SET_SYNC_CLASS, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let path_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    let Some(path) = read_scratch_str(msg, hpa, io_off, path_len, 128) else {
        reply(CMD_SET_SYNC_CLASS, ERR_INVALID_ARG, 0, 0);
        return;
    };
    match repo.set_sync_class(&path, class) {
        Ok(()) => reply(CMD_SET_SYNC_CLASS, ERR_SUCCESS, 0, 0),
        Err(e) => reply(CMD_SET_SYNC_CLASS, lore_err_to_code(&e), 0, 0),
    }
}

fn handle_get_sync_class(repo: &StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_GET_SYNC_CLASS, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let path_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    let Some(path) = read_scratch_str(msg, hpa, io_off, path_len, 128) else {
        reply(CMD_GET_SYNC_CLASS, ERR_INVALID_ARG, 0, 0);
        return;
    };
    if normalize_marker_path(&path).is_err() {
        reply(CMD_GET_SYNC_CLASS, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let class = if repo.is_sync_excluded(&path) {
        SyncClass::LocalOnly
    } else {
        repo.effective_sync_class(&path)
    };
    reply(CMD_GET_SYNC_CLASS, ERR_SUCCESS, class as u64, 0);
}

fn handle_list_sync_markers(repo: &StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_LIST_SYNC_MARKERS, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let max_bytes = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    let limit = if max_bytes == 0 || max_bytes > CONTENT_MAX {
        CONTENT_MAX
    } else {
        max_bytes
    };
    let markers = repo.list_sync_markers();
    let mut out = alloc::vec::Vec::new();
    for (path, class) in markers {
        out.extend_from_slice(class.as_str().as_bytes());
        out.push(b' ');
        out.extend_from_slice(path.as_bytes());
        out.push(b'\n');
    }
    if out.len() > limit || !check_window(io_off, out.len()) {
        reply(CMD_LIST_SYNC_MARKERS, ERR_NO_SPACE, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_LIST_SYNC_MARKERS, code, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(out.as_ptr(), (SCRATCH_VA + io_off) as *mut u8, out.len());
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(
        CMD_LIST_SYNC_MARKERS,
        ERR_SUCCESS,
        out.len() as u64,
        markers.len() as u64,
    );
}

fn handle_export_archive(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_EXPORT_ARCHIVE, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let branch_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    let branch = if branch_len == 0 {
        alloc::string::String::from(repo.current_branch())
    } else {
        let Some(b) = read_scratch_str(msg, hpa, io_off, branch_len, 64) else {
            reply(CMD_EXPORT_ARCHIVE, ERR_INVALID_ARG, 0, 0);
            return;
        };
        b
    };
    let (bytes, stats) = match export_archive(repo, &branch) {
        Ok(res) => res,
        Err(e) => {
            reply(CMD_EXPORT_ARCHIVE, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    if bytes.len() > VFS_STORE_IO_CAP || !check_window(io_off, bytes.len()) {
        reply(CMD_EXPORT_ARCHIVE, ERR_NO_SPACE, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_EXPORT_ARCHIVE, code, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            (SCRATCH_VA + io_off) as *mut u8,
            bytes.len(),
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(
        CMD_EXPORT_ARCHIVE,
        ERR_SUCCESS,
        bytes.len() as u64,
        stats.files_excluded as u64,
    );
}

fn read_branch_and_payload(
    msg: &Message,
    hpa: usize,
    io_off: usize,
    branch_len: usize,
    data_len: usize,
) -> Option<(alloc::string::String, alloc::vec::Vec<u8>)> {
    let total = branch_len.checked_add(data_len)?;
    if branch_len == 0
        || branch_len > 64
        || data_len == 0
        || data_len > VFS_STORE_IO_CAP
        || total > VFS_STORE_IO_CAP
        || !check_window(io_off, total)
    {
        return None;
    }
    if mm_map(msg, hpa, SCRATCH_VA, PERM_R).is_err() {
        return None;
    }
    let mut name_buf = alloc::vec![0u8; branch_len];
    let mut payload = alloc::vec![0u8; data_len];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (SCRATCH_VA + io_off) as *const u8,
            name_buf.as_mut_ptr(),
            branch_len,
        );
        core::ptr::copy_nonoverlapping(
            (SCRATCH_VA + io_off + branch_len) as *const u8,
            payload.as_mut_ptr(),
            data_len,
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    let branch = alloc::string::String::from_utf8(name_buf).ok()?;
    Some((branch, payload))
}

fn handle_import_archive(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_IMPORT_ARCHIVE, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let branch_len = msg.payload[1] as usize;
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let arc_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    let Some((target_branch, arc_bytes)) =
        read_branch_and_payload(msg, hpa, io_off, branch_len, arc_len)
    else {
        reply(CMD_IMPORT_ARCHIVE, ERR_INVALID_ARG, 0, 0);
        return;
    };
    match import_archive(repo, &arc_bytes, &target_branch) {
        Ok(stats) => reply(
            CMD_IMPORT_ARCHIVE,
            ERR_SUCCESS,
            stats.imported_new as u64,
            stats.skipped_existing as u64,
        ),
        Err(e) => reply(CMD_IMPORT_ARCHIVE, lore_err_to_code(&e), 0, 0),
    }
}

fn handle_sync_export_delta(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_SYNC_EXPORT_DELTA, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let arg_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    if arg_len == 0 || arg_len > 128 || !check_window(io_off, arg_len) {
        reply(CMD_SYNC_EXPORT_DELTA, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_R) {
        reply(CMD_SYNC_EXPORT_DELTA, code, 0, 0);
        return;
    }
    let mut raw = [0u8; 128];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (SCRATCH_VA + io_off) as *const u8,
            raw.as_mut_ptr(),
            arg_len,
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    let data = &raw[..arg_len];
    let Some(sep) = data.iter().position(|&b| b == 0) else {
        reply(CMD_SYNC_EXPORT_DELTA, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(src_branch), Ok(base_branch)) = (
        core::str::from_utf8(&data[..sep]),
        core::str::from_utf8(&data[sep + 1..]),
    ) else {
        reply(CMD_SYNC_EXPORT_DELTA, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let result = (|| -> Result<(alloc::vec::Vec<u8>, usize), LoreError> {
        let (ad, _) = build_advertisement(repo, src_branch)?;
        let base = (!base_branch.is_empty()).then_some(base_branch);
        let want = compute_want_list_against_branch(repo, &ad, base)?;
        let delta = encode_delta(repo, &ad, &want)?;
        Ok((delta, want.len()))
    })();
    let (delta_bytes, wanted) = match result {
        Ok(res) => res,
        Err(e) => {
            reply(CMD_SYNC_EXPORT_DELTA, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    if delta_bytes.len() > VFS_STORE_IO_CAP || !check_window(io_off, delta_bytes.len()) {
        reply(CMD_SYNC_EXPORT_DELTA, ERR_NO_SPACE, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_SYNC_EXPORT_DELTA, code, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            delta_bytes.as_ptr(),
            (SCRATCH_VA + io_off) as *mut u8,
            delta_bytes.len(),
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(
        CMD_SYNC_EXPORT_DELTA,
        ERR_SUCCESS,
        delta_bytes.len() as u64,
        wanted as u64,
    );
}

fn handle_sync_apply_delta(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_SYNC_APPLY_DELTA, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let branch_len = msg.payload[1] as usize;
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let delta_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    let Some((target_branch, delta_bytes)) =
        read_branch_and_payload(msg, hpa, io_off, branch_len, delta_len)
    else {
        reply(CMD_SYNC_APPLY_DELTA, ERR_INVALID_ARG, 0, 0);
        return;
    };
    match apply_delta(repo, &delta_bytes, &target_branch, None) {
        Ok(stats) => reply(
            CMD_SYNC_APPLY_DELTA,
            ERR_SUCCESS,
            stats.imported_new as u64,
            stats.skipped_existing as u64,
        ),
        Err(e) => reply(CMD_SYNC_APPLY_DELTA, lore_err_to_code(&e), 0, 0),
    }
}

fn handle_load_policy(repo: &StoreRepo, msg: &Message) {
    if msg.sender as usize != PM_PID {
        reply(CMD_LOAD_POLICY, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let data_off = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let max_len = u32::from_le_bytes(msg.payload[16..20].try_into().unwrap()) as usize;
    let Some(policy) = repo.policy() else {
        reply(CMD_LOAD_POLICY, ERR_SUCCESS, 0, 0);
        return;
    };
    let encoded = match encode_policy(policy) {
        Ok(bytes) => bytes,
        Err(e) => {
            reply(CMD_LOAD_POLICY, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    let fits_block = data_off
        .checked_add(encoded.len())
        .is_some_and(|end| end <= BLOCK_SIZE);
    if !fits_block || (max_len != 0 && encoded.len() > max_len) {
        reply(CMD_LOAD_POLICY, ERR_NO_SPACE, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_LOAD_POLICY, code, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            encoded.as_ptr(),
            (SCRATCH_VA + data_off) as *mut u8,
            encoded.len(),
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(CMD_LOAD_POLICY, ERR_SUCCESS, encoded.len() as u64, 0);
}

fn handle_save_policy(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != PM_PID {
        reply(CMD_SAVE_POLICY, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let data_off = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let bytes_len = u32::from_le_bytes(msg.payload[16..20].try_into().unwrap()) as usize;
    let fits_block = data_off
        .checked_add(bytes_len)
        .is_some_and(|end| end <= BLOCK_SIZE);
    if bytes_len < POLICY_HEADER_LEN || bytes_len > 1024 || !fits_block {
        reply(CMD_SAVE_POLICY, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_R) {
        reply(CMD_SAVE_POLICY, code, 0, 0);
        return;
    }
    let mut raw = [0u8; 1024];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (SCRATCH_VA + data_off) as *const u8,
            raw.as_mut_ptr(),
            bytes_len,
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    let policy = match decode_policy(&raw[..bytes_len]) {
        Ok(p) => p,
        Err(_) => {
            reply(CMD_SAVE_POLICY, ERR_INVALID_ARG, 0, 0);
            return;
        }
    };
    match repo.save_policy(&policy) {
        Ok(()) => reply(CMD_SAVE_POLICY, ERR_SUCCESS, bytes_len as u64, 0),
        Err(e) => reply(CMD_SAVE_POLICY, lore_err_to_code(&e), 0, 0),
    }
}

fn handle_load_blueprint(repo: &StoreRepo, msg: &Message) {
    if msg.sender as usize != PM_PID {
        reply(CMD_LOAD_BLUEPRINT, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let data_off = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let max_len = u32::from_le_bytes(msg.payload[16..20].try_into().unwrap()) as usize;
    let Some(bp) = repo.blueprint() else {
        reply(CMD_LOAD_BLUEPRINT, ERR_SUCCESS, 0, 0);
        return;
    };
    let encoded = match encode_blueprint(bp) {
        Ok(bytes) => bytes,
        Err(e) => {
            reply(CMD_LOAD_BLUEPRINT, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    let fits_block = data_off
        .checked_add(encoded.len())
        .is_some_and(|end| end <= BLOCK_SIZE);
    if !fits_block || (max_len != 0 && encoded.len() > max_len) {
        reply(CMD_LOAD_BLUEPRINT, ERR_NO_SPACE, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_LOAD_BLUEPRINT, code, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            encoded.as_ptr(),
            (SCRATCH_VA + data_off) as *mut u8,
            encoded.len(),
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(
        CMD_LOAD_BLUEPRINT,
        ERR_SUCCESS,
        encoded.len() as u64,
        u64::from(bp.revision),
    );
}

fn handle_save_blueprint(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != PM_PID {
        reply(CMD_SAVE_BLUEPRINT, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let data_off = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let bytes_len = u32::from_le_bytes(msg.payload[16..20].try_into().unwrap()) as usize;
    if bytes_len == 0 {
        match repo.clear_blueprint() {
            Ok(()) => reply(CMD_SAVE_BLUEPRINT, ERR_SUCCESS, 0, 0),
            Err(e) => reply(CMD_SAVE_BLUEPRINT, lore_err_to_code(&e), 0, 0),
        }
        return;
    }
    let fits_block = data_off
        .checked_add(bytes_len)
        .is_some_and(|end| end <= BLOCK_SIZE);
    if bytes_len < BLUEPRINT_HEADER_LEN || bytes_len > 512 || !fits_block {
        reply(CMD_SAVE_BLUEPRINT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_R) {
        reply(CMD_SAVE_BLUEPRINT, code, 0, 0);
        return;
    }
    let mut raw = [0u8; 512];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (SCRATCH_VA + data_off) as *const u8,
            raw.as_mut_ptr(),
            bytes_len,
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    let bp = match decode_blueprint(&raw[..bytes_len]) {
        Ok(b) => b,
        Err(_) => {
            reply(CMD_SAVE_BLUEPRINT, ERR_INVALID_ARG, 0, 0);
            return;
        }
    };
    match repo.save_blueprint(&bp) {
        Ok(()) => reply(
            CMD_SAVE_BLUEPRINT,
            ERR_SUCCESS,
            bytes_len as u64,
            u64::from(bp.revision),
        ),
        Err(e) => reply(CMD_SAVE_BLUEPRINT, lore_err_to_code(&e), 0, 0),
    }
}

fn handle_sync_adv_build(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_SYNC_ADV_BUILD, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let branch_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    let branch = if branch_len == 0 {
        alloc::string::String::from(repo.current_branch())
    } else {
        let Some(b) = read_scratch_str(msg, hpa, io_off, branch_len, 64) else {
            reply(CMD_SYNC_ADV_BUILD, ERR_INVALID_ARG, 0, 0);
            return;
        };
        b
    };
    let (ad, excluded_files) = match build_advertisement(repo, &branch) {
        Ok(res) => res,
        Err(e) => {
            reply(CMD_SYNC_ADV_BUILD, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    let encoded = encode_advertisement(&ad);
    if encoded.len() > VFS_STORE_IO_CAP || !check_window(io_off, encoded.len()) {
        reply(CMD_SYNC_ADV_BUILD, ERR_NO_SPACE, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_SYNC_ADV_BUILD, code, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            encoded.as_ptr(),
            (SCRATCH_VA + io_off) as *mut u8,
            encoded.len(),
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(
        CMD_SYNC_ADV_BUILD,
        ERR_SUCCESS,
        encoded.len() as u64,
        excluded_files as u64,
    );
}

fn handle_sync_want_build(repo: &StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_SYNC_WANT_BUILD, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let adv_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    if adv_len == 0 || adv_len > VFS_STORE_IO_CAP || !check_window(io_off, adv_len) {
        reply(CMD_SYNC_WANT_BUILD, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_R) {
        reply(CMD_SYNC_WANT_BUILD, code, 0, 0);
        return;
    }
    let mut adv_bytes = alloc::vec![0u8; adv_len];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (SCRATCH_VA + io_off) as *const u8,
            adv_bytes.as_mut_ptr(),
            adv_len,
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    let ad = match decode_advertisement(&adv_bytes) {
        Ok(a) => a,
        Err(e) => {
            reply(CMD_SYNC_WANT_BUILD, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    let want = compute_want_list(repo, &ad);
    let want_bytes = encode_want_list(&want);
    if want_bytes.len() > VFS_STORE_IO_CAP || !check_window(io_off, want_bytes.len()) {
        reply(CMD_SYNC_WANT_BUILD, ERR_NO_SPACE, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_SYNC_WANT_BUILD, code, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            want_bytes.as_ptr(),
            (SCRATCH_VA + io_off) as *mut u8,
            want_bytes.len(),
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(
        CMD_SYNC_WANT_BUILD,
        ERR_SUCCESS,
        want_bytes.len() as u64,
        want.len() as u64,
    );
}

fn handle_sync_delta_from_want(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_SYNC_DELTA_FROM_WANT, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let branch_len = msg.payload[1] as usize;
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let want_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    let fits_io = branch_len
        .checked_add(want_len)
        .is_some_and(|total| total <= VFS_STORE_IO_CAP && check_window(io_off, total));
    if branch_len > 64 || want_len == 0 || want_len > VFS_STORE_IO_CAP || !fits_io {
        reply(CMD_SYNC_DELTA_FROM_WANT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_R) {
        reply(CMD_SYNC_DELTA_FROM_WANT, code, 0, 0);
        return;
    }
    let mut branch_buf = [0u8; 64];
    let mut want_bytes = alloc::vec![0u8; want_len];
    unsafe {
        if branch_len > 0 {
            core::ptr::copy_nonoverlapping(
                (SCRATCH_VA + io_off) as *const u8,
                branch_buf.as_mut_ptr(),
                branch_len,
            );
        }
        core::ptr::copy_nonoverlapping(
            (SCRATCH_VA + io_off + branch_len) as *const u8,
            want_bytes.as_mut_ptr(),
            want_len,
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);

    let branch = if branch_len == 0 {
        alloc::string::String::from(repo.current_branch())
    } else {
        match core::str::from_utf8(&branch_buf[..branch_len]) {
            Ok(s) => alloc::string::String::from(s),
            Err(_) => {
                reply(CMD_SYNC_DELTA_FROM_WANT, ERR_INVALID_ARG, 0, 0);
                return;
            }
        }
    };
    let want = match decode_want_list(&want_bytes) {
        Ok(w) => w,
        Err(e) => {
            reply(CMD_SYNC_DELTA_FROM_WANT, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    let (ad, _) = match build_advertisement(repo, &branch) {
        Ok(res) => res,
        Err(e) => {
            reply(CMD_SYNC_DELTA_FROM_WANT, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    // 仅允许编码本分支过滤通告内可达的同步对象，严防伪造 WantList 窃取 LocalOnly 或 /pkg 对象。
    let advertised: alloc::collections::BTreeSet<(u8, Hash)> =
        ad.object_hashes.iter().copied().collect();
    if !want.iter().all(|item| advertised.contains(item)) {
        reply(CMD_SYNC_DELTA_FROM_WANT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let delta_bytes = match encode_delta(repo, &ad, &want) {
        Ok(bytes) => bytes,
        Err(e) => {
            reply(CMD_SYNC_DELTA_FROM_WANT, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    if delta_bytes.len() > VFS_STORE_IO_CAP || !check_window(io_off, delta_bytes.len()) {
        reply(CMD_SYNC_DELTA_FROM_WANT, ERR_NO_SPACE, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_SYNC_DELTA_FROM_WANT, code, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            delta_bytes.as_ptr(),
            (SCRATCH_VA + io_off) as *mut u8,
            delta_bytes.len(),
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(
        CMD_SYNC_DELTA_FROM_WANT,
        ERR_SUCCESS,
        delta_bytes.len() as u64,
        want.len() as u64,
    );
}

fn handle_gc_compact(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_GC_COMPACT, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let sender = msg.sender as usize;
    let out = unsafe { &mut *REPLY.0.get() };
    *out = Message::new();
    match repo.gc_and_compact() {
        Ok(stats) => {
            let active_arena = repo.backend().root_header().arena_id as u32;
            let info = GcCompactInfo {
                reclaimed_objects: stats.reclaimed_objects.min(u32::MAX as usize) as u32,
                reclaimed_bytes: stats.reclaimed_bytes.min(u32::MAX as u64) as u32,
                sectors_before: stats.sectors_before.min(u32::MAX as u64) as u32,
                sectors_after: stats.sectors_after.min(u32::MAX as u64) as u32,
                live_objects: stats.live_objects.min(u32::MAX as usize) as u32,
                active_arena,
            };
            encode_gc_compact_reply(&mut out.payload, CMD_GC_COMPACT, ERR_SUCCESS, Some(&info));
        }
        Err(e) => {
            encode_gc_compact_reply(&mut out.payload, CMD_GC_COMPACT, lore_err_to_code(&e), None);
        }
    }
    let _ = syscall::ipc_send(sender, out);
}

fn handle_volume_usage(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_VOLUME_USAGE, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let _ = repo.sync_volume_capacity();
    let usage = repo.volume_usage();
    let info = VolumeUsageInfo {
        used_sectors: usage.used_sectors.min(u32::MAX as u64) as u32,
        arena_sectors: usage.arena_sectors.min(u32::MAX as u64) as u32,
        total_sectors: usage.total_sectors.min(u32::MAX as u64) as u32,
        live_objects: usage.live_objects.min(u32::MAX as usize) as u32,
        total_objects: usage.total_objects.min(u32::MAX as usize) as u32,
        active_arena: usage.active_arena as u32,
    };
    let sender = msg.sender as usize;
    let out = unsafe { &mut *REPLY.0.get() };
    *out = Message::new();
    encode_volume_usage_reply(&mut out.payload, CMD_VOLUME_USAGE, ERR_SUCCESS, Some(&info));
    let _ = syscall::ipc_send(sender, out);
}

pub(crate) fn persisted_to_dyn_meta(p: &PersistedDynPackage) -> Option<DynPkgMeta> {
    let carrier = match p.carrier {
        1 => Carrier::Elf,
        2 => Carrier::Wasm,
        _ => return None,
    };
    let mut m = DynPkgMeta::EMPTY;
    m.active = true;
    m.slot_offset = p.slot_offset;
    m.carrier = carrier;
    m.p_count = p.p_count;
    m.d_count = p.d_count;
    m.source_len = p.source.len() as u8;
    m.name_len = p.name.len() as u8;
    m.version_len = p.version.len() as u8;
    m.flags = p.flags;
    m.caps = p.caps;
    m.tenant_mask = p.tenant_mask;
    m.payload_len = p.payload_len;
    m.p_keys = p.p_keys;
    m.d_keys = p.d_keys;
    m.payload_rev = *p.payload_rev.as_bytes();
    m.digest = p.digest;
    m.revision = p.pkg_rev;
    m.source[..p.source.len()].copy_from_slice(p.source.as_bytes());
    m.name[..p.name.len()].copy_from_slice(p.name.as_bytes());
    m.version[..p.version.len()].copy_from_slice(p.version.as_bytes());
    Some(m)
}

pub(crate) fn dyn_table_from_repo(repo: &StoreRepo) -> DynPkgTable {
    let mut table = DynPkgTable::EMPTY;
    for p in repo.dyn_packages() {
        if let Some(meta) = persisted_to_dyn_meta(p) {
            table.insert(meta);
        }
    }
    table
}

fn handle_put_raw_chunk(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != VFS_PID {
        reply(CMD_PUT_RAW_CHUNK, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    let max_cluster = oci_erofs::MAX_PCLUSTER_BLKS * oci_erofs::EROFS_BLKSIZ;
    if len == 0 || len > max_cluster || !check_window(io_off, len.max(32)) {
        reply(CMD_PUT_RAW_CHUNK, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_PUT_RAW_CHUNK, code, 0, 0);
        return;
    }
    let data = unsafe { core::slice::from_raw_parts((SCRATCH_VA + io_off) as *const u8, len) };
    let res = repo.put_raw_chunk(data);
    match res {
        Ok((hash, inserted_new)) => {
            unsafe {
                core::ptr::copy_nonoverlapping(
                    hash.as_bytes().as_ptr(),
                    (SCRATCH_VA + io_off) as *mut u8,
                    32,
                );
            }
            syscall::unmap_block(own_pid(msg), SCRATCH_VA);
            reply(CMD_PUT_RAW_CHUNK, ERR_SUCCESS, u64::from(inserted_new), 0);
        }
        Err(e) => {
            syscall::unmap_block(own_pid(msg), SCRATCH_VA);
            reply(CMD_PUT_RAW_CHUNK, lore_err_to_code(&e), 0, 0);
        }
    }
}

fn handle_get_raw_chunk(repo: &StoreRepo, msg: &Message) {
    let requester = msg.sender as usize;
    let cap_err = pm_cap_query(requester, CAP_STORE_READ);
    if cap_err != shared::Error::Success as u32 {
        let code = if cap_err == shared::Error::CapExpired as u32 {
            ERR_CAP_EXPIRED
        } else {
            ERR_CAP_DENIED
        };
        reply(CMD_GET_RAW_CHUNK, code, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let caller_max = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    if !check_window(io_off, 32) {
        reply(CMD_GET_RAW_CHUNK, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_R) {
        reply(CMD_GET_RAW_CHUNK, code, 0, 0);
        return;
    }
    let mut hash_raw = [0u8; 32];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (SCRATCH_VA + io_off) as *const u8,
            hash_raw.as_mut_ptr(),
            32,
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    let bytes = match repo.get_raw_chunk(&Hash::from(hash_raw)) {
        Ok(b) => b,
        Err(e) => {
            reply(CMD_GET_RAW_CHUNK, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    let max_cluster = oci_erofs::MAX_PCLUSTER_BLKS * oci_erofs::EROFS_BLKSIZ;
    if bytes.len() > max_cluster
        || (caller_max != 0 && bytes.len() > caller_max)
        || !check_window(io_off, bytes.len())
    {
        reply(CMD_GET_RAW_CHUNK, ERR_NO_SPACE, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_GET_RAW_CHUNK, code, 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            (SCRATCH_VA + io_off) as *mut u8,
            bytes.len(),
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(CMD_GET_RAW_CHUNK, ERR_SUCCESS, bytes.len() as u64, 0);
}

fn handle_dyn_pkg_install(repo: &mut StoreRepo, msg: &Message) {
    if !matches!(msg.sender as usize, ASM_PID | PM_PID) {
        reply(CMD_DYN_PKG_INSTALL, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let total_len = u32::from_le_bytes(msg.payload[12..16].try_into().unwrap()) as usize;
    let io_off = payload_io_off(msg);
    if total_len <= DYN_PKG_INSTALL_HDR_LEN
        || total_len > DYN_PKG_INSTALL_HDR_LEN + IMAGE_CAP
        || !check_window(io_off, total_len)
    {
        reply(CMD_DYN_PKG_INSTALL, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(code) = mm_map(msg, hpa, SCRATCH_VA, PERM_RW) {
        reply(CMD_DYN_PKG_INSTALL, code, 0, 0);
        return;
    }
    let raw = unsafe { core::slice::from_raw_parts((SCRATCH_VA + io_off) as *const u8, total_len) };
    let Some(hdr) = DynPkgInstallHeader::decode(&raw[..DYN_PKG_INSTALL_HDR_LEN]) else {
        syscall::unmap_block(own_pid(msg), SCRATCH_VA);
        reply(CMD_DYN_PKG_INSTALL, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let payload = &raw[DYN_PKG_INSTALL_HDR_LEN..];
    if payload.is_empty() || payload.len() != hdr.payload_len as usize || payload.len() > IMAGE_CAP {
        syscall::unmap_block(own_pid(msg), SCRATCH_VA);
        reply(CMD_DYN_PKG_INSTALL, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let carrier = match detect_format("", payload) {
        BinaryFormat::Elf64 if ElfPlan::parse(payload, PIE_DEFAULT_BASE).is_ok() => Carrier::Elf,
        BinaryFormat::Wasm
            if payload.len() <= EXEC_MODULE_MAX && sos_services::wasm::parse(payload).is_ok() =>
        {
            Carrier::Wasm
        }
        _ => {
            syscall::unmap_block(own_pid(msg), SCRATCH_VA);
            reply(CMD_DYN_PKG_INSTALL, ERR_INVALID_ARG, 0, 0);
            return;
        }
    };
    let (Some(src_s), Some(name_s), Some(ver_s)) = (
        hdr.source_str(),
        hdr.name_str(),
        hdr.version_str(),
    ) else {
        syscall::unmap_block(own_pid(msg), SCRATCH_VA);
        reply(CMD_DYN_PKG_INSTALL, ERR_INVALID_ARG, 0, 0);
        return;
    };

    let unified = UnifiedCatalog::new(boot_catalog(), dyn_table_from_repo(repo));
    if unified.find_version(src_s, name_s, ver_s).is_some() {
        syscall::unmap_block(own_pid(msg), SCRATCH_VA);
        reply(CMD_DYN_PKG_INSTALL, ERR_BRANCH_EXISTS, 0, 0);
        return;
    }
    let Some(slot_off) = (0..MAX_DYN_PACKAGES)
        .find(|&i| (unified.dyn_table().active_bitmap & (1u16 << i)) == 0)
    else {
        syscall::unmap_block(own_pid(msg), SCRATCH_VA);
        reply(CMD_DYN_PKG_INSTALL, ERR_NO_SPACE, 0, 0);
        return;
    };

    let payload_rev = match repo.put_detached(payload) {
        Ok(r) => r,
        Err(e) => {
            syscall::unmap_block(own_pid(msg), SCRATCH_VA);
            reply(CMD_DYN_PKG_INSTALL, lore_err_to_code(&e), 0, 0);
            return;
        }
    };
    let digest = compute_content_digest(payload);
    let payload_len = payload.len() as u32;
    if !valid_dyn_pkg_flags(hdr.flags) {
        syscall::unmap_block(own_pid(msg), SCRATCH_VA);
        reply(CMD_DYN_PKG_INSTALL, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut meta = DynPkgMeta {
        active: true,
        slot_offset: slot_off as u8,
        carrier,
        p_count: hdr.p_count,
        d_count: hdr.d_count,
        source_len: hdr.source_len,
        name_len: hdr.name_len,
        version_len: hdr.version_len,
        flags: hdr.flags,
        caps: hdr.caps,
        tenant_mask: hdr.tenant_mask,
        payload_len,
        p_keys: hdr.p_keys,
        d_keys: hdr.d_keys,
        payload_rev: *payload_rev.as_bytes(),
        digest,
        revision: [0; 32],
        source: hdr.source,
        name: hdr.name,
        version: hdr.version,
    };
    meta.revision = compute_dyn_pkg_revision(&meta);

    let persisted = PersistedDynPackage {
        slot_offset: slot_off as u8,
        carrier: carrier as u8,
        p_count: hdr.p_count,
        d_count: hdr.d_count,
        flags: hdr.flags,
        caps: hdr.caps,
        tenant_mask: hdr.tenant_mask,
        payload_len,
        p_keys: hdr.p_keys,
        d_keys: hdr.d_keys,
        payload_rev,
        digest,
        pkg_rev: meta.revision,
        source: alloc::string::String::from(src_s),
        name: alloc::string::String::from(name_s),
        version: alloc::string::String::from(ver_s),
    };
    let mut list = repo.dyn_packages().to_vec();
    list.push(persisted);
    if let Err(e) = repo.save_dyn_packages(&list) {
        syscall::unmap_block(own_pid(msg), SCRATCH_VA);
        reply(CMD_DYN_PKG_INSTALL, lore_err_to_code(&e), 0, 0);
        return;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            meta.revision.as_ptr(),
            (SCRATCH_VA + io_off) as *mut u8,
            32,
        );
    }
    syscall::unmap_block(own_pid(msg), SCRATCH_VA);
    reply(
        CMD_DYN_PKG_INSTALL,
        ERR_SUCCESS,
        (DYN_PKG_SLOT_BASE + slot_off) as u64,
        u64::from(payload_len),
    );
}

fn handle_dyn_pkg_remove(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != ASM_PID {
        reply(CMD_DYN_PKG_REMOVE, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let slot_off = msg.payload[1];
    if usize::from(slot_off) >= MAX_DYN_PACKAGES {
        reply(CMD_DYN_PKG_REMOVE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut list = repo.dyn_packages().to_vec();
    let Some(idx) = list.iter().position(|p| p.slot_offset == slot_off) else {
        reply(CMD_DYN_PKG_REMOVE, ERR_OBJECT_NOT_FOUND, 0, 0);
        return;
    };
    list.remove(idx);
    match repo.save_dyn_packages(&list) {
        Ok(()) => reply(
            CMD_DYN_PKG_REMOVE,
            ERR_SUCCESS,
            (DYN_PKG_SLOT_BASE + usize::from(slot_off)) as u64,
            0,
        ),
        Err(e) => reply(CMD_DYN_PKG_REMOVE, lore_err_to_code(&e), 0, 0),
    }
}

fn handle_dyn_pkg_query(repo: &StoreRepo, msg: &Message) {
    let sender = msg.sender as usize;
    if !matches!(sender, PM_PID | IP_PID | VFS_PID | ASM_PID) {
        reply(CMD_DYN_PKG_QUERY, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let op = msg.payload[1];
    if op == 0xFF {
        let mut bitmap = 0u16;
        for p in repo.dyn_packages() {
            if usize::from(p.slot_offset) < MAX_DYN_PACKAGES {
                bitmap |= 1u16 << p.slot_offset;
            }
        }
        reply(
            CMD_DYN_PKG_QUERY,
            ERR_SUCCESS,
            u64::from(bitmap),
            repo.dyn_packages().len() as u64,
        );
        return;
    }
    let slot_off = op;
    let part = msg.payload[2] as usize;
    if usize::from(slot_off) >= MAX_DYN_PACKAGES || part >= DYN_PKG_META_PARTS {
        reply(CMD_DYN_PKG_QUERY, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let Some(persisted) = repo.dyn_packages().iter().find(|p| p.slot_offset == slot_off) else {
        reply(CMD_DYN_PKG_QUERY, ERR_OBJECT_NOT_FOUND, 0, 0);
        return;
    };
    let Some(meta) = persisted_to_dyn_meta(persisted) else {
        reply(CMD_DYN_PKG_QUERY, ERR_MALFORMED_OBJECT, 0, 0);
        return;
    };
    let wire = meta.encode_wire();
    let out = unsafe { &mut *REPLY.0.get() };
    *out = Message::new();
    out.payload[0] = CMD_DYN_PKG_QUERY;
    out.payload[4..8].copy_from_slice(&ERR_SUCCESS.to_le_bytes());
    out.payload[8..32].copy_from_slice(&wire[part * 24..(part + 1) * 24]);
    let _ = syscall::ipc_send(sender, out);
}

fn handle_dyn_pkg_set_flags(repo: &mut StoreRepo, msg: &Message) {
    if msg.sender as usize != ASM_PID {
        reply(CMD_DYN_PKG_SET_FLAGS, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let slot_off = msg.payload[1];
    let new_flags = msg.payload[2];
    if usize::from(slot_off) >= MAX_DYN_PACKAGES || !valid_dyn_pkg_flags(new_flags) {
        reply(CMD_DYN_PKG_SET_FLAGS, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut list = repo.dyn_packages().to_vec();
    let Some(entry) = list.iter_mut().find(|p| p.slot_offset == slot_off) else {
        reply(CMD_DYN_PKG_SET_FLAGS, ERR_OBJECT_NOT_FOUND, 0, 0);
        return;
    };
    entry.flags = new_flags;
    match repo.save_dyn_packages(&list) {
        Ok(()) => reply(
            CMD_DYN_PKG_SET_FLAGS,
            ERR_SUCCESS,
            (DYN_PKG_SLOT_BASE + usize::from(slot_off)) as u64,
            u64::from(new_flags),
        ),
        Err(e) => reply(CMD_DYN_PKG_SET_FLAGS, lore_err_to_code(&e), 0, 0),
    }
}

fn pm_cap_query(requester: usize, cap: u32) -> u32 {
    if requester == PM_PID {
        return shared::Error::Success as u32;
    }
    let mut req = Message::new();
    encode_scoped_query_req(
        &mut req.payload,
        requester as u16,
        cap,
        &QueryScope::ServiceTag(NAME_STOR.to_le_bytes()),
    );
    if syscall::ipc_send(PM_PID, &req) != Error::Success {
        return shared::Error::CapDenied as u32;
    }
    let reply = wait_reply(PM_PID, CMD_CAP_QUERY_SCOPED);
    match decode_scoped_query_reply(&reply.payload) {
        Ok(_) => shared::Error::Success as u32,
        Err(err) => err as u32,
    }
}

fn mm_map(msg: &Message, hpa: usize, va: usize, perm: usize) -> Result<(), u32> {
    let sender = msg.sender as usize;
    // `VFS_PID` 现统一使用自有 `vfs_pool_hpa()` 独立 DMA 窗口，直接以真实 owner 验权，零代理绕过。
    let expected_owner = if hpa != 0 && sender == ASM_PID {
        MM_MAP_OWNER_VERIFIED_PROXY
    } else {
        sender as u32
    };
    let mut req = Message::new();
    req.payload[0] = CMD_MAP;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..20].copy_from_slice(&(va as u64).to_le_bytes());
    req.payload[20..28].copy_from_slice(&(perm as u64).to_le_bytes());
    req.payload[28..32].copy_from_slice(&expected_owner.to_le_bytes());
    if syscall::ipc_send(MM_PID, &req) != Error::Success {
        return Err(ERR_INVALID_ARG);
    }
    let reply = wait_reply(MM_PID, CMD_MAP);
    let code = u32::from_le_bytes(reply.payload[4..8].try_into().unwrap());
    if code == 0 {
        Ok(())
    } else if code == Error::CapDenied as u32 || code == Error::CapExpired as u32 {
        Err(ERR_CAP_DENIED)
    } else {
        Err(ERR_INVALID_ARG)
    }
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
        LoreError::InvalidArg(_) => ERR_INVALID_ARG,
        LoreError::Backend(BackendError::NoSpace) => ERR_NO_SPACE,
        LoreError::Backend(_) => ERR_BACKEND,
    }
}

fn inline_branch_name(msg: &Message, off: usize, max_len: usize) -> Option<alloc::string::String> {
    let len = msg.payload[1] as usize;
    if len == 0 {
        let tag: [u8; 4] = msg.payload[off..off + 4].try_into().ok()?;
        let s = branch_name(tag);
        return (!s.is_empty()).then_some(s);
    }
    if len > max_len || off + len > 32 {
        return None;
    }
    core::str::from_utf8(&msg.payload[off..off + len])
        .ok()
        .map(alloc::string::String::from)
}

fn strict_inline_name(msg: &Message, off: usize, max_len: usize) -> Option<&str> {
    let len = msg.payload[1] as usize;
    if len == 0 || len > max_len || off + len > 32 {
        return None;
    }
    core::str::from_utf8(&msg.payload[off..off + len]).ok()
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
