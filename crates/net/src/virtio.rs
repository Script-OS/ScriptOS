//! virtio-mmio 网络设备驱动（Task H，D16）。
//!
//! **QEMU 11.0.3 virt 机平台事实（2026-08-15 行级实测，boot.log 证据）**：
//! ① virt 机的 virtio-mmio 传输在 QEMU 11 默认 **legacy 模式**——全部 8 槽
//! Version 寄存器实测读回 1（非规格声称的 2；QEMU virtio-mmio.c：
//! `proxy->legacy ? VIRT_VERSION_LEGACY(1) : VIRT_VERSION(2)`，virt 机
//! create_virtio_devices 以 legacy 创建）；② virtio-net-device 实测落
//! **槽 7 = 0x10008000**（槽 0-6 device_id=0 空传输；DTB 实证传输 0x1000
//! 间距、8 槽）；③ legacy 接口无 FEATURES_OK/QueueReady——队列地址经
//! **QueuePFN（0x040）= 基址 >> 12**（须 4KiB 对齐；先写 GuestPageSize
//! 0x028 = 4096），desc/avail/used 三环**连续**排布（avail 紧随 desc、
//! used 4 对齐紧随 avail——本文件布局常量即按此排布）；④ 特性协商：
//! HostFeatures 读 0x010（sel=0 有效）、GuestFeatures 写 0x020（本驱动
//! 写 0——原始 L2 帧、无 offload）；⑤ 状态流 = ACK → ACK|DRIVER →
//! （队列）→ ACK|DRIVER|DRIVER_OK（0x7）——legacy 设备以 DRIVER_OK 为
//! 活跃信号，无 FEATURES_OK 位（Forbidden Simplification ④ 针对 Version=2
//! 设备；实测 Version=1 按事实处理并记录）。
//!
//! 寄存器布局（legacy 接口；virtio 1.x 规范 4.2 与 QEMU virtio-mmio.c）：
//! 0x000 MagicValue(R)=0x74726976、0x004 Version(R)=1（legacy）、
//! 0x008 DeviceID(R)=1（net）、0x010/0x014 HostFeatures(R+sel)、
//! 0x020/0x024 GuestFeatures(W+sel)、0x028 GuestPageSize(W=4096)、
//! 0x030 QueueSel(W)、0x034 QueueNumMax(R)、0x038 QueueNum(W)、
//! 0x03C QueueAlign(W)、0x040 QueuePFN(W=队列基址>>12)、
//! 0x050 QueueNotify(W)、0x060/0x064 InterruptStatus/ACK、
//! 0x070 Status(R/W)、0x100 Config（net：MAC 6 字节）。
//!
//! 数据面：描述符/avail/used 环在调用方提供的 **DMA 块** 内（2MiB MM 区块，
//! 服务经内核 map_block 映射为 VA；本驱动同时持有 VA（CPU 直访）与 HPA
//! （写入设备寄存器））。**RX 队列 0、TX 队列 1**（QEMU virtio-net 实测
//! 队列顺序：virtio_net_add_queue 先 add RX——首轮实现按 TX0/RX1 致
//! "virtio-net header not in first element" + used 环永不推进，已修）；
//! RX 预填 128 描述符 + used ring 轮询（无中断，poll 有界）。驱动自定位
//! 设备槽由调用方提供，init 仅读取该设备的寄存器。
//!
//! 内存序：descriptor/avail entry → avail.idx、used.idx → completion 读取、
//! avail.idx → MMIO notify 分别使用设备可见的 RV64 fence。

use crate::channel::{ChannelError, ChannelMetrics};

/// virtio-net 的 DeviceID。
pub const DEVICE_ID_NET: u32 = 1;
/// magic 值（virtio 标识）。
pub const MAGIC_VIRTIO: u32 = 0x7472_6976;
/// legacy 传输的 Version 值（QEMU 11 实测；现代 = 2）。
pub const VERSION_LEGACY: u32 = 1;

// ---- MMIO 寄存器偏移（字节；legacy 接口） ----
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
/// net 设备 config 空间（MAC 6 字节 @ 0x100）。
const REG_CONFIG: usize = 0x100;

// ---- device status 位（legacy 接口：无 FEATURES_OK） ----
const STATUS_ACKNOWLEDGE: u32 = 1;
const STATUS_DRIVER: u32 = 2;
const STATUS_DRIVER_OK: u32 = 4;

// ---- virtqueue 描述符标志 ----
const DESC_F_WRITE: u32 = 2;

/// 每队列描述符数（2 的幂）。
pub const QUEUE_CAP: usize = 128;
/// 每帧缓冲字节（RX 预填缓冲 / TX 帧上限；POC 帧 1024B，2048 留裕量）。
pub const FRAME_BUF_SIZE: usize = 2048;
/// legacy virtio-net 帧头（struct virtio_net_hdr，10 字节：flags/gso_type/
/// hdr_len/gso_size/csum_start/csum_offset——无 offload 时全零）。**TX 帧
/// 前必须预置本头**（QEMU 实测错误："virtio-net header not in first
/// element"）；**RX 缓冲首 10 字节亦为本头**（设备写入后跟 L2 帧）。
pub const NET_HDR_LEN: usize = 10;

// ---- DMA 块布局（字节偏移；调用方保证块 ≥ DMA_MIN_SIZE；const 断言守护） ----
// legacy 接口要求队列基址 4KiB 对齐（QueuePFN = 基址 >> 12）且 desc/avail/
// used 三环连续（avail 紧随 desc、used 4 对齐紧随 avail——virtio_ring.h
// legacy 布局，QEMU virtio 核心按此推算环地址）。
/// TX 描述符表（128 × 16B = 2048B；16B 对齐、4KiB 对齐基址）。
pub const DESC_TX_OFF: usize = 0x0000;
/// TX avail 环（4 + 128×2 = 260B；紧随 desc）。
pub const AVAIL_TX_OFF: usize = 0x0800;
/// TX used 环（4 + 128×8 = 1028B；4 对齐紧随 avail）。
pub const USED_TX_OFF: usize = 0x0904;
/// RX 描述符表（4KiB 对齐基址——legacy QueuePFN 要求）。
pub const DESC_RX_OFF: usize = 0x1000;
/// RX avail 环。
pub const AVAIL_RX_OFF: usize = 0x1800;
/// RX used 环。
pub const USED_RX_OFF: usize = 0x1904;
/// RX 帧缓冲池（128 × 2048B = 256KiB）。
pub const RX_BUFS_OFF: usize = 0x2000;
/// TX 帧缓冲池（128 × 2048B = 256KiB）。
pub const TX_BUFS_OFF: usize = 0x42000;
/// DMA 块最小需求（520KiB < 2MiB 区块）。
pub const DMA_MIN_SIZE: usize = 0x82000;

/// 有界 TX used 轮询上限（send 内等待设备确认；设备健康时 <1ms，
/// 超限 = 设备故障 → DeviceError，禁止无限等待）。
const TX_REAP_BOUND: u32 = 1_000_000;

