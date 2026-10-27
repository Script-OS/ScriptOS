//! C4 service wire routing. These helpers carry no runtime authority: the parent keeps the
//! current BootGeneration, Endpoint, Invocation, Borrow and MM bulk transaction proofs.
use super::*;
use crate::lifecycle::RootRoleId;
use shared::{
    identity_service as identity, package_catalog_service as package, raw_store_service as raw,
    system_boot::*,
};

const C4_RAW_STORE_ROLE: u64 = QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize];
const C4_PACKAGE_ROLE: u64 = QEMU_VIRT_M1_ROOT_ROLE_IDS[PACKAGE_ROOT_INDEX];
const C4_IDENTITY_ROLE: u64 = QEMU_VIRT_M1_ROOT_ROLE_IDS[IDENTITY_ROOT_INDEX];
const C4_CREDENTIAL_ROLE: u64 = QEMU_VIRT_M1_ROOT_ROLE_IDS[CREDENTIAL_ROOT_INDEX];
const C4_ASSEMBLER_ROLE: u64 = QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX];
const M1_AUDIT_ROLE: u64 = QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_AUDIT_ROOT_INDEX as usize];
const M1_PM_ROLE: u64 = QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_PM_ROOT_INDEX as usize];

pub(super) fn client(caller: RootRoleId, provider: RootRoleId) -> Option<RawHandle> {
    match (caller.raw(), provider.raw()) {
        (C4_ASSEMBLER_ROLE, M1_PM_ROLE) => Some(assembler_pm_start_handle()),
        (M1_AUDIT_ROLE, C4_RAW_STORE_ROLE) => {
            Some(m1_audit_initial_handles()[M1_AUDIT_RAW_CLIENT_SLOT as usize])
        }
        (C4_PACKAGE_ROLE, C4_RAW_STORE_ROLE) => {
            Some(package_initial_handles()[PACKAGE_RAW_CLIENT_SLOT as usize])
        }
        (C4_IDENTITY_ROLE, C4_RAW_STORE_ROLE) => {
            Some(identity_initial_handles()[IDENTITY_RAW_CLIENT_SLOT as usize])
        }
        (C4_CREDENTIAL_ROLE, C4_RAW_STORE_ROLE) => {
            Some(credential_initial_handles()[CREDENTIAL_RAW_CLIENT_SLOT as usize])
        }
        (C4_ASSEMBLER_ROLE, C4_RAW_STORE_ROLE) => {
            Some(assembler_initial_handles()[ASSEMBLER_RAW_CLIENT_SLOT as usize])
        }
        (C4_ASSEMBLER_ROLE, C4_PACKAGE_ROLE) => {
            Some(assembler_initial_handles()[ASSEMBLER_PACKAGE_CLIENT_SLOT as usize])
        }
        (C4_CREDENTIAL_ROLE, C4_IDENTITY_ROLE) => {
            Some(credential_initial_handles()[CREDENTIAL_IDENTITY_CLIENT_SLOT as usize])
        }
        _ => None,
    }
}

pub(super) fn is_provider(root: RootRoleId) -> bool {
    matches!(
        root.raw(),
        C4_RAW_STORE_ROLE | C4_PACKAGE_ROLE | C4_IDENTITY_ROLE | M1_PM_ROLE
    )
}

pub(super) fn allows(
    caller: RootRoleId,
    provider: RootRoleId,
    operation: shared::kernel_abi::OperationId,
) -> bool {
    if client(caller, provider).is_none() {
        return false;
    }
    let operations: &[shared::kernel_abi::OperationId] = match (caller.raw(), provider.raw()) {
        (C4_ASSEMBLER_ROLE, M1_PM_ROLE) => &[shared::process_service::START_ORDINARY,
            shared::process_service::FETCH_COMPLETION, shared::process_service::CONFIRM_COMPLETION,
            shared::process_service::STOP_ORDINARY],
        (M1_AUDIT_ROLE, C4_RAW_STORE_ROLE) => &M1_AUDIT_RAW_OPERATIONS,
        (C4_PACKAGE_ROLE, p) if p == C4_RAW_STORE_ROLE => &PACKAGE_RAW_READ_OPERATIONS,
        (C4_IDENTITY_ROLE, p) if p == C4_RAW_STORE_ROLE => &IDENTITY_RAW_READ_OPERATIONS,
        (C4_CREDENTIAL_ROLE, p) if p == C4_RAW_STORE_ROLE => &CREDENTIAL_RAW_READ_OPERATIONS,
        (C4_ASSEMBLER_ROLE, p) if p == C4_RAW_STORE_ROLE => &ASSEMBLER_RAW_OPERATIONS,
        (C4_ASSEMBLER_ROLE, C4_PACKAGE_ROLE) => &ASSEMBLER_PACKAGE_OPERATIONS,
        (C4_CREDENTIAL_ROLE, C4_IDENTITY_ROLE) => &CREDENTIAL_IDENTITY_OPERATIONS,
        _ => return false,
    };
    operations.contains(&operation)
}

