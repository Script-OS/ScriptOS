//! `service-vfs` —— Decoupled 5-Object Virtual File System Service (PID 6, 4 KiB W^X PIE).
//!
//! Architecture (Linux-inspired 5-object user-space VFS):
//! - **VFS Core (`crates/fs::vfs`)**: `FileSystem` (`SuperBlock` + `StatFs`), `MountNamespace` &
//!   `SubtreeFs` bind-mounts, `Dentry`, `Inode`, and stateful `OpenFile` + per-process `FdTable`.
//! - **Unified Filesystem Drivers (`bin/vfs/`)**:
//!   - `LoreFs` (`vfs/lore_fs.rs`): CoW versioned CAS storage + `WorkspaceOverlay` (`/` or `/data` + `/safe/<pkg>`).
//!   - `LoreBranchViewFs` (`vfs/branch_fs.rs`): Read-only branch snapshots (`/trash` & `/shadow`).
//!   - `RamFs` (`fs::fs_impls::ramfs`): Fragmentation-free byte-accounted volatile arenas (`/tmp` & `/tmp/<pkg>`).
//!   - `FatFs` (`vfs/fat_blk.rs` + `fs::fs_impls::fatfs`): External FAT16/FAT32 volume (`/mnt/disk`).
//!   - `ImageFs` / `AppFs` / `DepsFs` (`vfs/images.rs`): `/bin` (`ActionView`), `/pkg`, `/app`, `/deps`.
//! - **Independent Store DMA Data Plane (`vfs/store_ipc.rs`)**: Uses `service-vfs`'s own 768 KiB
//!   `HEAP_ARENA_VA` window (`0` client `.text` borrowing, up to 512 KiB single-file LoreFS support).
//! - **Lore Control Plane (`vfs/lorectl.rs`)**: Cleanly isolated snapshot/branch/archive/sync/env management.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use core::cell::{RefCell, UnsafeCell};
use core::panic::PanicInfo;

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[export_name = "_start"]
pub extern "C" fn __service_entry() -> ! {
    rust_main()
}

#[path = "vfs/branch_fs.rs"]
mod branch_fs;
#[path = "vfs/fat_blk.rs"]
mod fat_blk;
#[path = "vfs/images.rs"]
mod images;
#[path = "vfs/ipc.rs"]
mod ipc;
#[path = "vfs/lore_fs.rs"]
mod lore_fs;
#[path = "vfs/lorectl.rs"]
mod lorectl;
#[path = "vfs/spaces.rs"]
mod spaces;
#[path = "vfs/store_ipc.rs"]
mod store_ipc;

use branch_fs::LoreBranchViewFs;
use fat_blk::ensure_fat_fs;
use fs::fs_impls::ramfs::RamFs;
use fs::vfs::{
    format_dirent, FdTable, FsRef, MountNamespace, NodeKind, OpenFlags, SeekWhence, VfsError,
};
use images::{AppFs, DepsFs, ImageFs};
use ipc::{
    block_read, block_write, handle_mounts, mm_map_client, own_pid, payload_i64, payload_u32,
    payload_u64, pm_cap_query, pop_pending_proc_exit, recv_msg_mut, register_as_provider, reply,
    reply_mtime, reply_to, shutdown_flow, vfs_err_code,
};
use lore_fs::{ensure_overlay, LoreFs};
use lorectl::{dispatch_lorectl, is_lorectl_cmd};
use lore_store::{SHADOW_PREFIX, TRASH_PREFIX};
use shared::{Error, Message};
use sos_services::bump::BumpAllocator;
use sos_services::cap_protocol::{CAP_FS_READ, CAP_FS_WRITE, CAP_SAFE_ACCESS};
use sos_services::clean;
use sos_services::console::{audit_dec, audit_str, klog as putstr, klog_dec as putdec};
use sos_services::grant::QueryScope;
use sos_services::pm_protocol::{CMD_INJECT_FAULT, PM_PID};
use sos_services::store_protocol::ASM_PID;
use sos_services::syscall;
use sos_services::vfs_protocol::{
    read_buffer_len, VfsStatFsWire, CMD_ARCHIVE_EXPORT, CMD_ARCHIVE_IMPORT, CMD_CLOSE,
    CMD_COMMIT_OVERLAY, CMD_DISCARD_OVERLAY, CMD_DROP_SHADOW, CMD_FD_READ, CMD_FD_SEEK,
    CMD_FD_STAT, CMD_FD_TRUNCATE, CMD_FD_WRITE, CMD_FORK_CHILD, CMD_GC_COMPACT, CMD_GET_SYNC_CLASS,
    CMD_HANDOFF_FILE, CMD_INIT_TEMPLATE, CMD_LIST_BRANCHES, CMD_LIST_MOUNTS,
    CMD_LIST_SYNC_MARKERS, CMD_LS, CMD_MERGE_BRANCH, CMD_MKDIR, CMD_MOUNT, CMD_MOUNTS,
    CMD_OCI_CAT, CMD_OCI_INGEST, CMD_OCI_INSPECT, CMD_OPEN, CMD_OVERLAY_STATUS, CMD_PROC_EXIT,
    CMD_PURGE_TRASH, CMD_READ, CMD_RENAME, CMD_RESTORE_TRASH, CMD_RM, CMD_RMDIR, CMD_ROLLBACK,
    CMD_SET_SYNC_CLASS, CMD_SHUTDOWN, CMD_SNAPSHOT, CMD_STAT, CMD_STATFS, CMD_SYNC_ADV_BUILD,
    CMD_SYNC_APPLY_RAW_DELTA, CMD_SYNC_DELTA_FROM_WANT, CMD_SYNC_EXPORT_DELTA,
    CMD_SYNC_IMPORT_DELTA, CMD_SYNC_WANT_BUILD, CMD_TRASH_BRANCH, CMD_TRUNCATE, CMD_UMOUNT,
    CMD_UNLINK, CMD_VOLUME_USAGE, CMD_WRITE, CMD_WS_ENV_COMMIT, CMD_WS_ENV_LOAD, DATA_OFF,
    ERR_BADPATH, ERR_CAP_DENIED, ERR_INVALID_ARG, ERR_NAMETOOLONG, ERR_NOENT, ERR_NOSPC,
    ERR_NOTDIR, ERR_SUCCESS, FS_CONTENT_MAX, GO_MAGIC, MOUNT_OPT_BIND, MOUNT_OPT_DISK,
    MOUNT_OPT_RDONLY, NAME_VFS, PATH2_OFF, PATH_OFF, READ_FOR_PID_OFF, SCRATCH_VA,
    STATFS_WIRE_LEN, VFS_PID, WRITE_APPEND,
};
use spaces::{
    build_principal_namespace, is_forbidden_bind_source, safe_lease_scope, DynamicMountTable,
    NamespaceInputs, PackageOwner, PackageTemps,
};