/// Published TX DMA remains owned by the device until its exact completion or a confirmed reset.
#[derive(Clone, Copy)]
struct PendingTx {
    descriptor: u16,
    used_at_publish: u16,
    uncertain: bool,
}

// 布局编译期守护（legacy 队列基址 4KiB 对齐 + 三环连续 + 总大小 < 2MiB）。
const _: () = {
    assert!(DESC_TX_OFF % 4096 == 0);
    assert!(DESC_RX_OFF % 4096 == 0);
    assert!(AVAIL_TX_OFF % 2 == 0);
    assert!(AVAIL_RX_OFF % 2 == 0);
    assert!(USED_TX_OFF % 4 == 0);
    assert!(USED_RX_OFF % 4 == 0);
    assert!(RX_BUFS_OFF % FRAME_BUF_SIZE == 0);
    assert!(TX_BUFS_OFF % FRAME_BUF_SIZE == 0);
    let desc = QUEUE_CAP * 16;
    let avail = 4 + QUEUE_CAP * 2;
    let used = 4 + QUEUE_CAP * 8;
    // legacy 三环连续（avail 紧随 desc、used 4 对齐紧随 avail）
    assert!(AVAIL_TX_OFF == DESC_TX_OFF + desc);
    assert!(USED_TX_OFF == (AVAIL_TX_OFF + avail + 3) & !3);
    assert!(AVAIL_RX_OFF == DESC_RX_OFF + desc);
    assert!(USED_RX_OFF == (AVAIL_RX_OFF + avail + 3) & !3);
    assert!(RX_BUFS_OFF >= USED_RX_OFF + used);
    assert!(TX_BUFS_OFF >= RX_BUFS_OFF + QUEUE_CAP * FRAME_BUF_SIZE);
    assert!(DMA_MIN_SIZE >= TX_BUFS_OFF + QUEUE_CAP * FRAME_BUF_SIZE);
    assert!(DMA_MIN_SIZE < 2 * 1024 * 1024);
};

/// MMIO 读 32 位（volatile——设备寄存器，禁止编译器缓存/合并）。
#[inline]
fn mmio_read32(mmio: usize, off: usize) -> u32 {
    // SAFETY：mmio 为已映射 MMIO 区基址（调用方保证）；off 为 4 对齐寄存器偏移。
    unsafe { core::ptr::read_volatile((mmio + off) as *const u32) }
}

/// MMIO 写 32 位（volatile）。
#[inline]
fn mmio_write32(mmio: usize, off: usize, val: u32) {
    // SAFETY：同上。
    unsafe { core::ptr::write_volatile((mmio + off) as *mut u32, val) }
}

/// DMA 块内 32 位写（volatile——设备 DMA 区域，跨 fence 的纪律同 MMIO）。
#[inline]
fn dma_write32(dma: usize, off: usize, val: u32) {
    // SAFETY：dma 为已映射 DMA 块 VA；off 为 4 对齐块内偏移。
    unsafe { core::ptr::write_volatile((dma + off) as *mut u32, val) }
}

/// DMA 块内 16 位写（avail 环）。
#[inline]
fn dma_write16(dma: usize, off: usize, val: u16) {
    // SAFETY：同上；off 为 2 对齐偏移。
    unsafe { core::ptr::write_volatile((dma + off) as *mut u16, val) }
}

/// DMA 块内 32 位读（volatile）。
#[inline]
fn dma_read32(dma: usize, off: usize) -> u32 {
    // SAFETY：同上。
    unsafe { core::ptr::read_volatile((dma + off) as *const u32) }
}

/// DMA 块内 16 位读（volatile）。
#[inline]
fn dma_read16(dma: usize, off: usize) -> u16 {
    // SAFETY：同上。
    unsafe { core::ptr::read_volatile((dma + off) as *const u16) }
}

/// Publish descriptor and ring-entry stores before the device-visible available index.
#[inline]
fn before_avail_idx() {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::arch::asm!("fence w,w", options(nostack, preserves_flags));
    }
    #[cfg(not(target_arch = "riscv64"))]
    core::sync::atomic::fence(core::sync::atomic::Ordering::Release);
}

/// The observed used index orders subsequent completion metadata and payload reads.
#[inline]
fn after_used_idx() {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::arch::asm!("fence r,r", options(nostack, preserves_flags));
    }
    #[cfg(not(target_arch = "riscv64"))]
    core::sync::atomic::fence(core::sync::atomic::Ordering::Acquire);
}

/// The new available index must precede the device's notification-suppression flag read.
#[inline]
fn before_used_flags() {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::arch::asm!("fence w,r", options(nostack, preserves_flags));
    }
    #[cfg(not(target_arch = "riscv64"))]
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
}

/// DMA writes and the suppression read must precede the MMIO notification write.
#[inline]
fn before_mmio_write() {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::arch::asm!("fence rw,o", options(nostack, preserves_flags));
    }
    #[cfg(not(target_arch = "riscv64"))]
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
}

/// virtio 渠道驱动（**RX 队列 0 + TX 队列 1**——QEMU virtio-net 的
/// virtio_net_add_queue 先 add RX 后 add TX（QEMU 11.0.3 virtio-net.c
/// 源码实证）；描述符/avail/used 环在 DMA 块内）。
pub struct VirtioChannel {
    /// MMIO 基址 VA（init 自定位后 = 实测设备槽基址；证据行打印）。
    pub mmio: usize,
    dma_va: usize,
    dma_hpa: usize,
    /// 设备报告的平台事实（init 填充；证据行由服务打印）。
    pub version: u32,
    pub device_id: u32,
    pub features_lo: u32,
    pub features_hi: u32,
    pub mac: [u8; 6],
    /// TX 游标（下一描述符下标）；pending 阻止前一帧完成前复用。
    next_tx: u16,
    /// TX used 环游标（已确认帧数）。
    used_tx: u16,
    pending_tx: Option<PendingTx>,
    /// RX used 环游标（已回收帧数）。
    used_rx: u16,
    /// RX 描述符当前是否已发布给设备。故障态下保留此状态与 DMA backing。
    rx_published: [bool; QUEUE_CAP],
    /// Used completion 不可信后，队列不能继续回收、重填或重新初始化。
    rx_failed: bool,
    metrics: ChannelMetrics,
    /// 注入时间源（rdtime ticks；服务侧 syscall 10）。
    clock: fn() -> u64,
    /// DRIVER_OK 状态位读回（init 证据；true = 设备接受驱动就绪）。
    pub ready_ok: bool,
    /// init 失败阶段诊断（0=未初始化/成功、1=magic、2=version/device、
    /// 3=FEATURES_OK 未置位、4=队列设置、5=DRIVER_OK 未置位——服务打印）。
    pub init_stage: u32,
}

impl VirtioChannel {
    /// 构造（不触达设备；init 才做 MMIO 初始化——host 测试可构造后直接
    /// 测环操作）。
    pub fn new(mmio: usize, dma_va: usize, dma_hpa: usize, clock: fn() -> u64) -> Self {
        VirtioChannel {
            mmio,
            dma_va,
            dma_hpa,
            version: 0,
            device_id: 0,
            features_lo: 0,
            features_hi: 0,
            mac: [0; 6],
            next_tx: 0,
            used_tx: 0,
            pending_tx: None,
            used_rx: 0,
            rx_published: [false; QUEUE_CAP],
            rx_failed: false,
            metrics: ChannelMetrics::default(),
            clock,
            ready_ok: false,
            init_stage: 0,
        }
    }

