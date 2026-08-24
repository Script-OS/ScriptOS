//! HS trap 入口/出口与 trap 分类（Task B1 授权复杂度 + C1 定时器虚拟化扩展 +
//! F2 per-guest 定时器与轮转返回码）。
//!
//! 委派语义（D28/D30）与平台事实：
//! - **medeleg/mideleg 是 M 级 CSR**：特权级规范 H 扩展章节明确「M-mode uses
//!   medeleg/mideleg to delegate some traps to HS-mode」，HS 无权读写（QEMU 11.0.3
//!   实测：HS 执行 `csrw medeleg`/`csrr medeleg` 均触发 illegal-instruction trap；
//!   架构师独立探针复核确认，见 docs/decisions/index.md D28）。
//!   本环境由 M 态固件（RustSBI Prototyper，rustsbi 0.4.1，D57 起）在交接前
//!   配置 medeleg，HS 侧自主配置 stvec。
//! - 委派覆盖（bit2 illegal-instruction / bit10 ecall-from-VS 等）由 VS→HS 探针
//!   行为实测验证（HS 无法读 medeleg，只能行为验证）：见 `hs_trap_handle` 的
//!   scause=2 分支 —— 探针失败（trap 落入 M 态 rustsbi）即 Reject Condition。
//! - 不得委派 ecall from HS(9)：HS 自身 SBI 调用（console 转发、shutdown、
//!   set_timer）直达 M 态 rustsbi。
//! - **C1（D30）VS 定时器虚拟化**：HS 使能 sstatus.SIE 接收 M 委派的 STIP；
//!   收到 S-timer 中断（cause=5）→ 清硬件 STIP（重编程 mtimecmp 到远未来）+
//!   置 hvip.VSTIP + 经 hideleg(bit6) 注入 VS 定时器中断；转发 SBI TIME
//!   set_timer 时清 hvip.VSTIP；hcounteren.TM=1 让 VS guest 可 rdtime。
//!   时间片调度在 sos-kernel（VS），HS 不感知进程。
//! - **F2（D44）per-guest 定时器 + 轮转返回码**：set_timer 不再直接转发 M——
//!   更新该 guest 的 deadline 并返回 TRAP_ROT_SET_TIMER；STIP 返回
//!   TRAP_ROT_STIP（比较 mtime 与两个 deadline、定向注入 VSTIP、重编程
//!   mtimecmp = min 由 lib.rs 轮转循环完成）；SRST 返回 TRAP_ROT_SRST
//!   （延迟到两 guest 证据收口）。返回码见 `TRAP_*` 常量。
//! - hedeleg 保持 0（默认）：不把 trap 继续委派到 VS（hideleg bit6 除外，D30）。
//! - B2 越界遏制：scause=20/21/23（guest-page fault）显式分类为「访问未映射
//!   GPA」→ 仅该 guest 被终止（Dead），其余 guest 继续（见 hs_trap_handle）。
//!
//! 上下文切换契约见 `hs_entry.S` 头部注释（host frame / sscratch 约定）。

use crate::console::{halt, putchar, putdec, puthex, putstr};
use crate::context::{this_hart, GuestContext, GuestState, CURRENT_GUESTS};
use crate::csr;
use crate::mmu::hgatp_value;

extern "C" {
    fn _hs_trap_entry();
    fn _enter_guest(ctx: *mut GuestContext) -> usize;
}

/// B1 期望的 M→HS 委派位（由 M 态 rustsbi 配置；HS 无法读写 medeleg，
/// 本常量仅用于文档与探针行为对照，不写入任何 CSR）：
/// illegal-instruction(2)、ecall-from-VS(10)、guest-page fault(20/21/23)、
/// 诊断性 VS 级 page fault(12/13/15) 与 access fault(1/5/7)；
/// **bit9（ecall-from-HS）不得委派** —— HS 自身 SBI 调用必须直达 M 态 rustsbi。
const MEDELEG_EXPECTED: usize = (1 << 2) // illegal instruction
    | (1 << 10) // ecall from VS
    | (1 << 20) // instruction guest-page fault
    | (1 << 21) // load guest-page fault
    | (1 << 23) // store/AMO guest-page fault
    | (1 << 12) | (1 << 13) | (1 << 15) // VS 级 page fault（诊断）
    | (1 << 1) | (1 << 5) | (1 << 7); // access fault（诊断）

