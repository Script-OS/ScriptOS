//! 扁平设备树（FDT / DTB）零堆全量硬件拓扑发现与 VirtIO MMIO 实时探测。
//!
//! 职责（ADR-T9）：
//! - 在 HS 物理寻址阶段（`satp == 0`）单次扫描固件传入的 DTB：
//!   提取物理 RAM 区间、在线 CPU 核数、`timebase-frequency`、PLIC、16550a UART0 与全部 `virtio,mmio` 节点；
//! - 对每个 `virtio,mmio` 候选槽执行实时 MMIO 头部探测（`MAGIC == 0x74726976`、`VERSION in 1..=2`、`DEVICE_ID != 0`），
//!   过滤未挂载后端的空槽；
//! - 按 `mmio_base` **严格升序排序**（消除 QEMU `hw/riscv/virt.c` 逆序生成 `0x10008000..0x10001000` 节点的顺序依赖），
//!   确定性地将 VirtIO-blk 对与 VirtIO-net 分配给交互式 Workspace，供 G 阶段页表、PLIC 路由与 `WS_OP_DEV_INFO` 共享。

use core::cell::UnsafeCell;

use shared::dev_info::{
    DevEntryInfo, DevSummary, WsDevAssign, DEV_CLASS_PLIC, DEV_CLASS_UART, DEV_CLASS_VIRTIO_BLK,
    DEV_CLASS_VIRTIO_NET, DEV_CLASS_VIRTIO_OTHER, DEV_IDX_NONE, DEV_OWNER_HS, DEV_OWNER_NONE,
    MAX_DISCOVERED_DEVS,
};
use shared::MAX_IRQS;

use crate::klog::{boot_dec, boot_hex, boot_str};
use crate::plic::{PLIC_BASE, UART0_IRQ};
use crate::workspace::WS_MAX;

const FDT_MAGIC: u32 = 0xd00d_feed;
const FDT_BEGIN_NODE: u32 = 1;
const FDT_END_NODE: u32 = 2;
const FDT_PROP: u32 = 3;
const FDT_NOP: u32 = 4;
const FDT_END: u32 = 9;
const FDT_HDR_LEN: usize = 40;

const FALLBACK_RAM_BASE: usize = 0x8000_0000;
const FALLBACK_RAM_SIZE: usize = 512 * 1024 * 1024;
const DEFAULT_TIMEBASE_HZ: u32 = 10_000_000;
const RUSTSBI_DTB_HINT: usize = 0x8007_0000;

const VIRTIO_MMIO_MAGIC: u32 = 0x7472_6976;
const VIRTIO_REG_MAGIC: usize = 0x000;
const VIRTIO_REG_VERSION: usize = 0x004;
const VIRTIO_REG_DEVICE_ID: usize = 0x008;

const MAX_FDT_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveredDevice {
    pub dev_class: u8,
    pub irq: u8,
    pub owner_ws: u8,
    pub version: u8,
    pub mmio_base: usize,
    pub mmio_size: usize,
}

impl DiscoveredDevice {
    pub const EMPTY: Self = Self {
        dev_class: 0,
        irq: 0,
        owner_ws: DEV_OWNER_NONE,
        version: 0,
        mmio_base: 0,
        mmio_size: 0,
    };
}

#[derive(Clone, Copy, Debug)]
pub struct HardwareTopology {
    pub via_dtb: bool,
    pub ram_base: usize,
    pub ram_size: usize,
    pub cpu_count: u8,
    pub timebase_hz: u32,
    pub plic_base: usize,
    pub plic_size: usize,
    pub uart_base: usize,
    pub uart_irq: u8,
    pub dev_count: usize,
    pub devs: [DiscoveredDevice; MAX_DISCOVERED_DEVS],
    pub ws_assign: [WsDevAssign; WS_MAX],
    pub irq_owner: [u8; MAX_IRQS],
}

impl HardwareTopology {
    pub const fn fallback() -> Self {
        let mut devs = [DiscoveredDevice::EMPTY; MAX_DISCOVERED_DEVS];
        devs[0] = DiscoveredDevice {
            dev_class: DEV_CLASS_PLIC,
            irq: 0,
            owner_ws: DEV_OWNER_HS,
            version: 1,
            mmio_base: PLIC_BASE,
            mmio_size: 0x0060_0000,
        };
        devs[1] = DiscoveredDevice {
            dev_class: DEV_CLASS_UART,
            irq: UART0_IRQ as u8,
            owner_ws: DEV_OWNER_HS,
            version: 1,
            mmio_base: shared::virt_mmio::UART,
            mmio_size: 0x100,
        };
        devs[2] = DiscoveredDevice {
            dev_class: DEV_CLASS_VIRTIO_BLK,
            irq: 4,
            owner_ws: 0,
            version: 1,
            mmio_base: shared::virt_mmio::BLOCK[0][0],
            mmio_size: 0x1000,
        };
        devs[3] = DiscoveredDevice {
            dev_class: DEV_CLASS_VIRTIO_BLK,
            irq: 5,
            owner_ws: 0,
            version: 1,
            mmio_base: shared::virt_mmio::BLOCK[0][1],
            mmio_size: 0x1000,
        };
        devs[4] = DiscoveredDevice {
            dev_class: DEV_CLASS_VIRTIO_BLK,
            irq: 6,
            owner_ws: 1,
            version: 1,
            mmio_base: shared::virt_mmio::BLOCK[1][0],
            mmio_size: 0x1000,
        };
        devs[5] = DiscoveredDevice {
            dev_class: DEV_CLASS_VIRTIO_BLK,
            irq: 7,
            owner_ws: 1,
            version: 1,
            mmio_base: shared::virt_mmio::BLOCK[1][1],
            mmio_size: 0x1000,
        };
        devs[6] = DiscoveredDevice {
            dev_class: DEV_CLASS_VIRTIO_NET,
            irq: 8,
            owner_ws: 0,
            version: 1,
            mmio_base: shared::virt_mmio::NET,
            mmio_size: 0x1000,
        };

        let mut ws_assign = [WsDevAssign::NONE; WS_MAX];
        ws_assign[0] = WsDevAssign {
            fat_blk_idx: 2,
            cas_blk_idx: 3,
            net_idx: 6,
        };
        ws_assign[1] = WsDevAssign {
            fat_blk_idx: 4,
            cas_blk_idx: 5,
            net_idx: DEV_IDX_NONE,
        };

        let mut irq_owner = [DEV_OWNER_NONE; MAX_IRQS];
        irq_owner[UART0_IRQ as usize] = DEV_OWNER_HS;
        irq_owner[4] = 0;
        irq_owner[5] = 0;
        irq_owner[6] = 1;
        irq_owner[7] = 1;
        irq_owner[8] = 0;

        Self {
            via_dtb: false,
            ram_base: FALLBACK_RAM_BASE,
            ram_size: FALLBACK_RAM_SIZE,
            cpu_count: 4,
            timebase_hz: DEFAULT_TIMEBASE_HZ,
            plic_base: PLIC_BASE,
            plic_size: 0x0060_0000,
            uart_base: shared::virt_mmio::UART,
            uart_irq: UART0_IRQ as u8,
            dev_count: 7,
            devs,
            ws_assign,
            irq_owner,
        }
    }
}