#[global_allocator]
static ALLOC: BumpAllocator = BumpAllocator::new();

struct TempsCell(RefCell<PackageTemps>);
unsafe impl Sync for TempsCell {}
static PACKAGE_TEMPS: TempsCell = TempsCell(RefCell::new(PackageTemps::new()));

struct FdTableCell(UnsafeCell<FdTable>);
unsafe impl Sync for FdTableCell {}
static FD_TABLE: FdTableCell = FdTableCell(UnsafeCell::new(FdTable::new()));

struct DynMountsCell(UnsafeCell<DynamicMountTable>);
unsafe impl Sync for DynMountsCell {}
static DYN_MOUNTS: DynMountsCell = DynMountsCell(UnsafeCell::new(DynamicMountTable::new()));

#[inline]
fn fds_mut() -> &'static mut FdTable {
    unsafe { &mut *FD_TABLE.0.get() }
}

#[inline]
fn dyn_mounts() -> &'static DynamicMountTable {
    unsafe { &*DYN_MOUNTS.0.get() }
}

#[inline]
fn dyn_mounts_mut() -> &'static mut DynamicMountTable {
    unsafe { &mut *DYN_MOUNTS.0.get() }
}

fn handle_proc_exit(sender: usize, exited_pid: usize, released_pkg_id: u32, send_ack: bool) {
    if sender != PM_PID {
        if send_ack {
            reply_to(sender, CMD_PROC_EXIT, ERR_CAP_DENIED, 0, 0, 0);
        }
        return;
    }
    let closed_fds = fds_mut().close_pid(exited_pid);
    let _ = closed_fds;
    if released_pkg_id != 0 {
        let _ = PACKAGE_TEMPS.0.borrow_mut().release(released_pkg_id);
    }
    if send_ack {
        reply_to(PM_PID, CMD_PROC_EXIT, ERR_SUCCESS, 0, 0, 0);
    }
}

