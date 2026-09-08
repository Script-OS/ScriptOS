//! Canonical content ABI contract bytes (v1).
//!
//! This is a bounded, authority-free declaration.  It does not prove that an
//! ELF, object, or resource implements the declared ABI.

use crate::package_requirements::RecordKind;

pub const MAGIC: [u8; 8] = *b"SOSCABI1";
pub const SCHEMA_MAJOR: u16 = 1;
pub const HEADER_BYTES: usize = 24;
pub const MAX_SYMBOLS: usize = 256;
pub const MAX_NAME_BYTES: usize = 256;
pub const MAX_FIELD_BYTES: usize = 8192;
pub const MAX_FIELDS: usize = 6;
pub const MAX_BYTES: usize =
    HEADER_BYTES + MAX_SYMBOLS * (24 + MAX_NAME_BYTES * 2) + MAX_FIELDS * (4 + MAX_FIELD_BYTES);

const RUNTIME_FIELDS: usize = 6;
const RESOURCE_FIELDS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    TooShort,
    TooManyBytes,
    BadMagic,
    UnsupportedSchema,
    BadHeader,
    LengthMismatch,
    TooManySymbols,
    SymbolBytesMismatch,
    TruncatedSymbol,
    InvalidSymbol,
    UnknownKind,
    UnorderedSymbol,
    InvalidFieldCount,
    TruncatedField,
    InvalidField,
    TrailingBytes,
    OutputTooSmall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Symbol<'a> {
    pub name: &'a [u8],
    pub version: &'a [u8],
    pub kind: u8,
    pub alignment: u32,
    pub size: u64,
}

pub struct ContentAbiContract<'a> {
    bytes: &'a [u8],
    kind: RecordKind,
    symbol_count: usize,
    symbols_start: usize,
    symbols_end: usize,
    fields_start: usize,
    field_count: usize,
}

impl<'a> ContentAbiContract<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES {
            return Err(Error::TooShort);
        }
        if bytes.len() > MAX_BYTES {
            return Err(Error::TooManyBytes);
        }
        if bytes[..8] != MAGIC {
            return Err(Error::BadMagic);
        }
        if read_u16(bytes, 8) != SCHEMA_MAJOR {
            return Err(Error::UnsupportedSchema);
        }
        if read_u16(bytes, 10) as usize != HEADER_BYTES || bytes[19] != 0 {
            return Err(Error::BadHeader);
        }
        let total = read_u32(bytes, 12) as usize;
        let symbol_count = read_u16(bytes, 16) as usize;
        let kind = RecordKind::from_raw(bytes[18]).ok_or(Error::UnknownKind)?;
        let symbol_bytes = read_u32(bytes, 20) as usize;
        if symbol_count > MAX_SYMBOLS {
            return Err(Error::TooManySymbols);
        }
        let field_count = match kind {
            RecordKind::RuntimeCode => RUNTIME_FIELDS,
            RecordKind::Resource => RESOURCE_FIELDS,
        };
        if kind == RecordKind::RuntimeCode && symbol_count == 0 {
            return Err(Error::InvalidSymbol);
        }
        if kind == RecordKind::Resource && symbol_count != 0 {
            return Err(Error::InvalidSymbol);
        }
        let symbols_start = HEADER_BYTES;
        let symbols_end = symbols_start
            .checked_add(symbol_bytes)
            .ok_or(Error::LengthMismatch)?;
        if total != bytes.len() || symbols_end > total {
            return Err(Error::LengthMismatch);
        }
        let mut cursor = symbols_start;
        let mut previous: Option<(&[u8], &[u8])> = None;
        for _ in 0..symbol_count {
            let symbol = decode_symbol(bytes, cursor, symbols_end)?;
            let used = 24 + symbol.name.len() + symbol.version.len();
            if let Some((name, version)) = previous {
                if (symbol.name, symbol.version) <= (name, version) {
                    return Err(Error::UnorderedSymbol);
                }
            }
            previous = Some((symbol.name, symbol.version));
            cursor = cursor.checked_add(used).ok_or(Error::LengthMismatch)?;
        }
        if cursor != symbols_end {
            return Err(Error::SymbolBytesMismatch);
        }
        let mut field_cursor = symbols_end;
        for _ in 0..field_count {
            if field_cursor.checked_add(4).ok_or(Error::LengthMismatch)? > bytes.len() {
                return Err(Error::TruncatedField);
            }
            let length = read_u32(bytes, field_cursor) as usize;
            if length == 0 || length > MAX_FIELD_BYTES {
                return Err(Error::InvalidField);
            }
            let start = field_cursor + 4;
            let end = start.checked_add(length).ok_or(Error::LengthMismatch)?;
            let field = bytes.get(start..end).ok_or(Error::TruncatedField)?;
            validate_field(field)?;
            field_cursor = end;
        }
        if field_cursor != bytes.len() {
            return Err(Error::TrailingBytes);
        }
        Ok(Self {
            bytes,
            kind,
            symbol_count,
            symbols_start,
            symbols_end,
            fields_start: symbols_end,
            field_count,
        })
    }

    pub const fn kind(&self) -> RecordKind {
        self.kind
    }

    pub fn symbols(&self) -> impl Iterator<Item = Symbol<'a>> + '_ {
        SymbolIter {
            bytes: self.bytes,
            cursor: self.symbols_start,
            end: self.symbols_end,
            remaining: self.symbol_count,
        }
    }

    pub fn field(&self, index: usize) -> Option<&'a str> {
        if index >= self.field_count {
            return None;
        }
        let mut cursor = self.fields_start;
        for _ in 0..index {
            let length = read_u32(self.bytes, cursor) as usize;
            cursor += 4 + length;
        }
        let length = read_u32(self.bytes, cursor) as usize;
        core::str::from_utf8(&self.bytes[cursor + 4..cursor + 4 + length]).ok()
    }

    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    #[cfg(feature = "package-format")]
    pub fn digest(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS Content ABI Contract v1\0");
        hasher.update(&(self.bytes.len() as u64).to_le_bytes());
        hasher.update(self.bytes);
        *hasher.finalize().as_bytes()
    }
}

