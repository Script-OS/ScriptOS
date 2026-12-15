//! virtio-blk legacy MMIO 驱动（Task FS-BLK）。
//!
//! 平台事实与 [`net::virtio`] 同一份 QEMU 11 virt 机实测：Version=1、
//! GuestPageSize + QueueAlign + QueuePFN、无 FEATURES_OK。本 crate **零
//! `.bss`/`.data`**——无 `static`；全部状态由调用方提供的 W 块切片持有
//! （`service-blk` 映像 R|X，`blk_entry.S` 不清 bss）。
//!
//! 每个设备使用调用者指定的 MMIO 槽和私有队列。单队列 16 描述符。
//! 每 I/O 三条链：`virtio_blk_req` 16B + 512B 数据 + 1B status。
//! QueuePFN 和描述符使用设备可见的宿主物理地址。

#![no_std]

/// QEMU virt 机 virtio-mmio 首槽（扫描起点）。
pub const VIRTIO_MMIO_BASE: usize = 0x1000_1000;
/// 槽间距（DTB 实证 0x1000；8 槽）。
pub const VIRTIO_MMIO_SLOT_STRIDE: usize = 0x1000;
/// 槽数。
pub const VIRTIO_MMIO_SLOTS: usize = 8;
/// virtio-blk DeviceID。
pub const DEVICE_ID_BLK: u32 = 2;
/// virtio magic。
pub const MAGIC_VIRTIO: u32 = 0x7472_6976;
/// QEMU 11 virt 机 legacy Version。
pub const VERSION_LEGACY: u32 = 1;

/// 单队列描述符数（2 的幂；FS-BLK 规格 = 16）。
pub const QUEUE_CAP: usize = 16;
/// 扇区字节。
pub const SECTOR_SIZE: usize = 512;

/// W 块内环基址偏移（4KiB 对齐；QueuePFN = `(W_GPA + BLK_VIRTIO_OFF) >> 12`）。
pub const BLK_VIRTIO_OFF: usize = 0x1_0000;

// ---- 环内布局（相对 BLK_VIRTIO_OFF；legacy 三环连续） ----
/// 描述符表（16 × 16B = 256B）。
pub const DESC_OFF: usize = 0x0000;
/// avail 环（4 + 16×2 = 36B；紧随 desc）。
pub const AVAIL_OFF: usize = 0x0100;
/// Legacy QueueAlign = 4096，used 环单独从第 2 页开始。
pub const USED_OFF: usize = 0x1000;
/// `virtio_blk_req`（type/reserved/sector，16B）。
pub const REQ_HDR_OFF: usize = 0x0200;
/// 1B 状态（设备写）。
pub const STATUS_OFF: usize = 0x0210;
/// 驱动自有 512B bounce（4KiB 页内 512 对齐；再拷到调用方）。
pub const DATA_BOUNCE_OFF: usize = 0x0400;
/// DMA 切片最小需求。
pub const DMA_MIN_SIZE: usize = USED_OFF + 6 + QUEUE_CAP * 8;

/// virtio-blk 请求 type：读设备（IN）。
pub const VIRTIO_BLK_T_IN: u32 = 0;
/// virtio-blk 请求 type：写设备（OUT）。驱动实现；盘 1 写闸在 service-blk。
pub const VIRTIO_BLK_T_OUT: u32 = 1;
/// virtio-blk 请求 type：刷写设备易失写缓存至持久介质（FLUSH，VirtIO 规范 §5.2.6，`sector = 0`）。
pub const VIRTIO_BLK_T_FLUSH: u32 = 4;
/// virtio-blk 特性位：`VIRTIO_BLK_F_FLUSH`（bit 9，设备支持显式缓存刷盘）。
pub const VIRTIO_BLK_F_FLUSH: u32 = 1 << 9;

/// 设备状态：成功。
pub const VIRTIO_BLK_S_OK: u8 = 0;

