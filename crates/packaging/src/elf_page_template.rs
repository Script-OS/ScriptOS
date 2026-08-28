//! Shared offline validation for ScriptOS RV64 PIE page templates.
//!
//! Kernel and Native root artifacts deliberately share one ELF admission boundary. The caller
//! still chooses its own canonical plan kinds and extra mappings; this module only proves that the
//! loadable image is zero-based, relocation-free, import-free, page-complete and W^X.

use object::{
    Architecture, BinaryFormat, FileFlags, Object, ObjectKind, ObjectSection, ObjectSegment,
    ObjectSymbol, SegmentFlags, SymbolSection,
};

pub(crate) const PF_X: u32 = 1;
pub(crate) const PF_W: u32 = 2;
pub(crate) const PF_R: u32 = 4;
const KNOWN_P_FLAGS: u32 = PF_R | PF_W | PF_X;
pub(crate) const EXPECTED_RISCV_FLAGS: u32 = 1; // EF_RISCV_RVC with integer lp64.
pub(crate) const PAGE_BYTES: u64 = 4096;
const ELF64_PROGRAM_HEADER_BYTES: usize = 56;
const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_NOTE: u32 = 4;
const PT_PHDR: u32 = 6;
const PT_GNU_STACK: u32 = 0x6474_e551;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ElfLoadMapping {
    pub read: bool,
    pub write: bool,
    pub execute: bool,
    pub relative_offset: u64,
    pub memory_bytes: u64,
    pub alignment: u64,
    pub source_offset: u64,
    pub source_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ElfPageTemplate {
    pub image: Vec<u8>,
    pub mappings: Vec<ElfLoadMapping>,
    pub entry_mapping_index: usize,
    pub entry_offset: u64,
    pub required_absolute_symbols: Vec<Option<u64>>,
    pub has_non_executable_stack_declaration: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ElfPageTemplateError {
    MalformedElf,
    WrongFormat,
    FixedAddressImage,
    UnsupportedArchitecture,
    UnsupportedElfFlags,
    RuntimeRelocation,
    DynamicImport,
    UnsupportedProgramHeader,
    InvalidSegment,
    SegmentOverlap,
    InvalidEntry,
    SizeOverflow,
}

pub(crate) fn build_rv64_pic_page_template(
    elf: &[u8],
    required_absolute_symbols: &[&[u8]],
) -> Result<ElfPageTemplate, ElfPageTemplateError> {
    let file = object::File::parse(elf).map_err(|_| ElfPageTemplateError::MalformedElf)?;
    if file.format() != BinaryFormat::Elf || !file.is_little_endian() || !file.is_64() {
        return Err(ElfPageTemplateError::WrongFormat);
    }
    if file.kind() != ObjectKind::Dynamic {
        return Err(ElfPageTemplateError::FixedAddressImage);
    }
    if file.architecture() != Architecture::Riscv64 {
        return Err(ElfPageTemplateError::UnsupportedArchitecture);
    }
    match file.flags() {
        FileFlags::Elf {
            os_abi,
            abi_version,
            e_flags,
        } if os_abi == 0 && abi_version == 0 && e_flags == EXPECTED_RISCV_FLAGS => {}
        _ => return Err(ElfPageTemplateError::UnsupportedElfFlags),
    }
    let has_non_executable_stack_declaration = validate_program_headers(elf)?;
    if file
        .dynamic_relocations()
        .is_some_and(|mut relocations| relocations.next().is_some())
        || file
            .sections()
            .any(|section| section.relocations().next().is_some())
    {
        return Err(ElfPageTemplateError::RuntimeRelocation);
    }
    if !file
        .imports()
        .map_err(|_| ElfPageTemplateError::MalformedElf)?
        .is_empty()
    {
        return Err(ElfPageTemplateError::DynamicImport);
    }

    let required_absolute_symbols = required_absolute_symbols
        .iter()
        .map(|name| unique_absolute_symbol(&file, name))
        .collect();
    let mut image = Vec::new();
    let mut mappings = Vec::new();
    let mut previous_end = 0u64;
    let mut saw_first = false;
    let mut entry_mapping_index = None;
    let entry = file.entry();

    for segment in file.segments() {
        let SegmentFlags::Elf { p_flags } = segment.flags() else {
            return Err(ElfPageTemplateError::InvalidSegment);
        };
        if p_flags & !KNOWN_P_FLAGS != 0
            || p_flags & PF_R == 0
            || p_flags & (PF_W | PF_X) == PF_W | PF_X
            || segment.size() == 0
            || segment.align() < PAGE_BYTES
            || !segment.align().is_power_of_two()
        {
            return Err(ElfPageTemplateError::InvalidSegment);
        }
        let (file_offset, file_bytes) = segment.file_range();
        if file_offset % segment.align() != segment.address() % segment.align()
            || file_bytes > segment.size()
        {
            return Err(ElfPageTemplateError::InvalidSegment);
        }
        let mapping_start = align_down(segment.address(), PAGE_BYTES);
        let segment_end = segment
            .address()
            .checked_add(segment.size())
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        let mapping_end =
            align_up(segment_end, PAGE_BYTES).ok_or(ElfPageTemplateError::SizeOverflow)?;
        if !saw_first {
            if mapping_start != 0 {
                return Err(ElfPageTemplateError::FixedAddressImage);
            }
            saw_first = true;
        } else if mapping_start < previous_end {
            return Err(ElfPageTemplateError::SegmentOverlap);
        }
        previous_end = mapping_end;
        if mapping_start % segment.align() != 0 {
            return Err(ElfPageTemplateError::InvalidSegment);
        }
        let memory_bytes = mapping_end
            .checked_sub(mapping_start)
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        let write = p_flags & PF_W != 0;
        let execute = p_flags & PF_X != 0;
        let data = segment
            .data()
            .map_err(|_| ElfPageTemplateError::MalformedElf)?;
        if data.len() as u64 != file_bytes {
            return Err(ElfPageTemplateError::MalformedElf);
        }

        let (source_offset, source_bytes) = if data.is_empty() {
            if !write {
                return Err(ElfPageTemplateError::InvalidSegment);
            }
            (0, 0)
        } else {
            let source_offset =
                u64::try_from(image.len()).map_err(|_| ElfPageTemplateError::SizeOverflow)?;
            let memory_len =
                usize::try_from(memory_bytes).map_err(|_| ElfPageTemplateError::SizeOverflow)?;
            let mut page_template = vec![0u8; memory_len];
            let in_page = usize::try_from(segment.address() - mapping_start)
                .map_err(|_| ElfPageTemplateError::SizeOverflow)?;
            let copy_end = in_page
                .checked_add(data.len())
                .ok_or(ElfPageTemplateError::SizeOverflow)?;
            if copy_end > page_template.len() {
                return Err(ElfPageTemplateError::InvalidSegment);
            }
            page_template[in_page..copy_end].copy_from_slice(data);
            image.extend_from_slice(&page_template);
            (source_offset, memory_bytes)
        };

        let mapping_index = mappings.len();
        if entry >= segment.address()
            && entry < segment_end
            && execute
            && entry_mapping_index.replace(mapping_index).is_some()
        {
            return Err(ElfPageTemplateError::InvalidEntry);
        }
        mappings.push(ElfLoadMapping {
            read: true,
            write,
            execute,
            relative_offset: mapping_start,
            memory_bytes,
            alignment: segment.align(),
            source_offset,
            source_bytes,
        });
    }

    let entry_mapping_index = entry_mapping_index.ok_or(ElfPageTemplateError::InvalidEntry)?;
    let entry_offset = entry
        .checked_sub(mappings[entry_mapping_index].relative_offset)
        .ok_or(ElfPageTemplateError::InvalidEntry)?;
    if image.is_empty() || image.len() as u64 % PAGE_BYTES != 0 {
        return Err(ElfPageTemplateError::InvalidSegment);
    }
    Ok(ElfPageTemplate {
        image,
        mappings,
        entry_mapping_index,
        entry_offset,
        required_absolute_symbols,
        has_non_executable_stack_declaration,
    })
}

/// The closed-world page-template policy does not carry a runtime ELF interpreter, dynamic
/// loader, TLS program image or OS-specific segment semantics. Such headers must be assigned to a
/// new loader-policy revision before they may enter either the kernel or root artifact path.
fn validate_program_headers(elf: &[u8]) -> Result<bool, ElfPageTemplateError> {
    let program_headers_offset = read_u64(elf, 32)?;
    let program_header_bytes = read_u16(elf, 54)? as usize;
    let program_header_count = read_u16(elf, 56)? as usize;
    if program_header_bytes != ELF64_PROGRAM_HEADER_BYTES || program_header_count == 0 {
        return Err(ElfPageTemplateError::MalformedElf);
    }
    let table_bytes = program_header_bytes
        .checked_mul(program_header_count)
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    let table_start =
        usize::try_from(program_headers_offset).map_err(|_| ElfPageTemplateError::SizeOverflow)?;
    let table_end = table_start
        .checked_add(table_bytes)
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    if table_end > elf.len() {
        return Err(ElfPageTemplateError::MalformedElf);
    }

    let mut saw_phdr = false;
    let mut saw_gnu_stack = false;
    for index in 0..program_header_count {
        let offset = table_start + index * program_header_bytes;
        let header_type = read_u32(elf, offset)?;
        let flags = read_u32(elf, offset + 4)?;
        let file_offset = read_u64(elf, offset + 8)?;
        let virtual_address = read_u64(elf, offset + 16)?;
        let physical_address = read_u64(elf, offset + 24)?;
        let file_bytes = read_u64(elf, offset + 32)?;
        let memory_bytes = read_u64(elf, offset + 40)?;
        let alignment = read_u64(elf, offset + 48)?;
        match header_type {
            PT_LOAD => {}
            PT_DYNAMIC => validate_metadata_only_dynamic(
                elf,
                flags,
                file_offset,
                virtual_address,
                physical_address,
                file_bytes,
                memory_bytes,
                alignment,
            )?,
            PT_PHDR => {
                if saw_phdr
                    || flags != PF_R
                    || file_offset != program_headers_offset
                    || file_bytes != table_bytes as u64
                    || memory_bytes != table_bytes as u64
                    || alignment == 0
                    || !alignment.is_power_of_two()
                {
                    return Err(ElfPageTemplateError::UnsupportedProgramHeader);
                }
                saw_phdr = true;
            }
            PT_NOTE => {
                let end = file_offset
                    .checked_add(file_bytes)
                    .ok_or(ElfPageTemplateError::SizeOverflow)?;
                if flags & (PF_W | PF_X) != 0
                    || memory_bytes != file_bytes
                    || alignment == 0
                    || !alignment.is_power_of_two()
                    || end > elf.len() as u64
                {
                    return Err(ElfPageTemplateError::UnsupportedProgramHeader);
                }
            }
            PT_GNU_STACK => {
                if saw_gnu_stack
                    || flags != PF_R | PF_W
                    || file_offset != 0
                    || virtual_address != 0
                    || physical_address != 0
                    || file_bytes != 0
                    || memory_bytes != 0
                    || alignment != 0 && !alignment.is_power_of_two()
                {
                    return Err(ElfPageTemplateError::UnsupportedProgramHeader);
                }
                saw_gnu_stack = true;
            }
            _ => return Err(ElfPageTemplateError::UnsupportedProgramHeader),
        }
    }
    Ok(saw_gnu_stack)
}

/// LLD emits a read-only `.dynamic` table even for the closed-world, import-free PIE used by the
/// formal kernel. It is admitted only as inert build metadata: the exact whitelist contains no
/// dependency, relocation, interpreter, init/fini or runtime-search operation, and neither boot
/// consumer parses it.
#[allow(clippy::too_many_arguments)]
fn validate_metadata_only_dynamic(
    elf: &[u8],
    flags: u32,
    file_offset: u64,
    virtual_address: u64,
    physical_address: u64,
    file_bytes: u64,
    memory_bytes: u64,
    alignment: u64,
) -> Result<(), ElfPageTemplateError> {
    const DT_HASH: u64 = 4;
    const DT_STRTAB: u64 = 5;
    const DT_SYMTAB: u64 = 6;
    const DT_STRSZ: u64 = 10;
    const DT_SYMENT: u64 = 11;
    const DT_GNU_HASH: u64 = 0x6fff_fef5;
    const DT_FLAGS_1: u64 = 0x6fff_fffb;
    const DF_1_PIE: u64 = 0x0800_0000;
    const ELF64_DYN_BYTES: u64 = 16;
    const REQUIRED_TAGS: u8 = 0x7f;

    let end = file_offset
        .checked_add(file_bytes)
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    if flags != PF_R
        || virtual_address != physical_address
        || file_bytes == 0
        || file_bytes != memory_bytes
        || file_bytes % ELF64_DYN_BYTES != 0
        || alignment != 8
        || file_offset % alignment != virtual_address % alignment
        || end > elf.len() as u64
    {
        return Err(ElfPageTemplateError::UnsupportedProgramHeader);
    }

    let mut seen = 0u8;
    let mut cursor = file_offset;
    while cursor < end {
        let offset = usize::try_from(cursor).map_err(|_| ElfPageTemplateError::SizeOverflow)?;
        let tag = read_u64(elf, offset)?;
        let value = read_u64(elf, offset + 8)?;
        let (bit, valid) = match tag {
            DT_HASH => (1 << 0, value != 0),
            DT_STRTAB => (1 << 1, value != 0),
            DT_SYMTAB => (1 << 2, value != 0),
            DT_STRSZ => (1 << 3, value != 0),
            DT_SYMENT => (1 << 4, value == 24),
            DT_GNU_HASH => (1 << 5, value != 0),
            DT_FLAGS_1 => (1 << 6, value == DF_1_PIE),
            0 if value == 0 && cursor + ELF64_DYN_BYTES == end => {
                if seen == REQUIRED_TAGS {
                    return Ok(());
                }
                return Err(ElfPageTemplateError::UnsupportedProgramHeader);
            }
            _ => return Err(ElfPageTemplateError::UnsupportedProgramHeader),
        };
        if !valid || seen & bit != 0 {
            return Err(ElfPageTemplateError::UnsupportedProgramHeader);
        }
        seen |= bit;
        cursor += ELF64_DYN_BYTES;
    }
    Err(ElfPageTemplateError::UnsupportedProgramHeader)
}

fn unique_absolute_symbol(file: &object::File<'_>, name: &[u8]) -> Option<u64> {
    let mut value = None;
    for symbol in file.symbols() {
        if symbol.name_bytes().ok()? != name {
            continue;
        }
        if value.is_some()
            || symbol.section() != SymbolSection::Absolute
            || !symbol.is_global()
            || symbol.address() == 0
        {
            return None;
        }
        value = Some(symbol.address());
    }
    value
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, ElfPageTemplateError> {
    let value = bytes
        .get(offset..offset + 2)
        .ok_or(ElfPageTemplateError::MalformedElf)?;
    Ok(u16::from_le_bytes([value[0], value[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, ElfPageTemplateError> {
    let value = bytes
        .get(offset..offset + 4)
        .ok_or(ElfPageTemplateError::MalformedElf)?;
    Ok(u32::from_le_bytes([value[0], value[1], value[2], value[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, ElfPageTemplateError> {
    let value = bytes
        .get(offset..offset + 8)
        .ok_or(ElfPageTemplateError::MalformedElf)?;
    Ok(u64::from_le_bytes([
        value[0], value[1], value[2], value[3], value[4], value[5], value[6], value[7],
    ]))
}

const fn align_down(value: u64, alignment: u64) -> u64 {
    value & !(alignment - 1)
}

const fn align_up(value: u64, alignment: u64) -> Option<u64> {
    match value.checked_add(alignment - 1) {
        Some(end) => Some(align_down(end, alignment)),
        None => None,
    }
}
