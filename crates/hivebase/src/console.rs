//! 控制台输出与停机辅助：全部走 rustsbi-qemu 固件的 SBI legacy console。
//! 与 boot crate 同风格（boot 是二进制 crate，无法复用其私有 helper，故本 crate
//! 保留一份局部实现）。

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

/// 停机（无限 wfi 循环）：仅用于错误终止路径，使 QEMU 挂起、run.sh 兜底超时，
/// 把失败变成可观察信号而不是静默退出。正常路径走 SBI shutdown。
pub fn halt() -> ! {
    loop {
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack));
        }
    }
}
