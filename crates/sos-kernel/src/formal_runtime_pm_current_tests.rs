// Canonical SYSTEM9 identities and core IPC custody in the actual Formal publication.
// Source presentation, physical backing transports and rdtime are finite Host inputs.
// This does not execute the Assembler trap return, PM server, physical reclaim or Guest.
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
