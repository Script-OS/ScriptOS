// Canonical SYSTEM9 identities and core IPC custody in the actual Formal publication.
// Source presentation, physical backing transports and rdtime are finite Host inputs.
// Discovery also executes the original terminal/physical mechanisms; hardware SATP and HS
// transports remain Host inputs. No Assembler trap return, PM server or Guest attestation.
use super::*;
use crate::{
    capability::{ObjectAccess, BUFFER_READ},
    ipc_core::{
        BoundedReceiveCommitOutcome, InvocationPeerTable, InvokeStartRequest, IpcAuthority,
        PreparedInvokeStart,
    },
    lifecycle::{CallerIdentityAccess, SealedCaller},
};
use security::{Deadline, GrantBounds, GrantCeiling, RevocationStamp, Rights};
use shared::kernel_abi::{
    AbsoluteDeadline, CapInvokeControl, CapInvokeRequest, InvokeMode, RawHandle,
    ReceivedInvocationEnvelope, START_PERMIT_OPERATION_ACQUIRE_TARGET_PROCESS,
};
use std::{cell::Cell, vec::Vec};
mod approved {
    include!(env!("SCRIPTOS_M1_MACHINE_MANIFEST_RS"));
}

struct Actors([SealedCaller; 2]);
impl CallerIdentityAccess for Actors {
    fn sealed_caller(&self, process: ObjectRef) -> Result<SealedCaller, KernelStatus> {
        self.0
            .iter()
            .copied()
            .find(|caller| caller.process == process)
            .ok_or(KernelStatus::OperationDenied)
    }
}

fn ready() -> (GenuineRuntimeAllocation, [StartFact; 9]) { ready_with_semantic_adapter(false) }

fn ready_with_semantic_adapter(internal: bool) -> (GenuineRuntimeAllocation, [StartFact; 9]) {
    let dir =
        std::path::PathBuf::from(std::env::var_os("SCRIPTOS_M1_SOURCE_ARTIFACT_DIR").unwrap());
    // Only the original compiled parser consumes this opaque producer input.
    let source = std::fs::read(dir.join("source.bin")).unwrap();
    let digest: [u8; 32] = std::fs::read(dir.join("source-digest.bin"))
        .unwrap()
        .try_into()
        .unwrap();
    let sequence: u64 = std::env::var("SCRIPTOS_M1_CALLER_GENERATION_SEQUENCE")
        .unwrap()
        .parse()
        .unwrap();
    let pointer = Box::into_raw(Box::<FormalRuntimeStorage>::new_uninit()).cast();
    let mut storage = GenuineRuntimeAllocation(pointer, false);
    unsafe { FormalRuntimeStorage::init_in_place(pointer, 1, 0x8000_0000_0000_0042) };
    storage.1 = true;
    let runtime = unsafe { core::ptr::addr_of_mut!((*pointer).runtime) };
    let starts = unsafe {
        if internal {
            crate::boot_generation::tests::m1_caller::with_internal_semantic_ready_at_attempt(
                runtime, approved::manifest(), &source, &digest, sequence, true, 9,
                semantic_boot_responses())
        } else {
        crate::boot_generation::tests::m1_caller::with_assembler_ready_at_attempt(
            runtime,
            approved::manifest(),
            &source,
            &digest,
            sequence,
            true,
            9,
        )
        }
    };
    assert_eq!(
        unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }
            .boot_clock_epoch()
            .unwrap(),
        9
    );
    unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .adopt_schedulable_harts(1 << 1)
        .unwrap();
    (storage, starts)
}

// A finite Host HS model for the original semantic bootstrap protocol. Only the original
// adapter parser imports these replies; the materializer consumes every typed receipt into RP.
// Import-window traffic stays in the old fixture and is rejected by this callback.
fn semantic_boot_responses() -> crate::boot_resident_gateway::HostResidentExchangeCallback {
    use shared::boot_resident_gateway::{BootResidentGatewayPage as Page,
        BootResidentGatewayParts as Parts, ResidentGatewayOperation as Op,
        ResidentGatewayPageKind as Kind, ResidentGatewayOwner as Owner, ResidentGatewayStatus as Status,
        ResidentGatewayContentPolicy as Content, boot_resident_gateway_success_receipt_digest};
    use crate::boot_resident_gateway::BootResidentTransportFailure as Failure;
    let mut records: Vec<(Parts, Parts)> = Vec::new();
    Box::new(move |bytes| {
        let request = Page::parse_digest_verified(bytes)
            .map_err(|_| Failure::Fatal(KernelStatus::InvalidDescriptor))?.page();
        let sent = request.parts();
        if sent.page_kind != Kind::Semantic || sent.owner != Owner::SoS || sent.status != Status::Request {
            return Err(Failure::Fatal(KernelStatus::InvalidDescriptor));
        }
        if let Some((previous, reply)) = records.iter().find(|(previous, _)| previous.operation_id == sent.operation_id) {
            if previous != &sent { return Err(Failure::Fatal(KernelStatus::StalePermit)); }
            return Page::new(*reply).unwrap().encode_into(bytes)
                .map_err(|_| Failure::Fatal(KernelStatus::InvalidDescriptor));
        }
        let mut reply = sent;
        reply.owner = Owner::HiveBase;
        reply.status = Status::Success;
        reply.correlation_digest = request.message_digest();
        match sent.operation {
            Op::Acquire => {
                if records.iter().any(|(old, _)| old.operation == Op::Acquire
                    && old.resident_slot == sent.resident_slot && old.resident_generation == sent.resident_generation)
                { return Err(Failure::Fatal(KernelStatus::AlreadyCompleted)); }
                reply.gpa = 0x0000_0003_0000_0000 + (u64::from(sent.resident_slot) + 1) * 4096;
                reply.resource_workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap().packed();
            }
            Op::Initialize => {
                let (acquire, _) = records.iter().find(|(old, _)| old.operation == Op::Acquire
                    && old.operation_id == sent.target_operation)
                    .ok_or(Failure::Fatal(KernelStatus::StalePermit))?;
                if (acquire.boot_generation, acquire.source_lease_epoch, acquire.workspace,
                    acquire.resident_slot, acquire.resident_generation, acquire.root_index,
                    acquire.mapping_index, acquire.page_index)
                    != (sent.boot_generation, sent.source_lease_epoch, sent.workspace,
                    sent.resident_slot, sent.resident_generation, sent.root_index,
                    sent.mapping_index, sent.page_index)
                { return Err(Failure::Fatal(KernelStatus::StalePermit)); }
                reply.content_digest = [0xa5; 32];
                if sent.content_policy == Content::CopySealed { reply.seal_epoch = sent.operation_id; }
            }
            _ => return Err(Failure::Fatal(KernelStatus::WrongState)),
        }
        reply.receipt_digest = [1; 32];
        reply.receipt_digest = boot_resident_gateway_success_receipt_digest(reply)
            .ok_or(Failure::Fatal(KernelStatus::InvalidDescriptor))?.bytes();
        Page::new(reply).map_err(|_| Failure::Fatal(KernelStatus::InvalidDescriptor))?
            .encode_into(bytes).map_err(|_| Failure::Fatal(KernelStatus::InvalidDescriptor))?;
        records.push((sent, reply));
        Ok(())
    })
}

fn request(target: RawHandle) -> CapInvokeRequest {
    CapInvokeRequest {
        target,
        control: CapInvokeControl::new(
            START_PERMIT_OPERATION_ACQUIRE_TARGET_PROCESS,
            InvokeMode::Blocking,
            0,
            0,
        )
        .unwrap(),
        deadline: AbsoluteDeadline::new(1_800, 9),
        inline_words: [0; 2],
        descriptor: RawHandle::INVALID,
    }
}

unsafe fn observed_now(runtime: *mut FormalRuntime, ticks: u64) -> Deadline {
    let epoch = unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }
        .boot_clock_epoch()
        .unwrap();
    assert_eq!(epoch, 9);
    Deadline::new(ticks, epoch)
}

unsafe fn move_to_pm(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    starts: [StartFact; 9],
    source: RawHandle,
) -> RawHandle {
    move_to_pm_with_invocation(runtime, publication, starts, source).0
}

unsafe fn move_to_pm_with_invocation(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    starts: [StartFact; 9],
    source: RawHandle,
) -> (RawHandle, RawHandle) {
    move_to_pm_with_invocation_and_descriptor_cleanup(runtime, publication, starts, source, false)
}

unsafe fn move_to_pm_for_repeated_completion_test(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    starts: [StartFact; 9],
    source: RawHandle,
) -> (RawHandle, RawHandle) {
    move_to_pm_with_invocation_and_descriptor_cleanup(runtime, publication, starts, source, true)
}

unsafe fn move_to_pm_with_invocation_and_descriptor_cleanup(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    starts: [StartFact; 9],
    source: RawHandle,
    close_request_descriptor: bool,
) -> (RawHandle, RawHandle) {
    let caller = starts[8].process;
    let current = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.current_formal_execution().ok();
    let already_current = current.as_ref().is_some_and(|execution| execution.process() == caller);
    let previous = if already_current { None } else if let Some(execution) = current {
        let previous = execution.process();
        let _ = unsafe { yield_genuine_to(runtime, publication, caller) };
        Some(previous)
    } else {
        let _ = unsafe { resume_genuine_runtime_thread(runtime, publication, starts[8]) };
        None
    };
    let (invocation, permit, endpoint) = publish_to_pm_reserved_with_cleanup(
        runtime, starts, source, close_request_descriptor,
    );
    let raw = receive_reserved_to_pm(runtime, starts, permit, endpoint);
    if let Some(previous) = previous {
        let _ = unsafe { yield_genuine_to(runtime, publication, previous) };
    } else if !already_current {
        let execution = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .current_formal_execution().expect("the factory ran in the resumed Assembler execution");
        assert_eq!(execution.process(), caller);
        let (source, wait) = unsafe { park_genuine_runtime_current(runtime, publication, &execution) };
        let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
        let preview = waits.preflight_publish_readiness_batch::<1>(&[(source, 1, false)]).unwrap();
        let mut future = unsafe { &*publication }
            .preflight_formal_future_wake_batch(&preview).unwrap();
        assert_eq!(waits.commit_publish_readiness_batch(preview).as_slice(), &[wait]);
        unsafe { &mut *publication }.commit_formal_future_wake_batch_in_place(waits, &mut future);
    }
    (raw, invocation)
}

unsafe fn publish_to_pm_reserved(
    runtime: *mut FormalRuntime,
    starts: [StartFact; 9],
    source: RawHandle,
) -> (RawHandle, ObjectRef, ObjectRef) {
    publish_to_pm_reserved_with_cleanup(runtime, starts, source, false)
}

unsafe fn publish_to_pm_reserved_with_cleanup(
    runtime: *mut FormalRuntime,
    starts: [StartFact; 9],
    source: RawHandle,
    close_request_descriptor: bool,
) -> (RawHandle, ObjectRef, ObjectRef) {
    let plan = shared::namespace::CoreInitialPlan::new(
        shared::startup_abi::EntryContractId::new([0xc3; 16]).unwrap(), 0, 1,
        AbsoluteDeadline::new(1_800, 9)).unwrap();
    publish_to_pm_reserved_with_plan(runtime, starts, source, close_request_descriptor, plan)
}

unsafe fn birth_namespace_for_plan(runtime: *mut FormalRuntime, starts: [StartFact; 9],
    source: RawHandle, plan: shared::namespace::CoreInitialPlan,
) -> (RawHandle, ObjectRef, ObjectRef) {
    let caller = starts[8].process;
    let provider = starts[0].process;
    let endpoint_raw = shared::process_service::pm_ordinary_start_endpoint_handle(9).unwrap();
    let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
    let endpoint = life
        .process_handle_table(provider)
        .unwrap()
        .resolve(
            endpoint_raw,
            HandleType::Endpoint,
            crate::endpoint::ENDPOINT_RECEIVE,
        )
        .unwrap()
        .object;
    let ledger = unsafe { &*FormalRuntime::boot_generation_ptr(runtime) };
    ledger
        .active_started_root_runtime_facts(starts[8])
        .expect("actual Assembler root provenance");
    ledger
        .active_started_root_runtime_facts(starts[0])
        .expect("actual PM root provenance");
    assert!(
        unsafe { &*FormalRuntime::boot_ptr(runtime) }
            .initial_handle_object(0, endpoint_raw.decode().unwrap().slot as usize)
            .is_none(),
        "MM Ready retired the Boot journal; the live PM table above is canonical"
    );
    let permit = life
        .process_handle_table(caller)
        .unwrap()
        .resolve(source, HandleType::StartPermit, Rights::NONE)
        .unwrap()
        .object;
    let space = life
        .ordinary_start_permit_retained_space(permit)
        .unwrap()
        .unwrap();
    let space = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
    let (_, lease) = unsafe { &*FormalRuntime::memory_control_ptr(runtime) }
        .ordinary_address_space_owner(space)
        .unwrap()
        .unwrap();
    life.validate_ordinary_start_permit_retained_owner(lease, permit)
        .expect("actual Prepared Permit retained owner");
    // This fixture's child StartupData carries the original [0xc3; 16] EntryContract
    // and LaunchOperationId(501). Birth its paired Namespace through the production
    // factory against the actual Assembler's published slot-7 provider.

    let namespace_provider = RawHandle::new(
        shared::system_boot::ASSEMBLER_NAMESPACE_PROVIDER_SLOT,
        shared::system_boot::BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Endpoint,
    )
    .unwrap();
    let factory_descriptor = {
        let factory = shared::namespace::FactoryRequest::new(namespace_provider, 501, plan)
            .unwrap()
            .encode_descriptor();
        let objects = unsafe { &mut *FormalRuntime::objects_ptr(runtime) };
        let object = objects.mint_buffer(&factory).unwrap();
        let grant = GrantCeiling::new(
            GrantBounds::new(BUFFER_READ, Deadline::new(1_800, 9), 16, 1),
            objects.current_revocation(object).unwrap(),
        );
        life.process_handle_table_mut(caller)
            .unwrap()
            .issue(object, grant)
            .unwrap()
    };
    let assembler_execution = life.current_formal_execution().unwrap();
    assert_eq!(assembler_execution.process(), caller);
    let factory_result = unsafe {
        FormalRuntime::dispatch_formal_namespace_birth_with_clock(
            runtime,
            &assembler_execution,
            CapInvokeRequest {
                target: source,
                control: CapInvokeControl::new(
                    shared::namespace::START_PERMIT_CREATE_NAMESPACE,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: plan.deadline(),
                inline_words: [0; 2],
                descriptor: factory_descriptor,
            },
            || Ok(observed_now(runtime, 1_003)),
        )
    }
    .unwrap();
    assert_eq!(factory_result.words[0], KernelStatus::Success as u64);
    let namespace = RawHandle::from_raw_unchecked(factory_result.words[1]);
    let namespace_object = life.process_handle_table(caller).unwrap()
        .resolve(namespace, HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ))
        .unwrap().object;
    assert_eq!(life.ordinary_namespace_birth(permit).unwrap().unwrap().namespace, namespace_object);
    life.process_handle_table_mut(caller).unwrap().close(
        factory_descriptor,
        unsafe { &mut *FormalRuntime::objects_ptr(runtime) },
    ).unwrap();
    (namespace, permit, endpoint)
}

unsafe fn publish_to_pm_reserved_with_plan(
    runtime: *mut FormalRuntime, starts: [StartFact; 9], source: RawHandle,
    close_request_descriptor: bool, plan: shared::namespace::CoreInitialPlan,
) -> (RawHandle, ObjectRef, ObjectRef) {
    let (namespace, permit, endpoint) = birth_namespace_for_plan(runtime, starts, source, plan);
    let caller = starts[8].process;
    let life = &mut *FormalRuntime::lifecycle_ptr(runtime);
    let assembler_execution = life.current_formal_execution().unwrap();
    let descriptor = {
        let objects = unsafe { &mut *FormalRuntime::objects_ptr(runtime) };
        let object = objects
            .mint_buffer(
                &shared::process_service::encode_start_ordinary_move_descriptor(
                    source, namespace, plan,
                ).unwrap(),
            )
            .unwrap();
        let grant = GrantCeiling::new(
            GrantBounds::new(BUFFER_READ, Deadline::new(1_800, 9), 16, 1),
            objects.current_revocation(object).unwrap(),
        );
        life.process_handle_table_mut(caller)
            .unwrap()
            .issue(object, grant)
            .unwrap()
    };
    let wire = CapInvokeRequest {
        target: shared::system_boot::assembler_pm_start_handle(),
        control: CapInvokeControl::new(
            shared::process_service::START_ORDINARY,
            InvokeMode::Start,
            1,
            2,
        )
        .unwrap(),
        deadline: AbsoluteDeadline::new(1_800, 9),
        inline_words: [0; 2],
        descriptor,
    };
    // Use the Guest's Runtime aggregate, including the canonical live-envelope gate.
    let mut prepared = MaybeUninit::<crate::production_runtime::PreparedFormalOrdinaryInvokeStart>::uninit();
    let mut audit_failure = None;
    unsafe {
        FormalRuntime::preflight_formal_ordinary_invoke_start_with_clock_into(
            runtime, &assembler_execution, wire, &mut audit_failure, prepared.as_mut_ptr(),
            || Ok(observed_now(runtime, 1_004)),
        )
    }.unwrap();
    assert!(audit_failure.is_none());
    unsafe {
        FormalRuntime::prepare_formal_ordinary_invoke_bulk_publication_in_place(
            runtime, prepared.as_mut_ptr(),
        )
    }.unwrap();
    let mut result = MaybeUninit::<InvokeStartResult<PRODUCTION_THREAD_SLOTS>>::uninit();
    unsafe {
        FormalRuntime::commit_formal_ordinary_invoke_start_in_place(
            runtime, prepared.as_mut_ptr(), result.as_mut_ptr(),
        );
    }
    if close_request_descriptor {
        life.process_handle_table_mut(caller).unwrap().close(
            descriptor,
            unsafe { &mut *FormalRuntime::objects_ptr(runtime) },
        ).unwrap();
    }
    assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.process_handle_table(caller)
        .unwrap().resolve(source, HandleType::StartPermit, Rights::NONE),
        Err(KernelStatus::StaleHandle));
    let invocation = unsafe { result.assume_init_ref() }.invocation;
    (invocation, permit, endpoint)
}

unsafe fn receive_reserved_to_pm(
    runtime: *mut FormalRuntime,
    starts: [StartFact; 9],
    permit: ObjectRef,
    endpoint: ObjectRef,
) -> RawHandle {
    let provider = starts[0].process;
    let endpoint_raw = shared::process_service::pm_ordinary_start_endpoint_handle(9).unwrap();
    let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
    let objects = unsafe { &mut *FormalRuntime::objects_ptr(runtime) };
    let mut ipc = IpcAuthority::new(
        unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
        unsafe { &mut *FormalRuntime::invocations_ptr(runtime) },
        unsafe { &mut *FormalRuntime::replies_ptr(runtime) },
        unsafe { &mut *FormalRuntime::waits_ptr(runtime) },
    );
    let mut receive = MaybeUninit::<PreparedBoundedReceive<4, 6, 32>>::uninit();
    let mut outcome = MaybeUninit::<BoundedReceiveCommitOutcome<32>>::uninit();
    let birth = life.ordinary_namespace_birth(permit).unwrap().unwrap();
    assert_eq!(life.process_handle_table(starts[8].process).unwrap().resolve(
        birth.source_handle, HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ)),
        Err(KernelStatus::StaleHandle));
    let table = life.process_handle_table_mut(provider).unwrap();
    unsafe {
        ipc.prepare_ordinary_start_permit_bounded_receive_into(
            table,
            objects,
            endpoint_raw,
            provider,
            Deadline::new(1_005, 9),
            RevocationStamp::new(1_005, 9),
            receive.as_mut_ptr(),
        )
    }
    .unwrap();
    let held = unsafe { receive.assume_init_ref() };
    let envelope = ReceivedInvocationEnvelope::decode(held.encoded_envelope().unwrap()).unwrap();
    assert_eq!(envelope.attachment_count, 2);
    let raw = envelope.attachments[0];
    let namespace_raw = envelope.attachments[1];
    let receipts = [None, None, None, None];
    ipc.revalidate_ordinary_start_permit_bounded_receive(table, objects, held, &receipts)
        .unwrap();
    unsafe {
        ipc.commit_ordinary_start_permit_bounded_receive_in_place(
            table,
            objects,
            &receipts,
            receive.as_mut_ptr(),
            outcome.as_mut_ptr(),
        )
    };
    assert!(unsafe { outcome.assume_init_ref() }.delivered());
    assert_eq!(
        table
            .resolve(raw, HandleType::StartPermit, Rights::NONE)
            .unwrap()
            .object,
        permit
    );
    assert_eq!(
        table.resolve(namespace_raw, HandleType::Namespace,
            Rights::from_bits(shared::namespace::RIGHT_READ)).unwrap().object,
        birth.namespace,
    );
    assert_eq!((envelope.endpoint_slot, envelope.endpoint_generation),
        (endpoint.slot, endpoint.generation));
    let local = endpoint_raw.decode().unwrap();
    assert_ne!((envelope.endpoint_slot, envelope.endpoint_generation),
        (local.slot, local.generation));
    assert_eq!(
        {
            let request = shared::process_service::StartOrdinaryRequest::from_envelope(&envelope, 11)
                .unwrap();
            assert_eq!(request.permit(), raw);
            assert_eq!(request.namespace(), namespace_raw);
            request.plan()
        }.words(),
        birth.plan.words(),
    );
    raw
}

#[test]
fn canonical_pm_current_acquires_real_prepared_move_replays_full_table_and_closes_exact_observation(
) {
    let (storage, starts) = ready();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
    let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
    let issuer = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[8].process)
        .unwrap()
        .resolve(
            shared::system_boot::m1_system_assembler_launch_issuer_handle(),
            HandleType::LaunchAuthority,
            Rights::from_bits(shared::kernel_abi::LAUNCH_AUTHORITY_RIGHT_NARROW_SYSTEM),
        )
        .unwrap()
        .object;
    let (prepared, _authority, _backings) = unsafe {
        crate::lifecycle::prepare_runtime_ordinary_staged_child_for_test(runtime, starts[8], issuer)
    };
    let child = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[8].process)
        .unwrap()
        .resolve(prepared.process, HandleType::Process, Rights::NONE)
        .unwrap()
        .object;
    assert!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .start_fact(child)
        .is_err());
    let assembler = unsafe { resume_genuine_runtime_thread(runtime, publication, starts[8]) };
    let clock_reads = Cell::new(0);
    let pm_snapshot = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[0].process)
        .unwrap()
        .snapshot_id();
    assert!(unsafe {
        FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
            runtime,
            &assembler,
            request(prepared.permit),
            || {
                clock_reads.set(1);
                Ok(observed_now(runtime, 1_006))
            },
        )
    }
    .is_err());
    assert_eq!(
        clock_reads.get(),
        0,
        "wrong actual role must fail before rdtime"
    );
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table(starts[0].process)
            .unwrap()
            .snapshot_id(),
        pm_snapshot
    );
    let raw = unsafe { move_to_pm(runtime, publication, starts, prepared.permit) };
    unsafe { park_genuine_runtime_current(runtime, publication, &assembler) };
    let pm = unsafe { resume_genuine_runtime_thread(runtime, publication, starts[0]) };
    assert_eq!(
        unsafe { FormalRuntime::validate_formal_current_pm_trap(runtime) }
            .unwrap()
            .process(),
        starts[0].process
    );
    let call = request(raw);
    let before = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[0].process)
        .unwrap()
        .snapshot_id();
    assert!(unsafe {
        FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
            runtime,
            &assembler,
            call,
            || panic!("stale complete execution proof cannot read clock"),
        )
    }
    .is_err());
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table(starts[0].process)
            .unwrap()
            .snapshot_id(),
        before
    );
    let malformed = CapInvokeRequest {
        deadline: AbsoluteDeadline::new(0, 0),
        ..call
    };
    assert_eq!(
        unsafe {
            FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
                runtime,
                &pm,
                malformed,
                || panic!("malformed Acquire deadline precedes rdtime"),
            )
        },
        Err(KernelStatus::InvalidDescriptor)
    );
    let wrong_epoch = CapInvokeRequest {
        target: RawHandle::new(31, 1, HandleType::StartPermit).unwrap(),
        deadline: AbsoluteDeadline::new(1_800, 10),
        ..call
    };
    assert_eq!(
        unsafe {
            FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
                runtime,
                &pm,
                wrong_epoch,
                || Ok(observed_now(runtime, 1_006)),
            )
        },
        Err(KernelStatus::ClockEpochMismatch),
        "clock check precedes resolving an invalid owned permit"
    );
    let expired = CapInvokeRequest {
        deadline: AbsoluteDeadline::new(1_006, 9),
        ..call
    };
    assert_eq!(
        unsafe {
            FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
                runtime,
                &pm,
                expired,
                || Ok(observed_now(runtime, 1_006)),
            )
        },
        Err(KernelStatus::DeadlineExceeded)
    );
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table(starts[0].process)
            .unwrap()
            .snapshot_id(),
        before
    );
    let permit = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[0].process)
        .unwrap()
        .resolve(raw, HandleType::StartPermit, Rights::NONE)
        .unwrap()
        .object;
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .ordinary_target_process_observation(permit),
        Ok(None)
    );
    // Genuine Buffer references supply finite table pressure; they grant no target authority.
    let (buffer, grant, mut pressure, full) = {
        let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
        let objects = unsafe { &mut *FormalRuntime::objects_ptr(runtime) };
        let table = life.process_handle_table_mut(starts[0].process).unwrap();
        let buffer = objects.mint_buffer(&[0]).unwrap();
        let grant = GrantCeiling::new(
            GrantBounds::new(BUFFER_READ, Deadline::new(1_800, 9), 16, 1),
            objects.current_revocation(buffer).unwrap(),
        );
        let mut pressure = Vec::new();
        loop {
            if !pressure.is_empty() {
                objects.retain(buffer).unwrap();
            }
            match table.issue(buffer, grant) {
                Ok(handle) => pressure.push(handle),
                Err(KernelStatus::HandleTableFull) => {
                    objects.release(buffer);
                    break;
                }
                other => panic!("original table pressure: {other:?}"),
            }
        }
        assert!(!pressure.is_empty());
        (buffer, grant, pressure, table.snapshot_id())
    };
    let denied = unsafe {
        FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
            runtime,
            &pm,
            call,
            || Ok(observed_now(runtime, 1_006)),
        )
    };
    assert_eq!(denied, Err(KernelStatus::HandleTableFull));
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table(starts[0].process)
            .unwrap()
            .snapshot_id(),
        full
    );
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .ordinary_target_process_observation(permit),
        Ok(None)
    );
    unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table_mut(starts[0].process)
        .unwrap()
        .close(pressure.pop().unwrap(), unsafe {
            &mut *FormalRuntime::objects_ptr(runtime)
        })
        .unwrap();
    let first = unsafe {
        FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
            runtime,
            &pm,
            call,
            || Ok(observed_now(runtime, 1_006)),
        )
    }
    .unwrap();
    let target = RawHandle::from_raw_unchecked(first.words[1]);
    assert_eq!(first.words[0], KernelStatus::Success as u64);
    assert_ne!(first.words[2], 0);
    let cap = *unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[0].process)
        .unwrap()
        .resolve(
            target,
            HandleType::Process,
            Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_COORDINATE_RECLAIM),
        )
        .unwrap();
    assert_eq!(cap.object, child);
    assert_eq!(
        cap.grant.bounds.rights,
        Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_COORDINATE_RECLAIM)
    );
    let cached = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[0].process)
        .unwrap()
        .snapshot_id();
    let replay = unsafe {
        FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
            runtime,
            &pm,
            call,
            || Ok(observed_now(runtime, 1_007)),
        )
    }
    .unwrap();
    assert_eq!(
        replay, first,
        "same owned permit replays while the original table is full"
    );
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table(starts[0].process)
            .unwrap()
            .snapshot_id(),
        cached
    );
    let close = CapInvokeRequest {
        target,
        control: CapInvokeControl::new(
            shared::kernel_abi::META_OPERATION_CLOSE,
            InvokeMode::Blocking,
            0,
            0,
        )
        .unwrap(),
        deadline: AbsoluteDeadline::new(0, 0),
        inline_words: [0; 2],
        descriptor: RawHandle::INVALID,
    };
    unsafe {
        FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
            runtime,
            &pm,
            close,
            || panic!("typed Close does not read rdtime"),
        )
    }
    .unwrap();
    let table = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table_mut(starts[0].process)
        .unwrap();
    unsafe { &mut *FormalRuntime::objects_ptr(runtime) }
        .retain(buffer)
        .unwrap();
    let replacement = table.issue(buffer, grant).unwrap();
    pressure.push(replacement);
    assert_eq!(
        replacement.decode().unwrap().slot,
        target.decode().unwrap().slot
    );
    assert_eq!(
        replacement.decode().unwrap().generation,
        target.decode().unwrap().generation + 1
    );
    // Leave capacity available while retaining the reused old local slot. A remint bug
    // must not hide behind HandleTableFull on the closed observation's retry.
    table
        .close(pressure.remove(0), unsafe {
            &mut *FormalRuntime::objects_ptr(runtime)
        })
        .unwrap();
    let closed = table.snapshot_id();
    assert!(unsafe {
        FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
            runtime,
            &pm,
            call,
            || Ok(observed_now(runtime, 1_008)),
        )
    }
    .is_err());
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table(starts[0].process)
            .unwrap()
            .snapshot_id(),
        closed
    );
    for handle in pressure {
        unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table_mut(starts[0].process)
            .unwrap()
            .close(handle, unsafe { &mut *FormalRuntime::objects_ptr(runtime) })
            .unwrap();
    }
    assert!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .start_fact(child)
        .is_err());
    assert!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .completion_record(child)
        .is_err());
    // No Commit, inactive physical-tail call or completion ACK is executed by this case.
}

// The original canonical creator and Move/Receive, followed by core owned commit. This
// fixture does not claim to execute the PM server or the RV64 StartCommit trap leaf.
unsafe fn discovery_child(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    starts: [StartFact; 9],
) -> (StartFact, impl FnOnce()) {
    let (fact, backings, permit, ()) = discovery_child_before_commit(runtime, publication, starts, |_| {});
    let life = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
    let original = life.ordinary_target_process_observation(permit).unwrap()
        .expect("the original successful PM Acquire remains recorded in the permit");
    let pm = life.current_formal_execution().expect("the PM is still current after its owned Commit");
    assert_eq!(pm.process(), starts[0].process);
    let close = runtime_native::trap::TrapCall::close_process_coordinator(original).unwrap();
    let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
        shared::kernel_abi::decode_request(close.call() as u64, close.words()).unwrap()
        else { panic!("SDK coordinator Close decodes as the original CapInvoke wire"); };
    assert_eq!(unsafe {
        FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
            runtime, &pm, request, || panic!("typed Process coordinator Close has no Clock"))
    }.unwrap().words, [KernelStatus::Success as u64, 0, 0, 0]);
    let pm_table = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(pm.process()).unwrap();
    assert_eq!(pm_table.resolve(original, HandleType::Process, Rights::NONE),
        Err(KernelStatus::StaleHandle), "the original PM-local coordinator was actually closed");
    assert_eq!(pm_table.unique_occupied_handle_for_object(fact.process).unwrap(), None,
        "Close left no occupied Process observation for this child");
    assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .ordinary_target_process_observation(permit), Ok(Some(original)),
        "the old typed Close preserves the exact historical raw in lifecycle metadata");
    if let Ok(pm) = (&*FormalRuntime::lifecycle_ptr(runtime)).current_formal_execution() {
        if pm.process() == starts[0].process {
            let (source, wait) = park_genuine_runtime_current(runtime, publication, &pm);
            let waits = &mut *FormalRuntime::waits_ptr(runtime);
            let preview = waits.preflight_publish_readiness_batch::<1>(&[(source, 1, false)]).unwrap();
            let mut future = (&*publication).preflight_formal_future_wake_batch(&preview).unwrap();
            assert_eq!(waits.commit_publish_readiness_batch(preview).as_slice(), &[wait]);
            (&mut *publication).commit_formal_future_wake_batch_in_place(waits, &mut future);
        }
    }
    (fact, backings)
}

unsafe fn discovery_child_before_commit<T>(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    starts: [StartFact; 9],
    before_commit: impl FnOnce(RawHandle) -> T,
) -> (StartFact, impl FnOnce(), ObjectRef, T) {
    let issuer = (&*FormalRuntime::lifecycle_ptr(runtime))
        .process_handle_table(starts[8].process).unwrap()
        .resolve(shared::system_boot::m1_system_assembler_launch_issuer_handle(),
            HandleType::LaunchAuthority,
            Rights::from_bits(shared::kernel_abi::LAUNCH_AUTHORITY_RIGHT_NARROW_SYSTEM))
        .unwrap().object;
    let (prepared, _, backings) = crate::lifecycle::prepare_runtime_ordinary_staged_child_for_test(
        runtime, starts[8], issuer);
    let permit = move_to_pm(runtime, publication, starts, prepared.permit);
    let observation = before_commit(permit);
    let life = &mut *FormalRuntime::lifecycle_ptr(runtime);
    let permit_object = life.process_handle_table(starts[0].process).unwrap()
        .resolve(permit, HandleType::StartPermit, Rights::NONE).unwrap().object;
    if life.ordinary_target_process_observation(permit_object).unwrap().is_none() {
        let current = life.current_formal_execution().ok();
        let pm = if let Some(current) = current {
            if current.process() != starts[0].process {
                let _ = yield_genuine_to(runtime, publication, starts[0].process);
                life.current_formal_execution().expect("yielded actual PM current")
            } else { current }
        } else {
            resume_genuine_runtime_thread(runtime, publication, starts[0])
        };
        let _ = observation_acquire(runtime, &pm, permit);
    }
    let pm = life.current_formal_execution().expect("canonical PM remains current for initial staging");
    assert_eq!(pm.process(), starts[0].process);
    stage_actual_initial_pair(runtime, &pm, permit);
    let plan = match {
        let mut routed = crate::endpoint::NamespaceObjectRouter::new(
            &mut *FormalRuntime::endpoints_ptr(runtime),
            &mut *FormalRuntime::objects_ptr(runtime));
        life.preflight_ordinary_owned_start_commit(starts[0].process, permit,
            &mut routed, Deadline::new(1_006, 9))
    }.unwrap() {
        crate::lifecycle::OrdinaryStartCommitAttempt::Commit(plan) => plan,
        _ => panic!("fresh canonical Prepared child"),
    };
    let original_permit = life.process_handle_table(starts[0].process).unwrap()
        .resolve(permit, HandleType::StartPermit, Rights::NONE).unwrap().object;
    let space = life.ordinary_start_permit_owned_retained_space(
        starts[0].process, original_permit).unwrap().unwrap();
    let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
    let (key, lease) = (&*FormalRuntime::memory_control_ptr(runtime))
        .ordinary_address_space_owner(object).unwrap().unwrap();
    let fault = &mut *FormalRuntime::fault_ptr(runtime);
    let views = life.preflight_ordinary_start_views(&plan, lease, key, fault).unwrap().unwrap();
    let fact = life.commit_ordinary_owned_start_with(starts[0].process, permit, plan,
        |_| fault.commit_publish_ordinary_initial_views(views));
    (fact, backings, original_permit, observation)
}

// SDK -> Shared request -> exact production leaf -> strict SDK observation. Only rdtime is
// substituted; this is not a hardware trap-return or actual user-mode PM-server attestation.
unsafe fn discovery_wire(
    runtime: *mut FormalRuntime,
    execution: &FormalFirstVuExecution,
    cursor: u32,
) -> Result<runtime_native::trap::PmReclaimDiscoveryResult, KernelStatus> {
    use runtime_native::trap::{KernelCallSuccess, PmReclaimDiscoveryResult, TrapCall};
    let call =
        TrapCall::pm_discover_reclaim_target(cursor, AbsoluteDeadline::new(1_800, 9)).unwrap();
    let shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
        shared::kernel_abi::CurrentExecutionRequest::PmDiscoverReclaimTarget {
            cursor: decoded,
            deadline,
        },
    ) = shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap()
    else {
        panic!("one canonical CurrentExecution discovery")
    };
    assert_eq!(decoded, cursor);
    let result = FormalRuntime::dispatch_formal_ordinary_pm_discovery_with_clock(
        runtime,
        execution,
        decoded,
        deadline,
        || Ok(observed_now(runtime, 1_007)),
    )?;
    Ok(PmReclaimDiscoveryResult::from_call_success(
        cursor,
        KernelCallSuccess::from_result_words(result.words).unwrap(),
    )
    .unwrap())
}

