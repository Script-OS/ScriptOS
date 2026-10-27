#[test]
fn ordinary_pm_continuation_retains_la_until_known_closed_terminal_and_exact_close() {
    extern crate std;
    use crate::assembler_ordinary::{
        close_prepared_local_authority_with, finish_pm_start_invocation_with,
        pm_status_releases_start_authority, pm_terminal_status, start_through_pm_with,
        Error, NamespaceFactoryPhase, PmInvocationPhase as Phase, StartedOrdinary,
    };
    use core::cell::{Cell, RefCell};
    use shared::process_service::StartOrdinaryStatus as Status;

    let attachment_offset = 32 + shared::namespace::CORE_INITIAL_PLAN_WORDS * 8;

    // StartPrepare/MM custody and trap results are Host inputs. The separate Kernel typed
    // attempt paths prove actual permit consumption/Term; this is not the production PM binary.
    for case in [
        "started", "extra-started", "bound-started", "target-failed", "start-unknown", "start-noncanonical",
        "start-descriptor-close-unknown", "wait-deadline", "wait-unknown", "take-unknown",
        "take-noncanonical", "reply-malformed", "invalid-request", "not-authorized",
        "invocation-close-unknown", "la-close-unknown", "la-close-refused",
    ] {
        let mut o = owner();
        let r = publish(&mut o, candidate(19), None, false);
        let authority = RawHandle::new(77, 1, HandleType::LaunchAuthority).unwrap();
        o.bind_authority(r, authority).unwrap();
        let operation = o.begin_launch(r, &[], AbsoluteDeadline::new(100000, 1)).unwrap();
        o.bind_system_held_end(operation, AbsoluteDeadline::new(200000, 1)).unwrap();
        o.ordinary_key(operation, 91).unwrap();
        let mut index = 0;
        while o.launch_source(operation, index).unwrap().is_some() {
            let source = RawHandle::new(901 + index as u32, 1, HandleType::Source).unwrap();
            o.retain_source(operation, index, source).unwrap();
            o.ordinary_source_moved(operation, index, source).unwrap();
            index += 1;
        }
        let plan = o.launch_initial_plan(operation).unwrap();
        assert_eq!(plan.deadline(), AbsoluteDeadline::new(200000, 1));
        let extras = [RawHandle::new(81, 2, HandleType::ByteSource).unwrap(),
            RawHandle::new(82, 2, HandleType::ByteSink).unwrap()];
        let plan = if case == "extra-started" {
            plan.with_initial_handles(&[
                shared::namespace::InitialHandleSpec::new(2, HandleType::ByteSource, 3).unwrap(),
                shared::namespace::InitialHandleSpec::new(3, HandleType::ByteSink, 3).unwrap(),
            ]).unwrap()
        } else { plan };
        let descriptor_len = attachment_offset + (2 + plan.extra_count()) * 40;
        let mut started_initial = StartedOrdinary {
            provider_client_selectors: [RawHandle::INVALID; shared::namespace::MAX_INITIAL_EXTRAS],
            process: RawHandle::new(8, 5, HandleType::Process).unwrap(),
            permit: RawHandle::new(9, 6, HandleType::StartPermit).unwrap(),
            operation,
            plan,
            rpc_end:plan.deadline(),
            checked_target: None,
            initial_handles: [RawHandle::INVALID; shared::namespace::MAX_INITIAL_EXTRAS],
            namespace_provider: RawHandle::new(
                shared::system_boot::ASSEMBLER_NAMESPACE_PROVIDER_SLOT,
                shared::system_boot::BOOT_INITIAL_HANDLE_GENERATION,
                HandleType::Endpoint,
            ).unwrap(),
            namespace: Some(RawHandle::new(10, 6, HandleType::Namespace).unwrap()),
            factory_descriptor: None,
            factory_phase: NamespaceFactoryPhase::Snapshot,
            frozen_call: None,
            frozen_success: None,
        };
        if plan.extra_count() != 0 { started_initial.bind_initial_handles(&extras).unwrap(); }
        started_initial.factory_phase = NamespaceFactoryPhase::Ready;
        let mut started = started_initial;
        let invocation = RawHandle::new(20, 4, HandleType::Invocation).unwrap();
        let descriptor = RawHandle::new(21, 2, HandleType::Buffer).unwrap();
        let endpoint = shared::system_boot::assembler_pm_start_handle();
        let process_self = RawHandle::new(0, 1, HandleType::Process).unwrap();
        let end = plan.deadline();
        let retained = Cell::new(None);
        let events = RefCell::new(std::vec::Vec::new());
        let unknown = KernelCallError::UnknownKernelStatus(0xffff);
        let launcher_epoch = if case == "bound-started" { 17 } else { 0 };
        let mut start_calls = 0;
        let mut observed_start = None;
        let mut backing = std::vec![0u8; 8191];
        let offset = (4096 - backing.as_ptr() as usize % 4096) % 4096;
        let window = unsafe { backing.as_mut_ptr().add(offset) };
        let start = unsafe {
            start_through_pm_with(&mut started, endpoint, launcher_epoch, process_self, window, &mut |call| {
                let DecodedKernelRequest::CapInvoke(cap) = decode_request(call.call() as u64, call.words()).unwrap() else { panic!("unexpected Start request"); };
                if cap.target == process_self {
                    assert_eq!(cap.inline_words[1], descriptor_len as u64);
                    assert_eq!(cap.deadline, end);
                    let bytes = core::slice::from_raw_parts(cap.inline_words[0] as *const u8, descriptor_len);
                    let wire = InvocationDescriptorHeader::from_le_bytes(bytes[..32].try_into().unwrap());
                    assert_eq!((wire.word_count, wire.attachment_count, wire.total_bytes), (shared::namespace::CORE_INITIAL_PLAN_WORDS as u16, (2 + plan.extra_count()) as u16, descriptor_len as u32));
                    for (index, word) in plan.words().iter().enumerate() {
                        assert_eq!(u64::from_le_bytes(bytes[32 + index * 8..40 + index * 8].try_into().unwrap()), *word);
                    }
                    let permit_move = HandleAttachment::from_le_bytes(bytes[attachment_offset..attachment_offset + 40].try_into().unwrap());
                    let namespace_move = HandleAttachment::from_le_bytes(bytes[attachment_offset + 40..attachment_offset + 80].try_into().unwrap());
                    assert_eq!(permit_move.handle, started_initial.permit);
                    assert_eq!((permit_move.transfer_mode, permit_move.rights, permit_move.operation_budget_ceiling,
                        permit_move.deadline_ticks, permit_move.deadline_epoch, permit_move.delegation_depth),
                        (TransferMode::Move as u8, 0, 0, 0, 0, 0));
                    assert_eq!(namespace_move.handle, started_initial.namespace.unwrap());
                    assert_eq!((namespace_move.transfer_mode, namespace_move.rights, namespace_move.operation_budget_ceiling,
                        namespace_move.deadline_ticks, namespace_move.deadline_epoch, namespace_move.delegation_depth),
                        (TransferMode::Move as u8, shared::namespace::RIGHT_READ, 1, end.ticks, end.clock_epoch, 0));
                    events.borrow_mut().push("snapshot");
                    Ok(KernelCallSuccess { words: [descriptor.raw(), descriptor_len as u64, 0] })
                } else if cap.target == endpoint {
                    assert_eq!(cap.control.operation(), shared::process_service::START_ORDINARY);
                    assert_eq!(cap.control.inline_count(), 1);
                    assert_eq!(cap.inline_words, [launcher_epoch, 0]);
                    assert_eq!(cap.descriptor, descriptor);
                    assert_eq!(cap.control.attachment_count(), (2 + plan.extra_count()) as u8);
                    start_calls += 1;
                    observed_start = Some(call);
                    events.borrow_mut().push("start");
                    if case == "start-unknown" { return Err(unknown); }
                    Ok(KernelCallSuccess { words: [invocation.raw(), if case == "start-noncanonical" { 1 } else { 0 }, 0] })
                } else {
                    assert_eq!(cap.target, descriptor);
                    assert_eq!(cap.control.operation(), META_OPERATION_CLOSE);
                    assert_eq!(retained.get().is_some(), !matches!(case, "start-unknown" | "start-noncanonical"));
                    events.borrow_mut().push("descriptor-close");
                    if case == "start-descriptor-close-unknown" { Err(unknown) }
                    else { Ok(KernelCallSuccess { words: [0; 3] }) }
                }
            }, |pending| {
                assert_eq!(pending.process, started_initial.process);
                assert_eq!(pending.invocation, invocation);
                assert_eq!(retained.replace(Some(pending)), None);
            })
        };
        assert_eq!(start_calls, 1);
        if matches!(case, "start-unknown" | "start-noncanonical" | "start-descriptor-close-unknown") {
            assert!(start.is_err());
            let expected_frozen = if case == "start-descriptor-close-unknown" {
                TrapCall::close_control_buffer(descriptor).unwrap()
            } else {
                observed_start.unwrap()
            };
            assert_eq!(started.frozen_call, Some(expected_frozen));
            assert_eq!(started.factory_descriptor, Some(descriptor));
            if let Some(pending) = retained.get() {
                assert_eq!(pending.phase, Phase::Waiting);
                assert_eq!(pm_terminal_status(pending), None);
            } else {
                assert!(matches!(case, "start-unknown" | "start-noncanonical"));
            }
            if case == "start-descriptor-close-unknown" {
                assert_eq!(started.permit, RawHandle::INVALID);
                assert_eq!(started.namespace, None);
                assert!(started.initial_handles.iter().all(|h| *h == RawHandle::INVALID));
            } else {
                assert_eq!(started.permit, started_initial.permit);
                assert_eq!(started.namespace, started_initial.namespace);
            }
            assert_eq!(started.frozen_success.is_some(), case == "start-noncanonical");
            if case != "start-descriptor-close-unknown" {
                assert!(!events.borrow().contains(&"descriptor-close"));
            }
            assert_eq!(o.ordinary_creator_key(operation), Ok(Some(91)));
            assert_eq!(o.ordinary_inputs(operation).unwrap().1.caller_local_la, authority);
            let page_before_retry = unsafe { core::slice::from_raw_parts(window, descriptor_len) }.to_vec();
            let retry = unsafe {
                start_through_pm_with(&mut started, endpoint, launcher_epoch, process_self, window, &mut |_| {
                    panic!("frozen PM Start must not be dispatched again")
                }, |_| panic!("frozen PM Start cannot retain a second Invocation"))
            };
            assert_eq!(retry, Err(Error::Pending));
            assert_eq!(unsafe { core::slice::from_raw_parts(window, descriptor_len) }, page_before_retry.as_slice());
            continue; // No authenticated result: do not fabricate an Invocation or retry Start.
        }
        assert_eq!(start, Ok(()));
        assert_eq!(started.factory_phase, NamespaceFactoryPhase::PmStarted);
        assert_eq!(started.permit, RawHandle::INVALID);
        assert_eq!(started.namespace, None);
        assert!(started.initial_handles.iter().all(|h| *h == RawHandle::INVALID));
        let status = match case {
            "target-failed" => Status::TargetFailed,
            "invalid-request" => Status::InvalidRequest,
            "not-authorized" => Status::NotAuthorized,
            _ => Status::Started,
        };
        let finish = unsafe {
            finish_pm_start_invocation_with(retained.get().unwrap(), window, end, &mut |call| {
                match decode_request(call.call() as u64, call.words()).unwrap() {
                    DecodedKernelRequest::WaitControl(wait) => {
                        assert_eq!(wait.arguments, WaitArguments::One { target: invocation, interests: INVOCATION_TERMINAL, expected: 0 });
                        events.borrow_mut().push("wait");
                        if case == "wait-deadline" { return Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)); }
                        if case == "wait-unknown" { return Err(unknown); }
                        Ok(KernelCallSuccess { words: [0, 7, pack_wait_observation(0, INVOCATION_TERMINAL)] })
                    }
                    DecodedKernelRequest::CapInvoke(cap) => {
                        assert_eq!(cap.target, invocation);
                        if cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT {
                            events.borrow_mut().push("take");
                            assert_eq!(cap.inline_words, [window as u64, INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64]);
                            if case == "take-unknown" { return Err(unknown); }
                            let envelope = InvocationResultEnvelope {
                                transport_status: KernelStatus::Success, provider_status: 0,
                                delivery_status: KernelStatus::Success,
                                result_attachment_count: 0, delivered_attachment_count: 0,
                                inline_words: [status as u64, if case == "reply-malformed" { 0 } else if status == Status::Started { 9 } else { 0 }],
                                attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
                            };
                            let n = envelope.encode(core::slice::from_raw_parts_mut(window, INVOCATION_RESULT_ENVELOPE_HEADER_BYTES)).unwrap();
                            Ok(KernelCallSuccess { words: [n as u64, if case == "take-noncanonical" { 1 } else { 0 }, 0] })
                        } else {
                            assert_eq!(cap.control.operation(), META_OPERATION_CLOSE);
                            assert!(matches!(retained.get().unwrap().phase, Phase::ResultTaken(_)));
                            events.borrow_mut().push("invocation-close");
                            if case == "invocation-close-unknown" { Err(unknown) }
                            else { Ok(KernelCallSuccess { words: [0; 3] }) }
                        }
                    }
                    other => panic!("unexpected finish request: {other:?}"),
                }
            }, |pending| retained.set(Some(pending)))
        };
        if matches!(case, "wait-unknown" | "take-unknown" | "invocation-close-unknown") {
            assert_eq!(finish, Err(Error::Kernel(unknown)));
            let pending = retained.get().unwrap();
            let expected_call = match case {
                "wait-unknown" => {
                    assert_eq!(pending.phase, Phase::Waiting);
                    TrapCall::wait_invocation_terminal(invocation, 0, end).unwrap()
                }
                "take-unknown" => {
                    assert_eq!(pending.phase, Phase::Terminal);
                    TrapCall::invocation_take_result(invocation, window as u64,
                        INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64).unwrap()
                }
                _ => {
                    assert_eq!(pending.phase, Phase::ResultTaken(Some(
                        shared::process_service::StartOrdinaryReply::from_words([Status::Started as u64, 9]).unwrap()
                    )));
                    TrapCall::close_invocation(invocation).unwrap()
                }
            };
            assert_eq!(pending.frozen_call, Some(expected_call));
            assert_eq!(pending.frozen_error, Some(unknown));
            assert_eq!(pm_terminal_status(pending), None);
            let page_before_retry = unsafe {
                core::slice::from_raw_parts(window, INVOCATION_RESULT_ENVELOPE_HEADER_BYTES)
            }.to_vec();
            let mut calls = 0;
            let resumed = unsafe {
                finish_pm_start_invocation_with(pending, window, end, &mut |_| {
                    calls += 1;
                    panic!("frozen PM call must not be dispatched again")
                }, |updated| retained.set(Some(updated)))
            };
            assert_eq!(resumed, Err(Error::Kernel(unknown)));
            assert_eq!(calls, 0);
            assert_eq!(unsafe {
                core::slice::from_raw_parts(window, INVOCATION_RESULT_ENVELOPE_HEADER_BYTES)
            }, page_before_retry.as_slice());
        } else if matches!(case, "wait-deadline" | "take-noncanonical" | "reply-malformed") {
            assert!(finish.is_err(), "{case}");
        } else {
            assert_eq!(finish, Ok(shared::process_service::StartOrdinaryReply::from_words([
                status as u64, if status == Status::Started { 9 } else { 0 },
            ]).unwrap()));
        }
        let pending = retained.get().unwrap();
        let terminal = pm_terminal_status(pending);
        if matches!(case, "wait-deadline" | "wait-unknown") { assert_eq!(pending.phase, Phase::Waiting); }
        if case == "take-unknown" { assert_eq!(pending.phase, Phase::Terminal); }
        if case == "take-noncanonical" { assert_eq!(pending.phase, Phase::ResultTaken(None)); }
        if case == "reply-malformed" { assert_eq!(pending.phase, Phase::Closed(None)); }
        let can_close = terminal.is_some_and(pm_status_releases_start_authority);
        assert_eq!(can_close, matches!(case, "started" | "extra-started" | "bound-started" | "target-failed" | "la-close-unknown" | "la-close-refused"));
        assert_eq!(o.ordinary_creator_key(operation), Ok(Some(91)));
        assert_eq!(o.ordinary_inputs(operation).unwrap().1.caller_local_la, authority);
        if can_close {
            let mut calls = 0;
            let close = unsafe {
                close_prepared_local_authority_with(&mut o, operation, 91, authority, &mut |call| {
                    assert_eq!(call, TrapCall::close_system_launch_authority(authority).unwrap());
                    calls += 1;
                    match case {
                        "la-close-unknown" => Err(unknown),
                        "la-close-refused" => Err(KernelCallError::Kernel(KernelStatus::OperationDenied)),
                        _ => Ok(KernelCallSuccess { words: [0; 3] }),
                    }
                })
            };
            assert_eq!(calls, 1);
            if matches!(case, "la-close-unknown" | "la-close-refused") {
                assert!(close.is_err());
                assert_eq!(o.ordinary_creator_key(operation), Ok(Some(91)));
                assert_eq!(o.ordinary_inputs(operation).unwrap().1.caller_local_la, authority);
            } else {
                assert_eq!(close, Ok(()));
                assert!(o.ordinary_inputs(operation).is_err());
            }
        }
        assert_eq!(events.borrow().iter().filter(|event| **event == "start").count(), 1);
    }
}

