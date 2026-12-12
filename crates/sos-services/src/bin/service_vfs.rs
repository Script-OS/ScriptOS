//! service-vfs —— 虚拟文件系统服务（Task FS-1，well-known pid 13，D51/D52）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）。**镜像无静态槽**（cache 区 8 槽与
//! 内核 guest 区 16 块均已满——行级核实 2026-08-16）：flat 镜像由 run.sh
//! 装入 RAM disk 未用区 0x8A200000（blktest 仅用块 42），pm 运行期复制进
//! MM 池块后经 process_create 创建（内核 guest 区 HPA → RWX → .bss 可写；
//! = D46「运行期从存储装载程序」+ D50 RAM disk 数据面的组合延伸）。
//! 本进程全部可写状态（64KiB 链接栈 + 1MiB+128KiB size-class 堆 + ramfs
//! 64 节点/8KiB，链进本映像 .bss）都在镜像块内——**不占独立 MM 可写块**
//! （资源账见 service_pm
//! fs_scenario / normal_boot 头注释）。
//!
//! 架构（D51 方案 C 分层混合）：
//! - `/` = lorefs：lore 仓库当前分支显式发布的 FS 根（[`lore_store::
//!   FsBackend`]；树编辑 = CoW 内容提交；快照/回滚 = 分支操作——与既有
//!   snapshot/rollback 同源）。对象只经 store IPC 命令
//! （commit/checkout/branch/FS root + 共享块数据面）存取——
//! 后端单一所有者 = store，本进程不触碰 store 的后端区块。
//! - `/tmp` = tmpfs：.bss 内有界 inode 树（64 节点 + 8KiB 文件内容区，
//!   结构化 ENOSPC）；**内存语义——不参与快照/回滚**（snapshot/rollback 只作用于
//!   lorefs 根挂载，D51）。
//! - `/bin` = 构建时生成的只读系统命令镜像与 ActionView 动态动作投影。
//! - `/mnt` = 显式外部卷挂载根（`/mnt/disk` = FAT32，virtio-blk disk_id=1；FS-FAT-W 可写）。
//! - `/app` / `/deps` = 当前运行包只读清单载荷与直接依赖投影（ADR-T2）。
//!
//! **FS-VFS**：路径命令经 `crates/fs` `match_mount` + `walk` + `Inode`。
//! lorefs/tmpfs 仍以本 bin 内 inode shim 实现（抽出 = FS-RAM / FS-LORE）。
//! `CMD_SNAPSHOT`/`CMD_ROLLBACK` 不进 `Inode`。
//!
//! 接口面 = IPC 协议 + 共享块数据面（零新 syscall；协议见 `vfs_protocol`）。
//! **Task FS-2**：CMD_READ 载荷 `[28..32]=offset` u32；`offset=0 &&
//! data_len=0` 仍为整文件（VERIFY/cat/exec 物化零回归）；部分读将偏移和窗口长度直接交给 inode。
//! **Task FS-3**：CMD_WRITE 同字段 = 写 offset；0=覆盖、`WRITE_APPEND`=追加、
//! N=从 N 起写（空洞零填）。经 `write_apply`。
//! **Task CLOCK-1 / CLOCK-2**：STAT 回复 `[24..32]`=mtime u64（rdtime）；
//! tmpfs 写/mkdir 填 `syscall::time()`；lorefs 写/mkdir 把同一时钟记进树
//! （`reserved=1`；STAT 读树上 mtime，不 checkout）。
//! cap 拦截（D40③ 同款访问点模式）：LS/STAT/READ → CAP_FS_READ；
//! WRITE/MKDIR/RM/SNAPSHOT/ROLLBACK → CAP_FS_WRITE——策略在 PM（运行期
//! 可调），本服务只 query、不内嵌策略表；无权限 → ERR_CAP_DENIED 结构化
//! 拒绝 + 诊断行。
//!
//! 退出：CMD_SHUTDOWN（pm → vfs）→ pm 退出协议（exit_request → 注销
//! 「vfs 」条目 → MM 回收（本进程名下 0 块——镜像块 owner = pm）→ 批准
//! → 内核 exit；收到 shutdown 后停止新 FS 请求，晚到请求结构化拒绝）。

#![no_std]
#![no_main]

extern crate alloc;

use core::cell::{Cell, RefCell, UnsafeCell};
use core::panic::PanicInfo;

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[export_name = "_start"]
pub extern "C" fn __service_entry() -> ! {
    rust_main()
}

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use alloc::rc::Rc;

#[path = "vfs/images.rs"]
mod images;
#[path = "vfs/spaces.rs"]
mod spaces;

use fs::fs_impls::fatfs::{fat_volume_lba, BlkIoError, BlkStorage, FatFs};
use fs::fs_impls::ramfs;
use fs::vfs::{
    format_dirent, match_mount, parent_and_name, walk, FileOps, FileSystem, FsFlags, Inode,
    InodeRef, NodeKind, VfsError,
};
use lore_store::fs::EntryKind;
use lore_store::virtual_ino;
use lore_store::{
    is_valid_branch_name, is_valid_import_branch, BackendError as LoreBackendError,
    Error as LoreError, FsError, FsStore, Hash, WorkspaceOverlay, SHADOW_PREFIX, TRASH_PREFIX,
};
use shared::{Error, Message};
use sos_services::blk_protocol::{
    BLK_PID, BLOCK_SIZE, CMD_READ as BLK_CMD_READ, CMD_SIZE as BLK_CMD_SIZE,
    CMD_WRITE as BLK_CMD_WRITE, DISK_ID_OFF_RW, DISK_ID_OFF_SIZE, DISK_VIRTIO,
    ERR_SUCCESS as BLK_OK,
};
use sos_services::bump::BumpAllocator;
use sos_services::cap_protocol::{CAP_FS_READ, CAP_FS_WRITE, CAP_SAFE_ACCESS, CMD_CAP_QUERY_SCOPED};
use sos_services::grant::{decode_scoped_query_reply, encode_scoped_query_req, QueryScope};
use sos_services::clean;
use sos_services::console::{
    audit_dec, audit_str, klog as putstr, klog_dec as putdec, klog_hex as puthex,
};
use sos_services::mm_protocol::{CMD_MAP, PERM_RW};
use sos_services::package_image::boot_catalog;
use spaces::{space, PackageOwner, PackageTemps, Space};
use sos_services::pm_protocol::{CMD_INJECT_FAULT, IP_PID, MM_PID, PM_PID};
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::quiet;
use sos_services::reg_protocol::CMD_REGISTER;
use sos_services::store_protocol::{
    BRANCH_CREATE, BRANCH_SWITCH, CMD_BRANCH, CMD_BRANCH_TIP, CMD_CHECKOUT, CMD_COMMIT_FS_ROOT,
    CMD_CREATE_BRANCH_ROOT, CMD_CURRENT_BRANCH, CMD_DELETE_BRANCH as STORE_CMD_DELETE_BRANCH,
    CMD_EXPORT_ARCHIVE as STORE_CMD_EXPORT_ARCHIVE, CMD_FS_ROOT,
    CMD_GC_COMPACT as STORE_CMD_GC_COMPACT, CMD_GET_SYNC_CLASS as STORE_CMD_GET_SYNC_CLASS,
    CMD_IMPORT_ARCHIVE as STORE_CMD_IMPORT_ARCHIVE,
    CMD_INIT_TEMPLATE as STORE_CMD_INIT_TEMPLATE, CMD_LIST_BRANCHES as STORE_CMD_LIST_BRANCHES,
    CMD_LIST_SYNC_MARKERS as STORE_CMD_LIST_SYNC_MARKERS, CMD_PURGE_TRASH as STORE_CMD_PURGE_TRASH,
    CMD_PUT_DETACHED, CMD_RESTORE_TRASH as STORE_CMD_RESTORE_TRASH,
    CMD_SET_SYNC_CLASS as STORE_CMD_SET_SYNC_CLASS,
    CMD_SYNC_ADV_BUILD as STORE_CMD_SYNC_ADV_BUILD,
    CMD_SYNC_APPLY_DELTA as STORE_CMD_SYNC_APPLY_DELTA,
    CMD_SYNC_DELTA_FROM_WANT as STORE_CMD_SYNC_DELTA_FROM_WANT,
    CMD_SYNC_EXPORT_DELTA as STORE_CMD_SYNC_EXPORT_DELTA,
    CMD_SYNC_WANT_BUILD as STORE_CMD_SYNC_WANT_BUILD,
    CMD_TRASH_BRANCH as STORE_CMD_TRASH_BRANCH, CMD_VOLUME_USAGE as STORE_CMD_VOLUME_USAGE,
    ERR_BRANCH_EXISTS as STORE_ERR_BRANCH_EXISTS,
    ERR_BRANCH_NOT_FOUND as STORE_ERR_BRANCH_NOT_FOUND, ERR_INVALID_ARG as STORE_ERR_INVALID_ARG,
    ERR_NO_SPACE as STORE_ERR_NO_SPACE, ERR_SUCCESS as STORE_ERR_SUCCESS, ST_PID,
};
use sos_services::syscall;
use sos_services::vfs_protocol::{
    read_buffer_len, write_apply, CMD_ARCHIVE_EXPORT, CMD_ARCHIVE_IMPORT, CMD_COMMIT_OVERLAY,
    CMD_DISCARD_OVERLAY, CMD_DROP_SHADOW, CMD_FORK_CHILD, CMD_GC_COMPACT, CMD_GET_SYNC_CLASS,
    CMD_HANDOFF_FILE, CMD_INIT_TEMPLATE, CMD_LIST_BRANCHES, CMD_LIST_SYNC_MARKERS, CMD_LS,
    CMD_MERGE_BRANCH, CMD_MKDIR, CMD_MOUNTS, CMD_OVERLAY_STATUS, CMD_PURGE_TRASH, CMD_READ,
    CMD_RELEASE_PKG_TMP, CMD_RESTORE_TRASH, CMD_RM, CMD_ROLLBACK, CMD_SET_SYNC_CLASS, CMD_SHUTDOWN,
    CMD_SNAPSHOT, CMD_STAT, CMD_SYNC_ADV_BUILD, CMD_SYNC_APPLY_RAW_DELTA, CMD_SYNC_DELTA_FROM_WANT,
    CMD_SYNC_EXPORT_DELTA, CMD_SYNC_IMPORT_DELTA, CMD_SYNC_WANT_BUILD, CMD_TRASH_BRANCH,
    CMD_VOLUME_USAGE, CMD_WRITE, CMD_WS_ENV_COMMIT, CMD_WS_ENV_LOAD, DATA_OFF,
    ERR_BADPATH, ERR_CAP_DENIED, ERR_ENV_CONFLICT, ERR_EXISTS, ERR_INVALID_ARG, ERR_ISDIR,
    ERR_NAMETOOLONG, ERR_NOENT, ERR_NOSPC, ERR_NOTDIR, ERR_ROFS, ERR_STORE, ERR_SUCCESS,
    FS_CONTENT_MAX, GO_MAGIC,
    MOUNT_DISK, MOUNT_ROOT, MOUNT_SHADOW, MOUNT_TMP, MOUNT_TRASH, NAME_VFS, SCRATCH_VA,
    STORE_IO_OFF, STORE_IO_SIZE, VFS_CACHE_VA, WRITE_APPEND,
};

#[global_allocator]
static ALLOC: BumpAllocator = BumpAllocator::new();

/// recv 缓冲（.bss 静态——本进程镜像区可写）。
struct RecvBuf(UnsafeCell<Message>);
/// SAFETY：单 hart 顺序执行（VU 进程无多核、无并发路径）。
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

/// 回复/发送缓冲。
struct ReplyBuf(UnsafeCell<Message>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for ReplyBuf {}
static REPLY: ReplyBuf = ReplyBuf(UnsafeCell::new(Message::new()));

struct Temps(RefCell<PackageTemps>);
/// SAFETY：VFS 串行处理 IPC，借用仅限不执行 IPC 的 mount/release。
unsafe impl Sync for Temps {}
static PACKAGE_TEMPS: Temps = Temps(RefCell::new(PackageTemps::new()));

// PM waits for the last-instance acknowledgment before starting another release.
struct PendingRelease(Cell<Option<u32>>);
unsafe impl Sync for PendingRelease {}
static PENDING_RELEASE: PendingRelease = PendingRelease(Cell::new(None));

/// 当前请求的客户端区块 HPA（请求处理期有效；store 数据面使用）。
struct ClientHpa(UnsafeCell<usize>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for ClientHpa {}
static CLIENT_HPA: ClientHpa = ClientHpa(UnsafeCell::new(0));

/// store 协议把内容写在客户端区块 offset 0（[`STORE_IO_OFF`]）。AD-3
/// `/bin/shell` 的镜像块即客户端块，`.text` 落在 `[0, STORE_IO_SIZE)`——
/// FS-4 `stat_meta` checkout 整文件取 size 会把 `/bin/echo` 等镜像盖住
/// execute_line（实测 sepc=0x4000100c，stval = echo@0x1000 的
/// `"[sos-services] apps"`）。操作前把该区搬到本进程 .bss，store 往返后
/// 写回。普通 app 的 W 块本区本就可破坏，save/restore 语义等价。
/// 位于 `HEAP_ARENA_VA` (`0x5800_0000..0x5820_0000`) 动态 2MiB 堆块高位的专用暂存与 FAT32 DMA 跳板窗口：
/// - `[0x5818_0000..0x5818_C000)`：48 KiB `STORE_IO_SAVE`；
/// - `[0x581F_0000..0x581F_0200)`：512 B `FAT_BOUNCE`（由 `service-blk` 经 `MM` `CMD_MAP` 访问同一块 GPA + `0x1F_0000`）。
const VFS_STORE_IO_SAVE_VA: usize = sos_services::bump::HEAP_ARENA_VA + 0x18_0000;
const VFS_FAT_BOUNCE_OFF: usize = 0x1F_0000;
const VFS_FAT_BOUNCE_VA: usize = sos_services::bump::HEAP_ARENA_VA + VFS_FAT_BOUNCE_OFF;

struct FatSlot(UnsafeCell<Option<FatFs>>);
unsafe impl Sync for FatSlot {}
static FAT: FatSlot = FatSlot(UnsafeCell::new(None));

/// lorefs bootstrap 已完成标志（首个 lorefs 操作前惰性执行——bootstrap
/// 需要 store 数据面 = 客户端区块，GO 时无客户端）。
struct Bootstrapped(Cell<bool>);
/// SAFETY：同 RecvBuf（单 hart 顺序执行）。
unsafe impl Sync for Bootstrapped {}

// ---- lorefs 的 store IPC 接入面（FsStore trait 实现）----

/// store IPC 数据面 + 分支操作的 [`FsStore`] 实现。
///
/// 内容数据面 = **当前请求的客户端区块** offset 0（store 协议硬编码内容
/// 在区块 offset 0；客户端区块的 [0, STORE_IO_SIZE) 为 vfs↔store 独占区——见
/// `vfs_protocol` 布局约定）。客户端区块已由请求处理方映射在
/// [`SCRATCH_VA`]（本结构的方法只在请求处理期内调用）。
///
/// 根身份由 store 分支指针持有；bootstrap/rollback 不扫描完整混合历史。
struct StoreIpc;

impl StoreIpc {
    fn new() -> Self {
        StoreIpc
    }

    fn commit_using(&mut self, content: &[u8], command: u8) -> Result<Hash, lore_store::Error> {
        if content.len() > FS_CONTENT_MAX {
            return Err(lore_store::Error::Backend(lore_store::BackendError::new(
                "vfs: content over store I/O zone",
            )));
        }
        with_store_io(|| {
            block_write(STORE_IO_OFF, content);
            let msg = send_msg_mut();
            *msg = Message::new();
            msg.payload[0] = command;
            msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
            msg.payload[12..16].copy_from_slice(&(content.len() as u32).to_le_bytes());
            let err = syscall::ipc_send(ST_PID, msg);
            if err != Error::Success {
                return Err(ipc_err("commit send", err));
            }
            let reply = wait_service_reply(ST_PID, command);
            let reply_err = payload_u32(&reply, 4);
            if reply_err != STORE_ERR_SUCCESS {
                return Err(store_reply_err("commit", reply_err));
            }
            let mut raw = [0u8; 32];
            block_read(STORE_IO_OFF, &mut raw);
            Ok(Hash::from(raw))
        })
    }
}

impl FsStore for StoreIpc {
    fn current_branch(&self) -> Result<String, lore_store::Error> {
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
            return Err(lore_store::Error::Backend(lore_store::BackendError::new(
                "vfs: invalid current branch reply length",
            )));
        }
        let name = core::str::from_utf8(&response.payload[9..9 + len]).map_err(|_| {
            lore_store::Error::Backend(lore_store::BackendError::new(
                "vfs: invalid current branch UTF-8",
            ))
        })?;
        Ok(String::from(name))
    }

    fn commit_content(&mut self, content: &[u8]) -> Result<Hash, lore_store::Error> {
        self.commit_using(content, CMD_PUT_DETACHED)
    }

    fn commit_root(&mut self, content: &[u8]) -> Result<Hash, lore_store::Error> {
        self.commit_using(content, CMD_COMMIT_FS_ROOT)
    }

    fn checkout_content(&self, revision: &Hash) -> Result<Vec<u8>, lore_store::Error> {
        with_store_io(|| {
            block_write(STORE_IO_OFF, revision.as_bytes());
            let msg = send_msg_mut();
            *msg = Message::new();
            msg.payload[0] = CMD_CHECKOUT;
            msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
            msg.payload[12..16].copy_from_slice(&(FS_CONTENT_MAX as u32).to_le_bytes());
            let err = syscall::ipc_send(ST_PID, msg);
            if err != Error::Success {
                return Err(ipc_err("checkout send", err));
            }
            let reply = wait_service_reply(ST_PID, CMD_CHECKOUT);
            let reply_err = payload_u32(&reply, 4);
            if reply_err != STORE_ERR_SUCCESS {
                return Err(store_reply_err("checkout", reply_err));
            }
            let len = payload_u64(&reply, 8) as usize;
            // Published trees and VFS file content are capped before commit. A larger
            // checkout cannot be returned safely through this legacy shared I/O window.
            if len > FS_CONTENT_MAX {
                return Err(lore_store::Error::Backend(lore_store::BackendError::new(
                    "vfs: checkout exceeds store I/O zone",
                )));
            }
            let mut out = Vec::with_capacity(len);
            let mut chunk = [0u8; 64];
            let mut pos = 0usize;
            while pos < len {
                let n = core::cmp::min(64, len - pos);
                block_read(STORE_IO_OFF + pos, &mut chunk[..n]);
                out.extend_from_slice(&chunk[..n]);
                pos += n;
            }
            Ok(out)
        })
    }

    fn branch_create(&mut self, name: &str) -> Result<(), lore_store::Error> {
        branch_op(BRANCH_CREATE, name, "branch create")
    }

    fn branch_switch(&mut self, name: &str) -> Result<(), lore_store::Error> {
        branch_op(BRANCH_SWITCH, name, "branch switch")
    }

    fn branch_root(&self, name: &str) -> Result<Hash, lore_store::Error> {
        if name.is_empty() || name.len() > 64 {
            return Err(LoreError::InvalidArg("branch name length"));
        }
        with_store_io(|| {
            block_write(STORE_IO_OFF, name.as_bytes());
            let msg = send_msg_mut();
            *msg = Message::new();
            msg.payload[0] = CMD_FS_ROOT;
            msg.payload[1] = 1;
            msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
            msg.payload[12..16].copy_from_slice(&(name.len() as u32).to_le_bytes());
            let err = syscall::ipc_send(ST_PID, msg);
            if err != Error::Success {
                return Err(ipc_err("fs root send", err));
            }
            let reply = wait_service_reply(ST_PID, CMD_FS_ROOT);
            let reply_err = payload_u32(&reply, 4);
            if reply_err != STORE_ERR_SUCCESS {
                return Err(store_reply_err("fs root", reply_err));
            }
            let mut raw = [0u8; 32];
            block_read(STORE_IO_OFF, &mut raw);
            Ok(Hash::from(raw))
        })
    }
}

/// 专用于 `CMD_FORK_CHILD`：将派生出的子 `WorkspaceOverlay` 树直接提交为新子分支，
/// 不修改当前活动分支及其提交历史。
struct ChildBranchStore<'a> {
    target: &'a str,
    seq: Cell<u64>,
}

