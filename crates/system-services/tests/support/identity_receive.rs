//! Synthetic Receive fixture shared by service-core tests and the original raw recovery corpus.
//! It exercises the service's checks; it does not authenticate a live kernel Endpoint.
use scriptos_system_services::identity_recovery::{self, CallerPolicy, Error};
use shared::kernel_abi::*;
use shared::{identity_creation, identity_service};

pub fn policy() -> CallerPolicy {
    CallerPolicy::new(ProcessBootContextObservation::new(7, 9, 1).unwrap(), 10, 11).unwrap()
}

pub fn envelope(request: identity_service::Request, role: u64) -> ReceivedInvocationEnvelope {
    let caller = ReceivedCallerIdentity {
        process_slot: role as u32,
        process_generation: 2,
        subject_kind: ReceivedSubjectKind::BootRoot,
        issuer_kind: ReceivedIssuerKind::BootServiceSet,
        workspace_generation: 1,
        subject_primary: 7,
        subject_role: role,
        workspace_id: 1,
        package_instance_id: role + 100,
        issuer_revision: 7,
    };
    let mut words = [0; MAX_DESCRIPTOR_WORDS as usize];
    words[..5].copy_from_slice(&request.descriptor_words());
    let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
    attachments[0] = request.buffer;
    ReceivedInvocationEnvelope {
        expects_reply: true,
        delegated: false,
        interface_revision: identity_service::INTERFACE_REVISION,
        operation: request.operation(),
        inline_count: 0,
        descriptor_word_count: request.descriptor_word_count(),
        attachment_count: 1,
        delegation_depth: 0,
        deadline: AbsoluteDeadline::new(1_000_000, 1),
        call_slot: 1,
        call_generation: 2,
        audit_trace_epoch: 1,
        audit_trace_sequence: 1,
        endpoint_slot: 12,
        endpoint_generation: 3,
        endpoint_epoch: 4,
        origin: caller,
        current_sender: caller,
        inline_words: [0; MAX_INLINE_WORDS as usize],
        descriptor_words: words,
        attachments,
    }
}

pub fn serve_as_credential(
    request: identity_service::Request,
    store: [u8; 32],
    head: Option<[u8; 32]>,
    entries: &[identity_creation::HistoryEntry<'_>],
    max_records: u64,
    output: &mut [u8],
) -> Result<identity_service::Reply, Error> {
    identity_recovery::reply_to_received_request(
        policy(),
        envelope(request, 10),
        store,
        head,
        entries,
        max_records,
        output,
    )
}
