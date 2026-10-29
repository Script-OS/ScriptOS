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
pub(crate) struct RecordBytes {
    pub(crate) journal: [u8; journal::BYTES],
    pub(crate) credential: [u8; credential::BYTES],
    pub(crate) identity: [u8; identity::MAX_OBSERVATION_BYTES],
    pub(crate) identity_len: usize,
}

impl RecordBytes {
    pub(crate) const EMPTY: Self = Self {
        journal: [0; journal::BYTES],
        credential: [0; credential::BYTES],
        identity: [0; identity::MAX_OBSERVATION_BYTES],
        identity_len: 0,
    };
    pub(crate) fn clear(&mut self) {
        self.journal.zeroize();
        self.credential.zeroize();
        self.identity.zeroize();
        self.identity_len = 0;
    }
    pub(crate) fn entry(
        &self,
        store: [u8; 32],
        buffer: RawHandle,
    ) -> Result<journal::HistoryEntry<'_>, journal::Error> {
        let parsed = journal::JournalRecord::parse(&self.journal)?;
        if parsed.dummy().is_some()
            || parsed
                .attempt()
                .is_some_and(|a| a.target == journal::AttemptTarget::NoAccount)
        {
            return journal::HistoryEntry::parse(&self.journal, &[], &[], &[]);
        }
        let event = parsed.input().identity_event;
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
    store: Option<[u8; 32]>,
}

impl RecoveredHistory {
    /// Initialize the complete history directly in its classified, exclusive storage.
    ///
    /// # Safety
    /// `out` must be aligned, writable, exclusive, and point to uninitialized storage large
    /// enough for one `RecoveredHistory`. The entire value is initialized before this returns.
    pub unsafe fn init_in_place(out: *mut Self) {
        let records = unsafe { core::ptr::addr_of_mut!((*out).records).cast::<RecordBytes>() };
        for index in 0..MAX_HISTORY_RECORDS {
            unsafe { records.add(index).write(RecordBytes::EMPTY) };
        }
        unsafe {
            core::ptr::addr_of_mut!((*out).count).write(0);
            core::ptr::addr_of_mut!((*out).summary).write(None);
            core::ptr::addr_of_mut!((*out).store).write(None);
        }
    }

    pub const fn new() -> Self {
        Self {
            records: [const { RecordBytes::EMPTY }; MAX_HISTORY_RECORDS],
            count: 0,
            summary: None,
            store: None,
        }
    }

    pub fn invalidate(&mut self) {
        self.summary = None;
        self.store = None;
        self.count = 0;
        // Include the partially filled current slot and any unused tail from a failed read.
        for record in &mut self.records {
            record.clear();
        }
    }

    pub fn summary(&self) -> Option<journal::HistorySummary> {
        self.summary
    }

