// Canonical nine-root runtime identity regression. Compiled only by the explicit Host feature.
use super::*;
use crate::ipc_core::{InvokeStartRequest, IpcAuthority, ReceiveResult};
use crate::lifecycle::CallerIdentityAccess;
use security::RevocationStamp;
use std::vec::Vec;
mod approved { include!(env!("SCRIPTOS_M1_MACHINE_MANIFEST_RS")); }

fn nine_ready() -> (Box<Runtime>, [StartFact; 9]) {
    nine_with_assembler_ready(true)
}

fn nine_with_assembler_ready(assembler_ready: bool) -> (Box<Runtime>, [StartFact; 9]) {
    let dir = std::path::PathBuf::from(std::env::var_os("SCRIPTOS_M1_SOURCE_ARTIFACT_DIR").expect("existing M1 artifacts"));
    // Opaque original producer input is consumed only by the original compiled parser.
    let source = std::fs::read(dir.join("source.bin")).unwrap();
    let digest: [u8; 32] = std::fs::read(dir.join("source-digest.bin")).unwrap().try_into().unwrap();
    // Independent Host test input comes from this producer's request/receipt. The original
    // parser still rejects a source from another generation; never derive expected from bytes.
    let generation_sequence = std::env::var("SCRIPTOS_M1_CALLER_GENERATION_SEQUENCE")
        .expect("explicit producer generation sequence")
        .parse::<u64>().expect("canonical generation sequence");
    assert_ne!(generation_sequence, 0);
    let mut storage = Box::<Runtime>::new_uninit();
    let target = storage.as_mut_ptr();
    unsafe { Runtime::init_in_place(target, Publication::new()); }
    let owner = unsafe { storage.assume_init() };
    let starts = unsafe { crate::boot_generation::tests::m1_caller::with_assembler_ready(
        target, approved::manifest(), &source, &digest, generation_sequence, assembler_ready) };
    (owner, starts)
}

unsafe fn received(target: *mut Runtime, starts: [StartFact; 9], live: InvocationRequest, caller_index: usize)
    -> (RawHandle, ObjectRef, RawHandle)
{
    unsafe { received_with_envelope(target, starts, live, caller_index) }.0
}

unsafe fn received_with_envelope(target: *mut Runtime, starts: [StartFact; 9], live: InvocationRequest,
    caller_index: usize) -> ((RawHandle, ObjectRef, RawHandle), ReceivedInvocationEnvelope)
{
    let life = &mut *Runtime::lifecycle_ptr(target);
    let ledger = &*Runtime::boot_generation_ptr(target);
    let identities = FormalOrdinaryInvokeIdentities {
        caller: life.sealed_caller(starts[caller_index].process).unwrap(),
        provider: life.sealed_caller(starts[1].process).unwrap(),
    };
    let (caller, provider) = life.live_tables_mut(starts[caller_index].process, starts[1].process).unwrap();
    let endpoints = &mut *Runtime::endpoints_ptr(target);
    let invocations = &mut *Runtime::invocations_ptr(target);
    let replies = &mut *Runtime::replies_ptr(target);
    let waits = &mut *Runtime::waits_ptr(target);
    let objects = &mut *Runtime::objects_ptr(target);
    let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
    let started = ipc.invoke_start(caller, provider, objects, ledger, &identities, InvokeStartRequest {
        caller: starts[caller_index].process, endpoint: shared::system_boot::QEMU_M1_SYSTEM_MM_CLIENTS[caller_index].endpoint.unwrap(),
        request: live, descriptor: RawHandle::INVALID, deadline: Deadline::new(1800, 9),
        invocation_revocation: RevocationStamp::new(40, 1),
    }, Deadline::new(1002, 9)).unwrap();
    let prepared = ipc.prepare_bounded_receive::<_, MAX_HANDLES_PER_PROCESS, 4, 6>(
        provider, objects, shared::system_boot::mm_system_memory_endpoint_handle(),
        starts[1].process, Deadline::new(1003, 9), RevocationStamp::new(41, 1)).unwrap();
    let envelope = ReceivedInvocationEnvelope::decode(prepared.encoded_envelope().unwrap()).unwrap();
    match ipc.commit_bounded_receive(provider, objects, prepared) {
        ReceiveResult::Delivered { reply, call, .. } => {
            assert_eq!(call, started.call);
            ((reply, caller.resolve(started.invocation, HandleType::Invocation, security::Rights::NONE).unwrap().object, started.invocation), envelope)
        }
        other => panic!("actual MM receive: {other:?}"),
    }
}

#[test]
fn canonical_nine_root_provider_receive_gate_checks_actual_bulk_profile_and_ready() {
    use shared::memory_service::{MmSystemMemoryRequest, MmSystemMemoryRequestId};
    // Both Worlds retain real original Invocations/Replies from the actual source.
    // This exercises the shared production gate on Host, not RISC-V trap/Reply effects.
    for ready in [true, false] {
        let (mut owner, starts) = nine_with_assembler_ready(ready);
        let target = owner.as_mut() as *mut Runtime;
        for &caller_index in if ready { &[8, 7][..] } else { &[8][..] } {
            let expected = if ready && caller_index == 8 { Ok(()) }
                else { Err(KernelStatus::OperationDenied) };
            let wire = MmSystemMemoryRequest::AcquireBulkBufferWindow {
                request: MmSystemMemoryRequestId::new(71).unwrap(),
                profile_key: shared::system_boot::ASSEMBLER_ORDINARY_PROFILE_KEY,
            };
            let live = InvocationRequest {
                expected_interface_revision: shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                operation: wire.operation(), inline_count: 2, inline: wire.inline_words(),
                descriptor_word_count: 0,
                descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize], attachment_count: 0,
            };
            let ((reply, invocation, _), envelope) = unsafe {
                received_with_envelope(target, starts, live, caller_index)
            };
            let life = unsafe { &*Runtime::lifecycle_ptr(target) };
            let ledger = unsafe { &*Runtime::boot_generation_ptr(target) };
            let generation = ledger.generation().unwrap();
            assert_eq!(ledger.health().unwrap().ready_mask & (1 << 8) != 0, ready);
            assert_eq!(life.start_fact(starts[8].process).unwrap(), starts[8]);
            assert!(ledger.runtime_local_source_identity().unwrap().unwrap().is_system());
            let endpoint = life.process_handle_table(starts[1].process).unwrap().resolve(
                shared::system_boot::mm_system_memory_endpoint_handle(), HandleType::Endpoint,
                crate::endpoint::ENDPOINT_RECEIVE).unwrap().object;
            let route = unsafe { EndpointAuthority::new(&mut *Runtime::endpoints_ptr(target),
                &mut *Runtime::waits_ptr(target)).route(endpoint) }.unwrap();
            let snapshot = || unsafe {
                let life = &*Runtime::lifecycle_ptr(target);
                let tables = starts.map(|s| life.process_handle_table(s.process).unwrap().snapshot_id());
                let reply_cap = *life.process_handle_table(starts[1].process).unwrap()
                    .resolve(reply, HandleType::Reply, security::Rights::NONE).unwrap();
                let authority = InvocationAuthority::new(&mut *Runtime::invocations_ptr(target),
                    &mut *Runtime::waits_ptr(target));
                (tables, (&*Runtime::boot_generation_ptr(target)).health().unwrap(), reply_cap,
                    authority.is_pending(invocation), authority.request(invocation),
                    authority.reply_binding(invocation), authority.call_context(invocation),
                    authority.audit_binding(invocation), authority.audit_occupancy(),
                    authority.reference_count(invocation), authority.result(invocation))
            };
            let before = snapshot();
            let context = before.6.unwrap();
            let objects = unsafe { &*Runtime::objects_ptr(target) };
            let disposition = InvocationAuthority::new(
                unsafe { &mut *Runtime::invocations_ptr(target) },
                unsafe { &mut *Runtime::waits_ptr(target) },
            ).bulk_terminal_disposition(invocation).unwrap();
            assert_eq!(validate_formal_active_provider_received_invocation(life, objects, ledger, 1,
                generation, endpoint, route, envelope, context, disposition), expected,
                "actual provider gate: ready={ready}, caller={caller_index}, profile=3");
            assert_eq!(snapshot(), before);
            if expected.is_ok() {
                // Negative-only profile drift of the original received envelope. The stored
                // InvocationRequest remains key3; these are not separate InvokeStart requests.
                for key in [1, 2, 4] {
                    let mut wrong_profile = envelope;
                    wrong_profile.inline_words[1] = key;
                    assert_eq!(validate_formal_active_provider_received_invocation(life, objects, ledger, 1,
                        generation, endpoint, route, wrong_profile, context, disposition), Err(KernelStatus::OperationDenied),
                        "received profile drift {key}");
                    assert_eq!(snapshot(), before);
                }
                // Corrupt only the received role; the actual sealed lifecycle identity remains
                // canonical. Change both copies so the origin/current equality check alone cannot win.
                let mut wrong_role = envelope;
                wrong_role.origin.subject_role += 1;
                wrong_role.current_sender.subject_role += 1;
                assert_eq!(validate_formal_active_provider_received_invocation(life, objects, ledger, 1,
                    generation, endpoint, route, wrong_role, context, disposition), Err(KernelStatus::StalePermit));
                assert_eq!(snapshot(), before);
            }
        }
    }
}

#[test]
fn canonical_nine_root_source_caller_authenticates_real_post_ready_invocation() {
    let (mut owner, starts) = nine_ready();
    let target = owner.as_mut() as *mut Runtime;
    let selected = [starts[0], starts[1], starts[7]];
    let (id, _, creation, calls) = unsafe { sealed_nine(target, starts) };
    let live = request(creation);
    let before = unsafe { state(target, selected, id) };
    let (reply, _, _) = unsafe { received(target, starts, live, 7) };
    assert_ne!(unsafe { state(target, selected, id) }, before, "real IPC changes actual live tables");
    let active = unsafe { &*Runtime::boot_generation_ptr(target) }.retained_mm_memory_control_fact().unwrap();
    let identity = unsafe { &*Runtime::lifecycle_ptr(target) }.sealed_caller(starts[1].process).unwrap();
    let request = MemoryControlSourceRequest { action: Action::Seal, reply,
        virtual_operation: creation.virtual_reservation.operation_id, residency_operation: creation.residency.operation_id,
        object: creation.residency.object, mapping_id: creation.residency.mapping.id,
        source_identity: id.identity(), buffer: RawHandle::INVALID };
    request.validate().unwrap();
    let before = unsafe { state(target, selected, id) };
    let count = calls();
    let (keeper, actual, binding, window) = unsafe { Runtime::authenticate_source_invocation(
        target, active, identity, request, Deadline::new(1004, 9)) }.unwrap();
    assert_eq!(keeper, creation.keeper);
    assert_eq!(actual, live);
    assert_eq!(binding, None);
    assert_eq!(window, None);
    assert_eq!(unsafe { state(target, selected, id) }, before);
    assert_eq!(calls(), count);
}

unsafe fn sealed_nine(target: *mut Runtime, starts: [StartFact; 9]) ->
    (SourceId, RawHandle, SourceCreation, impl Fn() -> usize)
{
    let ceiling = (&*Runtime::lifecycle_ptr(target)).process_handle_table(starts[1].process).unwrap()
        .resolve(shared::system_boot::mm_memory_control_handle(), HandleType::MemoryControl,
            security::Rights::NONE).unwrap().grant;
    // Same Source publication formula as the production Seal path, with the actual MMControl
    // deadline. Content/birth/HS cache transport are the original finite Source owner fixtures.
    sealed_with_deadline(target, [starts[0], starts[1], starts[7]], ceiling.bounds.deadline)
}

fn control_request(reply: RawHandle, id: SourceId, creation: SourceCreation) -> MemoryControlSourceRequest {
    let value = MemoryControlSourceRequest { action: Action::Seal, reply,
        virtual_operation: creation.virtual_reservation.operation_id,
        residency_operation: creation.residency.operation_id, object: creation.residency.object,
        mapping_id: creation.residency.mapping.id, source_identity: id.identity(), buffer: RawHandle::INVALID };
    value.validate().unwrap();
    value
}

unsafe fn authenticate(target: *mut Runtime, mm: StartFact, request: MemoryControlSourceRequest, now: Deadline)
    -> Result<PackageKeeper, KernelStatus>
{
    let active = current_control(target, mm);
    let identity = (&*Runtime::lifecycle_ptr(target)).sealed_caller(active.start().process).unwrap();
    Runtime::authenticate_source_invocation(target, active, identity, request, now).map(|r| r.0)
}