struct SymbolIter<'a> {
    bytes: &'a [u8],
    cursor: usize,
    end: usize,
    remaining: usize,
}

impl<'a> Iterator for SymbolIter<'a> {
    type Item = Symbol<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let symbol = decode_symbol(self.bytes, self.cursor, self.end).ok()?;
        self.cursor += 24 + symbol.name.len() + symbol.version.len();
        self.remaining -= 1;
        Some(symbol)
    }
}

pub fn encode<'a>(
    kind: RecordKind,
    symbols: &[Symbol<'a>],
    fields: &[&str],
    output: &mut [u8],
) -> Result<usize, Error> {
    let expected_fields = match kind {
        RecordKind::RuntimeCode => RUNTIME_FIELDS,
        RecordKind::Resource => RESOURCE_FIELDS,
    };
    if symbols.len() > MAX_SYMBOLS {
        return Err(Error::TooManySymbols);
    }
    if kind == RecordKind::RuntimeCode && symbols.is_empty() {
        return Err(Error::InvalidSymbol);
    }
    if kind == RecordKind::Resource && !symbols.is_empty() {
        return Err(Error::InvalidSymbol);
    }
    if fields.len() != expected_fields {
        return Err(Error::InvalidFieldCount);
    }
    let mut symbol_bytes = 0usize;
    let mut previous: Option<(&[u8], &[u8])> = None;
    for symbol in symbols {
        validate_symbol(symbol)?;
        if let Some((name, version)) = previous {
            if (symbol.name, symbol.version) <= (name, version) {
                return Err(Error::UnorderedSymbol);
            }
        }
        previous = Some((symbol.name, symbol.version));
        symbol_bytes = symbol_bytes
            .checked_add(24 + symbol.name.len() + symbol.version.len())
            .ok_or(Error::TooManyBytes)?;
    }
    let mut total = HEADER_BYTES
        .checked_add(symbol_bytes)
        .ok_or(Error::TooManyBytes)?;
    for field in fields {
        validate_field(field.as_bytes())?;
        total = total
            .checked_add(4 + field.len())
            .ok_or(Error::TooManyBytes)?;
    }
    if total > MAX_BYTES {
        return Err(Error::TooManyBytes);
    }
    if output.len() < total {
        return Err(Error::OutputTooSmall);
    }
    output[..total].fill(0);
    output[..8].copy_from_slice(&MAGIC);
    put_u16(output, 8, SCHEMA_MAJOR);
    put_u16(output, 10, HEADER_BYTES as u16);
    put_u32(output, 12, total as u32);
    put_u16(output, 16, symbols.len() as u16);
    output[18] = kind as u8;
    put_u32(output, 20, symbol_bytes as u32);
    let mut cursor = HEADER_BYTES;
    for symbol in symbols {
        put_u16(output, cursor, symbol.name.len() as u16);
        put_u16(output, cursor + 2, symbol.version.len() as u16);
        output[cursor + 4] = symbol.kind;
        put_u32(output, cursor + 8, symbol.alignment);
        put_u64(output, cursor + 16, symbol.size);
        let name_end = cursor + 24 + symbol.name.len();
        output[cursor + 24..name_end].copy_from_slice(symbol.name);
        output[name_end..name_end + symbol.version.len()].copy_from_slice(symbol.version);
        cursor = name_end + symbol.version.len();
    }
    for field in fields {
        put_u32(output, cursor, field.len() as u32);
        cursor += 4;
        output[cursor..cursor + field.len()].copy_from_slice(field.as_bytes());
        cursor += field.len();
    }
    Ok(total)
}

