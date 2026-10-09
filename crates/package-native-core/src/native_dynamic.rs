//! Section-independent RV64 dynamic symbol facts and direct-edge checks.
//!
//! This does not validate relocations, executable profiles, ABI contract contents,
//! provenance or package selection. Matching symbols alone never admits an ELF.
use alloc::vec::Vec;
use object::read::elf::{FileHeader, ProgramHeader};
use object::{elf, LittleEndian};
use shared::native_notes::ImportsNote;

const LE: LittleEndian = LittleEndian;
const MAX_SYMBOLS: usize = 4096;
const MAX_STRINGS: usize = 1 << 20;
const MAX_NAME: usize = 256;
const MAX_NEEDED: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Elf,
    Address,
    Dynamic,
    Capacity,
    Allocation,
    String,
    Hash,
    Version,
    Symbol,
    Ambiguous,
    UnversionedImport,
    WeakImport,
    Requirement,
    Provider,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportSymbol<'a> {
    pub dynsym_index: u32,
    pub needed_ordinal: u32,
    pub name: &'a [u8],
    pub version: &'a [u8],
    pub kind: u8,
    pub size: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportSymbol<'a> {
    pub dynsym_index: u32,
    pub name: &'a [u8],
    pub version: &'a [u8],
    pub kind: u8,
    pub size: u64,
    pub value: u64,
    pub default_version: bool,
}

pub struct DynamicSymbols<'a> {
    needed: Vec<&'a [u8]>,
    imports: Vec<ImportSymbol<'a>>,
    exports: Vec<ExportSymbol<'a>>,
    image: Image<'a>,
    tags: Vec<(u64, u64)>,
    symbols: &'a [u8],
}

// A dynamic pointer must name one unambiguous, file-backed PT_LOAD range.
struct Image<'a> {
    raw: &'a [u8],
    loads: Vec<(u64, u64, u64)>,
}
impl<'a> Image<'a> {
    fn at(&self, address: u64, length: usize) -> Result<&'a [u8], Error> {
        let end = address.checked_add(length as u64).ok_or(Error::Address)?;
        let mut found = None;
        for &(va, size, offset) in &self.loads {
            let limit = va.checked_add(size).ok_or(Error::Address)?;
            if address >= va && end <= limit {
                if found.is_some() {
                    return Err(Error::Ambiguous);
                }
                let start = offset.checked_add(address - va).ok_or(Error::Address)?;
                let start = usize::try_from(start).map_err(|_| Error::Address)?;
                let stop = start.checked_add(length).ok_or(Error::Address)?;
                found = Some(self.raw.get(start..stop).ok_or(Error::Address)?);
            } else if address < limit && end > va {
                // A second partial mapping is ambiguous too, even if another
                // LOAD covers the complete requested range.
                return Err(Error::Address);
            }
        }
        found.ok_or(Error::Address)
    }
}

struct Version<'a> {
    index: u16,
    name: &'a [u8],
    needed: Option<u32>,
}