unsafe fn current_control(target: *mut Runtime, start: StartFact) -> crate::memory_control::ActiveMemoryControlFact {
    let ledger = &*Runtime::boot_generation_ptr(target);
    // Actual MM owner from the retained original Start fact; caller-fact corruption below
    // must not be masked by the ledger's separate whole-generation health observation gate.
    let life = &*Runtime::lifecycle_ptr(target);
    assert_eq!(life.start_fact(start.process).unwrap(), start);
    let object = life.process_handle_table(start.process).unwrap().resolve(
        shared::system_boot::mm_memory_control_handle(), HandleType::MemoryControl,
        security::Rights::NONE).unwrap().object;
    let mm = (&*Runtime::memory_control_ptr(target)).active_fact(object, start).unwrap();
    if let Ok(retained) = ledger.retained_mm_memory_control_fact() { assert_eq!(mm, retained); }
    mm
}

unsafe fn caller_state(target: *mut Runtime, starts: [StartFact; 9], id: SourceId,
    invocation: ObjectRef, reply: RawHandle) -> impl PartialEq + core::fmt::Debug
{
    let life = &*Runtime::lifecycle_ptr(target);
    let tables = starts.map(|s| life.process_handle_table(s.process).unwrap().snapshot_id());
    let cap = life.process_handle_table(starts[1].process).unwrap()
        .resolve(reply, HandleType::Reply, security::Rights::NONE).copied();
    let binding = cap.and_then(|c| (&*Runtime::replies_ptr(target)).binding_for_use(c.object, starts[1].process));
    let ipc = {
        let authority = InvocationAuthority::new(&mut *Runtime::invocations_ptr(target), &mut *Runtime::waits_ptr(target));
        (authority.is_pending(invocation), authority.request(invocation), authority.reply_binding(invocation),
            authority.call_context(invocation), authority.audit_binding(invocation), authority.audit_occupancy(),
            authority.reference_count(invocation), authority.result(invocation))
    };
    let ledger = &*Runtime::boot_generation_ptr(target);
    let control = &*Runtime::memory_control_ptr(target);
    let objects = &*Runtime::objects_ptr(target);
    let active = current_control(target, starts[1]);
    let source = (ledger.health().unwrap(), control.active_fact(active.object(), starts[1]).unwrap(),
        control.pending_source_for_test(), control.source_creation_for_test(active,
            PackageKeeper { process: starts[7].process, lifecycle_epoch: starts[7].lifecycle_epoch },
            WorkspaceResourceIdentity::new(1, 1).unwrap(), content()),
        objects.source_creation(id).unwrap(), objects.source_observation(id).unwrap(),
        objects.source_factory_state(id).unwrap(), objects.source_business_pending(id).unwrap());
    (tables, source, binding, ipc)
}

#[test]
fn canonical_nine_root_source_caller_rejects_identity_reply_clock_and_operation_drift() {
    let (mut owner, starts) = nine_ready();
    let target = owner.as_mut() as *mut Runtime;
    let (id, _, creation, calls) = unsafe { sealed_nine(target, starts) };
    let (reply, invocation, _) = unsafe { received(target, starts, request(creation), 7) };
    let good = control_request(reply, id, creation);
    let now = Deadline::new(1004, 9);
    let active = unsafe { &*Runtime::boot_generation_ptr(target) }.retained_mm_memory_control_fact().unwrap();
    let provider = unsafe { &*Runtime::lifecycle_ptr(target) }.sealed_caller(starts[1].process).unwrap();
    for case in 0..10 {
        assert_eq!(unsafe { authenticate(target, starts[1], good, now) }, Ok(creation.keeper));
        let mut req = good;
        let mut identity = provider;
        let mut at = now;
        let expected = match case {
            0 => { req.reply = RawHandle::INVALID; KernelStatus::InvalidHandle }
            1 => { let parts = reply.decode().unwrap(); req.reply = RawHandle::new(parts.slot, parts.generation + 1, parts.kind).unwrap(); KernelStatus::StaleHandle }
            2 => { req.residency_operation += 1; KernelStatus::StalePermit }
            3 => { req.action = Action::Query; KernelStatus::StalePermit }
            4 => { req.action = Action::Acknowledge; KernelStatus::InvalidDescriptor }
            5 => { at.ticks = 1800; KernelStatus::DeadlineExceeded }
            6 => { at.clock_epoch += 1; KernelStatus::ClockEpochMismatch }
            7 => { identity = unsafe { &*Runtime::lifecycle_ptr(target) }.sealed_caller(starts[0].process).unwrap(); KernelStatus::StalePermit }
            8 => { identity.process.generation += 1; KernelStatus::StalePermit }
            9 => { identity.package_instance = starts[7].context.package_instance; KernelStatus::StalePermit }
            _ => unreachable!(),
        };
        let before = unsafe { caller_state(target, starts, id, invocation, reply) };
        let count = calls();
        assert_eq!(unsafe { Runtime::authenticate_source_invocation(target, active, identity, req, at) }.map(|r|r.0),
            Err(expected), "caller composite boundary {case}");
        assert_eq!(unsafe { caller_state(target, starts, id, invocation, reply) }, before);
        assert_eq!(calls(), count);
    }
    // This original boot-publication boundary is distinct from lifecycle Ready projection.
    let (_, receipt) = unsafe { &*Runtime::boot_generation_ptr(target) }
        .active_started_root_runtime_facts(starts[7]).unwrap();
    assert_eq!(unsafe { &*Runtime::lifecycle_ptr(target) }.process_handle_table(starts[7].process).unwrap()
        .validate_boot_publication(receipt.start_permit(), receipt.initial_handle_table()), Err(KernelStatus::StalePermit));
    assert_eq!(unsafe { authenticate(target, starts[1], good, now) }, Ok(creation.keeper));
}

#[test]
fn canonical_nine_root_source_caller_rejects_retained_entry_root_generation_and_epoch_faults() {
    for case in 0..4 {
        let (mut owner, starts) = nine_ready();
        let target = owner.as_mut() as *mut Runtime;
        let (id, _, creation, calls) = unsafe { sealed_nine(target, starts) };
        let (reply, invocation, _) = unsafe { received(target, starts, request(creation), 7) };
        let req = control_request(reply, id, creation);
        assert_eq!(unsafe { authenticate(target, starts[1], req, Deadline::new(1004, 9)) }, Ok(creation.keeper));
        crate::boot_generation_ledger::runtime_gate_tests::inject_source_caller_fault(
            unsafe { &mut *Runtime::boot_generation_ptr(target) }, case);
        let before = unsafe { caller_state(target, starts, id, invocation, reply) };
        let count = calls();
        assert_eq!(unsafe { authenticate(target, starts[1], req, Deadline::new(1004, 9)) },
            Err(KernelStatus::StalePermit), "retained original caller fact corruption {case}");
        assert_eq!(unsafe { caller_state(target, starts, id, invocation, reply) }, before);
        assert_eq!(calls(), count);
    }
}

unsafe fn replace_reply_grant(target: *mut Runtime, starts: [StartFact; 9], raw: RawHandle,
    grant: GrantCeiling) -> RawHandle
{
    let table = (&mut *Runtime::lifecycle_ptr(target)).live_handles(starts[1].process).unwrap();
    let cap = *table.resolve(raw, HandleType::Reply, security::Rights::NONE).unwrap();
    let mut ipc = IpcAuthority::new(&mut *Runtime::endpoints_ptr(target), &mut *Runtime::invocations_ptr(target),
        &mut *Runtime::replies_ptr(target), &mut *Runtime::waits_ptr(target));
    // Negative-only faulty capability fixture: retain the original Reply, then replace its
    // local handle. It never creates a Reply, Invocation, policy, keeper or boot authority.
    ipc.retain(cap.object).unwrap();
    table.close(raw, &mut ipc).unwrap();
    table.issue(cap.object, grant).unwrap()
}

#[test]
fn canonical_nine_root_source_caller_rejects_faulty_reply_grants_without_effects() {
    let (mut owner, starts) = nine_ready();
    let target = owner.as_mut() as *mut Runtime;
    let (id, _, creation, calls) = unsafe { sealed_nine(target, starts) };
    let (mut reply, invocation, _) = unsafe { received(target, starts, request(creation), 7) };
    let original = unsafe { &*Runtime::lifecycle_ptr(target) }.process_handle_table(starts[1].process).unwrap()
        .resolve(reply, HandleType::Reply, security::Rights::NONE).unwrap().grant;
    for case in 0..6 {
        assert_eq!(unsafe { authenticate(target, starts[1], control_request(reply, id, creation), Deadline::new(1004, 9)) }, Ok(creation.keeper));
        let old = reply;
        let mut faulty = original;
        let expected = match case {
            0 => { faulty.bounds.rights = security::Rights::NONE; KernelStatus::OperationDenied }
            1 => { faulty.bounds.operation_budget_ceiling = 0; KernelStatus::OperationDenied }
            2 => { faulty.bounds.deadline.ticks = 1003; KernelStatus::DeadlineExceeded }
            3 => { faulty.bounds.deadline.clock_epoch += 1; KernelStatus::ClockEpochMismatch }
            4 => { faulty.revocation.epoch += 1; KernelStatus::OperationDenied }
            5 => { faulty.revocation.authority += 1; KernelStatus::OperationDenied }
            _ => unreachable!(),
        };
        reply = unsafe { replace_reply_grant(target, starts, reply, faulty) };
        let before = unsafe { caller_state(target, starts, id, invocation, reply) };
        let count = calls();
        assert_eq!(unsafe { authenticate(target, starts[1], control_request(reply, id, creation), Deadline::new(1004, 9)) }, Err(expected));
        assert_eq!(unsafe { caller_state(target, starts, id, invocation, reply) }, before);
        assert_eq!(calls(), count);
        reply = unsafe { replace_reply_grant(target, starts, reply, original) };
        assert_eq!(unsafe { authenticate(target, starts[1], control_request(reply, id, creation), Deadline::new(1004, 9)) }, Ok(creation.keeper));
        assert_eq!(unsafe { authenticate(target, starts[1], control_request(old, id, creation), Deadline::new(1004, 9)) }, Err(KernelStatus::StaleHandle));
    }
}

#[test]
fn canonical_nine_root_source_caller_rejects_wrong_received_root_keeper_and_terminal_invocation() {
    let (mut owner, starts) = nine_ready();
    let target = owner.as_mut() as *mut Runtime;
    let (id, _, creation, calls) = unsafe { sealed_nine(target, starts) };
    let live = request(creation);
    let (reply, invocation, caller_handle) = unsafe { received(target, starts, live, 7) };
    let req = control_request(reply, id, creation);
    let now = Deadline::new(1004, 9);
    assert_eq!(unsafe { authenticate(target, starts[1], req, now) }, Ok(creation.keeper));
    assert!(unsafe { Runtime::validate_source_result(target, starts[1].process, starts[7], live, now) }.is_ok());
    let before = unsafe { caller_state(target, starts, id, invocation, reply) };
    let count = calls();
    assert_eq!(unsafe { Runtime::validate_source_result(target, starts[1].process, starts[8], live, now) }, Err(KernelStatus::StalePermit));
    assert_eq!(unsafe { caller_state(target, starts, id, invocation, reply) }, before);
    assert_eq!(calls(), count);
    // Actual second root's materialized MM client and original IPC policy. The Source caller
    // composite must reject this non-Package root; this is no claim that formal wire admits it.
    let (wrong_reply, wrong_invocation, _) = unsafe { received(target, starts, live, 8) };
    let before = unsafe { caller_state(target, starts, id, wrong_invocation, wrong_reply) };
    assert_eq!(unsafe { authenticate(target, starts[1], control_request(wrong_reply, id, creation), now) }, Err(KernelStatus::StalePermit));
    assert_eq!(unsafe { caller_state(target, starts, id, wrong_invocation, wrong_reply) }, before);
    assert_eq!(calls(), count);
    assert_eq!(unsafe { authenticate(target, starts[1], req, now) }, Ok(creation.keeper));
    unsafe {
        let life = &mut *Runtime::lifecycle_ptr(target);
        let (caller, provider) = life.live_tables_mut(starts[7].process, starts[1].process).unwrap();
        let mut ipc = IpcAuthority::new(&mut *Runtime::endpoints_ptr(target), &mut *Runtime::invocations_ptr(target),
            &mut *Runtime::replies_ptr(target), &mut *Runtime::waits_ptr(target));
        ipc.cancel(caller, provider, &mut *Runtime::objects_ptr(target), caller_handle, now).unwrap();
    }
    let before = unsafe { caller_state(target, starts, id, invocation, reply) };
    assert_eq!(unsafe { authenticate(target, starts[1], req, now) }, Err(KernelStatus::AlreadyCompleted));
    assert_eq!(unsafe { caller_state(target, starts, id, invocation, reply) }, before);
    assert_eq!(calls(), count);
}