// ---- MMIO 寄存器（legacy） ----
const REG_MAGIC: usize = 0x000;
const REG_VERSION: usize = 0x004;
const REG_DEVICE_ID: usize = 0x008;
const REG_DEVICE_FEATURES: usize = 0x010;
const REG_DEVICE_FEATURES_SEL: usize = 0x014;
const REG_DRIVER_FEATURES: usize = 0x020;
const REG_DRIVER_FEATURES_SEL: usize = 0x024;
const REG_GUEST_PAGE_SIZE: usize = 0x028;
const REG_QUEUE_SEL: usize = 0x030;
const REG_QUEUE_NUM_MAX: usize = 0x034;
const REG_QUEUE_NUM: usize = 0x038;
const REG_QUEUE_ALIGN: usize = 0x03C;
const REG_QUEUE_PFN: usize = 0x040;
const REG_QUEUE_NOTIFY: usize = 0x050;
const REG_INTERRUPT_STATUS: usize = 0x060;
const REG_INTERRUPT_ACK: usize = 0x064;
const REG_STATUS: usize = 0x070;
const REG_CONFIG: usize = 0x100;

const STATUS_ACKNOWLEDGE: u32 = 1;
const STATUS_DRIVER: u32 = 2;
const STATUS_DRIVER_OK: u32 = 4;

const DESC_F_NEXT: u32 = 1;
const DESC_F_WRITE: u32 = 2;

const REAP_BOUND: u32 = 20_000_000;

const _: () = {
    assert!(DESC_OFF % 4096 == 0);
    assert!(AVAIL_OFF == DESC_OFF + QUEUE_CAP * 16);
    assert!(USED_OFF % 4096 == 0);
    assert!(REQ_HDR_OFF >= AVAIL_OFF + 6 + QUEUE_CAP * 2);
    assert!(DATA_BOUNCE_OFF + SECTOR_SIZE <= USED_OFF);
    assert!(STATUS_OFF == REQ_HDR_OFF + 16);
    assert!(DATA_BOUNCE_OFF % 512 == 0);
    assert!(DATA_BOUNCE_OFF >= STATUS_OFF + 1);
    assert!(DMA_MIN_SIZE >= DATA_BOUNCE_OFF + SECTOR_SIZE);
    assert!(BLK_VIRTIO_OFF % 4096 == 0);
};

/// 驱动错误（结构化；禁止空结果吞没）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlkError {
    /// 扫描/Version/队列/DRIVER_OK 失败。
    DeviceError,
    /// 设备回报非 OK 状态，或 used 轮询耗尽。
    IoError,
}

/// 驱动状态（调用方就位到 W 块 `0x40404200`；本 crate 不持 static）。
#[repr(C)]
pub struct VirtioBlk {
    pub mmio: usize,
    pub dma_va: usize,
    pub dma_hpa: usize,
    pub version: u32,
    pub device_id: u32,
    /// config+0 的 u64 扇区数。未 init / 失败 = 0。
    pub capacity: u64,
    pub ready_ok: bool,
    pub flush_supported: bool,
    /// 0=成功/未跑；1=扫描；2=version；3=队列；4=DRIVER_OK。
    pub init_stage: u32,
    used_seen: u16,
}

/// B workspace G 阶段偏移（与 hivebase `GUEST_OFFSET` 互指）。
pub const GUEST_OFFSET: usize = 0x0200_0000;

impl VirtioBlk {
    /// 不触达设备。`mmio` 是本设备的槽地址，`dma_hpa` 是设备可见、4KiB 对齐的环地址。
    pub fn new(mmio: usize, dma_va: usize, dma_hpa: usize) -> Self {
        VirtioBlk {
            mmio,
            dma_va,
            dma_hpa,
            version: 0,
            device_id: 0,
            capacity: 0,
            ready_ok: false,
            flush_supported: false,
            init_stage: 0,
            used_seen: 0,
        }
    }

