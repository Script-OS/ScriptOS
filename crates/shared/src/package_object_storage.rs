//! Canonical raw storage mapping for one original package object.
//!
//! Parsing and streaming byte checks confer no claim, durability, publication or execution
//! authority. See docs/interfaces/storage-formats/package-object-storage-v1.0.md.

pub const ROOT_BYTES: usize = 96;
pub const INDEX_BYTES: usize = 4096;
pub const FRAGMENT_BYTES: u64 = 256 * 1024;
pub const IDS_PER_INDEX: usize = 126;
pub const MAX_READ_BYTES: usize = 64 * 1024;
const INDEX_HEADER_BYTES: usize = 64;
const ROOT_MAGIC: [u8; 8] = *b"SOSPOBJ1";
const INDEX_MAGIC: [u8; 8] = *b"SOSPIDX1";
const REVISION: u16 = 1;
const MAX_FRAGMENTS: u64 = fragment_count(u64::MAX);

const _: () = {
    assert!(FRAGMENT_BYTES == crate::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES);
    assert!(INDEX_BYTES == crate::raw_store::RAW_STORE_PAGE_BYTES);
    assert!(MAX_READ_BYTES as u64 == crate::raw_store::RAW_STORE_MAX_TRANSFER_BYTES);
    assert!(INDEX_HEADER_BYTES + IDS_PER_INDEX * 32 == INDEX_BYTES);
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Identity,
    ReadLength,
    UnexpectedInput,
    Incomplete,
    Failed,
}

/// Structurally valid metadata. Its fields remain claims until the full byte check succeeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootDescriptor {
    byte_length: u64,
    object_hash: [u8; 32],
    first_index: [u8; 32],
}

impl RootDescriptor {
    pub fn new(
        byte_length: u64,
        object_hash: [u8; 32],
        first_index: [u8; 32],
    ) -> Result<Self, Error> {
        if object_hash == [0; 32] || (byte_length == 0) != (first_index == [0; 32]) {
            return Err(Error::Format);
        }
        Ok(Self {
            byte_length,
            object_hash,
            first_index,
        })
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() != ROOT_BYTES
            || bytes[..8] != ROOT_MAGIC
            || read_u16(bytes, 8) != REVISION
            || read_u16(bytes, 10) != ROOT_BYTES as u16
            || bytes[12..16] != [0; 4]
            || bytes[88..] != [0; 8]
        {
            return Err(Error::Format);
        }
        Self::new(read_u64(bytes, 16), array(bytes, 24), array(bytes, 56))
    }

    pub fn encode(&self, output: &mut [u8; ROOT_BYTES]) {
        output.fill(0);
        output[..8].copy_from_slice(&ROOT_MAGIC);
        output[8..10].copy_from_slice(&REVISION.to_le_bytes());
        output[10..12].copy_from_slice(&(ROOT_BYTES as u16).to_le_bytes());
        output[16..24].copy_from_slice(&self.byte_length.to_le_bytes());
        output[24..56].copy_from_slice(&self.object_hash);
        output[56..88].copy_from_slice(&self.first_index);
    }

    pub const fn byte_length(&self) -> u64 {
        self.byte_length
    }
    pub const fn object_hash(&self) -> [u8; 32] {
        self.object_hash
    }
    pub const fn first_index(&self) -> [u8; 32] {
        self.first_index
    }
}

#[derive(Clone, Copy, Debug)]
pub struct IndexPage<'a> {
    bytes: &'a [u8],
    first_fragment: u64,
    fragment_count: usize,
    next_index: [u8; 32],
}