    /// Independently checked Raw session retained only after complete recovery succeeds.
    pub fn store_id(&self) -> Option<[u8; 32]> {
        self.summary.and(self.store)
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
                self.store = Some(store);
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
            if record.dummy().is_some()
                || record
                    .attempt()
                    .is_some_and(|a| a.target == journal::AttemptTarget::NoAccount)
            {
                // No CredentialRecord/UserId or Identity event exists for an unmatched login.
                slot.entry(store, buffer).map_err(RecoveryError::History)?;
                self.count += 1;
                cursor = (fields.previous != [0; 32]).then_some(fields.previous);
                continue;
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

    pub(crate) fn enrollment_remaining(&self) -> usize {
        MAX_HISTORY_RECORDS - self.count
    }

    pub(crate) fn enrollment_head(&self) -> Result<Option<[u8; 32]>, journal::Error> {
        self.summary.ok_or(journal::Error::Head)?;
        if self.count == 0 {
            return Ok(None);
        }
        Ok(Some(
            journal::JournalRecord::parse(&self.records[MAX_HISTORY_RECORDS - 1].journal)?
                .raw_object_id(),
        ))
    }

    pub(crate) fn enrollment_operation(
        &self,
        operation: [u8; 32],
    ) -> Result<Option<&RecordBytes>, journal::Error> {
        self.summary.ok_or(journal::Error::Head)?;
        for record in self.records[MAX_HISTORY_RECORDS - self.count..]
            .iter()
            .rev()
        {
            if !journal::JournalRecord::parse(&record.journal)?
                .input()
                .phase
                .is_enrollment()
            {
                continue;
            }
            if credential::CredentialRecord::parse(&record.credential)
                .map_err(|_| journal::Error::Record)?
                .input()
                .creation_operation
                == operation
            {
                return Ok(Some(record));
            }
        }
        Ok(None)
    }

    pub(crate) fn attempt_operation(
        &self,
        operation: [u8; 32],
    ) -> Result<Option<&RecordBytes>, journal::Error> {
        self.summary.ok_or(journal::Error::Head)?;
        for record in self.records[MAX_HISTORY_RECORDS - self.count..]
            .iter()
            .rev()
        {
            if journal::JournalRecord::parse(&record.journal)?
                .attempt()
                .is_some_and(|a| a.operation == operation)
            {
                return Ok(Some(record));
            }
        }
        Ok(None)
    }

    pub(crate) fn non_enrollment_operation(
        &self,
        operation: [u8; 32],
    ) -> Result<bool, journal::Error> {
        self.summary.ok_or(journal::Error::Head)?;
        for record in &self.records[MAX_HISTORY_RECORDS - self.count..] {
            let parsed = journal::JournalRecord::parse(&record.journal)?;
            if parsed.attempt().is_some_and(|a| a.operation == operation)
                || parsed.dummy().is_some_and(|d| d.operation == operation)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(crate) fn has_operation(&self, operation: [u8; 32]) -> Result<bool, journal::Error> {
        Ok(self.non_enrollment_operation(operation)?
            || self.enrollment_operation(operation)?.is_some())
    }
    pub(crate) fn dummy_record(&self) -> Result<Option<&RecordBytes>, journal::Error> {
        let expected = self.summary.ok_or(journal::Error::Head)?.dummy;
        let Some(expected) = expected else {
            return Ok(None);
        };
        for record in &self.records[MAX_HISTORY_RECORDS - self.count..] {
            let parsed = journal::JournalRecord::parse(&record.journal)?;
            if parsed.raw_object_id() == expected && parsed.dummy().is_some() {
                return Ok(Some(record));
            }
        }
        Err(journal::Error::Head)
    }

    pub(crate) fn latest_credential(
        &self,
        id: u64,
    ) -> Result<Option<&RecordBytes>, journal::Error> {
        self.summary.ok_or(journal::Error::Head)?;
        for record in self.records[MAX_HISTORY_RECORDS - self.count..]
            .iter()
            .rev()
        {
            if journal::JournalRecord::parse(&record.journal)?
                .input()
                .credential_id
                == id
            {
                return Ok(Some(record));
            }
        }
        Ok(None)
    }

    pub(crate) fn append_enrollment(
        &mut self,
        record: &RecordBytes,
        store: [u8; 32],
        buffer: RawHandle,
    ) -> Result<(), journal::Error> {
        if self.count == MAX_HISTORY_RECORDS {
            return Err(journal::Error::Incomplete);
        }
        record.entry(store, buffer)?;
        let head = journal::JournalRecord::parse(&record.journal)?.raw_object_id();
        // Move the original oldest-first suffix left within the same classified storage. The
        // type contains only bytes, owns no external resources and has no Drop; no verifier is
        // copied through Ordinary storage or a temporary Rust value during this shift.
        unsafe {
            let base = self.records.as_mut_ptr();
            core::ptr::copy(
                base.add(MAX_HISTORY_RECORDS - self.count),
                base.add(MAX_HISTORY_RECORDS - self.count - 1),
                self.count,
            );
        }
        let last = &mut self.records[MAX_HISTORY_RECORDS - 1];
        last.clear();
        last.journal.copy_from_slice(&record.journal);
        last.credential.copy_from_slice(&record.credential);
        last.identity.copy_from_slice(&record.identity);
        last.identity_len = record.identity_len;
        self.count += 1;
        match self.check_history(store, Some(head), buffer, MAX_HISTORY_RECORDS as u64) {
            Ok(summary) => {
                self.summary = Some(summary);
                Ok(())
            }
            Err(error) => {
                self.invalidate();
                Err(error)
            }
        }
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

#[cfg(test)]
mod init_in_place_tests {
    extern crate std;

    use super::{RecoveredHistory, MAX_HISTORY_RECORDS};

    #[test]
    fn initializes_history_directly_in_uninitialized_storage() {
        let storage = std::boxed::Box::<RecoveredHistory>::new_uninit();
        let pointer = std::boxed::Box::into_raw(storage).cast::<RecoveredHistory>();
        unsafe { RecoveredHistory::init_in_place(pointer) };

        let initialized = unsafe { std::boxed::Box::from_raw(pointer) };
        assert_eq!(initialized.count, 0);
        assert!(initialized.summary.is_none());
        assert_eq!(initialized.store, None);
        assert_eq!(initialized.records.len(), MAX_HISTORY_RECORDS);
        assert!(initialized.records.iter().all(|record| {
            record.journal.iter().all(|&byte| byte == 0)
                && record.credential.iter().all(|&byte| byte == 0)
                && record.identity.iter().all(|&byte| byte == 0)
                && record.identity_len == 0
        }));
    }
}
