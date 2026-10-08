//! Immutable Audit batches. RawStore's domain-local Head names the last committed batch;
//! neither an unreferenced object nor these decoded bytes authorize an AuditStream ack.

use crate::audit_record::{InvocationAuditRecord, INVOCATION_AUDIT_RECORD_BYTES};

pub const MAGIC: [u8; 8] = *b"SOSACB01";
pub const REVISION: u16 = 1;
pub const HEADER_BYTES: usize = 192;
/// Audit deliberately uses a smaller bound than RawStore's 256 KiB object maximum. The
/// original Range operation verifies the entire object on each page read during recovery.
pub const MAX_BYTES: usize = 64 * 1024;
const _: () = assert!(MAX_BYTES <= crate::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES as usize);
pub const MAX_RECORDS: usize = (MAX_BYTES - HEADER_BYTES) / INVOCATION_AUDIT_RECORD_BYTES;
pub const MAX_CLOSED_EVENTS: u64 = crate::system_boot::AUDIT_SPOOL_RECORD_CAPACITY;
const HEAD_DOMAIN: &[u8] = b"ScriptOS Audit Checkpoint Head v1\0";

/// Raw session sequence distinguishes new streams even when the signed boot generation is
/// reused after a power loss. It is taken from the original authenticated DescribeSession.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stream {
    pub store_id: [u8; 32],
    pub domain: u64,
    pub workspace: u64,
    pub audit_role: u64,
    pub boot_generation: u64,
    pub raw_session_sequence: u64,
}

impl Stream {
    pub fn is_well_formed(self) -> bool {
        self.store_id != [0; 32]
            && self.domain != 0
            && self.workspace != 0
            && self.audit_role != 0
            && self.boot_generation != 0
            && self.raw_session_sequence != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub stream: Stream,
    pub previous: Option<([u8; 32], u64)>,
    pub base_cut: u64,
    pub cut: u64,
    pub delivered: u32,
    pub withdrawn: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Header,
    Length,
    Record,
    Prefix,
}

pub fn head_key() -> [u8; 32] {
    *blake3::hash(HEAD_DOMAIN).as_bytes()
}

impl Header {
    fn validate_counts(self) -> Result<usize, Error> {
        if !self.stream.is_well_formed()
            || self.previous.is_some_and(|(id, sequence)| {
                id == [0; 32] || sequence == 0 || sequence == u64::MAX
            })
        {
            return Err(Error::Header);
        }
        let closed = u64::from(self.delivered) + u64::from(self.withdrawn);
        if closed == 0
            || closed > MAX_CLOSED_EVENTS
            || self.base_cut.checked_add(closed) != Some(self.cut)
        {
            return Err(Error::Prefix);
        }
        let payload = (self.delivered as usize)
            .checked_mul(INVOCATION_AUDIT_RECORD_BYTES)
            .ok_or(Error::Length)?;
        let total = HEADER_BYTES
            .checked_add(payload)
            .filter(|total| *total <= MAX_BYTES)
            .ok_or(Error::Length)?;
        Ok(total)
    }

    fn validate(self, records: &[u8]) -> Result<usize, Error> {
        let total = self.validate_counts()?;
        if records.len() != total - HEADER_BYTES {
            return Err(Error::Length);
        }
        let mut previous = self.base_cut;
        for bytes in records.chunks_exact(INVOCATION_AUDIT_RECORD_BYTES) {
            previous = check_record(self, bytes, previous)?;
        }
        Ok(total)
    }

    /// Validate the complete records before touching the separate header region. The caller
    /// can use split_at_mut(HEADER_BYTES) on its private spool without copying a second batch.
    pub fn encode_into(
        self,
        output: &mut [u8; HEADER_BYTES],
        records: &[u8],
    ) -> Result<usize, Error> {
        let total = self.validate(records)?;
        output.fill(0);
        output[..8].copy_from_slice(&MAGIC);
        output[8..10].copy_from_slice(&REVISION.to_le_bytes());
        output[10..12].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
        output[12..16].copy_from_slice(&(total as u32).to_le_bytes());
        output[16..48].copy_from_slice(&self.stream.store_id);
        for (offset, word) in [
            (48, self.stream.domain),
            (56, self.stream.workspace),
            (64, self.stream.audit_role),
            (72, self.stream.boot_generation),
            (80, self.stream.raw_session_sequence),
            (88, self.base_cut),
            (96, self.cut),
        ] {
            put_u64(output, offset, word);
        }
        output[104..108].copy_from_slice(&self.delivered.to_le_bytes());
        output[108..112].copy_from_slice(&self.withdrawn.to_le_bytes());
        if let Some((id, sequence)) = self.previous {
            output[112..144].copy_from_slice(&id);
            put_u64(output, 144, sequence);
        }
        Ok(total)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Batch<'a> {
    bytes: &'a [u8],
    header: Header,
    object_id: [u8; 32],
}

impl<'a> Batch<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES || bytes.len() > MAX_BYTES {
            return Err(Error::Length);
        }
        let mut verifier = Verifier::new(bytes[..HEADER_BYTES].try_into().unwrap(), bytes.len())?;
        verifier.push(&bytes[HEADER_BYTES..])?;
        let (header, object_id) = verifier.finish()?;
        Ok(Self {
            bytes,
            header,
            object_id,
        })
    }

    pub const fn header(self) -> Header {
        self.header
    }

    pub const fn as_bytes(self) -> &'a [u8] {
        self.bytes
    }

    /// Exact Raw payload identity only, without a claim or publication fact.
    #[cfg(any(feature = "raw-store-format", feature = "package-format"))]
    pub fn raw_object_id(self) -> [u8; 32] {
        self.object_id
    }
}