#[test]
fn current_pm_stop_freezes_exact_live_child_and_replays_without_stopping_pm() {
    use crate::lifecycle::ProcessLifecycle;
    use runtime_native::trap::{KernelCallSuccess, ProcessStopResult, StartTargetProcessResult, TrapCall};
    let (storage, starts) = ready();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
    let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
    let acquire = |permit| {
        let pm = unsafe { resume_genuine_runtime_thread(runtime, publication, starts[0]) };
        let words = unsafe { FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
            runtime, &pm, request(permit), || Ok(observed_now(runtime, 1_006)),
        ) }.unwrap().words;
        (StartTargetProcessResult::from_call_success(
            KernelCallSuccess::from_result_words(words).unwrap()).unwrap(), pm)
    };
    let (child, _backings, _, (acquired, pm)) = unsafe {
        discovery_child_before_commit(runtime, publication, starts, acquire)
    };
    assert_eq!(child.lifecycle_epoch.raw(), acquired.lifecycle_epoch());
    let stop = |epoch| {
        let call = TrapCall::stop_process(acquired.process(), epoch,
            AbsoluteDeadline::new(1_800, 9)).unwrap();
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
            shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap()
        else { panic!("canonical Stop request") };
        unsafe { dispatch_formal_ordinary_pm_reclaim_with_clock(runtime, publication, &pm,
            request, || Ok(observed_now(runtime, 1_007))) }
    };
    assert_eq!(stop(acquired.lifecycle_epoch() + 1), Err(KernelStatus::StalePermit));
    assert_eq!(unsafe { FormalRuntime::observe_formal_ordinary_pm_reclaim_target(
        runtime, &pm, acquired.process()) },
        Ok((ProcessLifecycle::Live, child.lifecycle_epoch, None)));
    let first = stop(acquired.lifecycle_epoch()).unwrap();
    let result = ProcessStopResult::from_call_success(acquired.lifecycle_epoch(),
        KernelCallSuccess::from_result_words(first.words).unwrap()).unwrap();
    assert_eq!(result.exit(), crate::lifecycle::FORMAL_EXIT_OPERATION.raw());
    assert_eq!(result.lifecycle_epoch(), child.lifecycle_epoch.raw());
    assert_eq!(unsafe { FormalRuntime::observe_formal_ordinary_pm_reclaim_target(
        runtime, &pm, acquired.process()) },
        Ok((ProcessLifecycle::ExitPending, child.lifecycle_epoch,
            Some(crate::lifecycle::FORMAL_EXIT_OPERATION))));
    let frozen = unsafe { FormalProcessPublication::new(publication, FormalRuntime::waits_ptr(runtime)) }
        .observe_frozen_process_threads_exact::<PRODUCTION_THREAD_SLOTS>(
            child.process, &[ThreadKey::new(child.thread.slot, child.thread.generation).unwrap()]);
    assert!(frozen.is_ok(), "D90 must remove the child from schedulable publication");
    assert_eq!(stop(acquired.lifecycle_epoch()).unwrap().words, first.words);
    let current = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .current_formal_execution().unwrap();
    assert_eq!((current.process(), current.thread()), (pm.process(), pm.thread()));
}

// Execute the original terminal scratch transaction for the actual current child. Only
// the hardware SATP write is a Host callback; no Root is killed or ledger health rewritten.
unsafe fn discovery_child_exit(
    storage: *mut FormalRuntimeStorage,
    execution: &FormalFirstVuExecution,
) -> FormalFirstVuExecution {
    let runtime = core::ptr::addr_of_mut!((*storage).runtime);
    let publication = core::ptr::addr_of_mut!((*storage).publication);
    let scratch = core::ptr::addr_of_mut!((*storage).terminal_scratch);
    FormalTerminalScratch::claim_writing(scratch);
    let d90 = core::ptr::addr_of_mut!((*scratch).d90).cast();
    FormalRuntime::prepare_formal_ordinary_system_d90_into(runtime, execution,
        crate::lifecycle::TerminationCause::ExitDeclared,
        crate::lifecycle::TerminationActor::ProcessSelf, 7, d90).unwrap();
    let plan = &*d90;
    let publication_slot = core::ptr::addr_of_mut!((*scratch).publication).cast();
    (&*publication).preflight_formal_terminal_publication_into(execution,
        plan.threads(), plan.event_preview(), publication_slot,
        |target| FormalRuntime::formal_scheduler_target_available(runtime,
            target.process, target.thread, plan.prospective_root(), None)).unwrap();
    let publication_plan = &mut *publication_slot;
    FormalRuntime::revalidate_formal_d90(runtime, plan).unwrap();
    (&*publication).preflight_formal_terminal_publication_commit(publication_plan,
        |target| FormalRuntime::formal_scheduler_target_available(runtime,
            target.process, target.thread, plan.prospective_root(), None)).unwrap();
    FormalRuntime::validate_formal_terminal_current(runtime, execution, plan).unwrap();
    (&*publication).exact_current_handles(execution).unwrap();
    let address_space_slot = core::ptr::addr_of_mut!((*scratch).address_space).cast();
    FormalRuntime::prepare_formal_ordinary_terminal_address_space_into(runtime,
        execution, publication_plan, None, address_space_slot).unwrap();
    let address_space = &mut *address_space_slot;
    assert!(!address_space.resumes_idle());
    FormalTerminalScratch::arm(scratch);
    FormalTerminalScratch::claim_consuming(scratch);
    FormalRuntime::commit_prevalidated_formal_d90_in_place(runtime, d90);
    (&mut *publication).commit_formal_terminal_threads_frozen(publication_plan);
    (&mut *publication).commit_formal_terminal_future_wakes_in_place(
        &mut *FormalRuntime::waits_ptr(runtime), publication_plan);
    let satp = address_space.exact_hardware_target_satp();
    address_space.commit_in_place(runtime, |actual| assert_eq!(actual, Some(satp)));
    let next = (&mut *publication).commit_formal_terminal_successor_in_place(publication_plan).unwrap();
    FormalTerminalScratch::empty(scratch);
    next
}

#[test]
fn canonical_pm_wire_discovery_replays_the_real_acquire_epoch_after_start_and_child_d90() {
    use runtime_native::trap::{KernelCallSuccess, StartTargetProcessResult};
    let (storage, starts) = ready();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
    let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
    let acquire = move |permit| {
        let pm = unsafe { resume_genuine_runtime_thread(runtime, publication, starts[0]) };
        let result = unsafe {
            FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
                runtime,
                &pm,
                request(permit),
                || Ok(observed_now(runtime, 1_006)),
            )
        }
        .unwrap();
        let acquired = StartTargetProcessResult::from_call_success(
            KernelCallSuccess::from_result_words(result.words).unwrap(),
        )
        .unwrap();
        (acquired, pm)
    };
    let (child, _backings, permit, (acquired, pm)) =
        unsafe { discovery_child_before_commit(runtime, publication, starts, acquire) };
    assert_eq!(acquired.lifecycle_epoch(), child.lifecycle_epoch.raw());
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .ordinary_target_process_observation(permit),
        Ok(Some(acquired.process()))
    );
    let (source, wait) = unsafe { park_genuine_runtime_current(runtime, publication, &pm) };
    let current = unsafe { resume_genuine_runtime_thread(runtime, publication, child) };
    // Make the same PM Ready through its actual WaitCore/publication before child D90
    // selects it. This is neither a hand-filled current tuple nor a killed Root shortcut.
    let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
    let preview = waits
        .preflight_publish_readiness_batch::<1>(&[(source, 1, false)])
        .unwrap();
    let mut future = unsafe { &*publication }
        .preflight_formal_future_wake_batch(&preview)
        .unwrap();
    assert_eq!(future.wakes().as_slice(), &[wait]);
    assert_eq!(
        waits.commit_publish_readiness_batch(preview).as_slice(),
        &[wait]
    );
    unsafe { &mut *publication }.commit_formal_future_wake_batch_in_place(waits, &mut future);
    let pm = unsafe { discovery_child_exit(storage.0, &current) };
    assert_eq!(pm.process(), starts[0].process);
    let cursor = child.process.slot;
    let (term, cached, next) = {
        let life = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
        let (next, term) = life.reclaim_termination_at(cursor as usize).unwrap();
        (
            *term.unwrap(),
            life.process_handle_table(starts[0].process)
                .unwrap()
                .snapshot_id(),
            next,
        )
    };
    assert_eq!(term.lifecycle_epoch.raw(), acquired.lifecycle_epoch());
    let wire = unsafe { discovery_wire(runtime, &pm, cursor) }.unwrap();
    assert_eq!(wire.target(), Ok(Some(acquired)));
    assert_eq!(wire.next_cursor(), next.map(|index| index as u32));
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table(starts[0].process)
            .unwrap()
            .snapshot_id(),
        cached
    );
    // Authority and attempt checks still precede the cached observation. Wrong execution
    // must not even read rdtime; canonical expired/epoch attempts grant no cursor.
    assert_eq!(
        unsafe {
            FormalRuntime::dispatch_formal_ordinary_pm_discovery_with_clock(
                runtime,
                &current,
                cursor,
                AbsoluteDeadline::new(1_800, 9),
                || panic!("wrong current cannot reach Clock"),
            )
        },
        Err(KernelStatus::StalePermit)
    );
    for (deadline, status) in [
        (
            AbsoluteDeadline::new(1_800, 8),
            KernelStatus::ClockEpochMismatch,
        ),
        (
            AbsoluteDeadline::new(1_007, 9),
            KernelStatus::DeadlineExceeded,
        ),
    ] {
        assert_eq!(
            unsafe {
                FormalRuntime::dispatch_formal_ordinary_pm_discovery_with_clock(
                    runtime,
                    &pm,
                    cursor,
                    deadline,
                    || Ok(observed_now(runtime, 1_007)),
                )
            },
            Err(status)
        );
        assert_eq!(
            unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
                .process_handle_table(starts[0].process)
                .unwrap()
                .snapshot_id(),
            cached
        );
    }
    assert_eq!(
        unsafe { discovery_wire(runtime, &pm, u32::MAX) }.err(),
        Some(KernelStatus::InvalidDescriptor)
    );
    let mut drift = term.context.unwrap();
    drift.workspace.generation += 1;
    let old = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .replace_terminal_context_for_test(child.process, drift);
    assert_eq!(
        unsafe { discovery_wire(runtime, &pm, cursor) }.err(),
        Some(KernelStatus::OperationDenied)
    );
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table(starts[0].process)
            .unwrap()
            .snapshot_id(),
        cached
    );
    unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .replace_terminal_context_for_test(child.process, old);
    assert_eq!(
        unsafe { discovery_wire(runtime, &pm, cursor) }
            .unwrap()
            .target(),
        Ok(Some(acquired))
    );
}

#[test]
fn canonical_pm_discovery_joins_current_membership_workspace_and_original_terminal_lease() {
    let (storage, starts) = ready();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
    let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
    let (child, _backings) = unsafe { discovery_child(runtime, publication, starts) };
    let current = unsafe { resume_genuine_runtime_thread(runtime, publication, child) };
    let snapshot = || unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[0].process).unwrap().snapshot_id();
    let before = snapshot();
    assert!(unsafe { discovery_wire(runtime, &current, u32::MAX) }.is_err());
    assert_eq!(snapshot(), before);
    assert!(unsafe { FormalRuntime::discover_formal_ordinary_pm_reclaim_target(
        runtime, &current, usize::MAX) }.is_err());
    assert_eq!(snapshot(), before);
    let pm = unsafe { discovery_child_exit(storage.0, &current) };
    assert_eq!(pm.process(), starts[0].process);
    let cursor = child.process.slot as usize;
    assert!(unsafe { FormalRuntime::discover_formal_ordinary_pm_reclaim_target(
        runtime, &current, cursor) }.is_err());
    assert_eq!(snapshot(), before);
    let term = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .reclaim_termination_at(cursor).unwrap().1.copied().unwrap();
    let next = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .reclaim_termination_at(cursor).unwrap().0;
    // Full workspace generation, actual Root membership, and lease lineage each precede
    // cache lookup. Assembly-only drift remains a valid Core System subject/package pair.
    let context = term.context.unwrap();
    let reject_drift = |expected_snapshot| { for case in 0..3 {
        let mut drift = context;
        match case {
            0 => drift.workspace.generation = context.workspace.generation + 1,
            1 => drift.subject = starts[4].context.subject,
            2 => {
                let crate::lifecycle::ExecutionSubject::System { assembly, package_instance } = context.subject
                    else { panic!() };
                drift.subject = crate::lifecycle::ExecutionSubject::System {
                    assembly: crate::lifecycle::AssemblyRevision::new(assembly.raw() + 1).unwrap(),
                    package_instance,
                };
            }
            _ => unreachable!(),
        }
        let old = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
            .replace_terminal_context_for_test(child.process, drift);
        assert!(unsafe { FormalRuntime::discover_formal_ordinary_pm_reclaim_target(
            runtime, &pm, cursor) }.is_err());
        assert_eq!(snapshot(), expected_snapshot);
        unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
            .replace_terminal_context_for_test(child.process, old);
    } };
    reject_drift(before);
    let objects = unsafe { &mut *FormalRuntime::objects_ptr(runtime) };
    let buffer = objects.mint_buffer(&[0]).unwrap();
    let grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ,
        Deadline::new(1_800, 9), 16, 1), objects.current_revocation(buffer).unwrap());
    let mut pressure = Vec::new();
    loop {
        if !pressure.is_empty() { objects.retain(buffer).unwrap(); }
        match unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table_mut(starts[0].process).unwrap().issue(buffer, grant) {
            Ok(raw) => pressure.push(raw),
            Err(KernelStatus::HandleTableFull) => { objects.release(buffer); break; }
            other => panic!("original table pressure: {other:?}"),
        }
    }
    let full = snapshot();
    let wire_full = unsafe { discovery_wire(runtime, &pm, cursor as u32) }.unwrap();
    assert_eq!(wire_full.next_cursor(), next.map(|index| index as u32));
    assert_eq!(wire_full.target(), Err(KernelStatus::HandleTableFull));
    assert_eq!(snapshot(), full);
    assert_eq!(unsafe { FormalRuntime::discover_formal_ordinary_pm_reclaim_target(
        runtime, &pm, cursor) }, Ok((next, Err(KernelStatus::HandleTableFull))));
    assert_eq!(snapshot(), full);
    unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table_mut(starts[0].process).unwrap()
        .close(pressure.pop().unwrap(), unsafe { &mut *FormalRuntime::objects_ptr(runtime) }).unwrap();
    let issued = unsafe { FormalRuntime::discover_formal_ordinary_pm_reclaim_target(
        runtime, &pm, cursor) }.unwrap();
    let (raw, epoch) = issued.1.unwrap().unwrap();
    assert_eq!(epoch, term.lifecycle_epoch);
    let cached = snapshot();
    assert_eq!(unsafe { FormalRuntime::discover_formal_ordinary_pm_reclaim_target(
        runtime, &pm, cursor) }, Ok(issued));
    assert_eq!(snapshot(), cached);
    reject_drift(cached);
    assert_eq!(unsafe { FormalRuntime::discover_formal_ordinary_pm_reclaim_target(
        runtime, &pm, usize::MAX) }, Err(KernelStatus::InvalidDescriptor));
    assert_eq!(snapshot(), cached);
    // A real Root Life freeze without the ledger transaction intentionally tears the
    // aggregate. A System-looking Root must not become an ordinary grant candidate.
    let root = starts[4];
    let mut prepared = MaybeUninit::uninit();
    unsafe { (&*FormalRuntime::lifecycle_ptr(runtime)).prepare_d90_exit_freeze_without_child_abort_into(
        &*FormalRuntime::fault_ptr(runtime), root.process, crate::lifecycle::FORMAL_EXIT_OPERATION,
        crate::lifecycle::TerminationCause::Fault, crate::lifecycle::TerminationActor::Kernel,
        13, &*FormalRuntime::waits_ptr(runtime), prepared.as_mut_ptr()) }.unwrap();
    unsafe { (&mut *FormalRuntime::lifecycle_ptr(runtime))
        .commit_d90_exit_freeze_without_child_abort_in_place(&mut *FormalRuntime::fault_ptr(runtime),
            prepared.assume_init_mut(), &mut *FormalRuntime::waits_ptr(runtime)) };
    unsafe { FormalRuntime::validate_formal_current_pm_trap(runtime) }.unwrap();
    let mut drift = root.context;
    let crate::lifecycle::ExecutionSubject::System { assembly, .. } = context.subject else { panic!() };
    drift.subject = crate::lifecycle::ExecutionSubject::System {
        assembly, package_instance: root.context.package_instance,
    };
    let old = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .replace_terminal_context_for_test(root.process, drift);
    assert_eq!(unsafe { FormalRuntime::discover_formal_ordinary_pm_reclaim_target(
        runtime, &pm, root.process.slot as usize) }, Err(KernelStatus::OperationDenied));
    assert_eq!(snapshot(), cached);
    unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .replace_terminal_context_for_test(root.process, old);
    assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[0].process).unwrap()
        .resolve(raw, HandleType::Process, Rights::NONE).unwrap().object, child.process);
    for raw in pressure {
        unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table_mut(starts[0].process).unwrap()
            .close(raw, unsafe { &mut *FormalRuntime::objects_ptr(runtime) }).unwrap();
    }
}

#[test]
fn canonical_pm_discovers_real_uncached_completion_after_physical_retirement_and_excludes_ack() {
    let (storage, starts) = ready();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
    let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
    let (child, backings) = unsafe { discovery_child(runtime, publication, starts) };
    let current = unsafe { resume_genuine_runtime_thread(runtime, publication, child) };
    let pm = unsafe { discovery_child_exit(storage.0, &current) };
    assert_eq!(pm.process(), starts[0].process);
    let cursor = child.process.slot as usize;
    let term = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .reclaim_termination_at(cursor).unwrap().1.copied().unwrap();
    let (source, wait) = unsafe { park_genuine_runtime_current(runtime, publication, &pm) };
    assert!(unsafe { FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime) }.unwrap());
    backings();
    assert!(unsafe { FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime) }.unwrap());
    let space = ObjectRef::new(HandleType::AddressSpace, child.address_space.slot,
        child.address_space.generation).unwrap();
    assert!(unsafe { &*FormalRuntime::memory_control_ptr(runtime) }
        .ordinary_address_space_owner(space).unwrap().is_none());
    assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.address_space_phase(space),
        Ok(crate::lifecycle::AddressSpacePhase::Reclaimed));
    assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .completion_ref(child.process).unwrap().termination, term);
    let generation = unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }
        .preflight_user_execution_admission().unwrap();
    let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
    let preview = waits.preflight_publish_readiness_batch::<1>(&[(source, 1, false)]).unwrap();
    let mut future = unsafe { &*publication }.preflight_formal_future_wake_batch(&preview).unwrap();
    assert_eq!(future.wakes().as_slice(), &[wait]);
    let target = unsafe { &*publication }.preflight_formal_next_ready_target_after_future_wake(
        &future, |target| unsafe { FormalRuntime::formal_scheduler_target_available(runtime,
            target.process, target.thread, None, Some(generation)) }).unwrap();
    assert_eq!(target.process, starts[0].process);
    let resume = unsafe { &*publication }
        .preflight_formal_resumable_resume_target_after_future_wake(target, &future).unwrap();
    let mut switch = unsafe { FormalRuntime::preflight_formal_resumable_wait_resume_after_idle_generation(
        runtime, generation, target.process, target.thread, target.address_space_satp, 1) }.unwrap();
    assert_eq!(waits.commit_publish_readiness_batch(preview).as_slice(), &[wait]);
    unsafe { &mut *publication }.commit_formal_future_wake_batch_in_place(waits, &mut future);
    unsafe { FormalRuntime::commit_formal_address_space_switch_in_place(runtime, &mut switch,
        |satp| assert_eq!(satp, Some(pm.address_space_satp()))) };
    let pm = unsafe { &mut *publication }.commit_formal_resumable_target_running(resume);
    let wire_first = unsafe { discovery_wire(runtime, &pm, cursor as u32) }.unwrap();
    let first = unsafe { FormalRuntime::discover_formal_ordinary_pm_reclaim_target(runtime, &pm, cursor) }.unwrap();
    let (raw, epoch) = first.1.unwrap().unwrap();
    let wire_target = wire_first.target().unwrap().unwrap();
    assert_eq!(wire_first.next_cursor(), first.0.map(|index| index as u32));
    assert_eq!(
        (wire_target.process(), wire_target.lifecycle_epoch()),
        (raw, epoch.raw())
    );
    assert_eq!(epoch, term.lifecycle_epoch);
    let cached = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[0].process).unwrap().snapshot_id();
    assert_eq!(unsafe { FormalRuntime::discover_formal_ordinary_pm_reclaim_target(runtime, &pm, cursor) }, Ok(first));
    unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .acknowledge_completion(child.process, term.exit).unwrap();
    assert_eq!(unsafe { FormalRuntime::discover_formal_ordinary_pm_reclaim_target(runtime, &pm, cursor) },
        Ok((first.0, Ok(None))));
    assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[0].process).unwrap().snapshot_id(), cached);
    assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[0].process).unwrap()
        .resolve(raw, HandleType::Process, Rights::NONE).unwrap().object, child.process);
    // Actual non-foundation RNG loss remains Active and is a valid canonical Root skip.
    // Only the approved foundation Audit loss makes this generation Unhealthy.
    for (root, foundation) in [(starts[4], false), (starts[2], true)] {
        assert_eq!(unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }
            .root_is_foundation(root.process), Ok(foundation));
        let mut endpoints = crate::endpoint::EndpointAuthority::new(
        unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
        unsafe { &mut *FormalRuntime::waits_ptr(runtime) });
        let loss = crate::boot_start::prepare_ordinary_boot_root_exit_d90(
        unsafe { &*FormalRuntime::boot_generation_ptr(runtime) },
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }, &endpoints,
        unsafe { &*FormalRuntime::fault_ptr(runtime) }, root.process,
        crate::lifecycle::FORMAL_EXIT_OPERATION, crate::lifecycle::TerminationCause::Fault,
        crate::lifecycle::TerminationActor::Kernel, 13).unwrap();
        crate::boot_start::commit_prevalidated_ordinary_boot_root_d90(
        unsafe { &mut *FormalRuntime::boot_generation_ptr(runtime) },
        unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }, &mut endpoints,
        unsafe { &mut *FormalRuntime::fault_ptr(runtime) }, loss);
        drop(endpoints);
        if !foundation {
            assert_eq!(unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }.phase(),
                crate::boot_generation_ledger::BootGenerationPhase::Active);
            assert!(unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }
                .health().unwrap().unhealthy.is_none());
            let next = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
                .reclaim_termination_at(root.process.slot as usize).unwrap().0;
            assert_eq!(unsafe { FormalRuntime::discover_formal_ordinary_pm_reclaim_target(
                runtime, &pm, root.process.slot as usize) }, Ok((next, Ok(None))));
            assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
                .process_handle_table(starts[0].process).unwrap().snapshot_id(), cached);
        }
    }
    assert_eq!(unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }.phase(),
        crate::boot_generation_ledger::BootGenerationPhase::Unhealthy);
    assert!(matches!(unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }
        .health().unwrap().unhealthy,
        Some(crate::boot_generation_ledger::BootGenerationFirstFailure::Root { root_index: 2, .. })));
    let health_error = unsafe { FormalRuntime::validate_formal_current_pm_trap(runtime) }
        .err()
        .expect("original Active current gate rejects actual Root loss");
    assert_eq!(
        unsafe { FormalRuntime::discover_formal_ordinary_pm_reclaim_target(runtime, &pm, cursor) },
        Err(health_error)
    );
    assert_eq!(
        unsafe { discovery_wire(runtime, &pm, cursor as u32) }.err(),
        Some(health_error)
    );
    assert_eq!(
        unsafe {
            FormalRuntime::discover_formal_ordinary_pm_reclaim_target(runtime, &pm, usize::MAX)
        },
        Err(health_error)
    );
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table(starts[0].process)
            .unwrap()
            .snapshot_id(),
        cached
    );
}

unsafe fn observation_prepare_child(
    runtime: *mut FormalRuntime,
    starts: [StartFact; 9],
) -> (crate::lifecycle::PreparedLaunch, ObjectRef, impl FnOnce()) {
    let issuer = (&*FormalRuntime::lifecycle_ptr(runtime))
        .process_handle_table(starts[8].process)
        .unwrap()
        .resolve(
            shared::system_boot::m1_system_assembler_launch_issuer_handle(),
            HandleType::LaunchAuthority,
            Rights::from_bits(shared::kernel_abi::LAUNCH_AUTHORITY_RIGHT_NARROW_SYSTEM),
        )
        .unwrap()
        .object;
    crate::lifecycle::prepare_runtime_ordinary_staged_child_for_test(runtime, starts[8], issuer)
}

unsafe fn observation_acquire(
    runtime: *mut FormalRuntime,
    pm: &FormalFirstVuExecution,
    permit: RawHandle,
) -> runtime_native::trap::StartTargetProcessResult {
    let result = FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
        runtime,
        pm,
        request(permit),
        || Ok(observed_now(runtime, 1_006)),
    )
    .unwrap();
    runtime_native::trap::StartTargetProcessResult::from_call_success(
        runtime_native::trap::KernelCallSuccess::from_result_words(result.words).unwrap(),
    )
    .unwrap()
}

