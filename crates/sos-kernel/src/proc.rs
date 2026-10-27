//! Process/Thread 表、上下文切换与迁移期 IPC 队列。
//!
//! D100/CORE-1：Process 是地址空间、身份资源和生命周期边界，不可调度；
//! Thread 是唯一调度对象并独占 TrapFrame、kernel stack、wait/fault reserve 与
//! execution class。`entry.S` 只访问 TrapFrame（regs @ 0、sepc @ 0x100）；
//! 当前 Process 的 satp 和当前 Thread 的 kernel stack 通过独立只读投影交给
//! 汇编，禁止把它们重新塞回 Thread frame 伪装所有权。
//!
//! CORE-1 迁移边界：当前保留 14 槽 Process 表、PID IPC queue 和每进程一个
//! 初始 Thread，以维持已有 VERIFY 路径；但 Process 槽不再充当 Thread 槽，
//! Vacant/Live 也不再表达 Ready/Running/Waiting。每进程独立 Sv39 根仍由
//! mmu.rs 构造/销毁；迁移期 IPC 池语义保持不变，之后由 Endpoint/WaitSet
//! 取代。

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;

use security::{Deadline, Rights};
use shared::kernel_abi::{
    CapInvokeRequest, ExecutionClass, HandleType, InvokeMode, KernelStatus,
    MmInitializationFailureStage,
};
use sos_kernel::buffer::{snapshot_control_buffer, ControlBufferSnapshotSource};
use sos_kernel::capability::ObjectRef;
use sos_kernel::endpoint::EndpointAuthority;
use sos_kernel::ipc_core::{
    CapInvokeCommit, InvocationPeerTable, IpcAuthority, ReceiveEnvelopeSink,
};
use sos_kernel::lifecycle::{
    CurrentExecutionProjection, CurrentHartExecutionProjection, CurrentUserAccess,
    CurrentUserRangePermit, ExecutionSubject, InitialThreadPublication, PermitIssuer,
    PreparedProcessThreadFreeze, ProcessHandleTableAccess, ProcessPublication,
    ProcessPublicationAccess, PublicationThreadFreezeState, StartFact,
};
use sos_kernel::{
    boot_generation_ledger::BootGenerationLedger,
    capability::{HandleTable, MAX_HANDLES_PER_PROCESS},
    production_runtime::{
        ProductionLifeAuthority as RuntimeLifeAuthority, ProductionRuntimeAuthority,
        PRODUCTION_PROCESS_SLOTS, PRODUCTION_THREAD_SLOTS,
    },
    wait::{ThreadKey, WakeBatch},
};

pub use sos_kernel::production_runtime::{ProductionObjects, ProductionWaitCore};

use crate::console::{putdec, puthex, putstr};

/// IPC 队列初始容量（D1：4 起；不得初始就做大——扩容必须真实触发）。
pub const IPC_QUEUE_INIT_CAP: usize = 4;
/// 每进程队列容量上限（翻倍链 4→8→16→32）。
pub const MAX_QUEUE_CAP: usize = 32;
/// 阈值预扩容的最小容量（D34）：4 槽队列（初始容量）保留满时扩容链
/// （D1 证据「grew: 4 -> 8」不回归）；容量 ≥ 8 的队列启用阈值预扩容
/// （入队后 count ≥ cap/2 → 翻倍，日志 "pre-expanded"）。D34「余量低于
/// 阈值预先扩容」（HongMeng）在 4 槽粒度上无意义，故以 8 槽为阈值起点。
pub const PRE_EXPAND_MIN_CAP: usize = 8;
/// 内核 IPC 池总量（条）。D2 场景峰值（D34）：boot 5 进程 × 4 = 20、
/// P2 扩容链 +12（4→8→16）、P3 创建 +4、D2 预扩容 P2 16→32 +16 ——
/// 峰值恰为 44（P3/PM 在 D2 阶段前已退出，其 8 槽归还后腾出预扩容余量）。
/// E2b 扩容（架构师裁决 2026-08-14）：44 → 64——新增 service-store 与
/// client-store 两个进程各需初始队列 4 槽（共 8），且 E6 洪水的真实耗尽
/// 语义要求 MM 队列在洪水中扩容 4→8（满时 grow）+ 8→16（阈值 pre-expand）
/// 消耗 12 槽后以「余 8 < 16」失败（"elastic pool exhausted" QueueFull
/// 证据）。核算：E6 后驻留 = P1 4 + P2 32 + MM 16 + IP 4 = 56，
/// 余 8 恰供 E2b 两进程（64 = 56 + 8）。
/// F1 扩容（架构师裁决 2026-08-14，洪水动力学推导）：64 → 72——
/// D43 强制 pm 常驻（+4 槽：退出服务不可在 E6 后重建——池已满则
/// process_create 必 panic，且重建会落 slot 5 破坏 slot 0–7 身份）；
/// D44 强制装配器预创建 pid 8（+4 槽：slot 8 仅在 D1 done 时刻可达，
/// 彼时 slot 0–7 全占用、P3 尚未退出）。D2 洪水起点占用 =
/// 52 + 4(pm) + 4(asm) = 60；池 64 下空闲仅 4 → MM grow 4→8 后 0 空闲
/// → pre-expand 8→16 必然失败（需 8）→「pre-expanded: 8 -> 16」证据行
/// 消失、QueueFull 提前至第 10 条 ping——已 review 的 E6 动力学被削弱。
/// 72 = 60 + 12：洪水起点空闲 12 = 与 64 池世界逐槽一致（grow −4、
/// pre-expand −8、第 18 条 QueueFull「queue 16/16, elastic pool
/// exhausted」、attempts 1-4、归因行全部不回归）。E6 后驻留 72/72；
/// E2b 后 client 退出 −4 → 68/72；F1 无新进程、无队列扩容，4 槽余量
/// 充足。容量参数非契约；池耗尽 → QueueFull（E6 的回收重试与归因是
/// D2 的验证面）。
/// J 扩容（Task J，coder 核算 2026-08-15）：72 → 84——J 场景在 store 的
/// exit_request 处理内（F1b/G 之后、store 退出协议之前）创建 shell
/// （well-known pid 10，D49）：彼时驻留 = P1 4 + PM 4 + MM 16 + IP 4 +
/// P2 32 + store 4 + asm 4 = 68；shell 落 slot 10 需 3 个填充进程
/// （slot 5/7/9，各 4 槽 = 12）+ shell 自身 4 → 84 = 68 + 16 恰好。
/// **D2 E6 洪水动力学不回归（核算）**：84 池下洪水起点空闲 = 84 − 60 =
/// 24；MM grow 4→8（−4）、pre-expand 8→16（−8）后余 12 < 16 →
/// 「queue 16/16, elastic pool exhausted」第 18 条 QueueFull 与 72 池
/// 逐字一致（72 池余 0 同样失败）；attempts 1-4、归因行、pre-expand
/// skipped 行全部不回归（已实测复核：queue 16/16 行 ×3 保留）。填充/
/// hello/crash 进程的池消耗经退出逐项归还。
/// J4 扩容（Task J4，架构师裁决 2026-08-15「选项 A」）：84 → 88——
/// RAM disk 块设备服务（service-blk，well-known pid 11，D50）须在 3 个
/// J 填充进程 + shell 全部存活时创建才能确定性落 slot 11（内核
/// create_process 取**首个** Exited 槽——填充退出后首空槽是 5 而非 11）；
/// 彼时池 68 + 12 + 4 = 84/84 恰满，blk 需 +4 → 88。
/// **E6 洪水动力学逐字一致（J4 适配 + 行级核算）**：洪水时刻实际驻留 =
/// 60（P1 4 + PM 4 + MM 4 + IP 4 + P2 32 + store 4 + client 4 + asm 4；
/// P3 于洪水前 bye——D2 步骤 0 门闩）。池 88 下若 P3 照旧于洪水前退出，
/// 洪水起点空闲 = 28 → grow −4、pre-expand 8→16 −8 后余 16 ≥ 16 →
/// MM 队列 16→32 预扩容**成功**、「queue 16/16, elastic pool exhausted」
/// 证据行消失（p1.S 第 18 条 QueueFull 断言失败——实测复核）。
/// **J4 适配（client_test + service_ipc_reg，sos-services）**：P3 的
/// bye 先行（D2 步骤 0 不变）、内核 exit 延后到 IPC-REG 的 D2 done 信号
/// ——P3 在 E6 洪水期间保持存活（驻留 64），洪水起点空闲 = 88 − 64 =
/// 24，与 84 池世界（84 − 60 = 24）**逐槽一致**：grow −4、pre-expand
/// −8 后余 12 < 16 → skip →「queue 16/16, elastic pool exhausted」第
/// 18 条 QueueFull、attempts 1-4、归因行、pre-expand skipped 行全部与
/// 84 池世界逐字一致。P3 的 pm 批准先行（watch 已清）→ 最终 exit 无
/// 死亡记录（F1b 计数不回归）。blk 4 槽经其 pm 协议退出逐项归还。
pub const IPC_POOL_TOTAL: usize = 88;

/// Process 槽状态。调度器不得读取它决定谁运行。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ProcessState {
    Vacant = 0,
    Live = 1,
    /// generation 已用尽，本次 kernel lifetime 内不再复用。
    Retired = 2,
    /// StartPrepare 预留的真实槽（D113 production reservation；对 legacy
    /// create 不可见——非 Vacant）。
    Reserved = 3,
}

/// Thread 单所有权状态。`WaitingLegacyIpc` 只承载 IPC-1 前的旧 recv 支架，
/// WAIT-1 会把它替换为 `Waiting(WaitId)`；它仍然是 Thread 状态，不能回填到
/// Process。`WaitingWaitCore` 是 formal `wait_control` 经唯一 WaitCore 提交的
/// 阻塞态（formal wait 生产接线；唤醒只经 expire_due 的唯一 terminal CAS）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ThreadState {
    Vacant = 0,
    Created = 1,
    Ready = 2,
    Running = 3,
    WaitingLegacyIpc = 4,
    ThreadExited = 5,
    FrozenForProcessExit = 6,
    /// generation 已用尽，本次 kernel lifetime 内不再复用。
    Retired = 7,
    /// formal wait 已 commit Waiting（唯一 WaitCore 持有 WaitId 与结果）。
    WaitingWaitCore = 8,
    /// StartPrepare 预留的真实槽（D113 production reservation；对 legacy
    /// create 不可见——非 Vacant）。
    Reserved = 9,
}

/// 迁移支架（openspec/changes/poc-to-target-cutover/milestones/closed-world-cutover.md C7 原子切换）：
/// 进程创建时固定的 trap ABI class。旧路径创建的进程恒为 `LegacySyscall`
/// （a7=1..12 旧表，未知编号走 F1b 死亡转换）；`ScriptOsNative` 进程的
/// ecall 一律进入 formal dispatcher（a7=0/1/2，未知值/未知操作无副作用
/// 结构化失败，不杀进程）。两个世界按进程分流，不按编号猜测；C7 旧
/// dispatcher 原子切换删除时 `LegacySyscall` 分支整体退役。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ProcessAbi {
    /// 历史 0-12 POC syscall 面（迁移期窗口，C7 原子切换时删除）。
    LegacySyscall = 0,
    /// Current Native ABI（`shared::kernel_abi` / docs/interfaces/kernel-abi/native-abi-v12.0.md）。
    ScriptOsNative = 1,
}

/// 槽位命名（well-known，D33/D34：pid 1=进程管理、2=Memory Manager、
/// 3=IPC 注册服务；P1/P2/P3 为测试进程——D2 起 P2/P3 迁至 slot 4/5 为
/// well-known 2/3 让位，证据行文字「P1/P2/P3」不回归；E2b 起 slot 6/7
/// = service-store/client-store（P6/P7）；F1 起 slot 8 = service-assembler
/// （D36 well-known pid 8，D44 进程表 12 槽）。Task I（D46）：slot 9 =
/// service-exec（wasm 双轨执行器，well-known pid 9——I 场景以填充进程占位
/// slot 2/5/6/7/8 后创建，确定性落入本槽，见 service_pm i_scenario）。
/// Task J（D49）：slot 10 = service-shell（SH，well-known pid 10）——
/// J 场景以填充进程占位 slot 5/7/9 后创建，确定性落入本槽，见
/// service_pm j_scenario。**Task J4（D50）：slot 11 = service-blk（BLK，
/// well-known pid 11，RAM disk 块设备服务）**——J4 在填充进程 + shell
/// 存活时创建，确定性落入本槽（架构师裁决 2026-08-15）。
/// **Task H（D16/R7）：slot 12 = service-net（NET，well-known pid 12，
/// 网络渠道服务）**——H 场景（R7：MM 退出协议后）以 8 填充进程占 slot
/// 2/5/6/7/8/9/10/11 后创建，确定性落入本槽；MAX_PROCS 13（R7 授权）。
/// **Task FS-1（D51/D52，架构师已授权）：slot 13 = service-vfs（VFS，
/// well-known pid 13，虚拟文件系统服务——VFS 统一路由 + lorefs/tmpfs
/// 双后端）**——NORMAL 下以填充进程占 slot 12 后确定性落位（service_pm
/// normal_boot）；VERIFY 下 vfs 由 FS 场景在 shell 退出后创建（落首个
/// 空闲槽，pm 以实际 pid 驱动——彼时 IPC 池/区块预算方才可行，见
/// service_pm fs_scenario 头注释）。MAX_PROCS 14。
pub const PROC_NAMES: [&str; MAX_PROCS] = [
    "P1", "PM", "MM", "IP", "P2", "P3", "P6", "P7", "ASM", "EXEC", "SH", "BLK", "NET", "VFS",
];

/// well-known 槽（D33 pid 1 = 进程管理；D34 pid 2 = MM、pid 3 = IPC 注册）。
pub const SLOT_P1: usize = 0;
pub const SLOT_PM: usize = 1;
pub const SLOT_MM: usize = 2;
pub const SLOT_IP: usize = 3;
pub const SLOT_P2: usize = 4;
pub const SLOT_P3: usize = 5;

