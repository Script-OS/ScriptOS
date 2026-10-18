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

fn ready() -> (GenuineRuntimeAllocation, [StartFact; 9]) {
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
        crate::boot_generation::tests::m1_caller::with_assembler_ready_at_attempt(
            runtime,
            approved::manifest(),
            &source,
            &digest,
            sequence,
            true,
            9,
        )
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
    starts: [StartFact; 9],
    source: RawHandle,
) -> RawHandle {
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
    let identities = Actors([
        life.sealed_caller(caller).unwrap(),
        life.sealed_caller(provider).unwrap(),
    ]);
    let descriptor = {
        let objects = unsafe { &mut *FormalRuntime::objects_ptr(runtime) };
        let object = objects
            .mint_buffer(
                &shared::process_service::encode_start_ordinary_move_descriptor(source).unwrap(),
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
            0,
            1,
        )
        .unwrap(),
        deadline: AbsoluteDeadline::new(1_800, 9),
        inline_words: [0; 2],
        descriptor,
    };
    let proof = unsafe {
        FormalRuntime::preflight_ordinary_pm_start_move(
            runtime,
            starts[8],
            starts[0],
            endpoint,
            wire,
            Deadline::new(1_004, 9),
        )
    }
    .unwrap();
    let ledger = unsafe { &*FormalRuntime::boot_generation_ptr(runtime) };
    let objects = unsafe { &mut *FormalRuntime::objects_ptr(runtime) };
    let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
    let (caller_table, provider_table) = life.live_tables_mut(caller, provider).unwrap();
    let mut ipc = IpcAuthority::new(
        unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
        unsafe { &mut *FormalRuntime::invocations_ptr(runtime) },
        unsafe { &mut *FormalRuntime::replies_ptr(runtime) },
        unsafe { &mut *FormalRuntime::waits_ptr(runtime) },
    );
    let mut peer = InvocationPeerTable::Distinct(provider_table);
    let mut prepared = MaybeUninit::<PreparedInvokeStart<32>>::uninit();
    let mut result = MaybeUninit::<InvokeStartResult<32>>::uninit();
    let mut audit_failure = None;
    unsafe {
        ipc.prepare_ordinary_start_permit_invoke_start_into(
            caller_table,
            &mut peer,
            objects,
            ledger,
            &identities,
            InvokeStartRequest {
                caller,
                endpoint: wire.target,
                request: crate::invocation::InvocationRequest {
                    expected_interface_revision: shared::process_service::INTERFACE_REVISION,
                    operation: shared::process_service::START_ORDINARY,
                    inline_count: 0,
                    inline: [0; 2],
                    descriptor_word_count: 0,
                    descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
                    attachment_count: 1,
                },
                descriptor,
                deadline: Deadline::new(1_800, 9),
                invocation_revocation: RevocationStamp::new(1_004, 9),
            },
            Deadline::new(1_004, 9),
            &proof,
            &mut audit_failure,
            prepared.as_mut_ptr(),
        )
    }
    .unwrap();
    ipc.revalidate_prepared_ordinary_start_permit_invoke_start(
        caller_table,
        &peer,
        unsafe { prepared.assume_init_ref() },
        &proof,
    )
    .unwrap();
    // End the publication table projections before revalidating their original lifecycle owner.
    drop((peer, ipc));
    unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .revalidate_ordinary_start_permit_ipc_move(&proof, starts[8])
        .unwrap();
    let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
    let (caller_table, provider_table) = life.live_tables_mut(caller, provider).unwrap();
    let mut peer = InvocationPeerTable::Distinct(provider_table);
    let mut ipc = IpcAuthority::new(
        unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
        unsafe { &mut *FormalRuntime::invocations_ptr(runtime) },
        unsafe { &mut *FormalRuntime::replies_ptr(runtime) },
        unsafe { &mut *FormalRuntime::waits_ptr(runtime) },
    );
    unsafe {
        ipc.commit_prepared_ordinary_start_permit_invoke_start_in_place(
            caller_table,
            &mut peer,
            &proof,
            prepared.as_mut_ptr(),
            result.as_mut_ptr(),
        )
    };
    assert!(audit_failure.is_none());
    assert_eq!(
        caller_table.resolve(source, HandleType::StartPermit, Rights::NONE),
        Err(KernelStatus::StaleHandle)
    );
    // The original core Receive publishes the reserved Move as an owned PM capability.
    drop(peer);
    let mut receive = MaybeUninit::<PreparedBoundedReceive<4, 6, 32>>::uninit();
    let mut outcome = MaybeUninit::<BoundedReceiveCommitOutcome<32>>::uninit();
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
    assert_eq!(envelope.attachment_count, 1);
    let raw = envelope.attachments[0];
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
        proof.permit()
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
        crate::lifecycle::prepare_runtime_ordinary_child_for_test(runtime, starts[8], issuer, true)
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
    let raw = unsafe { move_to_pm(runtime, starts, prepared.permit) };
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
    starts: [StartFact; 9],
) -> (StartFact, impl FnOnce()) {
    let (fact, backings, permit, ()) = discovery_child_before_commit(runtime, starts, |_| {});
    assert_eq!(
        (&*FormalRuntime::lifecycle_ptr(runtime)).ordinary_target_process_observation(permit),
        Ok(None)
    );
    (fact, backings)
}

unsafe fn discovery_child_before_commit<T>(
    runtime: *mut FormalRuntime,
    starts: [StartFact; 9],
    before_commit: impl FnOnce(RawHandle) -> T,
) -> (StartFact, impl FnOnce(), ObjectRef, T) {
    let issuer = (&*FormalRuntime::lifecycle_ptr(runtime))
        .process_handle_table(starts[8].process).unwrap()
        .resolve(shared::system_boot::m1_system_assembler_launch_issuer_handle(),
            HandleType::LaunchAuthority,
            Rights::from_bits(shared::kernel_abi::LAUNCH_AUTHORITY_RIGHT_NARROW_SYSTEM))
        .unwrap().object;
    let (prepared, _, backings) = crate::lifecycle::prepare_runtime_ordinary_child_for_test(
        runtime, starts[8], issuer, true);
    let permit = move_to_pm(runtime, starts, prepared.permit);
    let observation = before_commit(permit);
    let life = &mut *FormalRuntime::lifecycle_ptr(runtime);
    let plan = match life.preflight_ordinary_owned_start_commit(starts[0].process, permit,
        &mut *FormalRuntime::objects_ptr(runtime), Deadline::new(1_006, 9)).unwrap() {
        crate::lifecycle::OrdinaryStartCommitAttempt::Commit(plan) => plan,
        _ => panic!("fresh canonical Prepared child"),
    };
    let original_permit = life.process_handle_table(starts[0].process).unwrap()
        .resolve(permit, HandleType::StartPermit, Rights::NONE).unwrap().object;
    let space = life.ordinary_start_permit_retained_space(original_permit).unwrap().unwrap();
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
        unsafe { discovery_child_before_commit(runtime, starts, acquire) };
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
    let (child, _backings) = unsafe { discovery_child(runtime, starts) };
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
    let (child, backings) = unsafe { discovery_child(runtime, starts) };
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
