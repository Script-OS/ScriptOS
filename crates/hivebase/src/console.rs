//! 控制台输出与停机辅助：全部走 rustsbi-qemu 固件的 SBI legacy console。
//! 本模块是这套 helper 的唯一实现；boot（二进制 crate，依赖 hivebase）经
//! `hivebase::console` 复用本实现（复用方向 boot → hivebase），不再保留
//! 自己的副本。

/// SBI legacy console_putchar 在 sbi-rt 0.0.3 标记为 deprecated（"no replacement"），
/// 但它是 rustsbi-qemu 固件（本项目锁定 0.2.0-alpha.3 CI 构建）确定支持的输出接口
/// （DBCN 在该固件上不受保证），因此按固件能力使用 legacy 接口。
#[inline]
#[allow(deprecated)]
pub fn putchar(c: u8) {
    sbi_rt::legacy::console_putchar(c as usize);
}

/// SBI legacy console_getchar（Task J D47）：返回字符（0..=255）或
/// usize::MAX = -1（无数据）。**固件侧非阻塞语义由 fw-patches/
/// rustsbi-qemu-getchar-nonblock.patch 提供**（b82151a 原实现为阻塞
/// spin——会冻结整个 guest 直到宿主注入下一字节；sha256 已重锁，见
/// build-fw.sh）。HS 转发路径（trap.rs a7=2 条目）把返回值写回 guest a0。
#[inline]
#[allow(deprecated)]
pub fn getchar() -> usize {
    sbi_rt::legacy::console_getchar()
}

/// W1（QEMU 11 串口交付链 workaround ①）：guest 侧 UART RX 探活读。
///
/// 行级机制（QEMU 11.0.3 chardev/char-fd.c + char-mux.c + hw/char/serial.c
/// 实测）：串口输入的交付链 = stdin → stdio fd chardev → mux（32 字节
/// 环形缓冲）→ serial。stdio 的 fd watch 在 can_write=0 后停读 stdin，
/// 其 re-arm 依赖 serial RBR（偏移 0）读路径的 `qemu_chr_fe_accept_input`
/// ——guest 的常规 getchar 读循环只在 LSR.DR=1 时读 RBR，若 mux 缓冲滞留
/// 而 DR 已清（vCPU 读与主循环排空的竞态窗口），后续轮询只见 DR=0 →
/// 永不读 RBR → 无 accept_input → 交付链永久卡死（W1 实测：动态 guest
/// spin 轮转期间输入路径冻结，serial trace 实证 guest 侧轮询健康而交付
/// 停止；最终修复 = guest_w.S 模式门控（NORMAL 探针即刻终止）+ 本探活
/// 读双保险）。本函数在 **DR=0 时**读一次 RBR——QEMU 的 RBR 读路径无条件
/// 触发 accept_input（re-arm + mux 排空）。DR=1 时跳过（数据归 M 态
/// getchar 消费，禁止抢占）。**顺序纪律：探活读先于 M 态 getchar**（见
/// trap.rs）——re-arm 触发的交付经主循环异步落地，晚于本 trap 的 M 读，
/// 下一轮 getchar 自然消费；反序时交付可落在探活读的 LSR 检查与 RBR 读
/// 之间被 dummy 读吞掉（W1 实测丢字节）。HS 物理访问直通设备（hgatp 只
/// 作用于 guest，不影响 HS 自身）。
#[inline]
pub fn uart_poke_rx() {
    // SAFETY：HS 模式物理访问；0x10000000/5 = QEMU virt UART0
    // （RBR/LSR，与 rustsbi-qemu 的 uart16550 映射同址）；只读不写。
    unsafe {
        let lsr = core::ptr::read_volatile(0x1000_0005usize as *const u8);
        if lsr & 1 == 0 {
            core::ptr::read_volatile(0x1000_0000usize as *const u8);
        }
    }
}

