//! Shared offline validation for ScriptOS RV64 PIE page templates.
//!
//! Kernel and Native root artifacts share one ELF shape boundary, while the caller explicitly
//! selects its relocation policy. Ordinary roots remain relocation-free; only the formal kernel
//! may retain the sealed, self-relative RELA table validated here.

use object::{
    Architecture, BinaryFormat, FileFlags, Object, ObjectKind, ObjectSection, ObjectSegment,
    ObjectSymbol, SectionFlags, SegmentFlags, SymbolSection,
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
const DT_NEEDED: u64 = 1;
const DT_PLTRELSZ: u64 = 2;
const DT_PLTGOT: u64 = 3;
const DT_RELA: u64 = 7;
const DT_RELASZ: u64 = 8;
const DT_RELAENT: u64 = 9;
const DT_TEXTREL: u64 = 22;
const DT_JMPREL: u64 = 23;
const DT_PLTREL: u64 = 20;
const DT_RELR: u64 = 36;
const DT_RELRSZ: u64 = 35;
const DT_RELRENT: u64 = 37;
const DT_REL: u64 = 17;
const DT_RELSZ: u64 = 18;
const DT_RELENT: u64 = 19;
const DT_RELACOUNT: u64 = 0x6fff_fff9;
const DT_NULL: u64 = 0;
const R_RISCV_RELATIVE: u32 = 3;
const ELF64_RELA_BYTES: u64 = 24;
const MAX_FORMAL_RELOCATIONS: usize = 4096;
const SHF_WRITE: u64 = 1 << 0;
const SHF_ALLOC: u64 = 1 << 1;
const SHF_EXECINSTR: u64 = 1 << 2;
const SHT_RELA: u32 = 4;
const SHT_REL: u32 = 9;
const SHT_RELR: u32 = 19;
const SHT_DYNSYM: u32 = 11;
const FORMAL_IMAGE_START: &[u8] = b"__formal_image_start";
const FORMAL_IMAGE_END: &[u8] = b"__formal_image_end";
const FORMAL_RELA_START: &[u8] = b"__formal_rela_dyn_start";
const FORMAL_RELA_END: &[u8] = b"__formal_rela_dyn_end";
const FORMAL_GOT_START: &[u8] = b"__formal_got_start";
const FORMAL_GOT_END: &[u8] = b"__formal_got_end";
const FORMAL_DATA_START: &[u8] = b"__formal_data_start";
const FORMAL_DATA_END: &[u8] = b"__formal_data_end";
const FORMAL_TEXT_START: &[u8] = b"__formal_text_start";
const FORMAL_TEXT_END: &[u8] = b"__formal_text_end";
const FORMAL_TEXT_BYTES: &[u8] = b"__formal_text_bytes";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ElfRelocationPolicy {
    NoRelocations,
    FormalKernelSelfRelative,
}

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
    InvalidRelocation,
    InvalidDynamicMetadata,
    InvalidGotMetadata,
    UnsupportedProgramHeader,
    InvalidSegment,
    SegmentOverlap,
    InvalidEntry,
    MappingLimitExceeded,
    ResourceLimitExceeded,
    SizeOverflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PageTemplateBudget {
    pub final_mapping_limit: usize,
    pub additional_mapping_count: usize,
    pub additional_source_bytes: u64,
}

pub(crate) fn build_rv64_pic_page_template(
    elf: &[u8],
    required_absolute_symbols: &[&[u8]],
    relocation_policy: ElfRelocationPolicy,
    budget: PageTemplateBudget,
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
    let program_headers = validate_program_headers(elf, relocation_policy)?;
    match relocation_policy {
        ElfRelocationPolicy::NoRelocations => {
            if file
                .dynamic_relocations()
                .is_some_and(|mut relocations| relocations.next().is_some())
                || file
                    .sections()
                    .any(|section| section.relocations().next().is_some())
            {
                return Err(ElfPageTemplateError::RuntimeRelocation);
            }
        }
        ElfRelocationPolicy::FormalKernelSelfRelative => {
            validate_formal_bounds(&file, elf, program_headers.dynamic)?;
            validate_formal_relocations(&file, elf, program_headers.dynamic)?;
        }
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
    let (mappings, entry_mapping_index, source_bytes, image_capacity_bytes) =
        preflight_load_mappings(&file, budget, relocation_policy)?;
    let image_capacity =
        usize::try_from(image_capacity_bytes).map_err(|_| ElfPageTemplateError::SizeOverflow)?;
    let mut image = Vec::new();
    image
        .try_reserve_exact(image_capacity)
        .map_err(|_| ElfPageTemplateError::SizeOverflow)?;
    for (segment, mapping) in file.segments().zip(&mappings) {
        if mapping.source_bytes == 0 {
            continue;
        }
        let data = segment
            .data()
            .map_err(|_| ElfPageTemplateError::MalformedElf)?;
        let source_start = usize::try_from(mapping.source_offset)
            .map_err(|_| ElfPageTemplateError::SizeOverflow)?;
        let source_end = source_start
            .checked_add(
                usize::try_from(mapping.source_bytes)
                    .map_err(|_| ElfPageTemplateError::SizeOverflow)?,
            )
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        if source_start != image.len() || data.len() as u64 > mapping.memory_bytes {
            return Err(ElfPageTemplateError::InvalidSegment);
        }
        image.resize(source_end, 0);
        let in_page = usize::try_from(
            segment
                .address()
                .checked_sub(mapping.relative_offset)
                .ok_or(ElfPageTemplateError::SizeOverflow)?,
        )
        .map_err(|_| ElfPageTemplateError::SizeOverflow)?;
        let copy_end = in_page
            .checked_add(data.len())
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        if copy_end
            > usize::try_from(mapping.memory_bytes)
                .map_err(|_| ElfPageTemplateError::SizeOverflow)?
        {
            return Err(ElfPageTemplateError::InvalidSegment);
        }
        let copy_start = source_start
            .checked_add(in_page)
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        let copy_end = source_start
            .checked_add(copy_end)
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        image[copy_start..copy_end].copy_from_slice(data);
    }

    let entry = file.entry();
    let entry_offset = entry
        .checked_sub(mappings[entry_mapping_index].relative_offset)
        .ok_or(ElfPageTemplateError::InvalidEntry)?;
    if image.is_empty()
        || image.len() as u64 != source_bytes
        || image.len() as u64 % PAGE_BYTES != 0
    {
        return Err(ElfPageTemplateError::InvalidSegment);
    }
    Ok(ElfPageTemplate {
        image,
        mappings,
        entry_mapping_index,
        entry_offset,
        required_absolute_symbols,
        has_non_executable_stack_declaration: program_headers.has_non_executable_stack_declaration,
    })
}

fn preflight_load_mappings(
    file: &object::File<'_>,
    budget: PageTemplateBudget,
    relocation_policy: ElfRelocationPolicy,
) -> Result<(Vec<ElfLoadMapping>, usize, u64, u64), ElfPageTemplateError> {
    let load_mapping_limit = budget
        .final_mapping_limit
        .checked_sub(budget.additional_mapping_count)
        .ok_or(ElfPageTemplateError::MappingLimitExceeded)?;
    let max_source_bytes = shared::boot_bundle::MAX_BOOT_BUNDLE_BYTES as u64;
    let mut total_source_bytes = budget.additional_source_bytes;
    if total_source_bytes > max_source_bytes {
        return Err(ElfPageTemplateError::ResourceLimitExceeded);
    }
    let mut mappings = Vec::new();
    mappings
        .try_reserve_exact(load_mapping_limit)
        .map_err(|_| ElfPageTemplateError::SizeOverflow)?;
    let mut previous_end = 0u64;
    let mut saw_first = false;
    let mut entry_mapping_index = None;
    let entry = file.entry();

    for segment in file.segments() {
        if mappings.len() >= load_mapping_limit {
            return Err(ElfPageTemplateError::MappingLimitExceeded);
        }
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
        // The kernel's zero-file BSS is admitted by the original physical placement policy.
        // It occupies no bundle payload and causes no host image allocation.
        if memory_bytes > max_source_bytes
            && !(relocation_policy == ElfRelocationPolicy::FormalKernelSelfRelative
                && file_bytes == 0)
        {
            return Err(ElfPageTemplateError::ResourceLimitExceeded);
        }
        usize::try_from(memory_bytes).map_err(|_| ElfPageTemplateError::SizeOverflow)?;
        let write = p_flags & PF_W != 0;
        let execute = p_flags & PF_X != 0;
        let data = segment
            .data()
            .map_err(|_| ElfPageTemplateError::MalformedElf)?;
        if data.len() as u64 != file_bytes {
            return Err(ElfPageTemplateError::MalformedElf);
        }
        let in_page = segment
            .address()
            .checked_sub(mapping_start)
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        let data_bytes =
            u64::try_from(data.len()).map_err(|_| ElfPageTemplateError::SizeOverflow)?;
        if in_page
            .checked_add(data_bytes)
            .is_none_or(|copy_end| copy_end > memory_bytes)
        {
            return Err(ElfPageTemplateError::InvalidSegment);
        }
        if data.is_empty() && !write {
            return Err(ElfPageTemplateError::InvalidSegment);
        }
        let source_offset = if data.is_empty() {
            0
        } else {
            let offset = total_source_bytes
                .checked_sub(budget.additional_source_bytes)
                .ok_or(ElfPageTemplateError::SizeOverflow)?;
            total_source_bytes = total_source_bytes
                .checked_add(memory_bytes)
                .ok_or(ElfPageTemplateError::SizeOverflow)?;
            if total_source_bytes > max_source_bytes {
                return Err(ElfPageTemplateError::ResourceLimitExceeded);
            }
            offset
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
            source_bytes: if data.is_empty() { 0 } else { memory_bytes },
        });
    }

    let entry_mapping_index = entry_mapping_index.ok_or(ElfPageTemplateError::InvalidEntry)?;
    let image_capacity_bytes = total_source_bytes;
    let source_bytes = total_source_bytes
        .checked_sub(budget.additional_source_bytes)
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    Ok((
        mappings,
        entry_mapping_index,
        source_bytes,
        image_capacity_bytes,
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DynamicFacts {
    dynamic_address: u64,
    dynamic_file_offset: u64,
    dynamic_file_bytes: u64,
    rela_address: Option<u64>,
    rela_size: u64,
    rela_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProgramHeaderFacts {
    has_non_executable_stack_declaration: bool,
    dynamic: Option<DynamicFacts>,
}

/// The closed-world page-template policy does not carry a runtime ELF interpreter, dynamic
/// loader, TLS program image or OS-specific segment semantics. Such headers must be assigned to a
/// new loader-policy revision before they may enter either the kernel or root artifact path.
fn validate_program_headers(
    elf: &[u8],
    relocation_policy: ElfRelocationPolicy,
) -> Result<ProgramHeaderFacts, ElfPageTemplateError> {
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
    let mut saw_dynamic = false;
    let mut dynamic = None;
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
            PT_DYNAMIC => {
                if saw_dynamic {
                    return Err(ElfPageTemplateError::UnsupportedProgramHeader);
                }
                saw_dynamic = true;
                let facts = match relocation_policy {
                    ElfRelocationPolicy::NoRelocations => {
                        validate_metadata_only_dynamic(
                            elf,
                            flags,
                            file_offset,
                            virtual_address,
                            physical_address,
                            file_bytes,
                            memory_bytes,
                            alignment,
                        )?;
                        None
                    }
                    ElfRelocationPolicy::FormalKernelSelfRelative => Some(validate_formal_dynamic(
                        elf,
                        flags,
                        file_offset,
                        virtual_address,
                        physical_address,
                        file_bytes,
                        memory_bytes,
                        alignment,
                    )?),
                };
                if let Some(facts) = facts {
                    if dynamic.replace(facts).is_some() {
                        return Err(ElfPageTemplateError::UnsupportedProgramHeader);
                    }
                }
            }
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
    Ok(ProgramHeaderFacts {
        has_non_executable_stack_declaration: saw_gnu_stack,
        dynamic,
    })
}

fn validate_formal_dynamic(
    elf: &[u8],
    flags: u32,
    file_offset: u64,
    virtual_address: u64,
    physical_address: u64,
    file_bytes: u64,
    memory_bytes: u64,
    alignment: u64,
) -> Result<DynamicFacts, ElfPageTemplateError> {
    let end = file_offset
        .checked_add(file_bytes)
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    if flags != PF_R
        || virtual_address != physical_address
        || file_bytes == 0
        || file_bytes != memory_bytes
        || file_bytes % 16 != 0
        || alignment != 8
        || file_offset % alignment != virtual_address % alignment
        || end > elf.len() as u64
    {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }

    let mut rela_address = None;
    let mut rela_size = None;
    let mut rela_ent = None;
    let mut rela_count = None;
    let mut seen_tags = Vec::new();
    let mut saw_null = false;
    let mut cursor = file_offset;
    while cursor < end {
        let offset = usize::try_from(cursor).map_err(|_| ElfPageTemplateError::SizeOverflow)?;
        let tag = read_u64(elf, offset)?;
        let value = read_u64(elf, offset + 8)?;
        if saw_null {
            return Err(ElfPageTemplateError::InvalidDynamicMetadata);
        }
        if tag != DT_NULL && seen_tags.contains(&tag) {
            return Err(ElfPageTemplateError::InvalidDynamicMetadata);
        }
        if tag != DT_NULL {
            seen_tags.push(tag);
        }
        match tag {
            DT_NULL if value == 0 => saw_null = true,
            DT_RELA => set_once(&mut rela_address, value)?,
            DT_RELASZ => set_once(&mut rela_size, value)?,
            DT_RELAENT => set_once(&mut rela_ent, value)?,
            DT_RELACOUNT => set_once(&mut rela_count, value)?,
            // These are inert metadata emitted by the formal linker.
            4 | 5 | 6 | 10 | 11 | 0x6fff_fef5 | 0x6fff_fffb => {
                let valid = match tag {
                    4 | 5 | 6 | 0x6fff_fef5 => value != 0,
                    10 => value != 0,
                    11 => value == 24,
                    0x6fff_fffb => value == 0x0800_0000,
                    _ => false,
                };
                if !valid {
                    return Err(ElfPageTemplateError::InvalidDynamicMetadata);
                }
            }
            // Dynamic-loader consumers and alternate relocation encodings are never admitted.
            DT_NEEDED | DT_PLTRELSZ | DT_PLTGOT | DT_TEXTREL | DT_JMPREL | DT_PLTREL | DT_REL
            | DT_RELSZ | DT_RELENT | DT_RELR | DT_RELRSZ | DT_RELRENT => {
                return Err(ElfPageTemplateError::InvalidDynamicMetadata)
            }
            _ => return Err(ElfPageTemplateError::InvalidDynamicMetadata),
        }
        cursor = cursor
            .checked_add(16)
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
    }
    if !saw_null {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }

    let rela_size = rela_size.unwrap_or(0);
    let rela_address = match (rela_address, rela_size, rela_ent, rela_count) {
        (None, 0, None, None) => None,
        (Some(address), size, Some(ent), Some(count))
            if ent == ELF64_RELA_BYTES
                && size % ELF64_RELA_BYTES == 0
                && count == size / ELF64_RELA_BYTES
                && count <= (MAX_FORMAL_RELOCATIONS as u64) =>
        {
            Some(address)
        }
        _ => return Err(ElfPageTemplateError::InvalidDynamicMetadata),
    };
    let rela_count = usize::try_from(rela_size / ELF64_RELA_BYTES)
        .map_err(|_| ElfPageTemplateError::SizeOverflow)?;
    Ok(DynamicFacts {
        dynamic_address: virtual_address,
        dynamic_file_offset: file_offset,
        dynamic_file_bytes: file_bytes,
        rela_address,
        rela_size,
        rela_count,
    })
}

fn set_once<T: Copy>(slot: &mut Option<T>, value: T) -> Result<(), ElfPageTemplateError> {
    if slot.replace(value).is_some() {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    Ok(())
}

fn validate_formal_bounds(
    file: &object::File<'_>,
    elf: &[u8],
    dynamic: Option<DynamicFacts>,
) -> Result<(), ElfPageTemplateError> {
    let dynamic = dynamic.ok_or(ElfPageTemplateError::InvalidDynamicMetadata)?;
    let text_section = unique_section(file, b".text")?;
    let dynamic_section = unique_section(file, b".dynamic")?;
    let rela_section = unique_section(file, b".rela.dyn")?;
    let got = unique_section(file, b".got")?;
    let data = unique_section(file, b".data")?;
    let image_start = unique_local_hidden_bound_symbol_in_section(
        file,
        elf,
        FORMAL_IMAGE_START,
        text_section.index(),
    )?;
    let image_end = unique_local_hidden_bound_symbol(file, elf, FORMAL_IMAGE_END)?;
    let rela_start = unique_local_hidden_bound_symbol_in_section(
        file,
        elf,
        FORMAL_RELA_START,
        rela_section.index(),
    )?;
    let rela_end = unique_local_hidden_bound_symbol_in_section(
        file,
        elf,
        FORMAL_RELA_END,
        rela_section.index(),
    )?;
    let got_start =
        unique_local_hidden_bound_symbol_in_section(file, elf, FORMAL_GOT_START, got.index())?;
    let got_end =
        unique_local_hidden_bound_symbol_in_section(file, elf, FORMAL_GOT_END, got.index())?;
    let data_start =
        unique_local_hidden_bound_symbol_in_section(file, elf, FORMAL_DATA_START, data.index())?;
    let data_end =
        unique_local_hidden_bound_symbol_in_section(file, elf, FORMAL_DATA_END, data.index())?;
    let text_start = unique_local_hidden_bound_symbol_in_section(
        file,
        elf,
        FORMAL_TEXT_START,
        text_section.index(),
    )?;
    let text_end = unique_local_hidden_bound_symbol_in_section(
        file,
        elf,
        FORMAL_TEXT_END,
        text_section.index(),
    )?;
    let text_bytes = unique_local_hidden_absolute_symbol(file, elf, FORMAL_TEXT_BYTES)?;
    let entry = unique_bound_symbol_in_section(file, b"_start", text_section.index())?;
    if !formal_linker_bounds_aligned(
        rela_start,
        rela_end,
        got_start,
        got_end,
        data_start,
        data_end,
        image_start,
        image_end,
    ) {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    if image_start != 0 || entry != 0 || file.entry() != 0 || image_start != entry {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    let expected_image_end = load_ranges(elf)?
        .into_iter()
        .map(|(_, end)| align_up(end, PAGE_BYTES).ok_or(ElfPageTemplateError::SizeOverflow))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .max()
        .ok_or(ElfPageTemplateError::InvalidDynamicMetadata)?;
    if image_end != expected_image_end {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    let expected_text_end = text_section
        .address()
        .checked_add(text_section.size())
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    if text_start != text_section.address()
        || text_end != expected_text_end
        || text_bytes == 0
        || text_bytes != text_section.size()
    {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }

    validate_formal_dynamic_section(elf, &dynamic_section, dynamic)?;

    validate_formal_relocation_sections(file, elf, &rela_section)?;
    let rela_section_end = rela_section
        .address()
        .checked_add(rela_section.size())
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    if rela_start != rela_section.address() || rela_end != rela_section_end {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    if dynamic.rela_address != Some(rela_start)
        && !(dynamic.rela_address.is_none() && rela_start == rela_end)
    {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    if dynamic.rela_size != rela_end - rela_start {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    validate_rela_loadability(elf, &rela_section)?;

    let got_section_end = got
        .address()
        .checked_add(got.size())
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    let data_section_end = data
        .address()
        .checked_add(data.size())
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    validate_formal_rw_section(elf, &got)?;
    validate_formal_rw_section(elf, &data)?;
    if got_start != got.address()
        || got_end != got_section_end
        || data_start != data.address()
        || data_end != data_section_end
    {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    Ok(())
}

fn formal_linker_bounds_aligned(
    rela_start: u64,
    rela_end: u64,
    got_start: u64,
    got_end: u64,
    data_start: u64,
    data_end: u64,
    image_start: u64,
    image_end: u64,
) -> bool {
    [
        rela_start,
        rela_end,
        got_start,
        got_end,
        data_start,
        data_end,
        image_start,
        image_end,
    ]
    .into_iter()
    .all(|bound| bound & 7 == 0)
}

fn validate_formal_dynamic_section(
    elf: &[u8],
    section: &object::read::Section<'_, '_>,
    dynamic: DynamicFacts,
) -> Result<(), ElfPageTemplateError> {
    const SHT_DYNAMIC: u32 = 6;
    let header = raw_section_header(elf, section.index().0)?;
    let dynstr_index = unique_section_index(elf, b".dynstr")?;
    let (file_offset, file_bytes) = section
        .file_range()
        .ok_or(ElfPageTemplateError::InvalidDynamicMetadata)?;
    if header.kind != SHT_DYNAMIC
        || header.flags != SHF_ALLOC
        || header.address != section.address()
        || header.offset != file_offset
        || header.size != section.size()
        || header.alignment != 8
        || header.entry_size != 16
        || header.link as usize != dynstr_index
        || header.info != 0
        || file_bytes != section.size()
        || dynamic.dynamic_address != section.address()
        || dynamic.dynamic_file_offset != file_offset
        || dynamic.dynamic_file_bytes != file_bytes
        || !section_affine_loadable(elf, section, PF_R)
    {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawSectionHeader {
    name: u32,
    kind: u32,
    flags: u64,
    address: u64,
    offset: u64,
    size: u64,
    link: u32,
    info: u32,
    alignment: u64,
    entry_size: u64,
}

fn raw_section_header(elf: &[u8], index: usize) -> Result<RawSectionHeader, ElfPageTemplateError> {
    let table_start =
        usize::try_from(read_u64(elf, 40)?).map_err(|_| ElfPageTemplateError::SizeOverflow)?;
    let entry_bytes = usize::from(read_u16(elf, 58)?);
    let count = usize::from(read_u16(elf, 60)?);
    if entry_bytes != 64 || index >= count {
        return Err(ElfPageTemplateError::MalformedElf);
    }
    let base = table_start
        .checked_add(
            index
                .checked_mul(entry_bytes)
                .ok_or(ElfPageTemplateError::SizeOverflow)?,
        )
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    let end = base
        .checked_add(entry_bytes)
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    if end > elf.len() {
        return Err(ElfPageTemplateError::MalformedElf);
    }
    Ok(RawSectionHeader {
        name: read_u32(elf, base)?,
        kind: read_u32(elf, base + 4)?,
        flags: read_u64(elf, base + 8)?,
        address: read_u64(elf, base + 16)?,
        offset: read_u64(elf, base + 24)?,
        size: read_u64(elf, base + 32)?,
        link: read_u32(elf, base + 40)?,
        info: read_u32(elf, base + 44)?,
        alignment: read_u64(elf, base + 48)?,
        entry_size: read_u64(elf, base + 56)?,
    })
}

fn validate_formal_relocation_sections(
    file: &object::File<'_>,
    elf: &[u8],
    rela_section: &object::read::Section<'_, '_>,
) -> Result<(), ElfPageTemplateError> {
    let dynsym_index = file
        .sections()
        .filter(|section| section.name_bytes().ok() == Some(b".dynsym".as_slice()))
        .map(|section| section.index().0)
        .collect::<Vec<_>>();
    if dynsym_index.len() != 1 {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    let rela_index = rela_section.index().0;
    let rela_header = raw_section_header(elf, rela_index)?;
    if rela_header.kind != SHT_RELA
        || rela_header.flags != SHF_ALLOC
        || rela_header.entry_size != ELF64_RELA_BYTES
        || rela_header.link as usize != dynsym_index[0]
        || rela_header.info != 0
        || rela_header.alignment != 8
        || rela_header.address != rela_section.address()
        || rela_header.offset
            != rela_section
                .file_range()
                .map(|(offset, _)| offset)
                .unwrap_or(0)
        || rela_header.size != rela_section.size()
    {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    let dynsym_header = raw_section_header(elf, dynsym_index[0])?;
    let dynstr_index = file
        .sections()
        .filter(|section| section.name_bytes().ok() == Some(b".dynstr".as_slice()))
        .map(|section| section.index().0)
        .collect::<Vec<_>>();
    if dynstr_index.len() != 1
        || dynsym_header.kind != SHT_DYNSYM
        || dynsym_header.entry_size != 24
        || dynsym_header.link as usize != dynstr_index[0]
        || dynsym_header.info != 1
    {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }

    let section_count = usize::from(read_u16(elf, 60)?);
    for index in 0..section_count {
        if index == 0 {
            continue;
        }
        let header = raw_section_header(elf, index)?;
        let section = file
            .sections()
            .find(|section| section.index().0 == index)
            .ok_or(ElfPageTemplateError::MalformedElf)?;
        let name = section
            .name_bytes()
            .map_err(|_| ElfPageTemplateError::MalformedElf)?;
        match header.kind {
            SHT_REL | SHT_RELR => return Err(ElfPageTemplateError::InvalidRelocation),
            SHT_RELA if index != rela_index || name != b".rela.dyn" => {
                return Err(ElfPageTemplateError::InvalidRelocation)
            }
            _ => {}
        }
        if (name.ends_with(b".plt") || name.ends_with(b".plt.sec"))
            && matches!(header.kind, SHT_RELA | SHT_REL | SHT_RELR)
        {
            return Err(ElfPageTemplateError::InvalidRelocation);
        }
    }
    Ok(())
}

fn unique_bound_symbol_in_section(
    file: &object::File<'_>,
    name: &[u8],
    section: object::read::SectionIndex,
) -> Result<u64, ElfPageTemplateError> {
    let mut value = None;
    for symbol in file.symbols() {
        if symbol.name_bytes().ok() != Some(name) {
            continue;
        }
        if value.is_some()
            || !symbol.is_global()
            || symbol.is_undefined()
            || symbol.is_common()
            || symbol.section_index() != Some(section)
        {
            return Err(ElfPageTemplateError::InvalidDynamicMetadata);
        }
        value = Some(symbol.address());
    }
    value.ok_or(ElfPageTemplateError::InvalidDynamicMetadata)
}

fn unique_local_hidden_bound_symbol_in_section(
    file: &object::File<'_>,
    elf: &[u8],
    name: &[u8],
    section: object::read::SectionIndex,
) -> Result<u64, ElfPageTemplateError> {
    let mut value = None;
    for symbol in file.symbols() {
        if symbol.name_bytes().ok() != Some(name) {
            continue;
        }
        let raw_hidden = raw_symbol_is_local_hidden(elf, symbol.index().0)?;
        if value.is_some()
            || !symbol.is_local()
            || symbol.is_undefined()
            || symbol.is_common()
            || symbol.section_index() != Some(section)
            || !raw_hidden
        {
            return Err(ElfPageTemplateError::InvalidDynamicMetadata);
        }
        value = Some(symbol.address());
    }
    value.ok_or(ElfPageTemplateError::InvalidDynamicMetadata)
}

fn unique_local_hidden_bound_symbol(
    file: &object::File<'_>,
    elf: &[u8],
    name: &[u8],
) -> Result<u64, ElfPageTemplateError> {
    let mut value = None;
    for symbol in file.symbols() {
        if symbol.name_bytes().ok() != Some(name) {
            continue;
        }
        let raw_hidden = raw_symbol_is_local_hidden(elf, symbol.index().0)?;
        if value.is_some()
            || !symbol.is_local()
            || symbol.is_undefined()
            || symbol.is_common()
            || !raw_hidden
            || matches!(
                symbol.section(),
                SymbolSection::None | SymbolSection::Unknown
            )
        {
            return Err(ElfPageTemplateError::InvalidDynamicMetadata);
        }
        value = Some(symbol.address());
    }
    value.ok_or(ElfPageTemplateError::InvalidDynamicMetadata)
}

fn unique_local_hidden_absolute_symbol(
    file: &object::File<'_>,
    elf: &[u8],
    name: &[u8],
) -> Result<u64, ElfPageTemplateError> {
    let mut value = None;
    for symbol in file.symbols() {
        if symbol.name_bytes().ok() != Some(name) {
            continue;
        }
        let raw_hidden = raw_symbol_is_local_hidden(elf, symbol.index().0)?;
        if value.is_some()
            || !symbol.is_local()
            || symbol.is_undefined()
            || symbol.is_common()
            || symbol.section() != SymbolSection::Absolute
            || !raw_hidden
            || symbol.address() == 0
        {
            return Err(ElfPageTemplateError::InvalidDynamicMetadata);
        }
        value = Some(symbol.address());
    }
    value.ok_or(ElfPageTemplateError::InvalidDynamicMetadata)
}

fn raw_symbol_is_local_hidden(elf: &[u8], index: usize) -> Result<bool, ElfPageTemplateError> {
    const SHT_SYMTAB: u32 = 2;
    let symtab_index = unique_section_index(elf, b".symtab")?;
    let header = raw_section_header(elf, symtab_index)?;
    if header.kind != SHT_SYMTAB || header.entry_size != 24 {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    let offset = header
        .offset
        .checked_add(
            (index as u64)
                .checked_mul(header.entry_size)
                .ok_or(ElfPageTemplateError::SizeOverflow)?,
        )
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    let end = offset
        .checked_add(header.entry_size)
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    if end > header.offset + header.size || end > elf.len() as u64 {
        return Err(ElfPageTemplateError::MalformedElf);
    }
    let offset = usize::try_from(offset).map_err(|_| ElfPageTemplateError::SizeOverflow)?;
    let info = *elf
        .get(offset + 4)
        .ok_or(ElfPageTemplateError::MalformedElf)?;
    let other = *elf
        .get(offset + 5)
        .ok_or(ElfPageTemplateError::MalformedElf)?;
    Ok(info >> 4 == 0 && other & 0x3 == 2)
}

fn unique_section_index(elf: &[u8], name: &[u8]) -> Result<usize, ElfPageTemplateError> {
    let string_table_index = usize::from(read_u16(elf, 62)?);
    let string_table = raw_section_header(elf, string_table_index)?;
    let mut found = None;
    let section_count = usize::from(read_u16(elf, 60)?);
    for index in 0..section_count {
        let header = raw_section_header(elf, index)?;
        let name_offset =
            usize::try_from(header.name).map_err(|_| ElfPageTemplateError::SizeOverflow)?;
        let start = usize::try_from(string_table.offset)
            .map_err(|_| ElfPageTemplateError::SizeOverflow)?
            .checked_add(name_offset)
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        let end = usize::try_from(string_table.offset + string_table.size)
            .map_err(|_| ElfPageTemplateError::SizeOverflow)?;
        if start >= end || start >= elf.len() {
            continue;
        }
        let name_end = elf[start..end.min(elf.len())]
            .iter()
            .position(|byte| *byte == 0)
            .map(|position| start + position)
            .ok_or(ElfPageTemplateError::MalformedElf)?;
        if &elf[start..name_end] == name {
            if found.replace(index).is_some() {
                return Err(ElfPageTemplateError::InvalidDynamicMetadata);
            }
        }
    }
    found.ok_or(ElfPageTemplateError::InvalidDynamicMetadata)
}

fn unique_section<'data>(
    file: &'data object::File<'data>,
    name: &[u8],
) -> Result<object::read::Section<'data, 'data>, ElfPageTemplateError> {
    let mut found = None;
    for section in file.sections() {
        if section.name_bytes().ok() != Some(name) {
            continue;
        }
        if found.is_some() {
            return Err(ElfPageTemplateError::InvalidDynamicMetadata);
        }
        found = Some(section);
    }
    found.ok_or(ElfPageTemplateError::InvalidDynamicMetadata)
}

fn validate_rela_loadability(
    elf: &[u8],
    section: &object::read::Section<'_, '_>,
) -> Result<(), ElfPageTemplateError> {
    let (file_offset, file_bytes) = section
        .file_range()
        .ok_or(ElfPageTemplateError::InvalidDynamicMetadata)?;
    if file_bytes != section.size()
        || section
            .data()
            .map_err(|_| ElfPageTemplateError::MalformedElf)?
            .len() as u64
            != section.size()
    {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    let section_end = section
        .address()
        .checked_add(section.size())
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    let file_end = file_offset
        .checked_add(file_bytes)
        .ok_or(ElfPageTemplateError::SizeOverflow)?;
    let program_headers_offset = read_u64(elf, 32)?;
    let program_header_bytes = read_u16(elf, 54)? as usize;
    let program_header_count = read_u16(elf, 56)? as usize;
    for index in 0..program_header_count {
        let offset = usize::try_from(program_headers_offset)
            .map_err(|_| ElfPageTemplateError::SizeOverflow)?
            .checked_add(
                index
                    .checked_mul(program_header_bytes)
                    .ok_or(ElfPageTemplateError::SizeOverflow)?,
            )
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        if read_u32(elf, offset)? != PT_LOAD {
            continue;
        }
        let flags = read_u32(elf, offset + 4)?;
        let segment_offset = read_u64(elf, offset + 8)?;
        let segment_address = read_u64(elf, offset + 16)?;
        let segment_file_end = segment_offset
            .checked_add(read_u64(elf, offset + 32)?)
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        let segment_end = segment_address
            .checked_add(read_u64(elf, offset + 40)?)
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        if flags == PF_R
            && segment_address <= section.address()
            && section_end <= segment_end
            && segment_offset <= file_offset
            && file_end <= segment_file_end
            && file_offset - segment_offset == section.address() - segment_address
        {
            return Ok(());
        }
    }
    Err(ElfPageTemplateError::InvalidDynamicMetadata)
}

fn section_affine_loadable(
    elf: &[u8],
    section: &object::read::Section<'_, '_>,
    required_flags: u32,
) -> bool {
    let Some((file_offset, file_bytes)) = section.file_range() else {
        return false;
    };
    let Some(file_end) = file_offset.checked_add(file_bytes) else {
        return false;
    };
    let Some(section_end) = section.address().checked_add(section.size()) else {
        return false;
    };
    let Ok(program_headers_offset) = read_u64(elf, 32) else {
        return false;
    };
    let Ok(program_header_bytes) = read_u16(elf, 54) else {
        return false;
    };
    let Ok(program_header_count) = read_u16(elf, 56) else {
        return false;
    };
    for index in 0..usize::from(program_header_count) {
        let Some(offset) = usize::try_from(program_headers_offset)
            .ok()
            .and_then(|start| {
                start.checked_add(index.checked_mul(usize::from(program_header_bytes))?)
            })
        else {
            return false;
        };
        let Ok(kind) = read_u32(elf, offset) else {
            return false;
        };
        if kind != PT_LOAD {
            continue;
        }
        let Ok(flags) = read_u32(elf, offset + 4) else {
            return false;
        };
        if flags != required_flags {
            continue;
        }
        let Ok(segment_offset) = read_u64(elf, offset + 8) else {
            return false;
        };
        let Ok(segment_address) = read_u64(elf, offset + 16) else {
            return false;
        };
        let Ok(segment_file_bytes) = read_u64(elf, offset + 32) else {
            return false;
        };
        let Ok(segment_memory_bytes) = read_u64(elf, offset + 40) else {
            return false;
        };
        let Some(segment_file_end) = segment_offset.checked_add(segment_file_bytes) else {
            return false;
        };
        let Some(segment_end) = segment_address.checked_add(segment_memory_bytes) else {
            return false;
        };
        if segment_offset <= file_offset
            && file_end <= segment_file_end
            && segment_address <= section.address()
            && section_end <= segment_end
            && file_offset - segment_offset == section.address() - segment_address
        {
            return true;
        }
    }
    false
}

fn validate_formal_rw_section(
    elf: &[u8],
    section: &object::read::Section<'_, '_>,
) -> Result<(), ElfPageTemplateError> {
    let flags = match section.flags() {
        SectionFlags::Elf { sh_flags } => sh_flags,
        _ => return Err(ElfPageTemplateError::InvalidDynamicMetadata),
    };
    let (file_offset, file_bytes) = section
        .file_range()
        .ok_or(ElfPageTemplateError::InvalidDynamicMetadata)?;
    if flags & (SHF_ALLOC | SHF_WRITE | SHF_EXECINSTR) != SHF_ALLOC | SHF_WRITE
        || file_bytes != section.size()
        || section
            .data()
            .map_err(|_| ElfPageTemplateError::MalformedElf)?
            .len() as u64
            != section.size()
        || !section_affine_loadable(elf, section, PF_R | PF_W)
        || file_offset.checked_add(file_bytes).is_none()
    {
        return Err(ElfPageTemplateError::InvalidDynamicMetadata);
    }
    Ok(())
}

fn validate_formal_relocations(
    file: &object::File<'_>,
    elf: &[u8],
    dynamic: Option<DynamicFacts>,
) -> Result<(), ElfPageTemplateError> {
    let mut relocation_sections = Vec::new();
    for section in file.sections() {
        if section.relocations().next().is_some() {
            let name = section
                .name_bytes()
                .map_err(|_| ElfPageTemplateError::MalformedElf)?;
            if name != b".rela.dyn" {
                return Err(ElfPageTemplateError::InvalidRelocation);
            }
            relocation_sections.push(section);
        }
    }

    let facts = dynamic.ok_or(ElfPageTemplateError::InvalidDynamicMetadata)?;
    let rela_section = file
        .sections()
        .find(|section| section.name_bytes().ok() == Some(b".rela.dyn".as_slice()))
        .ok_or(ElfPageTemplateError::InvalidRelocation)?;
    if rela_section.address() != facts.rela_address.unwrap_or(0)
        || rela_section.size() != facts.rela_size
        || rela_section.size() != (facts.rela_count as u64) * ELF64_RELA_BYTES
    {
        return Err(ElfPageTemplateError::InvalidRelocation);
    }
    let section_data = rela_section
        .data()
        .map_err(|_| ElfPageTemplateError::MalformedElf)?;
    if section_data.len() as u64 != facts.rela_size {
        return Err(ElfPageTemplateError::InvalidRelocation);
    }

    let image_ranges = load_ranges(elf)?;
    let mut previous_offset = None;
    let mut got_relocation_targeted = false;
    for index in 0..facts.rela_count {
        let offset = index
            .checked_mul(24)
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        let target = read_u64(section_data, offset)?;
        let info = read_u64(section_data, offset + 8)?;
        let addend = i64::from_le_bytes(read_u64(section_data, offset + 16)?.to_le_bytes());
        let symbol = info >> 32;
        let relocation_type = (info & 0xffff_ffff) as u32;
        if symbol != 0
            || relocation_type != R_RISCV_RELATIVE
            || target % 8 != 0
            || previous_offset.is_some_and(|previous| target <= previous)
            || addend < 0
        {
            return Err(ElfPageTemplateError::InvalidRelocation);
        }
        let target_end = target
            .checked_add(8)
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        let target_section = file.sections().find(|section| {
            let name = section.name_bytes().ok();
            let flags = match section.flags() {
                SectionFlags::Elf { sh_flags } => sh_flags,
                _ => 0,
            };
            matches!(name, Some(b".got" | b".data"))
                && flags & (SHF_ALLOC | SHF_WRITE | SHF_EXECINSTR) == SHF_ALLOC | SHF_WRITE
                && section.address() <= target
                && section
                    .address()
                    .checked_add(section.size())
                    .is_some_and(|section_end| target_end <= section_end)
                && section_affine_loadable(elf, section, PF_R | PF_W)
        });
        let Some(target_section) = target_section else {
            return Err(ElfPageTemplateError::InvalidRelocation);
        };
        if target_section
            .data_range(target, 8)
            .map_err(|_| ElfPageTemplateError::MalformedElf)?
            .is_none()
        {
            return Err(ElfPageTemplateError::InvalidRelocation);
        }
        if !file.segments().any(|segment| {
            let SegmentFlags::Elf { p_flags } = segment.flags() else {
                return false;
            };
            let Some(segment_end) = segment.address().checked_add(segment.size()) else {
                return false;
            };
            p_flags & (PF_R | PF_W | PF_X) == PF_R | PF_W
                && segment.address() <= target
                && target_end <= segment_end
        }) {
            return Err(ElfPageTemplateError::InvalidRelocation);
        }
        let addend = addend as u64;
        if !image_ranges
            .iter()
            .any(|(start, end)| addend >= *start && addend < *end)
        {
            return Err(ElfPageTemplateError::InvalidRelocation);
        }
        if target_section.name_bytes().ok() == Some(b".got".as_slice())
            && target < target_section.address().saturating_add(8)
        {
            got_relocation_targeted = true;
        }
        previous_offset = Some(target);
    }

    validate_formal_got(file, elf, facts.dynamic_address, got_relocation_targeted)?;
    Ok(())
}

fn validate_formal_got(
    file: &object::File<'_>,
    elf: &[u8],
    dynamic_address: u64,
    got_relocation_targeted: bool,
) -> Result<(), ElfPageTemplateError> {
    let Some(got) = file
        .sections()
        .find(|section| section.name_bytes().ok() == Some(b".got".as_slice()))
    else {
        return Ok(());
    };
    if got.size() < 8 {
        return Err(ElfPageTemplateError::InvalidGotMetadata);
    }
    if validate_formal_rw_section(elf, &got).is_err()
        || got
            .data_range(got.address(), 8)
            .map_err(|_| ElfPageTemplateError::MalformedElf)?
            .is_none()
    {
        return Err(ElfPageTemplateError::InvalidGotMetadata);
    }
    let mut dynamic_symbols = file
        .symbols()
        .filter(|symbol| symbol.name_bytes().ok() == Some(b"_DYNAMIC".as_slice()));
    let symbol = dynamic_symbols.next();
    let dynamic_section = unique_section(file, b".dynamic")?;
    if dynamic_symbols.next().is_some()
        || symbol.is_none()
        || symbol.is_some_and(|symbol| {
            symbol.address() != dynamic_address
                || symbol.is_undefined()
                || symbol.section_index() != Some(dynamic_section.index())
        })
    {
        return Err(ElfPageTemplateError::InvalidGotMetadata);
    }
    let first = got
        .data_range(got.address(), 8)
        .map_err(|_| ElfPageTemplateError::MalformedElf)?
        .ok_or(ElfPageTemplateError::InvalidGotMetadata)?;
    if u64::from_le_bytes(
        first
            .try_into()
            .map_err(|_| ElfPageTemplateError::MalformedElf)?,
    ) != dynamic_address
        || got_relocation_targeted
    {
        return Err(ElfPageTemplateError::InvalidGotMetadata);
    }
    Ok(())
}

fn load_ranges(elf: &[u8]) -> Result<Vec<(u64, u64)>, ElfPageTemplateError> {
    let program_headers_offset = read_u64(elf, 32)?;
    let program_header_bytes = read_u16(elf, 54)? as usize;
    let program_header_count = read_u16(elf, 56)? as usize;
    let table_start =
        usize::try_from(program_headers_offset).map_err(|_| ElfPageTemplateError::SizeOverflow)?;
    let mut ranges = Vec::new();
    for index in 0..program_header_count {
        let offset = table_start
            .checked_add(
                index
                    .checked_mul(program_header_bytes)
                    .ok_or(ElfPageTemplateError::SizeOverflow)?,
            )
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        if read_u32(elf, offset)? != PT_LOAD {
            continue;
        }
        let address = read_u64(elf, offset + 16)?;
        let size = read_u64(elf, offset + 40)?;
        if size == 0 {
            continue;
        }
        let end = address
            .checked_add(size)
            .ok_or(ElfPageTemplateError::SizeOverflow)?;
        ranges.push((address, end));
    }
    Ok(ranges)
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TrackingAllocator;

    std::thread_local! {
        static TRACK_ALLOCATIONS: Cell<bool> = const { Cell::new(false) };
    }
    static LARGEST_ALLOCATION: AtomicUsize = AtomicUsize::new(0);
    const TEST_ALLOCATION_CEILING: usize = 1024 * 1024;

    #[global_allocator]
    static TEST_ALLOCATOR: TrackingAllocator = TrackingAllocator;

    unsafe impl GlobalAlloc for TrackingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if record_allocation(layout.size()) {
                return std::ptr::null_mut();
            }
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            unsafe { System.dealloc(pointer, layout) }
        }

        unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            if record_allocation(new_size) {
                return std::ptr::null_mut();
            }
            unsafe { System.realloc(pointer, layout, new_size) }
        }
    }

    fn record_allocation(bytes: usize) -> bool {
        if TRACK_ALLOCATIONS.with(Cell::get) {
            LARGEST_ALLOCATION.fetch_max(bytes, Ordering::Relaxed);
            return bytes > TEST_ALLOCATION_CEILING;
        }
        false
    }

    const ELF_HEADER_BYTES: usize = 64;
    const PROGRAM_HEADER_BYTES: usize = 56;
    const SECTION_HEADER_BYTES: usize = 64;
    const SECTION_HEADERS_OFFSET: usize = 0xa000;
    const PT_GNU_RELRO: u32 = 0x6474_e552;
    const RELA_OFFSET: usize = 0x4000;
    const GOT_OFFSET: usize = 0x6000;
    const DATA_OFFSET: usize = 0x7000;
    const DYNAMIC_OFFSET: usize = 0x2800;

    fn dynamic_segment(entries: &[(u64, u64)]) -> Vec<u8> {
        let mut bytes = vec![0u8; entries.len() * 16];
        for (index, (tag, value)) in entries.iter().copied().enumerate() {
            let offset = index * 16;
            bytes[offset..offset + 8].copy_from_slice(&tag.to_le_bytes());
            bytes[offset + 8..offset + 16].copy_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    fn validate_dynamic(entries: &[(u64, u64)]) -> Result<DynamicFacts, ElfPageTemplateError> {
        let bytes = dynamic_segment(entries);
        validate_formal_dynamic(
            &bytes,
            PF_R,
            0,
            0x1000,
            0x1000,
            bytes.len() as u64,
            bytes.len() as u64,
            8,
        )
    }

    #[test]
    fn formal_dynamic_policy_rejects_loader_and_alternate_relocation_tags() {
        for tag in [
            DT_NEEDED,
            DT_PLTGOT,
            DT_PLTRELSZ,
            DT_PLTREL,
            DT_JMPREL,
            DT_TEXTREL,
            DT_REL,
            DT_RELSZ,
            DT_RELENT,
            DT_RELR,
            DT_RELRSZ,
            DT_RELRENT,
        ] {
            assert_eq!(
                validate_dynamic(&[(tag, 1), (DT_NULL, 0)]),
                Err(ElfPageTemplateError::InvalidDynamicMetadata),
                "tag {tag:#x} must remain outside the formal kernel policy"
            );
        }
    }

    #[test]
    fn formal_dynamic_policy_binds_relaent_size_and_relacount() {
        assert_eq!(
            validate_dynamic(&[
                (DT_RELA, 0x2000),
                (DT_RELASZ, ELF64_RELA_BYTES),
                (DT_RELAENT, ELF64_RELA_BYTES),
                (DT_RELACOUNT, 2),
                (DT_NULL, 0),
            ]),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );
        assert_eq!(
            validate_dynamic(&[
                (DT_RELA, 0x2000),
                (DT_RELASZ, ELF64_RELA_BYTES),
                (DT_RELAENT, 16),
                (DT_RELACOUNT, 1),
                (DT_NULL, 0),
            ]),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );
        assert_eq!(
            validate_dynamic(&[(DT_RELA, 0x2000), (DT_RELASZ, 0), (DT_NULL, 0)]),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );
        assert_eq!(
            validate_dynamic(&[
                (DT_RELA, 0x2000),
                (DT_RELASZ, ELF64_RELA_BYTES * 4097),
                (DT_RELAENT, ELF64_RELA_BYTES),
                (DT_RELACOUNT, 4097),
                (DT_NULL, 0),
            ]),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );
    }

    #[test]
    fn formal_dynamic_policy_rejects_duplicate_unsorted_and_truncated_metadata() {
        assert_eq!(
            validate_dynamic(&[(DT_RELA, 0x2000), (DT_RELA, 0x2000), (DT_NULL, 0)]),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );
        assert_eq!(
            validate_dynamic(&[(DT_NULL, 0), (DT_RELA, 0x2000)]),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );
        assert_eq!(
            validate_dynamic(&[(DT_RELA, 0x2000)]),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );
    }

    #[test]
    fn no_relocation_policy_rejects_a_second_dynamic_program_header() {
        let mut elf = formal_fixture();
        let source = elf[ELF_HEADER_BYTES + 3 * PROGRAM_HEADER_BYTES
            ..ELF_HEADER_BYTES + 4 * PROGRAM_HEADER_BYTES]
            .to_vec();
        elf[ELF_HEADER_BYTES + 4 * PROGRAM_HEADER_BYTES
            ..ELF_HEADER_BYTES + 5 * PROGRAM_HEADER_BYTES]
            .copy_from_slice(&source);
        assert_eq!(
            validate_program_headers(&elf, ElfRelocationPolicy::NoRelocations),
            Err(ElfPageTemplateError::UnsupportedProgramHeader)
        );
    }

    pub(crate) fn formal_fixture() -> Vec<u8> {
        let mut elf = vec![0u8; 0xb000];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2;
        elf[5] = 1;
        elf[6] = 1;
        put_u16(&mut elf, 16, 3);
        put_u16(&mut elf, 18, 243);
        put_u32(&mut elf, 20, 1);
        put_u64(&mut elf, 24, 0);
        put_u64(&mut elf, 32, ELF_HEADER_BYTES as u64);
        put_u64(&mut elf, 40, SECTION_HEADERS_OFFSET as u64);
        put_u32(&mut elf, 48, EXPECTED_RISCV_FLAGS);
        put_u16(&mut elf, 52, ELF_HEADER_BYTES as u16);
        put_u16(&mut elf, 54, PROGRAM_HEADER_BYTES as u16);
        put_u16(&mut elf, 56, 5);
        put_u16(&mut elf, 58, SECTION_HEADER_BYTES as u16);
        put_u16(&mut elf, 60, 11);
        put_u16(&mut elf, 62, 8);
        program_header(&mut elf, 0, PF_R | PF_X, 0x1000, 0, 0x1000, 0x1000);
        program_header(&mut elf, 1, PF_R, 0x2000, 0x1000, 0x3000, 0x3000);
        program_header(&mut elf, 2, PF_R | PF_W, 0x5000, 0x4000, 0x4000, 0x4000);
        program_header_at(
            &mut elf,
            3,
            PT_DYNAMIC,
            PF_R,
            DYNAMIC_OFFSET as u64,
            0x1800,
            0x1800,
            192,
            192,
            8,
        );
        program_header_at(&mut elf, 4, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0, 0, 0);
        elf[0x1000] = 0x13;
        put_u64(&mut elf, GOT_OFFSET, 0x1800);
        put_u64(&mut elf, RELA_OFFSET, 0x6000);
        put_u64(&mut elf, RELA_OFFSET + 8, R_RISCV_RELATIVE as u64);
        put_u64(&mut elf, RELA_OFFSET + 16, 0x100);
        put_u64(&mut elf, DYNAMIC_OFFSET, 4);
        put_u64(&mut elf, DYNAMIC_OFFSET + 8, 1);
        put_u64(&mut elf, DYNAMIC_OFFSET + 16, 5);
        put_u64(&mut elf, DYNAMIC_OFFSET + 24, 0x3800);
        put_u64(&mut elf, DYNAMIC_OFFSET + 32, 6);
        put_u64(&mut elf, DYNAMIC_OFFSET + 40, 0x2000);
        put_u64(&mut elf, DYNAMIC_OFFSET + 48, 10);
        put_u64(&mut elf, DYNAMIC_OFFSET + 56, 1);
        put_u64(&mut elf, DYNAMIC_OFFSET + 64, 11);
        put_u64(&mut elf, DYNAMIC_OFFSET + 72, 24);
        put_u64(&mut elf, DYNAMIC_OFFSET + 80, 0x6fff_fef5);
        put_u64(&mut elf, DYNAMIC_OFFSET + 88, 1);
        put_u64(&mut elf, DYNAMIC_OFFSET + 96, 0x6fff_fffb);
        put_u64(&mut elf, DYNAMIC_OFFSET + 104, 0x0800_0000);
        put_u64(&mut elf, DYNAMIC_OFFSET + 112, DT_RELA);
        put_u64(&mut elf, DYNAMIC_OFFSET + 120, 0x3000);
        put_u64(&mut elf, DYNAMIC_OFFSET + 128, DT_RELASZ);
        put_u64(&mut elf, DYNAMIC_OFFSET + 136, 24);
        put_u64(&mut elf, DYNAMIC_OFFSET + 144, DT_RELAENT);
        put_u64(&mut elf, DYNAMIC_OFFSET + 152, 24);
        put_u64(&mut elf, DYNAMIC_OFFSET + 160, DT_RELACOUNT);
        put_u64(&mut elf, DYNAMIC_OFFSET + 168, 1);
        put_u64(&mut elf, DYNAMIC_OFFSET + 176, DT_NULL);
        put_u64(&mut elf, DYNAMIC_OFFSET + 184, 0);

        let shstr = b"\0.text\0.rela.dyn\0.got\0.data\0.dynamic\0.symtab\0.strtab\0.shstrtab\0.dynsym\0.dynstr\0";
        let names = [
            b"_DYNAMIC".as_slice(),
            b"SOS_BOOTSTRAP_MIN_STACK_BYTES".as_slice(),
            b"__formal_image_start".as_slice(),
            b"__formal_image_end".as_slice(),
            b"__formal_rela_dyn_start".as_slice(),
            b"__formal_rela_dyn_end".as_slice(),
            b"__formal_got_start".as_slice(),
            b"__formal_got_end".as_slice(),
            b"__formal_data_start".as_slice(),
            b"__formal_data_end".as_slice(),
            b"__formal_text_start".as_slice(),
            b"__formal_text_end".as_slice(),
            b"__formal_text_bytes".as_slice(),
            b"_start".as_slice(),
        ];
        let mut strtab = vec![0u8];
        let mut name_offsets = Vec::new();
        for name in names {
            name_offsets.push(strtab.len() as u32);
            strtab.extend_from_slice(name);
            strtab.push(0);
        }
        elf[0x9500..0x9500 + shstr.len()].copy_from_slice(shstr);
        elf[0x4800] = 0;
        elf[0x9300..0x9300 + strtab.len()].copy_from_slice(&strtab);
        symbol(&mut elf, 0x9000 + 24, name_offsets[0], 0x10, 5, 0x1800);
        elf[0x9000 + 24 + 4] = 0x11;
        put_u64(&mut elf, 0x9000 + 24 + 16, 1);
        symbol(
            &mut elf,
            0x9000 + 48,
            name_offsets[1],
            0x10,
            0xfff1,
            0x10000,
        );
        for (index, (value, section_index)) in [
            (0, 1),
            (0x8000, 0xfff1),
            (0x3000, 2),
            (0x3018, 2),
            (0x5000, 3),
            (0x5010, 3),
            (0x6000, 4),
            (0x6010, 4),
        ]
        .into_iter()
        .enumerate()
        {
            symbol(
                &mut elf,
                0x9000 + 72 + index * 24,
                name_offsets[index + 2],
                0x10,
                section_index,
                value,
            );
        }
        for index in 0..8 {
            let offset = 0x9000 + 72 + index * 24;
            elf[offset + 4] = 0x00;
            elf[offset + 5] = 0x02;
        }
        symbol(&mut elf, 0x9000 + 264, name_offsets[10], 0x10, 1, 0x1000);
        symbol(&mut elf, 0x9000 + 288, name_offsets[11], 0x10, 1, 0x2000);
        symbol(
            &mut elf,
            0x9000 + 312,
            name_offsets[12],
            0x10,
            0xfff1,
            0x1000,
        );
        elf[0x9000 + 264 + 4] = 0x00;
        elf[0x9000 + 288 + 4] = 0x00;
        elf[0x9000 + 264 + 5] = 0x02;
        elf[0x9000 + 288 + 5] = 0x02;
        elf[0x9000 + 312 + 4] = 0x00;
        elf[0x9000 + 312 + 5] = 0x02;
        symbol(&mut elf, 0x9000 + 336, name_offsets[13], 0x10, 1, 0);
        section(&mut elf, 1, 1, 1, 0, 0x1000, 1, 0x1000, 0x1000, 0);
        section(&mut elf, 2, 4, 7, 2, 0x3000, RELA_OFFSET as u64, 24, 8, 24);
        put_u32(
            &mut elf,
            SECTION_HEADERS_OFFSET + 2 * SECTION_HEADER_BYTES + 40,
            9,
        );
        section(&mut elf, 3, 1, 17, 3, 0x5000, GOT_OFFSET as u64, 16, 8, 0);
        section(&mut elf, 4, 1, 22, 3, 0x6000, DATA_OFFSET as u64, 16, 8, 0);
        section(
            &mut elf,
            5,
            6,
            28,
            2,
            0x1800,
            DYNAMIC_OFFSET as u64,
            192,
            8,
            16,
        );
        put_u32(
            &mut elf,
            SECTION_HEADERS_OFFSET + 5 * SECTION_HEADER_BYTES + 40,
            10,
        );
        section(&mut elf, 6, 2, 37, 0, 0x0, 0x9000, 360, 8, 24);
        section(
            &mut elf,
            7,
            3,
            45,
            0,
            0x0,
            0x9300,
            strtab.len() as u64,
            1,
            0,
        );
        section(&mut elf, 8, 3, 53, 0, 0x0, 0x9500, shstr.len() as u64, 1, 0);
        section(&mut elf, 9, 11, 63, 0, 0x2000, 0x3000, 24, 8, 24);
        put_u32(
            &mut elf,
            SECTION_HEADERS_OFFSET + 9 * SECTION_HEADER_BYTES + 40,
            10,
        );
        put_u32(
            &mut elf,
            SECTION_HEADERS_OFFSET + 9 * SECTION_HEADER_BYTES + 44,
            1,
        );
        section(&mut elf, 10, 3, 71, 0, 0x3800, 0x4800, 1, 1, 0);
        // The strtab is deliberately in the same compact file extent and is referenced by the
        // symbol table's link field; object only needs its bytes for the requested symbol names.
        elf[0x9300..0x9300 + strtab.len()].copy_from_slice(&strtab);
        elf
    }

    fn strict_template(elf: &[u8]) -> Result<ElfPageTemplate, ElfPageTemplateError> {
        build_rv64_pic_page_template(
            elf,
            &[b"SOS_BOOTSTRAP_MIN_STACK_BYTES"],
            ElfRelocationPolicy::FormalKernelSelfRelative,
            PageTemplateBudget {
                final_mapping_limit: 12,
                additional_mapping_count: 2,
                additional_source_bytes: 0,
            },
        )
    }

    fn two_rela_fixture(second_offset: u64) -> Vec<u8> {
        let mut elf = formal_fixture();
        put_u64(&mut elf, RELA_OFFSET + 24, second_offset);
        put_u64(&mut elf, RELA_OFFSET + 32, R_RISCV_RELATIVE as u64);
        put_u64(&mut elf, RELA_OFFSET + 40, 0x100);
        put_u64(&mut elf, DYNAMIC_OFFSET + 136, 48);
        put_u64(&mut elf, DYNAMIC_OFFSET + 168, 2);
        put_u64(
            &mut elf,
            SECTION_HEADERS_OFFSET + 2 * SECTION_HEADER_BYTES + 32,
            48,
        );
        put_u64(&mut elf, 0x9000 + 72 + 3 * 24 + 8, 0x3030);
        elf
    }

    fn program_header(
        elf: &mut [u8],
        index: usize,
        flags: u32,
        offset: u64,
        address: u64,
        file_bytes: u64,
        memory_bytes: u64,
    ) {
        program_header_at(
            elf,
            index,
            PT_LOAD,
            flags,
            offset,
            address,
            address,
            file_bytes,
            memory_bytes,
            0x1000,
        );
    }

    fn program_header_at(
        elf: &mut [u8],
        index: usize,
        kind: u32,
        flags: u32,
        offset: u64,
        address: u64,
        physical: u64,
        file_bytes: u64,
        memory_bytes: u64,
        alignment: u64,
    ) {
        let base = ELF_HEADER_BYTES + index * PROGRAM_HEADER_BYTES;
        put_u32(elf, base, kind);
        put_u32(elf, base + 4, flags);
        put_u64(elf, base + 8, offset);
        put_u64(elf, base + 16, address);
        put_u64(elf, base + 24, physical);
        put_u64(elf, base + 32, file_bytes);
        put_u64(elf, base + 40, memory_bytes);
        put_u64(elf, base + 48, alignment);
    }

    fn symbol(elf: &mut [u8], offset: usize, name: u32, info: u8, section: u16, value: u64) {
        put_u32(elf, offset, name);
        elf[offset + 4] = info;
        put_u16(elf, offset + 6, section);
        put_u64(elf, offset + 8, value);
    }

    fn section(
        elf: &mut [u8],
        index: usize,
        kind: u32,
        name: u32,
        flags: u64,
        address: u64,
        offset: u64,
        size: u64,
        alignment: u64,
        entry_bytes: u64,
    ) {
        let base = SECTION_HEADERS_OFFSET + index * SECTION_HEADER_BYTES;
        put_u32(elf, base, name);
        put_u32(elf, base + 4, kind);
        put_u64(elf, base + 8, flags);
        put_u64(elf, base + 16, address);
        put_u64(elf, base + 24, offset);
        put_u64(elf, base + 32, size);
        if index == 6 {
            put_u32(elf, base + 40, 7);
            put_u32(elf, base + 44, 1);
        }
        put_u64(elf, base + 48, alignment);
        put_u64(elf, base + 56, entry_bytes);
    }

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    fn formal_rela_fixture_is_admitted_by_the_kernel_template() {
        let template = strict_template(&formal_fixture()).unwrap();
        assert_eq!(template.entry_offset, 0);
        assert!(!template.image.is_empty());
    }

    #[test]
    fn preflight_rejects_large_segments_and_excess_loads_before_large_allocation() {
        let mut oversized = formal_fixture();
        put_u64(
            &mut oversized,
            ELF_HEADER_BYTES + 40,
            shared::boot_bundle::MAX_BOOT_BUNDLE_BYTES as u64 + PAGE_BYTES,
        );
        put_u64(
            &mut oversized,
            0x9000 + 72 + 24 + 16,
            shared::boot_bundle::MAX_BOOT_BUNDLE_BYTES as u64 + PAGE_BYTES,
        );
        let parsed = object::File::parse(oversized.as_slice()).unwrap();
        LARGEST_ALLOCATION.store(0, Ordering::Relaxed);
        TRACK_ALLOCATIONS.with(|tracked| tracked.set(true));
        let oversized_result = preflight_load_mappings(
            &parsed,
            PageTemplateBudget {
                final_mapping_limit: 8,
                additional_mapping_count: 2,
                additional_source_bytes: PAGE_BYTES,
            },
            ElfRelocationPolicy::NoRelocations,
        );
        TRACK_ALLOCATIONS.with(|tracked| tracked.set(false));
        assert_eq!(
            oversized_result,
            Err(ElfPageTemplateError::ResourceLimitExceeded)
        );
        assert!(
            LARGEST_ALLOCATION.load(Ordering::Relaxed) <= TEST_ALLOCATION_CEILING,
            "oversized segment triggered a large allocation"
        );

        let mut root_startup_overflow = formal_fixture();
        put_u64(
            &mut root_startup_overflow,
            ELF_HEADER_BYTES + 40,
            shared::boot_bundle::MAX_BOOT_BUNDLE_BYTES as u64,
        );
        put_u64(
            &mut root_startup_overflow,
            0x9000 + 72 + 24 + 16,
            shared::boot_bundle::MAX_BOOT_BUNDLE_BYTES as u64,
        );
        let parsed = object::File::parse(root_startup_overflow.as_slice()).unwrap();
        LARGEST_ALLOCATION.store(0, Ordering::Relaxed);
        TRACK_ALLOCATIONS.with(|tracked| tracked.set(true));
        let root_source_result = preflight_load_mappings(
            &parsed,
            PageTemplateBudget {
                final_mapping_limit: 8,
                additional_mapping_count: 2,
                additional_source_bytes: PAGE_BYTES,
            },
            ElfRelocationPolicy::NoRelocations,
        );
        TRACK_ALLOCATIONS.with(|tracked| tracked.set(false));
        assert_eq!(
            root_source_result,
            Err(ElfPageTemplateError::ResourceLimitExceeded)
        );
        assert!(
            LARGEST_ALLOCATION.load(Ordering::Relaxed) <= TEST_ALLOCATION_CEILING,
            "startup-inclusive source overflow triggered a large allocation"
        );

        let too_many = formal_fixture();
        LARGEST_ALLOCATION.store(0, Ordering::Relaxed);
        TRACK_ALLOCATIONS.with(|tracked| tracked.set(true));
        let count_result = build_rv64_pic_page_template(
            &too_many,
            &[b"SOS_BOOTSTRAP_MIN_STACK_BYTES"],
            ElfRelocationPolicy::FormalKernelSelfRelative,
            PageTemplateBudget {
                final_mapping_limit: 3,
                additional_mapping_count: 2,
                additional_source_bytes: PAGE_BYTES,
            },
        );
        TRACK_ALLOCATIONS.with(|tracked| tracked.set(false));
        assert_eq!(
            count_result,
            Err(ElfPageTemplateError::MappingLimitExceeded)
        );
        assert!(
            LARGEST_ALLOCATION.load(Ordering::Relaxed) <= TEST_ALLOCATION_CEILING,
            "excess load count triggered a large allocation"
        );
    }

    #[test]
    fn formal_linker_bounds_require_entry_alignment_and_allow_aligned_empty_rela() {
        let aligned = [0x3000, 0x3000, 0x5000, 0x5010, 0x6000, 0x6010, 0, 0x8000];
        for index in 0..aligned.len() {
            let mut bounds = aligned;
            bounds[index] += 1;
            assert!(
                !formal_linker_bounds_aligned(
                    bounds[0], bounds[1], bounds[2], bounds[3], bounds[4], bounds[5], bounds[6],
                    bounds[7]
                ),
                "linker bound {index} must be aligned"
            );
        }
        assert!(formal_linker_bounds_aligned(
            0x3000, 0x3000, 0x5000, 0x5010, 0x6000, 0x6010, 0, 0x8000
        ));
        assert!(formal_linker_bounds_aligned(
            0x3008, 0x3008, 0x5008, 0x5018, 0x6008, 0x6018, 0, 0x8008
        ));
    }

    #[test]
    fn formal_template_rejects_misaligned_linker_boundaries() {
        let cases: &[(&str, fn(&mut Vec<u8>))] = &[
            ("GOT start", |elf: &mut Vec<u8>| {
                put_u64(elf, 0x9000 + 72 + 4 * 24 + 16, 0x5001);
                put_u64(
                    elf,
                    SECTION_HEADERS_OFFSET + 3 * SECTION_HEADER_BYTES + 16,
                    0x5001,
                );
                put_u64(
                    elf,
                    SECTION_HEADERS_OFFSET + 3 * SECTION_HEADER_BYTES + 24,
                    0x6001,
                );
                put_u64(
                    elf,
                    SECTION_HEADERS_OFFSET + 3 * SECTION_HEADER_BYTES + 32,
                    15,
                );
                let got0 = read_u64(elf, GOT_OFFSET).unwrap();
                put_u64(elf, GOT_OFFSET + 1, got0);
            }),
            ("GOT end", |elf: &mut Vec<u8>| {
                put_u64(elf, 0x9000 + 72 + 5 * 24 + 16, 0x500f);
                put_u64(
                    elf,
                    SECTION_HEADERS_OFFSET + 3 * SECTION_HEADER_BYTES + 32,
                    15,
                );
            }),
            ("data end", |elf: &mut Vec<u8>| {
                put_u64(elf, 0x9000 + 72 + 7 * 24 + 16, 0x600f);
                put_u64(
                    elf,
                    SECTION_HEADERS_OFFSET + 4 * SECTION_HEADER_BYTES + 32,
                    15,
                );
            }),
            ("RELA start/end", |elf: &mut Vec<u8>| {
                let rela = elf[RELA_OFFSET..RELA_OFFSET + 24].to_vec();
                elf[RELA_OFFSET + 1..RELA_OFFSET + 25].copy_from_slice(&rela);
                put_u64(elf, DYNAMIC_OFFSET + 120, 0x3001);
                put_u64(elf, 0x9000 + 72 + 2 * 24 + 16, 0x3001);
                put_u64(elf, 0x9000 + 72 + 3 * 24 + 16, 0x3019);
                put_u64(
                    elf,
                    SECTION_HEADERS_OFFSET + 2 * SECTION_HEADER_BYTES + 16,
                    0x3001,
                );
                put_u64(
                    elf,
                    SECTION_HEADERS_OFFSET + 2 * SECTION_HEADER_BYTES + 24,
                    RELA_OFFSET as u64 + 1,
                );
            }),
        ];
        for (label, mutate) in cases {
            let mut elf = formal_fixture();
            mutate(&mut elf);
            assert_eq!(
                strict_template(&elf),
                Err(ElfPageTemplateError::InvalidDynamicMetadata),
                "misaligned {label} must be rejected"
            );
        }
    }

    #[test]
    fn formal_text_bytes_requires_exact_local_hidden_absolute_symbol() {
        const TEXT_BYTES_SYMBOL: usize = 0x9000 + 312;
        let cases: &[(&str, fn(&mut Vec<u8>))] = &[
            ("missing", |elf: &mut Vec<u8>| {
                put_u32(elf, TEXT_BYTES_SYMBOL, 0)
            }),
            ("wrong value", |elf: &mut Vec<u8>| {
                put_u64(elf, TEXT_BYTES_SYMBOL + 8, 0x1001)
            }),
            ("nonlocal", |elf: &mut Vec<u8>| {
                elf[TEXT_BYTES_SYMBOL + 4] = 0x10
            }),
            ("default visibility", |elf: &mut Vec<u8>| {
                elf[TEXT_BYTES_SYMBOL + 5] = 0
            }),
        ];
        for (label, mutate) in cases {
            let mut elf = formal_fixture();
            mutate(&mut elf);
            assert_eq!(
                strict_template(&elf),
                Err(ElfPageTemplateError::InvalidDynamicMetadata),
                "{label} text byte symbol must be rejected"
            );
        }
    }

    #[test]
    fn formal_rela_malformed_host_corpus_fails_closed() {
        let cases: &[(&str, fn(&mut Vec<u8>))] = &[
            ("unknown type", |elf: &mut Vec<u8>| {
                put_u64(elf, RELA_OFFSET + 8, 4)
            }),
            ("nonzero symbol", |elf: &mut Vec<u8>| {
                put_u64(elf, RELA_OFFSET + 8, 1u64 << 32 | R_RISCV_RELATIVE as u64)
            }),
            ("misaligned target", |elf: &mut Vec<u8>| {
                put_u64(elf, RELA_OFFSET, 0x6004)
            }),
            ("target outside RW data", |elf: &mut Vec<u8>| {
                put_u64(elf, RELA_OFFSET, 0x4ff8)
            }),
            ("negative addend", |elf: &mut Vec<u8>| {
                put_u64(elf, RELA_OFFSET + 16, u64::MAX)
            }),
            ("addend outside image", |elf: &mut Vec<u8>| {
                put_u64(elf, RELA_OFFSET + 16, 0x8000)
            }),
            ("target addition overflow", |elf: &mut Vec<u8>| {
                put_u64(elf, RELA_OFFSET, u64::MAX - 7)
            }),
            ("got zero", |elf: &mut Vec<u8>| put_u64(elf, GOT_OFFSET, 0)),
        ];
        for (label, mutate) in cases {
            let mut elf = formal_fixture();
            mutate(&mut elf);
            assert!(
                matches!(
                    strict_template(&elf),
                    Err(ElfPageTemplateError::InvalidRelocation)
                        | Err(ElfPageTemplateError::InvalidGotMetadata)
                        | Err(ElfPageTemplateError::SizeOverflow)
                ),
                "{label} must be rejected"
            );
        }
        for (label, second_offset) in [("duplicate target", 0x6000), ("unsorted target", 0x5000)] {
            assert_eq!(
                strict_template(&two_rela_fixture(second_offset)),
                Err(ElfPageTemplateError::InvalidRelocation),
                "{label} must be rejected"
            );
        }
        let mut forged_bound = formal_fixture();
        put_u64(&mut forged_bound, 0x9000 + 72 + 24 + 8, 0x7000);
        assert_eq!(
            strict_template(&forged_bound),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );

        let mut unmapped_rela = formal_fixture();
        put_u64(&mut unmapped_rela, DYNAMIC_OFFSET + 120, 0x9000);
        put_u64(&mut unmapped_rela, 0x9000 + 72 + 2 * 24 + 8, 0x9000);
        put_u64(&mut unmapped_rela, 0x9000 + 72 + 3 * 24 + 8, 0x9018);
        put_u64(
            &mut unmapped_rela,
            SECTION_HEADERS_OFFSET + 2 * SECTION_HEADER_BYTES + 16,
            0x9000,
        );
        assert_eq!(
            strict_template(&unmapped_rela),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );

        let mut writable_rela = formal_fixture();
        put_u32(
            &mut writable_rela,
            ELF_HEADER_BYTES + PROGRAM_HEADER_BYTES + 4,
            PF_R | PF_W,
        );
        assert_eq!(
            strict_template(&writable_rela),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );

        let mut unbound_symbol = formal_fixture();
        put_u16(&mut unbound_symbol, 0x9000 + 72 + 6, 0xfff1);
        assert_eq!(
            strict_template(&unbound_symbol),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );

        let mut duplicate_dynamic_symbol = formal_fixture();
        put_u32(&mut duplicate_dynamic_symbol, 0x9000 + 48, 1);
        assert_eq!(
            strict_template(&duplicate_dynamic_symbol),
            Err(ElfPageTemplateError::InvalidGotMetadata)
        );

        let mut duplicate_bound = formal_fixture();
        put_u32(&mut duplicate_bound, 0x9000 + 48, 40);
        assert_eq!(
            strict_template(&duplicate_bound),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );

        let mut undefined_bound = formal_fixture();
        put_u16(&mut undefined_bound, 0x9000 + 72 + 24 + 6, 0);
        assert_eq!(
            strict_template(&undefined_bound),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );

        let mut global_bound = formal_fixture();
        global_bound[0x9000 + 72 + 4] = 0x10;
        assert_eq!(
            strict_template(&global_bound),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );

        let mut default_visibility_bound = formal_fixture();
        default_visibility_bound[0x9000 + 72 + 5] = 0;
        assert_eq!(
            strict_template(&default_visibility_bound),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );

        let mut missing_dynamic = formal_fixture();
        put_u32(
            &mut missing_dynamic,
            ELF_HEADER_BYTES + 3 * PROGRAM_HEADER_BYTES,
            1,
        );
        assert_eq!(
            strict_template(&missing_dynamic),
            Err(ElfPageTemplateError::InvalidDynamicMetadata)
        );

        let mut relro = formal_fixture();
        put_u32(
            &mut relro,
            ELF_HEADER_BYTES + 4 * PROGRAM_HEADER_BYTES,
            PT_GNU_RELRO,
        );
        assert_eq!(
            strict_template(&relro),
            Err(ElfPageTemplateError::UnsupportedProgramHeader)
        );

        for section_index in [3usize, 4usize] {
            let mut split_rw = formal_fixture();
            put_u64(
                &mut split_rw,
                SECTION_HEADERS_OFFSET + section_index * SECTION_HEADER_BYTES + 24,
                if section_index == 3 {
                    GOT_OFFSET as u64 + 1
                } else {
                    DATA_OFFSET as u64 + 1
                },
            );
            assert_eq!(
                strict_template(&split_rw),
                Err(ElfPageTemplateError::InvalidDynamicMetadata)
            );
        }

        for (label, kind) in [
            ("rela is not SHT_RELA", 0),
            ("rela entsize", 1),
            ("rela link", 2),
            ("rela info", 3),
            ("extra relocation section", 4),
            ("rela split file and VA view", 5),
            ("empty extra relocation section", 6),
            ("relr section", 7),
        ] {
            let mut elf = formal_fixture();
            match kind {
                0 => put_u32(
                    &mut elf,
                    SECTION_HEADERS_OFFSET + 2 * SECTION_HEADER_BYTES + 4,
                    SHT_REL,
                ),
                1 => put_u64(
                    &mut elf,
                    SECTION_HEADERS_OFFSET + 2 * SECTION_HEADER_BYTES + 56,
                    16,
                ),
                2 => put_u32(
                    &mut elf,
                    SECTION_HEADERS_OFFSET + 2 * SECTION_HEADER_BYTES + 40,
                    7,
                ),
                3 => put_u32(
                    &mut elf,
                    SECTION_HEADERS_OFFSET + 2 * SECTION_HEADER_BYTES + 44,
                    1,
                ),
                4 => put_u32(
                    &mut elf,
                    SECTION_HEADERS_OFFSET + 9 * SECTION_HEADER_BYTES + 4,
                    SHT_RELA,
                ),
                5 => put_u64(
                    &mut elf,
                    SECTION_HEADERS_OFFSET + 2 * SECTION_HEADER_BYTES + 24,
                    RELA_OFFSET as u64 + 1,
                ),
                6 => put_u32(
                    &mut elf,
                    SECTION_HEADERS_OFFSET + 10 * SECTION_HEADER_BYTES + 4,
                    SHT_RELA,
                ),
                7 => put_u32(
                    &mut elf,
                    SECTION_HEADERS_OFFSET + 9 * SECTION_HEADER_BYTES + 4,
                    SHT_RELR,
                ),
                _ => unreachable!(),
            }
            assert!(
                matches!(
                    strict_template(&elf),
                    Err(ElfPageTemplateError::InvalidDynamicMetadata)
                        | Err(ElfPageTemplateError::InvalidRelocation)
                        | Err(ElfPageTemplateError::MalformedElf)
                ),
                "{label} must be rejected"
            );
        }
    }
}