/// SBI legacy console_putchar（guest VS ecall → HS 转发 M 态 rustsbi）。
const ECALL_CONSOLE_PUTCHAR: usize = 1;
/// SBI legacy console_getchar（Task J D47：guest VS ecall → HS 转发 M 态
/// rustsbi；返回值字符 0..=255 或 usize::MAX=-1 无数据写回 guest a0）。
/// 固件侧非阻塞语义 = 上游原生（D57 新固件 RustSBI Prototyper：无数据
/// 立即返回 usize::MAX，无 spin；旧链 b82151a 曾需 getchar-nonblock 补丁，
/// 该补丁已随 D57 废弃删除）。
const ECALL_CONSOLE_GETCHAR: usize = 2;

/// B1 私有约定：guest "yield-done"（HS 标记 Done）。
/// Task C 定义正式 syscall ABI 前保持局部；该值不会到达 M 态（bit10 已委派给 HS）。
const ECALL_YIELD_DONE: usize = 0x5941;

/// W1 workspace 操作组（syscall 12 → 内核 VS ecall 转发；与 sos-kernel
/// console.rs 的 ecall_workspace 互指，两处必须一致）。a0=op、a1=id、
/// a2=reserved（op 0–6/8 内核已校验 0；MEM-1/6 op 7/9 的 a2 = 2MiB
/// 单位数，内核原样转发）。guest 表/区域/轮转语义都在 HS（D28）——
/// 内核只转发，本值不会到达 M 态（bit10 已委派给 HS）。
/// W2 追加：op 5 = 前台切换（switch）、op 6 = 自身 ws id + 前台查询
/// （shell 提示符 [A]/[B]；B 的首次 op 6 = B 静默 boot 完成信号）。
/// MEM-1 追加：op 7 = grow。MEM-5：op 8 = quota。MEM-6：op 9 = shrink。
const ECALL_WS_OPS: usize = 0x5753_3132; // "WS12"

/// SBI v0.2+ EID：TIME（"TIME"）。
const SBI_EID_TIME: usize = 0x5449_4D45;
/// SBI v0.2+ EID：SRST（"SRST"）。
const SBI_EID_SRST: usize = 0x5352_5354;
/// SBI v0.2+ RFENCE extension（"RFNC"）。VS `SFENCE.VMA` 请求由 HS 转成
/// exact workspace route 上的 `HFENCE.VVMA` request/ack closure。
const SBI_EID_RFENCE: usize = 0x5246_4E43;
/// SBI TIME FID 0 = set_timer。
const SBI_FID_SET_TIMER: usize = 0;
/// SBI SRST FID 0 = system reset（shutdown 用 reason=NoReason）。
const SBI_FID_SRST_RESET: usize = 0;
const SBI_RFENCE_REMOTE_FENCE_I: usize = 0;
const SBI_RFENCE_REMOTE_SFENCE_VMA: usize = 1;
const SBI_RFENCE_REMOTE_SFENCE_VMA_ASID: usize = 2;
const SBI_SUCCESS: usize = 0;
const SBI_ERR_NOT_SUPPORTED: usize = (-2isize) as usize;

/// 中断 cause（scause 最高位 1 时低 63 位）：S-timer = 5。
const INTR_CAUSE_STIMER: usize = 5;

/// sip/hvip 的 VSTIP 位（bit6；hideleg bit6 委派 VS 级定时器中断）。
const HVIP_VSTIP: usize = 1 << 6;

/// hs_trap_handle 返回码（F2 轮转扩展；hs_entry.S 的终止路径把 a0 原样带回
/// 给 run_guest 的调用方 = 轮转循环）。0（resume，sret 回 VS/VU）沿用既有
/// 字面量；非 0 码命名如下：
/// - TRAP_TERMINATE = 1：终止当前 guest（Dead/Done 已写入 ctx.state）；
/// - TRAP_ROT_SET_TIMER = 2：set_timer 轮转点——ctx.timer_deadline 已更新为
///   该 guest 的 deadline、hvip.VSTIP 已清；轮转循环按 min(两 guest deadline)
///   重编程 mtimecmp；
/// - TRAP_ROT_STIP = 3：STIP 轮转点——轮转循环比较 mtime 与两个 deadline、
///   向到期的 guest(s) 定向注入 VSTIP（写 hvip 前保存旧值）、重编程 mtimecmp；
/// - TRAP_ROT_SRST = 4：SRST 轮转点——轮转循环记录关机请求、延迟到两 guest
///   证据收口后真正转发 M（双 guest 语义：先收口再关机）。
pub const TRAP_TERMINATE: usize = 1;
pub const TRAP_ROT_SET_TIMER: usize = 2;
pub const TRAP_ROT_STIP: usize = 3;
pub const TRAP_ROT_SRST: usize = 4;