#[test]
fn ordinary_prepared_consumer_uses_local_as_and_preserves_identity_and_cleanup_boundaries() {
    extern crate std;
    use crate::assembler_ordinary::{consume_prepared_with, Error, NamespaceFactoryPhase, OrdinaryPrepared, StartedOrdinary};
    use core::cell::{Cell, RefCell};
    use shared::memory_service::MmOrdinaryPreparedMetadata;

    // The checked assembly and consumer are real. Prior MM delivery/custody and trap effects
    // are Host inputs; the separate Kernel creator test exercises actual handle resolution.
    for case in [
        "valid", "creator-key", "launch", "assembly", "instance", "reserved",
        "read-refused", "snapshot-refused", "start-refused", "descriptor-close-refused",
    ] {
        let mut o = owner();
        let r = publish(&mut o, candidate(19), None, false);
        let authority = RawHandle::new(77, 1, HandleType::LaunchAuthority).unwrap();
        o.bind_authority(r, authority).unwrap();
        let operation = o.begin_launch(r, &[], AbsoluteDeadline::new(100000, 1)).unwrap();
        o.bind_system_held_end(operation, AbsoluteDeadline::new(200000, 1)).unwrap();
        o.ordinary_key(operation, 91).unwrap();
        let mut index = 0;
        while o.launch_source(operation, index).unwrap().is_some() {
            let source = RawHandle::new(901 + index as u32, 1, HandleType::Source).unwrap();
            o.retain_source(operation, index, source).unwrap();
            o.ordinary_source_moved(operation, index, source).unwrap();
            index += 1;
        }
        let header = o.ordinary_inputs(operation).unwrap().1;
        let prepared = OrdinaryPrepared {
            creator_key: 91,
            address_space: RawHandle::new(3, 8, HandleType::AddressSpace).unwrap(),
            metadata: RawHandle::new(4, 2, HandleType::Buffer).unwrap(),
        };
        let mut metadata = MmOrdinaryPreparedMetadata {
            creator_key: 91,
            address_space: MemoryControlAddressSpaceIdentity::new(901, 17).unwrap(),
            seal_generation: 7,
            layout_generation: 9,
            start_words: [
                header.package_instance, operation, header.assembly_revision,
                u64::from(KERNEL_ABI_REVISION) | ((ExecutionClass::NativeRv64Integer as u64) << 32),
                3, 0, 5, 4080, 0, 0, 0,
            ],
        };
        assert_ne!(prepared.address_space.decode().unwrap().slot, metadata.address_space.slot());
        assert_ne!(prepared.address_space.decode().unwrap().generation, metadata.address_space.generation());
        match case {
            "creator-key" => metadata.creator_key += 1,
            "launch" => metadata.start_words[1] += 1,
            "assembly" => metadata.start_words[2] += 1,
            "instance" => metadata.start_words[0] += 1,
            _ => {}
        }
        let mut bytes = metadata.encode().unwrap();
        if case == "reserved" {
            bytes[128] = 1; // Reserved StartPrepare word, rejected by the canonical decoder.
        }
        let process_self = RawHandle::new(0, 1, HandleType::Process).unwrap();
        let descriptor = RawHandle::new(80, 2, HandleType::Buffer).unwrap();
        let plan = o.launch_initial_plan(operation).unwrap();
        let started = StartedOrdinary {
            provider_client_selectors: [RawHandle::INVALID; shared::namespace::MAX_INITIAL_EXTRAS],
            process: RawHandle::new(8, 5, HandleType::Process).unwrap(),
            permit: RawHandle::new(9, 6, HandleType::StartPermit).unwrap(),
            operation,
            plan,
            rpc_end:plan.deadline(),
            checked_target: None,
            initial_handles: [RawHandle::INVALID; shared::namespace::MAX_INITIAL_EXTRAS],
            namespace_provider: RawHandle::new(
                shared::system_boot::ASSEMBLER_NAMESPACE_PROVIDER_SLOT,
                shared::system_boot::BOOT_INITIAL_HANDLE_GENERATION,
                HandleType::Endpoint,
            ).unwrap(),
            namespace: None,
            factory_descriptor: None,
            factory_phase: NamespaceFactoryPhase::Snapshot,
            frozen_call: None,
            frozen_success: None,
        };
        let retained = Cell::new(None);
        let events = RefCell::new(std::vec::Vec::new());
        let mut descriptor_bytes = std::vec::Vec::new();
        let mut backing = std::vec![0u8; 8191];
        let offset = (4096 - backing.as_ptr() as usize % 4096) % 4096;
        let window = unsafe { backing.as_mut_ptr().add(offset) };
        let result = unsafe {
            consume_prepared_with(&mut o, operation, prepared, process_self, window,
                &mut |call| {
                    let DecodedKernelRequest::CapInvoke(cap) = decode_request(call.call() as u64, call.words()).unwrap() else {
                        panic!("unexpected request in {case}");
                    };
                    let ok = |words| Ok(KernelCallSuccess { words });
                    let refused = || Err(KernelCallError::Kernel(KernelStatus::OperationDenied));
                    match (cap.target, cap.control.operation()) {
                        (target, BUFFER_OPERATION_READ_CONTROL) if target == prepared.metadata => {
                            events.borrow_mut().push("read");
                            assert_eq!(cap.inline_words, [window as u64, bytes.len() as u64]);
                            assert_eq!(cap.deadline, header.outer_end);
                            if case == "read-refused" { return refused(); }
                            core::ptr::copy_nonoverlapping(bytes.as_ptr(), window, bytes.len());
                            ok([bytes.len() as u64, 0, 0])
                        }
                        (target, META_OPERATION_CLOSE) if target == prepared.metadata => {
                            events.borrow_mut().push("metadata-close");
                            ok([0; 3])
                        }
                        (target, META_OPERATION_CLOSE) if target == prepared.address_space => {
                            assert_eq!(retained.get(), None, "the consumed AS must never be closed");
                            events.borrow_mut().push("as-close");
                            ok([0; 3])
                        }
                        (target, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER) if target == process_self => {
                            events.borrow_mut().push("snapshot");
                            assert_eq!(cap.inline_words[1], 160);
                            assert_eq!(cap.deadline, header.outer_end);
                            descriptor_bytes.extend_from_slice(core::slice::from_raw_parts(cap.inline_words[0] as *const u8, 160));
                            let wire = InvocationDescriptorHeader::from_le_bytes(descriptor_bytes[..32].try_into().unwrap());
                            assert_eq!((wire.abi_revision, wire.word_count, wire.attachment_count), (KERNEL_ABI_REVISION, 11, 1));
                            assert_eq!((wire.flags, wire.context_handle_low, wire.context_handle_high), (0, 0, 0));
                            for (i, word) in metadata.start_words.iter().enumerate() {
                                assert_eq!(u64::from_le_bytes(descriptor_bytes[32+i*8..40+i*8].try_into().unwrap()), *word);
                            }
                            let attachment = HandleAttachment::from_le_bytes(descriptor_bytes[120..].try_into().unwrap());
                            assert_eq!(attachment.handle, prepared.address_space);
                            assert_eq!(attachment.transfer_mode, TransferMode::Move as u8);
                            assert_eq!((attachment.rights, attachment.operation_budget_ceiling, attachment.deadline_ticks,
                                attachment.deadline_epoch, attachment.delegation_depth, attachment.reserved), (0, 0, 0, 0, 0, 0));
                            if case == "snapshot-refused" { return refused(); }
                            ok([descriptor.raw(), 160, 0])
                        }
                        (target, LAUNCH_AUTHORITY_OPERATION_START_PREPARE) if target == authority => {
                            events.borrow_mut().push("start");
                            assert_eq!(cap.descriptor, descriptor);
                            assert_eq!(cap.deadline, header.outer_end);
                            assert_eq!(cap.control.mode(), InvokeMode::Blocking);
                            assert_eq!(cap.control.attachment_count(), 1);
                            assert_eq!(retained.get(), None);
                            if case == "start-refused" { return refused(); }
                            ok([started.process.raw(), started.permit.raw(), 0])
                        }
                        (target, META_OPERATION_CLOSE) if target == descriptor => {
                            events.borrow_mut().push("descriptor-close");
                            if case == "start-refused" { assert_eq!(retained.get(), None); }
                            else { assert_eq!(retained.get(), Some(started)); }
                            if case == "descriptor-close-refused" { return refused(); }
                            ok([0; 3])
                        }
                        _ => panic!("unexpected call in {case}: {cap:?}"),
                    }
                },
                |pair| {
                    assert_eq!(retained.replace(Some(pair)), None);
                    events.borrow_mut().push("retain");
                })
        };
        let actual = events.into_inner();
        let expected = match case {
            "valid" | "descriptor-close-refused" => std::vec!["read", "metadata-close", "snapshot", "start", "retain", "descriptor-close"],
            "snapshot-refused" => std::vec!["read", "metadata-close", "snapshot", "as-close"],
            "start-refused" => std::vec!["read", "metadata-close", "snapshot", "start", "descriptor-close", "as-close"],
            _ => std::vec!["read", "metadata-close", "as-close"],
        };
        assert_eq!(actual, expected, "{case}");
        match case {
            "valid" => assert_eq!(result, Ok(())),
            "read-refused" | "snapshot-refused" | "start-refused" | "descriptor-close-refused" =>
                assert_eq!(result, Err(Error::Kernel(KernelCallError::Kernel(KernelStatus::OperationDenied)))),
            _ => assert_eq!(result, Err(Error::Input)),
        }
        assert_eq!(retained.get(), if matches!(case, "valid" | "descriptor-close-refused") { Some(started) } else { None });
        assert_eq!(o.ordinary_creator_key(operation), Ok(Some(91)));
        assert_eq!(o.ordinary_inputs(operation).unwrap().1, header);
        assert_eq!(o.ordinary_unmoved_source(operation), Ok(None));
    }
}

