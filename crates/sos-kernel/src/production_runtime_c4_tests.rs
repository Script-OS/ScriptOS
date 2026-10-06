use super::*;

use crate::{
    capability::{ObjectRef, BUFFER_READ, BUFFER_READ_WRITE},
    invocation::{BulkTerminalDisposition, InvocationRequest},
    ipc_core::ReplyRequest,
};
use security::Deadline;
use shared::{
    identity_service as identity,
    kernel_abi::{
        AbsoluteDeadline, CapInvokeControl, CapInvokeRequest, HandleType, InvokeMode, OperationId,
        RawHandle, ReceivedCallerIdentity, ReceivedInvocationEnvelope, MAX_DESCRIPTOR_WORDS,
        MAX_HANDLE_ATTACHMENTS, REPLY_OPERATION_COMMIT,
    },
    package_catalog_service as package, raw_store_service as raw, system_boot as system,
    system_boot::{
        ASSEMBLER_PACKAGE_OPERATIONS, ASSEMBLER_RAW_OPERATIONS, CREDENTIAL_IDENTITY_OPERATIONS,
        CREDENTIAL_RAW_READ_OPERATIONS, IDENTITY_RAW_READ_OPERATIONS, PACKAGE_RAW_READ_OPERATIONS,
    },
};

type TestPublication = crate::lifecycle::NoopPublication<
    { super::PRODUCTION_PROCESS_SLOTS },
    { crate::capability::MAX_HANDLES_PER_PROCESS },
>;

struct WireShape {
    operation: OperationId,
    inline_count: u8,
    inline: [u64; 2],
    descriptor_word_count: u8,
    descriptor_words: [u64; MAX_DESCRIPTOR_WORDS as usize],
    attachment_count: u8,
    attachment: RawHandle,
}

fn buffer() -> RawHandle {
    RawHandle::new(7, 2, HandleType::Buffer).unwrap()
}

fn received_identity() -> ReceivedCallerIdentity {
    ReceivedCallerIdentity {
        process_slot: 3,
        process_generation: 4,
        subject_kind: shared::kernel_abi::ReceivedSubjectKind::BootRoot,
        issuer_kind: shared::kernel_abi::ReceivedIssuerKind::BootServiceSet,
        workspace_generation: 1,
        subject_primary: 5,
        subject_role: 6,
        workspace_id: 7,
        package_instance_id: 8,
        issuer_revision: 5,
    }
}

fn raw_wire(operation: OperationId) -> WireShape {
    let buffer = buffer();
    let mut words = [0; MAX_DESCRIPTOR_WORDS as usize];
    let (inline_count, inline, descriptor_word_count, attachment_count, attachment) =
        match operation {
            raw::RAW_STORE_OPERATION_DESCRIBE_SESSION => (0, [0, 0], 1, 1, buffer),
            raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE => {
                words[..4].copy_from_slice(&[1, 0, 0, 0]);
                words[5] = 1;
                words[6] = 0;
                (0, [0, 0], 7, 1, buffer)
            }
            raw::RAW_STORE_OPERATION_READ_REF => {
                words[..4].copy_from_slice(&[1, 0, 0, 0]);
                (0, [0, 0], 5, 1, buffer)
            }
            raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY => (0, [0, 0], 0, 0, RawHandle::INVALID),
            raw::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT => {
                words[..4].copy_from_slice(&[1, 0, 0, 0]);
                (2, [1, 1], 4, 0, RawHandle::INVALID)
            }
            raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK => {
                words[0] = 1;
                words[1] = 0;
                (2, [1, 0], 2, 1, buffer)
            }
            raw::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT
            | raw::RAW_STORE_OPERATION_ABORT_OBJECT_PUT => (1, [1, 0], 0, 0, RawHandle::INVALID),
            raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF => {
                words[..4].copy_from_slice(&[1, 0, 0, 0]);
                words[4..8].copy_from_slice(&[1, 0, 0, 0]);
                words[8] = 1;
                words[9..13].copy_from_slice(&[2, 0, 0, 0]);
                (1, [1, 0], 13, 0, RawHandle::INVALID)
            }
            _ => panic!("not an admitted C4 raw operation"),
        };
    WireShape {
        operation,
        inline_count,
        inline,
        descriptor_word_count,
        descriptor_words: words,
        attachment_count,
        attachment,
    }
}

