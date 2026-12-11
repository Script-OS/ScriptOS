//! 每 Workspace 16 KiB `dmesg` 环形日志缓冲（承载 HiveBase 启动日志、VS 内核与系统服务日志）。

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::console::{putbytes, putchar, putdec, puthex, putstr};
use crate::workspace::WS_MAX;

/// 单 Workspace `dmesg` 环形缓冲容量（16 KiB；`WS_MAX = 8` 共占 128 KiB `.bss`）。
pub const KLOG_CAP: usize = 16_384;

#[derive(Clone, Copy)]
pub struct KLogRing {
    buf: [u8; KLOG_CAP],
    head: usize,
    len: usize,
    dropped: usize,
}

impl KLogRing {
    pub const fn new() -> Self {
        Self {
            buf: [0; KLOG_CAP],
            head: 0,
            len: 0,
            dropped: 0,
        }
    }

    pub fn push(&mut self, byte: u8) {
        if self.len == KLOG_CAP {
            self.buf[self.head] = byte;
            self.head = (self.head + 1) % KLOG_CAP;
            self.dropped = self.dropped.saturating_add(1);
        } else {
            let tail = (self.head + self.len) % KLOG_CAP;
            self.buf[tail] = byte;
            self.len += 1;
        }
    }

    pub fn push_bytes(&mut self, data: &[u8]) {
        for &b in data {
            self.push(b);
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn dropped(&self) -> usize {
        self.dropped
    }

    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
        self.dropped = 0;
    }

    pub fn peek_to(&self, mut emit: impl FnMut(u8)) -> usize {
        for i in 0..self.len {
            emit(self.buf[(self.head + i) % KLOG_CAP]);
        }
        self.len
    }

    pub fn drain_to(&mut self, emit: impl FnMut(u8)) -> usize {
        let n = self.peek_to(emit);
        self.clear();
        n
    }

    fn snapshot(&self, dst: &mut [u8; KLOG_CAP]) -> usize {
        let mut idx = 0usize;
        self.peek_to(|b| {
            dst[idx] = b;
            idx += 1;
        })
    }

    fn take_snapshot(&mut self, dst: &mut [u8; KLOG_CAP]) -> usize {
        let mut idx = 0usize;
        self.drain_to(|b| {
            dst[idx] = b;
            idx += 1;
        })
    }
}

struct KLogs(UnsafeCell<[KLogRing; WS_MAX]>);
unsafe impl Sync for KLogs {}

static KLOGS: KLogs = KLogs(UnsafeCell::new([const { KLogRing::new() }; WS_MAX]));
static KLOG_LOCK: AtomicBool = AtomicBool::new(false);

struct DumpBuf(UnsafeCell<[u8; KLOG_CAP]>);
unsafe impl Sync for DumpBuf {}

static DUMP_BUF: DumpBuf = DumpBuf(UnsafeCell::new([0; KLOG_CAP]));
static DUMP_LOCK: AtomicBool = AtomicBool::new(false);

#[inline]
fn with_irq_spinlock<R>(lock: &AtomicBool, f: impl FnOnce() -> R) -> R {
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
    while lock
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    let out = f();
    lock.store(false, Ordering::Release);
    #[cfg(target_arch = "riscv64")]
    if (sie & 2) != 0 {
        unsafe {
            core::arch::asm!("csrs sstatus, {b}", b = in(reg) 2, options(nomem, nostack));
        }
    }
    #[cfg(not(target_arch = "riscv64"))]
    let _ = sie;
    out
}

#[inline]
fn with_klog_lock<R>(f: impl FnOnce(&mut [KLogRing; WS_MAX]) -> R) -> R {
    with_irq_spinlock(&KLOG_LOCK, || f(unsafe { &mut *KLOGS.0.get() }))
}

pub fn push_bytes(ws_id: usize, data: &[u8]) {
    if ws_id >= WS_MAX || data.is_empty() {
        return;
    }
    with_klog_lock(|rings| rings[ws_id].push_bytes(data));
}

pub fn klog_str(ws_id: usize, s: &str) {
    push_bytes(ws_id, s.as_bytes());
}

pub fn push_packed(ws_id: usize, packed: u64, len: usize) -> bool {
    if ws_id >= WS_MAX || !(1..=8).contains(&len) {
        return false;
    }
    let bytes = packed.to_le_bytes();
    push_bytes(ws_id, &bytes[..len]);
    true
}

pub fn boot_str(s: &str) {
    klog_str(0, s);
}

pub fn boot_dec(mut n: usize) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    push_bytes(0, &buf[i..]);
}

pub fn boot_hex(v: usize) {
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
    push_bytes(0, &buf[..total]);
}

/// 严重错误/安全拦截同时输出到 UART 与当前（或 ws 0）`klog` 环。
pub fn alert_str(s: &str) {
    putstr(s);
    let ws = crate::workspace::current_ws_id().unwrap_or(0);
    klog_str(ws, s);
}

