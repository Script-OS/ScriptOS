//! service-vfs —— 虚拟文件系统服务（Task FS-1，well-known pid 13，D51/D52）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）。**镜像无静态槽**（cache 区 8 槽与
//! 内核 guest 区 16 块均已满——行级核实 2026-08-16）：flat 镜像由 run.sh
//! 装入 RAM disk 未用区 0x8A200000（blktest 仅用块 42），pm 运行期复制进
//! MM 池块后经 process_create 创建（内核 guest 区 HPA → RWX → .bss 可写；
//! = D46「运行期从存储装载程序」+ D50 RAM disk 数据面的组合延伸）。
//! 本进程全部可写状态（64KiB 链接栈 + 1MiB+128KiB size-class 堆 + tmpfs inode 表/8KiB heap）
//! 都在镜像块 .bss 内——**不占独立 MM 可写块**（资源账见 service_pm
//! fs_scenario / normal_boot 头注释）。
//!
//! 架构（D51 方案 C 分层混合）：
//! - `/` = lorefs：lore 仓库当前分支 tip 上的最新树提交（[`lore_store::
//!   FsBackend`]；树编辑 = CoW 内容提交；快照/回滚 = 分支操作——与既有
//!   snapshot/rollback 同源）。对象只经 **store 既有 IPC 命令**
//! （commit/checkout/branch/branch-tip/history + 共享块数据面）存取——
//! 后端单一所有者 = store，本进程不触碰 store 的后端区块。
//! - `/tmp` = tmpfs：.bss 内有界 inode 树（64 节点 + 8KiB `mem::Heap`，
//!   结构化 ENOSPC）；**内存语义——不参与快照/回滚**（snapshot/rollback 只作用于
//!   lorefs 根挂载，D51）。
//! - `/disk` = FAT32 只读挂载后置（FS-2）。
//!
//! 接口面 = IPC 协议 + 共享块数据面（零新 syscall；协议见 `vfs_protocol`）。
//! **Task FS-2**：CMD_READ 载荷 `[28..32]=offset` u32；`offset=0 &&
//! data_len=0` 仍为整文件（VERIFY/cat/exec 物化零回归）；部分读经
//! `vfs_protocol::read_slice`（lorefs/tmpfs 共用）。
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
//! → 内核 exit；批准等待期间继续服务命令 1-9，D43 teardown 可读）。

#![no_std]
#![no_main]

extern crate alloc;

use core::arch::global_asm;
use core::cell::{Cell, UnsafeCell};
use core::panic::PanicInfo;
use core::ptr::NonNull;

global_asm!(include_str!("../../entry.S"));

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use lore_store::fs::EntryKind;
use lore_store::{FsBackend, FsError, FsStore, Hash};
use mem::Heap;
use shared::{Error, Message};
use sos_services::bump::BumpAllocator;
use sos_services::cap_protocol::{CAP_FS_READ, CAP_FS_WRITE, CMD_CAP_QUERY};
use sos_services::console::{putdec, puthex, putstr};
use sos_services::mm_protocol::{CMD_MAP, PERM_RW};
use sos_services::pm_protocol::PM_PID;
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::reg_protocol::CMD_REGISTER;
use sos_services::store_protocol::{
    BRANCH_CREATE, BRANCH_SWITCH, CMD_BRANCH, CMD_BRANCH_TIP, CMD_CHECKOUT, CMD_COMMIT,
    CMD_HISTORY, ERR_SUCCESS as STORE_ERR_SUCCESS,
};
use sos_services::syscall;
use sos_services::clean;
use sos_services::quiet;
use sos_services::vfs_protocol::{
    read_slice, write_apply, CMD_LS, CMD_MKDIR, CMD_MOUNTS, CMD_READ, CMD_RM, CMD_ROLLBACK,
    CMD_SHUTDOWN, CMD_SNAPSHOT, CMD_STAT, CMD_WRITE, DATA_OFF, ERR_BADPATH, ERR_CAP_DENIED,
    ERR_EXISTS, ERR_INVALID_ARG, ERR_ISDIR, ERR_NAMETOOLONG, ERR_NOENT, ERR_NOSPC, ERR_NOTDIR,
    ERR_STORE, ERR_SUCCESS, FS_CONTENT_MAX, GO_MAGIC, MOUNT_ROOT, MOUNT_TMP, NAME_VFS, SCRATCH_VA,
    STORE_IO_OFF, STORE_IO_SIZE,
};

#[global_allocator]
static ALLOC: BumpAllocator = BumpAllocator::new();