#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !clean() {
        putstr("[sos-services] service-vfs: boot decoupled 5-object VFS server\n");
    }
    loop {
        let msg = recv_msg_mut();
        let err = syscall::ipc_recv(msg);
        let magic = unsafe { core::ptr::read_volatile(msg.payload.as_ptr() as *const u32) };
        if err == Error::Success && magic == GO_MAGIC {
            break;
        }
    }
    assert!(
        sos_services::bump::ensure_arena_block() != 0,
        "vfs heap arena alloc failed"
    );
    // Eagerly bootstrap LoreFs using VFS's independent 768 KiB Store DMA window!
    if let Err(e) = ensure_overlay() {
        putstr("[service-vfs] initial LoreFs mount deferred/warn: ");
        putstr(&alloc::format!("{e}\n"));
    }
    putstr("[service-vfs] ready (mounts: /, /tmp, /mnt, /app, /deps, /bin, /pkg, /trash, /shadow)\n");
    let workspace_tmp: FsRef = Rc::new(RamFs::new());
    register_as_provider();
    sos_services::schema::publish_schema(NAME_VFS, VFS_PID, sos_services::schema::VFS_OPS);

    loop {
        while let Some((exited_pid, pkg_id)) = pop_pending_proc_exit() {
            handle_proc_exit(PM_PID, exited_pid, pkg_id, true);
        }
        let msg = {
            let recv = recv_msg_mut();
            let err = syscall::ipc_recv(recv);
            if err != Error::Success {
                continue;
            }
            let mut owned = Message::new();
            owned.sender = unsafe { core::ptr::read_volatile(&recv.sender as *const u32) };
            owned.recver = unsafe { core::ptr::read_volatile(&recv.recver as *const u32) };
            for i in 0..32 {
                owned.payload[i] =
                    unsafe { core::ptr::read_volatile(recv.payload.as_ptr().add(i)) };
            }
            owned
        };
        let cmd = msg.payload[0];
        match cmd {
            CMD_INJECT_FAULT if msg.sender as usize == PM_PID => unsafe {
                let _ = core::ptr::read_volatile(shared::USER_STACK_GUARD_VA as *const u8);
            },
            CMD_MOUNTS => handle_mounts(),
            CMD_PROC_EXIT => handle_proc_exit(
                msg.sender as usize,
                payload_u32(&msg, 4) as usize,
                payload_u32(&msg, 8),
                true,
            ),
            CMD_CLOSE | CMD_FD_SEEK | CMD_FD_STAT | CMD_FD_TRUNCATE => {
                handle_fd_inline(cmd, &msg);
            }
            CMD_FD_READ | CMD_FD_WRITE => {
                handle_fd_io(cmd, &msg);
            }
            CMD_RENAME => {
                handle_rename(&msg, &workspace_tmp);
            }
            CMD_LS
            | CMD_STAT
            | CMD_READ
            | CMD_WRITE
            | CMD_MKDIR
            | CMD_RM
            | CMD_RMDIR
            | CMD_UNLINK
            | CMD_TRUNCATE
            | CMD_STATFS
            | CMD_OPEN
            | CMD_SNAPSHOT
            | CMD_ROLLBACK
            | CMD_COMMIT_OVERLAY
            | CMD_DISCARD_OVERLAY
            | CMD_MERGE_BRANCH
            | CMD_OVERLAY_STATUS
            | CMD_LIST_BRANCHES
            | CMD_INIT_TEMPLATE
            | CMD_FORK_CHILD
            | CMD_HANDOFF_FILE
            | CMD_TRASH_BRANCH
            | CMD_RESTORE_TRASH
            | CMD_PURGE_TRASH
            | CMD_SET_SYNC_CLASS
            | CMD_GET_SYNC_CLASS
            | CMD_LIST_SYNC_MARKERS
            | CMD_ARCHIVE_EXPORT
            | CMD_ARCHIVE_IMPORT
            | CMD_SYNC_EXPORT_DELTA
            | CMD_SYNC_IMPORT_DELTA
            | CMD_DROP_SHADOW
            | CMD_SYNC_ADV_BUILD
            | CMD_SYNC_WANT_BUILD
            | CMD_SYNC_DELTA_FROM_WANT
            | CMD_SYNC_APPLY_RAW_DELTA
            | CMD_GC_COMPACT
            | CMD_VOLUME_USAGE
            | CMD_WS_ENV_LOAD
            | CMD_WS_ENV_COMMIT
            | CMD_OCI_INGEST
            | CMD_OCI_INSPECT
            | CMD_OCI_CAT
            | CMD_MOUNT
            | CMD_UMOUNT
            | CMD_LIST_MOUNTS => {
                handle_path_or_lorectl(cmd, &msg, &workspace_tmp);
            }
            CMD_SHUTDOWN => {
                if msg.sender as usize != PM_PID {
                    reply(CMD_SHUTDOWN, ERR_CAP_DENIED, 0, 0);
                    continue;
                }
                let closed = fds_mut().close_all();
                let unmounted = dyn_mounts_mut().unmount_all_for_shutdown();
                putstr("[service-vfs] graceful poweroff: closed_fds=");
                putdec(closed);
                putstr(" unmounted=");
                putdec(unmounted);
                putstr("\n");
                shutdown_flow();
            }
            other => {
                putstr("[sos-services] service-vfs: unknown command ");
                putdec(other as usize);
                putstr(" — ignored\n");
            }
        }
    }
}

fn check_safe_lease(requester: usize, abs_path: &str) -> bool {
    let Some(scope) = safe_lease_scope(abs_path) else {
        return true;
    };
    if requester == PM_PID {
        return true;
    }
    let ok = pm_cap_query(
        requester,
        CAP_SAFE_ACCESS,
        QueryScope::path_from_raw(scope.as_bytes()),
    )
    .0 == Error::Success as u32;
    if !ok {
        putstr("[sos-services] service-vfs: /safe CapDenied: pid ");
        putdec(requester);
        putstr(" lacks timeboxed CAP_SAFE_ACCESS\n");
    }
    ok
}

fn make_namespace_for(
    package_id: u32,
    pkg_slot_plus_1: u8,
    pkg_realm: u8,
    workspace_tmp: &FsRef,
) -> Result<MountNamespace, u32> {
    let unified_opt = if package_id != 0 {
        Some(store_ipc::query_unified_catalog())
    } else {
        None
    };
    let owner = if package_id == 0 {
        None
    } else {
        let Some(pkg) = unified_opt
            .as_ref()
            .and_then(|c| c.get(package_id as usize - 1))
        else {
            return Err(ERR_CAP_DENIED);
        };
        Some(PackageOwner {
            source: pkg.source,
            name: pkg.name,
        })
    };
    let package_tmp = if package_id != 0 {
        Some(
            Rc::new(
                PACKAGE_TEMPS
                    .0
                    .borrow_mut()
                    .mount(package_id)
                    .ok_or(ERR_CAP_DENIED)?,
            ) as FsRef,
        )
    } else {
        None
    };
    let fat_fs = ensure_fat_fs().unwrap_or(None);
    build_principal_namespace(NamespaceInputs {
        owner,
        lore_fs: Rc::new(LoreFs),
        workspace_tmp: workspace_tmp.clone(),
        package_tmp,
        bin_fs: Rc::new(ImageFs::System),
        pkg_fs: Rc::new(ImageFs::Packages),
        app_fs: Rc::new(AppFs {
            slot_plus_1: pkg_slot_plus_1,
            realm: pkg_realm,
        }),
        deps_fs: Rc::new(DepsFs {
            slot_plus_1: pkg_slot_plus_1,
            realm: pkg_realm,
        }),
        fat_fs,
        trash_fs: Rc::new(LoreBranchViewFs::new(TRASH_PREFIX, 0x6_0000)),
        shadow_fs: Rc::new(LoreBranchViewFs::new(SHADOW_PREFIX, 0x7_0000)),
        dyn_mounts: Some(dyn_mounts()),
    })
    .map_err(|e| vfs_err_code(&e))
}

