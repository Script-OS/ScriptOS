//! 从设备树（FDT）发现物理 RAM 范围。
//!
//! RustSBI 将 DTB 指针通过 `a1`（opaque）传入 HS 入口；若未命中则尝试常见固件放置点，
//! 解析失败时回退至默认 256MiB 窗口并如实记录来源。

use crate::klog::{boot_dec, boot_hex, boot_str};

const FDT_MAGIC: u32 = 0xd00d_feed;
const FDT_BEGIN_NODE: u32 = 1;
const FDT_END_NODE: u32 = 2;
const FDT_PROP: u32 = 3;
const FDT_NOP: u32 = 4;
const FDT_END: u32 = 9;
const FDT_HDR_LEN: usize = 40;
const FALLBACK_BASE: usize = 0x8000_0000;
const FALLBACK_SIZE: usize = 512 * 1024 * 1024;
const RUSTSBI_DTB_HINT: usize = 0x8007_0000;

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
    // SAFETY：启动期 init hart 写入一次，此后只读。
    unsafe { DISCOVERED }
}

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

fn try_fdt(addr: usize) -> Option<(usize, usize)> {
    if addr < 0x8000_0000 || addr >= 0xC000_0000 {
        return None;
    }
    // SAFETY：候选地址位于 QEMU virt RAM 窗口内；校验 FDT 魔数后再继续读取。
    let hdr = unsafe { core::slice::from_raw_parts(addr as *const u8, FDT_HDR_LEN) };
    if be32(hdr, 0)? != FDT_MAGIC {
        return None;
    }
    let totalsize = be32(hdr, 4)? as usize;
    if !(FDT_HDR_LEN..=2 * 1024 * 1024).contains(&totalsize) {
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
                in_memory = depth == 1 && (name == "memory" || name.starts_with("memory@"));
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
                    addr_cells = be32(data, 0)?;
                } else if depth == 1 && pname == "#size-cells" && plen == 4 {
                    size_cells = be32(data, 0)?;
                } else if in_memory && pname == "reg" {
                    let ac = addr_cells as usize;
                    let sc = size_cells as usize;
                    if (ac == 1 || ac == 2) && (sc == 1 || sc == 2) && plen >= (ac + sc) * 4 {
                        let b = read_cells(data, 0, ac)?;
                        let s = read_cells(data, ac * 4, sc)?;
                        if s > 0 {
                            mem_base = Some(b);
                            mem_size = Some(s);
                        }
                    }
                }
                i = align4(i + plen);
            }
            _ => return None,
        }
    }
    Some((mem_base?, mem_size?))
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