impl<'a> FsStore for ChildBranchStore<'a> {
    fn current_branch(&self) -> Result<String, LoreError> {
        StoreIpc::new().current_branch()
    }

    fn commit_content(&mut self, content: &[u8]) -> Result<Hash, LoreError> {
        StoreIpc::new().commit_content(content)
    }

    fn commit_root(&mut self, content: &[u8]) -> Result<Hash, LoreError> {
        let name_bytes = self.target.as_bytes();
        let total = name_bytes.len() + content.len();
        if name_bytes.is_empty() || name_bytes.len() > 24 || total > STORE_IO_SIZE {
            return Err(LoreError::InvalidArg("fork root exceeds I/O zone"));
        }
        with_store_io(|| {
            block_write(STORE_IO_OFF, name_bytes);
            block_write(STORE_IO_OFF + name_bytes.len(), content);
            let msg = send_msg_mut();
            *msg = Message::new();
            msg.payload[0] = CMD_CREATE_BRANCH_ROOT;
            msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
            msg.payload[12..16].copy_from_slice(&(total as u32).to_le_bytes());
            msg.payload[16..20].copy_from_slice(&(name_bytes.len() as u32).to_le_bytes());
            let err = syscall::ipc_send(ST_PID, msg);
            if err != Error::Success {
                return Err(ipc_err("create branch root send", err));
            }
            let reply = wait_service_reply(ST_PID, CMD_CREATE_BRANCH_ROOT);
            let reply_err = payload_u32(&reply, 4);
            if reply_err != STORE_ERR_SUCCESS {
                return Err(store_reply_err("create branch root", reply_err));
            }
            self.seq.set(payload_u64(&reply, 8));
            let mut raw = [0u8; 32];
            block_read(STORE_IO_OFF, &mut raw);
            Ok(Hash::from(raw))
        })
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

/// 分支操作（create/switch；store CMD_BRANCH，支持最长 24B UTF-8 分支名）。
fn branch_op(action: u32, name: &str, label: &str) -> Result<(), lore_store::Error> {
    let nb = name.as_bytes();
    if nb.is_empty() || nb.len() > 24 {
        return Err(LoreError::InvalidArg("branch name length"));
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_BRANCH;
    msg.payload[1] = nb.len() as u8;
    msg.payload[4..8].copy_from_slice(&action.to_le_bytes());
    msg.payload[8..8 + nb.len()].copy_from_slice(nb);
    let err = syscall::ipc_send(ST_PID, msg);
    if err != Error::Success {
        return Err(ipc_err(label, err));
    }
    let reply = wait_service_reply(ST_PID, CMD_BRANCH);
    let reply_err = payload_u32(&reply, 4);
    if reply_err != STORE_ERR_SUCCESS {
        return Err(store_reply_err(label, reply_err));
    }
    Ok(())
}

/// 分支 tip seq（snapshot/fork 的结果打印用；store CMD_BRANCH_TIP，支持最长 28B 分支名）。
fn branch_tip_seq(name: &str) -> Result<u64, u32> {
    let nb = name.as_bytes();
    if nb.is_empty() || nb.len() > 28 {
        return Err(ERR_INVALID_ARG);
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_BRANCH_TIP;
    msg.payload[1] = nb.len() as u8;
    msg.payload[4..4 + nb.len()].copy_from_slice(nb);
    let err = syscall::ipc_send(ST_PID, msg);
    if err != Error::Success {
        return Err(ERR_STORE);
    }
    let reply = wait_service_reply(ST_PID, CMD_BRANCH_TIP);
    let reply_err = payload_u32(&reply, 4);
    if reply_err != STORE_ERR_SUCCESS {
        return Err(store_code_to_vfs(reply_err));
    }
    Ok(payload_u64(&reply, 8))
}

fn store_list_branches() -> Result<Vec<String>, u32> {
    with_store_io(|| {
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = STORE_CMD_LIST_BRANCHES;
        msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(STORE_IO_SIZE as u32).to_le_bytes());
        if syscall::ipc_send(ST_PID, msg) != Error::Success {
            return Err(ERR_STORE);
        }
        let reply = wait_service_reply(ST_PID, STORE_CMD_LIST_BRANCHES);
        let code = payload_u32(&reply, 4);
        if code != STORE_ERR_SUCCESS {
            return Err(store_code_to_vfs(code));
        }
        let len = payload_u64(&reply, 8) as usize;
        if len > STORE_IO_SIZE {
            return Err(ERR_NOSPC);
        }
        let mut raw = vec![0u8; len];
        block_read(STORE_IO_OFF, &mut raw);
        let text = core::str::from_utf8(&raw).map_err(|_| ERR_STORE)?;
        let mut out = Vec::new();
        for line in text.lines() {
            if !line.is_empty() {
                out.push(String::from(line));
            }
        }
        Ok(out)
    })
}

fn store_inline_branch_cmd(cmd: u8, name: &str) -> Result<(), u32> {
    let nb = name.as_bytes();
    if nb.is_empty() || nb.len() > 28 {
        return Err(ERR_INVALID_ARG);
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = cmd;
    msg.payload[1] = nb.len() as u8;
    msg.payload[4..4 + nb.len()].copy_from_slice(nb);
    if syscall::ipc_send(ST_PID, msg) != Error::Success {
        return Err(ERR_STORE);
    }
    let reply = wait_service_reply(ST_PID, cmd);
    let code = payload_u32(&reply, 4);
    if code != STORE_ERR_SUCCESS {
        return Err(store_code_to_vfs(code));
    }
    Ok(())
}

fn store_restore_trash(name: &str, dst: &str) -> Result<(), u32> {
    let mut arg = [0u8; 128];
    let nb = name.as_bytes();
    let db = dst.as_bytes();
    let total = nb.len() + 1 + db.len();
    if total > arg.len() {
        return Err(ERR_INVALID_ARG);
    }
    arg[..nb.len()].copy_from_slice(nb);
    arg[nb.len()] = 0;
    arg[nb.len() + 1..total].copy_from_slice(db);
    with_store_io(|| {
        block_write(STORE_IO_OFF, &arg[..total]);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = STORE_CMD_RESTORE_TRASH;
        msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(total as u32).to_le_bytes());
        if syscall::ipc_send(ST_PID, msg) != Error::Success {
            return Err(ERR_STORE);
        }
        let reply = wait_service_reply(ST_PID, STORE_CMD_RESTORE_TRASH);
        let code = payload_u32(&reply, 4);
        if code != STORE_ERR_SUCCESS {
            return Err(store_code_to_vfs(code));
        }
        Ok(())
    })
}

fn store_init_template(mode: u32, raw_args: &[u8]) -> Result<(u64, u64), u32> {
    if mode > 2 || raw_args.is_empty() || raw_args.len() > 256 {
        return Err(ERR_INVALID_ARG);
    }
    with_store_io(|| {
        block_write(STORE_IO_OFF, raw_args);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = STORE_CMD_INIT_TEMPLATE;
        msg.payload[1] = mode as u8;
        msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(raw_args.len() as u32).to_le_bytes());
        if syscall::ipc_send(ST_PID, msg) != Error::Success {
            return Err(ERR_STORE);
        }
        let reply = wait_service_reply(ST_PID, STORE_CMD_INIT_TEMPLATE);
        let code = payload_u32(&reply, 4);
        if code != STORE_ERR_SUCCESS {
            return Err(store_code_to_vfs(code));
        }
        Ok((payload_u64(&reply, 8), payload_u64(&reply, 16)))
    })
}

fn store_sync_path_cmd(cmd: u8, class_byte: u8, path: &str) -> Result<u64, u32> {
    let pb = path.as_bytes();
    if pb.is_empty() || pb.len() > 128 {
        return Err(ERR_INVALID_ARG);
    }
    with_store_io(|| {
        block_write(STORE_IO_OFF, pb);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = cmd;
        msg.payload[1] = class_byte;
        msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(pb.len() as u32).to_le_bytes());
        if syscall::ipc_send(ST_PID, msg) != Error::Success {
            return Err(ERR_STORE);
        }
        let reply = wait_service_reply(ST_PID, cmd);
        let code = payload_u32(&reply, 4);
        if code != STORE_ERR_SUCCESS {
            return Err(store_code_to_vfs(code));
        }
        Ok(payload_u64(&reply, 8))
    })
}

fn store_list_sync_markers() -> Result<(Vec<u8>, u64), u32> {
    with_store_io(|| {
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = STORE_CMD_LIST_SYNC_MARKERS;
        msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(FS_CONTENT_MAX as u32).to_le_bytes());
        if syscall::ipc_send(ST_PID, msg) != Error::Success {
            return Err(ERR_STORE);
        }
        let reply = wait_service_reply(ST_PID, STORE_CMD_LIST_SYNC_MARKERS);
        let code = payload_u32(&reply, 4);
        if code != STORE_ERR_SUCCESS {
            return Err(store_code_to_vfs(code));
        }
        let len = payload_u64(&reply, 8) as usize;
        if len > FS_CONTENT_MAX {
            return Err(ERR_NOSPC);
        }
        let mut raw = vec![0u8; len];
        block_read(STORE_IO_OFF, &mut raw);
        Ok((raw, payload_u64(&reply, 16)))
    })
}

fn store_export_bytes(store_cmd: u8, arg: &[u8]) -> Result<(Vec<u8>, u64), u32> {
    if arg.len() > 128 {
        return Err(ERR_INVALID_ARG);
    }
    with_store_io(|| {
        if !arg.is_empty() {
            block_write(STORE_IO_OFF, arg);
        }
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = store_cmd;
        msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(arg.len() as u32).to_le_bytes());
        if syscall::ipc_send(ST_PID, msg) != Error::Success {
            return Err(ERR_STORE);
        }
        let reply = wait_service_reply(ST_PID, store_cmd);
        let code = payload_u32(&reply, 4);
        if code != STORE_ERR_SUCCESS {
            return Err(store_code_to_vfs(code));
        }
        let len = payload_u64(&reply, 8) as usize;
        if len > FS_CONTENT_MAX {
            return Err(ERR_NOSPC);
        }
        let mut out = vec![0u8; len];
        block_read(STORE_IO_OFF, &mut out);
        Ok((out, payload_u64(&reply, 16)))
    })
}

fn store_import_bytes(store_cmd: u8, target_branch: &str, bytes: &[u8]) -> Result<(u64, u64), u32> {
    let tb = target_branch.as_bytes();
    if tb.is_empty()
        || tb.len() > 64
        || bytes.is_empty()
        || bytes.len() > FS_CONTENT_MAX
        || tb.len() + bytes.len() > STORE_IO_SIZE
    {
        return Err(ERR_INVALID_ARG);
    }
    with_store_io(|| {
        block_write(STORE_IO_OFF, tb);
        block_write(STORE_IO_OFF + tb.len(), bytes);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = store_cmd;
        msg.payload[1] = tb.len() as u8;
        msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        if syscall::ipc_send(ST_PID, msg) != Error::Success {
            return Err(ERR_STORE);
        }
        let reply = wait_service_reply(ST_PID, store_cmd);
        let code = payload_u32(&reply, 4);
        if code != STORE_ERR_SUCCESS {
            return Err(store_code_to_vfs(code));
        }
        Ok((payload_u64(&reply, 8), payload_u64(&reply, 16)))
    })
}

fn store_sync_want_build(adv_bytes: &[u8]) -> Result<(Vec<u8>, u64), u32> {
    if adv_bytes.is_empty() || adv_bytes.len() > FS_CONTENT_MAX {
        return Err(ERR_INVALID_ARG);
    }
    with_store_io(|| {
        block_write(STORE_IO_OFF, adv_bytes);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = STORE_CMD_SYNC_WANT_BUILD;
        msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(adv_bytes.len() as u32).to_le_bytes());
        if syscall::ipc_send(ST_PID, msg) != Error::Success {
            return Err(ERR_STORE);
        }
        let reply = wait_service_reply(ST_PID, STORE_CMD_SYNC_WANT_BUILD);
        let code = payload_u32(&reply, 4);
        if code != STORE_ERR_SUCCESS {
            return Err(store_code_to_vfs(code));
        }
        let len = payload_u64(&reply, 8) as usize;
        if len > FS_CONTENT_MAX {
            return Err(ERR_NOSPC);
        }
        let mut out = vec![0u8; len];
        block_read(STORE_IO_OFF, &mut out);
        Ok((out, payload_u64(&reply, 16)))
    })
}

fn store_sync_delta_from_want(branch: &str, want_bytes: &[u8]) -> Result<(Vec<u8>, u64), u32> {
    let bb = branch.as_bytes();
    if bb.len() > 64
        || want_bytes.is_empty()
        || want_bytes.len() > FS_CONTENT_MAX
        || bb.len() + want_bytes.len() > STORE_IO_SIZE
    {
        return Err(ERR_INVALID_ARG);
    }
    with_store_io(|| {
        if !bb.is_empty() {
            block_write(STORE_IO_OFF, bb);
        }
        block_write(STORE_IO_OFF + bb.len(), want_bytes);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = STORE_CMD_SYNC_DELTA_FROM_WANT;
        msg.payload[1] = bb.len() as u8;
        msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(want_bytes.len() as u32).to_le_bytes());
        if syscall::ipc_send(ST_PID, msg) != Error::Success {
            return Err(ERR_STORE);
        }
        let reply = wait_service_reply(ST_PID, STORE_CMD_SYNC_DELTA_FROM_WANT);
        let code = payload_u32(&reply, 4);
        if code != STORE_ERR_SUCCESS {
            return Err(store_code_to_vfs(code));
        }
        let len = payload_u64(&reply, 8) as usize;
        if len > FS_CONTENT_MAX {
            return Err(ERR_NOSPC);
        }
        let mut out = vec![0u8; len];
        block_read(STORE_IO_OFF, &mut out);
        Ok((out, payload_u64(&reply, 16)))
    })
}

// ---- 客户端区块数据面（SCRATCH_VA 映射期内的读写）----

fn client_hpa() -> usize {
    // SAFETY：请求处理期内有效（handle 层写入）。
    unsafe { *CLIENT_HPA.0.get() }
}

/// 客户端区块 offset 处写字节（volatile——跨 ecall 共享面纪律）。
fn block_write(off: usize, bytes: &[u8]) {
    for (i, b) in bytes.iter().enumerate() {
        // SAFETY：SCRATCH_VA + off + i 在已映射客户端区块内（长度由调用方保证）。
        unsafe {
            core::ptr::write_volatile((SCRATCH_VA + off + i) as *mut u8, *b);
        }
    }
}

/// 客户端区块 offset 处读字节（volatile）。
fn block_read(off: usize, out: &mut [u8]) {
    for (i, b) in out.iter_mut().enumerate() {
        // SAFETY：同 block_write。
        *b = unsafe { core::ptr::read_volatile((SCRATCH_VA + off + i) as *const u8) };
    }
}

/// 保存/恢复客户端块 `[0, STORE_IO_SIZE)`，包住 store 往返（AD-3 镜像块）。
/// 使用 8 字节对齐 `u64` volatile 字拷贝（`48 KiB = 6144 words`），将双程访存指令数降低 8 倍。
fn with_store_io<T>(f: impl FnOnce() -> T) -> T {
    const _: () = {
        assert!(SCRATCH_VA % 8 == 0);
        assert!(VFS_STORE_IO_SAVE_VA % 8 == 0);
        assert!(STORE_IO_SIZE % 8 == 0);
    };
    const WORDS: usize = STORE_IO_SIZE / core::mem::size_of::<u64>();
    // SAFETY：请求处理期 SCRATCH_VA 与 VFS_STORE_IO_SAVE_VA 均已 4KiB/8B 对齐映射；单 hart 顺序执行。
    unsafe {
        let src = SCRATCH_VA as *const u64;
        let dst = VFS_STORE_IO_SAVE_VA as *mut u64;
        for i in 0..WORDS {
            core::ptr::write_volatile(dst.add(i), core::ptr::read_volatile(src.add(i)));
        }
    }
    let r = f();
    unsafe {
        let src = VFS_STORE_IO_SAVE_VA as *const u64;
        let dst = SCRATCH_VA as *mut u64;
        for i in 0..WORDS {
            core::ptr::write_volatile(dst.add(i), core::ptr::read_volatile(src.add(i)));
        }
    }
    r
}

