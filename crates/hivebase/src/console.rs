//! 控制台输出与停机辅助（经 SBI legacy console，供 hivebase 与 boot 共用）。

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::workspace::WS_MAX;

/// 硬件 UART 接收环形缓冲容量（4096 字节 = 1 页 `.bss`，支撑大段多行脚本与长命令行突发粘贴；
/// 满环时停读 16550a `RBR` 并配合 PLIC `UART0_IRQ` 遮罩向宿主终端施加零丢字硬件 FIFO 流控反压）。
pub const UART_RX_CAP: usize = 4096;
/// QEMU `virt` 16550a UART0 物理基址与寄存器偏移（HS 物理直访，不经 guest 页表）。
pub const UART_BASE: usize = shared::virt_mmio::UART;
const UART_IER: usize = UART_BASE + 1;
const UART_IIR: usize = UART_BASE + 2;
const UART_FCR: usize = UART_BASE + 2;
/// 16550a `IER` bit 0：Enable Received Data Available Interrupt（仅使能 RX，禁止 TX 空中断风暴）。
const IER_ERBFI: u8 = 0x01;
const CTRL_C: u8 = 0x03;
/// HiveBase 全局工作区热键前缀（`Ctrl-]` / ASCII GS `0x1D`）。
pub const HOTKEY_PREFIX: u8 = 0x1D;
const HOTKEY_BATCH_CAP: usize = 8;

/// 单次硬件 UART RX 排空结果摘要（供 PLIC 外部中断处理器决定切屏、唤醒或满环反压遮罩）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UartPumpReport {
    /// 本次排空向 `UART_RX_RING` 投递的前景字节数（含 `Ctrl-C`）。
    pub rx_bytes: usize,
    /// 本次排空经 `Ctrl-]` 热键真实切换了前台工作区。
    pub switched: bool,
    /// 排空返回时 `UART_RX_RING` 是否已满（满环时硬件 16550a FIFO 保留未读字节施加反压，PLIC 需遮罩 `UART0_IRQ`）。
    pub rx_full: bool,
}

/// `Ctrl-]` 前缀热键解析出的控制动作（在释放 `RX_LOCK` 后执行，严禁持锁调用 `ws_switch`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    Switch(usize),
    List,
    Poweroff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RxEvent {
    Byte(u8),
    Action(HotkeyAction),
    Consumed,
}

/// 2 状态纯前缀热键过滤器（无锁、宿主可单测）：
/// - `armed == false`：遇到 `0x1D` 置位 `armed = true` 并吞掉前缀；其余字节原样透传（含 `0x03` `Ctrl-C`）；
/// - `armed == true`：复位 `armed = false`，`0..=7` -> `Switch(id)`，`l|L` -> `List`，
///   再次 `0x1D` -> 透传字面 `0x1D`，其余任意字节原样透传不吃输入。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HotkeyFilter {
    armed: bool,
}

impl HotkeyFilter {
    pub(crate) const fn new() -> Self {
        Self { armed: false }
    }

