#![cfg(feature = "c4-memory-import")]
use shared::kernel_abi::*;
use shared::memory_control_ordinary::*;
use shared::memory_service::*;

fn handle(kind: HandleType, slot: u32) -> RawHandle {
    RawHandle::new(slot, 1, kind).unwrap()
}
fn startup_fixture(bytes: usize) -> Vec<u8> {
    let contract = shared::system_boot::MM_ENTRY_CONTRACT_ID;
    let args: Vec<String> = match bytes {
        128 => Vec::new(),
        8192 => vec!["a".repeat(4096), "b".repeat(3952)],
        65_536 => {
            let full = "a".repeat(4096);
            let tail = "b".repeat(3840);
            (0..15).map(|_| full.clone()).chain(core::iter::once(tail)).collect()
        }
        _ => panic!("unsupported canonical fixture size"),
    };
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut output = vec![0; bytes];
    let written = shared::startup_abi::encode_no_environment_arguments(contract, &refs, &mut output).unwrap();
    assert_eq!(written, bytes);
    output
}
fn independent_object_hash(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    *hasher.finalize().as_bytes()
}
fn header() -> MmOrdinaryHeader {
    let mut target = [0; 144];
    shared::native_action::NativeTargetReference {
        assembly_object_id: [0x31; 32],
        action: shared::native_action::NativeActionReference {
            name: "run",
            source_object_id: [0x32; 32],
            realm: shared::native_action::DeploymentRealm::System,
        },
    }
    .encode_into(&mut target)
    .unwrap();
    let startup = startup_fixture(128);
    MmOrdinaryHeader {
        caller_local_la: handle(HandleType::LaunchAuthority, 9),
        assembly_revision: 10,
        package_instance: 11,
        outer_end: AbsoluteDeadline::new(100, 7),
        catalog_bytes: 12,
        record_bytes: 13,
        source_bytes: 14,
        package_bytes: 15,
        startup_bytes: startup.len() as u64,
        target,
        startup_digest: independent_object_hash(&startup),
    }
}
fn caller() -> ReceivedCallerIdentity {
    ReceivedCallerIdentity {
        process_slot: 3,
        process_generation: 4,
        subject_kind: ReceivedSubjectKind::BootRoot,
        issuer_kind: ReceivedIssuerKind::BootServiceSet,
        workspace_generation: 1,
        subject_primary: 7,
        subject_role: 8,
        workspace_id: 9,
        package_instance_id: 10,
        issuer_revision: 7,
    }
}
fn received(request: MmOrdinaryRequest) -> ReceivedInvocationEnvelope {
    let mut words = [0; MAX_DESCRIPTOR_WORDS as usize];
    words[..request.descriptor_word_count()]
        .copy_from_slice(&request.descriptor_words()[..request.descriptor_word_count()]);
    let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
    if let MmOrdinaryRequest::Begin {
        control,
        input,
        source,
        ..
    } = request
    {
        attachments[0] = control;
        attachments[1] = input.or(source).unwrap_or(RawHandle::INVALID);
    }
    ReceivedInvocationEnvelope {
        expects_reply: true,
        delegated: false,
        interface_revision: 6,
        operation: request.operation(),
        inline_count: 2,
        descriptor_word_count: request.descriptor_word_count() as u8,
        attachment_count: request.attachment_count(),
        delegation_depth: 0,
        deadline: AbsoluteDeadline::new(100, 7),
        call_slot: 1,
        call_generation: 1,
        audit_trace_epoch: 1,
        audit_trace_sequence: 1,
        endpoint_slot: 9,
        endpoint_generation: 1,
        endpoint_epoch: 1,
        origin: caller(),
        current_sender: caller(),
        inline_words: request.inline_words(),
        descriptor_words: words,
        attachments,
    }
}
#[test]
fn complete_header_has_independent_264_byte_golden_and_reserved_fields_reject() {
    assert_eq!(KERNEL_ABI_REVISION, 24);
    assert_eq!(C4_MEMORY_CONTROL_INTERFACE_REVISION, 8);
    assert_eq!(C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION, 6);
    assert_eq!(
        shared::system_boot::MM_ENTRY_CONTRACT_ID.bytes(),
        *b"SOS.MM.BOOT.v5!!"
    );
    let h = header();
    let mut expected = [0u8; 264];
    for (i, word) in [
        2,
        h.caller_local_la.raw(),
        10,
        11,
        7,
        100,
        12,
        13,
        14,
        15,
        128,
    ]
    .into_iter()
    .enumerate()
    {
        expected[8 * i..8 * i + 8].copy_from_slice(&word.to_le_bytes());
    }
    expected[88..232].copy_from_slice(&h.target);
    let startup = startup_fixture(128);
    // Construct the golden independently from the production object_hash helper.
    let mut hasher = blake3::Hasher::new();
    hasher.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    hasher.update(&(startup.len() as u64).to_le_bytes());
    hasher.update(&startup);
    let expected_digest = *hasher.finalize().as_bytes();
    expected[232..264].copy_from_slice(&expected_digest);
    assert_eq!(h.startup_bytes, 128);
    assert_eq!(h.startup_digest, expected_digest);
    assert_eq!(h.encode().unwrap(), expected);
    assert_eq!(MmOrdinaryHeader::decode(&expected), Ok(h));
    for (index, value) in [
        (0, 0),
        (0, 3),
        (4, 1u64 << 32),
        (6, 0),
        (7, 0),
        (8, 0),
        (9, 0),
        (10, 1),
        (10, 0),
    ] {
        let mut bad = expected;
        bad[8 * index..8 * index + 8].copy_from_slice(&value.to_le_bytes());
        assert!(MmOrdinaryHeader::decode(&bad).is_err());
    }
    let mut old_revision = expected;
    old_revision[..8].copy_from_slice(&1u64.to_le_bytes());
    assert!(MmOrdinaryHeader::decode(&old_revision).is_err());
    assert!(MmOrdinaryHeader::decode(&expected[..231]).is_err());
    assert!(MmOrdinaryHeader::decode(&expected[..232]).is_err());
    assert!(MmOrdinaryHeader::decode(&expected[..263]).is_err());
    for length in [128usize, 65_536] {
        let startup = startup_fixture(length);
        let valid = MmOrdinaryHeader {
            startup_bytes: length as u64,
            startup_digest: independent_object_hash(&startup),
            ..h
        };
        let encoded = valid.encode().unwrap();
        assert_eq!(MmOrdinaryHeader::decode(&encoded), Ok(valid));
    }
    for length in [127u64, 65_537] {
        let mut bad = expected;
        bad[80..88].copy_from_slice(&length.to_le_bytes());
        assert!(MmOrdinaryHeader::decode(&bad).is_err());
    }
}
#[test]
fn eight_begin_phases_have_exact_borrow_move_shapes_and_reject_old_mm_revision() {
    use MmOrdinaryPhase as Phase;
    let end = AbsoluteDeadline::new(100, 7);
    let control = handle(HandleType::Buffer, 1);
    let input = handle(HandleType::Buffer, 2);
    let source = handle(HandleType::Source, 3);
    for (raw, phase) in [
        (1, Phase::Header),
        (2, Phase::CatalogChunk),
        (3, Phase::RecordChunk),
        (4, Phase::SourceChunk),
        (5, Phase::PackageChunk),
        (6, Phase::SourceMove),
        (7, Phase::Finalize),
        (8, Phase::StartupChunk),
    ] {
        assert_eq!(phase as u64, raw);
        let request = MmOrdinaryRequest::Begin {
            request: MmSystemMemoryRequestId::new(raw).unwrap(),
            launch: 99,
            phase,
            offset: if phase.is_chunk() { 8192 } else { 0 },
            length: if phase == Phase::Header {
                MM_ORDINARY_HEADER_BYTES as u64
            } else if phase.is_chunk() {
                32
            } else {
                0
            },
            control,
            input: phase.is_chunk().then_some(input),
            source: (phase == Phase::SourceMove).then_some(source),
        };
        let e = received(request);
        assert_eq!(
            MmSystemMemoryRequest::decode(e),
            Ok(MmSystemMemoryRequest::Ordinary(request))
        );
        for revision in [1, 2, 3, 4, 5, 7] {
            let mut old = e;
            old.interface_revision = revision;
            assert!(MmSystemMemoryRequest::decode(old).is_err());
        }
        let (bytes, n) = request.encode_descriptor(end, None).unwrap();
        assert_eq!(
            n,
            if phase == Phase::Header || phase == Phase::Finalize {
                96
            } else {
                136
            }
        );
        let descriptor = InvocationDescriptorHeader::from_le_bytes(bytes[..32].try_into().unwrap());
        assert_eq!(descriptor.abi_revision, 24);
        assert_eq!(descriptor.word_count, 3);
        assert_eq!(
            descriptor.attachment_count,
            request.attachment_count() as u16
        );
        let borrow = HandleAttachment::from_le_bytes(bytes[56..96].try_into().unwrap());
        assert_eq!(borrow.handle, control);
        assert_eq!(borrow.transfer_mode, TransferMode::Borrow as u8);
        assert_eq!(borrow.rights, BUFFER_RIGHT_READ);
        assert_eq!(borrow.operation_budget_ceiling, 0);
        assert_eq!(borrow.deadline_ticks, 100);
        if phase.is_chunk() {
            let b = HandleAttachment::from_le_bytes(bytes[96..136].try_into().unwrap());
            assert_eq!(b.handle, input);
            assert_eq!(b.transfer_mode, TransferMode::Borrow as u8);
            assert_eq!(b.operation_budget_ceiling, 1);
            assert_eq!(b.rights, BUFFER_RIGHT_READ);
        }
        if phase == Phase::SourceMove {
            let m = HandleAttachment::from_le_bytes(bytes[96..136].try_into().unwrap());
            assert_eq!(m.handle, source);
            assert_eq!(m.transfer_mode, TransferMode::Move as u8);
            assert_eq!(
                (
                    m.rights,
                    m.deadline_ticks,
                    m.deadline_epoch,
                    m.operation_budget_ceiling,
                    m.delegation_depth
                ),
                (0, 0, 0, 0, 0)
            );
        }
        for raw in [0, 9, u64::MAX] {
            let mut bad = e;
            bad.descriptor_words[0] = raw;
            assert!(MmSystemMemoryRequest::decode(bad).is_err());
        }
        let mut bad = e;
        bad.descriptor_words[3] = 1;
        assert!(MmSystemMemoryRequest::decode(bad).is_err());
        let mut bad = e;
        bad.attachments[0] = source;
        assert!(MmSystemMemoryRequest::decode(bad).is_err());
    }
}
#[test]
fn held_query_cancel_and_key0_lookup_remain_distinct_no_as_handle_in_reply() {
    use MemoryControlOrdinaryAction as Action;
    let lookup = MemoryControlOrdinaryRequest {
        action: Action::Query,
        reply: handle(HandleType::Reply, 1),
        creator_key: 0,
        launch: 9,
        caller_local_la: handle(HandleType::LaunchAuthority, 2),
        assembly_revision: 3,
        package_instance: 4,
    };
    assert_eq!(
        MemoryControlOrdinaryRequest::from_words(&lookup.words()),
        Ok(lookup)
    );
    assert!(MemoryControlOrdinaryRequest {
        action: Action::Cancel,
        ..lookup
    }
    .validate()
    .is_err());
    for action in [Action::Query, Action::Cancel, Action::Acknowledge] {
        let held = MemoryControlOrdinaryRequest {
            action,
            reply: RawHandle::INVALID,
            creator_key: 91,
            launch: 0,
            caller_local_la: RawHandle::INVALID,
            assembly_revision: 0,
            package_instance: 0,
        };
        assert_eq!(
            MemoryControlOrdinaryRequest::from_words(&held.words()),
            Ok(held)
        );
        for index in [1, 3, 4, 5, 6, 7] {
            let mut bad = held.words();
            bad[index] = 1;
            assert!(MemoryControlOrdinaryRequest::from_words(&bad).is_err());
        }
    }
    for operation in [
        MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN,
        MM_SYSTEM_MEMORY_OPERATION_ORDINARY_QUERY,
        MM_SYSTEM_MEMORY_OPERATION_ORDINARY_CANCEL,
    ] {
        for state in 1..=6 {
            let e = InvocationResultEnvelope {
                transport_status: KernelStatus::Success,
                provider_status: MmSystemMemoryProviderStatus::Success as u32,
                delivery_status: KernelStatus::Success,
                result_attachment_count: 0,
                delivered_attachment_count: 0,
                inline_words: [91, state],
                attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
            };
            assert_eq!(
                MmSystemMemoryReply::decode(operation, e),
                Ok(MmSystemMemoryReply::Ordinary {
                    creator_key: 91,
                    state: MmOrdinaryState::from_raw(state).unwrap()
                })
            );
            let mut absent = e;
            absent.inline_words[0] = 0;
            assert!(MmSystemMemoryReply::decode(operation, absent).is_err());
            let mut naked = e;
            naked.result_attachment_count = 1;
            naked.delivered_attachment_count = 1;
            naked.attachments[0] = handle(HandleType::AddressSpace, 4);
            assert!(MmSystemMemoryReply::decode(operation, naked).is_err());
        }
    }
}