#[test]
fn canonical_nine_root_source_result_rejects_current_source_grant_drift() {
    let (mut owner, starts) = nine_ready();
    let target = owner.as_mut() as *mut Runtime;
    let (id, mut handle, creation, calls) = unsafe { sealed_nine(target, starts) };
    let live = request(creation);
    let (reply, invocation, _) = unsafe { received(target, starts, live, 7) };
    let req = control_request(reply, id, creation);
    let now = Deadline::new(1004, 9);
    let original = unsafe { &*Runtime::lifecycle_ptr(target) }.process_handle_table(starts[1].process).unwrap()
        .resolve(handle, HandleType::Source, security::Rights::NONE).unwrap().grant;
    for case in 0..5 {
        assert_eq!(unsafe { authenticate(target, starts[1], req, now) }, Ok(creation.keeper));
        assert!(unsafe { Runtime::validate_source_result(target, starts[1].process, starts[7], live, now) }.is_ok());
        let mut grant = original;
        let expected = match case {
            0 => { grant.bounds.rights = security::Rights::NONE; KernelStatus::OperationDenied }
            1 => { grant.bounds.operation_budget_ceiling = 0; KernelStatus::OperationDenied }
            2 => { grant.revocation.epoch += 1; KernelStatus::OperationDenied }
            3 => { grant.bounds.deadline.ticks = 1003; KernelStatus::DeadlineExceeded }
            4 => { grant.bounds.deadline.clock_epoch += 1; KernelStatus::ClockEpochMismatch }
            _ => unreachable!(),
        };
        unsafe {
            let table = (&mut *Runtime::lifecycle_ptr(target)).live_handles(starts[1].process).unwrap();
            let objects = &mut *Runtime::objects_ptr(target);
            // Fault injection replaces the sole original local reference, preserving object
            // generation/keeper/cache. Rights/deadline/budget are not minted for a legal caller.
            objects.retain(id.object()).unwrap();
            table.close(handle, objects).unwrap();
            handle = table.issue(id.object(), grant).unwrap();
        }
        let before = unsafe { caller_state(target, starts, id, invocation, reply) };
        let count = calls();
        assert_eq!(unsafe { Runtime::validate_source_result(target, starts[1].process, starts[7], live, now) }, Err(expected));
        assert_eq!(unsafe { caller_state(target, starts, id, invocation, reply) }, before);
        assert_eq!(calls(), count);
        unsafe {
            let table = (&mut *Runtime::lifecycle_ptr(target)).live_handles(starts[1].process).unwrap();
            let objects = &mut *Runtime::objects_ptr(target);
            objects.retain(id.object()).unwrap();
            table.close(handle, objects).unwrap();
            handle = table.issue(id.object(), original).unwrap();
        }
        assert!(unsafe { Runtime::validate_source_result(target, starts[1].process, starts[7], live, now) }.is_ok());
    }
}

#[test]
fn canonical_m1_system_ordinary_creator_gate_uses_actual_approved_assembler_local_index() {
    let (mut owner, starts) = nine_ready();
    let target = owner.as_mut() as *mut Runtime;
    let ledger = unsafe { &*Runtime::boot_generation_ptr(target) };
    let lifecycle = unsafe { &*Runtime::lifecycle_ptr(target) };
    let control = unsafe { &*Runtime::memory_control_ptr(target) };
    let active = ledger.retained_mm_memory_control_fact().unwrap();
    assert!(ledger
        .runtime_local_source_identity()
        .unwrap()
        .unwrap()
        .is_system());
    let spaces = lifecycle.address_space_free_pool_pages();
    let tables = starts.map(|start| {
        lifecycle
            .process_handle_table(start.process)
            .unwrap()
            .snapshot_id()
    });
    assert_eq!(
        Runtime::ordinary_creator_assembler_root(ledger, active, starts[8]),
        Ok(8)
    );
    assert_ne!(8, shared::system_boot::ASSEMBLER_ROOT_INDEX);
    for start in &starts[..8] {
        assert_eq!(
            Runtime::ordinary_creator_assembler_root(ledger, active, *start),
            Err(KernelStatus::OperationDenied)
        );
    }
    let mut stale = starts[8];
    stale.lifecycle_epoch = crate::lifecycle::LifecycleEpoch::new(stale.lifecycle_epoch.raw() + 1).unwrap();
    assert!(Runtime::ordinary_creator_assembler_root(ledger, active, stale).is_err());
    assert_eq!(lifecycle.address_space_free_pool_pages(), spaces);
    assert_eq!(
        starts.map(|start| lifecycle
            .process_handle_table(start.process)
            .unwrap()
            .snapshot_id()),
        tables
    );
    assert_eq!(control.active_fact(active.object(), starts[1]), Ok(active));
}

// Actual manifest-bound Host phase auth slice; separate from continuous Native/Guest execution.
// Reuses the original authenticated M1 Source/Ready harness. Header IDs and payload are
// primitive parser test inputs; Source birth and bulk mapping/resident transport are finite
// Host seams. This test does not claim full MM checker or Guest/provider admission.

fn ordinary_startup_fixture(bytes: usize) -> Vec<u8> {
    let contract = shared::system_boot::MM_ENTRY_CONTRACT_ID;
    let args: Vec<std::string::String> = match bytes {
        128 => Vec::new(),
        8192 => vec!["a".repeat(4096), "b".repeat(3952)],
        65_536 => {
            let full = "a".repeat(4096);
            let tail = "b".repeat(3840);
            (0..15).map(|_| full.clone()).chain(core::iter::once(tail)).collect()
        }
        _ => panic!("unsupported canonical fixture size"),
    };
    let refs: Vec<&str> = args.iter().map(|argument| argument.as_str()).collect();
    let mut output = vec![0; bytes];
    let written = shared::startup_abi::encode_no_environment_arguments(contract, &refs, &mut output).unwrap();
    assert_eq!(written, bytes);
    output
}
fn ordinary_independent_object_hash(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    *hasher.finalize().as_bytes()
}
unsafe fn ordinary_received_frame(
    target: *mut Runtime, starts: [StartFact; 9], phase: shared::memory_service::MmOrdinaryPhase,
    fault: u8,
) -> (shared::memory_control_ordinary::MemoryControlOrdinaryRequest, ObjectRef) {
    ordinary_received_frame_with_options(target, starts, phase, fault, 128, None)
}
unsafe fn ordinary_received_frame_with_options(
    target: *mut Runtime, starts: [StartFact; 9], phase: shared::memory_service::MmOrdinaryPhase,
    fault: u8, startup_length: usize, chunk_range: Option<(u64, u64)>,
) -> (shared::memory_control_ordinary::MemoryControlOrdinaryRequest, ObjectRef) {
    use shared::memory_service::{MmOrdinaryHeader, MmOrdinaryRequest, MmSystemMemoryRequestId, MM_ORDINARY_HEADER_BYTES};
    use shared::kernel_abi::{AbsoluteDeadline, BulkBufferProfileKey, SystemLaunchNarrowDescriptor, VirtualLayoutReservationId};
    use crate::lifecycle::{MappingPopulation, PageShareMode};
    let life=&mut *Runtime::lifecycle_ptr(target);
    let ledger=&*Runtime::boot_generation_ptr(target);
    let active=ledger.retained_mm_memory_control_fact().unwrap();
    let assembler=starts[8]; let mm=starts[1];
    let issuer=life.process_handle_table(assembler.process).unwrap().resolve(
        shared::system_boot::m1_system_assembler_launch_issuer_handle(), HandleType::LaunchAuthority,
        security::Rights::NONE).unwrap().object;
    let outer=AbsoluteDeadline::new(1800,9);
    let child=life.derive_system_launch_authority_for_process(assembler.process,issuer,
        SystemLaunchNarrowDescriptor{assembly_revision:201,package_instance:301,deadline:outer,draft_ceiling:1,staged_ceiling:1},
        Deadline::new(1002,9)).unwrap();
    let mut target_bytes=[0;shared::native_action::TARGET_BYTES];
    shared::native_action::NativeTargetReference{assembly_object_id:[0x31;32],
        action:shared::native_action::NativeActionReference{source_object_id:[0x32;32],
            realm:if fault==1{shared::native_action::DeploymentRealm::User(7)}else{shared::native_action::DeploymentRealm::System},
            name:"launch"}}.encode_into(&mut target_bytes).unwrap();
    let startup=ordinary_startup_fixture(startup_length);
    let mut header=MmOrdinaryHeader{caller_local_la:child,assembly_revision:201,package_instance:301,
        outer_end:outer,catalog_bytes:16,record_bytes:16,source_bytes:16,package_bytes:16,
        startup_bytes:startup.len() as u64,target:target_bytes,
        startup_digest:ordinary_independent_object_hash(&startup)};
    if fault==2{header.assembly_revision+=1;}
    let mut bytes=header.encode().unwrap();
    if fault==3{bytes[0]=3;}
    if fault==4{bytes[0]=1;}
    if fault==5{bytes[80..88].copy_from_slice(&127u64.to_le_bytes());}
    if fault==6{bytes[80..88].copy_from_slice(&65_537u64.to_le_bytes());}
    let endpoint_handle=shared::system_boot::m1_mm_client_contract(true)[8].endpoint.unwrap();
    let endpoint=life.process_handle_table(assembler.process).unwrap().resolve(endpoint_handle,
        HandleType::Endpoint,crate::endpoint::ENDPOINT_INVOKE).unwrap().object;
    let endpoints=&mut *Runtime::endpoints_ptr(target);
    let waits=&mut *Runtime::waits_ptr(target);
    let route=EndpointAuthority::new(endpoints,waits).route(endpoint).unwrap();
    let identities=FormalOrdinaryInvokeIdentities{caller:life.sealed_caller(assembler.process).unwrap(),provider:life.sealed_caller(mm.process).unwrap()};
    let objects=&mut *Runtime::objects_ptr(target);
    let (caller,provider)=life.live_tables_mut(assembler.process,mm.process).unwrap();
    let object=objects.mint_buffer(&bytes).unwrap();
    let control=caller.issue(object,GrantCeiling::new(GrantBounds::new(crate::capability::BUFFER_READ,
        Deadline::new(1800,9),0,0),objects.current_revocation(object).unwrap())).unwrap();
    let mut bulk_object=None;
    let input=if phase.is_chunk(){
        let mut mapping=crate::lifecycle::testutil::fixture_layout(crate::lifecycle::LaunchOperationId::new(70).unwrap(),
            crate::lifecycle::AssemblyRevision::new(80).unwrap()).mappings[2].unwrap();
        mapping.size=shared::system_boot::ASSEMBLER_ORDINARY_PAGE_COUNT as u64*shared::boot_root::ROOT_PAGE_BYTES;
        mapping.binding.workspace=assembler.context.workspace.workspace;
        mapping.charge_owner.workspace=assembler.context.workspace.workspace;
        let mut receiver=mapping;receiver.id=crate::lifecycle::MappingId::new(0x900).unwrap();receiver.generation=3;
        receiver.base=0x5000_0000;receiver.write=false;receiver.alignment=crate::vm::PAGE_SIZE;
        receiver.guard_low_size=0;receiver.guard_high_size=0;receiver.population=MappingPopulation::CustodyLatent;
        let reservation=VirtualLayoutReservationId::new(0,1).unwrap();
        let binding=crate::buffer::BulkBufferBinding::from_mm_authority(active.generation(),19,
            BulkBufferProfileKey::new(3).unwrap(),Deadline::new(1800,9),assembler.process,assembler.address_space,
            mapping,0,mapping.size,endpoint,route.endpoint_epoch,route.publication,mm.process,mm.address_space,
            reservation,receiver,PageShareMode::ReadBorrowed).unwrap();
        let prepared=objects.reserve_bulk_buffer(reservation).unwrap();let object=objects.commit_bulk_buffer(prepared,binding);
        bulk_object=Some(object);
        Some(caller.issue(object,GrantCeiling::new(GrantBounds::new(crate::capability::BUFFER_READ,
            Deadline::new(1800,9),1,0),objects.current_revocation(object).unwrap())).unwrap())
    }else{None};
    let source=if phase==shared::memory_service::MmOrdinaryPhase::SourceMove {
        // Sole original Source publication into the fixture assembler's table. No cloned
        // capability/reference or fake received observation establishes its custody.
        let keeper=PackageKeeper{process:starts[7].process,lifecycle_epoch:starts[7].lifecycle_epoch};
        let workspace=WorkspaceResourceIdentity::new(1,1).unwrap();
        let creation=(&*Runtime::memory_control_ptr(target)).source_creation_for_test(active,keeper,workspace,content());
        let token=caller.reserve_source_handle(creation.producer).unwrap();
        let id=objects.begin_source(creation,token).map_err(|(status,_)|status).unwrap();
        let resident=(&mut *Runtime::resident_ptr(target)).authority_mut().unwrap();
        let(mut gateway,_)=crate::objects::source_death_fixture_gateway(active.generation(),workspace);
        objects.drive_source_cache(id,SourceGatewayAction::Provision,resident,&mut gateway).unwrap();
        objects.drive_source_cache(id,SourceGatewayAction::Write{page_index:0,bytes:&[0x7a]},resident,&mut gateway).unwrap();
        Some(objects.seal_source_into(id,caller,GrantCeiling::new(GrantBounds::new(
            security::Rights::from_bits(shared::sealed_object::SOURCE_RIGHT_READ),Deadline::new(1800,9),1,0),id.revocation()),
            resident,&mut gateway).unwrap())
    }else{None};
    let (offset,length)=chunk_range.unwrap_or_else(|| match phase{
        shared::memory_service::MmOrdinaryPhase::Header=>(0,MM_ORDINARY_HEADER_BYTES as u64),
        shared::memory_service::MmOrdinaryPhase::Finalize|shared::memory_service::MmOrdinaryPhase::SourceMove=>(0,0),
        _=>(3,4),
    });
    let frame=MmOrdinaryRequest::Begin{request:MmSystemMemoryRequestId::new(71).unwrap(),launch:81,phase,offset,length,control,input,source};
    let(wire,len)=frame.encode_descriptor(outer,None).unwrap();
    let object=objects.mint_buffer(&wire[..len]).unwrap();
    let descriptor=caller.issue(object,GrantCeiling::new(GrantBounds::new(crate::capability::BUFFER_READ,
        Deadline::new(1800,9),0,0),objects.current_revocation(object).unwrap())).unwrap();
    let live=InvocationRequest{expected_interface_revision:shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        operation:frame.operation(),inline_count:2,inline:frame.inline_words(),descriptor_word_count:0,
        descriptor_words:[0;shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],attachment_count:frame.attachment_count()};
    let request=InvokeStartRequest{caller:assembler.process,endpoint:endpoint_handle,request:live,descriptor,
        deadline:Deadline::new(1800,9),invocation_revocation:RevocationStamp::new(40,1)};
    let mut ipc=IpcAuthority::new(endpoints,&mut *Runtime::invocations_ptr(target),&mut *Runtime::replies_ptr(target),waits);
    let started=if let Some(object)=bulk_object {
        let mut prepared=core::mem::MaybeUninit::uninit();
        ipc.prepare_invoke_start_bulk_into(caller,&mut crate::ipc_core::InvocationPeerTable::Distinct(provider),
            objects,ledger,&identities,request,Deadline::new(1002,9),&mut None,prepared.as_mut_ptr()).unwrap();
        let mut prepared=prepared.assume_init();let invocation=prepared.caller_ref().invocation();
        let custody=objects.prepare_bulk_buffer_custody(object,assembler.process,assembler.address_space,invocation,endpoint,
            route.endpoint_epoch,route.publication,mm.process,mm.address_space,crate::invocation::BulkTerminalDisposition::ReturnOnAnyTerminal,
            Deadline::new(1800,9),Deadline::new(1002,9)).unwrap();
        objects.preflight_bulk_buffer_publication(&custody,Deadline::new(1002,9)).unwrap();
        let receipt=crate::buffer::BulkBufferMappingPublicationReceipt::from_lifecycle_mapping_closure(&custody,
            shared::system_boot::ASSEMBLER_ORDINARY_PAGE_COUNT,[0x6b;32]);
        objects.commit_bulk_buffer_publication(custody,receipt);
        let mut output=core::mem::MaybeUninit::uninit();
        ipc.commit_prepared_bulk_invoke_start_in_place(caller,&mut crate::ipc_core::InvocationPeerTable::Distinct(provider),
            &mut prepared,output.as_mut_ptr());output.assume_init()
    }else{
        // Match the actual formal NoBulk split seam for Header, SourceMove and Finalize.
        // The legacy generic InvokeStart would bypass its pre-publication shape checks.
        let mut prepared=core::mem::MaybeUninit::uninit();
        ipc.prepare_invoke_start_into(caller,&mut crate::ipc_core::InvocationPeerTable::Distinct(provider),
            objects,ledger,&identities,request,Deadline::new(1002,9),&mut None,prepared.as_mut_ptr()).unwrap();
        let mut prepared=prepared.assume_init();
        ipc.revalidate_prepared_invoke_start(caller,&crate::ipc_core::InvocationPeerTable::Distinct(provider),
            &prepared).unwrap();
        let mut output=core::mem::MaybeUninit::uninit();
        ipc.commit_prepared_invoke_start_in_place(caller,&mut crate::ipc_core::InvocationPeerTable::Distinct(provider),
            &mut prepared,output.as_mut_ptr());output.assume_init()
    };
    let invocation=caller.resolve(started.invocation,HandleType::Invocation,security::Rights::NONE).unwrap().object;
    let prepared=ipc.prepare_bounded_receive::<_,MAX_HANDLES_PER_PROCESS,4,6>(provider,objects,
        shared::system_boot::mm_system_memory_endpoint_handle(),mm.process,Deadline::new(1003,9),RevocationStamp::new(41,1)).unwrap();
    let ReceiveResult::Delivered{reply,call,..}=ipc.commit_bounded_receive(provider,objects,prepared)
        else{panic!("actual canonical M1 ordinary delivered Reply");};
    assert_eq!(call,started.call);
    (shared::memory_control_ordinary::MemoryControlOrdinaryRequest{
        action:shared::memory_control_ordinary::MemoryControlOrdinaryAction::Validate,reply,creator_key:0,launch:81,
        caller_local_la:child,assembly_revision:201,package_instance:301},invocation)
}