unsafe fn observation_rejects_control_epoch(
    runtime: *mut FormalRuntime,
    pm: &FormalFirstVuExecution,
    raw: RawHandle,
    space: crate::lifecycle::AddressSpaceId,
) {
    let before = (&*FormalRuntime::lifecycle_ptr(runtime))
        .process_handle_table(pm.process())
        .unwrap()
        .snapshot_id();
    let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
    let epoch = (&*FormalRuntime::boot_generation_ptr(runtime))
        .retained_mm_memory_control_fact()
        .unwrap()
        .control_epoch();
    let original = (&mut *FormalRuntime::memory_control_ptr(runtime))
        .replace_ordinary_control_epoch_for_test(object, epoch + 1);
    assert_eq!(original, epoch);
    assert_eq!(
        FormalRuntime::observe_formal_ordinary_pm_reclaim_target(runtime, pm, raw),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(
        (&*FormalRuntime::lifecycle_ptr(runtime))
            .process_handle_table(pm.process())
            .unwrap()
            .snapshot_id(),
        before
    );
    assert_eq!(
        (&mut *FormalRuntime::memory_control_ptr(runtime))
            .replace_ordinary_control_epoch_for_test(object, original),
        epoch + 1
    );
}

unsafe fn observation_rejects_unstarted_epoch(
    runtime: *mut FormalRuntime,
    pm: &FormalFirstVuExecution,
    raw: RawHandle,
    process: ObjectRef,
    epoch: crate::lifecycle::LifecycleEpoch,
) {
    let before = (&*FormalRuntime::lifecycle_ptr(runtime))
        .process_handle_table(pm.process())
        .unwrap()
        .snapshot_id();
    let phase = (&*FormalRuntime::lifecycle_ptr(runtime))
        .process_lifecycle(process)
        .unwrap();
    let torn = crate::lifecycle::LifecycleEpoch::new(epoch.raw() + 1).unwrap();
    assert_eq!(
        (&mut *FormalRuntime::lifecycle_ptr(runtime))
            .replace_ordinary_unstarted_epoch_for_test(process, torn),
        epoch
    );
    assert_eq!(
        FormalRuntime::observe_formal_ordinary_pm_reclaim_target(runtime, pm, raw),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(
        (&*FormalRuntime::lifecycle_ptr(runtime)).process_lifecycle(process),
        Ok(phase)
    );
    assert_eq!(
        (&*FormalRuntime::lifecycle_ptr(runtime))
            .process_handle_table(pm.process())
            .unwrap()
            .snapshot_id(),
        before
    );
    assert_eq!(
        (&mut *FormalRuntime::lifecycle_ptr(runtime))
            .replace_ordinary_unstarted_epoch_for_test(process, epoch),
        torn
    );
}

// Publish the original wait and execute the original VM/publication resume transaction.
// Hardware SATP remains a Host callback, as in the existing genuine-current fixture.
unsafe fn observation_resume_parked_pm(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    source: crate::wait::WaitSourceId,
    wait: WaitId,
    pm: &FormalFirstVuExecution,
) -> FormalFirstVuExecution {
    let generation = (&*FormalRuntime::boot_generation_ptr(runtime))
        .preflight_user_execution_admission()
        .unwrap();
    let waits = &mut *FormalRuntime::waits_ptr(runtime);
    let preview = waits
        .preflight_publish_readiness_batch::<1>(&[(source, 1, false)])
        .unwrap();
    let mut future = (&*publication)
        .preflight_formal_future_wake_batch(&preview)
        .unwrap();
    assert_eq!(future.wakes().as_slice(), &[wait]);
    let target = (&*publication)
        .preflight_formal_next_ready_target_after_future_wake(&future, |target| {
            FormalRuntime::formal_scheduler_target_available(
                runtime,
                target.process,
                target.thread,
                None,
                Some(generation),
            )
        })
        .unwrap();
    assert_eq!(target.process, pm.process());
    let resume = (&*publication)
        .preflight_formal_resumable_resume_target_after_future_wake(target, &future)
        .unwrap();
    let mut switch = FormalRuntime::preflight_formal_resumable_wait_resume_after_idle_generation(
        runtime,
        generation,
        target.process,
        target.thread,
        target.address_space_satp,
        1,
    )
    .unwrap();
    assert_eq!(
        waits.commit_publish_readiness_batch(preview).as_slice(),
        &[wait]
    );
    (&mut *publication).commit_formal_future_wake_batch_in_place(waits, &mut future);
    FormalRuntime::commit_formal_address_space_switch_in_place(runtime, &mut switch, |satp| {
        assert_eq!(satp, Some(pm.address_space_satp()))
    });
    (&mut *publication).commit_formal_resumable_target_running(resume)
}

#[test]
fn canonical_pm_reclaim_observation_keeps_one_raw_through_physical_retirement_and_ack_history() {
    exercise_pm_completion_history(false);
}

#[test]
fn native_pm_completion_ack_retries_across_slot_reuse_and_replacement() {
    exercise_pm_completion_history(true);
}

fn exercise_pm_completion_history(native_completion: bool) {
    use crate::lifecycle::{LifecycleEpoch, ProcessLifecycle};
    let (storage, starts) = ready();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
    let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
    let acquire = move |permit| unsafe {
        let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
        let acquired = observation_acquire(runtime, &pm, permit);
        let life = &*FormalRuntime::lifecycle_ptr(runtime);
        let process = life
            .process_handle_table(pm.process())
            .unwrap()
            .resolve(acquired.process(), HandleType::Process, Rights::NONE)
            .unwrap()
            .object;
        let epoch = LifecycleEpoch::new(acquired.lifecycle_epoch()).unwrap();
        let expected = (ProcessLifecycle::Prepared, epoch, None);
        assert_eq!(
            FormalRuntime::observe_formal_ordinary_pm_reclaim_target(
                runtime,
                &pm,
                acquired.process()
            ),
            Ok(expected)
        );
        let crate::lifecycle::OrdinaryReclaimTargetObservation::Prepared { address_space, .. } =
            life.ordinary_reclaim_target_observation(pm.process(), acquired.process())
                .unwrap()
        else {
            panic!()
        };
        observation_rejects_control_epoch(runtime, &pm, acquired.process(), address_space);
        observation_rejects_unstarted_epoch(runtime, &pm, acquired.process(), process, epoch);
        let object = ObjectRef::new(
            HandleType::AddressSpace,
            address_space.slot,
            address_space.generation,
        )
        .unwrap();
        let authority = (&*FormalRuntime::memory_control_ptr(runtime))
            .ordinary_creator_authority_for_test(object);
        let snapshot = (&*FormalRuntime::lifecycle_ptr(runtime))
            .process_handle_table(pm.process())
            .unwrap()
            .snapshot_id();
        // Approved M1 admits one child LA, so a second simultaneous genuine Prepared
        // owner is not a legal fixture. This single-field tear tests the association;
        // it does not independently reproduce a two-owner substitution bypass.
        let original = (&mut *FormalRuntime::lifecycle_ptr(runtime))
            .replace_ordinary_prepared_permit_process_for_test(process, starts[8].process);
        assert_eq!(original, process);
        assert!(matches!((&*FormalRuntime::lifecycle_ptr(runtime))
            .ordinary_reclaim_target_observation(pm.process(), acquired.process()).unwrap(),
            crate::lifecycle::OrdinaryReclaimTargetObservation::Prepared { process: found, .. }
                if found == process));
        assert_eq!(
            FormalRuntime::observe_formal_ordinary_pm_reclaim_target(
                runtime,
                &pm,
                acquired.process()
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            (&*FormalRuntime::lifecycle_ptr(runtime))
                .process_handle_table(pm.process())
                .unwrap()
                .snapshot_id(),
            snapshot
        );
        assert_eq!(
            (&mut *FormalRuntime::lifecycle_ptr(runtime))
                .replace_ordinary_prepared_permit_process_for_test(process, original),
            starts[8].process
        );
        assert_eq!(
            FormalRuntime::observe_formal_ordinary_pm_reclaim_target(
                runtime,
                &pm,
                acquired.process()
            ),
            Ok(expected)
        );
        (acquired, pm, permit, authority)
    };
    let (child, backings, _, (acquired, pm, permit, authority)) =
        unsafe { discovery_child_before_commit(runtime, publication, starts, acquire) };
    let raw = acquired.process();
    let epoch = child.lifecycle_epoch;
    let observe = |pm: &FormalFirstVuExecution| unsafe {
        FormalRuntime::observe_formal_ordinary_pm_reclaim_target(runtime, pm, raw)
    };
    assert_eq!(observe(&pm), Ok((ProcessLifecycle::Live, epoch, None)));
    unsafe {
        observation_rejects_control_epoch(runtime, &pm, raw, child.address_space);
        // The original typed Close releases the Permit observation, not the transferred AS.
        let life = &mut *FormalRuntime::lifecycle_ptr(runtime);
        let close = life
            .preflight_ordinary_start_permit_owned_close(
                pm.process(),
                permit,
                KernelStatus::Cancelled,
            )
            .unwrap();
        life.revalidate_ordinary_start_permit_owned_close(&close)
            .unwrap();
        let permit_object = life
            .process_handle_table(pm.process())
            .unwrap()
            .resolve(permit, HandleType::StartPermit, Rights::NONE)
            .unwrap()
            .object;
        let waits = &mut *FormalRuntime::waits_ptr(runtime);
        let source = life
            .resolve_ordinary_start_permit_wait_source(
                permit_object,
                shared::kernel_abi::START_PERMIT_READY_MASK,
            )
            .unwrap();
        waits.preflight_destroy_unregistered_source(source).unwrap();
        let terminal = life
            .preflight_ordinary_start_permit_wait_terminal(permit_object, waits)
            .unwrap();
        // Keep the original intrinsic-source terminal publication/destruction composite.
        assert!(life
            .commit_ordinary_start_permit_owned_close_with_terminal(close, &mut *FormalRuntime::objects_ptr(runtime), |life, permit, _| {
                let mut wakes = WakeBatch::new();
                life.commit_ordinary_start_permit_wait_terminal(waits, terminal, &mut wakes);
                assert!(wakes.as_slice().is_empty());
                let destroy = life
                    .preflight_ordinary_start_permit_wait_destroy(permit, waits)
                    .unwrap();
                assert!(life
                    .commit_ordinary_start_permit_wait_destroy(waits, destroy)
                    .as_slice()
                    .is_empty());
            })
            .is_none());
    }
    assert_eq!(observe(&pm), Ok((ProcessLifecycle::Live, epoch, None)));
    let (source, wait) = unsafe { park_genuine_runtime_current(runtime, publication, &pm) };
    let current = unsafe { resume_genuine_runtime_thread(runtime, publication, child) };
    assert!(
        observe(&pm).is_err(),
        "an old PM tuple cannot replace the actual current child"
    );
    let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
    let preview = waits
        .preflight_publish_readiness_batch::<1>(&[(source, 1, false)])
        .unwrap();
    let mut future = unsafe { &*publication }
        .preflight_formal_future_wake_batch(&preview)
        .unwrap();
    assert_eq!(future.wakes().as_slice(), &[wait]);
    assert_eq!(
        waits.commit_publish_readiness_batch(preview).as_slice(),
        &[wait]
    );
    unsafe { &mut *publication }.commit_formal_future_wake_batch_in_place(waits, &mut future);
    let pm = unsafe { discovery_child_exit(storage.0, &current) };
    let term = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .termination_fact(child.process)
        .unwrap();
    assert_eq!(
        observe(&pm),
        Ok((ProcessLifecycle::ExitPending, epoch, Some(term.exit)))
    );
    unsafe {
        observation_rejects_control_epoch(runtime, &pm, raw, child.address_space);
    }
    let context = term.context.unwrap();
    let mut drift = context;
    let crate::lifecycle::ExecutionSubject::System {
        assembly,
        package_instance,
    } = context.subject
    else {
        panic!()
    };
    drift.subject = crate::lifecycle::ExecutionSubject::System {
        assembly: crate::lifecycle::AssemblyRevision::new(assembly.raw() + 1).unwrap(),
        package_instance,
    };
    unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .replace_terminal_context_for_test(child.process, drift);
    assert_eq!(observe(&pm), Err(KernelStatus::StalePermit));
    drift = context;
    drift.workspace.generation += 1;
    unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .replace_terminal_context_for_test(child.process, drift);
    assert_eq!(observe(&pm), Err(KernelStatus::OperationDenied));
    unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .replace_terminal_context_for_test(child.process, context);
    let (source, wait) = unsafe { park_genuine_runtime_current(runtime, publication, &pm) };
    assert!(
        unsafe { FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime) }.unwrap()
    );
    let pm = unsafe { observation_resume_parked_pm(runtime, publication, source, wait, &pm) };
    assert_eq!(
        observe(&pm),
        Ok((ProcessLifecycle::Reclaiming, epoch, Some(term.exit)))
    );
    unsafe {
        observation_rejects_control_epoch(runtime, &pm, raw, child.address_space);
    }
    let (source, wait) = unsafe { park_genuine_runtime_current(runtime, publication, &pm) };
    backings();
    assert!(
        unsafe { FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime) }.unwrap()
    );
    let pm = unsafe { observation_resume_parked_pm(runtime, publication, source, wait, &pm) };
    let space = ObjectRef::new(
        HandleType::AddressSpace,
        child.address_space.slot,
        child.address_space.generation,
    )
    .unwrap();
    assert!(unsafe { &*FormalRuntime::memory_control_ptr(runtime) }
        .ordinary_address_space_owner(space)
        .unwrap()
        .is_none());
    let completed = (ProcessLifecycle::Completed, epoch, Some(term.exit));
    assert_eq!(observe(&pm), Ok(completed));
    let snapshot = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(pm.process())
        .unwrap()
        .snapshot_id();
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .completion_acknowledged(child.process, term.exit),
        Ok(false)
    );
    assert_eq!(observe(&pm), Ok(completed));
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .completion_acknowledged(child.process, term.exit),
        Ok(false)
    );
    let ack_deadline = Cell::new(1_800);
    let ack_now = Cell::new(1_007);
    let native_ack = || unsafe {
        let exact_ack = runtime_native::trap::TrapCall::acknowledge_process_completion(raw, term.exit.raw(),
            AbsoluteDeadline::new(ack_deadline.get(), 9)).unwrap();
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
            shared::kernel_abi::decode_request(exact_ack.call() as u64, exact_ack.words()).unwrap()
            else { panic!(); };
        dispatch_formal_ordinary_pm_reclaim_with_clock(runtime, publication, &pm, request,
            || Ok(observed_now(runtime, ack_now.get())))
    };
    if native_completion {
        // The first ACK committed but its reply is lost. Reuse must preserve exact retry.
        assert_eq!(native_ack().unwrap().words, [0, 0, 0, 0]);
    } else {
        unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
            .acknowledge_completion(child.process, term.exit).unwrap();
    }
    assert_eq!(observe(&pm), Ok(completed));
    // ACK frees the Process slot. The original terminal typed LA Close independently
    // releases the approved issuer's one-child budget before a new launch.
    let authority_raw = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[8].process)
        .unwrap()
        .unique_occupied_handle_for_object(authority)
        .unwrap()
        .unwrap()
        .0;
    unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .close_local_system_launch_authority(starts[8].process, authority_raw)
        .unwrap();
    assert_eq!(observe(&pm), Ok(completed));
    let (replacement, _, replacement_backings) =
        unsafe { observation_prepare_child(runtime, starts) };
    let replacement_process = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(starts[8].process)
        .unwrap()
        .resolve(replacement.process, HandleType::Process, Rights::NONE)
        .unwrap()
        .object;
    assert_eq!(replacement_process.slot, child.process.slot);
    assert_eq!(replacement_process.generation, child.process.generation + 1);
    assert_eq!(observe(&pm), Ok(completed));
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table(pm.process())
            .unwrap()
            .snapshot_id(),
        snapshot
    );
    if native_completion {
        assert_eq!(native_ack().unwrap().words, [0, 0, 0, 0], "same old tombstone after slot reuse");
        // The existing move fixture intentionally leaves StartOrdinary's invocation pending.
        // Finish that actual first business transaction before a second request: its approved
        // per-caller inflight limit remains unchanged (the failed v2 diagnosis is retained).
        unsafe {
            let life = &mut *FormalRuntime::lifecycle_ptr(runtime);
            let (caller, provider) = life.live_tables_mut(starts[8].process, pm.process()).unwrap();
            let reply = provider.unique_occupied_capability(HandleType::Reply, Rights::NONE).unwrap().object;
            let reply = provider.unique_occupied_handle_for_object(reply).unwrap().unwrap().0;
            let invocation = caller.unique_occupied_capability(HandleType::Invocation, Rights::NONE).unwrap().object;
            let invocation = caller.unique_occupied_handle_for_object(invocation).unwrap().unwrap().0;
            let mut ipc = IpcAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
                &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::replies_ptr(runtime),
                &mut *FormalRuntime::waits_ptr(runtime));
            let result = ipc.reply(provider, caller, &mut *FormalRuntime::objects_ptr(runtime), reply,
                crate::ipc_core::ReplyRequest { provider: pm.process(), now: Deadline::new(1_007, 9),
                    provider_status: 0, inline: [shared::process_service::StartOrdinaryStatus::Started as u64, 0],
                    descriptor: RawHandle::INVALID, attachment_count: 0 }).unwrap();
            assert_eq!(result.invocation_status, KernelStatus::Success);
            assert!(result.wakes.as_slice().is_empty());
            ipc.take_result(caller, &mut *FormalRuntime::objects_ptr(runtime), invocation, Deadline::new(1_007, 9)).unwrap();
            ipc.close_invocation_handle(caller, &mut *FormalRuntime::objects_ptr(runtime), invocation).unwrap();
        }
        let next_permit = unsafe { move_to_pm(runtime, publication, starts, replacement.permit) };
        let _replacement_acquired = unsafe { observation_acquire(runtime, &pm, next_permit) };
        unsafe { stage_actual_initial_pair(runtime, &pm, next_permit); }
        let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
        let crate::lifecycle::OrdinaryStartCommitAttempt::FailurePending(pending) = {
            let mut routed = crate::endpoint::NamespaceObjectRouter::new(
                unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
                unsafe { &mut *FormalRuntime::objects_ptr(runtime) });
            life.preflight_ordinary_owned_start_commit(pm.process(), next_permit,
                &mut routed, Deadline::new(1_901, 9))
        }.unwrap() else { panic!("actual expired Prepared enters unpublished rollback"); };
        let permit_object = life.process_handle_table(pm.process()).unwrap()
            .resolve(next_permit, HandleType::StartPermit, Rights::NONE).unwrap().object;
        let terminal = life.preflight_ordinary_start_permit_wait_terminal(permit_object,
            unsafe { &*FormalRuntime::waits_ptr(runtime) }).unwrap();
        let next_term = life.commit_ordinary_start_failed_attempt(pending).termination();
        let mut wakes = WakeBatch::new();
        life.commit_ordinary_start_permit_wait_terminal(unsafe { &mut *FormalRuntime::waits_ptr(runtime) }, terminal, &mut wakes);
        assert!(wakes.as_slice().is_empty());
        // Same original failure tail as Runtime StartCommit, including unpublished VM
        // rollback preparation. Core FailurePending alone is deliberately not that receipt.
        unsafe { FormalRuntime::prepare_ordinary_start_failed_target_reclaim(runtime, permit_object) }.unwrap();
        let (source, wait) = unsafe { park_genuine_runtime_current(runtime, publication, &pm) };
        assert!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.execution_inactive());
        replacement_backings();
        assert!(unsafe { FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime) }.unwrap());
        let resumed = unsafe { observation_resume_parked_pm(runtime, publication, source, wait, &pm) };
        assert_eq!(resumed.process(), pm.process());
        let life = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
        let next_completion = life.completion_record(replacement_process).unwrap();
        assert_eq!(next_completion.termination, next_term);
        ack_now.set(1_902);
        assert_eq!(native_ack().err(), Some(KernelStatus::DeadlineExceeded));
        ack_deadline.set(2_500); // canonical attempt expiry may refresh only the deadline
        let before = life.reclaim_progress_sequence(replacement_process, next_term.exit).unwrap();
        let handles = life.process_handle_table(pm.process()).unwrap().snapshot_id();
        assert_eq!(native_ack().unwrap().words, [0, 1, replacement_process.generation as u64, 0],
            "strictly newer actual bound history is a read-only nonACK observation");
        assert_eq!(life.completion_acknowledged(replacement_process, next_term.exit), Ok(false));
        assert_eq!(life.reclaim_progress_sequence(replacement_process, next_term.exit), Ok(before));
        assert_eq!(life.process_handle_table(pm.process()).unwrap().snapshot_id(), handles);
        // Old Life exact ACK remains stale. Native did not reinterpret it as ACK success.
        assert_eq!(unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
            .acknowledge_completion(child.process, term.exit), Err(KernelStatus::StaleHandle));
        let close = runtime_native::trap::TrapCall::close_process_coordinator(raw).unwrap();
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
            shared::kernel_abi::decode_request(close.call() as u64, close.words()).unwrap() else { panic!(); };
        unsafe { FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(runtime, &pm,
            request, || panic!("original local Coord Close has no Clock")) }.unwrap();
        let life = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
        assert_eq!(life.process_handle_table(pm.process()).unwrap().resolve(raw, HandleType::Process, Rights::NONE),
            Err(KernelStatus::StaleHandle));
        assert_eq!(life.completion_acknowledged(replacement_process, next_term.exit), Ok(false));
        assert_eq!(life.completion_record(replacement_process).unwrap(), next_completion,
            "closing the old local observation cannot ACK or change replacement completion");
        return;
    }
    let close = CapInvokeRequest {
        target: raw,
        control: CapInvokeControl::new(
            shared::kernel_abi::META_OPERATION_CLOSE,
            InvokeMode::Blocking,
            0,
            0,
        )
        .unwrap(),
        deadline: AbsoluteDeadline::new(0, 0),
        inline_words: [0; 2],
        descriptor: RawHandle::INVALID,
    };
    unsafe {
        FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(
            runtime,
            &pm,
            close,
            || panic!("typed Coord Close has no Clock"),
        )
    }
    .unwrap();
    let closed = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(pm.process())
        .unwrap()
        .snapshot_id();
    assert!(observe(&pm).is_err());
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table(pm.process())
            .unwrap()
            .snapshot_id(),
        closed
    );
}

#[test]
fn canonical_pm_commit_attempt_deadline_is_effect_free_and_consumed_replay_keeps_identity() {
    use crate::lifecycle::ProcessLifecycle;
    use runtime_native::trap::{KernelCallError, StartCommitResult};
    let (storage, starts) = ready();
    unsafe {
        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
        let (prepared, authority, _backings) = observation_prepare_child(runtime, starts);
        let process = (&*FormalRuntime::lifecycle_ptr(runtime))
            .process_handle_table(starts[8].process).unwrap()
            .resolve(prepared.process, HandleType::Process, Rights::NONE).unwrap().object;
        let permit = move_to_pm(runtime, publication, starts, prepared.permit);
        let mut pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
        let acquired = observation_acquire(runtime, &pm, permit);
        stage_actual_initial_pair(runtime, &pm, permit);
        let life = &*FormalRuntime::lifecycle_ptr(runtime);
        assert_eq!(life.process_handle_table(pm.process()).unwrap()
            .resolve(acquired.process(), HandleType::Process, Rights::NONE).unwrap().object, process);
        let object = life.process_handle_table(pm.process()).unwrap()
            .resolve(permit, HandleType::StartPermit, Rights::NONE).unwrap().object;
        let space = life.ordinary_start_permit_owned_retained_space(
            pm.process(), object).unwrap().unwrap();
        let space_object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
        let source = life.resolve_ordinary_start_permit_wait_source(object,
            shared::kernel_abi::START_PERMIT_READY_MASK).unwrap();
        // Public authority projections only. Parent issuer counters are separately checked
        // by the original genuine lifecycle tests, not sampled from this Runtime's layout.
        let snapshot = || {
            let life = &*FormalRuntime::lifecycle_ptr(runtime);
            let control = &*FormalRuntime::memory_control_ptr(runtime);
            let (_, lease) = control.ordinary_address_space_owner(space_object).unwrap().unwrap();
            ((life.process_handle_table(starts[0].process).unwrap().snapshot_id(),
                life.process_handle_table(starts[8].process).unwrap().snapshot_id()),
                (life.process_lifecycle(process), life.start_fact(process), life.termination_fact(process)),
                (life.authority_usage(authority), life.address_space_phase(space_object), life.address_space_free_pool_pages()),
                ((&*FormalRuntime::waits_ptr(runtime)).source_snapshot(source),
                    lease.is_address_space_owned(), lease.is_closing(), lease.address_space_cleanup_exit()))
        };
        let before = snapshot();
        assert_eq!(before.1.0, Ok(ProcessLifecycle::Prepared));
        for (deadline, expected) in [
            (AbsoluteDeadline::new(1_005, 9), KernelStatus::DeadlineExceeded),
            (AbsoluteDeadline::new(1_006, 9), KernelStatus::DeadlineExceeded),
            (AbsoluteDeadline::new(1_800, 8), KernelStatus::ClockEpochMismatch),
        ] {
            let clocks = Cell::new(0);
            assert_eq!(ordinary_commit_wire(runtime, &pm, permit, deadline, || {
                clocks.set(clocks.get() + 1);
                Ok(observed_now(runtime, 1_006))
            }), Err(KernelCallError::Kernel(expected)));
            assert_eq!(clocks.get(), 1);
            assert_eq!(snapshot(), before);
        }
        assert_eq!(ordinary_commit_wire(runtime, &pm, permit, AbsoluteDeadline::new(1_800, 9),
            || Err(KernelStatus::WrongState)), Err(KernelCallError::Kernel(KernelStatus::WrongState)));
        assert_eq!(snapshot(), before);
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(mut malformed) =
            shared::kernel_abi::decode_request(
                runtime_native::trap::TrapCall::start_commit(permit, AbsoluteDeadline::new(1_800, 9)).unwrap().call() as u64,
                runtime_native::trap::TrapCall::start_commit(permit, AbsoluteDeadline::new(1_800, 9)).unwrap().words()).unwrap()
            else { panic!() };
        malformed.inline_words[0] = 1;
        assert_eq!(FormalRuntime::dispatch_formal_ordinary_pm_start_commit_with_clock(runtime,
            &pm, malformed, || panic!("bad shape must precede Clock")), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(snapshot(), before);
        let (pm_source, pm_wait) = park_genuine_runtime_current(runtime, publication, &pm);
        let assembler = resume_genuine_runtime_thread(runtime, publication, starts[8]);
        assert_eq!(assembler.process(), starts[8].process);
        assert!(ordinary_commit_wire(runtime, &pm, permit, AbsoluteDeadline::new(1_800, 9),
            || panic!("non-PM current must precede Clock")).is_err());
        assert_eq!((&*FormalRuntime::lifecycle_ptr(runtime)).current_formal_execution().unwrap().process(), assembler.process());
        assert_eq!(snapshot(), before);
        let _assembler_wait = park_genuine_runtime_current(runtime, publication, &assembler);
        pm = observation_resume_parked_pm(runtime, publication, pm_source, pm_wait, &pm);
        let first = ordinary_commit_wire(runtime, &pm, permit, AbsoluteDeadline::new(1_800, 9),
            || Ok(observed_now(runtime, 1_006))).unwrap();
        let fact = (&*FormalRuntime::lifecycle_ptr(runtime)).start_fact(process).unwrap();
        assert_eq!(first, StartCommitResult::Started {
            lifecycle_epoch: fact.lifecycle_epoch.raw(),
            start_commit_sequence: fact.start_commit_sequence,
        });
        let after = snapshot();
        assert_eq!(after.1.0, Ok(ProcessLifecycle::Live));
        // Withhold the first return from an imaginary client. The actual core committed;
        // this is not a hardware lost-reply observation or a PM-server execution.
        assert_eq!(ordinary_commit_wire(runtime, &pm, permit, AbsoluteDeadline::new(1_800, 9),
            || Ok(observed_now(runtime, 1_801))), Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)));
        assert_eq!(snapshot(), after);
        assert_eq!(ordinary_commit_wire(runtime, &pm, permit, AbsoluteDeadline::new(2_000, 9),
            || Ok(observed_now(runtime, 1_901))), Ok(first));
        assert_eq!(snapshot(), after);
        assert_eq!((&*FormalRuntime::lifecycle_ptr(runtime)).start_fact(process), Ok(fact));
        ordinary_commit_lose_audit(runtime, starts);
        let unhealthy = snapshot();
        assert_eq!(ordinary_commit_wire(runtime, &pm, permit, AbsoluteDeadline::new(2_000, 9),
            || Ok(observed_now(runtime, 1_902))), Ok(first));
        assert_eq!(snapshot(), unhealthy);
    }
}

#[test]
fn canonical_pm_commit_independent_la_expiry_is_typed_terminal_and_unhealthy_denies_fresh() {
    use crate::lifecycle::{ProcessLifecycle, TerminationCause};
    use runtime_native::trap::{KernelCallError, StartCommitResult};
    for unhealthy_before_commit in [false, true] {
        let (storage, starts) = ready();
        unsafe {
            let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
            let publication = core::ptr::addr_of_mut!((*storage.0).publication);
            let (prepared, authority, _backings) = observation_prepare_child(runtime, starts);
            let process = (&*FormalRuntime::lifecycle_ptr(runtime))
                .process_handle_table(starts[8].process).unwrap()
                .resolve(prepared.process, HandleType::Process, Rights::NONE).unwrap().object;
            let permit = move_to_pm(runtime, publication, starts, prepared.permit);
            let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
            let acquired = observation_acquire(runtime, &pm, permit);
            stage_actual_initial_pair(runtime, &pm, permit);
            assert_ne!(acquired.lifecycle_epoch(), 0);
            let life = &*FormalRuntime::lifecycle_ptr(runtime);
            let object = life.process_handle_table(pm.process()).unwrap()
                .resolve(permit, HandleType::StartPermit, Rights::NONE).unwrap().object;
            let space = life.ordinary_start_permit_owned_retained_space(
                pm.process(), object).unwrap().unwrap();
            let space_object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
            let source = life.resolve_ordinary_start_permit_wait_source(object,
                shared::kernel_abi::START_PERMIT_READY_MASK).unwrap();
            if unhealthy_before_commit { ordinary_commit_lose_audit(runtime, starts); }
            let before = (life.process_handle_table(pm.process()).unwrap().snapshot_id(),
                life.process_lifecycle(process), life.authority_usage(authority));
            let result = ordinary_commit_wire(runtime, &pm, permit, AbsoluteDeadline::new(2_000, 9),
                || Ok(observed_now(runtime, if unhealthy_before_commit { 1_007 } else { 1_901 })));
            if unhealthy_before_commit {
                assert_eq!(result, Err(KernelCallError::Kernel(KernelStatus::ProcessExiting)));
                assert_eq!((life.process_handle_table(pm.process()).unwrap().snapshot_id(),
                    life.process_lifecycle(process), life.authority_usage(authority)), before);
                assert!(life.termination_fact(process).is_err());
                continue;
            }
            let outcome = result.unwrap();
            let term = life.termination_fact(process).unwrap();
            assert_eq!(term.cause, TerminationCause::StartFailed);
            assert_eq!(term.status, KernelStatus::DeadlineExceeded as u64);
            assert_eq!(term.lifecycle_epoch.raw(), acquired.lifecycle_epoch());
            assert_eq!(outcome, StartCommitResult::TargetFailed {
                lifecycle_epoch: term.lifecycle_epoch.raw(),
                status: KernelStatus::DeadlineExceeded,
            });
            assert!(life.start_fact(process).is_err());
            let (_, lease) = (&*FormalRuntime::memory_control_ptr(runtime))
                .ordinary_address_space_owner(space_object).unwrap().unwrap();
            assert_eq!(lease.address_space_cleanup_exit(), Some((process, term.exit)));
            assert!(lease.is_closing());
            assert_eq!((&*FormalRuntime::waits_ptr(runtime)).source_snapshot(source),
                Ok((u64::MAX, shared::kernel_abi::START_PERMIT_READY_TERMINAL)));
            let closed = (life.process_handle_table(pm.process()).unwrap().snapshot_id(),
                life.termination_fact(process), life.address_space_phase(space_object));
            assert_eq!(ordinary_commit_wire(runtime, &pm, permit, AbsoluteDeadline::new(2_100, 9),
                || Ok(observed_now(runtime, 1_902))), Ok(outcome));
            assert_eq!((life.process_handle_table(pm.process()).unwrap().snapshot_id(),
                life.termination_fact(process), life.address_space_phase(space_object)), closed);
            ordinary_commit_lose_audit(runtime, starts);
            assert_eq!(ordinary_commit_wire(runtime, &pm, permit, AbsoluteDeadline::new(2_100, 9),
                || Ok(observed_now(runtime, 1_903))), Ok(outcome));
            assert_eq!((life.process_handle_table(pm.process()).unwrap().snapshot_id(),
                life.termination_fact(process), life.address_space_phase(space_object)), closed);
            assert_ne!(life.process_lifecycle(process), Ok(ProcessLifecycle::Live));
        }
    }
}

// SDK/Shared framing and the actual production body; only rdtime is substituted.
unsafe fn ordinary_commit_wire(
    runtime: *mut FormalRuntime,
    execution: &FormalFirstVuExecution,
    permit: RawHandle,
    deadline: AbsoluteDeadline,
    clock: impl FnOnce() -> Result<Deadline, KernelStatus>,
) -> Result<runtime_native::trap::StartCommitResult, runtime_native::trap::KernelCallError> {
    use runtime_native::trap::{KernelCallError, KernelCallSuccess, StartCommitResult, TrapCall};
    let call = TrapCall::start_commit(permit, deadline).unwrap();
    let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
        shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap() else { panic!() };
    let result = FormalRuntime::dispatch_formal_ordinary_pm_start_commit_with_clock(
        runtime, execution, request, clock).map_err(KernelCallError::Kernel)?;
    KernelCallSuccess::from_result_words(result.words).and_then(StartCommitResult::from_call_success)
}

unsafe fn ordinary_commit_lose_audit(runtime: *mut FormalRuntime, starts: [StartFact; 9]) {
    let audit = starts[2];
    assert_eq!((&*FormalRuntime::boot_generation_ptr(runtime)).root_is_foundation(audit.process), Ok(true));
    let mut endpoints = crate::endpoint::EndpointAuthority::new(
        &mut *FormalRuntime::endpoints_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime));
    let loss = crate::boot_start::prepare_ordinary_boot_root_exit_d90(
        &*FormalRuntime::boot_generation_ptr(runtime), &*FormalRuntime::lifecycle_ptr(runtime),
        &endpoints, &*FormalRuntime::fault_ptr(runtime), audit.process,
        crate::lifecycle::FORMAL_EXIT_OPERATION, crate::lifecycle::TerminationCause::Fault,
        crate::lifecycle::TerminationActor::Kernel, 13).unwrap();
    crate::boot_start::commit_prevalidated_ordinary_boot_root_d90(
        &mut *FormalRuntime::boot_generation_ptr(runtime), &mut *FormalRuntime::lifecycle_ptr(runtime),
        &mut endpoints, &mut *FormalRuntime::fault_ptr(runtime), loss);
    drop(endpoints);
    FormalRuntime::validate_formal_unhealthy_pm_trap(runtime).unwrap();
}

#[test]
fn canonical_pm_reclaim_observation_reads_only_the_original_start_failed_intermediate_and_term() {
    use crate::lifecycle::{LifecycleEpoch, OrdinaryStartCommitAttempt, ProcessLifecycle};
    let (storage, starts) = ready();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
    let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
    let (prepared, _, _backings) = unsafe { observation_prepare_child(runtime, starts) };
    let permit = unsafe { move_to_pm(runtime, publication, starts, prepared.permit) };
    let pm = unsafe { resume_genuine_runtime_thread(runtime, publication, starts[0]) };
    let acquired = unsafe { observation_acquire(runtime, &pm, permit) };
    let epoch = LifecycleEpoch::new(acquired.lifecycle_epoch()).unwrap();
    let process = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(pm.process())
        .unwrap()
        .resolve(acquired.process(), HandleType::Process, Rights::NONE)
        .unwrap()
        .object;
    let space = match unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .ordinary_reclaim_target_observation(pm.process(), acquired.process())
        .unwrap()
    {
        crate::lifecycle::OrdinaryReclaimTargetObservation::Prepared { address_space, .. } => {
            address_space
        }
        _ => panic!(),
    };
    unsafe { stage_actual_initial_pair(runtime, &pm, permit); }
    // This is the original typed intermediate inside one Runtime StartCommit gate.
    // Production commits its Term immediately; no PM cross-trap interleaving is asserted.
    let attempt = {
        let mut routed = unsafe { crate::endpoint::NamespaceObjectRouter::new(
            &mut *FormalRuntime::endpoints_ptr(runtime),
            &mut *FormalRuntime::objects_ptr(runtime)) };
        unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
            .preflight_ordinary_owned_start_commit(
                pm.process(), permit, &mut routed, Deadline::new(1_901, 9))
    }.unwrap();
    let OrdinaryStartCommitAttempt::FailurePending(pending) = attempt else {
        panic!()
    };
    let before = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(pm.process())
        .unwrap()
        .snapshot_id();
    assert!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .termination_fact(process)
        .is_err());
    let observe = || unsafe {
        FormalRuntime::observe_formal_ordinary_pm_reclaim_target(runtime, &pm, acquired.process())
    };
    assert_eq!(observe(), Ok((ProcessLifecycle::StartFailed, epoch, None)));
    unsafe {
        observation_rejects_control_epoch(runtime, &pm, acquired.process(), space);
        observation_rejects_unstarted_epoch(runtime, &pm, acquired.process(), process, epoch);
    }
    assert_eq!(observe(), Ok((ProcessLifecycle::StartFailed, epoch, None)));
    assert!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .termination_fact(process)
        .is_err());
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table(pm.process())
            .unwrap()
            .snapshot_id(),
        before
    );
    let failure = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .commit_ordinary_start_failed_attempt(pending);
    let term = failure.termination();
    assert_eq!(
        observe(),
        Ok((ProcessLifecycle::ExitPending, epoch, Some(term.exit)))
    );
    assert_eq!(term.process, process);
    assert!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .completion_ref(process)
        .is_none());
}

#[test]
fn canonical_pm_reclaim_observation_rejects_system_looking_root_and_real_unhealthy_current() {
    let (storage, starts) = ready();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
    let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
    let pm = unsafe { resume_genuine_runtime_thread(runtime, publication, starts[0]) };
    let raw = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table_mut(pm.process())
        .unwrap()
        .issue(
            starts[4].process,
            crate::capability::process_reclaim_coordinator_grant(),
        )
        .unwrap();
    let before = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .process_handle_table(pm.process())
        .unwrap()
        .snapshot_id();
    assert_eq!(
        unsafe { FormalRuntime::observe_formal_ordinary_pm_reclaim_target(runtime, &pm, raw) },
        Err(KernelStatus::OperationDenied)
    );
    for (root, foundation) in [(starts[4], false), (starts[2], true)] {
        assert_eq!(
            unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }
                .root_is_foundation(root.process),
            Ok(foundation)
        );
        let mut endpoints = crate::endpoint::EndpointAuthority::new(
            unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
            unsafe { &mut *FormalRuntime::waits_ptr(runtime) },
        );
        let loss = crate::boot_start::prepare_ordinary_boot_root_exit_d90(
            unsafe { &*FormalRuntime::boot_generation_ptr(runtime) },
            unsafe { &*FormalRuntime::lifecycle_ptr(runtime) },
            &endpoints,
            unsafe { &*FormalRuntime::fault_ptr(runtime) },
            root.process,
            crate::lifecycle::FORMAL_EXIT_OPERATION,
            crate::lifecycle::TerminationCause::Fault,
            crate::lifecycle::TerminationActor::Kernel,
            13,
        )
        .unwrap();
        crate::boot_start::commit_prevalidated_ordinary_boot_root_d90(
            unsafe { &mut *FormalRuntime::boot_generation_ptr(runtime) },
            unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) },
            &mut endpoints,
            unsafe { &mut *FormalRuntime::fault_ptr(runtime) },
            loss,
        );
        drop(endpoints);
        if !foundation {
            unsafe { FormalRuntime::validate_formal_current_pm_trap(runtime) }.unwrap();
            let term = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
                .termination_fact(root.process)
                .unwrap();
            let original = term.context.unwrap();
            let mut drift = original;
            drift.subject = crate::lifecycle::ExecutionSubject::System {
                assembly: crate::lifecycle::AssemblyRevision::new(201).unwrap(),
                package_instance: drift.package_instance,
            };
            unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
                .replace_terminal_context_for_test(root.process, drift);
            // Core accepts this System-shaped local observation; actual ledger membership
            // must reject it before an unrelated/missing ordinary MC lease is consulted.
            assert!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
                .ordinary_reclaim_target_observation(pm.process(), raw)
                .is_ok());
            assert_eq!(
                unsafe {
                    FormalRuntime::observe_formal_ordinary_pm_reclaim_target(runtime, &pm, raw)
                },
                Err(KernelStatus::OperationDenied)
            );
            unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
                .replace_terminal_context_for_test(root.process, original);
        }
    }
    let health_error = unsafe { FormalRuntime::validate_formal_current_pm_trap(runtime) }
        .err()
        .expect("original Active current gate rejects the actual foundation loss");
    assert_eq!(
        unsafe { FormalRuntime::observe_formal_ordinary_pm_reclaim_target(runtime, &pm, raw) },
        Err(health_error)
    );
    assert_eq!(
        unsafe {
            FormalRuntime::observe_formal_ordinary_pm_reclaim_target(
                runtime,
                &pm,
                RawHandle::INVALID,
            )
        },
        Err(health_error)
    );
    assert_eq!(
        unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .process_handle_table(pm.process())
            .unwrap()
            .snapshot_id(),
        before
    );
}

// Finite Host publication/policy installation only. The same Runtime owns the actual
// ordinary creator, tables, Endpoint, Invocation, BorrowScope, WaitCore and publication.
struct ProviderReclaimPolicy;
impl crate::ipc_core::InterfacePolicyAccess for ProviderReclaimPolicy {
    fn authorize(
        &self,
        _: crate::endpoint::EndpointPublication,
        request: crate::invocation::InvocationRequest,
        attachments: &[crate::capability::TransferRequest],
        mode: InvokeMode,
        kind: crate::ipc_core::InvocationCallKind,
    ) -> Result<crate::invocation::InvocationPolicyAuthorization, KernelStatus> {
        assert_eq!(request.operation, shared::kernel_abi::OperationId(42));
        assert_eq!(
            (mode, kind),
            (InvokeMode::Start, crate::ipc_core::InvocationCallKind::Own)
        );
        assert_eq!(attachments.len(), 1);
        assert_eq!(
            attachments[0].mode,
            shared::kernel_abi::TransferMode::Borrow
        );
        assert_eq!(attachments[0].requested.rights, BUFFER_READ);
        Ok(crate::invocation::InvocationPolicyAuthorization {
            decision: crate::invocation::InvocationPolicyDecision {
                operation_units: 2,
                maximum_call_ticks: 1_000,
                reservation: crate::invocation::InvocationBudgetSet::new(10, 1, 64, 1),
                per_origin_outstanding_limit: 8,
                per_origin_budget_limit: crate::invocation::InvocationBudgetSet::new(80, 8, 512, 8),
                maximum_delegation_depth: 4,
                bulk_terminal_disposition: crate::invocation::BulkTerminalDisposition::NoBulk,
            },
            policy_set_digest: crate::invocation::PolicySetDigest::from_authority([0xa5; 32]),
        })
    }
}

unsafe fn park_provider_ipc_caller(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    current: &FormalFirstVuExecution,
    invocation: ObjectRef,
) -> WaitId {
    let source = (&*FormalRuntime::invocations_ptr(runtime))
        .resolve_wait_source(
            invocation,
            crate::invocation::INVOCATION_WAIT,
            crate::invocation::INVOCATION_TERMINAL,
        )
        .unwrap();
    let token = (&*publication)
        .preflight_formal_resumable_deschedule(current)
        .unwrap();
    let space = (&*FormalRuntime::lifecycle_ptr(runtime))
        .start_fact(current.process())
        .unwrap()
        .address_space;
    let space = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
    let mut switch = (&*FormalRuntime::lifecycle_ptr(runtime))
        .preflight_address_space_switch(Some(space), None, 1)
        .unwrap();
    let waits = &mut *FormalRuntime::waits_ptr(runtime);
    let crate::wait::WaitStart::Prepared(wait) = waits
        .prepare_wait(
            ThreadKey::new(current.thread().slot, current.thread().generation).unwrap(),
            &[crate::wait::WaitSpec {
                source,
                interests: crate::invocation::INVOCATION_TERMINAL,
                observed_sequence: 0,
                user_key: 0x7072,
            }],
            Deadline::new(3_000, 9),
            Deadline::new(1_010, 9),
        )
        .unwrap()
    else {
        panic!("actual Pending Invocation must park");
    };
    assert_eq!(
        waits.commit_wait(wait, Deadline::new(1_010, 9)),
        Ok(crate::wait::WaitCommit::Waiting)
    );
    (&mut *publication).commit_formal_resumable_wait_publish(&token, wait);
    FormalRuntime::commit_formal_address_space_switch_in_place(runtime, &mut switch, |satp| {
        assert_eq!(satp, None)
    });
    (&mut *publication).commit_formal_resumable_wait_clear(token, wait);
    wait
}

#[test]
fn canonical_active_pm_provider_ipc_reclaims_actual_pending_scope_and_wakes_survivor() {
    exercise_active_pm_provider_ipc(false);
}

#[test]
fn native_pm_reclaim_wire_closes_provider_ipc_before_active_detach() {
    exercise_active_pm_provider_ipc(true);
}

