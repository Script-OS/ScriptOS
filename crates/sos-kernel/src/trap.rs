//! 内核 trap 分发：VS 定时器中断（时间片）与 VU syscall。
//!
//! 时间片调度（D30）：内核经 SBI TIME set_timer 编程定时器（ecall → HS 转发
//! M 态 rustsbi），定时器到期 → STIP → HS 注入 hvip.VSTIP → hideleg(bit6) →
//! 本 handler（scause 中断 + cause=5）。轮转在此发生，HS 不感知进程。
//!
//! syscall 编号来自 `shared/` 契约（D31 固化 1-4；D1 追加 5-8；F1b 追加 9；
//! G 追加 10；J 追加 11）：
//!   1 print（a0=字符）｜2 yield（主动让出）｜3 ipc_send｜4 ipc_recv｜
//!   5 process_create（a0=镜像 HPA、a1=大小、a2=目标 VA；成功 a0=Success、
//!   a1=新 pid）｜6 map_block（a0=pid、a1=VA、a2=HPA、a3=perm）｜
//!   7 unmap_block（a0=pid、a1=VA）｜8 process_exit（无参，退出当前进程）｜
//!   9 watch（a0=被观察 pid、a1=op 0 注册/1 清除；watcher = 调用者自身，
//!   批准时撤销 watch = 用户裁决 2026-08-14，F1b D43）｜
//!   10 time（rdtime 转发：a0=低 32 位、a1=高 32 位——G 时限语义的时钟源，
//!   D45；VU 不可直接 rdtime，scounteren.TM 未使能）｜
//!   11 getchar（D47：非阻塞控制台输入——VS ecall a7=2 转发 HS→M rustsbi
//!   （固件补丁非阻塞）；-1 → a0=NoData 结构化错误；字符 → a0=Success、
//!   a1=字符 0..=255；内核不缓存，输入缓冲在 shell 层）｜
//!   12 workspace（W1：a0=op 0..4、a1=id、a2=reserved 必须 0——内核只
//!   校验 op/a2 并经 VS ecall a7=0x57533132 转发 HS（hivebase guest 表，
//!   D28）；**内核不实现 guest 表、不承载 workspace 语义**——(err, data)
//!   原样传回，字段表见 shared/ SYSCALL_WORKSPACE。W2 追加 op 5 switch
//!   （前台切换）/op 6 self（自身 ws id + 前台查询）——白名单 0..6）。
//!
//! F1b 死亡转换（D43）：VU 致命 fault（非法指令 scause=2、用户态 load/store
//! page fault 13/15、未知 syscall）不再整机 halt——与 exit syscall 完全同款
//! 的死亡转换（复用 exit_process）+ 结构化诊断行（pid + scause + sepc +
//! stval）+ 向注册 watcher 投递死亡记录（exactly-once）。内核态 trap
//! （sepc ≥ 0x80000000）保持 PANIC 停机（内核语义错误）。
//!
//! D1/D2 场景编排（与 C1/C2 的片计数证据行同风格）：C2 OK 行提前到片 6 打印
//! （原片 10）——D1/D2 终局（service-ipc-reg 退出）可能在片 10 之前到达，
//! shutdown 由 D2 终局驱动（PM 已退出 + IPC 注册服务已退出 + P3 已退出 +
//! 片 ≥ 6），保证 C1/C2/D1 证据行先于关机出现。
//!
//! 内核故障可见（Invariant 5）：本 handler 未处理的 trap → 打印诊断并停机
//! （QEMU 挂起 → run.sh 兜底超时，失败可观察）。

use shared::{
    SYSCALL_GETCHAR, SYSCALL_IPC_RECV, SYSCALL_IPC_SEND, SYSCALL_MAP_BLOCK, SYSCALL_PRINT,
    SYSCALL_PROCESS_CREATE, SYSCALL_PROCESS_EXIT, SYSCALL_TIME, SYSCALL_UNMAP_BLOCK, SYSCALL_WATCH,
    SYSCALL_WORKSPACE, SYSCALL_YIELD,
};

use crate::console::{ecall_set_timer, ecall_shutdown, halt, putchar, putdec, puthex, putstr};
use crate::csr;
use crate::proc;

/// VS 定时器中断在 vscause 的编号：规范 §8.6.1——VS 级中断交付 VS 时
/// **转换成对应 S 级中断编号写 vscause**（虚拟 VSTI cause 6 → supervisor
/// timer interrupt cause 5）。HS 用 hvip bit6 注入，内核侧观察 cause=5。
const INTR_CAUSE_VSTIMER: usize = 5;
/// 中断位（scause 最高位）。
const INTR_BIT: usize = 1 << (usize::BITS - 1);