    /// 只初始化已分配给本驱动的设备；槽位接错时在设备复位前报错。
    pub fn init(&mut self) -> Result<(), BlkError> {
        self.init_stage = 1;
        if mmio_read32(self.mmio, REG_MAGIC) != MAGIC_VIRTIO {
            return Err(BlkError::DeviceError);
        }
        self.version = mmio_read32(self.mmio, REG_VERSION);
        self.device_id = mmio_read32(self.mmio, REG_DEVICE_ID);
        self.init_stage = 2;
        if self.version != VERSION_LEGACY || self.device_id != DEVICE_ID_BLK {
            return Err(BlkError::DeviceError);
        }
        mmio_write32(self.mmio, REG_STATUS, 0);
        mmio_write32(self.mmio, REG_QUEUE_SEL, 0);
        mmio_write32(self.mmio, REG_QUEUE_PFN, 0);
        mmio_write32(self.mmio, REG_STATUS, STATUS_ACKNOWLEDGE);
        mmio_write32(self.mmio, REG_STATUS, STATUS_ACKNOWLEDGE | STATUS_DRIVER);
        mmio_write32(self.mmio, REG_DEVICE_FEATURES_SEL, 0);
        let host_features = mmio_read32(self.mmio, REG_DEVICE_FEATURES);
        let drv_features = host_features & VIRTIO_BLK_F_FLUSH;
        self.flush_supported = (drv_features & VIRTIO_BLK_F_FLUSH) != 0;
        mmio_write32(self.mmio, REG_DRIVER_FEATURES_SEL, 0);
        mmio_write32(self.mmio, REG_DRIVER_FEATURES, drv_features);
        mmio_write32(self.mmio, REG_GUEST_PAGE_SIZE, 4096);
        self.init_stage = 3;
        if !self.setup_queue() {
            return Err(BlkError::DeviceError);
        }
        mmio_write32(
            self.mmio,
            REG_STATUS,
            STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_DRIVER_OK,
        );
        self.ready_ok = mmio_read32(self.mmio, REG_STATUS) & STATUS_DRIVER_OK != 0;
        self.init_stage = 4;
        if !self.ready_ok {
            return Err(BlkError::DeviceError);
        }
        let lo = mmio_read32(self.mmio, REG_CONFIG) as u64;
        let hi = mmio_read32(self.mmio, REG_CONFIG + 4) as u64;
        self.capacity = lo | (hi << 32);
        self.init_stage = 0;
        Ok(())
    }

    /// Re-read the live VirtIO-blk capacity (in 512-byte sectors) from MMIO config space
    /// without any hardcoded upper clamp, enabling transparent offline/online volume expansion.
    pub fn capacity_sectors(&mut self) -> u64 {
        if !self.ready_ok || self.mmio == 0 {
            return self.capacity;
        }
        let lo = mmio_read32(self.mmio, REG_CONFIG) as u64;
        let hi = mmio_read32(self.mmio, REG_CONFIG + 4) as u64;
        self.capacity = lo | (hi << 32);
        self.capacity
    }

    fn setup_queue(&mut self) -> bool {
        mmio_write32(self.mmio, REG_QUEUE_SEL, 0);
        let num_max = mmio_read32(self.mmio, REG_QUEUE_NUM_MAX);
        if (num_max as usize) < QUEUE_CAP {
            return false;
        }
        mmio_write32(self.mmio, REG_QUEUE_NUM, QUEUE_CAP as u32);
        mmio_write32(self.mmio, REG_QUEUE_ALIGN, 4096);
        dma_write16(self.dma_va, AVAIL_OFF, 0);
        dma_write16(self.dma_va, AVAIL_OFF + 2, 0);
        dma_write16(self.dma_va, USED_OFF, 0);
        dma_write16(self.dma_va, USED_OFF + 2, 0);
        #[cfg(target_arch = "riscv64")]
        unsafe {
            core::arch::asm!("fence rw, o", options(nostack));
        }
        mmio_write32(self.mmio, REG_QUEUE_PFN, (self.dma_hpa >> 12) as u32);
        self.used_seen = 0;
        true
    }

    /// 填 3 描述符 + avail（纯内存；kick 由 [`Self::transfer`] 做）。
    /// `write==false` → IN（设备写 data）；`write==true` → OUT。
    pub fn enqueue(&mut self, sector: u64, data_gpa: u64, write: bool) {
        let hdr = self.dma_va + REQ_HDR_OFF;
        let ty = if write {
            VIRTIO_BLK_T_OUT
        } else {
            VIRTIO_BLK_T_IN
        };
        dma_write32(hdr, 0, ty);
        dma_write32(hdr, 4, 0);
        dma_write32(hdr, 8, sector as u32);
        dma_write32(hdr, 12, (sector >> 32) as u32);
        unsafe {
            core::ptr::write_volatile((self.dma_va + STATUS_OFF) as *mut u8, 0xff);
        }

        let hdr_gpa = (self.dma_hpa + REQ_HDR_OFF) as u64;
        let st_gpa = (self.dma_hpa + STATUS_OFF) as u64;
        write_desc(self.dma_va, 0, hdr_gpa, 16, DESC_F_NEXT, 1);
        let data_flags = if write {
            DESC_F_NEXT
        } else {
            DESC_F_NEXT | DESC_F_WRITE
        };
        write_desc(self.dma_va, 1, data_gpa, SECTOR_SIZE as u32, data_flags, 2);
        write_desc(self.dma_va, 2, st_gpa, 1, DESC_F_WRITE, 0);

        let avail_idx = dma_read16(self.dma_va, AVAIL_OFF + 2);
        dma_write16(
            self.dma_va,
            AVAIL_OFF + 4 + (avail_idx as usize & (QUEUE_CAP - 1)) * 2,
            0,
        );
        core::sync::atomic::fence(core::sync::atomic::Ordering::Release);
        dma_write16(self.dma_va, AVAIL_OFF + 2, avail_idx.wrapping_add(1));
    }