fn exercise_active_pm_provider_ipc(native_wire: bool) {
    use crate::endpoint::{
        EndpointAuthority, EndpointPublication, ENDPOINT_INVOKE, ENDPOINT_RECEIVE,
    };
    use crate::invocation::{InvocationAuthority, InvocationRequest};
    use crate::lifecycle::ExitOperationId;
    for received in [false, true] {
        let (storage, starts) = ready();
        unsafe {
            let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
            let publication = core::ptr::addr_of_mut!((*storage.0).publication);
            let life = FormalRuntime::lifecycle_ptr(runtime);
            let arbitrary_exit = ExitOperationId::new(0x7072).unwrap();
            let acquire = move |permit| {
                let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
                let raw = observation_acquire(runtime, &pm, permit).process();
                assert_eq!(
                    FormalRuntime::progress_formal_ordinary_pm_provider_ipc_reclaim(
                        runtime,
                        &pm,
                        raw,
                        arbitrary_exit,
                        Deadline::new(1_010, 9),
                        |_| panic!("Prepared is rejected before IPC admission"),
                    )
                    .err(),
                    Some(KernelStatus::WrongState)
                );
                (pm, raw, permit)
            };
            let (child, backings, permit_object, (pm, raw, permit)) =
                discovery_child_before_commit(runtime, publication, starts, acquire);
            assert_eq!(
                FormalRuntime::progress_formal_ordinary_pm_provider_ipc_reclaim(
                    runtime,
                    &pm,
                    raw,
                    arbitrary_exit,
                    Deadline::new(1_010, 9),
                    |_| panic!("Live is rejected before IPC admission"),
                )
                .err(),
                Some(KernelStatus::WrongState)
            );
            let object = ObjectRef::new(
                HandleType::AddressSpace,
                child.address_space.slot,
                child.address_space.generation,
            )
            .unwrap();
            let authority = (&*FormalRuntime::memory_control_ptr(runtime))
                .ordinary_creator_authority_for_test(object);
            let close = (&*life)
                .preflight_ordinary_start_permit_owned_close(
                    pm.process(),
                    permit,
                    KernelStatus::Cancelled,
                )
                .unwrap();
            (&*life)
                .revalidate_ordinary_start_permit_owned_close(&close)
                .unwrap();
            let waits = &mut *FormalRuntime::waits_ptr(runtime);
            let source = (&*life)
                .resolve_ordinary_start_permit_wait_source(
                    permit_object,
                    shared::kernel_abi::START_PERMIT_READY_MASK,
                )
                .unwrap();
            waits.preflight_destroy_unregistered_source(source).unwrap();
            let terminal = (&*life)
                .preflight_ordinary_start_permit_wait_terminal(permit_object, waits)
                .unwrap();
            assert!((&mut *life)
                .commit_ordinary_start_permit_owned_close_with_terminal(close, &mut *FormalRuntime::objects_ptr(runtime), |life, permit, _| {
                    let mut wakes = WakeBatch::new();
                    life.commit_ordinary_start_permit_wait_terminal(waits, terminal, &mut wakes);
                    assert!(wakes.as_slice().is_empty());
                    let destroy = life
                        .preflight_ordinary_start_permit_wait_destroy(permit, waits)
                        .unwrap();
                    assert!(life
                        .commit_ordinary_start_permit_wait_destroy(waits, destroy)
                        .as_slice()
                        .is_empty());
                })
                .is_none());
            (&mut *life).revoke_launch_authority(authority).unwrap();
            // This single setup gate records the sticky obligation before granting the
            // provider Endpoint. It does not claim a production dynamic publication API.
            let (endpoint, provider_handle, caller_handle) = {
                let mut endpoints = EndpointAuthority::new(
                    &mut *FormalRuntime::endpoints_ptr(runtime),
                    &mut *FormalRuntime::waits_ptr(runtime),
                );
                let endpoint = endpoints.create_unpublished(child.process, 2).unwrap();
                (&mut *life).require_ipc_reclaim(child.process).unwrap();
                let stamp = endpoints.current_revocation(endpoint).unwrap();
                let grant = |rights| {
                    GrantCeiling::new(
                        GrantBounds::new(rights, Deadline::new(10_000, 9), 100, 4),
                        stamp,
                    )
                };
                let provider_handle = (&mut *life)
                    .live_handles(child.process)
                    .unwrap()
                    .issue(endpoint, grant(ENDPOINT_RECEIVE))
                    .unwrap();
                endpoints
                    .publish_fixture(
                        endpoint,
                        child.process,
                        EndpointPublication {
                            package_instance_id: [child.context.package_instance.raw(), 0],
                            workspace_id: [child.context.workspace.workspace.raw(), 0],
                            interface_id: [0x7072, 1],
                            interface_revision: 1,
                            operation_set_id: 7,
                            invocation_policy_id: 8,
                        },
                    )
                    .unwrap();
                endpoints.retain(endpoint).unwrap();
                let caller_handle = (&mut *life)
                    .live_handles(starts[8].process)
                    .unwrap()
                    .issue(endpoint, grant(ENDPOINT_INVOKE))
                    .unwrap();
                (endpoint, provider_handle, caller_handle)
            };
            let (pm_source, pm_wait) = park_genuine_runtime_current(runtime, publication, &pm);
            let caller = resume_genuine_runtime_thread(runtime, publication, starts[8]);
            let objects = &mut *FormalRuntime::objects_ptr(runtime);
            let control = objects.mint_buffer(b"one borrowed control buffer").unwrap();
            let control_handle = (&mut *life)
                .live_handles(caller.process())
                .unwrap()
                .issue(
                    control,
                    GrantCeiling::new(
                        GrantBounds::new(BUFFER_READ, Deadline::new(3_000, 9), 100, 4),
                        objects.current_revocation(control).unwrap(),
                    ),
                )
                .unwrap();
            let header = shared::kernel_abi::InvocationDescriptorHeader {
                abi_revision: shared::kernel_abi::KERNEL_ABI_REVISION,
                header_bytes: 32,
                flags: 0,
                word_count: 0,
                attachment_count: 1,
                words_offset: 0,
                attachments_offset: 32,
                total_bytes: shared::kernel_abi::EXACT_DELEGATE_DESCRIPTOR_BYTES as u32,
                context_handle_low: 0,
                context_handle_high: 0,
            };
            let attachment = shared::kernel_abi::HandleAttachment {
                handle: control_handle,
                rights: BUFFER_READ.bits(),
                deadline_ticks: 1_800,
                operation_budget_ceiling: 16,
                deadline_epoch: 9,
                transfer_mode: shared::kernel_abi::TransferMode::Borrow as u8,
                delegation_depth: 0,
                reserved: 0,
            };
            let mut descriptor_bytes = header.to_le_bytes().to_vec();
            descriptor_bytes.extend_from_slice(&attachment.to_le_bytes());
            let descriptor = objects.mint_buffer(&descriptor_bytes).unwrap();
            let descriptor = (&mut *life)
                .live_handles(caller.process())
                .unwrap()
                .issue(
                    descriptor,
                    GrantCeiling::new(
                        GrantBounds::new(BUFFER_READ, Deadline::new(1_800, 9), 16, 1),
                        objects.current_revocation(descriptor).unwrap(),
                    ),
                )
                .unwrap();
            let identities = Actors([
                (&*life).sealed_caller(caller.process()).unwrap(),
                (&*life).sealed_caller(child.process).unwrap(),
            ]);
            let invocation = {
                let (caller_table, provider_table) = (&mut *life)
                    .live_tables_mut(caller.process(), child.process)
                    .unwrap();
                let mut ipc = IpcAuthority::new(
                    &mut *FormalRuntime::endpoints_ptr(runtime),
                    &mut *FormalRuntime::invocations_ptr(runtime),
                    &mut *FormalRuntime::replies_ptr(runtime),
                    &mut *FormalRuntime::waits_ptr(runtime),
                );
                let started = ipc
                    .invoke_start(
                        caller_table,
                        provider_table,
                        objects,
                        &ProviderReclaimPolicy,
                        &identities,
                        InvokeStartRequest {
                            caller: caller.process(),
                            endpoint: caller_handle,
                            request: InvocationRequest {
                                expected_interface_revision: 1,
                                operation: shared::kernel_abi::OperationId(42),
                                inline_count: 0,
                                inline: [0; 2],
                                descriptor_word_count: 0,
                                descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS
                                    as usize],
                                attachment_count: 1,
                            },
                            descriptor,
                            deadline: Deadline::new(1_800, 9),
                            invocation_revocation: RevocationStamp::new(7_072, 9),
                        },
                        Deadline::new(1_010, 9),
                    )
                    .unwrap();
                assert!(started.wakes.as_slice().is_empty());
                caller_table
                    .resolve(started.invocation, HandleType::Invocation, Rights::NONE)
                    .unwrap()
                    .object
            };
            assert_eq!(
                EndpointAuthority::new(
                    &mut *FormalRuntime::endpoints_ptr(runtime),
                    &mut *FormalRuntime::waits_ptr(runtime)
                )
                .queue_len(endpoint),
                Ok(1)
            );
            let wait = park_provider_ipc_caller(runtime, publication, &caller, invocation);
            let child_current = resume_genuine_runtime_thread(runtime, publication, child);
            if received {
                let mut ipc = IpcAuthority::new(
                    &mut *FormalRuntime::endpoints_ptr(runtime),
                    &mut *FormalRuntime::invocations_ptr(runtime),
                    &mut *FormalRuntime::replies_ptr(runtime),
                    &mut *FormalRuntime::waits_ptr(runtime),
                );
                assert!(matches!(
                    ipc.receive(
                        (&mut *life).live_handles(child.process).unwrap(),
                        &mut *FormalRuntime::objects_ptr(runtime),
                        provider_handle,
                        child.process,
                        Deadline::new(1_011, 9),
                        RevocationStamp::new(7_073, 9)
                    )
                    .unwrap(),
                    crate::ipc_core::ReceiveResult::Delivered {
                        attachment_count: 1,
                        ..
                    }
                ));
            }
            let borrowed = crate::capability::borrowed_request_attachment(
                (&*life).process_handle_table(child.process).unwrap(),
                invocation,
            )
            .unwrap();
            assert_eq!((borrowed.0, borrowed.2), (control, BUFFER_READ));
            assert_eq!(
                (&*life)
                    .process_handle_table(child.process)
                    .unwrap()
                    .resolve(borrowed.1, HandleType::Buffer, BUFFER_READ)
                    .is_ok(),
                received
            );
            // Make the original parked PM Ready, then let the child's real D90 choose it.
            let waits = &mut *FormalRuntime::waits_ptr(runtime);
            let preview = waits
                .preflight_publish_readiness_batch::<1>(&[(pm_source, 1, false)])
                .unwrap();
            let mut future = (&*publication)
                .preflight_formal_future_wake_batch(&preview)
                .unwrap();
            assert_eq!(
                waits.commit_publish_readiness_batch(preview).as_slice(),
                &[pm_wait]
            );
            (&mut *publication).commit_formal_future_wake_batch_in_place(waits, &mut future);
            let pm = discovery_child_exit(storage.0, &child_current);
            assert_eq!(pm.process(), starts[0].process);
            let term = (&*life).termination_fact(child.process).unwrap();
            let before_table = (&*life)
                .process_handle_table(child.process)
                .unwrap()
                .snapshot_id();
            assert_eq!(
                (*publication).threads[caller.thread().slot as usize].state,
                ThreadState::Waiting
            );
            assert_eq!(
                (*publication).threads[caller.thread().slot as usize].wait,
                Some(wait)
            );
            let now = Deadline::new(1_012, 9);
            let check_unchanged = |publication: *mut FormalPublicationState| {
                assert_eq!((&*life).termination_fact(child.process), Ok(term));
                assert_eq!(
                    (&*life)
                        .process_handle_table(child.process)
                        .unwrap()
                        .snapshot_id(),
                    before_table
                );
                assert_eq!(
                    InvocationAuthority::new(
                        &mut *FormalRuntime::invocations_ptr(runtime),
                        &mut *FormalRuntime::waits_ptr(runtime)
                    )
                    .result(invocation),
                    Err(KernelStatus::WouldBlock)
                );
                assert_eq!(
                    (*publication).threads[caller.thread().slot as usize].state,
                    ThreadState::Waiting
                );
                assert_eq!(
                    (*publication).threads[caller.thread().slot as usize].wait,
                    Some(wait)
                );
                assert!(!(&*life)
                    .exit_record_ipc_reclaim_complete(child.process, term.exit)
                    .unwrap());
                FormalRuntime::validate_formal_current_execution(runtime, &pm).unwrap();
                (&*publication).exact_current_handles(&pm).unwrap();
            };
            assert_eq!(
                FormalRuntime::progress_formal_ordinary_pm_provider_ipc_reclaim(
                    runtime,
                    &pm,
                    raw,
                    arbitrary_exit,
                    now,
                    |_| panic!("wrong exit before admission"),
                )
                .err(),
                Some(KernelStatus::AlreadyCompleted)
            );
            check_unchanged(publication);
            let torn = FormalFirstVuExecution::new(
                pm.process(),
                pm.thread(),
                pm.address_space_satp(),
                pm.frame() + 8,
                pm.kernel_stack_top(),
            );
            assert!(
                FormalRuntime::progress_formal_ordinary_pm_provider_ipc_reclaim(
                    runtime,
                    &torn,
                    raw,
                    term.exit,
                    now,
                    |_| panic!("wrong current before admission"),
                )
                .is_err()
            );
            check_unchanged(publication);
            assert_eq!(
                FormalRuntime::progress_formal_ordinary_pm_provider_ipc_reclaim(
                    runtime,
                    &pm,
                    raw,
                    term.exit,
                    now,
                    |preview| {
                        assert_eq!(preview.wakes().as_slice(), &[wait]);
                        Err(KernelStatus::ResourceExhausted)
                    },
                )
                .err(),
                Some(KernelStatus::ResourceExhausted)
            );
            check_unchanged(publication);
            let epoch = (&*FormalRuntime::boot_generation_ptr(runtime))
                .retained_mm_memory_control_fact()
                .unwrap()
                .control_epoch();
            let old = (&mut *FormalRuntime::memory_control_ptr(runtime))
                .replace_ordinary_control_epoch_for_test(object, epoch + 1);
            assert_eq!(
                FormalRuntime::progress_formal_ordinary_pm_provider_ipc_reclaim(
                    runtime,
                    &pm,
                    raw,
                    term.exit,
                    now,
                    |_| panic!("bad MC before admission"),
                )
                .err(),
                Some(KernelStatus::StalePermit)
            );
            (&mut *FormalRuntime::memory_control_ptr(runtime))
                .replace_ordinary_control_epoch_for_test(object, old);
            check_unchanged(publication);
            let caller_slot = caller.process().slot as usize;
            let satp = (*publication).processes[caller_slot].address_space_satp;
            (*publication).processes[caller_slot].address_space_satp = 0;
            assert!(progress_formal_ordinary_pm_provider_ipc(
                runtime,
                publication,
                &pm,
                raw,
                term.exit,
                now
            )
            .is_err());
            (*publication).processes[caller_slot].address_space_satp = satp;
            check_unchanged(publication);
            if native_wire {
                use runtime_native::trap::{TrapCall, KernelCallSuccess, ProcessReclaimResult};
                use shared::kernel_abi::{ProcessReclaimObservation as Wire, ProcessReclaimPhase as Phase};
                let deadline = AbsoluteDeadline::new(1_800, 9);
                let execute = |call: TrapCall| {
                    let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
                        shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap()
                        else { panic!("actual SDK CapInvoke"); };
                    let result = dispatch_formal_ordinary_pm_reclaim_with_clock(runtime, publication, &pm,
                        request, || Ok(now)).unwrap();
                    KernelCallSuccess::from_result_words(result.words).unwrap()
                };
                let initial = ProcessReclaimResult::from_observe_success(
                    execute(TrapCall::observe_process_reclaim(raw, deadline).unwrap())).unwrap().observation();
                assert_eq!(initial.sequence(), 0);
                assert_ne!(initial.pending() & Wire::PENDING_IPC, 0);
                for expected in 0..2 {
                    let call = TrapCall::progress_process_reclaim(raw, term.exit.raw(), expected, deadline).unwrap();
                    let observed = ProcessReclaimResult::from_progress_success(term.exit.raw(), expected,
                        execute(call)).unwrap().observation();
                    assert_eq!(observed.sequence(), expected + 1);
                    assert_eq!((&*life).address_space_phase(object), Ok(crate::lifecycle::AddressSpacePhase::Frozen));
                    let replay = ProcessReclaimResult::from_progress_success(term.exit.raw(), expected,
                        execute(call)).unwrap().observation();
                    assert_eq!(replay, observed);
                }
                assert!((&*life).exit_record_ipc_reclaim_complete(child.process, term.exit).unwrap());
                assert_eq!((*publication).threads[caller.thread().slot as usize].state, ThreadState::Ready);
                assert_eq!((*publication).threads[caller.thread().slot as usize].wait, None);
                assert!(crate::capability::preflight_release_request_attachments(
                    (&*life).process_handle_table(child.process).unwrap(), invocation).unwrap().is_empty());
                assert_eq!(EndpointAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
                    &mut *FormalRuntime::waits_ptr(runtime)).queue_len(endpoint), Ok(0));
                let detached = ProcessReclaimResult::from_progress_success(term.exit.raw(), 2,
                    execute(TrapCall::progress_process_reclaim(raw, term.exit.raw(), 2, deadline).unwrap()))
                    .unwrap().observation();
                assert_eq!((detached.phase(), detached.sequence()), (Phase::Reclaiming, 3));
                assert_eq!((&*life).address_space_phase(object),
                    Ok(crate::lifecycle::AddressSpacePhase::DetachedAwaitingScrub));
                FormalRuntime::validate_formal_current_execution(runtime, &pm).unwrap();
                (&*publication).exact_current_handles(&pm).unwrap();
                continue;
            }
            let progress = progress_formal_ordinary_pm_provider_ipc(
                runtime,
                publication,
                &pm,
                raw,
                term.exit,
                now,
            )
            .unwrap();
            assert_eq!(
                (
                    progress.invalidated_endpoints,
                    progress.terminalized_invocations,
                    progress.drained_invocations,
                    progress.complete
                ),
                (0, 1, 0, false)
            );
            assert_eq!(progress.wakes.as_slice(), &[wait]);
            assert_eq!(
                InvocationAuthority::new(
                    &mut *FormalRuntime::invocations_ptr(runtime),
                    &mut *FormalRuntime::waits_ptr(runtime)
                )
                .result(invocation)
                .unwrap()
                .transport,
                KernelStatus::ProviderDead
            );
            assert!(crate::capability::preflight_release_request_attachments(
                (&*life).process_handle_table(child.process).unwrap(),
                invocation
            )
            .unwrap()
            .is_empty());
            assert!((&*life)
                .process_handle_table(child.process)
                .unwrap()
                .resolve(borrowed.1, HandleType::Buffer, BUFFER_READ)
                .is_err());
            assert_eq!(
                (*publication).threads[caller.thread().slot as usize].state,
                ThreadState::Ready
            );
            assert_eq!(
                (*publication).threads[caller.thread().slot as usize].wait,
                None
            );
            assert!(!(&*life)
                .exit_record_ipc_reclaim_complete(child.process, term.exit)
                .unwrap());
            // The original physical Runtime gate remains inactive-only. This is not a
            // new D130 admission check; the IPC receipt above is still outstanding.
            assert_eq!(
                FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime),
                Err(KernelStatus::WrongState)
            );
            assert_eq!(
                (&*life).address_space_phase(object),
                Ok(crate::lifecycle::AddressSpacePhase::Frozen)
            );
            // The Closing FIFO retains its queue reference until the original final receipt step.
            assert_eq!(
                EndpointAuthority::new(
                    &mut *FormalRuntime::endpoints_ptr(runtime),
                    &mut *FormalRuntime::waits_ptr(runtime)
                )
                .queue_len(endpoint),
                Ok(usize::from(!received))
            );
            let final_step = progress_formal_ordinary_pm_provider_ipc(
                runtime,
                publication,
                &pm,
                raw,
                term.exit,
                now,
            )
            .unwrap();
            assert_eq!(
                (
                    final_step.terminalized_invocations,
                    final_step.drained_invocations,
                    final_step.complete
                ),
                (0, usize::from(!received), true)
            );
            assert!(final_step.wakes.as_slice().is_empty());
            assert!((&*life)
                .exit_record_ipc_reclaim_complete(child.process, term.exit)
                .unwrap());
            let replay = progress_formal_ordinary_pm_provider_ipc(
                runtime,
                publication,
                &pm,
                raw,
                term.exit,
                now,
            )
            .unwrap();
            assert!(replay.complete && replay.wakes.as_slice().is_empty());
            assert_eq!(
                (replay.terminalized_invocations, replay.drained_invocations),
                (0, 0)
            );
            FormalRuntime::validate_formal_current_execution(runtime, &pm).unwrap();
            (&*publication).exact_current_handles(&pm).unwrap();
            // Historical-completion negative uses the OLD inactive physical driver and finite
            // backing transport callback. It does not attest active D130 or a new physical caller.
            let (source, parked) = park_genuine_runtime_current(runtime, publication, &pm);
            assert!(
                FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime).unwrap()
            );
            backings();
            assert!(
                FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime).unwrap()
            );
            let pm = observation_resume_parked_pm(runtime, publication, source, parked, &pm);
            assert!((&*life).completion_record(child.process).is_ok());
            assert_eq!(
                FormalRuntime::progress_formal_ordinary_pm_provider_ipc_reclaim(
                    runtime,
                    &pm,
                    raw,
                    term.exit,
                    now,
                    |_| panic!("history cannot authorize IPC effects"),
                )
                .err(),
                Some(KernelStatus::WrongState)
            );
        }
    }
}

#[test]
fn canonical_active_pm_provider_ipc_rejects_unstarted_and_root_targets_before_admission() {
    use crate::lifecycle::{ExitOperationId, OrdinaryStartCommitAttempt};
    let (storage, starts) = ready();
    unsafe {
        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
        let (prepared, _, _backings) = observation_prepare_child(runtime, starts);
        let permit = move_to_pm(runtime, publication, starts, prepared.permit);
        let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
        let raw = observation_acquire(runtime, &pm, permit).process();
        stage_actual_initial_pair(runtime, &pm, permit);
        let life = FormalRuntime::lifecycle_ptr(runtime);
        let attempt = {
            let mut routed = crate::endpoint::NamespaceObjectRouter::new(
                &mut *FormalRuntime::endpoints_ptr(runtime),
                &mut *FormalRuntime::objects_ptr(runtime));
            (&mut *life).preflight_ordinary_owned_start_commit(
                pm.process(), permit, &mut routed, Deadline::new(1_901, 9))
        }.unwrap();
        let OrdinaryStartCommitAttempt::FailurePending(pending) = attempt else {
            panic!();
        };
        let before = (&*life)
            .process_handle_table(pm.process())
            .unwrap()
            .snapshot_id();
        assert_eq!(
            FormalRuntime::progress_formal_ordinary_pm_provider_ipc_reclaim(
                runtime,
                &pm,
                raw,
                ExitOperationId::new(0x7072).unwrap(),
                Deadline::new(1_902, 9),
                |_| panic!("bare StartFailed is not an IPC effect target"),
            )
            .err(),
            Some(KernelStatus::WrongState)
        );
        assert_eq!(
            (&*life)
                .process_handle_table(pm.process())
                .unwrap()
                .snapshot_id(),
            before
        );
        let term = (&mut *life)
            .commit_ordinary_start_failed_attempt(pending)
            .termination();
        assert_eq!(
            FormalRuntime::progress_formal_ordinary_pm_provider_ipc_reclaim(
                runtime,
                &pm,
                raw,
                term.exit,
                Deadline::new(1_902, 9),
                |_| panic!("no provider obligation was installed"),
            )
            .err(),
            Some(KernelStatus::InvalidDescriptor)
        );
        let root = (&mut *life)
            .process_handle_table_mut(pm.process())
            .unwrap()
            .issue(
                starts[4].process,
                crate::capability::process_reclaim_coordinator_grant(),
            )
            .unwrap();
        assert_eq!(
            FormalRuntime::progress_formal_ordinary_pm_provider_ipc_reclaim(
                runtime,
                &pm,
                root,
                term.exit,
                Deadline::new(1_902, 9),
                |_| panic!("a Root must never reach ordinary IPC enumeration"),
            )
            .err(),
            Some(KernelStatus::OperationDenied)
        );
        FormalRuntime::validate_formal_current_execution(runtime, &pm).unwrap();
        (&*publication).exact_current_handles(&pm).unwrap();
    }
}

// This loop is test orchestration of the actual Native dispatcher, not the PM binary's client.
#[test]
fn native_pm_reclaim_wire_drives_initial_output_and_private_backings_to_completion() {
    use runtime_native::trap::{TrapCall, KernelCallSuccess, ProcessReclaimResult};
    use shared::kernel_abi::{ProcessReclaimPhase as Phase, ProcessReclaimBlocker as Blocker};
    use shared::workspace_memory_gateway::{WorkspaceMemoryPage as Page,
        WorkspaceMemoryAction as Action, MemoryOperationState as State,
        MemoryOperationRequest, WorkspaceMemoryStatus as Status};
    use crate::boot_resident_gateway::{with_test_workspace_exchange, BootResidentTransportFailure as Failure};
    use std::rc::Rc;
    let (storage, starts) = ready_with_semantic_adapter(true);
    unsafe {
        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
        let acquire = move |permit| {
            let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
            (observation_acquire(runtime, &pm, permit).process(), pm)
        };
        let (child, unused_old_cleanup, _, (raw, pm)) = discovery_child_before_commit(runtime, publication, starts, acquire);
        drop(unused_old_cleanup);
        let object = ObjectRef::new(HandleType::AddressSpace, child.address_space.slot, child.address_space.generation).unwrap();
        let control = &mut *FormalRuntime::memory_control_ptr(runtime);
        let (key, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
        let mut records: Vec<(MemoryOperationRequest, State)> = Vec::new();
        for (_, binding) in lease.ordinary_outputs() {
            let creation = (&*FormalRuntime::objects_ptr(runtime)).ordinary_output_creation(binding.id).unwrap();
            records.push((creation.virtual_reservation, State::Committed));
            records.push((creation.residency, State::Sealed));
        }
        let active = (&*FormalRuntime::boot_generation_ptr(runtime)).retained_mm_memory_control_fact().unwrap();
        for slot in 2..5 {
            let state = control.ordinary_private_test_state(active, key, slot).unwrap();
            records.push((state.0, State::Committed));
            records.push((state.1, State::Committed));
        }
        assert_eq!(records.len(), 10);
        let call_execution = &pm;
        let execute = move |call: TrapCall| -> Result<KernelCallSuccess, KernelStatus> {
            let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
                shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap()
                else { panic!("actual SDK CapInvoke request"); };
            dispatch_formal_ordinary_pm_reclaim_with_clock(runtime, publication, call_execution, request,
                || Ok(observed_now(runtime, 1_007)))
                .map(|result| KernelCallSuccess::from_result_words(result.words).unwrap())
        };
        let deadline = AbsoluteDeadline::new(1_800, 9);
        let observed = ProcessReclaimResult::from_observe_success(
            execute(TrapCall::observe_process_reclaim(raw, deadline).unwrap()).unwrap()).unwrap().observation();
        assert_eq!(observed.phase(), Phase::Live);
        assert_eq!(execute(TrapCall::progress_process_reclaim(raw, 1, 0, deadline).unwrap()), Err(KernelStatus::WrongState));
        let (source, wait) = park_genuine_runtime_current(runtime, publication, &pm);
        let current = resume_genuine_runtime_thread(runtime, publication, child);
        let waits = &mut *FormalRuntime::waits_ptr(runtime);
        let preview = waits.preflight_publish_readiness_batch::<1>(&[(source, 1, false)]).unwrap();
        let mut future = (&*publication).preflight_formal_future_wake_batch(&preview).unwrap();
        assert_eq!(future.wakes().as_slice(), &[wait]);
        assert_eq!(waits.commit_publish_readiness_batch(preview).as_slice(), &[wait]);
        (&mut *publication).commit_formal_future_wake_batch_in_place(waits, &mut future);
        let resumed = discovery_child_exit(storage.0, &current);
        assert_eq!(resumed.process(), pm.process());
        assert_eq!(resumed.thread(), pm.thread());
        assert_eq!(resumed.address_space_satp(), pm.address_space_satp());
        let exit = (&*FormalRuntime::lifecycle_ptr(runtime)).termination_fact(child.process).unwrap().exit.raw();
        let calls = Rc::new(Cell::new(0usize));
        let backend_calls = Rc::clone(&calls);
        let lost = Rc::new(Cell::new(false));
        let backend_lost = Rc::clone(&lost);
        let mut lost_request = None;
        let backend = Box::new(move |bytes: &mut [u8; 4096]| {
            let sent = Page::parse_digest_verified(bytes).unwrap();
            let request = sent.request_parts();
            let (_, state) = records.iter_mut().find(|(record, _)| *record == request)
                .ok_or(Failure::Fatal(KernelStatus::StalePermit))?;
            backend_calls.set(backend_calls.get() + 1);
            let next = match sent.action() {
                Action::Prepare => *state,
                Action::Release if matches!(*state, State::Committed | State::Sealed | State::Released) => State::Released,
                Action::Acknowledge if matches!(*state, State::Released | State::Aborted | State::Acknowledged) => State::Acknowledged,
                _ => return Err(Failure::Fatal(KernelStatus::WrongState)),
            };
            *state = next;
            if sent.action() == Action::Release && !backend_lost.get() {
                backend_lost.set(true);
                lost_request = Some(sent);
                return Err(Failure::Uncertain);
            }
            if let Some(previous) = lost_request.take() { assert_eq!(sent, previous); }
            *bytes = Page::response(sent, Status::Success, Some(next)).unwrap().encode().unwrap();
            Ok(())
        });
        let remaining_pages = move || {
            let life = &*FormalRuntime::lifecycle_ptr(runtime);
            let Some((_, lease)) = (&*FormalRuntime::memory_control_ptr(runtime))
                .ordinary_address_space_owner(object).unwrap() else { return 0; };
            match life.address_space_phase(object).unwrap() {
                crate::lifecycle::AddressSpacePhase::Frozen => 5,
                crate::lifecycle::AddressSpacePhase::DetachedAwaitingScrub => {
                    let crate::lifecycle::OrdinaryCreatorProgress::AwaitingScrub { remaining_pages } =
                        life.ordinary_creator_progress(lease).unwrap() else { panic!("original D130 cursor"); };
                    remaining_pages
                }
                _ => panic!("only original Frozen or detached ownership before completion"),
            }
        };
        let page_key = (&*FormalRuntime::boot_ptr(runtime)).workspace_exchange_page_key_for_test().unwrap();
        with_test_workspace_exchange(page_key, backend, || {
            let initial = ProcessReclaimResult::from_observe_success(
                execute(TrapCall::observe_process_reclaim(raw, deadline).unwrap()).unwrap()).unwrap().observation();
            assert_eq!((initial.phase(), initial.exit(), initial.sequence()), (Phase::ExitPending, exit, 0));
            assert_eq!(execute(TrapCall::progress_process_reclaim(raw, exit + 1, u64::MAX, deadline).unwrap()), Err(KernelStatus::AlreadyCompleted));
            assert_eq!(execute(TrapCall::progress_process_reclaim(raw, exit, u64::MAX, deadline).unwrap()), Err(KernelStatus::InvalidDescriptor));
            let mut observation = initial;
            let mut completed = false;
            for _ in 0..64 {
                let expected = observation.sequence();
                let call = TrapCall::progress_process_reclaim(raw, exit, expected, deadline).unwrap();
                let before_calls = calls.get();
                let before_pages = remaining_pages();
                (&*publication).preflight_formal_ready_target(starts[8].process, starts[8].thread).unwrap();
                observation = ProcessReclaimResult::from_progress_success(exit, expected, execute(call).unwrap()).unwrap().observation();
                assert!(calls.get() - before_calls <= 1, "one HS action per selected unit");
                let after_pages = remaining_pages();
                assert!(after_pages <= before_pages && before_pages - after_pages <= 1,
                    "at most one original D130 page account per Progress; metadata return is a separate unit");
                (&*publication).preflight_formal_ready_target(starts[8].process, starts[8].thread).unwrap();
                assert!(observation.sequence() == expected || observation.sequence() == expected + 1);
                assert_ne!(observation.blocker(), Blocker::Unsupported);
                FormalRuntime::validate_formal_current_pm_trap(runtime).unwrap();
                assert_eq!((&*FormalRuntime::lifecycle_ptr(runtime)).start_fact(starts[8].process), Ok(starts[8]));
                if observation.sequence() > expected {
                    let before_replay = calls.get();
                    let replay = ProcessReclaimResult::from_progress_success(exit, expected, execute(call).unwrap()).unwrap().observation();
                    assert_eq!(replay, observation);
                    assert_eq!(calls.get(), before_replay, "stale exact expected sequence is read-only");
                    assert_eq!(remaining_pages(), after_pages);
                    (&*publication).preflight_formal_ready_target(starts[8].process, starts[8].thread).unwrap();
                }
                if observation.phase() == Phase::Completed { completed = true; break; }
            }
            assert!(completed, "supported ordinary physical lane reaches CompletionPendingAck");
            assert!(lost.get());
            assert_eq!(observation.sequence(), 43);
            assert_eq!((&*FormalRuntime::lifecycle_ptr(runtime)).completion_acknowledged(child.process,
                crate::lifecycle::ExitOperationId::new(exit).unwrap()), Ok(false));
            assert!((&*FormalRuntime::memory_control_ptr(runtime)).ordinary_address_space_owner(object).unwrap().is_none());
            exercise_completed_pm_custody(runtime, publication, &pm, raw, child.process, child.lifecycle_epoch);
        }).unwrap();
    }
}

// The production shared PM client drives the genuine Runtime leaf. Only clock and the
// user-memory copy transport are Host inputs; both decoder and backend use this same window.
unsafe fn exercise_completed_pm_custody(
    runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
    pm: &FormalFirstVuExecution, raw: RawHandle, process: ObjectRef,
    epoch: crate::lifecycle::LifecycleEpoch,
) {
    use scriptos_system_services::pm_ordinary::{OrdinaryReclaimCache, OrdinaryReclaimClient};
    let mut storage = core::mem::MaybeUninit::uninit();
    let cache = OrdinaryReclaimCache::<32>::initialize(&mut storage);
    let mut client = OrdinaryReclaimClient::default();
    exercise_completed_pm_custody_with_cache(runtime, publication, pm, raw, process, epoch,
        cache, &mut client, 1);
}

unsafe fn exercise_completed_pm_custody_with_cache(
    runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
    pm: &FormalFirstVuExecution, raw: RawHandle, process: ObjectRef,
    epoch: crate::lifecycle::LifecycleEpoch,
    cache: &mut scriptos_system_services::pm_ordinary::OrdinaryReclaimCache<32>,
    client: &mut scriptos_system_services::pm_ordinary::OrdinaryReclaimClient,
    expected_sequence: u64,
) {
    use runtime_native::trap::{KernelCallError, KernelCallSuccess, StartTargetProcessResult, TrapCall};
    use scriptos_system_services::pm_ordinary::CompletionConsumeReceipt;
    use shared::completion_record::COMPLETION_RECORD_BYTES;
    use shared::kernel_abi::ProcessCompletionAckOutcome;
    let life = FormalRuntime::lifecycle_ptr(runtime);
    let completion = (&*life).completion_record(process).unwrap();
    let mut expected = [0; COMPLETION_RECORD_BYTES];
    completion.encode_observation_into(&mut expected).unwrap();
    // A real approved PM stack range across two resident pages, below its initial user SP.
    let sp = (*(pm.frame() as *const NativeTrapFrame)).regs[2] as u64;
    let va = (sp & !4095) - 16;
    let permit = (&*life).prepare_current_completion_record_write(va).unwrap();
    assert_eq!(permit.page_count(), 2);
    drop(permit);
    assert_eq!((&*life).prepare_current_user_range(va, COMPLETION_RECORD_BYTES,
        crate::lifecycle::CurrentUserAccess::Write).err(), Some(KernelStatus::InvalidDescriptor));
    let now = if completion.termination.cause == crate::lifecycle::TerminationCause::StartFailed { 1_902 } else { 1_007 };
    let deadline = AbsoluteDeadline::new(now + 800, 9);
    let call = |call: TrapCall, output: &mut [u8; COMPLETION_RECORD_BYTES], fail_body: bool| {
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
            shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap()
            else { panic!("original SDK CapInvoke"); };
        dispatch_formal_ordinary_pm_reclaim_with_io(runtime, publication, pm, request,
            || Ok(observed_now(runtime, now)), |permit, offset, bytes| {
                assert_eq!((permit.local_va(), permit.bytes()), (va, COMPLETION_RECORD_BYTES));
                assert!(offset + bytes.len() <= output.len());
                if fail_body && offset == 8 { return Err(KernelStatus::InvalidUserBuffer); }
                output[offset..offset + bytes.len()].copy_from_slice(bytes);
                Ok(())
            }).map(|reply| KernelCallSuccess::from_result_words(reply.words).unwrap())
            .map_err(KernelCallError::Kernel)
    };
    let mut output = [0xa5; COMPLETION_RECORD_BYTES];
    let local = raw.decode().unwrap();
    let stale = RawHandle::new(local.slot, local.generation + 1, HandleType::Process).unwrap();
    for bad in [shared::system_boot::pm_process_self_handle(), stale] {
        for rejected in [TrapCall::read_process_completion(bad, completion.exit.raw(), va, deadline).unwrap(),
            TrapCall::acknowledge_process_completion(bad, completion.exit.raw(), deadline).unwrap()]
        {
            assert!(matches!(call(rejected, &mut output, false), Err(KernelCallError::Kernel(_))));
            assert_eq!(output, [0xa5; COMPLETION_RECORD_BYTES]);
            assert_eq!((&*life).completion_acknowledged(process, completion.exit), Ok(false));
        }
    }
    let torn = FormalFirstVuExecution::new(pm.process(), pm.thread(), pm.address_space_satp(),
        pm.frame() + 8, pm.kernel_stack_top());
    for rejected in [TrapCall::read_process_completion(raw, completion.exit.raw(), va, deadline).unwrap(),
        TrapCall::acknowledge_process_completion(raw, completion.exit.raw(), deadline).unwrap()]
    {
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
            shared::kernel_abi::decode_request(rejected.call() as u64, rejected.words()).unwrap() else { panic!(); };
        assert_eq!(dispatch_formal_ordinary_pm_reclaim_with_io(runtime, publication, &torn, request,
            || panic!("wrong current before clock"), |_, _, _| panic!("wrong current before copy")).err(),
            Some(KernelStatus::StalePermit));
        assert_eq!((&*life).completion_acknowledged(process, completion.exit), Ok(false));
    }
    let wrong = TrapCall::read_process_completion(raw, completion.exit.raw() + 1, va, deadline).unwrap();
    assert_eq!(call(wrong, &mut output, false), Err(KernelCallError::Kernel(KernelStatus::StalePermit)));
    assert_eq!(output, [0xa5; COMPLETION_RECORD_BYTES]);
    let wrong_ack = TrapCall::acknowledge_process_completion(raw, completion.exit.raw() + 1, deadline).unwrap();
    assert_eq!(call(wrong_ack, &mut output, false), Err(KernelCallError::Kernel(KernelStatus::StalePermit)));
    assert_eq!((&*life).completion_acknowledged(process, completion.exit), Ok(false));
    let bad_va = TrapCall::read_process_completion(raw, completion.exit.raw(), u64::MAX - 1279, deadline).unwrap();
    assert_eq!(call(bad_va, &mut output, false), Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor)));
    let target = StartTargetProcessResult::from_call_success(KernelCallSuccess {
        words: [raw.raw(), epoch.raw(), 0],
    }).unwrap();
    assert_eq!(cache.targets[0], None, "the same cache row must have been consumed before reuse");
    assert_eq!(cache.journal.record(0), None);
    cache.targets[0] = Some(target);
    let targets = &cache.targets;
    let journal = &mut cache.journal;
    client.progress(targets, journal, va, &mut output, || Ok(deadline),
        &mut |c, out| call(c, out, false)).unwrap(); // compact Completed selects Read
    let exact_read = TrapCall::read_process_completion(raw, completion.exit.raw(), va, deadline).unwrap();
    assert_eq!(client.progress(targets, journal, va, &mut output, || Ok(deadline), &mut |c, out| {
        assert_eq!(c, exact_read); call(c, out, true)
    }), Err(KernelCallError::Kernel(KernelStatus::InvalidUserBuffer)));
    assert_eq!(journal.entry(0), None);
    assert_eq!(&output[..8], &[0; 8]);
    let unknown = KernelCallError::UnknownKernelStatus(0xc057);
    assert_eq!(client.progress(targets, journal, va, &mut output, || panic!("exact retry"), &mut |c, out| {
        assert_eq!(c, exact_read); call(c, out, false).unwrap(); Err(unknown)
    }), Err(unknown));
    assert_eq!(journal.entry(0), None, "residual canonical bytes are not a successful delivery");
    assert_eq!((&*life).completion_acknowledged(process, completion.exit), Ok(false));
    client.progress(targets, journal, va, &mut output, || panic!("exact read retry"),
        &mut |c, out| { assert_eq!(c, exact_read); call(c, out, false) }).unwrap();
    assert_eq!(journal.record(0), Some(&expected));
    assert_eq!(journal.entry(0).unwrap().sequence, expected_sequence);
    assert_eq!(journal.entry(0).unwrap().outcome, None);
    assert_eq!((&*life).completion_acknowledged(process, completion.exit), Ok(false), "custody precedes ACK");
    let exact_ack = TrapCall::acknowledge_process_completion(raw, completion.exit.raw(), deadline).unwrap();
    assert_eq!(client.progress(targets, journal, va, &mut output, || Ok(deadline), &mut |c, out| {
        assert_eq!(c, exact_ack); call(c, out, false).unwrap(); Err(unknown)
    }), Err(unknown));
    assert_eq!((&*life).completion_acknowledged(process, completion.exit), Ok(true));
    assert_eq!(journal.entry(0).unwrap().outcome, None);
    client.progress(targets, journal, va, &mut output, || panic!("exact ACK retry"),
        &mut |c, out| { assert_eq!(c, exact_ack); call(c, out, false) }).unwrap();
    assert_eq!(journal.entry(0).unwrap().outcome, Some(ProcessCompletionAckOutcome::Acknowledged));
    assert_eq!(journal.record(0), Some(&expected));
    assert_eq!((&*life).process_handle_table(pm.process()).unwrap()
        .resolve(raw, HandleType::Process, Rights::NONE).unwrap().object, process);
    client.progress(targets, journal, va, &mut output, || panic!("journaled row skipped"),
        &mut |_, _| panic!("no Observe, ACK or Close after custody" )).unwrap();
    FormalRuntime::validate_formal_current_pm_trap(runtime).unwrap();
    (&*publication).exact_current_handles(pm).unwrap();
    // This receipt stands for Assembler's separately verified durable append. The actual current
    // PM Kernel Close executes here; RawStore/PM server/Guest composition is a separate gate.
    let receipt = CompletionConsumeReceipt { sequence: expected_sequence, outcome: ProcessCompletionAckOutcome::Acknowledged,
        digest: *blake3::hash(&expected).as_bytes() };
    let mut close = cache.prepare_consume(receipt).unwrap().unwrap();
    assert_eq!(close.progress(cache, &mut |call| {
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
            shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap()
            else { panic!("typed Coord Close"); };
        FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(runtime, pm, request,
            || panic!("typed Coord Close has no Clock"))
            .map(|reply| KernelCallSuccess::from_result_words(reply.words).unwrap())
            .map_err(KernelCallError::Kernel)
    }), Ok(receipt));
    assert_eq!(cache.targets[0], None);
    assert_eq!(cache.journal.record(0), None);
    assert_eq!(cache.prepare_consume(receipt), Ok(None));
    assert_eq!((&*life).process_handle_table(pm.process()).unwrap()
        .resolve(raw, HandleType::Process, Rights::NONE), Err(KernelStatus::StaleHandle));
    FormalRuntime::validate_formal_current_pm_trap(runtime).unwrap();
}

