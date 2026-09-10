//! Joint host/Native candidate and stored-record byte checks for Package Store.
//!
//! The record parser is shared with VU consumers. This core composes existing full-self,
//! profile, provenance and storage-mapping checks over the same immutable candidate. It does not
//! authenticate a revision index, inspect domain claims, write storage or return a ready handle.

use shared::build_provenance::{BuildProvenanceError, BUILD_PROVENANCE_BYTES};
use shared::machine_generation::ProvenanceTrustPolicy;
use shared::package_object_storage::{self, ObjectVerifier, ReadRequest, RootDescriptor};
use shared::package_record::{PackageRecord, POLICY_MAX_BYTES};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Input,
    Revision,
    PolicySnapshot,
    AttestationOrder,
    Profile(crate::native_profile::Error),
    Provenance(BuildProvenanceError),
    Storage(package_object_storage::Error),
    Read,
}

/// Recheck a complete Native-capable candidate against independent current inputs.
///
/// `objects` are in manifest order; `attestations` are in strict full-byte lexical order.
/// `scratch` is caller-owned reusable storage of at least `MAX_READ_BYTES`. The read callback
/// receives exactly the requested range capacity and returns the original raw reply's total
/// object length and copied length. Only a successful custody return permits copying from an
/// IPC window into this private scratch. No scratch borrow survives a callback or verifier step.
/// All supplied slices must stay immutable during this pass. Success proves byte consistency
/// and current profile/provenance support, not publication, claim custody or permission to execute.
pub fn check_native_candidate(
    record: &PackageRecord<'_>,
    expected_revision: [u8; 32],
    objects: &[&[u8]],
    attestations: &[&[u8]],
    current_policy: ProvenanceTrustPolicy<'_>,
    scratch: &mut [u8],
    read: impl FnMut(ReadRequest, &mut [u8]) -> Option<(u64, usize)>,
) -> Result<(), Error> {
    let mut policy = [0; POLICY_MAX_BYTES];
    let policy_len = current_policy
        .write_preimage_component(&mut policy)
        .map_err(|_| Error::PolicySnapshot)?;
    if record.policy_component() != &policy[..policy_len] {
        return Err(Error::PolicySnapshot);
    }
    check_native_record_current(
        record,
        expected_revision,
        objects,
        attestations,
        current_policy,
        scratch,
        read,
    )
}

/// Recheck a complete Native-capable record against the current independent inputs.
///
/// Unlike [`check_native_candidate`], this accepts a historical policy snapshot in the
/// record. The supplied current policy still verifies every attestation and therefore
/// determines whether the old record still has current provenance support. Both entry points
/// check the same complete contents and storage mappings; neither authenticates the source index,
/// domain claims, historical publication, caller or execution permission. Never derive the
/// supplied current policy from this record's stored snapshot. The scratch/read contract is the
/// same as [`check_native_candidate`]; no callback may manufacture borrowed storage lifetimes.
pub fn check_native_record_current(
    record: &PackageRecord<'_>,
    expected_revision: [u8; 32],
    objects: &[&[u8]],
    attestations: &[&[u8]],
    current_policy: ProvenanceTrustPolicy<'_>,
    scratch: &mut [u8],
    mut read: impl FnMut(ReadRequest, &mut [u8]) -> Option<(u64, usize)>,
) -> Result<(), Error> {
    let manifest = record.manifest();
    if scratch.len() < package_object_storage::MAX_READ_BYTES
        || objects.len() != manifest.counts()[0]
        || attestations.len() as u64 != u64::from(record.attestation_count())
        || attestations
            .iter()
            .any(|bytes| bytes.len() != BUILD_PROVENANCE_BYTES)
    {
        return Err(Error::Input);
    }
    let revision = manifest.revision_digest();
    if revision != expected_revision {
        return Err(Error::Revision);
    }
    if attestations.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(Error::AttestationOrder);
    }
    crate::native_profile::check_package(manifest, objects).map_err(Error::Profile)?;
    let evidence_length = u64::from(record.attestation_count()) * BUILD_PROVENANCE_BYTES as u64;
    let mut evidence_hash = blake3::Hasher::new();
    evidence_hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    evidence_hash.update(&evidence_length.to_le_bytes());
    for attestation in attestations {
        current_policy
            .verify(attestation, revision)
            .map_err(Error::Provenance)?;
        evidence_hash.update(attestation);
    }
    for index in 0..objects.len() {
        let object = manifest.object(index).ok_or(Error::Input)?;
        let mapping = record.object_mapping(index).ok_or(Error::Input)?;
        check_mapping(
            &mapping,
            object.byte_length,
            object.hash,
            scratch,
            &mut read,
        )?;
    }
    check_mapping(
        &record.provenance_mapping(),
        evidence_length,
        *evidence_hash.finalize().as_bytes(),
        scratch,
        &mut read,
    )
}

fn check_mapping(
    mapping: &RootDescriptor,
    expected_length: u64,
    expected_hash: [u8; 32],
    scratch: &mut [u8],
    read: &mut impl FnMut(ReadRequest, &mut [u8]) -> Option<(u64, usize)>,
) -> Result<(), Error> {
    let mut verifier =
        ObjectVerifier::new(mapping, expected_length, expected_hash).map_err(Error::Storage)?;
    while let Some(request) = verifier.next_read().map_err(Error::Storage)? {
        let output = scratch.get_mut(..request.bytes).ok_or(Error::Input)?;
        let (total, copied) = read(request, output).ok_or(Error::Read)?;
        let bytes = output.get(..copied).ok_or(Error::Read)?;
        verifier.accept_read(total, bytes).map_err(Error::Storage)?;
    }
    verifier.finish().map_err(Error::Storage)
}