    pub fn kick(&mut self) {
        // RISC-V distinguishes normal-memory writes from MMIO output.
        #[cfg(target_arch = "riscv64")]
        unsafe {
            core::arch::asm!("fence w, o", options(nostack));
        }
        mmio_write32(self.mmio, REG_QUEUE_NOTIFY, 0);
    }

    /// 读取并确认 VirtIO MMIO `InterruptStatus`（`0x060` -> `0x064`），清零设备侧电平中断线。
    pub fn ack_interrupt(&self) -> u32 {
        if self.mmio == 0 {
            return 0;
        }
        let st = mmio_read32(self.mmio, REG_INTERRUPT_STATUS);
        if st != 0 {
            mmio_write32(self.mmio, REG_INTERRUPT_ACK, st);
        }
        st
    }

    /// 非自旋单次检查 `used` 环完成度：若设备已回写完成项则返回状态字节。
    pub fn try_reap(&mut self) -> Option<u8> {
        let used_idx = dma_read16(self.dma_va, USED_OFF + 2);
        if used_idx != self.used_seen {
            core::sync::atomic::fence(core::sync::atomic::Ordering::Acquire);
            self.used_seen = used_idx;
            let st = unsafe { core::ptr::read_volatile((self.dma_va + STATUS_OFF) as *const u8) };
            Some(st)
        } else {
            None
        }
    }

    /// 有界 used 轮询。无 MMIO。超限 → [`BlkError::IoError`]。
    pub fn reap(&mut self) -> Result<u8, BlkError> {
        let mut bound = REAP_BOUND;
        loop {
            if let Some(st) = self.try_reap() {
                return Ok(st);
            }
            if bound == 0 {
                // An outstanding request still owns the chain. Reset this
                // private device before a later request can reuse its buffers.
                self.ready_ok = false;
                return Err(BlkError::IoError);
            }
            bound -= 1;
        }
    }

    /// 提交一个请求到本设备的常驻队列，通过 `wait_step` 阻塞等待外设中断唤醒（ADR-T9）。
    /// `wait_step` 返回 `false` 表示重试/超时耗尽，驱动将 `ready_ok` 置 `false` 以防描述符复用污染。
    pub fn transfer_with_wait(
        &mut self,
        sector: u64,
        write: bool,
        mut wait_step: impl FnMut(&mut Self) -> bool,
    ) -> Result<(), BlkError> {
        let data_gpa = (self.dma_hpa + DATA_BOUNCE_OFF) as u64;
        self.enqueue(sector, data_gpa, write);
        self.kick();
        loop {
            if let Some(st) = self.try_reap() {
                return match st {
                    VIRTIO_BLK_S_OK => Ok(()),
                    _ => Err(BlkError::IoError),
                };
            }
            if !wait_step(self) {
                self.ready_ok = false;
                return Err(BlkError::IoError);
            }
        }
    }

    /// 提交一个请求到本设备的常驻队列，完成后可复用同一条描述符链。
    pub fn transfer(&mut self, sector: u64, write: bool) -> Result<(), BlkError> {
        let data_gpa = (self.dma_hpa + DATA_BOUNCE_OFF) as u64;
        self.enqueue(sector, data_gpa, write);
        self.kick();
        match self.reap()? {
            VIRTIO_BLK_S_OK => Ok(()),
            _ => Err(BlkError::IoError),
        }
    }

