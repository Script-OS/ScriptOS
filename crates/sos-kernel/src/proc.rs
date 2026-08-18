//! 进程表、上下文切换与 IPC 队列（D1：8 槽动态进程表 + 弹性 IPC 队列）。
//!
//! ProcessContext 布局契约：entry.S 按字节偏移访问 regs/sepc/satp
//! （regs @ 0..256、sepc @ 0x100、satp @ 0x108），offset_of! 静态断言守护。
//! state/queue 字段位于 asm 不访问的尾部（offset >= 0x110）。
//!
//! D1 演进（D33/E5/E6）：
//! - 进程表 8 槽（Task C 为固定 2）：slot 0=P1、1=service-pm（well-known
//!   pid 1=进程管理）、2=P2、3=P3（被 PM 经 process_create 创建），4-7 空闲；
//!   空闲槽以 state=Exited 标记，process_create 复用。
//! - 每进程独立 Sv39 根（satp 互异）由 mmu.rs 管理，本模块在创建/退出时
//!   调用根构造/销毁。
//! - IPC 队列弹性扩容（E6 的前置语义，D33）：每进程队列初始容量 4，占满时
//!   从内核 IPC 池翻倍扩容（4→8→16→32，上限 MAX_QUEUE_CAP）；池耗尽 → 调用方
//!   返回 QueueFull（E6 的「耗尽回收重试 + 归因初始调用者」是 D2 验证面，
//!   本步只保留语义入口）。池总量与核算见 IPC_POOL_TOTAL（E2b 扩容至 64）。

use core::cell::UnsafeCell;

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

/// 进程运行状态（调度语义：Blocked 不参与时间片轮转；Exited 为空闲槽）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ProcState {
    Running = 0,
    Blocked = 1,
    /// 空闲槽 / 已退出（D1）：不参与调度，可被 process_create 复用。
    Exited = 2,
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

/// 进程上下文（含 satp：D1 起每进程独立 Sv39 根，值互异）。
#[derive(Clone, Copy)]
#[repr(C)]
pub struct ProcessContext {
    pub regs: [usize; 32],
    pub sepc: usize,
    pub satp: usize,
    /// 运行状态（Running/Blocked/Exited）。
    pub state: ProcState,
    /// IPC 消息队列（弹性，D1）。
    pub queue: MessageQueue,
    /// F1b（D43）死亡观察者：本进程死亡转换时内核向 watcher 投递死亡记录；
    /// [`WATCHER_NONE`] = 无。每进程一个 watcher 槽；槽复位（进程死亡/创建）
    /// 时随 [`ProcessContext::new`] 清空——死亡记录 exactly-once 的基座。
    /// 局限（单 watcher 字段设计，多 watcher/审计归因归 Task G）：watcher
    /// 进程自身死亡后其槽被复用，指向它的旧 watcher 字段会把记录投给新占
    /// 用者——本场景 pm 常驻且是唯一 watcher，不可达；投递前仍按存活校验兜底。
    pub watcher: u32,
}

/// 无观察者哨兵（watcher 字段初值）。
pub const WATCHER_NONE: u32 = u32::MAX;

const _: () = {
    assert!(core::mem::offset_of!(ProcessContext, regs) == 0);
    assert!(core::mem::offset_of!(ProcessContext, sepc) == 256);
    assert!(core::mem::offset_of!(ProcessContext, satp) == 264);
    // state/queue 必须在 asm 不访问的尾部（>= 0x110）
    assert!(core::mem::offset_of!(ProcessContext, state) >= 0x110);
    assert!(core::mem::offset_of!(ProcessContext, queue) >= 0x110);
    assert!(core::mem::offset_of!(ProcessContext, watcher) >= 0x110);
};

impl ProcessContext {
    pub const fn new() -> Self {
        Self {
            regs: [0; 32],
            sepc: 0,
            satp: 0,
            state: ProcState::Exited,
            queue: MessageQueue::new(),
            watcher: WATCHER_NONE,
        }
    }
}

