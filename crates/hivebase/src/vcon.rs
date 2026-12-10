//! 每 Workspace 4 KiB 虚拟控制台环形缓冲（隔离后台 `daemon on` 输出，避免污染前台终端）。

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::console::{putchar, putdec, putstr};
use crate::workspace::WS_MAX;

/// 单 Workspace 虚拟控制台环形缓冲容量（4 KiB；`WS_MAX = 8` 共占 32 KiB `.bss`）。
pub const VCON_CAP: usize = 4096;

#[derive(Clone, Copy)]
pub struct VConRing {
    buf: [u8; VCON_CAP],
    head: usize,
    len: usize,
    dropped: usize,
}

impl VConRing {
    pub const fn new() -> Self {
        Self {
            buf: [0; VCON_CAP],
            head: 0,
            len: 0,
            dropped: 0,
        }
    }

    pub fn push(&mut self, byte: u8) {
        if self.len == VCON_CAP {
            self.buf[self.head] = byte;
            self.head = (self.head + 1) % VCON_CAP;
            self.dropped = self.dropped.saturating_add(1);
        } else {
            let tail = (self.head + self.len) % VCON_CAP;
            self.buf[tail] = byte;
            self.len += 1;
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
            emit(self.buf[(self.head + i) % VCON_CAP]);
        }
        self.len
    }

    pub fn drain_to(&mut self, emit: impl FnMut(u8)) -> usize {
        let n = self.peek_to(emit);
        self.clear();
        n
    }

    fn snapshot(&self, dst: &mut [u8; VCON_CAP]) -> (usize, usize) {
        let dropped = self.dropped();
        let mut idx = 0usize;
        let n = self.peek_to(|b| {
            dst[idx] = b;
            idx += 1;
        });
        (n, dropped)
    }

    fn take_snapshot(&mut self, dst: &mut [u8; VCON_CAP]) -> (usize, usize) {
        let dropped = self.dropped();
        let mut idx = 0usize;
        let n = self.drain_to(|b| {
            dst[idx] = b;
            idx += 1;
        });
        (n, dropped)
    }
}

struct VCons(UnsafeCell<[VConRing; WS_MAX]>);
unsafe impl Sync for VCons {}

static VCONS: VCons = VCons(UnsafeCell::new([const { VConRing::new() }; WS_MAX]));
static VCON_LOCK: AtomicBool = AtomicBool::new(false);