impl<'a> IndexPage<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() != INDEX_BYTES
            || bytes[..8] != INDEX_MAGIC
            || read_u16(bytes, 8) != REVISION
            || read_u16(bytes, 10) != INDEX_HEADER_BYTES as u16
            || bytes[56..64] != [0; 8]
        {
            return Err(Error::Format);
        }
        let count = u32::from_le_bytes(array(bytes, 12)) as usize;
        let first = read_u64(bytes, 16);
        let next = array(bytes, 24);
        check_index_header(first, next, count)?;
        let end = INDEX_HEADER_BYTES + count * 32;
        if bytes[INDEX_HEADER_BYTES..end]
            .chunks_exact(32)
            .any(|id| id == [0; 32])
            || bytes[end..].iter().any(|byte| *byte != 0)
        {
            return Err(Error::Format);
        }
        Ok(Self {
            bytes,
            first_fragment: first,
            fragment_count: count,
            next_index: next,
        })
    }

    pub const fn first_fragment(&self) -> u64 {
        self.first_fragment
    }
    pub const fn fragment_count(&self) -> usize {
        self.fragment_count
    }
    pub const fn next_index(&self) -> [u8; 32] {
        self.next_index
    }
    pub fn fragment(&self, index: usize) -> Option<[u8; 32]> {
        (index < self.fragment_count).then(|| array(self.bytes, INDEX_HEADER_BYTES + index * 32))
    }
}

/// Encode one page. Invalid fields leave the caller's output unchanged.
pub fn encode_index_page(
    first_fragment: u64,
    next_index: [u8; 32],
    fragments: &[[u8; 32]],
    output: &mut [u8; INDEX_BYTES],
) -> Result<(), Error> {
    check_index_header(first_fragment, next_index, fragments.len())?;
    if fragments.iter().any(|id| *id == [0; 32]) {
        return Err(Error::Format);
    }
    output.fill(0);
    output[..8].copy_from_slice(&INDEX_MAGIC);
    output[8..10].copy_from_slice(&REVISION.to_le_bytes());
    output[10..12].copy_from_slice(&(INDEX_HEADER_BYTES as u16).to_le_bytes());
    output[12..16].copy_from_slice(&(fragments.len() as u32).to_le_bytes());
    output[16..24].copy_from_slice(&first_fragment.to_le_bytes());
    output[24..56].copy_from_slice(&next_index);
    for (slot, id) in output[INDEX_HEADER_BYTES..]
        .chunks_exact_mut(32)
        .zip(fragments)
    {
        slot.copy_from_slice(id);
    }
    Ok(())
}

fn check_index_header(first: u64, next: [u8; 32], count: usize) -> Result<(), Error> {
    if !(1..=IDS_PER_INDEX).contains(&count)
        || first % IDS_PER_INDEX as u64 != 0
        || first
            .checked_add(count as u64)
            .is_none_or(|end| end > MAX_FRAGMENTS)
        || (count != IDS_PER_INDEX && next != [0; 32])
    {
        return Err(Error::Format);
    }
    Ok(())
}

/// A data request, not a raw-store handle or proof of permission to read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadRequest {
    pub object_id: [u8; 32],
    pub offset: u64,
    pub bytes: usize,
    pub object_bytes: u64,
}

/// One bounded sequential verification pass. Accepted prefixes are not verified objects.
///
/// No I/O, allocation, durability or claim verification occurs here. The consumer must validate
/// the typed raw reply against the original request and supply its total_object_bytes. It must
/// not publish or execute accepted bytes before `finish` succeeds, nor reuse this result for
/// mutable storage after the pass. Any failed accept poisons the whole pass.
#[cfg(feature = "package-format")]
pub struct ObjectVerifier {
    root: RootDescriptor,
    fragments: [[u8; 32]; IDS_PER_INDEX],
    index_count: usize,
    index_slot: usize,
    next_index: [u8; 32],
    next_fragment: u64,
    fragment_read: u64,
    object_hasher: blake3::Hasher,
    fragment_hasher: blake3::Hasher,
    failed: bool,
}

#[cfg(feature = "package-format")]
impl ObjectVerifier {
    pub fn new(
        root: &RootDescriptor,
        expected_length: u64,
        expected_hash: [u8; 32],
    ) -> Result<Self, Error> {
        if root.byte_length != expected_length || root.object_hash != expected_hash {
            return Err(Error::Identity);
        }
        let mut object_hasher = blake3::Hasher::new();
        object_hasher.update(crate::package_manifest::OBJECT_HASH_DOMAIN);
        object_hasher.update(&expected_length.to_le_bytes());
        let mut fragment_hasher = blake3::Hasher::new();
        fragment_hasher.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        Ok(Self {
            root: *root,
            fragments: [[0; 32]; IDS_PER_INDEX],
            index_count: 0,
            index_slot: 0,
            next_index: root.first_index,
            next_fragment: 0,
            fragment_read: 0,
            object_hasher,
            fragment_hasher,
            failed: false,
        })
    }