#[test]
fn native_pm_completion_reads_actual_unpublished_start_failed_closure_before_ack() {
    let (storage, starts) = ready();
    unsafe {
        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
        let (prepared, _, backings) = observation_prepare_child(runtime, starts);
        let permit = move_to_pm(runtime, publication, starts, prepared.permit);
        let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
        let acquired = observation_acquire(runtime, &pm, permit);
        stage_actual_initial_pair(runtime, &pm, permit);
        let life = &mut *FormalRuntime::lifecycle_ptr(runtime);
        let process = life.process_handle_table(pm.process()).unwrap()
            .resolve(acquired.process(), HandleType::Process, Rights::NONE).unwrap().object;
        let permit_object = life.process_handle_table(pm.process()).unwrap()
            .resolve(permit, HandleType::StartPermit, Rights::NONE).unwrap().object;
        let terminal = life.preflight_ordinary_start_permit_wait_terminal(permit_object,
            &*FormalRuntime::waits_ptr(runtime)).unwrap();
        let crate::lifecycle::OrdinaryStartCommitAttempt::FailurePending(pending) = {
            let mut routed = crate::endpoint::NamespaceObjectRouter::new(
                &mut *FormalRuntime::endpoints_ptr(runtime),
                &mut *FormalRuntime::objects_ptr(runtime));
            life.preflight_ordinary_owned_start_commit(pm.process(), permit,
                &mut routed, Deadline::new(1_901, 9))
        }.unwrap() else { panic!("original expired grant"); };
        let term = life.commit_ordinary_start_failed_attempt(pending).termination();
        let mut wakes = WakeBatch::new();
        life.commit_ordinary_start_permit_wait_terminal(&mut *FormalRuntime::waits_ptr(runtime), terminal, &mut wakes);
        assert!(wakes.as_slice().is_empty());
        FormalRuntime::prepare_ordinary_start_failed_target_reclaim(runtime, permit_object).unwrap();
        let (source, wait) = park_genuine_runtime_current(runtime, publication, &pm);
        backings();
        assert!(FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime).unwrap());
        let pm = observation_resume_parked_pm(runtime, publication, source, wait, &pm);
        let life = &*FormalRuntime::lifecycle_ptr(runtime);
        let completed = life.completion_record(process).unwrap();
        assert_eq!(completed.termination, term);
        assert_eq!(completed.address_space_closure.kind(),
            crate::lifecycle::AddressSpaceClosureKind::OrdinaryUnpublishedRollback);
        exercise_completed_pm_custody(runtime, publication, &pm, acquired.process(), process, term.lifecycle_epoch);
    }
}

#[test]
fn ordinary_pm_can_release_its_received_namespace() {
    let (storage, starts) = ready();
    unsafe {
        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
        let (prepared, _, _backings) = observation_prepare_child(runtime, starts);
        let (permit, _) = move_to_pm_for_repeated_completion_test(runtime, publication, starts, prepared.permit);
        let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
        let life = &*FormalRuntime::lifecycle_ptr(runtime);
        let table = life.process_handle_table(pm.process()).unwrap();
        let permit = table.resolve(permit, HandleType::StartPermit, Rights::NONE).unwrap().object;
        let birth = life.ordinary_namespace_birth(permit).unwrap().unwrap();
        let namespace = table.unique_occupied_handle_for_object(birth.namespace).unwrap().unwrap().0;
        let call = runtime_native::trap::TrapCall::close_namespace(namespace).unwrap();
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
            shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap() else { panic!(); };
        assert_eq!(FormalRuntime::dispatch_formal_namespace_close(runtime, &pm, request).unwrap().words, [0; 4]);
        assert_eq!(FormalRuntime::dispatch_formal_namespace_close(runtime, &pm, request), Err(KernelStatus::StaleHandle));
    }
}

#[test]
fn native_pm_completion_journal_reuses_one_row_after_33_typed_consumes() {
    use scriptos_system_services::pm_ordinary::{OrdinaryReclaimCache, OrdinaryReclaimClient};
    use runtime_native::trap::{StartCommitResult, TrapCall};
    let (storage, starts) = ready();
    let mut cache_storage = core::mem::MaybeUninit::uninit();
    let cache = OrdinaryReclaimCache::<32>::initialize(&mut cache_storage);
    let mut client = OrdinaryReclaimClient::default();
    unsafe {
        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
        let provider_raw = RawHandle::new(shared::system_boot::ASSEMBLER_NAMESPACE_PROVIDER_SLOT,
            shared::system_boot::BOOT_INITIAL_HANDLE_GENERATION, HandleType::Endpoint).unwrap();
        let provider = (&*FormalRuntime::lifecycle_ptr(runtime))
            .process_handle_table(starts[8].process).unwrap()
            .resolve(provider_raw, HandleType::Endpoint, Rights::NONE).unwrap().object;
        let provider_references = (&*FormalRuntime::endpoints_ptr(runtime))
            .endpoint_reference_count_for_test(provider).unwrap();
        let mut previous_raw = None;
        // The Host workload services the original finite Audit capsules as the real Audit
        // root does. Keep all drained records; no cumulative prefix ACK or capacity reset.
        let mut terminal_audit = Vec::new();
        for sequence in 1..=33 {
            let (prepared, authority, backings) = observation_prepare_child(runtime, starts);
            let (permit, invocation) = move_to_pm_for_repeated_completion_test(
                runtime, publication, starts, prepared.permit);
            let pm = match (&*FormalRuntime::lifecycle_ptr(runtime)).current_formal_execution() {
                Ok(current) => { assert_eq!(current.process(), starts[0].process); current },
                Err(_) => resume_genuine_runtime_thread(runtime, publication, starts[0]),
            };
            let acquired = observation_acquire(runtime, &pm, permit);
            if let Some(previous) = previous_raw { assert_ne!(acquired.process(), previous); }
            previous_raw = Some(acquired.process());
            let life = &mut *FormalRuntime::lifecycle_ptr(runtime);
            let process = life.process_handle_table(pm.process()).unwrap()
                .resolve(acquired.process(), HandleType::Process, Rights::NONE).unwrap().object;
            let permit_object = life.process_handle_table(pm.process()).unwrap()
                .resolve(permit, HandleType::StartPermit, Rights::NONE).unwrap().object;
            let birth = life.ordinary_namespace_birth(permit_object).unwrap().unwrap();
            let namespace = life.process_handle_table(pm.process()).unwrap()
                .unique_occupied_handle_for_object(birth.namespace).unwrap().unwrap().0;
            let (_, _, descriptors, self_stage, namespace_stage) =
                pm_staging_inputs(runtime, pm.process(), permit, namespace, birth.plan);
            assert_eq!(execute_pm_stage(runtime, &pm, self_stage).unwrap().words, [0, 1, 0, 0]);
            assert_eq!(execute_pm_stage(runtime, &pm, namespace_stage).unwrap().words, [0, 2, 0, 0]);
            for descriptor in descriptors {
                let table = life.process_handle_table_mut(pm.process()).unwrap();
                let raw = table.unique_occupied_handle_for_object(descriptor).unwrap().unwrap().0;
                table.close(raw, &mut *FormalRuntime::objects_ptr(runtime)).unwrap();
            }
            assert!(matches!(ordinary_commit_wire(runtime, &pm, permit,
                AbsoluteDeadline::new(1_800, 9), || Ok(observed_now(runtime, 1_007))).unwrap(),
                StartCommitResult::Started { lifecycle_epoch, .. } if lifecycle_epoch == acquired.lifecycle_epoch()));
            let child = life.start_fact(process).unwrap();

            // Match the ordinary PM server: close the consumed permit before its scalar Reply.
            let close = life.preflight_ordinary_start_permit_owned_close(pm.process(), permit,
                KernelStatus::Cancelled).unwrap();
            let waits = &mut *FormalRuntime::waits_ptr(runtime);
            let terminal = life.preflight_ordinary_start_permit_wait_terminal(permit_object, waits).unwrap();
            let wait_source = life.resolve_ordinary_start_permit_wait_source(permit_object,
                shared::kernel_abi::START_PERMIT_READY_MASK).unwrap();
            waits.preflight_destroy_unregistered_source(wait_source).unwrap();
            let mut objects = crate::endpoint::NamespaceObjectRouter::new(
                &mut *FormalRuntime::endpoints_ptr(runtime), &mut *FormalRuntime::objects_ptr(runtime));
            assert!(life.commit_ordinary_start_permit_owned_close_with_terminal(close, &mut objects,
                |life, permit, _| {
                    let mut wakes = WakeBatch::new();
                    life.commit_ordinary_start_permit_wait_terminal(waits, terminal, &mut wakes);
                    assert!(wakes.as_slice().is_empty());
                    let destroy = life.preflight_ordinary_start_permit_wait_destroy(permit, waits).unwrap();
                    assert!(life.commit_ordinary_start_permit_wait_destroy(waits, destroy).as_slice().is_empty());
                }).is_none());
            drop(objects);
            {
                let (caller, provider) = life.live_tables_mut(starts[8].process, pm.process()).unwrap();
                let object = provider.unique_occupied_capability(HandleType::Reply, Rights::NONE).unwrap().object;
                let reply = provider.unique_occupied_handle_for_object(object).unwrap().unwrap().0;
                let mut ipc = IpcAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
                    &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::replies_ptr(runtime),
                    &mut *FormalRuntime::waits_ptr(runtime));
                let committed = ipc.reply(provider, caller, &mut *FormalRuntime::objects_ptr(runtime), reply,
                    crate::ipc_core::ReplyRequest { provider: pm.process(), now: Deadline::new(1_008, 9),
                        provider_status: 0, inline: [shared::process_service::StartOrdinaryStatus::Started as u64, 0],
                        descriptor: RawHandle::INVALID, attachment_count: 0 }).unwrap();
                assert!(committed.wakes.as_slice().is_empty());
                let result = ipc.take_result(caller, &mut *FormalRuntime::objects_ptr(runtime), invocation,
                    Deadline::new(1_009, 9)).unwrap();
                assert_eq!(result.delivery_status, KernelStatus::Success);
                assert_eq!(result.result.transport, KernelStatus::Success);
                assert_eq!((result.result.provider_status, result.result.inline), (0, [0, 0]));
                ipc.close_invocation_handle(caller, &mut *FormalRuntime::objects_ptr(runtime), invocation).unwrap();
            }
            let (pm_source, pm_wait) = park_genuine_runtime_current(runtime, publication, &pm);
            let current = resume_genuine_runtime_thread(runtime, publication, child);
            let namespace = life.process_handle_table(process).unwrap()
                .unique_occupied_handle_for_object(birth.namespace).unwrap().unwrap().0;
            let call = TrapCall::close_namespace(namespace).unwrap();
            let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
                shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap() else { panic!(); };
            assert_eq!(FormalRuntime::dispatch_formal_namespace_close(runtime, &current, request).unwrap().words, [0; 4]);
            assert_eq!((&*FormalRuntime::endpoints_ptr(runtime)).namespace_binding(birth.namespace), Err(KernelStatus::StaleHandle));
            assert_eq!((&*FormalRuntime::endpoints_ptr(runtime)).endpoint_reference_count_for_test(provider), Ok(provider_references));
            let waits = &mut *FormalRuntime::waits_ptr(runtime);
            let preview = waits.preflight_publish_readiness_batch::<1>(&[(pm_source, 1, false)]).unwrap();
            let mut future = (&*publication).preflight_formal_future_wake_batch(&preview).unwrap();
            assert_eq!(waits.commit_publish_readiness_batch(preview).as_slice(), &[pm_wait]);
            (&mut *publication).commit_formal_future_wake_batch_in_place(waits, &mut future);
            let pm = discovery_child_exit(storage.0, &current);
            assert_eq!(pm.process(), starts[0].process);
            let (source, wait) = park_genuine_runtime_current(runtime, publication, &pm);
            assert!(FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime).unwrap());
            backings();
            assert!(FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime).unwrap());
            let pm = observation_resume_parked_pm(runtime, publication, source, wait, &pm);
            exercise_completed_pm_custody_with_cache(runtime, publication, &pm, acquired.process(),
                process, child.lifecycle_epoch, cache, &mut client, sequence);
            assert!(cache.targets.iter().all(Option::is_none));
            assert_eq!(cache.journal.entry(0), None);
            let mut audit = crate::invocation::InvocationAuthority::new(&mut *FormalRuntime::invocations_ptr(runtime),
                &mut *FormalRuntime::waits_ptr(runtime));
            loop {
                match audit.take_terminal_audit() {
                    Ok(record) => terminal_audit.push(record),
                    Err(KernelStatus::WouldBlock) => break,
                    Err(status) => panic!("original terminal Audit capsule drain: {status:?}"),
                }
            }
            drop(audit);
            let _ = yield_genuine_to(runtime, publication, starts[8].process);
            // The manual Host workload also retires StartPrepare's original zero-right
            // creator observation. It owns no Process arena reference or PM coordinator grant.
            let table = life.process_handle_table_mut(starts[8].process).unwrap();
            let observer = table.resolve(prepared.process, HandleType::Process, Rights::NONE).unwrap();
            assert_eq!(observer.object, process);
            assert_eq!(observer.grant.bounds.rights, Rights::NONE);
            table.close(prepared.process, &mut *FormalRuntime::objects_ptr(runtime)).unwrap();
            let authority_raw = life.process_handle_table(starts[8].process).unwrap()
                .unique_occupied_handle_for_object(authority).unwrap().unwrap().0;
            life.close_local_system_launch_authority(starts[8].process, authority_raw).unwrap();
            let _ = yield_genuine_to(runtime, publication, starts[0].process);
        }
        assert_eq!(terminal_audit.len(), 66, "both original MM transfer and PM Start per child are retained");
        assert!(terminal_audit.windows(2).all(|pair| pair[0].event.sequence < pair[1].event.sequence),
            "retain every original terminal Audit fact in creation order");
    }
}

// Separate from the scripted journal-capacity test: this executes the original current PM
// ProcessExitDeclare -> prepared PM D90 -> Unhealthy mechanism. It does not claim the actual
// profile can hold 32 journal grants, hardware trap return, or the full generation cleanup tail.
#[test]
fn native_pm_capacity_failure_self_exit_establishes_original_unhealthy_barrier() {
    let (storage, starts) = ready();
    unsafe {
        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
        let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
        let call = runtime_native::trap::TrapCall::process_exit_declare(KernelStatus::ResourceExhausted as u32, 0);
        let shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
            shared::kernel_abi::CurrentExecutionRequest::ProcessExitDeclare { status, .. }) =
            shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap()
            else { panic!("original PM fatal syscall"); };
        let mut d90 = core::mem::MaybeUninit::<crate::production_runtime::ProductionPreparedBootPmD90>::uninit();
        FormalRuntime::prepare_formal_pm_termination_into(runtime, &pm,
            crate::lifecycle::TerminationCause::ExitDeclared, crate::lifecycle::TerminationActor::ProcessSelf,
            status as u64, None, d90.as_mut_ptr()).unwrap();
        FormalRuntime::commit_prevalidated_formal_pm_termination_in_place(runtime, d90.as_mut_ptr());
        let ledger = &*FormalRuntime::boot_generation_ptr(runtime);
        assert_eq!(ledger.phase(), crate::boot_generation_ledger::BootGenerationPhase::Unhealthy);
        assert!(matches!(ledger.health().unwrap().unhealthy,
            Some(crate::boot_generation_ledger::BootGenerationFirstFailure::Root { root_index: 0, .. })));
        let term = (&*FormalRuntime::lifecycle_ptr(runtime)).termination_fact(pm.process()).unwrap();
        assert_eq!(term.status, KernelStatus::ResourceExhausted as u64);
        assert_eq!(term.cause, crate::lifecycle::TerminationCause::ExitDeclared);
        assert_eq!(term.actor, crate::lifecycle::TerminationActor::ProcessSelf);
    }
}

#[test]
fn canonical_reserved_cleanup_epoch_and_revoke_close_before_completion_ack() {
    for revoke in [false, true] {
        exercise_reserved_cleanup_runtime(revoke, true);
    }
}

#[test]
fn canonical_reserved_cleanup_epoch_and_revoke_close_after_ack_and_reuse() {
    for revoke in [false, true] {
        exercise_reserved_cleanup_runtime(revoke, false);
    }
}

// All lasting custody belongs to the original Runtime. Only the existing finite
// Source/backing/timer transports are Host inputs; no PM binary or hardware tail.
fn exercise_reserved_cleanup_runtime(revoke: bool, close_before_ack: bool) {
    use crate::lifecycle::{LifecycleEpoch, ProcessLifecycle, TerminationCause};
    use runtime_native::trap::{KernelCallSuccess, ProcessReclaimResult, TrapCall};
    use shared::kernel_abi::{ProcessReclaimPhase as Phase, ProcessReclaimBlocker as Blocker};
    use shared::workspace_memory_gateway::{WorkspaceMemoryPage as Page,
        WorkspaceMemoryAction as Action, MemoryOperationState as State,
        MemoryOperationRequest, WorkspaceMemoryStatus as Status};
    use crate::boot_resident_gateway::{with_test_workspace_exchange, BootResidentTransportFailure as Failure};
    use std::rc::Rc;
    let (storage, starts) = ready_with_semantic_adapter(true);
    unsafe {
        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
        let life = FormalRuntime::lifecycle_ptr(runtime);
        let issuer = (&*life).process_handle_table(starts[8].process).unwrap()
            .resolve(shared::system_boot::m1_system_assembler_launch_issuer_handle(),
                HandleType::LaunchAuthority, Rights::NONE).unwrap().object;
        let original_parent = (&*life).system_issuer_usage_for_test(issuer).unwrap();
        let free_pages = (&*life).address_space_free_pool_pages();
        let (prepared, authority, _backings) = observation_prepare_child(runtime, starts);
        let process = (&*life).process_handle_table(starts[8].process).unwrap()
            .resolve(prepared.process, HandleType::Process, Rights::NONE).unwrap().object;
        let old_la = (&*life).process_handle_table(starts[8].process).unwrap()
            .unique_occupied_handle_for_object(authority).unwrap().unwrap().0;
        let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
        let (pm_source, pm_wait) = reserved_cleanup_park(runtime, publication, &pm, 1_003);
        let assembler = resume_genuine_runtime_thread(runtime, publication, starts[8]);
        let (invocation, permit, endpoint) = publish_to_pm_reserved(runtime, starts, prepared.permit);
        assert_eq!((&*life).process_handle_table(starts[0].process).unwrap().pending(), 2);
        let space = (&*life).ordinary_start_permit_retained_space(permit).unwrap().unwrap();
        let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
        let source = (&*life).resolve_ordinary_start_permit_wait_source(permit,
            shared::kernel_abi::START_PERMIT_READY_MASK).unwrap();
        let invocation_object = (&*life).process_handle_table(starts[8].process).unwrap()
            .resolve(invocation, HandleType::Invocation, Rights::NONE).unwrap().object;
        let mut replacement = if revoke {
            (&mut *life).revoke_launch_authority(authority).unwrap();
            Some(reserved_cleanup_replacement(runtime, starts, issuer, authority, 1_006))
        } else {
            (&mut *life).set_authority_revocation_epoch(authority, 1).unwrap();
            None
        };
        let charged = (original_parent.0 + 1, original_parent.1 - 1,
            original_parent.2, original_parent.3);
        assert_eq!((&*life).system_issuer_usage_for_test(issuer), Ok(charged));
        let before = ((&*life).process_handle_table(starts[0].process).unwrap().snapshot_id(),
            (&*life).process_handle_table(starts[8].process).unwrap().snapshot_id(),
            (&*life).authority_usage(authority), (&*life).process_lifecycle(process));
        let cancel = TrapCall::invocation_cancel(invocation).unwrap();
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(mut malformed) =
            shared::kernel_abi::decode_request(cancel.call() as u64, cancel.words()).unwrap()
            else { panic!("SDK Cancel framing"); };
        malformed.inline_words[0] = 1;
        let mut negative = MaybeUninit::<crate::production_runtime::PreparedFormalOrdinaryInvocationCancel>::uninit();
        assert_eq!(FormalRuntime::preflight_formal_ordinary_invocation_cancel_with_clock_into(
            runtime, &assembler, malformed, negative.as_mut_ptr(),
            || panic!("bad Cancel shape precedes clock")), Err(KernelStatus::InvalidDescriptor));
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
            shared::kernel_abi::decode_request(cancel.call() as u64, cancel.words()).unwrap() else { panic!() };
        assert!(FormalRuntime::preflight_formal_ordinary_invocation_cancel_with_clock_into(
            runtime, &pm, request, negative.as_mut_ptr(),
            || panic!("wrong current proof precedes clock")).is_err());
        assert_eq!(((&*life).process_handle_table(starts[0].process).unwrap().snapshot_id(),
            (&*life).process_handle_table(starts[8].process).unwrap().snapshot_id(),
            (&*life).authority_usage(authority), (&*life).process_lifecycle(process)), before);
        assert_eq!((&*life).system_issuer_usage_for_test(issuer), Ok(charged));
        FormalRuntime::preflight_formal_ordinary_invocation_cancel_with_clock_into(
            runtime, &assembler, request, negative.as_mut_ptr(), || Ok(observed_now(runtime, 1_007))).unwrap();
        FormalRuntime::prepare_formal_ordinary_cancel_bulk_terminal_in_place(runtime, negative.as_mut_ptr()).unwrap();
        let (drift_source, drift_wait) = reserved_cleanup_park(runtime, publication, &assembler, 1_007);
        assert!(FormalRuntime::revalidate_formal_ordinary_invocation_cancel(runtime, negative.assume_init_ref()).is_err());
        FormalRuntime::abort_formal_ordinary_invocation_cancel_in_place(runtime, negative.as_mut_ptr());
        assert_eq!(((&*life).process_handle_table(starts[0].process).unwrap().snapshot_id(),
            (&*life).process_handle_table(starts[8].process).unwrap().snapshot_id(),
            (&*life).authority_usage(authority), (&*life).process_lifecycle(process)), before);
        assert_eq!((&*life).system_issuer_usage_for_test(issuer), Ok(charged));
        let assembler = reserved_cleanup_wake_root(runtime, publication, drift_source, drift_wait, starts[8]);
        reserved_cleanup_cancel(runtime, publication, &assembler, request).unwrap();
        assert_eq!((&*life).process_handle_table(starts[0].process).unwrap().pending(), 0);
        assert_eq!(crate::invocation::InvocationAuthority::new(
            &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime))
            .result(invocation_object).unwrap().transport, KernelStatus::Cancelled);
        let term = (&*life).termination_fact(process).unwrap();
        assert_eq!(term.cause, TerminationCause::StartFailed);
        assert_eq!(term.status, KernelStatus::Cancelled as u64);
        assert_eq!(term.process, process);
        assert!((&*life).start_fact(process).is_err());
        assert_eq!((&*FormalRuntime::waits_ptr(runtime)).source_snapshot(source), Err(KernelStatus::StaleHandle));
        assert!((&*life).resolve_ordinary_start_permit_wait_source(permit,
            shared::kernel_abi::START_PERMIT_READY_MASK).is_err());
        assert_eq!((&*life).system_issuer_usage_for_test(issuer), Ok(charged));
        let (assembler_source, assembler_wait) = reserved_cleanup_park(runtime, publication, &assembler, 1_007);
        let pm = observation_resume_parked_pm(runtime, publication, pm_source, pm_wait, &pm);
        let acquired = discovery_wire(runtime, &pm, process.slot).unwrap().target().unwrap().unwrap();
        assert_eq!(acquired.lifecycle_epoch(), term.lifecycle_epoch.raw());
        assert_eq!((&*life).process_handle_table(pm.process()).unwrap()
            .resolve(acquired.process(), HandleType::Process, Rights::NONE).unwrap().object, process);
        let control = &mut *FormalRuntime::memory_control_ptr(runtime);
        let (key, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
        assert!(lease.is_address_space_owned() && !lease.is_closing() && !lease.is_physically_closed());
        assert_eq!(lease.address_space_cleanup_exit(), None);
        let mut records: Vec<(MemoryOperationRequest, State)> = Vec::new();
        for (_, binding) in lease.ordinary_outputs() {
            let creation = (&*FormalRuntime::objects_ptr(runtime)).ordinary_output_creation(binding.id).unwrap();
            records.push((creation.virtual_reservation, State::Committed));
            records.push((creation.residency, State::Sealed));
        }
        let active = (&*FormalRuntime::boot_generation_ptr(runtime)).retained_mm_memory_control_fact().unwrap();
        for slot in 2..5 {
            let state = control.ordinary_private_test_state(active, key, slot).unwrap();
            records.push((state.0, State::Committed));
            records.push((state.1, State::Committed));
        }
        assert_eq!(records.len(), 10);
        let calls = Rc::new(Cell::new(0usize));
        let acks = Rc::new(Cell::new(0usize));
        let lost = Rc::new(Cell::new(false));
        let (backend_calls, backend_acks, backend_lost) = (calls.clone(), acks.clone(), lost.clone());
        let mut lost_request = None;
        let backend = Box::new(move |bytes: &mut [u8; 4096]| {
            let sent = Page::parse_digest_verified(bytes).unwrap();
            let request = sent.request_parts();
            let (_, state) = records.iter_mut().find(|(record, _)| *record == request)
                .ok_or(Failure::Fatal(KernelStatus::StalePermit))?;
            backend_calls.set(backend_calls.get() + 1);
            let next = match sent.action() {
                Action::Prepare => *state,
                Action::Release if matches!(*state, State::Committed | State::Sealed | State::Released) => State::Released,
                Action::Acknowledge if matches!(*state, State::Released | State::Aborted | State::Acknowledged) => {
                    if *state != State::Acknowledged { backend_acks.set(backend_acks.get() + 1); }
                    State::Acknowledged
                }
                _ => return Err(Failure::Fatal(KernelStatus::WrongState)),
            };
            *state = next;
            if sent.action() == Action::Release && !backend_lost.get() {
                backend_lost.set(true); lost_request = Some(sent); return Err(Failure::Uncertain);
            }
            if let Some(previous) = lost_request.take() { assert_eq!(sent, previous); }
            *bytes = Page::response(sent, Status::Success, Some(next)).unwrap().encode().unwrap();
            Ok(())
        });
        let execute = |call: TrapCall| {
            let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
                shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap() else { panic!() };
            dispatch_formal_ordinary_pm_reclaim_with_clock(runtime, publication, &pm, request,
                || Ok(observed_now(runtime, 1_008)))
                .map(|reply| KernelCallSuccess::from_result_words(reply.words).unwrap())
        };
        let remaining_pages = || {
            let Some((_, lease)) = (&*FormalRuntime::memory_control_ptr(runtime))
                .ordinary_address_space_owner(object).unwrap() else { return 0; };
            match (&*life).address_space_phase(object).unwrap() {
                crate::lifecycle::AddressSpacePhase::DraftBound => 5,
                crate::lifecycle::AddressSpacePhase::DetachedAwaitingScrub => {
                    let crate::lifecycle::OrdinaryCreatorProgress::AwaitingScrub { remaining_pages } =
                        (&*life).ordinary_creator_progress(lease).unwrap() else { panic!("original D130 cursor"); };
                    remaining_pages
                }
                _ => panic!("original DraftBound or detached ownership before completion"),
            }
        };
        let page_key = (&*FormalRuntime::boot_ptr(runtime)).workspace_exchange_page_key_for_test().unwrap();
        let deadline = AbsoluteDeadline::new(1_800, 9);
        with_test_workspace_exchange(page_key, backend, || {
            let mut observation = ProcessReclaimResult::from_observe_success(
                execute(TrapCall::observe_process_reclaim(acquired.process(), deadline).unwrap()).unwrap()).unwrap().observation();
            assert_eq!(observation.phase(), Phase::ExitPending);
            let mut crossed_idle = false;
            for _ in 0..64 {
                let expected = observation.sequence();
                let call = TrapCall::progress_process_reclaim(acquired.process(), term.exit.raw(), expected, deadline).unwrap();
                let before_calls = calls.get();
                let before_pages = remaining_pages();
                observation = ProcessReclaimResult::from_progress_success(term.exit.raw(), expected,
                    execute(call).unwrap_or_else(|status| {
                        let (key, lease) = (&*FormalRuntime::memory_control_ptr(runtime)).ordinary_address_space_owner(object).unwrap().unwrap();
                        let output_states: Vec<_> = lease.ordinary_outputs().map(|(_, binding)| {
                            let objects = &*FormalRuntime::objects_ptr(runtime);
                            let creation = objects.ordinary_output_creation(binding.id).unwrap();
                            objects.preflight_ordinary_output_closing(binding.id, creation.owner)
                        }).collect();
                        panic!("reserved cleanup revoke={revoke} close_before_ack={close_before_ack} seq={expected} AS={:?} pages={before_pages} backend_calls={} acks={} status={status:?}; key={key} AS_owned={} closing={} physical_closed={} cleanup_exit={:?} output_states={output_states:?} MM={:?}",
                            (&*life).address_space_phase(object), calls.get(), acks.get(), lease.is_address_space_owned(),
                            lease.is_closing(), lease.is_physically_closed(), lease.address_space_cleanup_exit(),
                            (&*FormalRuntime::boot_generation_ptr(runtime)).retained_mm_memory_control_fact())
                    })).unwrap().observation();
                assert!(calls.get() - before_calls <= 1);
                let after_pages = remaining_pages();
                assert!(after_pages <= before_pages && before_pages - after_pages <= 1);
                assert_ne!(observation.blocker(), Blocker::Unsupported);
                assert_eq!((&*life).termination_fact(process), Ok(term));
                assert_eq!((&*life).system_issuer_usage_for_test(issuer).unwrap().0, charged.0);
                if let Some((_, object)) = replacement { assert_eq!((&*life).authority_usage(object), Ok((1, 0))); }
                if observation.phase() == Phase::Completed { break; }
                assert_eq!((&*life).system_issuer_usage_for_test(issuer), Ok(charged));
                if observation.sequence() > expected {
                    let before_replay = calls.get();
                    assert_eq!(ProcessReclaimResult::from_progress_success(term.exit.raw(), expected,
                        execute(call).unwrap()).unwrap().observation(), observation);
                    assert_eq!(calls.get(), before_replay);
                    assert_eq!(remaining_pages(), after_pages);
                }
                if !crossed_idle {
                    assert_eq!(observation.sequence(), 1);
                    assert_eq!((calls.get(), acks.get(), remaining_pages()), (0, 0, 5));
                    let (_, lease) = (&*FormalRuntime::memory_control_ptr(runtime)).ordinary_address_space_owner(object).unwrap().unwrap();
                    assert!(lease.is_closing() && lease.address_space_cleanup_exit().is_none());
                    let (source, wait) = reserved_cleanup_park(runtime, publication, &pm, 1_008);
                    for sequence in [2, 3] {
                        assert!((&*publication).resumable_idle_publication());
                        let before_calls = calls.get();
                        let before_pages = remaining_pages();
                        assert!(progress_generation_resources(runtime, publication, observed_now(runtime, 1_008)).unwrap());
                        assert_eq!((&*life).reclaim_progress_sequence(process, term.exit), Ok(sequence));
                        assert!(calls.get() - before_calls <= 1);
                        assert_eq!((calls.get(), acks.get(), remaining_pages()), (0, 0, 5));
                        assert!(before_pages - remaining_pages() <= 1);
                        assert_eq!((&*life).system_issuer_usage_for_test(issuer), Ok(charged));
                        let (actual_key, lease) = (&*FormalRuntime::memory_control_ptr(runtime)).ordinary_address_space_owner(object).unwrap().unwrap();
                        assert_eq!(actual_key, key);
                        assert!(lease.is_address_space_owned() && lease.is_closing());
                        assert_eq!((&*life).address_space_phase(object), Ok(if sequence == 2 {
                            crate::lifecycle::AddressSpacePhase::DraftBound
                        } else { crate::lifecycle::AddressSpacePhase::DetachedAwaitingScrub }));
                    }
                    let _ = observation_resume_parked_pm(runtime, publication, source, wait, &pm);
                    observation = ProcessReclaimResult::from_observe_success(
                        execute(TrapCall::observe_process_reclaim(acquired.process(), deadline).unwrap()).unwrap()).unwrap().observation();
                    assert_eq!(observation.sequence(), 3);
                    crossed_idle = true;
                }
            }
            assert!(crossed_idle);
            assert_eq!(observation.phase(), Phase::Completed);
            assert!(lost.get());
            assert_eq!(acks.get(), 10);
            assert!((&*FormalRuntime::memory_control_ptr(runtime)).ordinary_address_space_owner(object).unwrap().is_none());
            assert_eq!((&*life).address_space_free_pool_pages(), free_pages);
            assert_eq!((&*life).completion_record(process).unwrap().address_space_closure.kind(),
                crate::lifecycle::AddressSpaceClosureKind::OrdinaryUnpublishedRollback);
            assert_eq!((&*life).completion_acknowledged(process, term.exit), Ok(false));
        }).unwrap();
        let settled = (charged.0, original_parent.1, original_parent.2, original_parent.3);
        assert_eq!((&*life).system_issuer_usage_for_test(issuer), Ok(settled));
        let mut late_pm_wait = None;
        if close_before_ack {
            late_pm_wait = Some(reserved_cleanup_park(runtime, publication, &pm, 1_009));
            let assembler = reserved_cleanup_wake_root(runtime, publication,
                assembler_source, assembler_wait, starts[8]);
            (&mut *life).close_local_system_launch_authority(assembler.process(), old_la).unwrap();
            if !revoke { replacement = Some(reserved_cleanup_replacement(runtime, starts, issuer, authority, 1_009)); }
            let before_close = (&*life).system_issuer_usage_for_test(issuer).unwrap();
            reserved_cleanup_close(runtime, &assembler, invocation).unwrap();
            assert_eq!(reserved_cleanup_close(runtime, &assembler, invocation), Err(KernelStatus::StaleHandle));
            assert_eq!((&*life).system_issuer_usage_for_test(issuer), Ok(before_close));
            let _ = reserved_cleanup_park(runtime, publication, &assembler, 1_009);
        }
        let pm = if let Some((source, wait)) = late_pm_wait {
            observation_resume_parked_pm(runtime, publication, source, wait, &pm)
        } else { pm };
        if close_before_ack { reserved_cleanup_drain(runtime, &pm, endpoint, invocation_object, 1_009); }
        exercise_completed_pm_custody(runtime, publication, &pm, acquired.process(), process, term.lifecycle_epoch);
        let reused = (&mut *life).allocate_draft(LifecycleEpoch::new(20_001).unwrap()).unwrap();
        assert_eq!((reused.slot, reused.generation), (process.slot, process.generation + 1));
        assert_eq!((&*life).process_lifecycle(reused), Ok(ProcessLifecycle::Draft));
        if !close_before_ack {
            let (source, wait) = reserved_cleanup_park(runtime, publication, &pm, 1_903);
            let assembler = reserved_cleanup_wake_root(runtime, publication,
                assembler_source, assembler_wait, starts[8]);
            (&mut *life).close_local_system_launch_authority(assembler.process(), old_la).unwrap();
            if !revoke { replacement = Some(reserved_cleanup_replacement(runtime, starts, issuer, authority, 1_903)); }
            let before_close = (&*life).system_issuer_usage_for_test(issuer).unwrap();
            reserved_cleanup_close(runtime, &assembler, invocation).unwrap();
            assert_eq!(reserved_cleanup_close(runtime, &assembler, invocation), Err(KernelStatus::StaleHandle));
            assert_eq!((&*life).system_issuer_usage_for_test(issuer), Ok(before_close));
            let _ = reserved_cleanup_park(runtime, publication, &assembler, 1_903);
            let pm = observation_resume_parked_pm(runtime, publication, source, wait, &pm);
            reserved_cleanup_drain(runtime, &pm, endpoint, invocation_object, 1_903);
        }
        let (_, new_authority) = replacement.unwrap();
        assert_eq!((&*life).authority_usage(new_authority), Ok((1, 0)));
        assert_eq!((&*life).system_issuer_usage_for_test(issuer), Ok(settled));
        assert_eq!((&*life).process_lifecycle(reused), Ok(ProcessLifecycle::Draft));
        // The old caller observation is gone; it cannot resolve to the replacement target.
        assert_eq!((&*life).process_handle_table(starts[8].process).unwrap()
            .resolve(invocation, HandleType::Invocation, Rights::NONE), Err(KernelStatus::StaleHandle));
        assert_eq!((&*FormalRuntime::invocations_ptr(runtime)).resolve_wait_source(invocation_object,
            crate::invocation::INVOCATION_WAIT, crate::invocation::INVOCATION_TERMINAL), Err(KernelStatus::StaleHandle));
    }
}

