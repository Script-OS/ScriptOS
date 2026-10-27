//! Identity's read-only creation resolver. The runtime adapter owns raw recovery/claims, current
//! Receive provenance and Buffer custody. This core never reads another domain or accepts an
//! orphan object as a replacement for a missing event in the recovered Head history.

use shared::kernel_abi::{ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind};
use shared::{caller_source::CallerSource, service_bindings::ServiceBindings};
use shared::{identity_creation as creation, identity_service as service};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Protocol(service::Error),
    History(creation::Error),
    InvalidCallerPolicy,
    NotAuthorized,
    NotRecovered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryError<E> {
    Source(E),
    History(creation::Error),
    ObjectBinding,
}

const HISTORY_CAPACITY: usize = shared::system_boot::IDENTITY_MAX_HISTORY_RECORDS as usize;

pub(crate) struct RecordBytes {
    pub(crate) journal: [u8; creation::BYTES],
    pub(crate) user: [u8; shared::identity_user_record::MAX_BYTES],
    pub(crate) user_len: usize,
    pub(crate) membership: [u8; shared::identity_membership::BYTES],
}

impl RecordBytes {
    const EMPTY: Self = Self {
        journal: [0; creation::BYTES],
        user: [0; shared::identity_user_record::MAX_BYTES],
        user_len: 0,
        membership: [0; shared::identity_membership::BYTES],
    };

    pub(crate) fn entry(&self) -> Result<creation::HistoryEntry<'_>, creation::Error> {
        let record = creation::CreationRecord::parse(&self.journal)?;
        creation::HistoryEntry::parse(
            &self.journal,
            &self.user[..self.user_len],
            (record.input().initial_membership != [0; 32]).then_some(self.membership.as_slice()),
        )
    }
}

#[derive(Clone, Copy)]
struct RecoveredState {
    store_id: [u8; 32],
    head: Option<[u8; 32]>,
    summary: creation::HistorySummary,
}

/// Owned, bounded original bytes for one immutable recovered Head. Suitable for a root-local
/// static allocation; it needs no heap, persistent index or self-referential borrowed views.
/// A failed reload invalidates the previous observation before any source read can occur.
pub struct RecoveredHistory {
    records: [RecordBytes; HISTORY_CAPACITY],
    count: usize,
    state: Option<RecoveredState>,
}

impl RecoveredHistory {
    pub(crate) fn invalidate(&mut self) {
        self.state = None;
        self.count = 0;
    }

    pub const fn new() -> Self {
        Self {
            records: [const { RecordBytes::EMPTY }; HISTORY_CAPACITY],
            count: 0,
            state: None,
        }
    }

