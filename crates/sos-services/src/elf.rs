//! `elf` —— RISC-V 64 位 ELF (`ET_EXEC` / `ET_DYN` PIE) 装载规划与重定位器。
//!
//! 纯 `no_std` 无副作用解析层（可在宿主机直接运行完整单测，在目标机由 `service-pm` 调用）：
//! - 自动识别可执行文件格式（`\x7fELF` 原生 RISC-V ELF64 vs `\0asm` WebAssembly 模块）；
//! - 校验 `ELFCLASS64` + Little-Endian + `EM_RISCV(243)` + `ET_EXEC(2)`/`ET_DYN(3)`；
//! - 强制执行段级与 4KiB 页级 **W^X** 约束（拒绝 `PF_W | PF_X` 段及同页读写执行冲突）；
//! - 支持 PIE (`ET_DYN`) 任意基址装载与 `PT_DYNAMIC` 下 `R_RISCV_RELATIVE(3)` 动态重定位；
//! - 按 4KiB 物理页粒度物化段内容、零填充 `.bss` 尾部并内联写回重定位字。

use shared::{
    PAGE_PERM_R, PAGE_PERM_RW, PAGE_PERM_RX, USER_STACK_ELASTIC_MIN_VA, USER_STACK_GUARD_VA,
    USER_STACK_TOP_VA,
};

pub const ELF_MAGIC: [u8; 4] = [0x7F, b'E', b'L', b'F'];
pub const WASM_MAGIC: [u8; 4] = [0x00, b'a', b's', b'm'];

pub const PAGE_SIZE: usize = 4096;
pub const USER_VBASE: usize = 0x4000_0000;
pub const USER_VEND: usize = 0x8000_0000;

/// PIE (`ET_DYN`) 默认重定位基址（避开 `0x4001_F000` ARGV 页与 `0x402E_F000..0x4030_0000` 弹性栈与护栏区）。
pub const PIE_DEFAULT_BASE: usize = 0x4010_0000;
/// 4KiB 弹性用户栈底部永久未映射硬件 Guard Page 虚拟地址（`0x402E_F000`）。
pub const STACK_GUARD_VA: usize = USER_STACK_GUARD_VA;
/// 4KiB 弹性用户栈可按需向下扩容的最低页虚拟地址（`0x402F_0000`，共 16 页 = 64 KiB）。
pub const STACK_ELASTIC_MIN_VA: usize = USER_STACK_ELASTIC_MIN_VA;
/// 4KiB 弹性用户栈初始映射页数（2 × 4KiB = 8 KiB：`0x402F_E000..0x4030_0000`）。
pub const INITIAL_STACK_PAGES: usize = 2;
pub const STACK_PAGES: usize = INITIAL_STACK_PAGES;
pub const STACK_TOP_VA: usize = USER_STACK_TOP_VA;
pub const STACK_BOTTOM_VA: usize = STACK_TOP_VA - INITIAL_STACK_PAGES * PAGE_SIZE;

const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const EV_CURRENT: u8 = 1;
const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;
const EM_RISCV: u16 = 243;
const EHDR_SIZE: usize = 64;
const PHDR_MIN_SIZE: usize = 56;

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;

const PF_X: u32 = 1;
const PF_W: u32 = 2;
const PF_R: u32 = 4;

const DT_NULL: u64 = 0;
const DT_RELA: u64 = 7;
const DT_RELASZ: u64 = 8;
const DT_RELAENT: u64 = 9;
const RELA_ENT_SIZE: usize = 24;

const R_RISCV_NONE: u32 = 0;
const R_RISCV_RELATIVE: u32 = 3;

pub const MAX_LOAD_SEGS: usize = 8;
pub const MAX_MAPPED_PAGES: usize = 128;

/// 从 VFS 文件启动时识别的载荷格式。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BinaryFormat {
    Elf64,
    Wasm,
    ShellScript,
    Raw,
}