#[test]
fn ordinary_namespace_factory_cursor_keeps_exact_unknown_call_and_sources() {
    extern crate std;
    use crate::assembler_ordinary::{
        create_namespace_for_started_with, NamespaceFactoryPhase, StartedOrdinary, Error,
    };
    use shared::namespace::{FactoryRequest, FACTORY_DESCRIPTOR_BYTES};

    for case in ["known", "snapshot-unknown", "create-unknown", "close-unknown"] {
        let mut owner = owner();
        let reference = publish(&mut owner, candidate(19), None, false);
        let authority = RawHandle::new(77, 1, HandleType::LaunchAuthority).unwrap();
        owner.bind_authority(reference, authority).unwrap();
        let operation = owner.begin_launch(reference, &[], AbsoluteDeadline::new(100000, 1)).unwrap();
        owner.bind_system_held_end(operation, AbsoluteDeadline::new(200000, 1)).unwrap();
        let plan = owner.launch_initial_plan(operation).unwrap();
        let process_self = RawHandle::new(0, 1, HandleType::Process).unwrap();
        let permit = RawHandle::new(9, 6, HandleType::StartPermit).unwrap();
        let provider = RawHandle::new(
            shared::system_boot::ASSEMBLER_NAMESPACE_PROVIDER_SLOT,
            shared::system_boot::BOOT_INITIAL_HANDLE_GENERATION,
            HandleType::Endpoint,
        ).unwrap();
        let namespace = RawHandle::new(10, 6, HandleType::Namespace).unwrap();
        let descriptor = RawHandle::new(21, 2, HandleType::Buffer).unwrap();
        let mut started = StartedOrdinary {
            provider_client_selectors: [RawHandle::INVALID; shared::namespace::MAX_INITIAL_EXTRAS],
            process: RawHandle::new(8, 5, HandleType::Process).unwrap(),
            permit,
            operation,
            plan,
            rpc_end:plan.deadline(),
            checked_target: Some(owner.launch_checked_target(operation).unwrap()),
            initial_handles: [RawHandle::INVALID; shared::namespace::MAX_INITIAL_EXTRAS],
            namespace_provider: provider,
            namespace: None,
            factory_descriptor: None,
            factory_phase: NamespaceFactoryPhase::Snapshot,
            frozen_call: None,
            frozen_success: None,
        };
        let mut backing = std::vec![0u8; 8191];
        let offset = (4096 - backing.as_ptr() as usize % 4096) % 4096;
        let page = unsafe { backing.as_mut_ptr().add(offset) };
        let unknown = KernelCallError::UnknownKernelStatus(0xfffe);
        let mut calls = std::vec::Vec::new();
        let result = unsafe {
            create_namespace_for_started_with(&mut started, process_self, page, &mut |call| {
                calls.push(call);
                let DecodedKernelRequest::CapInvoke(cap) = decode_request(call.call() as u64, call.words()).unwrap() else {
                    panic!("unexpected factory request in {case}");
                };
                if cap.target == process_self {
                    assert_eq!(cap.control.operation(), PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER);
                    assert_eq!(cap.inline_words, [page as u64, FACTORY_DESCRIPTOR_BYTES as u64]);
                    assert_eq!(cap.deadline, plan.deadline());
                    let bytes = core::slice::from_raw_parts(page, FACTORY_DESCRIPTOR_BYTES);
                    let request = FactoryRequest::decode_descriptor(bytes).unwrap();
                    assert_eq!(request.provider(), provider);
                    assert_eq!(request.selector(), operation);
                    assert_eq!(request.plan(), plan);
                    assert_eq!(request.checked_target(), Some(owner.launch_checked_target(operation).unwrap()));
                    if case == "snapshot-unknown" { return Err(unknown); }
                    Ok(KernelCallSuccess { words: [descriptor.raw(), FACTORY_DESCRIPTOR_BYTES as u64, 0] })
                } else if cap.target == permit {
                    assert_eq!(cap.control.operation(), shared::namespace::START_PERMIT_CREATE_NAMESPACE);
                    assert_eq!(cap.descriptor, descriptor);
                    assert_eq!(cap.deadline, plan.deadline());
                    assert_eq!(cap.control.attachment_count(), 0);
                    if case == "create-unknown" { return Err(unknown); }
                    Ok(KernelCallSuccess { words: [namespace.raw(), 0, 0] })
                } else {
                    assert_eq!(cap.target, descriptor);
                    assert_eq!(cap.control.operation(), META_OPERATION_CLOSE);
                    if case == "close-unknown" { return Err(unknown); }
                    Ok(KernelCallSuccess { words: [0; 3] })
                }
            })
        };
        if case == "known" {
            assert_eq!(result, Ok(namespace));
            assert_eq!(started.namespace, Some(namespace));
            assert_eq!(started.factory_descriptor, None);
            assert_eq!(started.factory_phase, NamespaceFactoryPhase::Ready);
            assert_eq!(started.frozen_call, None);
        } else {
            assert_eq!(result, Err(Error::Kernel(unknown)));
            let frozen = *calls.last().unwrap();
            assert_eq!(started.frozen_call, Some(frozen));
            assert_eq!(started.factory_phase, NamespaceFactoryPhase::Frozen);
            assert_eq!(started.permit, permit);
            assert_eq!(started.namespace_provider, provider);
            assert_eq!(started.namespace, if case == "close-unknown" { Some(namespace) } else { None });
            assert_eq!(started.factory_descriptor.is_some(), case != "snapshot-unknown");
            let page_at_freeze = unsafe { core::slice::from_raw_parts(page, FACTORY_DESCRIPTOR_BYTES) }.to_vec();
            assert_eq!(owner.ordinary_inputs(operation).unwrap().1.caller_local_la, authority);
            assert_eq!(FactoryRequest::decode_descriptor(
                unsafe { core::slice::from_raw_parts(page, FACTORY_DESCRIPTOR_BYTES) }
            ).unwrap().plan(), plan, "the frozen factory request page remains stable");
            let call_count = calls.len();
            let retry = unsafe {
                create_namespace_for_started_with(&mut started, process_self, page, &mut |_| {
                    panic!("frozen factory cursor must not dispatch again")
                })
            };
            assert_eq!(retry, Err(Error::Pending));
            assert_eq!(calls.len(), call_count);
            assert_eq!(unsafe { core::slice::from_raw_parts(page, FACTORY_DESCRIPTOR_BYTES) }, page_at_freeze.as_slice());
        }
    }
}