/// 每进程消息队列（弹性，环形）：槽内元素是内核 IPC 池的下标，
/// 消息数据本体在池中（扩容只搬 8 字节下标，不搬 40 字节消息）。
#[derive(Clone, Copy)]
#[repr(C)]
pub struct MessageQueue {
    /// 池下标环（按 head/count/cap 索引；cap 之外的下标为 usize::MAX）。
    pub slots: [usize; MAX_QUEUE_CAP],
    pub head: usize,
    pub count: usize,
    /// 当前容量（初始 4，占满时翻倍至 MAX_QUEUE_CAP；0 = 未分配）。
    pub cap: usize,
}

impl MessageQueue {
    pub const fn new() -> Self {
        Self {
            slots: [usize::MAX; MAX_QUEUE_CAP],
            head: 0,
            count: 0,
            cap: 0,
        }
    }

    pub fn is_full(&self) -> bool {
        self.count >= self.cap
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// 入队（调用方保证非满且 cap > 0）。
    pub fn push(&mut self, msg: shared::Message) {
        let idx = (self.head + self.count) % self.cap;
        let slot = self.slots[idx];
        // SAFETY：单 hart 顺序执行；slot 由队列初始化/扩容分配。
        unsafe {
            (&mut *IPC_POOL.0.get())[slot] = msg;
        }
        self.count += 1;
    }

    /// 出队（调用方保证非空）。
    pub fn pop(&mut self) -> shared::Message {
        let slot = self.slots[self.head];
        self.head = (self.head + 1) % self.cap;
        self.count -= 1;
        // SAFETY：单 hart 顺序执行。
        unsafe { (&*IPC_POOL.0.get())[slot] }
    }

    /// 扩容实现（翻倍）：从内核池再分配 self.cap 个槽，并把现有 count 条
    /// 下标重整到 slots[0..count]（消息数据不动）。池余量不足 → None。
    /// 返回 (旧容量, 新容量)；日志由 try_grow / try_pre_grow 按触发语义打印。
    fn grow_impl(&mut self) -> Option<(usize, usize)> {
        let new_cap = self.cap * 2;
        if new_cap > MAX_QUEUE_CAP {
            return None;
        }
        let mut newslots = [usize::MAX; MAX_QUEUE_CAP];
        if !pool_alloc(self.cap, &mut newslots) {
            return None;
        }
        // 重整：把旧 cap 个下标按环序（自 head 起）搬到 slots[0..cap]，
        // 再把新分配的 cap 个下标接到 slots[cap..2*cap]。必须经临时缓冲
        // ——原地 `slots[i] = slots[(head+i)%cap]` 在 head != 0 时会覆盖
        // 尚未搬出的活槽（VERIFY 实证：ALLOC 入队后 MM 16→32 预扩容丢掉
        // 队尾 ALLOC，store boot_blocks 永等回复）。
        let cap = self.cap;
        let mut ordered = [usize::MAX; MAX_QUEUE_CAP];
        for i in 0..cap {
            ordered[i] = self.slots[(self.head + i) % cap];
        }
        for i in 0..cap {
            self.slots[i] = ordered[i];
        }
        self.head = 0;
        for i in 0..cap {
            self.slots[cap + i] = newslots[i];
        }
        self.cap = new_cap;
        Some((cap, new_cap))
    }

    /// 满时扩容（D1 语义，D33）：队列占满时调用，日志 "(elastic pool)"。
    pub fn try_grow(&mut self, proc_name: &str) -> Option<usize> {
        let (old_cap, new_cap) = self.grow_impl()?;
        // Task K（NORMAL）：扩容成功行 = IPC 噪音类，源头抑制。
        if !crate::mmu::mode_normal() {
            putstr("[sos-kernel] IPC queue of ");
            putstr(proc_name);
            putstr(" grew: ");
            putdec(old_cap);
            putstr(" -> ");
            putdec(new_cap);
            putstr(" (elastic pool)\n");
        }
        Some(new_cap)
    }

    /// 阈值预扩容（D2 语义，D34）：入队后 count ≥ cap/2 且 cap ≥
    /// PRE_EXPAND_MIN_CAP 时调用，日志 "(threshold)"，与满时扩容日志区分。
    pub fn try_pre_grow(&mut self, proc_name: &str) -> Option<usize> {
        let (old_cap, new_cap) = self.grow_impl()?;
        // Task K（NORMAL）：预扩容成功行 = IPC 噪音类，源头抑制。
        if !crate::mmu::mode_normal() {
            putstr("[sos-kernel] IPC queue of ");
            putstr(proc_name);
            putstr(" pre-expanded: ");
            putdec(old_cap);
            putstr(" -> ");
            putdec(new_cap);
            putstr(" (threshold)\n");
        }
        Some(new_cap)
    }
}

/// 内核 IPC 池：所有进程队列的消息与槽位的唯一存储（D31 数据面在内核）。
#[repr(align(8))]
struct IpcPool(UnsafeCell<[shared::Message; IPC_POOL_TOTAL]>);
/// SAFETY：非 pub、单 hart 顺序执行（D1 无多核、无并发路径）。
unsafe impl Sync for IpcPool {}
/// 池槽位占用位图（true = 已分配）。
struct PoolUsed(UnsafeCell<[bool; IPC_POOL_TOTAL]>);
/// SAFETY：同 IpcPool。
unsafe impl Sync for PoolUsed {}

static IPC_POOL: IpcPool = IpcPool(UnsafeCell::new([shared::Message::new(); IPC_POOL_TOTAL]));
static POOL_USED: PoolUsed = PoolUsed(UnsafeCell::new([false; IPC_POOL_TOTAL]));

/// 从池分配 n 个槽（n ≤ MAX_QUEUE_CAP），下标写入 out[0..n]。
/// 余量不足 → false（不部分分配）。
fn pool_alloc(n: usize, out: &mut [usize; MAX_QUEUE_CAP]) -> bool {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let used = &mut *POOL_USED.0.get();
        let mut found = 0;
        let mut i = 0;
        while i < IPC_POOL_TOTAL && found < n {
            if !used[i] {
                out[found] = i;
                found += 1;
            }
            i += 1;
        }
        if found < n {
            return false;
        }
        for k in 0..n {
            used[out[k]] = true;
        }
    }
    true
}

/// 归还队列占用的全部池槽（进程退出路径）。
fn pool_free_queue(q: &MessageQueue) {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let used = &mut *POOL_USED.0.get();
        for i in 0..q.cap {
            let slot = q.slots[(q.head + i) % q.cap];
            debug_assert!(slot < IPC_POOL_TOTAL);
            if slot < IPC_POOL_TOTAL {
                used[slot] = false;
            }
        }
    }
}

/// 池余量（诊断）。
pub fn pool_free_total() -> usize {
    // SAFETY：单 hart 顺序执行。
    unsafe { (&*POOL_USED.0.get()).iter().filter(|u| !**u).count() }
}

/// E6 归因统计（D34）：每进程作为 **sender** 当前占用的池槽数
/// （= 系统中排队中的、sender 为该进程的消息数；直接投递 push→pop
/// 净零）。消息入队 +1、出队 -1；归因行由 ipc_recv 排空路径打印。
struct PoolUsage(UnsafeCell<[usize; MAX_PROCS]>);
/// SAFETY：同 IpcPool —— 非 pub、单 hart 顺序执行。
unsafe impl Sync for PoolUsage {}

static IPC_POOL_USAGE: PoolUsage = PoolUsage(UnsafeCell::new([0; MAX_PROCS]));

/// 进程 pid 作为 sender 的当前池消耗。
pub fn pool_usage(pid: usize) -> usize {
    // SAFETY：单 hart 顺序执行。
    unsafe { (&*IPC_POOL_USAGE.0.get())[pid] }
}

/// 归因 +1（消息入队）。
pub fn pool_usage_inc(pid: usize) {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        (&mut *IPC_POOL_USAGE.0.get())[pid] += 1;
    }
}

/// 归因 -1（消息出队/投递）。
pub fn pool_usage_dec(pid: usize) {
    // SAFETY：单 hart 顺序执行；调用方保证计数不越界（与入队一一对应）。
    unsafe {
        let u = &mut (&mut *IPC_POOL_USAGE.0.get())[pid];
        debug_assert!(*u > 0);
        if *u > 0 {
            *u -= 1;
        }
    }
}

/// 进程表容量。固定名字/槽仍是 POC 服务协议债务；调度器从本步起不再把
/// process slot 当成 thread slot。
pub const MAX_PROCS: usize = 14;
/// CORE-1 先提供独立 Thread 容量；当前旧启动路径仍只创建一个初始 Thread，
/// 后续 ThreadCreate permit 可以在不扩大 Process 表的前提下使用余量。
pub const MAX_THREADS: usize = 32;
const _: () = {
    assert!(MAX_PROCS == PRODUCTION_PROCESS_SLOTS);
    assert!(MAX_THREADS == PRODUCTION_THREAD_SLOTS);
};
pub const INVALID_SLOT: usize = usize::MAX;
pub const KERNEL_STACK_BYTES: usize = 16 * 1024;

/// entry.S 唯一可以读写的用户执行帧。AddressSpace/satp 不属于 Thread frame。
#[derive(Clone, Copy)]
#[repr(C)]
pub struct TrapFrame {
    pub regs: [usize; 32],
    pub sepc: usize,
}

impl TrapFrame {
    pub const fn new() -> Self {
        Self {
            regs: [0; 32],
            sepc: 0,
        }
    }
}

const _: () = {
    assert!(core::mem::offset_of!(TrapFrame, regs) == 0);
    assert!(core::mem::offset_of!(TrapFrame, sepc) == 0x100);
    assert!(core::mem::size_of::<TrapFrame>() == 0x108);
};

/// WAIT-1 的预留结果槽。wake path 只能写这个 kernel-owned 区域，不能保存
/// 另一个执行上下文的 user VA。当前 legacy IPC 尚未消费它。
#[derive(Clone, Copy)]
#[allow(dead_code)] // WAIT-1 的固定 kernel-owned 预留，落地前禁止挪作他用。
pub struct WaitResultReserve {
    pub occupied: bool,
    pub status: usize,
    pub words: [usize; 3],
}

impl WaitResultReserve {
    pub const fn new() -> Self {
        Self {
            occupied: false,
            status: 0,
            words: [0; 3],
        }
    }
}

/// PAGER-1 的 per-Thread fault wait 预留，不与普通 IPC pool 竞争。
#[derive(Clone, Copy)]
#[allow(dead_code)] // PAGER-1 专用预留，不得与普通 IPC pool 合并。
pub struct FaultWaitReserve {
    pub active: bool,
    pub fault_va: usize,
    pub scause: usize,
}