#[test]
fn canonical_m1_seven_ordinary_phases_authenticate_original_reply_and_current_child_la() {
    use shared::memory_control_ordinary::MemoryControlOrdinaryAction as O;
    for raw in 1..=8 {
        let(mut owner,starts)=nine_ready();let target=owner.as_mut() as *mut Runtime;
        let phase=shared::memory_service::MmOrdinaryPhase::from_raw(raw).unwrap();
        let(request,_)=unsafe{ordinary_received_frame(target,starts,phase,0)};
        let ledger=unsafe{&*Runtime::boot_generation_ptr(target)};
        let active=ledger.retained_mm_memory_control_fact().unwrap();
        let life=unsafe{&*Runtime::lifecycle_ptr(target)};
        let identity=life.sealed_caller(starts[1].process).unwrap();
        let pool=life.address_space_free_pool_pages();
        let tables=starts.map(|start|life.process_handle_table(start.process).unwrap().snapshot_id());
        assert_eq!(unsafe{Runtime::authenticate_ordinary_creator_invocation(target,active,identity,request,Deadline::new(1004,9))},Ok(starts[8]));
        let begin=shared::memory_control_ordinary::MemoryControlOrdinaryRequest{action:O::Begin,creator_key:1,..request};
        let result=unsafe{Runtime::authenticate_ordinary_creator_invocation(target,active,identity,begin,Deadline::new(1004,9))};
        if raw==7{assert_eq!(result,Ok(starts[8]));}else{assert_eq!(result,Err(KernelStatus::InvalidDescriptor));}
        assert_eq!(life.address_space_free_pool_pages(),pool);
        assert_eq!(starts.map(|start|life.process_handle_table(start.process).unwrap().snapshot_id()),tables);
    }
    // StartupChunk uses the same original live bulk-owner binding as the other chunk phases.
    // Target offsets may exceed the two-page provider window: each copied chunk starts at
    // window byte zero. Both input lengths still enforce their own final-byte boundary.
    for (length, range, accepted) in [(8_192, (8_191, 1), true), (8_192, (8_191, 2), false),
        (65_536, (65_535, 1), true), (65_536, (65_535, 2), false)] {
        let (mut owner, starts) = nine_ready();
        let target = owner.as_mut() as *mut Runtime;
        let (request, _) = unsafe { ordinary_received_frame_with_options(
            target, starts, shared::memory_service::MmOrdinaryPhase::StartupChunk, 0, length, Some(range))
        };
        let ledger = unsafe { &*Runtime::boot_generation_ptr(target) };
        let active = ledger.retained_mm_memory_control_fact().unwrap();
        let life = unsafe { &*Runtime::lifecycle_ptr(target) };
        let identity = life.sealed_caller(starts[1].process).unwrap();
        let result = unsafe { Runtime::authenticate_ordinary_creator_invocation(
            target, active, identity, request, Deadline::new(1004, 9))
        };
        if accepted {
            assert_eq!(result, Ok(starts[8]));
        } else {
            assert_eq!(result, Err(KernelStatus::InvalidDescriptor));
        }
    }
    // Header metadata accepts the full protocol maximum even though the current real bulk
    // mapping is only two pages; chunk bounds above are separately tested at that owner limit.
    let (mut owner, starts) = nine_ready();
    let target = owner.as_mut() as *mut Runtime;
    let (request, _) = unsafe { ordinary_received_frame_with_options(
        target, starts, shared::memory_service::MmOrdinaryPhase::Header, 0, 65_536, None)
    };
    let ledger = unsafe { &*Runtime::boot_generation_ptr(target) };
    let active = ledger.retained_mm_memory_control_fact().unwrap();
    let life = unsafe { &*Runtime::lifecycle_ptr(target) };
    let identity = life.sealed_caller(starts[1].process).unwrap();
    assert_eq!(unsafe { Runtime::authenticate_ordinary_creator_invocation(
        target, active, identity, request, Deadline::new(1004, 9))
    }, Ok(starts[8]));
}

#[test]
fn canonical_m1_ordinary_auth_rejects_non_system_target_scope_header_and_wrong_current_owner() {
    // Expected statuses are audited against the original rejection sites below. They
    // remain pending runtime assertions until the approved B Source/manifest is available.
    for (fault, expected, branch) in [
        (0, KernelStatus::StalePermit, "current provider identity differs from the canonical MM publication"),
        (1, KernelStatus::OperationDenied, "actual Header target is User realm"),
        (2, KernelStatus::StalePermit, "actual Header assembly revision differs from the MC request selector"),
        (3, KernelStatus::InvalidDescriptor, "actual Header has an unknown revision"),
        (4, KernelStatus::InvalidDescriptor, "actual Header has the rejected old revision 1"),
        (5, KernelStatus::InvalidDescriptor, "actual Header startup_bytes is below the canonical minimum"),
        (6, KernelStatus::InvalidDescriptor, "actual Header startup_bytes exceeds the canonical maximum"),
    ] {
        let(mut owner,starts)=nine_ready();let target=owner.as_mut() as *mut Runtime;
        let(request,_)=unsafe{ordinary_received_frame(target,starts,shared::memory_service::MmOrdinaryPhase::Header,fault)};
        let ledger=unsafe{&*Runtime::boot_generation_ptr(target)};
        let active=ledger.retained_mm_memory_control_fact().unwrap();let life=unsafe{&*Runtime::lifecycle_ptr(target)};
        let identity=life.sealed_caller(starts[if fault==0{0}else{1}].process).unwrap();
        let pool=life.address_space_free_pool_pages();let tables=starts.map(|start|life.process_handle_table(start.process).unwrap().snapshot_id());
        if fault==0 {
            // The original materializer gives each root its own package instance. Check
            // the actual fixture inputs so this tests the publication-identity branch.
            assert_ne!(identity.package_instance,life.sealed_caller(starts[1].process).unwrap().package_instance);
        }
        assert_eq!(unsafe{Runtime::authenticate_ordinary_creator_invocation(target,active,identity,request,Deadline::new(1004,9))},
            Err(expected),"{branch}");
        assert_eq!(life.address_space_free_pool_pages(),pool);
        assert_eq!(starts.map(|start|life.process_handle_table(start.process).unwrap().snapshot_id()),tables);
    }
}

// Regression for retired Boot registry ownership. This uses the original SYSTEM9 actor/core
// chain and typed custody; it does not execute actual PM-current traps or hardware rdtime.
use crate::capability::{ObjectAccess, BUFFER_READ};
use crate::ipc_core::{InvocationPeerTable, InvokeStartResult, PreparedInvokeStart};
use security::{GrantBounds, GrantCeiling, Rights};
use shared::kernel_abi::{CapInvokeControl, CapInvokeRequest, InvokeMode};