fn decode_symbol<'a>(bytes: &'a [u8], cursor: usize, end: usize) -> Result<Symbol<'a>, Error> {
    if cursor.checked_add(24).ok_or(Error::TruncatedSymbol)? > end {
        return Err(Error::TruncatedSymbol);
    }
    let name_len = read_u16(bytes, cursor) as usize;
    let version_len = read_u16(bytes, cursor + 2) as usize;
    let kind = bytes[cursor + 4];
    if bytes[cursor + 5..cursor + 8]
        .iter()
        .chain(&bytes[cursor + 12..cursor + 16])
        .any(|&v| v != 0)
    {
        return Err(Error::InvalidSymbol);
    }
    let alignment = read_u32(bytes, cursor + 8);
    let size = read_u64(bytes, cursor + 16);
    let total = 24usize
        .checked_add(name_len)
        .and_then(|v| v.checked_add(version_len))
        .ok_or(Error::TruncatedSymbol)?;
    let stop = cursor.checked_add(total).ok_or(Error::TruncatedSymbol)?;
    if stop > end {
        return Err(Error::TruncatedSymbol);
    }
    let symbol = Symbol {
        name: &bytes[cursor + 24..cursor + 24 + name_len],
        version: &bytes[cursor + 24 + name_len..stop],
        kind,
        alignment,
        size,
    };
    validate_symbol(&symbol)?;
    Ok(symbol)
}

fn validate_symbol(symbol: &Symbol<'_>) -> Result<(), Error> {
    if symbol.name.is_empty()
        || symbol.name.len() > MAX_NAME_BYTES
        || symbol.version.is_empty()
        || symbol.version.len() > MAX_NAME_BYTES
        || symbol.name.iter().chain(symbol.version).any(|&v| v == 0)
        || !matches!(symbol.kind, 1 | 2 | 6)
        || symbol.alignment == 0
        || !symbol.alignment.is_power_of_two()
    {
        return Err(Error::InvalidSymbol);
    }
    match symbol.kind {
        2 if symbol.size == 0 && symbol.alignment >= 2 => Ok(()),
        1 | 6 if symbol.size > 0 => Ok(()),
        _ => Err(Error::InvalidSymbol),
    }
}