impl FaultWaitReserve {
    pub const fn new() -> Self {
        Self {
            active: false,
            fault_va: 0,
            scause: 0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Thread {
    pub frame: TrapFrame,
    pub state: ThreadState,
    pub process: usize,
    pub generation: u32,
    pub execution_class: ExecutionClass,
    #[allow(dead_code)]
    pub wait_result: WaitResultReserve,
    #[allow(dead_code)]
    pub fault_wait: FaultWaitReserve,
}

impl Thread {
    pub const fn vacant() -> Self {
        Self {
            frame: TrapFrame::new(),
            state: ThreadState::Vacant,
            process: INVALID_SLOT,
            generation: 0,
            execution_class: ExecutionClass::None,
            wait_result: WaitResultReserve::new(),
            fault_wait: FaultWaitReserve::new(),
        }
    }
}

/// Process 只持有安全/资源边界状态，不含 PC、寄存器或调度状态。
pub struct Process {
    pub state: ProcessState,
    pub address_space_satp: usize,
    /// 本进程的 trap ABI class（创建时固定，见 [`ProcessAbi`]；迁移支架，
    /// C7 原子切换收口）。
    pub abi: ProcessAbi,
    /// AUTH-1：raw handle 只在此 Process-local table 中解释。当前旧 create
    /// 路径没有 StartCommit/InitialHandleTable，因此保持空表，绝不凭 PID 或
    /// 镜像类型隐式铸造 capability。
    pub handles: HandleTable<MAX_HANDLES_PER_PROCESS>,
    /// 迁移期 PID IPC queue；IPC-1 将其移动到 Endpoint object。
    pub queue: MessageQueue,
    /// 迁移期单 watcher；LIFE-1 completion handle 将取代它。
    pub watcher: u32,
    pub initial_thread: usize,
    pub live_threads: u16,
    pub generation: u32,
}

impl Process {
    pub const fn vacant() -> Self {
        Self {
            state: ProcessState::Vacant,
            address_space_satp: 0,
            abi: ProcessAbi::LegacySyscall,
            handles: HandleTable::new(),
            queue: MessageQueue::new(),
            watcher: WATCHER_NONE,
            initial_thread: INVALID_SLOT,
            live_threads: 0,
            generation: 0,
        }
    }
}

/// 无观察者哨兵（watcher 字段初值）。
pub const WATCHER_NONE: u32 = u32::MAX;

struct Processes(UnsafeCell<[Process; MAX_PROCS]>);
unsafe impl Sync for Processes {}
struct Threads(UnsafeCell<[Thread; MAX_THREADS]>);
unsafe impl Sync for Threads {}

#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct KernelStack([u8; KERNEL_STACK_BYTES]);
struct KernelStacks(UnsafeCell<[KernelStack; MAX_THREADS]>);
unsafe impl Sync for KernelStacks {}

// Process/HandleTable 故意不实现 Copy/Clone；inline const 只负责逐槽构造，不能
// 被替换成复制一个 authority table 的数组初始化。
static PROCESSES: Processes = Processes(UnsafeCell::new([const { Process::vacant() }; MAX_PROCS]));
static THREADS: Threads = Threads(UnsafeCell::new([Thread::vacant(); MAX_THREADS]));
static KERNEL_STACKS: KernelStacks = KernelStacks(UnsafeCell::new(
    [KernelStack([0; KERNEL_STACK_BYTES]); MAX_THREADS],
));

type ProductionRuntime = ProductionRuntimeAuthority<ProductionProcessPublication>;

struct ProductionRuntimeAuthorityCell(UnsafeCell<MaybeUninit<ProductionRuntime>>);
// SAFETY：当前 production kernel 单 hart，trap handler 持续关闭 SIE；所有访问都
// 位于同一个 Process/Thread/runtime lifecycle gate。SMP 前必须把本 cell 换成同一个
// 显式锁，不能复制任一字段状态。
unsafe impl Sync for ProductionRuntimeAuthorityCell {}

static PRODUCTION_RUNTIME_AUTHORITY: ProductionRuntimeAuthorityCell =
    ProductionRuntimeAuthorityCell(UnsafeCell::new(MaybeUninit::uninit()));

fn production_runtime_authority_ptr() -> *mut ProductionRuntime {
    PRODUCTION_RUNTIME_AUTHORITY
        .0
        .get()
        .cast::<ProductionRuntime>()
}

/// formal `wait_control` 的唯一生产 wait authority 入口（trap.rs 专用）。
/// 单 gate 纪律与机制库一致；不得绕过它复制第二份 WaitCore 状态。
/// # Safety
/// 调用方必须持有唯一的单 hart trap/lifecycle gate，且返回引用存活期间不得
/// 再取得同一 authority 的任何共享或可变引用。SMP 接入时由同一显式锁取代。
pub unsafe fn wait_core() -> &'static mut ProductionWaitCore {
    // SAFETY：init 已完成；只投影 exact WaitCore field，单 hart 顺序执行。
    unsafe { &mut *ProductionRuntimeAuthority::waits_ptr(production_runtime_authority_ptr()) }
}

/// 生产 object authority 入口（cap_invoke meta 路径的 release hook 边界）。
/// # Safety
/// 调用方必须持有唯一的单 hart trap/lifecycle gate，且返回引用存活期间不得
/// 再取得同一 object authority 的引用。
pub unsafe fn object_authority() -> &'static mut ProductionObjects {
    // SAFETY：init 已完成；只投影 exact ObjectAuthority field，单 hart 顺序执行。
    unsafe { &mut *ProductionRuntimeAuthority::objects_ptr(production_runtime_authority_ptr()) }
}

/// Project the exact machine-generation ClockEpoch established by InventoryBound.
///
/// The value is derived from HiveBase's durably committed boot attempt; no caller, Process or
/// VU-provided field participates. Before InventoryBound (or after a prepublication rollback)
/// formal time is unavailable rather than falling back to a process-local or fixed epoch.
pub fn production_clock_epoch() -> Result<u32, KernelStatus> {
    let runtime = production_runtime_authority_ptr();
    // SAFETY: the single-hart runtime gate only reads the exact ledger field. InventoryBound is
    // published before any ScriptOsNative Process can become Live.
    let ledger = unsafe { &*ProductionRuntimeAuthority::boot_generation_ptr(runtime) };
    ledger
        .boot_clock_epoch()
        .map_err(|_| KernelStatus::WrongState)
}

struct ProductionControlSnapshotSource<'authority> {
    lifecycle: &'authority ProductionLifeAuthority,
}

impl ControlBufferSnapshotSource for ProductionControlSnapshotSource<'_> {
    fn copy_control_snapshot(
        &mut self,
        fact: StartFact,
        local_va: u64,
        output: &mut [u8],
    ) -> Result<(), KernelStatus> {
        let permit = self
            .lifecycle
            .prepare_current_control_snapshot(local_va, output.len())?;
        if permit.process() != fact.process
            || permit.lifecycle_epoch() != fact.lifecycle_epoch
            || permit.address_space() != fact.address_space
        {
            return Err(KernelStatus::OperationDenied);
        }
        sos_kernel::uaccess::copy_from_current_user(permit, output)
    }
}

fn active_runtime_caller(
    lifecycle: &ProductionLifeAuthority,
    ledger: &BootGenerationLedger,
    caller: ObjectRef,
) -> Result<StartFact, KernelStatus> {
    let fact = lifecycle.start_fact(caller)?;
    let generation = ledger.active_runtime_generation()?;
    if fact.process != fact.context.process
        || !fact
            .context
            .subject
            .matches_issuer(fact.issuer, fact.context.package_instance)
        || match (fact.context.subject, fact.issuer) {
            (
                ExecutionSubject::BootRoot {
                    generation: subject_generation,
                    ..
                },
                PermitIssuer::BootServiceSet {
                    generation: issuer_generation,
                },
            ) => subject_generation != generation || issuer_generation != generation,
            (ExecutionSubject::User(_), PermitIssuer::Assembler { .. }) => false,
            (ExecutionSubject::System { .. }, PermitIssuer::Assembler { .. }) => false,
            _ => true,
        }
    {
        return Err(KernelStatus::StalePermit);
    }
    Ok(fact)
}

struct ProductionReceiveEnvelopeSink<'authority> {
    lifecycle: &'authority ProductionLifeAuthority,
    fact: StartFact,
    local_va: u64,
    capacity: usize,
    permit: Option<CurrentUserRangePermit<'authority>>,
}

impl ReceiveEnvelopeSink for ProductionReceiveEnvelopeSink<'_> {
    fn prepare(&mut self, encoded: &[u8]) -> Result<(), KernelStatus> {
        if self.permit.is_some()
            || encoded.len() < core::mem::size_of::<u32>()
            || encoded.len() > self.capacity
        {
            return Err(KernelStatus::InvalidUserBuffer);
        }
        let permit = self.lifecycle.prepare_current_user_range(
            self.local_va,
            encoded.len(),
            CurrentUserAccess::Write,
        )?;
        if permit.process() != self.fact.process
            || permit.lifecycle_epoch() != self.fact.lifecycle_epoch
            || permit.address_space() != self.fact.address_space
        {
            return Err(KernelStatus::OperationDenied);
        }

        // revision=0 is the invalid publication marker. A body fault therefore cannot leave a
        // decoder-acceptable envelope while the queue head and reserved handles remain pending.
        sos_kernel::uaccess::copy_to_current_user_part(&permit, 0, &[0; 4])?;
        sos_kernel::uaccess::copy_to_current_user_part(&permit, 4, &encoded[4..])?;
        self.permit = Some(permit);
        Ok(())
    }

    fn publish(&mut self, revision: [u8; 4]) {
        let permit = self
            .permit
            .take()
            .expect("Receive publish requires one prepared current-user range");
        sos_kernel::uaccess::copy_to_current_user_part(&permit, 0, &revision).expect(
            "resident current-user Receive marker cannot fault after kernel delivery commit",
        );
    }
}

/// The only production composite for `ProcessSelf::SnapshotControlBuffer`.
///
/// No authority reference escapes this function. The single-hart trap gate jointly observes the
/// Active BootGeneration, the exact Live caller/current AddressSpace, the caller HandleTable and
/// the generation-local control Buffer arena before the copy can publish either object or handle.
/// `Unhealthy` and every pre-Active phase remain effect-free `UnsupportedOperation`.
pub fn snapshot_current_control_buffer(
    process_slot: usize,
    request: CapInvokeRequest,
    now: Deadline,
) -> Result<[u64; 3], KernelStatus> {
    let caller = process_object_ref(process_slot).ok_or(KernelStatus::InvalidHandle)?;
    let runtime = production_runtime_authority_ptr();
    // SAFETY: formal trap execution is the unique single-hart runtime gate. These projections are
    // exact disjoint fields; the immutable lifecycle borrow remains live through uaccess, while
    // only the independent ObjectAuthority and caller table are mutated.
    let lifecycle = unsafe { &mut *ProductionRuntimeAuthority::lifecycle_ptr(runtime) };
    let ledger = unsafe { &*ProductionRuntimeAuthority::boot_generation_ptr(runtime) };
    let _fact = active_runtime_caller(lifecycle, ledger, caller)?;
    let table =
        unsafe { &mut *core::ptr::addr_of_mut!((*production_process_ptr(process_slot)).handles) };
    let objects = unsafe { &mut *ProductionRuntimeAuthority::objects_ptr(runtime) };
    let mut source = ProductionControlSnapshotSource { lifecycle };
    snapshot_control_buffer(lifecycle, caller, table, objects, &mut source, request, now)
}

/// The only production composite for `ProcessSelf::DescribeBootContext`.
///
/// The Active-generation check and exact current ProcessSelf grant are both required before the
/// authority-free generation/role/workspace tuple can leave the kernel.
pub fn describe_current_boot_context(
    process_slot: usize,
    request: CapInvokeRequest,
    now: Deadline,
) -> Result<[u64; 3], KernelStatus> {
    let caller = process_object_ref(process_slot).ok_or(KernelStatus::InvalidHandle)?;
    let runtime = production_runtime_authority_ptr();
    // SAFETY: formal trap execution is the unique single-hart runtime gate; both projections are
    // immutable and the caller table cannot mutate during this synchronous observation.
    let lifecycle = unsafe { &mut *ProductionRuntimeAuthority::lifecycle_ptr(runtime) };
    let ledger = unsafe { &*ProductionRuntimeAuthority::boot_generation_ptr(runtime) };
    let _fact = active_runtime_caller(lifecycle, ledger, caller)?;
    let table = unsafe { &*core::ptr::addr_of!((*production_process_ptr(process_slot)).handles) };
    lifecycle
        .describe_boot_process_context(caller, table, request, now)
        .map(|observation| observation.to_result_words())
}

/// Observe the NORMAL instance through this exact current ProcessSelf capability.
#[cfg(feature = "formal-m1")]
pub fn observe_current_normal_workspace(
    process_slot: usize, request: CapInvokeRequest, now: Deadline,
) -> Result<[u64; 3], KernelStatus> {
    let caller = process_object_ref(process_slot).ok_or(KernelStatus::InvalidHandle)?;
    let runtime = production_runtime_authority_ptr();
    // SAFETY: the trap owns the synchronous runtime gate and this exact caller table.
    unsafe {
        let lifecycle = &*ProductionRuntimeAuthority::lifecycle_ptr(runtime);
        let ledger = &*ProductionRuntimeAuthority::boot_generation_ptr(runtime);
        active_runtime_caller(lifecycle, ledger, caller)?;
        let table = &*core::ptr::addr_of!((*production_process_ptr(process_slot)).handles);
        ProductionRuntimeAuthority::observe_current_normal_workspace(runtime, caller, table, request, now)
    }
}

/// The only production composite for ordinary Endpoint Start/Send/Receive.
///
/// It never exposes the aggregate owner or a Process table reference. The provider table is
/// projected only after the caller Endpoint capability resolves an exact published provider and
/// lifecycle proves that provider is still Live. Same-Process calls carry one table reference and
/// use the capability mechanism's single-table transaction.
pub fn dispatch_current_ipc(
    process_slot: usize,
    request: CapInvokeRequest,
    now: Deadline,
) -> CapInvokeCommit<MAX_THREADS> {
    let failure = CapInvokeCommit::failure;
    let caller = match process_object_ref(process_slot) {
        Some(caller) => caller,
        None => return failure(KernelStatus::InvalidHandle),
    };
    let runtime = production_runtime_authority_ptr();
    // SAFETY: formal trap execution owns the single-hart runtime gate. Every projection below is
    // an exact disjoint field; Process tables live outside the aggregate and exact distinct slots
    // are projected separately.
    let lifecycle = unsafe { &*ProductionRuntimeAuthority::lifecycle_ptr(runtime) };
    let ledger = unsafe { &*ProductionRuntimeAuthority::boot_generation_ptr(runtime) };
    let fact = match active_runtime_caller(lifecycle, ledger, caller) {
        Ok(fact) => fact,
        Err(status) => return failure(status),
    };
    let current_table_read =
        unsafe { &*core::ptr::addr_of!((*production_process_ptr(process_slot)).handles) };

    let provider_slot = if matches!(request.control.mode(), InvokeMode::Start | InvokeMode::Send) {
        let endpoint =
            match current_table_read.resolve(request.target, HandleType::Endpoint, Rights::NONE) {
                Ok(capability) => capability.object,
                Err(status) => return failure(status),
            };
        let route = {
            let endpoints = unsafe { &mut *ProductionRuntimeAuthority::endpoints_ptr(runtime) };
            let waits = unsafe { &mut *ProductionRuntimeAuthority::waits_ptr(runtime) };
            match EndpointAuthority::new(endpoints, waits).route(endpoint) {
                Ok(route) => route,
                Err(status) => return failure(status),
            }
        };
        if lifecycle.sealed_caller(route.provider).is_err() {
            return failure(KernelStatus::OperationDenied);
        }
        let slot = route.provider.slot as usize;
        if process_object_ref(slot) != Some(route.provider) {
            return failure(KernelStatus::StalePermit);
        }
        slot
    } else {
        process_slot
    };

    let current_table =
        unsafe { &mut *core::ptr::addr_of_mut!((*production_process_ptr(process_slot)).handles) };
    let peer = if provider_slot == process_slot {
        InvocationPeerTable::SameProcess
    } else {
        let provider_table = unsafe {
            &mut *core::ptr::addr_of_mut!((*production_process_ptr(provider_slot)).handles)
        };
        InvocationPeerTable::Distinct(provider_table)
    };
    let endpoints = unsafe { &mut *ProductionRuntimeAuthority::endpoints_ptr(runtime) };
    let invocations = unsafe { &mut *ProductionRuntimeAuthority::invocations_ptr(runtime) };
    let replies = unsafe { &mut *ProductionRuntimeAuthority::replies_ptr(runtime) };
    let waits = unsafe { &mut *ProductionRuntimeAuthority::waits_ptr(runtime) };
    let objects = unsafe { &mut *ProductionRuntimeAuthority::objects_ptr(runtime) };
    let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);

    if request.control.mode() == InvokeMode::Receive {
        let capacity = match usize::try_from(request.inline_words[1]) {
            Ok(capacity) => capacity,
            Err(_) => return failure(KernelStatus::InvalidDescriptor),
        };
        let mut sink = ProductionReceiveEnvelopeSink {
            lifecycle,
            fact,
            local_va: request.inline_words[0],
            capacity,
            permit: None,
        };
        ipc.cap_invoke_with_sink(
            current_table,
            peer,
            objects,
            ledger,
            lifecycle,
            caller,
            request,
            now,
            &mut sink,
        )
    } else {
        ipc.cap_invoke_with_peer(
            current_table,
            peer,
            objects,
            ledger,
            lifecycle,
            caller,
            request,
            now,
        )
    }
}