/// MM map：按真实发送方 `owner` 校验并把客户端区块（或 `hpa == 0` 的 `BlockLease`）映射进 SCRATCH_VA（R|W）。
fn mm_map_client(hpa: usize, owner: usize) -> Result<usize, u32> {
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
    let reply = wait_service_reply(MM_PID, CMD_MAP);
    let reply_err = payload_u32(&reply, 4);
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
        payload_u64(&reply, 16) as usize
    } else {
        hpa
    })
}

// ---- IPC 基础（recv/send/reply/payload volatile 纪律）----

fn send_msg_mut() -> &'static mut Message {
    // SAFETY：固定 .bss 静态；本进程唯一使用者（单 hart 顺序执行）。
    unsafe { &mut *REPLY.0.get() }
}

fn recv_msg_mut() -> &'static mut Message {
    // SAFETY：同 send_msg_mut。
    unsafe { &mut *RECV.0.get() }
}

fn recv_reply() -> Message {
    loop {
        let message = recv_one_reply();
        if message.sender as usize == PM_PID && message.payload[0] == CMD_RELEASE_PKG_TMP {
            PENDING_RELEASE.0.set(Some(payload_u32(&message, 8)));
        } else {
            return message;
        }
    }
}

fn release_package_tmp(sender: usize, id: u32) {
    let code = if sender != PM_PID {
        ERR_CAP_DENIED
    } else if PACKAGE_TEMPS.0.borrow_mut().release(id).is_some() {
        ERR_SUCCESS
    } else {
        ERR_INVALID_ARG
    };
    let mut response = Message::new();
    response.payload[0] = CMD_RELEASE_PKG_TMP;
    response.payload[4..8].copy_from_slice(&code.to_le_bytes());
    syscall::ipc_send(sender, &response);
}

fn recv_one_reply() -> Message {
    let reply = send_msg_mut();
    let err = syscall::ipc_recv(reply);
    if err != Error::Success {
        putstr("[sos-services] service-vfs: reply recv failed err ");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
    // 逐字段 volatile 拷贝（FS-1 实测修复 2026-08-16：普通 *reply 拷贝被
    // O2 把块地址放进 t 寄存器跨 ecall 复用，内核 trap 路径破坏之 →
    // 读 0x28 页错误——与 shell wait_reply 同病类，见其注释）。
    let mut out = Message::new();
    out.sender = unsafe { core::ptr::read_volatile(&reply.sender as *const u32) };
    out.recver = unsafe { core::ptr::read_volatile(&reply.recver as *const u32) };
    for i in 0..32 {
        out.payload[i] = unsafe { core::ptr::read_volatile(reply.payload.as_ptr().add(i)) };
    }
    out
}

/// 等待指定服务与操作码对应的回复。
/// **架构裁决 2026-08-16**：pm 发送的 CMD_SHUTDOWN 不得丢弃——收到即走
/// shutdown_flow（丢弃 = pm 永久等待死锁，J4 stash 教训）。
fn wait_service_reply(service: usize, cmd: u8) -> Message {
    loop {
        let reply = recv_reply();
        let sender = unsafe { core::ptr::read_volatile(&reply.sender as *const u32) } as usize;
        let echo = unsafe { core::ptr::read_volatile(reply.payload.as_ptr()) };
        if sender == service && echo == cmd {
            return reply;
        }
        if sender == PM_PID && echo == CMD_SHUTDOWN {
            shutdown_flow();
        }
        if !quiet() {
            putstr("[sos-services] service-vfs: unexpected message during service wait (payload[0]=");
            putdec(echo as usize);
            putstr(") — ignored\n");
        }
    }
}

fn payload_u32(msg: &Message, off: usize) -> u32 {
    // SAFETY：off 4 对齐；volatile 强制真实加载（跨 ecall 纪律，Task I 实测）。
    unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(off) as *const u32) }
}

fn payload_u64(msg: &Message, off: usize) -> u64 {
    (payload_u32(msg, off) as u64) | ((payload_u32(msg, off + 4) as u64) << 32)
}

fn ipc_err(label: &str, err: Error) -> lore_store::Error {
    putstr("[sos-services] service-vfs: store ");
    putstr(label);
    putstr(" send failed err ");
    putdec(err as usize);
    putstr("\n");
    lore_store::Error::Backend(lore_store::BackendError::new("vfs: store ipc send failed"))
}

fn store_code_to_vfs(code: u32) -> u32 {
    match code {
        STORE_ERR_BRANCH_NOT_FOUND => ERR_NOENT,
        STORE_ERR_BRANCH_EXISTS => ERR_EXISTS,
        STORE_ERR_INVALID_ARG => ERR_INVALID_ARG,
        STORE_ERR_NO_SPACE => ERR_NOSPC,
        _ => ERR_STORE,
    }
}

fn store_reply_err(label: &str, code: u32) -> lore_store::Error {
    if !quiet() {
        putstr("[sos-services] service-vfs: store ");
        putstr(label);
        putstr(" -> err ");
        putdec(code as usize);
        putstr(" (structured)\n");
    }
    match code {
        STORE_ERR_BRANCH_NOT_FOUND => LoreError::BranchNotFound {
            branch: String::new(),
        },
        STORE_ERR_BRANCH_EXISTS => LoreError::BranchExists {
            branch: String::new(),
        },
        STORE_ERR_INVALID_ARG => LoreError::InvalidArg("store invalid arg"),
        STORE_ERR_NO_SPACE => LoreError::Backend(LoreBackendError::NoSpace),
        _ => LoreError::Backend(LoreBackendError::new("vfs: store command failed")),
    }
}

/// 回复请求方：payload[0]=命令回显、[4..8]=err、[8..16]=值 0、[16..24]=值 1。
/// STAT 另写 [24..32]=mtime u64（⑦ rdtime；无则 0）。
fn reply(cmd: u8, code: u32, value0: u64, value1: u64) {
    reply_mtime(cmd, code, value0, value1, 0);
}

fn reply_mtime(cmd: u8, code: u32, value0: u64, value1: u64, mtime: u64) {
    // sender 由内核在 recv 期间写入——volatile。
    let sender = unsafe {
        core::ptr::read_volatile(&(*(RECV.0.get() as *const Message)).sender as *const u32)
    } as usize;
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = cmd;
    msg.payload[4..8].copy_from_slice(&code.to_le_bytes());
    msg.payload[8..16].copy_from_slice(&value0.to_le_bytes());
    msg.payload[16..24].copy_from_slice(&value1.to_le_bytes());
    msg.payload[24..32].copy_from_slice(&mtime.to_le_bytes());
    let err = syscall::ipc_send(sender, msg);
    if err != Error::Success {
        putstr("[sos-services] service-vfs: reply send failed err ");
        putdec(err as usize);
        putstr("\n");
    }
}

/// ADR-T2 / ADR-T5：向 PM 查询请求者在指定路径前缀样本（`QueryScope`）上的作用域化 Grant、四元组 `pkg_id` 及运行实例 `(slot+1, realm)`。
fn pm_cap_query(requester: usize, cap: u32, scope: QueryScope) -> (u32, u32, u8, u8) {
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
        putstr(" — deny (conservative)\n");
        return (Error::CapDenied as u32, 0, 0, 0);
    }
    loop {
        let r = recv_reply();
        let sender = unsafe { core::ptr::read_volatile(&r.sender as *const u32) } as usize;
        let echo = unsafe { core::ptr::read_volatile(r.payload.as_ptr()) };
        if sender == PM_PID && echo == CMD_CAP_QUERY_SCOPED {
            return match decode_scoped_query_reply(&r.payload) {
                Ok(qr) => (
                    Error::Success as u32,
                    u32::from(qr.principal.pkg_id),
                    qr.pkg_slot_plus_1,
                    qr.pkg_realm,
                ),
                Err(e) => (e as u32, 0, 0, 0),
            };
        }
        // **架构裁决 2026-08-16**：pm 的 CMD_SHUTDOWN 不得丢弃（同
        // wait_store_reply 纪律）。
        if sender == PM_PID && echo == CMD_SHUTDOWN {
            shutdown_flow();
        }
        if !quiet() {
            putstr("[sos-services] service-vfs: unexpected message during cap query (payload[0]=");
            putdec(echo as usize);
            putstr(") — ignored\n");
        }
    }
}

// ---- 错误映射与路径工具 ----

/// lore FsError → vfs 错误码。
fn fs_err_code(e: &FsError) -> u32 {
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
        FsError::NoSpace => ERR_NOSPC,
        FsError::BadPath { .. } => ERR_BADPATH,
    }
}

fn fs_err_name(code: u32) -> &'static str {
    match code {
        ERR_NOENT => "ENOENT",
        ERR_NOTDIR => "ENOTDIR",
        ERR_ISDIR => "EISDIR",
        ERR_EXISTS => "EEXIST",
        ERR_NOSPC => "ENOSPC",
        ERR_BADPATH => "EINVAL(bad path)",
        ERR_CAP_DENIED => "CapDenied",
        ERR_INVALID_ARG => "InvalidArg",
        ERR_STORE => "Store",
        ERR_NAMETOOLONG => "ENAMETOOLONG",
        ERR_ROFS => "EROFS",
        _ => "Unknown",
    }
}

/// 路径合法性 + 分量切分（'/' 起始、无空分量、无 `.`/`..`、无尾 '/'、
/// 长度 ≤ 128）。根 "/" 由调用方特判。
fn split_path(path: &str) -> Result<Vec<&str>, u32> {
    if path.len() > 128 {
        return Err(ERR_NAMETOOLONG);
    }
    if !path.starts_with('/') || path.ends_with('/') && path != "/" {
        return Err(ERR_BADPATH);
    }
    if path == "/" {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for c in path[1..].split('/') {
        if c.is_empty() || c == "." || c == ".." {
            return Err(ERR_BADPATH);
        }
        out.push(c);
    }
    Ok(out)
}

/// 打印路径至 `klog`。
fn put_path(path: &str) {
    putstr(path);
}

// ---- 主循环 ----

/// LayerFS 式 WorkspaceOverlay 运行时状态（惰性挂载在共享 CAS 快照根之上）。
struct VfsOverlayState {
    ws_id: u32,
    branch: String,
    overlay: WorkspaceOverlay,
}

struct LoreFs(UnsafeCell<Option<VfsOverlayState>>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for LoreFs {}
static LOREFS: LoreFs = LoreFs(UnsafeCell::new(None));

static BOOTSTRAPPED: Bootstrapped = Bootstrapped(Cell::new(false));

fn ensure_overlay() -> Result<&'static mut VfsOverlayState, FsError> {
    let slot = unsafe { &mut *LOREFS.0.get() };
    if slot.is_none() {
        let (_, wdata) = syscall::workspace(shared::WS_OP_SELF as usize, 0, 0);
        let ws_id = (wdata & 0xff) as u32;
        let store = StoreIpc::new();
        let branch = store.current_branch()?;
        let base_root = store.branch_root(&branch)?;
        let overlay = WorkspaceOverlay::mount(ws_id, &store, base_root)?.with_tree_cap(FS_CONTENT_MAX);
        *slot = Some(VfsOverlayState {
            ws_id,
            branch,
            overlay,
        });
        BOOTSTRAPPED.0.set(true);
    }
    Ok(slot.as_mut().unwrap())
}

fn overlay_state() -> &'static mut VfsOverlayState {
    unsafe { (*LOREFS.0.get()).as_mut().expect("overlay must be bootstrapped") }
}

fn vfs_err_code(e: &VfsError) -> u32 {
    match e {
        VfsError::NotFound => ERR_NOENT,
        VfsError::NotADirectory => ERR_NOTDIR,
        VfsError::IsADirectory => ERR_ISDIR,
        VfsError::AlreadyExists => ERR_EXISTS,
        VfsError::NoSpace => ERR_NOSPC,
        VfsError::BadPath => ERR_BADPATH,
        VfsError::NameTooLong => ERR_NAMETOOLONG,
        VfsError::ReadOnly => ERR_ROFS,
        VfsError::Backend => ERR_STORE,
    }
}

fn join_abs(parent: &str, name: &str) -> String {
    if parent == "/" {
        alloc::format!("/{name}")
    } else {
        alloc::format!("{parent}/{name}")
    }
}

fn kind_from_entry(k: EntryKind) -> NodeKind {
    match k {
        EntryKind::File => NodeKind::File,
        EntryKind::Dir => NodeKind::Dir,
    }
}

// ---- FS-VFS inode shims（仍住在本 bin；抽出 = FS-RAM / FS-LORE）----

struct LoreMount;
struct LoreNode {
    path: String,
}

impl FileSystem for LoreMount {
    fn name(&self) -> &'static str {
        "lorefs"
    }
    fn root_inode(&self) -> InodeRef {
        Rc::new(LoreNode {
            path: String::from("/"),
        })
    }
}

impl FileOps for LoreNode {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, VfsError> {
        let store = StoreIpc::new();
        let content = overlay_state()
            .overlay
            .read(&store, &self.path)
            .map_err(fs_to_vfs)?;
        let start = offset as usize;
        if start >= content.len() {
            return Ok(0);
        }
        let n = (content.len() - start).min(buf.len());
        buf[..n].copy_from_slice(&content[start..start + n]);
        Ok(n)
    }

    fn readdir_at(&self, offset: u64) -> Result<Vec<(String, NodeKind)>, VfsError> {
        let entries = overlay_state().overlay.ls(&self.path).map_err(fs_to_vfs)?;
        Ok(entries
            .into_iter()
            .skip(offset as usize)
            .map(|(n, k)| (n, kind_from_entry(k)))
            .collect())
    }
}

impl Inode for LoreNode {
    fn ino(&self) -> u64 {
        match overlay_state().overlay.stat_ino_hash(&self.path) {
            Ok((kind, obj)) => virtual_ino(&self.path, kind, &obj),
            Err(_) => 0,
        }
    }
    fn type_(&self) -> NodeKind {
        self.metadata().map(|m| m.kind).unwrap_or(NodeKind::File)
    }
    fn size(&self) -> u64 {
        self.metadata().map(|m| m.size).unwrap_or(0)
    }
    fn mtime(&self) -> u64 {
        self.metadata().map(|m| m.mtime).unwrap_or(0)
    }
    fn metadata(&self) -> Result<fs::vfs::NodeMeta, VfsError> {
        let ov = &overlay_state().overlay;
        let (kind, size, mtime) = ov.stat_meta(&self.path).map_err(fs_to_vfs)?;
        let (_, obj) = ov.stat_ino_hash(&self.path).map_err(fs_to_vfs)?;
        Ok(fs::vfs::NodeMeta {
            kind: kind_from_entry(kind),
            size,
            mtime,
            ino: virtual_ino(&self.path, kind, &obj),
        })
    }
    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        let child = join_abs(&self.path, name);
        overlay_state().overlay.stat_meta(&child).map_err(fs_to_vfs)?;
        Ok(Rc::new(LoreNode { path: child }))
    }
    fn create(&self, name: &str, kind: NodeKind) -> Result<InodeRef, VfsError> {
        let child = join_abs(&self.path, name);
        match kind {
            NodeKind::Dir => overlay_state()
                .overlay
                .mkdir(&child, syscall::time())
                .map_err(fs_to_vfs)?,
            NodeKind::File => overlay_state()
                .overlay
                .write(&child, &[], syscall::time())
                .map_err(fs_to_vfs)?,
        }
        Ok(Rc::new(LoreNode { path: child }))
    }
    fn unlink(&self, name: &str) -> Result<(), VfsError> {
        overlay_state()
            .overlay
            .rm(&join_abs(&self.path, name), syscall::time())
            .map_err(fs_to_vfs)
    }
}

fn fs_to_vfs(e: FsError) -> VfsError {
    match e {
        FsError::Store(_) => VfsError::Backend,
        FsError::NotFound { .. } => VfsError::NotFound,
        FsError::NotADirectory { .. } => VfsError::NotADirectory,
        FsError::IsADirectory { .. } => VfsError::IsADirectory,
        FsError::AlreadyExists { .. } => VfsError::AlreadyExists,
        FsError::NoSpace => VfsError::NoSpace,
        FsError::BadPath { .. } => VfsError::BadPath,
    }
}

/// 将显式外部挂载视图 `/mnt/disk[...]` 路由至底层 `fatfs`，保持 `/mnt` 根只读列举挂载子目录。
fn resolve_mount_target<'a>(fs_name: &'a str, rel: &'a str) -> (&'a str, &'a str) {
    if fs_name == "mntfs" {
        if rel == "/disk" {
            return ("fatfs", "/");
        }
        if rel.starts_with("/disk/") {
            return ("fatfs", &rel[5..]);
        }
    }
    (fs_name, rel)
}

#[derive(Clone, Copy)]
struct MntMount;

impl FileSystem for MntMount {
    fn name(&self) -> &'static str {
        "mntfs"
    }
    fn flags(&self) -> FsFlags {
        FsFlags::RDONLY
    }
    fn root_inode(&self) -> InodeRef {
        Rc::new(*self)
    }
}

impl FileOps for MntMount {
    fn readdir_at(&self, offset: u64) -> Result<Vec<(String, NodeKind)>, VfsError> {
        if offset > 0 || fat_ensure().is_err() {
            return Ok(Vec::new());
        }
        Ok(vec![(String::from("disk"), NodeKind::Dir)])
    }
}

impl Inode for MntMount {
    fn ino(&self) -> u64 {
        0x5_0000
    }
    fn type_(&self) -> NodeKind {
        NodeKind::Dir
    }
    fn size(&self) -> u64 {
        0
    }
    fn mtime(&self) -> u64 {
        0
    }
    fn lookup(&self, _name: &str) -> Result<InodeRef, VfsError> {
        Err(VfsError::NotFound)
    }
}

fn backend_fs<'a>(
    name: &str,
    tmpfs: &'a ramfs::RamFs,
    appfs: &'a images::AppFs,
    depsfs: &'a images::DepsFs,
) -> &'a dyn FileSystem {
    match name {
        "tmpfs" => tmpfs,
        "binfs" => &images::ImageFs::System,
        "pkgfs" => &images::ImageFs::Packages,
        "appfs" => appfs,
        "depsfs" => depsfs,
        "mntfs" => {
            static MNTM: MntMount = MntMount;
            &MNTM
        }
        "fatfs" => {
            static FATM: FatMount = FatMount;
            &FATM
        }
        _ => {
            static LORE: LoreMount = LoreMount;
            &LORE
        }
    }
}

