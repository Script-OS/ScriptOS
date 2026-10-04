//! Task W1：workspace id 空间 + 动态 guest 操作（list/status/create/destroy/
//! restart；syscall 12 → 内核 VS ecall a7=0x57533132 转发 HS 的分发面）。
//!
//! **ws id 空间**（用户可见；与 guest 表句柄分离）：
//! - ws 0 = kernel guest A（固定注册，scenario 建 kernel fixture 后注册）；
//! - ws 1 = B 的保留槽（VERIFY 注册 B2 探针；NORMAL 可暂时留空）；
//! - ws 2..7 = 动态 guest（first-fit 分配/回收；上限 = MAX_GUESTS=8）。
//! 句柄（guest 表槽下标）经本表映射；**轮转循环以本表为动态 guest 集**
//! （kernel + B2 + 动态——F2 的固定次序 A↔B2 扩为动态集，见 lib.rs
//! `run_rotation`）。
//!
//! 生命周期语义（D28 职责在 HiveBase，内核只转发）：
//! - create = 区域分配器（0x84000000..0x8FE00000，B2 的分配器）取空闲
//!   2MiB 区块 + 页表池组 + guest 槽 + 恒等映射 + **共享 cache 区 R|X
//!   追加映射（与 B2 同款的 G 阶段装配面；探针本身不再读模式字节——
//!   W2-FIX 起恒 spin，见 guest_w.S 头注释）** + memcpy ws 探针
//!   （guest_w.S，恒等映射 PC-relative，entry = region_start）+
//!   注册进 ws 表（轮转集）——复用 B2 的 lifecycle::create 原语，
//!   零新分配路径；
//! - destroy = **真实回收**（区域归还分配器、页表组归还池、槽释放、
//!   ws id 释放）。固定 NORMAL fixture 中，destroy 后立即 create 观察到
//!   同 HPA；这依赖该 fixture 的空闲槽/记录布局，不是通用保证；
//! - restart = 目标在位时先 destroy，再调用通用 ws_create；目标不在位时
//!   直接调用 ws_create。数字 ws id 与 HPA 各自 first-fit，回复的是 create
//!   实际分配的 new_id。低位空洞可使新 id/HPA 改变；同 id/同 HPA 仅为
//!   固定 fixture 观察。目标销毁后 create 若资源耗尽会返回 NoSpace，且
//!   不恢复已销毁目标。
//!
//! **W2-FIX（2026-08-17，用户实测缺陷修复）**：
//! - 探针恒 spin（guest_w.S 模式门控自杀移除）——`ws create` 后 guest
//!   保持 Running（status 可见）；switch 目标校验负责拒绝「把非交互
//!   探针设为前台」（前台死 guest = 交互冻结的根因）。
//! - **交互标志**：per-ws-id 静态位（INTERACTIVE）——内核装配域 guest
//!   （ws 0 kernel A、NORMAL ws 1 = B workspace 内核、VERIFY ws 2 =
//!   SRST 收口相位的 WB 内核）在注册处显式 mark；动态探针（ws 2..7）
//!   与 F2 探针（VERIFY ws 1）不 mark = 非交互。release() 清除——防止
//!   destroy 内核 guest 后同 ws id 复用的探针继承交互位。
//! - **ws_switch 三重校验**：(a) 在册、(b) Ready 或 Running{hart}（对外
//!   仍报 Running）、(c) 交互——任一不满足 → InvalidArg + HS 结构化诊断行
//!   + **前台不变**。
//! - **self 诊断行与 B 创建的一次性门控**：NORMAL 下 shell 的空闲段
//!   周期性重查 op 6（前台跳变检测，service_shell.rs）——诊断行
//!   per-ws-id 首次打印后静默（既有判定锚点全锚定首次调用）；A 的
//!   B workspace 创建只由 A 的**首次** op 6 触发（无门控时 `ws destroy
//!   1` 后 B 会被周期性查询静默复活）。
//!
//! **固定 NORMAL fixture 的 first-fit 布局**（alloc.rs init；W2 更新）：
//! 记录 0 = 0x84000000..0x85000000（B2 的 C/D 区，D 未销毁 → in-use）、
//! 记录 7 = 0x8E200000..0x8F600000（20MiB 自由——W2 的 B-ramdisk
//! （0x8C000000..0x8E000000）与 B-clone（0x8E000000..0x8E200000）in-use
//! 预留把自由区起点自 W1 时代的 0x8C000000 迁至 0x8E200000）——ws create
//! 末端 8MiB 预留 A/B 的 MM/IP 镜像；ws create 2MiB 命中记录 7
//! （start 0x8E200000），余量 18MiB 拆入新记录槽（数组
//! 后部）；在这个无低位空洞的布局中，destroy 后 create 的区域 first-fit
//! 观察到 HPA 0x8E200000。区域释放会 coalesce，别的空闲记录或低位空洞会
//! 改变下一次 first-fit；因此该地址只解释固定 fixture 的判定锚点，不能
//! 推广为所有 destroy/create 或 restart 的地址保证。restart 还会独立扫描
//! 动态 ws id 2..7，回复实际新 id；两次扫描都没有预留原 id/区域。
//!
//! destroy 语义扩展（对 B2 的 lifecycle::destroy）：ws destroy 允许
//! Running guest——先把状态置 Dead（= 终止 + 回收）。安全依据：ws ops
//! 只在**活动 guest**（当前 trap 中的 guest）的执行流内被处理，目标 guest
//! 必非活动 guest；活动 guest 不可销毁由 id 0 拒绝 + 纵深防御指针比较
//! 双重覆盖。轮转集内 Dead/Done guest 天然跳过（!is_live）。
//!
//! 并发说明：全部操作在 HS trap 上下文执行（单 hart 顺序模型），与
//! lifecycle/alloc 相同的 UnsafeCell 承载 + `unsafe impl Sync` 论证。
//! S0 R1：本模块全部可变全局 = (c) hart0 独占（R9/R10：ws 表/前台/交互
//! 位不随形态转移；S2 执行 hart 经 RPC）。禁止新增「全局可变 + 单 hart
//! 论证」第四形态。

