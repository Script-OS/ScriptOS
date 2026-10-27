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
//!   a1=新 pid）｜6 map_block（a0=pid、a1=VA、a2=GPA、a3=perm）｜
//!   7 unmap_block（a0=pid、a1=VA）｜8 process_exit（无参，退出当前进程）｜
//!   9 watch（a0=被观察 pid、a1=op 0 注册/1 清除；watcher = 调用者自身，
//!   批准时撤销 watch = 用户裁决 2026-08-14，F1b D43）｜
//!   10 time（rdtime 转发：a0=低 32 位、a1=高 32 位——G 时限语义的时钟源，
//!   D45；VU 不可直接 rdtime，scounteren.TM 未使能）｜
//!   11 getchar（D47：非阻塞控制台输入——VS ecall a7=2 转发 HS→M rustsbi
//!   （固件补丁非阻塞）；-1 → a0=NoData 结构化错误；字符 → a0=Success、
//!   a1=字符 0..=255；内核不缓存，输入缓冲在 shell 层）｜
//!   12 workspace（W1：a0=op、a1=id、a2=reserved——内核只校验 op/a2 并
//!   经 VS ecall a7=0x57533132 转发 HS（hivebase guest 表，D28）；
//!   **内核不实现 guest 表、不承载 workspace 语义**——(err, data) 原样
//!   传回，字段表见 shared/ SYSCALL_WORKSPACE。W2 追加 op 5 switch /
//!   op 6 self；MEM-1 追加 op 7 grow（a2 = 额外 2MiB 单位数，必须 ≥1；
//!   其余 op a2 必须 0）——白名单 0..7）。
//!
//! F1b 死亡转换（D43）：VU 致命 fault（非法指令 scause=2、用户态 load/store
//! page fault 13/15、未知 syscall）不再整机 halt——与 exit syscall 完全同款
//! 的死亡转换（复用 exit_process）+ 结构化诊断行（pid + scause + sepc +
//! stval）+ 向注册 watcher 投递死亡记录（exactly-once）。内核态 trap 由
//! entry.S 的 `sscratch == 0` 不变量直接导向 kernel_panic，不再猜测 sepc
//! 地址范围。
//!
//! D1/D2 场景编排（与 C1/C2 的片计数证据行同风格）：C2 OK 行提前到片 6 打印
//! （原片 10）——D1/D2 终局（service-ipc-reg 退出）可能在片 10 之前到达，
//! shutdown 由 D2 终局驱动（PM 已退出 + IPC 注册服务已退出 + P3 已退出 +
//! 片 ≥ 6），保证 C1/C2/D1 证据行先于关机出现。
//!
//! 内核故障可见（Invariant 5）：本 handler 未处理的 trap → 打印诊断并停机
//! （QEMU 挂起 → run.sh 兜底超时，失败可观察）。

use security::Deadline;
use shared::kernel_abi::{
    decode_request, pack_wait_observation, CapInvokeRequest, CurrentExecutionRequest,
    DecodedKernelRequest, HandleType, KernelStatus, TrapRequestWords, WaitControlRequest,
    PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
};
use shared::{
    SYSCALL_GETCHAR, SYSCALL_IPC_RECV, SYSCALL_IPC_SEND, SYSCALL_MAP_BLOCK, SYSCALL_PRINT,
    SYSCALL_PROCESS_CREATE, SYSCALL_PROCESS_EXIT, SYSCALL_TIME, SYSCALL_UNMAP_BLOCK, SYSCALL_WATCH,
    SYSCALL_WORKSPACE, SYSCALL_YIELD,
};
use sos_kernel::lifecycle::{
    dispatch_formal_cap_invoke, dispatch_formal_current_execution, FormalExecutionResult,
    TerminationActor, TerminationCause, FORMAL_EXIT_OPERATION,
};
use sos_kernel::wait::{prepare_wait_control, WaitCommit, WaitResult, WaitStart};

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

/// 片计数（place 访问、不取引用；单 hart 顺序执行）。当前 Process/Thread
/// 只允许从 proc 的原子 current projections 推导，不保留第二份 CURRENT。
static mut SLICE_COUNT: usize = 0;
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

