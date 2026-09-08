//! Canonical ordinary-package service requirements table, version 1.
//!
//! The table only states the exact interface contract a consumer requires.  Provider
//! selection and all authority remain in AssemblyRevision/IPC publication.

pub const MAGIC: [u8; 8] = *b"SOSSREQ1";
pub const SCHEMA_MAJOR: u16 = 1;
pub const HEADER_BYTES: usize = 24;
pub const RECORD_BYTES: usize = 56;
pub const MAX_RECORDS: usize = 64;
pub const MAX_BYTES: usize = HEADER_BYTES + MAX_RECORDS * RECORD_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceRequirement {
    pub interface_id: [u64; 2],
    pub interface_revision: u32,
    pub contract_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    TooShort,
    TooManyBytes,
    BadMagic,
    UnsupportedSchema,
    BadHeader,
    LengthMismatch,
    TooManyRecords,
    BadRecordBytes,
    ReservedNonZero,
    ZeroInterfaceId,
    ZeroRevision,
    ZeroContractDigest,
    UnorderedInterfaceId,
    OutputTooSmall,
}

pub struct PackageServiceRequirements<'a> {
    bytes: &'a [u8],
    count: usize,
}

impl<'a> PackageServiceRequirements<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES {
            return Err(Error::TooShort);
        }
        if bytes.len() > MAX_BYTES {
            return Err(Error::TooManyBytes);
        }
        if bytes[0..8] != MAGIC {
            return Err(Error::BadMagic);
        }
        if read_u16(bytes, 8) != SCHEMA_MAJOR {
            return Err(Error::UnsupportedSchema);
        }
        if read_u16(bytes, 10) as usize != HEADER_BYTES {
            return Err(Error::BadHeader);
        }
        let total = read_u32(bytes, 12) as usize;
        let count = read_u32(bytes, 16) as usize;
        if count > MAX_RECORDS {
            return Err(Error::TooManyRecords);
        }
        if read_u16(bytes, 20) as usize != RECORD_BYTES {
            return Err(Error::BadRecordBytes);
        }
        if read_u16(bytes, 22) != 0 {
            return Err(Error::ReservedNonZero);
        }
        let expected = HEADER_BYTES + count * RECORD_BYTES;
        if total != expected || total != bytes.len() {
            return Err(Error::LengthMismatch);
        }

        let mut previous = [0u64; 2];
        let mut index = 0;
        while index < count {
            let start = HEADER_BYTES + index * RECORD_BYTES;
            let raw = &bytes[start..start + RECORD_BYTES];
            if raw[20..24].iter().any(|byte| *byte != 0) {
                return Err(Error::ReservedNonZero);
            }
            let record = decode_record(raw);
            validate_record(record, previous)?;
            previous = record.interface_id;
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

    pub fn get(&self, index: usize) -> Option<ServiceRequirement> {
        if index >= self.count {
            return None;
        }
        let start = HEADER_BYTES + index * RECORD_BYTES;
        Some(decode_record(&self.bytes[start..start + RECORD_BYTES]))
    }
}

pub fn encode(records: &[ServiceRequirement], output: &mut [u8]) -> Result<usize, Error> {
    let count = records.len();
    if count > MAX_RECORDS {
        return Err(Error::TooManyRecords);
    }
    let total = HEADER_BYTES + count * RECORD_BYTES;
    if output.len() < total {
        return Err(Error::OutputTooSmall);
    }

    let mut previous = [0u64; 2];
    for record in records.iter().copied() {
        validate_record(record, previous)?;
        previous = record.interface_id;
    }

    let mut header = [0u8; HEADER_BYTES];
    header[0..8].copy_from_slice(&MAGIC);
    put_u16(&mut header, 8, SCHEMA_MAJOR);
    put_u16(&mut header, 10, HEADER_BYTES as u16);
    put_u32(&mut header, 12, total as u32);
    put_u32(&mut header, 16, count as u32);
    put_u16(&mut header, 20, RECORD_BYTES as u16);
    output[..HEADER_BYTES].copy_from_slice(&header);
    for (index, record) in records.iter().copied().enumerate() {
        let start = HEADER_BYTES + index * RECORD_BYTES;
        let target = &mut output[start..start + RECORD_BYTES];
        target.fill(0);
        put_u64(target, 0, record.interface_id[0]);
        put_u64(target, 8, record.interface_id[1]);
        put_u32(target, 16, record.interface_revision);
        target[24..56].copy_from_slice(&record.contract_digest);
    }
    Ok(total)
}

