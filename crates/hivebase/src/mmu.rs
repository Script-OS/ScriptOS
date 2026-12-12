//! G 阶段页表（hgatp Sv39x4，RAM 使用 2MiB 页，MMIO 使用 4KiB 页）。

const PTE_V: usize = 1 << 0;
const PTE_R: usize = 1 << 1;
const PTE_W: usize = 1 << 2;
const PTE_X: usize = 1 << 3;
const PTE_U: usize = 1 << 4;
const PTE_A: usize = 1 << 6;
const PTE_D: usize = 1 << 7;

/// QEMU G 阶段叶 PTE 要求置 U=1。
const PTE_LEAF_FLAGS: usize = PTE_V | PTE_R | PTE_W | PTE_X | PTE_U | PTE_A | PTE_D;
const PTE_SHARED_LEAF_FLAGS: usize = PTE_V | PTE_R | PTE_X | PTE_U | PTE_A | PTE_D;
const PTE_RAMDISK_LEAF_FLAGS: usize = PTE_V | PTE_R | PTE_W | PTE_U | PTE_A | PTE_D;
const PTE_MMIO_LEAF_FLAGS: usize = PTE_V | PTE_R | PTE_W | PTE_U | PTE_A | PTE_D;

const ROOT_ENTRIES: usize = 16 * 1024 / 8;
const MID_ENTRIES: usize = 4 * 1024 / 8;
const MID_BYTES: usize = 4 * 1024;
const MEGAPAGE: usize = 2 * 1024 * 1024;

pub fn hgatp_value(root: usize) -> usize {
    const SV39X4_MODE: usize = 8;
    (SV39X4_MODE << 60) | (root >> 12)
}

unsafe fn map_range(
    root: usize,
    mid: usize,
    gpa_start: usize,
    hpa_start: usize,
    size: usize,
    flags: usize,
) {
    let root_tbl = root as *mut usize;
    let mid_tbl = mid as *mut usize;
    root_tbl
        .add((gpa_start >> 30) & (ROOT_ENTRIES - 1))
        .write((mid >> 2) | PTE_V);
    let mut idx = (gpa_start >> 21) & (MID_ENTRIES - 1);
    let mut addr = hpa_start;
    let mut left = size / MEGAPAGE;
    while left > 0 {
        mid_tbl.add(idx).write((addr >> 2) | flags);
        idx += 1;
        addr += MEGAPAGE;
        left -= 1;
    }
}

pub unsafe fn build_identity_map(root: usize, mid: usize, region: usize, region_size: usize) {
    core::ptr::write_bytes(root as *mut u8, 0, 16 * 1024);
    core::ptr::write_bytes(mid as *mut u8, 0, 2 * MID_BYTES);
    map_range(root, mid, region, region, region_size, PTE_LEAF_FLAGS);
}

pub unsafe fn extend_identity_map(root: usize, mid: usize, region: usize, region_size: usize) {
    map_range(root, mid, region, region, region_size, PTE_LEAF_FLAGS);
}

pub unsafe fn map_frame(root: usize, mid: usize, gpa: usize, hpa: usize) {
    map_range(root, mid, gpa, hpa, MEGAPAGE, PTE_LEAF_FLAGS);
}

pub unsafe fn unmap_frame(mid: usize, gpa: usize) {
    shrink_identity_map(0, mid, gpa, MEGAPAGE);
}

pub unsafe fn shrink_identity_map(_root: usize, mid: usize, region: usize, region_size: usize) {
    let mid_tbl = mid as *mut usize;
    let mut idx = (region >> 21) & (MID_ENTRIES - 1);
    let mut left = region_size / MEGAPAGE;
    while left > 0 {
        mid_tbl.add(idx).write(0);
        idx += 1;
        left -= 1;
    }
}

#[cfg(target_arch = "riscv64")]
pub unsafe fn hfence_gvma() {
    core::arch::asm!(
        ".option push",
        ".option arch,+h",
        "hfence.gvma",
        ".option pop",
        options(nostack, preserves_flags)
    );
}

#[cfg(not(target_arch = "riscv64"))]
pub unsafe fn hfence_gvma() {}