    /// The adapter passes the actual ReadRef result (Ok(None) only for verified absence), and
    /// store_id from the independently authenticated raw session. Each object read must
    /// return the complete claimed object in this same domain and authenticated raw session,
    /// or an error. The captured Head names immutable objects; unrelated domains may advance
    /// the raw anchor without changing this history. No global raw snapshot is required.
    /// Transport failure and a too-large object must never become truncated success or absence.
    pub fn recover<E>(
        &mut self,
        store_id: [u8; 32],
        head: Result<Option<[u8; 32]>, E>,
        max_records: u64,
        mut read_object: impl FnMut([u8; 32], &mut [u8]) -> Result<usize, E>,
    ) -> Result<creation::HistorySummary, RecoveryError<E>> {
        self.invalidate();
        let head = head.map_err(RecoveryError::Source)?;
        if store_id == [0; 32] || head == Some([0; 32]) {
            return Err(RecoveryError::History(creation::Error::Head));
        }
        let limit = max_records.min(HISTORY_CAPACITY as u64) as usize;
        let mut cursor = head;
        while let Some(object_id) = cursor {
            if self.count == limit {
                return Err(RecoveryError::History(creation::Error::Incomplete));
            }
            let slot = &mut self.records[self.count];
            let length =
                read_object(object_id, &mut slot.journal).map_err(RecoveryError::Source)?;
            if length != creation::BYTES {
                return Err(RecoveryError::History(creation::Error::Format));
            }
            let record =
                creation::CreationRecord::parse(&slot.journal).map_err(RecoveryError::History)?;
            if record.raw_object_id() != object_id {
                return Err(RecoveryError::ObjectBinding);
            }
            let fields = record.input();
            if fields.store_id != store_id {
                return Err(RecoveryError::History(creation::Error::Link));
            }
            // The Head ordinal already proves a necessary lower bound on the complete prefix.
            if fields.sequence > limit as u64 {
                return Err(RecoveryError::History(creation::Error::Incomplete));
            }
            let length =
                read_object(fields.user_record, &mut slot.user).map_err(RecoveryError::Source)?;
            if length > slot.user.len() {
                return Err(RecoveryError::History(creation::Error::Format));
            }
            slot.user_len = length;
            if fields.initial_membership != [0; 32] {
                let length = read_object(fields.initial_membership, &mut slot.membership)
                    .map_err(RecoveryError::Source)?;
                if length != shared::identity_membership::BYTES {
                    return Err(RecoveryError::History(creation::Error::Format));
                }
            }
            slot.entry().map_err(RecoveryError::History)?;
            self.count += 1;
            cursor = (fields.previous != [0; 32]).then_some(fields.previous);
        }
        self.records[..self.count].reverse();
        let summary = self
            .with_entries(|entries| creation::check_history(store_id, head, entries, limit as u64))
            .map_err(RecoveryError::History)?
            .map_err(RecoveryError::History)?;
        self.state = Some(RecoveredState {
            store_id,
            head,
            summary,
        });
        Ok(summary)
    }

    pub fn summary(&self) -> Option<creation::HistorySummary> {
        self.state.map(|state| state.summary)
    }

    pub fn reply(
        &self,
        policy: CallerPolicy<'_>,
        envelope: ReceivedInvocationEnvelope,
        source: CallerSource,
        output: &mut [u8],
    ) -> Result<service::Reply, Error> {
        let request = policy.authorize(envelope, source)?;
        let state = self.state.ok_or(Error::NotRecovered)?;
        self.with_entries(|entries| {
            reply_to_recovered_history(
                request,
                state.store_id,
                state.head,
                entries,
                HISTORY_CAPACITY as u64,
                output,
            )
        })
        .map_err(Error::History)?
    }

    pub(crate) fn creation_state(
        &self,
    ) -> Result<([u8; 32], Option<[u8; 32]>, creation::HistorySummary), Error> {
        let state = self.state.ok_or(Error::NotRecovered)?;
        Ok((state.store_id, state.head, state.summary))
    }

    pub(crate) fn operation_event(&self, operation: [u8; 32]) -> Result<Option<[u8; 32]>, Error> {
        self.state.ok_or(Error::NotRecovered)?;
        for record in self.records[..self.count].iter().rev() {
            let entry = record.entry().map_err(Error::History)?;
            if entry.user().input().creation_operation == operation {
                return Ok(Some(entry.record().raw_object_id()));
            }
        }
        Ok(None)
    }