fn decode_record(bytes: &[u8]) -> ServiceRequirement {
    let mut contract_digest = [0; 32];
    contract_digest.copy_from_slice(&bytes[24..56]);
    ServiceRequirement {
        interface_id: [read_u64(bytes, 0), read_u64(bytes, 8)],
        interface_revision: read_u32(bytes, 16),
        contract_digest,
    }
}

fn validate_record(record: ServiceRequirement, previous: [u64; 2]) -> Result<(), Error> {
    if record.interface_id == [0; 2] {
        return Err(Error::ZeroInterfaceId);
    }
    if record.interface_revision == 0 {
        return Err(Error::ZeroRevision);
    }
    if record.contract_digest == [0; 32] {
        return Err(Error::ZeroContractDigest);
    }
    if record.interface_id <= previous {
        return Err(Error::UnorderedInterfaceId);
    }
    Ok(())
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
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

#[cfg(test)]
mod tests {
    use super::*;
    const GOLDEN: &[u8; 136] =
        include_bytes!("../tests/fixtures/package-service-requirements-v1.bin");

    fn records() -> [ServiceRequirement; 2] {
        [
            ServiceRequirement {
                interface_id: [0x0102_0304_0506_0708, 1],
                interface_revision: 3,
                contract_digest: [0x11; 32],
            },
            ServiceRequirement {
                interface_id: [0x0102_0304_0506_0708, 2],
                interface_revision: 5,
                contract_digest: [0x22; 32],
            },
        ]
    }

    #[test]
    fn independent_fixture_decodes_and_encodes_every_field() {
        let table = PackageServiceRequirements::parse(GOLDEN).unwrap();
        assert_eq!(table.as_bytes(), GOLDEN);
        assert_eq!(table.len(), 2);
        assert!(!table.is_empty());
        assert_eq!(table.get(0), Some(records()[0]));
        assert_eq!(table.get(1), Some(records()[1]));
        assert_eq!(table.get(2), None);
        assert_eq!(table.get(usize::MAX), None);
        let mut output = [0xa5; 160];
        let len = encode(&records(), &mut output).unwrap();
        assert_eq!(&output[..len], GOLDEN);
        assert!(output[len..].iter().all(|b| *b == 0xa5));
        let mut unaligned = [0; 137];
        unaligned[1..].copy_from_slice(GOLDEN);
        assert_eq!(
            PackageServiceRequirements::parse(&unaligned[1..])
                .unwrap()
                .get(1),
            Some(records()[1])
        );
    }

    #[test]
    fn truncation_trailing_and_malformed_fields_are_rejected() {
        for len in 0..GOLDEN.len() {
            assert!(
                PackageServiceRequirements::parse(&GOLDEN[..len]).is_err(),
                "length {len}"
            );
        }
        let mut trailing = [0; 137];
        trailing[..136].copy_from_slice(GOLDEN);
        assert!(PackageServiceRequirements::parse(&trailing).is_err());
        trailing[12..16].copy_from_slice(&137u32.to_le_bytes());
        assert!(PackageServiceRequirements::parse(&trailing).is_err());
        assert_eq!(
            PackageServiceRequirements::parse(&[0; MAX_BYTES + 1]).err(),
            Some(Error::TooManyBytes)
        );
        use Error::*;
        let cases: &[(usize, &[u8], Error)] = &[
            (0, b"X", BadMagic),
            (8, &[2], UnsupportedSchema),
            (10, &[0], BadHeader),
            (12, &[0], LengthMismatch),
            (16, &[1], LengthMismatch),
            (16, &[65], TooManyRecords),
            (16, &[255; 4], TooManyRecords),
            (20, &[55], BadRecordBytes),
            (22, &[1], ReservedNonZero),
            (23, &[1], ReservedNonZero),
            (24, &[0; 16], ZeroInterfaceId),
            (40, &[0; 4], ZeroRevision),
            (44, &[1], ReservedNonZero),
            (45, &[1], ReservedNonZero),
            (46, &[1], ReservedNonZero),
            (47, &[1], ReservedNonZero),
            (48, &[0; 32], ZeroContractDigest),
            (88, &[1, 0, 0, 0, 0, 0, 0, 0], UnorderedInterfaceId),
            (88, &[0; 8], UnorderedInterfaceId),
        ];
        for (offset, value, error) in cases {
            let mut bad = *GOLDEN;
            bad[*offset..*offset + value.len()].copy_from_slice(value);
            assert_eq!(
                PackageServiceRequirements::parse(&bad).err(),
                Some(*error),
                "offset {offset}"
            );
        }
    }

    #[test]
    fn word_order_is_numeric_not_wire_byte_order() {
        let mut items = [records()[0]; 4];
        // word0 has priority, then word1; 255 sorts before 256 despite their LE bytes.
        for (record, id) in items
            .iter_mut()
            .zip([[0, 256], [255, 255], [255, 256], [256, 0]])
        {
            record.interface_id = id;
        }
        let mut output = [0; HEADER_BYTES + 4 * RECORD_BYTES];
        encode(&items, &mut output).unwrap();
        let table = PackageServiceRequirements::parse(&output).unwrap();
        for (i, item) in items.iter().enumerate() {
            assert_eq!(table.get(i), Some(*item));
        }
        for pair in [[items[2], items[1]], [items[3], items[0]]] {
            assert_eq!(encode(&pair, &mut output), Err(Error::UnorderedInterfaceId));
        }
    }

    #[test]
    fn empty_and_64_records_round_trip_but_65_never_writes() {
        let mut output = [0xa5; MAX_BYTES];
        assert_eq!(encode(&[], &mut output), Ok(HEADER_BYTES));
        let empty = PackageServiceRequirements::parse(&output[..HEADER_BYTES]).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.get(0), None);
        let mut full = [records()[0]; MAX_RECORDS];
        for (i, record) in full.iter_mut().enumerate() {
            record.interface_id = [0, i as u64 + 1];
        }
        assert_eq!(encode(&full, &mut output), Ok(MAX_BYTES));
        let table = PackageServiceRequirements::parse(&output).unwrap();
        assert_eq!(table.len(), 64);
        assert_eq!(table.get(63), Some(full[63]));
        output.fill(0xa5);
        assert_eq!(
            encode(&[records()[0]; 65], &mut output),
            Err(Error::TooManyRecords)
        );
        assert_eq!(output, [0xa5; MAX_BYTES]);
    }

    #[test]
    fn late_invalid_record_and_every_small_output_preserve_all_bytes() {
        let base = records();
        let mut bad = [base[1]; 5];
        bad[0].interface_id = [0; 2];
        bad[1].interface_revision = 0;
        bad[2].contract_digest = [0; 32];
        bad[3].interface_id = base[0].interface_id;
        bad[4].interface_id = [1, 1];
        for record in bad {
            let mut output = [0xa5; 136];
            assert!(encode(&[base[0], record], &mut output).is_err());
            assert_eq!(output, [0xa5; 136]);
        }
        for len in 0..136 {
            let mut output = [0xa5; 136];
            assert_eq!(
                encode(&base, &mut output[..len]),
                Err(Error::OutputTooSmall)
            );
            assert_eq!(output, [0xa5; 136]);
        }
    }
}
