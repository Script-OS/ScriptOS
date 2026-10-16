//! Host-side load geometry and eager relocation recipe, without runtime authority.
//!
//! A recipe is NOT a NativeLoadPlan: it lacks an AssemblyRevision, package/ABI
//! admission, complete provider closure and MM installation/sealing. Materializing
//! bytes does not map or execute them. TLS/RELR/constructors remain unsupported.
use super::native_dynamic::DynamicSymbols;
use alloc::{vec, vec::Vec};
use object::read::elf::{FileHeader, ProgramHeader};
use object::{elf, LittleEndian};

const LE: LittleEndian = LittleEndian;
const PAGE: u64 = 4096;
pub const MAX_RELOCATIONS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Elf,
    Dynamic,
    Segment,
    Overlap,
    Entry,
    Stack,
    Relro,
    Unsupported,
    Relocation,
    Symbol,
    Binding,
    Address,
    OutputTooSmall,
    Allocation,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadSegment {
    pub address: u64,
    pub file_offset: u64,
    pub file_bytes: u64,
    pub memory_bytes: u64,
    pub alignment: u64,
    pub flags: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Relocation {
    pub offset: u64,
    pub kind: u32,
    pub symbol: u32,
    pub addend: i64,
}

pub struct NativeLoadRecipe<'a> {
    raw: &'a [u8],
    symbols: DynamicSymbols<'a>,
    segments: Vec<LoadSegment>,
    relro: (u64, u64), // Final read-only page envelope, end exclusive.
    relocations: Vec<Relocation>,
    image_bytes: u64,
    entry: Option<u64>,
}