unsafe fn reserved_cleanup_replacement(
    runtime: *mut FormalRuntime, starts: [StartFact; 9], issuer: ObjectRef, old: ObjectRef, now: u64,
) -> (RawHandle, ObjectRef) {
    let life = &mut *FormalRuntime::lifecycle_ptr(runtime);
    assert_eq!(life.current_formal_execution().unwrap().process(), starts[8].process);
    // The unchanged canonical Narrow constructor seals this distinct descriptor into
    // the immutable replacement scope; child usage is observed directly below.
    let raw = life.derive_system_launch_authority_for_process(starts[8].process, issuer,
        shared::kernel_abi::SystemLaunchNarrowDescriptor { assembly_revision: 202,
            package_instance: 302, deadline: AbsoluteDeadline::new(1_999, 9),
            draft_ceiling: 1, staged_ceiling: 1 }, observed_now(runtime, now)).unwrap();
    let object = life.process_handle_table(starts[8].process).unwrap()
        .resolve(raw, HandleType::LaunchAuthority, Rights::NONE).unwrap().object;
    assert_eq!((object.slot, object.generation), (old.slot, old.generation + 1));
    assert_eq!(life.authority_usage(object), Ok((1, 0)));
    (raw, object)
}

unsafe fn reserved_cleanup_cancel(
    runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution, request: CapInvokeRequest,
) -> Result<(), KernelStatus> {
    let mut prepared = MaybeUninit::<crate::production_runtime::PreparedFormalOrdinaryInvocationCancel>::uninit();
    FormalRuntime::preflight_formal_ordinary_invocation_cancel_with_clock_into(
        runtime, execution, request, prepared.as_mut_ptr(), || Ok(observed_now(runtime, 1_007)))?;
    if let Err(status) = FormalRuntime::prepare_formal_ordinary_cancel_bulk_terminal_in_place(runtime, prepared.as_mut_ptr()) {
        FormalRuntime::abort_formal_ordinary_invocation_cancel_in_place(runtime, prepared.as_mut_ptr());
        return Err(status);
    }
    let mut future = match (&*publication).preflight_formal_future_wake_batch(prepared.assume_init_ref().wait_preview()) {
        Ok(future) => future,
        Err(status) => { FormalRuntime::abort_formal_ordinary_invocation_cancel_in_place(runtime, prepared.as_mut_ptr()); return Err(status); }
    };
    if let Err(status) = (&*publication).exact_current_handles(execution) {
        FormalRuntime::abort_formal_ordinary_invocation_cancel_in_place(runtime, prepared.as_mut_ptr());
        return Err(status);
    }
    if let Err(status) = FormalRuntime::revalidate_formal_ordinary_invocation_cancel(runtime, prepared.assume_init_ref()) {
        FormalRuntime::abort_formal_ordinary_invocation_cancel_in_place(runtime, prepared.as_mut_ptr());
        return Err(status);
    }
    let mut wakes = MaybeUninit::<WakeBatch<PRODUCTION_THREAD_SLOTS>>::uninit();
    FormalRuntime::commit_formal_ordinary_invocation_cancel_in_place(runtime, prepared.as_mut_ptr(), wakes.as_mut_ptr());
    assert_eq!(wakes.assume_init_ref(), future.wakes());
    (&mut *publication).commit_formal_future_wake_batch_in_place(&mut *FormalRuntime::waits_ptr(runtime), &mut future);
    (&*publication).exact_current_handles(execution).unwrap();
    Ok(())
}

unsafe fn reserved_cleanup_close(
    runtime: *mut FormalRuntime, execution: &FormalFirstVuExecution, invocation: RawHandle,
) -> Result<(), KernelStatus> {
    let call = runtime_native::trap::TrapCall::close_invocation(invocation).unwrap();
    let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
        shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap() else { panic!() };
    let prepared = FormalRuntime::preflight_formal_ordinary_invocation_close(runtime, execution, request)?;
    let table = (&mut *FormalRuntime::lifecycle_ptr(runtime)).process_handle_table_mut(execution.process())?;
    if let Err(status) = FormalRuntime::revalidate_formal_ordinary_invocation_close(runtime, execution, table, &prepared) {
        FormalRuntime::abort_formal_ordinary_invocation_close(runtime, prepared);
        return Err(status);
    }
    FormalRuntime::commit_formal_ordinary_invocation_close(runtime, execution, table, prepared);
    Ok(())
}

unsafe fn reserved_cleanup_wake_root(
    runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
    source: crate::wait::WaitSourceId, wait: WaitId, root: StartFact,
) -> FormalFirstVuExecution {
    let waits = &mut *FormalRuntime::waits_ptr(runtime);
    let preview = waits.preflight_publish_readiness_batch::<1>(&[(source, 1, false)]).unwrap();
    let mut future = (&*publication).preflight_formal_future_wake_batch(&preview).unwrap();
    assert_eq!(future.wakes().as_slice(), &[wait]);
    assert_eq!(waits.commit_publish_readiness_batch(preview).as_slice(), &[wait]);
    (&mut *publication).commit_formal_future_wake_batch_in_place(waits, &mut future);
    resume_genuine_runtime_thread(runtime, publication, root)
}

unsafe fn reserved_cleanup_park(
    runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
    execution: &crate::lifecycle::FormalFirstVuExecution, now: u64,
) -> (crate::wait::WaitSourceId, WaitId) {
    let token = unsafe { &*publication }.preflight_formal_resumable_deschedule(execution).unwrap();
    let space = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .start_fact(execution.process()).unwrap().address_space;
    let space = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
    let mut switch = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .preflight_address_space_switch(Some(space), None, 1).unwrap();
    let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
    let source = waits.create_source().unwrap();
    let key = ThreadKey::new(execution.thread().slot, execution.thread().generation).unwrap();
    let crate::wait::WaitStart::Prepared(wait) = waits.prepare_wait(key,
        &[crate::wait::WaitSpec { source, interests: 1, observed_sequence: 0, user_key: 0x51 }],
        security::Deadline::new(4_000, 9), security::Deadline::new(now, 9)).unwrap()
        else { panic!("fresh unavailable source") };
    assert_eq!(waits.commit_wait(wait, security::Deadline::new(now, 9)), Ok(crate::wait::WaitCommit::Waiting));
    unsafe { &mut *publication }.commit_formal_resumable_wait_publish(&token, wait);
    unsafe { FormalRuntime::commit_formal_address_space_switch_in_place(runtime, &mut switch,
        |satp| assert_eq!(satp, None)) };
    unsafe { &mut *publication }.commit_formal_resumable_wait_clear(token, wait);
    assert!(unsafe { &*publication }.resumable_idle_publication());
    (source, wait)
}

unsafe fn reserved_cleanup_drain(
    runtime: *mut FormalRuntime, pm: &FormalFirstVuExecution,
    endpoint: ObjectRef, invocation: ObjectRef, now: u64,
) {
    FormalRuntime::validate_formal_current_pm_trap(runtime).unwrap();
    let current = (&*FormalRuntime::lifecycle_ptr(runtime)).current_formal_execution().unwrap();
    assert_eq!((current.process(), current.thread(), current.address_space_satp(), current.frame(), current.kernel_stack_top()),
        (pm.process(), pm.thread(), pm.address_space_satp(), pm.frame(), pm.kernel_stack_top()));
    assert_eq!(crate::endpoint::EndpointAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
        &mut *FormalRuntime::waits_ptr(runtime)).queue_len(endpoint), Ok(1));
    assert_eq!(crate::invocation::InvocationAuthority::new(&mut *FormalRuntime::invocations_ptr(runtime),
        &mut *FormalRuntime::waits_ptr(runtime)).reference_count(invocation), Ok(1));
    let life = &mut *FormalRuntime::lifecycle_ptr(runtime);
    let objects = &mut *FormalRuntime::objects_ptr(runtime);
    let mut ipc = IpcAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
        &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::replies_ptr(runtime),
        &mut *FormalRuntime::waits_ptr(runtime));
    let table = life.process_handle_table_mut(pm.process()).unwrap();
    let raw = shared::process_service::pm_ordinary_start_endpoint_handle(9).unwrap();
    let mut receive = MaybeUninit::<PreparedBoundedReceive<4, 6, 32>>::uninit();
    let mut outcome = MaybeUninit::<BoundedReceiveCommitOutcome<32>>::uninit();
    ipc.prepare_ordinary_start_permit_bounded_receive_into(table, objects, raw, pm.process(),
        Deadline::new(now, 9), RevocationStamp::new(now, 9), receive.as_mut_ptr()).unwrap();
    assert!(receive.assume_init_ref().encoded_envelope().is_none());
    let receipts = [None, None, None, None];
    ipc.revalidate_ordinary_start_permit_bounded_receive(table, objects, receive.assume_init_ref(), &receipts).unwrap();
    ipc.commit_ordinary_start_permit_bounded_receive_in_place(table, objects, &receipts,
        receive.as_mut_ptr(), outcome.as_mut_ptr());
    assert!(!outcome.assume_init_ref().delivered());
    assert!(outcome.assume_init_ref().wakes().as_slice().is_empty());
    drop(ipc);
    assert_eq!(crate::endpoint::EndpointAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
        &mut *FormalRuntime::waits_ptr(runtime)).queue_len(endpoint), Ok(0));
    assert_eq!((&*FormalRuntime::invocations_ptr(runtime)).resolve_wait_source(invocation,
        crate::invocation::INVOCATION_WAIT, crate::invocation::INVOCATION_TERMINAL), Err(KernelStatus::StaleHandle));
}

#[test]
fn canonical_pm_reply_deadline_boundary_consumes_original_observation() {
    for failed in [false, true] {
        for ticks in [1_799, 1_800] {
            exercise_pm_reply_terminal(failed, Deadline::new(ticks, 9));
        }
    }
}

#[test]
fn canonical_pm_reply_rejected_grant_closes_only_observation_and_reuses_slot() {
    for failed in [false, true] {
        for now in [Deadline::new(1_801, 9), Deadline::new(1_801, 10)] {
            exercise_pm_reply_terminal(failed, now);
        }
    }
}

// Real Runtime state and SDK framing. Only time/Source/backing transports are Host
// inputs. The later generic core request is not a second canonical PM admission.
fn exercise_pm_reply_terminal(failed: bool, now: Deadline) {
    use runtime_native::trap::{StartCommitResult, TrapCall};
    use shared::process_service::StartOrdinaryStatus;
    let (storage, starts) = ready_with_semantic_adapter(true);
    unsafe {
        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
        let life = FormalRuntime::lifecycle_ptr(runtime);
        let issuer = (&*life).process_handle_table(starts[8].process).unwrap()
            .resolve(shared::system_boot::m1_system_assembler_launch_issuer_handle(),
                HandleType::LaunchAuthority, Rights::NONE).unwrap().object;
        let (prepared, authority, _backings) = observation_prepare_child(runtime, starts);
        let core_endpoint = if now.ticks == 1_801 { Some(pm_reply_core_endpoint(runtime, starts)) } else { None };
        let process = (&*life).process_handle_table(starts[8].process).unwrap()
            .resolve(prepared.process, HandleType::Process, Rights::NONE).unwrap().object;
        let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
        let (pm_source, pm_wait) = reserved_cleanup_park(runtime, publication, &pm, 1_003);
        let assembler = resume_genuine_runtime_thread(runtime, publication, starts[8]);
        let (invocation_raw, permit_object, endpoint) = publish_to_pm_reserved(runtime, starts, prepared.permit);
        let invocation = (&*life).process_handle_table(assembler.process()).unwrap()
            .resolve(invocation_raw, HandleType::Invocation, Rights::NONE).unwrap().object;
        let (assembler_source, assembler_wait) = reserved_cleanup_park(runtime, publication, &assembler, 1_004);
        let mut pm = observation_resume_parked_pm(runtime, publication, pm_source, pm_wait, &pm);
        let permit = receive_reserved_to_pm(runtime, starts, permit_object, endpoint);
        let acquired = observation_acquire(runtime, &pm, permit);
        stage_actual_initial_pair(runtime, &pm, permit);
        if failed { (&mut *life).set_authority_revocation_epoch(authority, 1).unwrap(); }
        let outcome = ordinary_commit_wire(runtime, &pm, permit, AbsoluteDeadline::new(1_800, 9),
            || Ok(observed_now(runtime, 1_007))).unwrap();
        let status = if failed {
            let term = (&*life).termination_fact(process).unwrap();
            assert_eq!(term.cause, crate::lifecycle::TerminationCause::StartFailed);
            assert_eq!(term.lifecycle_epoch.raw(), acquired.lifecycle_epoch());
            assert_eq!(outcome, StartCommitResult::TargetFailed {
                lifecycle_epoch: term.lifecycle_epoch.raw(), status: KernelStatus::from_raw(term.status).unwrap(),
            });
            assert!((&*life).start_fact(process).is_err());
            StartOrdinaryStatus::TargetFailed
        } else {
            let start = (&*life).start_fact(process).unwrap();
            assert_eq!(outcome, StartCommitResult::Started {
                lifecycle_epoch: start.lifecycle_epoch.raw(), start_commit_sequence: start.start_commit_sequence,
            });
            assert!((&*life).termination_fact(process).is_err());
            StartOrdinaryStatus::Started
        };
        let space = (&*life).ordinary_start_permit_retained_space(permit_object).unwrap().unwrap();
        let space = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
        let target_facts = || {
            let (_, lease) = (&*FormalRuntime::memory_control_ptr(runtime))
                .ordinary_address_space_owner(space).unwrap().unwrap();
            ((&*life).process_lifecycle(process), (&*life).start_fact(process),
                (&*life).termination_fact(process), (&*life).authority_usage(authority),
                (&*life).system_issuer_usage_for_test(issuer), (&*life).address_space_phase(space),
                (&*life).address_space_free_pool_pages(), lease.is_address_space_owned(),
                lease.is_closing(), lease.address_space_cleanup_exit())
        };
        let target_before = target_facts();
        let table = (&*life).process_handle_table(pm.process()).unwrap();
        let cap = table.unique_occupied_capability(HandleType::Reply, Rights::NONE).unwrap();
        let reply = table.unique_occupied_handle_for_object(cap.object).unwrap().unwrap().0;
        assert_eq!(cap.grant.bounds.deadline, Deadline::new(1_800, 9));
        let binding = (&*FormalRuntime::replies_ptr(runtime)).binding_for_use(cap.object, pm.process()).unwrap();
        assert_eq!(binding.0, invocation);
        let source = (&*FormalRuntime::invocations_ptr(runtime)).resolve_wait_source(invocation,
            crate::invocation::INVOCATION_WAIT, crate::invocation::INVOCATION_TERMINAL).unwrap();
        let snapshot = || {
            let invocations = crate::invocation::InvocationAuthority::new(
                &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime));
            ((&*life).process_handle_table(starts[0].process).unwrap().snapshot_id(),
                (&*life).process_handle_table(starts[8].process).unwrap().snapshot_id(),
                (&*FormalRuntime::replies_ptr(runtime)).binding_for_use(cap.object, starts[0].process),
                invocations.reference_count(invocation), invocations.result(invocation),
                (&*FormalRuntime::waits_ptr(runtime)).source_snapshot(source))
        };
        let before = snapshot();
        assert_eq!(before.3, Ok(3));
        assert_eq!(before.4, Err(KernelStatus::WouldBlock));
        let call = TrapCall::reply_commit(reply, 0, [status as u64, 0], RawHandle::INVALID, 0).unwrap();
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
            shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap() else { panic!() };
        let mut negative = MaybeUninit::<crate::production_runtime::PreparedFormalActiveProviderReply>::uninit();
        assert_eq!(FormalRuntime::preflight_formal_active_provider_reply_with_clock_into(
            runtime, &assembler, request, negative.as_mut_ptr(),
            || panic!("wrong execution must precede Reply Clock")), Err(KernelStatus::StalePermit));
        assert_eq!(FormalRuntime::preflight_formal_active_provider_reply_with_clock_into(
            runtime, &pm, request, negative.as_mut_ptr(), || Err(KernelStatus::WrongState)), Err(KernelStatus::WrongState));
        let mut malformed = request;
        malformed.inline_words[1] = 1;
        let clocks = Cell::new(0);
        assert_eq!(FormalRuntime::preflight_formal_active_provider_reply_with_clock_into(
            runtime, &pm, malformed, negative.as_mut_ptr(), || {
                clocks.set(clocks.get() + 1); Ok(observed_now(runtime, 1_007))
            }), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(clocks.get(), 1, "the original Reply shape check follows Clock");
        assert_eq!(snapshot(), before);
        assert_eq!(target_facts(), target_before);
        if now == Deadline::new(1_799, 9) {
            FormalRuntime::preflight_formal_active_provider_reply_with_clock_into(runtime, &pm,
                request, negative.as_mut_ptr(), || Ok(now)).unwrap();
            FormalRuntime::prepare_formal_provider_reply_bulk_terminal_in_place(runtime, negative.as_mut_ptr()).unwrap();
            let (source, wait) = reserved_cleanup_park(runtime, publication, &pm, now.ticks);
            assert!(FormalRuntime::revalidate_formal_active_provider_reply_with_clock(runtime, &pm,
                negative.assume_init_ref(), || panic!("PM has no delegated result Clock")).is_err());
            FormalRuntime::abort_formal_active_provider_reply_in_place(runtime, negative.as_mut_ptr());
            assert_eq!(snapshot(), before);
            assert_eq!(target_facts(), target_before);
            pm = observation_resume_parked_pm(runtime, publication, source, wait, &pm);
        }
        let result = pm_reply_wire(runtime, publication, &pm, request, now);
        if now.clock_epoch == 9 && now.ticks <= 1_800 {
            let committed = result.unwrap();
            let expected = if now.ticks < 1_800 { KernelStatus::Success } else { KernelStatus::DeadlineExceeded };
            assert_eq!(committed.invocation_status, expected);
            assert_eq!(committed.native_reply_status(), if expected == KernelStatus::Success {
                KernelStatus::Success
            } else { KernelStatus::AlreadyCompleted });
            assert_eq!((&*life).process_handle_table(pm.process()).unwrap()
                .resolve(reply, HandleType::Reply, Rights::NONE), Err(KernelStatus::StaleHandle));
            let invocations = crate::invocation::InvocationAuthority::new(
                &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime));
            let delivered = invocations.result(invocation).unwrap();
            assert_eq!(delivered.transport, expected);
            if expected == KernelStatus::Success {
                assert_eq!(delivered.provider_status, 0);
                assert_eq!(delivered.inline, [status as u64, 0]);
            }
            assert!(!invocations.is_pending(invocation).unwrap());
            assert_eq!(target_facts(), target_before);
            return;
        }
        assert_eq!(result.unwrap_err(), if now.clock_epoch == 9 {
            KernelStatus::DeadlineExceeded
        } else { KernelStatus::ClockEpochMismatch });
        assert_eq!(snapshot(), before);
        assert_eq!(target_facts(), target_before);
        let close = TrapCall::close_reply(reply).unwrap();
        let shared::kernel_abi::DecodedKernelRequest::CapInvoke(close) =
            shared::kernel_abi::decode_request(close.call() as u64, close.words()).unwrap() else { panic!() };
        let mut malformed = close;
        malformed.inline_words[0] = 1;
        assert_eq!(FormalRuntime::dispatch_formal_ordinary_pm_reply_close(runtime, &pm, malformed), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(FormalRuntime::dispatch_formal_ordinary_pm_reply_close(runtime, &assembler, close), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(snapshot(), before);
        assert_eq!(FormalRuntime::dispatch_formal_ordinary_pm_reply_close(runtime, &pm, close).unwrap().words,
            [KernelStatus::Success as u64, 0, 0, 0]);
        let after_close = snapshot();
        assert_eq!(after_close.1, before.1);
        assert_eq!(after_close.2, Err(KernelStatus::StaleHandle));
        assert_eq!(after_close.3, Ok(2));
        assert_eq!(after_close.4, before.4);
        assert_eq!(after_close.5, before.5);
        assert_eq!(target_facts(), target_before);
        assert_eq!(FormalRuntime::dispatch_formal_ordinary_pm_reply_close(runtime, &pm, close), Err(KernelStatus::StaleHandle));
        assert_eq!(snapshot(), after_close);
        // Real canonical bounded Receive on its now-empty endpoint. No second Start request.
        pm_reply_empty_receive(runtime, &pm, endpoint, 1_801);
        assert_eq!(snapshot(), after_close);
        assert_eq!(target_facts(), target_before);
        let (pm_source, pm_wait) = reserved_cleanup_park(runtime, publication, &pm, 1_801);
        let assembler = reserved_cleanup_wake_root(runtime, publication, assembler_source, assembler_wait, starts[8]);
        let (invoke, receive) = core_endpoint.unwrap();
        let second = pm_reply_core_invoke(runtime, starts, invoke);
        let _ = reserved_cleanup_park(runtime, publication, &assembler, 1_802);
        pm = observation_resume_parked_pm(runtime, publication, pm_source, pm_wait, &pm);
        // Namespace Move can leave a lower free slot than the old Reply. Predict the
        // actual table allocation before Receive; the stale Reply must affect neither.
        let expected_reply = (&*life).process_handle_table(pm.process()).unwrap()
            .preflight_issue(HandleType::Reply).unwrap();
        let (new_reply, new_invocation, new_binding) = pm_reply_core_receive(runtime, &pm, receive);
        assert_eq!(new_reply, expected_reply);
        assert_ne!(new_invocation, invocation);
        let second_object = (&*life).process_handle_table(starts[8].process).unwrap()
            .resolve(second, HandleType::Invocation, Rights::NONE).unwrap().object;
        assert_eq!(new_invocation, second_object);
        let new_cap = *(&*life).process_handle_table(pm.process()).unwrap()
            .resolve(new_reply, HandleType::Reply, Rights::NONE).unwrap();
        let new_context = crate::invocation::InvocationAuthority::new(
            &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime))
            .call_context(new_invocation).unwrap();
        let after_receive = snapshot();
        let current_table = (&*life).process_handle_table(pm.process()).unwrap().snapshot_id();
        assert_eq!(FormalRuntime::dispatch_formal_ordinary_pm_reply_close(runtime, &pm, close), Err(KernelStatus::StaleHandle));
        assert_eq!(snapshot(), after_receive);
        assert_eq!((&*life).process_handle_table(pm.process()).unwrap().snapshot_id(), current_table);
        assert_eq!((&*FormalRuntime::replies_ptr(runtime)).binding_for_use(new_cap.object, pm.process()), Ok((new_invocation, new_binding)));
        let invocations = crate::invocation::InvocationAuthority::new(
            &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime));
        assert_eq!(invocations.call_context(new_invocation), Ok(new_context));
        assert_eq!(invocations.reference_count(new_invocation), Ok(3));
        assert_eq!(invocations.result(new_invocation), Err(KernelStatus::WouldBlock));
        assert_eq!(target_facts(), target_before);
    }
}

unsafe fn pm_reply_wire(
    runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
    pm: &FormalFirstVuExecution, request: CapInvokeRequest, now: Deadline,
) -> Result<ReplyCommit<PRODUCTION_THREAD_SLOTS>, KernelStatus> {
    let mut prepared = MaybeUninit::<crate::production_runtime::PreparedFormalActiveProviderReply>::uninit();
    FormalRuntime::preflight_formal_active_provider_reply_with_clock_into(runtime, pm, request,
        prepared.as_mut_ptr(), || Ok(now))?;
    if let Err(status) = FormalRuntime::prepare_formal_provider_reply_bulk_terminal_in_place(runtime, prepared.as_mut_ptr()) {
        FormalRuntime::abort_formal_active_provider_reply_in_place(runtime, prepared.as_mut_ptr()); return Err(status);
    }
    let mut future = match prepared.assume_init_ref().terminal_wait_preview() {
        Some(preview) => match (&*publication).preflight_formal_future_wake_batch(preview) {
            Ok(future) => Some(future),
            Err(status) => { FormalRuntime::abort_formal_active_provider_reply_in_place(runtime, prepared.as_mut_ptr()); return Err(status); }
        },
        None => None,
    };
    if let Err(status) = (&*publication).exact_current_handles(pm).and_then(|_| {
        FormalRuntime::revalidate_formal_active_provider_reply_with_clock(runtime, pm,
            prepared.assume_init_ref(), || panic!("PM has no ordinary/delegated result Clock"))
    }) {
        FormalRuntime::abort_formal_active_provider_reply_in_place(runtime, prepared.as_mut_ptr()); return Err(status);
    }
    let mut result = MaybeUninit::<ReplyCommit<PRODUCTION_THREAD_SLOTS>>::uninit();
    FormalRuntime::commit_formal_active_provider_reply_in_place(runtime, prepared.as_mut_ptr(), result.as_mut_ptr());
    let result = result.assume_init();
    if let Some(ref mut future) = future {
        assert_eq!(&result.wakes, future.wakes());
        (&mut *publication).commit_formal_future_wake_batch_in_place(&mut *FormalRuntime::waits_ptr(runtime), future);
    } else { assert!(result.wakes.as_slice().is_empty()); }
    (&*publication).exact_current_handles(pm).unwrap();
    Ok(result)
}

unsafe fn pm_reply_empty_receive(runtime: *mut FormalRuntime, pm: &FormalFirstVuExecution, endpoint: ObjectRef, now: u64) {
    FormalRuntime::validate_formal_current_pm_trap(runtime).unwrap();
    let mut ipc = IpcAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
        &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::replies_ptr(runtime),
        &mut *FormalRuntime::waits_ptr(runtime));
    let table = (&mut *FormalRuntime::lifecycle_ptr(runtime)).process_handle_table_mut(pm.process()).unwrap();
    let before = table.snapshot_id();
    let objects = &mut *FormalRuntime::objects_ptr(runtime);
    let mut receive = MaybeUninit::<PreparedBoundedReceive<4, 6, 32>>::uninit();
    assert_eq!(ipc.prepare_ordinary_start_permit_bounded_receive_into(table, objects,
        shared::process_service::pm_ordinary_start_endpoint_handle(9).unwrap(), pm.process(),
        Deadline::new(now, 9), RevocationStamp::new(now, 9), receive.as_mut_ptr()), Err(KernelStatus::WouldBlock));
    assert_eq!(table.snapshot_id(), before);
    drop(ipc);
    assert_eq!(crate::endpoint::EndpointAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
        &mut *FormalRuntime::waits_ptr(runtime)).queue_len(endpoint), Ok(0));
}

struct PmReplyCorePolicy;
impl crate::ipc_core::InterfacePolicyAccess for PmReplyCorePolicy {
    fn authorize(&self, publication: crate::endpoint::EndpointPublication,
        request: crate::invocation::InvocationRequest, attachments: &[crate::capability::TransferRequest],
        mode: InvokeMode, _: crate::ipc_core::InvocationCallKind,
    ) -> Result<crate::invocation::InvocationPolicyAuthorization, KernelStatus> {
        if publication.interface_id != [0x184, 1] || request.operation != shared::kernel_abi::OperationId(1)
            || !attachments.is_empty() || mode != InvokeMode::Start {
            return Err(KernelStatus::UnsupportedOperation);
        }
        Ok(crate::invocation::InvocationPolicyAuthorization {
            decision: crate::invocation::InvocationPolicyDecision {
                operation_units: 1, maximum_call_ticks: 200,
                reservation: crate::invocation::InvocationBudgetSet::new(1, 1, 0, 1),
                per_origin_outstanding_limit: 1,
                per_origin_budget_limit: crate::invocation::InvocationBudgetSet::new(1, 1, 0, 1),
                maximum_delegation_depth: 1,
                bulk_terminal_disposition: crate::invocation::BulkTerminalDisposition::NoBulk,
            },
            // publish_fixture seals this original shared test policy identity.
            policy_set_digest: crate::invocation::PolicySetDigest::from_authority([0xA5; 32]),
        })
    }
}

// Independent generic endpoint; neither canonical PM endpoint nor its Start admission.
unsafe fn pm_reply_core_endpoint(runtime: *mut FormalRuntime, starts: [StartFact; 9]) -> (RawHandle, RawHandle) {
    let life = &mut *FormalRuntime::lifecycle_ptr(runtime);
    let mut endpoints = crate::endpoint::EndpointAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
        &mut *FormalRuntime::waits_ptr(runtime));
    let endpoint = endpoints.create_unpublished(starts[0].process, 2).unwrap();
    let stamp = endpoints.current_revocation(endpoint).unwrap();
    let context = starts[0].context;
    endpoints.publish_fixture(endpoint, starts[0].process, crate::endpoint::EndpointPublication {
        package_instance_id: [context.package_instance.raw(), 0],
        workspace_id: [context.workspace.workspace.raw(), 0], interface_id: [0x184, 1],
        interface_revision: 1, operation_set_id: 1, invocation_policy_id: 1,
    }).unwrap();
    let grant = |rights| GrantCeiling::new(GrantBounds::new(rights, Deadline::new(2_000, 9), 10, 1), stamp);
    let receive = life.process_handle_table_mut(starts[0].process).unwrap()
        .issue(endpoint, grant(crate::endpoint::ENDPOINT_RECEIVE)).unwrap();
    endpoints.retain(endpoint).unwrap();
    let invoke = life.process_handle_table_mut(starts[8].process).unwrap()
        .issue(endpoint, grant(crate::endpoint::ENDPOINT_INVOKE)).unwrap();
    (invoke, receive)
}