    pub(crate) fn prepare_first(
        &self,
        operation: [u8; 32],
        input: &service::FirstCreationInput<'_>,
        normal: (u64, u32),
        rights: shared::identity_membership::Rights,
    ) -> Result<RecordBytes, Error> {
        use shared::{
            assembly_data_grant::PrincipalRef, identity_membership as member,
            identity_user_record as user,
        };
        let state = self.state.ok_or(Error::NotRecovered)?;
        if self.count == HISTORY_CAPACITY || normal.0 == 0 || normal.1 == 0 {
            return Err(Error::History(creation::Error::Incomplete));
        }
        if state.summary.created_users != 0
            || state
                .summary
                .latest
                .is_some_and(|r| r.phase == creation::Phase::Prepare)
        {
            return Err(Error::History(creation::Error::Bootstrap));
        }
        let previous = state.summary.latest;
        // Allocation follows the original durable high-water mark, including aborted entries.
        // Its initial0+1 is an ordinal, never bootstrap authorization.
        let user_id = previous
            .map_or(0, |r| r.reserved_user_id)
            .checked_add(1)
            .ok_or(Error::History(creation::Error::Incomplete))?;
        let sequence = previous
            .map_or(0, |r| r.sequence)
            .checked_add(1)
            .ok_or(Error::History(creation::Error::Incomplete))?;
        let mut bytes = RecordBytes::EMPTY;
        bytes.user_len = user::encode(
            &user::RecordInput {
                user_id,
                identity_revision: 1,
                created_by: input.origin,
                creation_operation: operation,
                state: user::UserState::Active,
                login_name: input.login_name,
                display_name: input.display_name,
            },
            &mut bytes.user,
        )
        .map_err(|_| Error::History(creation::Error::User))?;
        member::encode(
            &member::RecordInput {
                workspace_id: normal.0,
                workspace_generation: normal.1,
                subject: PrincipalRef::User(user_id),
                rights,
                membership_epoch: 1,
                state: member::State::Prepared,
                granted_by: input.origin,
                operation,
            },
            &mut bytes.membership,
        )
        .map_err(|_| Error::History(creation::Error::Membership))?;
        creation::encode(
            &creation::RecordInput {
                phase: creation::Phase::Prepare,
                kind: creation::CreationKind::Bootstrap,
                sequence,
                reserved_user_id: user_id,
                previous: state.head.unwrap_or([0; 32]),
                store_id: state.store_id,
                user_record: shared::raw_store::raw_store_object_id(&bytes.user[..bytes.user_len]),
                initial_membership: shared::raw_store::raw_store_object_id(&bytes.membership),
                credential_id: 0,
                credential_generation: 0,
            },
            &mut bytes.journal,
        )
        .map_err(Error::History)?;
        bytes.entry().map_err(Error::History)?;
        Ok(bytes)
    }

    pub(crate) fn check_prepare_replay(
        &self,
        event: [u8; 32],
        input: &service::FirstCreationInput<'_>,
        normal: (u64, u32),
        rights: shared::identity_membership::Rights,
    ) -> Result<(), Error> {
        let entry = self.event(event)?;
        let user = entry.user().input();
        let member = entry
            .membership()
            .ok_or(Error::History(creation::Error::Membership))?
            .input();
        if user.created_by != input.origin
            || user.login_name != input.login_name
            || user.display_name != input.display_name
            || (member.workspace_id, member.workspace_generation) != normal
            || member.rights != rights
        {
            return Err(Error::History(creation::Error::ReusedOperation));
        }
        Ok(())
    }

    pub(crate) fn commit_first(
        &self,
        event: [u8; 32],
        credential_id: u64,
        credential_generation: u64,
        normal: (u64, u32),
        rights: shared::identity_membership::Rights,
    ) -> Result<RecordBytes, Error> {
        let state = self.state.ok_or(Error::NotRecovered)?;
        if self.count == HISTORY_CAPACITY {
            return Err(Error::History(creation::Error::Incomplete));
        }
        let prepared = self.event(event)?;
        let previous = prepared.record().input();
        let member = prepared
            .membership()
            .ok_or(Error::History(creation::Error::Membership))?
            .input();
        if state.head != Some(event)
            || previous.phase != creation::Phase::Prepare
            || previous.kind != creation::CreationKind::Bootstrap
            || credential_id == 0
            || credential_generation == 0
            || (member.workspace_id, member.workspace_generation) != normal
            || member.rights != rights
        {
            return Err(Error::History(creation::Error::Link));
        }
        let mut bytes = RecordBytes::EMPTY;
        bytes.user_len = prepared.user().as_bytes().len();
        bytes.user[..bytes.user_len].copy_from_slice(prepared.user().as_bytes());
        bytes
            .membership
            .copy_from_slice(prepared.membership().unwrap().as_bytes());
        creation::encode(
            &creation::RecordInput {
                phase: creation::Phase::Created,
                sequence: previous
                    .sequence
                    .checked_add(1)
                    .ok_or(Error::History(creation::Error::Incomplete))?,
                previous: event,
                credential_id,
                credential_generation,
                ..previous
            },
            &mut bytes.journal,
        )
        .map_err(Error::History)?;
        bytes.entry().map_err(Error::History)?;
        Ok(bytes)
    }

