//! Authority-free codec for one bounded Native-only/headless Assembly record.
//!
//! Parsing and encoding preserve identity facts only. This type grants no retention, trust,
//! admission, launch, or AssemblyHead publication authority.

use crate::package_catalog_service::NodePublication;

pub const HEADER_BYTES: usize = 112;
pub const PUBLICATION_BYTES: usize = crate::package_catalog_service::NODE_BYTES;
pub const MAX_PUBLICATIONS: usize = crate::dependency_forest::MAX_NODES;
pub const MAX_BYTES: usize = HEADER_BYTES + MAX_PUBLICATIONS * PUBLICATION_BYTES;
pub const RETENTION_SOURCE: u8 = 1;
pub const RETENTION_RECORD: u8 = 2;
pub const RETENTION_JOURNAL: u8 = 3;
pub const RETENTION_CONFIGURATION: u8 = 4;
pub const RETENTION_SELECTION: u8 = 5;
const MAGIC: &[u8; 8] = b"SOSASM01";
const REVISION: u16 = 1;
const KIND_NATIVE_HEADLESS: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Scope,
    Source,
    Publication,
    Action,
    Output,
}

/// Caller-owned canonical record fields. The source bytes themselves remain a separate object.
pub struct RecordInput<'a> {
    pub store_id: [u8; 32],
    pub workspace: u64,
    pub source_object_id: [u8; 32],
    pub source_bytes: u64,
    pub publications: &'a [NodePublication],
}

/// Borrowed canonical Assembly identity record; it does not encode an authority decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeAssemblyRecord<'a> {
    bytes: &'a [u8],
}

impl<'a> NativeAssemblyRecord<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES
            || bytes.len() > MAX_BYTES
            || &bytes[..8] != MAGIC
            || u16_at(bytes, 8) != REVISION
            || u16_at(bytes, 10) as usize != HEADER_BYTES
            || u32_at(bytes, 12) as usize != bytes.len()
            || u16_at(bytes, 98) != KIND_NATIVE_HEADLESS
            || bytes[100..HEADER_BYTES].iter().any(|byte| *byte != 0)
        {
            return Err(Error::Format);
        }
        let count = u16_at(bytes, 96) as usize;
        if count > MAX_PUBLICATIONS {
            return Err(Error::Publication);
        }
        if bytes.len() != HEADER_BYTES + count * PUBLICATION_BYTES {
            return Err(Error::Format);
        }
        if bytes[16..48].iter().all(|byte| *byte == 0) || u64_at(bytes, 48) == 0 {
            return Err(Error::Scope);
        }
        if bytes[56..88].iter().all(|byte| *byte == 0)
            || !(8..=crate::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES)
                .contains(&u64_at(bytes, 88))
        {
            return Err(Error::Source);
        }
        let record = Self { bytes };
        validate_publications((0..count).map(|index| record.publication(index).unwrap()))?;
        Ok(record)
    }

    pub const fn as_bytes(self) -> &'a [u8] {
        self.bytes
    }
    pub fn store_id(self) -> [u8; 32] {
        self.bytes[16..48].try_into().unwrap()
    }
    pub fn workspace(self) -> u64 {
        u64_at(self.bytes, 48)
    }
    pub fn source_object_id(self) -> [u8; 32] {
        self.bytes[56..88].try_into().unwrap()
    }
    pub fn source_bytes(self) -> u64 {
        u64_at(self.bytes, 88)
    }
    pub fn publication_count(self) -> usize {
        u16_at(self.bytes, 96) as usize
    }

    pub fn publication(self, index: usize) -> Option<NodePublication> {
        if index >= self.publication_count() {
            return None;
        }
        let start = HEADER_BYTES + index * PUBLICATION_BYTES;
        Some(NodePublication {
            revision: self.bytes[start..start + 32].try_into().unwrap(),
            winner_record_id: self.bytes[start + 32..start + 64].try_into().unwrap(),
            ref_sequence: u64_at(self.bytes, start + 64),
        })
    }

    /// Bind the separate original SOSWSEL2 object by its exact length, dialect, and RawStore ID.
    #[cfg(feature = "package-format")]
    pub fn check_source(self, source: &[u8]) -> Result<(), Error> {
        if source.len() as u64 != self.source_bytes()
            || !source.starts_with(b"SOSWSEL2")
            || crate::raw_store::raw_store_object_id(source) != self.source_object_id()
        {
            return Err(Error::Source);
        }
        Ok(())
    }

    /// Check only canonical original ActionReference shape and its source binding.
    pub fn check_action_source(
        self,
        action: crate::native_action::NativeActionReference<'_>,
    ) -> Result<(), Error> {
        let mut canonical = [0; crate::native_action::BYTES];
        action
            .encode_into(&mut canonical)
            .map_err(|_| Error::Action)?;
        if action.source_object_id != self.source_object_id() {
            return Err(Error::Action);
        }
        Ok(())
    }

    /// Raw identity of this exact record object, under the original RawStore object domain.
    #[cfg(feature = "package-format")]
    pub fn raw_object_id(self) -> [u8; 32] {
        crate::raw_store::raw_store_object_id(self.bytes)
    }

    /// Pin this record and its original Action source. This creates no committed
    /// eligibility, grant or admission proof; those belong to the actual local owner.
    #[cfg(feature = "package-format")]
    pub fn target_reference<'target>(
        self,
        action: crate::native_action::NativeActionReference<'target>,
    ) -> Result<crate::native_action::NativeTargetReference<'target>, Error> {
        self.check_action_source(action)?;
        Ok(crate::native_action::NativeTargetReference {
            assembly_object_id: self.raw_object_id(),
            action,
        })
    }

    /// Check exact record/source correspondence, never a lookup against a later Head.
    #[cfg(feature = "package-format")]
    pub fn check_target_reference(
        self,
        target: crate::native_action::NativeTargetReference<'_>,
    ) -> Result<(), Error> {
        if target.assembly_object_id != self.raw_object_id() {
            return Err(Error::Action);
        }
        self.check_action_source(target.action)
    }
}