#[cfg(target_arch = "riscv64")]
pub unsafe fn hfence_vvma() {
    core::arch::asm!(
        ".option push",
        ".option arch,+h",
        "hfence.vvma",
        ".option pop",
        options(nostack, preserves_flags)
    );
}

#[cfg(not(target_arch = "riscv64"))]
pub unsafe fn hfence_vvma() {}

/// 跨 hart 迁移或切换 Workspace 时刷新本核 G 阶段与 VS 阶段全部 TLB 缓存，确保多核地址转换一致性。
#[inline]
pub unsafe fn hfence_all() {
    hfence_gvma();
    hfence_vvma();
}

pub unsafe fn build_offset_map(
    root: usize,
    mid: usize,
    gpa_start: usize,
    hpa_start: usize,
    size: usize,
) {
    core::ptr::write_bytes(root as *mut u8, 0, 16 * 1024);
    core::ptr::write_bytes(mid as *mut u8, 0, 2 * MID_BYTES);
    map_range(root, mid, gpa_start, hpa_start, size, PTE_LEAF_FLAGS);
}

pub unsafe fn build_shared_map(root: usize, mid: usize, region: usize, region_size: usize) {
    map_range(
        root,
        mid,
        region,
        region,
        region_size,
        PTE_SHARED_LEAF_FLAGS,
    );
}

pub unsafe fn build_ramdisk_map(root: usize, mid: usize, region: usize, region_size: usize) {
    map_range(
        root,
        mid,
        region,
        region,
        region_size,
        PTE_RAMDISK_LEAF_FLAGS,
    );
}

pub unsafe fn build_ramdisk_offset_map(root: usize, mid: usize, hpa_start: usize) {
    map_range(
        root,
        mid,
        crate::context::RAMDISK_START,
        hpa_start,
        crate::context::RAMDISK_SIZE,
        PTE_RAMDISK_LEAF_FLAGS,
    );
}

pub unsafe fn build_bramdisk_map(root: usize, mid: usize) {
    build_ramdisk_offset_map(root, mid, crate::context::B_RAMDISK_START);
}

/// 构建交互式 Workspace 的 G 阶段外设窄映射：
/// 严格仅暴露分配给该 Workspace 的 VirtIO-blk / VirtIO-net 4 KiB 页，
/// 永久不向任何客户机 G 阶段页表暴露 HS 独占的 UART0（`0x1000_0000`）、PLIC（`0x0C00_0000`）或其他工作区外设。
pub unsafe fn build_mmio_map(
    root: usize,
    mid: usize,
    blk: Option<[usize; 2]>,
    net: Option<usize>,
) {
    let mmio_win = crate::context::MMIO_START;
    let l1 = mid + MID_BYTES;
    let l0 = l1 + MID_BYTES;
    // A reused page-table slot may have belonged to another Workspace.
    core::ptr::write_bytes(l0 as *mut u8, 0, MID_BYTES);
    (root as *mut usize)
        .add(mmio_win >> 30)
        .write((l1 >> 2) | PTE_V);
    (l1 as *mut usize)
        .add((mmio_win >> 21) & 511)
        .write((l0 >> 2) | PTE_V);
    if let Some(net_addr) = net {
        (l0 as *mut usize)
            .add((net_addr >> 12) & 511)
            .write((net_addr >> 2) | PTE_MMIO_LEAF_FLAGS);
    }
    if let Some([fat, cas]) = blk {
        for address in [fat, cas] {
            (l0 as *mut usize)
                .add((address >> 12) & 511)
                .write((address >> 2) | PTE_MMIO_LEAF_FLAGS);
        }
    }
}

