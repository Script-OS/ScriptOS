// Genuine dynamic Namespace Read transport tests live in this child module so they can reuse
// the frozen PM test fixture's real publication, factory, and StartCommit helpers.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum NamespaceLifecycleCase {
    Normal,
    CapacityFailure,
    ExitWithNamespaceOwned,
}

#[test]
fn actual_dynamic_namespace_read_uses_real_factory_provider_and_invocation_lifecycle() {
    run_actual_dynamic_namespace_read(NamespaceLifecycleCase::Normal);
}

#[test]
fn actual_dynamic_namespace_read_commits_real_audit_capacity_failure() {
    run_actual_dynamic_namespace_read(NamespaceLifecycleCase::CapacityFailure);
}

#[test]
fn actual_dynamic_namespace_exit_releases_owned_namespace_reference() {
    run_actual_dynamic_namespace_read(NamespaceLifecycleCase::ExitWithNamespaceOwned);
}

fn run_actual_dynamic_namespace_read(case: NamespaceLifecycleCase) {
    use crate::ipc_core::{BoundedReceiveCommitOutcome, InvokeStartResult};
    use crate::lifecycle::CurrentUserAccess;
    use crate::production_runtime::{
        FormalOrdinaryWaitCommit, PreparedFormalActiveProviderReceive,
        PreparedFormalActiveProviderReply, PreparedFormalOrdinaryInvocationTakeResult,
        PreparedFormalOrdinaryInvokeStart,
    };
    use shared::kernel_abi::{
        CapInvokeControl, CapInvokeRequest, InvocationResultEnvelope,
        InvokeMode, RawHandle, WaitArguments, WaitControlRequest,
        WaitControlWord, WaitOperation, ENDPOINT_OPERATION_RECEIVE,
        INVOCATION_OPERATION_TAKE_RESULT, INVOCATION_TERMINAL,
        RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES,
    };

    let (storage, starts) = ready_with_semantic_adapter(true);
    unsafe {
        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
        let life = FormalRuntime::lifecycle_ptr(runtime);
        let assembler = starts[8].process;
        let issuer = (&*life).process_handle_table(assembler).unwrap()
            .resolve(shared::system_boot::m1_system_assembler_launch_issuer_handle(),
                HandleType::LaunchAuthority, Rights::NONE).unwrap().object;
        let (prepared_child, _authority, backings) =
            crate::lifecycle::prepare_runtime_ordinary_staged_child_for_test(runtime, starts[8], issuer);
        let process = (&*life).process_handle_table(assembler).unwrap()
            .resolve(prepared_child.process, HandleType::Process, Rights::NONE).unwrap().object;

        // Preserve the real Assembler wait token so the test can schedule the original provider
        // after the dynamic caller has published a request. This is Host scheduling only.
        let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
        let (pm_source, pm_wait) = reserved_cleanup_park(runtime, publication, &pm, 1_003);
        let assembler_exec = resume_genuine_runtime_thread(runtime, publication, starts[8]);
        let provider_handle = RawHandle::new(shared::system_boot::ASSEMBLER_NAMESPACE_PROVIDER_SLOT,
            shared::system_boot::BOOT_INITIAL_HANDLE_GENERATION, HandleType::Endpoint).unwrap();
        let provider_object = (&*life).process_handle_table(assembler).unwrap()
            .resolve(provider_handle, HandleType::Endpoint, Rights::NONE).unwrap().object;
        let provider_endpoints = &*FormalRuntime::endpoints_ptr(runtime);
        let provider_references_before = provider_endpoints
            .endpoint_reference_count_for_test(provider_object).unwrap();
        let provider_revocation_before = provider_endpoints.current_revocation(provider_object).unwrap();
        let plan = shared::namespace::CoreInitialPlan::new(
            shared::startup_abi::EntryContractId::new([0xc3; 16]).unwrap(), 0, 1,
            AbsoluteDeadline::new(1_800, 9)).unwrap();
        let factory = shared::namespace::FactoryRequest::new(
            RawHandle::new(shared::system_boot::ASSEMBLER_NAMESPACE_PROVIDER_SLOT,
                shared::system_boot::BOOT_INITIAL_HANDLE_GENERATION, HandleType::Endpoint).unwrap(),
            501, plan).unwrap().encode_descriptor();
        let objects = &mut *FormalRuntime::objects_ptr(runtime);
        let factory_object = objects.mint_buffer(&factory).unwrap();
        let factory_grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ,
            Deadline::new(1_800, 9), 0, 0), objects.current_revocation(factory_object).unwrap());
        let factory_descriptor = (&mut *life).process_handle_table_mut(assembler).unwrap()
            .issue(factory_object, factory_grant).unwrap();
        let factory_request = CapInvokeRequest {
            target: prepared_child.permit,
            control: CapInvokeControl::new(shared::namespace::START_PERMIT_CREATE_NAMESPACE,
                InvokeMode::Blocking, 0, 0).unwrap(),
            deadline: plan.deadline(), inline_words: [0; 2], descriptor: factory_descriptor,
        };
        let first_birth = FormalRuntime::dispatch_formal_namespace_birth_with_clock(
            runtime, &assembler_exec, factory_request, || Ok(observed_now(runtime, 1_003))).unwrap();
        let after_birth = (&*life).process_handle_table(assembler).unwrap().snapshot_id();
        assert_eq!(FormalRuntime::dispatch_formal_namespace_birth_with_clock(
            runtime, &assembler_exec, factory_request, || Ok(observed_now(runtime, 1_003))).unwrap().words,
            first_birth.words);
        assert_eq!((&*life).process_handle_table(assembler).unwrap().snapshot_id(), after_birth);
        (&mut *life).process_handle_table_mut(assembler).unwrap()
            .close(factory_descriptor, &mut *FormalRuntime::objects_ptr(runtime)).unwrap();
        // The original PM helper replays that same weak memo before moving the exact pair.
        // Normal closure or D90 teardown must retire it, proving replay added no owner ref.
        let (invocation_raw, permit_object, endpoint) =
            publish_to_pm_reserved(runtime, starts, prepared_child.permit);
        let _publication_invocation = (&*life).process_handle_table(assembler).unwrap()
            .resolve(invocation_raw, HandleType::Invocation, Rights::NONE).unwrap().object;
        let (assembler_source, assembler_wait) =
            reserved_cleanup_park(runtime, publication, &assembler_exec, 1_004);
        let pm = observation_resume_parked_pm(runtime, publication, pm_source, pm_wait, &pm);
        let permit = receive_reserved_to_pm(runtime, starts, permit_object, endpoint);
        let birth = (&*life).ordinary_namespace_birth(permit_object).unwrap().unwrap();
        let inner_endpoint = (&*FormalRuntime::endpoints_ptr(runtime))
            .namespace_endpoint(birth.namespace).unwrap();
        assert_eq!(inner_endpoint, provider_object);
        assert_eq!((&*FormalRuntime::endpoints_ptr(runtime))
            .endpoint_reference_count_for_test(inner_endpoint),
            Ok(provider_references_before + 1));
        let (_namespace_in_pm, _) = (&*life).process_handle_table(pm.process()).unwrap()
            .unique_occupied_handle_for_object(birth.namespace).unwrap().unwrap();
        assert_eq!(birth.plan.namespace_slot(), 1);

        let acquired = observation_acquire(runtime, &pm, permit);
        stage_actual_initial_pair(runtime, &pm, permit);
        assert!(matches!(ordinary_commit_wire(runtime, &pm, permit, birth.plan.deadline(),
            || Ok(observed_now(runtime, 1_006))).unwrap(),
            runtime_native::trap::StartCommitResult::Started { .. }));
        let child_start = (&*life).start_fact(process).unwrap();
        let (namespace, namespace_capability) = (&*life).process_handle_table(process).unwrap()
            .unique_occupied_handle_for_object(birth.namespace).unwrap().unwrap();
        assert_eq!(namespace.decode().unwrap().slot, birth.plan.namespace_slot());
        assert_eq!(namespace, RawHandle::new(1,
            shared::system_boot::BOOT_INITIAL_HANDLE_GENERATION, HandleType::Namespace).unwrap());
        assert_eq!(namespace_capability.object, birth.namespace);

        // The exact actual dynamic System execution is the caller for Namespace operations.
        let (pm_source, pm_wait) = reserved_cleanup_park(runtime, publication, &pm, 1_007);
        let child = resume_genuine_runtime_thread(runtime, publication, child_start);
        assert_eq!(FormalRuntime::validate_formal_current_content_execution(runtime, &child), Ok(child_start));
        assert!(FormalRuntime::validate_formal_current_pm_trap(runtime).is_err());

        let describe_grant = CapInvokeRequest {
            target: namespace,
            control: CapInvokeControl::new(shared::namespace::DESCRIBE_GRANT,
                InvokeMode::Blocking, 0, 0).unwrap(),
            deadline: shared::kernel_abi::AbsoluteDeadline::new(0, 0),
            inline_words: [0; 2], descriptor: RawHandle::INVALID,
        };
        assert_eq!(FormalRuntime::dispatch_formal_namespace_metadata_with_clock(
            runtime, &child, describe_grant, || Ok(observed_now(runtime, 1_008))).unwrap().words,
            [KernelStatus::Success as u64, birth.plan.deadline().ticks,
                u64::from(birth.plan.deadline().clock_epoch), birth.plan.deadline().ticks]);

        let path = b"/app/program/app";
        let attempt_deadline = Deadline::new(birth.plan.deadline().ticks,
            birth.plan.deadline().clock_epoch);
        let objects = &mut *FormalRuntime::objects_ptr(runtime);
        let path_object = objects.mint_buffer(path).unwrap();
        let path_grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ,
            attempt_deadline, 1, 0), objects.current_revocation(path_object).unwrap());
        let path_handle = (&mut *life).live_handles(child.process()).unwrap()
            .issue(path_object, path_grant).unwrap();
        let descriptor_bytes = shared::namespace::ReadRequest::encode_descriptor(
            path_handle, namespace, path.len() as u64, birth.plan.deadline()).unwrap();
        let descriptor_object = objects.mint_buffer(&descriptor_bytes).unwrap();
        let descriptor_grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ,
            attempt_deadline, 1, 0), objects.current_revocation(descriptor_object).unwrap());
        let descriptor = (&mut *life).live_handles(child.process()).unwrap()
            .issue(descriptor_object, descriptor_grant).unwrap();
        let read_request = CapInvokeRequest {
            target: namespace,
            control: CapInvokeControl::new(shared::namespace::READ, InvokeMode::Start, 2, 2).unwrap(),
            deadline: birth.plan.deadline(),
            inline_words: [0, 64], descriptor,
        };
        if case == NamespaceLifecycleCase::CapacityFailure {
            let mut audit_failure = None;
            let mut observed_failure = None;
            for _ in 0..=shared::system_boot::AUDIT_SPOOL_RECORD_CAPACITY {
                let mut attempt = MaybeUninit::<PreparedFormalOrdinaryInvokeStart>::uninit();
                match FormalRuntime::preflight_formal_ordinary_invoke_start_with_clock_into(
                    runtime, &child, read_request, &mut audit_failure, attempt.as_mut_ptr(),
                    || Ok(observed_now(runtime, 1_009))) {
                    Ok(()) => {
                        assert!(audit_failure.is_none());
                        FormalRuntime::abort_formal_ordinary_invoke_start_in_place(
                            runtime, attempt.as_mut_ptr());
                    }
                    Err(KernelStatus::AuditUnavailable) => {
                        observed_failure = audit_failure;
                        assert!(observed_failure.is_some(),
                            "only an exhausted audit window is expected here");
                        break;
                    }
                    Err(status) => panic!("unexpected Namespace Start failure: {status:?}"),
                }
            }
            let failure = observed_failure.expect("capacity + 1 attempts must emit typed failure");
            assert_eq!(failure.capacity(), shared::system_boot::AUDIT_SPOOL_RECORD_CAPACITY);
            FormalRuntime::revalidate_formal_audit_capacity_failure(runtime, &child, &failure).unwrap();
            assert!(FormalRuntime::revalidate_formal_audit_capacity_failure(runtime, &pm, &failure).is_err(),
                "the saved PM execution is stale while the dynamic System child is current");

            let waits = &mut *FormalRuntime::waits_ptr(runtime);
            let ledger = &mut *FormalRuntime::boot_generation_ptr(runtime);
            let mut capacity = MaybeUninit::uninit();
            unsafe {
                ledger.preflight_audit_capacity_failure_with_wait_into(
                    failure, waits, capacity.as_mut_ptr()).unwrap();
            }
            let mut capacity = unsafe { capacity.assume_init() };
            ledger.revalidate_audit_capacity_failure_commit(&capacity, waits).unwrap();
            let committed = ledger.commit_audit_capacity_failure_in_place(&mut capacity, waits);
            let (health, wakes) = committed.into_parts();
            assert!(wakes.as_slice().is_empty());
            assert_eq!(health.unhealthy,
                Some(crate::boot_generation_ledger::BootGenerationFirstFailure::AuditCapacity(failure)));
            assert_eq!(ledger.phase(), crate::boot_generation_ledger::BootGenerationPhase::Unhealthy);
            let (current, terminal_only) =
                FormalRuntime::validate_formal_current_ordinary_system_trap(runtime).unwrap();
            assert_eq!(current.process(), child.process());
            assert!(terminal_only);
            assert!(FormalRuntime::validate_formal_current_content_execution(runtime, &child).is_err());
            return;
        }
        let mut audit_failure = None;
        let mut invoke = MaybeUninit::<PreparedFormalOrdinaryInvokeStart>::uninit();
        FormalRuntime::preflight_formal_ordinary_invoke_start_with_clock_into(
            runtime, &child, read_request, &mut audit_failure, invoke.as_mut_ptr(),
            || Ok(observed_now(runtime, 1_009))).unwrap();
        assert!(audit_failure.is_none());
        let mut invoke_result = MaybeUninit::<InvokeStartResult<PRODUCTION_THREAD_SLOTS>>::uninit();
        FormalRuntime::commit_formal_ordinary_invoke_start_in_place(
            runtime, invoke.as_mut_ptr(), invoke_result.as_mut_ptr());
        let invoke_result = invoke_result.assume_init();
        let call = invoke_result.call;
        let invocation_raw = invoke_result.invocation;
        let invocation = (&*life).process_handle_table(child.process()).unwrap()
            .resolve(invocation_raw, HandleType::Invocation, Rights::NONE).unwrap().object;

        let invocation_context = crate::invocation::InvocationAuthority::new(
            &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime))
            .call_context(invocation).unwrap();
        assert_ne!(invocation_context.revocation,
            (&*FormalRuntime::endpoints_ptr(runtime)).current_revocation(birth.namespace).unwrap(),
            "Invocation observation and Namespace source use distinct revocation domains");

        // The real Assembler consumes the queued Start. Host supplies only the mapped stack VA
        // and clock; the envelope is the production-prepared, provider-local wire image.
        let (child_source, child_wait) = reserved_cleanup_park(runtime, publication, &child, 1_010);
        let assembler = reserved_cleanup_wake_root(runtime, publication,
            assembler_source, assembler_wait, starts[8]);
        let assembler_sp = (*(assembler.frame() as *const NativeTrapFrame)).regs[2] as u64;
        let receive_va = (assembler_sp.checked_sub(1024).unwrap() & !7) as u64;
        let range = (&*life).prepare_current_user_range(receive_va,
            RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES, CurrentUserAccess::Write).unwrap();
        drop(range);
        let provider_handle = RawHandle::new(shared::system_boot::ASSEMBLER_NAMESPACE_PROVIDER_SLOT,
            shared::system_boot::BOOT_INITIAL_HANDLE_GENERATION, HandleType::Endpoint).unwrap();
        let receive_request = CapInvokeRequest {
            target: provider_handle,
            control: CapInvokeControl::new(ENDPOINT_OPERATION_RECEIVE, InvokeMode::Receive, 2, 0).unwrap(),
            deadline: birth.plan.deadline(), inline_words: [receive_va,
                RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64], descriptor: RawHandle::INVALID,
        };
        let mut receive = MaybeUninit::<PreparedFormalActiveProviderReceive>::uninit();
        FormalRuntime::preflight_formal_active_provider_receive_with_clock_into(
            runtime, &assembler, receive_request, receive.as_mut_ptr(),
            || Ok(observed_now(runtime, 1_011))).unwrap();
        let receive_inner = &*PreparedFormalActiveProviderReceive::prepared_slot(receive.as_mut_ptr());
        let terminal_statuses: std::vec::Vec<_> = receive_inner.request_releases()
            .map(|(index, _)| receive_inner.request_terminal_status(index)).collect();
        assert!(matches!(receive.assume_init_ref().outcome(),
            crate::ipc_core::PreparedBoundedReceiveOutcome::Delivered { .. }),
            "Namespace Read must deliver; outcome={:?}, terminal statuses={:?}",
            receive.assume_init_ref().outcome(), terminal_statuses);
        let envelope = shared::kernel_abi::ReceivedInvocationEnvelope::decode(
            receive.assume_init_ref().encoded_envelope().unwrap()).unwrap();
        assert_eq!((envelope.call_slot, envelope.call_generation), (call.slot, call.generation));
        assert_eq!((envelope.origin.process_slot, envelope.origin.process_generation),
            (child.process().slot, child.process().generation));
        assert_eq!(envelope.operation, shared::namespace::READ);
        assert_eq!(envelope.attachments[1].decode().unwrap().kind, HandleType::Namespace);
        let provider_table = (&mut *life).process_handle_table_mut(assembler.process()).unwrap();
        FormalRuntime::revalidate_formal_active_provider_receive(runtime, &assembler,
            provider_table, receive.assume_init_ref()).unwrap();
        let mut receive_result = MaybeUninit::<BoundedReceiveCommitOutcome<PRODUCTION_THREAD_SLOTS>>::uninit();
        FormalRuntime::commit_formal_active_provider_receive_in_place(runtime, &assembler,
            provider_table, receive.as_mut_ptr(), receive_result.as_mut_ptr());
        assert!(receive_result.assume_init_ref().delivered());
        let reply = receive_result.assume_init_ref().reply();
        assert_eq!(reply.decode().unwrap().kind, HandleType::Reply);

        let describe_binding = CapInvokeRequest {
            target: envelope.attachments[1],
            control: CapInvokeControl::new(shared::namespace::DESCRIBE_BINDING,
                InvokeMode::Blocking, 2, 0).unwrap(),
            deadline: shared::kernel_abi::AbsoluteDeadline::new(0, 0),
            inline_words: [u64::from(call.slot), u64::from(call.generation)],
            descriptor: RawHandle::INVALID,
        };
        let binding_words = FormalRuntime::dispatch_formal_namespace_metadata_with_clock(
            runtime, &assembler, describe_binding,
            || Ok(observed_now(runtime, 1_012))).unwrap().words;
        let binding = (&*FormalRuntime::endpoints_ptr(runtime)).namespace_binding(birth.namespace).unwrap();
        assert_eq!(binding_words, [KernelStatus::Success as u64, binding.owner_selector,
            binding.assembly_revision, binding.package_instance]);

        let consumer_elf = include_bytes!("../../packaging/tests/fixtures/native-content/consumer.elf");
        let expected_bytes = &consumer_elf[..64];
        let objects = &mut *FormalRuntime::objects_ptr(runtime);
        let response_object = objects.mint_buffer(expected_bytes).unwrap();
        let response_grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ,
            attempt_deadline, 0, 0),
            objects.current_revocation(response_object).unwrap());
        let response_buffer = (&mut *life).live_handles(assembler.process()).unwrap()
            .issue(response_object, response_grant).unwrap();
        let response_descriptor_bytes = shared::namespace::encode_response_move_descriptor(
            response_buffer, birth.plan.deadline()).unwrap();
        let response_descriptor_object = objects.mint_buffer(&response_descriptor_bytes).unwrap();
        let response_descriptor_grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ,
            attempt_deadline, 1, 0),
            objects.current_revocation(response_descriptor_object).unwrap());
        let response_descriptor = (&mut *life).live_handles(assembler.process()).unwrap()
            .issue(response_descriptor_object, response_descriptor_grant).unwrap();
        let reply_call = runtime_native::trap::TrapCall::reply_commit(reply,
            shared::namespace::NamespaceStatus::Ok as u32, [64, 0], response_descriptor, 1).unwrap();
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(reply_request) =
            shared::kernel_abi::decode_request(reply_call.call() as u64, reply_call.words()).unwrap()
            else { panic!("canonical ReplyCommit CapInvoke"); };
        let mut reply_prepared = MaybeUninit::<PreparedFormalActiveProviderReply>::uninit();
        FormalRuntime::preflight_formal_active_provider_reply_with_clock_into(
            runtime, &assembler, reply_request, reply_prepared.as_mut_ptr(),
            || Ok(observed_now(runtime, 1_013))).unwrap();
        let mut future = (&*publication).preflight_formal_future_wake_batch(
            reply_prepared.assume_init_ref().terminal_wait_preview().unwrap()).unwrap();
        FormalRuntime::revalidate_formal_active_provider_reply_with_clock(runtime,
            &assembler, reply_prepared.assume_init_ref(),
            || Ok(observed_now(runtime, 1_013))).unwrap();
        let mut reply_result = MaybeUninit::<crate::ipc_core::ReplyCommit<PRODUCTION_THREAD_SLOTS>>::uninit();
        FormalRuntime::commit_formal_active_provider_reply_in_place(
            runtime, reply_prepared.as_mut_ptr(), reply_result.as_mut_ptr());
        assert_eq!(&reply_result.assume_init_ref().wakes, future.wakes());
        (&mut *publication).commit_formal_future_wake_batch_in_place(
            &mut *FormalRuntime::waits_ptr(runtime), &mut future);
        assert_eq!(FormalRuntime::dispatch_formal_namespace_metadata_with_clock(
            runtime, &assembler, describe_binding, || Ok(observed_now(runtime, 1_013))).err(),
            Some(KernelStatus::StaleHandle));
        (&mut *life).process_handle_table_mut(assembler.process()).unwrap()
            .close(response_descriptor, &mut *FormalRuntime::objects_ptr(runtime)).unwrap();

        let (_assembler_source, _assembler_wait) = reserved_cleanup_park(runtime, publication, &assembler, 1_014);
        let child = reserved_cleanup_wake_root(runtime, publication, child_source, child_wait, child_start);
        let wait_source = (&*FormalRuntime::invocations_ptr(runtime)).resolve_wait_source(
            invocation, crate::invocation::INVOCATION_WAIT, INVOCATION_TERMINAL).unwrap();
        let expected = (&*FormalRuntime::waits_ptr(runtime)).source_snapshot(wait_source).unwrap().0;
        let wait = WaitControlRequest {
            control: WaitControlWord::new(WaitOperation::WaitOne, 0).unwrap(),
            deadline: birth.plan.deadline(),
            arguments: WaitArguments::One { target: invocation_raw,
                interests: INVOCATION_TERMINAL, expected },
        };
        let wait = FormalRuntime::preflight_formal_ordinary_invocation_wait_with_clock(
            runtime, &child, wait, None, || Ok(observed_now(runtime, 1_015))).unwrap();
        assert!(matches!(FormalRuntime::commit_formal_ordinary_invocation_wait(runtime, wait).unwrap(),
            FormalOrdinaryWaitCommit::Immediate(_)));

        let child_sp = (*(child.frame() as *const NativeTrapFrame)).regs[2] as u64;
        let result_va = (child_sp.checked_sub(1024).unwrap() & !7) as u64;
        let range = (&*life).prepare_current_user_range(result_va,
            shared::kernel_abi::INVOCATION_RESULT_ENVELOPE_MAX_BYTES, CurrentUserAccess::Write).unwrap();
        drop(range);
        let take_request = CapInvokeRequest {
            target: invocation_raw,
            control: CapInvokeControl::new(INVOCATION_OPERATION_TAKE_RESULT, InvokeMode::Receive, 2, 0).unwrap(),
            deadline: shared::kernel_abi::AbsoluteDeadline::new(0, 0),
            inline_words: [result_va, shared::kernel_abi::INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64],
            descriptor: RawHandle::INVALID,
        };
        let mut take = MaybeUninit::<PreparedFormalOrdinaryInvocationTakeResult>::uninit();
        FormalRuntime::preflight_formal_ordinary_invocation_take_result_with_clock_into(
            runtime, &child, take_request, take.as_mut_ptr(),
            || Ok(observed_now(runtime, 1_016))).unwrap();
        let encoded = take.assume_init_ref().encoded();
        let encoded_len = encoded.len();
        let result = InvocationResultEnvelope::decode(encoded).unwrap();
        assert_eq!(result.transport_status, KernelStatus::Success);
        assert_eq!(result.provider_status, shared::namespace::NamespaceStatus::Ok as u32);
        assert_eq!(result.inline_words, [64, 0]);
        let service_reply = shared::namespace::NamespaceServiceReply::decode(&result, 64).unwrap();
        assert_eq!(service_reply.status(), shared::namespace::NamespaceStatus::Ok);
        assert_eq!(service_reply.accepted_count(), 64);
        assert!(!service_reply.eof());
        assert_eq!(service_reply.response_buffer(), Some(result.attachments[0]));
        let caller_table = (&mut *life).process_handle_table_mut(child.process()).unwrap();
        assert_eq!(FormalRuntime::revalidate_formal_ordinary_invocation_take_result(
            runtime, &child, caller_table, take.assume_init_ref()), Ok(()));
        assert_eq!(FormalRuntime::commit_formal_ordinary_invocation_take_result_in_place(
            runtime, &child, caller_table, take.as_mut_ptr()), encoded_len);
        let result_buffer = result.attachments[0];
        let result_object = caller_table.resolve(result_buffer, HandleType::Buffer, BUFFER_READ).unwrap().object;
        let mut actual_bytes = [0u8; 64];
        (&*FormalRuntime::objects_ptr(runtime)).read_buffer_exact(result_object, &mut actual_bytes).unwrap();
        assert_eq!(&actual_bytes, expected_bytes);

        let close_call = runtime_native::trap::TrapCall::close_invocation(invocation_raw).unwrap();
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(close_request) =
            shared::kernel_abi::decode_request(close_call.call() as u64, close_call.words()).unwrap()
            else { panic!("canonical Invocation Close CapInvoke"); };
        let close = FormalRuntime::preflight_formal_ordinary_invocation_close(
            runtime, &child, close_request).unwrap();
        let caller_table = (&mut *life).process_handle_table_mut(child.process()).unwrap();
        FormalRuntime::revalidate_formal_ordinary_invocation_close(
            runtime, &child, caller_table, &close).unwrap();
        FormalRuntime::commit_formal_ordinary_invocation_close(runtime, &child, caller_table, close);
        assert_eq!(caller_table.resolve(invocation_raw, HandleType::Invocation, Rights::NONE),
            Err(KernelStatus::StaleHandle));
        let objects = &mut *FormalRuntime::objects_ptr(runtime);
        let caller_table = (&mut *life).process_handle_table_mut(child.process()).unwrap();
        caller_table.close(path_handle, objects).unwrap();
        caller_table.close(descriptor, objects).unwrap();
        caller_table.close(result_buffer, objects).unwrap();
        assert_eq!((&*life).process_lifecycle(process), Ok(crate::lifecycle::ProcessLifecycle::Live));
        assert_eq!((&*life).process_handle_table(starts[0].process).unwrap()
            .resolve(acquired.process(), HandleType::Process, Rights::NONE).unwrap().object,
            process);
        if case != NamespaceLifecycleCase::ExitWithNamespaceOwned {
            let close_namespace = runtime_native::trap::TrapCall::close_namespace(namespace).unwrap();
            let shared::kernel_abi::DecodedKernelRequest::CapInvoke(close_namespace) =
                shared::kernel_abi::decode_request(close_namespace.call() as u64, close_namespace.words()).unwrap()
                else { panic!("canonical Namespace Close CapInvoke"); };
            assert_eq!(FormalRuntime::dispatch_formal_namespace_close(runtime, &child, close_namespace)
                .unwrap().words, [0; 4]);
            assert_eq!((&*FormalRuntime::endpoints_ptr(runtime)).namespace_binding(birth.namespace),
                Err(KernelStatus::StaleHandle));
            assert_eq!((&*FormalRuntime::endpoints_ptr(runtime))
                .endpoint_reference_count_for_test(inner_endpoint), Ok(provider_references_before));
        } else {
            let owned = (&*life).process_handle_table(child.process()).unwrap()
                .resolve(namespace, HandleType::Namespace, Rights::NONE).unwrap();
            assert_eq!(owned.object, birth.namespace);
            assert!(!owned.is_borrowed());
            let endpoints = &*FormalRuntime::endpoints_ptr(runtime);
            assert!(endpoints.namespace_binding(birth.namespace).is_ok());
            assert_eq!(endpoints.endpoint_reference_count_for_test(inner_endpoint),
                Ok(provider_references_before + 1));
        }

        // Keep the existing root PM as a real successor for the dynamic child's ordinary D90.
        // This exercises the Host current-execution path only; the test does not claim Guest exit
        // status or retained package-resolver behavior.
        let waits = &mut *FormalRuntime::waits_ptr(runtime);
        let readiness = waits.preflight_publish_readiness_batch::<1>(&[(pm_source, 1, false)]).unwrap();
        let mut future = (&*publication).preflight_formal_future_wake_batch(&readiness).unwrap();
        assert_eq!(future.wakes().as_slice(), &[pm_wait]);
        assert_eq!(waits.commit_publish_readiness_batch(readiness).as_slice(), &[pm_wait]);
        (&mut *publication).commit_formal_future_wake_batch_in_place(waits, &mut future);
        let next = discovery_child_exit(storage.0, &child);
        assert_eq!(next.process(), starts[0].process);
        let termination = (&*life).termination_fact(process).unwrap();
        assert_eq!((termination.cause, termination.actor, termination.status),
            (crate::lifecycle::TerminationCause::ExitDeclared,
                crate::lifecycle::TerminationActor::ProcessSelf, 7));
        let (_reclaim_source, _reclaim_wait) =
            park_genuine_runtime_current(runtime, publication, &next);
        assert!(FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime).unwrap());
        backings();
        assert!(FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime).unwrap());
        if case == NamespaceLifecycleCase::ExitWithNamespaceOwned {
            let endpoints = &*FormalRuntime::endpoints_ptr(runtime);
            assert_eq!(endpoints.namespace_binding(birth.namespace), Err(KernelStatus::StaleHandle));
            assert_eq!(endpoints.namespace_endpoint(birth.namespace), Err(KernelStatus::StaleHandle));
            assert_eq!(endpoints.current_revocation(birth.namespace), Err(KernelStatus::StaleHandle));
            assert_eq!(endpoints.endpoint_reference_count_for_test(inner_endpoint),
                Ok(provider_references_before));
            assert_eq!(endpoints.current_revocation(provider_object), Ok(provider_revocation_before));
        }
    }
}