/// Validate all caller data and output capacity before the first output write.
pub fn encode(input: RecordInput<'_>, output: &mut [u8]) -> Result<usize, Error> {
    if input.store_id.iter().all(|byte| *byte == 0) || input.workspace == 0 {
        return Err(Error::Scope);
    }
    if input.source_object_id.iter().all(|byte| *byte == 0)
        || !(8..=crate::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES).contains(&input.source_bytes)
    {
        return Err(Error::Source);
    }
    if input.publications.len() > MAX_PUBLICATIONS {
        return Err(Error::Publication);
    }
    validate_publications(input.publications.iter().copied())?;
    let total = HEADER_BYTES + input.publications.len() * PUBLICATION_BYTES;
    if output.len() < total {
        return Err(Error::Output);
    }

    let bytes = &mut output[..total];
    bytes.fill(0);
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..10].copy_from_slice(&REVISION.to_le_bytes());
    bytes[10..12].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
    bytes[12..16].copy_from_slice(&(total as u32).to_le_bytes());
    bytes[16..48].copy_from_slice(&input.store_id);
    bytes[48..56].copy_from_slice(&input.workspace.to_le_bytes());
    bytes[56..88].copy_from_slice(&input.source_object_id);
    bytes[88..96].copy_from_slice(&input.source_bytes.to_le_bytes());
    bytes[96..98].copy_from_slice(&(input.publications.len() as u16).to_le_bytes());
    bytes[98..100].copy_from_slice(&KIND_NATIVE_HEADLESS.to_le_bytes());
    for (index, publication) in input.publications.iter().enumerate() {
        let start = HEADER_BYTES + index * PUBLICATION_BYTES;
        bytes[start..start + 32].copy_from_slice(&publication.revision);
        bytes[start + 32..start + 64].copy_from_slice(&publication.winner_record_id);
        bytes[start + 64..start + 72].copy_from_slice(&publication.ref_sequence.to_le_bytes());
    }
    Ok(total)
}

fn validate_publications(rows: impl Iterator<Item = NodePublication>) -> Result<(), Error> {
    let mut previous = [0; 32];
    for row in rows {
        if row.revision == [0; 32]
            || row.winner_record_id == [0; 32]
            || row.ref_sequence == 0
            || row.ref_sequence == u64::MAX
            || (previous != [0; 32] && row.revision <= previous)
        {
            return Err(Error::Publication);
        }
        previous = row.revision;
    }
    Ok(())
}

/// Fixed local AssemblyHead Ref key. Computing it grants no access or mutation authority.
#[cfg(feature = "package-format")]
pub fn head_key() -> [u8; 32] {
    *blake3::hash(b"ScriptOS Assembly Head v1\0").as_bytes()
}