struct TopologyCell(UnsafeCell<HardwareTopology>);
// SAFETY：HS 启动期 `init_hart` 在启动副核前写入一次，运行期全局只读。
unsafe impl Sync for TopologyCell {}

static TOPOLOGY: TopologyCell = TopologyCell(UnsafeCell::new(HardwareTopology::fallback()));

#[inline]
pub fn topology() -> &'static HardwareTopology {
    unsafe { &*TOPOLOGY.0.get() }
}

/// 返回指定 Workspace 的 `[FAT, CAS]` VirtIO-blk MMIO 物理页基址对（若已由 FDT/回退表分配齐全）。
pub fn ws_blk_mmio_pair(ws_id: usize) -> Option<[usize; 2]> {
    if ws_id >= WS_MAX {
        return None;
    }
    let topo = topology();
    let assign = topo.ws_assign[ws_id];
    if assign.fat_blk_idx == DEV_IDX_NONE || assign.cas_blk_idx == DEV_IDX_NONE {
        return None;
    }
    let fat = topo.devs.get(assign.fat_blk_idx as usize)?;
    let cas = topo.devs.get(assign.cas_blk_idx as usize)?;
    if fat.mmio_base == 0 || cas.mmio_base == 0 {
        return None;
    }
    Some([fat.mmio_base, cas.mmio_base])
}

#[inline]
pub fn uart_mmio_base() -> usize {
    topology().uart_base
}

/// 返回指定 Workspace 获配的 VirtIO-net MMIO 物理页基址（未分配物理网卡的工作区返回 `None`）。
pub fn ws_net_mmio_base(ws_id: usize) -> Option<usize> {
    if ws_id >= WS_MAX {
        return None;
    }
    let topo = topology();
    let idx = topo.ws_assign[ws_id].net_idx;
    if idx != DEV_IDX_NONE && (idx as usize) < topo.dev_count {
        let base = topo.devs[idx as usize].mmio_base;
        (base != 0).then_some(base)
    } else {
        None
    }
}

/// 在销毁或重启指定 Workspace、清零/归还其物理内存前静默复位其获配的全部 VirtIO MMIO 外设并重同步 PLIC 状态：
/// - 写 `REG_STATUS = 0`、确认 `REG_INTERRUPT_STATUS -> REG_INTERRUPT_ACK`、解绑 `REG_QUEUE_PFN = 0`；
/// - 清空 `WS_PENDING_IRQS[ws_id]` 并在 `init_hart` PLIC 上下文恢复外设中断使能，防止设备越界读零描述符或中断永久遮罩。
pub fn quiesce_ws_devices(ws_id: usize) {
    if ws_id >= WS_MAX {
        return;
    }
    #[cfg(target_arch = "riscv64")]
    {
        use shared::dev_info::{DEV_CLASS_VIRTIO_BLK, DEV_CLASS_VIRTIO_NET};
        const REG_QUEUE_SEL: usize = 0x030;
        const REG_QUEUE_PFN: usize = 0x040;
        const REG_INTERRUPT_STATUS: usize = 0x060;
        const REG_INTERRUPT_ACK: usize = 0x064;
        const REG_STATUS: usize = 0x070;

        let topo = topology();
        let mut touched_mmio = false;
        for i in 0..topo.dev_count {
            let d = topo.devs[i];
            if d.owner_ws as usize != ws_id || d.mmio_base == 0 {
                continue;
            }
            if d.dev_class == DEV_CLASS_VIRTIO_BLK || d.dev_class == DEV_CLASS_VIRTIO_NET {
                let q_count: u32 = if d.dev_class == DEV_CLASS_VIRTIO_NET { 2 } else { 1 };
                unsafe {
                    core::ptr::write_volatile((d.mmio_base + REG_STATUS) as *mut u32, 0);
                    let st =
                        core::ptr::read_volatile((d.mmio_base + REG_INTERRUPT_STATUS) as *const u32);
                    if st != 0 {
                        core::ptr::write_volatile(
                            (d.mmio_base + REG_INTERRUPT_ACK) as *mut u32,
                            st,
                        );
                    }
                    for q in 0..q_count {
                        core::ptr::write_volatile((d.mmio_base + REG_QUEUE_SEL) as *mut u32, q);
                        core::ptr::write_volatile((d.mmio_base + REG_QUEUE_PFN) as *mut u32, 0);
                    }
                }
                touched_mmio = true;
            }
        }
        if touched_mmio {
            unsafe {
                core::arch::asm!("fence rw, io", options(nostack));
            }
        }
        crate::plic::clear_ws_irqs(ws_id);
        for i in 0..topo.dev_count {
            let d = topo.devs[i];
            if d.owner_ws as usize == ws_id && d.irq != 0 {
                crate::plic::unmask_device_irq(d.irq as u32);
            }
        }
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        crate::plic::clear_ws_irqs(ws_id);
    }
}