unsafe fn pm_reply_core_invoke(runtime: *mut FormalRuntime, starts: [StartFact; 9], endpoint: RawHandle) -> RawHandle {
    let life = &mut *FormalRuntime::lifecycle_ptr(runtime);
    assert_eq!(life.current_formal_execution().unwrap().process(), starts[8].process);
    let identities = Actors([life.sealed_caller(starts[8].process).unwrap(), life.sealed_caller(starts[0].process).unwrap()]);
    let (caller, provider) = life.live_tables_mut(starts[8].process, starts[0].process).unwrap();
    let mut ipc = IpcAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
        &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::replies_ptr(runtime),
        &mut *FormalRuntime::waits_ptr(runtime));
    ipc.invoke_start(caller, provider, &mut *FormalRuntime::objects_ptr(runtime), &PmReplyCorePolicy,
        &identities, InvokeStartRequest { caller: starts[8].process, endpoint,
            request: crate::invocation::InvocationRequest { expected_interface_revision: 1,
                operation: shared::kernel_abi::OperationId(1), inline_count: 0, inline: [0; 2],
                descriptor_word_count: 0,
                descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize], attachment_count: 0 },
            descriptor: RawHandle::INVALID, deadline: Deadline::new(1_900, 9),
            invocation_revocation: RevocationStamp::new(1_802, 9),
        }, Deadline::new(1_802, 9)).unwrap().invocation
}

unsafe fn pm_reply_core_receive(runtime: *mut FormalRuntime, pm: &FormalFirstVuExecution, endpoint: RawHandle)
    -> (RawHandle, ObjectRef, crate::invocation::InvocationReplyBinding)
{
    FormalRuntime::validate_formal_current_pm_trap(runtime).unwrap();
    let table = (&mut *FormalRuntime::lifecycle_ptr(runtime)).process_handle_table_mut(pm.process()).unwrap();
    let mut ipc = IpcAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
        &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::replies_ptr(runtime),
        &mut *FormalRuntime::waits_ptr(runtime));
    let crate::ipc_core::ReceiveResult::Delivered { reply, .. } = ipc.receive(table,
        &mut *FormalRuntime::objects_ptr(runtime), endpoint, pm.process(),
        Deadline::new(1_803, 9), RevocationStamp::new(1_803, 9)).unwrap() else { panic!() };
    let capability = table.resolve(reply, HandleType::Reply, Rights::NONE).unwrap();
    let (invocation, binding) = (&*FormalRuntime::replies_ptr(runtime)).binding_for_use(capability.object, pm.process()).unwrap();
    (reply, invocation, binding)
}

// Genuine current PM / original typed Move+Receive+Acquire. This intentionally
// leaves the ordinary target Prepared, without initial staging or StartCommit.
// Source presentation, backing transports and hardware SATP remain Host inputs.
#[test]
fn canonical_pm_loss_preflights_received_prepared_child_before_boot_barrier() {
    // Independent same-kind world: the real ordinary target is already Prepared,
    // but its unique permit remains in Assembler's table. The same canonical PM
    // may preflight its original Boot barrier. This is effect-free preparation,
    // not a committed PM death or physical closure assertion.
    {
        let (storage, starts) = ready_with_semantic_adapter(true);
        unsafe {
            let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
            let publication = core::ptr::addr_of_mut!((*storage.0).publication);
            let life = FormalRuntime::lifecycle_ptr(runtime);
            let (prepared, authority, _backings) = observation_prepare_child(runtime, starts);
            let assembler = starts[8].process;
            let process = (&*life).process_handle_table(assembler).unwrap()
                .resolve(prepared.process, HandleType::Process, Rights::NONE).unwrap().object;
            let permit_object = (&*life).process_handle_table(assembler).unwrap()
                .resolve(prepared.permit, HandleType::StartPermit, Rights::NONE).unwrap().object;
            let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
            assert_eq!((&*life).process_lifecycle(process), Ok(crate::lifecycle::ProcessLifecycle::Prepared));
            assert_eq!((&*life).process_handle_table(pm.process()).unwrap()
                .unique_occupied_handle_for_object(permit_object), Ok(None));
            let before = (
                (&*life).process_handle_table(pm.process()).unwrap().snapshot_id(),
                (&*life).process_handle_table(assembler).unwrap().snapshot_id(),
                (&*life).process_handle_table(process).unwrap().snapshot_id(),
                (&*life).authority_usage(authority),
                (&*FormalRuntime::boot_generation_ptr(runtime)).phase(),
            );
            let mut control = MaybeUninit::<crate::production_runtime::ProductionPreparedBootPmD90>::uninit();
            assert_eq!(FormalRuntime::prepare_formal_pm_termination_into(runtime, &pm,
                crate::lifecycle::TerminationCause::ExitDeclared,
                crate::lifecycle::TerminationActor::ProcessSelf,
                KernelStatus::ResourceExhausted as u64, None, control.as_mut_ptr()), Ok(()));
            assert_eq!(before, (
                (&*life).process_handle_table(pm.process()).unwrap().snapshot_id(),
                (&*life).process_handle_table(assembler).unwrap().snapshot_id(),
                (&*life).process_handle_table(process).unwrap().snapshot_id(),
                (&*life).authority_usage(authority),
                (&*FormalRuntime::boot_generation_ptr(runtime)).phase(),
            ));
            FormalRuntime::validate_formal_current_pm_trap(runtime).unwrap();
            assert!((&*life).termination_fact(pm.process()).is_err());
            assert!((&*life).termination_fact(process).is_err());
            assert_eq!((&*life).process_lifecycle(process), Ok(crate::lifecycle::ProcessLifecycle::Prepared));
            assert_eq!((&*life).process_handle_table(process).unwrap().pending(), 0);
            assert_eq!((&*life).process_handle_table(assembler).unwrap()
                .start_permit_is_coordinator_pinned(permit_object), Ok(false));
            std::println!("PM-loss control: genuine current PM preflight Ok; ordinary Prepared permit remains Assembler-owned");
        }
    }
    let (storage, starts) = ready_with_semantic_adapter(true);
    unsafe {
        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
        let life = FormalRuntime::lifecycle_ptr(runtime);
        let (prepared, authority, _backings) = observation_prepare_child(runtime, starts);
        let process = (&*life).process_handle_table(starts[8].process).unwrap()
            .resolve(prepared.process, HandleType::Process, Rights::NONE).unwrap().object;
        let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
        let (pm_source, pm_wait) = reserved_cleanup_park(runtime, publication, &pm, 1_003);
        let assembler = resume_genuine_runtime_thread(runtime, publication, starts[8]);
        let (invocation_raw, permit_object, endpoint) =
            publish_to_pm_reserved(runtime, starts, prepared.permit);
        let invocation = (&*life).process_handle_table(assembler.process()).unwrap()
            .resolve(invocation_raw, HandleType::Invocation, Rights::NONE).unwrap().object;
        let (_assembler_source, _assembler_wait) =
            reserved_cleanup_park(runtime, publication, &assembler, 1_004);
        let pm = observation_resume_parked_pm(runtime, publication, pm_source, pm_wait, &pm);
        let permit = receive_reserved_to_pm(runtime, starts, permit_object, endpoint);
        let acquired = observation_acquire(runtime, &pm, permit);
        assert_eq!((&*life).process_lifecycle(process), Ok(crate::lifecycle::ProcessLifecycle::Prepared));
        assert_eq!((&*life).process_handle_table(process).unwrap().pending(), 0);
        assert_eq!((&*life).process_handle_table(pm.process()).unwrap()
            .start_permit_is_coordinator_pinned(permit_object), Ok(false));
        assert_eq!((&*life).ordinary_target_process_observation(permit_object), Ok(Some(acquired.process())));
        let before = (
            (&*life).process_handle_table(pm.process()).unwrap().snapshot_id(),
            (&*life).process_handle_table(assembler.process()).unwrap().snapshot_id(),
            (&*life).process_handle_table(process).unwrap().snapshot_id(),
            (&*life).authority_usage(authority),
            (&*FormalRuntime::boot_generation_ptr(runtime)).phase(),
        );
        let mut d90 = MaybeUninit::<crate::production_runtime::ProductionPreparedBootPmD90>::uninit();
        let result = FormalRuntime::prepare_formal_pm_termination_into(runtime, &pm,
            crate::lifecycle::TerminationCause::ExitDeclared,
            crate::lifecycle::TerminationActor::ProcessSelf,
            KernelStatus::ResourceExhausted as u64, None, d90.as_mut_ptr());
        assert_eq!(before, (
            (&*life).process_handle_table(pm.process()).unwrap().snapshot_id(),
            (&*life).process_handle_table(assembler.process()).unwrap().snapshot_id(),
            (&*life).process_handle_table(process).unwrap().snapshot_id(),
            (&*life).authority_usage(authority),
            (&*FormalRuntime::boot_generation_ptr(runtime)).phase(),
        ), "the entire PM-loss prepare must be effect free");
        FormalRuntime::validate_formal_current_pm_trap(runtime).unwrap();
        assert!((&*life).termination_fact(pm.process()).is_err());
        assert!((&*life).termination_fact(process).is_err());
        assert_eq!((&*life).process_lifecycle(process), Ok(crate::lifecycle::ProcessLifecycle::Prepared));
        assert_eq!((&*life).process_handle_table(process).unwrap().pending(), 0);
        assert_eq!((&*life).process_handle_table(pm.process()).unwrap()
            .start_permit_is_coordinator_pinned(permit_object), Ok(false));
        assert_eq!((&*life).ordinary_target_process_observation(permit_object), Ok(Some(acquired.process())));
        assert_eq!(result, Ok(()), "a received ordinary Prepared child must not strand PM before its generation barrier");
        FormalRuntime::commit_prevalidated_formal_pm_termination_in_place(runtime, d90.as_mut_ptr());
        let ledger = &*FormalRuntime::boot_generation_ptr(runtime);
        assert_eq!(ledger.phase(), crate::boot_generation_ledger::BootGenerationPhase::Unhealthy);
        let pm_term = (&*life).termination_fact(pm.process()).unwrap();
        assert_eq!(pm_term.cause, crate::lifecycle::TerminationCause::ExitDeclared);
        assert_eq!(pm_term.status, KernelStatus::ResourceExhausted as u64);
        let child_term = (&*life).termination_fact(process).unwrap();
        assert_eq!(child_term.cause, crate::lifecycle::TerminationCause::StartFailed);
        assert_eq!(child_term.lifecycle_epoch.raw(), acquired.lifecycle_epoch());
        assert!((&*life).completion_ref(process).is_none());
        assert!((&*life).start_fact(process).is_err());
        assert_eq!((&*life).process_handle_table(process).unwrap().pending(), 0);
        assert_eq!((&*life).ordinary_target_process_observation(permit_object), Ok(Some(acquired.process())));
        assert!(crate::invocation::InvocationAuthority::new(
            &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime))
            .reference_count(invocation).unwrap() > 0);
    }
}

// Genuine current Runtime, seven independent worlds. Source presentation and the finite
// memory transport remain Host inputs; no hardware/Guest or PM-client binary is claimed.
#[test]
fn canonical_pm_loss_preserves_reserved_and_received_custody_after_la_invalidation() {
    for received in [true, false] {
        for invalidation in 0..4 {
            if !received && invalidation == 3 { continue; }
            exercise_pm_loss_custody(received, invalidation, 0);
        }
    }
}

#[test]
fn canonical_pm_loss_rejects_mc_wait_and_late_provider_failure_without_partial_abort() {
    for rejection in 1..4 { exercise_pm_loss_custody(true, 0, rejection); }
}

fn exercise_pm_loss_custody(received: bool, invalidation: u8, rejection: u8) {
    use crate::lifecycle::{ProcessLifecycle, TerminationActor, TerminationCause};
    let (storage, starts) = ready_with_semantic_adapter(true);
    unsafe {
        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
        let life = FormalRuntime::lifecycle_ptr(runtime);
        let issuer = (&*life).process_handle_table(starts[8].process).unwrap()
            .resolve(shared::system_boot::m1_system_assembler_launch_issuer_handle(),
                HandleType::LaunchAuthority, Rights::NONE).unwrap().object;
        let parent_before = (&*life).system_issuer_usage_for_test(issuer).unwrap();
        let (child, authority, _unused_physical_adapter) = observation_prepare_child(runtime, starts);
        let process = (&*life).process_handle_table(starts[8].process).unwrap()
            .resolve(child.process, HandleType::Process, Rights::NONE).unwrap().object;
        let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
        let (pm_source, pm_wait) = reserved_cleanup_park(runtime, publication, &pm, 1_003);
        let assembler = resume_genuine_runtime_thread(runtime, publication, starts[8]);
        let (invocation_raw, permit_object, endpoint) = publish_to_pm_reserved(runtime, starts, child.permit);
        let invocation = (&*life).process_handle_table(assembler.process()).unwrap()
            .resolve(invocation_raw, HandleType::Invocation, Rights::NONE).unwrap().object;
        if invalidation == 1 { (&mut *life).set_authority_revocation_epoch(authority, 1).unwrap(); }
        if invalidation == 2 { (&mut *life).revoke_launch_authority(authority).unwrap(); }
        let _ = reserved_cleanup_park(runtime, publication, &assembler, 1_004);
        let pm = observation_resume_parked_pm(runtime, publication, pm_source, pm_wait, &pm);
        let mut pm_table_before_stage = None;
        let mut namespace_before_stage = None;
        let mut memory_owner_before_d90 = None;
        let acquired = if received {
            let permit = receive_reserved_to_pm(runtime, starts, permit_object, endpoint);
            let acquired = observation_acquire(runtime, &pm, permit);
            if invalidation == 3 {
                let birth = (&*life).ordinary_namespace_birth(permit_object).unwrap().unwrap();
                let (namespace_raw, _) = (&*life).process_handle_table(pm.process()).unwrap()
                    .unique_occupied_handle_for_object(birth.namespace).unwrap().unwrap();
                let table_before_stage = (&*life).process_handle_table(pm.process()).unwrap();
                let namespace_capability = *table_before_stage.resolve(namespace_raw,
                    HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ)).unwrap();
                let retained_space = (&*life).ordinary_start_permit_retained_space(permit_object)
                    .unwrap().unwrap();
                let space_object = ObjectRef::new(HandleType::AddressSpace,
                    retained_space.slot, retained_space.generation).unwrap();
                let (memory_key, lease) = (&*FormalRuntime::memory_control_ptr(runtime))
                    .ordinary_address_space_owner(space_object).unwrap().unwrap();
                assert!(lease.is_address_space_owned() && !lease.is_closing()
                    && !lease.is_physically_closed() && !lease.initial_backings_complete());
                memory_owner_before_d90 = Some((space_object, memory_key));
                let (_, _, _, process_self_stage, namespace_stage) =
                    pm_staging_inputs(runtime, pm.process(), permit, namespace_raw, birth.plan);
                pm_table_before_stage = Some((&*life).process_handle_table(pm.process()).unwrap().snapshot_id());
                namespace_before_stage = Some((namespace_raw, namespace_capability));
                assert_eq!(execute_pm_stage(runtime, &pm, process_self_stage).unwrap().words,
                    [0, 1, 0, 0]);
                assert_eq!(execute_pm_stage(runtime, &pm, namespace_stage).unwrap().words,
                    [0, 2, 0, 0]);
                let mut routed = crate::endpoint::NamespaceObjectRouter::new(
                    &mut *FormalRuntime::endpoints_ptr(runtime),
                    &mut *FormalRuntime::objects_ptr(runtime));
                let before = (&*life).process_lifecycle(process);
                assert_eq!((&*life).readonly_pm_loss_commit_status_for_test(
                    pm.process(), permit_object, &mut routed,
                    observed_now(runtime, 1_901)), Err(KernelStatus::DeadlineExceeded),
                    "the original read-only admission half proves Host expiry without aborting");
                assert_eq!((&*life).process_lifecycle(process), before);
            }
            Some(acquired)
        } else { None };
        let source = (&*life).resolve_ordinary_start_permit_wait_source(permit_object,
            shared::kernel_abi::START_PERMIT_READY_MASK).unwrap();
        match rejection {
            1 => (&mut *life).drift_pm_loss_retained_permit_epoch_for_test(permit_object),
            2 => { assert!((&mut *FormalRuntime::waits_ptr(runtime)).publish_readiness(source, 0)
                .unwrap().as_slice().is_empty()); }
            3 => {
                let mut endpoints = crate::endpoint::EndpointAuthority::new(
                    &mut *FormalRuntime::endpoints_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime));
                let mut closing = endpoints.preflight_begin_provider_death(pm.process()).unwrap();
                endpoints.commit_begin_provider_death_state_only_in_place(&mut closing);
            }
            _ => {}
        }
        let snapshot = || (
            (&*life).process_handle_table(pm.process()).unwrap().snapshot_id(),
            (&*life).process_handle_table(starts[8].process).unwrap().snapshot_id(),
            (&*life).process_handle_table(process).unwrap().snapshot_id(),
            (&*life).authority_usage(authority), (&*life).system_issuer_usage_for_test(issuer),
            (&*life).process_lifecycle(process), (&*FormalRuntime::waits_ptr(runtime)).source_snapshot(source),
            (&*FormalRuntime::boot_generation_ptr(runtime)).phase(),
        );
        let before = snapshot();
        let mut plan = MaybeUninit::<crate::production_runtime::ProductionPreparedBootPmD90>::uninit();
        let torn = FormalFirstVuExecution::new(pm.process(), pm.thread(), pm.address_space_satp(),
            pm.frame() + 8, pm.kernel_stack_top());
        assert!(FormalRuntime::prepare_formal_pm_termination_into(runtime, &torn,
            TerminationCause::ExitDeclared, TerminationActor::ProcessSelf, 17, None, plan.as_mut_ptr()).is_err());
        assert_eq!(snapshot(), before);
        let outcome = FormalRuntime::prepare_formal_pm_termination_into(runtime, &pm,
            TerminationCause::ExitDeclared, TerminationActor::ProcessSelf, 17, None, plan.as_mut_ptr());
        if rejection != 0 {
            assert!(outcome.is_err(), "whole prepare rejection {rejection}");
            assert_eq!(snapshot(), before);
            assert_eq!((&*life).process_lifecycle(process), Ok(ProcessLifecycle::Prepared));
            assert!((&*life).termination_fact(process).is_err());
            assert!((&*life).termination_fact(pm.process()).is_err());
            FormalRuntime::validate_formal_current_pm_trap(runtime).unwrap();
            std::println!("PM-loss whole rejection passed without effects: {rejection}");
            return;
        }
        outcome.unwrap();
        assert_eq!(snapshot(), before);
        assert_eq!((&*life).process_lifecycle(process), Ok(ProcessLifecycle::Prepared));
        assert!((&*life).termination_fact(process).is_err());
        let root = plan.assume_init_ref().pm_root().unwrap();
        assert_eq!((&*life).preflight_boot_pm_exit_with_waits(root, &[None; 16],
            crate::lifecycle::FORMAL_EXIT_OPERATION, TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf, 17, &*FormalRuntime::waits_ptr(runtime),
            &*FormalRuntime::fault_ptr(runtime)).err(), Some(KernelStatus::OperationDenied),
            "the original Boot-only gate still rejects ordinary Prepared");
        assert_eq!(snapshot(), before);
        let mut future = (&*publication).preflight_formal_future_wake_batch(
            plan.assume_init_ref().event_preview().unwrap()).unwrap();
        let deschedule = (&*publication).preflight_formal_terminal_deschedule(&pm).unwrap();
        let space = ObjectRef::new(HandleType::AddressSpace,
            starts[0].address_space.slot, starts[0].address_space.generation).unwrap();
        let mut switch = (&mut *life).preflight_address_space_switch(Some(space), None, 1).unwrap();
        let committed = FormalRuntime::commit_prevalidated_formal_pm_termination_in_place(runtime, plan.as_mut_ptr());
        assert_eq!(committed.wakes(), future.wakes());
        (&mut *publication).commit_formal_future_wake_batch_in_place(
            &mut *FormalRuntime::waits_ptr(runtime), &mut future);
        FormalRuntime::commit_formal_address_space_switch_in_place(runtime, &mut switch,
            |satp| assert_eq!(satp, None));
        (&mut *publication).commit_frozen_current_clear(deschedule);
        assert!((&*life).execution_inactive());
        assert!((&*publication).resumable_idle_publication());
        let term = (&*life).termination_fact(process).unwrap();
        assert_eq!((term.cause, term.actor, term.status),
            (TerminationCause::StartFailed, TerminationActor::Kernel, KernelStatus::ProviderDead as u64));
        let issuer_after_abort = if let Some(pm_snapshot_before_stage) = pm_table_before_stage {
            let authority_before = before.3.unwrap();
            assert_eq!((&*life).authority_usage(authority),
                Ok((authority_before.0, authority_before.1 - 2)),
                "PM D90 rolls back both genuinely staged grants");
            let issuer_before = before.4.unwrap();
            let expected_issuer = Ok((issuer_before.0, issuer_before.1,
                issuer_before.2 - 2, issuer_before.3));
            assert_eq!((&*life).system_issuer_usage_for_test(issuer), expected_issuer,
                "the original issuer staged counter returns both grants");
            let pm_table = (&*life).process_handle_table(pm.process()).unwrap();
            assert_eq!(pm_table.snapshot_id(), pm_snapshot_before_stage,
                "PM D90 restores the complete post-descriptor, pre-Stage PM table");
            assert_eq!(pm_table.start_permit_is_coordinator_pinned(permit_object), Ok(false),
                "PM loss clears the original Permit coordinator pin");
            let (namespace_raw, namespace_capability) = namespace_before_stage
                .expect("only the staged pair branch captures the original Namespace source");
            assert_eq!(*pm_table.resolve(namespace_raw, HandleType::Namespace,
                Rights::from_bits(shared::namespace::RIGHT_READ)).unwrap(), namespace_capability,
                "PM loss returns the original Namespace capability to the PM table");
            let (space_object, original_memory_key) = memory_owner_before_d90
                .expect("staged-pair loss retains its exact original MC lease identity");
            let term_space = term.address_space.expect("D90 retains the child AddressSpace identity");
            assert_eq!(space_object, ObjectRef::new(HandleType::AddressSpace,
                term_space.slot, term_space.generation).unwrap());
            let (memory_key, lease) = (&*FormalRuntime::memory_control_ptr(runtime))
                .ordinary_address_space_owner(space_object).unwrap().unwrap();
            assert_eq!(memory_key, original_memory_key, "Namespace staging never swaps the owned MC lease");
            assert!(lease.is_address_space_owned() && !lease.is_closing()
                && !lease.is_physically_closed() && !lease.initial_backings_complete(),
                "staged-grant refund does not physically close or replace the owned backing");
            expected_issuer
        } else {
            assert_eq!((&*life).authority_usage(authority), before.3);
            assert_eq!((&*life).system_issuer_usage_for_test(issuer), before.4);
            assert_eq!((&*life).process_handle_table(pm.process()).unwrap().snapshot_id(), before.0);
            before.4
        };
        assert_eq!((&*life).process_handle_table(starts[8].process).unwrap().snapshot_id(), before.1);
        assert_eq!((&*FormalRuntime::waits_ptr(runtime)).source_snapshot(source),
            Ok((u64::MAX, shared::kernel_abi::START_PERMIT_READY_TERMINAL)));
        assert_eq!((&*life).ordinary_target_process_observation(permit_object),
            Ok(acquired.map(|target| target.process())));
        let mut invocations = crate::invocation::InvocationAuthority::new(
            &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime));
        assert_eq!(invocations.result(invocation), Err(KernelStatus::WouldBlock),
            "PM barrier retains Reserved or Received request for the original IPC tail");
        let refs = invocations.reference_count(invocation).unwrap();
        drop(invocations);
        let mut replay = MaybeUninit::<crate::production_runtime::ProductionPreparedBootPmD90>::uninit();
        assert!(!FormalRuntime::prepare_inactive_generation_pm_termination_into(runtime, replay.as_mut_ptr()).unwrap(),
            "the idle selector does not repeat an already terminated PM");
        let mut endpoints = crate::endpoint::EndpointAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
            &mut *FormalRuntime::waits_ptr(runtime));
        (&mut *FormalRuntime::boot_ptr(runtime)).prepare_production_pm_termination_into(
            &mut *FormalRuntime::boot_generation_ptr(runtime), &mut *life, &mut endpoints,
            &mut *FormalRuntime::publication_permits_ptr(runtime),
            &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::memory_control_ptr(runtime),
            (&mut *FormalRuntime::objects_ptr(runtime)).devices_mut(), &mut *FormalRuntime::fault_ptr(runtime),
            &mut *FormalRuntime::resident_ptr(runtime), pm.process(), committed.value().exit,
            TerminationCause::ExitDeclared, TerminationActor::ProcessSelf, 17, None, replay.as_mut_ptr()).unwrap();
        drop(endpoints);
        assert!(replay.assume_init_ref().is_replay());
        let replayed = FormalRuntime::commit_prevalidated_formal_pm_termination_in_place(runtime, replay.as_mut_ptr());
        assert_eq!(replayed.value(), committed.value());
        assert_eq!((&*life).termination_fact(process), Ok(term));
        assert_eq!((&*life).system_issuer_usage_for_test(issuer), issuer_after_abort);
        assert_eq!(crate::invocation::InvocationAuthority::new(&mut *FormalRuntime::invocations_ptr(runtime),
            &mut *FormalRuntime::waits_ptr(runtime)).reference_count(invocation), Ok(refs));
        assert_eq!(before.4.unwrap().1, parent_before.1 - 1);
        let parent_after_freeze = pm_loss_generation_ipc_tail(runtime, publication, starts,
            process, permit_object, invocation, refs, received, source, issuer);
        assert_eq!((parent_after_freeze.0, parent_after_freeze.1, parent_after_freeze.2),
            (parent_before.0, issuer_after_abort.unwrap().1, issuer_after_abort.unwrap().2),
            "owner D90 retires its child LA; outstanding target draft remains charged");
        assert!(parent_after_freeze.3, "the real Assembler D90 closes the original parent");
        if received && invalidation == 0 {
            pm_loss_physical_tail(runtime, publication, starts, process, permit_object,
                issuer, parent_after_freeze, term);
        }
        std::println!("PM-loss custody world passed: received={received} invalidation={invalidation}");
    }
}

// The real idle drivers must freeze the remaining roots before Unhealthy IPC may
// run. This exercises exact ProviderDead request release, including undelivered Move;
// it does not advance Root Device/AS/source physical teardown.
unsafe fn pm_loss_generation_ipc_tail(runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState, starts: [StartFact; 9], process: ObjectRef,
    permit: ObjectRef, invocation: ObjectRef, refs: u32, received: bool,
    source: crate::wait::WaitSourceId, issuer: ObjectRef) -> (u32, u32, u32, bool)
{
    let life = FormalRuntime::lifecycle_ptr(runtime);
    let term = (&*life).termination_fact(process).unwrap();
    assert!(!progress_generation_idle_pm_d90(runtime, publication).unwrap());
    assert!(!progress_generation_ordinary_system_d90(runtime, publication).unwrap());
    let mut frozen = 0;
    for _ in 0..9 {
        if !progress_generation_root_d90(runtime, publication).unwrap() { break; }
        frozen += 1;
    }
    assert_eq!(frozen, 8);
    for root in starts { assert!((&*life).termination_fact(root.process).is_ok()); }
    assert_eq!((&*FormalRuntime::waits_ptr(runtime)).registration_count(), 0);
    let ipc_step = || {
        let mut future = None;
        let committed = FormalRuntime::progress_generation_ipc_reclaim(runtime,
            observed_now(runtime, 1_008), |preview| {
                assert!(future.is_none());
                future = Some((&*publication).preflight_formal_future_wake_batch(preview)?);
                Ok(())
            }).unwrap();
        if let Some(mut future) = future {
            assert_eq!(committed.wakes(), future.wakes());
            (&mut *publication).commit_formal_future_wake_batch_in_place(
                &mut *FormalRuntime::waits_ptr(runtime), &mut future);
        } else { assert!(committed.wakes().as_slice().is_empty()); }
        *committed.value()
    };
    for _ in 0..128 { if !ipc_step() { break; } }
    assert!(!ipc_step(), "all real Pending requests and provider IPC receipts completed");
    let mut invocations = crate::invocation::InvocationAuthority::new(
        &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime));
    assert_eq!(invocations.result(invocation).unwrap().transport, KernelStatus::ProviderDead);
    let remaining = invocations.reference_count(invocation).unwrap();
    // Pending owns its original continuation reference. An undelivered request also
    // retains the Endpoint queue reference; Receive already exchanged that for Reply.
    assert_eq!(remaining + if received { 1 } else { 2 }, refs,
        "continuation and any undelivered queue reference are each released once");
    drop(invocations);
    let snapshot = (&*life).process_handle_table(starts[0].process).unwrap().snapshot_id();
    let usage = (&*life).system_issuer_usage_for_test(issuer).unwrap();
    assert!(!ipc_step());
    assert_eq!((&*life).process_handle_table(starts[0].process).unwrap().snapshot_id(), snapshot);
    assert_eq!((&*life).system_issuer_usage_for_test(issuer), Ok(usage));
    assert_eq!((&*life).termination_fact(process), Ok(term));
    assert_eq!(crate::invocation::InvocationAuthority::new(&mut *FormalRuntime::invocations_ptr(runtime),
        &mut *FormalRuntime::waits_ptr(runtime)).reference_count(invocation), Ok(remaining));
    if received {
        assert!((&*life).process_handle_table(starts[0].process).unwrap()
            .unique_occupied_handle_for_object(permit).unwrap().is_some());
        assert_eq!((&*FormalRuntime::waits_ptr(runtime)).source_snapshot(source),
            Ok((u64::MAX, shared::kernel_abi::START_PERMIT_READY_TERMINAL)));
    } else {
        assert_eq!((&*life).process_handle_table(starts[0].process).unwrap()
            .unique_occupied_handle_for_object(permit), Ok(None));
        assert_eq!((&*FormalRuntime::waits_ptr(runtime)).source_snapshot(source), Err(KernelStatus::StaleHandle));
    }
    usage
}

// The finite gateway is the same original typed Release/ACK backend used by the existing
// genuine Runtime tests. Agent code never opens Source/private handoff bytes.
unsafe fn pm_loss_physical_tail(runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
    starts: [StartFact; 9], process: ObjectRef, permit: ObjectRef, issuer: ObjectRef,
    parent_after_freeze: (u32, u32, u32, bool), term: crate::lifecycle::TerminationFact)
{
    use shared::workspace_memory_gateway::{WorkspaceMemoryPage as Page,
        WorkspaceMemoryAction as Action, MemoryOperationState as State,
        MemoryOperationRequest, WorkspaceMemoryStatus as Status};
    use crate::boot_resident_gateway::{with_test_workspace_exchange, BootResidentTransportFailure as Failure};
    use std::rc::Rc;
    let life = FormalRuntime::lifecycle_ptr(runtime);
    let space = term.address_space.unwrap();
    let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
    let control = &mut *FormalRuntime::memory_control_ptr(runtime);
    let (key, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
    assert!(!lease.is_closing() && !lease.is_physically_closed());
    let mut records: Vec<(MemoryOperationRequest, State)> = Vec::new();
    for (_, binding) in lease.ordinary_outputs() {
        let creation = (&*FormalRuntime::objects_ptr(runtime)).ordinary_output_creation(binding.id).unwrap();
        records.push((creation.virtual_reservation, State::Committed));
        records.push((creation.residency, State::Sealed));
    }
    let active = (&*FormalRuntime::boot_generation_ptr(runtime)).retained_mm_memory_control_fact().unwrap();
    for slot in 2..5 {
        let state = control.ordinary_private_test_state(active, key, slot).unwrap();
        records.push((state.0, State::Committed)); records.push((state.1, State::Committed));
    }
    assert_eq!(records.len(), 10);
    let acks = Rc::new(Cell::new(0usize));
    let lost = Rc::new(Cell::new(false));
    let (backend_acks, backend_lost) = (acks.clone(), lost.clone());
    let mut retry = None;
    let backend = Box::new(move |bytes: &mut [u8; 4096]| {
        let sent = Page::parse_digest_verified(bytes).unwrap();
        if let Some(previous) = retry.take() { assert_eq!(sent, previous); }
        let request = sent.request_parts();
        let (_, state) = records.iter_mut().find(|(original, _)| *original == request)
            .ok_or(Failure::Fatal(KernelStatus::StalePermit))?;
        let next = match sent.action() {
            Action::Prepare => *state,
            Action::Release if matches!(*state, State::Committed | State::Sealed | State::Released) => State::Released,
            Action::Acknowledge if matches!(*state, State::Released | State::Aborted | State::Acknowledged) => {
                if *state != State::Acknowledged { backend_acks.set(backend_acks.get() + 1); }
                State::Acknowledged
            }
            _ => return Err(Failure::Fatal(KernelStatus::WrongState)),
        };
        *state = next;
        if sent.action() == Action::Release && !backend_lost.get() {
            backend_lost.set(true); retry = Some(sent); return Err(Failure::Uncertain);
        }
        *bytes = Page::response(sent, Status::Success, Some(next)).unwrap().encode().unwrap();
        Ok(())
    });
    let page_key = (&*FormalRuntime::boot_ptr(runtime)).workspace_exchange_page_key_for_test().unwrap();
    let mut pending_retries = 0;
    with_test_workspace_exchange(page_key, backend, || {
        for _ in 0..1_024 {
            assert!((&*publication).resumable_idle_publication());
            let progress = match FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime) {
                Ok(false) => FormalRuntime::progress_ordinary_address_space_cleanup(runtime),
                other => other,
            };
            if let Err(status) = progress {
                assert_eq!(status, KernelStatus::WouldBlock);
                assert_eq!(terminal_resource_progress(Err(status)), Ok(true),
                    "the production terminal classifier must retry this actual uncertain Release");
                assert!(lost.get(), "only the injected uncertain Release may yield Pending");
                pending_retries += 1;
                assert_eq!(pending_retries, 1);
                assert!((&*life).completion_ref(process).is_none());
            }
            assert_eq!((&*life).termination_fact(process), Ok(term));
            if (&*life).completion_ref(process).is_some() { break; }
            assert_eq!((&*life).system_issuer_usage_for_test(issuer).unwrap().1, parent_after_freeze.1);
        }
    });
    assert!(lost.get());
    assert_eq!(pending_retries, 1);
    assert_eq!(terminal_resource_progress(Ok(false)), Ok(false),
        "an exhausted resource step must preserve the original idle decision");
    assert_eq!(terminal_resource_progress(Err(KernelStatus::WrongState)), Err(KernelStatus::WrongState),
        "a non-pending failure must still reach the original terminal fail-stop");
    assert_eq!(acks.get(), 10);
    let completion = (&*life).completion_record(process).unwrap();
    assert_eq!(completion.termination, term);
    assert_eq!((parent_after_freeze.0, parent_after_freeze.2, parent_after_freeze.3), (0, 0, true));
    assert!((&*life).system_issuer_usage_for_test(issuer).is_err(),
        "the last real target refund retires the now fully settled closing parent");
    assert_eq!((&*life).pm_loss_free_authority_generation_for_test(issuer), Some(issuer.generation + 1));
    let replayed = FormalRuntime::commit_ordinary_start_failed_d90_final_release(runtime, process, term.exit).unwrap();
    assert_eq!(replayed.termination, completion.termination);
    assert_eq!((&*life).pm_loss_free_authority_generation_for_test(issuer), Some(issuer.generation + 1));
    assert!(matches!((&*FormalRuntime::memory_control_ptr(runtime))
        .ordinary_address_space_owner(object), Ok(None)));
    assert_eq!((&*life).completion_acknowledged(process, term.exit), Ok(false));
    assert!((&*life).start_fact(process).is_err());
    assert!((&*life).termination_fact(starts[8].process).is_ok());
    let raw = (&*life).process_handle_table(starts[0].process).unwrap()
        .unique_occupied_handle_for_object(permit).unwrap().unwrap().0;
    assert!(FormalRuntime::progress_generation_source_reference_release(runtime).unwrap(),
        "original dead-root owned Close selects the retained finalized observation first");
    let table_after_close = (&*life).process_handle_table(starts[0].process).unwrap().snapshot_id();
    assert_eq!((&*life).preflight_ordinary_start_permit_owned_close(starts[0].process, raw,
        KernelStatus::Cancelled).err(), Some(KernelStatus::StaleHandle));
    assert_eq!((&*life).process_handle_table(starts[0].process).unwrap().snapshot_id(), table_after_close);
    assert_eq!((&*life).completion_record(process).unwrap().termination, term);
    assert_eq!((&*life).pm_loss_free_authority_generation_for_test(issuer), Some(issuer.generation + 1));
}