impl<'a> DynamicSymbols<'a> {
    pub(crate) fn tags(&self) -> &[(u64, u64)] {
        &self.tags
    }
    pub(crate) fn tag(&self, kind: u32) -> Option<u64> {
        self.tags
            .iter()
            .find(|&&(t, _)| t == kind as u64)
            .map(|&(_, value)| value)
    }
    pub(crate) fn bytes_at(&self, address: u64, length: usize) -> Result<&'a [u8], Error> {
        self.image.at(address, length)
    }
    pub(crate) fn symbol(&self, index: u32) -> Option<&'a [u8]> {
        self.symbols.chunks_exact(24).nth(index as usize)
    }
    pub fn needed(&self) -> &[&'a [u8]] {
        &self.needed
    }
    pub fn imports(&self) -> &[ImportSymbol<'a>] {
        &self.imports
    }
    pub fn exports(&self) -> &[ExportSymbol<'a>] {
        &self.exports
    }

    pub fn parse(raw: &'a [u8]) -> Result<Self, Error> {
        let header = super::native_elf::rv64_header(raw).map_err(|_| Error::Elf)?;
        let phs = header.program_headers(LE, raw).map_err(|_| Error::Elf)?;
        let mut image = Image {
            raw,
            loads: Vec::new(),
        };
        let mut dynamic = None;
        for ph in phs {
            if ph.p_type(LE) == elf::PT_LOAD {
                let (offset, size, va) = (ph.p_offset(LE), ph.p_filesz(LE), ph.p_vaddr(LE));
                if size > ph.p_memsz(LE)
                    || offset.checked_add(size).is_none()
                    || offset + size > raw.len() as u64
                    || va.checked_add(ph.p_memsz(LE)).is_none()
                {
                    return Err(Error::Address);
                }
                image.loads.try_reserve(1).map_err(|_| Error::Allocation)?;
                image.loads.push((va, size, offset));
            } else if ph.p_type(LE) == elf::PT_DYNAMIC {
                if dynamic.is_some() {
                    return Err(Error::Dynamic);
                }
                dynamic = Some(ph);
            }
        }
        let ph = dynamic.ok_or(Error::Dynamic)?;
        let size = usize::try_from(ph.p_filesz(LE)).map_err(|_| Error::Capacity)?;
        if size == 0 || size % 16 != 0 || size / 16 > MAX_SYMBOLS {
            return Err(Error::Capacity);
        }
        let bytes = image.at(ph.p_vaddr(LE), size)?;
        if bytes.as_ptr() != ph.data(LE, raw).map_err(|_| Error::Address)?.as_ptr()
            || ph.p_memsz(LE) != ph.p_filesz(LE)
        {
            return Err(Error::Dynamic);
        }
        let mut tags = Vec::new();
        let mut needed_offsets = Vec::new();
        let mut ended = false;
        for record in bytes.chunks_exact(16) {
            let (tag, value) = (u64_at(record, 0), u64_at(record, 8));
            if ended {
                if tag != 0 || value != 0 {
                    return Err(Error::Dynamic);
                }
            } else if tag == u64::from(elf::DT_NULL) {
                if value != 0 {
                    return Err(Error::Dynamic);
                }
                ended = true;
            } else if tag == u64::from(elf::DT_NEEDED) {
                if needed_offsets.len() == MAX_NEEDED {
                    return Err(Error::Capacity);
                }
                needed_offsets
                    .try_reserve(1)
                    .map_err(|_| Error::Allocation)?;
                needed_offsets.push(value);
            } else {
                // All non-NEEDED tags are singleton in this symbol profile.
                if tags.iter().any(|&(t, _)| t == tag) {
                    return Err(Error::Dynamic);
                }
                tags.try_reserve(1).map_err(|_| Error::Allocation)?;
                tags.push((tag, value));
            }
        }
        if !ended {
            return Err(Error::Dynamic);
        }
        let get = |tag: u32| {
            tags.iter()
                .find(|&&(t, _)| t == u64::from(tag))
                .map(|&(_, v)| v)
        };
        let required = |tag| get(tag).ok_or(Error::Dynamic);
        let string_len = usize::try_from(required(elf::DT_STRSZ)?).map_err(|_| Error::Capacity)?;
        if string_len == 0 || string_len > MAX_STRINGS {
            return Err(Error::Capacity);
        }
        let strings = image.at(required(elf::DT_STRTAB)?, string_len)?;
        if strings[0] != 0 || strings[string_len - 1] != 0 {
            return Err(Error::String);
        }
        let mut needed = Vec::new();
        for offset in needed_offsets {
            let name = string(strings, offset)?;
            if needed.contains(&name) {
                return Err(Error::Ambiguous);
            }
            needed.try_reserve(1).map_err(|_| Error::Allocation)?;
            needed.push(name);
        }
        // DT_HASH nchain is the standard dynamic symbol-table count. GNU-only
        // hashing is not this profile; never recover this bound from sections.
        let hash_address = required(elf::DT_HASH)?;
        let hash = image.at(hash_address, 8)?;
        let buckets = u32_at(hash, 0) as usize;
        let count = u32_at(hash, 4) as usize;
        if buckets == 0 || buckets > MAX_SYMBOLS || count == 0 || count > MAX_SYMBOLS {
            return Err(Error::Capacity);
        }
        let hash = image.at(hash_address, 8 + (buckets + count) * 4)?;
        if hash[8..]
            .chunks_exact(4)
            .any(|b| u32_at(b, 0) as usize >= count)
        {
            return Err(Error::Hash);
        }
        if required(elf::DT_SYMENT)? != 24 {
            return Err(Error::Symbol);
        }
        let symbols = image.at(required(elf::DT_SYMTAB)?, count * 24)?;
        if symbols[..24].iter().any(|&v| v != 0) {
            return Err(Error::Symbol);
        }
        let versym = get(elf::DT_VERSYM)
            .map(|a| image.at(a, count * 2))
            .transpose()?;
        if versym.is_some_and(|v| u16_at(v, 0) != 0) {
            return Err(Error::Version);
        }
        let mut versions = Vec::new();
        let mut version_ranges = Vec::new();
        let needs = pair(get(elf::DT_VERNEED), get(elf::DT_VERNEEDNUM))?;
        let defs = pair(get(elf::DT_VERDEF), get(elf::DT_VERDEFNUM))?;
        if (needs.is_some() || defs.is_some()) && versym.is_none() {
            return Err(Error::Version);
        }
        if let Some((address, count)) = needs {
            read_versions(
                &image,
                strings,
                address,
                count,
                false,
                &needed,
                &mut versions,
                &mut version_ranges,
            )?;
        }
        if let Some((address, count)) = defs {
            read_versions(
                &image,
                strings,
                address,
                count,
                true,
                &needed,
                &mut versions,
                &mut version_ranges,
            )?;
        }
        version_ranges.sort_unstable();
        if version_ranges.windows(2).any(|w| w[0].1 > w[1].0) {
            return Err(Error::Version);
        }
        let mut imports = Vec::new();
        let mut exports = Vec::new();
        for (index, record) in symbols.chunks_exact(24).enumerate().skip(1) {
            let name = string(strings, u32_at(record, 0) as u64)?;
            let binding = record[4] >> 4;
            let kind = record[4] & 15;
            let visibility = record[5];
            let undefined = u16_at(record, 6) == elf::SHN_UNDEF;
            let value = u64_at(record, 8);
            let size = u64_at(record, 16);
            let raw_version = versym.map_or(1, |v| u16_at(v, index * 2));
            let version_index = raw_version & elf::VERSYM_VERSION;
            let version = versions.iter().find(|v| v.index == version_index);
            if undefined {
                if binding == elf::STB_WEAK {
                    return Err(Error::WeakImport);
                }
                if version_index < 2 {
                    return Err(Error::UnversionedImport);
                }
                if binding != elf::STB_GLOBAL
                    || visibility != 0
                    || value != 0
                    || raw_version != version_index
                    || !supported_kind(kind)
                    || (kind == elf::STT_FUNC && size != 0)
                    || (kind != elf::STT_FUNC && size == 0)
                {
                    return Err(Error::Symbol);
                }
                let version = version.ok_or(Error::Version)?;
                let ordinal = version.needed.ok_or(Error::Version)?;
                imports.try_reserve(1).map_err(|_| Error::Allocation)?;
                imports.push(ImportSymbol {
                    dynsym_index: index as u32,
                    needed_ordinal: ordinal,
                    name,
                    version: version.name,
                    kind,
                    size,
                });
            } else if version_index >= 2 {
                let version = version.ok_or(Error::Version)?;
                if version.needed.is_some()
                    || binding != elf::STB_GLOBAL
                    || !matches!(visibility, elf::STV_DEFAULT | elf::STV_PROTECTED)
                    || !supported_kind(kind)
                    || u16_at(record, 6) >= elf::SHN_LORESERVE
                    || (kind != elf::STT_FUNC && size == 0)
                {
                    return Err(Error::Symbol);
                }
                exports.try_reserve(1).map_err(|_| Error::Allocation)?;
                exports.push(ExportSymbol {
                    dynsym_index: index as u32,
                    name,
                    version: version.name,
                    kind,
                    size,
                    value,
                    default_version: raw_version & elf::VERSYM_HIDDEN == 0,
                });
            } else if raw_version & elf::VERSYM_HIDDEN != 0 {
                return Err(Error::Version);
            }
        }
        // Equal keys are rejected below, so stability has no observable meaning. In-place
        // sorting also avoids a second allocation and the stable sort's mutual recursion in
        // the Native consumer; the existing table limits bound introsort's recursion.
        imports.sort_unstable_by_key(|s| (s.needed_ordinal, s.name, s.version));
        exports.sort_unstable_by_key(|s| (s.name, s.version));
        if imports.windows(2).any(|w| {
            (w[0].needed_ordinal, w[0].name, w[0].version)
                == (w[1].needed_ordinal, w[1].name, w[1].version)
        }) || exports
            .windows(2)
            .any(|w| (w[0].name, w[0].version) == (w[1].name, w[1].version))
        {
            return Err(Error::Ambiguous);
        }
        Ok(Self {
            needed,
            imports,
            exports,
            image,
            tags,
            symbols,
        })
    }

    /// Per-slot semantic projection: deliberately excludes local ELF indices,
    /// SONAME, addresses and provider choice. All cross-object imports are strong.
    pub fn requirement_digest(&self, ordinal: u32) -> Result<[u8; 32], Error> {
        if ordinal as usize >= self.needed.len() {
            return Err(Error::Requirement);
        }
        let selected = || self.imports.iter().filter(|s| s.needed_ordinal == ordinal);
        let count = selected().count();
        let len: usize = 4 + selected()
            .map(|s| 20 + s.name.len() + s.version.len())
            .sum::<usize>();
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS Native Symbol Requirements v1\0");
        hash.update(&(len as u64).to_le_bytes());
        hash.update(&(count as u32).to_le_bytes());
        for s in selected() {
            hash.update(&(s.name.len() as u16).to_le_bytes());
            hash.update(s.name);
            hash.update(&(s.version.len() as u16).to_le_bytes());
            hash.update(s.version);
            hash.update(&[s.kind, 0, 0, 0, 0, 0, 0, 0]);
            hash.update(&s.size.to_le_bytes());
        }
        Ok(*hash.finalize().as_bytes())
    }

    pub fn check_imports_note(&self, note: &ImportsNote<'_>) -> Result<(), Error> {
        if note.len() != self.needed.len() {
            return Err(Error::Requirement);
        }
        for index in 0..note.len() {
            let (ordinal, requirement) = note.get(index).ok_or(Error::Requirement)?;
            if self.requirement_digest(ordinal)? != requirement.symbol_version_set_digest {
                return Err(Error::Requirement);
            }
        }
        Ok(())
    }

    /// Only symbol compatibility against the explicitly supplied direct provider.
    /// PackageId/version/ABI contract/pin/policy and relocations remain separate.
    pub fn check_provider_symbols(&self, ordinal: u32, provider: &Self) -> Result<(), Error> {
        if ordinal as usize >= self.needed.len() {
            return Err(Error::Requirement);
        }
        for import in self.imports.iter().filter(|s| s.needed_ordinal == ordinal) {
            let export = provider
                .exports
                .iter()
                .find(|s| s.name == import.name && s.version == import.version)
                .ok_or(Error::Provider)?;
            if export.kind != import.kind
                || (import.kind != elf::STT_FUNC && export.size != import.size)
            {
                return Err(Error::Provider);
            }
        }
        Ok(())
    }

    /// Check that every used symbol on this edge is covered by the complete
    /// declared contract. Digest/manifest/profile checks remain separate.
    pub fn check_import_contract(
        &self,
        ordinal: u32,
        contract: &shared::content_abi_contract::ContentAbiContract<'_>,
    ) -> Result<(), Error> {
        if ordinal as usize >= self.needed.len()
            || contract.kind() != shared::package_requirements::RecordKind::RuntimeCode
        {
            return Err(Error::Requirement);
        }
        for import in self.imports.iter().filter(|s| s.needed_ordinal == ordinal) {
            let declared = contract
                .symbols()
                .find(|s| s.name == import.name && s.version == import.version)
                .ok_or(Error::Requirement)?;
            if declared.kind != import.kind || declared.size != import.size {
                return Err(Error::Requirement);
            }
        }
        Ok(())
    }
}

