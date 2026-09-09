//! Bounded Credential enrollment recovery from its own raw Head and the live Identity resolver.
//! Runtime must place this storage, raw staging and the calling stack in SystemSecret memory.
//! These local consistency checks neither authenticate an Endpoint nor grant a session.

use core::mem::MaybeUninit;
use shared::{
    credential_enrollment as journal, credential_record as credential,
    identity_service as identity, kernel_abi::RawHandle,
};
use zeroize::Zeroize;

/// Initial C4 artifact ceiling. A longer history is incomplete, never silently truncated.
pub const MAX_HISTORY_RECORDS: usize = shared::system_boot::CREDENTIAL_MAX_HISTORY_RECORDS as usize;

#[derive(Debug, PartialEq, Eq)]
pub enum RecoveryError<E> {
    Source(E),
    History(journal::Error),
    Identity(identity::Error),
    IdentityHeadChanged,
    ObjectBinding,
}

// No Clone, Copy, Debug or public byte accessor for secret storage.
struct RecordBytes {
    journal: [u8; journal::BYTES],
    credential: [u8; credential::BYTES],
    identity: [u8; identity::MAX_OBSERVATION_BYTES],
    identity_len: usize,
}

impl RecordBytes {
    const EMPTY: Self = Self {
        journal: [0; journal::BYTES],
        credential: [0; credential::BYTES],
        identity: [0; identity::MAX_OBSERVATION_BYTES],
        identity_len: 0,
    };
    fn clear(&mut self) {
        self.journal.zeroize();
        self.credential.zeroize();
        self.identity.zeroize();
        self.identity_len = 0;
    }
    fn entry(
        &self,
        store: [u8; 32],
        buffer: RawHandle,
    ) -> Result<journal::HistoryEntry<'_>, journal::Error> {
        let event = journal::JournalRecord::parse(&self.journal)?
            .input()
            .identity_event;
        let observation = identity::Observation::parse(
            request(identity::Query::ResolveCreation { event }, buffer),
            store,
            &self.identity[..self.identity_len],
        )
        .map_err(|_| journal::Error::Identity)?;
        let source = observation.entry.ok_or(journal::Error::Identity)?;
        journal::HistoryEntry::parse(
            &self.journal,
            &self.credential,
            source.record().as_bytes(),
            source.user().as_bytes(),
        )
    }
}

/// Root-local owned bytes for one complete enrollment prefix. Normal reset/error/drop explicitly
/// erases storage; process death still requires the original SystemSecret/D90 reclamation path.
/// Construct directly in its classified root allocation; do not move live secret state through
/// Ordinary scratch storage. No heap or second persistent index is introduced.
pub struct RecoveredHistory {
    records: [RecordBytes; MAX_HISTORY_RECORDS],
    count: usize,
    summary: Option<journal::HistorySummary>,
}

impl RecoveredHistory {
    pub const fn new() -> Self {
        Self {
            records: [const { RecordBytes::EMPTY }; MAX_HISTORY_RECORDS],
            count: 0,
            summary: None,
        }
    }

    pub fn invalidate(&mut self) {
        self.summary = None;
        self.count = 0;
        // Include the partially filled current slot and any unused tail from a failed read.
        for record in &mut self.records {
            record.clear();
        }
    }

    pub fn summary(&self) -> Option<journal::HistorySummary> {
        self.summary
    }

    /// `store` comes from the independently checked raw session shared by both domains. Head None
    /// means verified absence. Object reads must return complete claimed bytes in domain 3.
    /// `identity_buffer` is the actual owner buffer supplied by MM, not a synthesized handle.
    /// The resolver callback must use the current initial Identity Endpoint and copy only a
    /// successful, terminal/custody-checked response. NotFound, timeout and transport failures are
    /// errors, never empty history. C4's read-only Identity Head must remain fixed across responses.
    pub fn recover<E>(
        &mut self,
        store: [u8; 32],
        head: Result<Option<[u8; 32]>, E>,
        max_records: u64,
        identity_buffer: RawHandle,
        read_object: impl FnMut([u8; 32], &mut [u8]) -> Result<usize, E>,
        query_identity: impl FnMut(identity::Request, &mut [u8]) -> Result<usize, E>,
    ) -> Result<journal::HistorySummary, RecoveryError<E>> {
        self.invalidate();
        let result = self.recover_inner(
            store,
            head,
            max_records,
            identity_buffer,
            read_object,
            query_identity,
        );
        match result {
            Ok(summary) => {
                self.summary = Some(summary);
                Ok(summary)
            }
            Err(error) => {
                self.invalidate();
                Err(error)
            }
        }
    }