    pub fn next_read(&self) -> Result<Option<ReadRequest>, Error> {
        if self.failed {
            return Err(Error::Failed);
        }
        if self.next_fragment == fragment_count(self.root.byte_length) {
            return Ok(None);
        }
        if self.index_slot == self.index_count {
            return Ok(Some(ReadRequest {
                object_id: self.next_index,
                offset: 0,
                bytes: INDEX_BYTES,
                object_bytes: INDEX_BYTES as u64,
            }));
        }
        // next_fragment is strictly below ceil(length / FRAGMENT_BYTES), so its start is
        // representable even for length=u64::MAX; subtraction and remaining are nonnegative.
        let start = self.next_fragment * FRAGMENT_BYTES;
        let object_bytes = core::cmp::min(self.root.byte_length - start, FRAGMENT_BYTES);
        Ok(Some(ReadRequest {
            object_id: self.fragments[self.index_slot],
            offset: self.fragment_read,
            bytes: core::cmp::min(object_bytes - self.fragment_read, MAX_READ_BYTES as u64)
                as usize,
            object_bytes,
        }))
    }

    /// Return the offset in the complete object for the next payload window.
    ///
    /// Index-page reads and an exhausted verifier have no payload offset. This only observes the
    /// same state as `next_read`; it does not advance or duplicate the read state machine.
    pub fn next_payload_offset(&self) -> Result<Option<u64>, Error> {
        if self.failed {
            return Err(Error::Failed);
        }
        if self.next_fragment == fragment_count(self.root.byte_length)
            || self.index_slot == self.index_count
        {
            return Ok(None);
        }
        let fragment_start = self
            .next_fragment
            .checked_mul(FRAGMENT_BYTES)
            .ok_or(Error::Format)?;
        let payload_offset = fragment_start
            .checked_add(self.fragment_read)
            .ok_or(Error::Format)?;
        Ok(Some(payload_offset))
    }

    pub fn accept_read(&mut self, total_object_bytes: u64, bytes: &[u8]) -> Result<(), Error> {
        let result = self.accept_read_inner(total_object_bytes, bytes);
        if result.is_err() {
            self.failed = true;
        }
        result
    }

    fn accept_read_inner(&mut self, total_object_bytes: u64, bytes: &[u8]) -> Result<(), Error> {
        let request = self.next_read()?.ok_or(Error::UnexpectedInput)?;
        if bytes.len() != request.bytes || total_object_bytes != request.object_bytes {
            return Err(Error::ReadLength);
        }
        if self.index_slot == self.index_count {
            let mut hasher = blake3::Hasher::new();
            hasher.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
            hasher.update(bytes);
            if hasher.finalize().as_bytes() != &request.object_id {
                return Err(Error::Identity);
            }
            let page = IndexPage::parse(bytes)?;
            let remaining = fragment_count(self.root.byte_length) - self.next_fragment;
            let count = core::cmp::min(remaining, IDS_PER_INDEX as u64) as usize;
            if page.first_fragment != self.next_fragment
                || page.fragment_count != count
                || (page.next_index == [0; 32]) != (remaining == count as u64)
            {
                return Err(Error::Format);
            }
            for (index, slot) in self.fragments[..count].iter_mut().enumerate() {
                *slot = page.fragment(index).unwrap();
            }
            self.index_slot = 0;
            self.index_count = count;
            self.next_index = page.next_index;
        } else {
            self.fragment_hasher.update(bytes);
            self.object_hasher.update(bytes);
            self.fragment_read += bytes.len() as u64;
            if self.fragment_read == request.object_bytes {
                if self.fragment_hasher.finalize().as_bytes() != &request.object_id {
                    return Err(Error::Identity);
                }
                self.next_fragment += 1;
                self.index_slot += 1;
                self.fragment_read = 0;
                self.fragment_hasher.reset();
                self.fragment_hasher
                    .update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
            }
        }
        Ok(())
    }