/// Incremental verification uses one partial record and hashes exact Raw object bytes. It
/// never retains an owner-window borrow or allocates a second maximum-sized batch.
pub struct Verifier {
    header: Header,
    payload_bytes: usize,
    received: usize,
    previous_sequence: u64,
    record: [u8; INVOCATION_AUDIT_RECORD_BYTES],
    filled: usize,
    hash: blake3::Hasher,
    invalid: bool,
}

impl Verifier {
    pub fn new(bytes: &[u8; HEADER_BYTES], total: usize) -> Result<Self, Error> {
        if total < HEADER_BYTES || total > MAX_BYTES {
            return Err(Error::Length);
        }
        if bytes[..8] != MAGIC
            || bytes[8..10] != REVISION.to_le_bytes()
            || bytes[10..12] != (HEADER_BYTES as u16).to_le_bytes()
            || u32_at(bytes, 12) as usize != total
            || bytes[152..HEADER_BYTES].iter().any(|byte| *byte != 0)
        {
            return Err(Error::Header);
        }
        let previous_id = bytes[112..144].try_into().unwrap();
        let previous_sequence = u64_at(bytes, 144);
        let previous = if previous_id == [0; 32] && previous_sequence == 0 {
            None
        } else {
            Some((previous_id, previous_sequence))
        };
        let header = Header {
            stream: Stream {
                store_id: bytes[16..48].try_into().unwrap(),
                domain: u64_at(bytes, 48),
                workspace: u64_at(bytes, 56),
                audit_role: u64_at(bytes, 64),
                boot_generation: u64_at(bytes, 72),
                raw_session_sequence: u64_at(bytes, 80),
            },
            previous,
            base_cut: u64_at(bytes, 88),
            cut: u64_at(bytes, 96),
            delivered: u32_at(bytes, 104),
            withdrawn: u32_at(bytes, 108),
        };
        if header.validate_counts()? != total {
            return Err(Error::Length);
        }
        let mut hash = blake3::Hasher::new();
        hash.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        hash.update(bytes);
        Ok(Self {
            header,
            payload_bytes: total - HEADER_BYTES,
            received: 0,
            previous_sequence: header.base_cut,
            record: [0; INVOCATION_AUDIT_RECORD_BYTES],
            filled: 0,
            hash,
            invalid: false,
        })
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if self.invalid {
            return Err(Error::Record);
        }
        let result = self.push_checked(bytes);
        if result.is_err() {
            self.invalid = true;
        }
        result
    }

    fn push_checked(&mut self, mut bytes: &[u8]) -> Result<(), Error> {
        let received = self
            .received
            .checked_add(bytes.len())
            .filter(|received| *received <= self.payload_bytes)
            .ok_or(Error::Length)?;
        self.hash.update(bytes);
        while !bytes.is_empty() {
            let copied = core::cmp::min(bytes.len(), INVOCATION_AUDIT_RECORD_BYTES - self.filled);
            self.record[self.filled..self.filled + copied].copy_from_slice(&bytes[..copied]);
            self.filled += copied;
            bytes = &bytes[copied..];
            if self.filled == INVOCATION_AUDIT_RECORD_BYTES {
                self.previous_sequence =
                    check_record(self.header, &self.record, self.previous_sequence)?;
                self.filled = 0;
            }
        }
        self.received = received;
        Ok(())
    }

    pub fn finish(self) -> Result<(Header, [u8; 32]), Error> {
        if self.invalid || self.received != self.payload_bytes || self.filled != 0 {
            return Err(Error::Length);
        }
        Ok((self.header, *self.hash.finalize().as_bytes()))
    }
}

fn check_record(header: Header, bytes: &[u8], previous: u64) -> Result<u64, Error> {
    let record = InvocationAuditRecord::decode(bytes).map_err(|_| Error::Record)?;
    if record.event_clock_epoch == 0
        || record.event_sequence <= previous
        || record.event_sequence > header.cut
    {
        return Err(Error::Prefix);
    }
    Ok(record.event_sequence)
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
#[path = "audit_checkpoint_tests.rs"]
mod tests;