    fn recover_inner<E>(
        &mut self,
        store: [u8; 32],
        head: Result<Option<[u8; 32]>, E>,
        max_records: u64,
        buffer: RawHandle,
        mut read_object: impl FnMut([u8; 32], &mut [u8]) -> Result<usize, E>,
        mut query_identity: impl FnMut(identity::Request, &mut [u8]) -> Result<usize, E>,
    ) -> Result<journal::HistorySummary, RecoveryError<E>> {
        let head = head.map_err(RecoveryError::Source)?;
        if store == [0; 32] || head == Some([0; 32]) {
            return Err(RecoveryError::History(journal::Error::Head));
        }
        let describe = request(identity::Query::DescribeRecovery, buffer);
        if !describe.is_canonical() {
            return Err(RecoveryError::Identity(identity::Error::Shape));
        }
        let mut observation_bytes = [0; identity::OBSERVATION_HEADER_BYTES];
        let length =
            query_identity(describe, &mut observation_bytes).map_err(RecoveryError::Source)?;
        let observation = identity::Observation::parse(
            describe,
            store,
            observation_bytes
                .get(..length)
                .ok_or(RecoveryError::Identity(identity::Error::Observation))?,
        )
        .map_err(RecoveryError::Identity)?;
        let expected_source = (
            observation.head,
            observation.sequence,
            observation.created_users,
        );
        let limit = max_records.min(MAX_HISTORY_RECORDS as u64) as usize;
        let mut cursor = head;
        while let Some(object_id) = cursor {
            if self.count == limit {
                return Err(RecoveryError::History(journal::Error::Incomplete));
            }
            // Walk backwards into the array tail; the final prefix is already oldest first.
            // This avoids reversing or copying live credential bytes through temporary slots.
            let slot = &mut self.records[MAX_HISTORY_RECORDS - 1 - self.count];
            let length =
                read_object(object_id, &mut slot.journal).map_err(RecoveryError::Source)?;
            if length != journal::BYTES {
                return Err(RecoveryError::History(journal::Error::Format));
            }
            let record =
                journal::JournalRecord::parse(&slot.journal).map_err(RecoveryError::History)?;
            if record.raw_object_id() != object_id {
                return Err(RecoveryError::ObjectBinding);
            }
            let fields = record.input();
            if fields.store_id != store {
                return Err(RecoveryError::History(journal::Error::Link));
            }
            if fields.sequence > limit as u64 {
                return Err(RecoveryError::History(journal::Error::Incomplete));
            }
            // Resolve the already hash-bound journal's public association before loading verifier
            // bytes. Full local record and cross-source checks still precede publishing summary.
            let resolve = request(
                identity::Query::ResolveCreation {
                    event: fields.identity_event,
                },
                buffer,
            );
            let length =
                query_identity(resolve, &mut slot.identity).map_err(RecoveryError::Source)?;
            let bytes = slot
                .identity
                .get(..length)
                .ok_or(RecoveryError::Identity(identity::Error::Observation))?;
            let source = identity::Observation::parse(resolve, store, bytes)
                .map_err(RecoveryError::Identity)?;
            if (source.head, source.sequence, source.created_users) != expected_source {
                return Err(RecoveryError::IdentityHeadChanged);
            }
            slot.identity_len = length;
            let length = read_object(fields.credential_record, &mut slot.credential)
                .map_err(RecoveryError::Source)?;
            if length != credential::BYTES {
                return Err(RecoveryError::History(journal::Error::Record));
            }
            slot.entry(store, buffer).map_err(RecoveryError::History)?;
            self.count += 1;
            cursor = (fields.previous != [0; 32]).then_some(fields.previous);
        }
        self.check_history(store, head, buffer, limit as u64)
            .map_err(RecoveryError::History)
    }

    fn check_history(
        &self,
        store: [u8; 32],
        head: Option<[u8; 32]>,
        buffer: RawHandle,
        limit: u64,
    ) -> Result<journal::HistorySummary, journal::Error> {
        // HistoryEntry owns only borrowed views. Build the initialized prefix without making the
        // secret record type Clone/Copy or introducing a heap allocation or alternate checker.
        let mut entries: [MaybeUninit<journal::HistoryEntry<'_>>; MAX_HISTORY_RECORDS] =
            [const { MaybeUninit::uninit() }; MAX_HISTORY_RECORDS];
        for (entry, record) in entries
            .iter_mut()
            .zip(&self.records[MAX_HISTORY_RECORDS - self.count..])
        {
            entry.write(record.entry(store, buffer)?);
        }
        // SAFETY: the loop initialized exactly count consecutive elements; count never exceeds
        // capacity. All views borrow self for this call and contain no owned/drop resources.
        let entries = unsafe { core::slice::from_raw_parts(entries.as_ptr().cast(), self.count) };
        journal::check_history(store, head, entries, limit)
    }
}

impl Drop for RecoveredHistory {
    fn drop(&mut self) {
        self.invalidate();
    }
}

fn request(query: identity::Query, buffer: RawHandle) -> identity::Request {
    identity::Request {
        query,
        buffer_offset: 0,
        buffer,
    }
}

#[cfg(test)]
#[path = "credential_recovery_tests.rs"]
mod tests;