// Genuine current PM, creator/MC/IPC and actual publication tables. Namespace birth uses
// the original Kernel factory against the materialized Assembler provider.
fn with_received_staging_child(test: impl FnOnce(*mut FormalRuntime,
    *mut FormalPublicationState, [StartFact; 9], &FormalFirstVuExecution,
    RawHandle, RawHandle, shared::namespace::CoreInitialPlan,
    ObjectRef, ObjectRef, ObjectRef, ObjectRef))
{
    let (storage, starts) = ready_with_semantic_adapter(true);
    unsafe {
        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
        let life = FormalRuntime::lifecycle_ptr(runtime);
        let assembler = starts[8].process;
        let issuer = (&*life).process_handle_table(assembler).unwrap()
            .resolve(shared::system_boot::m1_system_assembler_launch_issuer_handle(),
                HandleType::LaunchAuthority, Rights::NONE).unwrap().object;
        let (prepared, authority, _backings) = crate::lifecycle::prepare_runtime_ordinary_staged_child_for_test(
            runtime, starts[8], issuer);
        let process = (&*life).process_handle_table(assembler).unwrap()
            .resolve(prepared.process, HandleType::Process, Rights::NONE).unwrap().object;
        let pm = resume_genuine_runtime_thread(runtime, publication, starts[0]);
        let (pm_source, pm_wait) = reserved_cleanup_park(runtime, publication, &pm, 1_003);
        let current = resume_genuine_runtime_thread(runtime, publication, starts[8]);
        let (invocation_raw, permit_object, endpoint) = publish_to_pm_reserved(runtime, starts, prepared.permit);
        let invocation = (&*life).process_handle_table(current.process()).unwrap()
            .resolve(invocation_raw, HandleType::Invocation, Rights::NONE).unwrap().object;
        let _ = reserved_cleanup_park(runtime, publication, &current, 1_004);
        let pm = observation_resume_parked_pm(runtime, publication, pm_source, pm_wait, &pm);
        let permit = receive_reserved_to_pm(runtime, starts, permit_object, endpoint);
        let birth = (&*life).ordinary_namespace_birth(permit_object).unwrap().unwrap();
        let (namespace, _) = (&*life).process_handle_table(pm.process()).unwrap()
            .unique_occupied_handle_for_object(birth.namespace).unwrap().unwrap();
        test(runtime, publication, starts, &pm, permit, namespace, birth.plan,
            permit_object, process, authority, invocation);
    }
}

unsafe fn pm_staging_buffer(runtime: *mut FormalRuntime, owner: ObjectRef,
    bytes: &[u8]) -> (RawHandle, ObjectRef)
{
    let object = (&mut *FormalRuntime::objects_ptr(runtime)).mint_buffer(bytes).unwrap();
    let stamp = (&*FormalRuntime::objects_ptr(runtime)).current_revocation(object).unwrap();
    let grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ, Deadline::new(1_800, 9), 16, 1), stamp);
    let raw = (&mut *FormalRuntime::lifecycle_ptr(runtime)).live_handles(owner).unwrap()
        .issue(object, grant).unwrap();
    (raw, object)
}

fn pm_stage_wire(permit: RawHandle, descriptor: RawHandle,
    operation: shared::kernel_abi::OperationId, attachments: u8,
    deadline: AbsoluteDeadline) -> CapInvokeRequest
{
    CapInvokeRequest { target: permit,
        control: CapInvokeControl::new(operation, InvokeMode::Blocking, 0, attachments).unwrap(),
        deadline, inline_words: [0; 2], descriptor }
}

unsafe fn execute_pm_stage(runtime: *mut FormalRuntime, pm: &FormalFirstVuExecution,
    request: CapInvokeRequest) -> Result<shared::kernel_abi::TrapResultWords, KernelStatus>
{
    FormalRuntime::dispatch_formal_ordinary_pm_start_stage_with_clock(runtime, pm, request,
        || Ok(observed_now(runtime, 1_006)))
}

unsafe fn stage_actual_initial_pair(runtime: *mut FormalRuntime,
    pm: &FormalFirstVuExecution, permit: RawHandle)
{
    let life = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
    let permit_object = life.process_handle_table(pm.process()).unwrap()
        .resolve(permit, HandleType::StartPermit, Rights::NONE).unwrap().object;
    let birth = life.ordinary_namespace_birth(permit_object).unwrap().unwrap();
    let (namespace, _) = life.process_handle_table(pm.process()).unwrap()
        .unique_occupied_handle_for_object(birth.namespace).unwrap().unwrap();
    let (_, _, _, process_self, namespace_stage) = unsafe {
        pm_staging_inputs(runtime, pm.process(), permit, namespace, birth.plan)
    };
    assert_eq!(unsafe { execute_pm_stage(runtime, pm, process_self) }.unwrap().words,
        [0, 1, 0, 0]);
    assert_eq!(unsafe { execute_pm_stage(runtime, pm, namespace_stage) }.unwrap().words,
        [0, 2, 0, 0]);
}

unsafe fn pm_staging_descriptor(runtime: *mut FormalRuntime, pm: ObjectRef,
    words: &[u64], attachments: &[shared::kernel_abi::HandleAttachment]) -> RawHandle
{
    use shared::kernel_abi::{HandleAttachment, InvocationDescriptorHeader, KERNEL_ABI_REVISION};
    let after_words = InvocationDescriptorHeader::BYTE_LEN + words.len() * 8;
    let header = InvocationDescriptorHeader {
        abi_revision: KERNEL_ABI_REVISION, header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
        flags: 0, word_count: words.len() as u16, attachment_count: attachments.len() as u16,
        words_offset: if words.is_empty() { 0 } else { InvocationDescriptorHeader::BYTE_LEN as u32 },
        attachments_offset: if attachments.is_empty() { 0 } else { after_words as u32 },
        total_bytes: (after_words + attachments.len() * HandleAttachment::BYTE_LEN) as u32,
        context_handle_low: 0, context_handle_high: 0,
    };
    let mut bytes = header.to_le_bytes().to_vec();
    for word in words { bytes.extend_from_slice(&word.to_le_bytes()); }
    for attachment in attachments { bytes.extend_from_slice(&attachment.to_le_bytes()); }
    pm_staging_buffer(runtime, pm, &bytes).0
}

unsafe fn pm_staging_inputs(runtime: *mut FormalRuntime, owner: ObjectRef, permit: RawHandle,
    source: RawHandle, plan: shared::namespace::CoreInitialPlan)
    -> ([RawHandle; 1], [ObjectRef; 1], [ObjectRef; 2], CapInvokeRequest, CapInvokeRequest)
{
    use shared::kernel_abi::{HandleAttachment, TransferMode, START_PERMIT_OPERATION_STAGE_HANDLES,
        START_PERMIT_OPERATION_STAGE_PROCESS_SELF, PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER};
    let permit_object = (&*FormalRuntime::lifecycle_ptr(runtime)).process_handle_table(owner).unwrap()
        .resolve(permit, HandleType::StartPermit, Rights::NONE).unwrap().object;
    let birth = (&*FormalRuntime::lifecycle_ptr(runtime)).ordinary_namespace_birth(permit_object)
        .unwrap().unwrap();
    assert_eq!(birth.plan, plan);
    assert_eq!((&*FormalRuntime::lifecycle_ptr(runtime)).process_handle_table(owner).unwrap()
        .resolve(source, HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ))
        .unwrap().object, birth.namespace);
    let sources = [source];
    let objects = [birth.namespace];
    let plan = birth.plan;
    let self_descriptor = pm_staging_descriptor(runtime, owner,
        &[plan.process_self_slot() as u64, PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
            plan.deadline().ticks, plan.deadline().clock_epoch as u64, 1], &[]);
    let namespace_attachment = HandleAttachment {
        handle: source, rights: shared::namespace::RIGHT_READ,
        deadline_ticks: plan.deadline().ticks, operation_budget_ceiling: 1,
        deadline_epoch: plan.deadline().clock_epoch, transfer_mode: TransferMode::Move as u8,
        delegation_depth: 0, reserved: 0,
    };
    let handles_descriptor = pm_staging_descriptor(runtime, owner,
        &[plan.namespace_slot() as u64], &[namespace_attachment]);
    let descriptors = [
        (&*FormalRuntime::lifecycle_ptr(runtime)).process_handle_table(owner).unwrap()
            .resolve(self_descriptor, HandleType::Buffer, BUFFER_READ).unwrap().object,
        (&*FormalRuntime::lifecycle_ptr(runtime)).process_handle_table(owner).unwrap()
            .resolve(handles_descriptor, HandleType::Buffer, BUFFER_READ).unwrap().object,
    ];
    (sources, objects, descriptors,
        pm_stage_wire(permit, self_descriptor, START_PERMIT_OPERATION_STAGE_PROCESS_SELF, 0, plan.deadline()),
        pm_stage_wire(permit, handles_descriptor, START_PERMIT_OPERATION_STAGE_HANDLES, 1, plan.deadline()))
}

#[test]
fn canonical_pm_stage_requires_existing_acquire_and_publishes_real_initial_pair() {
    for closed_observation in [false, true] {
        with_received_staging_child(|runtime, _publication, starts, pm, permit, namespace, plan,
            permit_object, process, authority, _invocation| unsafe {
            let life = FormalRuntime::lifecycle_ptr(runtime);
            let objects = FormalRuntime::objects_ptr(runtime);
            let issuer = (&*life).process_handle_table(starts[8].process).unwrap()
                .resolve(shared::system_boot::m1_system_assembler_launch_issuer_handle(),
                    HandleType::LaunchAuthority, Rights::NONE).unwrap().object;
            let (sources, namespace_objects, buffers, self_stage, handles_stage) =
                pm_staging_inputs(runtime, pm.process(), permit, namespace, plan);
            // Capture Copy raw pointers; borrow the actual tables only for this invocation.
            let snapshot = move || ((&*life).process_handle_table(pm.process()).unwrap().snapshot_id(),
                (&*life).process_handle_table(process).unwrap().snapshot_id(),
                (&*life).authority_usage(authority), (&*life).system_issuer_usage_for_test(issuer),
                buffers.map(|buffer| (&*objects).buffer_references(buffer)),
                (&*FormalRuntime::endpoints_ptr(runtime)).namespace_binding(namespace_objects[0]),
                (&*FormalRuntime::endpoints_ptr(runtime)).namespace_endpoint(namespace_objects[0]),
                (&*FormalRuntime::endpoints_ptr(runtime)).preflight_namespace_release(namespace_objects[0], 1));
            let before = snapshot();
            assert_eq!(execute_pm_stage(runtime, pm, self_stage), Err(KernelStatus::OperationDenied));
            assert_eq!(snapshot(), before, "first Stage cannot substitute for AcquireTarget");
            let acquired = observation_acquire(runtime, pm, permit);
            if closed_observation {
                // Keep the genuine canonical grant and exact target; only its captured
                // coordinator is wrong, so no other invalid field can mask this gate.
                (&mut *life).replace_pm_stage_observation_for_test(permit_object,
                    starts[8].process, acquired.process());
                let before = snapshot();
                assert_eq!(execute_pm_stage(runtime, pm, self_stage), Err(KernelStatus::OperationDenied));
                assert_eq!(snapshot(), before);
                (&mut *life).replace_pm_stage_observation_for_test(permit_object,
                    pm.process(), acquired.process());
                let close = CapInvokeRequest { target: acquired.process(),
                    control: CapInvokeControl::new(shared::kernel_abi::META_OPERATION_CLOSE,
                        InvokeMode::Blocking, 0, 0).unwrap(), deadline: AbsoluteDeadline::new(0, 0),
                    inline_words: [0; 2], descriptor: RawHandle::INVALID };
                FormalRuntime::dispatch_formal_ordinary_pm_target_process_with_clock(runtime, pm, close,
                    || panic!("typed local Close has no Clock admission")).unwrap();
                let before = snapshot();
                assert!(execute_pm_stage(runtime, pm, self_stage).is_err());
                assert_eq!(snapshot(), before, "historical Some cannot replace its closed local grant");
                let canonical = crate::capability::process_reclaim_coordinator_grant();
                let replacement = (&mut *life).live_handles(pm.process()).unwrap()
                    .issue(starts[8].process, canonical).unwrap();
                assert_eq!(replacement.decode().unwrap().slot, acquired.process().decode().unwrap().slot);
                assert_ne!(replacement.decode().unwrap().generation, acquired.process().decode().unwrap().generation);
                let before = snapshot();
                assert!(execute_pm_stage(runtime, pm, self_stage).is_err());
                assert_eq!(snapshot(), before, "local slot reuse cannot revive the old raw");
                // Deliberately rebind only the captured witness to test exact target/grant
                // crosschecks. This fixture corruption issues no successful target grant.
                (&mut *life).replace_pm_stage_observation_for_test(permit_object, pm.process(), replacement);
                let before = snapshot();
                assert!(execute_pm_stage(runtime, pm, self_stage).is_err());
                assert_eq!(snapshot(), before, "other Process observation is not this target");
                let narrowed = (&mut *life).live_handles(pm.process()).unwrap().issue(process,
                    GrantCeiling::new(GrantBounds::new(canonical.bounds.rights,
                        Deadline::new(1_800, 9), 0, 0), RevocationStamp::new(0, 0))).unwrap();
                (&mut *life).replace_pm_stage_observation_for_test(permit_object, pm.process(), narrowed);
                let before = snapshot();
                assert!(execute_pm_stage(runtime, pm, self_stage).is_err());
                assert_eq!(snapshot(), before, "target identity alone cannot replace the canonical grant");
                return;
            }
            let before = snapshot();
            let torn = FormalFirstVuExecution::new(pm.process(), pm.thread(), pm.address_space_satp(),
                pm.frame() + 8, pm.kernel_stack_top());
            assert!(execute_pm_stage(runtime, &torn, self_stage).is_err());
            assert_eq!(snapshot(), before);
            let mut expired = self_stage; expired.deadline = AbsoluteDeadline::new(1_006, 9);
            assert_eq!(execute_pm_stage(runtime, pm, expired), Err(KernelStatus::DeadlineExceeded));
            assert_eq!(snapshot(), before);
            let mut malformed = self_stage;
            malformed.control = CapInvokeControl::new(shared::kernel_abi::START_PERMIT_OPERATION_STAGE_PROCESS_SELF,
                InvokeMode::Blocking, 0, 1).unwrap();
            assert_eq!(execute_pm_stage(runtime, pm, malformed), Err(KernelStatus::InvalidDescriptor));
            assert_eq!(snapshot(), before);
            assert_eq!(execute_pm_stage(runtime, pm, self_stage).unwrap().words, [0, 1, 0, 0]);
            assert_eq!((&*life).authority_usage(authority), Ok((0, 1)));
            assert_eq!((&*life).system_issuer_usage_for_test(issuer).unwrap().2, before.3.unwrap().2 + 1);
            assert_eq!(execute_pm_stage(runtime, pm, handles_stage).unwrap().words, [0, 2, 0, 0]);
            assert_eq!((&*life).authority_usage(authority), Ok((0, 2)));
            assert_eq!((&*life).system_issuer_usage_for_test(issuer).unwrap().2, before.3.unwrap().2 + 2);
            assert_eq!(buffers.map(|buffer| (&*objects).buffer_references(buffer)), [Ok(1), Ok(1)]);
            assert_eq!((&*life).process_handle_table(process).unwrap().pending(), 2);
            assert!((&*life).process_handle_table(pm.process()).unwrap().resolve(sources[0],
                HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ)).is_err());
            let committed = ordinary_commit_wire(runtime, pm, permit, plan.deadline(),
                || Ok(observed_now(runtime, 1_007))).unwrap();
            let fact = (&*life).start_fact(process).unwrap();
            assert_eq!(committed, runtime_native::trap::StartCommitResult::Started {
                lifecycle_epoch: fact.lifecycle_epoch.raw(), start_commit_sequence: fact.start_commit_sequence,
            });
            let table = (&*life).process_handle_table(process).unwrap();
            assert_eq!((table.pending(), table.occupied()), (0, 2));
            for (slot, object, kind) in [(plan.process_self_slot(), process, HandleType::Process),
                (plan.namespace_slot(), namespace_objects[0], HandleType::Namespace)] {
                assert_eq!(table.resolve(RawHandle::new(slot, 1, kind).unwrap(), kind, Rights::NONE)
                    .unwrap().object, object);
            }
            assert_eq!((&*life).authority_usage(authority), Ok((0, 0)));
            assert_eq!((&*life).system_issuer_usage_for_test(issuer).unwrap().2, before.3.unwrap().2);
            assert_eq!((&*life).ordinary_target_process_observation(permit_object), Ok(Some(acquired.process())));
            let after = snapshot();
            let replay = ordinary_commit_wire(runtime, pm, permit, plan.deadline(),
                || Ok(observed_now(runtime, 1_008))).unwrap();
            assert_eq!(replay, committed);
            assert_eq!((&*life).start_fact(process), Ok(fact));
            assert_eq!(snapshot(), after);
        });
    }
}

#[test]
fn canonical_pm_staged_loss_preflights_whole_barrier_and_restores_real_pair() {
    use crate::lifecycle::{ProcessLifecycle, TerminationActor, TerminationCause};
    for rejection in 0..4 {
        with_received_staging_child(|runtime, publication, starts, pm, permit, namespace, plan,
            permit_object, process, authority, invocation| unsafe {
            let life = FormalRuntime::lifecycle_ptr(runtime);
            let objects = FormalRuntime::objects_ptr(runtime);
            let issuer = (&*life).process_handle_table(starts[8].process).unwrap()
                .resolve(shared::system_boot::m1_system_assembler_launch_issuer_handle(),
                    HandleType::LaunchAuthority, Rights::NONE).unwrap().object;
            let acquired = observation_acquire(runtime, pm, permit);
        let (sources, namespace_objects, buffers, self_stage, handles_stage) =
            pm_staging_inputs(runtime, pm.process(), permit, namespace, plan);
            let source = (&*life).resolve_ordinary_start_permit_wait_source(permit_object,
                shared::kernel_abi::START_PERMIT_READY_MASK).unwrap();
            let source_before = (&*life).process_handle_table(pm.process()).unwrap();
            let original_table = source_before.snapshot_id();
            let originals = sources.map(|raw| *source_before.resolve(raw, HandleType::Namespace,
                Rights::from_bits(shared::namespace::RIGHT_READ)).unwrap());
            let mut attachments = [None; crate::capability::MAX_HANDLES_PER_PROCESS];
            let attachment_count = source_before.snapshot_attachments(&mut attachments);
            let parent = (&*life).system_issuer_usage_for_test(issuer).unwrap();
            let space = (&*life).ordinary_start_permit_retained_space(permit_object).unwrap().unwrap();
            let space_object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
            assert_eq!(execute_pm_stage(runtime, pm, self_stage).unwrap().words, [0, 1, 0, 0]);
            assert_eq!(execute_pm_stage(runtime, pm, handles_stage).unwrap().words, [0, 2, 0, 0]);
            assert_eq!((&*life).authority_usage(authority), Ok((0, 2)));
            assert_eq!((&*life).system_issuer_usage_for_test(issuer).unwrap().2, parent.2 + 2);
            assert_eq!(buffers.map(|buffer| (&*objects).buffer_references(buffer)), [Ok(1), Ok(1)]);
            match rejection {
                1 => (&mut *life).drift_pm_loss_retained_permit_epoch_for_test(permit_object),
                2 => { assert!((&mut *FormalRuntime::waits_ptr(runtime)).publish_readiness(source, 0)
                    .unwrap().as_slice().is_empty()); }
                3 => {
                    let mut endpoints = crate::endpoint::EndpointAuthority::new(
                        &mut *FormalRuntime::endpoints_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime));
                    let mut closing = endpoints.preflight_begin_provider_death(pm.process()).unwrap();
                    endpoints.commit_begin_provider_death_state_only_in_place(&mut closing);
                }
                _ => {}
            }
            let snapshot = || {
                let (_, lease) = (&*FormalRuntime::memory_control_ptr(runtime))
                    .ordinary_address_space_owner(space_object).unwrap().unwrap();
                let mut endpoints = crate::endpoint::EndpointAuthority::new(
                    &mut *FormalRuntime::endpoints_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime));
                let provider = endpoints.preflight_begin_provider_death(pm.process()).map(|_| ());
                drop(endpoints);
                let mut invocations = crate::invocation::InvocationAuthority::new(
                    &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime));
                ((&*life).process_handle_table(pm.process()).unwrap().snapshot_id(),
                    (&*life).process_handle_table(starts[8].process).unwrap().snapshot_id(),
                    (&*life).process_handle_table(process).unwrap().snapshot_id(),
                    ((&*life).authority_usage(authority), (&*life).system_issuer_usage_for_test(issuer)),
                    ((&*life).process_lifecycle(process), (&*life).termination_fact(process),
                        (&*life).termination_fact(pm.process())),
                    ((&*FormalRuntime::waits_ptr(runtime)).source_snapshot(source),
                        (&*FormalRuntime::boot_generation_ptr(runtime)).phase(), provider),
                    (lease.is_address_space_owned(), lease.is_closing(), lease.address_space_cleanup_exit(),
                        (&*life).address_space_phase(space_object)),
                    buffers.map(|buffer| (&*objects).buffer_references(buffer)),
                    ((&*FormalRuntime::endpoints_ptr(runtime)).namespace_binding(namespace_objects[0]),
                        (&*FormalRuntime::endpoints_ptr(runtime)).namespace_endpoint(namespace_objects[0]),
                        (&*FormalRuntime::endpoints_ptr(runtime)).preflight_namespace_release(namespace_objects[0], 1)),
                    (invocations.result(invocation), invocations.reference_count(invocation)))
            };
            let before = snapshot();
            let mut plan = MaybeUninit::<crate::production_runtime::ProductionPreparedBootPmD90>::uninit();
            let torn = FormalFirstVuExecution::new(pm.process(), pm.thread(), pm.address_space_satp(),
                pm.frame() + 8, pm.kernel_stack_top());
            assert!(FormalRuntime::prepare_formal_pm_termination_into(runtime, &torn,
                TerminationCause::ExitDeclared, TerminationActor::ProcessSelf, 17, None, plan.as_mut_ptr()).is_err());
            assert_eq!(snapshot(), before);
            let result = FormalRuntime::prepare_formal_pm_termination_into(runtime, pm,
                TerminationCause::ExitDeclared, TerminationActor::ProcessSelf, 17, None, plan.as_mut_ptr());
            if rejection != 0 {
                assert!(result.is_err(), "staged whole-barrier rejection {rejection}");
                assert_eq!(snapshot(), before);
                assert_eq!((&*life).process_lifecycle(process), Ok(ProcessLifecycle::Prepared));
                FormalRuntime::validate_formal_current_pm_trap(runtime).unwrap();
                return;
            }
            result.unwrap();
            assert_eq!(snapshot(), before, "whole preflight must preserve the staged Namespace Move");
            let root = plan.assume_init_ref().pm_root().unwrap();
            assert_eq!((&*life).preflight_boot_pm_exit_with_waits(root, &[None; 16],
                crate::lifecycle::FORMAL_EXIT_OPERATION, TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf, 17, &*FormalRuntime::waits_ptr(runtime),
                &*FormalRuntime::fault_ptr(runtime)).err(), Some(KernelStatus::OperationDenied));
            assert_eq!(snapshot(), before, "Boot-only admission still cannot bypass the private ordinary proof");
            let mut future = (&*publication).preflight_formal_future_wake_batch(
                plan.assume_init_ref().event_preview().unwrap()).unwrap();
            let deschedule = (&*publication).preflight_formal_terminal_deschedule(pm).unwrap();
            let pm_space = ObjectRef::new(HandleType::AddressSpace,
                starts[0].address_space.slot, starts[0].address_space.generation).unwrap();
            let mut switch = (&mut *life).preflight_address_space_switch(Some(pm_space), None, 1).unwrap();
            let committed = FormalRuntime::commit_prevalidated_formal_pm_termination_in_place(runtime, plan.as_mut_ptr());
            assert_eq!(committed.wakes(), future.wakes());
            (&mut *publication).commit_formal_future_wake_batch_in_place(
                &mut *FormalRuntime::waits_ptr(runtime), &mut future);
            FormalRuntime::commit_formal_address_space_switch_in_place(runtime, &mut switch,
                |satp| assert_eq!(satp, None));
            (&mut *publication).commit_frozen_current_clear(deschedule);
            assert!((&*life).execution_inactive());
            assert!((&*publication).resumable_idle_publication());
            let term = (&*life).termination_fact(process).unwrap();
            assert_eq!((term.cause, term.actor, term.status),
                (TerminationCause::StartFailed, TerminationActor::Kernel, KernelStatus::ProviderDead as u64));
            let pm_term = (&*life).termination_fact(pm.process()).unwrap();
            assert_eq!((pm_term.attachment_count as usize, pm_term.attachments), (attachment_count, attachments));
            for buffer in buffers {
                assert_eq!(pm_term.attachments.iter().filter(|item| **item == Some(buffer)).count(), 1);
            }
            assert_eq!(pm_term.attachments.iter()
                .filter(|item| **item == Some(namespace_objects[0])).count(), 1);
            let table = (&*life).process_handle_table(pm.process()).unwrap();
            assert_eq!(table.snapshot_id(), original_table);
            for (raw, original) in sources.into_iter().zip(originals) {
                assert_eq!(*table.resolve(raw, HandleType::Namespace,
                    Rights::from_bits(shared::namespace::RIGHT_READ)).unwrap(), original);
            }
            assert!(!table.start_permit_is_coordinator_pinned(permit_object).unwrap());
            assert!((&*life).process_handle_table(process).unwrap().is_quiescent());
            assert_eq!(buffers.map(|buffer| (&*objects).buffer_references(buffer)), [Ok(1), Ok(1)]);
            assert_eq!((&*life).authority_usage(authority), Ok((0, 0)));
            assert_eq!((&*life).system_issuer_usage_for_test(issuer), Ok(parent),
                "rollback settles only staging; physical draft custody is unchanged");
            assert_eq!((&*life).ordinary_target_process_observation(permit_object), Ok(Some(acquired.process())));
            assert_eq!((&*FormalRuntime::waits_ptr(runtime)).source_snapshot(source),
                Ok((u64::MAX, shared::kernel_abi::START_PERMIT_READY_TERMINAL)));
            let mut invocations = crate::invocation::InvocationAuthority::new(
                &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime));
            assert_eq!(invocations.result(invocation), Err(KernelStatus::WouldBlock));
            let refs = invocations.reference_count(invocation).unwrap();
            drop(invocations);
            let mut replay = MaybeUninit::<crate::production_runtime::ProductionPreparedBootPmD90>::uninit();
            assert!(!FormalRuntime::prepare_inactive_generation_pm_termination_into(runtime, replay.as_mut_ptr()).unwrap());
            let mut endpoints = crate::endpoint::EndpointAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
                &mut *FormalRuntime::waits_ptr(runtime));
            (&mut *FormalRuntime::boot_ptr(runtime)).prepare_production_pm_termination_into(
                &mut *FormalRuntime::boot_generation_ptr(runtime), &mut *life, &mut endpoints,
                &mut *FormalRuntime::publication_permits_ptr(runtime),
                &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::memory_control_ptr(runtime),
                (&mut *objects).devices_mut(), &mut *FormalRuntime::fault_ptr(runtime),
                &mut *FormalRuntime::resident_ptr(runtime), pm.process(), committed.value().exit,
                TerminationCause::ExitDeclared, TerminationActor::ProcessSelf, 17, None, replay.as_mut_ptr()).unwrap();
            drop(endpoints);
            assert!(replay.assume_init_ref().is_replay());
            let replayed = FormalRuntime::commit_prevalidated_formal_pm_termination_in_place(runtime, replay.as_mut_ptr());
            assert_eq!(replayed.value(), committed.value());
            assert_eq!((&*life).process_handle_table(pm.process()).unwrap().snapshot_id(), original_table);
            assert_eq!(buffers.map(|buffer| (&*objects).buffer_references(buffer)), [Ok(1), Ok(1)]);
            assert_eq!((&*life).system_issuer_usage_for_test(issuer), Ok(parent));
            let parent_after_freeze = pm_loss_generation_ipc_tail(runtime, publication, starts,
                process, permit_object, invocation, refs, true, source, issuer);
            assert_eq!((parent_after_freeze.0, parent_after_freeze.1, parent_after_freeze.2),
                (0, parent.1, parent.2));
            assert!(parent_after_freeze.3);
            pm_loss_physical_tail(runtime, publication, starts, process, permit_object,
                issuer, parent_after_freeze, term);
            assert_eq!(buffers.map(|buffer| (&*objects).buffer_references(buffer)), [Ok(1), Ok(1)],
                "child finalization cannot re-release restored PM source references from Term history");
        });
    }
}

#[cfg(feature = "c4-memory-import")]
mod namespace_tests {
    include!("formal_runtime_namespace_tests.rs");
}

#[test]
fn canonical_owned_clock_start_reads_real_epoch_and_abort_releases_hidden_view() {
    use crate::objects::BootMonotonicClockAccess;
    use runtime_native::trap::{StartCommitResult, TrapCall};
    for abort in [false, true] {
        let (storage, starts) = ready();
        unsafe {
            let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
            let publication = core::ptr::addr_of_mut!((*storage.0).publication);
            let (prepared, authority, _backings) = observation_prepare_child(runtime, starts);
            let child = (&*FormalRuntime::lifecycle_ptr(runtime)).process_handle_table(starts[8].process)
                .unwrap().resolve(prepared.process, HandleType::Process, Rights::NONE).unwrap().object;
            let _assembler = resume_genuine_runtime_thread(runtime, publication, starts[8]);
            let plan = shared::namespace::CoreInitialPlan::new(
                shared::startup_abi::EntryContractId::new([0xc3; 16]).unwrap(), 0, 1,
                AbsoluteDeadline::new(1_800, 9)).unwrap().with_initial_handles(&[
                    shared::namespace::InitialHandleSpec::new(2, HandleType::Clock,
                        shared::kernel_abi::CLOCK_RIGHT_READ_NOW).unwrap()]).unwrap();
            assert_eq!(plan.moved_extra_count(), 0);
            let (namespace, permit_object, endpoint) = birth_namespace_for_plan(
                runtime, starts, prepared.permit, plan);
            // gen133's signed PM profile predates the UART tuple. Establish ownership with
            // the original typed Move mechanism, then exercise the actual production PM gates.
            // This does not stand in for the next signed PM-policy/Guest acceptance gate.
            let permit = {
                let life = &mut *FormalRuntime::lifecycle_ptr(runtime);
                let mut ipc = IpcAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
                    &mut *FormalRuntime::invocations_ptr(runtime), &mut *FormalRuntime::replies_ptr(runtime),
                    &mut *FormalRuntime::waits_ptr(runtime));
                let mut router = ipc.object_router(&mut *FormalRuntime::objects_ptr(runtime));
                let source = life.process_handle_table(starts[8].process).unwrap();
                let grant = source.resolve(namespace, HandleType::Namespace, Rights::NONE).unwrap().grant;
                let proof = life.preflight_ordinary_start_permit_ipc_move(source, prepared.permit,
                    starts[8], endpoint, permit_object).unwrap();
                let proof = life.complete_ordinary_pm_namespace_move(source, proof, namespace,
                    grant.bounds, plan, &[], &router, Deadline::new(1_004, 9)).unwrap();
                let (source, target) = life.live_tables_mut(starts[8].process, starts[0].process).unwrap();
                let invocation = ObjectRef::new(HandleType::Invocation, 0, 50_001).unwrap();
                crate::capability::prepare_ordinary_start_permit_request_attachments(source, target,
                    &[crate::capability::TransferRequest { source: prepared.permit,
                        mode: shared::kernel_abi::TransferMode::Move,
                        requested: GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0) },
                      crate::capability::TransferRequest { source: namespace,
                        mode: shared::kernel_abi::TransferMode::Move, requested: grant.bounds }],
                    invocation, endpoint, &proof, &mut router, Deadline::new(1_004, 9)).unwrap();
                crate::capability::publish_request_attachments(source, target, invocation).unwrap();
                let release = crate::capability::preflight_release_request_attachments(target, invocation).unwrap();
                let custody = crate::capability::prepare_release_ordinary_start_permit_request_attachments(
                    target, &release).unwrap().unwrap();
                let raw = crate::capability::preview_ordinary_start_permit_request_attachment(target, &custody).unwrap();
                crate::capability::preview_ordinary_start_namespace_request_attachment(target, &custody).unwrap();
                let mut moved = [RawHandle::INVALID; 2];
                crate::capability::commit_request_attachment_delivery(target, invocation, &mut moved).unwrap();
                assert_eq!(moved[0], raw);
                raw
            };
            let pm = yield_genuine_to(runtime, publication, starts[0].process);
            let _observed = observation_acquire(runtime, &pm, permit);
            let life = &*FormalRuntime::lifecycle_ptr(runtime);
            let birth = life.ordinary_namespace_birth(permit_object).unwrap().unwrap();
            let namespace = life.process_handle_table(pm.process()).unwrap()
                .unique_occupied_handle_for_object(birth.namespace).unwrap().unwrap().0;
            let (_, _, _, self_stage, namespace_stage) = pm_staging_inputs(
                runtime, pm.process(), permit, namespace, plan);
            assert_eq!(execute_pm_stage(runtime, &pm, self_stage).unwrap().words, [0, 2, 0, 0]);
            let generation = (&*FormalRuntime::boot_generation_ptr(runtime)).active_runtime_generation().unwrap();
            let timebase_frequency = (&*FormalRuntime::boot_generation_ptr(runtime)).boot_clock_frequency().unwrap();
            let (clock, binding) = (&*FormalRuntime::lifecycle_ptr(runtime))
                .ordinary_staged_clock(permit_object, generation, timebase_frequency).unwrap().unwrap();
            assert_eq!((&*FormalRuntime::boot_ptr(runtime)).machine_facets()
                .read_boot_monotonic_snapshot(clock, child, binding.lifecycle_epoch, Deadline::new(1_006, 9)),
                Err(KernelStatus::ProviderDead));
            assert_eq!((&mut *FormalRuntime::boot_ptr(runtime)).machine_facets_mut().retain(clock),
                Err(KernelStatus::OperationDenied));
            assert_eq!(execute_pm_stage(runtime, &pm, namespace_stage).unwrap().words, [0, 3, 0, 0]);
            if abort {
                let result = ordinary_commit_wire(runtime, &pm, permit, AbsoluteDeadline::new(2_100, 9),
                    || Ok(observed_now(runtime, 1_901))).unwrap();
                assert!(matches!(result, StartCommitResult::TargetFailed { status: KernelStatus::DeadlineExceeded, .. }));
                assert!((&*FormalRuntime::boot_ptr(runtime)).machine_facets().current_revocation(clock).is_err());
                assert_eq!((&*FormalRuntime::lifecycle_ptr(runtime)).authority_usage(authority).unwrap().1, 0);
            } else {
                let result = ordinary_commit_wire(runtime, &pm, permit, AbsoluteDeadline::new(1_800, 9),
                    || Ok(observed_now(runtime, 1_007))).unwrap();
                assert!(matches!(result, StartCommitResult::Started { .. }), "{result:?}");
                let child_execution = yield_genuine_to(runtime, publication, child);
                let life = &*FormalRuntime::lifecycle_ptr(runtime);
                let raw = life.process_handle_table(child).unwrap()
                    .unique_occupied_handle_for_object(clock).unwrap().unwrap().0;
                let call = TrapCall::clock_now(raw).unwrap();
                let shared::kernel_abi::DecodedKernelRequest::CapInvoke(request) =
                    shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap() else { panic!() };
                assert_eq!(FormalRuntime::dispatch_formal_content_clock_now_with_clock(
                    runtime, &child_execution, request, || Ok(observed_now(runtime, 1_008))).unwrap().words,
                    [0, 1_008, 9, 0]);
                assert_eq!((&*FormalRuntime::boot_ptr(runtime)).machine_facets()
                    .read_boot_monotonic_snapshot(clock, starts[0].process, starts[0].lifecycle_epoch,
                        Deadline::new(1_008, 9)), Err(KernelStatus::OperationDenied));
            }
        }
    }
}