    pub(crate) fn committed_for_prepare(
        &self,
        event: [u8; 32],
        credential_id: u64,
        credential_generation: u64,
    ) -> Result<Option<[u8; 32]>, Error> {
        for record in &self.records[..self.count] {
            let fields = record.entry().map_err(Error::History)?.record().input();
            if fields.previous == event && fields.phase == creation::Phase::Created {
                return if fields.credential_id == credential_id
                    && fields.credential_generation == credential_generation
                {
                    Ok(Some(shared::raw_store::raw_store_object_id(
                        &record.journal,
                    )))
                } else {
                    Err(Error::History(creation::Error::Credential))
                };
            }
        }
        Ok(None)
    }

    pub(crate) fn retain_creation(&mut self, record: RecordBytes) -> Result<(), Error> {
        let state = self.state.ok_or(Error::NotRecovered)?;
        if self.count == HISTORY_CAPACITY {
            return Err(Error::History(creation::Error::Incomplete));
        }
        let head = shared::raw_store::raw_store_object_id(&record.journal);
        self.records[self.count] = record;
        self.count += 1;
        let summary = self
            .with_entries(|entries| {
                creation::check_history(
                    state.store_id,
                    Some(head),
                    entries,
                    HISTORY_CAPACITY as u64,
                )
            })
            .map_err(Error::History)?
            .map_err(Error::History)?;
        self.state = Some(RecoveredState {
            head: Some(head),
            summary,
            ..state
        });
        Ok(())
    }

    pub(crate) fn event(&self, event: [u8; 32]) -> Result<creation::HistoryEntry<'_>, Error> {
        self.state.ok_or(Error::NotRecovered)?;
        self.records[..self.count]
            .iter()
            .find(|r| shared::raw_store::raw_store_object_id(&r.journal) == event)
            .ok_or(Error::History(creation::Error::Head))?
            .entry()
            .map_err(Error::History)
    }

    pub(crate) fn encode_creation(
        &self,
        event: [u8; 32],
        output: &mut [u8],
    ) -> Result<usize, Error> {
        let state = self.state.ok_or(Error::NotRecovered)?;
        service::Observation {
            store_id: state.store_id,
            head: state.head,
            sequence: state.summary.latest.map_or(0, |r| r.sequence),
            created_users: state.summary.created_users,
            entry: Some(self.event(event)?),
        }
        .encode(output)
        .map_err(Error::Protocol)
    }

    /// Called only after the exact live Credential edge has been authorized. Resolve the latest
    /// name state in this original writer, without returning an older active revision on failure.
    pub(crate) fn resolve_authentication(
        &self,
        login: &str,
        output: &mut [u8],
    ) -> Result<Option<usize>, Error> {
        let state = self.state.ok_or(Error::NotRecovered)?;
        for record in self.records[..self.count].iter().rev() {
            let entry = record.entry().map_err(Error::History)?;
            let user = entry.user().input();
            if user.login_name != login {
                continue;
            }
            if user.state != shared::identity_user_record::UserState::Active
                || entry.record().input().phase != creation::Phase::Created
            {
                return Ok(None);
            }
            return service::Observation {
                store_id: state.store_id,
                head: state.head,
                sequence: state.summary.latest.map_or(0, |r| r.sequence),
                created_users: state.summary.created_users,
                entry: Some(entry),
            }
            .encode(output)
            .map(Some)
            .map_err(Error::Protocol);
        }
        Ok(None)
    }

    /// The latest exact User/Created fact owns effective initial membership. The immutable
    /// initial membership bytes remain Prepared; only the actual Created commit makes them live.
    #[cfg(any(target_os = "scriptos", test))]
    pub(crate) fn current_admission_fields(
        &self,
        user_id: u64,
        credential_id: u64,
        generation: u64,
        normal: (u64, u32),
    ) -> Result<(u64, u64), crate::identity_admission::Error> {
        use crate::identity_admission::Error;
        self.state.ok_or(Error::Unavailable)?;
        for bytes in self.records[..self.count].iter().rev() {
            let entry = bytes.entry().map_err(|_| Error::History)?;
            let user = entry.user().input();
            if user.user_id != user_id {
                continue;
            }
            let fact = entry.record().input();
            if user.state != shared::identity_user_record::UserState::Active
                || fact.phase != creation::Phase::Created
                || fact.credential_id != credential_id
                || fact.credential_generation != generation
            {
                return Err(Error::Rejected);
            }
            let member = entry.membership().ok_or(Error::Rejected)?.input();
            if member.subject != shared::assembly_data_grant::PrincipalRef::User(user_id)
                || (member.workspace_id, member.workspace_generation) != normal
                || member.rights.admission & shared::identity_membership::admission::ENTER == 0
                || member.state != shared::identity_membership::State::Prepared
            {
                return Err(Error::Rejected);
            }
            return Ok((user.identity_revision, member.membership_epoch));
        }
        Err(Error::Rejected)
    }

    fn with_entries<T>(
        &self,
        use_entries: impl FnOnce(&[creation::HistoryEntry<'_>]) -> T,
    ) -> Result<T, creation::Error> {
        if self.count == 0 {
            return Ok(use_entries(&[]));
        }
        let first = self.records[0].entry()?;
        let mut entries = [first; HISTORY_CAPACITY];
        for (entry, bytes) in entries.iter_mut().zip(&self.records[..self.count]) {
            *entry = bytes.entry()?;
        }
        Ok(use_entries(&entries[..self.count]))
    }
}

/// Borrow of the immutable client edges projected by the original checked assembly owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallerPolicy<'a> {
    bindings: ServiceBindings<'a>,
    provider_slot: u32,
}

