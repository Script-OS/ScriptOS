//! Identity's read-only creation resolver. The runtime adapter owns raw recovery/claims, current
//! Receive provenance and Buffer custody. This core never reads another domain or accepts an
//! orphan object as a replacement for a missing event in the recovered Head history.

use shared::kernel_abi::{
    ProcessBootContextObservation, ReceivedInvocationEnvelope, ReceivedIssuerKind,
    ReceivedSubjectKind,
};
use shared::{identity_creation as creation, identity_service as service};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Protocol(service::Error),
    History(creation::Error),
    InvalidCallerPolicy,
    NotAuthorized,
}

/// Provider-local binding of its live ProcessSelf observation and machine-selected caller roles.
/// This is not an IPC object or proof of authority. Construct it from the single boot projection,
/// never from a request, historical created_by, or a caller-supplied "expected" generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallerPolicy {
    own_context: ProcessBootContextObservation,
    credential_role: u64,
    assembler_role: u64,
}

impl CallerPolicy {
    pub fn new(
        own_context: ProcessBootContextObservation,
        credential_role: u64,
        assembler_role: u64,
    ) -> Result<Self, Error> {
        if credential_role == 0
            || assembler_role == 0
            || credential_role == assembler_role
            || credential_role == own_context.root_role()
            || assembler_role == own_context.root_role()
        {
            return Err(Error::InvalidCallerPolicy);
        }
        Ok(Self {
            own_context,
            credential_role,
            assembler_role,
        })
    }

    /// The adapter calls this on the envelope just copied by Receive on its exact initial provider
    /// handle, before looking up history or interpreting the attached Buffer. The kernel owns live
    /// Process/Endpoint generations, package-instance identity and the single SYSTEM workspace
    /// generation invariant; a fabricated/replayed envelope cannot replace that Receive boundary.
    pub fn authorize(
        self,
        envelope: ReceivedInvocationEnvelope,
    ) -> Result<service::Request, Error> {
        if !envelope.is_well_formed() {
            return Err(Error::Protocol(service::Error::Shape));
        }
        let caller = envelope.origin;
        if envelope.delegated
            || caller != envelope.current_sender
            || caller.subject_kind != ReceivedSubjectKind::BootRoot
            || caller.issuer_kind != ReceivedIssuerKind::BootServiceSet
            || caller.subject_primary != self.own_context.boot_generation()
            || caller.issuer_revision != self.own_context.boot_generation()
            || caller.workspace_id != self.own_context.system_workspace()
            || (caller.subject_role != self.credential_role
                && caller.subject_role != self.assembler_role)
        {
            return Err(Error::NotAuthorized);
        }
        // An assembler may observe recovery but may not enumerate original creation/user records.
        if caller.subject_role == self.assembler_role
            && envelope.operation != service::DESCRIBE_RECOVERY
        {
            return Err(Error::NotAuthorized);
        }
        service::Request::decode(envelope).map_err(Error::Protocol)
    }
}

/// Authorize the current direct caller before touching any history or output. Runtime must still
/// obtain the envelope through its live initial Endpoint and validate deadline/Buffer custody.
pub fn reply_to_received_request(
    policy: CallerPolicy,
    envelope: ReceivedInvocationEnvelope,
    store_id: [u8; 32],
    head: Option<[u8; 32]>,
    entries: &[creation::HistoryEntry<'_>],
    max_records: u64,
    output: &mut [u8],
) -> Result<service::Reply, Error> {
    let request = policy.authorize(envelope)?;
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
    if !request.is_canonical() {
        return Err(Error::Protocol(service::Error::Shape));
    }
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
