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

/// SBI legacy console_getchar（a7=2；Task J D47）：VS ecall → HS 转发 →
/// M 态 rustsbi（固件补丁非阻塞语义）。返回字符 0..=255 或 usize::MAX
/// （-1 = 无数据）。内核只转发不缓存（输入缓冲在 shell 层）。
#[inline]
pub fn ecall_getchar() -> usize {
    let c: usize;
    unsafe {
        core::arch::asm!(
            "ecall",
            in("a7") 2usize,
            lateout("a0") c,
            options(nomem, nostack, preserves_flags)
        );
    }
    c
}

/// workspace 操作组转发（syscall 12，Task W1）：VS ecall a7=0x57533132
/// （"WS12"）→ HS（hivebase guest 表，D28）。内核只校验参数并转发，
/// **不承载 workspace 语义**——(err, data) 原样传回（a0/a1）。字段语义
/// 按 op 见 shared/ SYSCALL_WORKSPACE 契约（list 位图/status 状态+区域/
/// create/destroy/restart/switch/self/grow/quota/shrink）。
/// `reserved` 写入 a2：op 0–6/8 调用方必须传 0（W1 实测——不显式置 0 会
/// 把内核 a2 残值传给 HS → InvalidArg）；MEM-1/6 op 7/9 传 2MiB 单位数。
#[inline]
pub fn ecall_workspace(op: usize, id: usize, reserved: usize) -> (usize, usize) {
    let err: usize;
    let data: usize;
    unsafe {
        core::arch::asm!(
            "ecall",
            inlateout("a0") op => err,
            inlateout("a1") id => data,
            in("a2") reserved,
            in("a7") 0x5753_3132usize, // "WS12"（与 hivebase trap.rs ECALL_WS_OPS 互指）
            options(nomem, nostack, preserves_flags)
        );
    }
    (err, data)
}

/// 三参数 Workspace 操作转发（如 `WS_OP_SET_NAME(ws_id, lo, hi)`，零指针翻译）。
#[inline]
pub fn ecall_workspace3(op: usize, a1: usize, a2: usize, a3: usize) -> (usize, usize) {
    let err: usize;
    let data: usize;
    unsafe {
        core::arch::asm!(
            "ecall",
            inlateout("a0") op => err,
            inlateout("a1") a1 => data,
            in("a2") a2,
            in("a3") a3,
            in("a7") 0x5753_3132usize,
            options(nomem, nostack, preserves_flags)
        );
    }
    (err, data)
}

/// Workspace 中断标志原子消费（仅由微内核内部在定时器/空闲唤醒/子进程输入路径调用）。
#[inline]
pub fn ws_take_intr() -> bool {
    let (err, hit) = ecall_workspace(shared::WS_OP_TAKE_INTR as usize, 0, 0);
    err == shared::Error::Success as usize && hit != 0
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

/// 将字节切片按 8 字节小端分片写入本 Workspace 的 HiveBase 16 KiB `dmesg` 环形日志。
pub fn klog_bytes(bytes: &[u8]) {
    for chunk in bytes.chunks(8) {
        let mut buf = [0u8; 8];
        buf[..chunk.len()].copy_from_slice(chunk);
        let packed = u64::from_le_bytes(buf) as usize;
        let _ = ecall_workspace(shared::WS_OP_KLOG_WRITE as usize, packed, chunk.len());
    }
}

pub fn klog_str(s: &str) {
    klog_bytes(s.as_bytes());
}

pub fn klog_dec(n: usize) {
    klog_str(putdec_str(n));
}

pub fn klog_hex(v: usize) {
    let mut buf = [0u8; 18];
    buf[0] = b'0';
    buf[1] = b'x';
    for (idx, shift) in (0..usize::BITS).step_by(4).rev().enumerate() {
        let nibble = ((v >> shift) & 0xf) as u8;
        buf[2 + idx] = if nibble < 10 {
            b'0' + nibble
        } else {
            b'a' + nibble - 10
        };
    }
    let total = 2 + (usize::BITS as usize / 4);
    klog_bytes(&buf[..total]);
}

/// 致命故障与内核恐慌同时输出至 UART 与 `dmesg` 环形日志。
pub fn log_both_str(s: &str) {
    putstr(s);
    klog_str(s);
}

pub fn log_both_dec(n: usize) {
    let s = putdec_str(n);
    putstr(s);
    klog_str(s);
}

pub fn log_both_hex(v: usize) {
    puthex(v);
    klog_hex(v);
}

pub fn putdec(n: usize) {
    putstr(putdec_str(n));
}

/// putdec 的字符串形式（供组合打印）：返回静态缓冲（单 hart 顺序模型下
/// 复用安全）。注意：返回值不含 NUL（BUF[23] 仅作内部终止哨兵），避免
/// 向串口输出嵌入 NUL 字节污染日志。
pub fn putdec_str(mut n: usize) -> &'static str {
    // 24 字节：最多 20 位数字 + 终止哨兵。
    static mut BUF: [u8; 24] = [0; 24];
    if n == 0 {
        // SAFETY：单 hart 顺序执行。
        unsafe {
            BUF[0] = b'0';
            BUF[1] = 0;
            return core::str::from_utf8_unchecked(&BUF[0..1]);
        }
    }
    let mut i = 23usize;
    while n > 0 {
        i -= 1;
        // SAFETY：单 hart 顺序执行。
        unsafe { BUF[i] = b'0' + (n % 10) as u8 };
        n /= 10;
    }
    // 数字占 BUF[i..23]，BUF[23] 为哨兵（i ≤ 22，不会覆盖数字）；
    // 返回切片不含哨兵。
    // SAFETY：单 hart 顺序执行。
    unsafe {
        BUF[23] = 0;
        core::str::from_utf8_unchecked(&BUF[i..23])
    }
}

pub fn puthex(v: usize) {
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

/// 停机（错误终止路径：QEMU 挂起 → run.sh 兜底超时，失败可观察）。
pub fn halt() -> ! {
    loop {
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack));
        }
    }
}