/// Handle pure inline FD commands (`CMD_CLOSE`, `CMD_FD_SEEK`, `CMD_FD_STAT`, `CMD_FD_TRUNCATE`)
/// without needing to map the caller's 2 MiB `BlockLease`!
fn handle_fd_inline(cmd: u8, msg: &Message) {
    let sender = msg.sender as usize;
    let fd = payload_u32(msg, 12);
    if cmd == CMD_CLOSE {
        match fds_mut().close(sender, fd) {
            Ok(()) => reply(CMD_CLOSE, ERR_SUCCESS, 0, 0),
            Err(e) => reply(CMD_CLOSE, vfs_err_code(&e), 0, 0),
        }
        return;
    }

    // Re-validate timeboxed `/safe` lease on active `/safe`-scoped file descriptors!
    let safe_path = match fds_mut().get(sender, fd) {
        Ok(of) if of.is_safe_scoped() => Some(String::from(of.abs_path())),
        Ok(_) => None,
        Err(e) => {
            reply(cmd, vfs_err_code(&e), 0, 0);
            return;
        }
    };
    if let Some(ref p) = safe_path {
        if !check_safe_lease(sender, p) {
            reply(cmd, ERR_CAP_DENIED, 0, 0);
            return;
        }
    }

    let of = match fds_mut().get_mut(sender, fd) {
        Ok(f) => f,
        Err(e) => {
            reply(cmd, vfs_err_code(&e), 0, 0);
            return;
        }
    };
    match cmd {
        CMD_FD_SEEK => {
            let delta = payload_i64(msg, 16);
            let Some(whence) = SeekWhence::from_u32(payload_u32(msg, 24)) else {
                reply(CMD_FD_SEEK, ERR_INVALID_ARG, 0, 0);
                return;
            };
            match of.seek(delta, whence) {
                Ok(off) => reply(CMD_FD_SEEK, ERR_SUCCESS, off, 0),
                Err(e) => reply(CMD_FD_SEEK, vfs_err_code(&e), 0, 0),
            }
        }
        CMD_FD_STAT => match of.stat() {
            Ok(meta) => {
                let kind = meta.kind as u64;
                let size = if meta.kind == NodeKind::Dir {
                    0
                } else {
                    meta.size
                };
                reply_mtime(CMD_FD_STAT, ERR_SUCCESS, kind, size, meta.mtime);
            }
            Err(e) => reply(CMD_FD_STAT, vfs_err_code(&e), 0, 0),
        },
        CMD_FD_TRUNCATE => {
            let new_size = payload_u64(msg, 16);
            match of.truncate(new_size, syscall::time()) {
                Ok(()) => reply(CMD_FD_TRUNCATE, ERR_SUCCESS, 0, 0),
                Err(e) => reply(CMD_FD_TRUNCATE, vfs_err_code(&e), 0, 0),
            }
        }
        _ => reply(cmd, ERR_INVALID_ARG, 0, 0),
    }
}

/// Handle `CMD_FD_READ` and `CMD_FD_WRITE` streaming data over the caller's `BlockLease`.
fn handle_fd_io(cmd: u8, msg: &Message) {
    let sender = msg.sender as usize;
    let hpa = payload_u64(msg, 4) as usize;
    let fd = payload_u32(msg, 12);
    let data_off = if hpa == 0 {
        DATA_OFF
    } else {
        payload_u32(msg, 20) as usize
    };
    let data_len = payload_u32(msg, 24) as usize;
    if data_len > FS_CONTENT_MAX
        || data_off > sos_services::store_protocol::MEGAPAGE - data_len
    {
        reply(cmd, ERR_INVALID_ARG, 0, 0);
        return;
    }

    let safe_path = match fds_mut().get(sender, fd) {
        Ok(of) if of.is_safe_scoped() => Some(String::from(of.abs_path())),
        Ok(_) => None,
        Err(e) => {
            reply(cmd, vfs_err_code(&e), 0, 0);
            return;
        }
    };
    if let Some(ref p) = safe_path {
        if !check_safe_lease(sender, p) {
            reply(cmd, ERR_CAP_DENIED, 0, 0);
            return;
        }
    }

    if let Err(map_err) = mm_map_client(hpa, sender) {
        reply(cmd, map_err, 0, 0);
        return;
    }

    if cmd == CMD_FD_READ {
        let want = if data_len == 0 { FS_CONTENT_MAX } else { data_len };
        if data_off > sos_services::store_protocol::MEGAPAGE - want {
            syscall::unmap_block(own_pid(), SCRATCH_VA);
            reply(CMD_FD_READ, ERR_INVALID_ARG, 0, 0);
            return;
        }
        let mut buf = vec![0u8; want];
        let res = fds_mut()
            .get_mut(sender, fd)
            .and_then(|of| of.read(&mut buf).map(|n| (n, of.offset())));
        match res {
            Ok((n, new_off)) => {
                if n > 0 {
                    block_write(data_off, &buf[..n]);
                }
                syscall::unmap_block(own_pid(), SCRATCH_VA);
                reply(CMD_FD_READ, ERR_SUCCESS, n as u64, new_off);
            }
            Err(e) => {
                syscall::unmap_block(own_pid(), SCRATCH_VA);
                reply(CMD_FD_READ, vfs_err_code(&e), 0, 0);
            }
        }
    } else {
        let mut incoming = vec![0u8; data_len];
        if data_len > 0 {
            block_read(data_off, &mut incoming);
        }
        syscall::unmap_block(own_pid(), SCRATCH_VA);
        let now = syscall::time();
        let res = fds_mut()
            .get_mut(sender, fd)
            .and_then(|of| of.write(&incoming, now).map(|n| (n, of.offset())));
        match res {
            Ok((n, new_off)) => reply(CMD_FD_WRITE, ERR_SUCCESS, n as u64, new_off),
            Err(e) => reply(CMD_FD_WRITE, vfs_err_code(&e), 0, 0),
        }
    }
}