/// The assembler's permanent object claim key, shared with offline initial provisioning.
#[cfg(feature = "package-format")]
pub fn retention_ref_key(kind: u8, object_id: [u8; 32]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(b"ScriptOS Assembly Retention v1\0");
    hash.update(&[kind]);
    hash.update(&object_id);
    *hash.finalize().as_bytes()
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}
fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::native_action::{DeploymentRealm, NativeActionReference};
    use std::{vec, vec::Vec};

    fn row(revision: u8) -> NodePublication {
        NodePublication {
            revision: [revision; 32],
            winner_record_id: [revision + 1; 32],
            ref_sequence: u64::from(revision),
        }
    }
    fn input<'a>(publications: &'a [NodePublication]) -> RecordInput<'a> {
        RecordInput {
            store_id: [1; 32],
            workspace: 7,
            source_object_id: [2; 32],
            source_bytes: 8,
            publications,
        }
    }
    fn encoded(rows: &[NodePublication]) -> Vec<u8> {
        let mut output = vec![0xa5; HEADER_BYTES + rows.len() * PUBLICATION_BYTES];
        let len = encode(input(rows), &mut output).unwrap();
        output.truncate(len);
        output
    }

    #[test]
    fn header_version_reserved_lengths_and_publication_limit_are_rejected() {
        let canonical = encoded(&[]);
        for offset in 100..HEADER_BYTES {
            let mut bad = canonical.clone();
            bad[offset] = 1;
            assert_eq!(NativeAssemblyRecord::parse(&bad), Err(Error::Format));
        }
        let mut bad_revision = canonical.clone();
        bad_revision[8..10].copy_from_slice(&2u16.to_le_bytes());
        assert_eq!(
            NativeAssemblyRecord::parse(&bad_revision),
            Err(Error::Format)
        );
        let mut bad_header_size = canonical.clone();
        bad_header_size[10..12].copy_from_slice(&111u16.to_le_bytes());
        assert_eq!(
            NativeAssemblyRecord::parse(&bad_header_size),
            Err(Error::Format)
        );
        let mut bad_total = canonical.clone();
        bad_total[12..16].copy_from_slice(&((HEADER_BYTES + 1) as u32).to_le_bytes());
        assert_eq!(NativeAssemblyRecord::parse(&bad_total), Err(Error::Format));
        let mut too_many = canonical;
        too_many[96..98].copy_from_slice(&65u16.to_le_bytes());
        assert_eq!(
            NativeAssemblyRecord::parse(&too_many),
            Err(Error::Publication)
        );
    }

    #[test]
    fn publication_order_identity_and_sequence_edges_are_rejected() {
        for rows in [vec![row(1), row(1)], vec![row(2), row(1)]] {
            assert_eq!(
                encode(input(&rows), &mut [0xa5; MAX_BYTES]),
                Err(Error::Publication)
            );
        }
        for (revision, winner, sequence) in [
            ([0; 32], [1; 32], 1),
            ([1; 32], [0; 32], 1),
            ([1; 32], [2; 32], 0),
            ([1; 32], [2; 32], u64::MAX),
        ] {
            let bad = [NodePublication {
                revision,
                winner_record_id: winner,
                ref_sequence: sequence,
            }];
            assert_eq!(
                encode(input(&bad), &mut [0xa5; MAX_BYTES]),
                Err(Error::Publication)
            );
        }
        let mut forged = encoded(&[row(1)]);
        forged[HEADER_BYTES + 64..HEADER_BYTES + 72].copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(
            NativeAssemblyRecord::parse(&forged),
            Err(Error::Publication)
        );
    }

    #[test]
    fn empty_and_maximum_publication_sets_round_trip() {
        for rows in [vec![], (1..=64).map(row).collect()] {
            let bytes = encoded(&rows);
            let record = NativeAssemblyRecord::parse(&bytes).unwrap();
            assert_eq!(record.publication_count(), rows.len());
            assert_eq!(record.publication(rows.len()), None);
            if let Some(last) = rows.last() {
                assert_eq!(record.publication(rows.len() - 1), Some(*last));
            }
        }
        assert_eq!(MAX_BYTES, 4720);
    }

    #[test]
    fn failed_encode_leaves_every_output_byte_unchanged() {
        let invalid = [row(1), row(1)];
        let mut output = [0xa5; MAX_BYTES];
        assert_eq!(
            encode(input(&invalid), &mut output),
            Err(Error::Publication)
        );
        assert_eq!(output, [0xa5; MAX_BYTES]);
        let mut short = [0x5a; HEADER_BYTES - 1];
        assert_eq!(encode(input(&[]), &mut short), Err(Error::Output));
        assert_eq!(short, [0x5a; HEADER_BYTES - 1]);
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn source_requires_original_dialect_even_with_its_correct_object_id() {
        let source = b"SOSOTHER";
        let input = RecordInput {
            store_id: [1; 32],
            workspace: 7,
            source_object_id: crate::raw_store::raw_store_object_id(source),
            source_bytes: 8,
            publications: &[],
        };
        let mut bytes = [0; HEADER_BYTES];
        encode(input, &mut bytes).unwrap();
        assert_eq!(
            NativeAssemblyRecord::parse(&bytes)
                .unwrap()
                .check_source(source),
            Err(Error::Source)
        );
    }

    #[test]
    fn action_source_accepts_system_and_user_but_rejects_invalid_shapes() {
        let mut bytes = [0; HEADER_BYTES];
        encode(input(&[]), &mut bytes).unwrap();
        let record = NativeAssemblyRecord::parse(&bytes).unwrap();
        for realm in [DeploymentRealm::System, DeploymentRealm::User(9)] {
            let action = NativeActionReference {
                source_object_id: [2; 32],
                realm,
                name: "start",
            };
            assert_eq!(record.check_action_source(action), Ok(()));
        }
        let invalid = NativeActionReference {
            source_object_id: [2; 32],
            realm: DeploymentRealm::System,
            name: "..",
        };
        assert_eq!(record.check_action_source(invalid), Err(Error::Action));
        let mismatched = NativeActionReference {
            source_object_id: [3; 32],
            realm: DeploymentRealm::System,
            name: "start",
        };
        assert_eq!(record.check_action_source(mismatched), Err(Error::Action));
    }
}