    /// 填 2 描述符 `VIRTIO_BLK_T_FLUSH` 请求链（16B 请求头 `sector = 0` -> 1B 状态字节）。
    pub fn enqueue_flush(&mut self) {
        let hdr = self.dma_va + REQ_HDR_OFF;
        dma_write32(hdr, 0, VIRTIO_BLK_T_FLUSH);
        dma_write32(hdr, 4, 0);
        dma_write32(hdr, 8, 0);
        dma_write32(hdr, 12, 0);
        unsafe {
            core::ptr::write_volatile((self.dma_va + STATUS_OFF) as *mut u8, 0xff);
        }

        let hdr_gpa = (self.dma_hpa + REQ_HDR_OFF) as u64;
        let st_gpa = (self.dma_hpa + STATUS_OFF) as u64;
        write_desc(self.dma_va, 0, hdr_gpa, 16, DESC_F_NEXT, 1);
        write_desc(self.dma_va, 1, st_gpa, 1, DESC_F_WRITE, 0);

        let avail_idx = dma_read16(self.dma_va, AVAIL_OFF + 2);
        dma_write16(
            self.dma_va,
            AVAIL_OFF + 4 + (avail_idx as usize & (QUEUE_CAP - 1)) * 2,
            0,
        );
        core::sync::atomic::fence(core::sync::atomic::Ordering::Release);
        dma_write16(self.dma_va, AVAIL_OFF + 2, avail_idx.wrapping_add(1));
    }

    /// 若设备已就绪且协商了 `VIRTIO_BLK_F_FLUSH`，经中断等待回调刷写设备写缓存。
    pub fn flush_with_wait(
        &mut self,
        mut wait_step: impl FnMut(&mut Self) -> bool,
    ) -> Result<bool, BlkError> {
        if !self.ready_ok || self.mmio == 0 || !self.flush_supported {
            return Ok(false);
        }
        self.enqueue_flush();
        self.kick();
        loop {
            if let Some(st) = self.try_reap() {
                return match st {
                    VIRTIO_BLK_S_OK => Ok(true),
                    _ => Err(BlkError::IoError),
                };
            }
            if !wait_step(self) {
                self.ready_ok = false;
                return Err(BlkError::IoError);
            }
        }
    }

    /// 若设备已就绪且协商了 `VIRTIO_BLK_F_FLUSH`，同步轮询刷写设备写缓存。
    pub fn flush(&mut self) -> Result<bool, BlkError> {
        if !self.ready_ok || self.mmio == 0 || !self.flush_supported {
            return Ok(false);
        }
        self.enqueue_flush();
        self.kick();
        match self.reap()? {
            VIRTIO_BLK_S_OK => Ok(true),
            _ => Err(BlkError::IoError),
        }
    }

    /// 优雅下电静默复位：停止设备 DMA、确认挂起中断并解绑物理队列地址（必须在释放 `BLK_W_HPA` 前调用）。
    pub fn quiesce(&mut self) {
        if self.mmio != 0 {
            #[cfg(target_arch = "riscv64")]
            unsafe {
                core::arch::asm!("fence iorw, iorw", options(nostack));
            }
            mmio_write32(self.mmio, REG_STATUS, 0);
            let _ = self.ack_interrupt();
            mmio_write32(self.mmio, REG_QUEUE_SEL, 0);
            mmio_write32(self.mmio, REG_QUEUE_PFN, 0);
        }
        self.ready_ok = false;
    }

    pub fn bounce_va(&self) -> usize {
        self.dma_va + DATA_BOUNCE_OFF
    }
}

fn write_desc(dma: usize, idx: u16, addr: u64, len: u32, flags: u32, next: u16) {
    let off = DESC_OFF + idx as usize * 16;
    dma_write32(dma, off, addr as u32);
    dma_write32(dma, off + 4, (addr >> 32) as u32);
    dma_write32(dma, off + 8, len);
    dma_write16(dma, off + 12, flags as u16);
    dma_write16(dma, off + 14, next);
}

#[inline]
fn mmio_read32(mmio: usize, off: usize) -> u32 {
    unsafe { core::ptr::read_volatile((mmio + off) as *const u32) }
}

#[inline]
fn mmio_write32(mmio: usize, off: usize, val: u32) {
    unsafe { core::ptr::write_volatile((mmio + off) as *mut u32, val) }
}

#[inline]
fn dma_write32(dma: usize, off: usize, val: u32) {
    unsafe { core::ptr::write_volatile((dma + off) as *mut u32, val) }
}

#[inline]
fn dma_write16(dma: usize, off: usize, val: u16) {
    unsafe { core::ptr::write_volatile((dma + off) as *mut u16, val) }
}