/// The production trap composite for the currently implemented MemoryControl v3 operations.
///
/// It jointly holds the Active generation, exact Live SYSTEM MM lifecycle identity, active
/// MemoryControl authority, caller-local HandleTable and immutable Buffer authority. No reference
/// escapes the trap gate and no legacy boot path can activate this owner synthetically.
pub fn dispatch_current_memory_control(
    process_slot: usize,
    request: CapInvokeRequest,
    now: Deadline,
) -> shared::kernel_abi::TrapResultWords {
    let failure = |status| shared::kernel_abi::TrapResultWords {
        words: [status as u64, 0, 0, 0],
    };
    let caller = match process_object_ref(process_slot) {
        Some(caller) => caller,
        None => return failure(KernelStatus::InvalidHandle),
    };
    let runtime = production_runtime_authority_ptr();
    // SAFETY: formal trap execution owns the unique single-hart runtime gate. Every raw projection
    // below names one disjoint aggregate field. op6 exclusively joins lifecycle, Endpoint/Wait,
    // Buffer and resident authorities for one short transaction; the ordinary layout operations
    // keep only lifecycle mutable and never overlap the caller table projection.
    let lifecycle = unsafe { &mut *ProductionRuntimeAuthority::lifecycle_ptr(runtime) };
    let ledger = unsafe { &*ProductionRuntimeAuthority::boot_generation_ptr(runtime) };
    let fact = match active_runtime_caller(lifecycle, ledger, caller) {
        Ok(fact) => fact,
        Err(status) => return failure(status),
    };
    if request.control.operation()
        == shared::kernel_abi::MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW
    {
        // SAFETY: this formal trap holds the same unique runtime gate used for the projections
        // above; no other aggregate field reference survives into the composite call.
        return unsafe {
            ProductionRuntimeAuthority::dispatch_bulk_memory_control(runtime, fact, request, now)
        };
    }
    if request.control.operation()
        == shared::kernel_abi::MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW
    {
        // SAFETY: the formal trap owns the same unique runtime mutation gate. The composite
        // projects the sealed MemoryControl DMA journal and the exact Live Device owner only for
        // this synchronous operation.
        return unsafe {
            ProductionRuntimeAuthority::dispatch_dma_memory_control(runtime, fact, request, now)
        };
    }
    let control = unsafe { &*ProductionRuntimeAuthority::memory_control_ptr(runtime) };
    let fault = unsafe { &*ProductionRuntimeAuthority::fault_ptr(runtime) };
    let objects = unsafe { &*ProductionRuntimeAuthority::objects_ptr(runtime) };
    let table = unsafe { &*core::ptr::addr_of!((*production_process_ptr(process_slot)).handles) };
    control.dispatch_device_layout(ledger, lifecycle, fact, table, objects, fault, request, now)
}

/// The only production-shaped `BootMemoryHandoff::ImportWindowDescribe` route. It observes the
/// exact Active generation and current Live root before entering the opaque boot subgraph; no
/// materializer journal or handoff token crosses the library boundary.
pub fn dispatch_current_boot_memory_handoff(
    process_slot: usize,
    request: CapInvokeRequest,
    now: Deadline,
) -> shared::kernel_abi::TrapResultWords {
    let failure = |status| shared::kernel_abi::TrapResultWords {
        words: [status as u64, 0, 0, 0],
    };
    let caller = match process_object_ref(process_slot) {
        Some(caller) => caller,
        None => return failure(KernelStatus::InvalidHandle),
    };
    let runtime = production_runtime_authority_ptr();
    // SAFETY: formal trap execution owns the single-hart runtime gate. This route holds only
    // immutable, disjoint projections and cannot publish or retire boot state.
    let lifecycle = unsafe { &*ProductionRuntimeAuthority::lifecycle_ptr(runtime) };
    let ledger = unsafe { &*ProductionRuntimeAuthority::boot_generation_ptr(runtime) };
    let fact = match active_runtime_caller(lifecycle, ledger, caller) {
        Ok(fact) => fact,
        Err(status) => return failure(status),
    };
    let generation = match ledger.active_runtime_generation() {
        Ok(generation) => generation,
        Err(status) => return failure(status),
    };
    let boot = unsafe { &*ProductionRuntimeAuthority::boot_ptr(runtime) };
    let table = unsafe { &*core::ptr::addr_of!((*production_process_ptr(process_slot)).handles) };
    boot.dispatch_import_window_describe(generation, fact, table, request, now)
}

/// Production BootRoot D90 caller. The Process object is derived from the current production
/// slot; the composite rejects ordinary ScriptOsNative callers and performs the generation-aware
/// ledger/lifecycle transaction before any generic exit dispatcher can mutate state.
pub(crate) fn classify_current_system_root(process_slot: usize) -> Result<bool, KernelStatus> {
    if process_abi(process_slot) != ProcessAbi::ScriptOsNative {
        return Err(KernelStatus::OperationDenied);
    }
    let process = process_object_ref(process_slot).ok_or(KernelStatus::InvalidHandle)?;
    let runtime = production_runtime_authority_ptr();
    // SAFETY: the current trap owns the single-hart runtime gate; classification is read-only.
    unsafe { ProductionRuntimeAuthority::classify_current_system_root(runtime, process) }
}

pub(crate) fn terminate_current_system_root(
    process_slot: usize,
    exit: sos_kernel::lifecycle::ExitOperationId,
    cause: sos_kernel::lifecycle::TerminationCause,
    actor: sos_kernel::lifecycle::TerminationActor,
    status: u64,
) -> Result<
    (
        sos_kernel::lifecycle::TerminationFact,
        WakeBatch<MAX_THREADS>,
    ),
    KernelStatus,
> {
    if process_abi(process_slot) != ProcessAbi::ScriptOsNative {
        return Err(KernelStatus::OperationDenied);
    }
    let process = process_object_ref(process_slot).ok_or(KernelStatus::InvalidHandle)?;
    let runtime = production_runtime_authority_ptr();
    // SAFETY: the current trap owns the single-hart runtime gate and passes the exact current
    // Process object; the composite performs all further identity checks before mutation.
    unsafe {
        ProductionRuntimeAuthority::terminate_current_system_root(
            runtime, process, exit, cause, actor, status,
        )
    }
}

/// Production BootRoot ReadyFailed caller. The composite derives PM versus ordinary routing;
/// SYSTEM MM's nonterminal diagnostic form uses the separate wrapper below.
pub(crate) fn terminate_current_system_root_ready_failed(
    process_slot: usize,
    exit: sos_kernel::lifecycle::ExitOperationId,
    status: u32,
    failure_digest: [u8; 32],
) -> Result<
    (
        sos_kernel::lifecycle::TerminationFact,
        WakeBatch<MAX_THREADS>,
    ),
    KernelStatus,
> {
    if process_abi(process_slot) != ProcessAbi::ScriptOsNative {
        return Err(KernelStatus::OperationDenied);
    }
    let process = process_object_ref(process_slot).ok_or(KernelStatus::InvalidHandle)?;
    let runtime = production_runtime_authority_ptr();
    // SAFETY: same gate and exact current Process derivation as the D90 caller above.
    unsafe {
        ProductionRuntimeAuthority::terminate_current_system_root_ready_failed(
            runtime,
            process,
            exit,
            status,
            failure_digest,
        )
    }
}

pub(crate) fn record_current_mm_initialization_failure(
    process_slot: usize,
    stage: MmInitializationFailureStage,
    status: u32,
    failure_digest: [u8; 32],
) -> Result<(), KernelStatus> {
    if process_abi(process_slot) != ProcessAbi::ScriptOsNative {
        return Err(KernelStatus::OperationDenied);
    }
    let process = process_object_ref(process_slot).ok_or(KernelStatus::InvalidHandle)?;
    let runtime = production_runtime_authority_ptr();
    // SAFETY: the current trap owns the single-hart runtime gate; the wrapper derives MM's
    // handoff object and clock epoch from kernel-owned lifecycle/ledger state.
    let boot = unsafe { &mut *ProductionRuntimeAuthority::boot_ptr(runtime) };
    let lifecycle = unsafe { &*ProductionRuntimeAuthority::lifecycle_ptr(runtime) };
    let ledger = unsafe { &mut *ProductionRuntimeAuthority::boot_generation_ptr(runtime) };
    let status = KernelStatus::from_raw(status as u64).ok_or(KernelStatus::InvalidDescriptor)?;
    boot.record_production_mm_initialization_failure(
        ledger,
        lifecycle,
        process,
        stage,
        status,
        failure_digest,
    )
    .map(|_| ())
}

/// The only production `CurrentExecution::BootRootReady` route.
///
/// The current Live StartFact is obtained first; all authority/table fields are then projected as
/// disjoint borrows for the single library composite, which owns MM-versus-ordinary classification.
pub(crate) fn dispatch_current_boot_root_ready(
    process_slot: usize,
    ready_contract_digest: [u8; 32],
) -> Result<WakeBatch<MAX_THREADS>, KernelStatus> {
    let caller = process_object_ref(process_slot).ok_or(KernelStatus::InvalidHandle)?;
    let runtime = production_runtime_authority_ptr();
    // SAFETY: formal trap execution owns the unique single-hart gate. Every projection is an
    // exact disjoint aggregate field; the immutable caller fact is established before entering
    // the composite.
    let lifecycle = unsafe { &mut *ProductionRuntimeAuthority::lifecycle_ptr(runtime) };
    let ledger = unsafe { &mut *ProductionRuntimeAuthority::boot_generation_ptr(runtime) };
    let fact = active_runtime_caller(lifecycle, &*ledger, caller)?;
    let boot = unsafe { &mut *ProductionRuntimeAuthority::boot_ptr(runtime) };
    let resident = unsafe { &mut *ProductionRuntimeAuthority::resident_ptr(runtime) };
    let memory_control = unsafe { &mut *ProductionRuntimeAuthority::memory_control_ptr(runtime) };
    let waits = unsafe { &mut *ProductionRuntimeAuthority::waits_ptr(runtime) };
    let table = unsafe { &*core::ptr::addr_of!((*production_process_ptr(process_slot)).handles) };
    sos_kernel::dispatch_production_boot_root_ready(
        boot,
        ledger,
        lifecycle,
        resident,
        memory_control,
        waits,
        fact,
        table,
        caller,
        ready_contract_digest,
    )
}

/// StartCommit 的 Process/Thread 发布到真实生产表（PROCESSES/THREADS statics）
/// 的生产实现。
///
/// 两段式（preflight/commit）事务接口：`reserve_launch_slots` 在 StartPrepare
/// 预留唯一真实 Process/Thread 槽（槽态置 Reserved——对 legacy create 不可
/// 见——并记录 kernel 私有 reservation token）；`preflight_commit` 在 commit
/// 前校验 reservation exact generation（旧 generation 的 reservation 不得
/// 提交）；`commit_*` 不可失败发布（槽 Reserved -> Ready / Live，消费
/// reservation）；`release_launch_slots` 在 abort 撤下 token，但 StartFailed
/// 槽保持 Reserved，直到 D90 `finalize_process_slots` 统一回收（幂等）。
///
/// formal trap 已在同一临界区内调用 authority 的 `start_commit_preflight` +
/// `commit_start`（authority 的 `publication` 字段即本类型），与机制簿记构成
/// wire 的唯一线性化点；satp/entry/SP/TLS/ready queue 均从 preflighted
/// AddressSpace/InitialThreadPlan 发布。受限 BootRoot producer 已通过 D114
/// BootGeneration 与 SYSTEM MM page/pager 输入进入该路径；普通 User/assembler
/// producer 仍须由其 trusted LaunchAuthority 提供同类 exact 输入，不能从 legacy
/// PID/镜像补填。
pub struct ProductionProcessPublication {
    // 只有本模块能构造 production publication token；否则两个安全构造出的
    // ZST 可以同时经 trait 返回同一 Process HandleTable 的 `&mut`。
    _exclusive: (),
}

/// StartPrepare 预留的唯一真实槽记录（kernel 私有 reservation token；不新增
/// 公共 ABI 对象/HandleType，不进 wire）。
#[derive(Clone, Copy)]
struct LaunchReservation {
    process_slot: usize,
    process_generation: u32,
    thread_slot: usize,
    thread_generation: u32,
}

struct LaunchReservations(UnsafeCell<[Option<LaunchReservation>; MAX_PROCS]>);
/// SAFETY：非 pub、单 hart trap 临界区顺序执行（与 PROCESSES/THREADS 同 gate）。
unsafe impl Sync for LaunchReservations {}

static LAUNCH_RESERVATIONS: LaunchReservations =
    LaunchReservations(UnsafeCell::new([None; MAX_PROCS]));

/// production table 的 exact-slot raw projection。formal trap 可能同时持有
/// 当前 caller 的 HandleTable 引用；因此 publication 访问另一个 reserved/live
/// slot 时绝不能先构造覆盖整张数组的 `&mut [Process]`，否则即使索引不同也会
/// 违反 Rust aliasing 规则。
unsafe fn production_process_ptr(slot: usize) -> *mut Process {
    debug_assert!(slot < MAX_PROCS);
    PROCESSES.0.get().cast::<Process>().add(slot)
}