/// IPC-REG 的 well-known pid（provider 注册目标）。
const IP_PID: usize = 3;
/// MM 的 well-known pid（客户端区块共享映射请求目标）。
const MM_PID: usize = 2;
/// store 的 well-known pid（lorefs 对象唯一所有者）。
const ST_PID: usize = 6;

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
struct StoreIoSave(UnsafeCell<[u8; STORE_IO_SIZE]>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for StoreIoSave {}
static STORE_IO_SAVE: StoreIoSave = StoreIoSave(UnsafeCell::new([0; STORE_IO_SIZE]));

/// lorefs bootstrap 已完成标志（首个 lorefs 操作前惰性执行——bootstrap
/// 需要 store 数据面 = 客户端区块，GO 时无客户端）。
struct Bootstrapped(Cell<bool>);
/// SAFETY：同 RecvBuf（单 hart 顺序执行）。
unsafe impl Sync for Bootstrapped {}

// ---- tmpfs（.bss 有界 inode 树；内存语义——不参与快照，D51）----

/// tmpfs 节点数上限（含根）。
const TMPFS_NODES: usize = 64;
/// tmpfs 内容 arena 上限（字节）——ENOSPC 结构化边界。MEM-4 起走
/// `mem::Heap`（不再自建 first-fit / 空闲表）。
const TMPFS_ARENA: usize = 8 * 1024;
/// 名字分量上限（字节，不含 NUL）。
const TMPFS_NAME_MAX: usize = 31;

#[derive(Clone, Copy)]
struct TmpNode {
    used: bool,
    is_dir: bool,
    name_len: u8,
    name: [u8; TMPFS_NAME_MAX],
    /// 父节点下标（根 = 0 自指）。
    parent: u16,
    /// 文件内容：arena 内 payload 偏移（`mem::Heap`；len=0 则无块）。
    off: u32,
    len: u32,
    /// 上次写入的 rdtime（SYSCALL_TIME；⑦ 起步，非墙钟）。
    mtime: u64,
}

impl TmpNode {
    const EMPTY: TmpNode = TmpNode {
        used: false,
        is_dir: false,
        name_len: 0,
        name: [0; TMPFS_NAME_MAX],
        parent: 0,
        off: 0,
        len: 0,
        mtime: 0,
    };

    fn name_str(&self) -> &str {
        core::str::from_utf8(&self.name[..self.name_len as usize]).unwrap_or("")
    }
}

struct TmpNodes(UnsafeCell<[TmpNode; TMPFS_NODES]>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for TmpNodes {}
static TMP_NODES: TmpNodes = TmpNodes(UnsafeCell::new([TmpNode::EMPTY; TMPFS_NODES]));

#[repr(align(16))]
struct TmpArenaBytes([u8; TMPFS_ARENA]);
struct TmpArena(UnsafeCell<TmpArenaBytes>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for TmpArena {}
static TMP_ARENA: TmpArena = TmpArena(UnsafeCell::new(TmpArenaBytes([0; TMPFS_ARENA])));

struct TmpHeap(UnsafeCell<Option<Heap>>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for TmpHeap {}
static TMP_HEAP: TmpHeap = TmpHeap(UnsafeCell::new(None));

fn tmpfs_heap() -> &'static mut Heap {
    // SAFETY：单 hart；tmpfs alloc/free 唯一入口。
    unsafe {
        let slot = &mut *TMP_HEAP.0.get();
        if slot.is_none() {
            let base = (*TMP_ARENA.0.get()).0.as_mut_ptr();
            *slot = Some(Heap::new(base, TMPFS_ARENA));
        }
        slot.as_mut().unwrap()
    }
}

fn tmpfs_base() -> usize {
    // SAFETY：arena 静态，地址恒定。
    unsafe { (*TMP_ARENA.0.get()).0.as_mut_ptr() as usize }
}

/// tmpfs 初始化：根目录（下标 0，parent 自指）。
fn tmpfs_init() {
    // SAFETY：单 hart 顺序执行；boot 期单次调用。
    unsafe {
        let nodes = &mut *TMP_NODES.0.get();
        nodes[0] = TmpNode {
            used: true,
            is_dir: true,
            name_len: 0,
            name: [0; TMPFS_NAME_MAX],
            parent: 0,
            off: 0,
            len: 0,
            mtime: 0,
        };
    }
}

/// 内容分配（MEM-4：`mem::Heap`；size 0 = 无块，偏移 0）。
fn tmpfs_alloc(size: u32) -> Option<u32> {
    if size == 0 {
        return Some(0);
    }
    let p = tmpfs_heap().alloc(size as usize)?;
    Some((p.as_ptr() as usize - tmpfs_base()) as u32)
}

/// 内容释放（len=0 无块）。
fn tmpfs_free(off: u32, len: u32) {
    if len == 0 {
        return;
    }
    let p = (tmpfs_base() + off as usize) as *mut u8;
    // SAFETY：off/len 来自本堆的成功 alloc。
    unsafe {
        if let Some(nn) = NonNull::new(p) {
            tmpfs_heap().dealloc(nn);
        }
    }
}

/// 逐分量定位节点（从根下标 0 起；返回终点下标）。缺失/类型不符 = None。
fn tmpfs_walk(comps: &[&str], want_dir: bool) -> Option<usize> {
    // SAFETY：单 hart 顺序执行。
    let nodes = unsafe { &*TMP_NODES.0.get() };
    let mut cur = 0usize;
    for (i, c) in comps.iter().enumerate() {
        let last = i + 1 == comps.len();
        let expect_dir = !last || want_dir;
        let mut next = None;
        for (idx, n) in nodes.iter().enumerate() {
            if n.used && n.parent as usize == cur && n.name_str() == *c {
                next = Some(idx);
                break;
            }
        }
        let idx = next?;
        if expect_dir && !nodes[idx].is_dir {
            return None;
        }
        if !expect_dir && nodes[idx].is_dir {
            return None;
        }
        cur = idx;
    }
    Some(cur)
}

// ---- lorefs 的 store IPC 接入面（FsStore trait 实现）----

/// store IPC 数据面 + 分支操作的 [`FsStore`] 实现。
///
/// 内容数据面 = **当前请求的客户端区块** offset 0（store 协议硬编码内容
/// 在区块 offset 0；客户端区块的 [0, STORE_IO_SIZE) 为 vfs↔store 独占区——见
/// `vfs_protocol` 布局约定）。客户端区块已由请求处理方映射在
/// [`SCRATCH_VA`]（本结构的方法只在请求处理期内调用）。
///
/// **FS-1 历史回溯边界（POC 语义，2026-08-16 实测）**：bootstrap/rollback
/// 沿分支历史逐修订 checkout 找树提交——历史链上含 E2b 的 256KiB blob
/// 修订，其物化会在 store 的 bump 堆分配 ~750KB（实测 store PANIC：
/// alloc capacity overflow）且 vfs 的 store-IO 区（16KiB）装不下。POC
/// 中**树提交只由本进程写出**（单 vfs 实例、零重启——Deferred ② 的
/// POC 规模），故 [`StoreIpc`] 维护本进程 commit 的修订集：历史回溯对
/// 集外修订直接视为非树（空内容，零 store 请求）；集内修订正常 checkout。
/// 升级路径（trigger = 跨进程/重启的树提交出现）：移除 known_revs 短路、
/// 恢复完整回溯 + store 侧大对象部分物化。
struct StoreIpc {
    /// 本进程 commit 的修订集（树提交 + 文件内容提交；checkout 判别用）。
    known_revs: Vec<Hash>,
}

impl StoreIpc {
    fn new() -> Self {
        StoreIpc {
            known_revs: Vec::new(),
        }
    }
}

impl FsStore for StoreIpc {
    fn commit_content(&mut self, content: &[u8]) -> Result<Hash, lore_store::Error> {
        if content.len() > FS_CONTENT_MAX {
            return Err(lore_store::Error::Backend(lore_store::BackendError::new(
                "vfs: content over store I/O zone",
            )));
        }
        with_store_io(|| {
        block_write(STORE_IO_OFF, content);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_COMMIT;
        msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(content.len() as u32).to_le_bytes());
        let err = syscall::ipc_send(ST_PID, msg);
        if err != Error::Success {
            return Err(ipc_err("commit send", err));
        }
        let reply = wait_store_reply(CMD_COMMIT);
        let reply_err = payload_u32(&reply, 4);
        if reply_err != STORE_ERR_SUCCESS {
            return Err(store_reply_err("commit", reply_err));
        }
        let mut raw = [0u8; 32];
        block_read(STORE_IO_OFF, &mut raw);
        let rev = Hash::from(raw);
        // 记录本进程写出的修订（历史回溯的 checkout 判别，见 StoreIpc 注释）。
        if !self.known_revs.contains(&rev) {
            self.known_revs.push(rev);
        }
        Ok(rev)
        })
    }

    fn checkout_content(&self, revision: &Hash) -> Result<Vec<u8>, lore_store::Error> {
        if !self.known_revs.contains(revision) {
            // 非本进程写出的修订（E2b/F1/G 的 blob 链历史）→ POC 中不可能
            // 是树提交 → 空内容（parse_tree → None = 非树）——避免 store
            // 侧大对象物化（256KiB blob 物化压垮 store bump 堆，实测）。
            return Ok(Vec::new());
        }
        with_store_io(|| {
        block_write(STORE_IO_OFF, revision.as_bytes());
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_CHECKOUT;
        msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
        let err = syscall::ipc_send(ST_PID, msg);
        if err != Error::Success {
            return Err(ipc_err("checkout send", err));
        }
        let reply = wait_store_reply(CMD_CHECKOUT);
        let reply_err = payload_u32(&reply, 4);
        if reply_err != STORE_ERR_SUCCESS {
            return Err(store_reply_err("checkout", reply_err));
        }
        let len = payload_u64(&reply, 8) as usize;
        // 内容超 store-IO 区（16KiB）→ 截断读：树 ≤ 16KiB 完整恢复；
        // 更大内容 parse_tree 的长度自洽检查失败 = 非树（POC 树 <1KiB，
        // 文件 ≤ FS_CONTENT_MAX < 区大小——正常路径不受影响）。
        let cap = if len > STORE_IO_SIZE { STORE_IO_SIZE } else { len };
        let mut out = Vec::with_capacity(cap);
        let mut chunk = [0u8; 64];
        let mut pos = 0usize;
        while pos < cap {
            let n = core::cmp::min(64, cap - pos);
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

    fn branch_revisions(&self, name: &str) -> Result<Vec<Hash>, lore_store::Error> {
        with_store_io(|| {
        let tag = branch_tag(name);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_HISTORY;
        msg.payload[4..12].copy_from_slice(&(client_hpa() as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&tag.to_le_bytes());
        let err = syscall::ipc_send(ST_PID, msg);
        if err != Error::Success {
            return Err(ipc_err("history send", err));
        }
        let reply = wait_store_reply(CMD_HISTORY);
        let reply_err = payload_u32(&reply, 4);
        if reply_err != STORE_ERR_SUCCESS {
            return Err(store_reply_err("history", reply_err));
        }
        let count = payload_u64(&reply, 8) as usize;
        if 4 + count * 40 > STORE_IO_SIZE {
            return Err(lore_store::Error::Backend(lore_store::BackendError::new(
                "vfs: branch history over store I/O zone",
            )));
        }
        let mut out = Vec::with_capacity(count);
        let mut raw = [0u8; 32];
        for i in 0..count {
            block_read(STORE_IO_OFF + 4 + i * 40 + 8, &mut raw);
            out.push(Hash::from(raw));
        }
        Ok(out)
        })
    }
}

/// 分支名 → 4 字节标签（与 shell/store 的 ≤4 字符约定一致；超长截断）。
fn branch_tag(name: &str) -> u32 {
    let mut tag = [b' '; 4];
    for (i, b) in name.as_bytes().iter().take(4).enumerate() {
        tag[i] = *b;
    }
    u32::from_le_bytes(tag)
}

/// 分支操作（create/switch；store CMD_BRANCH）。
fn branch_op(action: u32, name: &str, label: &str) -> Result<(), lore_store::Error> {
    let tag = branch_tag(name);
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_BRANCH;
    msg.payload[4..8].copy_from_slice(&action.to_le_bytes());
    msg.payload[8..12].copy_from_slice(&tag.to_le_bytes());
    let err = syscall::ipc_send(ST_PID, msg);
    if err != Error::Success {
        return Err(ipc_err(label, err));
    }
    let reply = wait_store_reply(CMD_BRANCH);
    let reply_err = payload_u32(&reply, 4);
    if reply_err != STORE_ERR_SUCCESS {
        return Err(store_reply_err(label, reply_err));
    }
    Ok(())
}

/// 分支 tip seq（snapshot 的结果打印用；store CMD_BRANCH_TIP）。
fn branch_tip_seq(name: &str) -> Result<u64, u32> {
    let tag = branch_tag(name);
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_BRANCH_TIP;
    msg.payload[4..8].copy_from_slice(&tag.to_le_bytes());
    let err = syscall::ipc_send(ST_PID, msg);
    if err != Error::Success {
        return Err(ERR_STORE);
    }
    let reply = wait_store_reply(CMD_BRANCH_TIP);
    let reply_err = payload_u32(&reply, 4);
    if reply_err != STORE_ERR_SUCCESS {
        return Err(ERR_STORE);
    }
    Ok(payload_u64(&reply, 8))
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
fn with_store_io<T>(f: impl FnOnce() -> T) -> T {
    // SAFETY：请求处理期 SCRATCH_VA 已映射；单 hart 顺序执行。
    unsafe {
        let save = &mut *STORE_IO_SAVE.0.get();
        for i in 0..STORE_IO_SIZE {
            save[i] = core::ptr::read_volatile((SCRATCH_VA + i) as *const u8);
        }
    }
    let r = f();
    unsafe {
        let save = &*STORE_IO_SAVE.0.get();
        for i in 0..STORE_IO_SIZE {
            core::ptr::write_volatile((SCRATCH_VA + i) as *mut u8, save[i]);
        }
    }
    r
}

/// MM map：把客户端区块 HPA 映射进自身根的 SCRATCH_VA（R|W）。
fn mm_map_client(hpa: usize) -> bool {
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_MAP;
    msg.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    msg.payload[12..20].copy_from_slice(&(SCRATCH_VA as u64).to_le_bytes());
    msg.payload[20..28].copy_from_slice(&(PERM_RW as u64).to_le_bytes());
    let err = syscall::ipc_send(MM_PID, msg);
    if err != Error::Success {
        putstr("[sos-services] service-vfs: mm_map send failed err ");
        putdec(err as usize);
        putstr("\n");
        return false;
    }
    let reply = recv_reply();
    let reply_err = payload_u32(&reply, 4);
    if reply_err != 0 {
        putstr("[sos-services] service-vfs: mm_map HPA ");
        puthex(hpa);
        putstr(" -> err ");
        putdec(reply_err as usize);
        putstr("\n");
        return false;
    }
    true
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

/// 等 store 回复（只认 sender==store && 命令回显；非匹配忽略并记日志）。
/// **架构裁决 2026-08-16**：pm 发送的 CMD_SHUTDOWN 不得丢弃——收到即走
/// shutdown_flow（丢弃 = pm 永久等待死锁，J4 stash 教训）。
fn wait_store_reply(cmd: u8) -> Message {
    loop {
        let reply = recv_reply();
        let sender = unsafe { core::ptr::read_volatile(&reply.sender as *const u32) } as usize;
        let echo = unsafe { core::ptr::read_volatile(reply.payload.as_ptr()) };
        if sender == ST_PID && echo == cmd {
            return reply;
        }
        if sender == PM_PID && echo == CMD_SHUTDOWN {
            shutdown_flow();
        }
        if !quiet() {
            putstr("[sos-services] service-vfs: unexpected message during store wait (payload[0]=");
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

fn store_reply_err(label: &str, code: u32) -> lore_store::Error {
    putstr("[sos-services] service-vfs: store ");
    putstr(label);
    putstr(" -> err ");
    putdec(code as usize);
    putstr(" (structured)\n");
    lore_store::Error::Backend(lore_store::BackendError::new("vfs: store command failed"))
}

/// 回复请求方：payload[0]=命令回显、[4..8]=err、[8..16]=值 0、[16..24]=值 1。
/// STAT 另写 [24..32]=mtime u64（⑦ rdtime；无则 0）。
fn reply(cmd: u8, code: u32, value0: u64, value1: u64) {
    reply_mtime(cmd, code, value0, value1, 0);
}

fn reply_mtime(cmd: u8, code: u32, value0: u64, value1: u64, mtime: u64) {
    // sender 由内核在 recv 期间写入——volatile。
    let sender =
        unsafe { core::ptr::read_volatile(&(*(RECV.0.get() as *const Message)).sender as *const u32) }
            as usize;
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

/// 向 PM query 请求者权限（D40③ 同款：策略在 PM，本服务只 query）。
/// 返回 shared::Error 值（Success = 快照含权或授权有效）。
fn pm_cap_query(requester: usize, cap: u32) -> u32 {
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CAP_QUERY;
    msg.payload[4..12].copy_from_slice(&(requester as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&cap.to_le_bytes());
    let err = syscall::ipc_send(PM_PID, msg);
    if err != Error::Success {
        putstr("[sos-services] service-vfs: cap query send failed err ");
        putdec(err as usize);
        putstr(" — deny (conservative)\n");
        return Error::CapDenied as u32;
    }
    loop {
        let r = recv_reply();
        let sender = unsafe { core::ptr::read_volatile(&r.sender as *const u32) } as usize;
        let echo = unsafe { core::ptr::read_volatile(r.payload.as_ptr()) };
        if sender == PM_PID && echo == CMD_CAP_QUERY {
            return payload_u32(&r, 4);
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

/// 打印路径（ASCII 输入按字节）。
fn put_path(path: &str) {
    for b in path.as_bytes() {
        syscall::putchar(*b);
    }
}

// ---- 主循环 ----

/// lorefs 后端（堆上；bootstrap 惰性）。
struct LoreFs(UnsafeCell<Option<FsBackend<StoreIpc>>>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for LoreFs {}
static LOREFS: LoreFs = LoreFs(UnsafeCell::new(None));

static BOOTSTRAPPED: Bootstrapped = Bootstrapped(core::cell::Cell::new(false));

fn lorefs() -> &'static mut FsBackend<StoreIpc> {
    // SAFETY：单 hart 顺序执行；请求处理路径唯一持有。
    let slot = unsafe { &mut *LOREFS.0.get() };
    if slot.is_none() {
        *slot = Some(FsBackend::new(StoreIpc::new()));
    }
    slot.as_mut().unwrap()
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
    if !quiet() {
        putstr("[sos-services] service-vfs: go received — mounts: / = lorefs (lore repo branch tip, snapshot/rollback = branch ops), /tmp = tmpfs (volatile, no snapshot), /disk = fat32-ro (FS-2 deferred) (D51)\n");
    }
    tmpfs_init();
    register_as_provider();

    loop {
        let msg = recv_msg_mut();
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            putstr("[sos-services] service-vfs: recv error ");
            putdec(err as usize);
            putstr(" — continue\n");
            continue;
        }
        let cmd = unsafe { core::ptr::read_volatile(msg.payload.as_ptr()) };
        match cmd {
            CMD_MOUNTS => handle_mounts(),
            CMD_LS | CMD_STAT | CMD_READ | CMD_WRITE | CMD_MKDIR | CMD_RM | CMD_SNAPSHOT
            | CMD_ROLLBACK => handle_fs(cmd, msg),
            CMD_SHUTDOWN => shutdown_flow(),
            other => {
                putstr("[sos-services] service-vfs: unknown command ");
                putdec(other as usize);
                putstr(" — ignored\n");
            }
        }
    }
}

/// pm → vfs 的 CMD_SHUTDOWN：走 pm 退出协议（批准等待期间继续服务）。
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

/// 等 pm 批准并退出；期间继续服务命令 1-9（D43 teardown 可读）。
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
            | CMD_ROLLBACK => handle_fs(cmd, msg),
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
    putstr(" (volatile inode tree, excluded from snapshot), /disk = fat32-ro (FS-2 deferred) (D51)\n");
    reply(CMD_MOUNTS, ERR_SUCCESS, 2, 0);
}

/// FS 命令公共前置：cap 拦截 → 客户端区块映射 → 路径读取 → 分发。
fn handle_fs(cmd: u8, msg: &Message) {
    let requester = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) } as usize;

    // ---- cap 拦截（D40③ 同款访问点；策略在 PM）----
    let needed = match cmd {
        CMD_LS | CMD_STAT | CMD_READ => CAP_FS_READ,
        _ => CAP_FS_WRITE,
    };
    let cap_err = pm_cap_query(requester, needed);
    if cap_err != Error::Success as u32 {
        let op = if needed == CAP_FS_READ { "read" } else { "write" };
        putstr("[sos-services] service-vfs: ");
        putstr(op);
        putstr(" CapDenied: pid ");
        putdec(requester);
        putstr(" lacks CAP_FS_");
        putstr(if needed == CAP_FS_READ { "READ" } else { "WRITE" });
        putstr(" (pm cap_query, D40-3 interception at vfs)\n");
        reply(cmd, ERR_CAP_DENIED, 0, 0);
        return;
    }

    // ---- 客户端区块映射 + 载荷解析 ----
    let hpa = payload_u64(msg, 4) as usize;
    let path_off = payload_u32(msg, 12) as usize;
    let path_len = payload_u32(msg, 16) as usize;
    let data_off = payload_u32(msg, 20) as usize;
    let data_len = payload_u32(msg, 24) as usize;
    // READ：len=0 表示整文件，不得被本守卫误杀（0 ≯ FS_CONTENT_MAX）。
    // READ + len>0 且 len>FS_CONTENT_MAX → InvalidArg（与 WRITE 同守卫）。
    if hpa == 0 || path_len > 128 || data_len > FS_CONTENT_MAX {
        putstr("[sos-services] service-vfs: request = InvalidArg (block/path/len)\n");
        reply(cmd, ERR_INVALID_ARG, 0, 0);
        return;
    }
    // FS-2/FS-3：READ/WRITE 读 payload[28..32]（LS/STAT 不读）。
    let io_off = if cmd == CMD_READ || cmd == CMD_WRITE {
        payload_u32(msg, 28)
    } else {
        0
    };
    if !mm_map_client(hpa) {
        reply(cmd, ERR_INVALID_ARG, 0, 0);
        return;
    }
    // SAFETY：请求处理期内写入（handle_fs 串行）。
    unsafe { *CLIENT_HPA.0.get() = hpa };

    let mut path_buf = [0u8; 129];
    block_read(path_off, &mut path_buf[..path_len]);
    let path = match core::str::from_utf8(&path_buf[..path_len]) {
        Ok(p) => p,
        Err(_) => {
            syscall::unmap_block(own_pid(), SCRATCH_VA);
            putstr("[sos-services] service-vfs: path not UTF-8 = EINVAL\n");
            reply(cmd, ERR_BADPATH, 0, 0);
            return;
        }
    };

    dispatch(cmd, path, data_off, data_len, io_off);

    syscall::unmap_block(own_pid(), SCRATCH_VA);
}

/// 本进程 pid（内核在 recv 时填写 recver——RECV 静态的 recver 字段 =
/// 本进程自身 pid；VERIFY 下 vfs 落首个空闲槽、NORMAL 下落 slot 13）。
fn own_pid() -> usize {
    unsafe {
        core::ptr::read_volatile(&(*(RECV.0.get() as *const Message)).recver as *const u32)
            as usize
    }
}

/// 命令分发（客户端区块已映射；路径已校验 UTF-8）。
/// `io_off`：READ = 读 offset；WRITE = 写 offset（0=覆盖）。
fn dispatch(cmd: u8, path: &str, data_off: usize, data_len: usize, io_off: u32) {
    // snapshot/rollback 的参数 = 分支名（非 '/' 前缀路径）——不走
    // split_path（会误判 BadPath）。分支操作不读树（snapshot 只动分支、
    // rollback 经自身 tips/历史定位恢复）→ bootstrap 非必需；后续首个
    // 树操作时惰性 bootstrap。
    if cmd == CMD_SNAPSHOT {
        fs_snapshot(path);
        return;
    }
    if cmd == CMD_ROLLBACK {
        fs_rollback(path);
        return;
    }
    let comps = match split_path(path) {
        Ok(c) => c,
        Err(code) => {
            put_path_err(cmd, path, code);
            reply(cmd, code, 0, 0);
            return;
        }
    };
    // 路由：/tmp → tmpfs；其余（含 /）→ lorefs。
    let is_tmp = comps.first() == Some(&"tmp");

    // lorefs 惰性 bootstrap（需要客户端区块 = 已映射，此处方可执行）。
    if !is_tmp && !BOOTSTRAPPED.0.get() {
        match lorefs().bootstrap() {
            Ok(()) => {
                BOOTSTRAPPED.0.set(true);
                if !quiet() {
                    putstr("[sos-services] service-vfs: lorefs bootstrap ok (branch ");
                    putstr(lorefs().current_branch());
                    putstr(", newest tree commit located among blob commits)\n");
                }
            }
            Err(e) => {
                putstr("[sos-services] service-vfs: lorefs bootstrap failed: ");
                putstr(&alloc::format!("{}", e));
                putstr("\n");
                reply(cmd, fs_err_code(&e), 0, 0);
                return;
            }
        }
    }

    match (cmd, is_tmp) {
        (CMD_LS, false) => fs_ls(path),
        (CMD_LS, true) => tmp_ls(&comps[1..]),
        (CMD_STAT, false) => fs_stat(path),
        (CMD_STAT, true) => tmp_stat(&comps[1..]),
        (CMD_READ, false) => fs_read(path, io_off, data_len as u32),
        (CMD_READ, true) => tmp_read(&comps[1..], io_off, data_len as u32),
        (CMD_WRITE, false) => fs_write(path, data_off, data_len, io_off),
        (CMD_WRITE, true) => tmp_write(&comps[1..], data_off, data_len, io_off),
        (CMD_MKDIR, false) => fs_mkdir(path),
        (CMD_MKDIR, true) => tmp_mkdir(&comps[1..]),
        (CMD_RM, false) => fs_rm(path),
        (CMD_RM, true) => tmp_rm(&comps[1..]),
        _ => reply(cmd, ERR_INVALID_ARG, 0, 0),
    }
}

/// 快照/回滚的名字 = path 参数（快照与回滚只作用于 lorefs 根挂载——
/// tmpfs 不参与，内存语义，D51）。
fn fs_snapshot(name: &str) {
    if name.is_empty() || name.contains('/') {
        reply(CMD_SNAPSHOT, ERR_BADPATH, 0, 0);
        return;
    }
    match lorefs().snapshot(name) {
        Ok(()) => {
            let seq = branch_tip_seq(name).unwrap_or(0);
            if !quiet() {
                putstr("[sos-services] service-vfs: snapshot '");
                putstr(name);
                putstr("' -> branch created + switched (same source as legacy snapshot), tip seq ");
                putdec(seq as usize);
                putstr("\n");
            }
            reply(CMD_SNAPSHOT, ERR_SUCCESS, seq, 0);
        }
        Err(e) => {
            put_fs_err(CMD_SNAPSHOT, name, &e);
            reply(CMD_SNAPSHOT, fs_err_code(&e), 0, 0);
        }
    }
}

fn fs_rollback(name: &str) {
    if name.is_empty() || name.contains('/') {
        reply(CMD_ROLLBACK, ERR_BADPATH, 0, 0);
        return;
    }
    match lorefs().rollback(name) {
        Ok(()) => {
            if !quiet() {
                putstr("[sos-services] service-vfs: rollback '");
                putstr(name);
                putstr("' -> branch switched + root tree restored (lorefs CoW root rollback)\n");
            }
            reply(CMD_ROLLBACK, ERR_SUCCESS, 0, 0);
        }
        Err(e) => {
            put_fs_err(CMD_ROLLBACK, name, &e);
            reply(CMD_ROLLBACK, fs_err_code(&e), 0, 0);
        }
    }
}

// ---- lorefs 命令实现 ----

fn fs_ls(path: &str) {
    match lorefs().ls(path) {
        Ok(entries) => {
            let mut names: Vec<(String, EntryKind)> = entries
                .into_iter()
                .map(|(n, k)| (n, k))
                .collect();
            if path == "/" {
                // 挂载点合成：tmp（tmpfs 挂载；lorefs 树不含该名字）。
                if !names.iter().any(|(n, _)| n == "tmp") {
                    names.push((String::from("tmp"), EntryKind::Dir));
                }
            }
            let mut out = String::new();
            for (n, k) in &names {
                out.push_str(n.as_str());
                if *k == EntryKind::Dir {
                    out.push('/');
                }
                out.push('\n');
            }
            let bytes = out.as_bytes();
            block_write(DATA_OFF, bytes);
            if !quiet() {
                putstr("[sos-services] service-vfs: ls ");
                put_path(path);
                putstr(" -> ");
                putdec(names.len());
                putstr(" entries (lorefs)\n");
            }
            reply(CMD_LS, ERR_SUCCESS, bytes.len() as u64, names.len() as u64);
        }
        Err(e) => {
            put_fs_err(CMD_LS, path, &e);
            reply(CMD_LS, fs_err_code(&e), 0, 0);
        }
    }
}

fn fs_stat(path: &str) {
    match lorefs().stat_meta(path) {
        Ok((kind, size, mtime)) => {
            reply_mtime(CMD_STAT, ERR_SUCCESS, kind as u64, size, mtime);
        }
        Err(e) => {
            put_fs_err(CMD_STAT, path, &e);
            reply(CMD_STAT, fs_err_code(&e), 0, 0);
        }
    }
}

fn fs_read(path: &str, offset: u32, len: u32) {
    match lorefs().read(path) {
        Ok(content) => {
            // 整文件路径保留旧 ENAMETOOLONG 守卫（offset=0 && len=0）。
            if offset == 0 && len == 0 && content.len() > FS_CONTENT_MAX {
                reply(CMD_READ, ERR_NAMETOOLONG, 0, 0);
                return;
            }
            let slice = read_slice(&content, offset, len);
            block_write(DATA_OFF, slice);
            if !quiet() {
                if offset == 0 && len == 0 {
                    // VERIFY 锚点：offset=0&&len=0 路径逐字保留。
                    putstr("[sos-services] service-vfs: read ");
                    put_path(path);
                    putstr(" -> ");
                    putdec(slice.len());
                    putstr(" bytes (lorefs, verified checkout)\n");
                } else {
                    putstr("[sos-services] service-vfs: read ");
                    put_path(path);
                    putstr(" off=");
                    putdec(offset as usize);
                    putstr(" len=");
                    putdec(slice.len());
                    putstr(" (lorefs)\n");
                }
            }
            reply(CMD_READ, ERR_SUCCESS, slice.len() as u64, 0);
        }
        Err(e) => {
            put_fs_err(CMD_READ, path, &e);
            reply(CMD_READ, fs_err_code(&e), 0, 0);
        }
    }
}

fn fs_write(path: &str, data_off: usize, data_len: usize, write_off: u32) {
    let mut incoming = vec![0u8; data_len];
    block_read(data_off, &mut incoming);
    let content = if write_off == 0 {
        incoming
    } else {
        let existing = match lorefs().read(path) {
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
    match lorefs().write(path, &content, syscall::time()) {
        Ok(()) => {
            if !quiet() {
                putstr("[sos-services] service-vfs: write ");
                put_path(path);
                putstr(" -> ");
                putdec(data_len);
                putstr(" bytes (lorefs CoW commit)\n");
            }
            reply(CMD_WRITE, ERR_SUCCESS, data_len as u64, 0);
        }
        Err(e) => {
            put_fs_err(CMD_WRITE, path, &e);
            reply(CMD_WRITE, fs_err_code(&e), 0, 0);
        }
    }
}

fn fs_mkdir(path: &str) {
    match lorefs().mkdir(path, syscall::time()) {
        Ok(()) => {
            if !quiet() {
                putstr("[sos-services] service-vfs: mkdir ");
                put_path(path);
                putstr(" -> ok (lorefs tree commit)\n");
            }
            reply(CMD_MKDIR, ERR_SUCCESS, 0, 0);
        }
        Err(e) => {
            put_fs_err(CMD_MKDIR, path, &e);
            reply(CMD_MKDIR, fs_err_code(&e), 0, 0);
        }
    }
}

fn fs_rm(path: &str) {
    match lorefs().rm(path) {
        Ok(()) => {
            if !quiet() {
                putstr("[sos-services] service-vfs: rm ");
                put_path(path);
                putstr(" -> ok (lorefs tree commit)\n");
            }
            reply(CMD_RM, ERR_SUCCESS, 0, 0);
        }
        Err(e) => {
            put_fs_err(CMD_RM, path, &e);
            reply(CMD_RM, fs_err_code(&e), 0, 0);
        }
    }
}

fn put_fs_err(cmd: u8, path: &str, e: &FsError) {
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
    putstr("[sos-services] service-vfs: ");
    putstr(name);
    putstr(" ");
    put_path(path);
    putstr(" -> ");
    putstr(fs_err_name(fs_err_code(e)));
    putstr(" (structured, not silent)\n");
}

fn put_path_err(cmd: u8, path: &str, code: u32) {
    put_fs_err(cmd, path, &FsError::BadPath {
        path: String::new(),
    });
    let _ = code;
}

// ---- tmpfs 命令实现（路径分量已剥去 "tmp"）----

/// 打印 tmpfs 完整路径（诊断行用；comps 为剥去 "tmp" 后的分量）。
fn put_tmp_path(comps: &[&str]) {
    putstr("/tmp");
    for c in comps {
        putstr("/");
        putstr(c);
    }
}

fn tmp_ls(comps: &[&str]) {
    match tmpfs_walk(comps, true) {
        Some(dir) => {
            // SAFETY：单 hart 顺序执行。
            let nodes = unsafe { &*TMP_NODES.0.get() };
            let mut out = String::new();
            let mut count = 0usize;
            for n in nodes.iter() {
                if n.used && n.parent as usize == dir {
                    out.push_str(n.name_str());
                    if n.is_dir {
                        out.push('/');
                    }
                    out.push('\n');
                    count += 1;
                }
            }
            let bytes = out.as_bytes();
            block_write(DATA_OFF, bytes);
            // 三模式 debug 分级（2026-08-17）：tmpfs per-command 结果行 =
            // N1 例外证据行——'D'/'V' 打印、'N' 纯净静默。
            if !clean() {
                putstr("[sos-services] service-vfs: ls ");
                put_tmp_path(comps);
                putstr(" -> ");
                putdec(count);
                putstr(" entries (tmpfs, volatile)\n");
            }
            reply(CMD_LS, ERR_SUCCESS, bytes.len() as u64, count as u64);
        }
        None => {
            reply(CMD_LS, ERR_NOENT, 0, 0);
        }
    }
}

fn tmp_stat(comps: &[&str]) {
    if comps.is_empty() {
        reply(CMD_STAT, ERR_SUCCESS, EntryKind::Dir as u64, 0);
        return;
    }
    match tmpfs_walk(comps, false) {
        Some(idx) => {
            // SAFETY：单 hart 顺序执行。
            let nodes = unsafe { &*TMP_NODES.0.get() };
            let n = nodes[idx];
            reply_mtime(
                CMD_STAT,
                ERR_SUCCESS,
                if n.is_dir { EntryKind::Dir as u64 } else { EntryKind::File as u64 },
                n.len as u64,
                n.mtime,
            );
        }
        None => match tmpfs_walk(comps, true) {
            Some(_) => reply(CMD_STAT, ERR_SUCCESS, EntryKind::Dir as u64, 0),
            None => reply(CMD_STAT, ERR_NOENT, 0, 0),
        },
    }
}

fn tmp_read(comps: &[&str], offset: u32, req_len: u32) {
    if comps.is_empty() {
        reply(CMD_READ, ERR_ISDIR, 0, 0);
        return;
    }
    match tmpfs_walk(comps, false) {
        Some(idx) => {
            // SAFETY：单 hart 顺序执行。
            let (off, file_len) = {
                let nodes = unsafe { &*TMP_NODES.0.get() };
                (nodes[idx].off, nodes[idx].len)
            };
            let mut out = vec![0u8; file_len as usize];
            // SAFETY：arena 在 .bss 内、off/len 由分配器维护。
            unsafe {
                let arena = &(*TMP_ARENA.0.get()).0;
                out.copy_from_slice(&arena[off as usize..(off + file_len) as usize]);
            }
            let slice = read_slice(&out, offset, req_len);
            block_write(DATA_OFF, slice);
            if offset == 0 && req_len == 0 {
                // 三模式 debug 分级（2026-08-17）：tmpfs per-command 结果行 =
                // N1 例外证据行——'D'/'V' 打印、'N' 纯净静默。
                // VERIFY 锚点：offset=0&&len=0 路径逐字保留。
                if !clean() {
                    putstr("[sos-services] service-vfs: read ");
                    put_tmp_path(comps);
                    putstr(" -> ");
                    putdec(slice.len());
                    putstr(" bytes (tmpfs)\n");
                }
            } else if !quiet() {
                putstr("[sos-services] service-vfs: read ");
                put_tmp_path(comps);
                putstr(" off=");
                putdec(offset as usize);
                putstr(" len=");
                putdec(slice.len());
                putstr(" (tmpfs)\n");
            }
            reply(CMD_READ, ERR_SUCCESS, slice.len() as u64, 0);
        }
        None => {
            if tmpfs_walk(comps, true).is_some() {
                reply(CMD_READ, ERR_ISDIR, 0, 0);
            } else {
                reply(CMD_READ, ERR_NOENT, 0, 0);
            }
        }
    }
}

fn tmp_write(comps: &[&str], data_off: usize, data_len: usize, write_off: u32) {
    if comps.is_empty() {
        reply(CMD_WRITE, ERR_ISDIR, 0, 0);
        return;
    }
    if comps.len() > 1 {
        // 父目录必须存在且为目录。
        if tmpfs_walk(&comps[..comps.len() - 1], true).is_none() {
            reply(CMD_WRITE, ERR_NOENT, 0, 0);
            return;
        }
    }
    let name = comps[comps.len() - 1];
    if name.len() > TMPFS_NAME_MAX {
        reply(CMD_WRITE, ERR_NAMETOOLONG, 0, 0);
        return;
    }
    let existing = tmpfs_walk(comps, false);
    if existing.is_none() && tmpfs_walk(comps, true).is_some() {
        reply(CMD_WRITE, ERR_ISDIR, 0, 0);
        return;
    }
    let mut incoming = vec![0u8; data_len];
    block_read(data_off, &mut incoming);
    let content = if write_off == 0 {
        incoming
    } else {
        let old = if let Some(idx) = existing {
            // SAFETY：单 hart；先拷旧内容再释放。
            unsafe {
                let n = (*TMP_NODES.0.get())[idx];
                let arena = &(*TMP_ARENA.0.get()).0;
                let mut v = vec![0u8; n.len as usize];
                v.copy_from_slice(&arena[n.off as usize..(n.off + n.len) as usize]);
                v
            }
        } else {
            Vec::new()
        };
        let mut out = vec![0u8; FS_CONTENT_MAX];
        match write_apply(&old, write_off, &incoming, &mut out) {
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
    if let Some(idx) = existing {
        // SAFETY：单 hart 顺序执行。
        unsafe {
            let nodes = &mut *TMP_NODES.0.get();
            let n = nodes[idx];
            tmpfs_free(n.off, n.len);
            nodes[idx].used = false;
        }
    }
    let new_len = content.len();
    let off = match tmpfs_alloc(new_len as u32) {
        Some(off) => off,
        None => {
            putstr("[sos-services] service-vfs: tmpfs write ENOSPC: arena (");
            putdec(TMPFS_ARENA);
            putstr("B) or node table exhausted — structured, not silent\n");
            reply(CMD_WRITE, ERR_NOSPC, 0, 0);
            return;
        }
    };
    // 节点：覆盖或新建。
    // SAFETY：单 hart 顺序执行。
    let placed = unsafe {
        let nodes = &mut *TMP_NODES.0.get();
        let parent = if comps.len() == 1 {
            0
        } else {
            tmpfs_walk(&comps[..comps.len() - 1], true).unwrap_or(0) as u16
        };
        let idx = existing.or_else(|| nodes.iter().position(|n| !n.used));
        match idx {
            Some(i) => {
                let mut nm = [0u8; TMPFS_NAME_MAX];
                nm[..name.len()].copy_from_slice(name.as_bytes());
                nodes[i] = TmpNode {
                    used: true,
                    is_dir: false,
                    name_len: name.len() as u8,
                    name: nm,
                    parent,
                    off,
                    len: new_len as u32,
                    mtime: syscall::time(),
                };
                true
            }
            None => false,
        }
    };
    if !placed {
        tmpfs_free(off, new_len as u32);
        putstr("[sos-services] service-vfs: tmpfs write ENOSPC: node table (");
        putdec(TMPFS_NODES);
        putstr(") exhausted — structured, not silent\n");
        reply(CMD_WRITE, ERR_NOSPC, 0, 0);
        return;
    }
    // SAFETY：off/len 由分配器保证在 arena 内。
    unsafe {
        let arena = &mut (*TMP_ARENA.0.get()).0;
        arena[off as usize..off as usize + new_len].copy_from_slice(&content);
    }
    // 三模式 debug 分级（2026-08-17）：tmpfs per-command 结果行 = N1 例外
    // 证据行——'D'/'V' 打印、'N' 纯净静默。
    if !clean() {
        putstr("[sos-services] service-vfs: write ");
        put_tmp_path(comps);
        putstr(" -> ");
        putdec(data_len);
        putstr(" bytes (tmpfs)\n");
    }
    reply(CMD_WRITE, ERR_SUCCESS, data_len as u64, 0);
}

fn tmp_mkdir(comps: &[&str]) {
    if comps.is_empty() {
        reply(CMD_MKDIR, ERR_EXISTS, 0, 0);
        return;
    }
    if tmpfs_walk(comps, false).is_some() || tmpfs_walk(comps, true).is_some() {
        reply(CMD_MKDIR, ERR_EXISTS, 0, 0);
        return;
    }
    let name = comps[comps.len() - 1];
    if name.len() > TMPFS_NAME_MAX {
        reply(CMD_MKDIR, ERR_NAMETOOLONG, 0, 0);
        return;
    }
    if comps.len() > 1 && tmpfs_walk(&comps[..comps.len() - 1], true).is_none() {
        reply(CMD_MKDIR, ERR_NOENT, 0, 0);
        return;
    }
    // SAFETY：单 hart 顺序执行。
    let placed = unsafe {
        let nodes = &mut *TMP_NODES.0.get();
        let parent = if comps.len() == 1 {
            0
        } else {
            tmpfs_walk(&comps[..comps.len() - 1], true).unwrap_or(0) as u16
        };
        match nodes.iter().position(|n| !n.used) {
            Some(i) => {
                let mut nm = [0u8; TMPFS_NAME_MAX];
                nm[..name.len()].copy_from_slice(name.as_bytes());
                nodes[i] = TmpNode {
                    used: true,
                    is_dir: true,
                    name_len: name.len() as u8,
                    name: nm,
                    parent,
                    off: 0,
                    len: 0,
                    mtime: syscall::time(),
                };
                true
            }
            None => false,
        }
    };
    if !placed {
        putstr("[sos-services] service-vfs: tmpfs mkdir ENOSPC: node table exhausted — structured\n");
        reply(CMD_MKDIR, ERR_NOSPC, 0, 0);
        return;
    }
    // 三模式 debug 分级（2026-08-17）：tmpfs per-command 结果行 = N1 例外
    // 证据行——'D'/'V' 打印、'N' 纯净静默。
    if !clean() {
        putstr("[sos-services] service-vfs: mkdir ");
        put_tmp_path(comps);
        putstr(" -> ok (tmpfs)\n");
    }
    reply(CMD_MKDIR, ERR_SUCCESS, 0, 0);
}

fn tmp_rm(comps: &[&str]) {
    if comps.is_empty() {
        reply(CMD_RM, ERR_ISDIR, 0, 0);
        return;
    }
    if let Some(idx) = tmpfs_walk(comps, false) {
        // SAFETY：单 hart 顺序执行。
        unsafe {
            let nodes = &mut *TMP_NODES.0.get();
            let n = nodes[idx];
            tmpfs_free(n.off, n.len);
            nodes[idx] = TmpNode::EMPTY;
        }
        // 三模式 debug 分级（2026-08-17）：tmpfs per-command 结果行 = N1
        // 例外证据行——'D'/'V' 打印、'N' 纯净静默。
        if !clean() {
            putstr("[sos-services] service-vfs: rm ");
            put_tmp_path(comps);
            putstr(" -> ok (tmpfs)\n");
        }
        reply(CMD_RM, ERR_SUCCESS, 0, 0);
        return;
    }
    if let Some(idx) = tmpfs_walk(comps, true) {
        // 空目录可删（M6 rm -r 自底向上末步）；非空仍 EISDIR。
        // SAFETY：单 hart 顺序执行。
        let has_child = unsafe {
            let nodes = &*TMP_NODES.0.get();
            nodes
                .iter()
                .enumerate()
                .any(|(i, n)| n.used && n.parent as usize == idx && i != idx)
        };
        if has_child {
            reply(CMD_RM, ERR_ISDIR, 0, 0);
            return;
        }
        // SAFETY：单 hart 顺序执行。
        unsafe {
            let nodes = &mut *TMP_NODES.0.get();
            nodes[idx] = TmpNode::EMPTY;
        }
        if !clean() {
            putstr("[sos-services] service-vfs: rm ");
            put_tmp_path(comps);
            putstr(" -> ok (tmpfs)\n");
        }
        reply(CMD_RM, ERR_SUCCESS, 0, 0);
    } else {
        reply(CMD_RM, ERR_NOENT, 0, 0);
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] service-vfs PANIC: ");
    if let Some(location) = info.location() {
        putstr(location.file());
        putstr(":");
        putdec(location.line() as usize);
    } else {
        putstr("unknown location");
    }
    putstr(" — spin (visible via watchdog)\n");
    loop {}
}
