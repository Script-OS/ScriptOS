//! Bounded, read-only inspection of a Package Store operation journal.
//!
//! The caller must obtain the Head from the authenticated Package domain. This helper checks
//! immutable bytes and operation identity; it does not establish that source, read domain claims,
//! write storage, or turn an old terminal result into current admission authority.

use shared::package_publication::{
    check_successor, Caller, JournalRecord, Phase, RecordInput, BYTES,
};
use shared::package_record::PackageRecord;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Input,
    Read,
    Incomplete,
    Identity,
    ReusedOperation,
    Candidate,
    Journal(shared::package_publication::Error),
}

/// Inspect the complete chain for one authenticated caller's operation token.
///
/// `head` is (raw object ID, Head Ref sequence); `None` means authenticated absence, not a read
/// failure. The callback returns the original raw object's total length and its complete 256 bytes.
/// The raw sequence is the Head CAS's anchor generation, NOT the record's journal ordinal.
/// Current-anchor bounds and source authentication must be checked before this call.
/// A budget shortage, including after a matching record was found, is `Incomplete`, never absence.
/// The returned fields are historical metadata. Inspecting an old NotPublished record must not
/// apply the current-Head/index reconciliation rule: another operation may since have published it.
pub fn inspect_operation<'raw>(
    store_id: [u8; 32],
    head: Option<([u8; 32], u64)>,
    caller: Caller,
    operation_token: [u8; 32],
    max_records: u64,
    mut read: impl FnMut([u8; 32]) -> Option<(u64, &'raw [u8])>,
) -> Result<Option<RecordInput>, Error> {
    if store_id == [0; 32] || operation_token == [0; 32] {
        return Err(Error::Input);
    }
    match caller {
        Caller::User { workspace, user } if workspace == 0 || user == 0 => {
            return Err(Error::Input);
        }
        Caller::BootServiceSet { role: 0 } => return Err(Error::Input),
        _ => {}
    }
    let Some((mut object_id, ref_sequence)) = head else {
        return Ok(None);
    };
    if object_id == [0; 32] || ref_sequence == 0 || ref_sequence == u64::MAX {
        return Err(Error::Input);
    }
    let mut newer_bytes = None::<[u8; BYTES]>;
    let mut expected_sequence = None;
    let mut found = None::<RecordInput>;
    let mut matching_prepares = 0;
    let mut remaining = max_records;
    loop {
        if remaining == 0 {
            return Err(Error::Incomplete);
        }
        remaining -= 1;
        let (total, bytes) = read(object_id).ok_or(Error::Read)?;
        if total != BYTES as u64 || bytes.len() != BYTES {
            return Err(Error::Read);
        }
        let current = JournalRecord::parse(bytes).map_err(Error::Journal)?;
        let input = current.input();
        if current.raw_id() != object_id
            || input.store_id != store_id
            || expected_sequence.is_some_and(|sequence| input.sequence != sequence)
        {
            return Err(Error::Identity);
        }
        if let Some(newer) = newer_bytes.as_ref() {
            let newer = JournalRecord::parse(newer).map_err(Error::Journal)?;
            check_successor(Some(&current), &newer).map_err(Error::Journal)?;
        }
        if input.caller == caller && input.operation_token == operation_token {
            if input.phase == Phase::Prepare {
                matching_prepares += 1;
                if matching_prepares > 1 {
                    return Err(Error::ReusedOperation);
                }
            }
            // Newest match is its terminal, or the latest accepted Prepare after reply loss.
            if found.is_none() {
                found = Some(input);
            }
        }
        if input.sequence == 1 {
            check_successor(None, &current).map_err(Error::Journal)?;
            return Ok(found);
        }
        object_id = input.previous;
        expected_sequence = Some(input.sequence - 1);
        newer_bytes = Some(bytes.try_into().map_err(|_| Error::Read)?);
    }
}

/// Bind a journal's candidate descriptor to the complete parsed root record.
/// This only checks metadata identity; full Native/profile/provenance/storage checks still use
/// `package_record::check_native_candidate`, and publication still requires the original Ref CAS.
pub fn check_candidate_binding(
    journal: &JournalRecord<'_>,
    candidate: &PackageRecord<'_>,
) -> Result<(), Error> {
    let input = journal.input();
    let bytes = candidate.as_bytes();
    let mut hash = blake3::Hasher::new();
    hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    if input.candidate_bytes != bytes.len() as u64
        || input.candidate_record != *hash.finalize().as_bytes()
        || input.package_revision != candidate.manifest().revision_digest()
    {
        return Err(Error::Candidate);
    }
    Ok(())
}