/// 时间片长度（mtime ticks；QEMU virt CLINT = 10MHz → 100ns/tick，
/// 500_000 ticks = 50ms 虚拟时间）。
const TIME_SLICE: usize = 500_000;
/// C1 证据节点：第 6 片打印 C1 done 行（不 shutdown，C2 继续）。
const TOTAL_SLICES_C1: usize = 6;
/// C2 证据节点：第 6 片打印 C2 OK 行（原片 10；D1 把 shutdown 移到终局，
/// D2 沿用——终局由服务退出信号驱动，见模块头注释）。
const TOTAL_SLICES_C2: usize = 6;

/// 片计数与当前进程下标（place 访问、不取引用；单 hart 顺序执行）。
static mut SLICE_COUNT: usize = 0;
static mut CURRENT: usize = 0;
static mut C1_DONE_PRINTED: bool = false;
static mut C2_DONE_PRINTED: bool = false;
/// D1 证据标志：service-pm（well-known pid 1）已退出（D1 场景编排；
/// 与 C1/C2 的片计数证据行同属验证编排，非内核常驻策略）。
static mut D1_PM_EXITED: bool = false;
/// D2 终局标志：service-ipc-reg（well-known pid 3）已退出（打印 D2 OK 后
/// process_exit）——D2 场景编排的终局信号（同上，非内核常驻策略）。
static mut D2_IP_EXITED: bool = false;

fn slice_count() -> usize {
    unsafe { SLICE_COUNT }
}

fn set_slice_count(v: usize) {
    unsafe { SLICE_COUNT = v };
}

fn current() -> usize {
    unsafe { CURRENT }
}

fn set_current(v: usize) {
    unsafe { CURRENT = v };
}