fn service_wire(provider: u32, operation: OperationId) -> WireShape {
    if provider == system::C3_RAW_STORE_ROOT_INDEX {
        return raw_wire(operation);
    }
    let (inline_count, inline, descriptor_word_count, descriptors) =
        if provider as usize == system::PACKAGE_ROOT_INDEX {
            let request = match operation {
                package::DESCRIBE_CATALOG => package::Request::DescribeCatalog {
                    buffer_offset: 0,
                    buffer: buffer(),
                },
                package::READ_CATALOG_RANGE => package::Request::ReadCatalogRange {
                    catalog_offset: 0,
                    requested_bytes: 1,
                    buffer_offset: 0,
                    buffer: buffer(),
                },
                _ => panic!("not an admitted Package operation"),
            };
            (
                0,
                [0, 0],
                request.descriptor_word_count(),
                request.descriptor_words(),
            )
        } else {
            let request = match operation {
                identity::DESCRIBE_RECOVERY => identity::Request {
                    query: identity::Query::DescribeRecovery,
                    buffer_offset: 0,
                    buffer: buffer(),
                },
                identity::RESOLVE_CREATION => identity::Request {
                    query: identity::Query::ResolveCreation { event: [1; 32] },
                    buffer_offset: 0,
                    buffer: buffer(),
                },
                _ => panic!("not an admitted Identity operation"),
            };
            (
                0,
                [0, 0],
                request.descriptor_word_count(),
                request.descriptor_words(),
            )
        };
    let mut words = [0; MAX_DESCRIPTOR_WORDS as usize];
    words[..descriptors.len()].copy_from_slice(&descriptors);
    WireShape {
        operation,
        inline_count,
        inline,
        descriptor_word_count,
        descriptor_words: words,
        attachment_count: 1,
        attachment: buffer(),
    }
}

fn received(provider: u32, wire: &WireShape) -> ReceivedInvocationEnvelope {
    let interface_revision = if provider == system::C3_RAW_STORE_ROOT_INDEX {
        raw::RAW_STORE_SERVICE_INTERFACE_REVISION
    } else if provider as usize == system::PACKAGE_ROOT_INDEX {
        package::INTERFACE_REVISION
    } else {
        identity::INTERFACE_REVISION
    };
    let identity = received_identity();
    let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
    if wire.attachment_count != 0 {
        attachments[0] = wire.attachment;
    }
    ReceivedInvocationEnvelope {
        expects_reply: true,
        delegated: false,
        interface_revision,
        operation: wire.operation,
        inline_count: wire.inline_count,
        descriptor_word_count: wire.descriptor_word_count,
        attachment_count: wire.attachment_count,
        delegation_depth: 0,
        deadline: AbsoluteDeadline::new(100, 3),
        call_slot: 1,
        call_generation: 1,
        audit_trace_epoch: 3,
        audit_trace_sequence: 1,
        endpoint_slot: 9,
        endpoint_generation: 1,
        endpoint_epoch: 1,
        origin: identity,
        current_sender: identity,
        inline_words: wire.inline,
        descriptor_words: wire.descriptor_words,
        attachments,
    }
}

fn start_request(target: RawHandle, wire: &WireShape) -> CapInvokeRequest {
    CapInvokeRequest {
        target,
        control: CapInvokeControl::new(
            wire.operation,
            InvokeMode::Start,
            wire.inline_count,
            wire.attachment_count,
        )
        .unwrap(),
        deadline: AbsoluteDeadline::new(100, 3),
        inline_words: wire.inline,
        descriptor: if wire.descriptor_word_count == 0 && wire.attachment_count == 0 {
            RawHandle::INVALID
        } else {
            RawHandle::new(20, 1, HandleType::Buffer).unwrap()
        },
    }
}