// Wire vocabulary only; the live machine policy independently authorizes budgets, exact Borrow
// bounds and the caller/provider pair. Scalar operations with descriptors are not bulk calls.
pub(super) fn shape(
    provider: RootRoleId,
    operation: shared::kernel_abi::OperationId,
) -> Option<(u8, u8, Option<Rights>)> {
    match (provider.raw(), operation) {
        (M1_PM_ROLE, shared::process_service::START_ORDINARY) =>
            Some((1, shared::namespace::CORE_INITIAL_PLAN_WORDS as u8, None)),
        (M1_PM_ROLE, shared::process_service::FETCH_COMPLETION) => Some((2, 0, None)),
        (M1_PM_ROLE, shared::process_service::CONFIRM_COMPLETION) => Some((2, 4, None)),
        (M1_PM_ROLE, shared::process_service::STOP_ORDINARY) => Some((2, 0, None)),
        (p, raw::RAW_STORE_OPERATION_DESCRIBE_SESSION) if p == C4_RAW_STORE_ROLE => {
            Some((0, 1, Some(BUFFER_READ_WRITE)))
        }
        (p, raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE) if p == C4_RAW_STORE_ROLE => {
            Some((0, 7, Some(BUFFER_READ_WRITE)))
        }
        (p, raw::RAW_STORE_OPERATION_READ_REF) if p == C4_RAW_STORE_ROLE => {
            Some((0, 5, Some(BUFFER_READ_WRITE)))
        }
        (p, raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY
            | raw::RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM) if p == C4_RAW_STORE_ROLE => {
            Some((0, 0, None))
        }
        (p, raw::RAW_STORE_OPERATION_PROBE_READY) if p == C4_RAW_STORE_ROLE => {
            Some((0, 0, None))
        }
        (p, raw::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT) if p == C4_RAW_STORE_ROLE => {
            Some((2, 4, None))
        }
        (p, raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK) if p == C4_RAW_STORE_ROLE => {
            // §433: custody-matched Read|Write. The raw bulk window is sealed WriteTransferred
            // and the lifecycle bulk gate rejects any requested-rights disagreement with the
            // sealed share mode (OperationDenied), so the wire/kernel import must carry RW.
            Some((2, 2, Some(BUFFER_READ_WRITE)))
        }
        (
            p,
            raw::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT | raw::RAW_STORE_OPERATION_ABORT_OBJECT_PUT,
        ) if p == C4_RAW_STORE_ROLE => Some((1, 0, None)),
        (p, raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF) if p == C4_RAW_STORE_ROLE => {
            Some((1, 13, None))
        }
        (C4_PACKAGE_ROLE, package::DESCRIBE_CATALOG) => Some((0, 1, Some(BUFFER_READ_WRITE))),
        (C4_PACKAGE_ROLE, package::READ_CATALOG_RANGE) => Some((0, 3, Some(BUFFER_READ_WRITE))),
        (C4_PACKAGE_ROLE, package::READ_RECORD_RANGE | package::READ_PROVENANCE_RANGE) => {
            Some((0, 7, Some(BUFFER_READ_WRITE)))
        }
        (C4_PACKAGE_ROLE, package::READ_CONTENT_RANGE) => Some((0, 8, Some(BUFFER_READ_WRITE))),
        (C4_PACKAGE_ROLE, package::ACQUIRE_SOURCE) => Some((0, 5, None)),
        (C4_IDENTITY_ROLE, identity::DESCRIBE_RECOVERY) => Some((0, 1, Some(BUFFER_READ_WRITE))),
        (C4_IDENTITY_ROLE, identity::RESOLVE_CREATION) => Some((0, 5, Some(BUFFER_READ_WRITE))),
        _ => None,
    }
}