pub fn alert_dec(mut n: usize) {
    putdec(n);
    let ws = crate::workspace::current_ws_id().unwrap_or(0);
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    push_bytes(ws, &buf[i..]);
}

pub fn alert_hex(v: usize) {
    puthex(v);
    let ws = crate::workspace::current_ws_id().unwrap_or(0);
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
    push_bytes(ws, &buf[..total]);
}

pub fn clear(ws_id: usize) {
    if ws_id >= WS_MAX {
        return;
    }
    with_klog_lock(|rings| rings[ws_id].clear());
}

#[cfg(test)]
pub fn len(ws_id: usize) -> usize {
    if ws_id >= WS_MAX {
        return 0;
    }
    with_klog_lock(|rings| rings[ws_id].len())
}

/// 供 `WS_OP_KLOG_DUMP` 调用：将目标 Workspace 的 16 KiB `dmesg` 缓冲转储到前台 UART，
/// `clear == true` 时同步清空，返回转储字节数。
pub fn dump_to_uart(ws_id: usize, clear: bool) -> usize {
    if ws_id >= WS_MAX {
        return 0;
    }
    with_irq_spinlock(&DUMP_LOCK, || {
        let snap = unsafe { &mut *DUMP_BUF.0.get() };
        let n = with_klog_lock(|rings| {
            let r = &mut rings[ws_id];
            if r.is_empty() {
                return 0;
            }
            if clear {
                r.take_snapshot(snap)
            } else {
                r.snapshot(snap)
            }
        });
        if n == 0 {
            return 0;
        }
        let is_fg = ws_id == crate::workspace::foreground();
        if is_fg {
            putbytes(&snap[..n]);
            if snap[n - 1] != b'\n' {
                putchar(b'\n');
            }
        } else {
            for &b in &snap[..n] {
                crate::vcon::push(ws_id, b);
            }
            if snap[n - 1] != b'\n' {
                crate::vcon::push(ws_id, b'\n');
            }
        }
        n
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn klog_ring_wraparound_dropped_peek_and_drain() {
        let mut ring = KLogRing::new();
        assert_eq!(ring.len(), 0);
        assert!(ring.is_empty());
        assert_eq!(ring.dropped(), 0);

        ring.push_bytes(b"[hivebase] boot\n");
        assert_eq!(ring.len(), 16);
        assert_eq!(ring.dropped(), 0);

        // peek_to preserves contents and length.
        let mut peeked = [0u8; 32];
        let mut idx = 0;
        let n = ring.peek_to(|b| {
            peeked[idx] = b;
            idx += 1;
        });
        assert_eq!(n, 16);
        assert_eq!(&peeked[..n], b"[hivebase] boot\n");
        assert_eq!(ring.len(), 16);

        // Overflow past 16 KiB (16 + 16_400 = 16_416 -> 32 bytes dropped).
        for i in 0..16_400usize {
            ring.push(b'a' + (i % 26) as u8);
        }
        assert_eq!(ring.len(), KLOG_CAP);
        assert_eq!(ring.dropped(), 32);

        // Verify oldest retained byte is byte #32 overall (index 16 of the 16_400-byte run).
        let mut drained = [0u8; KLOG_CAP];
        let mut pos = 0;
        let dn = ring.drain_to(|b| {
            drained[pos] = b;
            pos += 1;
        });
        assert_eq!(dn, KLOG_CAP);
        assert_eq!(ring.len(), 0);
        assert!(ring.is_empty());
        assert_eq!(ring.dropped(), 0);
        for (offset, &got) in drained.iter().enumerate() {
            let expected = b'a' + ((16 + offset) % 26) as u8;
            assert_eq!(got, expected, "mismatch at klog offset {offset}");
        }
    }

    #[test]
    fn klog_packed_write_dump_and_clear_roundtrip() {
        crate::workspace::with_test_lock(|| {
            clear(0);
            assert_eq!(len(0), 0);

            // Reject invalid packed lengths (0 and >8) and out-of-range ws_id.
            assert!(!push_packed(0, 0, 0));
            assert!(!push_packed(0, 0, 9));
            assert!(!push_packed(WS_MAX, 0x41, 1));
            assert_eq!(len(0), 0);

            // Append valid 8-byte and 4-byte packed chunks.
            let chunk1 = u64::from_le_bytes(*b"[klog] o");
            let chunk2 = u64::from_le_bytes([b'k', b'!', b'\n', 0, 0, 0, 0, 0]);
            assert!(push_packed(0, chunk1, 8));
            assert!(push_packed(0, chunk2, 3));
            assert_eq!(len(0), 11);

            // Non-clearing dump returns byte count and retains buffer contents.
            assert_eq!(dump_to_uart(0, false), 11);
            assert_eq!(len(0), 11);

            // Clearing dump returns byte count and empties the ring.
            assert_eq!(dump_to_uart(0, true), 11);
            assert_eq!(len(0), 0);
            assert_eq!(dump_to_uart(0, false), 0);
        });
    }
}