fn invocation_request(provider: u32, wire: &WireShape) -> InvocationRequest {
    let (_, _, revision, _) = super::formal_provider_endpoint_contract(provider).unwrap();
    InvocationRequest {
        expected_interface_revision: revision,
        operation: wire.operation,
        inline_count: wire.inline_count,
        inline: wire.inline,
        descriptor_word_count: wire.descriptor_word_count,
        descriptor_words: wire.descriptor_words,
        attachment_count: wire.attachment_count,
    }
}

fn exercise_route(caller: u32, provider: u32, operations: &[OperationId]) -> usize {
    let target = super::formal_ordinary_invoke_client_handle(
        &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
        caller,
        provider,
    )
    .unwrap();
    let (provider_handle, _, revision, _) =
        super::formal_provider_endpoint_contract(provider).unwrap();
    assert!(super::formal_root_receives_service_calls(provider));
    let receive = CapInvokeRequest {
        target: provider_handle,
        control: CapInvokeControl::new(
            shared::kernel_abi::ENDPOINT_OPERATION_RECEIVE,
            InvokeMode::Receive,
            2,
            0,
        )
        .unwrap(),
        deadline: AbsoluteDeadline::new(100, 3),
        inline_words: [
            0x5000,
            shared::kernel_abi::RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
        ],
        descriptor: RawHandle::INVALID,
    };
    assert_eq!(
        super::validate_formal_active_provider_receive_request(provider, receive),
        Ok((
            0x5000,
            shared::kernel_abi::RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES
        ))
    );
    assert!(super::validate_formal_active_provider_receive_request(
        provider,
        CapInvokeRequest {
            target: RawHandle::new(31, 9, HandleType::Endpoint).unwrap(),
            ..receive
        }
    )
    .is_err());
    let mut count = 0;
    for &operation in operations {
        assert!(c4_services::is_provider(provider));
        assert_eq!(c4_services::client(caller, provider), Some(target));
        assert!(c4_services::allows(caller, provider, operation));
        let wire = service_wire(provider, operation);
        let (inline, words, rights) = c4_services::shape(provider, operation).unwrap();
        assert_eq!(
            (inline, words),
            (wire.inline_count, wire.descriptor_word_count)
        );
        assert_eq!(wire.attachment_count, u8::from(rights.is_some()));

        let start = start_request(target, &wire);
        assert_eq!(
            c4_services::validate_start(caller, provider, start),
            Ok(()),
            "caller={caller} provider={provider} operation={operation:?}"
        );
        if wire.descriptor_word_count != 0 {
            assert!(super::validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                caller,
                CapInvokeRequest {
                    descriptor: RawHandle::INVALID,
                    ..start
                }
            )
            .is_err());
        }
        assert_eq!(
            super::validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                caller,
                start
            ),
            Ok((target, provider))
        );

        let request = invocation_request(provider, &wire);
        let disposition = if rights.is_some() {
            BulkTerminalDisposition::ReturnOnAnyTerminal
        } else {
            BulkTerminalDisposition::NoBulk
        };
        assert!(c4_services::validate_request(
            caller,
            provider,
            request,
            disposition
        ));
        assert_eq!(request.expected_interface_revision, revision);
        assert_eq!(
            super::validate_formal_ordinary_invocation_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                caller,
                provider,
                request,
                true,
                disposition
            ),
            Ok(())
        );

        let envelope = received(provider, &wire);
        assert_eq!(
            super::validate_formal_provider_received_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                provider,
                caller,
                envelope
            ),
            Ok(())
        );
        let reply_invoke = CapInvokeRequest {
            target: RawHandle::new(17, 2, HandleType::Reply).unwrap(),
            control: CapInvokeControl::new(REPLY_OPERATION_COMMIT, InvokeMode::Blocking, 2, 0)
                .unwrap(),
            deadline: AbsoluteDeadline::new(1, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        };
        let reply = c4_services::reply_request(
            reply_invoke,
            ObjectRef::new(HandleType::Process, provider, 1).unwrap(),
            Deadline::new(1, 3),
        )
        .unwrap();
        assert_eq!(
            c4_services::validate_reply(provider, envelope, reply),
            Ok(())
        );
        count += 1;
    }
    count
}

