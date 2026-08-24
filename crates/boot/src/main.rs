//! ScriptOS `boot` crate —— HiveBase-H 进入点（Task A）。
//!
//! 启动链（docs/decisions/index.md D27）：
//! `QEMU BootROM → rustsbi-qemu（M 态 trap + SBI）→ 本 crate（HS，链接 0x80200000）`。
//!
//! 本任务只验证「进入 HS」：实测读取 hgatp CSR（仅 H 扩展存在，在 VS/M 模式下
//! 读取会触发 illegal instruction trap），打印实测值与明确 HS 确认，然后调用
//! `hivebase::start()` 把控制权交给 HiveBase-H（Task B1）。VS guest、页表、
//! 调度、内存配额等由 `hivebase` crate 实现，本 crate 不实现。

#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::panic::PanicInfo;

global_asm!(include_str!("entry.S"));

// ---------------------------------------------------------------------------
// 控制台输出：走 rustsbi-qemu 提供的 SBI legacy console（体现「对接 rustsbi」）
// ---------------------------------------------------------------------------

/// SBI legacy console_putchar 在 sbi-rt 0.0.3 标记为 deprecated（"no replacement"），
/// 但它是 rustsbi-qemu 固件（本项目锁定 0.2.0-alpha.3 CI 构建）确定支持的输出接口
/// （DBCN 在该固件上不受保证），因此按固件能力使用 legacy 接口。
#[inline]
#[allow(deprecated)]
fn putchar(c: u8) {
    sbi_rt::legacy::console_putchar(c as usize);
}

fn putstr(s: &str) {
    for c in s.bytes() {
        putchar(c);
    }
}

fn putdec(mut n: usize) {
    if n == 0 {
        putchar(b'0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    while n > 0 {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    for b in &buf[i..] {
        putchar(*b);
    }
}

fn puthex(v: usize) {
    putstr("0x");
    for shift in (0..usize::BITS).step_by(4).rev() {
        let nibble = ((v >> shift) & 0xf) as u8;
        putchar(if nibble < 10 {
            b'0' + nibble
        } else {
            b'a' + nibble - 10
        });
    }
}

// ---------------------------------------------------------------------------
// HS 模式实测验证
// ---------------------------------------------------------------------------

/// 读取 hgatp CSR。hgatp 仅存在于 H 扩展，属 HS 级 CSR：在 VS 或 M 模式下执行
/// 本指令会触发 illegal instruction trap（落入下方 trap 诊断入口并停机）。
/// 读值成功并打印，即证明当前处于 HS 模式。
#[inline]
fn read_hgatp() -> usize {
    let value: usize;
    unsafe {
        asm!(
            "csrr {value}, hgatp",
            value = out(reg) value,
            options(nomem, nostack, preserves_flags)
        );
    }
    value
}

/// 读取当前 PC（auipc 指令自身地址），用于证明实际链接/加载地址在 0x80200000 段。
#[inline(never)]
fn read_pc() -> usize {
    let pc: usize;
    unsafe {
        asm!(
            "auipc {pc}, 0",
            pc = out(reg) pc,
            options(nomem, nostack, preserves_flags)
        );
    }
    pc
}

/// 安装最小 HS trap 诊断入口（不做任何委派；委派语义属于 Task B）。
/// 只用于把「未进入 HS（hgatp 读取 trap）」变成确定性的可观察失败。
fn install_trap_handler() {
    extern "C" {
        fn _trap_handler();
    }
    unsafe {
        asm!("csrw stvec, {handler}", handler = in(reg) _trap_handler as usize);
    }
}

// ---------------------------------------------------------------------------
// 入口与停机路径
// ---------------------------------------------------------------------------

/// trap 诊断入口（由 entry.S 调用，永不返回）：打印 scause/sepc 后停机，
/// 使 QEMU 挂起、run.sh 超时——这是刻意设计的失败信号，而不是静默退出。
#[no_mangle]
extern "C" fn trap_report(cause: usize, epc: usize) {
    putstr("\n[ScriptOS boot] TRAP: scause = ");
    puthex(cause);
    putstr(", sepc = ");
    puthex(epc);
    putstr("\n[ScriptOS boot] HS verification FAILED (unexpected trap), halting\n");
    halt();
}

/// rustsbi 进入点：a0 = hartid，a1 = opaque（未使用）。
///
/// S0/S2-1 boot 契约（R6，K210 教训）：
/// - hart 0（`_start`）= .bss 清零 + 全局初始化 + `hivebase::start()`
///   （内部 HSM `hart_start` + `send_ipi` 唤醒副 hart）。
/// - 副 hart（`_start_secondary`）= 自备栈、不二次清 .bss → 本函数
///   确认 HS 后 `hivebase::start_secondary` 停靠。S2-2 锚定 HOST_FRAMES/
///   CURRENT_GUESTS + `tp=hartid`；S2-3 才进 `run_rotation`。
/// S1/`-smp 1`：只有 hart 0 进入，行为与唤醒前逐字等价。
#[no_mangle]
pub extern "C" fn rust_main(hartid: usize, _opaque: usize) -> ! {
    // 非 init hart（HSM 拉起）：跳过横幅，避免与 init hart 切碎锚点。
    if !hivebase::claim_init_hart(hartid) {
        hivebase::start_secondary(hartid);
    }

    putstr("\n[ScriptOS boot] HiveBase-H entry: hart ");
    putdec(hartid);
    putstr(", pc = ");
    puthex(read_pc());
    putstr(" (linked @ 0x80200000)\n");

    install_trap_handler();

    putstr("[ScriptOS boot] verifying HS mode: reading hgatp CSR ...\n");
    let hgatp = read_hgatp();
    putstr("[ScriptOS boot] hgatp = ");
    puthex(hgatp);
    putstr("\n");
    putstr("[ScriptOS boot] HS mode CONFIRMED: hgatp is HS-only, readable => running in HS\n");
    putstr("[ScriptOS boot] handing off to hivebase (HiveBase-H core, Task B1)\n");
    hivebase::start_with_dtb(_opaque);
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    // S2-6：首个 panic 的 hart 独占输出；其它 hart 静默停。
    let hart = hivebase::this_hart();
    if !hivebase::panic_try_own(hart) {
        halt();
    }
    hivebase::putstr_emergency("\n[ScriptOS boot] PANIC: ");
    if let Some(location) = info.location() {
        hivebase::putstr_emergency(location.file());
        hivebase::putstr_emergency(":");
        hivebase::putdec_emergency(location.line() as usize);
    } else {
        hivebase::putstr_emergency("unknown location");
    }
    hivebase::putstr_emergency("\n[ScriptOS boot] halting\n");
    halt();
}

fn halt() -> ! {
    loop {
        unsafe {
            asm!("wfi", options(nomem, nostack));
        }
    }
}