/// 首次转发只打印一次（避免每个时间片刷屏）。
/// R1 (c) hart0 独占（调度/转发诊断行，R4）。
static mut SET_TIMER_FWD_PRINTED: bool = false;

/// 委派配置（D30）：**hedeleg** bit8 = VU ecall 委派 VS（用户进程 syscall
/// 必须落入内核 trap 分发）；bit12/13/15 = VS 级 page fault 委派 VS
/// （内核启用 Sv39 后，进程页错误由内核页表逻辑处理，否则直达 HS 终止 guest）。
/// **bit2 = VU illegal-instruction 委派 VS（F1b 死亡转换前提，架构师裁决
/// 2026-08-14）**：无 bit2 时 VU 非法指令直达 HS 杀死整个 kernel guest；
/// B1 的 guest-A 探针（VS 态非法指令）随之改经「委派 VS → stvec=0 → GPA 0
/// 取指 G 阶段 fault → HS 遏制终止」，判定行「guest A = Dead」不回归
/// （实测）。
/// **hideleg** bit6 = VS 级定时器中断委派 VS。
/// 两个寄存器分工：hedeleg=异常、hideleg=中断（写反会导致 VU ecall 落 HS）。
/// VS ecall（bit10）不委派：内核自身的 SBI 调用经 HS 转发到 M。
const HEDELEG_C1: usize = (1 << 2) | (1 << 8) | (1 << 12) | (1 << 13) | (1 << 15);
const HIDELEG_C1: usize = 1 << 6; // VSTI -> VS

/// 安装 HS trap handler 并自主配置 trap 委派与中断路径（D28 + D30）。
///
/// medeleg 由 M 态 rustsbi 配置（HS 无权读写，见模块头注释）；本函数配置
/// stvec / hedeleg(bit8 VU ecall → VS) / hideleg(bit6 定时器中断 → VS) /
/// hvip 清零 / hcounteren.TM=1（VS guest 可 rdtime）/ sstatus.SIE=1
/// （HS 接收 M 委派的 STIP）。
pub fn configure_traps() {
    csr::write_stvec(_hs_trap_entry as usize);
    // D57（S2 preflight，2026-08-17）：Sstc 契约初始化——必先于 SIE/STIE 使能。
    // 新固件（RustSBI Prototyper，rustsbi 0.4.1 @ b317b309）在 Sstc 可用时走
    // stimecmp 定时器路径，但进入 S 态前不初始化 stimecmp——QEMU 复位值 0，
    // mtime ≥ stimecmp 恒真 → boot hart 一进入 HS 即 STIP 挂起；本函数（此刻
    // sscratch 未设）收到 cause=5 → hs_unexpected_trap → halt（评估实测 B1 链
    // 死亡）。旧固件无 Sstc，等价契约由 M 态 Clint::clear() 写 mtimecmp=MAX
    // 承担。HS 经 menvcfg.STCE=1（新固件置位，探针实证）可直接写 stimecmp：
    // 写 usize::MAX 清挂起 STIP（等价旧「ack(MAX)」防重入语义），随后 STIE/
    // SIE 使能即无瞬时交付风险。写入点选择在 stvec 之后（若 CSR 意外非法，
    // 陷阱仍能落入已安装的 stvec 打印诊断，而非跳 0 地址）。
    csr::write_stimecmp(usize::MAX);
    csr::write_hedeleg(HEDELEG_C1); // VU ecall → VS（内核 syscall 分发）
    csr::write_hideleg(HIDELEG_C1); // VS 定时器中断 → VS（时间片）
    csr::write_hvip(0); // 初始无注入
    csr::write_hcounteren(1 << 1); // TM=1：VS guest 可 rdtime（内核时间片用）
                                   // sstatus.SIE=1：HS 接收 S-timer 中断（全局使能）
    csr::write_sstatus(csr::read_sstatus() | 0x2);
    // sie.STIE=1（bit5=0x20）：S-timer 的**每因使能位**。架构师探针实测
    // （2026-08-13）：仅 SIE 而缺 STIE 时，set_timer(0) 后 sip.STIP=0x20
    // 置位但中断永不取走；加 STIE 后立即交付。csrsi 立即数仅 5 位放不下
    // bit5，用寄存器形式置位。
    unsafe {
        core::arch::asm!(
            "li {tmp}, 0x20",
            "csrs sie, {tmp}",
            tmp = out(reg) _,
            options(nomem, nostack, preserves_flags)
        );
    }
    putstr("[hivebase] trap delegation: stvec = ");
    puthex(csr::read_stvec());
    putstr(" (HS-configured); medeleg owned by M-mode (rustsbi), expected delegated bits = ");
    puthex(MEDELEG_EXPECTED);
    putstr(" — verified behaviorally by VS->HS probe\n");
    putstr("[hivebase] D30 timer path: hedeleg = ");
    puthex(HEDELEG_C1);
    putstr(" (bit2 VU-illegal-instruction + bit8 VU-ecall + bit12/13/15 VS-page-fault -> VS), hideleg = ");
    puthex(HIDELEG_C1);
    putstr(" (bit6 VSTI -> VS), hvip = 0, hcounteren.TM = 1, sstatus.SIE = 1 (HS receives STIP)\n");
}