    /// 初始化（QEMU 11 legacy 接口实测流：设备校验 → GuestPageSize → 特性
    /// → 队列（QueuePFN）→ DRIVER_OK；无 FEATURES_OK——legacy 语义）。
    /// 失败 → DeviceError（结构化；失败阶段经 init_stage 诊断）。
    pub fn init(&mut self) -> Result<(), ChannelError> {
        // A malformed completion leaves device DMA ownership uncertain. This POC has no
        // authority-bearing reset/quiesce receipt, so it cannot safely reactivate the queue.
        if self.rx_failed {
            return Err(ChannelError::DeviceError);
        }
        self.init_stage = 1;
        if mmio_read32(self.mmio, REG_MAGIC) != MAGIC_VIRTIO {
            return Err(ChannelError::DeviceError);
        }
        self.version = mmio_read32(self.mmio, REG_VERSION);
        self.device_id = mmio_read32(self.mmio, REG_DEVICE_ID);
        self.init_stage = 2;
        // QEMU 11 virt 机实测 Version=1（legacy 传输）；≠1（如未来 QEMU
        // 现代传输）→ 本驱动寄存器语义不成立 → DeviceError
        if self.version != VERSION_LEGACY || self.device_id != DEVICE_ID_NET {
            return Err(ChannelError::DeviceError);
        }
        // reset → release legacy QueuePFN bindings → ACKNOWLEDGE → DRIVER
        mmio_write32(self.mmio, REG_STATUS, 0);
        for q in [0u32, 1] {
            mmio_write32(self.mmio, REG_QUEUE_SEL, q);
            mmio_write32(self.mmio, REG_QUEUE_PFN, 0);
        }
        if mmio_read32(self.mmio, REG_STATUS) != 0 {
            return Err(ChannelError::DeviceError);
        }
        mmio_write32(self.mmio, REG_STATUS, STATUS_ACKNOWLEDGE);
        mmio_write32(self.mmio, REG_STATUS, STATUS_ACKNOWLEDGE | STATUS_DRIVER);
        // 设备特性（sel=0 读；legacy 无 32 位分页）→ 驱动特性写 0
        // （原始 L2 帧、无 offload）
        mmio_write32(self.mmio, REG_DEVICE_FEATURES_SEL, 0);
        self.features_lo = mmio_read32(self.mmio, REG_DEVICE_FEATURES);
        self.features_hi = 0;
        mmio_write32(self.mmio, REG_DRIVER_FEATURES_SEL, 0);
        mmio_write32(self.mmio, REG_DRIVER_FEATURES, 0);
        // legacy 队列地址面：GuestPageSize = 4096（QueuePFN 解码移位）
        mmio_write32(self.mmio, REG_GUEST_PAGE_SIZE, 4096);
        // MAC（config 空间 6 字节，小端 dword 读后按字节位取）
        for (i, m) in self.mac.iter_mut().enumerate() {
            let dword = mmio_read32(self.mmio, REG_CONFIG + (i & !3));
            *m = (dword >> ((i & 3) * 8)) as u8;
        }
        // 队列设置（QEMU virtio-net：**RX = 0、TX = 1**——virtio_net_add_queue
        // 先 add RX；kick 方向随之：TX notify = 1、RX 预填 notify = 0）
        self.init_stage = 3;
        if !self.setup_queue(0, DESC_RX_OFF) || !self.setup_queue(1, DESC_TX_OFF) {
            return Err(ChannelError::DeviceError);
        }
        // RX 预填 128 描述符，设备确认 DRIVER_OK 后再通知队列 0。
        self.refill_rx_all();
        // DRIVER_OK（legacy 活跃信号——无 FEATURES_OK 位，实测 Version=1）
        mmio_write32(
            self.mmio,
            REG_STATUS,
            STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_DRIVER_OK,
        );
        self.ready_ok = mmio_read32(self.mmio, REG_STATUS) & STATUS_DRIVER_OK != 0;
        self.init_stage = 4;
        if !self.ready_ok {
            return Err(ChannelError::DeviceError);
        }
        self.notify_available(0, USED_RX_OFF);
        self.next_tx = 0;
        self.used_tx = 0;
        self.used_rx = 0;
        self.pending_tx = None;
        self.init_stage = 0;
        Ok(())
    }

    /// 优雅下电静默复位：停止 VirtIO-net RX/TX DMA、确认挂起中断并解绑物理队列地址（必须在释放 `NET_DMA_HPA` 前调用）。
    pub fn quiesce(&mut self) {
        if self.mmio != 0 {
            before_mmio_write();
            mmio_write32(self.mmio, REG_STATUS, 0);
            let st = mmio_read32(self.mmio, REG_INTERRUPT_STATUS);
            if st != 0 {
                mmio_write32(self.mmio, REG_INTERRUPT_ACK, st);
            }
            for q in [0u32, 1] {
                mmio_write32(self.mmio, REG_QUEUE_SEL, q);
                mmio_write32(self.mmio, REG_QUEUE_PFN, 0);
            }
        }
        self.ready_ok = false;
        self.pending_tx = None;
        self.rx_published = [false; QUEUE_CAP];
    }

    /// 单个队列设置（legacy：QueueSel → QueueNumMax 校验 → QueueNum →
    /// **QueueAlign（必须非零**——QEMU virtio_queue_update_rings 以 align
    /// 非零为环就绪条件，未写 align 则 avail/used 恒 NULL、TX pop 读垃圾
    /// 描述符（实测 "virtio-net header not in first element" + used 环
    /// 永不推进））→ QueuePFN = 环基址 >> 12）。失败 → false（队列数不足）。
    fn setup_queue(&mut self, q: u32, desc_off: usize) -> bool {
        mmio_write32(self.mmio, REG_QUEUE_SEL, q);
        let num_max = mmio_read32(self.mmio, REG_QUEUE_NUM_MAX);
        if (num_max as usize) < QUEUE_CAP {
            return false;
        }
        mmio_write32(self.mmio, REG_QUEUE_NUM, QUEUE_CAP as u32);
        // QueueAlign = 4（used 环 4 字节对齐；非零即触发 QEMU 环就绪——
        // 与 legacy 布局常量的 used 4 对齐推算一致）
        mmio_write32(self.mmio, REG_QUEUE_ALIGN, 4);
        // 清 avail/used 环头，再把队列地址交给设备。
        let avail_off = desc_off + QUEUE_CAP * 16;
        let used_off = (avail_off + 4 + QUEUE_CAP * 2 + 3) & !3;
        dma_write16(self.dma_va, avail_off, 0);
        dma_write16(self.dma_va, avail_off + 2, 0);
        dma_write16(self.dma_va, used_off, 0);
        dma_write16(self.dma_va, used_off + 2, 0);
        before_mmio_write();
        // QueuePFN（legacy 唯一地址面：环基址 >> 12；desc 基址 4KiB 对齐）
        mmio_write32(
            self.mmio,
            REG_QUEUE_PFN,
            ((self.dma_hpa + desc_off) >> 12) as u32,
        );
        true
    }

