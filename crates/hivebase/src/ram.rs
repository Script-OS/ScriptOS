//! 物理 RAM 范围视图（由 `fdt::discover` 统一解析提供，解析失败时使用确定性 512 MiB 回退窗口）。

use crate::klog::{boot_dec, boot_hex, boot_str};

#[derive(Clone, Copy)]
pub struct RamMap {
    pub base: usize,
    pub size: usize,
    pub via_dtb: bool,
}

static mut DISCOVERED: RamMap = RamMap {
    base: 0x8000_0000,
    size: 512 * 1024 * 1024,
    via_dtb: false,
};

pub fn discovered() -> RamMap {
    // SAFETY：启动期 init hart 写入一次，此后只读。
    unsafe { DISCOVERED }
}

pub fn discover(_opaque: usize) {
    let topo = crate::fdt::topology();
    let map = RamMap {
        base: topo.ram_base,
        size: topo.ram_size,
        via_dtb: topo.via_dtb,
    };
    unsafe {
        DISCOVERED = map;
    }
    boot_str("[hivebase] ram: ");
    boot_hex(map.base);
    boot_str("..");
    boot_hex(map.base.wrapping_add(map.size));
    boot_str(" (");
    boot_dec(map.size >> 20);
    boot_str(" MiB via ");
    boot_str(if map.via_dtb { "dtb" } else { "fallback" });
    boot_str(")\n");
}
