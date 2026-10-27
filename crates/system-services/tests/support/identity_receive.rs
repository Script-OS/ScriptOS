//! Synthetic Receive fixture shared by service-core tests and the original raw recovery corpus.
//! It exercises the service's checks; it does not authenticate a live kernel Endpoint.
use scriptos_system_services::identity_recovery::CallerPolicy;
use shared::kernel_abi::*;
use shared::{caller_source::CallerSource, identity_service, service_bindings::ServiceBindings};

const fn bindings_bytes() -> [u8; 104] {
    let mut bytes = [0; 104];
    bytes[0] = b'S';
    bytes[1] = b'O';
    bytes[2] = b'S';
    bytes[3] = b'S';
    bytes[4] = b'V';
    bytes[5] = b'C';
    bytes[6] = b'0';
    bytes[7] = b'1';
    bytes[8] = 1;
    bytes[10] = 56;
    bytes[12] = 1;
    bytes[48] = 99;
    let mut i = 0;
    while i < 32 {
        bytes[16 + i] = 0xaa;
        bytes[64 + i] = 0x77;
        i += 1;
    }
    bytes[56] = 3;
    bytes[60] = 10;
    bytes[96] = 4;
    bytes
}
pub static BINDINGS_BYTES: [u8; 104] = bindings_bytes();

pub fn policy() -> CallerPolicy<'static> {
    CallerPolicy::new(ServiceBindings::parse(&BINDINGS_BYTES).unwrap(), 3).unwrap()
}

pub fn source(instance: u64) -> CallerSource {
    CallerSource::new(
        match instance {
            10 => [0x77; 32],
            11 => [0x88; 32],
            _ => [0x99; 32],
        },
        instance as u16,
    )
    .unwrap()
}

pub fn envelope(request: identity_service::Request, role: u64) -> ReceivedInvocationEnvelope {
    let caller = ReceivedCallerIdentity {
        process_slot: role as u32,
        process_generation: 2,
        subject_kind: ReceivedSubjectKind::System,
        issuer_kind: ReceivedIssuerKind::Assembler,
        workspace_generation: 1,
        subject_primary: 7,
        subject_role: role,
        workspace_id: 1,
        package_instance_id: role,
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
