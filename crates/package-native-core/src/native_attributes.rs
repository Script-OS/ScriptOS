//! Bounded RISC-V `PT_RISCV_ATTRIBUTES` checking for ordinary Native ELF.
//!
//! This validates the attribute envelope and the minimum ISA declaration. It does not
//! prove that machine code obeys the declaration, nor does it inspect section headers.

#[cfg(test)]
use alloc::vec;
#[cfg(test)]
use alloc::vec::Vec;
use object::read::elf::{FileHeader, ProgramHeader};
use object::{elf, LittleEndian};

const ENDIAN: LittleEndian = LittleEndian;
const PT_RISCV_ATTRIBUTES: u32 = 0x7000_0003;
const MAX_ATTRIBUTES_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Error {
    Attributes,
    Isa,
}

pub(crate) fn check(raw: &[u8]) -> Result<(), Error> {
    let header = super::native_elf::rv64_header(raw).map_err(|_| Error::Attributes)?;
    let headers = header
        .program_headers(ENDIAN, raw)
        .map_err(|_| Error::Attributes)?;
    let mut found = None;
    for ph in headers {
        if ph.p_type(ENDIAN) != PT_RISCV_ATTRIBUTES {
            continue;
        }
        if found.is_some() {
            return Err(Error::Attributes);
        }
        let offset = usize::try_from(ph.p_offset(ENDIAN)).map_err(|_| Error::Attributes)?;
        let size = usize::try_from(ph.p_filesz(ENDIAN)).map_err(|_| Error::Attributes)?;
        if ph.p_flags(ENDIAN) != elf::PF_R
            || ph.p_align(ENDIAN) != 1
            || ph.p_vaddr(ENDIAN) != 0
            || ph.p_paddr(ENDIAN) != 0
            || ph.p_filesz(ENDIAN) != ph.p_memsz(ENDIAN)
            || !(1..=MAX_ATTRIBUTES_BYTES).contains(&size)
        {
            return Err(Error::Attributes);
        }
        let end = offset.checked_add(size).ok_or(Error::Attributes)?;
        if end > raw.len() {
            return Err(Error::Attributes);
        }
        found = Some(&raw[offset..end]);
    }
    let bytes = found.ok_or(Error::Attributes)?;
    parse_attributes(bytes)
}

fn parse_attributes(bytes: &[u8]) -> Result<(), Error> {
    if bytes.len() < 12 || bytes[0] != b'A' {
        return Err(Error::Attributes);
    }
    let vendor_len = read_u32(bytes, 1)? as usize;
    let vendor_end = 1usize.checked_add(vendor_len).ok_or(Error::Attributes)?;
    if vendor_end != bytes.len() || vendor_len < 10 || &bytes[5..11] != b"riscv\0" {
        return Err(Error::Attributes);
    }

    let file_start = 11usize;
    let mut cursor = file_start;
    if uleb(bytes, &mut cursor)? != 1 {
        return Err(Error::Attributes);
    }
    let file_len = read_u32(bytes, cursor)? as usize;
    cursor += 4;
    let file_end = file_start.checked_add(file_len).ok_or(Error::Attributes)?;
    if file_end != bytes.len() || cursor > file_end {
        return Err(Error::Attributes);
    }

    let mut last_tag = 0u32;
    let mut arch = None;
    let mut stack_align = 16u32;
    let mut unaligned = 0u32;
    while cursor < file_end {
        let tag = uleb(bytes, &mut cursor)?;
        if tag <= last_tag {
            return Err(Error::Attributes);
        }
        last_tag = tag;
        match tag {
            4 => stack_align = uleb(bytes, &mut cursor)?,
            5 => arch = Some(ntbs(bytes, &mut cursor)?),
            6 => unaligned = uleb(bytes, &mut cursor)?,
            _ => return Err(Error::Attributes),
        }
    }
    if cursor != file_end || stack_align != 16 || unaligned != 0 {
        return Err(Error::Attributes);
    }
    check_arch(arch.ok_or(Error::Isa)?)
}