#[test]
fn ordinary_policy_phase_is_byte12_and_each_attachment_shape_is_canonical() {
    use shared::invocation_policy::*;
    let control = InvocationAttachmentPolicyProfile::new(
        HandleType::Buffer,
        InvocationTransferModeSet::BORROW,
        BUFFER_RIGHT_READ,
        0,
        0,
    );
    let bulk = InvocationAttachmentPolicyProfile::new(
        HandleType::Buffer,
        InvocationTransferModeSet::BORROW,
        BUFFER_RIGHT_READ,
        1,
        0,
    );
    let moved = InvocationAttachmentPolicyProfile::new(
        HandleType::Source,
        InvocationTransferModeSet::MOVE,
        0,
        0,
        0,
    );
    let mut rules = Vec::new();
    for phase in 1..=10 {
        let chunk = (2..=5).contains(&phase) || phase == 8 || phase == 10;
        let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
        attachments[0] = control;
        if chunk {
            attachments[1] = bulk;
        } else if phase == 6 {
            attachments[1] = moved;
        } else if phase == 9 {
            attachments[1] = InvocationAttachmentPolicyProfile::new(HandleType::ServiceReference,
                InvocationTransferModeSet::BORROW, 1, 1, 0);
        }
        let budget = InvocationBudgetProfile::new(1, 0, if chunk { 8192 } else { 0 }, 1);
        let rule = InvocationPolicyRuleProfile {
            ordinary_phase: phase,
            operation: OperationId(14),
            mode: InvokeMode::Start,
            call_kind: InvocationCallKind::Own,
            minimum_inline_words: 2,
            maximum_inline_words: 2,
            minimum_descriptor_words: 3,
            maximum_descriptor_words: 3,
            attachment_count: if chunk || phase == 6 || phase == 9 { 2 } else { 1 },
            attachments,
            decision: InvocationPolicyDecisionProfile {
                operation_units: 1,
                maximum_call_ticks: 100,
                reservation: budget,
                per_origin_outstanding_limit: 1,
                per_origin_budget_limit: budget,
                maximum_delegation_depth: 0,
                bulk_terminal_disposition: if chunk {
                    BulkTerminalDisposition::ReturnOnAnyTerminal
                } else {
                    BulkTerminalDisposition::NoBulk
                },
            },
        };
        let bytes = encode_invocation_policy_rule(rule).unwrap();
        assert_eq!(bytes.len(), 304);
        assert_eq!(bytes[12], phase);
        assert_eq!(&bytes[13..16], &[0; 3]);
        assert_eq!(decode_invocation_policy_rule(&bytes), Some(rule));
        for index in 13..16 {
            let mut bad = bytes;
            bad[index] = 1;
            assert!(decode_invocation_policy_rule(&bad).is_none());
        }
        let mut bad = bytes;
        bad[12] = 11;
        assert!(decode_invocation_policy_rule(&bad).is_none());
        if chunk || phase == 6 || phase == 9 {
            let mut bad = rule;
            bad.attachments[1] = control;
            assert!(encode_invocation_policy_rule(bad).is_none());
        }
        let mut wrong_operation = rule;
        wrong_operation.operation = OperationId(13);
        assert!(!wrong_operation.is_well_formed());
        rules.push(rule);
    }
    assert!(invocation_policy_rules_are_canonical(&rules));
    rules.swap(1, 2);
    assert!(!invocation_policy_rules_are_canonical(&rules));
    assert_eq!(MAX_INVOCATION_POLICY_RULES_PER_SET, 25);
    let mut complete = Vec::new();
    for operation in 1..=MAX_INVOCATION_POLICY_RULES_PER_SET as u32 + 1 {
        let mut rule = rules[0];
        rule.operation = OperationId(operation);
        rule.ordinary_phase = 0;
        assert!(rule.is_well_formed());
        complete.push(rule);
        if operation == MAX_INVOCATION_POLICY_RULES_PER_SET as u32 {
            assert!(invocation_policy_rules_are_canonical(&complete));
        }
    }
    assert!(!invocation_policy_rules_are_canonical(&complete));
}