/// 查询某个外部中断号（`1..MAX_IRQS`）归属的交互式 Workspace ID（HS 独占或未分配返回 `None`）。
#[inline]
pub fn irq_owner_ws(irq: u32) -> Option<usize> {
    let idx = irq as usize;
    if idx == 0 || idx >= MAX_IRQS {
        return None;
    }
    let owner = topology().irq_owner[idx];
    if (owner as usize) < WS_MAX {
        Some(owner as usize)
    } else {
        None
    }
}

/// 返回需在 `init_hart` PLIC 使能的全部已分配外设中断位掩码（不含 `UART0_IRQ`，`bit i` 对应 `irq i`）。
pub fn assigned_device_irq_mask() -> u64 {
    let topo = topology();
    let mut mask = 0u64;
    for i in 0..topo.dev_count {
        let d = topo.devs[i];
        let irq = d.irq as usize;
        if irq > 0 && irq < MAX_IRQS && (d.owner_ws as usize) < WS_MAX {
            mask |= 1u64 << irq;
        }
    }
    mask
}

/// 服务 `WS_OP_DEV_INFO`（`query` 编码遵循 `shared::dev_info::DEV_QUERY_*`，零指针翻译）。
pub fn query_dev_info(query: usize) -> Result<u64, shared::Error> {
    use shared::dev_info::{
        DEV_QUERY_SUMMARY, DEV_QUERY_WORD0_BASE, DEV_QUERY_WORD1_BASE, DEV_QUERY_WS_ASSIGN_BASE,
    };
    let topo = topology();
    if query == DEV_QUERY_SUMMARY {
        let summary = DevSummary {
            dev_count: topo.dev_count as u8,
            cpu_count: topo.cpu_count,
            via_dtb: topo.via_dtb,
            ram_mib: (topo.ram_size >> 20).min(u16::MAX as usize) as u16,
            timebase_hz: topo.timebase_hz,
        };
        return Ok(summary.pack());
    }
    let kind = query & !0xff;
    let idx = query & 0xff;
    match kind {
        DEV_QUERY_WORD0_BASE => {
            if idx >= topo.dev_count {
                return Err(shared::Error::NotFound);
            }
            let d = topo.devs[idx];
            let info = DevEntryInfo {
                dev_class: d.dev_class,
                irq: d.irq,
                owner_ws: d.owner_ws,
                version: d.version,
                mmio_base: d.mmio_base as u32,
                mmio_size: d.mmio_size as u32,
                irq_count: 0,
            };
            Ok(info.pack_word0())
        }
        DEV_QUERY_WORD1_BASE => {
            if idx >= topo.dev_count {
                return Err(shared::Error::NotFound);
            }
            let d = topo.devs[idx];
            let count = if d.irq as usize == UART0_IRQ as usize {
                crate::plic::uart_irq_count()
            } else {
                crate::plic::device_irq_count(d.irq as u32)
            };
            let info = DevEntryInfo {
                dev_class: d.dev_class,
                irq: d.irq,
                owner_ws: d.owner_ws,
                version: d.version,
                mmio_base: d.mmio_base as u32,
                mmio_size: d.mmio_size as u32,
                irq_count: count.min(u32::MAX as u64) as u32,
            };
            Ok(info.pack_word1())
        }
        DEV_QUERY_WS_ASSIGN_BASE => {
            if idx >= WS_MAX {
                return Err(shared::Error::InvalidArg);
            }
            Ok(topo.ws_assign[idx].pack())
        }
        _ => Err(shared::Error::InvalidArg),
    }
}

#[cfg(target_arch = "riscv64")]
fn probe_virtio_mmio_live(mmio_base: usize) -> Option<(u8, u32)> {
    if mmio_base == 0 || (mmio_base & 0xfff) != 0 {
        return None;
    }
    unsafe {
        let magic = core::ptr::read_volatile((mmio_base + VIRTIO_REG_MAGIC) as *const u32);
        if magic != VIRTIO_MMIO_MAGIC {
            return None;
        }
        let version = core::ptr::read_volatile((mmio_base + VIRTIO_REG_VERSION) as *const u32);
        if version != 1 && version != 2 {
            return None;
        }
        let device_id = core::ptr::read_volatile((mmio_base + VIRTIO_REG_DEVICE_ID) as *const u32);
        if device_id == 0 {
            return None;
        }
        Some((version as u8, device_id))
    }
}

#[cfg(not(target_arch = "riscv64"))]
fn probe_virtio_mmio_live(_mmio_base: usize) -> Option<(u8, u32)> {
    None
}