impl<'a> CallerPolicy<'a> {
    pub fn new(bindings: ServiceBindings<'a>, provider_slot: u32) -> Result<Self, Error> {
        if !bindings
            .clients()
            .flatten()
            .any(|row| row.provider_slot == provider_slot)
        {
            return Err(Error::InvalidCallerPolicy);
        }
        Ok(Self {
            bindings,
            provider_slot,
        })
    }

    /// Creation routes are restricted to the exact immutable Credential edge; ordinary reader
    /// edges do not obtain write authority from membership in the same bindings list.
    pub fn authorize_creation(
        self,
        envelope: ReceivedInvocationEnvelope,
        source: CallerSource,
        credential: CallerSource,
    ) -> Result<service::CreationRequest, Error> {
        self.authorize_exact_service(envelope, source, credential)?;
        service::CreationRequest::decode(envelope).map_err(Error::Protocol)
    }

    pub fn authorize_authentication(
        self,
        envelope: ReceivedInvocationEnvelope,
        source: CallerSource,
        credential: CallerSource,
    ) -> Result<service::AuthenticationRequest, Error> {
        self.authorize_exact_service(envelope, source, credential)?;
        service::AuthenticationRequest::decode(envelope).map_err(Error::Protocol)
    }

    pub fn authorize_admission(
        self,
        envelope: ReceivedInvocationEnvelope,
        source: CallerSource,
        seat: CallerSource,
    ) -> Result<shared::identity_admission::Request, Error> {
        self.authorize_exact_service(envelope, source, seat)?;
        shared::identity_admission::Request::decode(envelope).map_err(Error::Protocol)
    }
    pub(crate) fn own_source(self) -> CallerSource {
        self.bindings.own()
    }

    fn authorize_exact_service(
        self,
        envelope: ReceivedInvocationEnvelope,
        source: CallerSource,
        credential: CallerSource,
    ) -> Result<(), Error> {
        let caller = envelope.origin;
        if source != credential
            || credential == self.bindings.own()
            || !self.bindings.admits(self.provider_slot, credential)
            || envelope.delegated
            || caller != envelope.current_sender
            || caller.subject_kind != ReceivedSubjectKind::System
            || caller.issuer_kind != ReceivedIssuerKind::Assembler
        {
            return Err(Error::NotAuthorized);
        }
        Ok(())
    }