/// 原生与 WASM 魔数优先。脚本由解释器首行或文件名识别。
pub fn detect_format(path: &str, bytes: &[u8]) -> BinaryFormat {
    if bytes.starts_with(&ELF_MAGIC) {
        return BinaryFormat::Elf64;
    }
    if bytes.starts_with(&WASM_MAGIC) {
        return BinaryFormat::Wasm;
    }
    let script = if bytes.starts_with(b"#!") {
        bytes.strip_prefix(b"#!sos").is_some_and(|rest| {
            rest.is_empty() || rest.starts_with(b"\n") || rest.starts_with(b"\r\n")
        })
    } else {
        path.ends_with(".sos")
    };
    if script && !bytes.contains(&0) && core::str::from_utf8(bytes).is_ok() {
        return BinaryFormat::ShellScript;
    }
    BinaryFormat::Raw
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ElfError {
    BadMagic,
    UnsupportedHeader,
    Truncated,
    NoLoadSegments,
    TooManySegments,
    TooManyPages,
    AddressOutOfRange,
    WxViolation,
    MalformedDynamic,
    UnsupportedReloc(u32),
    RelocTargetNotWritable,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LoadSeg {
    pub file_off: usize,
    pub file_sz: usize,
    pub vaddr: usize,
    pub mem_sz: usize,
    pub perm: usize,
}

impl LoadSeg {
    const EMPTY: Self = Self {
        file_off: 0,
        file_sz: 0,
        vaddr: 0,
        mem_sz: 0,
        perm: 0,
    };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PageSpec {
    pub va: usize,
    pub perm: usize,
}

impl PageSpec {
    const EMPTY: Self = Self { va: 0, perm: 0 };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ElfPlan {
    pub is_pie: bool,
    pub load_bias: usize,
    pub entry_va: usize,
    segs: [LoadSeg; MAX_LOAD_SEGS],
    seg_count: usize,
    pages: [PageSpec; MAX_MAPPED_PAGES],
    page_count: usize,
    rela_file_off: usize,
    rela_count: usize,
}

impl ElfPlan {
    /// 解析 RISC-V 64 位 `ET_EXEC` 或 `ET_DYN` (PIE) 镜像并生成 4KiB W^X 页映射计划。
    pub fn parse(bytes: &[u8], pie_base: usize) -> Result<Self, ElfError> {
        if bytes.len() < EHDR_SIZE {
            return Err(ElfError::Truncated);
        }
        if bytes[0..4] != ELF_MAGIC {
            return Err(ElfError::BadMagic);
        }
        if bytes[4] != ELFCLASS64
            || bytes[5] != ELFDATA2LSB
            || bytes[6] != EV_CURRENT
            || pie_base % PAGE_SIZE != 0
        {
            return Err(ElfError::UnsupportedHeader);
        }

        let e_type = read_u16(bytes, 16);
        let e_machine = read_u16(bytes, 18);
        if e_machine != EM_RISCV || (e_type != ET_EXEC && e_type != ET_DYN) {
            return Err(ElfError::UnsupportedHeader);
        }

        let e_entry = read_u64(bytes, 24) as usize;
        let e_phoff = read_u64(bytes, 32) as usize;
        let e_phentsize = read_u16(bytes, 54) as usize;
        let e_phnum = read_u16(bytes, 56) as usize;

        if e_phnum == 0 || e_phentsize < PHDR_MIN_SIZE {
            return Err(ElfError::NoLoadSegments);
        }
        let ph_table_end = e_phoff
            .checked_add(e_phnum.checked_mul(e_phentsize).ok_or(ElfError::Truncated)?)
            .ok_or(ElfError::Truncated)?;
        if ph_table_end > bytes.len() {
            return Err(ElfError::Truncated);
        }

        let mut raw_segs = [LoadSeg::EMPTY; MAX_LOAD_SEGS];
        let mut seg_count = 0usize;
        let mut min_vaddr = usize::MAX;
        let mut dyn_off_sz: Option<(usize, usize)> = None;

        for i in 0..e_phnum {
            let off = e_phoff + i * e_phentsize;
            let p_type = read_u32(bytes, off);
            let p_flags = read_u32(bytes, off + 4);
            let p_offset = read_u64(bytes, off + 8) as usize;
            let p_vaddr = read_u64(bytes, off + 16) as usize;
            let p_filesz = read_u64(bytes, off + 32) as usize;
            let p_memsz = read_u64(bytes, off + 40) as usize;

            if p_type == PT_DYNAMIC {
                let end = p_offset.checked_add(p_filesz).ok_or(ElfError::Truncated)?;
                if end > bytes.len() {
                    return Err(ElfError::Truncated);
                }
                dyn_off_sz = Some((p_offset, p_filesz));
                continue;
            }
            if p_type != PT_LOAD || p_memsz == 0 {
                continue;
            }
            if p_filesz > p_memsz {
                return Err(ElfError::UnsupportedHeader);
            }
            let file_end = p_offset.checked_add(p_filesz).ok_or(ElfError::Truncated)?;
            if file_end > bytes.len() {
                return Err(ElfError::Truncated);
            }
            if (p_offset & (PAGE_SIZE - 1)) != (p_vaddr & (PAGE_SIZE - 1)) {
                return Err(ElfError::UnsupportedHeader);
            }

            let w = (p_flags & PF_W) != 0;
            let x = (p_flags & PF_X) != 0;
            let r = (p_flags & PF_R) != 0;
            if w && x {
                return Err(ElfError::WxViolation);
            }
            if !r && !x && !w {
                return Err(ElfError::UnsupportedHeader);
            }
            let perm = if x {
                PAGE_PERM_RX
            } else if w {
                PAGE_PERM_RW
            } else {
                PAGE_PERM_R
            };

            if seg_count >= MAX_LOAD_SEGS {
                return Err(ElfError::TooManySegments);
            }
            if p_vaddr < min_vaddr {
                min_vaddr = p_vaddr;
            }
            raw_segs[seg_count] = LoadSeg {
                file_off: p_offset,
                file_sz: p_filesz,
                vaddr: p_vaddr,
                mem_sz: p_memsz,
                perm,
            };
            seg_count += 1;
        }

        if seg_count == 0 {
            return Err(ElfError::NoLoadSegments);
        }

        let is_pie = e_type == ET_DYN;
        let load_bias = if is_pie {
            let base_page = min_vaddr & !(PAGE_SIZE - 1);
            pie_base.checked_sub(base_page).ok_or(ElfError::AddressOutOfRange)?
        } else {
            0
        };

        let entry_va = e_entry
            .checked_add(load_bias)
            .ok_or(ElfError::AddressOutOfRange)?;
        if (entry_va & 1) != 0 || !(USER_VBASE..USER_VEND).contains(&entry_va) {
            return Err(ElfError::AddressOutOfRange);
        }

        let mut pages = [PageSpec::EMPTY; MAX_MAPPED_PAGES];
        let mut page_count = 0usize;
        let mut entry_executable = false;

        for seg in raw_segs.iter_mut().take(seg_count) {
            let relocated_vaddr = seg
                .vaddr
                .checked_add(load_bias)
                .ok_or(ElfError::AddressOutOfRange)?;
            let seg_end = relocated_vaddr
                .checked_add(seg.mem_sz)
                .ok_or(ElfError::AddressOutOfRange)?;
            if relocated_vaddr < USER_VBASE || seg_end > USER_VEND {
                return Err(ElfError::AddressOutOfRange);
            }
            if seg.perm == PAGE_PERM_RX && (relocated_vaddr..seg_end).contains(&entry_va) {
                entry_executable = true;
            }

            let first_page = relocated_vaddr & !(PAGE_SIZE - 1);
            let last_page_excl = (seg_end + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);
            let mut pva = first_page;
            while pva < last_page_excl {
                insert_or_merge_page(&mut pages, &mut page_count, pva, seg.perm)?;
                pva += PAGE_SIZE;
            }
            seg.vaddr = relocated_vaddr;
        }

        if !entry_executable {
            return Err(ElfError::AddressOutOfRange);
        }

        let mut plan = Self {
            is_pie,
            load_bias,
            entry_va,
            segs: raw_segs,
            seg_count,
            pages,
            page_count,
            rela_file_off: 0,
            rela_count: 0,
        };

        if let Some((dyn_off, dyn_sz)) = dyn_off_sz {
            plan.parse_and_validate_dynamic(bytes, dyn_off, dyn_sz)?;
        }

        Ok(plan)
    }

    pub fn pages(&self) -> &[PageSpec] {
        &self.pages[..self.page_count]
    }

    pub fn segments(&self) -> &[LoadSeg] {
        &self.segs[..self.seg_count]
    }

    pub fn rela_count(&self) -> usize {
        self.rela_count
    }

    /// 物化单个 4KiB 虚拟页：清零基底（含 `.bss` 尾）、复制覆盖段内容并内联应用 PIE 重定位。
    pub fn fill_page(
        &self,
        bytes: &[u8],
        page_va: usize,
        out_page: &mut [u8; PAGE_SIZE],
    ) -> Result<(), ElfError> {
        out_page.fill(0);
        let page_end = page_va + PAGE_SIZE;

        for seg in self.segments() {
            let file_vend = seg.vaddr + seg.file_sz;
            let copy_start = seg.vaddr.max(page_va);
            let copy_end = file_vend.min(page_end);
            if copy_start < copy_end {
                let dst_off = copy_start - page_va;
                let src_off = seg.file_off + (copy_start - seg.vaddr);
                let len = copy_end - copy_start;
                out_page[dst_off..dst_off + len].copy_from_slice(&bytes[src_off..src_off + len]);
            }
        }

        for i in 0..self.rela_count {
            let roff = self.rela_file_off + i * RELA_ENT_SIZE;
            let r_offset = read_u64(bytes, roff) as usize;
            let r_info = read_u64(bytes, roff + 8);
            let r_addend = read_i64(bytes, roff + 16);
            let r_type = (r_info & 0xFFFF_FFFF) as u32;
            if r_type == R_RISCV_NONE {
                continue;
            }
            if r_type != R_RISCV_RELATIVE {
                return Err(ElfError::UnsupportedReloc(r_type));
            }
            let target_va = r_offset.wrapping_add(self.load_bias);
            if target_va + 8 <= page_va || target_va >= page_end {
                continue;
            }
            let relocated_val = (self.load_bias as i64).wrapping_add(r_addend) as u64;
            let val_bytes = relocated_val.to_le_bytes();
            for (k, &b) in val_bytes.iter().enumerate() {
                let addr = target_va + k;
                if addr >= page_va && addr < page_end {
                    out_page[addr - page_va] = b;
                }
            }
        }

        Ok(())
    }

    fn parse_and_validate_dynamic(
        &mut self,
        bytes: &[u8],
        dyn_off: usize,
        dyn_sz: usize,
    ) -> Result<(), ElfError> {
        let mut dt_rela: Option<usize> = None;
        let mut dt_relasz: usize = 0;
        let mut dt_relaent: usize = RELA_ENT_SIZE;

        let mut pos = dyn_off;
        while pos + 16 <= dyn_off + dyn_sz {
            let tag = read_u64(bytes, pos);
            let val = read_u64(bytes, pos + 8);
            if tag == DT_NULL {
                break;
            }
            match tag {
                DT_RELA => dt_rela = Some(val as usize),
                DT_RELASZ => dt_relasz = val as usize,
                DT_RELAENT => dt_relaent = val as usize,
                _ => {}
            }
            pos += 16;
        }

        let Some(raw_rela_vaddr) = dt_rela else {
            return Ok(());
        };
        if dt_relasz == 0 {
            return Ok(());
        }
        if dt_relaent != RELA_ENT_SIZE || dt_relasz % RELA_ENT_SIZE != 0 {
            return Err(ElfError::MalformedDynamic);
        }

        let relocated_rela_va = raw_rela_vaddr
            .checked_add(self.load_bias)
            .ok_or(ElfError::MalformedDynamic)?;
        let rela_file_off = self
            .vaddr_to_file_off(relocated_rela_va, dt_relasz)
            .ok_or(ElfError::MalformedDynamic)?;
        if rela_file_off
            .checked_add(dt_relasz)
            .map_or(true, |end| end > bytes.len())
        {
            return Err(ElfError::Truncated);
        }

        let count = dt_relasz / RELA_ENT_SIZE;
        for i in 0..count {
            let roff = rela_file_off + i * RELA_ENT_SIZE;
            let r_offset = read_u64(bytes, roff) as usize;
            let r_info = read_u64(bytes, roff + 8);
            let r_type = (r_info & 0xFFFF_FFFF) as u32;
            let r_sym = (r_info >> 32) as u32;
            match r_type {
                R_RISCV_NONE => {}
                R_RISCV_RELATIVE => {
                    if r_sym != 0 {
                        return Err(ElfError::UnsupportedReloc(r_type));
                    }
                    let target_va = r_offset
                        .checked_add(self.load_bias)
                        .ok_or(ElfError::AddressOutOfRange)?;
                    if !self.is_writable_span(target_va, 8) {
                        return Err(ElfError::RelocTargetNotWritable);
                    }
                }
                other => return Err(ElfError::UnsupportedReloc(other)),
            }
        }

        self.rela_file_off = rela_file_off;
        self.rela_count = count;
        Ok(())
    }

    fn vaddr_to_file_off(&self, va: usize, len: usize) -> Option<usize> {
        let end = va.checked_add(len)?;
        for seg in self.segments() {
            let seg_fend = seg.vaddr.checked_add(seg.file_sz)?;
            if va >= seg.vaddr && end <= seg_fend {
                return Some(seg.file_off + (va - seg.vaddr));
            }
        }
        None
    }

    fn is_writable_span(&self, va: usize, len: usize) -> bool {
        if len == 0 {
            return true;
        }
        let Some(end) = va.checked_add(len) else {
            return false;
        };
        let mut pva = va & !(PAGE_SIZE - 1);
        let end_page = (end + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);
        while pva < end_page {
            let ok = self
                .pages()
                .iter()
                .any(|p| p.va == pva && p.perm == PAGE_PERM_RW);
            if !ok {
                return false;
            }
            pva += PAGE_SIZE;
        }
        true
    }
}

fn insert_or_merge_page(
    pages: &mut [PageSpec; MAX_MAPPED_PAGES],
    count: &mut usize,
    va: usize,
    perm: usize,
) -> Result<(), ElfError> {
    for p in pages.iter_mut().take(*count) {
        if p.va == va {
            let combined = p.perm | perm;
            if (combined & 0b010) != 0 && (combined & 0b100) != 0 {
                return Err(ElfError::WxViolation);
            }
            p.perm = combined;
            return Ok(());
        }
    }
    if *count >= MAX_MAPPED_PAGES {
        return Err(ElfError::TooManyPages);
    }
    // 保持按 VA 升序插入，便于确定性映射与调试。
    let pos = pages[..*count]
        .iter()
        .position(|p| p.va > va)
        .unwrap_or(*count);
    for i in (pos..*count).rev() {
        pages[i + 1] = pages[i];
    }
    pages[pos] = PageSpec { va, perm };
    *count += 1;
    Ok(())
}

#[inline]
fn read_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

#[inline]
fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

#[inline]
fn read_u64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ])
}

#[inline]
fn read_i64(b: &[u8], off: usize) -> i64 {
    read_u64(b, off) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_ehdr(buf: &mut [u8], e_type: u16, e_entry: u64, phoff: u64, phnum: u16) {
        buf[0..4].copy_from_slice(&ELF_MAGIC);
        buf[4] = ELFCLASS64;
        buf[5] = ELFDATA2LSB;
        buf[6] = EV_CURRENT;
        buf[16..18].copy_from_slice(&e_type.to_le_bytes());
        buf[18..20].copy_from_slice(&EM_RISCV.to_le_bytes());
        buf[20..24].copy_from_slice(&1u32.to_le_bytes());
        buf[24..32].copy_from_slice(&e_entry.to_le_bytes());
        buf[32..40].copy_from_slice(&phoff.to_le_bytes());
        buf[52..54].copy_from_slice(&(EHDR_SIZE as u16).to_le_bytes());
        buf[54..56].copy_from_slice(&56u16.to_le_bytes());
        buf[56..58].copy_from_slice(&phnum.to_le_bytes());
    }

    #[allow(clippy::too_many_arguments)]
    fn put_phdr(
        buf: &mut [u8],
        idx: usize,
        p_type: u32,
        p_flags: u32,
        p_offset: u64,
        p_vaddr: u64,
        p_filesz: u64,
        p_memsz: u64,
    ) {
        let off = 64 + idx * 56;
        buf[off..off + 4].copy_from_slice(&p_type.to_le_bytes());
        buf[off + 4..off + 8].copy_from_slice(&p_flags.to_le_bytes());
        buf[off + 8..off + 16].copy_from_slice(&p_offset.to_le_bytes());
        buf[off + 16..off + 24].copy_from_slice(&p_vaddr.to_le_bytes());
        buf[off + 24..off + 32].copy_from_slice(&p_vaddr.to_le_bytes());
        buf[off + 32..off + 40].copy_from_slice(&p_filesz.to_le_bytes());
        buf[off + 40..off + 48].copy_from_slice(&p_memsz.to_le_bytes());
        buf[off + 48..off + 56].copy_from_slice(&(PAGE_SIZE as u64).to_le_bytes());
    }

    #[test]
    fn detect_format_identifies_elf_wasm_and_raw() {
        assert_eq!(detect_format("tool.sos", b"\x7fELF\x02\x01"), BinaryFormat::Elf64);
        assert_eq!(detect_format("tool.sos", b"\0asm\x01\x00\x00\x00"), BinaryFormat::Wasm);
        assert_eq!(detect_format("tool", b"\x13\x05\x00\x00"), BinaryFormat::Raw);
    }

    #[test]
    fn script_format_requires_text_and_an_exact_interpreter_or_suffix() {
        for file in [b"#!sos".as_slice(), b"#!sos\necho ok", b"#!sos\r\necho ok"] {
            assert_eq!(detect_format("tool", file), BinaryFormat::ShellScript);
        }
        for file in [b"".as_slice(), b"ls", "echo 你好".as_bytes()] {
            assert_eq!(detect_format("tool.sos", file), BinaryFormat::ShellScript);
            assert_eq!(detect_format("tool", file), BinaryFormat::Raw);
        }
        for file in [
            b"#!sh\n".as_slice(), b"#!sosX", b"#!sos x", b"#!sos\r", b"#!sos\n\0", b"#!sos\n\xff",
        ] {
            assert_eq!(detect_format("tool.sos", file), BinaryFormat::Raw);
        }
    }

    #[test]
    fn pie_elf_relocates_segments_and_applies_riscv_relative() {
        let mut img = [0u8; 0x3000];
        // Layout in file:
        // - ph[0]: PT_LOAD R  at vaddr 0x0000 (contains ehdr/phdrs + .rela.dyn at 0x200)
        // - ph[1]: PT_LOAD RX at vaddr 0x1100 (file off 0x1100, entry 0x1100)
        // - ph[2]: PT_LOAD RW at vaddr 0x2200 (file off 0x2200, .dynamic + pointer slot at 0x2240 + .bss)
        // - ph[3]: PT_DYNAMIC at file off 0x2200, size 0x40
        put_ehdr(&mut img, ET_DYN, 0x1100, 64, 4);
        put_phdr(&mut img, 0, PT_LOAD, PF_R, 0x0, 0x0, 0x300, 0x300);
        put_phdr(&mut img, 1, PT_LOAD, PF_R | PF_X, 0x1100, 0x1100, 8, 8);
        put_phdr(&mut img, 2, PT_LOAD, PF_R | PF_W, 0x2200, 0x2200, 0x50, 0x100);
        put_phdr(&mut img, 3, PT_DYNAMIC, PF_R | PF_W, 0x2200, 0x2200, 0x40, 0x40);

        // Code bytes at 0x1100: `li a7, 8; ecall`
        img[0x1100..0x1108].copy_from_slice(&[0x93, 0x08, 0x80, 0x00, 0x73, 0x00, 0x00, 0x00]);
        // Greeting in R segment at 0x0280
        img[0x0280..0x0285].copy_from_slice(b"SOS!\0");

        // .rela.dyn at 0x0200: 1 R_RISCV_RELATIVE targeting 0x2240 with addend 0x0280
        img[0x0200..0x0208].copy_from_slice(&0x2240u64.to_le_bytes());
        img[0x0208..0x0210].copy_from_slice(&(R_RISCV_RELATIVE as u64).to_le_bytes());
        img[0x0210..0x0218].copy_from_slice(&0x0280i64.to_le_bytes());

        // .dynamic at 0x2200: DT_RELA=0x200, DT_RELASZ=24, DT_RELAENT=24, DT_NULL
        img[0x2200..0x2208].copy_from_slice(&DT_RELA.to_le_bytes());
        img[0x2208..0x2210].copy_from_slice(&0x0200u64.to_le_bytes());
        img[0x2210..0x2218].copy_from_slice(&DT_RELASZ.to_le_bytes());
        img[0x2218..0x2220].copy_from_slice(&24u64.to_le_bytes());
        img[0x2220..0x2228].copy_from_slice(&DT_RELAENT.to_le_bytes());
        img[0x2228..0x2230].copy_from_slice(&24u64.to_le_bytes());

        let plan = ElfPlan::parse(&img, PIE_DEFAULT_BASE).expect("valid PIE ELF");
        assert!(plan.is_pie);
        assert_eq!(plan.load_bias, PIE_DEFAULT_BASE);
        assert_eq!(plan.entry_va, PIE_DEFAULT_BASE + 0x1100);
        assert_eq!(plan.rela_count(), 1);
        assert_eq!(
            plan.pages(),
            &[
                PageSpec {
                    va: PIE_DEFAULT_BASE,
                    perm: PAGE_PERM_R
                },
                PageSpec {
                    va: PIE_DEFAULT_BASE + 0x1000,
                    perm: PAGE_PERM_RX
                },
                PageSpec {
                    va: PIE_DEFAULT_BASE + 0x2000,
                    perm: PAGE_PERM_RW
                },
            ]
        );

        let mut code_page = [0xAAu8; PAGE_SIZE];
        plan.fill_page(&img, PIE_DEFAULT_BASE + 0x1000, &mut code_page)
            .unwrap();
        assert_eq!(&code_page[0x100..0x108], &img[0x1100..0x1108]);
        assert_eq!(code_page[0], 0);

        let mut data_page = [0xFFu8; PAGE_SIZE];
        plan.fill_page(&img, PIE_DEFAULT_BASE + 0x2000, &mut data_page)
            .unwrap();
        let relocated_ptr = u64::from_le_bytes(data_page[0x240..0x248].try_into().unwrap());
        assert_eq!(relocated_ptr, (PIE_DEFAULT_BASE + 0x0280) as u64);
        // .bss tail [0x250..0x300) must be zeroed
        assert!(data_page[0x250..0x300].iter().all(|&b| b == 0));
    }

    #[test]
    fn rejects_rwx_segment_and_same_page_wx_overlap() {
        let mut rwx = [0u8; 0x2000];
        put_ehdr(&mut rwx, ET_EXEC, 0x4000_1000, 64, 1);
        put_phdr(
            &mut rwx,
            0,
            PT_LOAD,
            PF_R | PF_W | PF_X,
            0x1000,
            0x4000_1000,
            16,
            16,
        );
        assert_eq!(
            ElfPlan::parse(&rwx, PIE_DEFAULT_BASE),
            Err(ElfError::WxViolation)
        );

        let mut overlap = [0u8; 0x2000];
        put_ehdr(&mut overlap, ET_EXEC, 0x4000_1000, 64, 2);
        put_phdr(&mut overlap, 0, PT_LOAD, PF_R | PF_X, 0x1000, 0x4000_1000, 16, 16);
        put_phdr(&mut overlap, 1, PT_LOAD, PF_R | PF_W, 0x1100, 0x4000_1100, 16, 16);
        assert_eq!(
            ElfPlan::parse(&overlap, PIE_DEFAULT_BASE),
            Err(ElfError::WxViolation)
        );
    }
}