use core::cell::UnsafeCell;

use crate::console::{putdec, puthex, putstr};
use crate::context::{current_guest_ptr, GuestState};
use shared::device_gateway::WorkspaceResourceIdentity;

// 探针镜像（context.rs global_asm 嵌入的独立 section；create 时 memcpy）。
extern "C" {
    static guest_w_start: u8;
    static guest_w_end: u8;
}

/// ws id 空间容量（= guest 表容量 MAX_GUESTS=8；ws 0/1 固定占用）。
pub const WS_MAX: usize = crate::lifecycle::MAX_GUESTS;

/// 动态 guest 区域大小（2MiB = 区域分配粒度；探针 < 1KiB）。
pub const WS_REGION_SIZE: usize = 2 * 1024 * 1024;

/// shared::Error 数值（hivebase 无 shared 依赖——契约面见 crates/shared/
/// src/lib.rs 的 `Error` 枚举，两处数值必须一致；只追加新码）。
const ERR_SUCCESS: usize = 0; // Error::Success
const ERR_INVALID_ARG: usize = 4; // Error::InvalidArg
const ERR_NOSPACE: usize = 9; // Error::NoSpace（Task W1 追加）

/// workspace op 编号（shared WS_OP_* 同值；两处必须一致）。
const WS_OP_LIST: usize = 0;
const WS_OP_STATUS: usize = 1;
const WS_OP_CREATE: usize = 2;
const WS_OP_DESTROY: usize = 3;
const WS_OP_RESTART: usize = 4;
/// W2：控制台前台切换（`ws switch <n>`——前台 guest 独占控制台输入）。
const WS_OP_SWITCH: usize = 5;
/// W2：自身 ws id + 是否前台查询（shell 提示符 [A]/[B] 的身份来源；B
/// workspace 的首次调用 = B 静默 boot 完成的信号，VERIFY SRST 收口相位用）。
const WS_OP_SELF: usize = 6;
/// MEM-1：把动态 guest 的 HPA 区域向高地址扩 `reserved` 个 2MiB。
const WS_OP_GROW: usize = 7;
/// MEM-5：查询 region 大小（字节）。
const WS_OP_QUOTA: usize = 8;
/// MEM-6：从高地址收回 `reserved` 个 2MiB。
const WS_OP_SHRINK: usize = 9;

/// W2：控制台前台 ws id（默认 0 = kernel guest A）。getchar 转发只向前台
/// guest 的内核交付真实字符；后台 guest 的 getchar 一律 NoData（-1）。
/// 输出（putchar）不受前台限制——仅输入路由。
static FOREGROUND: Foreground = Foreground(UnsafeCell::new(0));

/// B workspace 静默 boot 完成信号（B 的 shell 首次 op 6 identity 查询置位；
/// VERIFY 的 SRST 收口相位以之为「B 已 boot」的确定性信号——比固定轮转
/// 计数更稳、可证伪）。NORMAL 下同样置位（无消费方，无害）。
static B_READY: BReady = BReady(UnsafeCell::new(false));

/// 动态 guest 诊断名池（ws id 2..7 → 下标 id-2）。
const WS_NAMES: [&str; 6] = ["W2", "W3", "W4", "W5", "W6", "W7"];

/// 未用哨兵（usize::MAX；句柄空间 0..8 永不取此值）。
const WS_FREE: usize = usize::MAX;

#[derive(Clone, Copy)]
struct WsSlot {
    /// guest 表句柄（WS_FREE = 未用）。
    handle: usize,
    /// 资源身份代际；0 表示耗尽退役，不能重新注册。
    generation: u32,
}

/// 单 hart 固件全局（与 lifecycle/alloc 相同并发论证：非 pub、单 hart
/// 顺序执行、无中断路由；UnsafeCell 仅承载内部可变性）。
/// R1 (c) hart0 独占。
struct WsTable(UnsafeCell<[WsSlot; WS_MAX]>);
/// SAFETY：`WsTable` 非 pub（仅本 crate）；本 crate 运行于单 hart 顺序
/// 执行模型，所有访问点（unsafe 块）都在同一执行流内顺序发生。
/// R1 (c) hart0 独占（S2 经决策 hart RPC）。
unsafe impl Sync for WsTable {}

static WS: WsTable = WsTable(UnsafeCell::new(
    [WsSlot {
        handle: WS_FREE,
        generation: 1,
    }; WS_MAX],
));

/// W2-FIX：per-ws-id 交互标志（内核装配域 guest = 交互、动态探针 =
/// 非交互）。ws_switch 三重校验第 (c) 项；release() 清除。
struct Interactive(UnsafeCell<[bool; WS_MAX]>);
/// SAFETY：同 WsTable（非 pub、单 hart 顺序执行）。R1 (c) hart0 独占。
unsafe impl Sync for Interactive {}

static INTERACTIVE: Interactive = Interactive(UnsafeCell::new([false; WS_MAX]));