unsafe fn production_thread_ptr(slot: usize) -> *mut Thread {
    debug_assert!(slot < MAX_THREADS);
    THREADS.0.get().cast::<Thread>().add(slot)
}

/// 生产 lifecycle authority：容量与生产表一致（PROCESSES = MAX_PROCS、
/// THREADS = MAX_THREADS、HANDLES = 每进程表容量）；Process/Thread 真值经
/// [`ProductionProcessPublication`] 提交到 statics。唯一访问点
/// [`life_authority`]；formal trap 路由服务于受限 BootRoot 启动，exact
/// LaunchAuthority/BootGeneration 与 SYSTEM MM ResidentPage/pager 输入由正式
/// materializer 提供。普通 User/assembler producer 未获得该 BootRoot authority，
/// 不得凭 legacy PID/镜像事实铸造 ScriptOsNative 进程。
pub type ProductionLifeAuthority = RuntimeLifeAuthority<ProductionProcessPublication>;

/// 生产 lifecycle authority 唯一访问点（trap.rs formal 路由专用）。
/// # Safety
/// 调用方必须持有唯一的单 hart trap/lifecycle gate，且返回引用存活期间不得
/// 再取得 lifecycle field 的任何引用。
pub unsafe fn life_authority() -> &'static mut ProductionLifeAuthority {
    // SAFETY：单 hart trap 临界区顺序访问（与 PROCESSES/THREADS 同 gate）；
    // `proc::init()` 在启动时（任何 trap 前）完成整个 aggregate 初始化，只投影
    // exact lifecycle field。
    unsafe { &mut *ProductionRuntimeAuthority::lifecycle_ptr(production_runtime_authority_ptr()) }
}

impl ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS> for ProductionProcessPublication {
    fn handles(&self, process_slot: usize) -> &HandleTable<MAX_HANDLES_PER_PROCESS> {
        assert!(
            process_slot < MAX_PROCS,
            "validated Process slot must be bounded"
        );
        // SAFETY：Process lifecycle gate 内只读；只投影 exact slot，不创建
        // 可能覆盖 caller HandleTable 的整张 Process 表引用。
        unsafe { &*core::ptr::addr_of!((*production_process_ptr(process_slot)).handles) }
    }

    fn handles_mut(&mut self, process_slot: usize) -> &mut HandleTable<MAX_HANDLES_PER_PROCESS> {
        assert!(
            process_slot < MAX_PROCS,
            "validated Process slot must be bounded"
        );
        // SAFETY：单 hart lifecycle gate；调用方已验证 slot/generation；只投影
        // exact slot，和另一个 caller table 的引用不重叠。
        unsafe { &mut *core::ptr::addr_of_mut!((*production_process_ptr(process_slot)).handles) }
    }

    fn handle_pair_mut(
        &mut self,
        first_slot: usize,
        second_slot: usize,
    ) -> (
        &mut HandleTable<MAX_HANDLES_PER_PROCESS>,
        &mut HandleTable<MAX_HANDLES_PER_PROCESS>,
    ) {
        assert!(first_slot < MAX_PROCS && second_slot < MAX_PROCS);
        assert_ne!(
            first_slot, second_slot,
            "one Process cannot be two table owners"
        );
        // SAFETY：单 hart lifecycle gate；slot 已证明不同，两个 raw projection
        // 只覆盖各自 HandleTable，不为其父数组制造竞争引用。
        unsafe {
            let first = core::ptr::addr_of_mut!((*production_process_ptr(first_slot)).handles);
            let second = core::ptr::addr_of_mut!((*production_process_ptr(second_slot)).handles);
            (&mut *first, &mut *second)
        }
    }
}

impl ProcessPublicationAccess for ProductionProcessPublication {
    fn reserve_launch_slots(
        &mut self,
        process: ObjectRef,
        thread: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let process_slot = process.slot as usize;
        let thread_slot = thread.slot as usize;
        if process_slot >= MAX_PROCS || thread_slot >= MAX_THREADS {
            return Err(KernelStatus::InvalidHandle);
        }
        if process.kind != HandleType::Process || thread.kind != HandleType::Thread {
            return Err(KernelStatus::WrongHandleType);
        }
        // SAFETY：单 hart trap 临界区；调用方保证与 authority 同一 gate。
        unsafe {
            let target_process = production_process_ptr(process_slot);
            let target_thread = production_thread_ptr(thread_slot);
            // Prepare–Commit 之间槽不得被其它路径（如 legacy create）占用：
            // 槽必须 Vacant 才能预留。
            if (*target_process).state != ProcessState::Vacant
                || (*target_thread).state != ThreadState::Vacant
                || !(*target_process).handles.is_quiescent()
            {
                return Err(KernelStatus::ResourceExhausted);
            }
            let expected_process_generation = (*target_process)
                .generation
                .checked_add(1)
                .ok_or(KernelStatus::ResourceExhausted)?;
            let expected_thread_generation = (*target_thread)
                .generation
                .checked_add(1)
                .ok_or(KernelStatus::ResourceExhausted)?;
            if process.generation != expected_process_generation
                || thread.generation != expected_thread_generation
            {
                // lifecycle authority 的 shadow phase 与唯一 production slot
                // generation 漂移时 fail closed；绝不能重写真实代际来“对齐”。
                return Err(KernelStatus::StalePermit);
            }
            let reservations = &mut *LAUNCH_RESERVATIONS.0.get();
            let Some(entry) = reservations.iter_mut().find(|entry| entry.is_none()) else {
                return Err(KernelStatus::ResourceExhausted);
            };
            (*target_process).state = ProcessState::Reserved;
            (*target_process).generation = process.generation;
            (*target_thread).state = ThreadState::Reserved;
            (*target_thread).process = process_slot;
            (*target_thread).generation = thread.generation;
            *entry = Some(LaunchReservation {
                process_slot,
                process_generation: process.generation,
                thread_slot,
                thread_generation: thread.generation,
            });
        }
        Ok(())
    }

    fn preflight_commit(
        &self,
        process: ObjectRef,
        thread: ObjectRef,
    ) -> Result<(), KernelStatus> {
        // SAFETY：单 hart trap 临界区；只读。
        unsafe {
            let reservations = &*LAUNCH_RESERVATIONS.0.get();
            let found = reservations.iter().flatten().any(|entry| {
                entry.process_slot == process.slot as usize
                    && entry.process_generation == process.generation
                    && entry.thread_slot == thread.slot as usize
                    && entry.thread_generation == thread.generation
            });
            if !found {
                // 缺失或旧 generation 的 reservation 不得提交。
                return Err(KernelStatus::StalePermit);
            }
            if (*production_process_ptr(process.slot as usize)).state != ProcessState::Reserved
                || (*production_thread_ptr(thread.slot as usize)).state != ThreadState::Reserved
            {
                return Err(KernelStatus::StalePermit);
            }
            let key = ThreadKey::new(thread.slot, thread.generation)
                .ok_or(KernelStatus::InvalidHandle)?;
            wait_core().preflight_bind_thread(key)?;
        }
        Ok(())
    }

    fn commit_thread_ready(&mut self, publication: InitialThreadPublication) {
        let process_slot = publication.process.slot as usize;
        let thread_slot = publication.thread.slot as usize;
        debug_assert!(process_slot < MAX_PROCS && thread_slot < MAX_THREADS);
        // SAFETY：单 hart trap 临界区；preflight 已校验 reservation exact
        // generation（槽必为 Reserved）。
        unsafe {
            let t = &mut *production_thread_ptr(thread_slot);
            debug_assert!(
                t.state == ThreadState::Reserved,
                "preflight must validate reserved thread slot"
            );
            *t = Thread::vacant();
            t.state = ThreadState::Created;
            t.process = process_slot;
            t.generation = publication.thread.generation;
            t.execution_class = publication.execution_class;
            // 初始执行状态：entry VA 与初始 SP（布局五查后的机械事实）。
            t.frame.sepc = publication.entry_va as usize;
            t.frame.regs[2] = publication.initial_sp as usize;
            // RISC-V psABI thread pointer：PT_TLS 计划已在 StartCommit
            // preflight 核对 exact mapping/range；具体 TLS variant 的对齐由
            // Native ABI profile 固定，不能借 mapping placement alignment 推导。
            // 无 TLS 时明确置 0。
            t.frame.regs[4] = publication.tls_tp.unwrap_or(0) as usize;
            // EntryContract v1.1：StartupData 只读 mapping 与 exact byte length 已由
            // InitialLayoutSeal/StartCommit preflight 重查。TrapFrame 从 vacant 全零
            // 重建，因此 a3..a7、ra 与其余未声明 GPR 保持 0。
            t.frame.regs[10] = publication.startup_data_va as usize;
            t.frame.regs[11] = publication.startup_data_bytes as usize;
            t.frame.regs[12] = publication.startup_abi_revision as usize;
            let key = ThreadKey::new(publication.thread.slot, publication.thread.generation)
                .expect("preflighted Thread identity must be valid");
            wait_core().commit_bind_thread(key);
        }
        // 挂入真实 ready queue（与生产 scheduler 一致；preflight 已保证
        // infallible——Reserved -> Created -> Ready 经同一提交点）。
        make_ready(thread_slot);
    }

    fn commit_process_live(&mut self, publication: ProcessPublication) {
        let process_slot = publication.fact.process.slot as usize;
        let thread_slot = publication.fact.thread.slot as usize;
        debug_assert!(process_slot < MAX_PROCS && thread_slot < MAX_THREADS);
        // SAFETY：单 hart trap 临界区；preflight 已校验 reservation。
        unsafe {
            let p = &mut *production_process_ptr(process_slot);
            debug_assert!(
                p.state == ProcessState::Reserved,
                "preflight must validate reserved process slot"
            );
            // StartStageHandles 已经把 InitialHandleTable 发布到该 Reserved
            // Process 的唯一表；不得用 Process::vacant() 清空或复制它。
            debug_assert!(p.queue.is_empty());
            p.state = ProcessState::Live;
            p.abi = ProcessAbi::ScriptOsNative;
            p.generation = publication.fact.process.generation;
            p.initial_thread = thread_slot;
            p.live_threads = 1;
            // C2-B：Sv39 satp 由 preflight 捕获并在此写入真值（CURRENT_ADDRESS_
            // SPACE_SATP 投影在 switch_to_thread 时按本字段装载）。
            p.address_space_satp = publication.address_space_satp;
            // 消费 reservation：槽转 Live 后记录不再需要（finalize 的 release
            // 为幂等 no-op）。
            let reservations = &mut *LAUNCH_RESERVATIONS.0.get();
            for entry in reservations.iter_mut() {
                if let Some(found) = entry {
                    if found.process_slot == process_slot
                        && found.process_generation == publication.fact.process.generation
                        && found.thread_slot == thread_slot
                        && found.thread_generation == publication.fact.thread.generation
                    {
                        *entry = None;
                        break;
                    }
                }
            }
        }
    }

    fn current_execution(&self) -> Option<CurrentExecutionProjection> {
        // SAFETY：只在同一单 hart trap/lifecycle gate 中读取。switch_to_thread
        // 以一个提交点发布四个 current projection；任一字段不一致都不能被
        // 降级解释为“差不多是当前进程”。
        unsafe {
            let thread_slot = *CURRENT_THREAD.0.get();
            if thread_slot >= MAX_THREADS {
                return None;
            }
            let thread = &*production_thread_ptr(thread_slot);
            if thread.state != ThreadState::Running || thread.process >= MAX_PROCS {
                return None;
            }
            let process_slot = thread.process;
            let process = &*production_process_ptr(process_slot);
            if process.state != ProcessState::Live
                || process.abi != ProcessAbi::ScriptOsNative
                || process.address_space_satp == 0
            {
                return None;
            }
            let frame = core::ptr::addr_of!(thread.frame) as usize;
            let stack_base = core::ptr::addr_of!((*KERNEL_STACKS.0.get())[thread_slot]) as usize;
            let satp = *CURRENT_ADDRESS_SPACE_SATP.0.get();
            if *CURRENT_CTX.0.get() != frame
                || *CURRENT_KERNEL_STACK_TOP.0.get() != stack_base + KERNEL_STACK_BYTES
                || satp != process.address_space_satp
            {
                return None;
            }
            let process =
                ObjectRef::new(HandleType::Process, process_slot as u32, process.generation)?;
            let thread = ObjectRef::new(HandleType::Thread, thread_slot as u32, thread.generation)?;
            CurrentExecutionProjection::from_scheduler_publication(process, thread, satp)
        }
    }

    fn current_hart_execution(&self) -> Option<CurrentHartExecutionProjection> {
        // The legacy artifact's entry contract supplies a0=0 and therefore has no authenticated
        // virtual-hart identity. Do not reinterpret its single-hart implementation assumption as
        // a scheduler authority fact; the formal artifact owns the only future constructor.
        None
    }

    fn release_launch_slots(&mut self, process: ObjectRef, thread: ObjectRef) {
        // 幂等：找不到 exact reservation = no-op（commit 已消费或 abort 已释放）。
        // SAFETY：单 hart trap 临界区。
        unsafe {
            let reservations = &mut *LAUNCH_RESERVATIONS.0.get();
            for entry in reservations.iter_mut() {
                if let Some(found) = entry {
                    if found.process_slot == process.slot as usize
                        && found.thread_slot == thread.slot as usize
                        && found.process_generation == process.generation
                        && found.thread_generation == thread.generation
                    {
                        // terminal abort 只撤下 launch reservation token；Process/
                        // Thread 槽继续由 StartFailed lifecycle 占用到 D90 finalize，
                        // 防止 legacy/formal 任一路径提前复用并造成 generation 漂移。
                        debug_assert_eq!(
                            (*production_process_ptr(found.process_slot)).generation,
                            process.generation
                        );
                        debug_assert_eq!(
                            (*production_thread_ptr(found.thread_slot)).generation,
                            thread.generation
                        );
                        *entry = None;
                        break;
                    }
                }
            }
        }
    }