#[inline]
fn with_vcon_lock<R>(f: impl FnOnce(&mut [VConRing; WS_MAX]) -> R) -> R {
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
    while VCON_LOCK
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    let out = f(unsafe { &mut *VCONS.0.get() });
    VCON_LOCK.store(false, Ordering::Release);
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

pub fn push(ws_id: usize, byte: u8) {
    if ws_id >= WS_MAX {
        return;
    }
    with_vcon_lock(|rings| rings[ws_id].push(byte));
}

pub fn clear(ws_id: usize) {
    if ws_id >= WS_MAX {
        return;
    }
    with_vcon_lock(|rings| rings[ws_id].clear());
}

#[cfg(test)]
pub fn len(ws_id: usize) -> usize {
    if ws_id >= WS_MAX {
        return 0;
    }
    with_vcon_lock(|rings| rings[ws_id].len())
}

/// 切换前台到 `ws_id` 时若该工作区存在后台缓存输出，原子排空并带分隔头刷到硬件 UART。
pub fn flush_on_switch(ws_id: usize) -> usize {
    if ws_id >= WS_MAX {
        return 0;
    }
    let mut snap = [0u8; VCON_CAP];
    let (n, dropped) = with_vcon_lock(|rings| {
        let r = &mut rings[ws_id];
        if r.len() == 0 {
            return (0, 0);
        }
        r.take_snapshot(&mut snap)
    });
    if n == 0 {
        return 0;
    }
    putstr("\n--- [ws ");
    putdec(ws_id);
    putstr(" buffered output (");
    putdec(n);
    putstr("B");
    if dropped > 0 {
        putstr(", ");
        putdec(dropped);
        putstr("B dropped");
    }
    putstr(")] ---\n");
    for &b in &snap[..n] {
        putchar(b);
    }
    if snap[n - 1] != b'\n' {
        putchar(b'\n');
    }
    putstr("--- [end buffered output] ---\n");
    n
}

/// 供 `WS_OP_VCON_DUMP` 调用：将目标 Workspace 虚拟控制台缓冲打印到前台 UART，
/// `clear == true` 时同步清空，返回转储字节数（为 0 时不打印任何内容）。
pub fn dump_to_uart(ws_id: usize, clear: bool) -> usize {
    if ws_id >= WS_MAX {
        return 0;
    }
    let mut snap = [0u8; VCON_CAP];
    let (n, dropped) = with_vcon_lock(|rings| {
        let r = &mut rings[ws_id];
        if r.is_empty() {
            return (0, 0);
        }
        if clear {
            r.take_snapshot(&mut snap)
        } else {
            r.snapshot(&mut snap)
        }
    });
    if n == 0 {
        return 0;
    }
    putstr("ws: logs id ");
    putdec(ws_id);
    if dropped > 0 {
        putstr(" (");
        putdec(dropped);
        putstr("B dropped)");
    }
    putstr(":\n");
    for &b in &snap[..n] {
        putchar(b);
    }
    if snap[n - 1] != b'\n' {
        putchar(b'\n');
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vcon_ring_wraparound_dropped_peek_and_drain() {
        let mut ring = VConRing::new();
        assert_eq!(ring.len(), 0);
        assert!(ring.is_empty());
        assert_eq!(ring.dropped(), 0);

        for &b in b"hello\n" {
            ring.push(b);
        }
        assert_eq!(ring.len(), 6);
        assert_eq!(ring.dropped(), 0);

        // peek_to preserves contents and length.
        let mut peeked = [0u8; 16];
        let mut idx = 0;
        let n = ring.peek_to(|b| {
            peeked[idx] = b;
            idx += 1;
        });
        assert_eq!(n, 6);
        assert_eq!(&peeked[..n], b"hello\n");
        assert_eq!(ring.len(), 6);

        // Push past VCON_CAP (4096): total 6 + 4100 = 4106 bytes -> 10 bytes dropped.
        for i in 0..4100usize {
            ring.push(b'A' + (i % 26) as u8);
        }
        assert_eq!(ring.len(), VCON_CAP);
        assert_eq!(ring.dropped(), 10);

        // Verify oldest retained byte is byte #10 overall (4th byte of the 4100-byte run, index 4 -> 'E')
        // and newest byte is index 4099 -> 'A' + (4099 % 26).
        let mut drained = [0u8; VCON_CAP];
        let mut pos = 0;
        let dn = ring.drain_to(|b| {
            drained[pos] = b;
            pos += 1;
        });
        assert_eq!(dn, VCON_CAP);
        assert_eq!(ring.len(), 0);
        assert!(ring.is_empty());
        assert_eq!(ring.dropped(), 0);
        assert_eq!(drained[0], b'A' + (4 % 26) as u8);
        assert_eq!(drained[VCON_CAP - 1], b'A' + (4099 % 26) as u8);
        for (offset, &got) in drained.iter().enumerate() {
            let expected = b'A' + ((4 + offset) % 26) as u8;
            assert_eq!(got, expected, "mismatch at ring offset {offset}");
        }
    }

    #[test]
    fn vcon_global_push_peek_and_clear_roundtrip() {
        crate::workspace::with_test_lock(|| {
            clear(1);
            assert_eq!(len(1), 0);
            for &b in b"bg-log\n" {
                push(1, b);
            }
            assert_eq!(len(1), 7);
            // dump_to_uart with clear=false keeps buffer intact.
            assert_eq!(dump_to_uart(1, false), 7);
            assert_eq!(len(1), 7);
            // dump_to_uart with clear=true empties buffer.
            assert_eq!(dump_to_uart(1, true), 7);
            assert_eq!(len(1), 0);
            assert_eq!(dump_to_uart(1, false), 0);
        });
    }
}