pub(super) fn validate_start(
    caller: RootRoleId,
    provider: RootRoleId,
    request: CapInvokeRequest,
) -> Result<(), KernelStatus> {
    if !allows(caller, provider, request.control.operation()) {
        return Err(KernelStatus::UnsupportedOperation);
    }
    let (inline, words, rights) =
        shape(provider, request.control.operation()).ok_or(KernelStatus::UnsupportedOperation)?;
    let permit_move = provider.raw() == M1_PM_ROLE && request.control.operation() == shared::process_service::START_ORDINARY;
    let descriptor = words != 0 || rights.is_some() || permit_move;
    if request.control.mode() != InvokeMode::Start
        || request.control.inline_count() != inline
        || request.inline_words[inline as usize..]
            .iter()
            .any(|&word| word != 0)
        || if permit_move {
            !(2..=shared::kernel_abi::MAX_HANDLE_ATTACHMENTS).contains(&request.control.attachment_count())
        } else { request.control.attachment_count() != u8::from(rights.is_some()) }
        || (if descriptor {
            request
                .descriptor
                .decode()
                .is_none_or(|h| h.kind != HandleType::Buffer)
        } else {
            request.descriptor != RawHandle::INVALID
        })
        || request.deadline.clock_epoch == 0
        || !request.deadline.is_well_formed()
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(())
}

pub(super) fn validate_request(
    caller: RootRoleId,
    provider: RootRoleId,
    request: InvocationRequest,
    disposition: BulkTerminalDisposition,
) -> bool {
    allows(caller, provider, request.operation)
        && shape(provider, request.operation).is_some_and(|(inline, words, rights)| {
            request.inline_count == inline
                && request.descriptor_word_count == words
                && request.attachment_count == if provider.raw() == M1_PM_ROLE && request.operation == shared::process_service::START_ORDINARY {
                    match shared::namespace::CoreInitialPlan::from_words(
                        &request.descriptor_words[..request.descriptor_word_count as usize]) {
                        Ok(plan) => (2 + plan.moved_extra_count()) as u8,
                        Err(_) => return false,
                    }
                } else { u8::from(rights.is_some()) }
                && disposition
                    == if rights.is_some() {
                        BulkTerminalDisposition::ReturnOnAnyTerminal
                    } else {
                        BulkTerminalDisposition::NoBulk
                    }
        })
}

pub(super) fn validate_received(
    caller: RootRoleId,
    provider: RootRoleId,
    envelope: ReceivedInvocationEnvelope,
) -> Result<(), KernelStatus> {
    if !allows(caller, provider, envelope.operation) {
        return Err(KernelStatus::OperationDenied);
    }
    let canonical = match provider.raw() {
        M1_PM_ROLE => match envelope.operation {
            shared::process_service::START_ORDINARY => shared::process_service::StartOrdinaryRequest::from_envelope(&envelope, C4_ASSEMBLER_ROLE).is_ok(),
            shared::process_service::FETCH_COMPLETION => shared::process_service::FetchCompletionRequest::from_envelope(&envelope, C4_ASSEMBLER_ROLE).is_ok(),
            shared::process_service::CONFIRM_COMPLETION => shared::process_service::ConfirmCompletionRequest::from_envelope(&envelope, C4_ASSEMBLER_ROLE).is_ok(),
            shared::process_service::STOP_ORDINARY => shared::process_service::StopOrdinaryRequest::from_envelope(&envelope, C4_ASSEMBLER_ROLE).is_ok(),
            _ => false,
        },
        p if p == C4_RAW_STORE_ROLE => raw::RawStoreEndpointRequest::decode(envelope).is_ok(),
        C4_PACKAGE_ROLE => package::Request::decode(envelope).is_ok(),
        C4_IDENTITY_ROLE => identity::Request::decode(envelope).is_ok(),
        _ => false,
    };
    if canonical {
        Ok(())
    } else {
        Err(KernelStatus::InvalidDescriptor)
    }
}

pub(super) fn reply_request(
    request: CapInvokeRequest,
    provider: ObjectRef,
    now: Deadline,
    source_result: bool,
    completion_fetch: bool,
) -> Result<ReplyRequest, KernelStatus> {
    if request.control.operation() != REPLY_OPERATION_COMMIT
        || request.control.mode() != InvokeMode::Blocking
    {
        return Err(KernelStatus::UnsupportedOperation);
    }
    if request
        .target
        .decode()
        .is_none_or(|h| h.kind != HandleType::Reply)
        || request.control.inline_count() != 2
        || if request.deadline.ticks == 0 && (source_result || (completion_fetch && request.inline_words[0] != 0)) {
            request.control.attachment_count() != 1
                || request
                    .descriptor
                    .decode()
                    .is_none_or(|parts| parts.kind != HandleType::Buffer)
        } else {
            request.control.attachment_count() != 0 || request.descriptor != RawHandle::INVALID
        }
        || request.deadline.clock_epoch != 0
        || !request.deadline.is_well_formed()
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(ReplyRequest {
        provider,
        now,
        provider_status: u32::try_from(request.deadline.ticks)
            .map_err(|_| KernelStatus::InvalidDescriptor)?,
        inline: request.inline_words,
        descriptor: request.descriptor,
        attachment_count: request.control.attachment_count(),
    })
}