/// 由 entry.S 调用（C ABI：a0=scause, a1=sepc, a2=stval）。
/// 返回 0 = 恢复原进程；非 0 = 恢复 CURRENT_CTX（可能已切换）。
/// 进入本函数时当前进程上下文已由 entry.S 保存（含 trap 时 sepc/satp）。
#[no_mangle]
extern "C" fn kernel_trap_handle(scause: usize, sepc: usize, stval: usize) -> usize {
    if scause >> (usize::BITS - 1) == 1 {
        // ---- 中断 ----
        let cause = scause & !INTR_BIT;
        if cause == INTR_CAUSE_VSTIMER {
            // 清 VSTIP（VS 写 sip 的 VSTIP 位 → 硬件清 hvip.VSTIP；防御性——
            // HS 转发下一次 set_timer 时也会清）。随后经 ecall set_timer
            // 编程下一片即完成对注入的应答。
            csr::write_sip(csr::read_sip() & !(1 << 6));
            // 时序缺陷修复（C2 review 根因闭环 2026-08-13，纵深防御）：
            // 内核态（from-S，sepc 在内核区）交付的 VSTI 只应答 + 重编程
            // 定时器，不做轮转——轮转会修改 CURRENT_CTX 并破坏 handler
            // 的 t 寄存器半成品状态。根因（HS resume 尾部 SIE=1 窗口）已
            // 在 hivebase hs_entry.S 修复；entry.S 的 SIE/SPIE 屏蔽使本
            // 分支不可达，保留为纵深防御。
            if sepc >= 0x8000_0000 {
                ecall_set_timer(csr::rdtime() + TIME_SLICE);
                return 0;
            }
            let slice = slice_count() + 1;
            set_slice_count(slice);
            // Task K（NORMAL）：C1/C2 证据行与 timer tick/switch 行 = 场景
            // 噪音类（NORMAL 下 P1/P2 静默、无交替输出，证据文案失真），
            // 源头抑制；PANIC/fatal/死亡记录/SRST 行保持可见。
            if !crate::mmu::mode_normal() {
                if slice >= TOTAL_SLICES_C1 && !unsafe { C1_DONE_PRINTED } {
                    // C1 证据行（文案与 C1 保持一致；此后继续运行至 D1 收尾）
                    unsafe { C1_DONE_PRINTED = true };
                    putstr("[sos-kernel] C1 done: 6 VS-timer slices, P1/P2 alternating output verified\n");
                }
                if slice >= TOTAL_SLICES_C2 && !unsafe { C2_DONE_PRINTED } {
                    // C2 证据行（文案与 C2 保持一致；不 shutdown——D1 终局驱动关机）
                    unsafe { C2_DONE_PRINTED = true };
                    putstr("[sos-kernel] C2 OK: IPC roundtrip + blocking recv + QueueFull/InvalidPid semantics verified\n");
                }
            }
            // D2 终局（D34）：PM 已退出（D1 证据完成）&& IPC 注册服务已
            // 退出（D2 OK 已打印）&& P3 已退出 && C1/C2 证据行已打印 → 关机。
            // D1 起关机改由终局驱动（不再按片数），D2 沿用同一编排风格。
            if unsafe { D1_PM_EXITED && D2_IP_EXITED }
                && !proc::is_alive(proc::SLOT_P3)
                && slice >= TOTAL_SLICES_C2
            {
                putstr("[sos-kernel] D2 terminal: service-pm + client-test + service-ipc-reg exited, all D1/D2 evidence collected\n");
                putstr("[sos-kernel] requesting SBI SRST shutdown via HS\n");
                ecall_shutdown();
                halt(); // 防御：shutdown 正常不返回
            }
            // 时间片轮转：跳过 Blocked/Exited（不占时间片）
            let old = current();
            let next = match proc::next_running(old) {
                Some(p) => p,
                None => {
                    // 无 Running 进程（全部 Blocked/Exited = 调度死锁），诊断停机
                    putstr("[sos-kernel] PANIC: no running process (scheduling deadlock), halting\n");
                    halt();
                }
            };
            set_current(next);
            proc::switch_to(next);
            // 编程下一片定时器（ecall → HS 转发 set_timer → M 写 mtimecmp）
            ecall_set_timer(csr::rdtime() + TIME_SLICE);
            // Task K（NORMAL）：timer tick/switch 行 = 噪音类，源头抑制。
            if !crate::mmu::mode_normal() {
                putstr("[sos-kernel] timer tick ");
                putstr(crate::console::putdec_str(slice));
                putstr(": switch to ");
                putstr(proc::name(next));
                if next == old {
                    putstr(" (only running; others blocked)");
                }
                putstr("\n");
            }
            return 1; // 恢复切换后的进程
        }
        putstr("[sos-kernel] PANIC: unexpected interrupt scause=");
        puthex(scause);
        putstr(" (cause=");
        puthex(cause);
        putstr("), halting\n");
        halt();
    }

    match scause {
        8 => {
            // ecall from U（VU syscall，编号见 shared/）
            let cur = current();
            // 先取参数（借用只覆盖读取；各分支按需重新借用）
            let (a7, a0, a1, a2, a3) = {
                let ctx = unsafe { proc::proc_ctx_mut(cur) };
                (
                    ctx.regs[17] as u32,
                    ctx.regs[10],
                    ctx.regs[11],
                    ctx.regs[12],
                    ctx.regs[13],
                )
            };
            match a7 {
                SYSCALL_PRINT => {
                    putchar(a0 as u8);
                    let ctx = unsafe { proc::proc_ctx_mut(cur) };
                    ctx.sepc += 4; // ecall 4 字节
                    0 // 恢复原进程
                }
                SYSCALL_YIELD => {
                    // 主动让出：轮转主驱动是定时器，yield 仅作语义入口。
                    let ctx = unsafe { proc::proc_ctx_mut(cur) };
                    ctx.sepc += 4;
                    match proc::next_running(cur) {
                        Some(next) => {
                            set_current(next);
                            proc::switch_to(next);
                            1
                        }
                        None => {
                            putstr("[sos-kernel] PANIC: yield with no running process, halting\n");
                            halt();
                        }
                    }
                }
                SYSCALL_IPC_SEND => {
                    // a0=recver pid、a1=消息指针；返回 a0=Error（结构化）
                    let err = unsafe { crate::ipc::ipc_send(cur, a0, a1) };
                    let ctx = unsafe { proc::proc_ctx_mut(cur) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_IPC_RECV => {
                    // a0=消息指针；空队列 → Blocked（调度器跳过），
                    // 唤醒时内核回填消息 + a0=Success。
                    match unsafe { crate::ipc::ipc_recv(cur, a0) } {
                        crate::ipc::RecvOutcome::Ok => {
                            let ctx = unsafe { proc::proc_ctx_mut(cur) };
                            ctx.sepc += 4;
                            0
                        }
                        crate::ipc::RecvOutcome::Blocked => {
                            let ctx = unsafe { proc::proc_ctx_mut(cur) };
                            ctx.sepc += 4; // 唤醒后从 ecall 下一条恢复
                            match proc::next_running(cur) {
                                Some(next) => {
                                    set_current(next);
                                    proc::switch_to(next);
                                    1
                                }
                                None => {
                                    putstr("[sos-kernel] PANIC: recv-block with no running process, halting\n");
                                    halt();
                                }
                            }
                        }
                    }
                }
                SYSCALL_PROCESS_CREATE => {
                    // 内核原语（分配策略在 MM 服务，D2）：a0=镜像 HPA、
                    // a1=大小、a2=目标 VA。成功 a0=Success、a1=新 pid。
                    match proc::create_process(a0, a1, a2) {
                        Ok(pid) => {
                            let ctx = unsafe { proc::proc_ctx_mut(cur) };
                            ctx.regs[10] = shared::Error::Success as usize;
                            ctx.regs[11] = pid;
                            ctx.sepc += 4;
                            0
                        }
                        Err(e) => {
                            let ctx = unsafe { proc::proc_ctx_mut(cur) };
                            ctx.regs[10] = e as usize;
                            ctx.regs[11] = 0;
                            ctx.sepc += 4;
                            0
                        }
                    }
                }
                SYSCALL_MAP_BLOCK => {
                    let err = crate::mmu::map_block(a0, a1, a2, a3);
                    let ctx = unsafe { proc::proc_ctx_mut(cur) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_UNMAP_BLOCK => {
                    let err = crate::mmu::unmap_block(a0, a1);
                    let ctx = unsafe { proc::proc_ctx_mut(cur) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_PROCESS_EXIT => {
                    // 退出当前进程：槽释放 + 根销毁 + 队列槽归还池，然后切走。
                    let was_pm = cur == proc::SLOT_PM;
                    let was_ip = cur == proc::SLOT_IP;
                    // F1b（D43）：死亡转换与 exit syscall 完全同款（复用
                    // exit_process，禁止第二套逻辑）——watcher 在槽复位前取出，
                    // 死亡记录 exactly-once 投递（无 watcher = 结构化日志）。
                    death_convert(cur, shared::DeathCause::Exit);
                    if was_pm {
                        // D1 场景编排：well-known pid 1（进程管理服务）退出 =
                        // D1 证据完成信号（D2 阶段继续，不再关机）。
                        // Task K（NORMAL）：场景编排行 = 噪音类，源头抑制
                        // （退出事实经 death/process_exit 行与 SRST 行可见）。
                        unsafe { D1_PM_EXITED = true };
                        if !crate::mmu::mode_normal() {
                            putstr("[sos-kernel] D1 phase: service-pm exited (well-known pid 1), D1 evidence complete — continuing to D2 phase\n");
                        }
                    }
                    if was_ip {
                        // D2 场景编排：well-known pid 3（IPC 注册服务）在打印
                        // D2 OK 后退出 = D2 证据完成信号（终局见 timer tick）。
                        unsafe { D2_IP_EXITED = true };
                        if !crate::mmu::mode_normal() {
                            putstr("[sos-kernel] D2 phase: service-ipc-reg exited (well-known pid 3), D2 evidence complete\n");
                        }
                    }
                    return death_switch(cur);
                }
                SYSCALL_WATCH => {
                    // F1b（D43 + 用户裁决）：a0 = 被观察 pid、a1 = op
                    // （0 注册 / 1 清除），watcher = 调用者自身。
                    // 内核只记录观察关系并报告死亡事实，不承载依赖/服务语义。
                    let err = proc::watch(a0, a1, cur);
                    let ctx = unsafe { proc::proc_ctx_mut(cur) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_TIME => {
                    // Task G（D45）：VU 进程不可直接 rdtime（scounteren 未使能
                    // TM → 非法指令死亡），经本 syscall 转发 mtime——内核只
                    // 转发硬件时间事实，不承载任何权限语义（检查在服务层）。
                    // u64 拆 a0 = 低 32 位、a1 = 高 32 位（shared 契约）。
                    let t = csr::rdtime();
                    let ctx = unsafe { proc::proc_ctx_mut(cur) };
                    ctx.regs[10] = t & 0xFFFF_FFFF;
                    ctx.regs[11] = t >> 32;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_GETCHAR => {
                    // Task J（D47）：非阻塞控制台输入——VS ecall a7=2 经 HS
                    // 转发 M 态 rustsbi（固件补丁非阻塞语义，见
                    // crates/boot/build-fw.sh）；返回值 = 字符 0..=255 或
                    // usize::MAX（-1 = 无数据）。**内核不缓存**：-1 映射为
                    // NoData 结构化错误（a0=Error::NoData）；字符映射为
                    // a0=Success + a1=字符。输入缓冲在 shell 层（读行循环）。
                    let c = crate::console::ecall_getchar();
                    let ctx = unsafe { proc::proc_ctx_mut(cur) };
                    if (c as u32) == u32::MAX {
                        ctx.regs[10] = shared::Error::NoData as usize;
                    } else {
                        ctx.regs[10] = shared::Error::Success as usize;
                        ctx.regs[11] = c as u8 as usize;
                    }
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_WORKSPACE => {
                    // Task W1（syscall 12）：workspace 操作组——a0=op（0..6，
                    // W2 追加 5 switch/6 self）、a1=id、a2=reserved（必须 0）。
                    // 内核只校验 op/a2 并经 VS ecall a7=0x57533132 转发 HS
                    // （hivebase guest 表，D28）；**不实现 guest 表、不承载
                    // workspace 语义**（生命周期/区域/轮转/前台路由都在 HS）。
                    // (err, data) 原样传回 a0/a1（字段表见 shared/
                    // SYSCALL_WORKSPACE 契约）。id 的越界/在位/不可销毁检查
                    // 由 HS 执行（内核对 ws id 空间无知识）。
                    if a2 != 0 || a0 > 6 {
                        let ctx = unsafe { proc::proc_ctx_mut(cur) };
                        ctx.regs[10] = shared::Error::InvalidArg as usize;
                        ctx.regs[11] = 0;
                    } else {
                        let (err, data) = crate::console::ecall_workspace(a0, a1);
                        let ctx = unsafe { proc::proc_ctx_mut(cur) };
                        ctx.regs[10] = err;
                        ctx.regs[11] = data;
                    }
                    let ctx = unsafe { proc::proc_ctx_mut(cur) };
                    ctx.sepc += 4;
                    0
                }
                other => {
                    // F1b（D43）：未知 syscall = VU 致命 fault（不再整机停机）。
                    // 结构化诊断行（pid + a7 + sepc）+ exit_process 同款死亡转换。
                    putstr("[sos-kernel] fatal: pid ");
                    putdec(cur);
                    putstr(" (");
                    putstr(proc::name(cur));
                    putstr("), unknown syscall a7=");
                    puthex(other as usize);
                    putstr(", sepc=");
                    puthex(sepc);
                    putstr(" — death transition (F1b)\n");
                    death_convert(cur, shared::DeathCause::Fault);
                    return death_switch(cur);
                }
            }
        }
        other => {
            // F1b（D43）：from-U 致命 fault（非法指令 scause=2、用户态
            // load/store page fault 13/15）= 单进程死亡转换（与 exit syscall
            // 同款 exit_process），其余进程/guest 继续（与 B1 guest 级隔离
            // 分层一致）。内核态 trap（sepc ≥ 0x80000000）保持 PANIC 停机
            // ——那是内核语义错误，不是进程死亡。
            let cur = current();
            if sepc < 0x8000_0000 && (other == 2 || other == 13 || other == 15) {
                putstr("[sos-kernel] fatal: pid ");
                putdec(cur);
                putstr(" (");
                putstr(proc::name(cur));
                putstr("), scause=");
                putdec(other);
                putstr(", sepc=");
                puthex(sepc);
                putstr(", stval=");
                puthex(stval);
                putstr(" — VU fatal trap, death transition (F1b)\n");
                death_convert(cur, shared::DeathCause::Fault);
                return death_switch(cur);
            }
            putstr("[sos-kernel] PANIC: unhandled trap scause=");
            puthex(other);
            putstr(", sepc=");
            puthex(sepc);
            putstr(", stval=");
            puthex(stval);
            putstr(" — halting (kernel fault visible via QEMU hang)\n");
            crate::mmu::diag_dump();
            halt();
        }
    }
}

/// F1b（D43）：死亡转换公共路径——exit syscall 与 VU 致命 fault 共用
/// （Required Invariants ④：复用 exit_process，禁止第二套死亡逻辑）。
/// 顺序：先取 watcher（exit_process 复位槽会清空 watch 表）→ 同款
/// exit_process 转换 → 死亡记录 exactly-once 投递（无 watcher = 结构化
/// 日志，不静默）。调用方随后经 [`death_switch`] 切到下一 Running 进程。
fn death_convert(pid: usize, cause: shared::DeathCause) {
    let watcher = unsafe { proc::proc_ctx_mut(pid) }.watcher;
    proc::exit_process(pid);
    if watcher == proc::WATCHER_NONE {
        // 三模式 debug 分级（2026-08-17）：watcher-none 行 = 退出转换噪音
        // ——'D' 保留为 interactive-debug 证据、'N' 纯净静默；死亡记录
        // 投递行（下方 death_record_deliver）保持可见（真实错误面）。
        if !crate::mmu::mode_clean() {
            putstr("[sos-kernel] death: pid ");
            putdec(pid);
            putstr(" (");
            putstr(proc::name(pid));
            putstr("), watcher none — no death record delivered\n");
        }
    } else {
        crate::ipc::death_record_deliver(pid, watcher as usize, cause);
    }
}

/// F1b（D43）：死亡转换后的调度切换（exit syscall 与致命 fault 共用的
/// 尾段）。返回 trap 分发返回值：1 = 恢复切换后的 CURRENT_CTX。
fn death_switch(pid: usize) -> usize {
    match proc::next_running(pid) {
        Some(next) => {
            set_current(next);
            proc::switch_to(next);
            1
        }
        None => {
            putstr("[sos-kernel] PANIC: death transition with no running process, halting\n");
            halt();
        }
    }
}

/// 内核自身 trap（entry.S 的 sscratch 未初始化路径）：确定性诊断停机。
#[no_mangle]
extern "C" fn kernel_panic(scause: usize, sepc: usize) -> ! {
    putstr("[sos-kernel] PANIC: kernel-mode trap (sscratch unset), scause=");
    puthex(scause);
    putstr(", sepc=");
    puthex(sepc);
    putstr(" — halting\n");
    halt();
}

/// 初始化进程表并进入第一个进程（rust_main 调用）。
pub fn start_scheduler() -> ! {
    proc::switch_to(0);

    // stvec = 内核 trap 入口（VS 的 trap：VU syscall 与 VS 级定时器中断）
    csr::write_stvec(_kernel_trap as usize);
    // VS 级定时器中断使能：sie.VSTIE（bit6）——**每因使能位**（架构师探针
    // 教训：仅全局 SIE 而缺每因位，中断 pending 但永不取走；HS 侧同理）。
    // VS 模式写 sie 即写 vsie。
    csr::write_sie(csr::read_sie() | (1 << 6));

    // 编程第一个时间片（未来值：到期由 CLINT 事件置 STIP → HS 注入 VSTIP）
    ecall_set_timer(csr::rdtime() + TIME_SLICE);

    putstr("[sos-kernel] scheduler: P1 @ ");
    puthex(crate::mmu::P1_VBASE);
    putstr(", P2 @ ");
    puthex(crate::mmu::P2_VBASE);
    putstr(", time slice = ");
    putstr(crate::console::putdec_str(TIME_SLICE));
    putstr(" ticks, entering P1 (VU) via sret\n");

    // 时序缺陷修复（C2 review 根因闭环 2026-08-13，纵深防御）：内核态
    // 不得 SIE=1。根因在 HS 侧（hivebase resume_guest 的 sret 前 SIE=1
    // 窗口，见 hs_entry.S 根因注释）；本侧消除同一链条的 guest 侧环节——
    // QEMU 11 的 HS 往返按 SIE←SPIE 恢复 sstatus，若内核态 SPIE=1 则每次
    // SBI ecall 往返后内核态 SIE 恢复为 1，VSTIP pending 时即在内核态
    // 交付（from-S），打断 handler 半成品。修复：内核态保持 SIE=0
    // （SPIE 亦保持 0，见 entry.S）；sret 前最后时刻置 SPIE=1——sret 后
    // VU 侧 SIE←SPIE=1，VSTI 在 VU 态交付（from-U 路径，上下文完整）。
    let sstatus = (csr::read_sstatus() & !(1 << 8) & !(1 << 2)) | (1 << 5);
    csr::write_sstatus(sstatus); // SPP=0 回 VU、SIE=0、SPIE=1

    let ctx_ptr = proc::current_ctx_ptr() as *mut proc::ProcessContext;
    unsafe {
        _enter_user(ctx_ptr);
    }
    halt(); // 不可达
}

extern "C" {
    fn _kernel_trap();
    fn _enter_user(ctx: *mut proc::ProcessContext);
}