/// HS 启动入口调用一次：解析固件 DTB 并实时探测 VirtIO MMIO 总线槽位；失败时保留确定性回退表。
pub fn discover(opaque: usize) {
    let parsed = try_fdt_addr(opaque)
        .or_else(|| (opaque != RUSTSBI_DTB_HINT).then(|| try_fdt_addr(RUSTSBI_DTB_HINT)).flatten());

    if let Some(topo) = parsed {
        unsafe {
            *TOPOLOGY.0.get() = topo;
        }
    }

    let topo = topology();
    boot_str("[hivebase] fdt: ");
    boot_dec(topo.dev_count);
    boot_str(" devices, cpus=");
    boot_dec(topo.cpu_count as usize);
    boot_str(", timebase=");
    boot_dec(topo.timebase_hz as usize);
    boot_str(" Hz (via ");
    boot_str(if topo.via_dtb { "dtb" } else { "fallback" });
    boot_str(")\n");
    for i in 0..topo.dev_count {
        let d = topo.devs[i];
        boot_str("[hivebase] fdt: dev[");
        boot_dec(i);
        boot_str("] ");
        boot_str(class_label(d.dev_class));
        boot_str(" @ ");
        boot_hex(d.mmio_base);
        boot_str(" irq=");
        boot_dec(d.irq as usize);
        if d.owner_ws == DEV_OWNER_HS {
            boot_str(" owner=hs\n");
        } else if (d.owner_ws as usize) < WS_MAX {
            boot_str(" owner=ws");
            boot_dec(d.owner_ws as usize);
            boot_str("\n");
        } else {
            boot_str(" owner=none\n");
        }
    }
}

fn class_label(dev_class: u8) -> &'static str {
    match dev_class {
        DEV_CLASS_PLIC => "plic",
        DEV_CLASS_UART => "uart16550",
        DEV_CLASS_VIRTIO_BLK => "virtio-blk",
        DEV_CLASS_VIRTIO_NET => "virtio-net",
        DEV_CLASS_VIRTIO_OTHER => "virtio-dev",
        _ => "unknown",
    }
}

fn try_fdt_addr(addr: usize) -> Option<HardwareTopology> {
    if !(0x8000_0000..0xC000_0000).contains(&addr) {
        return None;
    }
    // SAFETY：候选地址位于物理 RAM 窗口内；先校验 40B FDT 头部魔数与边界再切片读取。
    let hdr = unsafe { core::slice::from_raw_parts(addr as *const u8, FDT_HDR_LEN) };
    if be32(hdr, 0)? != FDT_MAGIC {
        return None;
    }
    let totalsize = be32(hdr, 4)? as usize;
    if !(FDT_HDR_LEN..=2 * 1024 * 1024).contains(&totalsize) {
        return None;
    }
    let blob = unsafe { core::slice::from_raw_parts(addr as *const u8, totalsize) };
    parse_fdt_blob(blob, probe_virtio_mmio_live)
}

#[derive(Clone, Copy)]
enum NodeKind {
    Other,
    Cpus,
    Cpu,
    Memory,
    CandidateDev,
}

#[derive(Clone, Copy)]
struct RawCandidate {
    kind_hint: u8, // 0=unknown, DEV_CLASS_PLIC, DEV_CLASS_UART, 0x80=virtio-mmio
    reg_base: usize,
    reg_size: usize,
    irq: u8,
    disabled: bool,
}

impl RawCandidate {
    const EMPTY: Self = Self {
        kind_hint: 0,
        reg_base: 0,
        reg_size: 0,
        irq: 0,
        disabled: false,
    };
}

