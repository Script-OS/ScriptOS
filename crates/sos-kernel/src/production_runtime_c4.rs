//! C4 service wire routing. These helpers carry no runtime authority: the parent keeps the
//! current BootGeneration, Endpoint, Invocation, Borrow and MM bulk transaction proofs.
use super::*;
use shared::{
    identity_service as identity, package_catalog_service as package, raw_store_service as raw,
    system_boot::*,
};

pub(super) fn client(caller: u32, provider: u32) -> Option<RawHandle> {
    match (caller as usize, provider as usize) {
        (PACKAGE_ROOT_INDEX, p) if p == C3_RAW_STORE_ROOT_INDEX as usize => {
            Some(package_initial_handles()[PACKAGE_RAW_CLIENT_SLOT as usize])
        }
        (IDENTITY_ROOT_INDEX, p) if p == C3_RAW_STORE_ROOT_INDEX as usize => {
            Some(identity_initial_handles()[IDENTITY_RAW_CLIENT_SLOT as usize])
        }
        (CREDENTIAL_ROOT_INDEX, p) if p == C3_RAW_STORE_ROOT_INDEX as usize => {
            Some(credential_initial_handles()[CREDENTIAL_RAW_CLIENT_SLOT as usize])
        }
        (ASSEMBLER_ROOT_INDEX, p) if p == C3_RAW_STORE_ROOT_INDEX as usize => {
            Some(assembler_initial_handles()[ASSEMBLER_RAW_CLIENT_SLOT as usize])
        }
        (ASSEMBLER_ROOT_INDEX, PACKAGE_ROOT_INDEX) => {
            Some(assembler_initial_handles()[ASSEMBLER_PACKAGE_CLIENT_SLOT as usize])
        }
        (ASSEMBLER_ROOT_INDEX, IDENTITY_ROOT_INDEX) => {
            Some(assembler_initial_handles()[ASSEMBLER_IDENTITY_CLIENT_SLOT as usize])
        }
        (CREDENTIAL_ROOT_INDEX, IDENTITY_ROOT_INDEX) => {
            Some(credential_initial_handles()[CREDENTIAL_IDENTITY_CLIENT_SLOT as usize])
        }
        _ => None,
    }
}

pub(super) fn is_provider(root: u32) -> bool {
    root == C3_RAW_STORE_ROOT_INDEX
        || matches!(root as usize, PACKAGE_ROOT_INDEX | IDENTITY_ROOT_INDEX)
}

pub(super) fn allows(
    caller: u32,
    provider: u32,
    operation: shared::kernel_abi::OperationId,
) -> bool {
    if client(caller, provider).is_none() {
        return false;
    }
    let operations: &[shared::kernel_abi::OperationId] = match (caller as usize, provider as usize)
    {
        (PACKAGE_ROOT_INDEX, p) if p == C3_RAW_STORE_ROOT_INDEX as usize => {
            &PACKAGE_RAW_READ_OPERATIONS
        }
        (IDENTITY_ROOT_INDEX, p) if p == C3_RAW_STORE_ROOT_INDEX as usize => {
            &IDENTITY_RAW_READ_OPERATIONS
        }
        (CREDENTIAL_ROOT_INDEX, p) if p == C3_RAW_STORE_ROOT_INDEX as usize => {
            &CREDENTIAL_RAW_READ_OPERATIONS
        }
        (ASSEMBLER_ROOT_INDEX, p) if p == C3_RAW_STORE_ROOT_INDEX as usize => {
            &ASSEMBLER_RAW_OPERATIONS
        }
        (ASSEMBLER_ROOT_INDEX, PACKAGE_ROOT_INDEX) => &ASSEMBLER_PACKAGE_OPERATIONS,
        (ASSEMBLER_ROOT_INDEX, IDENTITY_ROOT_INDEX) => &ASSEMBLER_IDENTITY_OPERATIONS,
        (CREDENTIAL_ROOT_INDEX, IDENTITY_ROOT_INDEX) => &CREDENTIAL_IDENTITY_OPERATIONS,
        _ => return false,
    };
    operations.contains(&operation)
}