// Uses the original SYSTEM9 actor/Core fixture and production gate on Host. This is
// not a claim that the current formal PM trap path executed.
unsafe fn pm_start_reserved(
    runtime: *mut Runtime,
    starts: [StartFact; 9],
    source: RawHandle,
) -> (ObjectRef, RawHandle, ObjectRef) {
    let caller = starts[8].process;
    let provider = starts[0].process;
    let endpoint_raw = shared::process_service::pm_ordinary_start_endpoint_handle(9).unwrap();
    let life = unsafe { &mut *Runtime::lifecycle_ptr(runtime) };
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
    let plan = shared::namespace::CoreInitialPlan::new(
        shared::startup_abi::EntryContractId::new([0xc3; 16]).unwrap(),
        0,
        1,
        shared::kernel_abi::AbsoluteDeadline::new(1_800, 9),
    )
    .unwrap();
    assert_eq!(plan.entry_contract_id(), shared::startup_abi::EntryContractId::new([0xc3; 16]).unwrap());
    assert_eq!((plan.process_self_slot(), plan.namespace_slot()), (0, 1));
    let namespace_source = RawHandle::new(
        shared::system_boot::ASSEMBLER_NAMESPACE_PROVIDER_SLOT,
        shared::system_boot::BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Endpoint,
    )
    .unwrap();
    let namespace_endpoint = life
        .process_handle_table(caller)
        .unwrap()
        .resolve(namespace_source, HandleType::Endpoint, crate::endpoint::ENDPOINT_RECEIVE)
        .unwrap()
        .object;
    let permit = life
        .process_handle_table(caller)
        .unwrap()
        .resolve(source, HandleType::StartPermit, Rights::NONE)
        .unwrap()
        .object;
    let birth_proof = life
        .preflight_ordinary_start_permit_ipc_move(
            life.process_handle_table(caller).unwrap(),
            source,
            starts[8],
            endpoint,
            permit,
        )
        .unwrap();
    let binding = life
        .preflight_ordinary_namespace_binding(
            &birth_proof,
            starts[8],
            plan,
            birth_proof.launch().raw(),
            Deadline::new(1_004, 9),
        )
        .unwrap();
    let (namespace, namespace_grant) = {
        let mut endpoint_authority = EndpointAuthority::new(
            unsafe { &mut *Runtime::endpoints_ptr(runtime) },
            unsafe { &mut *Runtime::waits_ptr(runtime) },
        );
        let birth = endpoint_authority
            .preflight_namespace_birth(namespace_endpoint, binding)
            .unwrap();
        let namespace = birth.object();
        let grant = GrantCeiling::new(
            GrantBounds::new(
                Rights::from_bits(shared::namespace::RIGHT_READ),
                Deadline::new(plan.deadline().ticks, plan.deadline().clock_epoch),
                plan.namespace_operation_budget_ceiling(),
                plan.namespace_delegation_depth(),
            ),
            birth.revocation(),
        );
        assert_eq!(endpoint_authority.commit_namespace_birth(birth), namespace);
        (namespace, grant)
    };
    let namespace_raw = {
        let table = life.process_handle_table_mut(caller).unwrap();
        let raw = table.preflight_issue(HandleType::Namespace).unwrap();
        assert_eq!(table.issue(namespace, namespace_grant).unwrap(), raw);
        raw
    };
    life.commit_ordinary_namespace_birth(
        &birth_proof,
        crate::lifecycle::OrdinaryNamespaceBirth {
            source_owner: caller,
            source_handle: namespace_raw,
            namespace,
            grant: namespace_grant,
            plan,
            checked_target: None,
        },
    );
    let namespace_capability = life
        .process_handle_table(caller)
        .unwrap()
        .resolve(namespace_raw, HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ))
        .unwrap();
    assert_eq!(namespace_capability.object, namespace);
    assert_eq!(namespace_capability.grant, namespace_grant);
    assert!(!namespace_capability.is_borrowed());
    assert_eq!(
        unsafe { &*Runtime::endpoints_ptr(runtime) }.namespace_binding(namespace),
        Ok(binding),
    );
    let identities = FormalOrdinaryInvokeIdentities {
        caller: life.sealed_caller(caller).unwrap(),
        provider: life.sealed_caller(provider).unwrap(),
    };
    let descriptor = {
        let objects = unsafe { &mut *Runtime::objects_ptr(runtime) };
        let object = objects
            .mint_buffer(
                &shared::process_service::encode_start_ordinary_move_descriptor(
                    source,
                    namespace_raw,
                    plan,
                )
                .unwrap(),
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
    // This real pair must pass the production root-routing gates before lifecycle/IPC prepare.
    // The old single-Permit shape was accepted by this helper's narrower entry alone.
    let ledger = unsafe { &*Runtime::boot_generation_ptr(runtime) };
    assert_eq!(crate::production_runtime::validate_formal_ordinary_invoke_start_request(ledger, 8, wire),
        Ok((wire.target, shared::system_boot::C3_PM_ROOT_INDEX)));
    for count in [0, 1, 3] {
        let mut malformed = wire;
        malformed.control = CapInvokeControl::new(shared::process_service::START_ORDINARY,
            InvokeMode::Start, 1, count).unwrap();
        assert_eq!(crate::production_runtime::validate_formal_ordinary_invoke_start_request(ledger, 8, malformed),
            Err(KernelStatus::InvalidDescriptor));
    }
    let caller_role = ledger.runtime_root_role(8).unwrap();
    let provider_role = ledger.runtime_root_role(0).unwrap();
    let mut canonical = crate::ipc_core::invocation_request_from_cap(wire,
        shared::process_service::INTERFACE_REVISION);
    canonical.set_descriptor_words(&plan.words()).unwrap();
    assert!(crate::production_runtime::c4_services::validate_request(caller_role, provider_role, canonical,
        BulkTerminalDisposition::NoBulk));
    for (words, attachments) in [(0, 2), (11, 1)] {
        let mut malformed = canonical;
        malformed.descriptor_word_count = words;
        malformed.attachment_count = attachments;
        assert!(!crate::production_runtime::c4_services::validate_request(caller_role, provider_role, malformed,
            BulkTerminalDisposition::NoBulk));
    }
    let snapshot = || unsafe {
        let life = &*Runtime::lifecycle_ptr(runtime);
        let permit = life
            .process_handle_table(caller)
            .unwrap()
            .resolve(source, HandleType::StartPermit, Rights::NONE)
            .unwrap()
            .object;
        let wait = life
            .resolve_ordinary_start_permit_wait_source(
                permit,
                shared::kernel_abi::START_PERMIT_READY_MASK,
            )
            .unwrap();
        (
            starts.map(|start| {
                life.process_handle_table(start.process)
                    .unwrap()
                    .snapshot_id()
            }),
            (&*Runtime::waits_ptr(runtime))
                .source_snapshot(wait)
                .unwrap(),
        )
    };
    let before = snapshot();
    assert!(unsafe {
        Runtime::preflight_ordinary_pm_start_move(
            runtime,
            starts[8],
            starts[1],
            endpoint,
            wire,
            Deadline::new(1_004, 9),
        )
    }
    .is_err());
    let wrong =
        ObjectRef::new(HandleType::Endpoint, endpoint.slot, endpoint.generation + 1).unwrap();
    assert_eq!(
        unsafe {
            Runtime::preflight_ordinary_pm_start_move(
                runtime,
                starts[8],
                starts[0],
                wrong,
                wire,
                Deadline::new(1_004, 9),
            )
        }
        .err(),
        Some(KernelStatus::StalePermit)
    );
    assert_eq!(
        unsafe {
            Runtime::preflight_ordinary_pm_start_move(
                runtime,
                starts[7],
                starts[0],
                endpoint,
                wire,
                Deadline::new(1_004, 9),
            )
        }
        .err(),
        Some(KernelStatus::OperationDenied)
    );
    assert!(unsafe {
        Runtime::preflight_ordinary_pm_start_move(
            runtime,
            starts[8],
            starts[0],
            endpoint,
            wire,
            Deadline::new(1_004, 10),
        )
    }
    .is_err());
    assert_eq!(snapshot(), before);
    let proof = unsafe {
        Runtime::preflight_ordinary_pm_start_move(
            runtime,
            starts[8],
            starts[0],
            endpoint,
            wire,
            Deadline::new(1_004, 9),
        )
    }
    .unwrap();
    let namespace_move = proof.namespace_move().expect("the exact Namespace birth joins the fresh PM proof");
    assert_eq!(namespace_move.source_handle(), namespace_raw);
    assert_eq!(namespace_move.object(), namespace);
    assert_eq!(namespace_move.grant(), namespace_grant);
    assert_eq!(namespace_move.plan(), plan);
    let ledger = unsafe { &*Runtime::boot_generation_ptr(runtime) };
    let objects = unsafe { &mut *Runtime::objects_ptr(runtime) };
    let life = unsafe { &mut *Runtime::lifecycle_ptr(runtime) };
    let (caller_table, provider_table) = life.live_tables_mut(caller, provider).unwrap();
    let mut ipc = IpcAuthority::new(
        unsafe { &mut *Runtime::endpoints_ptr(runtime) },
        unsafe { &mut *Runtime::invocations_ptr(runtime) },
        unsafe { &mut *Runtime::replies_ptr(runtime) },
        unsafe { &mut *Runtime::waits_ptr(runtime) },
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
                    inline_count: 1,
                    inline: [0; 2],
                    descriptor_word_count: 0,
                    descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
                    attachment_count: 2,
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
    unsafe { &*Runtime::lifecycle_ptr(runtime) }
        .revalidate_ordinary_start_permit_ipc_move(&proof, starts[8])
        .unwrap();
    let life = unsafe { &mut *Runtime::lifecycle_ptr(runtime) };
    let (caller_table, provider_table) = life.live_tables_mut(caller, provider).unwrap();
    let mut peer = InvocationPeerTable::Distinct(provider_table);
    let mut ipc = IpcAuthority::new(
        unsafe { &mut *Runtime::endpoints_ptr(runtime) },
        unsafe { &mut *Runtime::invocations_ptr(runtime) },
        unsafe { &mut *Runtime::replies_ptr(runtime) },
        unsafe { &mut *Runtime::waits_ptr(runtime) },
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
    assert_eq!(
        caller_table.resolve(
            namespace_raw,
            HandleType::Namespace,
            Rights::from_bits(shared::namespace::RIGHT_READ),
        ),
        Err(KernelStatus::StaleHandle),
        "the original assembler Namespace source is spent by the same two-Move Start",
    );
    let started = unsafe { result.assume_init_read() };
    let invocation = caller_table
        .resolve(
            started.invocation,
            HandleType::Invocation,
            security::Rights::NONE,
        )
        .unwrap()
        .object;
    drop((peer, ipc));
    let after_move_tables = unsafe {
        let life = &*Runtime::lifecycle_ptr(runtime);
        starts.map(|start| life.process_handle_table(start.process).unwrap().snapshot_id())
    };
    assert_ne!(after_move_tables[8], before.0[8]);
    assert_ne!(after_move_tables[0], before.0[0]);
    assert_eq!(
        unsafe { Runtime::validate_retained_ordinary_pm_request(runtime, provider, invocation) },
        Ok(())
    );
    assert!(unsafe {
        Runtime::validate_retained_ordinary_pm_request(runtime, starts[1].process, invocation)
    }
    .is_err());
    let stale = ObjectRef::new(
        HandleType::Invocation,
        invocation.slot,
        invocation.generation + 1,
    )
    .unwrap();
    assert!(
        unsafe { Runtime::validate_retained_ordinary_pm_request(runtime, provider, stale) }
            .is_err()
    );
    (invocation, started.invocation, endpoint)
}

#[test]
fn canonical_pm_reserved_terminals_survive_boot_registry_retirement() {
    for (now, status) in [
        (1_006, KernelStatus::Cancelled),
        (1_800, KernelStatus::DeadlineExceeded),
        (1_006, KernelStatus::ProviderDead),
    ] {
        let (mut owner, starts) = nine_ready();
        let target = owner.as_mut() as *mut Runtime;
        assert!(unsafe { &*Runtime::boot_ptr(target) }
            .initial_handle_object(0, 10)
            .is_none());
        let issuer = unsafe { &*Runtime::lifecycle_ptr(target) }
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
            crate::lifecycle::prepare_runtime_ordinary_staged_child_for_test(
                target, starts[8], issuer,
            )
        };
        let life = unsafe { &*Runtime::lifecycle_ptr(target) };
        let permit = life
            .process_handle_table(starts[8].process)
            .unwrap()
            .resolve(prepared.permit, HandleType::StartPermit, Rights::NONE)
            .unwrap()
            .object;
        let source = life
            .resolve_ordinary_start_permit_wait_source(
                permit,
                shared::kernel_abi::START_PERMIT_READY_MASK,
            )
            .unwrap();
        let (invocation, observer, _endpoint) =
            unsafe { pm_start_reserved(target, starts, prepared.permit) };
        if status == KernelStatus::ProviderDead {
            let life = unsafe { &*Runtime::lifecycle_ptr(target) };
            let mut ipc = unsafe {
                IpcAuthority::new(
                    &mut *Runtime::endpoints_ptr(target),
                    &mut *Runtime::invocations_ptr(target),
                    &mut *Runtime::replies_ptr(target),
                    &mut *Runtime::waits_ptr(target),
                )
            };
            assert_eq!(ipc.begin_provider_death(starts[0].process).unwrap().0, 1);
            let mut attempt = ipc
                .prepare_provider_dead_attempt(
                    life.process_handle_table(starts[0].process).unwrap(),
                    starts[0].process,
                    invocation,
                    Deadline::new(now, 9),
                )
                .unwrap();
            let release = attempt.take_request_release().unwrap();
            drop(ipc);
            assert_eq!(
                unsafe {
                    Runtime::preflight_ordinary_pm_request_terminal(
                        target,
                        starts[0].process,
                        &release,
                        status,
                    )
                },
                Ok(true)
            );
            let terminal = unsafe {
                Runtime::commit_ordinary_pm_request_terminal(
                    target,
                    starts[0].process,
                    release,
                    status,
                )
            };
            assert_eq!(terminal.failure().unwrap().permit(), permit);
            assert!(unsafe { &*Runtime::waits_ptr(target) }
                .source_snapshot(source)
                .is_err());
            let life = unsafe { &*Runtime::lifecycle_ptr(target) };
            let mut ipc = unsafe {
                IpcAuthority::new(
                    &mut *Runtime::endpoints_ptr(target),
                    &mut *Runtime::invocations_ptr(target),
                    &mut *Runtime::replies_ptr(target),
                    &mut *Runtime::waits_ptr(target),
                )
            };
            ipc.commit_ordinary_start_permit_provider_dead_preterminal(
                life.process_handle_table(starts[0].process).unwrap(),
                &mut attempt,
                &terminal,
            );
            assert!(ipc
                .commit_provider_dead_terminal(attempt)
                .as_slice()
                .is_empty());
        } else {
            let life = unsafe { &*Runtime::lifecycle_ptr(target) };
            let mut ipc = unsafe {
                IpcAuthority::new(
                    &mut *Runtime::endpoints_ptr(target),
                    &mut *Runtime::invocations_ptr(target),
                    &mut *Runtime::replies_ptr(target),
                    &mut *Runtime::waits_ptr(target),
                )
            };
            let mut attempt = ipc
                .prepare_cancel_attempt(
                    life.process_handle_table(starts[8].process).unwrap(),
                    life.process_handle_table(starts[0].process).unwrap(),
                    observer,
                    Deadline::new(now, 9),
                )
                .unwrap();
            let release = attempt.take_request_release().unwrap();
            ipc.revalidate_cancel_attempt(
                life.process_handle_table(starts[8].process).unwrap(),
                life.process_handle_table(starts[0].process).unwrap(),
                &attempt,
            )
            .unwrap();
            drop(ipc);
            assert_eq!(
                unsafe {
                    Runtime::preflight_ordinary_pm_request_terminal(
                        target,
                        starts[0].process,
                        &release,
                        status,
                    )
                },
                Ok(true)
            );
            let terminal = unsafe {
                Runtime::commit_ordinary_pm_request_terminal(
                    target,
                    starts[0].process,
                    release,
                    status,
                )
            };
            assert_eq!(terminal.invocation(), invocation);
            assert_eq!(terminal.status(), status);
            let failed = terminal.failure().unwrap();
            assert_eq!(failed.permit(), permit);
            assert_eq!(
                unsafe { &*Runtime::lifecycle_ptr(target) }
                    .termination_fact(failed.process())
                    .unwrap()
                    .status,
                status as u64
            );
            assert!(unsafe { &*Runtime::waits_ptr(target) }
                .source_snapshot(source)
                .is_err());
            let life = unsafe { &*Runtime::lifecycle_ptr(target) };
            let mut ipc = unsafe {
                IpcAuthority::new(
                    &mut *Runtime::endpoints_ptr(target),
                    &mut *Runtime::invocations_ptr(target),
                    &mut *Runtime::replies_ptr(target),
                    &mut *Runtime::waits_ptr(target),
                )
            };
            ipc.commit_ordinary_start_permit_cancel_preterminal(
                life.process_handle_table(starts[0].process).unwrap(),
                &mut attempt,
                &terminal,
            );
            assert!(ipc.commit_cancel_terminal(attempt).as_slice().is_empty());
            drop(ipc);
        }
        assert_eq!(
            unsafe {
                Runtime::validate_retained_ordinary_pm_request(
                    target,
                    starts[0].process,
                    invocation,
                )
            },
            Ok(())
        );
        let release = crate::capability::preflight_release_request_attachments(
            unsafe { &*Runtime::lifecycle_ptr(target) }
                .process_handle_table(starts[0].process)
                .unwrap(),
            invocation,
        )
        .unwrap();
        assert!(
            crate::capability::prepare_release_ordinary_start_permit_request_attachments(
                unsafe { &*Runtime::lifecycle_ptr(target) }
                    .process_handle_table(starts[0].process)
                    .unwrap(),
                &release
            )
            .unwrap()
            .is_none()
        );
    }
}

#[test]
fn canonical_pm_history_survives_endpoint_last_reference_close() {
    let (mut owner, starts) = nine_ready();
    let target = owner.as_mut() as *mut Runtime;
    let issuer = unsafe { &*Runtime::lifecycle_ptr(target) }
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
        crate::lifecycle::prepare_runtime_ordinary_staged_child_for_test(target, starts[8], issuer)
    };
    let (invocation, _observer, endpoint) =
        unsafe { pm_start_reserved(target, starts, prepared.permit) };
    let life = unsafe { &mut *Runtime::lifecycle_ptr(target) };
    let table = life.process_handle_table_mut(starts[0].process).unwrap();
    let objects = unsafe { &mut *Runtime::objects_ptr(target) };
    let mut ipc = unsafe {
        IpcAuthority::new(
            &mut *Runtime::endpoints_ptr(target),
            &mut *Runtime::invocations_ptr(target),
            &mut *Runtime::replies_ptr(target),
            &mut *Runtime::waits_ptr(target),
        )
    };
    let mut receive = MaybeUninit::<crate::ipc_core::PreparedBoundedReceive<4, 6, 32>>::uninit();
    let mut outcome = MaybeUninit::<crate::ipc_core::BoundedReceiveCommitOutcome<32>>::uninit();
    unsafe {
        ipc.prepare_ordinary_start_permit_bounded_receive_into(
            table,
            objects,
            shared::process_service::pm_ordinary_start_endpoint_handle(9).unwrap(),
            starts[0].process,
            Deadline::new(1_005, 9),
            RevocationStamp::new(1_005, 9),
            receive.as_mut_ptr(),
        )
    }
    .unwrap();
    let receipts = [None, None, None, None];
    ipc.revalidate_ordinary_start_permit_bounded_receive(
        table,
        objects,
        unsafe { receive.assume_init_ref() },
        &receipts,
    )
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
    let delivered = unsafe { outcome.assume_init_ref() };
    assert!(delivered.delivered());
    let reply = delivered.reply();
    drop(ipc);
    let died = unsafe {
        EndpointAuthority::new(
            &mut *Runtime::endpoints_ptr(target),
            &mut *Runtime::waits_ptr(target),
        )
        .provider_died(endpoint, starts[0].process)
    }
    .unwrap();
    assert_eq!(died.count(), 0);
    // Source closure/endpoint death are mechanical Host inputs, not a claim of PM D90.
    assert_eq!(
        unsafe {
            Runtime::validate_retained_ordinary_pm_request(target, starts[0].process, invocation)
        },
        Ok(())
    );
    let life = unsafe { &mut *Runtime::lifecycle_ptr(target) };
    let (caller, provider) = life
        .live_tables_mut(starts[8].process, starts[0].process)
        .unwrap();
    let mut ipc = unsafe {
        IpcAuthority::new(
            &mut *Runtime::endpoints_ptr(target),
            &mut *Runtime::invocations_ptr(target),
            &mut *Runtime::replies_ptr(target),
            &mut *Runtime::waits_ptr(target),
        )
    };
    caller
        .close(shared::system_boot::assembler_pm_start_handle(), &mut ipc)
        .unwrap();
    provider
        .close(
            shared::process_service::pm_ordinary_start_endpoint_handle(9).unwrap(),
            &mut ipc,
        )
        .unwrap();
    drop(ipc);
    assert!(unsafe {
        EndpointAuthority::new(
            &mut *Runtime::endpoints_ptr(target),
            &mut *Runtime::waits_ptr(target),
        )
        .current_revocation(endpoint)
    }
    .is_err());
    assert_eq!(
        unsafe {
            Runtime::validate_retained_ordinary_pm_request(target, starts[0].process, invocation)
        },
        Ok(())
    );
    let replacement = unsafe {
        EndpointAuthority::new(
            &mut *Runtime::endpoints_ptr(target),
            &mut *Runtime::waits_ptr(target),
        )
        .create_unpublished(starts[1].process, 2)
    }
    .unwrap();
    assert_eq!(replacement.slot, endpoint.slot);
    assert_eq!(replacement.generation, endpoint.generation + 1);
    assert_eq!(
        unsafe {
            Runtime::validate_retained_ordinary_pm_request(target, starts[0].process, invocation)
        },
        Ok(())
    );
    let life = unsafe { &mut *Runtime::lifecycle_ptr(target) };
    let table = life.process_handle_table_mut(starts[0].process).unwrap();
    let mut ipc = unsafe {
        IpcAuthority::new(
            &mut *Runtime::endpoints_ptr(target),
            &mut *Runtime::invocations_ptr(target),
            &mut *Runtime::replies_ptr(target),
            &mut *Runtime::waits_ptr(target),
        )
    };
    table.close(reply, &mut ipc).unwrap();
    assert!(table
        .resolve(reply, HandleType::Reply, Rights::NONE)
        .is_err());
    drop(ipc);
    assert_eq!(
        unsafe {
            Runtime::validate_retained_ordinary_pm_request(target, starts[0].process, invocation)
        },
        Ok(())
    );
    // No new service effect, current proof, PM death, physical completion or ACK is inferred.
}

// PM3 Fetch/Confirm admission and Core IPC terminal path. The Actors, endpoint, InvokeStart,
// bounded Receive, Reply, TakeResult and InvocationClose are the original Host Core objects.
// Any completion bytes below are minted Host Buffer inputs; this is not an execution of the PM
// binary, an RV64 Snapshot trap, or evidence that a durable journal row exists.
fn pm3_cap_request(
    operation: shared::kernel_abi::OperationId,
    inline_words: [u64; 2],
    descriptor: RawHandle,
) -> CapInvokeRequest {
    CapInvokeRequest {
        target: shared::system_boot::assembler_pm_start_handle(),
        control: CapInvokeControl::new(operation, InvokeMode::Start, 2, 0).unwrap(),
        deadline: AbsoluteDeadline::new(1_800, 9),
        inline_words,
        descriptor,
    }
}

unsafe fn pm3_invoke_and_receive(
    target: *mut Runtime,
    starts: [StartFact; 9],
    wire: CapInvokeRequest,
    request: InvocationRequest,
) -> (RawHandle, RawHandle, ReceivedInvocationEnvelope) {
    let caller = starts[8].process;
    let provider = starts[0].process;
    let endpoint_handle = shared::process_service::pm_ordinary_start_endpoint_handle(9).unwrap();
    let ledger = unsafe { &*Runtime::boot_generation_ptr(target) };
    let endpoint = unsafe { &*Runtime::lifecycle_ptr(target) }
        .process_handle_table(provider).unwrap()
        .resolve(endpoint_handle, HandleType::Endpoint, crate::endpoint::ENDPOINT_RECEIVE)
        .unwrap().object;
    assert!(unsafe {
        Runtime::preflight_ordinary_pm_service_start(
            target, starts[8], starts[0], endpoint, wire, Deadline::new(1_004, 9),
        )
    }.unwrap().is_none(), "Fetch/Confirm admission has no Move proof");
    let identities = FormalOrdinaryInvokeIdentities {
        caller: unsafe { &*Runtime::lifecycle_ptr(target) }.sealed_caller(caller).unwrap(),
        provider: unsafe { &*Runtime::lifecycle_ptr(target) }.sealed_caller(provider).unwrap(),
    };
    let started = {
        let life = unsafe { &mut *Runtime::lifecycle_ptr(target) };
        let (caller_table, provider_table) = life.live_tables_mut(caller, provider).unwrap();
        let objects = unsafe { &mut *Runtime::objects_ptr(target) };
        let mut ipc = unsafe { IpcAuthority::new(
            &mut *Runtime::endpoints_ptr(target), &mut *Runtime::invocations_ptr(target),
            &mut *Runtime::replies_ptr(target), &mut *Runtime::waits_ptr(target),
        ) };
        ipc.invoke_start(caller_table, provider_table, objects, ledger, &identities,
            InvokeStartRequest {
                caller, endpoint: wire.target, request, descriptor: wire.descriptor,
                deadline: Deadline::new(1_800, 9),
                invocation_revocation: RevocationStamp::new(1_004, 9),
            }, Deadline::new(1_004, 9)).unwrap()
    };

    let mut prepared = MaybeUninit::<crate::ipc_core::PreparedBoundedReceive<4, 6, PRODUCTION_THREAD_SLOTS>>::uninit();
    {
        let mut ipc = unsafe { IpcAuthority::new(
            &mut *Runtime::endpoints_ptr(target), &mut *Runtime::invocations_ptr(target),
            &mut *Runtime::replies_ptr(target), &mut *Runtime::waits_ptr(target),
        ) };
        let life = unsafe { &*Runtime::lifecycle_ptr(target) };
        let provider_table = life.process_handle_table(provider).unwrap();
        let objects = unsafe { &*Runtime::objects_ptr(target) };
        unsafe { ipc.prepare_ordinary_start_permit_bounded_receive_into::<_, MAX_HANDLES_PER_PROCESS, 4, 6>(
            provider_table, objects, endpoint_handle, provider, Deadline::new(1_005, 9),
            RevocationStamp::new(1_005, 9), prepared.as_mut_ptr(),
        ) }.unwrap();
    }
    let prepared_ref = unsafe { prepared.assume_init_ref() };
    let encoded = prepared_ref.encoded_envelope().expect("queued PM3 request");
    let envelope = ReceivedInvocationEnvelope::decode(encoded).unwrap();
    let caller_role = ledger.runtime_root_role(8).unwrap();
    let provider_role = ledger.runtime_root_role(0).unwrap();
    crate::production_runtime::c4_services::validate_received(caller_role, provider_role, envelope).unwrap();
    let call = unsafe { &*Runtime::lifecycle_ptr(target) }.process_handle_table(caller).unwrap()
        .resolve(started.invocation, HandleType::Invocation, Rights::NONE).unwrap().object;
    let call_id = InvocationAuthority::new(unsafe { &mut *Runtime::invocations_ptr(target) },
        unsafe { &mut *Runtime::waits_ptr(target) }).call_id(call).unwrap();
    assert_eq!((call_id.slot, call_id.generation), (envelope.call_slot, envelope.call_generation));
    let context = InvocationAuthority::new(
        unsafe { &mut *Runtime::invocations_ptr(target) }, unsafe { &mut *Runtime::waits_ptr(target) },
    ).call_context(call).unwrap();
    let route = unsafe { EndpointAuthority::new(
        &mut *Runtime::endpoints_ptr(target), &mut *Runtime::waits_ptr(target),
    ) }.route(endpoint).unwrap();
    let generation = ledger.generation().unwrap();
    let disposition = InvocationAuthority::new(
        unsafe { &mut *Runtime::invocations_ptr(target) },
        unsafe { &mut *Runtime::waits_ptr(target) },
    ).bulk_terminal_disposition(call).unwrap();
    validate_formal_active_provider_received_invocation(
        unsafe { &*Runtime::lifecycle_ptr(target) }, unsafe { &*Runtime::objects_ptr(target) },
        ledger, 0, generation, endpoint, route, envelope, context, disposition,
    ).unwrap();
    let receipts = [None, None, None, None];
    let mut outcome = MaybeUninit::<crate::ipc_core::BoundedReceiveCommitOutcome<PRODUCTION_THREAD_SLOTS>>::uninit();
    {
        let life = unsafe { &mut *Runtime::lifecycle_ptr(target) };
        let provider_table = life.process_handle_table_mut(provider).unwrap();
        let objects = unsafe { &mut *Runtime::objects_ptr(target) };
        let mut ipc = unsafe { IpcAuthority::new(
            &mut *Runtime::endpoints_ptr(target), &mut *Runtime::invocations_ptr(target),
            &mut *Runtime::replies_ptr(target), &mut *Runtime::waits_ptr(target),
        ) };
        ipc.revalidate_ordinary_start_permit_bounded_receive(
            provider_table, objects, prepared_ref, &receipts,
        ).unwrap();
        unsafe { ipc.commit_ordinary_start_permit_bounded_receive_in_place(
            provider_table, objects, &receipts, prepared.as_mut_ptr(), outcome.as_mut_ptr(),
        ) };
    }
    let outcome = unsafe { outcome.assume_init() };
    assert!(outcome.delivered());
    assert_eq!(outcome.envelope_bytes(), envelope.encoded_len().unwrap());
    (started.invocation, outcome.reply(), envelope)
}

unsafe fn pm3_reply_take_close(
    target: *mut Runtime,
    starts: [StartFact; 9],
    invocation: RawHandle,
    reply: RawHandle,
    reply_request: crate::ipc_core::ReplyRequest,
    descriptor_to_close: RawHandle,
) -> (shared::kernel_abi::InvocationResultEnvelope, [RawHandle; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize]) {
    let caller = starts[8].process;
    let provider = starts[0].process;
    let life = unsafe { &mut *Runtime::lifecycle_ptr(target) };
    let (caller_table, provider_table) = life.live_tables_mut(caller, provider).unwrap();
    let invocation_object = caller_table.resolve(invocation, HandleType::Invocation, Rights::NONE).unwrap().object;
    let live_request = InvocationAuthority::new(
        unsafe { &mut *Runtime::invocations_ptr(target) }, unsafe { &mut *Runtime::waits_ptr(target) },
    ).request(invocation_object).unwrap();
    crate::production_runtime::c4_services::validate_ordinary_pm_reply(live_request, reply_request).unwrap();
    let objects = unsafe { &mut *Runtime::objects_ptr(target) };
    let mut ipc = unsafe { IpcAuthority::new(
        &mut *Runtime::endpoints_ptr(target), &mut *Runtime::invocations_ptr(target),
        &mut *Runtime::replies_ptr(target), &mut *Runtime::waits_ptr(target),
    ) };
    ipc.reply(provider_table, caller_table, objects, reply, reply_request).unwrap();
    if descriptor_to_close != RawHandle::INVALID {
        provider_table.close(descriptor_to_close, objects).unwrap();
    }
    let taken = ipc.take_result(caller_table, objects, invocation, Deadline::new(1_006, 9)).unwrap();
    let mut attachments = [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize];
    attachments[..taken.attachment_count as usize].copy_from_slice(&taken.attachments[..taken.attachment_count as usize]);
    let mut inline_words = [0; shared::kernel_abi::MAX_INLINE_WORDS as usize];
    inline_words[..2].copy_from_slice(&taken.result.inline);
    let mut envelope_attachments = [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize];
    envelope_attachments[..taken.attachment_count as usize].copy_from_slice(&taken.attachments[..taken.attachment_count as usize]);
    let envelope = shared::kernel_abi::InvocationResultEnvelope {
        transport_status: taken.result.transport,
        provider_status: taken.result.provider_status,
        delivery_status: taken.delivery_status,
        result_attachment_count: taken.result.attachment_count,
        delivered_attachment_count: taken.attachment_count,
        inline_words,
        attachments: envelope_attachments,
    };
    assert!(envelope.is_well_formed());
    ipc.close_invocation_handle(caller_table, objects, invocation).unwrap();
    (envelope, attachments)
}

fn pm3_all_table_snapshots(target: *mut Runtime, starts: [StartFact; 9]) -> [crate::capability::HandleTableSnapshotId; 9] {
    let life = unsafe { &*Runtime::lifecycle_ptr(target) };
    starts.map(|start| life.process_handle_table(start.process).unwrap().snapshot_id())
}

#[test]
fn pm3_fetch_confirm_admission_is_no_move_and_rejects_before_effect() {
    let (mut owner, starts) = nine_ready();
    let target = owner.as_mut() as *mut Runtime;
    let endpoint = unsafe { &*Runtime::lifecycle_ptr(target) }
        .process_handle_table(starts[0].process).unwrap()
        .resolve(shared::process_service::pm_ordinary_start_endpoint_handle(9).unwrap(),
            HandleType::Endpoint, crate::endpoint::ENDPOINT_RECEIVE).unwrap().object;
    let fetch = pm3_cap_request(shared::process_service::FETCH_COMPLETION, [0, 0], RawHandle::INVALID);
    let before = pm3_all_table_snapshots(target, starts);
    assert!(unsafe { Runtime::preflight_ordinary_pm_service_start(
        target, starts[8], starts[0], endpoint, fetch, Deadline::new(1_004, 9),
    ) }.unwrap().is_none());
    assert_eq!(pm3_all_table_snapshots(target, starts), before);
    assert!(unsafe { Runtime::preflight_ordinary_pm_service_start(
        target, starts[7], starts[0], endpoint, fetch, Deadline::new(1_004, 9),
    ) }.is_err());
    assert!(unsafe { Runtime::preflight_ordinary_pm_service_start(
        target, starts[8], starts[1], endpoint, fetch, Deadline::new(1_004, 9),
    ) }.is_err());
    let stale_endpoint = ObjectRef::new(HandleType::Endpoint, endpoint.slot, endpoint.generation + 1).unwrap();
    assert!(unsafe { Runtime::preflight_ordinary_pm_service_start(
        target, starts[8], starts[0], stale_endpoint, fetch, Deadline::new(1_004, 9),
    ) }.is_err());
    let bad_offset = pm3_cap_request(shared::process_service::FETCH_COMPLETION, [1, 1], RawHandle::INVALID);
    assert!(unsafe { Runtime::preflight_ordinary_pm_service_start(
        target, starts[8], starts[0], endpoint, bad_offset, Deadline::new(1_004, 9),
    ) }.is_err());
    assert_eq!(pm3_all_table_snapshots(target, starts), before);

    // Descriptor bytes are fixed Host inputs. Mutate only the public header context/count fields.
    let deadline = Deadline::new(1_800, 9);
    let mut context_bytes = shared::process_service::encode_confirm_completion_descriptor([0x55; 4]);
    context_bytes[24] = 1;
    let mut count_bytes = shared::process_service::encode_confirm_completion_descriptor([0x55; 4]);
    count_bytes[8..10].copy_from_slice(&3u16.to_le_bytes());
    let malformed = [context_bytes, count_bytes].map(|bytes| unsafe {
        let objects = &mut *Runtime::objects_ptr(target);
        let object = objects.mint_buffer(&bytes).unwrap();
        let revocation = objects.current_revocation(object).unwrap();
        let grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ, deadline, 0, 0), revocation);
        Runtime::lifecycle_ptr(target).as_mut().unwrap().process_handle_table_mut(starts[8].process)
            .unwrap().issue(object, grant).unwrap()
    });
    let baseline = pm3_all_table_snapshots(target, starts);
    for descriptor in malformed {
        let confirm = pm3_cap_request(shared::process_service::CONFIRM_COMPLETION, [1, 0], descriptor);
        assert!(unsafe { Runtime::preflight_ordinary_pm_service_start(
            target, starts[8], starts[0], endpoint, confirm, Deadline::new(1_004, 9),
        ) }.is_err());
        assert_eq!(pm3_all_table_snapshots(target, starts), baseline);
    }
    // The valid codec shape is admitted with None; the malformed descriptors above never allocate
    // an Invocation or consume the provider's endpoint queue.
    let valid_bytes = shared::process_service::encode_confirm_completion_descriptor([0x55; 4]);
    let valid_descriptor = unsafe {
        let objects = &mut *Runtime::objects_ptr(target);
        let object = objects.mint_buffer(&valid_bytes).unwrap();
        let grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ, deadline, 0, 0), objects.current_revocation(object).unwrap());
        Runtime::lifecycle_ptr(target).as_mut().unwrap().process_handle_table_mut(starts[8].process)
            .unwrap().issue(object, grant).unwrap()
    };
    let valid_confirm = pm3_cap_request(shared::process_service::CONFIRM_COMPLETION, [1, 0], valid_descriptor);
    let before_valid = pm3_all_table_snapshots(target, starts);
    assert!(unsafe { Runtime::preflight_ordinary_pm_service_start(
        target, starts[8], starts[0], endpoint, valid_confirm, Deadline::new(1_004, 9),
    ) }.unwrap().is_none());
    assert_eq!(pm3_all_table_snapshots(target, starts), before_valid);
}