impl<'a> NativeLoadRecipe<'a> {
    pub fn segments(&self) -> &[LoadSegment] {
        &self.segments
    }
    pub fn relocations(&self) -> &[Relocation] {
        &self.relocations
    }
    pub const fn image_bytes(&self) -> u64 {
        self.image_bytes
    }
    pub const fn entry(&self) -> Option<u64> {
        self.entry
    }
    pub const fn relro_pages(&self) -> (u64, u64) {
        self.relro
    }
    pub fn symbols(&self) -> &DynamicSymbols<'a> {
        &self.symbols
    }

    /// Validate the complete declared export set against this ELF's actual
    /// definitions. This does not prove its calling/ownership protocol behavior.
    pub fn check_export_contract(
        &self,
        contract: &shared::content_abi_contract::ContentAbiContract<'_>,
    ) -> Result<(), Error> {
        if contract.kind() != shared::package_requirements::RecordKind::RuntimeCode {
            return Err(Error::Binding);
        }
        for declared in contract.symbols() {
            let actual = self
                .symbols
                .exports()
                .iter()
                .find(|s| s.name == declared.name && s.version == declared.version)
                .ok_or(Error::Binding)?;
            if actual.kind != declared.kind
                || (actual.kind != elf::STT_FUNC && actual.size != declared.size)
                || actual.value % declared.alignment as u64 != 0
                || !self
                    .segments
                    .iter()
                    .any(|s| s.alignment >= declared.alignment as u64)
            {
                return Err(Error::Binding);
            }
            self.definition(actual.value, actual.size, actual.kind, 0)?;
        }
        Ok(())
    }

    /// Requested permissions AFTER private eager writes and write revocation.
    /// Returning flags is not evidence that MM has installed or sealed them.
    pub fn final_page_flags(&self, page: u64) -> Option<u32> {
        if page % PAGE != 0 {
            return None;
        }
        let segment = self
            .segments
            .iter()
            .find(|s| page >= down(s.address) && page < up(s.address + s.memory_bytes).unwrap())?;
        Some(if page >= self.relro.0 && page < self.relro.1 {
            elf::PF_R
        } else {
            segment.flags
        })
    }

    pub fn parse(raw: &'a [u8]) -> Result<Self, Error> {
        let header = super::native_elf::rv64_header(raw).map_err(|_| Error::Elf)?;
        let phs = header.program_headers(LE, raw).map_err(|_| Error::Elf)?;
        let symbols = DynamicSymbols::parse(raw).map_err(|error| match error {
            super::native_dynamic::Error::Allocation => Error::Allocation,
            _ => Error::Dynamic,
        })?;
        check_tags(&symbols)?;
        let pie = symbols.tag(elf::DT_FLAGS_1).unwrap_or(0) & elf::DF_1_PIE as u64 != 0;
        let mut segments: Vec<LoadSegment> = Vec::new();
        let mut relro = None;
        let mut stack = false;
        let mut image_bytes = 0;
        for ph in phs {
            match ph.p_type(LE) {
                elf::PT_LOAD => {
                    let s = LoadSegment {
                        address: ph.p_vaddr(LE),
                        file_offset: ph.p_offset(LE),
                        file_bytes: ph.p_filesz(LE),
                        memory_bytes: ph.p_memsz(LE),
                        alignment: ph.p_align(LE),
                        flags: ph.p_flags(LE),
                    };
                    if s.memory_bytes == 0
                        || s.file_bytes > s.memory_bytes
                        || !matches!(s.flags, elf::PF_R | 5 | 6)
                        || s.alignment < PAGE
                        || !s.alignment.is_power_of_two()
                        || s.address % s.alignment != s.file_offset % s.alignment
                        || s.file_offset
                            .checked_add(s.file_bytes)
                            .ok_or(Error::Address)?
                            > raw.len() as u64
                    {
                        return Err(Error::Segment);
                    }
                    let end = up(s
                        .address
                        .checked_add(s.memory_bytes)
                        .ok_or(Error::Address)?)?;
                    if segments.is_empty() {
                        if down(s.address) != 0 {
                            return Err(Error::Segment);
                        }
                    } else if down(s.address) < image_bytes {
                        return Err(Error::Overlap);
                    }
                    image_bytes = end;
                    segments.try_reserve(1).map_err(|_| Error::Allocation)?;
                    segments.push(s);
                }
                elf::PT_GNU_RELRO => {
                    if relro.is_some()
                        || ph.p_flags(LE) != elf::PF_R
                        || ph.p_memsz(LE) == 0
                        || ph.p_filesz(LE) > ph.p_memsz(LE)
                    {
                        return Err(Error::Relro);
                    }
                    relro = Some((
                        ph.p_vaddr(LE),
                        ph.p_memsz(LE),
                        ph.p_offset(LE),
                        ph.p_filesz(LE),
                    ));
                }
                elf::PT_GNU_STACK => {
                    if stack
                        || ph.p_flags(LE) != (elf::PF_R | elf::PF_W)
                        || ph.p_filesz(LE) != 0
                        || ph.p_memsz(LE) != 0
                    {
                        return Err(Error::Stack);
                    }
                    stack = true;
                }
                elf::PT_NULL | elf::PT_DYNAMIC | elf::PT_PHDR | elf::PT_NOTE | 0x7000_0003 => {}
                // TLS and EH/constructor runtime semantics are separate gates.
                _ => return Err(Error::Unsupported),
            }
        }
        if segments.is_empty() || !stack {
            return Err(Error::Stack);
        }
        let (start, size, offset, filesz) = relro.ok_or(Error::Relro)?;
        let end = start.checked_add(size).ok_or(Error::Address)?;
        let containing = segments
            .iter()
            .find(|s| s.address == start && s.flags == 6 && end <= s.address + s.memory_bytes)
            .ok_or(Error::Relro)?;
        if end % PAGE != 0 || offset != containing.file_offset || filesz > containing.file_bytes {
            return Err(Error::Relro);
        }
        let mut recipe = Self {
            raw,
            symbols,
            segments,
            relro: (down(start), end),
            relocations: Vec::new(),
            image_bytes,
            entry: None,
        };
        let entry = header.e_entry(LE);
        if pie {
            recipe.function_range(entry, 0)?;
            recipe.entry = Some(entry);
        } else if entry != 0 {
            return Err(Error::Entry);
        }

        let rela = recipe.rela_table(elf::DT_RELA, elf::DT_RELASZ)?;
        let plt = recipe.rela_table(elf::DT_JMPREL, elf::DT_PLTRELSZ)?;
        match recipe.symbols.tag(elf::DT_RELAENT) {
            Some(24) => {}
            None if rela.is_none() => {}
            _ => return Err(Error::Relocation),
        }
        if plt.is_some() != recipe.symbols.tag(elf::DT_PLTREL).is_some()
            || recipe
                .symbols
                .tag(elf::DT_PLTREL)
                .is_some_and(|x| x != elf::DT_RELA as u64)
        {
            return Err(Error::Relocation);
        }
        if let (Some((a, n)), Some((b, m))) = (rela, plt) {
            if a < b + m as u64 * 24 && b < a + n as u64 * 24 {
                return Err(Error::Relocation);
            }
        }
        let relative_count = recipe.symbols.tag(elf::DT_RELACOUNT).unwrap_or(0);
        if relative_count > rela.map_or(0, |(_, n)| n as u64) {
            return Err(Error::Relocation);
        }
        let plt_count = plt.map_or(0, |(_, n)| n);
        let got = recipe.symbols.tag(elf::DT_PLTGOT);
        if plt_count != 0 {
            let got = got.ok_or(Error::Relocation)?;
            recipe.writable(got, 16 + plt_count as u64 * 8)?;
            if got % 8 != 0
                || got < recipe.relro.0
                || got + 16 + plt_count as u64 * 8 > recipe.relro.1
            {
                return Err(Error::Relro);
            }
        }
        for (table, is_plt) in [(rela, false), (plt, true)] {
            let Some((address, count)) = table else {
                continue;
            };
            if recipe.relocations.len() + count > MAX_RELOCATIONS {
                return Err(Error::Relocation);
            }
            let bytes = recipe
                .symbols
                .bytes_at(address, count * 24)
                .map_err(|_| Error::Relocation)?;
            for (index, b) in bytes.chunks_exact(24).enumerate() {
                let info = r64(b, 8);
                let r = Relocation {
                    offset: r64(b, 0),
                    kind: info as u32,
                    symbol: (info >> 32) as u32,
                    addend: r64(b, 16) as i64,
                };
                if r.offset % 8 != 0 {
                    return Err(Error::Relocation);
                }
                recipe.writable(r.offset, 8)?;
                if is_plt {
                    let got = got.unwrap();
                    if r.kind != elf::R_RISCV_JUMP_SLOT
                        || r.addend != 0
                        || r.offset < got + 16
                        || r.offset >= got + 16 + plt_count as u64 * 8
                    {
                        return Err(Error::Relocation);
                    }
                } else if !matches!(r.kind, elf::R_RISCV_64 | elf::R_RISCV_RELATIVE)
                    || (index < relative_count as usize && r.kind != elf::R_RISCV_RELATIVE)
                {
                    return Err(Error::Unsupported);
                }
                if r.kind == elf::R_RISCV_RELATIVE {
                    if r.symbol != 0 || r.addend < 0 || !recipe.own_pointer(r.addend as u64) {
                        return Err(Error::Relocation);
                    }
                } else {
                    recipe.check_symbol(r)?;
                }
                recipe
                    .relocations
                    .try_reserve(1)
                    .map_err(|_| Error::Allocation)?;
                recipe.relocations.push(r);
            }
        }
        // Duplicate offsets are invalid, so an in-place unstable sort preserves the accepted
        // order and rejection semantics without allocating another relocation table.
        recipe.relocations.sort_unstable_by_key(|r| r.offset);
        if recipe
            .relocations
            .windows(2)
            .any(|w| w[0].offset == w[1].offset)
        {
            return Err(Error::Relocation);
        }
        Ok(recipe)
    }

    fn rela_table(&self, address: u32, size: u32) -> Result<Option<(u64, usize)>, Error> {
        match (self.symbols.tag(address), self.symbols.tag(size)) {
            (None, None) => Ok(None),
            (Some(a), Some(n)) if n > 0 && n % 24 == 0 && n / 24 <= MAX_RELOCATIONS as u64 => {
                self.symbols
                    .bytes_at(a, n as usize)
                    .map_err(|_| Error::Relocation)?;
                Ok(Some((a, n as usize / 24)))
            }
            _ => Err(Error::Relocation),
        }
    }
    fn writable(&self, address: u64, size: u64) -> Result<(), Error> {
        let end = address.checked_add(size).ok_or(Error::Address)?;
        if self
            .segments
            .iter()
            .any(|s| s.flags == 6 && address >= s.address && end <= s.address + s.memory_bytes)
        {
            Ok(())
        } else {
            Err(Error::Relocation)
        }
    }
    fn own_pointer(&self, address: u64) -> bool {
        self.segments
            .iter()
            .any(|s| address >= s.address && address <= s.address + s.memory_bytes)
    }
    fn function_range(&self, address: u64, size: u64) -> Result<(), Error> {
        let end = address.checked_add(size.max(2)).ok_or(Error::Address)?;
        if address % 2 == 0
            && self
                .segments
                .iter()
                .any(|s| s.flags == 5 && address >= s.address && end <= s.address + s.file_bytes)
        {
            Ok(())
        } else {
            Err(Error::Symbol)
        }
    }
    fn definition(&self, value: u64, size: u64, kind: u8, addend: i64) -> Result<u64, Error> {
        if kind == elf::STT_FUNC {
            if addend != 0 {
                return Err(Error::Relocation);
            }
            self.function_range(value, size)?;
            Ok(value)
        } else if kind == elf::STT_OBJECT {
            let end = value.checked_add(size).ok_or(Error::Address)?;
            if size == 0
                || addend < 0
                || addend as u64 > size
                || !self
                    .segments
                    .iter()
                    .any(|s| value >= s.address && end <= s.address + s.memory_bytes)
            {
                return Err(Error::Symbol);
            }
            Ok(value + addend as u64)
        } else {
            Err(Error::Unsupported)
        }
    }
    fn check_symbol(&self, r: Relocation) -> Result<(), Error> {
        if r.symbol == 0 {
            return Err(Error::Symbol);
        }
        let s = self.symbols.symbol(r.symbol).ok_or(Error::Symbol)?;
        let kind = s[4] & 15;
        if r.kind == elf::R_RISCV_JUMP_SLOT && kind != elf::STT_FUNC {
            return Err(Error::Symbol);
        }
        if r16(s, 6) == elf::SHN_UNDEF {
            let imported = self
                .symbols
                .imports()
                .iter()
                .find(|i| i.dynsym_index == r.symbol)
                .ok_or(Error::Symbol)?;
            if imported.kind == elf::STT_FUNC && r.addend != 0 {
                return Err(Error::Relocation);
            }
            if imported.kind == elf::STT_TLS {
                return Err(Error::Unsupported);
            }
            if imported.kind == elf::STT_OBJECT && (r.addend < 0 || r.addend as u64 > imported.size)
            {
                return Err(Error::Relocation);
            }
        } else {
            if r16(s, 6) >= elf::SHN_LORESERVE || s[4] >> 4 > elf::STB_GLOBAL || s[5] & !3 != 0 {
                return Err(Error::Symbol);
            }
            self.definition(r64(s, 8), r64(s, 16), kind, r.addend)?;
        }
        Ok(())
    }

    /// Resolve every relocation against the exact NEEDED provider ordinal.
    /// The returned value is relative to the selected member; placement bases
    /// are deliberately applied by `materialize` only after all checks pass.
    pub fn relocation_bindings(
        &self,
        providers: &[&NativeLoadRecipe<'_>],
    ) -> Result<Vec<(u64, usize, u64)>, Error> {
        if providers.len() != self.symbols.needed().len() {
            return Err(Error::Binding);
        }
        for (ordinal, provider) in providers.iter().enumerate() {
            self.symbols
                .check_provider_symbols(ordinal as u32, &provider.symbols)
                .map_err(|_| Error::Binding)?;
        }
        let mut bindings = Vec::with_capacity(self.relocations.len());
        for r in &self.relocations {
            let (target, value) = if r.kind == elf::R_RISCV_RELATIVE {
                (0, r.addend as u64)
            } else if let Some(import) = self
                .symbols
                .imports()
                .iter()
                .find(|i| i.dynsym_index == r.symbol)
            {
                let provider = providers
                    .get(import.needed_ordinal as usize)
                    .ok_or(Error::Binding)?;
                let export = provider
                    .symbols
                    .exports()
                    .iter()
                    .find(|s| s.name == import.name && s.version == import.version)
                    .ok_or(Error::Binding)?;
                let value =
                    provider.definition(export.value, export.size, export.kind, r.addend)?;
                (1 + import.needed_ordinal as usize, value)
            } else {
                let s = self.symbols.symbol(r.symbol).ok_or(Error::Symbol)?;
                let value = self.definition(r64(s, 8), r64(s, 16), s[4] & 15, r.addend)?;
                (0, value)
            };
            bindings.push((r.offset, target, value));
        }
        Ok(bindings)
    }

    /// Copy one checked LOAD page before relocation. The complete plan placement
    /// owns bound writes; this helper never re-resolves providers or allocates.
    pub(crate) fn materialize_page_unrelocated(
        &self,
        offset: u64,
        output: &mut [u8],
    ) -> Result<(), Error> {
        if output.len() != PAGE as usize {
            return Err(Error::OutputTooSmall);
        }
        let end = offset.checked_add(PAGE).ok_or(Error::Address)?;
        if offset % PAGE != 0 || end > self.image_bytes || self.final_page_flags(offset).is_none() {
            return Err(Error::Address);
        }
        // Parsing checked every file range and rejected overlapping LOAD pages.
        // All fallible conditions above precede the first output byte.
        output.fill(0);
        for segment in &self.segments {
            let start = core::cmp::max(offset, segment.address);
            let stop = core::cmp::min(end, segment.address + segment.file_bytes);
            if start < stop {
                let file = (segment.file_offset + (start - segment.address)) as usize;
                let count = (stop - start) as usize;
                let local = (start - offset) as usize;
                output[local..local + count].copy_from_slice(&self.raw[file..file + count]);
            }
        }
        Ok(())
    }

    /// Produce an unsealed host byte template, with providers in exact NEEDED
    /// ordinal order. Completes all fallible checks BEFORE touching output.
    /// Bases are caller-supplied placement facts, not entropy/authority evidence.
    pub fn materialize(
        &self,
        base: u64,
        providers: &[(&NativeLoadRecipe<'_>, u64)],
        output: &mut [u8],
    ) -> Result<usize, Error> {
        if providers.len() != self.symbols.needed().len() {
            return Err(Error::Binding);
        }
        let bytes = usize::try_from(self.image_bytes).map_err(|_| Error::OutputTooSmall)?;
        if output.len() < bytes {
            return Err(Error::OutputTooSmall);
        }
        let mut members = vec![(self, base)];
        members.extend(providers.iter().copied());
        for (i, &(recipe, start)) in members.iter().enumerate() {
            let end = start
                .checked_add(recipe.image_bytes)
                .ok_or(Error::Address)?;
            if recipe.segments.iter().any(|s| start % s.alignment != 0) {
                return Err(Error::Address);
            }
            for &(previous, other_start) in &members[..i] {
                if start < other_start + previous.image_bytes
                    && other_start < end
                    && !(start == other_start && recipe.raw == previous.raw)
                {
                    return Err(Error::Overlap);
                }
            }
        }
        let provider_refs: Vec<_> = providers.iter().map(|(provider, _)| *provider).collect();
        let bindings = self.relocation_bindings(&provider_refs)?;
        let mut writes = Vec::with_capacity(self.relocations.len());
        for (offset, target, value) in bindings {
            let base = members.get(target).ok_or(Error::Binding)?.1;
            let value = base.checked_add(value).ok_or(Error::Address)?;
            writes.push((usize::try_from(offset).map_err(|_| Error::Address)?, value));
        }
        output[..bytes].fill(0);
        for s in &self.segments {
            let start = s.address as usize;
            let file = s.file_offset as usize;
            output[start..start + s.file_bytes as usize]
                .copy_from_slice(&self.raw[file..file + s.file_bytes as usize]);
        }
        for (offset, value) in writes {
            output[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        }
        Ok(bytes)
    }
}

fn check_tags(symbols: &DynamicSymbols<'_>) -> Result<(), Error> {
    for &(tag, value) in symbols.tags() {
        match u32::try_from(tag).map_err(|_| Error::Unsupported)? {
            elf::DT_FLAGS if value & !(elf::DF_BIND_NOW as u64) == 0 => {}
            elf::DT_FLAGS_1 if value & !((elf::DF_1_NOW | elf::DF_1_PIE) as u64) == 0 => {}
            elf::DT_BIND_NOW | elf::DT_DEBUG if value == 0 => {}
            elf::DT_SYMTAB
            | elf::DT_SYMENT
            | elf::DT_STRTAB
            | elf::DT_STRSZ
            | elf::DT_HASH
            | elf::DT_GNU_HASH
            | elf::DT_VERSYM
            | elf::DT_VERNEED
            | elf::DT_VERNEEDNUM
            | elf::DT_VERDEF
            | elf::DT_VERDEFNUM
            | elf::DT_SONAME
            | elf::DT_RELA
            | elf::DT_RELASZ
            | elf::DT_RELAENT
            | elf::DT_RELACOUNT
            | elf::DT_JMPREL
            | elf::DT_PLTRELSZ
            | elf::DT_PLTREL
            | elf::DT_PLTGOT => {}
            _ => return Err(Error::Unsupported),
        }
    }
    if symbols.tag(elf::DT_FLAGS).unwrap_or(0) & elf::DF_BIND_NOW as u64 == 0
        && symbols.tag(elf::DT_FLAGS_1).unwrap_or(0) & elf::DF_1_NOW as u64 == 0
        && symbols.tag(elf::DT_BIND_NOW).is_none()
    {
        return Err(Error::Unsupported);
    }
    Ok(())
}
fn down(v: u64) -> u64 {
    v & !(PAGE - 1)
}
fn up(v: u64) -> Result<u64, Error> {
    v.checked_add(PAGE - 1).map(down).ok_or(Error::Address)
}
fn r16(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(b[i..i + 2].try_into().unwrap())
}
fn r64(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}