    /// RX 全量预填（128 描述符全部指向 RX 帧缓冲池，WRITE 标志 + avail 环满）。
    fn refill_rx_all(&mut self) {
        for i in 0..QUEUE_CAP {
            self.fill_rx_desc(i as u16);
            self.rx_published[i] = true;
        }
        for i in 0..QUEUE_CAP {
            self.rx_avail_push(i as u16);
        }
    }

    /// 填单个 RX 描述符（只写描述符表项；avail 环推进由 [`Self::rx_avail_push`]
    /// 负责——重填时环槽位置随 avail.idx 滚动，与描述符下标解耦）。
    fn fill_rx_desc(&mut self, idx: u16) {
        let off = DESC_RX_OFF + idx as usize * 16;
        let addr = (self.dma_hpa + RX_BUFS_OFF + idx as usize * FRAME_BUF_SIZE) as u64;
        dma_write32(self.dma_va, off, addr as u32);
        dma_write32(self.dma_va, off + 4, (addr >> 32) as u32);
        dma_write32(self.dma_va, off + 8, FRAME_BUF_SIZE as u32);
        dma_write32(self.dma_va, off + 12, DESC_F_WRITE);
    }

    fn rx_device_error(&mut self) -> ChannelError {
        self.rx_failed = true;
        ChannelError::DeviceError
    }

    /// RX avail 环压入（ring[avail.idx & 127] = idx；idx += 1）。
    fn rx_avail_push(&mut self, idx: u16) {
        let avail_idx = dma_read16(self.dma_va, AVAIL_RX_OFF + 2);
        dma_write16(
            self.dma_va,
            AVAIL_RX_OFF + 4 + (avail_idx as usize & (QUEUE_CAP - 1)) * 2,
            idx,
        );
        before_avail_idx();
        dma_write16(self.dma_va, AVAIL_RX_OFF + 2, avail_idx.wrapping_add(1));
    }

    /// Non-event-index legacy transport: used.flags bit 0 suppresses available notifications.
    fn notify_available(&self, q: u32, used_off: usize) {
        before_used_flags();
        if dma_read16(self.dma_va, used_off) & 1 == 0 {
            before_mmio_write();
            mmio_write32(self.mmio, REG_QUEUE_NOTIFY, q);
        }
    }

    /// TX 入队（纯内存：帧头 + 帧拷贝 + 描述符 + avail）。
    /// notify 由 send 在发布之后执行。legacy：描述符指向
    /// [virtio_net_hdr 10B | L2 帧]——总长 = NET_HDR_LEN + data.len()。
    pub fn tx_enqueue(&mut self, data: &[u8]) -> Result<(), ChannelError> {
        if self.pending_tx.is_some() {
            return Err(ChannelError::DeviceError);
        }
        if data.len() > FRAME_BUF_SIZE - NET_HDR_LEN {
            return Err(ChannelError::BufferTooSmall);
        }
        let idx = self.next_tx;
        let off = DESC_TX_OFF + idx as usize * 16;
        let buf_va = self.dma_va + TX_BUFS_OFF + idx as usize * FRAME_BUF_SIZE;
        let buf_hpa = self.dma_hpa + TX_BUFS_OFF + idx as usize * FRAME_BUF_SIZE;
        // virtio_net_hdr 全零（无 offload）+ 帧字节（volatile 逐字节——
        // 设备 DMA 区写）
        for i in 0..NET_HDR_LEN {
            // SAFETY：buf_va 为已映射 DMA 块内地址（调用方保证块 ≥ DMA_MIN_SIZE）。
            unsafe { core::ptr::write_volatile((buf_va + i) as *mut u8, 0) };
        }
        for (i, b) in data.iter().enumerate() {
            // SAFETY：同上。
            unsafe { core::ptr::write_volatile((buf_va + NET_HDR_LEN + i) as *mut u8, *b) };
        }
        let total = NET_HDR_LEN + data.len();
        dma_write32(self.dma_va, off, buf_hpa as u32);
        dma_write32(self.dma_va, off + 4, (buf_hpa >> 32) as u32);
        dma_write32(self.dma_va, off + 8, total as u32);
        dma_write32(self.dma_va, off + 12, 0); // flags = 0（只读描述符）
                                               // avail 环：ring[idx % cap] = idx；idx += 1
        let avail_idx = dma_read16(self.dma_va, AVAIL_TX_OFF + 2);
        dma_write16(
            self.dma_va,
            AVAIL_TX_OFF + 4 + (avail_idx as usize & (QUEUE_CAP - 1)) * 2,
            idx,
        );
        self.pending_tx = Some(PendingTx {
            descriptor: idx,
            used_at_publish: self.used_tx,
            uncertain: false,
        });
        before_avail_idx();
        dma_write16(self.dma_va, AVAIL_TX_OFF + 2, avail_idx.wrapping_add(1));
        self.next_tx = (idx + 1) & (QUEUE_CAP as u16 - 1);
        Ok(())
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

    /// 非自旋单次检查 TX `used` 环完成度：已精确完成返回 `Ok(true)`，未完成返回 `Ok(false)`，
    /// 异常乱序/越界完成立即置 `uncertain` 并返回 `Err(ChannelError::DeviceError)`。
    pub fn try_tx_reap(&mut self) -> Result<bool, ChannelError> {
        let Some(pending) = self.pending_tx else {
            return Err(ChannelError::DeviceError);
        };
        if pending.uncertain || pending.used_at_publish != self.used_tx {
            return Err(ChannelError::DeviceError);
        }
        let used_idx = dma_read16(self.dma_va, USED_TX_OFF + 2);
        if used_idx == self.used_tx {
            return Ok(false);
        }
        after_used_idx();
        let ring_off = USED_TX_OFF + 4 + (self.used_tx as usize & (QUEUE_CAP - 1)) * 8;
        let completed_id = dma_read32(self.dma_va, ring_off);
        if used_idx != self.used_tx.wrapping_add(1) || completed_id != u32::from(pending.descriptor)
        {
            self.pending_tx = Some(PendingTx {
                uncertain: true,
                ..pending
            });
            return Err(ChannelError::DeviceError);
        }
        self.used_tx = used_idx;
        self.pending_tx = None;
        Ok(true)
    }

    /// TX 确认等待（有界 used 轮询；无 MMIO）。超限 → DeviceError
    /// （帧状态未知——POC 设备健康下不可达，上层诊断可见）。
    pub fn tx_reap(&mut self) -> Result<(), ChannelError> {
        let mut bound = TX_REAP_BOUND;
        loop {
            if self.try_tx_reap()? {
                return Ok(());
            }
            if bound == 0 {
                if let Some(pending) = self.pending_tx {
                    self.pending_tx = Some(PendingTx {
                        uncertain: true,
                        ..pending
                    });
                }
                return Err(ChannelError::DeviceError);
            }
            bound -= 1;
        }
    }

    /// RX 回收（有界单帧：有帧 → 跳过 virtio_net_hdr 拷贝 L2 帧 + 描述符
    /// 重填 + 返回帧长；无帧 → Ok(None)——NotReady 由上层映射。无 MMIO
    /// （通知由 recv 在成功重填后执行）。legacy：RX 缓冲 = [hdr 10B][L2 帧]。
    pub fn rx_reap(&mut self, now: u64, out: &mut [u8]) -> Result<Option<usize>, ChannelError> {
        if self.rx_failed {
            return Err(ChannelError::DeviceError);
        }
        let used_idx = dma_read16(self.dma_va, USED_RX_OFF + 2);
        let used_distance = used_idx.wrapping_sub(self.used_rx);
        if used_distance == 0 {
            return Ok(None);
        }
        after_used_idx();
        let published_count = self
            .rx_published
            .iter()
            .filter(|&&published| published)
            .count();
        if used_distance as usize > published_count || used_distance as usize > QUEUE_CAP {
            return Err(self.rx_device_error());
        }
        let ring_off = USED_RX_OFF + 4 + (self.used_rx as usize & (QUEUE_CAP - 1)) * 8;
        let raw_id = dma_read32(self.dma_va, ring_off);
        let elem = match usize::try_from(raw_id) {
            Ok(elem) if elem < QUEUE_CAP && self.rx_published[elem] => elem,
            _ => return Err(self.rx_device_error()),
        };
        let len = dma_read32(self.dma_va, ring_off + 4) as usize;
        if !(NET_HDR_LEN..=FRAME_BUF_SIZE).contains(&len) {
            return Err(self.rx_device_error());
        }
        // legacy：len 含 10 字节 virtio_net_hdr；帧长 = len - NET_HDR_LEN
        if len - NET_HDR_LEN > out.len() {
            // 帧未被消费：不推进 used 游标，调用方换大缓冲重试（不静默截断）
            return Err(ChannelError::BufferTooSmall);
        }
        let frame_len = len - NET_HDR_LEN;
        let buf_va = self.dma_va + RX_BUFS_OFF + elem * FRAME_BUF_SIZE;
        for i in 0..frame_len {
            // SAFETY：buf_va 为已映射 DMA 块内地址。
            out[i] = unsafe { core::ptr::read_volatile((buf_va + NET_HDR_LEN + i) as *const u8) };
        }
        self.used_rx = self.used_rx.wrapping_add(1);
        self.rx_published[elem] = false;
        // 重填该描述符（复用同一下标）——帧已拷出，缓冲可再用
        self.fill_rx_desc(elem as u16);
        self.rx_avail_push(elem as u16);
        self.rx_published[elem] = true;
        self.metrics.rx_frames += 1;
        self.metrics.rx_bytes += frame_len as u64;
        self.metrics.end_ticks = now;
        Ok(Some(frame_len))
    }
}

impl VirtioChannel {
    /// 提交单帧并通过 `wait_step` 阻塞等待外设中断确认完成（ADR-T9）。
    pub fn send_with_wait(
        &mut self,
        data: &[u8],
        mut wait_step: impl FnMut(&mut Self) -> bool,
    ) -> Result<(), ChannelError> {
        let now = (self.clock)();
        self.tx_enqueue(data)?;
        self.notify_available(1, USED_TX_OFF);
        loop {
            if self.try_tx_reap()? {
                break;
            }
            if !wait_step(self) {
                if let Some(pending) = self.pending_tx {
                    self.pending_tx = Some(PendingTx {
                        uncertain: true,
                        ..pending
                    });
                }
                return Err(ChannelError::DeviceError);
            }
        }
        self.metrics.tx_frames += 1;
        self.metrics.tx_bytes += data.len() as u64;
        if self.metrics.start_ticks == 0 {
            self.metrics.start_ticks = now;
        }
        Ok(())
    }