#[test]
fn ordinary_consumer_recovers_only_known_idle_frames_and_keeps_unknown_move_custody() {
    extern crate std;
    use runtime_native::{
        heap::{NativeHeap, Owner, Page, PAGE},
        memory::{AnonymousMemory, Progress},
        trap::{KernelCallError, KernelCallSuccess, TrapCall},
    };
    use shared::memory_service::{
        MmOrdinaryState as State, MmSystemMemoryProviderStatus as Status, MM_ORDINARY_HEADER_BYTES,
    };
    use std::collections::BTreeMap;
    // Only kernel trap/result mechanics are fixture. Owner, NativeHeap, AnonymousMemory,
    // descriptor encoder, reply decoder, consumer and local cleanup are original methods.
    for mode in 0..18 {
        let mut o = owner();
        let r = publish(&mut o, candidate(19), None, false);
        let authority = RawHandle::new(77, 1, HandleType::LaunchAuthority).unwrap();
        o.bind_authority(r, authority).unwrap();
        let operation = o.begin_launch(r, &[], AbsoluteDeadline::new(100000, 1)).unwrap();
        let source = RawHandle::new(901, 1, HandleType::Source).unwrap();
        let mut source_index = 0;
        while o.launch_source(operation, source_index).unwrap().is_some() {
            o.retain_source(
                operation,
                source_index,
                RawHandle::new(901 + source_index as u32, 1, HandleType::Source).unwrap(),
            )
            .unwrap();
            source_index += 1;
        }
        let (assembly, header) = o.ordinary_inputs(operation).unwrap();
        let mut package = std::vec![0; header.package_bytes as usize];
        assert_eq!(
            crate::mm_ordinary_input::copy_package_input_range(assembly, 0, &mut package).unwrap(),
            package.len()
        );
        let expected = [
            assembly.catalog().to_vec(),
            assembly.record().to_vec(),
            assembly.source().to_vec(),
            package,
            o.launch_startup_data(operation).unwrap().to_vec(),
        ];
        let expected_header = header.encode().unwrap();
        let mut received = [0usize; 5];
        let h = |kind| RawHandle::new(kind as u32, 1, kind).unwrap();
        let mut backing = std::vec![0u8;2*PAGE+65535];
        let offset = (65536 - backing.as_ptr() as usize % 65536) % 65536;
        let base = unsafe { backing.as_mut_ptr().add(offset) } as u64;
        let mut window_backing = std::vec![0u8;8192+4095];
        let offset = (4096 - window_backing.as_ptr() as usize % 4096) % 4096;
        let window = unsafe { window_backing.as_mut_ptr().add(offset) };
        let mut pages = [Page::EMPTY; 2];
        let client = AnonymousMemory::new(
            h(HandleType::Process),
            h(HandleType::Clock),
            h(HandleType::Endpoint),
            1,
            100,
            10,
        )
        .unwrap();
        let mut heap = unsafe {
            NativeHeap::new(
                client,
                &mut pages,
                Owner {
                    thread: 7,
                    epoch: 3,
                },
                0x9911,
            )
        }
        .unwrap();
        let mut buffers = BTreeMap::<u64, std::vec::Vec<u8>>::new();
        let mut next = 100;
        let mut header_handle = None;
        let mut live = None;
        let mut starts = std::vec::Vec::<(u32, u64)>::new();
        let mut closes = std::vec::Vec::new();
        let mut invoke_closes = 0;
        let mut queries = 0;
        let mut cancels = 0;
        let mut last_request_id = 0;
        let mut record_attempts = 0;
        let mut refused_attempts = 0;
        let mut record_retries = 0;
        let mut yield_attempts = 0;
        let mut yield_refusals = 0;
        let mut refused_descriptor: Option<RawHandle> = None;
        let mut refused_record: Option<([u64; 2], std::vec::Vec<u8>, std::vec::Vec<u8>)> = None;
        let mut backpressure_events = std::vec::Vec::new();
        let mut finalize_cleanup_events = std::vec::Vec::new();
        let mut execute = |call: TrapCall| -> Result<KernelCallSuccess, KernelCallError> {
            let ok = |words| Ok(KernelCallSuccess { words });
            match decode_request(call.call() as u64, call.words()).unwrap() {
                DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
                    assert!([11, 12, 13, 14].contains(&mode));
                    if [13, 14].contains(&mode) && yield_refusals > 0 {
                        assert_eq!(backpressure_events.last(), Some(&"yield-would-block"));
                    } else {
                        assert_eq!(backpressure_events.last(), Some(&"descriptor-close"));
                    }
                    assert!(live.is_none(), "refused Start created no Invocation");
                    assert!(!buffers.contains_key(&refused_descriptor.unwrap().raw()));
                    yield_attempts += 1;
                    if mode == 14 || mode == 13 && yield_attempts == 1 {
                        yield_refusals += 1;
                        backpressure_events.push("yield-would-block");
                        return Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
                    }
                    backpressure_events.push("yield");
                    ok([0; 3])
                }
                DecodedKernelRequest::WaitControl(_) => ok([0, 17, 0]),
                DecodedKernelRequest::CapInvoke(c) => {
                    let op = c.control.operation();
                    match c.target.decode().unwrap().kind {
                        HandleType::Clock => {
                            assert_ne!(backpressure_events.last(), Some(&"yield-would-block"),
                                "blocked Yield must not advance to Clock");
                            if backpressure_events.last() == Some(&"yield") {
                                assert!(live.is_none());
                                backpressure_events.push("clock");
                            }
                            ok([
                                if mode == 5 && starts.contains(&(14, 1)) {
                                    100001
                                } else {
                                    1000
                                },
                                1,
                                0,
                            ])
                        }
                        HandleType::Process => {
                            assert_ne!(backpressure_events.last(), Some(&"yield-would-block"),
                                "blocked Yield must not allocate another snapshot");
                            assert_eq!(op, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER);
                            let bytes = unsafe {
                                core::slice::from_raw_parts(
                                    c.inline_words[0] as *const u8,
                                    c.inline_words[1] as usize,
                                )
                            }
                            .to_vec();
                            next += 1;
                            let handle = RawHandle::new(next, 1, HandleType::Buffer).unwrap();
                            if bytes.len() == MM_ORDINARY_HEADER_BYTES {
                                assert!(header_handle.is_none());
                                header_handle = Some(handle.raw());
                            }
                            let len = bytes.len();
                            buffers.insert(handle.raw(), bytes);
                            ok([handle.raw(), len as u64, 0])
                        }
                        HandleType::Endpoint => {
                            assert_ne!(backpressure_events.last(), Some(&"yield-would-block"),
                                "blocked Yield must not issue another Start");
                            assert!(live.is_none());
                            if mode >= 15 && op.0 == 16 {
                                assert_eq!(c.inline_words[1], operation, "held Cancel keeps the original launch");
                                assert!(!buffers.contains_key(&header_handle.unwrap()));
                                let previous = if cancels == 0 {
                                    "header-close"
                                } else {
                                    "cancel-invocation-close"
                                };
                                assert_eq!(finalize_cleanup_events.last(), Some(&previous));
                                finalize_cleanup_events.push("cancel-start");
                            }
                            let phase = if op.0 == 14 {
                                let b = &buffers[&c.descriptor.raw()];
                                let phase = u64::from_le_bytes(b[32..40].try_into().unwrap());
                                let offset =
                                    u64::from_le_bytes(b[40..48].try_into().unwrap()) as usize;
                                let length =
                                    u64::from_le_bytes(b[48..56].try_into().unwrap()) as usize;
                                let control =
                                    HandleAttachment::from_le_bytes(b[56..96].try_into().unwrap());
                                assert_eq!(buffers[&control.handle.raw()], expected_header);
                                assert_eq!(control.transfer_mode, TransferMode::Borrow as u8);
                                assert_eq!(control.rights, BUFFER_RIGHT_READ);
                                assert_eq!(control.operation_budget_ceiling, 0);
                                assert_eq!(c.inline_words[1], operation);
                                assert_eq!(c.deadline.clock_epoch, 1);
                                assert!(c.deadline.ticks <= header.outer_end.ticks);
                                if (2..=5).contains(&phase) || phase == 8 {
                                    let bulk = HandleAttachment::from_le_bytes(
                                        b[96..136].try_into().unwrap(),
                                    );
                                    assert_eq!(
                                        bulk.handle,
                                        RawHandle::new(800, 1, HandleType::Buffer).unwrap()
                                    );
                                    assert_eq!(bulk.transfer_mode, TransferMode::Borrow as u8);
                                    assert_eq!(bulk.rights, BUFFER_RIGHT_READ);
                                    assert_eq!(bulk.operation_budget_ceiling, 1);
                                    let index = if phase == 8 { 4 } else { phase as usize - 2 };
                                    assert_eq!(offset, received[index]);
                                    assert_eq!(
                                        unsafe { core::slice::from_raw_parts(window, length) },
                                        &expected[index][offset..offset + length]
                                    );
                                    if [11, 12, 13, 14].contains(&mode) && phase == 3 {
                                        record_attempts += 1;
                                        let payload = unsafe {
                                            core::slice::from_raw_parts(window, length)
                                        }.to_vec();
                                        if record_retries == 0 {
                                            if let Some((inline, descriptor, bytes)) = &refused_record {
                                                assert_eq!(&c.inline_words, inline);
                                                assert_eq!(b, descriptor);
                                                assert_eq!(&payload, bytes);
                                                assert_eq!(backpressure_events.last(), Some(&"clock"));
                                            }
                                        }
                                        if refused_attempts == 0 || mode == 12 {
                                            assert!(c.inline_words[0] > last_request_id);
                                            if refused_record.is_none() {
                                                refused_record = Some((c.inline_words, b.clone(), payload));
                                            }
                                            refused_descriptor = Some(c.descriptor);
                                            refused_attempts += 1;
                                            backpressure_events.push("refused");
                                            // Refusal precedes all acceptance-side state: no ID,
                                            // bytes, successful Start or live Invocation advance.
                                            return Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
                                        }
                                        if record_retries == 0 {
                                            record_retries += 1;
                                            backpressure_events.push("retry");
                                        }
                                    }
                                    received[index] += length;
                                } else if phase == 6 {
                                    let moved = HandleAttachment::from_le_bytes(
                                        b[96..136].try_into().unwrap(),
                                    );
                                    assert_eq!(moved.transfer_mode, TransferMode::Move as u8);
                                    assert_eq!(
                                        moved.handle,
                                        RawHandle::new(901 + offset as u32, 1, HandleType::Source)
                                            .unwrap()
                                    );
                                    assert_eq!(moved.rights, 0);
                                    assert_eq!(moved.deadline_ticks, 0);
                                }
                                phase
                            } else {
                                0
                            };
                            assert!(c.inline_words[0] > last_request_id);
                            last_request_id = c.inline_words[0];
                            starts.push((op.0, phase));
                            live = Some((op.0, phase));
                            ok([h(HandleType::Invocation).raw(), 0, 0])
                        }
                        HandleType::Buffer => {
                            assert_eq!(op, META_OPERATION_CLOSE);
                            if mode >= 15 && Some(c.target.raw()) == header_handle {
                                assert_eq!(finalize_cleanup_events.last(), Some(&"finalize-invocation-close"));
                                assert!(live.is_none());
                                finalize_cleanup_events.push("header-close");
                            }
                            if backpressure_events.last() == Some(&"refused") {
                                assert_eq!(Some(c.target), refused_descriptor);
                                assert!(live.is_none());
                                backpressure_events.push("descriptor-close");
                            }
                            assert!(buffers.remove(&c.target.raw()).is_some());
                            closes.push(c.target);
                            ok([0; 3])
                        }
                        HandleType::Source | HandleType::LaunchAuthority => {
                            assert_eq!(op, META_OPERATION_CLOSE);
                            if mode >= 15 {
                                assert_eq!(c.target, authority, "every Source was already moved");
                                assert_eq!(finalize_cleanup_events.last(), Some(&"cancel-invocation-close"));
                                finalize_cleanup_events.push("la-close");
                            }
                            closes.push(c.target);
                            ok([0; 3])
                        }
                        HandleType::Invocation if op == META_OPERATION_CLOSE => {
                            let closed = live.take();
                            assert!(closed.is_some());
                            if mode >= 15 {
                                match closed.unwrap() {
                                    (14, 7) => finalize_cleanup_events.push("finalize-invocation-close"),
                                    (16, 0) => finalize_cleanup_events.push("cancel-invocation-close"),
                                    _ => {}
                                }
                            }
                            invoke_closes += 1;
                            ok([0; 3])
                        }
                        HandleType::Invocation => {
                            assert_eq!(op, INVOCATION_OPERATION_TAKE_RESULT);
                            let (operation, phase) = live.unwrap();
                            let mut e = InvocationResultEnvelope {
                                transport_status: KernelStatus::Success,
                                provider_status: Status::Success as u32,
                                delivery_status: KernelStatus::Success,
                                result_attachment_count: 0,
                                delivered_attachment_count: 0,
                                inline_words: [0; 2],
                                attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
                            };
                            match operation {
                                5 => {
                                    e.inline_words =
                                        [VirtualLayoutReservationId::new(2, 3).unwrap().raw(), base]
                                }
                                4 => {
                                    e.inline_words = [window as u64, 8192];
                                    e.result_attachment_count = 1;
                                    e.delivered_attachment_count = 1;
                                    e.attachments[0] =
                                        RawHandle::new(800, 1, HandleType::Buffer).unwrap();
                                }
                                14 if phase == 1 => match mode {
                                    0 | 6 | 7 => e.provider_status = Status::InvalidRequest as u32,
                                    1 => e.inline_words = [0, State::Closing as u64],
                                    2 => e.transport_status = KernelStatus::AuditUnavailable,
                                    4 => e.provider_status = Status::WrongPhase as u32,
                                    _ => e.inline_words = [91, State::Receiving as u64],
                                },
                                14 if phase == 2 && mode < 8 => {
                                    e.provider_status = Status::InvalidRequest as u32
                                }
                                14 if phase == 6 && mode == 8 => {
                                    e.transport_status = KernelStatus::Cancelled
                                }
                                14 if phase == 6 && mode == 10 => {
                                    e.provider_status = Status::InvalidRequest as u32
                                }
                                14 if phase == 7 => {
                                    e.inline_words = [91, match mode {
                                        15 => State::Closing,
                                        16 => State::Settled,
                                        17 => State::NoCreator,
                                        _ => State::Building,
                                    } as u64];
                                    if mode >= 15 {
                                        finalize_cleanup_events.push("finalize-reply");
                                    }
                                }
                                14 => e.inline_words = [91, State::Receiving as u64],
                                15 => {
                                    queries += 1;
                                    if mode == 6 || mode == 7 && queries == 1 {
                                        e.provider_status = Status::WrongPhase as u32;
                                    } else {
                                        e.inline_words = [91, State::Receiving as u64];
                                    }
                                }
                                16 => {
                                    cancels += 1;
                                    if mode >= 15 {
                                        finalize_cleanup_events.push("cancel-reply");
                                    }
                                    e.inline_words = [
                                        91,
                                        if [9, 11, 13, 15].contains(&mode) {
                                            if cancels == 1 {
                                                State::Closing
                                            } else {
                                                State::Settled
                                            }
                                        } else if mode == 16 {
                                            State::Settled
                                        } else {
                                            State::NoCreator
                                        } as u64,
                                    ];
                                }
                                _ => panic!("unexpected operation {operation}/{phase}"),
                            }
                            let out = unsafe {
                                core::slice::from_raw_parts_mut(
                                    c.inline_words[0] as *mut u8,
                                    c.inline_words[1] as usize,
                                )
                            };
                            let bytes = e.encode(out).unwrap();
                            ok([bytes as u64, 0, 0])
                        }
                        _ => panic!("unexpected handle"),
                    }
                }
                _ => panic!("unexpected trap"),
            }
        };
        for _ in 0..100 {
            if matches!(
                unsafe { heap.poll_with(&mut execute) }.unwrap(),
                Progress::Completed { .. }
            ) {
                break;
            }
        }
        let mut ordinary_buffer = None;
        let result = unsafe {
            crate::assembler_ordinary::deliver_and_cancel_with(
                &mut o,
                operation,
                &mut heap,
                h(HandleType::Process),
                window,
                window.add(8192),
                &mut ordinary_buffer,
                &mut execute,
            )
        };
        let local_cleanup = if let Ok(terminal) = result.as_ref() {
            if mode >= 15 {
                assert_eq!(terminal.creator_key, 91);
                assert_eq!(o.ordinary_creator_key(operation), Ok(Some(91)));
            }
            unsafe {
                crate::assembler_ordinary::close_local_custody_with(
                    &mut o,
                    operation,
                    *terminal,
                    &mut execute,
                )
            }
            .unwrap();
            true
        } else {
            false
        };
        drop(execute);
        assert!(ordinary_buffer.is_some(), "profile window remains local for later launches");
        if [0, 3, 4, 5, 7, 9, 10, 11, 13, 15, 16, 17].contains(&mode) {
            assert!(result.is_ok(), "mode {mode}: {result:?}");
            assert!(!buffers.contains_key(&header_handle.unwrap()));
            assert!(!heap.query_is_active());
            assert!(heap.pending_request().is_none());
            assert_eq!(
                closes.contains(&source),
                mode < 9,
                "delivered Move is not a sender Source Close"
            );
            assert!(closes.contains(&authority));
            assert!(local_cleanup);
            assert_eq!(
                starts
                    .iter()
                    .filter(|(op, phase)| *op == 14 && *phase == 1)
                    .count(),
                1
            );
            assert_eq!(starts.last(), Some(&(16, 0)));
            if [0, 4, 7].contains(&mode) {
                assert_eq!(queries, if mode == 7 { 2 } else { 1 });
            }
            if mode == 5 {
                assert!(!starts.contains(&(14, 2)), "expired Chunk must never Start");
            }
            if [9, 11, 13, 15, 16, 17].contains(&mode) {
                assert_eq!(received, expected.each_ref().map(|bytes| bytes.len()));
                assert!(starts.contains(&(14, 7)));
                assert_eq!(
                    starts
                        .iter()
                        .filter(|(op, phase)| *op == 14 && *phase == 6)
                        .count(),
                    source_index
                );
                assert_eq!(cancels, if [16, 17].contains(&mode) { 1 } else { 2 });
                assert_eq!(result.as_ref().unwrap().state,
                    if mode == 17 { State::NoCreator } else { State::Settled });
            }
            if mode >= 15 {
                assert!((1..=8).all(|phase| starts.contains(&(14, phase))));
                assert_eq!(queries, 0, "known Finalize keeps the original Header key");
                assert!(live.is_none());
                assert_eq!(invoke_closes, starts.len());
                assert!(closes.iter().all(|handle| handle.decode().unwrap().kind != HandleType::Source));
                let mut expected_cleanup = std::vec![
                    "finalize-reply", "finalize-invocation-close", "header-close",
                    "cancel-start", "cancel-reply", "cancel-invocation-close",
                ];
                if mode == 15 {
                    expected_cleanup.extend(["cancel-start", "cancel-reply", "cancel-invocation-close"]);
                }
                expected_cleanup.push("la-close");
                assert_eq!(finalize_cleanup_events, expected_cleanup, "mode {mode}");
            }
            if mode == 11 {
                assert_eq!((refused_attempts, record_retries), (1, 1));
                assert_eq!(backpressure_events,
                    ["refused", "descriptor-close", "yield", "clock", "retry"]);
                assert_eq!(record_attempts,
                    starts.iter().filter(|(op, phase)| *op == 14 && *phase == 3).count() + 1);
                assert!((1..=8).all(|phase| starts.contains(&(14, phase))));
                assert_eq!(queries, 0, "known Header key needs no artificial Query");
                assert!(live.is_none());
                assert_eq!(invoke_closes, starts.len());
            }
            if mode == 13 {
                assert_eq!((refused_attempts, record_retries), (1, 1));
                assert_eq!((yield_attempts, yield_refusals), (2, 1));
                assert_eq!(backpressure_events,
                    ["refused", "descriptor-close", "yield-would-block", "yield", "clock", "retry"]);
                assert_eq!(record_attempts,
                    starts.iter().filter(|(op, phase)| *op == 14 && *phase == 3).count() + 1);
                assert!((1..=8).all(|phase| starts.contains(&(14, phase))));
                assert_eq!(queries, 0);
                assert!(live.is_none());
                assert_eq!(invoke_closes, starts.len());
            }
            if mode == 10 {
                assert_eq!(
                    starts
                        .iter()
                        .filter(|(op, phase)| *op == 14 && *phase == 6)
                        .count(),
                    1
                );
                assert!(!starts.contains(&(14, 7)));
            }
        } else if mode == 12 || mode == 14 {
            assert_eq!(result, Err(crate::assembler_ordinary::Error::Pending));
            if mode == 12 {
                assert!(refused_attempts > 1 && refused_attempts <= crate::bootstrap_heap::HEAP_PROGRESS_LIMIT);
            } else {
                assert_eq!(refused_attempts, 1);
                assert!(yield_refusals > 1 && yield_refusals <= crate::bootstrap_heap::HEAP_PROGRESS_LIMIT);
                assert_eq!(yield_attempts, yield_refusals);
                assert_eq!(&backpressure_events[..2], &["refused", "descriptor-close"]);
                assert!(backpressure_events[2..].iter().all(|event| *event == "yield-would-block"));
            }
            assert_eq!(record_attempts, refused_attempts);
            assert_eq!(record_retries, 0);
            assert_eq!(received[1], 0, "no refused Record bytes were accepted");
            assert!(!starts.iter().any(|(op, phase)| *op == 14 && *phase >= 3));
            assert_eq!((queries, cancels), (0, 0));
            assert!(live.is_none());
            assert_eq!(invoke_closes, starts.len());
            assert!(buffers.contains_key(&header_handle.unwrap()));
            assert!(heap.query_is_active());
            let Some(shared::memory_service::MmSystemMemoryRequest::Ordinary(
                shared::memory_service::MmOrdinaryRequest::Begin { request, launch, phase, .. }
            )) = heap.pending_request() else { panic!("retain the same refused Record request") };
            let (inline, _, _) = refused_record.as_ref().unwrap();
            assert_eq!([request.raw(), launch], *inline);
            assert_eq!(phase, shared::memory_service::MmOrdinaryPhase::RecordChunk);
            assert!(last_request_id < request.raw());
            assert!(!local_cleanup);
            assert!(!closes.contains(&source));
            assert!(!closes.contains(&authority));
            assert_eq!(o.ordinary_unmoved_source(operation), Ok(Some((0, source))));
        } else if mode == 6 {
            assert_eq!(result, Err(crate::assembler_ordinary::Error::Pending));
            assert_eq!(queries, crate::bootstrap_heap::HEAP_PROGRESS_LIMIT);
            assert!(!starts.iter().any(|(op, _)| *op == 16));
            assert!(!buffers.contains_key(&header_handle.unwrap()));
            assert!(!heap.query_is_active());
            assert!(heap.pending_request().is_none());
            assert!(!local_cleanup);
            assert!(!closes.contains(&source));
            assert!(!closes.contains(&authority));
            assert_eq!(o.ordinary_creator_key(operation), Ok(None));
        } else {
            assert!(matches!(
                result,
                Err(crate::assembler_ordinary::Error::Heap(_))
            ));
            assert!(buffers.contains_key(&header_handle.unwrap()));
            assert!(heap.query_is_active());
            assert!(heap.pending_request().is_some());
            assert!(!local_cleanup);
            assert_eq!(queries, 0);
            assert!(!closes.contains(&source));
            assert!(!closes.contains(&authority));
            if mode == 8 {
                assert_eq!(
                    starts
                        .iter()
                        .filter(|(op, phase)| *op == 14 && *phase == 6)
                        .count(),
                    1
                );
                assert_eq!(
                    result,
                    Err(crate::assembler_ordinary::Error::Heap(
                        runtime_native::heap::Error::Memory(
                            runtime_native::memory::Error::Poisoned
                        )
                    ))
                );
                assert!(
                    live.is_none(),
                    "unknown Move transport must be actually closed"
                );
                assert_eq!(o.ordinary_unmoved_source(operation), Ok(Some((0, source))));
                assert_eq!(invoke_closes, starts.len());
            }
        }
    }
}