/// Handle atomic `CMD_RENAME` (`src_path` -> `dst_path`), enforcing PEP scopes on both endpoints.
fn handle_rename(msg: &Message, workspace_tmp: &FsRef) {
    let sender = msg.sender as usize;
    let hpa = payload_u64(msg, 4) as usize;
    let src_len = payload_u32(msg, 16) as usize;
    let dst_len = payload_u32(msg, 24) as usize;
    let (src_off, dst_off) = if hpa == 0 {
        (PATH_OFF, PATH2_OFF)
    } else {
        (payload_u32(msg, 12) as usize, payload_u32(msg, 20) as usize)
    };
    if src_len == 0
        || dst_len == 0
        || src_len > shared::app_fs::PATH_MAX
        || dst_len > shared::app_fs::PATH_MAX
        || src_off > sos_services::store_protocol::MEGAPAGE - src_len
        || dst_off > sos_services::store_protocol::MEGAPAGE - dst_len
    {
        reply(CMD_RENAME, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(map_err) = mm_map_client(hpa, sender) {
        reply(CMD_RENAME, map_err, 0, 0);
        return;
    }
    let mut src_buf = [0u8; 129];
    let mut dst_buf = [0u8; 129];
    block_read(src_off, &mut src_buf[..src_len]);
    block_read(dst_off, &mut dst_buf[..dst_len]);
    syscall::unmap_block(own_pid(), SCRATCH_VA);

    // PEP capability checks: source requires READ + WRITE; destination requires WRITE.
    let (err_r, pkg_id, slot_plus_1, realm) = pm_cap_query(
        sender,
        CAP_FS_READ,
        QueryScope::path_from_raw(&src_buf[..src_len]),
    );
    if err_r != Error::Success as u32
        || pm_cap_query(
            sender,
            CAP_FS_WRITE,
            QueryScope::path_from_raw(&src_buf[..src_len]),
        )
        .0 != Error::Success as u32
        || pm_cap_query(
            sender,
            CAP_FS_WRITE,
            QueryScope::path_from_raw(&dst_buf[..dst_len]),
        )
        .0 != Error::Success as u32
    {
        reply(CMD_RENAME, ERR_CAP_DENIED, 0, 0);
        return;
    }

    let (Ok(src_path), Ok(dst_path)) = (
        core::str::from_utf8(&src_buf[..src_len]),
        core::str::from_utf8(&dst_buf[..dst_len]),
    ) else {
        reply(CMD_RENAME, ERR_BADPATH, 0, 0);
        return;
    };
    if !check_safe_lease(sender, src_path) || !check_safe_lease(sender, dst_path) {
        reply(CMD_RENAME, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let ns = match make_namespace_for(pkg_id, slot_plus_1, realm, workspace_tmp) {
        Ok(n) => n,
        Err(code) => {
            reply(CMD_RENAME, code, 0, 0);
            return;
        }
    };
    match ns.rename(src_path, dst_path, syscall::time()) {
        Ok(()) => reply(CMD_RENAME, ERR_SUCCESS, 0, 0),
        Err(e) => reply(CMD_RENAME, vfs_err_code(&e), 0, 0),
    }
}

fn handle_path_or_lorectl(cmd: u8, msg: &Message, workspace_tmp: &FsRef) {
    let sender = msg.sender as usize;
    let read_for = msg.payload[READ_FOR_PID_OFF] as usize;
    let requester = if matches!(sender, PM_PID | ASM_PID) && cmd == CMD_READ && read_for != 0 {
        read_for
    } else {
        sender
    };

    let hpa = payload_u64(msg, 4) as usize;
    let path_len = payload_u32(msg, 16) as usize;
    let data_len = payload_u32(msg, 24) as usize;
    let (path_off, data_off) = if hpa == 0 {
        (PATH_OFF, DATA_OFF)
    } else {
        (payload_u32(msg, 12) as usize, payload_u32(msg, 20) as usize)
    };
    if path_len > shared::app_fs::PATH_MAX
        || data_len > FS_CONTENT_MAX
        || path_off > sos_services::store_protocol::MEGAPAGE - path_len
        || data_off > sos_services::store_protocol::MEGAPAGE - data_len
    {
        putstr("[sos-services] service-vfs: request = InvalidArg (block/path/len)\n");
        reply(cmd, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let io_off = payload_u32(msg, 28);

    if let Err(map_err) = mm_map_client(hpa, sender) {
        reply(cmd, map_err, 0, 0);
        return;
    }

    let mut path_buf = [0u8; 129];
    if path_len > 0 {
        block_read(path_off, &mut path_buf[..path_len]);
    }

    // ---- Scoped PEP capability enforcement (ADR-T5) ----
    let open_flags = OpenFlags::from_bits(io_off);
    let (need_read, need_write) = match cmd {
        CMD_OPEN => (open_flags.readable(), open_flags.mutates_on_open()),
        CMD_LS
        | CMD_STAT
        | CMD_STATFS
        | CMD_READ
        | CMD_OVERLAY_STATUS
        | CMD_LIST_BRANCHES
        | CMD_GET_SYNC_CLASS
        | CMD_LIST_SYNC_MARKERS
        | CMD_SYNC_ADV_BUILD
        | CMD_SYNC_WANT_BUILD
        | CMD_SYNC_DELTA_FROM_WANT
        | CMD_VOLUME_USAGE
        | CMD_WS_ENV_LOAD
        | CMD_OCI_INSPECT
        | CMD_OCI_CAT
        | CMD_LIST_MOUNTS => (true, false),
        CMD_ARCHIVE_EXPORT
        | CMD_ARCHIVE_IMPORT
        | CMD_SYNC_EXPORT_DELTA
        | CMD_SYNC_IMPORT_DELTA => (true, true),
        _ => (false, true),
    };
    let is_path_scoped = matches!(
        cmd,
        CMD_OPEN
            | CMD_LS
            | CMD_STAT
            | CMD_STATFS
            | CMD_READ
            | CMD_WRITE
            | CMD_MKDIR
            | CMD_RM
            | CMD_RMDIR
            | CMD_UNLINK
            | CMD_TRUNCATE
            | CMD_SET_SYNC_CLASS
            | CMD_GET_SYNC_CLASS
            | CMD_OCI_INGEST
            | CMD_OCI_INSPECT
            | CMD_OCI_CAT
            | CMD_MOUNT
            | CMD_UMOUNT
    );
    let cap_scope = if is_path_scoped {
        QueryScope::path_from_raw(&path_buf[..path_len])
    } else {
        QueryScope::path_from_raw(b"/")
    };

    let primary_cap = if need_write { CAP_FS_WRITE } else { CAP_FS_READ };
    let (cap_err, package_id, pkg_slot_plus_1, pkg_realm) =
        pm_cap_query(requester, primary_cap, cap_scope);
    if cap_err != Error::Success as u32
        || (need_read
            && need_write
            && pm_cap_query(requester, CAP_FS_READ, cap_scope).0 != Error::Success as u32)
    {
        syscall::unmap_block(own_pid(), SCRATCH_VA);
        putstr("[service-vfs] ");
        putstr(if primary_cap == CAP_FS_READ {
            "read"
        } else {
            "write"
        });
        putstr(" CapDenied: pid ");
        putdec(requester);
        putstr("\n");
        reply(cmd, ERR_CAP_DENIED, 0, 0);
        return;
    }

    let Ok(path) = core::str::from_utf8(&path_buf[..path_len]) else {
        syscall::unmap_block(own_pid(), SCRATCH_VA);
        reply(cmd, ERR_BADPATH, 0, 0);
        return;
    };

    let ns = match make_namespace_for(package_id, pkg_slot_plus_1, pkg_realm, workspace_tmp) {
        Ok(n) => n,
        Err(code) => {
            syscall::unmap_block(own_pid(), SCRATCH_VA);
            reply(cmd, code, 0, 0);
            return;
        }
    };

    if matches!(cmd, CMD_MOUNT | CMD_UMOUNT | CMD_LIST_MOUNTS) {
        if package_id != 0 {
            syscall::unmap_block(own_pid(), SCRATCH_VA);
            reply(cmd, ERR_CAP_DENIED, 0, 0);
            return;
        }
        dispatch_dyn_mount_cmd(requester, cmd, path, data_off, data_len, io_off, &ns);
        syscall::unmap_block(own_pid(), SCRATCH_VA);
        return;
    }

    if is_lorectl_cmd(cmd) {
        dispatch_lorectl(
            requester,
            package_id != 0,
            cmd,
            path,
            msg.payload[2] as usize,
            data_off,
            data_len,
            io_off,
            &ns,
        );
        syscall::unmap_block(own_pid(), SCRATCH_VA);
        return;
    }

    let safe_scoped = safe_lease_scope(path).is_some();
    if safe_scoped && !check_safe_lease(requester, path) {
        syscall::unmap_block(own_pid(), SCRATCH_VA);
        reply(cmd, ERR_CAP_DENIED, 0, 0);
        return;
    }

    let now = syscall::time();
    match cmd {
        CMD_OPEN => match ns.open(path, open_flags, safe_scoped, now) {
            Ok(of) => {
                let initial_size = of.stat().map(|m| m.size).unwrap_or(0);
                match fds_mut().insert(requester, of) {
                    Ok(fd) => reply(CMD_OPEN, ERR_SUCCESS, u64::from(fd), initial_size),
                    Err(e) => reply(CMD_OPEN, vfs_err_code(&e), 0, 0),
                }
            }
            Err(e) => reply(CMD_OPEN, vfs_err_code(&e), 0, 0),
        },
        CMD_LS => match ns.readdir(path) {
            Ok(entries) => {
                let mut out = String::new();
                for e in &entries {
                    format_dirent(&e.name, e.kind, &mut out);
                }
                let bytes = out.as_bytes();
                if bytes.len() > FS_CONTENT_MAX
                    || data_off > sos_services::store_protocol::MEGAPAGE - bytes.len()
                {
                    reply(CMD_LS, ERR_NOSPC, 0, 0);
                } else {
                    if !bytes.is_empty() {
                        block_write(data_off, bytes);
                    }
                    reply(
                        CMD_LS,
                        ERR_SUCCESS,
                        bytes.len() as u64,
                        entries.len() as u64,
                    );
                }
            }
            Err(e) => reply(CMD_LS, vfs_err_code(&e), 0, 0),
        },
        CMD_STAT => match ns.stat(path) {
            Ok(meta) => {
                let kind = meta.kind as u64;
                let size = if meta.kind == NodeKind::Dir {
                    0
                } else {
                    meta.size
                };
                reply_mtime(CMD_STAT, ERR_SUCCESS, kind, size, meta.mtime);
            }
            Err(e) => reply(CMD_STAT, vfs_err_code(&e), 0, 0),
        },
        CMD_STATFS => match ns.statfs(path) {
            Ok(st) => {
                if data_off > sos_services::store_protocol::MEGAPAGE - STATFS_WIRE_LEN {
                    reply(CMD_STATFS, ERR_INVALID_ARG, 0, 0);
                } else {
                    let wire = VfsStatFsWire::from_parts(
                        st.fs_type,
                        st.bsize,
                        st.flags.bits(),
                        st.namelen,
                        st.blocks,
                        st.bfree,
                        st.bavail,
                        st.files,
                        st.ffree,
                    );
                    let mut raw = [0u8; STATFS_WIRE_LEN];
                    wire.encode(&mut raw);
                    block_write(data_off, &raw);
                    reply(CMD_STATFS, ERR_SUCCESS, st.blocks, st.bfree);
                }
            }
            Err(e) => reply(CMD_STATFS, vfs_err_code(&e), 0, 0),
        },
        CMD_READ => {
            let probe_len = read_buffer_len(io_off, data_len as u32);
            let mut hold = vec![0u8; probe_len];
            match ns.read_at(path, u64::from(io_off), &mut hold) {
                Ok(got) => {
                    if got > FS_CONTENT_MAX {
                        reply(CMD_READ, ERR_NAMETOOLONG, 0, 0);
                    } else if data_off > sos_services::store_protocol::MEGAPAGE - got {
                        reply(CMD_READ, ERR_INVALID_ARG, 0, 0);
                    } else {
                        if got > 0 {
                            block_write(data_off, &hold[..got]);
                        }
                        reply(CMD_READ, ERR_SUCCESS, got as u64, 0);
                    }
                }
                Err(e) => reply(CMD_READ, vfs_err_code(&e), 0, 0),
            }
        }
        CMD_WRITE => {
            let mut incoming = vec![0u8; data_len];
            if data_len > 0 {
                block_read(data_off, &mut incoming);
            }
            let append = io_off == WRITE_APPEND;
            let truncate_first = !append && io_off == 0;
            match ns.write_path(
                path,
                u64::from(io_off),
                append,
                truncate_first,
                &incoming,
                now,
            ) {
                Ok(written) => reply(CMD_WRITE, ERR_SUCCESS, written as u64, 0),
                Err(VfsError::NoSpace) if io_off != 0 => {
                    // Preserve legacy ranged-write overflow diagnostic code when a single-RPC
                    // ranged write exceeds backing capacity.
                    reply(CMD_WRITE, ERR_NOSPC, 0, 0);
                }
                Err(e) => reply(CMD_WRITE, vfs_err_code(&e), 0, 0),
            }
        }
        CMD_MKDIR => match ns.mkdir(path, now) {
            Ok(()) => reply(CMD_MKDIR, ERR_SUCCESS, 0, 0),
            Err(e) => reply(CMD_MKDIR, vfs_err_code(&e), 0, 0),
        },
        CMD_RM => match ns.remove(path, true, now) {
            Ok(()) => reply(CMD_RM, ERR_SUCCESS, 0, 0),
            // Legacy `CMD_RM` reports `ERR_ISDIR` on non-empty directories (`rm_tree` relies on it).
            Err(VfsError::NotEmpty) => reply(CMD_RM, sos_services::vfs_protocol::ERR_ISDIR, 0, 0),
            Err(e) => reply(CMD_RM, vfs_err_code(&e), 0, 0),
        },
        CMD_UNLINK => match ns.unlink(path, now) {
            Ok(()) => reply(CMD_UNLINK, ERR_SUCCESS, 0, 0),
            Err(e) => reply(CMD_UNLINK, vfs_err_code(&e), 0, 0),
        },
        CMD_RMDIR => match ns.rmdir(path, now) {
            Ok(()) => reply(CMD_RMDIR, ERR_SUCCESS, 0, 0),
            Err(e) => reply(CMD_RMDIR, vfs_err_code(&e), 0, 0),
        },
        CMD_TRUNCATE => match ns.truncate(path, u64::from(io_off), now) {
            Ok(()) => reply(CMD_TRUNCATE, ERR_SUCCESS, 0, 0),
            Err(e) => reply(CMD_TRUNCATE, vfs_err_code(&e), 0, 0),
        },
        _ => reply(cmd, ERR_INVALID_ARG, 0, 0),
    }

    syscall::unmap_block(own_pid(), SCRATCH_VA);
}

fn dispatch_dyn_mount_cmd(
    requester: usize,
    cmd: u8,
    path: &str,
    data_off: usize,
    data_len: usize,
    flags: u32,
    ns: &MountNamespace,
) {
    match cmd {
        CMD_LIST_MOUNTS => {
            let has_fat = ensure_fat_fs().ok().flatten().is_some();
            let (text, count) = dyn_mounts().format_active_mounts(has_fat);
            let bytes = text.as_bytes();
            if bytes.len() > FS_CONTENT_MAX
                || data_off > sos_services::store_protocol::MEGAPAGE - bytes.len()
            {
                reply(CMD_LIST_MOUNTS, ERR_NOSPC, 0, 0);
            } else {
                if !bytes.is_empty() {
                    block_write(data_off, bytes);
                }
                reply(
                    CMD_LIST_MOUNTS,
                    ERR_SUCCESS,
                    bytes.len() as u64,
                    count as u64,
                );
            }
        }
        CMD_UMOUNT => {
            let busy = fds_mut().has_open_under(path);
            match dyn_mounts_mut().umount(path, busy) {
                Ok(()) => reply(CMD_UMOUNT, ERR_SUCCESS, 0, 0),
                Err(e) => reply(CMD_UMOUNT, vfs_err_code(&e), 0, 0),
            }
        }
        CMD_MOUNT => {
            if requester != PM_PID
                && pm_cap_query(
                    requester,
                    CAP_FS_WRITE,
                    QueryScope::path_from_raw(path.as_bytes()),
                )
                .0 != Error::Success as u32
            {
                reply(CMD_MOUNT, ERR_CAP_DENIED, 0, 0);
                return;
            }
            let readonly = (flags & MOUNT_OPT_RDONLY) != 0;
            if (flags & MOUNT_OPT_DISK) != 0 || path == "/mnt/disk" {
                if path != "/mnt/disk" || (flags & MOUNT_OPT_BIND) != 0 {
                    reply(CMD_MOUNT, ERR_CAP_DENIED, 0, 0);
                    return;
                }
                if ensure_fat_fs().ok().flatten().is_none() {
                    reply(CMD_MOUNT, ERR_NOENT, 0, 0);
                    return;
                }
                let has_writable = fds_mut().has_open_writable_under("/mnt/disk");
                match dyn_mounts_mut().set_disk_state(readonly, has_writable) {
                    Ok(()) => reply(CMD_MOUNT, ERR_SUCCESS, 0, 0),
                    Err(e) => reply(CMD_MOUNT, vfs_err_code(&e), 0, 0),
                }
                return;
            }
            if (flags & MOUNT_OPT_BIND) != 0 {
                if data_len == 0
                    || data_len > shared::app_fs::PATH_MAX
                    || data_off > sos_services::store_protocol::MEGAPAGE - data_len
                {
                    reply(CMD_MOUNT, ERR_INVALID_ARG, 0, 0);
                    return;
                }
                let mut src_buf = [0u8; 129];
                block_read(data_off, &mut src_buf[..data_len]);
                let Ok(src_path) = core::str::from_utf8(&src_buf[..data_len]) else {
                    reply(CMD_MOUNT, ERR_BADPATH, 0, 0);
                    return;
                };
                if is_forbidden_bind_source(src_path) {
                    reply(CMD_MOUNT, ERR_CAP_DENIED, 0, 0);
                    return;
                }
                if requester != PM_PID
                    && pm_cap_query(
                        requester,
                        CAP_FS_READ,
                        QueryScope::path_from_raw(src_path.as_bytes()),
                    )
                    .0 != Error::Success as u32
                {
                    reply(CMD_MOUNT, ERR_CAP_DENIED, 0, 0);
                    return;
                }
                if !check_safe_lease(requester, src_path) {
                    reply(CMD_MOUNT, ERR_CAP_DENIED, 0, 0);
                    return;
                }
                match ns.stat(src_path) {
                    Ok(meta) if meta.kind == NodeKind::Dir => {}
                    Ok(_) => {
                        reply(CMD_MOUNT, ERR_NOTDIR, 0, 0);
                        return;
                    }
                    Err(e) => {
                        reply(CMD_MOUNT, vfs_err_code(&e), 0, 0);
                        return;
                    }
                }
                match dyn_mounts_mut().mount_bind(src_path, path, readonly) {
                    Ok(()) => reply(CMD_MOUNT, ERR_SUCCESS, 0, 0),
                    Err(e) => reply(CMD_MOUNT, vfs_err_code(&e), 0, 0),
                }
            } else {
                match dyn_mounts_mut().mount_ramfs(path, readonly) {
                    Ok(()) => reply(CMD_MOUNT, ERR_SUCCESS, 0, 0),
                    Err(e) => reply(CMD_MOUNT, vfs_err_code(&e), 0, 0),
                }
            }
        }
        _ => reply(cmd, ERR_INVALID_ARG, 0, 0),
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    audit_str("[service-vfs] PANIC");
    if let Some(loc) = info.location() {
        audit_str(" at ");
        audit_str(loc.file());
        audit_str(":");
        audit_dec(loc.line() as usize);
    }
    audit_str("\n");
    loop {}
}