    pub fn send(&mut self, data: &[u8]) -> Result<(), ChannelError> {
        let now = (self.clock)();
        self.tx_enqueue(data)?;
        // QEMU virtio-net TX = 队列 1。
        self.notify_available(1, USED_TX_OFF);
        self.tx_reap()?;
        self.metrics.tx_frames += 1;
        self.metrics.tx_bytes += data.len() as u64;
        if self.metrics.start_ticks == 0 {
            self.metrics.start_ticks = now;
        }
        Ok(())
    }

    pub fn recv(&mut self, buf: &mut [u8]) -> Result<usize, ChannelError> {
        let now = (self.clock)();
        match self.rx_reap(now, buf)? {
            Some(len) => {
                self.notify_available(0, USED_RX_OFF);
                Ok(len)
            }
            None => Err(ChannelError::NotReady),
        }
    }

    /// 无中断轮询驱动：reap 已在 recv 路径即时执行（每帧回收 + 描述符重填），
    /// poll 无额外维护面。
    pub fn poll(&mut self) {}

    pub fn metrics(&self) -> ChannelMetrics {
        self.metrics
    }

    pub const fn mac_address(&self) -> [u8; 6] {
        self.mac
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// 测试用 DMA 块（host 上以堆内存模拟 2MiB MM 区块）。
    fn fake_dma() -> (std::vec::Vec<u8>, usize) {
        let buf = std::vec![0u8; 2 * 1024 * 1024];
        let va = buf.as_ptr() as usize;
        (buf, va)
    }

    /// 测试用假时钟（环操作测试不取时——返回 0 即可）。
    fn fake_clock() -> u64 {
        0
    }

    fn publish_rx_completion(va: usize, used_idx: u16, slot: usize, id: u32, len: u32) {
        let ring_off = USED_RX_OFF + 4 + slot * 8;
        dma_write32(va, ring_off, id);
        dma_write32(va, ring_off + 4, len);
        dma_write16(va, USED_RX_OFF + 2, used_idx);
    }

    fn fake_mmio() -> std::vec::Vec<u32> {
        let mut mmio = std::vec![0u32; 4096 / 4];
        mmio[REG_MAGIC / 4] = MAGIC_VIRTIO;
        mmio[REG_VERSION / 4] = VERSION_LEGACY;
        mmio[REG_DEVICE_ID / 4] = DEVICE_ID_NET;
        mmio[REG_QUEUE_NUM_MAX / 4] = QUEUE_CAP as u32;
        mmio
    }

    #[test]
    fn ring_layout_is_sane_and_within_block() {
        // DMA 布局常量：不重叠、对齐、总大小 < 2MiB（const 断言 + 运行复核）
        let _ = fake_dma();
        assert!(DMA_MIN_SIZE < 2 * 1024 * 1024);
        assert!(USED_RX_OFF + 4 + QUEUE_CAP * 8 <= RX_BUFS_OFF);
    }

    #[test]
    fn tx_enqueue_writes_descriptor_and_avail() {
        let (_buf, va) = fake_dma();
        let hpa = 0x8560_0000; // 假 HPA（DMA 块物理基址）
        let mut ch = VirtioChannel::new(0, va, hpa, fake_clock);
        let frame = [0x42u8; 600];
        assert!(ch.tx_enqueue(&frame).is_ok());
        // 描述符 0：addr = hpa + TX_BUFS_OFF、len = 600 + 10（virtio_net_hdr）、
        // flags = 0
        assert_eq!(dma_read32(va, DESC_TX_OFF), (hpa + TX_BUFS_OFF) as u32);
        assert_eq!(dma_read32(va, DESC_TX_OFF + 4), 0);
        assert_eq!(dma_read32(va, DESC_TX_OFF + 8), 610);
        assert_eq!(dma_read32(va, DESC_TX_OFF + 12), 0);
        // avail 环：ring[0] = 0、idx = 1
        assert_eq!(dma_read16(va, AVAIL_TX_OFF), 0); // flags
        assert_eq!(dma_read16(va, AVAIL_TX_OFF + 2), 1); // idx
        assert_eq!(dma_read16(va, AVAIL_TX_OFF + 4), 0); // ring[0]
                                                         // virtio_net_hdr 全零（10B）+ 帧字节已拷入 TX 缓冲池
                                                         // SAFETY：va 为 fake_dma 堆缓冲。
        let buf_va = va + TX_BUFS_OFF;
        let hdr0 = unsafe { core::ptr::read_volatile(buf_va as *const u8) };
        let byte0 = unsafe { core::ptr::read_volatile((buf_va + NET_HDR_LEN) as *const u8) };
        assert_eq!(hdr0, 0);
        assert_eq!(byte0, 0x42);
    }

    #[test]
    fn init_notifies_prefilled_rx_queue_after_driver_ready() {
        let (_buf, va) = fake_dma();
        let mut mmio = fake_mmio();
        let notify = REG_QUEUE_NOTIFY / 4;
        mmio[notify] = u32::MAX;
        let mut ch = VirtioChannel::new(mmio.as_mut_ptr() as usize, va, 0x8560_0000, fake_clock);

        assert_eq!(ch.init(), Ok(()));
        assert!(ch.ready_ok);
        assert_eq!(dma_read16(va, AVAIL_RX_OFF + 2), QUEUE_CAP as u16);
        assert_eq!(
            mmio[notify], 0,
            "initial RX queue notification must use queue 0"
        );
    }

    #[test]
    fn tx_notify_and_reap_continue_across_queue_wrap() {
        let (_buf, va) = fake_dma();
        let mut mmio = fake_mmio();
        let notify = REG_QUEUE_NOTIFY / 4;
        let mut ch = VirtioChannel::new(mmio.as_mut_ptr() as usize, va, 0x8560_0000, fake_clock);

        for completion in 0..(QUEUE_CAP + 3) {
            let descriptor = ch.next_tx;
            ch.tx_enqueue(&[completion as u8]).unwrap();
            mmio[notify] = u32::MAX;
            ch.notify_available(1, USED_TX_OFF);
            assert_eq!(mmio[notify], 1);

            let used_idx = ch.used_tx.wrapping_add(1);
            let ring_off = USED_TX_OFF + 4 + (ch.used_tx as usize & (QUEUE_CAP - 1)) * 8;
            dma_write32(va, ring_off, u32::from(descriptor));
            dma_write16(va, USED_TX_OFF + 2, used_idx);
            assert_eq!(ch.tx_reap(), Ok(()));
            assert_eq!(ch.used_tx, used_idx);
            assert!(ch.pending_tx.is_none());
        }
        assert_eq!(dma_read16(va, AVAIL_TX_OFF + 2), (QUEUE_CAP + 3) as u16);
    }

    #[test]
    fn tx_enqueue_rejects_oversized_frame() {
        let (_buf, va) = fake_dma();
        let mut ch = VirtioChannel::new(0, va, 0x8560_0000, fake_clock);
        let big = [0u8; FRAME_BUF_SIZE]; // + 10B hdr 超限
        assert_eq!(ch.tx_enqueue(&big), Err(ChannelError::BufferTooSmall));
        // 失败不推进游标（无残留描述符）
        assert_eq!(ch.next_tx, 0);
    }

    #[test]
    fn tx_reap_requires_exact_completion_and_preserves_unknown_dma() {
        let (_buf, va) = fake_dma();
        let mut ch = VirtioChannel::new(0, va, 0x8560_0000, fake_clock);
        let frame = [0x24u8; 512];
        assert!(ch.tx_enqueue(&frame).is_ok());
        assert_eq!(ch.tx_enqueue(b"next"), Err(ChannelError::DeviceError));
        // 设备尚未确认 → 有界等待耗尽，迟到 used 也不能重新赋予成功结果。
        assert_eq!(ch.tx_reap(), Err(ChannelError::DeviceError));
        dma_write16(va, USED_TX_OFF + 2, 1);
        dma_write32(va, USED_TX_OFF + 4, 0);
        dma_write32(va, USED_TX_OFF + 8, 512);
        assert_eq!(ch.tx_reap(), Err(ChannelError::DeviceError));
        let avail = dma_read16(va, AVAIL_TX_OFF + 2);
        let first_byte =
            unsafe { core::ptr::read_volatile((va + TX_BUFS_OFF + NET_HDR_LEN) as *const u8) };
        for _ in 0..129 {
            assert_eq!(ch.tx_enqueue(b"next"), Err(ChannelError::DeviceError));
        }
        assert_eq!(dma_read16(va, AVAIL_TX_OFF + 2), avail);
        assert_eq!(ch.next_tx, 1);
        assert_eq!(ch.used_tx, 0);
        assert_eq!(
            unsafe { core::ptr::read_volatile((va + TX_BUFS_OFF + NET_HDR_LEN) as *const u8) },
            first_byte
        );
        assert_eq!(ch.metrics.tx_frames, 0);

        let mut mmio = fake_mmio();
        ch.mmio = mmio.as_mut_ptr() as usize;
        assert_eq!(ch.init(), Ok(()));
        assert_eq!(ch.pending_tx.is_none(), true);
        assert_eq!(ch.next_tx, 0);
        assert_eq!(ch.used_tx, 0);
        assert_eq!(ch.tx_enqueue(b"after-reset"), Ok(()));
    }

    #[test]
    fn tx_reap_checks_used_distance_id_and_wrap() {
        for (used_idx, completed_id) in [(1u16, 1u32), (2, 0)] {
            let (_buf, va) = fake_dma();
            let mut ch = VirtioChannel::new(0, va, 0x8560_0000, fake_clock);
            ch.tx_enqueue(b"frame").unwrap();
            dma_write16(va, USED_TX_OFF + 2, used_idx);
            dma_write32(va, USED_TX_OFF + 4, completed_id);
            assert_eq!(ch.tx_reap(), Err(ChannelError::DeviceError));
            assert_eq!(ch.tx_enqueue(b"reuse"), Err(ChannelError::DeviceError));
            assert_eq!(ch.used_tx, 0);
        }

        let (_buf, va) = fake_dma();
        let mut ch = VirtioChannel::new(0, va, 0x8560_0000, fake_clock);
        ch.used_tx = u16::MAX;
        ch.tx_enqueue(b"wrapped").unwrap();
        dma_write16(va, USED_TX_OFF + 2, 0);
        dma_write32(va, USED_TX_OFF + 4 + (QUEUE_CAP - 1) * 8, 0);
        assert_eq!(ch.tx_reap(), Ok(()));
        assert_eq!(ch.used_tx, 0);
        assert_eq!(ch.pending_tx.is_none(), true);
        assert_eq!(ch.tx_enqueue(b"next"), Ok(()));
    }

    #[test]
    fn rx_prefill_descriptors_point_to_pool_with_write_flag() {
        let (_buf, va) = fake_dma();
        let hpa = 0x8560_0000;
        let mut ch = VirtioChannel::new(0, va, hpa, fake_clock);
        ch.refill_rx_all();
        // 描述符 0 与 127 抽查
        for idx in [0usize, 127] {
            let off = DESC_RX_OFF + idx * 16;
            let expect = (hpa + RX_BUFS_OFF + idx * FRAME_BUF_SIZE) as u64;
            assert_eq!(dma_read32(va, off), expect as u32);
            assert_eq!(dma_read32(va, off + 4), (expect >> 32) as u32);
            assert_eq!(dma_read32(va, off + 8), FRAME_BUF_SIZE as u32);
            assert_eq!(dma_read32(va, off + 12), DESC_F_WRITE);
        }
        assert_eq!(dma_read16(va, AVAIL_RX_OFF + 2), QUEUE_CAP as u16);
        assert_eq!(dma_read16(va, AVAIL_RX_OFF + 4), 0);
        assert_eq!(dma_read16(va, AVAIL_RX_OFF + 4 + 127 * 2), 127);
    }

    #[test]
    fn rx_reap_copies_frame_and_refills() {
        let (_buf, va) = fake_dma();
        let mut ch = VirtioChannel::new(0, va, 0x8560_0000, fake_clock);
        ch.refill_rx_all();
        // 无帧 → None（NotReady 由上层映射）
        let mut out = [0u8; FRAME_BUF_SIZE];
        assert_eq!(ch.rx_reap(0, &mut out).unwrap(), None);
        // 模拟设备回填帧：描述符 3，[hdr 10B][100 字节帧]
        // SAFETY：va 为 fake_dma 堆缓冲。
        let src = va + RX_BUFS_OFF + 3 * FRAME_BUF_SIZE;
        for i in 0..NET_HDR_LEN {
            unsafe { core::ptr::write_volatile((src + i) as *mut u8, 0) };
        }
        for i in 0..100u8 {
            unsafe { core::ptr::write_volatile((src + NET_HDR_LEN + i as usize) as *mut u8, i) };
        }
        dma_write16(va, USED_RX_OFF + 2, 1);
        dma_write32(va, USED_RX_OFF + 4, 3); // used.ring[0].id = 3
        dma_write32(va, USED_RX_OFF + 8, 110); // used.ring[0].len = 10 + 100
        let n = ch.rx_reap(7_000_000, &mut out).unwrap().unwrap();
        assert_eq!(n, 100);
        for i in 0..100 {
            assert_eq!(out[i], i as u8);
        }
        // RX 槽 3 与 TX 身份无关，只计入帧数与字节数。
        assert_eq!(ch.metrics.rx_frames, 1);
        assert_eq!(ch.metrics.rx_bytes, 100);
        assert_eq!(ch.metrics.end_ticks, 7_000_000);
        // 描述符 3 已重填（avail.idx = 129、ring 槽 128 回绕到 ring[0] = 3）
        assert_eq!(dma_read16(va, AVAIL_RX_OFF + 2), (QUEUE_CAP + 1) as u16);
        assert_eq!(dma_read16(va, AVAIL_RX_OFF + 4), 3);
    }

    #[test]
    fn recv_refills_and_notifies_across_more_than_one_queue() {
        let (_buf, va) = fake_dma();
        let mut mmio = fake_mmio();
        let notify = REG_QUEUE_NOTIFY / 4;
        mmio[notify] = u32::MAX;
        let mut ch = VirtioChannel::new(mmio.as_mut_ptr() as usize, va, 0x8560_0000, fake_clock);
        ch.refill_rx_all();
        let mut out = [0u8; 1];

        for completion in 0..(QUEUE_CAP + 3) {
            let slot = completion % QUEUE_CAP;
            let used_idx = (completion + 1) as u16;
            let src = va + RX_BUFS_OFF + slot * FRAME_BUF_SIZE;
            unsafe {
                core::ptr::write_volatile((src + NET_HDR_LEN) as *mut u8, completion as u8);
            }
            publish_rx_completion(va, used_idx, slot, slot as u32, (NET_HDR_LEN + 1) as u32);

            mmio[notify] = u32::MAX;
            assert_eq!(ch.recv(&mut out), Ok(1));
            assert_eq!(out[0], completion as u8);
            assert_eq!(
                mmio[notify], 0,
                "RX completion {completion} must notify queue 0"
            );
            assert_eq!(
                dma_read16(va, AVAIL_RX_OFF + 2),
                (QUEUE_CAP + completion + 1) as u16
            );
            assert_eq!(ch.used_rx, used_idx);
        }
    }

    #[test]
    fn recv_obeys_used_flags_and_does_not_notify_without_completion() {
        let (_buf, va) = fake_dma();
        let mut mmio = fake_mmio();
        let notify = REG_QUEUE_NOTIFY / 4;
        mmio[notify] = u32::MAX;
        let mut ch = VirtioChannel::new(mmio.as_mut_ptr() as usize, va, 0x8560_0000, fake_clock);
        ch.refill_rx_all();
        let mut out = [0u8; 1];

        assert_eq!(ch.recv(&mut out), Err(ChannelError::NotReady));
        assert_eq!(mmio[notify], u32::MAX);

        unsafe {
            core::ptr::write_volatile((va + RX_BUFS_OFF + NET_HDR_LEN) as *mut u8, 0x6D);
        }
        publish_rx_completion(va, 1, 0, 0, (NET_HDR_LEN + 1) as u32);
        dma_write16(va, USED_RX_OFF, 1);
        assert_eq!(ch.recv(&mut out), Ok(1));
        assert_eq!(out[0], 0x6D);
        assert_eq!(
            mmio[notify],
            u32::MAX,
            "used.flags bit 0 suppresses notification"
        );
        assert_eq!(dma_read16(va, AVAIL_RX_OFF + 2), (QUEUE_CAP + 1) as u16);
    }

    #[test]
    fn rx_reap_buffer_too_small_does_not_consume() {
        let (_buf, va) = fake_dma();
        let mut ch = VirtioChannel::new(0, va, 0x8560_0000, fake_clock);
        ch.refill_rx_all();
        // 设备回填 100 字节帧（描述符 0，[hdr 10B][100B]）
        let src = va + RX_BUFS_OFF;
        for i in 0..NET_HDR_LEN {
            unsafe { core::ptr::write_volatile((src + i) as *mut u8, 0) };
        }
        for i in 0..100u8 {
            unsafe { core::ptr::write_volatile((src + NET_HDR_LEN + i as usize) as *mut u8, i) };
        }
        dma_write16(va, USED_RX_OFF + 2, 1);
        dma_write32(va, USED_RX_OFF + 4, 0);
        dma_write32(va, USED_RX_OFF + 8, 110);
        let mut tiny = [0u8; 50];
        assert_eq!(ch.rx_reap(0, &mut tiny), Err(ChannelError::BufferTooSmall));
        // 帧未被消费：used 游标不动、指标不变，换大缓冲可重试成功
        assert_eq!(ch.used_rx, 0);
        assert_eq!(ch.metrics.rx_frames, 0);
        assert_eq!(ch.rx_failed, false);
        let mut big = [0u8; FRAME_BUF_SIZE];
        assert_eq!(ch.rx_reap(0, &mut big).unwrap(), Some(100));
    }

    #[test]
    fn rx_reap_rejects_malformed_completion_before_any_effect() {
        for (used_idx, id, len, unpublish_zero) in [
            (1, 65_536, 10, false),
            (1, 128, 10, false),
            (1, 0, FRAME_BUF_SIZE as u32 + 1, false),
            (1, 0, (NET_HDR_LEN - 1) as u32, false),
            (1, 0, 10, true),
            ((QUEUE_CAP + 1) as u16, 0, 10, false),
        ] {
            let (_buf, va) = fake_dma();
            let mut ch = VirtioChannel::new(0, va, 0x8560_0000, fake_clock);
            ch.refill_rx_all();
            let src = va + RX_BUFS_OFF;
            // Marker bytes make accidental payload access observable.
            for i in 0..FRAME_BUF_SIZE {
                unsafe { core::ptr::write_volatile((src + i) as *mut u8, 0xA5) };
            }
            if unpublish_zero {
                ch.rx_published[0] = false;
            }
            publish_rx_completion(va, used_idx, 0, id, len);
            let before_desc = [
                dma_read32(va, DESC_RX_OFF),
                dma_read32(va, DESC_RX_OFF + 4),
                dma_read32(va, DESC_RX_OFF + 8),
                dma_read32(va, DESC_RX_OFF + 12),
            ];
            let before_published = ch.rx_published;
            let before_avail = dma_read16(va, AVAIL_RX_OFF + 2);
            let mut out = [0x5Au8; FRAME_BUF_SIZE];
            assert_eq!(ch.rx_reap(99, &mut out), Err(ChannelError::DeviceError));
            assert_eq!(ch.rx_failed, true);
            assert_eq!(ch.used_rx, 0);
            assert_eq!(ch.rx_published, before_published);
            assert_eq!(dma_read16(va, AVAIL_RX_OFF + 2), before_avail);
            assert_eq!(
                [
                    dma_read32(va, DESC_RX_OFF),
                    dma_read32(va, DESC_RX_OFF + 4),
                    dma_read32(va, DESC_RX_OFF + 8),
                    dma_read32(va, DESC_RX_OFF + 12),
                ],
                before_desc
            );
            assert!(out.iter().all(|&byte| byte == 0x5A));
            assert_eq!(ch.metrics.rx_frames, 0);
            assert_eq!(ch.metrics.rx_bytes, 0);
            assert_eq!(ch.metrics.end_ticks, 0);
            // A failed queue cannot resume from a fresh init without reset/quiesce proof.
            assert_eq!(ch.init(), Err(ChannelError::DeviceError));
            assert_eq!(ch.rx_reap(100, &mut out), Err(ChannelError::DeviceError));
            assert_eq!(dma_read16(va, AVAIL_RX_OFF + 2), before_avail);
        }
    }

    #[test]
    fn rx_reap_validates_capacity_and_wraps_used_cursor() {
        for len in [NET_HDR_LEN, FRAME_BUF_SIZE] {
            let (_buf, va) = fake_dma();
            let mut ch = VirtioChannel::new(0, va, 0x8560_0000, fake_clock);
            ch.refill_rx_all();
            ch.used_rx = u16::MAX;
            let data_len = len - NET_HDR_LEN;
            let src = va + RX_BUFS_OFF + 7 * FRAME_BUF_SIZE;
            for i in 0..data_len {
                unsafe { core::ptr::write_volatile((src + NET_HDR_LEN + i) as *mut u8, 0xC3) };
            }
            publish_rx_completion(va, 0, QUEUE_CAP - 1, 7, len as u32);
            let mut out = [0u8; FRAME_BUF_SIZE - NET_HDR_LEN];
            assert_eq!(ch.rx_reap(42, &mut out), Ok(Some(data_len)));
            assert_eq!(ch.used_rx, 0);
            assert_eq!(ch.rx_failed, false);
            assert!(out[..data_len].iter().all(|&byte| byte == 0xC3));
            assert_eq!(ch.metrics.rx_frames, 1);
            assert_eq!(ch.metrics.rx_bytes, data_len as u64);
            assert_eq!(ch.metrics.end_ticks, 42);
        }
    }

    #[test]
    fn send_with_wait_acks_interrupt_and_preserves_pending_on_timeout() {
        let (_buf, va) = fake_dma();
        let mut mmio = fake_mmio();
        mmio[REG_INTERRUPT_STATUS / 4] = 0x1;
        let mut ch = VirtioChannel::new(mmio.as_mut_ptr() as usize, va, 0x8560_0000, fake_clock);
        let mut waits = 0usize;
        assert_eq!(
            ch.send_with_wait(b"irq-tx", |drv| {
                waits += 1;
                assert_eq!(drv.ack_interrupt(), 0x1);
                dma_write32(va, USED_TX_OFF + 4, 0);
                dma_write16(va, USED_TX_OFF + 2, 1);
                true
            }),
            Ok(())
        );
        assert_eq!(waits, 1);
        assert_eq!(mmio[REG_INTERRUPT_ACK / 4], 0x1);
        assert_eq!(ch.metrics.tx_frames, 1);

        // Timeout marks the outstanding TX descriptor uncertain so DMA ownership cannot alias.
        assert_eq!(ch.send_with_wait(b"timeout", |_drv| false), Err(ChannelError::DeviceError));
        assert_eq!(ch.tx_enqueue(b"blocked"), Err(ChannelError::DeviceError));
    }

    #[test]
    fn quiesce_resets_mmio_status_unbinds_rx_tx_queues_and_clears_ready_state() {
        let (_buf, va) = fake_dma();
        let mut mmio = fake_mmio();
        mmio[REG_STATUS / 4] = STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_DRIVER_OK;
        mmio[REG_QUEUE_PFN / 4] = 0x85600;
        mmio[REG_INTERRUPT_STATUS / 4] = 0x1;
        let mut ch = VirtioChannel::new(mmio.as_mut_ptr() as usize, va, 0x8560_0000, fake_clock);
        ch.ready_ok = true;
        ch.refill_rx_all();
        ch.quiesce();
        assert!(!ch.ready_ok);
        assert!(ch.rx_published.iter().all(|&p| !p));
        assert_eq!(mmio[REG_STATUS / 4], 0);
        assert_eq!(mmio[REG_QUEUE_PFN / 4], 0);
        assert_eq!(mmio[REG_INTERRUPT_ACK / 4], 0x1);
    }
}