#[test]
fn c4_routes_have_exact_22_operations_and_canonical_start_receive_reply() {
    let mut count = 0;
    count += exercise_route(
        system::PACKAGE_ROOT_INDEX as u32,
        system::C3_RAW_STORE_ROOT_INDEX,
        &PACKAGE_RAW_READ_OPERATIONS,
    );
    count += exercise_route(
        system::IDENTITY_ROOT_INDEX as u32,
        system::C3_RAW_STORE_ROOT_INDEX,
        &IDENTITY_RAW_READ_OPERATIONS,
    );
    count += exercise_route(
        system::CREDENTIAL_ROOT_INDEX as u32,
        system::C3_RAW_STORE_ROOT_INDEX,
        &CREDENTIAL_RAW_READ_OPERATIONS,
    );
    count += exercise_route(
        system::ASSEMBLER_ROOT_INDEX as u32,
        system::C3_RAW_STORE_ROOT_INDEX,
        &ASSEMBLER_RAW_OPERATIONS,
    );
    count += exercise_route(
        system::ASSEMBLER_ROOT_INDEX as u32,
        system::PACKAGE_ROOT_INDEX as u32,
        &ASSEMBLER_PACKAGE_OPERATIONS,
    );
    count += exercise_route(
        system::CREDENTIAL_ROOT_INDEX as u32,
        system::IDENTITY_ROOT_INDEX as u32,
        &CREDENTIAL_IDENTITY_OPERATIONS,
    );
    assert_eq!(count, 22);
}

#[test]
fn c4_rejects_wrong_caller_revision_and_descriptor_padding() {
    let caller = system::ASSEMBLER_ROOT_INDEX as u32;
    let provider = system::C3_RAW_STORE_ROOT_INDEX;
    let wire = raw_wire(raw::RAW_STORE_OPERATION_READ_REF);
    let target = super::formal_ordinary_invoke_client_handle(
        &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
        caller,
        provider,
    )
    .unwrap();
    let wrong_wire = raw_wire(raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK);
    let wrong_start = start_request(target, &wrong_wire);

    assert_eq!(
        c4_services::validate_start(system::PACKAGE_ROOT_INDEX as u32, provider, wrong_start,),
        Err(shared::kernel_abi::KernelStatus::UnsupportedOperation)
    );
    assert!(super::validate_formal_ordinary_invoke_start_request(
        &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
        system::PACKAGE_ROOT_INDEX as u32,
        wrong_start
    )
    .is_err());

    // ReleaseObject is in the raw-store vocabulary but outside every C4 client subset.
    let excluded = CapInvokeRequest {
        target,
        control: CapInvokeControl::new(
            raw::RAW_STORE_OPERATION_RELEASE_OBJECT,
            InvokeMode::Start,
            1,
            0,
        )
        .unwrap(),
        deadline: AbsoluteDeadline::new(100, 3),
        inline_words: [1, 0],
        descriptor: RawHandle::INVALID,
    };
    assert_eq!(
        c4_services::validate_start(caller, provider, excluded),
        Err(shared::kernel_abi::KernelStatus::UnsupportedOperation)
    );

    let mut request = invocation_request(provider, &wire);
    request.expected_interface_revision += 1;
    assert_eq!(
        super::validate_formal_ordinary_invocation_request(
            &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
            caller,
            provider,
            request,
            true,
            BulkTerminalDisposition::ReturnOnAnyTerminal,
        ),
        Err(shared::kernel_abi::KernelStatus::StalePermit)
    );

    let mut malformed = received(provider, &wire);
    malformed.descriptor_words[wire.descriptor_word_count as usize] = 1;
    assert_eq!(
        c4_services::validate_received(caller, provider, malformed),
        Err(shared::kernel_abi::KernelStatus::InvalidDescriptor)
    );
}

