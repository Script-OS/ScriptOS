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
        (C4_ASSEMBLER_ROLE, M1_PM_ROLE) => &[shared::process_service::START_ORDINARY],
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
        (M1_PM_ROLE, shared::process_service::START_ORDINARY) => Some((0, 0, None)),
        (p, raw::RAW_STORE_OPERATION_DESCRIBE_SESSION) if p == C4_RAW_STORE_ROLE => {
            Some((0, 1, Some(BUFFER_READ_WRITE)))
        }
        (p, raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE) if p == C4_RAW_STORE_ROLE => {
            Some((0, 7, Some(BUFFER_READ_WRITE)))
        }
        (p, raw::RAW_STORE_OPERATION_READ_REF) if p == C4_RAW_STORE_ROLE => {
            Some((0, 5, Some(BUFFER_READ_WRITE)))
        }
        (p, raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY) if p == C4_RAW_STORE_ROLE => {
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
    let permit_move = provider.raw() == M1_PM_ROLE;
    let descriptor = words != 0 || rights.is_some() || permit_move;
    if request.control.mode() != InvokeMode::Start
        || request.control.inline_count() != inline
        || request.inline_words[inline as usize..]
            .iter()
            .any(|&word| word != 0)
        || request.control.attachment_count() != u8::from(rights.is_some() || permit_move)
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
                && request.attachment_count == u8::from(rights.is_some() || provider.raw() == M1_PM_ROLE)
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
        M1_PM_ROLE => RawHandle::new(envelope.endpoint_slot, envelope.endpoint_generation, HandleType::Endpoint)
            .is_some_and(|endpoint| shared::process_service::StartOrdinaryRequest::from_envelope(
                &envelope, endpoint, C4_ASSEMBLER_ROLE).is_ok()),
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
        || if source_result && request.deadline.ticks == package::Status::Success as u64 {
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
    operation: shared::kernel_abi::OperationId,
    reply: ReplyRequest,
) -> Result<(), KernelStatus> {
    if operation != shared::process_service::START_ORDINARY
        || reply.provider_status != 0 || reply.inline[1] != 0
        || shared::process_service::StartOrdinaryStatus::from_raw(reply.inline[0]).is_none()
        || reply.attachment_count != 0 || reply.descriptor != RawHandle::INVALID {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(())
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
        M1_PM_ROLE => reply.provider_status == 0 && reply.inline[1] == 0
            && shared::process_service::StartOrdinaryStatus::from_raw(reply.inline[0]).is_some()
            && request.operation == shared::process_service::START_ORDINARY,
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