    fn preflight_abort_reserved_launch_slots(
        &mut self,
        process: ObjectRef,
        thread: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let process_slot = process.slot as usize;
        let thread_slot = thread.slot as usize;
        if process.kind != HandleType::Process
            || thread.kind != HandleType::Thread
            || process_slot >= MAX_PROCS
            || thread_slot >= MAX_THREADS
        {
            return Err(KernelStatus::InvalidHandle);
        }
        // SAFETY：单 hart lifecycle gate；只读核对 exact reservation 与真实槽。
        unsafe {
            let reservations = &*LAUNCH_RESERVATIONS.0.get();
            if !reservations.iter().flatten().any(|found| {
                found.process_slot == process_slot
                    && found.process_generation == process.generation
                    && found.thread_slot == thread_slot
                    && found.thread_generation == thread.generation
            }) {
                return Err(KernelStatus::StalePermit);
            }
            let p = &*production_process_ptr(process_slot);
            let t = &*production_thread_ptr(thread_slot);
            if p.state != ProcessState::Reserved
                || p.generation != process.generation
                || !p.handles.is_quiescent()
                || t.state != ThreadState::Reserved
                || t.generation != thread.generation
                || t.process != process_slot
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(())
    }

    fn abort_reserved_launch_slots(&mut self, process: ObjectRef, thread: ObjectRef) {
        // SAFETY：调用方在同一 lifecycle gate 通过专用 abort preflight 固定了 exact
        // reservation 与 Reserved 槽；boot capacity 尚未产生 ProcessHandle、staging 或
        // scheduler publication，因此提交只机械撤销 reservation 并保留 generation 高水位。
        unsafe {
            let reservations = &mut *LAUNCH_RESERVATIONS.0.get();
            let entry = reservations
                .iter_mut()
                .find(|entry| {
                    entry.is_some_and(|found| {
                        found.process_slot == process.slot as usize
                            && found.process_generation == process.generation
                            && found.thread_slot == thread.slot as usize
                            && found.thread_generation == thread.generation
                    })
                })
                .expect("boot capacity abort preflight fixed exact launch reservation");
            let process_slot = process.slot as usize;
            let thread_slot = thread.slot as usize;
            let p = &mut *production_process_ptr(process_slot);
            let t = &mut *production_thread_ptr(thread_slot);
            debug_assert_eq!(p.state, ProcessState::Reserved);
            debug_assert_eq!(p.generation, process.generation);
            debug_assert!(p.handles.is_quiescent());
            debug_assert_eq!(t.state, ThreadState::Reserved);
            debug_assert_eq!(t.generation, thread.generation);
            *entry = None;
            let process_generation = p.generation;
            *p = Process::vacant();
            p.generation = process_generation;
            if process_generation == u32::MAX {
                p.state = ProcessState::Retired;
            }
            let thread_generation = t.generation;
            *t = Thread::vacant();
            t.generation = thread_generation;
            if thread_generation == u32::MAX {
                t.state = ThreadState::Retired;
            }
        }
    }

    fn preflight_freeze_process_threads_exact<const COUNT: usize>(
        &self,
        process: ObjectRef,
        threads: &[ThreadKey],
    ) -> Result<PreparedProcessThreadFreeze<COUNT>, KernelStatus> {
        let process_slot = process.slot as usize;
        if process.kind != HandleType::Process
            || process.generation == 0
            || process_slot >= MAX_PROCS
            || threads.is_empty()
        {
            return Err(KernelStatus::InvalidHandle);
        }
        unsafe {
            let process_record = &*production_process_ptr(process_slot);
            if process_record.generation != process.generation
                || process_record.state != ProcessState::Live
            {
                return Err(KernelStatus::StalePermit);
            }
            let publication_threads = &*THREADS.0.get();
            let mut prepared = PreparedProcessThreadFreeze::empty(process, false);
            for key in threads.iter().copied() {
                let Some(thread) = publication_threads.get(key.slot as usize) else {
                    return Err(KernelStatus::InvalidHandle);
                };
                if key.generation == 0
                    || thread.generation != key.generation
                    || thread.process != process_slot
                    || thread.execution_class != ExecutionClass::NativeRv64Integer
                {
                    return Err(KernelStatus::StalePermit);
                }
                let state = match thread.state {
                    ThreadState::Ready => PublicationThreadFreezeState::Ready,
                    ThreadState::Running => PublicationThreadFreezeState::Running,
                    ThreadState::WaitingWaitCore => PublicationThreadFreezeState::Waiting,
                    _ => return Err(KernelStatus::WrongState),
                };
                prepared.push(key, state, None)?;
            }
            for (slot, thread) in publication_threads.iter().enumerate() {
                if thread.process != process_slot {
                    continue;
                }
                if matches!(
                    thread.state,
                    ThreadState::Reserved
                        | ThreadState::FrozenForProcessExit
                        | ThreadState::WaitingLegacyIpc
                ) {
                    return Err(KernelStatus::StalePermit);
                }
                if !matches!(
                    thread.state,
                    ThreadState::Ready | ThreadState::Running | ThreadState::WaitingWaitCore
                ) {
                    continue;
                }
                if thread.execution_class != ExecutionClass::NativeRv64Integer {
                    return Err(KernelStatus::StalePermit);
                }
                let key = ThreadKey::new(slot as u32, thread.generation)
                    .ok_or(KernelStatus::StalePermit)?;
                if !threads.contains(&key) {
                    return Err(KernelStatus::StalePermit);
                }
            }
            Ok(prepared)
        }
    }

    unsafe fn preflight_freeze_process_threads_exact_into<const COUNT: usize>(
        &self,
        process: ObjectRef,
        threads: &[ThreadKey],
        output: *mut PreparedProcessThreadFreeze<COUNT>,
    ) -> Result<(), KernelStatus> {
        let process_slot = process.slot as usize;
        if process.kind != HandleType::Process
            || process.generation == 0
            || process_slot >= MAX_PROCS
            || threads.is_empty()
        {
            return Err(KernelStatus::InvalidHandle);
        }
        let process_record = &*production_process_ptr(process_slot);
        if process_record.generation != process.generation
            || process_record.state != ProcessState::Live
        {
            return Err(KernelStatus::StalePermit);
        }
        core::ptr::write(output, PreparedProcessThreadFreeze::empty(process, false));
        let prepared = &mut *output;
        let publication_threads = &*THREADS.0.get();
        for key in threads.iter().copied() {
            let Some(thread) = publication_threads.get(key.slot as usize) else {
                return Err(KernelStatus::InvalidHandle);
            };
            if key.generation == 0
                || thread.generation != key.generation
                || thread.process != process_slot
                || thread.execution_class != ExecutionClass::NativeRv64Integer
            {
                return Err(KernelStatus::StalePermit);
            }
            let state = match thread.state {
                ThreadState::Ready => PublicationThreadFreezeState::Ready,
                ThreadState::Running => PublicationThreadFreezeState::Running,
                ThreadState::WaitingWaitCore => PublicationThreadFreezeState::Waiting,
                _ => return Err(KernelStatus::WrongState),
            };
            prepared.push(key, state, None)?;
        }
        for (slot, thread) in publication_threads.iter().enumerate() {
            if thread.process != process_slot {
                continue;
            }
            if matches!(
                thread.state,
                ThreadState::Reserved
                    | ThreadState::FrozenForProcessExit
                    | ThreadState::WaitingLegacyIpc
            ) {
                return Err(KernelStatus::StalePermit);
            }
            if !matches!(
                thread.state,
                ThreadState::Ready | ThreadState::Running | ThreadState::WaitingWaitCore
            ) {
                continue;
            }
            if thread.execution_class != ExecutionClass::NativeRv64Integer {
                return Err(KernelStatus::StalePermit);
            }
            let key =
                ThreadKey::new(slot as u32, thread.generation).ok_or(KernelStatus::StalePermit)?;
            if !threads.contains(&key) {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(())
    }

    fn observe_frozen_process_threads_exact<const COUNT: usize>(
        &self,
        process: ObjectRef,
        threads: &[ThreadKey],
    ) -> Result<PreparedProcessThreadFreeze<COUNT>, KernelStatus> {
        let process_slot = process.slot as usize;
        if process.kind != HandleType::Process
            || process.generation == 0
            || process_slot >= MAX_PROCS
            || threads.is_empty()
        {
            return Err(KernelStatus::InvalidHandle);
        }
        unsafe {
            let process_record = &*production_process_ptr(process_slot);
            if process_record.generation != process.generation
                || process_record.state != ProcessState::Live
            {
                return Err(KernelStatus::StalePermit);
            }
            let publication_threads = &*THREADS.0.get();
            let mut prepared = PreparedProcessThreadFreeze::empty(process, true);
            for key in threads.iter().copied() {
                let Some(thread) = publication_threads.get(key.slot as usize) else {
                    return Err(KernelStatus::InvalidHandle);
                };
                if key.generation == 0
                    || thread.generation != key.generation
                    || thread.process != process_slot
                    || thread.execution_class != ExecutionClass::NativeRv64Integer
                    || thread.state != ThreadState::FrozenForProcessExit
                {
                    return Err(KernelStatus::StalePermit);
                }
                prepared.push(key, PublicationThreadFreezeState::Frozen, None)?;
            }
            for (slot, thread) in publication_threads.iter().enumerate() {
                if thread.process != process_slot {
                    continue;
                }
                if matches!(
                    thread.state,
                    ThreadState::Reserved
                        | ThreadState::Ready
                        | ThreadState::Running
                        | ThreadState::WaitingLegacyIpc
                        | ThreadState::WaitingWaitCore
                ) {
                    return Err(KernelStatus::StalePermit);
                }
                if thread.state == ThreadState::FrozenForProcessExit {
                    let key = ThreadKey::new(slot as u32, thread.generation)
                        .ok_or(KernelStatus::StalePermit)?;
                    if !threads.contains(&key) {
                        return Err(KernelStatus::StalePermit);
                    }
                }
            }
            Ok(prepared)
        }
    }

    unsafe fn observe_frozen_process_threads_exact_into<const COUNT: usize>(
        &self,
        process: ObjectRef,
        threads: &[ThreadKey],
        output: *mut PreparedProcessThreadFreeze<COUNT>,
    ) -> Result<(), KernelStatus> {
        let process_slot = process.slot as usize;
        if process.kind != HandleType::Process
            || process.generation == 0
            || process_slot >= MAX_PROCS
            || threads.is_empty()
        {
            return Err(KernelStatus::InvalidHandle);
        }
        let process_record = &*production_process_ptr(process_slot);
        if process_record.generation != process.generation
            || process_record.state != ProcessState::Live
        {
            return Err(KernelStatus::StalePermit);
        }
        core::ptr::write(output, PreparedProcessThreadFreeze::empty(process, true));
        let prepared = &mut *output;
        let publication_threads = &*THREADS.0.get();
        for key in threads.iter().copied() {
            let Some(thread) = publication_threads.get(key.slot as usize) else {
                return Err(KernelStatus::InvalidHandle);
            };
            if key.generation == 0
                || thread.generation != key.generation
                || thread.process != process_slot
                || thread.execution_class != ExecutionClass::NativeRv64Integer
                || thread.state != ThreadState::FrozenForProcessExit
            {
                return Err(KernelStatus::StalePermit);
            }
            prepared.push(key, PublicationThreadFreezeState::Frozen, None)?;
        }
        for (slot, thread) in publication_threads.iter().enumerate() {
            if thread.process != process_slot {
                continue;
            }
            if matches!(
                thread.state,
                ThreadState::Reserved
                    | ThreadState::Ready
                    | ThreadState::Running
                    | ThreadState::WaitingLegacyIpc
                    | ThreadState::WaitingWaitCore
            ) {
                return Err(KernelStatus::StalePermit);
            }
            if thread.state == ThreadState::FrozenForProcessExit {
                let key = ThreadKey::new(slot as u32, thread.generation)
                    .ok_or(KernelStatus::StalePermit)?;
                if !threads.contains(&key) {
                    return Err(KernelStatus::StalePermit);
                }
            }
        }
        Ok(())
    }

    fn revalidate_process_threads_exact<const COUNT: usize>(
        &self,
        prepared: &PreparedProcessThreadFreeze<COUNT>,
    ) -> Result<(), KernelStatus> {
        let process = prepared.process();
        let process_slot = process.slot as usize;
        if process_slot >= MAX_PROCS {
            return Err(KernelStatus::StalePermit);
        }
        unsafe {
            let process_record = &*production_process_ptr(process_slot);
            if process_record.generation != process.generation
                || process_record.state != ProcessState::Live
            {
                return Err(KernelStatus::StalePermit);
            }
            let publication_threads = &*THREADS.0.get();
            for saved in prepared.entries() {
                let Some(thread) = publication_threads.get(saved.thread().slot as usize) else {
                    return Err(KernelStatus::StalePermit);
                };
                let state = match thread.state {
                    ThreadState::Ready => PublicationThreadFreezeState::Ready,
                    ThreadState::Running => PublicationThreadFreezeState::Running,
                    ThreadState::WaitingWaitCore => PublicationThreadFreezeState::Waiting,
                    ThreadState::FrozenForProcessExit => PublicationThreadFreezeState::Frozen,
                    _ => return Err(KernelStatus::StalePermit),
                };
                if thread.generation != saved.thread().generation
                    || thread.process != process_slot
                    || thread.execution_class != ExecutionClass::NativeRv64Integer
                    || state != saved.state()
                    || saved.wait().is_some()
                {
                    return Err(KernelStatus::StalePermit);
                }
            }
            for (slot, thread) in publication_threads.iter().enumerate() {
                if thread.process != process_slot {
                    continue;
                }
                let active = matches!(
                    thread.state,
                    ThreadState::Ready
                        | ThreadState::Running
                        | ThreadState::WaitingWaitCore
                        | ThreadState::FrozenForProcessExit
                );
                if !active {
                    if matches!(
                        thread.state,
                        ThreadState::Reserved | ThreadState::WaitingLegacyIpc
                    ) {
                        return Err(KernelStatus::StalePermit);
                    }
                    continue;
                }
                if thread.execution_class != ExecutionClass::NativeRv64Integer {
                    return Err(KernelStatus::StalePermit);
                }
                let key = ThreadKey::new(slot as u32, thread.generation)
                    .ok_or(KernelStatus::StalePermit)?;
                if !prepared.contains_thread(key)
                    || (prepared.is_replay() && thread.state != ThreadState::FrozenForProcessExit)
                {
                    return Err(KernelStatus::StalePermit);
                }
            }
        }
        Ok(())
    }

    fn commit_freeze_process_threads_exact<const COUNT: usize>(
        &mut self,
        prepared: PreparedProcessThreadFreeze<COUNT>,
    ) {
        assert!(!prepared.is_replay());
        let process_slot = prepared.process().slot as usize;
        unsafe {
            let publication_threads = &mut *THREADS.0.get();
            for saved in prepared.entries() {
                let thread = &mut publication_threads[saved.thread().slot as usize];
                assert_eq!(thread.generation, saved.thread().generation);
                assert_eq!(thread.process, process_slot);
                assert_eq!(thread.execution_class, ExecutionClass::NativeRv64Integer);
                assert_eq!(saved.wait(), None);
                assert_eq!(
                    thread.state,
                    match saved.state() {
                        PublicationThreadFreezeState::Ready => ThreadState::Ready,
                        PublicationThreadFreezeState::Running => ThreadState::Running,
                        PublicationThreadFreezeState::Waiting => ThreadState::WaitingWaitCore,
                        PublicationThreadFreezeState::FaultBlocked =>
                            unreachable!("legacy publication cannot prepare a formal fault block"),
                        PublicationThreadFreezeState::Frozen => ThreadState::FrozenForProcessExit,
                    }
                );
            }
            for saved in prepared.entries() {
                let thread = &mut publication_threads[saved.thread().slot as usize];
                thread.state = ThreadState::FrozenForProcessExit;
            }
        }
    }

    fn finalize_process_slots(&mut self, process: ObjectRef) {
        let process_slot = process.slot as usize;
        debug_assert!(process_slot < MAX_PROCS);
        // SAFETY：D90 finalize 与 HandleTable close、WaitCore unbind、AddressSpace
        // reclaim 位于同一 lifecycle gate；这里只机械回收 exact 真值槽。
        unsafe {
            let threads = &mut *THREADS.0.get();
            let p = &mut *production_process_ptr(process_slot);
            debug_assert_eq!(p.generation, process.generation);
            debug_assert!(p.handles.is_quiescent());
            let start_failed = p.state == ProcessState::Reserved;
            for t in threads.iter_mut() {
                if t.process != process_slot {
                    continue;
                }
                debug_assert!(matches!(
                    (start_failed, t.state),
                    (
                        false,
                        ThreadState::FrozenForProcessExit | ThreadState::ThreadExited
                    ) | (true, ThreadState::Reserved)
                ));
                let generation = t.generation;
                *t = Thread::vacant();
                t.generation = generation;
                if generation == u32::MAX {
                    t.state = ThreadState::Retired;
                }
            }
            let generation = p.generation;
            *p = Process::vacant();
            p.generation = generation;
            if generation == u32::MAX {
                p.state = ProcessState::Retired;
            }
        }
    }
}

/// 当前 Thread 的 WaitCore 绑定键（exact slot/generation；Create 发布时
/// `bind_thread` 同源）。formal wait 只接受当前绑定。
pub fn current_thread_key() -> Option<ThreadKey> {
    let slot = current_thread();
    // SAFETY：单 hart 顺序执行；只读。
    let generation = unsafe { (&*THREADS.0.get())[slot].generation };
    ThreadKey::new(slot as u32, generation)
}

/// production formal trap 的可信 Process identity 投影。只从 exact 真实槽和
/// generation 构造，不接受 payload PID；Vacant/Retired 不产生 identity。
pub fn process_object_ref(slot: usize) -> Option<ObjectRef> {
    if slot >= MAX_PROCS {
        return None;
    }
    // SAFETY：单 hart trap/lifecycle gate 内只读 exact slot。
    let process = unsafe { &*production_process_ptr(slot) };
    if matches!(process.state, ProcessState::Vacant | ProcessState::Retired) {
        return None;
    }
    ObjectRef::new(HandleType::Process, slot as u32, process.generation)
}

/// entry.S 消费的当前投影。三者只由 [`switch_to_thread`] 同时发布。
#[repr(transparent)]
pub struct CurrentProjection(UnsafeCell<usize>);
unsafe impl Sync for CurrentProjection {}

#[no_mangle]
#[used]
pub static CURRENT_CTX: CurrentProjection = CurrentProjection(UnsafeCell::new(0));
#[no_mangle]
#[used]
pub static CURRENT_ADDRESS_SPACE_SATP: CurrentProjection = CurrentProjection(UnsafeCell::new(0));
#[no_mangle]
#[used]
pub static CURRENT_KERNEL_STACK_TOP: CurrentProjection = CurrentProjection(UnsafeCell::new(0));

static CURRENT_THREAD: CurrentProjection = CurrentProjection(UnsafeCell::new(INVALID_SLOT));

pub fn init() {
    unsafe {
        for p in (&mut *PROCESSES.0.get()).iter_mut() {
            *p = Process::vacant();
        }
        for t in (&mut *THREADS.0.get()).iter_mut() {
            *t = Thread::vacant();
        }
        *CURRENT_THREAD.0.get() = INVALID_SLOT;
        *CURRENT_CTX.0.get() = 0;
        *CURRENT_ADDRESS_SPACE_SATP.0.get() = 0;
        *CURRENT_KERNEL_STACK_TOP.0.get() = 0;
        // 原地逐字段构造：不在 init() 栈帧构造整个 aggregate 临时。任何 trap
        // 都只能在 init 返回后取得字段引用，因此只有最后一个 field 写入完成后
        // aggregate 才被视为已发布。
        let runtime = production_runtime_authority_ptr();
        ProductionRuntimeAuthority::init_in_place(
            runtime,
            ProductionProcessPublication { _exclusive: () },
        );
    }
}

fn next_generation(current: u32) -> u32 {
    assert!(
        current != u32::MAX,
        "retired Process/Thread slot must never be selected as Vacant"
    );
    if current == 0 {
        1
    } else {
        current + 1
    }
}

fn bind_thread_wait(thread: usize, generation: u32) {
    let key = ThreadKey::new(thread as u32, generation)
        .expect("published Thread generation must be non-zero");
    let result = unsafe { wait_core().bind_thread(key) };
    assert!(
        result.is_ok(),
        "Thread publish must bind one fresh production WaitEntry"
    );
}

fn freeze_and_unbind_thread_wait(thread: usize, generation: u32) {
    let key =
        ThreadKey::new(thread as u32, generation).expect("live Thread generation must be non-zero");
    let waits = unsafe { wait_core() };
    assert!(
        waits.freeze_thread(key).is_ok(),
        "D90 must freeze the exact bound Thread wait entry"
    );
    assert!(
        waits.unbind_thread(key).is_ok(),
        "Thread finalization must unbind after wait freeze/detach"
    );
}

pub unsafe fn process_mut(i: usize) -> &'static mut Process {
    &mut (&mut *PROCESSES.0.get())[i]
}

pub unsafe fn thread_frame_mut(i: usize) -> &'static mut TrapFrame {
    &mut (&mut *THREADS.0.get())[i].frame
}

pub fn state(i: usize) -> ProcessState {
    unsafe { (&*PROCESSES.0.get())[i].state }
}

/// 进程的 trap ABI class（D112 窗口分流源；创建时固定）。
pub fn process_abi(i: usize) -> ProcessAbi {
    unsafe { (&*PROCESSES.0.get())[i].abi }
}

pub fn is_alive(i: usize) -> bool {
    i < MAX_PROCS && state(i) == ProcessState::Live
}

pub fn name(i: usize) -> &'static str {
    PROC_NAMES[i]
}