pub(super) fn validate_ordinary_pm_reply(
    request: InvocationRequest,
    reply: ReplyRequest,
) -> Result<(), KernelStatus> {
    use shared::process_service as pm;
    if request.operation == pm::START_ORDINARY {
        if reply.provider_status != 0
            || pm::StartOrdinaryReply::from_words(reply.inline).is_err()
            || reply.attachment_count != 0 || reply.descriptor != RawHandle::INVALID {
            return Err(KernelStatus::InvalidDescriptor);
        }
        return Ok(());
    }
    let mut attachments = [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize];
    if reply.attachment_count == 1 {
        if reply.descriptor.decode().is_none_or(|p| p.kind != HandleType::Buffer) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        // Actual source, readonly grant, exact length and Move reservation are validated by IPC.
        attachments[0] = RawHandle::new(0, 1, HandleType::Buffer).ok_or(KernelStatus::InvalidDescriptor)?;
    } else if reply.attachment_count != 0 || reply.descriptor != RawHandle::INVALID {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let envelope = InvocationResultEnvelope { transport_status: KernelStatus::Success,
        delivery_status: KernelStatus::Success, provider_status: reply.provider_status,
        result_attachment_count: reply.attachment_count, delivered_attachment_count: reply.attachment_count,
        inline_words: reply.inline, attachments };
    let canonical = match request.operation {
        pm::FETCH_COMPLETION => pm::FetchCompletionRequest::new(request.inline[0], request.inline[1])
            .is_some_and(|request| pm::FetchCompletionReply::decode(&envelope, request).is_ok()),
        pm::CONFIRM_COMPLETION => pm::ConfirmCompletionRequest::new(request.inline[0], request.inline[1],
            request.descriptor_words[..4].try_into().expect("four digest words"))
            .is_some_and(|request| match pm::ConfirmCompletionReply::decode(&envelope, request) {
                Ok(_) | Err(pm::CompletionReplyError::ProviderStatus(KernelStatus::InvalidDescriptor
                    | KernelStatus::OperationDenied | KernelStatus::StalePermit | KernelStatus::WouldBlock
                    | KernelStatus::ResourceExhausted)) => true,
                _ => false,
            }),
        pm::STOP_ORDINARY => pm::StopOrdinaryRequest::new(request.inline[0], request.inline[1])
            .is_some_and(|request| matches!(pm::StopOrdinaryReply::decode(&envelope, request),
                Ok(_) | Err(pm::StopOrdinaryReplyError::ProviderStatus(_)))),
        _ => false,
    };
    if canonical { Ok(()) } else { Err(KernelStatus::InvalidDescriptor) }
}

#[cfg(test)]
mod pm_reply_tests {
    use super::*;

    #[test]
    fn ordinary_pm_start_accepts_checked_uart_and_terminal_move_counts() {
        let end = AbsoluteDeadline::new(400, 7);
        for (entry, extras) in [
            (shared::uart_driver::UART_ENTRY_CONTRACT_ID, shared::uart_driver::initial_handle_specs().to_vec()),
            (shared::terminal_service::TERMINAL_ENTRY_CONTRACT_ID, shared::terminal_service::initial_handle_specs().to_vec()),
        ] {
            let plan = shared::namespace::CoreInitialPlan::new(entry, 0, 1, end).unwrap()
                .with_node_ready_report().with_initial_handles(&extras).unwrap();
            let mut request = InvocationRequest {
                expected_interface_revision: shared::process_service::INTERFACE_REVISION,
                operation: shared::process_service::START_ORDINARY,
                inline_count: 1, inline: [1, 0], descriptor_word_count: 0,
                descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
                attachment_count: (2 + plan.moved_extra_count()) as u8,
            };
            request.set_descriptor_words(&plan.words()).unwrap();
            let caller = RootRoleId::new(C4_ASSEMBLER_ROLE).unwrap();
            let provider = RootRoleId::new(M1_PM_ROLE).unwrap();
            let mut start = CapInvokeRequest { target: assembler_pm_start_handle(),
                control: shared::kernel_abi::CapInvokeControl::new(shared::process_service::START_ORDINARY,
                    InvokeMode::Start, 1, request.attachment_count).unwrap(),
                deadline: end, inline_words: [1, 0],
                descriptor: RawHandle::new(99, 1, HandleType::Buffer).unwrap() };
            assert_eq!(validate_start(caller, provider, start), Ok(()));
            start.control = shared::kernel_abi::CapInvokeControl::new(shared::process_service::START_ORDINARY,
                InvokeMode::Start, 1, 1).unwrap();
            assert_eq!(validate_start(caller, provider, start), Err(KernelStatus::InvalidDescriptor));
            assert!(validate_request(caller, provider, request, BulkTerminalDisposition::NoBulk));
            request.attachment_count = 2;
            assert!(!validate_request(caller, provider, request, BulkTerminalDisposition::NoBulk));
        }
    }

    #[test]
    fn start_reply_requires_epoch_only_for_started() {
        let request = crate::invocation::InvocationRequest {
            expected_interface_revision: shared::process_service::INTERFACE_REVISION,
            operation: shared::process_service::START_ORDINARY,
            inline_count: 0,
            inline: [0; shared::kernel_abi::MAX_INLINE_WORDS as usize],
            descriptor_word_count: 0,
            descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
            attachment_count: 0,
        };
        let mut reply = ReplyRequest {
            provider: ObjectRef::new(HandleType::Process, 1, 1).unwrap(),
            now: Deadline::new(1, 1),
            provider_status: 0,
            inline: [shared::process_service::StartOrdinaryStatus::Started as u64, 9],
            descriptor: RawHandle::INVALID,
            attachment_count: 0,
        };
        assert_eq!(validate_ordinary_pm_reply(request, reply), Ok(()));
        reply.inline[1] = 0;
        assert_eq!(validate_ordinary_pm_reply(request, reply), Err(KernelStatus::InvalidDescriptor));
        reply.inline = [shared::process_service::StartOrdinaryStatus::TargetFailed as u64, 9];
        assert_eq!(validate_ordinary_pm_reply(request, reply), Err(KernelStatus::InvalidDescriptor));
        reply.inline[1] = 0;
        assert_eq!(validate_ordinary_pm_reply(request, reply), Ok(()));
    }
}

pub(super) fn validate_reply(
    provider: RootRoleId,
    request: ReceivedInvocationEnvelope,
    reply: ReplyRequest,
) -> Result<(), KernelStatus> {
    if provider.raw() == C4_PACKAGE_ROLE
        && package::Request::decode(request)
            .is_ok_and(|request| matches!(request, package::Request::AcquireSource { .. }))
        && reply.provider_status == package::Status::Success as u32
        && reply.attachment_count == 1
        && reply
            .descriptor
            .decode()
            .is_some_and(|parts| parts.kind == HandleType::Buffer)
    {
        // The composite runtime resolves this exact descriptor's real Source capability and
        // checks its original keeper/content/grant before reserving the unique Move result.
        return Ok(());
    }
    let envelope = InvocationResultEnvelope {
        transport_status: KernelStatus::Success,
        delivery_status: KernelStatus::Success,
        provider_status: reply.provider_status,
        result_attachment_count: 0,
        delivered_attachment_count: 0,
        inline_words: reply.inline,
        attachments: [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize],
    };
    let canonical = match provider.raw() {
        M1_PM_ROLE => return validate_ordinary_pm_reply(crate::invocation::InvocationRequest {
            expected_interface_revision: request.interface_revision, operation: request.operation,
            inline_count: request.inline_count, inline: request.inline_words,
            descriptor_word_count: request.descriptor_word_count, descriptor_words: request.descriptor_words,
            attachment_count: request.attachment_count,
        }, reply),
        p if p == C4_RAW_STORE_ROLE => raw::RawStoreEndpointRequest::decode(request)
            .ok()
            .is_some_and(|request| raw::RawStoreServiceReply::decode(request, envelope).is_ok()),
        C4_PACKAGE_ROLE => package::Request::decode(request)
            .ok()
            .is_some_and(|request| package::Reply::decode(request, envelope).is_ok()),
        C4_IDENTITY_ROLE => identity::Request::decode(request)
            .ok()
            .is_some_and(|request| identity::Reply::decode(request, envelope).is_ok()),
        _ => false,
    };
    if canonical && reply.attachment_count == 0 && reply.descriptor == RawHandle::INVALID {
        Ok(())
    } else {
        Err(KernelStatus::InvalidDescriptor)
    }
}
