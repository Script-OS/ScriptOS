//! Canonical package-content requirements table (v1).
//!
//! This module deliberately contains no resolver or authority.  The parser borrows the
//! canonical bytes and the encoder accepts only already ordered, authority-free records.

pub const MAGIC: [u8; 8] = *b"SOSCREQ1";
pub const SCHEMA_MAJOR: u16 = 1;
pub const HEADER_BYTES: usize = 24;
pub const RECORD_BYTES: usize = 160;
pub const MAX_RECORDS: usize = 64;
pub const MAX_BYTES: usize = HEADER_BYTES + MAX_RECORDS * RECORD_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RecordKind {
    RuntimeCode = 1,
    Resource = 2,
}

impl RecordKind {
    pub const fn from_raw(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::RuntimeCode),
            2 => Some(Self::Resource),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PackageVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl PackageVersion {
    pub const MAX: Self = Self {
        major: u32::MAX,
        minor: u32::MAX,
        patch: u32::MAX,
    };

    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    pub const fn successor(self) -> Option<Self> {
        if self.patch != u32::MAX {
            Some(Self::new(self.major, self.minor, self.patch + 1))
        } else if self.minor != u32::MAX {
            Some(Self::new(self.major, self.minor + 1, 0))
        } else if self.major != u32::MAX {
            Some(Self::new(self.major + 1, 0, 0))
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionRange {
    pub minimum: PackageVersion,
    pub exclusive_maximum: Option<PackageVersion>,
}

impl VersionRange {
    pub const fn new(minimum: PackageVersion, exclusive_maximum: Option<PackageVersion>) -> Self {
        Self {
            minimum,
            exclusive_maximum,
        }
    }

    pub const fn exact(version: PackageVersion) -> Self {
        Self::new(version, version.successor())
    }

    pub fn contains(self, version: PackageVersion) -> bool {
        if version < self.minimum {
            return false;
        }
        match self.exclusive_maximum {
            Some(maximum) => version < maximum,
            None => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackageContentRequirement {
    pub slot: u32,
    pub kind: RecordKind,
    pub optional: bool,
    pub provider_package_id: [u8; 32],
    pub version: VersionRange,
    pub abi_contract: [u8; 32],
    pub symbol_version_set_digest: [u8; 32],
    pub optional_revision_pin: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageRequirementsError {
    TooShort,
    TooManyBytes,
    BadMagic,
    UnsupportedSchema,
    BadHeader,
    LengthMismatch,
    TooManyRecords,
    BadRecordBytes,
    ReservedNonZero,
    UnknownKind,
    InvalidFlags,
    ZeroSlot,
    UnorderedSlot,
    ZeroIdentity,
    InvalidRange,
    NonCanonicalUpper,
    InvalidSymbolDigest,
    OutputTooSmall,
}

pub struct PackageContentRequirements<'a> {
    bytes: &'a [u8],
    count: usize,
}

impl<'a> PackageContentRequirements<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, PackageRequirementsError> {
        if bytes.len() < HEADER_BYTES {
            return Err(PackageRequirementsError::TooShort);
        }
        if bytes.len() > MAX_BYTES {
            return Err(PackageRequirementsError::TooManyBytes);
        }
        if bytes[0..8] != MAGIC {
            return Err(PackageRequirementsError::BadMagic);
        }
        if read_u16(bytes, 8) != SCHEMA_MAJOR {
            return Err(PackageRequirementsError::UnsupportedSchema);
        }
        if read_u16(bytes, 10) as usize != HEADER_BYTES {
            return Err(PackageRequirementsError::BadHeader);
        }
        let total = read_u32(bytes, 12) as usize;
        let count = read_u32(bytes, 16) as usize;
        if count > MAX_RECORDS {
            return Err(PackageRequirementsError::TooManyRecords);
        }
        if read_u16(bytes, 20) as usize != RECORD_BYTES {
            return Err(PackageRequirementsError::BadRecordBytes);
        }
        if read_u16(bytes, 22) != 0 {
            return Err(PackageRequirementsError::ReservedNonZero);
        }
        let expected = HEADER_BYTES + count * RECORD_BYTES;
        if total != expected || total != bytes.len() {
            return Err(PackageRequirementsError::LengthMismatch);
        }
        let mut previous = 0;
        let mut index = 0;
        while index < count {
            let start = HEADER_BYTES + index * RECORD_BYTES;
            let record = decode_record(&bytes[start..start + RECORD_BYTES])?;
            validate_record(&record, previous)?;
            previous = record.slot;
            index += 1;
        }
        Ok(Self { bytes, count })
    }

    pub const fn len(&self) -> usize {
        self.count
    }

    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    pub fn get(&self, index: usize) -> Option<PackageContentRequirement> {
        if index >= self.count {
            return None;
        }
        let start = HEADER_BYTES + index * RECORD_BYTES;
        // The immutable backing bytes were fully validated by parse.
        decode_record(&self.bytes[start..start + RECORD_BYTES]).ok()
    }
}

pub fn encode(
    records: &[PackageContentRequirement],
    output: &mut [u8],
) -> Result<usize, PackageRequirementsError> {
    let count = records.len();
    if count > MAX_RECORDS {
        return Err(PackageRequirementsError::TooManyRecords);
    }
    let total = HEADER_BYTES + count * RECORD_BYTES;
    if output.len() < total {
        return Err(PackageRequirementsError::OutputTooSmall);
    }
    let mut previous = 0;
    for record in records {
        validate_record(record, previous)?;
        previous = record.slot;
    }
    let mut header = [0u8; HEADER_BYTES];
    header[0..8].copy_from_slice(&MAGIC);
    put_u16(&mut header, 8, SCHEMA_MAJOR);
    put_u16(&mut header, 10, HEADER_BYTES as u16);
    put_u32(&mut header, 12, total as u32);
    put_u32(&mut header, 16, count as u32);
    put_u16(&mut header, 20, RECORD_BYTES as u16);
    output[..HEADER_BYTES].copy_from_slice(&header);
    for (index, record) in records.iter().enumerate() {
        let start = HEADER_BYTES + index * RECORD_BYTES;
        encode_record(record, &mut output[start..start + RECORD_BYTES]);
    }
    Ok(total)
}

fn decode_record(bytes: &[u8]) -> Result<PackageContentRequirement, PackageRequirementsError> {
    if bytes[7] != 0 {
        return Err(PackageRequirementsError::ReservedNonZero);
    }
    let kind = RecordKind::from_raw(bytes[4]).ok_or(PackageRequirementsError::UnknownKind)?;
    if bytes[5] & !1 != 0 {
        return Err(PackageRequirementsError::InvalidFlags);
    }
    if bytes[6] > 1 || (bytes[6] == 0 && bytes[52..64].iter().any(|byte| *byte != 0)) {
        return Err(PackageRequirementsError::NonCanonicalUpper);
    }
    Ok(PackageContentRequirement {
        slot: read_u32(bytes, 0),
        kind,
        optional: bytes[5] == 1,
        provider_package_id: array32(bytes, 8),
        version: VersionRange::new(
            version(bytes, 40),
            if bytes[6] == 1 {
                Some(version(bytes, 52))
            } else {
                None
            },
        ),
        abi_contract: array32(bytes, 64),
        symbol_version_set_digest: array32(bytes, 96),
        optional_revision_pin: array32(bytes, 128),
    })
}

fn validate_record(
    record: &PackageContentRequirement,
    previous: u32,
) -> Result<(), PackageRequirementsError> {
    if record.slot == 0 {
        return Err(PackageRequirementsError::ZeroSlot);
    }
    if record.slot <= previous {
        return Err(PackageRequirementsError::UnorderedSlot);
    }
    if record.kind == RecordKind::RuntimeCode && record.optional {
        return Err(PackageRequirementsError::InvalidFlags);
    }
    if all_zero(&record.provider_package_id) || all_zero(&record.abi_contract) {
        return Err(PackageRequirementsError::ZeroIdentity);
    }
    if (record.kind == RecordKind::RuntimeCode) == all_zero(&record.symbol_version_set_digest) {
        return Err(PackageRequirementsError::InvalidSymbolDigest);
    }
    if let Some(maximum) = record.version.exclusive_maximum {
        if record.version.minimum >= maximum {
            return Err(PackageRequirementsError::InvalidRange);
        }
    }
    Ok(())
}

fn encode_record(record: &PackageContentRequirement, out: &mut [u8]) {
    out.fill(0);
    put_u32(out, 0, record.slot);
    out[4] = record.kind as u8;
    out[5] = record.optional as u8;
    out[6] = record.version.exclusive_maximum.is_some() as u8;
    out[8..40].copy_from_slice(&record.provider_package_id);
    put_version(out, 40, record.version.minimum);
    if let Some(upper) = record.version.exclusive_maximum {
        put_version(out, 52, upper);
    }
    out[64..96].copy_from_slice(&record.abi_contract);
    out[96..128].copy_from_slice(&record.symbol_version_set_digest);
    out[128..160].copy_from_slice(&record.optional_revision_pin);
}

fn all_zero(bytes: &[u8; 32]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

fn version(bytes: &[u8], offset: usize) -> PackageVersion {
    PackageVersion::new(
        read_u32(bytes, offset),
        read_u32(bytes, offset + 4),
        read_u32(bytes, offset + 8),
    )
}

fn put_version(bytes: &mut [u8], offset: usize, version: PackageVersion) {
    put_u32(bytes, offset, version.major);
    put_u32(bytes, offset + 4, version.minor);
    put_u32(bytes, offset + 8, version.patch);
}

fn array32(bytes: &[u8], offset: usize) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes[offset..offset + 32]);
    out
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOLDEN: &[u8; 344] =
        include_bytes!("../tests/fixtures/package-content-requirements-v1.bin");

    fn records() -> [PackageContentRequirement; 2] {
        [
            PackageContentRequirement {
                slot: 1,
                kind: RecordKind::RuntimeCode,
                optional: false,
                provider_package_id: [0x11; 32],
                version: VersionRange::new(
                    PackageVersion::new(1, 3, 0),
                    Some(PackageVersion::new(2, 0, 0)),
                ),
                abi_contract: [0x22; 32],
                symbol_version_set_digest: [0x33; 32],
                optional_revision_pin: [0; 32],
            },
            PackageContentRequirement {
                slot: 9,
                kind: RecordKind::Resource,
                optional: true,
                provider_package_id: [0x44; 32],
                version: VersionRange::new(PackageVersion::new(0, 0, 0), None),
                abi_contract: [0x55; 32],
                symbol_version_set_digest: [0; 32],
                optional_revision_pin: [0x66; 32],
            },
        ]
    }

    #[test]
    fn independent_golden_decodes_and_encodes_exactly() {
        let table = PackageContentRequirements::parse(GOLDEN).unwrap();
        assert_eq!(table.len(), 2);
        assert!(!table.is_empty());
        assert_eq!(table.as_bytes(), GOLDEN);
        for (i, record) in records().iter().enumerate() {
            assert_eq!(table.get(i), Some(*record));
        }
        assert_eq!(table.get(2), None);
        assert_eq!(table.get(usize::MAX), None);
        let mut output = [0xa5; 400];
        let len = encode(&records(), &mut output).unwrap();
        assert_eq!(&output[..len], GOLDEN);
        assert!(output[len..].iter().all(|byte| *byte == 0xa5));
        let mut unaligned = [0; 345];
        unaligned[1..].copy_from_slice(GOLDEN);
        assert_eq!(
            PackageContentRequirements::parse(&unaligned[1..])
                .unwrap()
                .get(0),
            Some(records()[0])
        );
    }

    #[test]
    fn every_truncation_and_trailing_bytes_are_rejected() {
        for len in 0..GOLDEN.len() {
            assert!(
                PackageContentRequirements::parse(&GOLDEN[..len]).is_err(),
                "length {len}"
            );
        }
        let mut trailing = [0; 345];
        trailing[..344].copy_from_slice(GOLDEN);
        assert!(PackageContentRequirements::parse(&trailing).is_err());
        put_u32(&mut trailing, 12, 345);
        assert!(PackageContentRequirements::parse(&trailing).is_err());
        assert!(matches!(
            PackageContentRequirements::parse(&[0; MAX_BYTES + 1]),
            Err(PackageRequirementsError::TooManyBytes)
        ));
    }

    #[test]
    fn malformed_header_and_record_bytes_are_rejected() {
        use PackageRequirementsError::*;
        // Offsets and expected errors come from the wire specification.
        let cases: &[(usize, &[u8], PackageRequirementsError)] = &[
            (0, b"X", BadMagic),
            (8, &[2], UnsupportedSchema),
            (10, &[23], BadHeader),
            (12, &[0, 0, 0, 0], LengthMismatch),
            (16, &[1], LengthMismatch),
            (16, &[65], TooManyRecords),
            (16, &[255, 255, 255, 255], TooManyRecords),
            (20, &[159], BadRecordBytes),
            (22, &[1], ReservedNonZero),
            (23, &[1], ReservedNonZero),
            (24, &[0, 0, 0, 0], ZeroSlot),
            (28, &[0], UnknownKind),
            (28, &[3], UnknownKind),
            (29, &[1], InvalidFlags),
            (29, &[128], InvalidFlags),
            (30, &[2], NonCanonicalUpper),
            (31, &[1], ReservedNonZero),
            (32, &[0; 32], ZeroIdentity),
            (88, &[0; 32], ZeroIdentity),
            (120, &[0; 32], InvalidSymbolDigest),
            (76, &[1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0], InvalidRange),
            (76, &[0; 12], InvalidRange),
            (184, &[1, 0, 0, 0], UnorderedSlot),
            (24, &[10, 0, 0, 0], UnorderedSlot),
            (190, &[255], NonCanonicalUpper),
            (236, &[1], NonCanonicalUpper),
            (280, &[1], InvalidSymbolDigest),
        ];
        for (offset, replacement, expected) in cases {
            let mut bytes = *GOLDEN;
            bytes[*offset..*offset + replacement.len()].copy_from_slice(replacement);
            assert_eq!(
                PackageContentRequirements::parse(&bytes).err(),
                Some(*expected),
                "offset {offset}"
            );
        }
    }

    #[test]
    fn encoder_never_writes_on_invalid_record_or_small_output() {
        let base = records();
        let mut invalid = [base[1]; 7];
        invalid[0].slot = 0;
        invalid[1].slot = 1;
        invalid[2].provider_package_id = [0; 32];
        invalid[3].abi_contract = [0; 32];
        invalid[4].symbol_version_set_digest = [1; 32];
        invalid[5].version = VersionRange::new(PackageVersion::MAX, Some(PackageVersion::MAX));
        invalid[6].kind = RecordKind::RuntimeCode;
        for bad in invalid {
            let mut output = [0xa5; 344];
            assert!(encode(&[base[0], bad], &mut output).is_err());
            assert_eq!(output, [0xa5; 344]);
        }
        for len in 0..344 {
            let mut output = [0xa5; 344];
            assert_eq!(
                encode(&base, &mut output[..len]),
                Err(PackageRequirementsError::OutputTooSmall)
            );
            assert_eq!(output, [0xa5; 344]);
        }
    }

    #[test]
    fn empty_and_maximum_tables_are_canonical() {
        let mut output = [0xa5; MAX_BYTES];
        assert_eq!(encode(&[], &mut output), Ok(HEADER_BYTES));
        let empty = PackageContentRequirements::parse(&output[..HEADER_BYTES]).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.get(0), None);
        let mut full = [records()[0]; MAX_RECORDS];
        for (i, record) in full.iter_mut().enumerate() {
            record.slot = i as u32 + 1;
        }
        assert_eq!(encode(&full, &mut output), Ok(MAX_BYTES));
        let table = PackageContentRequirements::parse(&output).unwrap();
        assert_eq!(table.len(), MAX_RECORDS);
        assert_eq!(table.get(63), Some(full[63]));
        output.fill(0xa5);
        assert_eq!(
            encode(&[records()[0]; MAX_RECORDS + 1], &mut output),
            Err(PackageRequirementsError::TooManyRecords)
        );
        assert_eq!(output, [0xa5; MAX_BYTES]);
    }

    #[test]
    fn version_ranges_use_lexicographic_exclusive_bounds() {
        let v = PackageVersion::new;
        for value in [
            v(1, 2, 3),
            v(1, 2, u32::MAX),
            v(1, u32::MAX, u32::MAX),
            PackageVersion::MAX,
        ] {
            let exact = VersionRange::exact(value);
            assert!(exact.contains(value));
            if let Some(next) = value.successor() {
                assert!(!exact.contains(next));
            }
            let mut record = records()[0];
            record.version = exact;
            let mut output = [0; HEADER_BYTES + RECORD_BYTES];
            encode(&[record], &mut output).unwrap();
            assert_eq!(
                PackageContentRequirements::parse(&output).unwrap().get(0),
                Some(record)
            );
        }
        assert_eq!(v(1, 2, u32::MAX).successor(), Some(v(1, 3, 0)));
        assert_eq!(v(1, u32::MAX, u32::MAX).successor(), Some(v(2, 0, 0)));
        assert_eq!(PackageVersion::MAX.successor(), None);
        let bounded = records()[0].version;
        assert!(!bounded.contains(v(1, 2, u32::MAX)));
        assert!(bounded.contains(v(1, 3, 0)));
        assert!(bounded.contains(v(1, u32::MAX, u32::MAX)));
        assert!(!bounded.contains(v(2, 0, 0)));
    }
}