// Wire vocabulary only; the live machine policy independently authorizes budgets, exact Borrow
// bounds and the caller/provider pair. Scalar operations with descriptors are not bulk calls.
pub(super) fn shape(
    provider: u32,
    operation: shared::kernel_abi::OperationId,
) -> Option<(u8, u8, Option<Rights>)> {
    match (provider as usize, operation) {
        (p, raw::RAW_STORE_OPERATION_DESCRIBE_SESSION) if p == C3_RAW_STORE_ROOT_INDEX as usize => {
            Some((0, 1, Some(BUFFER_READ_WRITE)))
        }
        (p, raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE)
            if p == C3_RAW_STORE_ROOT_INDEX as usize =>
        {
            Some((0, 7, Some(BUFFER_READ_WRITE)))
        }
        (p, raw::RAW_STORE_OPERATION_READ_REF) if p == C3_RAW_STORE_ROOT_INDEX as usize => {
            Some((0, 5, Some(BUFFER_READ_WRITE)))
        }
        (p, raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY)
            if p == C3_RAW_STORE_ROOT_INDEX as usize =>
        {
            Some((0, 0, None))
        }
        (p, raw::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT) if p == C3_RAW_STORE_ROOT_INDEX as usize => {
            Some((2, 4, None))
        }
        (p, raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK)
            if p == C3_RAW_STORE_ROOT_INDEX as usize =>
        {
            // §433: custody-matched Read|Write. The raw bulk window is sealed WriteTransferred
            // and the lifecycle bulk gate rejects any requested-rights disagreement with the
            // sealed share mode (OperationDenied), so the wire/kernel import must carry RW.
            Some((2, 2, Some(BUFFER_READ_WRITE)))
        }
        (
            p,
            raw::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT | raw::RAW_STORE_OPERATION_ABORT_OBJECT_PUT,
        ) if p == C3_RAW_STORE_ROOT_INDEX as usize => Some((1, 0, None)),
        (p, raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF)
            if p == C3_RAW_STORE_ROOT_INDEX as usize =>
        {
            Some((1, 13, None))
        }
        (PACKAGE_ROOT_INDEX, package::DESCRIBE_CATALOG) => Some((0, 1, Some(BUFFER_READ_WRITE))),
        (PACKAGE_ROOT_INDEX, package::READ_CATALOG_RANGE) => Some((0, 3, Some(BUFFER_READ_WRITE))),
        (IDENTITY_ROOT_INDEX, identity::DESCRIBE_RECOVERY) => Some((0, 1, Some(BUFFER_READ_WRITE))),
        (IDENTITY_ROOT_INDEX, identity::RESOLVE_CREATION) => Some((0, 5, Some(BUFFER_READ_WRITE))),
        _ => None,
    }
}

pub(super) fn validate_start(
    caller: u32,
    provider: u32,
    request: CapInvokeRequest,
) -> Result<(), KernelStatus> {
    if !allows(caller, provider, request.control.operation()) {
        return Err(KernelStatus::UnsupportedOperation);
    }
    let (inline, words, rights) =
        shape(provider, request.control.operation()).ok_or(KernelStatus::UnsupportedOperation)?;
    let descriptor = words != 0 || rights.is_some();
    if request.control.mode() != InvokeMode::Start
        || request.control.inline_count() != inline
        || request.inline_words[inline as usize..]
            .iter()
            .any(|&word| word != 0)
        || request.control.attachment_count() != u8::from(rights.is_some())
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
    caller: u32,
    provider: u32,
    request: InvocationRequest,
    disposition: BulkTerminalDisposition,
) -> bool {
    allows(caller, provider, request.operation)
        && shape(provider, request.operation).is_some_and(|(inline, words, rights)| {
            request.inline_count == inline
                && request.descriptor_word_count == words
                && request.attachment_count == u8::from(rights.is_some())
                && disposition
                    == if rights.is_some() {
                        BulkTerminalDisposition::ReturnOnAnyTerminal
                    } else {
                        BulkTerminalDisposition::NoBulk
                    }
        })
}

pub(super) fn validate_received(
    caller: u32,
    provider: u32,
    envelope: ReceivedInvocationEnvelope,
) -> Result<(), KernelStatus> {
    if !allows(caller, provider, envelope.operation) {
        return Err(KernelStatus::OperationDenied);
    }
    let canonical = match provider as usize {
        p if p == C3_RAW_STORE_ROOT_INDEX as usize => {
            raw::RawStoreEndpointRequest::decode(envelope).is_ok()
        }
        PACKAGE_ROOT_INDEX => package::Request::decode(envelope).is_ok(),
        IDENTITY_ROOT_INDEX => identity::Request::decode(envelope).is_ok(),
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
        || request.control.attachment_count() != 0
        || request.descriptor != RawHandle::INVALID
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
        descriptor: RawHandle::INVALID,
        attachment_count: 0,
    })
}

pub(super) fn validate_reply(
    provider: u32,
    request: ReceivedInvocationEnvelope,
    reply: ReplyRequest,
) -> Result<(), KernelStatus> {
    let envelope = InvocationResultEnvelope {
        transport_status: KernelStatus::Success,
        delivery_status: KernelStatus::Success,
        provider_status: reply.provider_status,
        result_attachment_count: 0,
        delivered_attachment_count: 0,
        inline_words: reply.inline,
        attachments: [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize],
    };
    let canonical = match provider as usize {
        p if p == C3_RAW_STORE_ROOT_INDEX as usize => raw::RawStoreEndpointRequest::decode(request)
            .ok()
            .is_some_and(|request| raw::RawStoreServiceReply::decode(request, envelope).is_ok()),
        PACKAGE_ROOT_INDEX => package::Request::decode(request)
            .ok()
            .is_some_and(|request| package::Reply::decode(request, envelope).is_ok()),
        IDENTITY_ROOT_INDEX => identity::Request::decode(request)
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