/// W1（QEMU 11 串口交付链 workaround ②）：boot 时使能 16550a RX FIFO。
///
/// 行级机制：FCR=0（复位默认，rustsbi-qemu 不配置 UART 寄存器）时 QEMU
/// serial 处于**非 FIFO 模式**——can_receive = !(LSR.DR)，即 RBR 内有
/// 未读字节时整条交付链按 1 字节流控停滞。写 FCR=0x01（FE 使能，ITL=1）
/// 后 RX 侧为 FIFO 语义（16 字节容量、DR = FIFO 非空），突发输入落 FIFO
/// 不因 DR 流控逐字节停滞；guest 侧（M 态 uart16550 读 LSR/RBR）与输出
/// 路径（写 THR + THRE 检查）在 FIFO 模式下语义不变。与 uart_poke_rx
/// 同属 W1 输入交付加固（根因修复 = guest_w.S 模式门控）。HS 物理写
/// 直通设备（同 uart_poke_rx 论证）；单 hart boot 期执行一次。
/// R1 (c) 共享设备初始化一次性（R11，hart 0）；S1 仅 hart 0 跑到此处。
#[inline]
pub fn uart_enable_fifo() {
    // SAFETY：HS 模式物理访问；0x10000002 = QEMU virt UART0 FCR。
    unsafe {
        core::ptr::write_volatile(0x1000_0002usize as *mut u8, 0x01u8);
    }
}

fn putstr_raw(s: &str) {
    for c in s.bytes() {
        putchar(c);
    }
}

pub fn putstr(s: &str) {
    let sie = record_lock();
    putstr_raw(s);
    record_unlock(sie);
}

pub fn putdec(mut n: usize) {
    let sie = record_lock();
    if n == 0 {
        putchar(b'0');
        record_unlock(sie);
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
    record_unlock(sie);
}

/// D59 Phase 1（S2-1 提前落地）：AMO 锁一条 putstr/putdec/puthex，锁前关 SIE。
/// 完整「一行 = 多次 helper」仍可能在调用边界交错；单次 putstr 锚点连续。
static RECORD_LOCK: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

fn record_lock() -> usize {
    let sie: usize;
    unsafe {
        core::arch::asm!("csrrc {s}, sstatus, {b}", s = out(reg) sie, b = in(reg) 2, options(nomem, nostack));
    }
    while RECORD_LOCK
        .compare_exchange(
            0,
            1,
            core::sync::atomic::Ordering::Acquire,
            core::sync::atomic::Ordering::Relaxed,
        )
        .is_err()
    {
        core::hint::spin_loop();
    }
    sie & 2
}

fn record_unlock(sie_bit: usize) {
    RECORD_LOCK.store(0, core::sync::atomic::Ordering::Release);
    if sie_bit != 0 {
        unsafe {
            core::arch::asm!("csrs sstatus, {b}", b = in(reg) 2, options(nomem, nostack));
        }
    }
}

/// 整条 record 持锁输出（= `putstr`；单次调用内连续）。
pub fn putstr_record(s: &str) {
    putstr(s);
}

/// D59 panic owner：首个 panic 的 hart 独占；其它 hart 返回 false。
static PANIC_OWNER: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(usize::MAX);

pub fn panic_try_own(hart: usize) -> bool {
    match PANIC_OWNER.compare_exchange(
        usize::MAX,
        hart,
        core::sync::atomic::Ordering::AcqRel,
        core::sync::atomic::Ordering::Acquire,
    ) {
        Ok(_) => true,
        Err(owner) => owner == hart,
    }
}

/// panic 路径无锁 raw UART（liveness 优先于排版）。
pub fn putstr_emergency(s: &str) {
    putstr_raw(s);
}

pub fn putdec_emergency(mut n: usize) {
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

pub fn puthex(v: usize) {
    let sie = record_lock();
    putchar(b'0');
    putchar(b'x');
    for shift in (0..usize::BITS).step_by(4).rev() {
        let nibble = ((v >> shift) & 0xf) as u8;
        putchar(if nibble < 10 {
            b'0' + nibble
        } else {
            b'a' + nibble - 10
        });
    }
    record_unlock(sie);
}

/// 停机（无限 wfi 循环）：仅用于错误终止路径，使 QEMU 挂起、run.sh 兜底超时，
/// 把失败变成可观察信号而不是静默退出。正常路径走 SBI shutdown。
pub fn halt() -> ! {
    loop {
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack));
        }
    }
}