/// W2-FIX：per-ws-id 的 self 诊断行一次性门控（NORMAL 下 shell 空闲段
/// 周期性 op 6 重查——逐次打印 = 日志洪水；既有判定锚点全锚定首次调用）。
struct SelfPrinted(UnsafeCell<[bool; WS_MAX]>);
/// SAFETY：同 WsTable（非 pub、单 hart 顺序执行）。R1 (c) hart0 独占。
unsafe impl Sync for SelfPrinted {}

static SELF_PRINTED: SelfPrinted = SelfPrinted(UnsafeCell::new([false; WS_MAX]));

/// 标记 ws id 为交互式（内核装配域 guest 的注册点调用：ws 0 = kernel A、
/// NORMAL ws 1 = B workspace 内核、VERIFY ws 2 = SRST 收口相位的 WB）。
pub fn mark_interactive(ws_id: usize) {
    if ws_id >= WS_MAX {
        return;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { (&mut *INTERACTIVE.0.get())[ws_id] = true }
}

/// 交互式判定（ws_switch 三重校验第 (c) 项）。
fn is_interactive(ws_id: usize) -> bool {
    if ws_id >= WS_MAX {
        return false;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { (&*INTERACTIVE.0.get())[ws_id] }
}

/// self 诊断行是否已为该 ws id 打印过（一次性门控）。
fn self_printed(ws_id: usize) -> bool {
    if ws_id >= WS_MAX {
        return true;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { (&*SELF_PRINTED.0.get())[ws_id] }
}

fn mark_self_printed(ws_id: usize) {
    if ws_id >= WS_MAX {
        return;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { (&mut *SELF_PRINTED.0.get())[ws_id] = true }
}

/// W2：前台 ws id 承载（默认 0）。单 hart 顺序执行（同 WsTable 论证）。
struct Foreground(UnsafeCell<usize>);
/// SAFETY：同 WsTable（非 pub、单 hart 顺序执行）。R1 (c) hart0 独占。
unsafe impl Sync for Foreground {}

/// W2：B workspace boot 完成信号（同 WsTable 论证）。
struct BReady(UnsafeCell<bool>);
/// SAFETY：同 WsTable（非 pub、单 hart 顺序执行）。R1 (c) hart0 独占。
unsafe impl Sync for BReady {}

/// 当前前台 ws id（getchar 路由判定源）。
pub fn foreground() -> usize {
    // SAFETY：单 hart 顺序执行。R1 (c) hart0 独占。
    unsafe { *FOREGROUND.0.get() }
}

/// 前台 ws 的 guest 句柄（S4 `pick_next_fg`；未在册 → None）。
pub fn foreground_handle() -> Option<usize> {
    handle_of(foreground())
}

/// R8：本 hart 是否前台 guest 的宿主。
/// S1 单 hart：等价于 `current_ws_id() == Some(foreground())`。
pub fn is_foreground_host_hart() -> bool {
    current_ws_id() == Some(foreground())
}

/// R8：本 hart 可否碰 UART（poke + getchar）。
/// `-smp 1` 恒 true（唯一 hart 仍 poke 以 re-arm）。有副 hart 时仅前台宿主。
/// `inline(never)`：避免 release 把恒 true 内联后判 else 不可达。
#[inline(never)]
pub fn this_hart_may_touch_uart() -> bool {
    if crate::mp::secondary_started() == 0 {
        true
    } else {
        is_foreground_host_hart()
    }
}

pub(crate) fn set_foreground(id: usize) {
    // SAFETY：单 hart 顺序执行。
    unsafe { *FOREGROUND.0.get() = id }
}

/// B workspace 静默 boot 完成？
pub fn b_ready() -> bool {
    // SAFETY：单 hart 顺序执行。
    unsafe { *B_READY.0.get() }
}

/// 置位 B 静默 boot 完成信号（B 的 shell 首次 op 6 时调用）。
fn mark_b_ready() {
    // SAFETY：单 hart 顺序执行。
    unsafe { *B_READY.0.get() = true }
}

/// 当前活动 guest 的 ws id（按 ctx 指针与 CURRENT_GUESTS[tp] 比对——trap 上下文
/// 的当前 guest 即 syscall 12 的发出者）。不在 ws 表 → None（防御）。
pub fn current_ws_id() -> Option<usize> {
    for id in 0..WS_MAX {
        if let Some(h) = handle_of(id) {
            // SAFETY：单 hart trap 上下文顺序执行；仅指针比对，无跨界借用。
            unsafe {
                if let Some(c) = crate::lifecycle::ctx_mut(h) {
                    if (c as *mut crate::context::GuestContext as usize) == current_guest_ptr() {
                        return Some(id);
                    }
                }
            }
        }
    }
    None
}

/// 当前 guest 的 HiveBase resource identity。主体只能从活动 GuestContext 反查，
/// gateway 不接受 guest 寄存器自报 workspace/generation。
#[allow(dead_code)]
pub fn current_resource_identity() -> Option<WorkspaceResourceIdentity> {
    resource_identity(current_ws_id()?)
}

#[allow(dead_code)]
pub fn resource_identity(ws_id: usize) -> Option<WorkspaceResourceIdentity> {
    if ws_id >= WS_MAX {
        return None;
    }
    // SAFETY：单 hart trap/decision gate 内只读 workspace 表。
    unsafe {
        let slot = (&*WS.0.get())[ws_id];
        if slot.handle == WS_FREE || slot.generation == 0 {
            None
        } else {
            WorkspaceResourceIdentity::new(ws_id as u32, slot.generation)
        }
    }
}

fn slot_available(ws_id: usize) -> bool {
    if ws_id >= WS_MAX {
        return false;
    }
    // SAFETY：单 hart顺序模型。
    unsafe {
        let slot = (&*WS.0.get())[ws_id];
        slot.handle == WS_FREE && slot.generation != 0
    }
}

fn next_dynamic_slot() -> Option<usize> {
    (2..WS_MAX).find(|&ws_id| slot_available(ws_id))
}

/// 固定注册（scenario：kernel guest = ws 0、B2 = ws 1）。
pub fn register(ws_id: usize, handle: usize) {
    // SAFETY：单 hart 顺序执行（模块头注释）。
    unsafe {
        let slot = &mut (&mut *WS.0.get())[ws_id];
        assert!(slot.handle == WS_FREE && slot.generation != 0);
        slot.handle = handle;
    }
}

/// 轮转循环的 guest 集快照：ws id → 句柄（WS_FREE = 未用）。
/// 返回 Copy 数组（单 hart 顺序模型下无并发读风险）。
pub fn snapshot() -> [usize; WS_MAX] {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let mut out = [WS_FREE; WS_MAX];
        for (i, s) in (&*WS.0.get()).iter().enumerate() {
            out[i] = s.handle;
        }
        out
    }
}

fn handle_of(ws_id: usize) -> Option<usize> {
    if ws_id >= WS_MAX {
        return None;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let h = (&*WS.0.get())[ws_id].handle;
        if h == WS_FREE {
            None
        } else {
            Some(h)
        }
    }
}

/// 释放 ws id（destroy 路径）。W2-FIX：交互标志一并清除——destroy 内核
/// guest 后同 ws id 可能被 first-fit 复用于动态探针，交互位不得残留。
fn release(ws_id: usize) {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let slot = &mut (&mut *WS.0.get())[ws_id];
        slot.handle = WS_FREE;
        slot.generation = slot.generation.checked_add(1).unwrap_or(0);
        (&mut *INTERACTIVE.0.get())[ws_id] = false;
    }
}

/// workspace op 分发（trap.rs ecall 0x57533132 条目调用；单 hart trap 上下文）。
/// 返回 (err, data)——字段表见 shared/ SYSCALL_WORKSPACE 契约。
/// MEM-1/6：op 7 grow / op 9 shrink 的 `reserved` = 2MiB 单位数（必须 ≥1）；
/// 其余 op 仍要求 reserved=0。
pub fn ws_dispatch(op: usize, id: usize, reserved: usize) -> (usize, usize) {
    if op == WS_OP_GROW {
        return ws_grow(id, reserved);
    }
    if op == WS_OP_SHRINK {
        return ws_shrink(id, reserved);
    }
    if reserved != 0 {
        // 内核侧已校验 reserved=0（op ≠ 7/9）；本检查为 HS 纵深防御。
        return (ERR_INVALID_ARG, 0);
    }
    match op {
        WS_OP_LIST => ws_list(),
        WS_OP_STATUS => ws_status(id),
        WS_OP_CREATE => ws_create(),
        WS_OP_DESTROY => ws_destroy(id),
        WS_OP_RESTART => ws_restart(id),
        WS_OP_SWITCH => ws_switch(id),
        WS_OP_SELF => ws_self(),
        WS_OP_QUOTA => ws_quota(id),
        _ => (ERR_INVALID_ARG, 0),
    }
}

/// switch(id)：控制台前台切换（W2）——前台 guest 独占 getchar 真实字符，
/// 后台一律 NoData。**W2-FIX 三重校验**（用户实测缺陷 1/2：switch 到死
/// guest/探针 = 前台死 guest → getchar 路由无处可去 → 交互冻结）：
/// 目标必须 (a) 在册、(b) Running、(c) 交互式——任一不满足 → InvalidArg
/// + HS 结构化诊断行 + **前台不变**（原语义「Dead/Done 也允许」废除：
/// 切换权归用户但死 guest 无输入语义，只会制造冻结）。HS 侧证据行原子
/// （putstr 在单 trap 执行流内完成，轮转只在 trap 边界发生——run.sh
/// 判定锚点纪律）。
fn ws_switch(id: usize) -> (usize, usize) {
    // 纯净面：B 不随 boot 自检创建；用户显式 switch 1 才懒装配。
    if id == 1 && handle_of(1).is_none() && crate::mode_clean() {
        let _ = ensure_workspace_b(false);
    }
    let handle = match handle_of(id) {
        Some(h) => h,
        None => {
            putstr("[hivebase] ws op: switch id ");
            putdec(id);
            putstr(" DENIED: out of range / not occupied (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    let ctx = crate::lifecycle::ctx(handle).expect("ws ctx must exist");
    // Ready 或 Running{hart} 均可切换（Ready = 可运行未上 hart）。
    if !ctx.state.is_live() {
        putstr("[hivebase] ws op: switch id ");
        putdec(id);
        putstr(" DENIED: guest not running (state = ");
        putdec(ctx.state.visible_code());
        putstr(") (InvalidArg)\n");
        return (ERR_INVALID_ARG, 0);
    }
    if !is_interactive(id) {
        putstr("[hivebase] ws op: switch id ");
        putdec(id);
        putstr(" DENIED: guest not interactive (dynamic probe) (InvalidArg)\n");
        return (ERR_INVALID_ARG, 0);
    }
    set_foreground(id);
    if crate::hs_note() {
        putstr("[hivebase] ws op: switch -> foreground ws id ");
        putdec(id);
        putstr(" (guest '");
        putstr(ctx.name_str());
        putstr("')\n");
    }
    (ERR_SUCCESS, 0)
}

/// 若 ws 1 空缺则装配 B 内核 guest。`'N'` 不在 boot 自检拉 B——只在
/// 用户 `ws switch 1` 时懒创建。`'D'` 仍由 A 首次 op 6 预创建（判定锚点）。
fn ensure_workspace_b(from_boot: bool) -> Option<usize> {
    if let Some(h) = handle_of(1) {
        return Some(h);
    }
    if !slot_available(1) {
        return None;
    }
    match crate::lifecycle::create_workspace_b_fixture("B2") {
        Ok(h) => {
            register(1, h);
            mark_interactive(1);
            if crate::hs_note() {
                if from_boot {
                    putstr("[hivebase] W2: A workspace boot complete (shell identity op 6) — B workspace created: ws id 1 (guest 'B2', handle ");
                } else {
                    putstr("[hivebase] W2: B workspace created: ws id 1 (guest 'B2', handle ");
                }
                putdec(h);
                putstr("), entry GPA 0x85000000 offset-mapped -> HPA 0x87000000, B-clone + shared cache + B-ramdisk (quiet NORMAL boot follows)\n");
            }
            Some(h)
        }
        Err(_) => {
            if crate::hs_note() {
                putstr("[hivebase] W2: B workspace create FAILED (see diagnostic above) — ws 1 remains unoccupied\n");
            }
            None
        }
    }
}

/// self()：自身 ws id + 是否前台（W2）——a1 = id | (前台?1:0)<<8。当前
/// guest 不在 ws 表 → InvalidArg（防御；syscall 12 只来自 ws 注册 guest）。
/// 副作用：非 0 ws id 的调用置 B_READY（B 静默 boot 完成信号）；ws 0 的
/// **首次**调用在 NORMAL 下触发 B workspace 创建（A boot 完成 → B 相位
/// 错开启动，避免双栈 boot 日志互切污染 A 判定——见 lib.rs W2 注释）。
/// **W2-FIX 门控**：诊断行 per-ws-id 首次打印后静默（NORMAL 下 shell
/// 空闲段周期重查 op 6 做前台跳变检测——逐次打印 = 日志洪水；既有判定
/// 锚点全锚定首次调用）；B 创建只在 A 的首次 op 6 触发（无门控时周期
/// 重查会在 `ws destroy 1` 后静默复活 B）。VERIFY 路径零变化（mode_normal
/// = false 恒不创建；WB 的 shell op 6 首行打印、后续静默）。
fn ws_self() -> (usize, usize) {
    let self_id = match current_ws_id() {
        Some(i) => i,
        None => {
            putstr("[hivebase] ws op: self DENIED: current guest not in ws table (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    let fg = if foreground() == self_id { 1 } else { 0 };
    let first = !self_printed(self_id);
    if first {
        if crate::hs_note() {
            putstr("[hivebase] ws op: self -> ws id ");
            putdec(self_id);
            putstr(" (foreground ");
            putdec(fg);
            putstr(")\n");
        }
        mark_self_printed(self_id);
    }
    if self_id != 0 {
        // B workspace 的 shell 已 GO——静默 boot 完成（VERIFY SRST 收口
        // 相位的确定性信号；NORMAL 下无害）。周期重查重复置位为幂等。
        mark_b_ready();
    } else if crate::mode_normal() && !crate::mode_clean() && first && handle_of(1).is_none() {
        // 'D'：A boot 完成（首次 op 6）→ 预创建 B（判定锚点 / 相位错开）。
        // 'N'：不自检拉 B——见 ws_switch 懒创建。
        let _ = ensure_workspace_b(true);
    }
    (ERR_SUCCESS, self_id | (fg << 8))
}

/// list：a1 = count | (bitmap << 8)（bit i = ws id i 在位）。
/// 附带 HS 侧证据行（架构师 review 2026-08-16：run.sh NORMAL 判定计数
/// 锚点必须是 HS 侧行——HS putstr 在单次 trap 执行流内完成、轮转只在
/// trap 边界发生，HS 行原子不可切分；app（VU）侧 putstr 可被轮转在任意
/// 字节切分，计数锚点会被切碎误报）。
fn ws_list() -> (usize, usize) {
    let mut count = 0usize;
    let mut bitmap = 0usize;
    for id in 0..WS_MAX {
        if handle_of(id).is_some() {
            count += 1;
            bitmap |= 1 << id;
        }
    }
    if crate::hs_note() {
        putstr("[hivebase] ws op: list -> ");
        putdec(count);
        putstr(" guests, bitmap ");
        puthex(bitmap);
        putstr("\n");
    }
    (ERR_SUCCESS, count | (bitmap << 8))
}

/// status(id)：a1 = state | (region_start << 8)（对外码 Running=0/Dead=1/
/// Done=2；Ready 与 Running{hart} 都报 0）。id 越界/不在位 → InvalidArg。
fn ws_status(id: usize) -> (usize, usize) {
    let handle = match handle_of(id) {
        Some(h) => h,
        None => {
            putstr("[hivebase] ws op: status id ");
            putdec(id);
            putstr(" DENIED: out of range / not occupied (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    let ctx = match crate::lifecycle::ctx(handle) {
        Some(c) => c,
        None => return (ERR_INVALID_ARG, 0),
    };
    let state = ctx.state.visible_code();
    (ERR_SUCCESS, state | (ctx.region_start << 8))
}

/// quota(id)：回复 region_size 字节（MEM-5）。不改 status 打包。
fn ws_quota(id: usize) -> (usize, usize) {
    let handle = match handle_of(id) {
        Some(h) => h,
        None => {
            putstr("[hivebase] ws op: quota id ");
            putdec(id);
            putstr(" DENIED: out of range / not occupied (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    let ctx = match crate::lifecycle::ctx(handle) {
        Some(c) => c,
        None => return (ERR_INVALID_ARG, 0),
    };
    if crate::hs_note() {
        putstr("[hivebase] ws op: quota -> ws id ");
        putdec(id);
        putstr(", size ");
        putdec(ctx.region_size >> 20);
        putstr(" MiB\n");
    }
    (ERR_SUCCESS, ctx.region_size)
}

/// create：区域分配器取 2MiB 区块 + 页表组 + guest 槽 → 恒等映射 + 探针
/// memcpy → ws 表注册（轮转集接入）。回复新 ws id。任一资源耗尽 →
/// NoSpace 结构化拒绝。
fn ws_create() -> (usize, usize) {
    // first-fit 仅在动态 id 区间选择；保留槽 0/1 的占用状态不代表容量。
    let ws_id = match next_dynamic_slot() {
        Some(i) => i,
        None => {
            putstr("[hivebase] ws op: create DENIED: ws id space exhausted (NoSpace)\n");
            return (ERR_NOSPACE, 0);
        }
    };
    let name = WS_NAMES[ws_id - 2];
    let handle = match crate::lifecycle::create(
        name,
        WS_REGION_SIZE,
        &raw const guest_w_start,
        &raw const guest_w_end,
    ) {
        Ok(h) => h,
        Err(_) => {
            // lifecycle::create 内部已打印结构化诊断（区域/页表/表满）。
            return (ERR_NOSPACE, 0);
        }
    };
    // 追加共享包 cache 区 R|X 映射（B2 同款 G 阶段装配面；探针本身不再
    // 读模式字节——W2-FIX 起恒 spin，见 guest_w.S 头注释；映射保留为
    // 动态 guest 与 B2 一致的标准 G 阶段形态）。cache 区（0x89000000）与
    // ws 区域（0x8E200000，W2 起——B-ramdisk/B-clone 预留前移）同属
    // root 索引 2、共用同一中间表——追加不零化（build_identity_map 已
    // 零化并建好区域条目）。
    let ctx0 = crate::lifecycle::ctx(handle).expect("ws guest ctx must exist");
    let mid = ctx0.hgatp_root + crate::alloc::PT_GROUP_MID_OFF;
    unsafe {
        crate::mmu::build_shared_map(
            ctx0.hgatp_root,
            mid,
            crate::context::SHARED_CACHE_START,
            crate::context::SHARED_CACHE_SIZE,
        );
    }
    register(ws_id, handle);
    let ctx = crate::lifecycle::ctx(handle).expect("ws guest ctx must exist");
    if crate::hs_note() {
        putstr("[hivebase] ws op: create -> ws id ");
        putdec(ws_id);
        putstr(" (guest '");
        putstr(name);
        putstr("', handle ");
        putdec(handle);
        putstr("), region ");
        puthex(ctx.region_start);
        putstr("..");
        puthex(ctx.region_start + ctx.region_size);
        putstr(" (2 MiB, identity probe loaded, joined rotation)\n");
    }
    (ERR_SUCCESS, ws_id)
}

/// destroy(id)：真实回收（区域/页表组/槽/ws id）。id 0 = kernel guest →
/// InvalidArg；越界/不在位 → InvalidArg。Running guest 先置 Dead（终止 +
/// 回收——目标 guest 必非活动 guest，见模块头论证）。
fn ws_destroy(id: usize) -> (usize, usize) {
    match ws_destroy_impl(id) {
        Ok(()) => {
            if crate::hs_note() {
                putstr("[hivebase] ws op: destroy -> ws id ");
                putdec(id);
                putstr(" reclaimed (region freed, reusable)\n");
            }
            (ERR_SUCCESS, 0)
        }
        Err(e) => (e, 0),
    }
}

/// destroy 无日志实现（restart 复用；失败时不打印——由调用方打印）。
fn ws_destroy_impl(id: usize) -> Result<(), usize> {
    if id == 0 {
        putstr(
            "[hivebase] ws op: destroy id 0 DENIED: kernel guest is not destroyable (InvalidArg)\n",
        );
        return Err(ERR_INVALID_ARG);
    }
    let handle = handle_of(id).ok_or(ERR_INVALID_ARG)?;
    // SAFETY：单 hart trap 上下文顺序执行；handle 在界内且占用。
    unsafe {
        let ctx = crate::lifecycle::ctx_mut(handle).ok_or(ERR_INVALID_ARG)?;
        // 纵深防御：活动 guest（当前 trap 中的 guest）不可销毁——ws ops
        // 只从活动 guest A 发出且 id 0 已拒，本检查理论不可达，保留为
        // 边界守卫。
        if (ctx as *mut crate::context::GuestContext as usize) == current_guest_ptr() {
            putstr("[hivebase] ws op: destroy DENIED: active guest (InvalidArg)\n");
            return Err(ERR_INVALID_ARG);
        }
        if ctx.state.is_live() {
            // ws destroy = 终止 + 回收（B2 的 Running 拒绝守卫针对活动
            // guest 的抢占语义；ws 语义下目标 guest 已静止，Ready 亦同）。
            ctx.state = GuestState::Dead;
        }
    }
    crate::lifecycle::destroy(handle).map_err(|_| ERR_INVALID_ARG)?;
    release(id);
    Ok(())
}

/// restart(id)：在位时 destroy 后调用通用 create，不在位时直接 create。
/// 回复实际创建的 new_id；低位空洞可能改变 ws id 与 HPA。目标销毁后若
/// 创建资源不足会返回 NoSpace，且不回滚销毁。id 0/越界 → InvalidArg。
fn ws_restart(id: usize) -> (usize, usize) {
    if id == 0 {
        putstr(
            "[hivebase] ws op: restart id 0 DENIED: kernel guest is not restartable (InvalidArg)\n",
        );
        return (ERR_INVALID_ARG, 0);
    }
    if id >= WS_MAX {
        putstr("[hivebase] ws op: restart id ");
        putdec(id);
        putstr(" DENIED: out of range (InvalidArg)\n");
        return (ERR_INVALID_ARG, 0);
    }
    if handle_of(id).is_some() {
        if let Err(e) = ws_destroy_impl(id) {
            return (e, 0);
        }
    }
    let (err, new_id) = ws_create();
    if err == ERR_SUCCESS {
        if crate::hs_note() {
            let ctx = crate::lifecycle::ctx(handle_of(new_id).expect("ws ctx"))
                .expect("ws guest ctx must exist");
            putstr("[hivebase] ws op: restart -> ws id ");
            putdec(new_id);
            putstr(" recreated (destroy + create), region ");
            puthex(ctx.region_start);
            putstr("\n");
        }
    }
    (err, new_id)
}

/// grow(id, units)：把动态 guest 的 HPA 区域向高地址扩 `units` 个 2MiB
/// （MEM-1）。id 0/1 不可 grow（kernel A / B2 两侧都是 in-use 预留，
/// 即便允许也会 NoSpace——显式 InvalidArg 比静默失败清楚）；units=0
/// 或溢出 → InvalidArg；无紧邻空闲 → NoSpace。成功 data = 新 size 字节。
/// create 默认仍 2MiB：grow 后 destroy 会释放完整记录；固定 W1 fixture
/// 中下次 create first-fit 观察到同一 start，存在更早空闲记录时不保证。
fn ws_grow(id: usize, units: usize) -> (usize, usize) {
    if id < 2 || id >= WS_MAX {
        putstr("[hivebase] ws op: grow id ");
        putdec(id);
        putstr(" DENIED: id 0/1 / out of range (InvalidArg)\n");
        return (ERR_INVALID_ARG, 0);
    }
    let extra = match units.checked_mul(WS_REGION_SIZE) {
        Some(e) if e > 0 => e,
        _ => {
            putstr("[hivebase] ws op: grow id ");
            putdec(id);
            putstr(" DENIED: units must be >= 1 (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    let handle = match handle_of(id) {
        Some(h) => h,
        None => {
            putstr("[hivebase] ws op: grow id ");
            putdec(id);
            putstr(" DENIED: not occupied (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    // SAFETY：单 hart trap 上下文；handle 在册。
    let (start, old_size, root, extra_n) = unsafe {
        match crate::lifecycle::ctx_mut(handle) {
            Some(ctx) => (
                ctx.region_start,
                ctx.region_size,
                ctx.hgatp_root,
                ctx.extra_n as usize,
            ),
            None => return (ERR_INVALID_ARG, 0),
        }
    };
    let mid = root + crate::alloc::PT_GROUP_MID_OFF;
    // 已有散帧时，连续前缀不得穿过散帧 GPA；只从总窗口末尾追加。
    if extra_n == 0 {
        if let Ok(new_size) = crate::alloc::region_grow(start, extra) {
            unsafe {
                crate::mmu::extend_identity_map(root, mid, start + old_size, extra);
                crate::mmu::hfence_gvma();
                if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
                    ctx.region_size = new_size;
                    ctx.prefix_size = new_size;
                }
            }
            if crate::hs_note() {
                putstr("[hivebase] ws op: grow -> ws id ");
                putdec(id);
                putstr(", region ");
                puthex(start);
                putstr(" size ");
                putdec(new_size >> 20);
                putstr(" MiB\n");
            }
            return (ERR_SUCCESS, new_size);
        }
    }
    let units_n = extra / WS_REGION_SIZE;
    if extra_n > 16 || units_n > 16 - extra_n {
        putstr("[hivebase] ws op: grow id ");
        putdec(id);
        putstr(" DENIED: scatter slot exhausted (NoSpace)\n");
        return (ERR_NOSPACE, 0);
    }
    let mut got: [usize; 16] = [0; 16];
    let mut n = 0usize;
    while n < units_n {
        match crate::alloc::region_alloc(WS_REGION_SIZE) {
            Ok((hpa, _)) => {
                got[n] = hpa;
                n += 1;
            }
            Err(_) => {
                for i in 0..n {
                    let _ = crate::alloc::region_free(got[i], WS_REGION_SIZE);
                }
                putstr("[hivebase] ws op: grow id ");
                putdec(id);
                putstr(" DENIED: no free frame (NoSpace)\n");
                return (ERR_NOSPACE, 0);
            }
        }
    }
    unsafe {
        if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
            let mut gpa = start + ctx.region_size;
            for i in 0..n {
                crate::mmu::map_frame(root, mid, gpa, got[i]);
                let slot = ctx.extra_n as usize;
                ctx.extra_hpa[slot] = got[i];
                ctx.extra_n = ctx.extra_n.saturating_add(1);
                if crate::hs_note() {
                    putstr("[hivebase] PT-3 scatter: ws id ");
                    putdec(id);
                    putstr(" GPA ");
                    puthex(gpa);
                    putstr(" -> HPA ");
                    puthex(got[i]);
                    putstr("\n");
                }
                gpa += WS_REGION_SIZE;
            }
            ctx.region_size = ctx.region_size + extra;
            crate::mmu::hfence_gvma();
        }
    }
    let new_size = old_size + extra;
    if crate::hs_note() {
        putstr("[hivebase] ws op: grow -> ws id ");
        putdec(id);
        putstr(", region ");
        puthex(start);
        putstr(" size ");
        putdec(new_size >> 20);
        putstr(" MiB (scatter)\n");
    }
    (ERR_SUCCESS, new_size)
}

/// shrink(id, units)：从高地址收回 `units` 个 2MiB（MEM-6）。id 0/1 不可；
/// 剩余必须 ≥ 2MiB；units=0 或溢出 → InvalidArg；不够削 / 无槽 → NoSpace。
fn ws_shrink(id: usize, units: usize) -> (usize, usize) {
    if id < 2 || id >= WS_MAX {
        putstr("[hivebase] ws op: shrink id ");
        putdec(id);
        putstr(" DENIED: id 0/1 / out of range (InvalidArg)\n");
        return (ERR_INVALID_ARG, 0);
    }
    let extra = match units.checked_mul(WS_REGION_SIZE) {
        Some(e) if e > 0 => e,
        _ => {
            putstr("[hivebase] ws op: shrink id ");
            putdec(id);
            putstr(" DENIED: units must be >= 1 (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    let handle = match handle_of(id) {
        Some(h) => h,
        None => {
            putstr("[hivebase] ws op: shrink id ");
            putdec(id);
            putstr(" DENIED: not occupied (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    // SAFETY：单 hart trap 上下文；handle 在册。
    let (start, old_size, root, extra_n) = unsafe {
        match crate::lifecycle::ctx_mut(handle) {
            Some(ctx) => (
                ctx.region_start,
                ctx.region_size,
                ctx.hgatp_root,
                ctx.extra_n as usize,
            ),
            None => return (ERR_INVALID_ARG, 0),
        }
    };
    if extra >= old_size || old_size - extra < WS_REGION_SIZE {
        putstr("[hivebase] ws op: shrink id ");
        putdec(id);
        putstr(" DENIED: remaining must be >= 2 MiB (InvalidArg)\n");
        return (ERR_INVALID_ARG, 0);
    }
    let mid = root + crate::alloc::PT_GROUP_MID_OFF;
    let scatter_bytes = extra_n * WS_REGION_SIZE;
    let prefix_reclaim = extra.saturating_sub(scatter_bytes);
    // 先确认连续前缀可以收缩。失败时尚未拆除散帧映射或释放其 HPA。
    let new_prefix = if prefix_reclaim == 0 {
        None
    } else {
        match crate::alloc::region_shrink(start, prefix_reclaim) {
            Ok(size) => Some(size),
            Err(_) => {
                putstr("[hivebase] ws op: shrink id ");
                putdec(id);
                putstr(" DENIED: cannot return high end (NoSpace)\n");
                return (ERR_NOSPACE, 0);
            }
        }
    };
    let scatter_reclaim = extra - prefix_reclaim;
    let mut remain = scatter_reclaim;
    unsafe {
        if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
            while remain >= WS_REGION_SIZE && ctx.extra_n > 0 {
                let i = ctx.extra_n as usize - 1;
                let hpa = ctx.extra_hpa[i];
                let gpa = start + ctx.prefix_size + i * WS_REGION_SIZE;
                crate::mmu::unmap_frame(mid, gpa);
                let _ = crate::alloc::region_free(hpa, WS_REGION_SIZE);
                ctx.extra_hpa[i] = 0;
                ctx.extra_n -= 1;
                ctx.region_size -= WS_REGION_SIZE;
                remain -= WS_REGION_SIZE;
            }
        }
        if let Some(size) = new_prefix {
            crate::mmu::shrink_identity_map(root, mid, start + size, prefix_reclaim);
            if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
                ctx.prefix_size = size;
            }
        }
        crate::mmu::hfence_gvma();
        if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
            ctx.region_size = old_size - extra;
        }
    }
    let new_size = old_size - extra;
    if crate::hs_note() {
        putstr("[hivebase] ws op: shrink -> ws id ");
        putdec(id);
        putstr(", region ");
        puthex(start);
        putstr(" size ");
        putdec(new_size >> 20);
        putstr(" MiB\n");
    }
    (ERR_SUCCESS, new_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct RestoreWs([WsSlot; WS_MAX]);

    impl Drop for RestoreWs {
        fn drop(&mut self) {
            // SAFETY: the test is the only code mutating the workspace table.
            unsafe { *WS.0.get() = self.0 };
        }
    }

    #[test]
    fn dynamic_slot_selection_ignores_reserved_occupancy_and_skips_retirement() {
        // SAFETY: this test snapshots and restores the private table; no other workspace test
        // runs concurrently against it.
        let original = unsafe { *WS.0.get() };
        let _restore = RestoreWs(original);
        let mut slots = [WsSlot {
            handle: WS_FREE,
            generation: 1,
        }; WS_MAX];
        slots[0].handle = 10;
        unsafe { *WS.0.get() = slots };
        assert_eq!(next_dynamic_slot(), Some(2));

        // ws 1 may be occupied by B or empty after B is destroyed; either state leaves the
        // dynamic range unchanged.
        slots[1].handle = 11;
        unsafe { *WS.0.get() = slots };
        assert_eq!(next_dynamic_slot(), Some(2));
        slots[1].handle = WS_FREE;
        unsafe { *WS.0.get() = slots };
        assert_eq!(next_dynamic_slot(), Some(2));

        // A free slot with an exhausted generation is retired and must be skipped.
        slots[2].generation = 0;
        unsafe { *WS.0.get() = slots };
        assert_eq!(next_dynamic_slot(), Some(3));

        for (ws_id, slot) in slots.iter_mut().enumerate().skip(3) {
            slot.handle = ws_id;
        }
        unsafe { *WS.0.get() = slots };
        assert_eq!(next_dynamic_slot(), None);
    }
}