#[test]
fn c4_machine_policy_keeps_write_read_write_and_scalar_no_bulk_contract() {
    let write = raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK;
    // §433: the WriteObjectChunk attachment is custody-matched Read|Write (the raw window is
    // sealed WriteTransferred); a Read-only request was rejected by the bulk custody gate.
    assert_eq!(
        c4_services::shape(system::C3_RAW_STORE_ROOT_INDEX, write),
        Some((2, 2, Some(BUFFER_READ_WRITE)))
    );
    assert_eq!(
        c4_services::shape(
            system::C3_RAW_STORE_ROOT_INDEX,
            raw::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT
        ),
        Some((2, 4, None))
    );
    assert_eq!(
        c4_services::shape(
            system::C3_RAW_STORE_ROOT_INDEX,
            raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF
        ),
        Some((1, 13, None))
    );

    let caller = system::ASSEMBLER_ROOT_INDEX as u32;
    let provider = system::C3_RAW_STORE_ROOT_INDEX;
    let write_request = invocation_request(provider, &raw_wire(write));
    assert!(c4_services::validate_request(
        caller,
        provider,
        write_request,
        BulkTerminalDisposition::ReturnOnAnyTerminal,
    ));
    assert!(!c4_services::validate_request(
        caller,
        provider,
        write_request,
        BulkTerminalDisposition::NoBulk,
    ));
    for operation in [
        raw::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
        raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
    ] {
        let request = invocation_request(provider, &raw_wire(operation));
        assert!(c4_services::validate_request(
            caller,
            provider,
            request,
            BulkTerminalDisposition::NoBulk,
        ));
        assert!(!c4_services::validate_request(
            caller,
            provider,
            request,
            BulkTerminalDisposition::ReturnOnAnyTerminal,
        ));
    }
    assert_eq!(
        BUFFER_READ_WRITE.bits(),
        shared::kernel_abi::BUFFER_RIGHT_READ | shared::kernel_abi::BUFFER_RIGHT_WRITE
    );
}