/// 进程表容量（D1：8 槽；Task C 为固定 2。F1 D44：8 → 12——slot 0–7
/// 身份不变（P1/PM/MM/IP/P2/P3/store/client），slot 8 = service-assembler
/// （D36 well-known pid 8），9-11 空闲备用。每进程独立 Sv39 根表
/// （mmu.rs ProcRoots/ProcMidsUser）随本常量自动扩为 12 组。
/// **Task H（D16/R7，架构师裁决 2026-08-15）：12 → 13**——slot 12 =
/// service-net（well-known pid 12；H 场景以 8 填充进程占 slot
/// 2/5/6/7/8/9/10/11 后创建，确定性落入本槽；池数学见 service_pm
/// h_scenario 头注释——峰值 80 ≤ 88，R7 独立复核通过）。根表数组
/// （ProcRoots/ProcMidsUser）随本常量自动扩为 13 组。
/// **Task FS-1（D51/D52，架构师已授权）：13 → 14**——slot 13 =
/// service-vfs（well-known pid 13；IPC 池 88 不扩——FS-1 行级核算：
/// NORMAL 峰值 56/88（6 填充 + vfs + blk）；VERIFY 的 vfs 在 shell 退出后
/// 创建/退出（峰值 76/88），J4 相位峰值维持 88/88 逐字不回归——vfs 不与
/// J4 的填充/shell/blk 共存）。根表数组随本常量自动扩为 14 组。
pub const MAX_PROCS: usize = 14;

/// 单 hart 内核全局：进程表与当前 ctx 指针；`UnsafeCell` 包装承载
/// 运行期写入（`static` 要求 `Sync`，而 `UnsafeCell` 本身 `!Sync`）。
struct Procs(UnsafeCell<[ProcessContext; MAX_PROCS]>);
/// SAFETY：非 pub、单 hart 顺序执行（无多核、无并发路径）；
/// trap 入口/切换均在单一执行流内发生。
unsafe impl Sync for Procs {}

static PROCS: Procs = Procs(UnsafeCell::new([ProcessContext::new(); MAX_PROCS]));

/// 当前进程 ctx 指针（entry.S 按符号读写；Rust 侧经 .0.get() 访问）。
pub struct CurrentCtx(UnsafeCell<usize>);
/// SAFETY：同 Procs —— 单 hart 顺序执行。
unsafe impl Sync for CurrentCtx {}

#[no_mangle]
#[used]
pub static CURRENT_CTX: CurrentCtx = CurrentCtx(UnsafeCell::new(0));

/// 进程表初始化：全部槽 Exited、队列未分配（cap=0）。
pub fn init() {
    // SAFETY：启动期单线程写入。
    unsafe {
        for p in (&mut *PROCS.0.get()).iter_mut() {
            *p = ProcessContext::new();
        }
    }
}

/// 取进程上下文（可变）。
pub unsafe fn proc_ctx_mut(i: usize) -> &'static mut ProcessContext {
    // SAFETY：调用方保证无重叠借用（单 hart 顺序模型）。
    &mut (&mut *PROCS.0.get())[i]
}

/// 进程状态（mmu/diag/调度用）。
pub fn state(i: usize) -> ProcState {
    // SAFETY：单 hart 顺序执行。
    unsafe { (&*PROCS.0.get())[i].state }
}

/// 槽是否存活（非 Exited）。
pub fn is_alive(i: usize) -> bool {
    i < MAX_PROCS && state(i) != ProcState::Exited
}

/// 槽位诊断名（证据行用）。
pub fn name(i: usize) -> &'static str {
    PROC_NAMES[i]
}

/// 当前进程 ctx 指针（Rust 侧）。
pub fn current_ctx_ptr() -> usize {
    // SAFETY：单 hart 顺序执行。
    unsafe { *CURRENT_CTX.0.get() }
}

