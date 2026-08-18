//! PT-1：从 FDT 发现硬件 RAM。不改映射、不建帧池。
//!
//! rustsbi 把 DTB 指针放在 payload a1（opaque）。本固件实测也会把
//! patched dtb 放在 0x80070000。解析失败则 fallback 0x80000000+256MiB
//! 并打标——禁止把 fallback 假装成发现。

use crate::console::{putdec, puthex, putstr};

const FDT_MAGIC: u32 = 0xd00d_feed;
const FDT_BEGIN_NODE: u32 = 1;
const FDT_END_NODE: u32 = 2;
const FDT_PROP: u32 = 3;
const FDT_NOP: u32 = 4;
const FDT_END: u32 = 9;
const FDT_HDR_LEN: usize = 40;
const FALLBACK_BASE: usize = 0x8000_0000;
const FALLBACK_SIZE: usize = 256 * 1024 * 1024;
const RUSTSBI_DTB_HINT: usize = 0x8007_0000;

/// 发现结果（PT-2 起消费；PT-1 只打印）。
#[derive(Clone, Copy)]
pub struct RamMap {
    pub base: usize,
    pub size: usize,
    pub via_dtb: bool,
}

static mut DISCOVERED: RamMap = RamMap {
    base: FALLBACK_BASE,
    size: FALLBACK_SIZE,
    via_dtb: false,
};

pub fn discovered() -> RamMap {
    // SAFETY：单 hart 启动期写一次，之后只读。
    unsafe { DISCOVERED }
}

/// 在 `alloc::init` 之前调用。
pub fn discover(opaque: usize) {
    let mut map = RamMap {
        base: FALLBACK_BASE,
        size: FALLBACK_SIZE,
        via_dtb: false,
    };
    if let Some((b, s)) = try_fdt(opaque) {
        map = RamMap {
            base: b,
            size: s,
            via_dtb: true,
        };
    } else if opaque != RUSTSBI_DTB_HINT {
        if let Some((b, s)) = try_fdt(RUSTSBI_DTB_HINT) {
            map = RamMap {
                base: b,
                size: s,
                via_dtb: true,
            };
        }
    }
    unsafe {
        DISCOVERED = map;
    }
    let map = discovered();
    putstr("[hivebase] PT-1 ram: ");
    puthex(map.base);
    putstr("..");
    puthex(map.base.wrapping_add(map.size));
    putstr(" (");
    putdec(map.size >> 20);
    putstr(" MiB) via ");
    putstr(if map.via_dtb { "dtb" } else { "fallback" });
    putstr("\n");
    let cov = map.base <= crate::alloc::REGION_ALLOC_BASE
        && map.base.wrapping_add(map.size) >= crate::alloc::REGION_ALLOC_END;
    putstr("[hivebase] PT-1 vs region: ");
    puthex(crate::alloc::REGION_ALLOC_BASE);
    putstr("..");
    puthex(crate::alloc::REGION_ALLOC_END);
    putstr(if cov {
        " covered by discovered RAM\n"
    } else {
        " NOT covered (allocator still static — PT-2)\n"
    });
}

fn try_fdt(addr: usize) -> Option<(usize, usize)> {
    if addr == 0 || addr < 0x8000_0000 || addr >= 0x9000_0000 {
        return None;
    }
    // SAFETY：候选地址在 QEMU RAM 窗口内；magic 不符立即返回。
    let hdr = unsafe { core::slice::from_raw_parts(addr as *const u8, FDT_HDR_LEN) };
    if be32(hdr, 0)? != FDT_MAGIC {
        return None;
    }
    let totalsize = be32(hdr, 4)? as usize;
    if totalsize < FDT_HDR_LEN || totalsize > 2 * 1024 * 1024 {
        return None;
    }
    let off_struct = be32(hdr, 8)? as usize;
    let off_strings = be32(hdr, 12)? as usize;
    if off_struct >= totalsize || off_strings >= totalsize {
        return None;
    }
    let blob = unsafe { core::slice::from_raw_parts(addr as *const u8, totalsize) };
    parse_memory_reg(blob, off_struct, off_strings)
}

fn parse_memory_reg(blob: &[u8], off_struct: usize, off_strings: usize) -> Option<(usize, usize)> {
    let mut i = off_struct;
    let mut addr_cells: u32 = 2;
    let mut size_cells: u32 = 2;
    let mut depth: u32 = 0;
    let mut in_memory = false;
    let mut mem_base: Option<usize> = None;
    let mut mem_size: Option<usize> = None;
    let mut steps = 0u32;
    while i + 4 <= blob.len() && steps < 4096 {
        steps += 1;
        let token = be32(blob, i)?;
        i += 4;
        match token {
            FDT_BEGIN_NODE => {
                let name = cstr_at(blob, i)?;
                in_memory = name == "memory" || name.starts_with("memory@");
                i = align4(i + name.len() + 1);
                depth = depth.saturating_add(1);
            }
            FDT_END_NODE => {
                in_memory = false;
                depth = depth.saturating_sub(1);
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
                if depth == 1 && pname == "#address-cells" && plen == 4 {
                    addr_cells = be32(data, 0).unwrap_or(2);
                }
                if depth == 1 && pname == "#size-cells" && plen == 4 {
                    size_cells = be32(data, 0).unwrap_or(2);
                }
                if in_memory && pname == "reg" {
                    if let Some((b, s)) = parse_reg(data, addr_cells, size_cells) {
                        mem_base = Some(b);
                        mem_size = Some(s);
                    }
                }
                i = align4(i + plen);
            }
            _ => return None,
        }
    }
    match (mem_base, mem_size) {
        (Some(b), Some(s)) if s >= 2 * 1024 * 1024 => Some((b, s)),
        _ => None,
    }
}

fn parse_reg(data: &[u8], addr_cells: u32, size_cells: u32) -> Option<(usize, usize)> {
    let ac = addr_cells as usize;
    let sc = size_cells as usize;
    let need = (ac + sc).saturating_mul(4);
    if need == 0 || data.len() < need {
        return None;
    }
    Some((read_cells(data, 0, ac)?, read_cells(data, ac * 4, sc)?))
}

fn read_cells(data: &[u8], off: usize, cells: usize) -> Option<usize> {
    if cells == 0 || cells > 2 {
        return None;
    }
    let mut v = 0usize;
    for c in 0..cells {
        v = v.checked_shl(32)?;
        v |= be32(data, off + c * 4)? as usize;
    }
    Some(v)
}

fn be32(buf: &[u8], off: usize) -> Option<u32> {
    let b = buf.get(off..off + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn cstr_at(buf: &[u8], off: usize) -> Option<&str> {
    if off >= buf.len() {
        return None;
    }
    let rest = &buf[off..];
    let n = rest.iter().position(|&c| c == 0)?;
    core::str::from_utf8(&rest[..n]).ok()
}

fn align4(x: usize) -> usize {
    (x + 3) & !3
}