/// 沿当前 Workspace 的 Sv39x4 G 阶段根页表（`root`）将 Guest 物理地址 `gpa` 翻译为宿主物理地址（HPA）。
/// 支持 1 GiB / 2 MiB / 4 KiB 三级叶 PTE；未映射或越界（`>= 2 TiB`）时返回 `None`。
pub unsafe fn translate_gpa(root: usize, gpa: usize) -> Option<usize> {
    const PTE_RWX: usize = PTE_R | PTE_W | PTE_X;
    if root == 0 || (gpa >> 41) != 0 {
        return None;
    }
    let root_pte = *(root as *const usize).add((gpa >> 30) & (ROOT_ENTRIES - 1));
    if (root_pte & PTE_V) == 0 {
        return None;
    }
    if (root_pte & PTE_RWX) != 0 {
        return Some(((root_pte >> 28) << 30) | (gpa & ((1 << 30) - 1)));
    }
    let l1 = (root_pte >> 10) << 12;
    let l1_pte = *(l1 as *const usize).add((gpa >> 21) & (MID_ENTRIES - 1));
    if (l1_pte & PTE_V) == 0 {
        return None;
    }
    if (l1_pte & PTE_RWX) != 0 {
        return Some(((l1_pte >> 19) << 21) | (gpa & (MEGAPAGE - 1)));
    }
    let l0 = (l1_pte >> 10) << 12;
    let l0_pte = *(l0 as *const usize).add((gpa >> 12) & (MID_ENTRIES - 1));
    if (l0_pte & PTE_V) == 0 || (l0_pte & PTE_RWX) == 0 {
        return None;
    }
    Some(((l0_pte >> 10) << 12) | (gpa & 0xFFF))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alloc::{PT_GROUP_MID_OFF, PT_GROUP_STRIDE};

    #[repr(align(16384))]
    struct Slot([usize; PT_GROUP_STRIDE / 8]);

    #[test]
    fn translate_gpa_resolves_offset_expansion_and_mmio_leaves() {
        let mut slot = Slot([0; PT_GROUP_STRIDE / 8]);
        let root = slot.0.as_mut_ptr() as usize;
        let mid = root + PT_GROUP_MID_OFF;
        unsafe {
            build_offset_map(root, mid, 0x8500_0000, 0x8E00_0000, 0x0200_0000);
            map_frame(root, mid, 0x8700_0000, 0x9420_0000);
            build_mmio_map(root, mid, Some([0x1000_6000, 0x1000_7000]), None);

            assert_eq!(translate_gpa(root, 0x8520_1234), Some(0x8E20_1234));
            assert_eq!(translate_gpa(root, 0x871F_FFF0), Some(0x943F_FFF0));
            assert_eq!(translate_gpa(root, 0x8720_0000), None);
            assert_eq!(translate_gpa(root, 0x1000_6ABC), Some(0x1000_6ABC));
            assert_eq!(translate_gpa(root, 0x1000_0000), None);
            assert_eq!(translate_gpa(root, 0x1000_4000), None);
            assert_eq!(translate_gpa(root, 0x1000_8000), None);

            unmap_frame(mid, 0x8700_0000);
            assert_eq!(translate_gpa(root, 0x8700_0000), None);
        }
    }

    #[test]
    fn interactive_g_stage_exposes_only_its_device_pages_after_slot_reuse() {
        let mut slot = Slot([usize::MAX; PT_GROUP_STRIDE / 8]);
        let root = slot.0.as_mut_ptr() as usize;
        let mid = root + PT_GROUP_MID_OFF;
        for ws in [0usize, 1, 2, 0] {
            let blk = crate::fdt::ws_blk_mmio_pair(ws);
            let net = crate::fdt::ws_net_mmio_base(ws);
            unsafe {
                build_offset_map(
                    root,
                    mid,
                    0x8500_0000,
                    0x8500_0000 + ws * 0x200_0000,
                    MEGAPAGE,
                );
                build_mmio_map(root, mid, blk, net);
            }
            let l1 = mid + MID_BYTES;
            let l0 = l1 + MID_BYTES;
            assert_eq!(slot.0[0], (l1 >> 2) | PTE_V);
            assert_eq!(slot.0[(l1 - root) / 8 + 128], (l0 >> 2) | PTE_V);
            for i in 0..512 {
                let address = 0x1000_0000 + i * 4096;
                let has_page = match ws {
                    0 => [4, 5, 8].contains(&i),
                    1 => [6, 7].contains(&i),
                    _ => false,
                };
                let expected = if has_page {
                    (address >> 2) | PTE_MMIO_LEAF_FLAGS
                } else {
                    0
                };
                assert_eq!(
                    slot.0[(l0 - root) / 8 + i],
                    expected,
                    "workspace {ws}, page {i}"
                );
            }
        }
    }
}