#[cfg(feature = "package-format")]
#[test]
fn previous_native_requirement_is_rejected_even_with_current_outer_abi() {
    use shared::{native_notes::AbiNote, native_profile as p};
    let note = AbiNote {
        roles: 1,
        link_model: 1,
        target_profile: p::RV64_TARGET,
        required_features: 0,
        native_abi: p::NATIVE_ABI,
        kernel_abi: 24,
        trap_abi: 1,
        startup_abi: 2,
        entry_contract: [7; 16],
        loader_profile: p::EAGER_PIC_NO_TLS,
        abi_requirement: p::abi_requirement_digest(),
        derived_policy: p::CLOSURE_CACHE,
        imports_digest: [1; 32],
        service_requirements_digest: [2; 32],
    };
    assert_eq!(p::check(&note), Ok(()));
    let old=b"ScriptOS Native ABI Requirement v4\nnative-abi=SOS.RV64.ABI.v2\ncalling-convention=RISC-V LP64 integer; stack-alignment=16\ndata-layout=little-endian; int=32; long=64; pointer=64\nkernel-abi=18; trap-class=1; startup-abi=2\nentry=sealed StartupData in a0/a1/a2; PC-relative gp; no CRT stack arguments\ncross-package=versioned C-compatible content contracts; no Rust ABI or unwinding\nservices=exact InterfaceId/revision/full-contract requirements; no ambient authority\n";
    let mut hash = blake3::Hasher::new();
    hash.update(b"ScriptOS Native ABI Requirement v4\0");
    hash.update(&(old.len() as u64).to_le_bytes());
    hash.update(old);
    let mut stale = note;
    stale.abi_requirement = *hash.finalize().as_bytes();
    assert_eq!(p::check(&stale), Err(p::Error::AbiRequirement));
    stale = note;
    stale.kernel_abi = 18;
    assert_eq!(p::check(&stale), Err(p::Error::Declaration));
    // The same v4 framing/domain with the previous full Native21 body is stale.
    let previous = old
        .windows(13)
        .position(|word| word == b"kernel-abi=18")
        .unwrap();
    let mut previous_body = old.to_vec();
    previous_body[previous + 11..previous + 13].copy_from_slice(b"21");
    let mut previous_hash = blake3::Hasher::new();
    previous_hash.update(b"ScriptOS Native ABI Requirement v4\0");
    previous_hash.update(&(previous_body.len() as u64).to_le_bytes());
    previous_hash.update(&previous_body);
    stale = note;
    stale.abi_requirement = *previous_hash.finalize().as_bytes();
    assert_eq!(p::check(&stale), Err(p::Error::AbiRequirement));
    stale = note;
    stale.kernel_abi = 21;
    assert_eq!(p::check(&stale), Err(p::Error::Declaration));
    // The previous complete Native22 body uses the same v4 framing and domain.
    previous_body[previous + 11..previous + 13].copy_from_slice(b"22");
    let mut native22_hash = blake3::Hasher::new();
    native22_hash.update(b"ScriptOS Native ABI Requirement v4\0");
    native22_hash.update(&(previous_body.len() as u64).to_le_bytes());
    native22_hash.update(&previous_body);
    stale = note;
    stale.abi_requirement = *native22_hash.finalize().as_bytes();
    assert_eq!(p::check(&stale), Err(p::Error::AbiRequirement));
    stale = note;
    stale.kernel_abi = 22;
    assert_eq!(p::check(&stale), Err(p::Error::Declaration));
    // The current Native23 requirement becomes the previous exact requirement at ABI 24.
    let mut previous_native23_body = p::ABI_REQUIREMENT.to_vec();
    let current = previous_native23_body
        .windows(13)
        .position(|word| word == b"kernel-abi=24")
        .unwrap();
    previous_native23_body[current + 11..current + 13].copy_from_slice(b"23");
    let mut native23_hash = blake3::Hasher::new();
    native23_hash.update(b"ScriptOS Native ABI Requirement v4\0");
    native23_hash.update(&(previous_native23_body.len() as u64).to_le_bytes());
    native23_hash.update(&previous_native23_body);
    stale = note;
    stale.abi_requirement = *native23_hash.finalize().as_bytes();
    assert_eq!(p::check(&stale), Err(p::Error::AbiRequirement));
    stale = note;
    stale.kernel_abi = 23;
    assert_eq!(p::check(&stale), Err(p::Error::Declaration));
}