#[test]
fn c4_shapes_follow_machine_raw_and_shared_catalog_identity_policy_records() {
    assert!(!c4_services::allows(
        system::ASSEMBLER_ROOT_INDEX as u32,
        system::IDENTITY_ROOT_INDEX as u32,
        identity::DESCRIBE_RECOVERY,
    ));
    // The machine profile contains ReleaseObject as a raw-store operation, but the C4
    // Assembler subset deliberately excludes it.  Every other machine rule must agree with
    // the live C4 shape and terminal disposition.
    for rule in packaging::qemu_virt_m1_c3::RAW_STORE_SERVICE_INVOCATION_RULES {
        if !ASSEMBLER_RAW_OPERATIONS.contains(&rule.operation) {
            assert_eq!(rule.operation, raw::RAW_STORE_OPERATION_RELEASE_OBJECT);
            assert!(!c4_services::allows(
                system::ASSEMBLER_ROOT_INDEX as u32,
                system::C3_RAW_STORE_ROOT_INDEX,
                rule.operation,
            ));
            continue;
        }
        let (inline, descriptors, rights) =
            c4_services::shape(system::C3_RAW_STORE_ROOT_INDEX, rule.operation).unwrap();
        assert_eq!(rule.mode, InvokeMode::Start);
        assert_eq!(
            rule.call_kind,
            shared::invocation_policy::InvocationCallKind::Own
        );
        assert_eq!(rule.minimum_inline_words, inline);
        assert_eq!(rule.maximum_inline_words, inline);
        assert_eq!(rule.minimum_descriptor_words, descriptors);
        assert_eq!(rule.maximum_descriptor_words, descriptors);
        assert_eq!(rule.attachment_count, u8::from(rights.is_some()));
        assert_eq!(
            rule.decision.bulk_terminal_disposition,
            if rights.is_some() {
                BulkTerminalDisposition::ReturnOnAnyTerminal
            } else {
                BulkTerminalDisposition::NoBulk
            }
        );
        if let Some(rights) = rights {
            assert_eq!(rule.attachments[0].kind, HandleType::Buffer);
            assert_eq!(rule.attachments[0].maximum_rights, rights.bits());
        } else {
            assert_eq!(
                rule.attachments[0],
                shared::invocation_policy::InvocationAttachmentPolicyProfile::EMPTY
            );
        }
    }

    for rule in system::PACKAGE_INVOCATION_RULES {
        let (inline, descriptors, rights) =
            c4_services::shape(system::PACKAGE_ROOT_INDEX as u32, rule.operation).unwrap();
        assert!(c4_services::allows(
            system::ASSEMBLER_ROOT_INDEX as u32,
            system::PACKAGE_ROOT_INDEX as u32,
            rule.operation,
        ));
        assert_eq!(rule.minimum_inline_words, inline);
        assert_eq!(rule.maximum_inline_words, inline);
        assert_eq!(rule.minimum_descriptor_words, descriptors);
        assert_eq!(rule.maximum_descriptor_words, descriptors);
        assert_eq!(rule.attachment_count, u8::from(rights.is_some()));
        assert_eq!(rule.mode, InvokeMode::Start);
        assert_eq!(
            rule.call_kind,
            shared::invocation_policy::InvocationCallKind::Own
        );
        assert_eq!(
            rule.decision.bulk_terminal_disposition,
            BulkTerminalDisposition::ReturnOnAnyTerminal
        );
        assert_eq!(rule.attachments[0].maximum_rights, BUFFER_READ_WRITE.bits());
    }
    for rule in system::IDENTITY_INVOCATION_RULES {
        let (inline, descriptors, rights) =
            c4_services::shape(system::IDENTITY_ROOT_INDEX as u32, rule.operation).unwrap();
        assert!(c4_services::allows(
            system::CREDENTIAL_ROOT_INDEX as u32,
            system::IDENTITY_ROOT_INDEX as u32,
            rule.operation,
        ));
        assert_eq!(rule.minimum_inline_words, inline);
        assert_eq!(rule.maximum_inline_words, inline);
        assert_eq!(rule.minimum_descriptor_words, descriptors);
        assert_eq!(rule.maximum_descriptor_words, descriptors);
        assert_eq!(rule.attachment_count, u8::from(rights.is_some()));
        assert_eq!(rule.mode, InvokeMode::Start);
        assert_eq!(
            rule.call_kind,
            shared::invocation_policy::InvocationCallKind::Own
        );
        assert_eq!(
            rule.decision.bulk_terminal_disposition,
            BulkTerminalDisposition::ReturnOnAnyTerminal
        );
        assert_eq!(rule.attachments[0].maximum_rights, BUFFER_READ_WRITE.bits());
    }
}