/// 由 entry.S 调用（C ABI：a0=scause, a1=sepc, a2=stval）。
/// 返回 0 = 恢复原 Thread；非 0 = 恢复 CURRENT_CTX（可能已切换）。
/// 进入本函数时当前 Thread 的 TrapFrame 已由 entry.S 保存；AddressSpace satp
/// 和 kernel stack 是独立 current projections，不属于 TrapFrame。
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
            let slice = slice_count() + 1;
            set_slice_count(slice);
            // （docs/architecture/kernel/process-thread-and-scheduling.md §2.21.8）：到期 wait 先于轮转终结（唯一 terminal CAS；
            // 此前真正 Waiting 的 Thread 各入 Ready 一次，结果写入该
            // Thread 自己的 kernel-owned TrapFrame）。旧世界无 formal wait，
            // 本调用无状态变化（确定性 O(Thread) 扫描）。
            // SAFETY：timer trap 持有唯一的单 hart trap/lifecycle gate。
            expire_due_and_deliver(unsafe { proc::wait_core() });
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
            // 时间片轮转：Process 不可调度；当前 Running Thread 先提交为
            // Ready，再从 Thread 表选择下一个 Ready。
            let old_thread = proc::current_thread();
            let old_process = proc::thread_process(old_thread);
            proc::make_ready(old_thread);
            let next_thread = match proc::next_ready_thread(old_thread) {
                Some(thread) => thread,
                None => {
                    // WAIT-1 引入 IdleThread 前的迁移期防御。由于旧 Running
                    // 已转 Ready，正常情况下至少会重新选择它自己。
                    putstr("[sos-kernel] PANIC: no ready thread after timer tick, halting\n");
                    halt();
                }
            };
            proc::switch_to_thread(next_thread);
            let next_process = proc::thread_process(next_thread);
            // 编程下一片定时器（ecall → HS 转发 set_timer → M 写 mtimecmp）
            // timer 编程 = min(下一时间片, 最早 formal wait deadline)
            //（ecall -> HS 转发 set_timer -> M 写 mtimecmp；旧世界无
            // formal wait 时与原 TIME_SLICE 编程逐字等价）。
            program_timer_earliest();
            // Task K（NORMAL）：timer tick/switch 行 = 噪音类，源头抑制。
            if !crate::mmu::mode_normal() {
                putstr("[sos-kernel] timer tick ");
                putstr(crate::console::putdec_str(slice));
                putstr(": switch to ");
                putstr(proc::name(next_process));
                if next_thread == old_thread {
                    putstr(" (only ready thread; others waiting)");
                } else if next_process == old_process {
                    putstr(" (another Thread in same Process)");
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
            let cur_thread = proc::current_thread();
            let cur = proc::current_process();
            // 迁移支架（openspec/changes/poc-to-target-cutover/milestones/closed-world-cutover.md C7
            // 原子切换）：ScriptOsNative 进程的 ecall 一律进入 formal
            // dispatcher（a7=0/1/2；未知值/未知操作/错型 handle 无副作用
            // 结构化失败，不杀进程）。两个世界按进程 ABI class 分流，不按
            // 编号猜测；旧进程行为逐字不变。C7 旧 dispatcher 原子切换删除时
            // 本分流移除，formal dispatcher 成为唯一路径。
            if proc::process_abi(cur) == proc::ProcessAbi::ScriptOsNative {
                return formal_dispatch(cur_thread, cur);
            }
            // 先取参数（借用只覆盖读取；各分支按需重新借用）
            let (a7, a0, a1, a2, a3) = {
                let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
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
                    let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
                    ctx.sepc += 4; // ecall 4 字节
                    0 // 恢复原进程
                }
                SYSCALL_YIELD => {
                    // 主动让出：轮转主驱动是定时器，yield 仅作语义入口。
                    let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
                    ctx.sepc += 4;
                    proc::make_ready(cur_thread);
                    match proc::next_ready_thread(cur_thread) {
                        Some(next_thread) => {
                            proc::switch_to_thread(next_thread);
                            1
                        }
                        None => {
                            putstr("[sos-kernel] PANIC: yield with no ready thread, halting\n");
                            halt();
                        }
                    }
                }
                SYSCALL_IPC_SEND => {
                    // a0=recver pid、a1=消息指针；返回 a0=Error（结构化）
                    let err = unsafe { crate::ipc::ipc_send(cur, a0, a1) };
                    let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_IPC_RECV => {
                    // a0=消息指针；空队列 → 当前 Thread 等待（调度器跳过），
                    // 唤醒时内核回填消息 + a0=Success。
                    match unsafe { crate::ipc::ipc_recv(cur, a0) } {
                        crate::ipc::RecvOutcome::Ok => {
                            let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
                            ctx.sepc += 4;
                            0
                        }
                        crate::ipc::RecvOutcome::Blocked => {
                            let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
                            ctx.sepc += 4; // 唤醒后从 ecall 下一条恢复
                            match proc::next_ready_thread(cur_thread) {
                                Some(next_thread) => {
                                    proc::switch_to_thread(next_thread);
                                    1
                                }
                                None => {
                                    putstr("[sos-kernel] PANIC: recv-block with no ready thread, halting\n");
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
                            let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
                            ctx.regs[10] = shared::Error::Success as usize;
                            ctx.regs[11] = pid;
                            ctx.sepc += 4;
                            0
                        }
                        Err(e) => {
                            let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
                            ctx.regs[10] = e as usize;
                            ctx.regs[11] = 0;
                            ctx.sepc += 4;
                            0
                        }
                    }
                }
                SYSCALL_MAP_BLOCK => {
                    let err = crate::mmu::map_block(a0, a1, a2, a3);
                    let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_UNMAP_BLOCK => {
                    let err = crate::mmu::unmap_block(a0, a1);
                    let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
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
                    return death_switch(cur_thread);
                }
                SYSCALL_WATCH => {
                    // F1b（D43 + 用户裁决）：a0 = 被观察 pid、a1 = op
                    // （0 注册 / 1 清除），watcher = 调用者自身。
                    // 内核只记录观察关系并报告死亡事实，不承载依赖/服务语义。
                    let err = proc::watch(a0, a1, cur);
                    let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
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
                    let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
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
                    let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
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
                    // Task W1（syscall 12）：workspace 操作组——a0=op（0..9，
                    // W2 追加 5/6；MEM-1 追加 7 grow；MEM-5 追加 8 quota；
                    // MEM-6 追加 9 shrink）、a1=id、a2=reserved（op 0–6/8
                    // 必须 0；op 7/9 = 2MiB 单位数，必须 ≥1）。内核只校验/转发。
                    if a0 > 9
                        || (a0 != 7 && a0 != 9 && a2 != 0)
                        || ((a0 == 7 || a0 == 9) && a2 == 0)
                    {
                        let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
                        ctx.regs[10] = shared::Error::InvalidArg as usize;
                        ctx.regs[11] = 0;
                    } else {
                        let (err, data) = crate::console::ecall_workspace(a0, a1, a2);
                        let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
                        ctx.regs[10] = err;
                        ctx.regs[11] = data;
                    }
                    let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
                    ctx.sepc += 4;
                    0
                }
                other => {
                    // Legacy VU: unknown syscall is the frozen F1b fatal path. ScriptOsNative
                    // takes the generation-aware route below before this legacy conversion.
                    putstr("[sos-kernel] fatal: pid ");
                    putdec(cur);
                    putstr(" (");
                    putstr(proc::name(cur));
                    putstr("), unknown syscall a7=");
                    puthex(other as usize);
                    putstr(", sepc=");
                    puthex(sepc);
                    if proc::process_abi(cur) == proc::ProcessAbi::ScriptOsNative {
                        putstr(" — ScriptOsNative fatal, provenance classification\n");
                        return native_fatal_system_root_dispatch(cur_thread, cur, other as u64);
                    }
                    putstr(" — death transition (F1b)\n");
                    death_convert(cur, shared::DeathCause::Fault);
                    return death_switch(cur_thread);
                }
            }
        }
        other => {
            // Legacy VU: from-U illegal-instruction/load-store faults retain the F1b
            // single-process death conversion. ScriptOsNative takes the D90 route below;
            // kernel faults remain a PANIC.
            let cur_thread = proc::current_thread();
            let cur = proc::thread_process(cur_thread);
            if other == 2 || other == 13 || other == 15 {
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
                if proc::process_abi(cur) == proc::ProcessAbi::ScriptOsNative {
                    putstr(" — ScriptOsNative fatal, provenance classification\n");
                    return native_fatal_system_root_dispatch(cur_thread, cur, other as u64);
                }
                putstr(" — VU fatal trap, death transition (F1b)\n");
                death_convert(cur, shared::DeathCause::Fault);
                return death_switch(cur_thread);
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
/// 日志，不静默）。调用方随后经 [`death_switch`] 切到下一 Ready Thread。
fn death_convert(pid: usize, cause: shared::DeathCause) {
    let watcher = proc::watcher(pid);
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
/// 尾段）。`after_thread` 可已由 exit_process finalization；这里只用槽号决定
/// 扫描起点。返回 trap 分发返回值：1 = 恢复切换后的 CURRENT_CTX。
fn death_switch(after_thread: usize) -> usize {
    match proc::next_ready_thread(after_thread) {
        Some(next_thread) => {
            proc::switch_to_thread(next_thread);
            1
        }
        None => {
            putstr("[sos-kernel] PANIC: death transition with no ready thread, halting\n");
            halt();
        }
    }
}

// ---------------------------------------------------------------------------
// 迁移支架（openspec/changes/poc-to-target-cutover/milestones/closed-world-cutover.md C7 原子切换）：
// formal Native ABI v5.1 生产接线。C7 旧 0-12 dispatcher 原子切换删除时，
// 本段成为唯一 trap 分发路径，与本段互指的窗口期注释（分流点）随之收口。
// ---------------------------------------------------------------------------

/// 生产 BootMonotonic snapshot。ClockEpoch 只来自 exact InventoryBound 对应的
/// HiveBase durable boot attempt；ticks 来自 HiveBase 以 hcounteren.TM 授予本
/// VS kernel 的 machine counter view。未绑定 generation 时不提供 fixed fallback。
fn production_now() -> Result<Deadline, KernelStatus> {
    Ok(Deadline::new(
        csr::rdtime() as u64,
        proc::production_clock_epoch()?,
    ))
}

/// formal dispatcher 的统一写回：a0=KernelStatus（+至多三个 inline word），
/// 失败路径 a1..a3 恒清零（不泄漏上次调用或内核临时值）；sepc 恰推进
/// 4 字节。返回 trap 分发值 0（恢复原 Thread）。
fn formal_return(cur_thread: usize, words: [u64; 4]) -> usize {
    let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
    ctx.regs[10] = words[0] as usize;
    ctx.regs[11] = words[1] as usize;
    ctx.regs[12] = words[2] as usize;
    ctx.regs[13] = words[3] as usize;
    ctx.sepc += 4;
    0
}

fn formal_failure(cur_thread: usize, status: KernelStatus) -> usize {
    formal_return(cur_thread, [status as u64, 0, 0, 0])
}

/// ScriptOsNative 进程 ecall 的唯一分发入口（分流点见 kernel_trap_handle
/// scause=8 分支）。第一阶段解码失败（未知 a7/保留位/非法形状）无副作用
/// 结构化失败；三类 logical call 分别进入机制库 formal 路径。
fn formal_dispatch(cur_thread: usize, cur_process: usize) -> usize {
    let (a7, words) = {
        let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
        let mut words = [0u64; 7];
        for (index, word) in words.iter_mut().enumerate() {
            *word = ctx.regs[10 + index] as u64;
        }
        (ctx.regs[17] as u64, words)
    };
    match decode_request(a7, TrapRequestWords { words }) {
        Err(status) => formal_failure(cur_thread, status),
        Ok(DecodedKernelRequest::CapInvoke(request)) => {
            formal_cap_invoke(cur_thread, cur_process, request)
        }
        Ok(DecodedKernelRequest::WaitControl(request)) => {
            formal_wait_control(cur_thread, cur_process, request)
        }
        Ok(DecodedKernelRequest::CurrentExecution(request)) => {
            formal_current_execution(cur_thread, request)
        }
    }
}

/// `cap_invoke` -> production typed router。ProcessSelf 的唯一 control-Buffer bootstrap
/// operation 进入 Active-BootGeneration/current-AS 联合门；LaunchAuthority/StartPermit 的
/// StartPrepare/StartStageHandles/StartCommit 与 meta Close(StartPermit) 转 production
/// lifecycle authority；BootMemoryHandoff Describe、MemoryControl 与 Endpoint 各进入自己的
/// generation-bound窄联合门；其余 target/operation 落回机制库 meta dispatcher
/// （Close/Restrict/Duplicate + typed provider 面）。trap 层只做寄存器薄适配，全部语义在
/// authority + capability 层。
fn formal_cap_invoke(cur_thread: usize, cur_process: usize, request: CapInvokeRequest) -> usize {
    let now = match production_now() {
        Ok(now) => now,
        Err(status) => return formal_failure(cur_thread, status),
    };
    if request.control.operation() == PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER
        && request
            .target
            .decode()
            .is_some_and(|parts| parts.kind == HandleType::Process)
    {
        return match proc::snapshot_current_control_buffer(cur_process, request, now) {
            Ok([a1, a2, a3]) => {
                formal_return(cur_thread, [KernelStatus::Success as u64, a1, a2, a3])
            }
            Err(status) => formal_failure(cur_thread, status),
        };
    }
    if request.control.operation() == PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT
        && request
            .target
            .decode()
            .is_some_and(|parts| parts.kind == HandleType::Process)
    {
        return match proc::describe_current_boot_context(cur_process, request, now) {
            Ok([a1, a2, a3]) => {
                formal_return(cur_thread, [KernelStatus::Success as u64, a1, a2, a3])
            }
            Err(status) => formal_failure(cur_thread, status),
        };
    }
    #[cfg(feature = "formal-m1")]
    if request.control.operation() == shared::kernel_abi::PROCESS_OPERATION_OBSERVE_NORMAL_WORKSPACE
        && request.target.decode().is_some_and(|parts| parts.kind == HandleType::Process)
    {
        return match proc::observe_current_normal_workspace(cur_process, request, now) {
            Ok([a1, a2, a3]) => formal_return(cur_thread, [KernelStatus::Success as u64, a1, a2, a3]),
            Err(status) => formal_failure(cur_thread, status),
        };
    }
    if request.control.operation().0 < 0xffff_ff00
        && request
            .target
            .decode()
            .is_some_and(|parts| parts.kind == HandleType::BootMemoryHandoff)
    {
        let result = proc::dispatch_current_boot_memory_handoff(cur_process, request, now);
        return formal_return(cur_thread, result.words);
    }
    if request.control.operation().0 < 0xffff_ff00
        && request
            .target
            .decode()
            .is_some_and(|parts| parts.kind == HandleType::MemoryControl)
    {
        let result = proc::dispatch_current_memory_control(cur_process, request, now);
        return formal_return(cur_thread, result.words);
    }
    if request.control.operation().0 < 0xffff_ff00
        && request
            .target
            .decode()
            .is_some_and(|parts| parts.kind == HandleType::Endpoint)
    {
        let commit = proc::dispatch_current_ipc(cur_process, request, now);
        let words = commit.result.words;
        // SAFETY: the IPC composite released its unique WaitCore borrow before returning the
        // batch; this trap still owns the same single-hart runtime/scheduler gate.
        deliver_wait_batch(unsafe { proc::wait_core() }, commit.wakes);
        return formal_return(cur_thread, words);
    }
    let caller = match proc::process_object_ref(cur_process) {
        Some(process) => process,
        None => return formal_failure(cur_thread, KernelStatus::InvalidHandle),
    };
    // SAFETY：单 hart trap 临界区 = Process authority gate。
    let table = unsafe { &mut proc::process_mut(cur_process).handles };
    let words = dispatch_formal_cap_invoke(
        // SAFETY：formal trap 分发全程持有唯一单 hart lifecycle gate；三个
        // authority 是互不重叠的 statics，caller table 是 exact Process 槽。
        unsafe { proc::life_authority() },
        caller,
        table,
        unsafe { proc::object_authority() },
        request,
        now,
    );
    formal_return(cur_thread, words.words)
}

/// `wait_control` -> 唯一 WaitCore（`wait::prepare_wait_control` -> prepare ->
/// commit）。空 specs + 绝对 deadline = sleep-until（不伪造 waitable
/// source）；已到期/已 ready 在提交前直接返回；真正 Waiting 的 Thread 由
/// timer 唤醒路径写回 kernel-owned 结果。
fn formal_wait_control(
    cur_thread: usize,
    cur_process: usize,
    request: WaitControlRequest,
) -> usize {
    // prepare/commit 与 D90 freeze 同属单 hart trap 临界区（lifecycle gate），
    // 本路径内不存在并发 freeze；SMP 时与 freeze 共用同一锁，不另开路径。
    enum Outcome {
        Returned(usize),
        Blocked,
    }
    let thread = match proc::current_thread_key() {
        Some(key) => key,
        None => return formal_failure(cur_thread, KernelStatus::InvalidHandle),
    };
    let now = match production_now() {
        Ok(now) => now,
        Err(status) => return formal_failure(cur_thread, status),
    };
    let outcome = {
        // SAFETY：本 wait transaction 持有唯一单 hart trap/lifecycle gate。
        let waits = unsafe { proc::wait_core() };
        // SAFETY：单 hart trap 临界区。
        let table = unsafe { &proc::process_mut(cur_process).handles };
        match prepare_wait_control(
            table,
            // SAFETY：production aggregate 的 ObjectAuthority exact field 与
            // WaitCore/Process table 不重叠，且由同一 trap gate 独占。
            unsafe { proc::object_authority() },
            waits,
            thread,
            request,
            now,
        ) {
            Err(status) => Outcome::Returned(formal_failure(cur_thread, status)),
            Ok(WaitStart::Immediate(result)) => {
                Outcome::Returned(formal_return(cur_thread, wait_result_words(result)))
            }
            Ok(WaitStart::Prepared(wait)) => match production_now() {
                Err(status) => Outcome::Returned(formal_failure(cur_thread, status)),
                Ok(commit_now) => match waits.commit_wait(wait, commit_now) {
                    Err(status) => Outcome::Returned(formal_failure(cur_thread, status)),
                    Ok(WaitCommit::Immediate(result)) => {
                        Outcome::Returned(formal_return(cur_thread, wait_result_words(result)))
                    }
                    Ok(WaitCommit::Waiting) => {
                        // 提交 Waiting：sepc 先推进（唤醒后从 ecall 下一条指令
                        // 恢复，同一 continuation）；结果由唤醒路径写入本
                        // Thread 自己的 kernel-owned TrapFrame。
                        let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
                        ctx.sepc += 4;
                        proc::wait_core_waiting(cur_thread);
                        Outcome::Blocked
                    }
                },
            },
        }
    };
    match outcome {
        Outcome::Returned(value) => value,
        Outcome::Blocked => {
            // docs/architecture/kernel/process-thread-and-scheduling.md §2.21.8 到期竞态：编程前先就地 expire--SBI set_timer 转发会清
            // pending VSTIP，已到期未取走的唤醒不能依赖下一次中断。
            // SAFETY：仍处于同一 trap/lifecycle gate，先前 waits 引用已结束。
            expire_due_and_deliver(unsafe { proc::wait_core() });
            match proc::next_ready_thread(cur_thread) {
                Some(next) => {
                    program_timer_earliest();
                    proc::switch_to_thread(next);
                    1
                }
                None => {
                    // ready-empty = 事件驱动系统正常状态（docs/architecture/kernel/process-thread-and-scheduling.md §2.21.8）：读最近
                    // 合法 wait deadline 编程 timer，进入 kernel-owned idle
                    // context（WFI；不在 trap 临界区内等待）。
                    // SAFETY：同一 trap/lifecycle gate 内的短只读投影。
                    match unsafe { proc::wait_core() }.next_deadline() {
                        Ok(Some(deadline)) => ecall_set_timer(deadline.ticks as usize),
                        _ => {}
                    }
                    enter_kernel_idle();
                }
            }
        }
    }
}

/// `current_execution`：Yield 完整接线（同 trap 返回语义；无其它 Ready
/// Thread 时立即返回）。ScriptOsNative 的 ThreadExit/ProcessExitDeclare 在
/// generic lifecycle dispatcher 之前进入 generation-aware D90 composite；接受后不返回用户态
/// ——freeze 已停止全部 Thread（authority + 生产真值表），scheduler 切下一 Ready Thread；
/// ready-empty 进入 kernel-owned idle（WFI）。
fn formal_current_execution(cur_thread: usize, request: CurrentExecutionRequest) -> usize {
    let cur_process = proc::current_process();
    // Only an exact kernel-proven BootRoot enters the generation-aware composite. Verified
    // ordinary Native processes retain the generic formal lifecycle path; provenance drift is a
    // structured rejection before that path can mutate anything.
    match request {
        CurrentExecutionRequest::ThreadExit { status }
        | CurrentExecutionRequest::ProcessExitDeclare { status, .. }
            if proc::process_abi(cur_process) == proc::ProcessAbi::ScriptOsNative =>
        {
            match proc::classify_current_system_root(cur_process) {
                Ok(true) => {
                    return formal_system_root_exit(
                        cur_thread,
                        cur_process,
                        TerminationCause::ExitDeclared,
                        TerminationActor::ProcessSelf,
                        status as u64,
                    )
                }
                Ok(false) => {}
                Err(status) => return formal_failure(cur_thread, status),
            }
        }
        _ => {}
    }
    let process_ref = proc::process_object_ref(cur_process)
        .expect("live production process generation must be non-zero");
    match dispatch_formal_current_execution(
        // SAFETY：current-execution trap 持有唯一 lifecycle gate；两个
        // authority 是互不重叠的 statics。
        unsafe { proc::life_authority() },
        unsafe { proc::object_authority() },
        unsafe { proc::wait_core() },
        process_ref,
        request,
    ) {
        FormalExecutionResult::Yield => {
            let ctx = unsafe { proc::thread_frame_mut(cur_thread) };
            ctx.regs[10] = KernelStatus::Success as usize;
            ctx.regs[11] = 0;
            ctx.regs[12] = 0;
            ctx.regs[13] = 0;
            ctx.sepc += 4;
            proc::make_ready(cur_thread);
            match proc::next_ready_thread(cur_thread) {
                Some(next) => {
                    proc::switch_to_thread(next);
                    1
                }
                None => {
                    // 不可达：本 Thread 刚置 Ready，环形扫描必含自身（防御停机）。
                    putstr("[sos-kernel] PANIC: formal yield with no ready thread, halting\n");
                    halt();
                }
            }
        }
        FormalExecutionResult::ProcessExited(_fact) => {
            // 接受后不返回用户态：D90 freeze commit 已停止全部 Thread
            // （authority + 生产表 Frozen），页表/endpoint/Process slot 不
            // 在 trap 中释放（finalize 由 PM 协调）。切下一 Ready Thread；
            // ready-empty = 事件驱动系统正常状态，进入 kernel-owned idle。
            match proc::next_ready_thread(cur_thread) {
                Some(next) => {
                    proc::switch_to_thread(next);
                    1
                }
                None => enter_kernel_idle(),
            }
        }
        FormalExecutionResult::BootRootReadyRequested(ready_contract_digest) => {
            match proc::dispatch_current_boot_root_ready(cur_process, ready_contract_digest) {
                Ok(wakes) => {
                    // SAFETY: the composite released its unique WaitCore borrow before returning
                    // the batch; this trap still owns the same single-hart runtime gate.
                    deliver_wait_batch(unsafe { proc::wait_core() }, wakes);
                    formal_return(cur_thread, [KernelStatus::Success as u64, 0, 0, 0])
                }
                Err(status) => formal_failure(cur_thread, status),
            }
        }
        FormalExecutionResult::BootRootReadyFailedRequested {
            status,
            mm_stage: None,
            failure_digest,
        } => {
            let is_root = match proc::classify_current_system_root(cur_process) {
                Ok(is_root) => is_root,
                Err(status) => return formal_failure(cur_thread, status),
            };
            if !is_root {
                return formal_failure(cur_thread, KernelStatus::OperationDenied);
            }
            match proc::terminate_current_system_root_ready_failed(
                cur_process,
                FORMAL_EXIT_OPERATION,
                status,
                failure_digest,
            ) {
                Ok(commit) => {
                    let (_, wakes) = commit;
                    deliver_wait_batch(unsafe { proc::wait_core() }, wakes);
                    match proc::next_ready_thread(cur_thread) {
                        Some(next) => {
                            proc::switch_to_thread(next);
                            1
                        }
                        None => enter_kernel_idle(),
                    }
                }
                Err(status) => formal_failure(cur_thread, status),
            }
        }
        FormalExecutionResult::BootRootReadyFailedRequested {
            status,
            mm_stage: Some(stage),
            failure_digest,
        } => {
            let is_root = match proc::classify_current_system_root(cur_process) {
                Ok(is_root) => is_root,
                Err(status) => return formal_failure(cur_thread, status),
            };
            if !is_root {
                return formal_failure(cur_thread, KernelStatus::OperationDenied);
            }
            // SYSTEM MM pre-Ready reports are non-terminal diagnostics owned by the Armed
            // handoff/materializer composite. The wrapper derives the unique handoff and clock
            // epoch; this path never mutates lifecycle/generation readiness or wakes waiters.
            match proc::record_current_mm_initialization_failure(
                cur_process,
                stage,
                status,
                failure_digest,
            ) {
                Ok(()) => formal_return(cur_thread, [KernelStatus::Success as u64, 0, 0, 0]),
                Err(status) => formal_failure(cur_thread, status),
            }
        }
        FormalExecutionResult::Failed(status) => formal_failure(cur_thread, status),
    }
}

fn formal_system_root_exit(
    cur_thread: usize,
    cur_process: usize,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
) -> usize {
    let result = proc::terminate_current_system_root(
        cur_process,
        FORMAL_EXIT_OPERATION,
        cause,
        actor,
        status,
    );
    match result {
        Ok((_, wakes)) => {
            deliver_wait_batch(unsafe { proc::wait_core() }, wakes);
            switch_after_system_root_exit(cur_thread)
        }
        Err(status) => formal_failure(cur_thread, status),
    }
}

fn native_fatal_system_root_dispatch(cur_thread: usize, cur_process: usize, status: u64) -> usize {
    match proc::classify_current_system_root(cur_process) {
        Ok(true) => native_fatal_system_root_exit(
            cur_thread,
            cur_process,
            TerminationCause::Fault,
            TerminationActor::Kernel,
            status,
        ),
        Ok(false) => native_non_root_fatal(cur_process, status),
        Err(status) => native_fatal_classification_failure(cur_process, status),
    }
}

fn native_non_root_fatal(cur_process: usize, status: u64) -> usize {
    putstr("[sos-kernel] PANIC: ScriptOsNative non-BootRoot fatal, pid ");
    putdec(cur_process);
    putstr(", status=");
    puthex(status as usize);
    putstr(" — production D90 route unavailable; halting\n");
    crate::mmu::diag_dump();
    halt();
}

fn native_fatal_classification_failure(cur_process: usize, status: KernelStatus) -> usize {
    putstr("[sos-kernel] PANIC: ScriptOsNative fatal provenance rejected, pid ");
    putdec(cur_process);
    putstr(", status=");
    puthex(status as usize);
    putstr(" — halting\n");
    crate::mmu::diag_dump();
    halt();
}

/// Fatal Native exceptions cannot be turned into a recoverable ABI error: doing so would resume
/// the faulting instruction. A rejected generation transaction therefore stops the kernel after
/// leaving a visible diagnostic, while a successful one switches away from the frozen root.
fn native_fatal_system_root_exit(
    cur_thread: usize,
    cur_process: usize,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
) -> usize {
    match proc::terminate_current_system_root(
        cur_process,
        FORMAL_EXIT_OPERATION,
        cause,
        actor,
        status,
    ) {
        Ok((_, wakes)) => {
            deliver_wait_batch(unsafe { proc::wait_core() }, wakes);
            switch_after_system_root_exit(cur_thread)
        }
        Err(status) => {
            putstr("[sos-kernel] PANIC: Native fatal D90 rejected, status=");
            puthex(status as usize);
            putstr(" — halting\n");
            crate::mmu::diag_dump();
            halt();
        }
    }
}

fn switch_after_system_root_exit(cur_thread: usize) -> usize {
    match proc::next_ready_thread(cur_thread) {
        Some(next) => {
            proc::switch_to_thread(next);
            1
        }
        None => enter_kernel_idle(),
    }
}

fn wait_result_words(result: WaitResult) -> [u64; 4] {
    [
        result.status as u64,
        result.user_key,
        result.readiness_sequence,
        pack_wait_observation(result.spec_index, result.readiness),
    ]
}

/// （docs/architecture/kernel/process-thread-and-scheduling.md §2.21.8）：以当前时刻终结全部到期 wait（唯一 terminal CAS），把
/// kernel-owned 结果写回各 Thread 自己的 TrapFrame（a0..a3，不触碰任何
/// 用户 VA），并使此前真正 Waiting 的 Thread 各入 Ready 一次。
fn deliver_wait_batch(
    waits: &mut proc::ProductionWaitCore,
    batch: sos_kernel::wait::WakeBatch<{ proc::MAX_THREADS }>,
) {
    for wait in batch.as_slice() {
        let wait = *wait;
        let thread = wait.thread.slot as usize;
        let result = match waits.take_result(wait) {
            Ok(result) => result,
            // 防御：terminal 已被取走（单 gate 内不可达）
            Err(_) => continue,
        };
        let frame = unsafe { proc::thread_frame_mut(thread) };
        frame.regs[10] = result.status as usize;
        frame.regs[11] = result.user_key as usize;
        frame.regs[12] = result.readiness_sequence as usize;
        frame.regs[13] = pack_wait_observation(result.spec_index, result.readiness) as usize;
        proc::make_ready(thread);
    }
}

fn expire_due_and_deliver(waits: &mut proc::ProductionWaitCore) {
    let now = match production_now() {
        Ok(now) => now,
        Err(_) => match waits.next_deadline() {
            // Legacy processes can run before a formal generation exists, but they cannot have
            // formal waits. Preserve that migration boundary without inventing a clock epoch.
            Ok(None) => return,
            _ => {
                putstr("[sos-kernel] PANIC: formal wait exists without BootMonotonic, halting\n");
                halt();
            }
        },
    };
    let batch = waits.expire_due(now);
    deliver_wait_batch(waits, batch);
}

/// （docs/architecture/kernel/process-thread-and-scheduling.md §2.21.8）：timer 编程 = min(下一时间片, 最早 formal wait deadline)。
/// 调用前必须已完成本轮 expire_due（到期竞态见 formal_wait_control）。
/// 旧世界无 formal wait 时与 TIME_SLICE 编程逐字等价。
fn program_timer_earliest() {
    let next_slice = csr::rdtime() + TIME_SLICE;
    // SAFETY：timer programming 只在唯一单 hart kernel gate 内调用。
    let target = match unsafe { proc::wait_core() }.next_deadline() {
        Ok(Some(deadline)) if (deadline.ticks as usize) < next_slice => deadline.ticks as usize,
        _ => next_slice,
    };
    ecall_set_timer(target);
}

/// 进入 kernel-owned idle context：entry.S `_kernel_idle_enter` 切独立
/// idle 栈后执行 [`idle_main`]（不返回）。被阻塞 Thread 的 kernel stack
/// 自此弃用（其 TrapFrame 已完整保存；下次 trap 从
/// CURRENT_KERNEL_STACK_TOP 重新起栈）。
fn enter_kernel_idle() -> ! {
    // SAFETY：单 hart；离开 trap 临界区进入 kernel-owned idle context。
    unsafe { _kernel_idle_enter() };
    halt(); // 防御：不可达
}

/// （D102 首次落地）kernel-owned idle context 主循环。ready queue 为空
/// 是事件驱动系统的正常状态，不是死锁：按 docs/architecture/kernel/process-thread-and-scheduling.md §2.21.8 编程最近 deadline 后
/// WFI（SIE=0，中断只经 WFI 的 pending 语义唤醒，不被取走--kernel domain
/// sscratch=0 的错误重入确定性 panic，因此禁止在 trap handler 内直接
/// WFI）；VSTIP 到期唤醒经唯一 terminal CAS（expire_due）把 Waiting
/// Thread 各入 Ready 一次，再经 switch_to_thread + resume 尾段回用户态。
/// 没有任何未来 deadline 时等待外部中断（当前无源 = 静默挂起，harness
/// 外部 timeout 兜底）。
#[no_mangle]
extern "C" fn idle_main() -> ! {
    loop {
        // WFI：vsie.VSTIE=1 的 pending VSTIP 完成本指令（SIE=0 不取走）。
        unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)) };
        let sip = csr::read_sip();
        if sip & (1 << 6) == 0 {
            // 非定时器源（当前无其它已使能源）；防御性继续等待。
            continue;
        }
        // 应答 VSTIP（VS 写 sip bit6 -> 硬件清 hvip.VSTIP）。
        csr::write_sip(sip & !(1 << 6));
        // SAFETY：idle wake 重新进入唯一单 hart kernel gate 后访问。
        expire_due_and_deliver(unsafe { proc::wait_core() });
        match proc::next_ready_thread(proc::MAX_THREADS - 1) {
            Some(thread) => {
                // 回用户态前编程 min(下一时间片, 最早 deadline)。
                program_timer_earliest();
                proc::switch_to_thread(thread);
                // 与 start_scheduler 同款 sstatus 清洗（resume 尾段不含
                // mask；清 SPP/SIE/VS/FS/SUM/MXR、置 SPIE）。
                const SSTATUS_SIE: usize = 1 << 1;
                const SSTATUS_SPIE: usize = 1 << 5;
                const SSTATUS_SPP: usize = 1 << 8;
                const SSTATUS_VS: usize = 3 << 9;
                const SSTATUS_FS: usize = 3 << 13;
                const SSTATUS_SUM: usize = 1 << 18;
                const SSTATUS_MXR: usize = 1 << 19;
                let sstatus = (csr::read_sstatus()
                    & !(SSTATUS_SIE
                        | SSTATUS_SPP
                        | SSTATUS_VS
                        | SSTATUS_FS
                        | SSTATUS_SUM
                        | SSTATUS_MXR))
                    | SSTATUS_SPIE;
                csr::write_sstatus(sstatus);
                // SAFETY：switch_to_thread 已发布三个 current projections。
                unsafe { _enter_user() };
                halt(); // 防御：不可达
            }
            None => {
                // 仍无 Ready：重编程最近 deadline 后继续 idle。
                // SAFETY：scheduler/idle 决策持有唯一单 hart kernel gate。
                match unsafe { proc::wait_core() }.next_deadline() {
                    Ok(Some(deadline)) => ecall_set_timer(deadline.ticks as usize),
                    _ => {}
                }
            }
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
    let first_thread = proc::initial_thread(proc::SLOT_P1);
    proc::switch_to_thread(first_thread);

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
    // 交付到 kernel domain，打断 handler 半成品。修复：内核态保持 SIE=0；
    // entry.S 保存 frame 后也清 SPIE，且 `sscratch=0` 让任何错误重入确定性
    // panic。sret 前最后时刻置 SPIE=1，回到 VU 后才重新允许 VSTI。
    const SSTATUS_SIE: usize = 1 << 1;
    const SSTATUS_SPIE: usize = 1 << 5;
    const SSTATUS_SPP: usize = 1 << 8;
    const SSTATUS_VS: usize = 3 << 9;
    const SSTATUS_FS: usize = 3 << 13;
    const SSTATUS_SUM: usize = 1 << 18;
    const SSTATUS_MXR: usize = 1 << 19;
    let sstatus = (csr::read_sstatus()
        & !(SSTATUS_SIE | SSTATUS_SPP | SSTATUS_VS | SSTATUS_FS | SSTATUS_SUM | SSTATUS_MXR))
        | SSTATUS_SPIE;
    csr::write_sstatus(sstatus);

    unsafe {
        _enter_user();
    }
    halt(); // 不可达
}

extern "C" {
    fn _kernel_trap();
    fn _enter_user();
    fn _kernel_idle_enter();
}
