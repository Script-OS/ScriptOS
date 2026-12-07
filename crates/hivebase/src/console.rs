//! 控制台输出与停机辅助（经 SBI legacy console，供 hivebase 与 boot 共用）。

use core::sync::atomic::{AtomicUsize, Ordering};

#[inline]
#[allow(deprecated)]
pub fn putchar(c: u8) {
    #[cfg(target_arch = "riscv64")]
    sbi_rt::legacy::console_putchar(c as usize);
    #[cfg(not(target_arch = "riscv64"))]
    let _ = c;
}

#[inline]
#[allow(deprecated)]
pub fn getchar() -> usize {
    #[cfg(target_arch = "riscv64")]
    {
        sbi_rt::legacy::console_getchar()
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        usize::MAX
    }
}

/// 启动期使能 16550a 16 字节 RX FIFO，避免单字节流控卡滞。
#[inline]
pub fn uart_enable_fifo() {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::ptr::write_volatile(0x1000_0002usize as *mut u8, 0x01u8);
    }
}

fn putstr_raw(s: &str) {
    for c in s.bytes() {
        putchar(c);
    }
}

static RECORD_LOCK: AtomicUsize = AtomicUsize::new(0);

fn record_lock() -> usize {
    let sie: usize;
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::arch::asm!(
            "csrrc {s}, sstatus, {b}",
            s = out(reg) sie,
            b = in(reg) 2,
            options(nomem, nostack)
        );
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        sie = 0;
    }
    while RECORD_LOCK
        .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    sie & 2
}

fn record_unlock(sie_bit: usize) {
    RECORD_LOCK.store(0, Ordering::Release);
    #[cfg(target_arch = "riscv64")]
    if sie_bit != 0 {
        unsafe {
            core::arch::asm!("csrs sstatus, {b}", b = in(reg) 2, options(nomem, nostack));
        }
    }
    #[cfg(not(target_arch = "riscv64"))]
    let _ = sie_bit;
}

pub fn putstr(s: &str) {
    let sie = record_lock();
    putstr_raw(s);
    record_unlock(sie);
}

pub fn putstr_record(s: &str) {
    putstr(s);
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

static PANIC_OWNER: AtomicUsize = AtomicUsize::new(usize::MAX);

pub fn panic_try_own(hart: usize) -> bool {
    match PANIC_OWNER.compare_exchange(usize::MAX, hart, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => true,
        Err(owner) => owner == hart,
    }
}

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

pub fn halt() -> ! {
    loop {
        #[cfg(target_arch = "riscv64")]
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack));
        }
        #[cfg(not(target_arch = "riscv64"))]
        core::hint::spin_loop();
    }
}