fn supported_kind(kind: u8) -> bool {
    matches!(kind, elf::STT_FUNC | elf::STT_OBJECT | elf::STT_TLS)
}
fn pair(address: Option<u64>, count: Option<u64>) -> Result<Option<(u64, usize)>, Error> {
    match (address, count) {
        (None, None) => Ok(None),
        (Some(a), Some(n)) if n > 0 && n <= MAX_SYMBOLS as u64 => Ok(Some((a, n as usize))),
        _ => Err(Error::Version),
    }
}

fn string(bytes: &[u8], offset: u64) -> Result<&[u8], Error> {
    let at = usize::try_from(offset).map_err(|_| Error::String)?;
    let tail = bytes.get(at..).ok_or(Error::String)?;
    let len = tail
        .iter()
        .take(MAX_NAME + 1)
        .position(|&v| v == 0)
        .ok_or(Error::String)?;
    if len == 0 {
        return Err(Error::String);
    }
    Ok(&tail[..len]) // ELF names are byte strings, not normalized UTF8 identifiers.
}
fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn add(a: u64, b: u32, minimum: u32) -> Result<u64, Error> {
    if b < minimum || b % 4 != 0 {
        return Err(Error::Version);
    }
    a.checked_add(b as u64).ok_or(Error::Address)
}
fn elf_hash(name: &[u8]) -> u32 {
    let mut h = 0u32;
    for &b in name {
        h = h.wrapping_shl(4).wrapping_add(b as u32);
        let g = h & 0xf000_0000;
        h ^= g >> 24;
        h &= !g;
    }
    h
}