#[test]
fn pm3_stop_exact_epoch_uses_core_receive_reply_and_rejects_zero_before_effect() {
    let (mut owner, starts) = nine_ready();
    let target = owner.as_mut() as *mut Runtime;
    let endpoint = unsafe { &*Runtime::lifecycle_ptr(target) }
        .process_handle_table(starts[0].process).unwrap()
        .resolve(shared::process_service::pm_ordinary_start_endpoint_handle(9).unwrap(),
            HandleType::Endpoint, crate::endpoint::ENDPOINT_RECEIVE).unwrap().object;
    let baseline = pm3_all_table_snapshots(target, starts);
    for words in [[0, 12], [11, 0]] {
        let wire = pm3_cap_request(shared::process_service::STOP_ORDINARY, words, RawHandle::INVALID);
        assert!(unsafe { Runtime::preflight_ordinary_pm_service_start(
            target, starts[8], starts[0], endpoint, wire, Deadline::new(1_004, 9),
        ) }.is_err());
        assert_eq!(pm3_all_table_snapshots(target, starts), baseline);
    }
    let wire = pm3_cap_request(shared::process_service::STOP_ORDINARY, [11, 12], RawHandle::INVALID);
    let request = crate::ipc_core::invocation_request_from_cap(wire,
        shared::process_service::INTERFACE_REVISION);
    let (invocation, reply, received) = unsafe { pm3_invoke_and_receive(target, starts, wire, request) };
    let role = shared::process_service::pm_ordinary_start_assembler_role(9).unwrap();
    let decoded = shared::process_service::StopOrdinaryRequest::from_envelope(&received, role).unwrap();
    assert_eq!(decoded.inline_words(), [11, 12]);
    let (result, attachments) = unsafe { pm3_reply_take_close(target, starts, invocation, reply,
        crate::ipc_core::ReplyRequest { provider: starts[0].process, now: Deadline::new(1_006, 9),
            provider_status: 0, inline: [0xD90, 12], descriptor: RawHandle::INVALID, attachment_count: 0 },
        RawHandle::INVALID) };
    assert!(attachments.iter().all(|handle| *handle == RawHandle::INVALID));
    assert_eq!(shared::process_service::StopOrdinaryReply::decode(&result, decoded)
        .unwrap().exit_word(), 0xD90);
}