struct FatMount;

impl FileSystem for FatMount {
    fn name(&self) -> &'static str {
        "fatfs"
    }
    fn flags(&self) -> FsFlags {
        FsFlags::empty()
    }
    fn root_inode(&self) -> InodeRef {
        // SAFETY：fat_ensure 之后才 walk。
        unsafe {
            (*FAT.0.get())
                .as_ref()
                .expect("fatfs not mounted")
                .root_inode()
        }
    }
}

fn bounce_off() -> u32 {
    VFS_FAT_BOUNCE_OFF as u32
}

fn vfs_pool_hpa() -> usize {
    sos_services::bump::arena_block_gpa()
}

fn fat_read512(lba: u64, buf: &mut [u8]) -> Result<(), BlkIoError> {
    if buf.len() != BLOCK_SIZE {
        return Err(BlkIoError::Io);
    }
    let hpa = vfs_pool_hpa();
    if hpa == 0 || hpa == VFS_CACHE_VA {
        return Err(BlkIoError::Io);
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = BLK_CMD_READ;
    msg.payload[4..12].copy_from_slice(&lba.to_le_bytes());
    msg.payload[12..20].copy_from_slice(&(hpa as u64).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&bounce_off().to_le_bytes());
    msg.payload[DISK_ID_OFF_RW..DISK_ID_OFF_RW + 4].copy_from_slice(&DISK_VIRTIO.to_le_bytes());
    let err = syscall::ipc_send(BLK_PID, msg);
    if err != Error::Success {
        return Err(BlkIoError::Io);
    }
    let reply = wait_blk_reply(BLK_CMD_READ);
    if payload_u32(&reply, 4) != BLK_OK {
        return Err(BlkIoError::Io);
    }
    let src = unsafe { core::slice::from_raw_parts(VFS_FAT_BOUNCE_VA as *const u8, BLOCK_SIZE) };
    buf.copy_from_slice(src);
    Ok(())
}

fn fat_write512(lba: u64, buf: &[u8]) -> Result<(), BlkIoError> {
    if buf.len() != BLOCK_SIZE {
        return Err(BlkIoError::Io);
    }
    let hpa = vfs_pool_hpa();
    if hpa == 0 || hpa == VFS_CACHE_VA {
        return Err(BlkIoError::Io);
    }
    {
        let dst = unsafe { core::slice::from_raw_parts_mut(VFS_FAT_BOUNCE_VA as *mut u8, BLOCK_SIZE) };
        dst.copy_from_slice(buf);
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = BLK_CMD_WRITE;
    msg.payload[4..12].copy_from_slice(&lba.to_le_bytes());
    msg.payload[12..20].copy_from_slice(&(hpa as u64).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&bounce_off().to_le_bytes());
    msg.payload[DISK_ID_OFF_RW..DISK_ID_OFF_RW + 4].copy_from_slice(&DISK_VIRTIO.to_le_bytes());
    if syscall::ipc_send(BLK_PID, msg) != Error::Success {
        return Err(BlkIoError::Io);
    }
    let reply = wait_blk_reply(BLK_CMD_WRITE);
    if payload_u32(&reply, 4) != BLK_OK {
        return Err(BlkIoError::Io);
    }
    Ok(())
}

fn wait_blk_reply(cmd: u8) -> Message {
    loop {
        let reply = recv_reply();
        let sender = unsafe { core::ptr::read_volatile(&reply.sender as *const u32) } as usize;
        let echo = unsafe { core::ptr::read_volatile(reply.payload.as_ptr()) };
        if sender == BLK_PID && echo == cmd {
            return reply;
        }
        if sender == PM_PID && echo == CMD_SHUTDOWN {
            shutdown_flow();
        }
        if !quiet() {
            putstr("[sos-services] service-vfs: unexpected message during blk wait (payload[0]=");
            putdec(echo as usize);
            putstr(") — ignored\n");
        }
    }
}

fn fat_ensure() -> Result<(), VfsError> {
    // SAFETY：单 hart。
    if unsafe { (*FAT.0.get()).is_some() } {
        return Ok(());
    }
    let hpa = vfs_pool_hpa();
    if hpa == 0 || hpa == VFS_CACHE_VA {
        putstr("[sos-services] service-vfs: fatfs mount refused: VFS_HPA missing or stash\n");
        return Err(VfsError::Backend);
    }
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = BLK_CMD_SIZE;
    msg.payload[DISK_ID_OFF_SIZE..DISK_ID_OFF_SIZE + 4].copy_from_slice(&DISK_VIRTIO.to_le_bytes());
    if syscall::ipc_send(BLK_PID, msg) != Error::Success {
        return Err(VfsError::Backend);
    }
    let reply = wait_blk_reply(BLK_CMD_SIZE);
    if payload_u32(&reply, 4) != BLK_OK {
        return Err(VfsError::Backend);
    }
    let nsectors = payload_u64(&reply, 8);
    if nsectors == 0 {
        return Err(VfsError::NotFound);
    }
    let mut sec0 = [0u8; 512];
    if fat_read512(0, &mut sec0).is_err() {
        return Err(VfsError::Backend);
    }
    let base = fat_volume_lba(&sec0);
    let vis = nsectors.saturating_sub(base);
    if vis == 0 {
        return Err(VfsError::Backend);
    }
    let storage = BlkStorage::new(vis, base, fat_read512, Some(fat_write512));
    let fs = FatFs::mount(storage)?;
    unsafe { *FAT.0.get() = Some(fs) };
    putstr("[service-vfs] fatfs mounted /mnt/disk (disk_id=1, ");
    putdec(vis as usize);
    putstr(" sectors, part lba ");
    putdec(base as usize);
    putstr(")\n");
    Ok(())
}

/// 服务入口（entry.S 清 bss、设链接栈后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    // 三模式 debug 分级（2026-08-17）：boot 行 = N1 例外证据行——'D'/'V'
    // 打印（interactive-debug 判定锚点）、'N' 纯净静默。
    if !clean() {
        putstr("[sos-services] service-vfs: boot at VA 0x40000000 (well-known VFS; image materialized by pm from ramdisk stash 0x8A200000 into MM pool block, writable state in image .bss — no separate MM block, D51/D52)\n");
    }

    // 等 pm 的 GO（创建 + 镜像复制完成后发送）。用 RECV 静态缓冲接收——
    // 内核在 recv 时写入 recver 字段（= 本进程 pid），own_pid() 依赖它
    // （register_as_provider 用 own_pid() 注册真实 pid：VERIFY 下 vfs 落
    // 首个空闲槽而非 VFS_PID，架构裁决 2026-08-16）。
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
    putstr("[service-vfs] ready (mounts: /, /tmp, /mnt, /app, /deps, /bin, /pkg, /trash, /shadow)\n");
    let tmpfs = ramfs::RamFs::new();
    register_as_provider();
    sos_services::schema::publish_schema(NAME_VFS, sos_services::vfs_protocol::VFS_PID, sos_services::schema::VFS_OPS);

    loop {
        // Finish the in-flight request before detaching its arena: it might
        // already hold the process identity and still be waiting for an MM map.
        if let Some(id) = PENDING_RELEASE.0.take() {
            release_package_tmp(PM_PID, id);
        }
        // cap/store/blk 等待可嵌套进入 shutdown_flow 并重用 RECV。
        // 按原 ecall 读取纪律形成完整 owned 请求后，才进入 handler。
        let msg = {
            let recv = recv_msg_mut();
            let err = syscall::ipc_recv(recv);
            if err != Error::Success {
                putstr("[sos-services] service-vfs: recv error ");
                putdec(err as usize);
                putstr(" — continue\n");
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
            CMD_RELEASE_PKG_TMP => release_package_tmp(msg.sender as usize, payload_u32(&msg, 8)),
            CMD_LS | CMD_STAT | CMD_READ | CMD_WRITE | CMD_MKDIR | CMD_RM | CMD_SNAPSHOT
            | CMD_ROLLBACK | CMD_COMMIT_OVERLAY | CMD_DISCARD_OVERLAY | CMD_MERGE_BRANCH
            | CMD_OVERLAY_STATUS | CMD_LIST_BRANCHES | CMD_INIT_TEMPLATE | CMD_FORK_CHILD
            | CMD_HANDOFF_FILE | CMD_TRASH_BRANCH | CMD_RESTORE_TRASH | CMD_PURGE_TRASH
            | CMD_SET_SYNC_CLASS | CMD_GET_SYNC_CLASS | CMD_LIST_SYNC_MARKERS
            | CMD_ARCHIVE_EXPORT | CMD_ARCHIVE_IMPORT | CMD_SYNC_EXPORT_DELTA
            | CMD_SYNC_IMPORT_DELTA | CMD_DROP_SHADOW | CMD_SYNC_ADV_BUILD
            | CMD_SYNC_WANT_BUILD | CMD_SYNC_DELTA_FROM_WANT | CMD_SYNC_APPLY_RAW_DELTA
            | CMD_GC_COMPACT | CMD_VOLUME_USAGE | CMD_WS_ENV_LOAD | CMD_WS_ENV_COMMIT => {
                handle_fs(cmd, &msg, &tmpfs)
            }
            CMD_SHUTDOWN => {
                if msg.sender as usize != PM_PID {
                    reply(CMD_SHUTDOWN, ERR_CAP_DENIED, 0, 0);
                    continue;
                }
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

/// pm → vfs 的 CMD_SHUTDOWN：停止受理新 FS 请求，等待 pm 批准退出。
/// 主循环与 store/cap 等待循环共用——**架构裁决 2026-08-16**：等待循环
/// 不得丢弃 pm 发送的 shutdown（丢弃 = pm 永久等待死锁，J4 stash 教训）。
fn shutdown_flow() -> ! {
    if !quiet() {
        putstr("[sos-services] service-vfs: shutdown received from pm — pm exit protocol (D43)\n");
    }
    let mut req = Message::new();
    req.payload[0] = CMD_EXIT_REQUEST;
    let send_err = syscall::ipc_send(PM_PID, &req);
    if !quiet() {
        putstr("[sos-services] service-vfs: exit_request sent to service-pm (pid 1), err ");
        putdec(send_err as usize);
        putstr("\n");
    }
    wait_exit_approval()
}

/// D42：注册自身为进程 provider「vfs 」。注册载荷的 pid 字段用
/// **own_pid()**（真实落位——VERIFY 下 vfs 落首个空闲槽 5、NORMAL 下
/// slot 13；硬编码 VFS_PID 在 VERIFY 会注册错误 pid，架构裁决
/// 2026-08-16）；条目经 pm 退出流程注销。
fn register_as_provider() {
    let mut req = Message::new();
    req.payload[0] = CMD_REGISTER;
    req.payload[4..8].copy_from_slice(&NAME_VFS.to_le_bytes());
    req.payload[8..12].copy_from_slice(&(own_pid() as u32).to_le_bytes());
    let err = syscall::ipc_send(IP_PID, &req);
    if err != Error::Success {
        putstr("[sos-services] service-vfs: provider register send failed err ");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
    loop {
        let reply = recv_reply();
        let echo = unsafe { core::ptr::read_volatile(reply.payload.as_ptr()) };
        if echo == CMD_REGISTER {
            let reply_err = payload_u32(&reply, 4);
            if reply_err != 0 {
                putstr("[sos-services] service-vfs: provider register FAIL err ");
                putdec(reply_err as usize);
                putstr("\n");
                loop {}
            }
            break;
        }
        if !quiet() {
            putstr("[sos-services] service-vfs: unexpected message during provider register (payload[0]=");
            putdec(echo as usize);
            putstr(") — ignored\n");
        }
    }
    // run.sh NORMAL 判定证据行（FS-1：D42 统一键空间条目）——N1 例外保留；
    // 三模式 debug 分级（2026-08-17）：'D'/'V' 打印、'N' 纯净静默。
    if !clean() {
        putstr("[sos-services] service-vfs: registered provider 'vfs ' pid ");
        putdec(own_pid());
        putstr(" (unified key space, D42) — path router for / (lorefs) + /tmp (tmpfs)\n");
    }
}

/// 等 pm 批准并退出；晚到的 FS 请求返回不可用，不再借用文件系统实例。
fn wait_exit_approval() -> ! {
    loop {
        let msg = recv_msg_mut();
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            putstr("[sos-services] service-vfs: recv error ");
            putdec(err as usize);
            putstr(" — continue\n");
            continue;
        }
        let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) };
        let cmd = unsafe { core::ptr::read_volatile(msg.payload.as_ptr()) };
        if sender as usize == PM_PID && cmd == CMD_EXIT_REQUEST {
            if !quiet() {
                putstr("[sos-services] service-vfs: exit granted by service-pm — kernel exit (pm protocol final step)\n");
            }
            syscall::process_exit();
        }
        match cmd {
            CMD_MOUNTS => handle_mounts(),
            CMD_LS | CMD_STAT | CMD_READ | CMD_WRITE | CMD_MKDIR | CMD_RM | CMD_SNAPSHOT
            | CMD_ROLLBACK | CMD_COMMIT_OVERLAY | CMD_DISCARD_OVERLAY | CMD_MERGE_BRANCH
            | CMD_OVERLAY_STATUS | CMD_LIST_BRANCHES | CMD_INIT_TEMPLATE | CMD_FORK_CHILD
            | CMD_HANDOFF_FILE | CMD_TRASH_BRANCH | CMD_RESTORE_TRASH | CMD_PURGE_TRASH
            | CMD_SET_SYNC_CLASS | CMD_GET_SYNC_CLASS | CMD_LIST_SYNC_MARKERS
            | CMD_ARCHIVE_EXPORT | CMD_ARCHIVE_IMPORT | CMD_SYNC_EXPORT_DELTA
            | CMD_SYNC_IMPORT_DELTA | CMD_DROP_SHADOW | CMD_SYNC_ADV_BUILD
            | CMD_SYNC_WANT_BUILD | CMD_SYNC_DELTA_FROM_WANT | CMD_SYNC_APPLY_RAW_DELTA
            | CMD_GC_COMPACT | CMD_VOLUME_USAGE | CMD_WS_ENV_LOAD | CMD_WS_ENV_COMMIT => {
                reply(cmd, ERR_STORE, 0, 0)
            }
            CMD_SHUTDOWN => {
                if sender as usize != PM_PID {
                    reply(CMD_SHUTDOWN, ERR_CAP_DENIED, 0, 0);
                }
            }
            other => {
                if !quiet() {
                    putstr("[sos-services] service-vfs: command ");
                    putdec(other as usize);
                    putstr(" during exit approval wait — ignored\n");
                }
            }
        }
    }
}

/// 挂载表查询（公共元数据，无 cap 拦截）。
fn handle_mounts() {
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
    putstr(" (read-only branch views) (D51/W5/D3)\n");
    reply(CMD_MOUNTS, ERR_SUCCESS, fs::vfs::mounts::STATIC_MOUNTS.len() as u64, 0);
}

/// FS 命令公共前置：载荷边界与工作块归属映射（ADR-T4）→ 路径前缀作用域化 Grant 校验（ADR-T5）→ UTF-8 校验 → 分发。
fn handle_fs(cmd: u8, msg: &Message, tmpfs: &ramfs::RamFs) {
    let sender = msg.sender as usize;
    let read_for = msg.payload[sos_services::vfs_protocol::READ_FOR_PID_OFF] as usize;
    let requester = if sender == PM_PID && cmd == CMD_READ && read_for != 0 {
        read_for
    } else {
        sender
    };

    // ---- 客户端区块边界与归属映射（ADR-T4）----
    let hpa = payload_u64(msg, 4) as usize;
    let path_off = payload_u32(msg, 12) as usize;
    let path_len = payload_u32(msg, 16) as usize;
    let data_off = payload_u32(msg, 20) as usize;
    let data_len = payload_u32(msg, 24) as usize;
    if (hpa == 0
        && !matches!(
            cmd,
            CMD_LS
                | CMD_STAT
                | CMD_READ
                | CMD_WRITE
                | CMD_MKDIR
                | CMD_RM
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
        ))
        || path_len > shared::app_fs::PATH_MAX
        || data_len > FS_CONTENT_MAX
    {
        putstr("[sos-services] service-vfs: request = InvalidArg (block/path/len)\n");
        reply(cmd, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let io_off = if matches!(
        cmd,
        CMD_READ
            | CMD_WRITE
            | CMD_LIST_BRANCHES
            | CMD_INIT_TEMPLATE
            | CMD_SET_SYNC_CLASS
            | CMD_WS_ENV_COMMIT
    ) {
        payload_u32(msg, 28)
    } else {
        0
    };
    let (path_off, data_off) = if hpa == 0 {
        (sos_services::vfs_protocol::PATH_OFF, DATA_OFF)
    } else {
        (path_off, data_off)
    };
    let hpa = match mm_map_client(hpa, sender) {
        Ok(resolved) => resolved,
        Err(map_err) => {
            reply(cmd, map_err, 0, 0);
            return;
        }
    };

    let mut path_buf = [0u8; 129];
    block_read(path_off, &mut path_buf[..path_len]);

    // ---- 路径前缀作用域化 Grant 拦截（ADR-T5；整分支级管理命令要求根前缀 `/`）----
    let needed = match cmd {
        CMD_LS
        | CMD_STAT
        | CMD_READ
        | CMD_OVERLAY_STATUS
        | CMD_LIST_BRANCHES
        | CMD_GET_SYNC_CLASS
        | CMD_LIST_SYNC_MARKERS
        | CMD_SYNC_ADV_BUILD
        | CMD_SYNC_WANT_BUILD
        | CMD_SYNC_DELTA_FROM_WANT
        | CMD_VOLUME_USAGE
        | CMD_WS_ENV_LOAD => CAP_FS_READ,
        _ => CAP_FS_WRITE,
    };
    let is_path_scoped_cmd = matches!(
        cmd,
        CMD_LS
            | CMD_STAT
            | CMD_READ
            | CMD_WRITE
            | CMD_MKDIR
            | CMD_RM
            | CMD_SET_SYNC_CLASS
            | CMD_GET_SYNC_CLASS
    );
    let cap_scope = if is_path_scoped_cmd {
        QueryScope::path_from_raw(&path_buf[..path_len])
    } else {
        QueryScope::path_from_raw(b"/")
    };
    let (cap_err, package_id, pkg_slot_plus_1, pkg_realm) =
        pm_cap_query(requester, needed, cap_scope);
    if cap_err != Error::Success as u32 {
        syscall::unmap_block(own_pid(), SCRATCH_VA);
        let op = if needed == CAP_FS_READ {
            "read"
        } else {
            "write"
        };
        putstr("[service-vfs] ");
        putstr(op);
        putstr(" CapDenied: pid ");
        putdec(requester);
        putstr(" lacks CAP_FS_");
        putstr(if needed == CAP_FS_READ {
            "READ"
        } else {
            "WRITE"
        });
        putstr("\n");
        reply(cmd, ERR_CAP_DENIED, 0, 0);
        return;
    }
    if matches!(
        cmd,
        CMD_ARCHIVE_EXPORT | CMD_ARCHIVE_IMPORT | CMD_SYNC_EXPORT_DELTA | CMD_SYNC_IMPORT_DELTA
    ) && pm_cap_query(requester, CAP_FS_READ, cap_scope).0 != Error::Success as u32
    {
        syscall::unmap_block(own_pid(), SCRATCH_VA);
        reply(cmd, ERR_CAP_DENIED, 0, 0);
        return;
    }

    // SAFETY：请求处理期内写入（handle_fs 串行）。
    unsafe { *CLIENT_HPA.0.get() = hpa };

    let path = match core::str::from_utf8(&path_buf[..path_len]) {
        Ok(p) => p,
        Err(_) => {
            syscall::unmap_block(own_pid(), SCRATCH_VA);
            putstr("[sos-services] service-vfs: path not UTF-8 = EINVAL\n");
            reply(cmd, ERR_BADPATH, 0, 0);
            return;
        }
    };

    dispatch(
        requester,
        package_id,
        pkg_slot_plus_1,
        pkg_realm,
        cmd,
        path,
        data_off,
        data_len,
        io_off,
        tmpfs,
    );

    syscall::unmap_block(own_pid(), SCRATCH_VA);
}

/// 本进程 pid（内核在 recv 时填写 recver——RECV 静态的 recver 字段 =
/// 本进程自身 pid；VERIFY 下 vfs 落首个空闲槽、NORMAL 下落 slot 13）。
fn own_pid() -> usize {
    unsafe {
        core::ptr::read_volatile(&(*(RECV.0.get() as *const Message)).recver as *const u32) as usize
    }
}

/// 命令分发（客户端区块已映射；路径已校验 UTF-8）。
///
/// Linux VFS 形（Tolaria《Linux 文件系统》：path_init → link_path_walk →
/// 末组件）。这里：`split_path` 校验 → `match_mount` 选 super → `walk`
/// 逐级 `lookup`。`file`/`dentry` 本波不做。snapshot/rollback 仍是
/// lore 分支，不进 inode。
///
/// WRITE 仍走既有 `fs_write`/`tmp_write`：一次 lore 提交（多一次
/// create 空文件会改 tip seq），ENOSPC 文案逐字。
#[allow(clippy::too_many_arguments)]
fn dispatch(
    requester: usize,
    package_id: u32,
    pkg_slot_plus_1: u8,
    pkg_realm: u8,
    cmd: u8,
    path: &str,
    data_off: usize,
    data_len: usize,
    io_off: u32,
    tmpfs: &ramfs::RamFs,
) {
    if package_id != 0
        && !matches!(
            cmd,
            CMD_LS
                | CMD_STAT
                | CMD_READ
                | CMD_WRITE
                | CMD_MKDIR
                | CMD_RM
                | CMD_SET_SYNC_CLASS
                | CMD_GET_SYNC_CLASS
        )
    {
        reply(cmd, ERR_CAP_DENIED, 0, 0);
        return;
    }
    match cmd {
        CMD_SNAPSHOT => {
            fs_snapshot(path);
            return;
        }
        CMD_ROLLBACK => {
            fs_rollback(path);
            return;
        }
        CMD_COMMIT_OVERLAY => {
            fs_commit_overlay(path);
            return;
        }
        CMD_DISCARD_OVERLAY => {
            fs_discard_overlay();
            return;
        }
        CMD_MERGE_BRANCH => {
            fs_merge_branch(path);
            return;
        }
        CMD_OVERLAY_STATUS => {
            fs_overlay_status(data_off);
            return;
        }
        CMD_LIST_BRANCHES => {
            fs_list_branches(io_off, data_off);
            return;
        }
        CMD_INIT_TEMPLATE => {
            fs_init_template(io_off, data_off, data_len);
            return;
        }
        CMD_FORK_CHILD => {
            fs_fork_child(path);
            return;
        }
        CMD_HANDOFF_FILE => {
            fs_handoff_file(requester, data_off, data_len);
            return;
        }
        CMD_TRASH_BRANCH => {
            fs_trash_branch(path);
            return;
        }
        CMD_RESTORE_TRASH => {
            fs_restore_trash(data_off, data_len);
            return;
        }
        CMD_PURGE_TRASH => {
            fs_purge_trash(path);
            return;
        }
        CMD_LIST_SYNC_MARKERS => {
            fs_list_sync_markers(data_off);
            return;
        }
        CMD_ARCHIVE_EXPORT => {
            fs_archive_export(requester, data_off, data_len, tmpfs);
            return;
        }
        CMD_ARCHIVE_IMPORT => {
            fs_import_cmd(requester, CMD_ARCHIVE_IMPORT, STORE_CMD_IMPORT_ARCHIVE, data_off, data_len, tmpfs);
            return;
        }
        CMD_SYNC_EXPORT_DELTA => {
            fs_sync_export_delta(requester, data_off, data_len, tmpfs);
            return;
        }
        CMD_SYNC_IMPORT_DELTA => {
            fs_import_cmd(requester, CMD_SYNC_IMPORT_DELTA, STORE_CMD_SYNC_APPLY_DELTA, data_off, data_len, tmpfs);
            return;
        }
        CMD_DROP_SHADOW => {
            fs_drop_shadow(path);
            return;
        }
        CMD_SYNC_ADV_BUILD => {
            fs_sync_adv_build(path, data_off);
            return;
        }
        CMD_SYNC_WANT_BUILD => {
            fs_sync_want_build(data_off, data_len);
            return;
        }
        CMD_SYNC_DELTA_FROM_WANT => {
            fs_sync_delta_from_want(path, data_off, data_len);
            return;
        }
        CMD_SYNC_APPLY_RAW_DELTA => {
            fs_sync_apply_raw_delta(path, data_off, data_len);
            return;
        }
        CMD_GC_COMPACT => {
            fs_store_passthrough(CMD_GC_COMPACT, STORE_CMD_GC_COMPACT);
            return;
        }
        CMD_VOLUME_USAGE => {
            fs_store_passthrough(CMD_VOLUME_USAGE, STORE_CMD_VOLUME_USAGE);
            return;
        }
        CMD_WS_ENV_LOAD => {
            fs_ws_env_load(data_off);
            return;
        }
        CMD_WS_ENV_COMMIT => {
            fs_ws_env_commit(io_off, data_off, data_len);
            return;
        }
        _ => {}
    }

    if let Err(code) = split_path(path) {
        put_path_err(cmd, path, code);
        reply(cmd, code, 0, 0);
        return;
    }

    let package_owner = if package_id == 0 {
        None
    } else {
        let Some(package) = boot_catalog().and_then(|c| c.get(package_id as usize - 1)) else {
            reply(cmd, ERR_CAP_DENIED, 0, 0);
            return;
        };
        Some(PackageOwner {
            source: package.source,
            name: package.name,
        })
    };
    let Some(space) = space(path, package_owner) else {
        reply(cmd, ERR_CAP_DENIED, 0, 0);
        return;
    };
    match space {
        Space::Trash { entry } => {
            dispatch_ro_branch_space(TRASH_PREFIX, requester, cmd, path, entry, data_off, data_len, io_off);
            return;
        }
        Space::Shadow { entry } => {
            dispatch_ro_branch_space(SHADOW_PREFIX, requester, cmd, path, entry, data_off, data_len, io_off);
            return;
        }
        _ => {}
    }
    if matches!(space, Space::Safe | Space::PackageSafe { .. }) && requester != PM_PID {
        if pm_cap_query(requester, CAP_SAFE_ACCESS, QueryScope::path_from_raw(path.as_bytes())).0
            != Error::Success as u32
        {
            putstr("[sos-services] service-vfs: /safe CapDenied: pid ");
            putdec(requester);
            putstr(" lacks timeboxed CAP_SAFE_ACCESS\n");
            reply(cmd, ERR_CAP_DENIED, 0, 0);
            return;
        }
    }
    if matches!(cmd, CMD_SET_SYNC_CLASS | CMD_GET_SYNC_CLASS) {
        if matches!(space, Space::PackageSafe { .. }) {
            if cmd == CMD_SET_SYNC_CLASS {
                reply(cmd, ERR_ROFS, 0, 0);
            } else {
                reply(cmd, ERR_SUCCESS, shared::app_fs::SYNC_CLASS_LOCAL_ONLY as u64, 0);
            }
            return;
        }
        let Some((raw_fs_name, _, raw_rel)) = match_mount(path) else {
            reply(cmd, ERR_BADPATH, 0, 0);
            return;
        };
        let (fs_name, rel) = resolve_mount_target(raw_fs_name, raw_rel);
        if cmd == CMD_SET_SYNC_CLASS {
            if fs_name != "lorefs" {
                let code = if matches!(fs_name, "binfs" | "pkgfs" | "appfs" | "depsfs" | "mntfs") {
                    ERR_ROFS
                } else {
                    ERR_INVALID_ARG
                };
                reply(cmd, code, 0, 0);
                return;
            }
            if io_off > shared::app_fs::SYNC_CLASS_LOCAL_ONLY {
                reply(cmd, ERR_INVALID_ARG, 0, 0);
                return;
            }
            match store_sync_path_cmd(STORE_CMD_SET_SYNC_CLASS, io_off as u8, rel) {
                Ok(_) => reply(cmd, ERR_SUCCESS, 0, 0),
                Err(code) => reply(cmd, code, 0, 0),
            }
        } else if fs_name != "lorefs" {
            reply(cmd, ERR_SUCCESS, shared::app_fs::SYNC_CLASS_LOCAL_ONLY as u64, 0);
        } else {
            match store_sync_path_cmd(STORE_CMD_GET_SYNC_CLASS, 0, rel) {
                Ok(class) => reply(cmd, ERR_SUCCESS, class, 0),
                Err(code) => reply(cmd, code, 0, 0),
            }
        }
        return;
    }

    let Some((raw_fs_name, _prefix, raw_rel)) = match_mount(path) else {
        put_path_err(cmd, path, ERR_BADPATH);
        reply(cmd, ERR_BADPATH, 0, 0);
        return;
    };
    let (fs_name, rel) = resolve_mount_target(raw_fs_name, raw_rel);
    let appfs = images::AppFs {
        slot_plus_1: pkg_slot_plus_1,
        realm: pkg_realm,
    };
    let depsfs = images::DepsFs {
        slot_plus_1: pkg_slot_plus_1,
        realm: pkg_realm,
    };
    let private_tmp;
    let private_safe;
    let (tmpfs, rel) = match space {
        Space::PackageTmp { suffix } => {
            private_tmp = PACKAGE_TEMPS.0.borrow_mut().mount(package_id)
                .expect("catalog name id");
            (&private_tmp, suffix)
        }
        Space::PackageSafe {
            source,
            name,
            suffix,
        } => {
            if suffix.is_empty() && matches!(cmd, CMD_RM | CMD_MKDIR | CMD_WRITE) {
                reply(cmd, if cmd == CMD_MKDIR { ERR_EXISTS } else { ERR_ISDIR }, 0, 0);
                return;
            }
            private_safe = match ensure_overlay().and_then(|state| {
                spaces::safe_backing(&mut state.overlay, source, name, suffix, syscall::time())
            }) {
                Ok(path) => path,
                Err(e) => {
                    reply(cmd, fs_err_code(&e), 0, 0);
                    return;
                }
            };
            (tmpfs, private_safe.as_str())
        }
        _ => (tmpfs, rel),
    };
    let is_tmp = fs_name == "tmpfs";
    let is_disk = fs_name == "fatfs";

    if is_disk {
        if let Err(e) = fat_ensure() {
            reply(cmd, vfs_err_code(&e), 0, 0);
            return;
        }
    }

    if matches!(cmd, CMD_WRITE | CMD_MKDIR | CMD_RM)
        && backend_fs(fs_name, tmpfs, &appfs, &depsfs)
            .flags()
            .contains(FsFlags::RDONLY)
    {
        putstr("[sos-services] service-vfs: ");
        put_path(path);
        putstr(" = EROFS (RDONLY)\n");
        reply(cmd, ERR_ROFS, 0, 0);
        return;
    }

    if fs_name == "lorefs" {
        if let Err(e) = ensure_overlay() {
            putstr("[sos-services] service-vfs: overlay bootstrap failed: ");
            putstr(&alloc::format!("{}", e));
            putstr("\n");
            reply(cmd, fs_err_code(&e), 0, 0);
            return;
        }
    }

    let fs = backend_fs(fs_name, tmpfs, &appfs, &depsfs);
    match cmd {
        CMD_LS => dispatch_ls(path, fs, rel, is_tmp),
        CMD_STAT => dispatch_stat(path, fs, rel, is_tmp),
        CMD_READ => dispatch_read(path, fs, rel, is_tmp, io_off, data_len as u32, data_off),
        CMD_WRITE => {
            // 末组件 create-on-write 留在既有写路径（单次 commit / ENOSPC）。
            if is_tmp {
                tmp_write(tmpfs, path, rel, data_off, data_len, io_off);
            } else if is_disk {
                disk_write(fs, rel, data_off, data_len, io_off);
            } else {
                fs_write(path, rel, data_off, data_len, io_off);
            }
        }
        CMD_MKDIR => dispatch_mkdir(path, fs, rel, is_tmp, tmpfs),
        CMD_RM => dispatch_rm(path, fs, rel, is_tmp),
        _ => reply(cmd, ERR_INVALID_ARG, 0, 0),
    }
}

fn dispatch_ls(path: &str, fs: &dyn FileSystem, rel: &str, is_tmp: bool) {
    let node = match walk(fs, rel) {
        Ok(n) => n,
        Err(e) => {
            // tmpfs LS 文件/中途非目录：旧实现 want_dir → ENOENT，无日志。
            let code = if is_tmp { ERR_NOENT } else { vfs_err_code(&e) };
            if !is_tmp {
                put_path_err(CMD_LS, path, code);
            }
            reply(CMD_LS, code, 0, 0);
            return;
        }
    };
    if node.type_() == NodeKind::File {
        if is_tmp {
            reply(CMD_LS, ERR_NOENT, 0, 0);
        } else {
            put_path_err(CMD_LS, path, ERR_NOTDIR);
            reply(CMD_LS, ERR_NOTDIR, 0, 0);
        }
        return;
    }
    let mut entries = match node.readdir_at(0) {
        Ok(e) => e,
        Err(e) => {
            if !is_tmp {
                put_path_err(CMD_LS, path, vfs_err_code(&e));
            }
            reply(
                CMD_LS,
                if is_tmp { ERR_NOENT } else { vfs_err_code(&e) },
                0,
                0,
            );
            return;
        }
    };
    if path == "/" {
        for &(prefix, _) in fs::vfs::mounts::STATIC_MOUNTS {
            let name = &prefix[1..];
            if name.is_empty() {
                continue;
            }
            if let Some((_, kind)) = entries.iter_mut().find(|(n, _)| n == name) {
                *kind = NodeKind::Dir;
            } else {
                entries.push((String::from(name), NodeKind::Dir));
            }
        }
        for vdir in ["trash", "shadow"] {
            if let Some((_, kind)) = entries.iter_mut().find(|(n, _)| n == vdir) {
                *kind = NodeKind::Dir;
            } else {
                entries.push((String::from(vdir), NodeKind::Dir));
            }
        }
    }
    let mut out = String::new();
    for (n, k) in &entries {
        format_dirent(n, *k, &mut out);
    }
    let bytes = out.as_bytes();
    if bytes.len() > sos_services::store_protocol::MEGAPAGE - DATA_OFF {
        reply(CMD_LS, ERR_NOSPC, 0, 0);
        return;
    }
    block_write(DATA_OFF, bytes);
    if is_tmp {
        if !clean() {
            putstr("[sos-services] service-vfs: ls ");
            put_path(path);
            putstr(" -> ");
            putdec(entries.len());
            putstr(" entries (tmpfs, volatile)\n");
        }
    } else if !quiet() {
        putstr("[sos-services] service-vfs: ls ");
        put_path(path);
        putstr(" -> ");
        putdec(entries.len());
        putstr(" entries (");
        putstr(fs.name());
        putstr(")\n");
    }
    reply(
        CMD_LS,
        ERR_SUCCESS,
        bytes.len() as u64,
        entries.len() as u64,
    );
}

fn dispatch_stat(path: &str, fs: &dyn FileSystem, rel: &str, is_tmp: bool) {
    match walk(fs, rel) {
        Ok(n) => {
            let meta = match n.metadata() {
                Ok(m) => m,
                Err(e) => {
                    if !is_tmp {
                        put_path_err(CMD_STAT, path, vfs_err_code(&e));
                    }
                    reply(CMD_STAT, vfs_err_code(&e), 0, 0);
                    return;
                }
            };
            let kind = if meta.kind == NodeKind::Dir {
                EntryKind::Dir as u64
            } else {
                EntryKind::File as u64
            };
            let size = if meta.kind == NodeKind::Dir {
                0
            } else {
                meta.size
            };
            reply_mtime(CMD_STAT, ERR_SUCCESS, kind, size, meta.mtime);
        }
        Err(e) => {
            if !is_tmp {
                put_path_err(CMD_STAT, path, vfs_err_code(&e));
            }
            reply(CMD_STAT, vfs_err_code(&e), 0, 0);
        }
    }
}

fn dispatch_read(
    path: &str, fs: &dyn FileSystem, rel: &str, is_tmp: bool, offset: u32, len: u32, data_off: usize,
) {
    let node = match walk(fs, rel) {
        Ok(n) => n,
        Err(e) => {
            if !is_tmp {
                put_path_err(CMD_READ, path, vfs_err_code(&e));
            }
            reply(CMD_READ, vfs_err_code(&e), 0, 0);
            return;
        }
    };
    if node.type_() == NodeKind::Dir {
        reply(CMD_READ, ERR_ISDIR, 0, 0);
        return;
    }
    let mut hold = vec![0u8; read_buffer_len(offset, len)];
    let got = match node.read_at(u64::from(offset), &mut hold) {
        Ok(n) => n,
        Err(e) => {
            if !is_tmp {
                put_path_err(CMD_READ, path, vfs_err_code(&e));
            }
            reply(CMD_READ, vfs_err_code(&e), 0, 0);
            return;
        }
    };
    if got > FS_CONTENT_MAX {
        reply(CMD_READ, ERR_NAMETOOLONG, 0, 0);
        return;
    }
    let slice = &hold[..got];
    if data_off > sos_services::store_protocol::MEGAPAGE - slice.len() {
        reply(CMD_READ, ERR_INVALID_ARG, 0, 0);
        return;
    }
    block_write(data_off, slice);
    if is_tmp {
        if offset == 0 && len == 0 {
            if !clean() {
                putstr("[sos-services] service-vfs: read ");
                put_path(path);
                putstr(" -> ");
                putdec(slice.len());
                putstr(" bytes (tmpfs)\n");
            }
        } else if !quiet() {
            putstr("[sos-services] service-vfs: read ");
            put_path(path);
            putstr(" off=");
            putdec(offset as usize);
            putstr(" len=");
            putdec(slice.len());
            putstr(" (tmpfs)\n");
        }
    } else if !quiet() {
        if offset == 0 && len == 0 {
            putstr("[sos-services] service-vfs: read ");
            put_path(path);
            putstr(" -> ");
            putdec(slice.len());
            putstr(" bytes (");
            putstr(fs.name());
            if fs.name() == "lorefs" {
                putstr(", verified checkout");
            }
            putstr(")\n");
        } else {
            putstr("[sos-services] service-vfs: read ");
            put_path(path);
            putstr(" off=");
            putdec(offset as usize);
            putstr(" len=");
            putdec(slice.len());
            putstr(" (");
            putstr(fs.name());
            putstr(")\n");
        }
    }
    reply(CMD_READ, ERR_SUCCESS, slice.len() as u64, 0);
}

fn dispatch_mkdir(path: &str, fs: &dyn FileSystem, rel: &str, is_tmp: bool, tmpfs: &ramfs::RamFs) {
    if is_tmp {
        tmpfs.set_clock(syscall::time());
    }
    let Some((parent_rel, name)) = parent_and_name(rel) else {
        reply(CMD_MKDIR, ERR_EXISTS, 0, 0);
        return;
    };
    let parent = match walk(fs, parent_rel) {
        Ok(n) => n,
        Err(e) => {
            if !is_tmp {
                put_path_err(CMD_MKDIR, path, vfs_err_code(&e));
            }
            reply(CMD_MKDIR, vfs_err_code(&e), 0, 0);
            return;
        }
    };
    match parent.create(name, NodeKind::Dir) {
        Ok(_) => {
            if is_tmp {
                if !clean() {
                    putstr("[sos-services] service-vfs: mkdir ");
                    put_path(path);
                    putstr(" -> ok (tmpfs)\n");
                }
            } else if !quiet() {
                putstr("[sos-services] service-vfs: mkdir ");
                put_path(path);
                putstr(" -> ok (lorefs tree commit)\n");
            }
            reply(CMD_MKDIR, ERR_SUCCESS, 0, 0);
        }
        Err(VfsError::NoSpace) if is_tmp => {
            putstr("[sos-services] service-vfs: tmpfs mkdir ENOSPC: node table exhausted — structured\n");
            reply(CMD_MKDIR, ERR_NOSPC, 0, 0);
        }
        Err(e) => {
            if !is_tmp {
                put_path_err(CMD_MKDIR, path, vfs_err_code(&e));
            }
            reply(CMD_MKDIR, vfs_err_code(&e), 0, 0);
        }
    }
}

fn dispatch_rm(path: &str, fs: &dyn FileSystem, rel: &str, is_tmp: bool) {
    let Some((parent_rel, name)) = parent_and_name(rel) else {
        reply(CMD_RM, ERR_ISDIR, 0, 0);
        return;
    };
    let parent = match walk(fs, parent_rel) {
        Ok(n) => n,
        Err(e) => {
            if !is_tmp {
                put_path_err(CMD_RM, path, vfs_err_code(&e));
            }
            reply(CMD_RM, vfs_err_code(&e), 0, 0);
            return;
        }
    };
    match parent.unlink(name) {
        Ok(()) => {
            if is_tmp {
                if !clean() {
                    putstr("[sos-services] service-vfs: rm ");
                    put_path(path);
                    putstr(" -> ok (tmpfs)\n");
                }
            } else if !quiet() {
                putstr("[sos-services] service-vfs: rm ");
                put_path(path);
                putstr(" -> ok (lorefs tree commit)\n");
            }
            reply(CMD_RM, ERR_SUCCESS, 0, 0);
        }
        Err(e) => {
            if !is_tmp {
                put_path_err(CMD_RM, path, vfs_err_code(&e));
            }
            reply(CMD_RM, vfs_err_code(&e), 0, 0);
        }
    }
}

/// 快照/回滚的名字 = path 参数（快照与回滚只作用于 lorefs 根挂载——
/// tmpfs 不参与，内存语义，D51）。
fn fs_snapshot(name: &str) {
    if !is_valid_branch_name(name) {
        reply(CMD_SNAPSHOT, ERR_BADPATH, 0, 0);
        return;
    }
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            put_fs_err(CMD_SNAPSHOT, name, &e);
            reply(CMD_SNAPSHOT, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let mut store = StoreIpc::new();
    let res = (|| -> Result<(), FsError> {
        let _ = st.overlay.commit(&mut store)?;
        store.branch_create(name)?;
        store.branch_switch(name)?;
        st.branch = String::from(name);
        Ok(())
    })();
    match res {
        Ok(()) => {
            let seq = branch_tip_seq(name).unwrap_or(0);
            reply(CMD_SNAPSHOT, ERR_SUCCESS, seq, 0);
        }
        Err(e) => {
            put_fs_err(CMD_SNAPSHOT, name, &e);
            reply(CMD_SNAPSHOT, fs_err_code(&e), 0, 0);
        }
    }
}

fn fs_rollback(name: &str) {
    if !is_valid_branch_name(name) {
        reply(CMD_ROLLBACK, ERR_BADPATH, 0, 0);
        return;
    }
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            put_fs_err(CMD_ROLLBACK, name, &e);
            reply(CMD_ROLLBACK, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let mut store = StoreIpc::new();
    let res = (|| -> Result<(), FsError> {
        let target_root = store.branch_root(name)?;
        let next_ov =
            WorkspaceOverlay::mount(st.ws_id, &store, target_root)?.with_tree_cap(FS_CONTENT_MAX);
        store.branch_switch(name)?;
        st.overlay = next_ov;
        st.branch = String::from(name);
        Ok(())
    })();
    match res {
        Ok(()) => reply(CMD_ROLLBACK, ERR_SUCCESS, 0, 0),
        Err(e) => {
            put_fs_err(CMD_ROLLBACK, name, &e);
            reply(CMD_ROLLBACK, fs_err_code(&e), 0, 0);
        }
    }
}

fn fs_commit_overlay(path: &str) {
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_COMMIT_OVERLAY, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let dirty_before = st.overlay.dirty_count() as u64;
    let mut store = StoreIpc::new();
    match st.overlay.commit(&mut store) {
        Ok(_) => {
            let seq = branch_tip_seq(&st.branch).unwrap_or(0);
            reply(CMD_COMMIT_OVERLAY, ERR_SUCCESS, dirty_before, seq);
        }
        Err(e) => {
            put_fs_err(CMD_COMMIT_OVERLAY, path, &e);
            reply(CMD_COMMIT_OVERLAY, fs_err_code(&e), 0, 0);
        }
    }
}

fn fs_discard_overlay() {
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_DISCARD_OVERLAY, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let dropped = st.overlay.dirty_count() as u64;
    st.overlay.discard();
    reply(CMD_DISCARD_OVERLAY, ERR_SUCCESS, dropped, 0);
}

fn fs_merge_branch(name: &str) {
    if !is_valid_import_branch(name) {
        reply(CMD_MERGE_BRANCH, ERR_BADPATH, 0, 0);
        return;
    }
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_MERGE_BRANCH, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let store = StoreIpc::new();
    let res = (|| -> Result<(u64, u64), FsError> {
        let other_root = store.branch_root(name)?;
        let conflicts =
            st.overlay
                .merge_snapshot(&store, st.ws_id.wrapping_add(100), other_root)?;
        Ok((conflicts.len() as u64, st.overlay.dirty_count() as u64))
    })();
    match res {
        Ok((conflicts, dirty)) => reply(CMD_MERGE_BRANCH, ERR_SUCCESS, conflicts, dirty),
        Err(e) => {
            put_fs_err(CMD_MERGE_BRANCH, name, &e);
            reply(CMD_MERGE_BRANCH, fs_err_code(&e), 0, 0);
        }
    }
}

/// W5/D3：只读分支空间共享处理器（`/trash` 使用 `TRASH_PREFIX`，`/shadow` 使用 `SHADOW_PREFIX`；
/// 支持 `ls` / `stat` / `read`，写操作严格返回 `ERR_ROFS`）。
fn dispatch_ro_branch_space(
    prefix: &str,
    requester: usize,
    cmd: u8,
    path: &str,
    entry: Option<(&str, &str)>,
    data_off: usize,
    data_len: usize,
    io_off: u32,
) {
    if matches!(cmd, CMD_WRITE | CMD_MKDIR | CMD_RM | CMD_SET_SYNC_CLASS) {
        putstr("[sos-services] service-vfs: ");
        put_path(path);
        putstr(" = EROFS (RDONLY)\n");
        reply(cmd, ERR_ROFS, 0, 0);
        return;
    }
    if cmd == CMD_GET_SYNC_CLASS {
        reply(cmd, ERR_SUCCESS, shared::app_fs::SYNC_CLASS_LOCAL_ONLY as u64, 0);
        return;
    }
    match entry {
        None => match cmd {
            CMD_STAT => reply_mtime(CMD_STAT, ERR_SUCCESS, EntryKind::Dir as u64, 0, 0),
            CMD_READ => reply(CMD_READ, ERR_ISDIR, 0, 0),
            CMD_LS => {
                let branches = match store_list_branches() {
                    Ok(list) => list,
                    Err(code) => {
                        reply(CMD_LS, code, 0, 0);
                        return;
                    }
                };
                let mut out = String::new();
                let mut count = 0u64;
                for b in &branches {
                    if let Some(short) = b.strip_prefix(prefix) {
                        format_dirent(short, NodeKind::Dir, &mut out);
                        count += 1;
                    }
                }
                let bytes = out.as_bytes();
                if bytes.len() > sos_services::store_protocol::MEGAPAGE - DATA_OFF {
                    reply(CMD_LS, ERR_NOSPC, 0, 0);
                    return;
                }
                block_write(DATA_OFF, bytes);
                reply(CMD_LS, ERR_SUCCESS, bytes.len() as u64, count);
            }
            _ => reply(cmd, ERR_INVALID_ARG, 0, 0),
        },
        Some((branch, subpath)) => {
            if !is_valid_branch_name(branch) {
                reply(cmd, ERR_NOENT, 0, 0);
                return;
            }
            if subpath == "/pkg" || subpath.starts_with("/pkg/") {
                reply(cmd, ERR_CAP_DENIED, 0, 0);
                return;
            }
            if (subpath == "/safe" || subpath.starts_with("/safe/")) && requester != PM_PID {
                if pm_cap_query(
                    requester,
                    CAP_SAFE_ACCESS,
                    QueryScope::path_from_raw(subpath.as_bytes()),
                )
                .0 != Error::Success as u32
                {
                    reply(cmd, ERR_CAP_DENIED, 0, 0);
                    return;
                }
            }
            let full_branch = alloc::format!("{prefix}{branch}");
            let store = StoreIpc::new();
            let root = match store.branch_root(&full_branch) {
                Ok(r) => r,
                Err(e) => {
                    let code = fs_err_code(&FsError::Store(e));
                    put_path_err(cmd, path, code);
                    reply(cmd, code, 0, 0);
                    return;
                }
            };
            let ov = match WorkspaceOverlay::mount(0, &store, root) {
                Ok(ov) => ov,
                Err(e) => {
                    let code = fs_err_code(&e);
                    put_path_err(cmd, path, code);
                    reply(cmd, code, 0, 0);
                    return;
                }
            };
            match cmd {
                CMD_STAT => match ov.stat_meta(subpath) {
                    Ok((kind, size, mtime)) => {
                        let out_size = if kind == EntryKind::Dir { 0 } else { size };
                        reply_mtime(CMD_STAT, ERR_SUCCESS, kind as u64, out_size, mtime);
                    }
                    Err(e) => {
                        let code = fs_err_code(&e);
                        put_path_err(CMD_STAT, path, code);
                        reply(CMD_STAT, code, 0, 0);
                    }
                },
                CMD_LS => match ov.ls(subpath) {
                    Ok(entries) => {
                        let mut out = String::new();
                        let mut count = 0u64;
                        for (name, kind) in &entries {
                            if subpath == "/" && name == "pkg" {
                                continue;
                            }
                            format_dirent(name, kind_from_entry(*kind), &mut out);
                            count += 1;
                        }
                        let bytes = out.as_bytes();
                        if bytes.len() > sos_services::store_protocol::MEGAPAGE - DATA_OFF {
                            reply(CMD_LS, ERR_NOSPC, 0, 0);
                            return;
                        }
                        block_write(DATA_OFF, bytes);
                        reply(CMD_LS, ERR_SUCCESS, bytes.len() as u64, count);
                    }
                    Err(e) => {
                        let code = fs_err_code(&e);
                        put_path_err(CMD_LS, path, code);
                        reply(CMD_LS, code, 0, 0);
                    }
                },
                CMD_READ => {
                    match ov.stat_meta(subpath) {
                        Ok((EntryKind::Dir, _, _)) => {
                            reply(CMD_READ, ERR_ISDIR, 0, 0);
                            return;
                        }
                        Ok((EntryKind::File, _, _)) => {}
                        Err(e) => {
                            let code = fs_err_code(&e);
                            put_path_err(CMD_READ, path, code);
                            reply(CMD_READ, code, 0, 0);
                            return;
                        }
                    }
                    let content = match ov.read(&store, subpath) {
                        Ok(c) => c,
                        Err(e) => {
                            let code = fs_err_code(&e);
                            put_path_err(CMD_READ, path, code);
                            reply(CMD_READ, code, 0, 0);
                            return;
                        }
                    };
                    let start = io_off as usize;
                    let slice = if start >= content.len() {
                        &[][..]
                    } else {
                        let rem = &content[start..];
                        if data_len == 0 {
                            rem
                        } else {
                            &rem[..rem.len().min(data_len)]
                        }
                    };
                    if slice.len() > FS_CONTENT_MAX {
                        reply(CMD_READ, ERR_NAMETOOLONG, 0, 0);
                        return;
                    }
                    if data_off > sos_services::store_protocol::MEGAPAGE - slice.len() {
                        reply(CMD_READ, ERR_INVALID_ARG, 0, 0);
                        return;
                    }
                    block_write(data_off, slice);
                    reply(CMD_READ, ERR_SUCCESS, slice.len() as u64, 0);
                }
                _ => reply(cmd, ERR_INVALID_ARG, 0, 0),
            }
        }
    }
}

fn fs_list_branches(mode: u32, data_off: usize) {
    let branches = match store_list_branches() {
        Ok(list) => list,
        Err(code) => {
            reply(CMD_LIST_BRANCHES, code, 0, 0);
            return;
        }
    };
    let mut out = String::new();
    let mut count = 0u64;
    for b in &branches {
        let item = match mode {
            1 => b.strip_prefix(TRASH_PREFIX),
            2 => b.strip_prefix(SHADOW_PREFIX),
            _ => (!b.starts_with(TRASH_PREFIX) && !b.starts_with(SHADOW_PREFIX)).then_some(b.as_str()),
        };
        if let Some(name) = item {
            out.push_str(name);
            out.push('\n');
            count += 1;
        }
    }
    let bytes = out.as_bytes();
    if bytes.len() > sos_services::store_protocol::MEGAPAGE - data_off {
        reply(CMD_LIST_BRANCHES, ERR_NOSPC, 0, 0);
        return;
    }
    block_write(data_off, bytes);
    reply(CMD_LIST_BRANCHES, ERR_SUCCESS, bytes.len() as u64, count);
}

fn fs_init_template(mode: u32, data_off: usize, data_len: usize) {
    if mode > 2 || data_len == 0 || data_len > 256 {
        reply(CMD_INIT_TEMPLATE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut buf = [0u8; 256];
    block_read(data_off, &mut buf[..data_len]);
    let mut parts = buf[..data_len].splitn(3, |&b| b == 0);
    let (Some(tpl_b), Some(dst_b), _) = (parts.next(), parts.next(), parts.next()) else {
        reply(CMD_INIT_TEMPLATE, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(tpl), Ok(dst)) = (core::str::from_utf8(tpl_b), core::str::from_utf8(dst_b)) else {
        reply(CMD_INIT_TEMPLATE, ERR_BADPATH, 0, 0);
        return;
    };
    if !is_valid_branch_name(tpl) || !is_valid_branch_name(dst) {
        reply(CMD_INIT_TEMPLATE, ERR_BADPATH, 0, 0);
        return;
    }
    match store_init_template(mode, &buf[..data_len]) {
        Ok((files, new_blobs)) => reply(CMD_INIT_TEMPLATE, ERR_SUCCESS, files, new_blobs),
        Err(code) => reply(CMD_INIT_TEMPLATE, code, 0, 0),
    }
}

fn fs_fork_child(child_name: &str) {
    if !is_valid_branch_name(child_name) {
        reply(CMD_FORK_CHILD, ERR_BADPATH, 0, 0);
        return;
    }
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_FORK_CHILD, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let dirty_captured = st.overlay.dirty_count() as u64;
    let mut child_ov = st.overlay.fork(st.ws_id.wrapping_add(1000));
    let mut store = StoreIpc::new();
    if dirty_captured == 0 {
        match store.branch_create(child_name) {
            Ok(()) => {
                let seq = branch_tip_seq(child_name).unwrap_or(0);
                reply(CMD_FORK_CHILD, ERR_SUCCESS, 0, seq);
            }
            Err(e) => reply(CMD_FORK_CHILD, fs_err_code(&FsError::Store(e)), 0, 0),
        }
        return;
    }
    // 先检查子分支是否已存在，避免无谓写入脱钩文件对象。
    if store.branch_root(child_name).is_ok() {
        reply(CMD_FORK_CHILD, ERR_EXISTS, 0, 0);
        return;
    }
    let mut child_store = ChildBranchStore {
        target: child_name,
        seq: Cell::new(0),
    };
    match child_ov.commit(&mut child_store) {
        Ok(_) => {
            let seq = child_store.seq.get();
            reply(CMD_FORK_CHILD, ERR_SUCCESS, dirty_captured, seq);
        }
        Err(e) => {
            put_fs_err(CMD_FORK_CHILD, child_name, &e);
            reply(CMD_FORK_CHILD, fs_err_code(&e), 0, 0);
        }
    }
}

fn is_path_under(path: &str, prefix: &str) -> bool {
    path == prefix
        || (path.len() > prefix.len()
            && path.starts_with(prefix)
            && path.as_bytes()[prefix.len()] == b'/')
}

fn fs_handoff_file(requester: usize, data_off: usize, data_len: usize) {
    if data_len == 0 || data_len > 384 {
        reply(CMD_HANDOFF_FILE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut buf = [0u8; 384];
    block_read(data_off, &mut buf[..data_len]);
    let mut parts = buf[..data_len].splitn(3, |&b| b == 0);
    let (Some(src_b), Some(sp_b), Some(dp_b)) = (parts.next(), parts.next(), parts.next()) else {
        reply(CMD_HANDOFF_FILE, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(src_branch), Ok(src_path), Ok(dst_path)) = (
        core::str::from_utf8(src_b),
        core::str::from_utf8(sp_b),
        core::str::from_utf8(dp_b),
    ) else {
        reply(CMD_HANDOFF_FILE, ERR_BADPATH, 0, 0);
        return;
    };
    let valid_src_branch = is_valid_import_branch(src_branch)
        || src_branch
            .strip_prefix(TRASH_PREFIX)
            .is_some_and(is_valid_branch_name);
    if !valid_src_branch {
        reply(CMD_HANDOFF_FILE, ERR_BADPATH, 0, 0);
        return;
    }
    if split_path(src_path).is_err() || split_path(dst_path).is_err() {
        reply(CMD_HANDOFF_FILE, ERR_BADPATH, 0, 0);
        return;
    }
    if is_path_under(dst_path, "/bin")
        || is_path_under(dst_path, "/pkg")
        || is_path_under(dst_path, "/app")
        || is_path_under(dst_path, "/deps")
        || (is_path_under(dst_path, "/mnt") && !is_path_under(dst_path, "/mnt/disk"))
        || is_path_under(dst_path, "/trash")
        || is_path_under(dst_path, "/shadow")
    {
        reply(CMD_HANDOFF_FILE, ERR_ROFS, 0, 0);
        return;
    }
    if is_path_under(dst_path, "/tmp") || is_path_under(dst_path, "/mnt/disk") {
        reply(CMD_HANDOFF_FILE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if is_path_under(src_path, "/pkg")
        || is_path_under(src_path, "/app")
        || is_path_under(src_path, "/deps")
    {
        reply(CMD_HANDOFF_FILE, ERR_CAP_DENIED, 0, 0);
        return;
    }
    if requester != PM_PID {
        if is_path_under(src_path, "/safe")
            && pm_cap_query(
                requester,
                CAP_SAFE_ACCESS,
                QueryScope::path_from_raw(src_path.as_bytes()),
            )
            .0 != Error::Success as u32
        {
            reply(CMD_HANDOFF_FILE, ERR_CAP_DENIED, 0, 0);
            return;
        }
        if is_path_under(dst_path, "/safe")
            && pm_cap_query(
                requester,
                CAP_SAFE_ACCESS,
                QueryScope::path_from_raw(dst_path.as_bytes()),
            )
            .0 != Error::Success as u32
        {
            reply(CMD_HANDOFF_FILE, ERR_CAP_DENIED, 0, 0);
            return;
        }
    }
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_HANDOFF_FILE, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let store = StoreIpc::new();
    let res = (|| -> Result<(usize, bool), FsError> {
        let src_root = store.branch_root(src_branch)?;
        WorkspaceOverlay::handoff_file(
            &store,
            src_root,
            src_path,
            &mut st.overlay,
            dst_path,
            syscall::time(),
        )
    })();
    match res {
        Ok((size, reused)) => reply(CMD_HANDOFF_FILE, ERR_SUCCESS, size as u64, u64::from(reused)),
        Err(e) => {
            put_fs_err(CMD_HANDOFF_FILE, dst_path, &e);
            reply(CMD_HANDOFF_FILE, fs_err_code(&e), 0, 0);
        }
    }
}

fn fs_trash_branch(name: &str) {
    if !is_valid_branch_name(name) {
        reply(CMD_TRASH_BRANCH, ERR_BADPATH, 0, 0);
        return;
    }
    match store_inline_branch_cmd(STORE_CMD_TRASH_BRANCH, name) {
        Ok(()) => reply(CMD_TRASH_BRANCH, ERR_SUCCESS, 0, 0),
        Err(code) => reply(CMD_TRASH_BRANCH, code, 0, 0),
    }
}

fn fs_restore_trash(data_off: usize, data_len: usize) {
    if data_len == 0 || data_len > 128 {
        reply(CMD_RESTORE_TRASH, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut buf = [0u8; 128];
    block_read(data_off, &mut buf[..data_len]);
    let Some(sep) = buf[..data_len].iter().position(|&b| b == 0) else {
        reply(CMD_RESTORE_TRASH, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(name), Ok(dst)) = (
        core::str::from_utf8(&buf[..sep]),
        core::str::from_utf8(&buf[sep + 1..data_len]),
    ) else {
        reply(CMD_RESTORE_TRASH, ERR_BADPATH, 0, 0);
        return;
    };
    if !is_valid_branch_name(name) || !is_valid_branch_name(dst) {
        reply(CMD_RESTORE_TRASH, ERR_BADPATH, 0, 0);
        return;
    }
    match store_restore_trash(name, dst) {
        Ok(()) => reply(CMD_RESTORE_TRASH, ERR_SUCCESS, 0, 0),
        Err(code) => reply(CMD_RESTORE_TRASH, code, 0, 0),
    }
}

fn fs_purge_trash(name: &str) {
    if !is_valid_branch_name(name) {
        reply(CMD_PURGE_TRASH, ERR_BADPATH, 0, 0);
        return;
    }
    match store_inline_branch_cmd(STORE_CMD_PURGE_TRASH, name) {
        Ok(()) => reply(CMD_PURGE_TRASH, ERR_SUCCESS, 0, 0),
        Err(code) => reply(CMD_PURGE_TRASH, code, 0, 0),
    }
}

fn fs_list_sync_markers(data_off: usize) {
    match store_list_sync_markers() {
        Ok((raw, count)) => {
            if raw.len() > sos_services::store_protocol::MEGAPAGE - data_off {
                reply(CMD_LIST_SYNC_MARKERS, ERR_NOSPC, 0, 0);
                return;
            }
            block_write(data_off, &raw);
            reply(CMD_LIST_SYNC_MARKERS, ERR_SUCCESS, raw.len() as u64, count);
        }
        Err(code) => reply(CMD_LIST_SYNC_MARKERS, code, 0, 0),
    }
}

fn fs_drop_shadow(short_name: &str) {
    if !is_valid_branch_name(short_name) {
        reply(CMD_DROP_SHADOW, ERR_BADPATH, 0, 0);
        return;
    }
    let full = alloc::format!("{SHADOW_PREFIX}{short_name}");
    match store_inline_branch_cmd(STORE_CMD_DELETE_BRANCH, &full) {
        Ok(()) => reply(CMD_DROP_SHADOW, ERR_SUCCESS, 0, 0),
        Err(code) => reply(CMD_DROP_SHADOW, code, 0, 0),
    }
}

fn fs_sync_adv_build(branch: &str, data_off: usize) {
    if !branch.is_empty() && !is_valid_import_branch(branch) {
        reply(CMD_SYNC_ADV_BUILD, ERR_BADPATH, 0, 0);
        return;
    }
    match store_export_bytes(STORE_CMD_SYNC_ADV_BUILD, branch.as_bytes()) {
        Ok((bytes, excluded)) => {
            if bytes.len() > FS_CONTENT_MAX
                || data_off > sos_services::store_protocol::MEGAPAGE - bytes.len()
            {
                reply(CMD_SYNC_ADV_BUILD, ERR_NOSPC, 0, 0);
                return;
            }
            block_write(data_off, &bytes);
            reply(CMD_SYNC_ADV_BUILD, ERR_SUCCESS, bytes.len() as u64, excluded);
        }
        Err(code) => reply(CMD_SYNC_ADV_BUILD, code, 0, 0),
    }
}

fn fs_sync_want_build(data_off: usize, data_len: usize) {
    if data_len == 0
        || data_len > FS_CONTENT_MAX
        || data_off > sos_services::store_protocol::MEGAPAGE - data_len
    {
        reply(CMD_SYNC_WANT_BUILD, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut adv_bytes = vec![0u8; data_len];
    block_read(data_off, &mut adv_bytes);
    match store_sync_want_build(&adv_bytes) {
        Ok((want_bytes, missing)) => {
            if want_bytes.len() > FS_CONTENT_MAX
                || data_off > sos_services::store_protocol::MEGAPAGE - want_bytes.len()
            {
                reply(CMD_SYNC_WANT_BUILD, ERR_NOSPC, 0, 0);
                return;
            }
            block_write(data_off, &want_bytes);
            reply(
                CMD_SYNC_WANT_BUILD,
                ERR_SUCCESS,
                want_bytes.len() as u64,
                missing,
            );
        }
        Err(code) => reply(CMD_SYNC_WANT_BUILD, code, 0, 0),
    }
}

fn fs_sync_delta_from_want(branch: &str, data_off: usize, data_len: usize) {
    if !branch.is_empty() && !is_valid_import_branch(branch) {
        reply(CMD_SYNC_DELTA_FROM_WANT, ERR_BADPATH, 0, 0);
        return;
    }
    if data_len == 0
        || data_len > FS_CONTENT_MAX
        || data_off > sos_services::store_protocol::MEGAPAGE - data_len
    {
        reply(CMD_SYNC_DELTA_FROM_WANT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut want_bytes = vec![0u8; data_len];
    block_read(data_off, &mut want_bytes);
    match store_sync_delta_from_want(branch, &want_bytes) {
        Ok((delta_bytes, wanted)) => {
            if delta_bytes.len() > FS_CONTENT_MAX
                || data_off > sos_services::store_protocol::MEGAPAGE - delta_bytes.len()
            {
                reply(CMD_SYNC_DELTA_FROM_WANT, ERR_NOSPC, 0, 0);
                return;
            }
            block_write(data_off, &delta_bytes);
            reply(
                CMD_SYNC_DELTA_FROM_WANT,
                ERR_SUCCESS,
                delta_bytes.len() as u64,
                wanted,
            );
        }
        Err(code) => reply(CMD_SYNC_DELTA_FROM_WANT, code, 0, 0),
    }
}

fn fs_sync_apply_raw_delta(target_branch: &str, data_off: usize, data_len: usize) {
    if !is_valid_import_branch(target_branch) {
        reply(CMD_SYNC_APPLY_RAW_DELTA, ERR_BADPATH, 0, 0);
        return;
    }
    if data_len == 0
        || data_len > FS_CONTENT_MAX
        || data_off > sos_services::store_protocol::MEGAPAGE - data_len
    {
        reply(CMD_SYNC_APPLY_RAW_DELTA, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut delta_bytes = vec![0u8; data_len];
    block_read(data_off, &mut delta_bytes);
    match store_import_bytes(STORE_CMD_SYNC_APPLY_DELTA, target_branch, &delta_bytes) {
        Ok((new_objs, dedup_objs)) => {
            if BOOTSTRAPPED.0.get() {
                let st = overlay_state();
                if st.branch == target_branch {
                    let store = StoreIpc::new();
                    if let Ok(root) = store.branch_root(target_branch) {
                        if let Ok(next_ov) = WorkspaceOverlay::mount(st.ws_id, &store, root) {
                            st.overlay = next_ov.with_tree_cap(FS_CONTENT_MAX);
                        }
                    }
                }
            }
            reply(CMD_SYNC_APPLY_RAW_DELTA, ERR_SUCCESS, new_objs, dedup_objs);
        }
        Err(code) => reply(CMD_SYNC_APPLY_RAW_DELTA, code, 0, 0),
    }
}

fn vfs_read_file_internal(
    requester: usize,
    path: &str,
    tmpfs: &ramfs::RamFs,
) -> Result<Vec<u8>, u32> {
    split_path(path)?;
    if matches!(space(path, None), Some(Space::Trash { .. } | Space::Shadow { .. })) {
        return Err(ERR_INVALID_ARG);
    }
    if matches!(space(path, None), Some(Space::Safe))
        && requester != PM_PID
        && pm_cap_query(
            requester,
            CAP_SAFE_ACCESS,
            QueryScope::path_from_raw(path.as_bytes()),
        )
        .0 != Error::Success as u32
    {
        return Err(ERR_CAP_DENIED);
    }
    let (raw_fs_name, _, raw_rel) = match_mount(path).ok_or(ERR_BADPATH)?;
    let (fs_name, rel) = resolve_mount_target(raw_fs_name, raw_rel);
    if fs_name == "fatfs" {
        fat_ensure().map_err(|e| vfs_err_code(&e))?;
    } else if fs_name == "lorefs" {
        ensure_overlay().map_err(|e| fs_err_code(&e))?;
    }
    let fs = backend_fs(fs_name, tmpfs, &images::AppFs::EMPTY, &images::DepsFs::EMPTY);
    let node = walk(fs, rel).map_err(|e| vfs_err_code(&e))?;
    if node.type_() == NodeKind::Dir {
        return Err(ERR_ISDIR);
    }
    let mut hold = vec![0u8; FS_CONTENT_MAX + 1];
    let got = node.read_at(0, &mut hold).map_err(|e| vfs_err_code(&e))?;
    if got > FS_CONTENT_MAX {
        return Err(ERR_NAMETOOLONG);
    }
    hold.truncate(got);
    Ok(hold)
}

fn vfs_write_file_internal(
    requester: usize,
    path: &str,
    data: &[u8],
    tmpfs: &ramfs::RamFs,
) -> Result<(), u32> {
    if data.len() > FS_CONTENT_MAX {
        return Err(ERR_NOSPC);
    }
    split_path(path)?;
    match space(path, None) {
        Some(Space::Trash { .. } | Space::Shadow { .. }) => return Err(ERR_ROFS),
        Some(Space::Safe)
            if requester != PM_PID
                && pm_cap_query(
                    requester,
                    CAP_SAFE_ACCESS,
                    QueryScope::path_from_raw(path.as_bytes()),
                )
                .0 != Error::Success as u32 =>
        {
            return Err(ERR_CAP_DENIED);
        }
        None => return Err(ERR_CAP_DENIED),
        _ => {}
    }
    let (raw_fs_name, _, raw_rel) = match_mount(path).ok_or(ERR_BADPATH)?;
    let (fs_name, rel) = resolve_mount_target(raw_fs_name, raw_rel);
    if fs_name == "fatfs" {
        fat_ensure().map_err(|e| vfs_err_code(&e))?;
    } else if fs_name == "lorefs" {
        ensure_overlay().map_err(|e| fs_err_code(&e))?;
    }
    let fs = backend_fs(fs_name, tmpfs, &images::AppFs::EMPTY, &images::DepsFs::EMPTY);
    if fs.flags().contains(FsFlags::RDONLY) {
        return Err(ERR_ROFS);
    }
    if fs_name == "lorefs" {
        overlay_state()
            .overlay
            .write(rel, data, syscall::time())
            .map_err(|e| fs_err_code(&e))?;
        return Ok(());
    }
    if fs_name == "tmpfs" {
        tmpfs.set_clock(syscall::time());
        if data.len() > ramfs::ARENA {
            return Err(ERR_NOSPC);
        }
    }
    let (parent_rel, name) = parent_and_name(rel).ok_or(ERR_ISDIR)?;
    let parent = walk(fs, parent_rel).map_err(|e| vfs_err_code(&e))?;
    let file = match parent.lookup(name) {
        Ok(n) if n.type_() == NodeKind::Dir => return Err(ERR_ISDIR),
        Ok(n) => n,
        Err(VfsError::NotFound) => parent
            .create(name, NodeKind::File)
            .map_err(|e| vfs_err_code(&e))?,
        Err(e) => return Err(vfs_err_code(&e)),
    };
    file.write_at(0, data).map_err(|e| vfs_err_code(&e))?;
    Ok(())
}

fn fs_export_to_file(
    requester: usize,
    vfs_cmd: u8,
    store_cmd: u8,
    store_arg: &[u8],
    dst_path: &str,
    tmpfs: &ramfs::RamFs,
) {
    let (bytes, meta) = match store_export_bytes(store_cmd, store_arg) {
        Ok(res) => res,
        Err(code) => {
            reply(vfs_cmd, code, 0, 0);
            return;
        }
    };
    match vfs_write_file_internal(requester, dst_path, &bytes, tmpfs) {
        Ok(()) => reply(vfs_cmd, ERR_SUCCESS, bytes.len() as u64, meta),
        Err(code) => reply(vfs_cmd, code, 0, 0),
    }
}

fn fs_archive_export(requester: usize, data_off: usize, data_len: usize, tmpfs: &ramfs::RamFs) {
    if data_len == 0 || data_len > 256 {
        reply(CMD_ARCHIVE_EXPORT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut buf = [0u8; 256];
    block_read(data_off, &mut buf[..data_len]);
    let Some(sep) = buf[..data_len].iter().position(|&b| b == 0) else {
        reply(CMD_ARCHIVE_EXPORT, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(branch), Ok(dst_path)) = (
        core::str::from_utf8(&buf[..sep]),
        core::str::from_utf8(&buf[sep + 1..data_len]),
    ) else {
        reply(CMD_ARCHIVE_EXPORT, ERR_BADPATH, 0, 0);
        return;
    };
    if !branch.is_empty() && !is_valid_import_branch(branch) {
        reply(CMD_ARCHIVE_EXPORT, ERR_BADPATH, 0, 0);
        return;
    }
    fs_export_to_file(
        requester,
        CMD_ARCHIVE_EXPORT,
        STORE_CMD_EXPORT_ARCHIVE,
        branch.as_bytes(),
        dst_path,
        tmpfs,
    );
}

fn fs_sync_export_delta(requester: usize, data_off: usize, data_len: usize, tmpfs: &ramfs::RamFs) {
    if data_len == 0 || data_len > 256 {
        reply(CMD_SYNC_EXPORT_DELTA, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut buf = [0u8; 256];
    block_read(data_off, &mut buf[..data_len]);
    let mut parts = buf[..data_len].splitn(3, |&b| b == 0);
    let (Some(src_b), Some(base_b), Some(dst_b)) = (parts.next(), parts.next(), parts.next()) else {
        reply(CMD_SYNC_EXPORT_DELTA, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(src), Ok(base), Ok(dst_path)) = (
        core::str::from_utf8(src_b),
        core::str::from_utf8(base_b),
        core::str::from_utf8(dst_b),
    ) else {
        reply(CMD_SYNC_EXPORT_DELTA, ERR_BADPATH, 0, 0);
        return;
    };
    if !is_valid_import_branch(src) || (!base.is_empty() && !is_valid_import_branch(base)) {
        reply(CMD_SYNC_EXPORT_DELTA, ERR_BADPATH, 0, 0);
        return;
    }
    let store_arg_len = src_b.len() + 1 + base_b.len();
    fs_export_to_file(
        requester,
        CMD_SYNC_EXPORT_DELTA,
        STORE_CMD_SYNC_EXPORT_DELTA,
        &buf[..store_arg_len],
        dst_path,
        tmpfs,
    );
}

fn fs_import_cmd(
    requester: usize,
    vfs_cmd: u8,
    store_cmd: u8,
    data_off: usize,
    data_len: usize,
    tmpfs: &ramfs::RamFs,
) {
    if data_len == 0 || data_len > 256 {
        reply(vfs_cmd, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut buf = [0u8; 256];
    block_read(data_off, &mut buf[..data_len]);
    let Some(sep) = buf[..data_len].iter().position(|&b| b == 0) else {
        reply(vfs_cmd, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let (Ok(src_path), Ok(target_branch)) = (
        core::str::from_utf8(&buf[..sep]),
        core::str::from_utf8(&buf[sep + 1..data_len]),
    ) else {
        reply(vfs_cmd, ERR_BADPATH, 0, 0);
        return;
    };
    if !is_valid_import_branch(target_branch) {
        reply(vfs_cmd, ERR_BADPATH, 0, 0);
        return;
    }
    let bytes = match vfs_read_file_internal(requester, src_path, tmpfs) {
        Ok(b) => b,
        Err(code) => {
            reply(vfs_cmd, code, 0, 0);
            return;
        }
    };
    match store_import_bytes(store_cmd, target_branch, &bytes) {
        Ok((new_objs, dedup_objs)) => {
            // 若导入覆盖了当前已挂载分支，立刻重挂以消除陈旧快照视图。
            if BOOTSTRAPPED.0.get() {
                let st = overlay_state();
                if st.branch == target_branch {
                    let store = StoreIpc::new();
                    if let Ok(root) = store.branch_root(target_branch) {
                        if let Ok(next_ov) = WorkspaceOverlay::mount(st.ws_id, &store, root) {
                            st.overlay = next_ov.with_tree_cap(FS_CONTENT_MAX);
                        }
                    }
                }
            }
            reply(vfs_cmd, ERR_SUCCESS, new_objs, dedup_objs);
        }
        Err(code) => reply(vfs_cmd, code, 0, 0),
    }
}

fn fs_overlay_status(data_off: usize) {
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_OVERLAY_STATUS, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let b = st.branch.as_bytes();
    let blen = b.len().min(32);
    block_write(data_off, &b[..blen]);
    block_write(data_off + blen, &[0]);
    let base_root = st.overlay.base_root();
    let root_bytes = base_root.as_bytes();
    let prefix = u64::from_le_bytes([
        root_bytes[0],
        root_bytes[1],
        root_bytes[2],
        root_bytes[3],
        root_bytes[4],
        root_bytes[5],
        root_bytes[6],
        root_bytes[7],
    ]);
    let dirty = st.overlay.dirty_count() as u64;
    reply(CMD_OVERLAY_STATUS, ERR_SUCCESS, dirty, prefix);
}

fn fs_store_passthrough(vfs_cmd: u8, store_cmd: u8) {
    let req = send_msg_mut();
    *req = Message::new();
    req.payload[0] = store_cmd;
    if syscall::ipc_send(ST_PID, req) != Error::Success {
        reply(vfs_cmd, ERR_STORE, 0, 0);
        return;
    }
    let st_reply = wait_service_reply(ST_PID, store_cmd);
    let code = payload_u32(&st_reply, 4);
    if code != STORE_ERR_SUCCESS {
        reply(vfs_cmd, store_code_to_vfs(code), 0, 0);
        return;
    }
    reply_mtime(
        vfs_cmd,
        ERR_SUCCESS,
        payload_u64(&st_reply, 8),
        payload_u64(&st_reply, 16),
        payload_u64(&st_reply, 24),
    );
}

/// ADR-T1：Workspace Base 环境元数据在 Lore 树内的受保护宿主路径（被只读 `pkgfs` 挂载遮蔽，普通 `/pkg` 路径不可伪造）。
const WS_ENV_BACKING_PATH: &str = "/pkg/@env";

fn fs_ws_env_load(data_off: usize) {
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_WS_ENV_LOAD, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let store = StoreIpc::new();
    match st.overlay.read(&store, WS_ENV_BACKING_PATH) {
        Ok(raw) => match sos_services::ws_env::decode_senv(&raw) {
            Ok((rev, packed)) => {
                if data_off > sos_services::store_protocol::MEGAPAGE - packed.len() {
                    reply(CMD_WS_ENV_LOAD, ERR_INVALID_ARG, 0, 0);
                    return;
                }
                block_write(data_off, packed);
                reply(CMD_WS_ENV_LOAD, ERR_SUCCESS, packed.len() as u64, rev as u64);
            }
            Err(_) => reply(CMD_WS_ENV_LOAD, ERR_STORE, 0, 0),
        },
        Err(FsError::NotFound { .. }) => {
            let mut def = [0u8; 128];
            let n = sos_services::ws_env::default_base_packed(&mut def).unwrap_or(4);
            if data_off > sos_services::store_protocol::MEGAPAGE - n {
                reply(CMD_WS_ENV_LOAD, ERR_INVALID_ARG, 0, 0);
                return;
            }
            block_write(data_off, &def[..n]);
            reply(CMD_WS_ENV_LOAD, ERR_SUCCESS, n as u64, 0);
        }
        Err(e) => reply(CMD_WS_ENV_LOAD, fs_err_code(&e), 0, 0),
    }
}

fn fs_ws_env_commit(expected_rev: u32, data_off: usize, data_len: usize) {
    if !(4..=shared::startup::ENV_SIZE).contains(&data_len)
        || data_off > sos_services::store_protocol::MEGAPAGE - data_len
    {
        reply(CMD_WS_ENV_COMMIT, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let mut packed = vec![0u8; data_len];
    block_read(data_off, &mut packed);
    let Ok(var_count) = sos_services::ws_env::validate_canonical(&packed) else {
        reply(CMD_WS_ENV_COMMIT, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let st = match ensure_overlay() {
        Ok(s) => s,
        Err(e) => {
            reply(CMD_WS_ENV_COMMIT, fs_err_code(&e), 0, 0);
            return;
        }
    };
    let mut store = StoreIpc::new();
    let current_rev = match st.overlay.read(&store, WS_ENV_BACKING_PATH) {
        Ok(raw) => match sos_services::ws_env::decode_senv(&raw) {
            Ok((rev, _)) => rev,
            Err(_) => {
                reply(CMD_WS_ENV_COMMIT, ERR_STORE, 0, 0);
                return;
            }
        },
        Err(FsError::NotFound { .. }) => 0,
        Err(e) => {
            reply(CMD_WS_ENV_COMMIT, fs_err_code(&e), 0, 0);
            return;
        }
    };
    if current_rev != expected_rev {
        reply(CMD_WS_ENV_COMMIT, ERR_ENV_CONFLICT, 0, current_rev as u64);
        return;
    }
    let Some(new_rev) = current_rev.checked_add(1) else {
        reply(CMD_WS_ENV_COMMIT, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let mut senv_buf = vec![0u8; sos_services::ws_env::SENV_HEADER_LEN + data_len];
    let Ok(senv_len) = sos_services::ws_env::encode_senv(new_rev, &packed, &mut senv_buf) else {
        reply(CMD_WS_ENV_COMMIT, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let now = syscall::time();
    let res = if st.overlay.dirty_count() == 0 {
        (|| -> Result<(), FsError> {
            match st.overlay.stat_meta("/pkg") {
                Ok((EntryKind::Dir, _, _)) => {}
                Err(FsError::NotFound { .. }) => st.overlay.mkdir("/pkg", now)?,
                Ok(_) => {
                    return Err(FsError::NotADirectory {
                        path: String::from("/pkg"),
                    })
                }
                Err(e) => return Err(e),
            }
            st.overlay.write(WS_ENV_BACKING_PATH, &senv_buf[..senv_len], now)?;
            let _ = st.overlay.commit(&mut store)?;
            Ok(())
        })()
    } else {
        (|| -> Result<(), FsError> {
            let mut base_ov =
                WorkspaceOverlay::mount(st.ws_id, &store, st.overlay.base_root())?
                    .with_tree_cap(FS_CONTENT_MAX);
            match base_ov.stat_meta("/pkg") {
                Ok((EntryKind::Dir, _, _)) => {}
                Err(FsError::NotFound { .. }) => base_ov.mkdir("/pkg", now)?,
                Ok(_) => {
                    return Err(FsError::NotADirectory {
                        path: String::from("/pkg"),
                    })
                }
                Err(e) => return Err(e),
            }
            base_ov.write(WS_ENV_BACKING_PATH, &senv_buf[..senv_len], now)?;
            let _ = base_ov.commit(&mut store)?;
            let _ = base_ov.merge_overlay(&st.overlay);
            st.overlay = base_ov;
            Ok(())
        })()
    };
    match res {
        Ok(()) => reply(CMD_WS_ENV_COMMIT, ERR_SUCCESS, new_rev as u64, var_count as u64),
        Err(e) => reply(CMD_WS_ENV_COMMIT, fs_err_code(&e), 0, 0),
    }
}

// ---- WorkspaceOverlay 文件写入实现 ----

fn fs_write(path: &str, rel: &str, data_off: usize, data_len: usize, write_off: u32) {
    let mut incoming = vec![0u8; data_len];
    block_read(data_off, &mut incoming);
    let st = overlay_state();
    let content = if write_off == 0 {
        incoming
    } else {
        let store = StoreIpc::new();
        let existing = match st.overlay.read(&store, rel) {
            Ok(c) => c,
            Err(FsError::NotFound { .. }) => Vec::new(),
            Err(e) => {
                put_fs_err(CMD_WRITE, path, &e);
                reply(CMD_WRITE, fs_err_code(&e), 0, 0);
                return;
            }
        };
        let mut out = vec![0u8; FS_CONTENT_MAX];
        match write_apply(&existing, write_off, &incoming, &mut out) {
            Some(n) => {
                out.truncate(n);
                out
            }
            None => {
                reply(CMD_WRITE, ERR_INVALID_ARG, 0, 0);
                return;
            }
        }
    };
    match st.overlay.write(rel, &content, syscall::time()) {
        Ok(()) => {
            reply(CMD_WRITE, ERR_SUCCESS, data_len as u64, 0);
        }
        Err(e) => {
            put_fs_err(CMD_WRITE, path, &e);
            reply(CMD_WRITE, fs_err_code(&e), 0, 0);
        }
    }
}

fn put_fs_err(cmd: u8, path: &str, e: &FsError) {
    put_path_err(cmd, path, fs_err_code(e));
}

fn put_path_err(cmd: u8, path: &str, code: u32) {
    let name = match cmd {
        CMD_LS => "ls",
        CMD_STAT => "stat",
        CMD_READ => "read",
        CMD_WRITE => "write",
        CMD_MKDIR => "mkdir",
        CMD_RM => "rm",
        CMD_SNAPSHOT => "snapshot",
        CMD_ROLLBACK => "rollback",
        _ => "fs",
    };
    putstr("[service-vfs] ");
    putstr(name);
    putstr(" ");
    put_path(path);
    putstr(" -> ");
    putstr(fs_err_name(code));
    putstr("\n");
}

// ---- tmpfs 命令实现（路径分量已剥去 "tmp"）----

fn disk_write(fs: &dyn FileSystem, rel: &str, data_off: usize, data_len: usize, write_off: u32) {
    if rel == "/" {
        reply(CMD_WRITE, ERR_ISDIR, 0, 0);
        return;
    }
    let Some((parent_rel, name)) = parent_and_name(rel) else {
        reply(CMD_WRITE, ERR_ISDIR, 0, 0);
        return;
    };
    let parent = match walk(fs, parent_rel) {
        Ok(n) => n,
        Err(e) => {
            reply(CMD_WRITE, vfs_err_code(&e), 0, 0);
            return;
        }
    };
    let file = match parent.lookup(name) {
        Ok(n) if n.type_() == NodeKind::Dir => {
            reply(CMD_WRITE, ERR_ISDIR, 0, 0);
            return;
        }
        Ok(n) => n,
        Err(VfsError::NotFound) => match parent.create(name, NodeKind::File) {
            Ok(n) => n,
            Err(e) => {
                reply(CMD_WRITE, vfs_err_code(&e), 0, 0);
                return;
            }
        },
        Err(e) => {
            reply(CMD_WRITE, vfs_err_code(&e), 0, 0);
            return;
        }
    };
    let mut incoming = vec![0u8; data_len];
    block_read(data_off, &mut incoming);
    let off = if write_off == WRITE_APPEND {
        file.size()
    } else {
        write_off as u64
    };
    match file.write_at(off, &incoming) {
        Ok(n) => {
            if !quiet() {
                putstr("[sos-services] service-vfs: write ");
                put_path("/mnt/disk");
                if rel != "/" {
                    put_path(rel);
                }
                putstr(" -> ");
                putdec(n);
                putstr(" bytes (fatfs)\n");
            }
            reply(CMD_WRITE, ERR_SUCCESS, n as u64, 0);
        }
        Err(e) => {
            reply(CMD_WRITE, vfs_err_code(&e), 0, 0);
        }
    }
}

fn tmp_write(
    tmpfs: &ramfs::RamFs,
    path: &str,
    rel: &str,
    data_off: usize,
    data_len: usize,
    write_off: u32,
) {
    tmpfs.set_clock(syscall::time());
    let Some((parent_rel, name)) = parent_and_name(rel) else {
        reply(CMD_WRITE, ERR_ISDIR, 0, 0);
        return;
    };
    let parent = match walk(tmpfs, parent_rel) {
        Ok(n) => n,
        Err(e) => {
            reply(CMD_WRITE, vfs_err_code(&e), 0, 0);
            return;
        }
    };
    let file = match parent.lookup(name) {
        Ok(n) if n.type_() == NodeKind::Dir => {
            reply(CMD_WRITE, ERR_ISDIR, 0, 0);
            return;
        }
        Ok(n) => n,
        Err(VfsError::NotFound) => match parent.create(name, NodeKind::File) {
            Ok(n) => n,
            Err(VfsError::NoSpace) => {
                putstr("[service-vfs] tmpfs write ENOSPC: node table (");
                putdec(ramfs::NODES);
                putstr(") exhausted\n");
                reply(CMD_WRITE, ERR_NOSPC, 0, 0);
                return;
            }
            Err(e) => {
                reply(CMD_WRITE, vfs_err_code(&e), 0, 0);
                return;
            }
        },
        Err(e) => {
            reply(CMD_WRITE, vfs_err_code(&e), 0, 0);
            return;
        }
    };
    let mut incoming = vec![0u8; data_len];
    block_read(data_off, &mut incoming);
    let offset = if write_off == WRITE_APPEND {
        file.size()
    } else {
        u64::from(write_off)
    };
    if incoming.len() > ramfs::ARENA {
        putstr("[service-vfs] tmpfs write ENOSPC: arena (");
        putdec(ramfs::ARENA);
        putstr("B) exhausted\n");
        reply(CMD_WRITE, ERR_NOSPC, 0, 0);
        return;
    }
    let Some(end) = offset.checked_add(incoming.len() as u64) else {
        reply(CMD_WRITE, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let new_len = if offset == 0 {
        incoming.len() as u64
    } else {
        file.size().max(end)
    };
    if new_len > FS_CONTENT_MAX as u64 {
        reply(CMD_WRITE, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if new_len > ramfs::ARENA as u64 {
        putstr("[service-vfs] tmpfs write ENOSPC: arena (");
        putdec(ramfs::ARENA);
        putstr("B) exhausted\n");
        reply(CMD_WRITE, ERR_NOSPC, 0, 0);
        return;
    }
    match file.write_at(offset, &incoming) {
        Ok(_) => {}
        Err(VfsError::NoSpace) => {
            putstr("[service-vfs] tmpfs write ENOSPC: arena (");
            putdec(ramfs::ARENA);
            putstr("B) exhausted\n");
            reply(CMD_WRITE, ERR_NOSPC, 0, 0);
            return;
        }
        Err(VfsError::BadPath) => {
            reply(CMD_WRITE, ERR_INVALID_ARG, 0, 0);
            return;
        }
        Err(error) => {
            reply(CMD_WRITE, vfs_err_code(&error), 0, 0);
            return;
        }
    }
    if !clean() {
        putstr("[sos-services] service-vfs: write ");
        put_path(path);
        putstr(" -> ");
        putdec(data_len);
        putstr(" bytes (tmpfs)\n");
    }
    reply(CMD_WRITE, ERR_SUCCESS, data_len as u64, 0);
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    audit_str("[service-vfs] PANIC: ");
    if let Some(location) = info.location() {
        audit_str(location.file());
        audit_str(":");
        audit_dec(location.line() as usize);
    } else {
        audit_str("unknown location");
    }
    audit_str("\n");
    loop {}
}