fn read_versions<'a>(
    image: &Image<'a>,
    strings: &'a [u8],
    mut address: u64,
    count: usize,
    definitions: bool,
    needed: &[&[u8]],
    output: &mut Vec<Version<'a>>,
    ranges: &mut Vec<(u64, u64)>,
) -> Result<(), Error> {
    let header_size = if definitions { 20 } else { 16 };
    let aux_size = if definitions { 8 } else { 16 };
    let mut seen_files = Vec::new();
    let mut aux_total = 0usize;
    for record_index in 0..count {
        let record = image.at(address, header_size)?;
        ranges.try_reserve(1).map_err(|_| Error::Allocation)?;
        ranges.push((
            address,
            address
                .checked_add(header_size as u64)
                .ok_or(Error::Address)?,
        ));
        if u16_at(record, 0) != 1 {
            return Err(Error::Version);
        }
        let n = u16_at(record, if definitions { 6 } else { 2 }) as usize;
        if n == 0 || n > MAX_SYMBOLS {
            return Err(Error::Capacity);
        }
        aux_total += n;
        if aux_total > MAX_SYMBOLS {
            return Err(Error::Capacity);
        }
        let next = u32_at(record, header_size - 4);
        if (record_index + 1 == count) != (next == 0) {
            return Err(Error::Version);
        }
        let next_record = if next == 0 {
            None
        } else {
            Some(add(address, next, header_size as u32)?)
        };
        let mut aux = add(address, u32_at(record, header_size - 8), header_size as u32)?;
        let ordinal = if definitions {
            None
        } else {
            let file = string(strings, u32_at(record, 4) as u64)?;
            let index = needed
                .iter()
                .position(|&name| name == file)
                .ok_or(Error::Version)? as u32;
            if seen_files.contains(&index) {
                return Err(Error::Ambiguous);
            }
            seen_files.try_reserve(1).map_err(|_| Error::Allocation)?;
            seen_files.push(index);
            Some(index)
        };
        for i in 0..n {
            // vn_next/vd_next locate another header, not the end of this
            // header's auxiliary chain. lld may put all headers before auxes.
            let raw = image.at(aux, aux_size)?;
            ranges.try_reserve(1).map_err(|_| Error::Allocation)?;
            ranges.push((aux, aux.checked_add(aux_size as u64).ok_or(Error::Address)?));
            let name = string(strings, u32_at(raw, if definitions { 0 } else { 8 }) as u64)?;
            if !definitions || i == 0 {
                let (index, flags, hash) = if definitions {
                    (u16_at(record, 4), u16_at(record, 2), u32_at(record, 8))
                } else {
                    (u16_at(raw, 6), u16_at(raw, 4), u32_at(raw, 0))
                };
                if hash != elf_hash(name)
                    || index & 0x8000 != 0
                    || flags & !elf::VER_FLG_BASE != 0
                    || (!definitions && flags != 0)
                    || ((flags & elf::VER_FLG_BASE != 0) != (definitions && index == 1))
                    || (index < 2 && !(definitions && flags == elf::VER_FLG_BASE && index == 1))
                {
                    return Err(Error::Version);
                }
                if output.len() == MAX_SYMBOLS {
                    return Err(Error::Capacity);
                }
                if output.iter().any(|v| v.index == index) {
                    return Err(Error::Ambiguous);
                }
                output.try_reserve(1).map_err(|_| Error::Allocation)?;
                output.push(Version {
                    index,
                    name,
                    needed: ordinal,
                });
            }
            let next_aux = u32_at(raw, aux_size - 4);
            if (i + 1 == n) != (next_aux == 0) {
                return Err(Error::Version);
            }
            if next_aux != 0 {
                aux = add(aux, next_aux, aux_size as u32)?;
            }
        }
        if let Some(next) = next_record {
            address = next;
        }
    }
    Ok(())
}