    /// The adapter calls this on the envelope just copied by Receive on its exact initial provider
    /// handle, before looking up history or interpreting the attached Buffer. The kernel owns live
    /// Process/Endpoint generations, package-instance identity and the single SYSTEM workspace
    /// generation invariant; a fabricated/replayed envelope cannot replace that Receive boundary.
    pub fn authorize(
        self,
        envelope: ReceivedInvocationEnvelope,
        source: CallerSource,
    ) -> Result<service::Request, Error> {
        if !envelope.is_well_formed() {
            return Err(Error::Protocol(service::Error::Shape));
        }
        let caller = envelope.origin;
        if envelope.delegated
            || caller != envelope.current_sender
            || caller.subject_kind != ReceivedSubjectKind::System
            || caller.issuer_kind != ReceivedIssuerKind::Assembler
            || !self.bindings.admits(self.provider_slot, source)
        {
            return Err(Error::NotAuthorized);
        }
        service::Request::decode(envelope).map_err(Error::Protocol)
    }
}

/// Authorize the current direct caller before touching any history or output. Runtime must still
/// obtain the envelope through its live initial Endpoint and validate deadline/Buffer custody.
pub fn reply_to_received_request(
    policy: CallerPolicy<'_>,
    envelope: ReceivedInvocationEnvelope,
    source: CallerSource,
    store_id: [u8; 32],
    head: Option<[u8; 32]>,
    entries: &[creation::HistoryEntry<'_>],
    max_records: u64,
    output: &mut [u8],
) -> Result<service::Reply, Error> {
    let request = policy.authorize(envelope, source)?;
    reply_to_recovered_history(request, store_id, head, entries, max_records, output)
}

/// `head = None` means verified absence in the current recovered domain, never an I/O error.
/// The adapter must bound record acquisition before calling, authorize the direct caller before
/// business lookup, and keep this immutable history pinned until the reply's write is complete.
/// Its acquisition ceiling cannot exceed IDENTITY_MAX_HISTORY_RECORDS; this core also enforces
/// that artifact limit even when the supplied local budget is larger.
/// `output` starts at the already checked request offset within the granted writable window.
fn reply_to_recovered_history(
    request: service::Request,
    store_id: [u8; 32],
    head: Option<[u8; 32]>,
    entries: &[creation::HistoryEntry<'_>],
    max_records: u64,
    output: &mut [u8],
) -> Result<service::Reply, Error> {
    let summary = creation::check_history(
        store_id,
        head,
        entries,
        max_records.min(shared::system_boot::IDENTITY_MAX_HISTORY_RECORDS),
    )
    .map_err(Error::History)?;
    let entry = match request.query {
        service::Query::DescribeRecovery => None,
        service::Query::ResolveCreation { event } => {
            let Some(entry) = entries
                .iter()
                .find(|entry| entry.record().raw_object_id() == event)
            else {
                return service::Reply::new(request, service::Status::NotFound, 0)
                    .map_err(Error::Protocol);
            };
            // Reborrow the original canonical records, including membership when present.
            Some(
                creation::HistoryEntry::parse(
                    entry.record().as_bytes(),
                    entry.user().as_bytes(),
                    entry.membership().map(|m| m.as_bytes()),
                )
                .map_err(Error::History)?,
            )
        }
    };
    let observation = service::Observation {
        store_id,
        head,
        sequence: summary.latest.map_or(0, |r| r.sequence),
        created_users: summary.created_users,
        entry,
    };
    if output.len() < request.window_bytes() as usize {
        return Err(Error::Protocol(service::Error::Output));
    }
    let bytes = observation.encode(output).map_err(Error::Protocol)?;
    service::Reply::new(request, service::Status::Success, bytes as u64).map_err(Error::Protocol)
}