pub fn current_thread() -> usize {
    unsafe { *CURRENT_THREAD.0.get() }
}

pub fn current_process() -> usize {
    thread_process(current_thread())
}

pub fn thread_process(thread: usize) -> usize {
    unsafe { (&*THREADS.0.get())[thread].process }
}

pub fn thread_state(thread: usize) -> ThreadState {
    unsafe { (&*THREADS.0.get())[thread].state }
}

pub fn initial_thread(process: usize) -> usize {
    unsafe { (&*PROCESSES.0.get())[process].initial_thread }
}

pub fn watcher(process: usize) -> u32 {
    unsafe { (&*PROCESSES.0.get())[process].watcher }
}

pub fn make_ready(thread: usize) {
    unsafe {
        let t = &mut (&mut *THREADS.0.get())[thread];
        // WaitingWaitCore 唤醒也经本提交点（expire_due 唯一 terminal 后）；
        // WaitingLegacyIpc 有专属 wake_legacy_ipc 路径。Reserved = D113
        // StartCommit 的 production reservation 槽（commit_thread_ready
        // 经本提交点挂入 ready queue）。
        debug_assert!(
            t.state == ThreadState::Running
                || t.state == ThreadState::Created
                || t.state == ThreadState::Reserved
                || t.state == ThreadState::WaitingWaitCore
        );
        t.state = ThreadState::Ready;
    }
}

/// formal wait 已 commit Waiting（调用方在同一 gate 内先经 WaitCore
/// `commit_wait` 取得 `Waiting`）。结果与 WaitId 只保存在 WaitCore 的
/// kernel-owned entry；唤醒路径写回该 Thread 自己的 TrapFrame。
pub fn wait_core_waiting(thread: usize) {
    unsafe {
        let t = &mut (&mut *THREADS.0.get())[thread];
        debug_assert!(t.state == ThreadState::Running);
        t.state = ThreadState::WaitingWaitCore;
    }
}

pub fn wait_legacy_ipc(thread: usize) {
    unsafe {
        let t = &mut (&mut *THREADS.0.get())[thread];
        debug_assert!(t.state == ThreadState::Running);
        t.state = ThreadState::WaitingLegacyIpc;
    }
}

pub fn wake_legacy_ipc(process: usize) -> Option<usize> {
    let thread = initial_thread(process);
    unsafe {
        let t = &mut (&mut *THREADS.0.get())[thread];
        if t.state != ThreadState::WaitingLegacyIpc {
            return None;
        }
        t.state = ThreadState::Ready;
    }
    Some(thread)
}

pub fn next_ready_thread(after: usize) -> Option<usize> {
    unsafe {
        for step in 1..=MAX_THREADS {
            let thread = (after + step) % MAX_THREADS;
            if (&*THREADS.0.get())[thread].state == ThreadState::Ready {
                return Some(thread);
            }
        }
    }
    None
}

/// 以一个提交点发布当前 Thread、TrapFrame、AddressSpace 与 kernel stack。
/// 调用方必须先把旧 Running Thread 转成 Ready/Waiting/Exited/Frozen。
pub fn switch_to_thread(thread: usize) {
    unsafe {
        let threads = &mut *THREADS.0.get();
        let target = &mut threads[thread];
        debug_assert!(target.state == ThreadState::Ready || target.state == ThreadState::Running);
        let process = target.process;
        debug_assert!(process < MAX_PROCS);
        debug_assert!((&*PROCESSES.0.get())[process].state == ProcessState::Live);
        target.state = ThreadState::Running;

        let stack_base = (&(*KERNEL_STACKS.0.get())[thread] as *const KernelStack) as usize;
        *CURRENT_THREAD.0.get() = thread;
        *CURRENT_CTX.0.get() = &target.frame as *const TrapFrame as usize;
        *CURRENT_ADDRESS_SPACE_SATP.0.get() = (&*PROCESSES.0.get())[process].address_space_satp;
        *CURRENT_KERNEL_STACK_TOP.0.get() = stack_base + KERNEL_STACK_BYTES;
    }
}

/// 创建进程（旧进程创建 trap 的实现面；分配策略在
/// MM 服务，D2）：找空闲槽 → 校验参数 → 构造独立 Sv39 根 → 映射目标 VA
/// 到镜像 guest physical address（2MiB 区块）→ 队列初始 4 槽 → 发布
/// initial Thread 为 Ready。
/// 成功返回新 pid；失败返回结构化 Error（槽耗尽 NoFreeSlot /
/// 参数非法 InvalidArg）。调用方（trap 分发）把结果写回 a0/a1。
///
/// D46（Task I）：镜像 guest physical address 可落在**共享包 cache 区**
/// （0x89000000..0x8A000000）
/// ——执行器映像由 QEMU loader 装配期装入 cache 区，本路径在运行期从 cache
/// 区创建进程 =「运行期从存储装载程序」首次打通。cache 区来源的映像以
/// **R|X** 映射（非 RWX）：G 阶段对 cache 区无 W（hivebase 只读共享），
/// R|X 使执行器对映像区的任何误写转 VU store page fault → F1b 单进程死亡
/// 转换（诊断可见），而非 G 阶段 guest-page fault 杀死整个内核 guest。
/// 迁移支架（openspec/changes/poc-to-target-cutover/milestones/closed-world-cutover.md C7 原子切换）：
/// 旧 trap 入口经本创建原语恒为 `LegacySyscall`；`ScriptOsNative` 进程由
/// formal 测试装载（不在生产 boot 路径）。二者共用同一条创建实现面，
/// 不复制第二条 Process/Thread 发布路径。
pub fn create_process(gpa: usize, size: usize, va: usize) -> Result<usize, shared::Error> {
    create_process_with_abi(gpa, size, va, ProcessAbi::LegacySyscall)
}