/// 纯函数 FDT 解析与 VirtIO 探测绑定器（支持在宿主机单元测试中注入合成 DTB 与模拟探针）。
pub fn parse_fdt_blob(
    blob: &[u8],
    probe_virtio: impl Fn(usize) -> Option<(u8, u32)>,
) -> Option<HardwareTopology> {
    if blob.len() < FDT_HDR_LEN || be32(blob, 0)? != FDT_MAGIC {
        return None;
    }
    let totalsize = be32(blob, 4)? as usize;
    if totalsize < FDT_HDR_LEN || totalsize > blob.len() {
        return None;
    }
    let off_struct = be32(blob, 8)? as usize;
    let off_strings = be32(blob, 12)? as usize;
    if off_struct >= totalsize || off_strings >= totalsize {
        return None;
    }
    let blob = &blob[..totalsize];

    let mut addr_cells_stack = [2u32; MAX_FDT_DEPTH];
    let mut size_cells_stack = [2u32; MAX_FDT_DEPTH];
    let mut node_kinds = [NodeKind::Other; MAX_FDT_DEPTH];
    let mut cur_dev = RawCandidate::EMPTY;
    let mut cpu_is_valid = false;
    let mut cpu_disabled = false;

    let mut ram_base: Option<usize> = None;
    let mut ram_size: Option<usize> = None;
    let mut cpu_count: u8 = 0;
    let mut timebase_hz: u32 = DEFAULT_TIMEBASE_HZ;

    let mut raw_devs = [RawCandidate::EMPTY; 24];
    let mut raw_dev_count = 0usize;

    let mut depth = 0usize;
    let mut i = off_struct;
    let mut steps = 0u32;

    while i + 4 <= blob.len() && steps < 8192 {
        steps += 1;
        let token = be32(blob, i)?;
        i += 4;
        match token {
            FDT_BEGIN_NODE => {
                let name = cstr_at(blob, i)?;
                i = align4(i + name.len() + 1);
                if depth < MAX_FDT_DEPTH {
                    let parent_ac = if depth == 0 {
                        2
                    } else {
                        addr_cells_stack[depth - 1]
                    };
                    let parent_sc = if depth == 0 {
                        2
                    } else {
                        size_cells_stack[depth - 1]
                    };
                    addr_cells_stack[depth] = parent_ac;
                    size_cells_stack[depth] = parent_sc;

                    let kind = if depth == 1 && name == "cpus" {
                        NodeKind::Cpus
                    } else if depth == 2
                        && matches!(node_kinds[1], NodeKind::Cpus)
                        && (name == "cpu" || name.starts_with("cpu@"))
                    {
                        cpu_is_valid = true;
                        cpu_disabled = false;
                        NodeKind::Cpu
                    } else if depth == 1 && (name == "memory" || name.starts_with("memory@")) {
                        NodeKind::Memory
                    } else if depth >= 1 {
                        cur_dev = RawCandidate::EMPTY;
                        if name.starts_with("plic@") || name.starts_with("interrupt-controller@") {
                            cur_dev.kind_hint = DEV_CLASS_PLIC;
                        } else if name.starts_with("serial@") || name.starts_with("uart@") {
                            cur_dev.kind_hint = DEV_CLASS_UART;
                        } else if name.starts_with("virtio_mmio@") {
                            cur_dev.kind_hint = 0x80;
                        }
                        NodeKind::CandidateDev
                    } else {
                        NodeKind::Other
                    };
                    node_kinds[depth] = kind;
                }
                depth = depth.saturating_add(1);
            }
            FDT_END_NODE => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
                if depth < MAX_FDT_DEPTH {
                    match node_kinds[depth] {
                        NodeKind::Cpu => {
                            if cpu_is_valid && !cpu_disabled {
                                cpu_count = cpu_count.saturating_add(1);
                            }
                            cpu_is_valid = false;
                            cpu_disabled = false;
                        }
                        NodeKind::CandidateDev => {
                            if !cur_dev.disabled
                                && cur_dev.kind_hint != 0
                                && cur_dev.reg_base != 0
                                && raw_dev_count < raw_devs.len()
                            {
                                raw_devs[raw_dev_count] = cur_dev;
                                raw_dev_count += 1;
                            }
                            cur_dev = RawCandidate::EMPTY;
                        }
                        _ => {}
                    }
                    node_kinds[depth] = NodeKind::Other;
                }
            }
            FDT_NOP => {}
            FDT_END => break,
            FDT_PROP => {
                let plen = be32(blob, i)? as usize;
                let nameoff = be32(blob, i + 4)? as usize;
                i += 8;
                if i.checked_add(plen)? > blob.len() {
                    return None;
                }
                let pname = cstr_at(blob, off_strings.saturating_add(nameoff)).unwrap_or("");
                let data = &blob[i..i + plen];

                if depth > 0 && depth <= MAX_FDT_DEPTH {
                    let cur_idx = depth - 1;
                    let parent_ac = if cur_idx == 0 {
                        2
                    } else {
                        addr_cells_stack[cur_idx - 1] as usize
                    };
                    let parent_sc = if cur_idx == 0 {
                        2
                    } else {
                        size_cells_stack[cur_idx - 1] as usize
                    };

                    if pname == "#address-cells" && plen == 4 {
                        addr_cells_stack[cur_idx] = be32(data, 0)?;
                    } else if pname == "#size-cells" && plen == 4 {
                        size_cells_stack[cur_idx] = be32(data, 0)?;
                    }

                    match node_kinds[cur_idx] {
                        NodeKind::Cpus => {
                            if pname == "timebase-frequency" && plen == 4 {
                                let hz = be32(data, 0)?;
                                if hz > 0 {
                                    timebase_hz = hz;
                                }
                            }
                        }
                        NodeKind::Cpu => {
                            if pname == "device_type" && !prop_has_str(data, b"cpu") {
                                cpu_is_valid = false;
                            } else if pname == "status" && prop_has_str(data, b"disabled") {
                                cpu_disabled = true;
                            }
                        }
                        NodeKind::Memory => {
                            if pname == "reg"
                                && (1..=2).contains(&parent_ac)
                                && (1..=2).contains(&parent_sc)
                                && plen >= (parent_ac + parent_sc) * 4
                            {
                                let b = read_cells(data, 0, parent_ac)?;
                                let s = read_cells(data, parent_ac * 4, parent_sc)?;
                                if s > 0 {
                                    ram_base = Some(b);
                                    ram_size = Some(s);
                                }
                            }
                        }
                        NodeKind::CandidateDev => {
                            if pname == "status" && prop_has_str(data, b"disabled") {
                                cur_dev.disabled = true;
                            } else if pname == "device_type" && prop_has_str(data, b"memory") {
                                // 兼容无 `memory@` 前缀但含 `device_type = "memory"` 的节点
                                node_kinds[cur_idx] = NodeKind::Memory;
                                if cur_dev.reg_size > 0 && ram_base.is_none() {
                                    ram_base = Some(cur_dev.reg_base);
                                    ram_size = Some(cur_dev.reg_size);
                                }
                            } else if pname == "compatible" {
                                if prop_has_str(data, b"virtio,mmio") {
                                    cur_dev.kind_hint = 0x80;
                                } else if prop_has_str(data, b"riscv,plic0")
                                    || prop_has_prefix(data, b"sifive,plic")
                                {
                                    cur_dev.kind_hint = DEV_CLASS_PLIC;
                                } else if prop_has_prefix(data, b"ns16550")
                                    || prop_has_str(data, b"uart16550")
                                {
                                    cur_dev.kind_hint = DEV_CLASS_UART;
                                }
                            } else if pname == "reg"
                                && (1..=2).contains(&parent_ac)
                                && (1..=2).contains(&parent_sc)
                                && plen >= (parent_ac + parent_sc) * 4
                            {
                                cur_dev.reg_base = read_cells(data, 0, parent_ac)?;
                                cur_dev.reg_size = read_cells(data, parent_ac * 4, parent_sc)?;
                            } else if pname == "interrupts" && plen >= 4 {
                                let irq = be32(data, 0)?;
                                if irq < MAX_IRQS as u32 {
                                    cur_dev.irq = irq as u8;
                                }
                            } else if pname == "interrupts-extended"
                                && cur_dev.kind_hint != DEV_CLASS_PLIC
                                && plen >= 8
                            {
                                let irq = be32(data, 4)?;
                                if irq < MAX_IRQS as u32 {
                                    cur_dev.irq = irq as u8;
                                }
                            }
                        }
                        NodeKind::Other => {}
                    }
                }
                i = align4(i + plen);
            }
            _ => return None,
        }
    }

    let ram_base = ram_base?;
    let ram_size = ram_size?;
    if cpu_count == 0 {
        cpu_count = 1;
    }

    // 探测并过滤候选外设节点（剔除未挂载后端 `device_id == 0` 的空 `virtio,mmio` 槽位）。
    let mut devs = [DiscoveredDevice::EMPTY; MAX_DISCOVERED_DEVS];
    let mut dev_count = 0usize;
    let mut plic_base = PLIC_BASE;
    let mut plic_size = 0x0060_0000;
    let mut uart_base = shared::virt_mmio::UART;
    let mut uart_irq = UART0_IRQ as u8;

    for raw in &raw_devs[..raw_dev_count] {
        if dev_count >= MAX_DISCOVERED_DEVS {
            break;
        }
        let entry = match raw.kind_hint {
            DEV_CLASS_PLIC => {
                plic_base = raw.reg_base;
                if raw.reg_size > 0 {
                    plic_size = raw.reg_size;
                }
                DiscoveredDevice {
                    dev_class: DEV_CLASS_PLIC,
                    irq: 0,
                    owner_ws: DEV_OWNER_HS,
                    version: 1,
                    mmio_base: raw.reg_base,
                    mmio_size: raw.reg_size,
                }
            }
            DEV_CLASS_UART => {
                uart_base = raw.reg_base;
                if raw.irq != 0 {
                    uart_irq = raw.irq;
                }
                DiscoveredDevice {
                    dev_class: DEV_CLASS_UART,
                    irq: if raw.irq != 0 { raw.irq } else { UART0_IRQ as u8 },
                    owner_ws: DEV_OWNER_HS,
                    version: 1,
                    mmio_base: raw.reg_base,
                    mmio_size: raw.reg_size,
                }
            }
            0x80 => {
                let Some((ver, device_id)) = probe_virtio(raw.reg_base) else {
                    continue;
                };
                let dev_class = match device_id {
                    2 => DEV_CLASS_VIRTIO_BLK,
                    1 => DEV_CLASS_VIRTIO_NET,
                    _ => DEV_CLASS_VIRTIO_OTHER,
                };
                DiscoveredDevice {
                    dev_class,
                    irq: raw.irq,
                    owner_ws: DEV_OWNER_NONE,
                    version: ver,
                    mmio_base: raw.reg_base,
                    mmio_size: raw.reg_size,
                }
            }
            _ => continue,
        };
        devs[dev_count] = entry;
        dev_count += 1;
    }

    // 关键约束：按 `mmio_base` 严格升序排序（QEMU `virt` 在 FDT 中按 `0x10008000..0x10001000` 逆序发射节点）。
    for a in 1..dev_count {
        let key = devs[a];
        let mut b = a;
        while b > 0 && devs[b - 1].mmio_base > key.mmio_base {
            devs[b] = devs[b - 1];
            b -= 1;
        }
        devs[b] = key;
    }

    // 按升序物理槽位确定性分配给交互式 Workspace：
    // - 每 2 个 `virtio-blk` 组成一对 `[FAT, CAS]` 依次分配给 `ws 0, ws 1, ...`；
    // - `virtio-net` 依次分配给 `ws 0, ws 1, ...`。
    let mut ws_assign = [WsDevAssign::NONE; WS_MAX];
    let mut irq_owner = [DEV_OWNER_NONE; MAX_IRQS];
    if (uart_irq as usize) < MAX_IRQS {
        irq_owner[uart_irq as usize] = DEV_OWNER_HS;
    }

    let mut blk_ord = 0usize;
    let mut net_ord = 0usize;
    for idx in 0..dev_count {
        match devs[idx].dev_class {
            DEV_CLASS_PLIC | DEV_CLASS_UART => {
                devs[idx].owner_ws = DEV_OWNER_HS;
                let irq = devs[idx].irq as usize;
                if irq > 0 && irq < MAX_IRQS {
                    irq_owner[irq] = DEV_OWNER_HS;
                }
            }
            DEV_CLASS_VIRTIO_BLK => {
                let ws = blk_ord / 2;
                let is_cas = (blk_ord & 1) == 1;
                blk_ord += 1;
                if ws < WS_MAX {
                    devs[idx].owner_ws = ws as u8;
                    if is_cas {
                        ws_assign[ws].cas_blk_idx = idx as u8;
                    } else {
                        ws_assign[ws].fat_blk_idx = idx as u8;
                    }
                    let irq = devs[idx].irq as usize;
                    if irq > 0 && irq < MAX_IRQS {
                        irq_owner[irq] = ws as u8;
                    }
                }
            }
            DEV_CLASS_VIRTIO_NET => {
                let ws = net_ord;
                net_ord += 1;
                if ws < WS_MAX {
                    devs[idx].owner_ws = ws as u8;
                    ws_assign[ws].net_idx = idx as u8;
                    let irq = devs[idx].irq as usize;
                    if irq > 0 && irq < MAX_IRQS {
                        irq_owner[irq] = ws as u8;
                    }
                }
            }
            _ => {
                devs[idx].owner_ws = DEV_OWNER_NONE;
            }
        }
    }

    Some(HardwareTopology {
        via_dtb: true,
        ram_base,
        ram_size,
        cpu_count,
        timebase_hz,
        plic_base,
        plic_size,
        uart_base,
        uart_irq,
        dev_count,
        devs,
        ws_assign,
        irq_owner,
    })
}