fn check_arch(bytes: &[u8]) -> Result<(), Error> {
    const BASE: &[u8] = b"rv64i2p1";
    const TOKENS: [&[u8]; 9] = [
        b"m2p0",
        b"a2p1",
        b"c2p0",
        b"zicsr2p0",
        b"zifencei2p0",
        b"zmmul1p0",
        b"zaamo1p0",
        b"zalrsc1p0",
        b"zca1p0",
    ];
    if !bytes.starts_with(BASE) {
        return Err(Error::Isa);
    }
    let rest = &bytes[BASE.len()..];
    if rest.is_empty() {
        return Err(Error::Isa);
    }
    if rest[0] != b'_' {
        return Err(Error::Isa);
    }
    let mut seen = [false; TOKENS.len()];
    let mut has_rvc = false;
    for token in rest[1..].split(|byte| *byte == b'_') {
        if token.is_empty() {
            return Err(Error::Isa);
        }
        let index = TOKENS
            .iter()
            .position(|known| *known == token)
            .ok_or(Error::Isa)?;
        if seen[index] {
            return Err(Error::Isa);
        }
        seen[index] = true;
        if token == b"c2p0" || token == b"zca1p0" {
            has_rvc = true;
        }
    }
    if has_rvc {
        Ok(())
    } else {
        Err(Error::Isa)
    }
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, Error> {
    let end = offset.checked_add(4).ok_or(Error::Attributes)?;
    let value = bytes.get(offset..end).ok_or(Error::Attributes)?;
    Ok(u32::from_le_bytes(
        value.try_into().map_err(|_| Error::Attributes)?,
    ))
}

fn uleb(bytes: &[u8], cursor: &mut usize) -> Result<u32, Error> {
    let start = *cursor;
    let mut value = 0u32;
    for index in 0..5 {
        let byte = *bytes.get(*cursor).ok_or(Error::Attributes)?;
        *cursor += 1;
        if index == 4 && byte & 0xf0 != 0 {
            return Err(Error::Attributes);
        }
        value |= u32::from(byte & 0x7f) << (index * 7);
        if byte & 0x80 == 0 {
            let minimal = if value == 0 {
                1
            } else {
                ((32 - value.leading_zeros() + 6) / 7) as usize
            };
            if *cursor - start != minimal {
                return Err(Error::Attributes);
            }
            return Ok(value);
        }
    }
    Err(Error::Attributes)
}

fn ntbs<'a>(bytes: &'a [u8], cursor: &mut usize) -> Result<&'a [u8], Error> {
    let start = *cursor;
    while let Some(&byte) = bytes.get(*cursor) {
        *cursor += 1;
        if byte == 0 {
            return Ok(&bytes[start..*cursor - 1]);
        }
    }
    Err(Error::Attributes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONSUMER: &[u8] =
        include_bytes!("../../packaging/tests/fixtures/native-content/consumer.elf");
    const CONSUMER_STRIPPED: &[u8] =
        include_bytes!("../../packaging/tests/fixtures/native-content/consumer-no-sections.elf");
    const PROVIDER: &[u8] =
        include_bytes!("../../packaging/tests/fixtures/native-content/provider1.elf");
    const PROVIDER_STRIPPED: &[u8] =
        include_bytes!("../../packaging/tests/fixtures/native-content/provider1-no-sections.elf");

    fn arch_bytes() -> &'static [u8] {
        b"rv64i2p1_m2p0_a2p1_c2p0_zicsr2p0_zifencei2p0_zmmul1p0_zaamo1p0_zalrsc1p0_zca1p0\0"
    }

    fn attrs(file_attributes: &[u8]) -> Vec<u8> {
        let file_len = 1 + 4 + file_attributes.len();
        let vendor_len = 6 + file_len + 4;
        let mut bytes = vec![b'A'];
        bytes.extend_from_slice(&(vendor_len as u32).to_le_bytes());
        bytes.extend_from_slice(b"riscv\0");
        bytes.push(1);
        bytes.extend_from_slice(&(file_len as u32).to_le_bytes());
        bytes.extend_from_slice(file_attributes);
        bytes
    }

    fn valid_attrs() -> Vec<u8> {
        let mut file = vec![5];
        file.extend_from_slice(arch_bytes());
        attrs(&file)
    }

    #[test]
    fn actual_full_and_sectionless_attributes_pass() {
        assert_eq!(check(CONSUMER), Ok(()));
        assert_eq!(check(CONSUMER_STRIPPED), Ok(()));
        assert_eq!(check(PROVIDER), Ok(()));
        assert_eq!(check(PROVIDER_STRIPPED), Ok(()));
    }

    #[test]
    fn envelope_and_length_boundaries_reject() {
        let valid = valid_attrs();
        for end in 0..valid.len() {
            assert_eq!(parse_attributes(&valid[..end]), Err(Error::Attributes));
        }
        let mut bad = valid.clone();
        bad[1] = 0;
        assert_eq!(parse_attributes(&bad), Err(Error::Attributes));
        bad = valid.clone();
        bad[5] = b'X';
        assert_eq!(parse_attributes(&bad), Err(Error::Attributes));
        bad = valid.clone();
        bad[11] = 2;
        assert_eq!(parse_attributes(&bad), Err(Error::Attributes));
    }

    #[test]
    fn attributes_are_strict_and_defaults_are_explicit() {
        let mut explicit = vec![4, 16, 5];
        explicit.extend_from_slice(arch_bytes());
        explicit.extend_from_slice(&[6, 0]);
        assert_eq!(parse_attributes(&attrs(&explicit)), Ok(()));

        for (offset, value) in [(1, 8), (1, 32), (explicit.len() - 1, 1)] {
            let mut bad = explicit.clone();
            bad[offset] = value;
            assert_eq!(parse_attributes(&attrs(&bad)), Err(Error::Attributes));
        }

        for file in [
            [&[4, 15][..], arch_bytes()].concat(),
            [&[6, 1][..], arch_bytes()].concat(),
            [&[7][..], arch_bytes()].concat(),
            [&[4, 16, 4, 16, 5][..], arch_bytes()].concat(),
            [&[4, 0x90, 0, 5][..], arch_bytes()].concat(),
        ] {
            assert_eq!(parse_attributes(&attrs(&file)), Err(Error::Attributes));
        }

        let mut out_of_order = vec![5];
        out_of_order.extend_from_slice(arch_bytes());
        out_of_order.extend_from_slice(&[4, 16]);
        assert_eq!(
            parse_attributes(&attrs(&out_of_order)),
            Err(Error::Attributes)
        );
    }

    #[test]
    fn isa_tokens_versions_and_rvc_are_bounded() {
        for arch in [
            b"rv32i2p1_c2p0\0".as_slice(),
            b"rv64i2p2_c2p0\0".as_slice(),
            b"rv64i2p1_xfoo1p0_c2p0\0".as_slice(),
            b"rv64i2p1_c2p0_c2p0\0".as_slice(),
            b"rv64i2p1_m2p1_c2p0\0".as_slice(),
            b"rv64i2p1_m2p0\0".as_slice(),
        ] {
            assert_eq!(check_arch(&arch[..arch.len() - 1]), Err(Error::Isa));
        }
        assert_eq!(check_arch(b"rv64i2p1_c2p0"), Ok(()));
        assert_eq!(check_arch(b"rv64i2p1_zca1p0"), Ok(()));
    }

    #[test]
    fn program_header_geometry_and_missing_or_duplicate_attributes_reject() {
        let header = super::super::native_elf::rv64_header(CONSUMER).unwrap();
        let phs = header.program_headers(ENDIAN, CONSUMER).unwrap();
        let index = phs
            .iter()
            .position(|p| p.p_type(ENDIAN) == PT_RISCV_ATTRIBUTES)
            .unwrap();
        let at = header.e_phoff(ENDIAN) as usize + index * 56;
        for (offset, value) in [
            (8, u64::MAX),
            (16, 1),
            (24, 1),
            (32, 0),
            (32, 1025),
            (40, 0),
            (48, 4),
        ] {
            let mut bad = CONSUMER.to_vec();
            bad[at + offset..at + offset + 8].copy_from_slice(&value.to_le_bytes());
            assert_eq!(check(&bad), Err(Error::Attributes));
        }
        let mut bad = CONSUMER.to_vec();
        bad[at + 4..at + 8].copy_from_slice(&5u32.to_le_bytes());
        assert_eq!(check(&bad), Err(Error::Attributes));
        bad = CONSUMER.to_vec();
        bad[at..at + 4].fill(0);
        assert_eq!(check(&bad), Err(Error::Attributes));
        bad = CONSUMER.to_vec();
        bad.copy_within(at..at + 56, header.e_phoff(ENDIAN) as usize);
        assert_eq!(check(&bad), Err(Error::Attributes));
        let p = &phs[index];
        let end = (p.p_offset(ENDIAN) + p.p_filesz(ENDIAN)) as usize;
        assert_eq!(check(&CONSUMER[..end - 1]), Err(Error::Attributes));
    }
}