#[inline]
fn dma_read16(dma: usize, off: usize) -> u16 {
    unsafe { core::ptr::read_volatile((dma + off) as *const u16) }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    fn fake_dma() -> (std::vec::Vec<u8>, usize) {
        let buf = std::vec![0u8; DMA_MIN_SIZE];
        let va = buf.as_ptr() as usize;
        (buf, va)
    }

    fn dma_read32(dma: usize, off: usize) -> u32 {
        unsafe { core::ptr::read_volatile((dma + off) as *const u32) }
    }

    #[test]
    fn ring_layout_is_sane() {
        assert!(DMA_MIN_SIZE <= 8192);
        assert_eq!(AVAIL_OFF, DESC_OFF + QUEUE_CAP * 16);
        let avail_end = AVAIL_OFF + 6 + QUEUE_CAP * 2;
        assert_eq!(USED_OFF, avail_end.next_multiple_of(4096));
        assert!(REQ_HDR_OFF >= avail_end && DATA_BOUNCE_OFF + SECTOR_SIZE <= USED_OFF);
        assert_eq!(BLK_VIRTIO_OFF % 4096, 0);
        assert_eq!((0x8600_0000usize + BLK_VIRTIO_OFF) % 4096, 0);
    }

    #[test]
    fn completed_chain_can_be_reused_after_ring_wrap() {
        let (_buf, va) = fake_dma();
        let mut device = VirtioBlk::new(0, va, 0x8601_0000);
        for i in 0..(QUEUE_CAP * 3) {
            device.enqueue(i as u64, 0x8601_0400, false);
            assert_eq!(dma_read16(va, AVAIL_OFF + 2), i as u16 + 1);
            assert_eq!(dma_read16(va, AVAIL_OFF + 4 + 2 * (i % QUEUE_CAP)), 0);
            unsafe { core::ptr::write_volatile((va + STATUS_OFF) as *mut u8, VIRTIO_BLK_S_OK) };
            dma_write16(va, USED_OFF + 2, i as u16 + 1);
            assert_eq!(device.reap(), Ok(VIRTIO_BLK_S_OK));
        }
    }

    #[test]
    fn enqueue_in_writes_three_desc_chain() {
        let (_buf, va) = fake_dma();
        let gpa = 0x8601_0000usize;
        let data_gpa = 0x8700_0200u64;
        let mut d = VirtioBlk::new(0, va, gpa);
        d.enqueue(42, data_gpa, false);
        assert_eq!(dma_read32(va, DESC_OFF), (gpa + REQ_HDR_OFF) as u32);
        assert_eq!(dma_read32(va, DESC_OFF + 8), 16);
        assert_eq!(dma_read16(va, DESC_OFF + 12), DESC_F_NEXT as u16);
        assert_eq!(dma_read16(va, DESC_OFF + 14), 1);
        assert_eq!(dma_read32(va, DESC_OFF + 16), data_gpa as u32);
        assert_eq!(dma_read32(va, DESC_OFF + 24), SECTOR_SIZE as u32);
        assert_eq!(
            dma_read16(va, DESC_OFF + 28),
            (DESC_F_NEXT | DESC_F_WRITE) as u16
        );
        assert_eq!(dma_read16(va, DESC_OFF + 30), 2);
        assert_eq!(dma_read32(va, DESC_OFF + 32), (gpa + STATUS_OFF) as u32);
        assert_eq!(dma_read32(va, DESC_OFF + 40), 1);
        assert_eq!(dma_read16(va, DESC_OFF + 44), DESC_F_WRITE as u16);
        assert_eq!(dma_read16(va, AVAIL_OFF + 2), 1);
        assert_eq!(dma_read16(va, AVAIL_OFF + 4), 0);
        assert_eq!(dma_read32(va, REQ_HDR_OFF), VIRTIO_BLK_T_IN);
        assert_eq!(dma_read32(va, REQ_HDR_OFF + 8), 42);
        let st = unsafe { core::ptr::read_volatile((va + STATUS_OFF) as *const u8) };
        assert_eq!(st, 0xff);
    }

    #[test]
    fn enqueue_out_data_is_device_read() {
        let (_buf, va) = fake_dma();
        let mut d = VirtioBlk::new(0, va, 0x8601_0000);
        d.enqueue(7, 0x8800_0000, true);
        assert_eq!(dma_read32(va, REQ_HDR_OFF), VIRTIO_BLK_T_OUT);
        assert_eq!(dma_read32(va, REQ_HDR_OFF + 8), 7);
        assert_eq!(dma_read16(va, DESC_OFF + 28), DESC_F_NEXT as u16);
        assert_eq!(dma_read16(va, DESC_OFF + 44), DESC_F_WRITE as u16);
    }

    #[test]
    fn reap_waits_then_reads_status() {
        let (_buf, va) = fake_dma();
        let mut d = VirtioBlk::new(0, va, 0x8601_0000);
        d.enqueue(0, 0x8700_0000, false);
        assert_eq!(d.reap(), Err(BlkError::IoError));
        unsafe { core::ptr::write_volatile((va + STATUS_OFF) as *mut u8, VIRTIO_BLK_S_OK) };
        dma_write16(va, USED_OFF + 2, 1);
        assert_eq!(d.reap(), Ok(VIRTIO_BLK_S_OK));
        assert_eq!(d.used_seen, 1);
    }

    #[test]
    fn transfer_with_wait_acks_interrupt_and_recovers_or_marks_unready_on_timeout() {
        let (_buf, va) = fake_dma();
        let mut mmio = std::vec![0u32; 4096 / 4];
        mmio[REG_INTERRUPT_STATUS / 4] = 0x3;
        let mut d = VirtioBlk::new(mmio.as_mut_ptr() as usize, va, 0x8601_0000);
        d.ready_ok = true;
        let mut waits = 0usize;
        let res = d.transfer_with_wait(11, false, |drv| {
            waits += 1;
            let st = drv.ack_interrupt();
            assert_eq!(st, 0x3);
            unsafe {
                core::ptr::write_volatile((drv.dma_va + STATUS_OFF) as *mut u8, VIRTIO_BLK_S_OK);
            }
            dma_write16(drv.dma_va, USED_OFF + 2, 1);
            true
        });
        assert_eq!(res, Ok(()));
        assert_eq!(waits, 1);
        assert_eq!(mmio[REG_INTERRUPT_ACK / 4], 0x3);
        assert!(d.ready_ok);

        // Timeout in wait_step marks ready_ok = false so in-flight descriptors are never reused.
        let err = d.transfer_with_wait(12, true, |_drv| false);
        assert_eq!(err, Err(BlkError::IoError));
        assert!(!d.ready_ok);
    }

    #[test]
    fn flush_writes_two_desc_chain_and_quiesce_resets_mmio_and_queue_pfn() {
        let (_buf, va) = fake_dma();
        let mut mmio = std::vec![0u32; 4096 / 4];
        mmio[REG_STATUS / 4] = STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_DRIVER_OK;
        mmio[REG_QUEUE_PFN / 4] = 0x86010;
        mmio[REG_INTERRUPT_STATUS / 4] = 0x1;
        let mut d = VirtioBlk::new(mmio.as_mut_ptr() as usize, va, 0x8601_0000);
        d.ready_ok = true;
        d.flush_supported = true;
        let flushed = d.flush_with_wait(|drv| {
            assert_eq!(dma_read32(drv.dma_va, REQ_HDR_OFF), VIRTIO_BLK_T_FLUSH);
            assert_eq!(dma_read32(drv.dma_va, REQ_HDR_OFF + 8), 0);
            assert_eq!(dma_read32(drv.dma_va, DESC_OFF + 8), 16);
            assert_eq!(dma_read16(drv.dma_va, DESC_OFF + 12), DESC_F_NEXT as u16);
            assert_eq!(dma_read16(drv.dma_va, DESC_OFF + 14), 1);
            assert_eq!(dma_read32(drv.dma_va, DESC_OFF + 16 + 8), 1);
            assert_eq!(dma_read16(drv.dma_va, DESC_OFF + 16 + 12), DESC_F_WRITE as u16);
            unsafe {
                core::ptr::write_volatile((drv.dma_va + STATUS_OFF) as *mut u8, VIRTIO_BLK_S_OK);
            }
            dma_write16(drv.dma_va, USED_OFF + 2, 1);
            true
        });
        assert_eq!(flushed, Ok(true));
        d.quiesce();
        assert!(!d.ready_ok);
        assert_eq!(mmio[REG_STATUS / 4], 0);
        assert_eq!(mmio[REG_QUEUE_PFN / 4], 0);
        assert_eq!(mmio[REG_INTERRUPT_ACK / 4], 0x1);
    }
}