    pub(crate) fn feed(&mut self, b: u8) -> RxEvent {
        if !self.armed {
            if b == HOTKEY_PREFIX {
                self.armed = true;
                RxEvent::Consumed
            } else {
                RxEvent::Byte(b)
            }
        } else {
            self.armed = false;
            match b {
                b'0'..=b'7' => RxEvent::Action(HotkeyAction::Switch((b - b'0') as usize)),
                b'l' | b'L' => RxEvent::Action(HotkeyAction::List),
                b'P' => RxEvent::Action(HotkeyAction::Poweroff),
                HOTKEY_PREFIX => RxEvent::Byte(HOTKEY_PREFIX),
                other => RxEvent::Byte(other),
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn reset(&mut self) {
        self.armed = false;
    }
}

/// 硬件 UART 发送叶子自旋锁（关中断防同核重入，与 `HS_LOCK`、`VCON_LOCK`、`RX_LOCK`、`KLOG_LOCK` 完全解耦）。
static UART_TX_LOCK: AtomicBool = AtomicBool::new(false);

#[inline]
#[allow(deprecated)]
fn putchar_unlocked(c: u8) {
    #[cfg(target_arch = "riscv64")]
    sbi_rt::legacy::console_putchar(c as usize);
    #[cfg(not(target_arch = "riscv64"))]
    let _ = c;
}

#[inline]
fn with_uart_tx_lock<R>(f: impl FnOnce() -> R) -> R {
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
    while UART_TX_LOCK
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    let out = f();
    UART_TX_LOCK.store(false, Ordering::Release);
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
pub fn putchar(c: u8) {
    with_uart_tx_lock(|| putchar_unlocked(c));
}

pub fn putbytes(bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    with_uart_tx_lock(|| {
        for &c in bytes {
            putchar_unlocked(c);
        }
    });
}

#[inline]
#[allow(deprecated)]
pub fn raw_getchar() -> usize {
    #[cfg(target_arch = "riscv64")]
    {
        sbi_rt::legacy::console_getchar()
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        usize::MAX
    }
}

#[inline]
pub fn getchar() -> usize {
    raw_getchar()
}

#[derive(Clone, Copy)]
pub(crate) struct UartRxRing {
    buf: [u8; UART_RX_CAP],
    head: usize,
    len: usize,
    hotkey: HotkeyFilter,
}

impl UartRxRing {
    pub(crate) const fn new() -> Self {
        Self {
            buf: [0; UART_RX_CAP],
            head: 0,
            len: 0,
            hotkey: HotkeyFilter::new(),
        }
    }

    #[inline]
    pub(crate) fn is_full(&self) -> bool {
        self.len == UART_RX_CAP
    }

    pub(crate) fn push(&mut self, b: u8) {
        if self.len == UART_RX_CAP {
            if b == CTRL_C {
                // 确保 Ctrl-C 永远不被满环吞掉：覆盖最老字节。
                self.buf[self.head] = b;
                self.head = (self.head + 1) % UART_RX_CAP;
            }
            return;
        }
        let tail = (self.head + self.len) % UART_RX_CAP;
        self.buf[tail] = b;
        self.len += 1;
    }

    pub(crate) fn pop(&mut self) -> Option<u8> {
        if self.len == 0 {
            return None;
        }
        let b = self.buf[self.head];
        self.head = (self.head + 1) % UART_RX_CAP;
        self.len -= 1;
        Some(b)
    }

    pub(crate) fn contains(&self, target: u8) -> bool {
        (0..self.len).any(|i| self.buf[(self.head + i) % UART_RX_CAP] == target)
    }

    /// 原地双指针紧缩移除环内全部 `target` 字节（零栈空间开销，严禁在 HS 陷入栈分配 4 KiB 临时数组）。
    pub(crate) fn remove_all(&mut self, target: u8) {
        let mut write_idx = 0usize;
        for read_idx in 0..self.len {
            let src = (self.head + read_idx) % UART_RX_CAP;
            let b = self.buf[src];
            if b != target {
                let dst = (self.head + write_idx) % UART_RX_CAP;
                self.buf[dst] = b;
                write_idx += 1;
            }
        }
        self.len = write_idx;
    }

    #[cfg(test)]
    pub(crate) fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
        self.hotkey.reset();
    }
}

struct RxRingCell(UnsafeCell<UartRxRing>);
unsafe impl Sync for RxRingCell {}

static UART_RX_RING: RxRingCell = RxRingCell(UnsafeCell::new(UartRxRing::new()));
static RX_LOCK: AtomicBool = AtomicBool::new(false);
static CTRL_C_PENDING: [AtomicBool; WS_MAX] = [const { AtomicBool::new(false) }; WS_MAX];
static HOTKEY_SWITCHED: AtomicBool = AtomicBool::new(false);

/// 原子消费挂起的热键切屏标志（供 `trap.rs` 立即返回 `TRAP_ROT_STIP` 轮转主核）。
pub fn take_hotkey_switched() -> bool {
    HOTKEY_SWITCHED.swap(false, Ordering::AcqRel)
}

/// 查询软件 `UART_RX_RING` 当前是否处于满环反压状态（供 PLIC 遮罩后 Dekker 二次校验）。
pub fn is_rx_full() -> bool {
    with_rx_lock(|ring| ring.is_full())
}

#[inline]
fn with_rx_lock<R>(f: impl FnOnce(&mut UartRxRing) -> R) -> R {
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
    while RX_LOCK
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    let out = f(unsafe { &mut *UART_RX_RING.0.get() });
    RX_LOCK.store(false, Ordering::Release);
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

fn pump_locked(
    ring: &mut UartRxRing,
    fg_ws: usize,
    mut raw_read: impl FnMut() -> usize,
) -> ([Option<HotkeyAction>; HOTKEY_BATCH_CAP], usize, usize, bool) {
    let mut actions = [None; HOTKEY_BATCH_CAP];
    let mut count = 0usize;
    let mut rx_bytes = 0usize;
    for _ in 0..UART_RX_CAP {
        if ring.is_full() {
            // 满环反压：停止读取硬件 16550a RBR，让未读字节留在 16B 硬件 FIFO 中向宿主 PTY/管道施加反压，零丢字节。
            break;
        }
        let ch = raw_read();
        if (ch as u32) == u32::MAX {
            break;
        }
        let b = ch as u8;
        match ring.hotkey.feed(b) {
            RxEvent::Consumed => {}
            RxEvent::Byte(out_b) => {
                if out_b == CTRL_C && fg_ws < WS_MAX {
                    CTRL_C_PENDING[fg_ws].store(true, Ordering::Release);
                }
                ring.push(out_b);
                rx_bytes += 1;
            }
            RxEvent::Action(act) => {
                if count < HOTKEY_BATCH_CAP {
                    actions[count] = Some(act);
                    count += 1;
                }
                if matches!(act, HotkeyAction::Switch(_) | HotkeyAction::Poweroff) {
                    // 切屏或硬件电源键动作后的剩余硬件 FIFO 字节停止继续投递。
                    break;
                }
            }
        }
    }
    (actions, count, rx_bytes, ring.is_full())
}

/// 在已释放 `RX_LOCK` 后执行所有挂起的全局热键动作，严格遵守锁序不变量。
fn execute_hotkey_actions(actions: &[Option<HotkeyAction>]) -> bool {
    let mut switched = false;
    for act in actions.iter().flatten() {
        match *act {
            HotkeyAction::Switch(target) => {
                if crate::workspace::hotkey_switch(target) {
                    HOTKEY_SWITCHED.store(true, Ordering::Release);
                    switched = true;
                }
            }
            HotkeyAction::List => crate::workspace::hotkey_list(),
            HotkeyAction::Poweroff => {
                crate::workspace::hotkey_poweroff();
                HOTKEY_SWITCHED.store(true, Ordering::Release);
                switched = true;
            }
        }
    }
    switched
}

/// 从硬件 UART 预读挂起字节至前景 RX 环并返回排空报告（供 PLIC 外部中断处理器决定切屏、唤醒与满环遮罩）：
/// - `0x03` (`Ctrl-C`) 为当前前台工作区置位中断标志；
/// - `0x1D` (`Ctrl-]`) 识别全局热键并在释放 `RX_LOCK` 后执行切屏或摘要打印。
pub fn pump_uart_rx_report(fg_ws: usize) -> UartPumpReport {
    let (actions, count, rx_bytes, rx_full) =
        with_rx_lock(|ring| pump_locked(ring, fg_ws, raw_getchar));
    let switched = if count > 0 {
        execute_hotkey_actions(&actions[..count])
    } else {
        false
    };
    UartPumpReport {
        rx_bytes,
        switched,
        rx_full,
    }
}

/// 从硬件 UART 预读挂起字节至前景 RX 环（不关心摘要时的便捷封装）。
pub fn pump_uart_rx(fg_ws: usize) {
    let _ = pump_uart_rx_report(fg_ws);
}

/// 前台工作区非阻塞读取单字节：先排空硬件 FIFO 至 RX 环再出队；
/// 若此前因满环反压在 PLIC 遮罩了 `UART0_IRQ`，出队腾出槽位并释放 `RX_LOCK` 后立即重使能 `UART0_IRQ`。
pub fn getchar_fg(fg_ws: usize) -> usize {
    let (ch, actions, count, now_full) = with_rx_lock(|ring| {
        let (actions, count, _, _) = pump_locked(ring, fg_ws, raw_getchar);
        let has_switch = actions[..count]
            .iter()
            .any(|a| matches!(a, Some(HotkeyAction::Switch(_) | HotkeyAction::Poweroff)));
        if has_switch {
            return (usize::MAX, actions, count, ring.is_full());
        }
        let ch = match ring.pop() {
            Some(b) => {
                if b == CTRL_C && fg_ws < WS_MAX && !ring.contains(CTRL_C) {
                    CTRL_C_PENDING[fg_ws].store(false, Ordering::Release);
                }
                b as usize
            }
            None => usize::MAX,
        };
        (ch, actions, count, ring.is_full())
    });
    if !now_full {
        crate::plic::ensure_uart_rx_unmasked();
    }
    if count > 0 {
        let _ = execute_hotkey_actions(&actions[..count]);
    }
    ch
}

/// 原子消费 `caller_ws` 挂起的 `Ctrl-C` 标志；若消费成功且为前台工作区，同步移除 RX 环中残留的 `0x03`。
pub fn take_intr(caller_ws: usize, is_fg: bool) -> bool {
    if caller_ws >= WS_MAX {
        return false;
    }
    let (hit, actions, count, now_full) = with_rx_lock(|ring| {
        let (actions, count, _, _) = if is_fg {
            pump_locked(ring, caller_ws, raw_getchar)
        } else {
            ([None; HOTKEY_BATCH_CAP], 0, 0, ring.is_full())
        };
        let hit = if CTRL_C_PENDING[caller_ws].swap(false, Ordering::AcqRel) {
            if is_fg {
                ring.remove_all(CTRL_C);
            }
            true
        } else {
            false
        };
        (hit, actions, count, ring.is_full())
    });
    if is_fg && !now_full {
        crate::plic::ensure_uart_rx_unmasked();
    }
    if count > 0 {
        let _ = execute_hotkey_actions(&actions[..count]);
    }
    hit
}

pub fn clear_intr(ws_id: usize) {
    if ws_id < WS_MAX {
        CTRL_C_PENDING[ws_id].store(false, Ordering::Release);
    }
}

/// 由 Hypervisor 优雅下电协调器向目标工作区注入一次性前台唤醒中断标志（不污染 UART RX 环）。
pub fn arm_ws_intr(ws_id: usize) {
    if ws_id < WS_MAX {
        CTRL_C_PENDING[ws_id].store(true, Ordering::Release);
    }
}

/// 启动期使能 16550a 16 字节 RX FIFO（触发阈值 1 字节），避免单字节流控卡滞。
#[inline]
pub fn uart_enable_fifo() {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::ptr::write_volatile(UART_FCR as *mut u8, 0x01u8);
    }
}

/// 使能 QEMU `virt` 16550a UART0 接收数据可用硬件中断（`IER.ERBFI = 1`）。
///
/// 须在 `plic::init_global()` 与 `plic::init_hart(init_hart)` 之后调用；
/// 仅置位 bit 0（`ERBFI`）并关闭发送空中断（`ETBEI`），读取 `RBR` 排空 FIFO 后自动撤销 IRQ 10，杜绝中断风暴。
#[inline]
pub fn enable_rx_irq() {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::ptr::write_volatile(UART_IER as *mut u8, IER_ERBFI);
        let _ = core::ptr::read_volatile(UART_IIR as *const u8);
    }
}

fn putstr_unlocked(s: &str) {
    for c in s.bytes() {
        putchar_unlocked(c);
    }
}

pub fn putstr(s: &str) {
    with_uart_tx_lock(|| putstr_unlocked(s));
}

pub fn putstr_record(s: &str) {
    putstr(s);
}

pub fn putdec(mut n: usize) {
    with_uart_tx_lock(|| {
        if n == 0 {
            putchar_unlocked(b'0');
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
            putchar_unlocked(*b);
        }
    });
}

pub fn puthex(v: usize) {
    with_uart_tx_lock(|| {
        putchar_unlocked(b'0');
        putchar_unlocked(b'x');
        for shift in (0..usize::BITS).step_by(4).rev() {
            let nibble = ((v >> shift) & 0xf) as u8;
            putchar_unlocked(if nibble < 10 {
                b'0' + nibble
            } else {
                b'a' + nibble - 10
            });
        }
    });
}

static PANIC_OWNER: AtomicUsize = AtomicUsize::new(usize::MAX);

pub fn panic_try_own(hart: usize) -> bool {
    match PANIC_OWNER.compare_exchange(usize::MAX, hart, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => true,
        Err(owner) => owner == hart,
    }
}

pub fn putstr_emergency(s: &str) {
    putstr_unlocked(s);
}

pub fn putdec_emergency(mut n: usize) {
    if n == 0 {
        putchar_unlocked(b'0');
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
        putchar_unlocked(*b);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uart_rx_ring_preserves_fifo_and_ctrl_c_semantics() {
        crate::workspace::with_test_lock(|| {
            with_rx_lock(|r| r.clear());
            clear_intr(0);

            // Simulate typing "ab" + Ctrl-C + "cd" arriving on hardware UART while ws 0 is foreground.
            let input = [b'a', b'b', CTRL_C, b'c', b'd'];
            let mut idx = 0usize;
            with_rx_lock(|ring| {
                pump_locked(ring, 0, || {
                    if idx < input.len() {
                        let b = input[idx] as usize;
                        idx += 1;
                        b
                    } else {
                        usize::MAX
                    }
                });
            });
            assert!(CTRL_C_PENDING[0].load(Ordering::Acquire));

            // Kernel consumes Ctrl-C via take_intr(0, true): returns true once, strips 0x03, keeps "abcd".
            assert!(take_intr(0, true));
            assert!(!take_intr(0, true));
            assert_eq!(getchar_fg(0), b'a' as usize);
            assert_eq!(getchar_fg(0), b'b' as usize);
            assert_eq!(getchar_fg(0), b'c' as usize);
            assert_eq!(getchar_fg(0), b'd' as usize);
            assert_eq!(getchar_fg(0), usize::MAX);

            // When shell is idle at prompt, getchar_fg pops 0x03 directly and clears CTRL_C_PENDING.
            let prompt_in = [CTRL_C, b'x'];
            let mut pidx = 0usize;
            with_rx_lock(|ring| {
                pump_locked(ring, 0, || {
                    if pidx < prompt_in.len() {
                        let b = prompt_in[pidx] as usize;
                        pidx += 1;
                        b
                    } else {
                        usize::MAX
                    }
                });
            });
            assert!(CTRL_C_PENDING[0].load(Ordering::Acquire));
            assert_eq!(getchar_fg(0), CTRL_C as usize);
            assert!(!CTRL_C_PENDING[0].load(Ordering::Acquire));
            assert_eq!(getchar_fg(0), b'x' as usize);
            assert_eq!(getchar_fg(0), usize::MAX);
        });
    }

    #[test]
    fn hotkey_prefix_state_machine_and_pump_interception() {
        let mut hf = HotkeyFilter::new();
        // Normal bytes and Ctrl-C pass through untouched.
        assert_eq!(hf.feed(b'a'), RxEvent::Byte(b'a'));
        assert_eq!(hf.feed(CTRL_C), RxEvent::Byte(CTRL_C));

        // Ctrl-] + 0..=7 -> Switch(0..=7).
        for d in 0..=7u8 {
            assert_eq!(hf.feed(HOTKEY_PREFIX), RxEvent::Consumed);
            assert_eq!(
                hf.feed(b'0' + d),
                RxEvent::Action(HotkeyAction::Switch(d as usize))
            );
        }

        // Ctrl-] + l / L -> List.
        assert_eq!(hf.feed(HOTKEY_PREFIX), RxEvent::Consumed);
        assert_eq!(hf.feed(b'l'), RxEvent::Action(HotkeyAction::List));
        assert_eq!(hf.feed(HOTKEY_PREFIX), RxEvent::Consumed);
        assert_eq!(hf.feed(b'L'), RxEvent::Action(HotkeyAction::List));

        // Ctrl-] + uppercase 'P' -> Poweroff; lowercase 'p' passes through untouched.
        assert_eq!(hf.feed(HOTKEY_PREFIX), RxEvent::Consumed);
        assert_eq!(hf.feed(b'P'), RxEvent::Action(HotkeyAction::Poweroff));
        assert_eq!(hf.feed(HOTKEY_PREFIX), RxEvent::Consumed);
        assert_eq!(hf.feed(b'p'), RxEvent::Byte(b'p'));

        // Ctrl-] + Ctrl-] -> literal 0x1D.
        assert_eq!(hf.feed(HOTKEY_PREFIX), RxEvent::Consumed);
        assert_eq!(hf.feed(HOTKEY_PREFIX), RxEvent::Byte(HOTKEY_PREFIX));

        // Ctrl-] + 'a' -> 'a' (never eats normal input).
        assert_eq!(hf.feed(HOTKEY_PREFIX), RxEvent::Consumed);
        assert_eq!(hf.feed(b'a'), RxEvent::Byte(b'a'));

        // Verify pump_locked collects List/Switch actions, stops pumping on Switch, and leaves normal Ctrl-C intact.
        crate::workspace::with_test_lock(|| {
            with_rx_lock(|r| r.clear());
            clear_intr(0);

            let seq = [
                HOTKEY_PREFIX,
                b'l',
                HOTKEY_PREFIX,
                HOTKEY_PREFIX,
                HOTKEY_PREFIX,
                b'a',
                CTRL_C,
                HOTKEY_PREFIX,
                b'1',
                b'z', // trailing byte after Switch must stay unread in hardware FIFO!
            ];
            let mut idx = 0usize;
            let (actions, count, rx_bytes, rx_full) = with_rx_lock(|ring| {
                pump_locked(ring, 0, || {
                    if idx < seq.len() {
                        let b = seq[idx] as usize;
                        idx += 1;
                        b
                    } else {
                        usize::MAX
                    }
                })
            });
            assert_eq!(count, 2);
            assert_eq!(rx_bytes, 3);
            assert!(!rx_full);
            assert_eq!(actions[0], Some(HotkeyAction::List));
            assert_eq!(actions[1], Some(HotkeyAction::Switch(1)));
            // Stopped right after '1', leaving trailing 'z' unread in hardware FIFO.
            assert_eq!(idx, seq.len() - 1);
            assert!(CTRL_C_PENDING[0].load(Ordering::Acquire));

            // Ring holds [0x1D, 'a', 0x03].
            assert_eq!(getchar_fg(0), HOTKEY_PREFIX as usize);
            assert_eq!(getchar_fg(0), b'a' as usize);
            assert_eq!(getchar_fg(0), CTRL_C as usize);
            assert!(!CTRL_C_PENDING[0].load(Ordering::Acquire));
            assert_eq!(getchar_fg(0), usize::MAX);
        });
    }

    #[test]
    fn large_paste_burst_applies_lossless_backpressure_and_inplace_remove_all() {
        crate::workspace::with_test_lock(|| {
            with_rx_lock(|r| r.clear());
            clear_intr(0);

            // 1. Simulate a 6000-byte unthrottled paste (> UART_RX_CAP = 4096):
            //    pump_locked MUST stop reading hardware RBR at exactly 4096 bytes so zero bytes are dropped.
            let total = UART_RX_CAP + 1904;
            let mut stream = [0u8; UART_RX_CAP + 1904];
            for (i, slot) in stream.iter_mut().enumerate() {
                // Keep bytes printable ASCII (no 0x03 Ctrl-C or 0x1D Ctrl-])
                *slot = b'!' + (i % 90) as u8;
            }
            let mut hw_idx = 0usize;
            let (_, count, rx_bytes, rx_full) = with_rx_lock(|ring| {
                pump_locked(ring, 0, || {
                    if hw_idx < total {
                        let b = stream[hw_idx] as usize;
                        hw_idx += 1;
                        b
                    } else {
                        usize::MAX
                    }
                })
            });
            assert_eq!(count, 0);
            assert_eq!(rx_bytes, UART_RX_CAP);
            assert!(rx_full);
            assert!(is_rx_full());
            // Hardware FIFO retained every byte past 4096 untouched!
            assert_eq!(hw_idx, UART_RX_CAP);

            // Calling pump_locked again while ring is still full reads 0 bytes from hardware FIFO.
            let (_, _, rx_again, full_again) = with_rx_lock(|ring| {
                pump_locked(ring, 0, || {
                    panic!("pump_locked must NOT read hardware RBR when UART_RX_RING is full");
                })
            });
            assert_eq!(rx_again, 0);
            assert!(full_again);

            // Interleaved consumer pops + hardware pumps recover all 6000 bytes in exact byte-for-byte order!
            let mut received = [0u8; UART_RX_CAP + 1904];
            let mut recv_n = 0usize;
            while recv_n < total {
                for _ in 0..257 {
                    let c = getchar_fg(0);
                    if c == usize::MAX {
                        break;
                    }
                    received[recv_n] = c as u8;
                    recv_n += 1;
                }
                with_rx_lock(|ring| {
                    let _ = pump_locked(ring, 0, || {
                        if hw_idx < total {
                            let b = stream[hw_idx] as usize;
                            hw_idx += 1;
                            b
                        } else {
                            usize::MAX
                        }
                    });
                });
            }
            assert_eq!(hw_idx, total);
            assert_eq!(recv_n, total);
            assert_eq!(&received[..], &stream[..]);
            assert!(!is_rx_full());

            // 2. Verify wrap-around in-place remove_all(CTRL_C) preserves order without corrupting head/tail.
            with_rx_lock(|ring| {
                ring.clear();
                ring.head = UART_RX_CAP - 3;
                for &b in &[b'A', CTRL_C, b'B', CTRL_C, b'C', b'D', CTRL_C] {
                    ring.push(b);
                }
                ring.remove_all(CTRL_C);
                assert_eq!(ring.pop(), Some(b'A'));
                assert_eq!(ring.pop(), Some(b'B'));
                assert_eq!(ring.pop(), Some(b'C'));
                assert_eq!(ring.pop(), Some(b'D'));
                assert_eq!(ring.pop(), None);
            });
        });
    }
}