    /// Check full coverage and the original Package ObjectHash; returns no authority object.
    pub fn finish(self) -> Result<(), Error> {
        if self.failed {
            return Err(Error::Failed);
        }
        if self.next_fragment != fragment_count(self.root.byte_length) {
            return Err(Error::Incomplete);
        }
        if self.object_hasher.finalize().as_bytes() != &self.root.object_hash {
            return Err(Error::Identity);
        }
        Ok(())
    }
}

const fn fragment_count(length: u64) -> u64 {
    length / FRAGMENT_BYTES + (length % FRAGMENT_BYTES != 0) as u64
}
fn array<const N: usize>(bytes: &[u8], offset: usize) -> [u8; N] {
    bytes[offset..offset + N].try_into().unwrap()
}
fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(array(bytes, offset))
}
fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(array(bytes, offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_requires_hash_and_exact_empty_shape() {
        assert!(RootDescriptor::new(0, [1; 32], [0; 32]).is_ok());
        assert!(RootDescriptor::new(u64::MAX, [1; 32], [2; 32]).is_ok());
        for (length, hash, head) in [
            (0, [0; 32], [0; 32]),
            (1, [0; 32], [2; 32]),
            (0, [1; 32], [2; 32]),
            (1, [1; 32], [0; 32]),
        ] {
            assert_eq!(RootDescriptor::new(length, hash, head), Err(Error::Format));
        }
        let mut bytes = [0; ROOT_BYTES];
        RootDescriptor::new(1, [1; 32], [2; 32])
            .unwrap()
            .encode(&mut bytes);
        for offset in [10, 11, 13, 14, 15, 89, 95] {
            let mut bad = bytes;
            bad[offset] ^= 1;
            assert_eq!(RootDescriptor::parse(&bad), Err(Error::Format));
        }
        for range in [24..56, 56..88] {
            let mut bad = bytes;
            bad[range].fill(0);
            assert_eq!(RootDescriptor::parse(&bad), Err(Error::Format));
        }
    }

    #[test]
    fn invalid_index_fields_never_change_output() {
        let ids = [[1; 32]; IDS_PER_INDEX + 1];
        for (first, next, count) in [
            (0, [0; 32], 0),
            (0, [0; 32], IDS_PER_INDEX + 1),
            (1, [0; 32], 1),
            (u64::MAX, [0; 32], 1),
            (0, [2; 32], 1),
            (
                MAX_FRAGMENTS / IDS_PER_INDEX as u64 * IDS_PER_INDEX as u64,
                [0; 32],
                IDS_PER_INDEX,
            ),
        ] {
            let mut output = [0xa5; INDEX_BYTES];
            assert_eq!(
                encode_index_page(first, next, &ids[..count], &mut output),
                Err(Error::Format)
            );
            assert_eq!(output, [0xa5; INDEX_BYTES]);
        }
        let mut output = [0xa5; INDEX_BYTES];
        assert_eq!(
            encode_index_page(0, [0; 32], &[[0; 32]], &mut output),
            Err(Error::Format)
        );
        assert_eq!(output, [0xa5; INDEX_BYTES]);

        // The last possible page of a u64-sized object is legal without rounding length up.
        let first = MAX_FRAGMENTS / IDS_PER_INDEX as u64 * IDS_PER_INDEX as u64;
        let count = (MAX_FRAGMENTS - first) as usize;
        encode_index_page(first, [0; 32], &ids[..count], &mut output).unwrap();
        let page = IndexPage::parse(&output).unwrap();
        assert_eq!(page.first_fragment(), first);
        assert_eq!(page.fragment_count(), count);
        assert_eq!(fragment_count(u64::MAX), 1u64 << 46);
    }

    #[test]
    fn parser_rejects_index_bounds_and_nonzero_unused_slots() {
        let mut page = [0; INDEX_BYTES];
        encode_index_page(0, [0; 32], &[[1; 32]], &mut page).unwrap();
        for count in [0u32, 127, u32::MAX] {
            let mut bad = page;
            bad[12..16].copy_from_slice(&count.to_le_bytes());
            assert!(IndexPage::parse(&bad).is_err());
        }
        for first in [1u64, u64::MAX, MAX_FRAGMENTS] {
            let mut bad = page;
            bad[16..24].copy_from_slice(&first.to_le_bytes());
            assert!(IndexPage::parse(&bad).is_err());
        }
        for offset in [24, 63, 96, INDEX_BYTES - 1] {
            let mut bad = page;
            bad[offset] = 1;
            assert!(IndexPage::parse(&bad).is_err());
        }
        page[64..96].fill(0);
        assert!(IndexPage::parse(&page).is_err());
    }

    #[cfg(feature = "package-format")]
    fn raw_id(bytes: &[u8]) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS RawStore Object v1\0");
        hasher.update(bytes);
        *hasher.finalize().as_bytes()
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn authenticated_index_still_must_cover_exact_expected_range() {
        for (first, count, next, length) in [
            (126, 1, [0; 32], 1),                        // authentic page from a later range
            (0, 1, [0; 32], FRAGMENT_BYTES + 1),         // missing fragment
            (0, 2, [0; 32], 1),                          // extra fragment
            (0, 126, [0; 32], FRAGMENT_BYTES * 126 + 1), // missing next
            (0, 126, [2; 32], FRAGMENT_BYTES * 126),     // unexpected next
        ] {
            let mut page = [0; INDEX_BYTES];
            encode_index_page(first, next, &[[1; 32]; IDS_PER_INDEX][..count], &mut page).unwrap();
            let root = RootDescriptor::new(length, [3; 32], raw_id(&page)).unwrap();
            let mut verifier = ObjectVerifier::new(&root, length, [3; 32]).unwrap();
            assert_eq!(
                verifier.accept_read(INDEX_BYTES as u64, &page),
                Err(Error::Format)
            );
            assert_eq!(verifier.next_read(), Err(Error::Failed));
            assert_eq!(
                verifier.accept_read(INDEX_BYTES as u64, &page),
                Err(Error::Failed)
            );
            assert_eq!(verifier.finish(), Err(Error::Failed));
        }
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn next_index_cannot_replay_an_earlier_range() {
        let chunk = [0x7a; MAX_READ_BYTES];
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS RawStore Object v1\0");
        for _ in 0..4 {
            hasher.update(&chunk);
        }
        let fragment = *hasher.finalize().as_bytes();
        let mut replay = [0; INDEX_BYTES];
        encode_index_page(0, [0; 32], &[fragment], &mut replay).unwrap();
        let mut first = [0; INDEX_BYTES];
        encode_index_page(0, raw_id(&replay), &[fragment; IDS_PER_INDEX], &mut first).unwrap();
        let length = FRAGMENT_BYTES * IDS_PER_INDEX as u64 + 1;
        let root = RootDescriptor::new(length, [3; 32], raw_id(&first)).unwrap();
        let mut verifier = ObjectVerifier::new(&root, length, [3; 32]).unwrap();
        verifier.accept_read(INDEX_BYTES as u64, &first).unwrap();
        for _ in 0..IDS_PER_INDEX {
            for offset in [0, 65536, 131072, 196608] {
                let request = verifier.next_read().unwrap().unwrap();
                assert_eq!(
                    (request.object_id, request.offset, request.bytes),
                    (fragment, offset, MAX_READ_BYTES)
                );
                verifier.accept_read(FRAGMENT_BYTES, &chunk).unwrap();
            }
        }
        assert_eq!(
            verifier.next_read().unwrap().unwrap().object_id,
            raw_id(&replay)
        );
        // Its raw hash is correct. The ordinal, not an incidental checksum failure, rejects it.
        assert_eq!(
            verifier.accept_read(INDEX_BYTES as u64, &replay),
            Err(Error::Format)
        );
        assert_eq!(verifier.finish(), Err(Error::Failed));
    }
}
