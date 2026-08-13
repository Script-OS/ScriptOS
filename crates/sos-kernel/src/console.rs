//! 内核控制台输出与 SBI ecall 转发（C1：0 行自研 SBI）。
//!
//! 所有 ecall 从 VS 模式发出：hedeleg 未委派 → trap 到 HS（hivebase），
//! 由 HS 转发到 M 态 rustsbi（console a7=1 / TIME set_timer / SRST shutdown）。
//! 这是「VS ecall → HS → M」的标准转发路径（D30）。

/// SBI legacy console_putchar（a7=1）。
#[inline]
pub fn ecall_putchar(c: u8) {
    unsafe {
        core::arch::asm!(
            "ecall",
            in("a7") 1usize,
            in("a0") c as usize,
            options(nomem, nostack, preserves_flags)
        );
    }
}

/// SBI TIME set_timer（a7="TIME", a6=0, a0=stime_value）。
#[inline]
pub fn ecall_set_timer(stime_value: usize) {
    unsafe {
        core::arch::asm!(
            "ecall",
            in("a7") 0x5449_4D45usize, // "TIME"
            in("a6") 0usize,
            in("a0") stime_value,
            options(nomem, nostack, preserves_flags)
        );
    }
}

/// SBI SRST system reset（a7="SRST", a6=0, a0=0 = Shutdown）。正常不返回。
#[inline]
pub fn ecall_shutdown() {
    unsafe {
        core::arch::asm!(
            "ecall",
            in("a7") 0x5352_5354usize, // "SRST"
            in("a6") 0usize,
            in("a0") 0usize,
            options(nomem, nostack, preserves_flags)
        );
    }
}

pub fn putchar(c: u8) {
    ecall_putchar(c);
}

pub fn putstr(s: &str) {
    for c in s.bytes() {
        putchar(c);
    }
}

pub fn putdec(mut n: usize) {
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
    putstr("0x");
    for shift in (0..usize::BITS).step_by(4).rev() {
        let nibble = ((v >> shift) & 0xf) as u8;
        putchar(if nibble < 10 { b'0' + nibble } else { b'a' + nibble - 10 });
    }
}

/// 停机（错误终止路径：QEMU 挂起 → run.sh 兜底超时，失败可观察）。
pub fn halt() -> ! {
    loop {
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack));
        }
    }
}