/// 切换当前进程（写 CURRENT_CTX；下一次 trap 返回按新 ctx 恢复）。
pub fn switch_to(i: usize) {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        *CURRENT_CTX.0.get() = &(&*PROCS.0.get())[i] as *const ProcessContext as usize;
    }
}

/// 创建进程（内核原语，SYSCALL_PROCESS_CREATE 的实现面；分配策略在
/// MM 服务，D2）：找空闲槽 → 校验参数 → 构造独立 Sv39 根 → 映射目标 VA
/// 到镜像 HPA（2MiB 区块）→ 队列初始 4 槽 → 置 Running。
/// 成功返回新 pid；失败返回结构化 Error（槽耗尽 NoFreeSlot /
/// 参数非法 InvalidArg）。调用方（trap 分发）把结果写回 a0/a1。
///
/// D46（Task I）：镜像 HPA 可落在**共享包 cache 区**（0x89000000..0x8A000000）
/// ——执行器映像由 QEMU loader 装配期装入 cache 区，本路径在运行期从 cache
/// 区创建进程 =「运行期从存储装载程序」首次打通。cache 区来源的映像以
/// **R|X** 映射（非 RWX）：G 阶段对 cache 区无 W（hivebase 只读共享），
/// R|X 使执行器对映像区的任何误写转 VU store page fault → F1b 单进程死亡
/// 转换（诊断可见），而非 G 阶段 guest-page fault 杀死整个内核 guest。
pub fn create_process(hpa: usize, size: usize, va: usize) -> Result<usize, shared::Error> {
    use shared::Error;
    // 校验（镜像区块分配/所有权表属 MM 服务，D2；此处只校验几何与边界）
    let in_kernel_region = hpa % crate::mmu::MEGAPAGE == 0
        && hpa >= crate::mmu::IMG_HPA_MIN
        && hpa + crate::mmu::MEGAPAGE <= crate::mmu::KERNEL_VBASE + crate::mmu::KERNEL_VSIZE;
    let in_cache_region = hpa % crate::mmu::MEGAPAGE == 0
        && hpa >= crate::mmu::CACHE_VBASE
        && hpa + crate::mmu::MEGAPAGE <= crate::mmu::CACHE_VBASE + crate::mmu::CACHE_VSIZE;
    if !in_kernel_region && !in_cache_region {
        putstr("[sos-kernel] process_create: image HPA ");
        puthex(hpa);
        putstr(" = InvalidArg (2MiB-aligned, inside kernel guest region or package cache region)\n");
        return Err(Error::InvalidArg);
    }
    if size == 0 || size > crate::mmu::MEGAPAGE {
        putstr("[sos-kernel] process_create: size ");
        putdec(size);
        putstr(" = InvalidArg (must be 0 < size <= 2MiB block)\n");
        return Err(Error::InvalidArg);
    }
    if va % crate::mmu::MEGAPAGE != 0 || va < crate::mmu::USER_VBASE || va >= crate::mmu::USER_VEND {
        putstr("[sos-kernel] process_create: VA ");
        puthex(va);
        putstr(" = InvalidArg (2MiB-aligned user VA in 0x40000000..0x80000000)\n");
        return Err(Error::InvalidArg);
    }
    // 找空闲槽
    let slot = {
        // SAFETY：单 hart 顺序执行。
        let procs = unsafe { &mut *PROCS.0.get() };
        match procs.iter().position(|p| p.state == ProcState::Exited) {
            Some(i) => i,
            None => {
                putstr("[sos-kernel] process_create: process table full = NoFreeSlot\n");
                return Err(Error::NoFreeSlot);
            }
        }
    };
    // 构造独立 Sv39 根（先建根，再置进程状态——map_block 要求槽已存活）
    crate::mmu::init_proc_root(slot);
    // SAFETY：单 hart 顺序执行；slot 独占借用（空闲槽无其它引用）。
    unsafe {
        let p = &mut (&mut *PROCS.0.get())[slot];
        *p = ProcessContext::new();
        p.state = ProcState::Running;
        p.sepc = va;
        p.satp = crate::mmu::proc_satp(slot);
        // 队列初始 4 槽（内核 IPC 池；池耗尽 = 系统资源耗尽，启动期不可达）
        let mut newslots = [usize::MAX; MAX_QUEUE_CAP];
        if !pool_alloc(IPC_QUEUE_INIT_CAP, &mut newslots) {
            putstr("[sos-kernel] PANIC: IPC pool exhausted at process-create time, halting\n");
            crate::console::halt();
        }
        for k in 0..IPC_QUEUE_INIT_CAP {
            p.queue.slots[k] = newslots[k];
        }
        p.queue.cap = IPC_QUEUE_INIT_CAP;
    }
    // 用户区首区块：目标 VA -> 镜像 HPA（U=1）。cache 区来源 = R|X
    // （D46 安全理由见函数头注释）；内核 guest 区域来源 = RWX（既有语义）。
    // 参数已校验 + 槽已置 Running，此调用不会失败；失败路径仅防御性保留。
    let perm = if in_cache_region { 0x5 } else { 0x7 };
    let err = crate::mmu::map_block(slot, va, hpa, perm);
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
            puthex(hpa);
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
            puthex(hpa);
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

/// 死亡观察注册/清除（SYSCALL_WATCH 实现面，F1b D43 + 用户裁决 2026-08-14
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
    if pid >= MAX_PROCS || state(pid) == ProcState::Exited {
        putstr("[sos-kernel] watch: pid ");
        putdec(pid);
        putstr(" = InvalidPid (no such live process)\n");
        return shared::Error::InvalidPid;
    }
    // SAFETY：单 hart 顺序执行。
    let holder = unsafe { (&*PROCS.0.get())[pid].watcher };
    if op == shared::WATCH_OP_REGISTER as usize {
        unsafe { (&mut *PROCS.0.get())[pid].watcher = watcher as u32 };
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
        unsafe { (&mut *PROCS.0.get())[pid].watcher = WATCHER_NONE };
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

/// 退出进程（SYSCALL_PROCESS_EXIT 实现面）：队列槽归还内核池、销毁独立
/// Sv39 根、槽置 Exited（可复用）。调用方负责调度切换与 D1 终局编排。
///
/// 关键不变量：本函数在「被退出进程自己的根」下运行（trap 内 satp =
/// 当前进程根），**必须先切回内核自身根再销毁**——否则清零根表后内核
/// 代码随之失去映射，陷入自陷死循环。切换后由 resume_proc 按下一进程
/// 的 ctx->satp 恢复。
pub fn exit_process(pid: usize) {
    // 切回内核自身根（内核区恒等；root[1]=0，无用户区——内核上下文合法）。
    crate::csr::write_satp(crate::mmu::satp_value());
    unsafe {
        core::arch::asm!("sfence.vma", options(nomem, nostack, preserves_flags));
    }
    // SAFETY：单 hart 顺序执行；pid 为当前（或已在运行中的）进程。
    unsafe {
        let p = &mut (&mut *PROCS.0.get())[pid];
        pool_free_queue(&p.queue);
        crate::mmu::teardown_proc_root(pid);
        *p = ProcessContext::new();
        // state 已为 Exited；显式保持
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

/// 时间片轮转：找当前进程之后的第一个 Running 进程（Blocked 被跳过、
/// 不占时间片；Exited 为空闲槽）。若没有任何 Running 进程（全部
/// Blocked/Exited = 调度死锁，属内核语义错误）返回 None，调用方打印
/// 诊断停机。
pub fn next_running(cur: usize) -> Option<usize> {
    unsafe {
        for step in 1..=MAX_PROCS {
            let p = (cur + step) % MAX_PROCS;
            if (&*PROCS.0.get())[p].state == ProcState::Running {
                return Some(p);
            }
        }
    }
    None
}
