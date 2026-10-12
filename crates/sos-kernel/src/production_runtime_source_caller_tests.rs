// Canonical nine-root runtime identity regression. Compiled only by the explicit Host feature.
use super::*;
use crate::ipc_core::{InvokeStartRequest, IpcAuthority, ReceiveResult};
use crate::lifecycle::CallerIdentityAccess;
use security::RevocationStamp;
mod approved { include!(env!("SCRIPTOS_M1_MACHINE_MANIFEST_RS")); }

fn nine_ready() -> (Box<Runtime>, [StartFact; 9]) {
    let dir = std::path::PathBuf::from(std::env::var_os("SCRIPTOS_M1_SOURCE_ARTIFACT_DIR").expect("existing M1 artifacts"));
    // Opaque original producer input is consumed only by the original compiled parser.
    let source = std::fs::read(dir.join("source.bin")).unwrap();
    let digest: [u8; 32] = std::fs::read(dir.join("source-digest.bin")).unwrap().try_into().unwrap();
    let mut storage = Box::<Runtime>::new_uninit();
    let target = storage.as_mut_ptr();
    unsafe { Runtime::init_in_place(target, Publication::new()); }
    let owner = unsafe { storage.assume_init() };
    let starts = unsafe { crate::boot_generation::tests::m1_caller::ready(
        target, approved::manifest(), &source, &digest) };
    (owner, starts)
}

unsafe fn received(target: *mut Runtime, starts: [StartFact; 9], live: InvocationRequest, caller_index: usize)
    -> (RawHandle, ObjectRef, RawHandle)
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
    match ipc.commit_bounded_receive(provider, objects, prepared) {
        ReceiveResult::Delivered { reply, call, .. } => {
            assert_eq!(call, started.call);
            (reply, caller.resolve(started.invocation, HandleType::Invocation, security::Rights::NONE).unwrap().object, started.invocation)
        }
        other => panic!("actual MM receive: {other:?}"),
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