#[test]
fn c4_reply_validation_accepts_canonical_success_and_rejects_unknown_shape() {
    let cases = [
        (
            system::C3_RAW_STORE_ROOT_INDEX,
            raw_wire(raw::RAW_STORE_OPERATION_DESCRIBE_SESSION),
            [1, raw::RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
        ),
        (
            system::PACKAGE_ROOT_INDEX as u32,
            service_wire(system::PACKAGE_ROOT_INDEX as u32, package::DESCRIBE_CATALOG),
            [200, 0],
        ),
        (
            system::IDENTITY_ROOT_INDEX as u32,
            service_wire(
                system::IDENTITY_ROOT_INDEX as u32,
                identity::DESCRIBE_RECOVERY,
            ),
            [identity::OBSERVATION_HEADER_BYTES as u64, 0],
        ),
    ];
    for (provider, wire, success) in cases {
        let envelope = received(provider, &wire);
        let reply = ReplyRequest {
            provider: ObjectRef::new(HandleType::Process, provider, 1).unwrap(),
            now: Deadline::new(2, 3),
            provider_status: 0,
            inline: success,
            descriptor: RawHandle::INVALID,
            attachment_count: 0,
        };
        assert_eq!(
            c4_services::validate_reply(provider, envelope, reply),
            Ok(())
        );

        let mut wrong_inline = reply;
        wrong_inline.inline = [0, 0];
        assert_eq!(
            c4_services::validate_reply(provider, envelope, wrong_inline),
            Err(shared::kernel_abi::KernelStatus::InvalidDescriptor)
        );
        let mut unknown_status = reply;
        unknown_status.provider_status = u32::MAX;
        unknown_status.inline = [0, 0];
        assert_eq!(
            c4_services::validate_reply(provider, envelope, unknown_status),
            Err(shared::kernel_abi::KernelStatus::InvalidDescriptor)
        );
    }
}

#[test]
fn c4_exposes_identity_credential_assembler_mm_process_and_clock_handles() {
    for root in [
        system::IDENTITY_ROOT_INDEX,
        system::CREDENTIAL_ROOT_INDEX,
        system::ASSEMBLER_ROOT_INDEX,
    ] {
        let handles: &[RawHandle] = match root {
            system::IDENTITY_ROOT_INDEX => &system::identity_initial_handles(),
            system::CREDENTIAL_ROOT_INDEX => &system::credential_initial_handles(),
            _ => &system::assembler_initial_handles(),
        };
        if root == system::ASSEMBLER_ROOT_INDEX {
            assert_eq!(handles.len(), system::ASSEMBLER_INITIAL_HANDLE_COUNT);
            assert_eq!(handles.len(), 5);
            assert_eq!(
                system::ASSEMBLER_START_AFTER_MASK,
                (1 << system::PACKAGE_ROOT_INDEX) | (1 << system::C3_RAW_STORE_ROOT_INDEX)
            );
        }
        assert_eq!(handles[0].decode().unwrap().kind, HandleType::Process);
        assert_eq!(
            handles[match root {
                system::IDENTITY_ROOT_INDEX => system::IDENTITY_CLOCK_SLOT as usize,
                system::CREDENTIAL_ROOT_INDEX => system::CREDENTIAL_CLOCK_SLOT as usize,
                _ => system::ASSEMBLER_CLOCK_SLOT as usize,
            }]
            .decode()
            .unwrap()
            .kind,
            HandleType::Clock
        );
        assert!(super::formal_ordinary_invoke_client_handle(
            &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
            root as u32,
            system::C3_MM_ROOT_INDEX,
        )
        .is_some());
        let (process, clock) =
            super::ProductionRuntimeAuthority::<TestPublication>::formal_ordinary_root_handles(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                root as u32,
            )
            .unwrap();
        assert_eq!(process, handles[0]);
        assert_eq!(
            clock,
            handles[match root {
                system::IDENTITY_ROOT_INDEX => system::IDENTITY_CLOCK_SLOT as usize,
                system::CREDENTIAL_ROOT_INDEX => system::CREDENTIAL_CLOCK_SLOT as usize,
                _ => system::ASSEMBLER_CLOCK_SLOT as usize,
            }]
        );
    }
    assert_eq!(
        BUFFER_READ_WRITE.bits(),
        shared::kernel_abi::BUFFER_RIGHT_READ | shared::kernel_abi::BUFFER_RIGHT_WRITE
    );
}