#[test]
fn pm3_fetch_and_confirm_use_core_receive_reply_take_and_close() {
    let (mut owner, starts) = nine_ready();
    let target = owner.as_mut() as *mut Runtime;
    let pm_role = shared::process_service::pm_ordinary_start_assembler_role(9).unwrap();

    // Empty Fetch is a real no-attachment invocation and result envelope.
    let empty_wire = pm3_cap_request(shared::process_service::FETCH_COMPLETION, [0, 0], RawHandle::INVALID);
    let empty_request = crate::ipc_core::invocation_request_from_cap(empty_wire,
        shared::process_service::INTERFACE_REVISION);
    let (invocation, reply, received) = unsafe { pm3_invoke_and_receive(target, starts, empty_wire, empty_request) };
    assert_eq!(shared::process_service::FetchCompletionRequest::from_envelope(&received, pm_role).unwrap().sequence(), 0);
    let (result, _) = unsafe { pm3_reply_take_close(target, starts, invocation, reply,
        crate::ipc_core::ReplyRequest { provider: starts[0].process, now: Deadline::new(1_006, 9),
            provider_status: 0, inline: [0, 0], descriptor: RawHandle::INVALID, attachment_count: 0 }, RawHandle::INVALID) };
    let request = shared::process_service::FetchCompletionRequest::new(0, 0).unwrap();
    assert_eq!(shared::process_service::FetchCompletionReply::decode(&result, request),
        Ok(shared::process_service::FetchCompletionResult::Empty));

    // Host-minted immutable buffers model the PM's exact public 480/480/320 chunk contract.
    for (sequence, offset, count) in [(1, 0, 480usize), (1, 480, 480), (1, 960, 320)] {
        let wire = pm3_cap_request(shared::process_service::FETCH_COMPLETION, [sequence, offset], RawHandle::INVALID);
        let request = crate::ipc_core::invocation_request_from_cap(wire, shared::process_service::INTERFACE_REVISION);
        let (invocation, reply, received) = unsafe { pm3_invoke_and_receive(target, starts, wire, request) };
        let decoded = shared::process_service::FetchCompletionRequest::from_envelope(&received, pm_role).unwrap();
        assert_eq!((decoded.sequence(), decoded.offset(), decoded.chunk_bytes()), (sequence, offset, count as u64));

        let deadline = Deadline::new(1_800, 9);
        let bytes = [0x6d; 480];
        let (buffer_handle, descriptor_handle, response) = unsafe {
            let objects = &mut *Runtime::objects_ptr(target);
            let life = &mut *Runtime::lifecycle_ptr(target);
            let provider_table = life.process_handle_table_mut(starts[0].process).unwrap();
            let buffer = objects.mint_buffer(&bytes[..count]).unwrap();
            let buffer_grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ, deadline, 0, 0), objects.current_revocation(buffer).unwrap());
            let buffer_handle = provider_table.issue(buffer, buffer_grant).unwrap();
            let descriptor_bytes = shared::process_service::encode_completion_fetch_move_descriptor(
                buffer_handle, AbsoluteDeadline::new(deadline.ticks, deadline.clock_epoch),
            ).unwrap();
            let descriptor = objects.mint_buffer(&descriptor_bytes).unwrap();
            let descriptor_grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ, deadline, 0, 0), objects.current_revocation(descriptor).unwrap());
            let descriptor_handle = provider_table.issue(descriptor, descriptor_grant).unwrap();
            (buffer_handle, descriptor_handle, descriptor_bytes)
        };
        assert_eq!(response.len(), shared::process_service::FETCH_COMPLETION_MOVE_DESCRIPTOR_BYTES);

        // Exact data length, rights/budget, and clock epoch are checked by Core before staging.
        let malformed_attachment_cases: &[(bool, bool, bool)] = match offset {
            0 => &[(true, false, false)],       // short Buffer
            480 => &[(false, true, false), (false, false, true)], // RW and nonzero budget
            _ => &[(false, false, false)],      // changed clock epoch
        };
        for &(wrong_len, wrong_rights, wrong_budget) in malformed_attachment_cases {
            let bad_source = unsafe {
                let objects = &mut *Runtime::objects_ptr(target);
                let life = &mut *Runtime::lifecycle_ptr(target);
                let provider_table = life.process_handle_table_mut(starts[0].process).unwrap();
                if wrong_len {
                    let short = objects.mint_buffer(&bytes[..count - 1]).unwrap();
                    provider_table.issue(short, GrantCeiling::new(GrantBounds::new(BUFFER_READ, deadline, 0, 0), objects.current_revocation(short).unwrap())).unwrap()
                } else { buffer_handle }
            };
            let mut bad_bytes = shared::process_service::encode_completion_fetch_move_descriptor(
                bad_source, AbsoluteDeadline::new(deadline.ticks, deadline.clock_epoch),
            ).unwrap();
            if wrong_rights { bad_bytes[40..48].copy_from_slice(&crate::capability::BUFFER_READ_WRITE.bits().to_le_bytes()); }
            if wrong_budget { bad_bytes[56..64].copy_from_slice(&1u64.to_le_bytes()); }
            if offset == 960 { bad_bytes[64..68].copy_from_slice(&10u32.to_le_bytes()); }
            let bad_desc = unsafe {
                let objects = &mut *Runtime::objects_ptr(target);
                let object = objects.mint_buffer(&bad_bytes).unwrap();
                let grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ, deadline, 0, 0), objects.current_revocation(object).unwrap());
                Runtime::lifecycle_ptr(target).as_mut().unwrap().process_handle_table_mut(starts[0].process)
                    .unwrap().issue(object, grant).unwrap()
            };
            let bad_reply = crate::ipc_core::ReplyRequest { provider: starts[0].process,
                now: Deadline::new(1_006, 9), provider_status: 0, inline: [1, 0],
                descriptor: bad_desc, attachment_count: 1 };
            let before = pm3_all_table_snapshots(target, starts);
            assert!(unsafe { crate::production_runtime::c4_services::validate_ordinary_pm_reply(
                InvocationAuthority::new(&mut *Runtime::invocations_ptr(target), &mut *Runtime::waits_ptr(target))
                    .request((&*Runtime::lifecycle_ptr(target)).process_handle_table(starts[8].process).unwrap()
                        .resolve(invocation, HandleType::Invocation, Rights::NONE).unwrap().object).unwrap(), bad_reply,
            ) }.is_ok());
            let life = unsafe { &mut *Runtime::lifecycle_ptr(target) };
            let (caller_table, provider_table) = life.live_tables_mut(starts[8].process, starts[0].process).unwrap();
            let objects = unsafe { &mut *Runtime::objects_ptr(target) };
            let mut ipc = unsafe { IpcAuthority::new(
                &mut *Runtime::endpoints_ptr(target), &mut *Runtime::invocations_ptr(target),
                &mut *Runtime::replies_ptr(target), &mut *Runtime::waits_ptr(target),
            ) };
            assert!(ipc.prepare_reply_attempt(provider_table, caller_table, objects, reply, bad_reply).is_err());
            assert_eq!(pm3_all_table_snapshots(target, starts), before);
        }

        let good_reply = crate::ipc_core::ReplyRequest { provider: starts[0].process,
            now: Deadline::new(1_006, 9), provider_status: 0, inline: [1, 0],
            descriptor: descriptor_handle, attachment_count: 1 };
        let (result, attachments) = unsafe { pm3_reply_take_close(
            target, starts, invocation, reply, good_reply, descriptor_handle,
        ) };
        let decoded = shared::process_service::FetchCompletionReply::decode(&result,
            shared::process_service::FetchCompletionRequest::new(sequence, offset).unwrap()).unwrap();
        assert_eq!(decoded, shared::process_service::FetchCompletionResult::Ready {
            sequence, outcome_word: 0, buffer: attachments[0], bytes: count as u64,
        });
        assert_eq!(unsafe { &*Runtime::objects_ptr(target) }.buffer_len(
            unsafe { &*Runtime::lifecycle_ptr(target) }.process_handle_table(starts[8].process).unwrap()
                .resolve(attachments[0], HandleType::Buffer, BUFFER_READ).unwrap().object,
        ).unwrap(), count);
        let life = unsafe { &mut *Runtime::lifecycle_ptr(target) };
        let caller_table = life.process_handle_table_mut(starts[8].process).unwrap();
        let ipc = unsafe { IpcAuthority::new(
            &mut *Runtime::endpoints_ptr(target), &mut *Runtime::invocations_ptr(target),
            &mut *Runtime::replies_ptr(target), &mut *Runtime::waits_ptr(target),
        ) };
        drop(ipc);
        caller_table.close(attachments[0], unsafe { &mut *Runtime::objects_ptr(target) }).unwrap();
    }

    let digest = [0x55; 4];
    let deadline = Deadline::new(1_800, 9);
    let descriptor = unsafe {
        let objects = &mut *Runtime::objects_ptr(target);
        let object = objects.mint_buffer(&shared::process_service::encode_confirm_completion_descriptor(digest)).unwrap();
        let grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ, deadline, 0, 0), objects.current_revocation(object).unwrap());
        Runtime::lifecycle_ptr(target).as_mut().unwrap().process_handle_table_mut(starts[8].process)
            .unwrap().issue(object, grant).unwrap()
    };
    let wire = pm3_cap_request(shared::process_service::CONFIRM_COMPLETION, [1, 0], descriptor);
    let mut request = crate::ipc_core::invocation_request_from_cap(wire, shared::process_service::INTERFACE_REVISION);
    request.descriptor_word_count = 4;
    request.descriptor_words[..4].copy_from_slice(&digest);
    let (invocation, reply, received) = unsafe { pm3_invoke_and_receive(target, starts, wire, request) };
    let confirm = shared::process_service::ConfirmCompletionRequest::from_envelope(&received, pm_role).unwrap();
    assert_eq!((confirm.sequence(), confirm.outcome_word(), confirm.digest_words()), (1, 0, digest));
    let confirm_reply = crate::ipc_core::ReplyRequest { provider: starts[0].process,
        now: Deadline::new(1_006, 9), provider_status: 0, inline: [1, 0],
        descriptor: RawHandle::INVALID, attachment_count: 0 };
    let (result, _) = unsafe { pm3_reply_take_close(
        target, starts, invocation, reply, confirm_reply, RawHandle::INVALID,
    ) };
    let decoded = shared::process_service::ConfirmCompletionReply::decode(&result, confirm).unwrap();
    assert_eq!((decoded.sequence(), decoded.outcome_word()), (1, 0));
}