fn prop_has_str(data: &[u8], needle: &[u8]) -> bool {
    for part in data.split(|&b| b == 0) {
        if !part.is_empty() && part == needle {
            return true;
        }
    }
    false
}

fn prop_has_prefix(data: &[u8], prefix: &[u8]) -> bool {
    for part in data.split(|&b| b == 0) {
        if part.starts_with(prefix) {
            return true;
        }
    }
    false
}

fn read_cells(buf: &[u8], off: usize, cells: usize) -> Option<usize> {
    match cells {
        1 => Some(be32(buf, off)? as usize),
        2 => {
            let hi = be32(buf, off)? as u64;
            let lo = be32(buf, off + 4)? as u64;
            usize::try_from((hi << 32) | lo).ok()
        }
        _ => None,
    }
}

fn be32(buf: &[u8], off: usize) -> Option<u32> {
    let s = buf.get(off..off + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn cstr_at(buf: &[u8], off: usize) -> Option<&str> {
    let tail = buf.get(off..)?;
    let len = tail.iter().position(|&b| b == 0)?;
    core::str::from_utf8(&tail[..len]).ok()
}

const fn align4(x: usize) -> usize {
    (x + 3) & !3
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 零外部依赖的合成大端 FDT 构造器（专用于宿主机确定性单元测试）。
    struct SynthFdt {
        structs: [u8; 4096],
        s_len: usize,
        strings: [u8; 1024],
        str_len: usize,
    }

    impl SynthFdt {
        const fn new() -> Self {
            Self {
                structs: [0; 4096],
                s_len: 0,
                strings: [0; 1024],
                str_len: 0,
            }
        }

        fn push_u32(&mut self, v: u32) {
            self.structs[self.s_len..self.s_len + 4].copy_from_slice(&v.to_be_bytes());
            self.s_len += 4;
        }

        fn intern_str(&mut self, name: &str) -> u32 {
            let off = self.str_len;
            let bytes = name.as_bytes();
            self.strings[off..off + bytes.len()].copy_from_slice(bytes);
            self.strings[off + bytes.len()] = 0;
            self.str_len += bytes.len() + 1;
            off as u32
        }

        fn begin_node(&mut self, name: &str) {
            self.push_u32(FDT_BEGIN_NODE);
            let b = name.as_bytes();
            self.structs[self.s_len..self.s_len + b.len()].copy_from_slice(b);
            self.structs[self.s_len + b.len()] = 0;
            self.s_len = align4(self.s_len + b.len() + 1);
        }

        fn end_node(&mut self) {
            self.push_u32(FDT_END_NODE);
        }

        fn prop_bytes(&mut self, name: &str, val: &[u8]) {
            let nameoff = self.intern_str(name);
            self.push_u32(FDT_PROP);
            self.push_u32(val.len() as u32);
            self.push_u32(nameoff);
            self.structs[self.s_len..self.s_len + val.len()].copy_from_slice(val);
            self.s_len = align4(self.s_len + val.len());
        }

        fn prop_u32(&mut self, name: &str, v: u32) {
            self.prop_bytes(name, &v.to_be_bytes());
        }

        fn prop_reg64(&mut self, base: u64, size: u64) {
            let mut buf = [0u8; 16];
            buf[0..8].copy_from_slice(&base.to_be_bytes());
            buf[8..16].copy_from_slice(&size.to_be_bytes());
            self.prop_bytes("reg", &buf);
        }

        fn finish(&mut self, out: &mut [u8; 6144]) -> usize {
            self.push_u32(FDT_END);
            let off_mem_rsvmap = 40usize;
            let off_struct = off_mem_rsvmap + 16;
            let off_strings = off_struct + self.s_len;
            let totalsize = off_strings + self.str_len;
            out.fill(0);
            out[0..4].copy_from_slice(&FDT_MAGIC.to_be_bytes());
            out[4..8].copy_from_slice(&(totalsize as u32).to_be_bytes());
            out[8..12].copy_from_slice(&(off_struct as u32).to_be_bytes());
            out[12..16].copy_from_slice(&(off_strings as u32).to_be_bytes());
            out[16..20].copy_from_slice(&(off_mem_rsvmap as u32).to_be_bytes());
            out[20..24].copy_from_slice(&17u32.to_be_bytes());
            out[24..28].copy_from_slice(&16u32.to_be_bytes());
            out[32..36].copy_from_slice(&(self.str_len as u32).to_be_bytes());
            out[36..40].copy_from_slice(&(self.s_len as u32).to_be_bytes());
            out[off_struct..off_struct + self.s_len].copy_from_slice(&self.structs[..self.s_len]);
            out[off_strings..off_strings + self.str_len]
                .copy_from_slice(&self.strings[..self.str_len]);
            totalsize
        }
    }

    #[test]
    fn fdt_parser_sorts_reverse_qemu_virtio_nodes_filters_empty_slots_and_assigns_workspaces() {
        let mut b = SynthFdt::new();
        b.begin_node("");
        b.prop_u32("#address-cells", 2);
        b.prop_u32("#size-cells", 2);

        b.begin_node("cpus");
        b.prop_u32("#address-cells", 1);
        b.prop_u32("#size-cells", 0);
        b.prop_u32("timebase-frequency", 10_000_000);
        for h in 0..4 {
            let names = ["cpu@0", "cpu@1", "cpu@2", "cpu@3"];
            b.begin_node(names[h]);
            b.prop_bytes("device_type", b"cpu\0");
            b.prop_bytes("status", b"okay\0");
            b.end_node();
        }
        b.begin_node("cpu@4");
        b.prop_bytes("device_type", b"cpu\0");
        b.prop_bytes("status", b"disabled\0");
        b.end_node();
        b.end_node();

        b.begin_node("memory@80000000");
        b.prop_bytes("device_type", b"memory\0");
        b.prop_reg64(0x8000_0000, 512 * 1024 * 1024);
        b.end_node();

        b.begin_node("soc");
        b.prop_u32("#address-cells", 2);
        b.prop_u32("#size-cells", 2);

        // 模拟 QEMU `hw/riscv/virt.c` 逆序生成 8 个 `virtio_mmio@10008000..10001000` 节点！
        let virtio_names = [
            ("virtio_mmio@10008000", 0x1000_8000u64, 8u32),
            ("virtio_mmio@10007000", 0x1000_7000u64, 7u32),
            ("virtio_mmio@10006000", 0x1000_6000u64, 6u32),
            ("virtio_mmio@10005000", 0x1000_5000u64, 5u32),
            ("virtio_mmio@10004000", 0x1000_4000u64, 4u32),
            ("virtio_mmio@10003000", 0x1000_3000u64, 3u32),
            ("virtio_mmio@10002000", 0x1000_2000u64, 2u32),
            ("virtio_mmio@10001000", 0x1000_1000u64, 1u32),
        ];
        for (node_name, base, irq) in virtio_names {
            b.begin_node(node_name);
            b.prop_bytes("compatible", b"virtio,mmio\0");
            b.prop_reg64(base, 0x1000);
            b.prop_u32("interrupts", irq);
            b.end_node();
        }

        b.begin_node("serial@10000000");
        b.prop_bytes("compatible", b"ns16550a\0");
        b.prop_reg64(0x1000_0000, 0x100);
        b.prop_u32("interrupts", 10);
        b.end_node();

        b.begin_node("plic@c000000");
        b.prop_bytes("compatible", b"sifive,plic-1.0.0\0riscv,plic0\0");
        b.prop_reg64(0x0C00_0000, 0x0060_0000);
        b.end_node();

        b.end_node(); // /soc
        b.end_node(); // /

        let mut blob = [0u8; 6144];
        let len = b.finish(&mut blob);

        let topo = parse_fdt_blob(&blob[..len], |mmio| match mmio {
            0x1000_4000 | 0x1000_5000 | 0x1000_6000 | 0x1000_7000 => Some((1, 2)), // virtio-blk
            0x1000_8000 => Some((1, 1)),                                           // virtio-net
            _ => None, // 0x1000_1000..0x1000_3000 empty slots
        })
        .expect("synthetic QEMU virt FDT must parse");

        assert!(topo.via_dtb);
        assert_eq!(topo.ram_base, 0x8000_0000);
        assert_eq!(topo.ram_size, 512 * 1024 * 1024);
        assert_eq!(topo.cpu_count, 4);
        assert_eq!(topo.timebase_hz, 10_000_000);
        assert_eq!(topo.plic_base, 0x0C00_0000);
        assert_eq!(topo.uart_base, 0x1000_0000);
        assert_eq!(topo.uart_irq, 10);
        assert_eq!(topo.dev_count, 7);

        // 验证严格升序排列：0x0C00_0000, 0x1000_0000, 0x1000_4000..0x1000_8000
        let bases: [usize; 7] = core::array::from_fn(|i| topo.devs[i].mmio_base);
        assert_eq!(
            bases,
            [
                0x0C00_0000,
                0x1000_0000,
                0x1000_4000,
                0x1000_5000,
                0x1000_6000,
                0x1000_7000,
                0x1000_8000,
            ]
        );

        // 验证确定性工作区分配：ws 0 持有 [0x10004000(irq 4), 0x10005000(irq 5)] + net 0x10008000(irq 8)；
        // ws 1 持有 [0x10006000(irq 6), 0x10007000(irq 7)]。
        assert_eq!(
            topo.ws_assign[0],
            WsDevAssign {
                fat_blk_idx: 2,
                cas_blk_idx: 3,
                net_idx: 6,
            }
        );
        assert_eq!(
            topo.ws_assign[1],
            WsDevAssign {
                fat_blk_idx: 4,
                cas_blk_idx: 5,
                net_idx: DEV_IDX_NONE,
            }
        );
        assert_eq!(topo.ws_assign[2], WsDevAssign::NONE);
        assert_eq!(topo.irq_owner[10], DEV_OWNER_HS);
        assert_eq!(topo.irq_owner[4], 0);
        assert_eq!(topo.irq_owner[5], 0);
        assert_eq!(topo.irq_owner[6], 1);
        assert_eq!(topo.irq_owner[7], 1);
        assert_eq!(topo.irq_owner[8], 0);
        assert_eq!(topo.irq_owner[1], DEV_OWNER_NONE);
    }
}