fn validate_field(bytes: &[u8]) -> Result<(), Error> {
    if bytes.is_empty()
        || bytes.len() > MAX_FIELD_BYTES
        || bytes.iter().any(|&v| v == 0)
        || core::str::from_utf8(bytes).is_err()
    {
        return Err(Error::InvalidField);
    }
    Ok(())
}
fn read_u16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}
fn read_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn read_u64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn put_u16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn put_u32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_u64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime() -> ([u8; MAX_BYTES], usize) {
        let symbols = [Symbol {
            name: b"f",
            version: b"V1",
            kind: 2,
            alignment: 2,
            size: 0,
        }];
        let mut out = [0; MAX_BYTES];
        let len = encode(
            RecordKind::RuntimeCode,
            &symbols,
            &[
                "Definitions",
                "CallingConvention",
                "DataLayout",
                "Ownership",
                "Errors",
                "ConcurrencyAndInitialization",
            ],
            &mut out,
        )
        .unwrap();
        (out, len)
    }

    fn resource() -> ([u8; MAX_BYTES], usize) {
        let mut out = [0; MAX_BYTES];
        let len = encode(
            RecordKind::Resource,
            &[],
            &["Format", "Compatibility", "Interpretation", "Errors"],
            &mut out,
        )
        .unwrap();
        (out, len)
    }

    #[test]
    fn independent_golden_runtime_and_resource_wire() {
        let mut golden = [0u8; 80];
        golden[..8].copy_from_slice(b"SOSCABI1");
        put_u16(&mut golden, 8, 1);
        put_u16(&mut golden, 10, 24);
        put_u32(&mut golden, 12, 80);
        put_u16(&mut golden, 16, 1);
        golden[18] = 1;
        put_u32(&mut golden, 20, 26);
        let p = 24;
        put_u16(&mut golden, p, 1);
        put_u16(&mut golden, p + 2, 1);
        golden[p + 4] = 2;
        put_u32(&mut golden, p + 8, 2);
        golden[p + 24] = b'f';
        golden[p + 25] = b'1';
        let mut c = 50;
        for _ in 0..6 {
            put_u32(&mut golden, c, 1);
            golden[c + 4] = b'x';
            c += 5;
        }
        let parsed = ContentAbiContract::parse(&golden).unwrap();
        assert_eq!(parsed.kind(), RecordKind::RuntimeCode);
        assert_eq!(parsed.symbols().count(), 1);
        assert_eq!(parsed.field(0), Some("x"));
        for n in 0..golden.len() {
            assert!(ContentAbiContract::parse(&golden[..n]).is_err());
            if n >= HEADER_BYTES {
                let mut shortened = golden;
                put_u32(&mut shortened, 12, n as u32);
                assert!(ContentAbiContract::parse(&shortened[..n]).is_err());
            }
        }
        let mut roundtrip = [0xa5; 81];
        let symbol = [Symbol {
            name: b"f",
            version: b"1",
            kind: 2,
            alignment: 2,
            size: 0,
        }];
        assert_eq!(
            encode(RecordKind::RuntimeCode, &symbol, &["x"; 6], &mut roundtrip),
            Ok(80)
        );
        assert_eq!(&roundtrip[..80], &golden);
        assert_eq!(roundtrip[80], 0xa5);
        assert_eq!(parsed.field(6), None);
        let (resource_bytes, resource_len) = resource();
        assert_eq!(
            ContentAbiContract::parse(&resource_bytes[..resource_len])
                .unwrap()
                .kind(),
            RecordKind::Resource
        );
    }

    #[test]
    fn all_reserved_lengths_kind_and_count_are_rejected() {
        let (base, len) = runtime();
        for offset in [19, 29, 30, 31, 36, 37, 38, 39] {
            let mut b = base;
            b[offset] = 1;
            assert!(
                ContentAbiContract::parse(&b[..len]).is_err(),
                "offset {offset}"
            );
        }
        let mut b = base;
        put_u32(&mut b, 20, 25);
        assert!(ContentAbiContract::parse(&b[..len]).is_err());
        let mut b = base;
        put_u16(&mut b, 16, 0);
        assert!(ContentAbiContract::parse(&b[..len]).is_err());
        let mut b = base;
        b[18] = 9;
        assert!(ContentAbiContract::parse(&b[..len]).is_err());
        let (resource_bytes, resource_len) = resource();
        let mut b = resource_bytes;
        put_u16(&mut b, 16, 1);
        assert!(ContentAbiContract::parse(&b[..resource_len]).is_err());
    }

    #[test]
    fn symbol_kind_size_alignment_name_and_order_rules() {
        // Data objects need not have a size divisible by their alignment.
        let valid_data = [
            Symbol {
                name: b"data",
                version: b"1",
                kind: 1,
                alignment: 4,
                size: 3,
            },
            Symbol {
                name: b"tls",
                version: b"1",
                kind: 6,
                alignment: 8,
                size: 8,
            },
        ];
        let mut bytes = [0; 1024];
        let length = encode(RecordKind::RuntimeCode, &valid_data, &["x"; 6], &mut bytes).unwrap();
        assert!(ContentAbiContract::parse(&bytes[..length])
            .unwrap()
            .symbols()
            .eq(valid_data));
        for (kind, alignment, size) in [
            (2, 1, 0),
            (2, 2, 1),
            (1, 1, 0),
            (6, 1, 0),
            (9, 1, 1),
            (1, 3, 1),
        ] {
            let mut out = [0xa5; MAX_BYTES];
            let symbol = [Symbol {
                name: b"x",
                version: b"1",
                kind,
                alignment,
                size,
            }];
            assert!(encode(RecordKind::RuntimeCode, &symbol, &["x"; 6], &mut out).is_err());
            assert_eq!(out, [0xa5; MAX_BYTES]);
        }
        let symbols = [
            Symbol {
                name: b"b",
                version: b"1",
                kind: 2,
                alignment: 2,
                size: 0,
            },
            Symbol {
                name: b"a",
                version: b"1",
                kind: 2,
                alignment: 2,
                size: 0,
            },
        ];
        let mut out = [0; MAX_BYTES];
        assert!(encode(RecordKind::RuntimeCode, &symbols, &["x"; 6], &mut out).is_err());
        let duplicate = [symbols[0], symbols[0]];
        assert!(encode(RecordKind::RuntimeCode, &duplicate, &["x"; 6], &mut out).is_err());
        let nul = [Symbol {
            name: b"x\0",
            version: b"1",
            kind: 2,
            alignment: 2,
            size: 0,
        }];
        assert!(encode(RecordKind::RuntimeCode, &nul, &["x"; 6], &mut out).is_err());
        let (base, len) = runtime();
        let mut parsed_nul = base;
        parsed_nul[50] = 0;
        assert!(ContentAbiContract::parse(&parsed_nul[..len]).is_err());
    }

    #[test]
    fn field_utf8_nul_empty_long_and_trailing_rules_are_rejected() {
        let (base, len) = runtime();
        let mut trailing = [0u8; MAX_BYTES];
        trailing[..len].copy_from_slice(&base[..len]);
        trailing[len] = 1;
        put_u32(&mut trailing, 12, (len + 1) as u32);
        assert!(ContentAbiContract::parse(&trailing[..len + 1]).is_err());
        let mut invalid_utf8 = base;
        invalid_utf8[55] = 0xff;
        assert_eq!(
            ContentAbiContract::parse(&invalid_utf8[..len]).err(),
            Some(Error::InvalidField)
        );
        let mut nul_field = base;
        nul_field[55] = 0;
        assert_eq!(
            ContentAbiContract::parse(&nul_field[..len]).err(),
            Some(Error::InvalidField)
        );
        let symbol = [Symbol {
            name: b"x",
            version: b"1",
            kind: 2,
            alignment: 2,
            size: 0,
        }];
        let mut out = [0xa5; MAX_BYTES];
        assert!(encode(RecordKind::RuntimeCode, &symbol, &[""; 6], &mut out).is_err());
        assert!(encode(RecordKind::RuntimeCode, &symbol, &["\0"; 6], &mut out).is_err());
        let long = [b'x'; MAX_FIELD_BYTES + 1];
        let long = core::str::from_utf8(&long).unwrap();
        assert!(encode(RecordKind::RuntimeCode, &symbol, &[long; 6], &mut out).is_err());
        let mut malformed = base;
        put_u32(&mut malformed, 51, 0);
        assert_eq!(
            ContentAbiContract::parse(&malformed[..len]).err(),
            Some(Error::InvalidField)
        );
    }

    #[test]
    fn encoder_capacity_and_late_failure_leave_output_unchanged() {
        let symbol = [Symbol {
            name: b"x",
            version: b"1",
            kind: 2,
            alignment: 2,
            size: 0,
        }];
        let mut out = [0xa5; 20];
        assert_eq!(
            encode(RecordKind::RuntimeCode, &symbol, &["x"; 6], &mut out),
            Err(Error::OutputTooSmall)
        );
        assert_eq!(out, [0xa5; 20]);
        let mut out = [0xa5; MAX_BYTES];
        let mut fields = ["x"; 6];
        fields[5] = "\0";
        assert!(encode(RecordKind::RuntimeCode, &symbol, &fields, &mut out).is_err());
        assert_eq!(out, [0xa5; MAX_BYTES]);
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn digest_uses_independent_preimage_and_semantics_change_it() {
        let (bytes, len) = runtime();
        let parsed = ContentAbiContract::parse(&bytes[..len]).unwrap();
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS Content ABI Contract v1\0");
        hasher.update(&(len as u64).to_le_bytes());
        hasher.update(&bytes[..len]);
        assert_eq!(parsed.digest(), *hasher.finalize().as_bytes());
        let mut changed = [0; MAX_BYTES];
        let symbol = [Symbol {
            name: b"f",
            version: b"V1",
            kind: 2,
            alignment: 2,
            size: 0,
        }];
        for i in 0..6 {
            let mut fields = [
                "Definitions",
                "CallingConvention",
                "DataLayout",
                "Ownership",
                "Errors",
                "ConcurrencyAndInitialization",
            ];
            fields[i] = "Changed";
            let changed_len =
                encode(RecordKind::RuntimeCode, &symbol, &fields, &mut changed).unwrap();
            assert_ne!(
                parsed.digest(),
                ContentAbiContract::parse(&changed[..changed_len])
                    .unwrap()
                    .digest()
            );
        }
    }
}