#[test]
fn canonical_reserved_creator_cancel_consumes_without_address_space_or_backing() {
    use crate::lifecycle::{AssemblyRevision, LaunchOperationId, PackageInstanceId,
        RetainedOrdinaryCreatorPhase};
    let (mut owner, starts) = nine_ready();
    let target = owner.as_mut() as *mut Runtime;
    unsafe {
        let (request, _) = ordinary_received_frame(
            target, starts, shared::memory_service::MmOrdinaryPhase::Header, 0);
        let active = (&*Runtime::boot_generation_ptr(target))
            .retained_mm_memory_control_fact().unwrap();
        let lifecycle = &*Runtime::lifecycle_ptr(target);
        let free_pages = lifecycle.address_space_free_pool_pages();
        let key = (&mut *Runtime::memory_control_ptr(target)).validate_retained_ordinary_creator(
            lifecycle, active, starts[8].process, request.caller_local_la,
            LaunchOperationId::new(request.launch).unwrap(),
            Some((AssemblyRevision::new(request.assembly_revision).unwrap(),
                PackageInstanceId::new(request.package_instance).unwrap())),
            Deadline::new(1004, 9)).unwrap();
        assert_eq!(Runtime::progress_retained_ordinary_creator_cancel(target, active, key + 1),
            Err(KernelStatus::StalePermit));
        for _ in 0..2 {
            let observed = Runtime::progress_retained_ordinary_creator_cancel(target, active, key).unwrap();
            assert_eq!(observed.phase, RetainedOrdinaryCreatorPhase::ConsumedNoCreator);
            assert!(observed.address_space.is_none());
            assert_eq!((&*Runtime::lifecycle_ptr(target)).address_space_free_pool_pages(), free_pages);
        }
    }
}