fn create_process_with_abi(
    gpa: usize,
    size: usize,
    va: usize,
    abi: ProcessAbi,
) -> Result<usize, shared::Error> {
    use shared::Error;
    // 校验（镜像区块分配/所有权表属 MM 服务，D2；此处只校验几何与边界）
    let in_kernel_region = gpa % crate::mmu::MEGAPAGE == 0
        && gpa >= crate::mmu::IMG_HPA_MIN
        && gpa + crate::mmu::MEGAPAGE <= crate::mmu::KERNEL_VBASE + crate::mmu::KERNEL_VSIZE;
    let in_cache_region = gpa % crate::mmu::MEGAPAGE == 0
        && gpa >= crate::mmu::CACHE_VBASE
        && gpa + crate::mmu::MEGAPAGE <= crate::mmu::CACHE_VBASE + crate::mmu::CACHE_VSIZE;
    let in_service_image = gpa == crate::mmu::MM_IMAGE_GPA || gpa == crate::mmu::IP_IMAGE_GPA;
    if !in_kernel_region && !in_cache_region && !in_service_image {
        putstr("[sos-kernel] process_create: image guest physical address ");
        puthex(gpa);
        putstr(" = InvalidArg (2MiB-aligned, inside image, workspace, or package cache region)\n");
        return Err(Error::InvalidArg);
    }
    if size == 0 || size > crate::mmu::MEGAPAGE {
        putstr("[sos-kernel] process_create: size ");
        putdec(size);
        putstr(" = InvalidArg (must be 0 < size <= 2MiB block)\n");
        return Err(Error::InvalidArg);
    }
    if va % crate::mmu::MEGAPAGE != 0 || va < crate::mmu::USER_VBASE || va >= crate::mmu::USER_VEND
    {
        putstr("[sos-kernel] process_create: VA ");
        puthex(va);
        putstr(" = InvalidArg (2MiB-aligned user VA in 0x40000000..0x80000000)\n");
        return Err(Error::InvalidArg);
    }
    // Process 与 Thread 分别找空闲槽；两者都找到以前不发布任何状态。
    let slot = {
        // SAFETY：单 hart 顺序执行。
        let processes = unsafe { &*PROCESSES.0.get() };
        match processes
            .iter()
            .position(|p| p.state == ProcessState::Vacant)
        {
            Some(i) => i,
            None => {
                putstr("[sos-kernel] process_create: process table full = NoFreeSlot\n");
                return Err(Error::NoFreeSlot);
            }
        }
    };
    let thread_slot = {
        let threads = unsafe { &*THREADS.0.get() };
        match threads.iter().position(|t| t.state == ThreadState::Vacant) {
            Some(i) => i,
            None => {
                putstr("[sos-kernel] process_create: thread table full = NoFreeSlot\n");
                return Err(Error::NoFreeSlot);
            }
        }
    };

    // 构造独立 Sv39 根（先建根，再发布 Process/Thread）。
    crate::mmu::init_proc_root(slot);
    unsafe {
        let processes = &mut *PROCESSES.0.get();
        let threads = &mut *THREADS.0.get();
        let process_generation = next_generation(processes[slot].generation);
        let thread_generation = next_generation(threads[thread_slot].generation);

        let mut newslots = [usize::MAX; MAX_QUEUE_CAP];
        if !pool_alloc(IPC_QUEUE_INIT_CAP, &mut newslots) {
            putstr("[sos-kernel] PANIC: IPC pool exhausted at process-create time, halting\n");
            crate::console::halt();
        }

        let p = &mut processes[slot];
        *p = Process::vacant();
        p.state = ProcessState::Live;
        p.address_space_satp = crate::mmu::proc_satp(slot);
        p.abi = abi;
        p.initial_thread = thread_slot;
        p.live_threads = 1;
        p.generation = process_generation;
        for k in 0..IPC_QUEUE_INIT_CAP {
            p.queue.slots[k] = newslots[k];
        }
        p.queue.cap = IPC_QUEUE_INIT_CAP;

        let t = &mut threads[thread_slot];
        *t = Thread::vacant();
        t.state = ThreadState::Created;
        t.process = slot;
        t.generation = thread_generation;
        t.execution_class = ExecutionClass::NativeRv64Integer;
        t.frame.sepc = va;
        // Thread 对调度器可见以前，exact generation 必须先绑定唯一 WaitEntry。
        // 当前 production core 没有 source，因而这里只提交 lifecycle ownership；
        // 后续 wait_control 仍复用同一个 entry，不得另建旁路。
        bind_thread_wait(thread_slot, thread_generation);
        // 当前 POC create 没有独立 Prepared/StartCommit；把唯一初始 Thread
        // 从 Created 发布到 Ready 是同一函数内的迁移支架。
        t.state = ThreadState::Ready;
    }
    // 用户区首区块：目标 VA -> 镜像 guest physical address（U=1）。
    let perm = if in_cache_region { 0x5 } else { 0x7 };
    let err = crate::mmu::map_block(slot, va, gpa, perm);
    if err != Error::Success {
        putstr("[sos-kernel] PANIC: map_block failed during process_create, halting\n");
        crate::console::halt();
    }
    if in_cache_region {
        // D46（Task I）运行期装载证据：源 = 共享包 cache 区。
        // Task K（NORMAL）：process_create 成功行 = 噪音类，源头抑制；
        // 错误行（上方 InvalidArg/NoFreeSlot）保持可见。
        if !crate::mmu::mode_normal() {
            putstr("[sos-kernel] process_create: pid ");
            putdec(slot);
            putstr(" (");
            putstr(name(slot));
            putstr(") <- package cache region 0x89000000, image ");
            puthex(gpa);
            putstr(" (size ");
            putdec(size);
            putstr(") -> VA ");
            puthex(va);
            putstr(", perm R|X (G-stage read-only), root satp ");
            puthex(crate::mmu::proc_satp(slot));
            putstr(" — D46 runtime load from shared package cache\n");
        }
    } else {
        if !crate::mmu::mode_normal() {
            putstr("[sos-kernel] process_create: pid ");
            putdec(slot);
            putstr(" (");
            putstr(name(slot));
            putstr("), image ");
            puthex(gpa);
            putstr(" (size ");
            putdec(size);
            putstr(") -> VA ");
            puthex(va);
            putstr(", root satp ");
            puthex(crate::mmu::proc_satp(slot));
            putstr(" (new per-process Sv39 root)\n");
        }
    }
    Ok(slot)
}

/// 死亡观察注册/清除（旧 watch trap 实现面，F1b D43 + 用户裁决 2026-08-14
/// 「批准时撤销 watch」）：a0 = 被观察 pid、a1 = op（0 注册 / 1 清除）、
/// watcher = 调用者自身。注册：记录到被观察进程的 watcher 槽（每进程一个；
/// 重复注册覆盖）。清除：现有 watcher == 调用者 → 清空（协议退出批准路径，
/// 死亡转换不再投递）；现有 watcher 为无 → 幂等 Success（无观察关系可撤销，
/// pm 对内核 boot 创建的 MM/IP 批准退出时走此路径）；第三方 watcher →
/// InvalidArg 结构化拒绝。内核只报告事实，不承载依赖/服务语义（生命周期
/// 策略在 pm 用户态）。返回结构化 Error（InvalidPid = pid 越界或已退出；
/// InvalidArg = op 非 0/1 或第三方 watcher 清除）。
pub fn watch(pid: usize, op: usize, watcher: usize) -> shared::Error {
    if op != shared::WATCH_OP_REGISTER as usize && op != shared::WATCH_OP_CLEAR as usize {
        putstr("[sos-kernel] watch: pid ");
        putdec(pid);
        putstr(", op ");
        putdec(op);
        putstr(" = InvalidArg (op must be 0 register / 1 clear)\n");
        return shared::Error::InvalidArg;
    }
    if pid >= MAX_PROCS || state(pid) != ProcessState::Live {
        putstr("[sos-kernel] watch: pid ");
        putdec(pid);
        putstr(" = InvalidPid (no such live process)\n");
        return shared::Error::InvalidPid;
    }
    // SAFETY：单 hart 顺序执行。
    let holder = unsafe { (&*PROCESSES.0.get())[pid].watcher };
    if op == shared::WATCH_OP_REGISTER as usize {
        unsafe { (&mut *PROCESSES.0.get())[pid].watcher = watcher as u32 };
        // Task K（NORMAL）：watch 注册成功行 = 常规行，源头抑制；
        // 错误行（上方 InvalidArg/InvalidPid）保持可见。
        if !crate::mmu::mode_normal() {
            putstr("[sos-kernel] watch: pid ");
            putdec(pid);
            putstr(" (");
            putstr(name(pid));
            putstr(") watcher = ");
            putdec(watcher);
            putstr(" (");
            putstr(name(watcher));
            putstr(")\n");
        }
        return shared::Error::Success;
    }
    // op = 清除
    if holder == WATCHER_NONE {
        if !crate::mmu::mode_normal() {
            putstr("[sos-kernel] watch clear: pid ");
            putdec(pid);
            putstr(" (");
            putstr(name(pid));
            putstr(") — no watcher held (no-op)\n");
        }
        return shared::Error::Success;
    }
    if holder as usize == watcher {
        unsafe { (&mut *PROCESSES.0.get())[pid].watcher = WATCHER_NONE };
        if !crate::mmu::mode_normal() {
            putstr("[sos-kernel] watch clear: pid ");
            putdec(pid);
            putstr(" (");
            putstr(name(pid));
            putstr(") by watcher ");
            putdec(watcher);
            putstr(" (");
            putstr(name(watcher));
            putstr(") — watcher cleared\n");
        }
        return shared::Error::Success;
    }
    putstr("[sos-kernel] watch clear: pid ");
    putdec(pid);
    putstr(" (");
    putstr(name(pid));
    putstr(") refused — holder ");
    putdec(holder as usize);
    putstr(" (");
    putstr(name(holder as usize));
    putstr(") != caller ");
    putdec(watcher);
    putstr(" (");
    putstr(name(watcher));
    putstr(") = InvalidArg\n");
    shared::Error::InvalidArg
}

/// 退出进程（旧退出 trap 实现面）：队列槽归还内核池、销毁独立
/// Sv39 根、Thread/Process 槽 finalization 为 Vacant（可复用）或 Retired
///（generation 已用尽）。调用方负责调度切换与 D1 终局编排。
///
/// 关键不变量：本函数在「被退出进程自己的根」下运行（trap 内 satp =
/// 当前进程根），**必须先切回内核自身根再销毁**——否则清零根表后内核
/// 代码随之失去映射，陷入自陷死循环。切换后由 resume_proc 按下一进程
/// 的 CURRENT_ADDRESS_SPACE_SATP 投影恢复。
pub fn exit_process(pid: usize) {
    // 切回内核自身根（内核区恒等；root[1]=0，无用户区——内核上下文合法）。
    crate::csr::write_satp(crate::mmu::satp_value());
    // Keep the compiler memory clobber so teardown cannot move before this root switch fence.
    unsafe {
        core::arch::asm!("sfence.vma", options(nostack, preserves_flags));
    }
    // 迁移期仍由旧 exit 路径立刻 finalization；但提交顺序已经固定为：
    // freeze 所有 Thread → 撤销 Process 资源 → ThreadExited/finalize →
    // Process Vacant/Retired。当前单 hart 且 trap handler 全程 SIE=0，这一段
    // 不可被调度观察到半状态；completion 保留与 D90 receipts 由 LIFE-1 接管。
    unsafe {
        let processes = &mut *PROCESSES.0.get();
        let threads = &mut *THREADS.0.get();
        let p = &mut processes[pid];
        for (thread, t) in threads.iter_mut().enumerate() {
            if t.process == pid && t.state != ThreadState::Vacant {
                t.state = ThreadState::FrozenForProcessExit;
                // 与 Thread state freeze 位于同一个 lifecycle gate：先让 formal
                // wait 赢得/观察 terminal 并 detach，再允许任何 object teardown。
                freeze_and_unbind_thread_wait(thread, t.generation);
            }
        }
        // 旧 create 尚未安装任何 formal handle。非空表不能在这里被静默丢弃：
        // Reply/Invocation/Borrowed mapping 等对象必须先执行各自的 kernel-side
        // release hook 并进入 D90 attachment snapshot。AUTH-1/LIFE-1 接通该
        // object lifecycle 前，任何把 formal handle 偷接到旧退出路径的改动都
        // 必须 fail-fast，而不是制造看似成功的引用泄漏。
        assert!(
            p.handles.is_quiescent(),
            "legacy process exit cannot finalize a non-empty formal handle table"
        );
        // 空表随后随 Process::vacant 一次替换；非空表必须先由 D90 通过
        // HandleTable::close_all + ObjectAccess release hooks 收口，旧路径没有
        // object arena gate，不能在这里伪造一个空 hook。
        pool_free_queue(&p.queue);
        crate::mmu::teardown_proc_root(pid);
        for t in threads.iter_mut() {
            if t.process == pid && t.state == ThreadState::FrozenForProcessExit {
                t.state = ThreadState::ThreadExited;
                let generation = t.generation;
                *t = Thread::vacant();
                t.generation = generation;
                if generation == u32::MAX {
                    t.state = ThreadState::Retired;
                }
            }
        }
        let generation = p.generation;
        *p = Process::vacant();
        p.generation = generation;
        if generation == u32::MAX {
            p.state = ProcessState::Retired;
        }
    }
    // 三模式 debug 分级（2026-08-17）：process_exit 成功行 = 协议退出转换
    // 噪音——'D'（interactive-debug）保留为命令执行证据行、'N'（纯净
    // NORMAL）静默；VERIFY 逐字不变（mode_clean() 恒 false）。退出事实经
    // SRST 行与错误路径可见，无静默失败。
    if !crate::mmu::mode_clean() {
        putstr("[sos-kernel] process_exit: pid ");
        putdec(pid);
        putstr(" (");
        putstr(name(pid));
        putstr(") freed: queue slots returned to pool (");
        putdec(pool_free_total());
        putstr(" free), root torn down\n");
    }
}