/// 运行一个 guest 直到 trap 终止（Dead/Done）或到达轮转点（set_timer/STIP/SRST）。
/// 返回 hs_trap_handle 的返回码（TRAP_*）；调用方按码决定恢复/切换。
/// hgatp 在此处按 guest 切换（G 阶段真实生效）。
///
/// F2 per-guest pending 注入位（saved_hvip 只存 VSTIP 位，0 或 0x40）：
/// 进入时恢复该 guest 的 pending VSTIP，返回时保存其未应答的 VSTIP 位。
/// **QEMU 11 实测语义**：hvip 的 VS* 位（2/6/10）与 mip 共享同一存储
/// （csr.c rmw_hvip64 注释「maintained in mip…single source of truth」；
/// `csrr hvip` 返回 mip 值）——因此对 hvip 的写必须按**读-改-写只动 bit6**，
/// 否则全写会破坏 STIP/SSIP/SEIP（本实现曾实测踩坑：全写 saved_hvip 造成
/// mip.STIP 被伪造/清除，guest 定时器链路失效）。
pub unsafe fn run_guest(ctx: &mut GuestContext) -> usize {
    csr::write_hgatp(hgatp_value(ctx.hgatp_root));
    // 恢复该 guest 的 pending VSTIP：清除当前 bit6、置入其 saved 位
    // （读-改-写保留其余位）。guest 自身经 vsip 写入的应答直接反映在
    // mip/hvip 的 bit6 上，因此这里恢复的是「该 guest 最后一次离开时的状态」。
    csr::write_hvip((csr::read_hvip() & !HVIP_VSTIP) | ctx.saved_hvip);
    // 与 hs_entry.S 同步：CURRENT_GUESTS[tp] 由 _enter_guest 写入，这里
    // 冗余写入使该符号成为链接根（避免被 linker GC）。
    let hart = this_hart();
    if hart < crate::context::MAX_HARTS {
        CURRENT_GUESTS[hart] = ctx as *mut GuestContext as usize;
        ctx.host_hart = hart;
    }
    let code = _enter_guest(ctx);
    // 离开 guest：保存其未应答的 VSTIP 位（0 或 0x40；其余位不入账）
    ctx.saved_hvip = csr::read_hvip() & HVIP_VSTIP;
    code
}

/// HS trap 分类（由 hs_entry.S 调用，C ABI：a0=ctx, a1=scause, a2=sepc, a3=stval, a4=htval）。
/// 返回 0 = 恢复 guest（sret 回 VS/VU）；非 0 = 终止 guest，返回 HS 运行循环。
#[no_mangle]
extern "C" fn hs_trap_handle(
    ctx: *mut GuestContext,
    scause: usize,
    sepc: usize,
    stval: usize,
    htval: usize,
) -> usize {
    let g = unsafe { &mut *ctx };

    // ---- 中断（scause 最高位 1）----
    if scause >> (usize::BITS - 1) == 1 {
        let cause = scause & !(1 << (usize::BITS - 1));
        if cause == INTR_CAUSE_STIMER {
            // F2（D44）：per-guest 定时器上下文。STIP 的应答（重编程 mtimecmp =
            // min(两个 deadline)，等价旧「ack(MAX)」防重入语义）与「比较 mtime
            // 与两个 deadline、向到期的 guest(s) 定向注入 VSTIP（写 hvip 前
            // 保存旧值）」由 lib.rs 轮转循环完成——需要两个 guest 的 deadline
            // 视野，此处只返回轮转码。不得在 trap 内应答或注入（单一所有者 =
            // 轮转循环）。中断不终止 guest。
            return TRAP_ROT_STIP;
        }
        // 其他中断：C1 不路由（软件/外部中断虚拟化归 C2/D），终止 + 诊断。
        putstr("[hivebase] guest ");
        putstr(g.name_str());
        putstr(" interrupt: cause=");
        puthex(cause);
        putstr(" — not routed (C1 only routes S-timer), terminating guest (state = Dead)\n");
        g.state = GuestState::Dead;
        return 1;
    }

    match scause {
        2 => {
            // 非法指令：B1 崩溃隔离探针路径（VS→HS trap 必须落入本 handler，
            // 若落入 M 态 rustsbi 则探针失败 —— Reject Condition）。
            putstr("[hivebase] guest ");
            putstr(g.name_str());
            putstr(" trap: scause=2 (illegal instruction), sepc=");
            puthex(sepc);
            putstr(", stval=");
            puthex(stval);
            putstr(", htval=");
            puthex(htval);
            putstr("\n[hivebase] VS->HS trap path CONFIRMED (handled in HS, not M)\n");
            g.state = GuestState::Dead;
            1
        }
        20 | 21 | 23 => {
            // guest-page fault：B2 越界遏制路径（G 阶段翻译失败 = 访问未映射 GPA）。
            // 显式区分指令(20)/load(21)/store(23)，stval = guest VA（satp=Bare 时即 GPA），
            // htval = faulting GPA >> 2。
            putstr("[hivebase] guest ");
            putstr(g.name_str());
            putstr(" trap: scause=");
            putdec(scause);
            putstr(" (guest-page fault: ");
            putstr(match scause {
                20 => "instruction fetch",
                21 => "load",
                _ => "store/AMO",
            });
            putstr("), sepc=");
            puthex(sepc);
            putstr(", stval(GVA)=");
            puthex(stval);
            putstr(", htval(GPA>>2)=");
            puthex(htval);
            putstr(" (GPA ");
            puthex(htval << 2);
            putstr(")\n[hivebase] out-of-bounds GPA access contained: terminating guest ");
            putstr(g.name_str());
            putstr(" (state = Dead)\n");
            g.state = GuestState::Dead;
            1
        }
        10 => {
            // ecall from VS：SBI 转发表（console / yield-done 私有约定 / TIME / SRST）
            match g.regs[17] {
                ECALL_CONSOLE_PUTCHAR => {
                    putchar(g.regs[10] as u8);
                    g.sepc = sepc + 4; // ecall 4 字节，恢复点 = 下一条指令
                    0
                }
                ECALL_CONSOLE_GETCHAR => {
                    // Task J（D47）：转发 SBI legacy console_getchar 到 M 态
                    // rustsbi（非阻塞补丁语义：字符 0..=255 / usize::MAX 无数据），
                    // 返回值原样写回 guest a0（-1 原样——内核侧 syscall 11
                    // 负责映射 NoData 结构化错误）。恢复同一 guest（返回 0），
                    // 不轮转。
                    // **W2（A4）前台独占路由**：真实字符只交付前台 ws id 的
                    // guest 内核；后台 guest 一律 NoData（-1）——输出不受
                    // 限制（putchar 照常），仅输入路由。默认前台 = ws 0
                    // （kernel guest A，D47 语义不变）。
                    // W1：RX FIFO 已使能（console.rs uart_enable_fifo，boot 期
                    // 一次）——QEMU serial 的 can_receive 由 1 字节流控变为
                    // 16 字节 FIFO 余量。交付链的 stdio fd watch 在 can_write=0
                    // 后需 accept_input re-arm：以探活读触发（DR=0 时读 RBR →
                    // QEMU RBR 读路径无条件 chr accept_input；DR=1 时跳过防
                    // 抢真实数据）。**顺序纪律：探活读必须先于 M 态 getchar**
                    // ——re-arm 触发的交付经主循环 BH 异步落地（晚于本 trap 的
                    // M 读），下一轮 getchar 自然消费；若 M 读在前，交付可落
                    // 在探活读的 LSR 检查与 RBR 读之间被 dummy 读吞掉（W1 实测
                    // 丢字节）。**W2 补充**：探活读对前后台 getchar 一律执行
                    // （不消费真实数据、保持交付链 re-arm 健康——后台 guest
                    // 的密集轮询正好维持 re-arm）；后台 guest 跳过 M 读，
                    // 数据等前台消费。
                    // S1 R8：`this_hart_may_touch_uart`（S1 恒 true：唯一
                    // hart 仍 poke，前后台一律；S2 后台 hart = false，不碰
                    // UART）+ `is_foreground_host_hart`（= current==foreground，
                    // 与重构前逐字等价）决定是否 getchar。单 hart：poke 仍
                    // 先于 getchar；后台 guest 仍 NoData。
                    let c = if crate::workspace::this_hart_may_touch_uart() {
                        crate::console::uart_poke_rx();
                        if crate::workspace::is_foreground_host_hart() {
                            crate::console::getchar()
                        } else {
                            usize::MAX
                        }
                    } else {
                        usize::MAX
                    };
                    g.regs[10] = c;
                    g.sepc = sepc + 4;
                    0
                }
                ECALL_YIELD_DONE => {
                    putstr("[hivebase] guest ");
                    putstr(g.name_str());
                    putstr(" yield-done (B1 private ecall 0x5941): state = Done\n");
                    g.state = GuestState::Done;
                    1
                }
                ECALL_WS_OPS => {
                    // W1（syscall 12）：workspace 操作组——内核只校验参数并
                    // 转发（a0=op、a1=id、a2=reserved：op 0–6/8 已校验 0，
                    // MEM-1/6 op 7/9 原样传单位数）；guest 表动态操作
                    // （list/status/create/destroy/restart/switch/self/grow/quota/shrink）
                    // 在 HS 执行（D28 职责），(err, data) 写回 guest a0/a1
                    // （TrapReturn 同款 a0/a1 传递）。恢复同一 guest（返回
                    // 0）：ws ops 来自活动 guest A，其执行流不被打断。
                    let (err, data) =
                        crate::rpc::call(crate::rpc::OP_WS, g.regs[10], g.regs[11], g.regs[12]);
                    g.regs[10] = err;
                    g.regs[11] = data;
                    g.sepc = sepc + 4;
                    0
                }
                value if value as u64 == shared::device_gateway::DEVICE_GATEWAY_EXTENSION => {
                    // DEV-1：只可能由 VS kernel 发出的 private gateway。scause=10 已
                    // 证明来源为 VS；VU ecall 由 hedeleg bit8 先交给 VS kernel，不能
                    // 直接到达本分支。workspace 由 gateway 从当前 GuestContext 反查。
                    let out = crate::device::gateway_dispatch(
                        g.regs[16] as u64,
                        [
                            g.regs[10] as u64,
                            g.regs[11] as u64,
                            g.regs[12] as u64,
                            g.regs[13] as u64,
                            g.regs[14] as u64,
                            g.regs[15] as u64,
                        ],
                    );
                    let mut i = 0;
                    while i < out.len() {
                        g.regs[10 + i] = out[i] as usize;
                        i += 1;
                    }
                    g.sepc = sepc + 4;
                    0
                }
                SBI_EID_RFENCE => {
                    // scause=10 authenticates a VS caller. `a0/a1` are a virtual-hart
                    // mask/base in the immutable workspace CPU route; HS never interprets
                    // caller bits as raw host-hart authority. M1 route is the admitted DTB
                    // identity set; C3 replaces only that route source.
                    let fid = g.regs[16];
                    let result = match fid {
                        SBI_RFENCE_REMOTE_FENCE_I => {
                            crate::mp::remote_fence_i(g.regs[10], g.regs[11])
                        }
                        SBI_RFENCE_REMOTE_SFENCE_VMA => crate::mp::remote_sfence_vma(
                            g.regs[10],
                            g.regs[11],
                            csr::read_hgatp(),
                            g.regs[12],
                            g.regs[13],
                        ),
                        SBI_RFENCE_REMOTE_SFENCE_VMA_ASID => crate::mp::remote_sfence_vma_asid(
                            g.regs[10],
                            g.regs[11],
                            csr::read_hgatp(),
                            g.regs[12],
                            g.regs[13],
                            g.regs[14],
                        ),
                        _ => Err(SBI_ERR_NOT_SUPPORTED),
                    };
                    g.regs[10] = match result {
                        Ok(_) => SBI_SUCCESS,
                        Err(error) => error,
                    };
                    g.regs[11] = 0;
                    g.sepc = sepc + 4;
                    0
                }
                SBI_EID_TIME => {
                    let fid = g.regs[16]; // a6
                    if fid == SBI_FID_SET_TIMER {
                        // F2（D44）per-guest 定时器上下文：不再直接转发 M——
                        // 更新**该 guest** 的 deadline（轮转循环按
                        // min(两个 deadline) 重编程 mtimecmp），并清其
                        // hvip.VSTIP（新定时器开始前撤销旧的注入）。
                        // 单 guest 场景（另一 guest 未运行）下行为与 D30
                        // 等价（min = 该 deadline）。
                        if !unsafe { SET_TIMER_FWD_PRINTED } {
                            unsafe { SET_TIMER_FWD_PRINTED = true };
                            putstr("[hivebase] SBI TIME set_timer forwarding (a0=");
                            puthex(g.regs[10]);
                            putstr(")\n");
                        }
                        g.timer_deadline = g.regs[10] as u64;
                        csr::write_hvip(csr::read_hvip() & !HVIP_VSTIP);
                        g.sepc = sepc + 4;
                        TRAP_ROT_SET_TIMER
                    } else {
                        putstr("[hivebase] guest ");
                        putstr(g.name_str());
                        putstr(" unknown TIME fid: a6=");
                        puthex(fid);
                        putstr(" — terminating guest (state = Dead)\n");
                        g.state = GuestState::Dead;
                        1
                    }
                }
                SBI_EID_SRST => {
                    let fid = g.regs[16];
                    if fid == SBI_FID_SRST_RESET {
                        // F2（D44）双 guest 语义：SRST 由轮转循环延迟——
                        // 记录关机请求、轮转到另一 guest 收集其证据，两 guest
                        // 均不可运行后再真正转发 M（lib.rs run_rotation）。
                        // 单 guest 场景（另一 guest 已终止）下等价于直接关机。
                        TRAP_ROT_SRST
                    } else {
                        putstr("[hivebase] guest ");
                        putstr(g.name_str());
                        putstr(" unknown SRST fid: a6=");
                        puthex(fid);
                        putstr(" — terminating guest (state = Dead)\n");
                        g.state = GuestState::Dead;
                        1
                    }
                }
                other => {
                    putstr("[hivebase] guest ");
                    putstr(g.name_str());
                    putstr(" unknown ecall: a7=");
                    puthex(other);
                    putstr(" — terminating guest (state = Dead)\n");
                    g.state = GuestState::Dead;
                    1
                }
            }
        }
        other => {
            putstr("[hivebase] guest ");
            putstr(g.name_str());
            putstr(" trap: scause=");
            puthex(other);
            putstr(", sepc=");
            puthex(sepc);
            putstr(", stval=");
            puthex(stval);
            putstr(", htval=");
            puthex(htval);
            putstr(" — terminating guest (state = Dead)\n");
            g.state = GuestState::Dead;
            1
        }
    }
}

/// 未初始化 sscratch 时落入 HS trap 入口（即 HS 自身异常，而非 guest trap）：
/// 打印诊断后停机（确定性失败信号：QEMU 挂起 → run.sh 兜底超时）。
/// 注意：guest trap 路径进入本函数前已恢复 host frame，HS 栈有效。
#[no_mangle]
extern "C" fn hs_unexpected_trap(scause: usize, sepc: usize) -> ! {
    putstr("[hivebase] unexpected HS trap (sscratch not set): scause=");
    puthex(scause);
    putstr(", sepc=");
    puthex(sepc);
    putstr(" — halting\n");
    halt();
}
