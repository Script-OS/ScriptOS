//! Finite result-validator tests in the actual production aggregate. The three-root bundle,
//! Source birth seam, content and HS transport are fixtures. Its seed root is a keeper test
//! input, not Package7; there is no received MM Reply or public factory admission here.

extern crate std;
#[cfg(feature = "source-caller-host")]
mod caller { include!("production_runtime_source_caller_tests.rs"); }
use std::boxed::Box;

use super::*;
use crate::{
    capability::{abort_result_attachments, prepare_result_attachments, ObjectAccess, TransferRequest},
    lifecycle::NoopPublication,
    objects::{PackageKeeper, SourceCreation, SourceGatewayAction, SourceId},
};
use security::{GrantBounds, GrantCeiling};
use shared::{package_catalog_service::NodePublication, package_manifest::ObjectKind,
    sealed_object::PERMISSION_READ, device_gateway::WorkspaceResourceIdentity,
    kernel_abi::TransferMode};

type Publication = NoopPublication<PRODUCTION_PROCESS_SLOTS, MAX_HANDLES_PER_PROCESS>;
type Runtime = ProductionRuntimeAuthority<Publication>;

fn content() -> ContentBinding {
    let mut hash = blake3::Hasher::new();
    hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    hash.update(&1u64.to_le_bytes());
    hash.update(&[0x7a]);
    ContentBinding { store_id: [1; 32], publication: NodePublication {
        revision: [2; 32], winner_record_id: [3; 32], ref_sequence: 4,
    }, trust_epoch: 5, object_index: 0, kind: ObjectKind::Content,
        object_hash: *hash.finalize().as_bytes(), byte_length: 1,
        maximum_permissions: PERMISSION_READ }
}

fn ready() -> (Box<Runtime>, [StartFact; 3]) {
    let mut storage = Box::<Runtime>::new_uninit();
    let target = storage.as_mut_ptr();
    unsafe { Runtime::init_in_place(target, Publication::new()); }
    let owner = unsafe { storage.assume_init() };
    let starts = unsafe { crate::boot_generation::tests::prepare_formal_ready_mm_runtime_with_source_selector(
        target, 3, true) };
    (owner, starts)
}

unsafe fn sealed(target: *mut Runtime, starts: [StartFact; 3]) ->
    (SourceId, RawHandle, SourceCreation, impl Fn() -> usize)
{
    unsafe { sealed_with_deadline(target, starts, Deadline::new(2000, 9)) }
}

unsafe fn sealed_with_deadline(target: *mut Runtime, starts: [StartFact; 3], deadline: Deadline) ->
    (SourceId, RawHandle, SourceCreation, impl Fn() -> usize)
{
    // The single test gate projects only disjoint original owners, exactly as production does.
    let ledger = &*Runtime::boot_generation_ptr(target);
    let life = &mut *Runtime::lifecycle_ptr(target);
    let control = &mut *Runtime::memory_control_ptr(target);
    let objects = &mut *Runtime::objects_ptr(target);
    let resident = (&mut *Runtime::resident_ptr(target)).authority_mut().unwrap();
    let active = ledger.retained_mm_memory_control_fact().unwrap();
    assert_eq!(active.start(), starts[1]);
    ledger.validate_active_memory_control(active).unwrap();
    let keeper = PackageKeeper { process: starts[2].process,
        lifecycle_epoch: starts[2].lifecycle_epoch };
    let workspace = WorkspaceResourceIdentity::new(1, 1).unwrap();
    let creation = control.source_creation_for_test(active, keeper, workspace, content());
    let id = control.reserve_source_producer(active, life, objects, creation, workspace,
        |fact| ledger.validate_active_memory_control(fact)).unwrap();
    let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
    objects.drive_source_cache(id, SourceGatewayAction::Provision, resident, &mut gateway).unwrap();
    control.settle_source_prepare_barrier(objects, id).unwrap();
    objects.drive_source_cache(id, SourceGatewayAction::Write { page_index: 0, bytes: &[0x7a] },
        resident, &mut gateway).unwrap();
    let grant = GrantCeiling::new(GrantBounds::new(
        security::Rights::from_bits(shared::sealed_object::SOURCE_RIGHT_READ),
        deadline, content().page_count(), 0), id.revocation());
    let handle = objects.seal_source_into(id, life.live_handles(starts[1].process).unwrap(),
        grant, resident, &mut gateway).unwrap();
    (id, handle, creation, move || physical.borrow().calls.len())
}

fn request(creation: SourceCreation) -> InvocationRequest {
    InvocationRequest { expected_interface_revision: shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        operation: shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE,
        inline_count: 2, inline: [1, creation.residency.operation_id],
        descriptor_word_count: 0, descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
        attachment_count: 0 }
}

unsafe fn state(target: *mut Runtime, starts: [StartFact; 3], id: SourceId)
    -> impl PartialEq + core::fmt::Debug
{
    let life = &*Runtime::lifecycle_ptr(target);
    let ledger = &*Runtime::boot_generation_ptr(target);
    let control = &*Runtime::memory_control_ptr(target);
    let objects = &*Runtime::objects_ptr(target);
    let active = ledger.retained_mm_memory_control_fact().unwrap();
    // The next original creation projects all consumed namespace bounds; no business charges
    // are manufactured by this fixture. Source pending/creation/phase stay in their real owner.
    ([life.process_handle_table(starts[0].process).unwrap().snapshot_id(),
      life.process_handle_table(starts[1].process).unwrap().snapshot_id(),
      life.process_handle_table(starts[2].process).unwrap().snapshot_id()],
     ledger.health().unwrap(), control.active_fact(active.object(), starts[1]).unwrap(),
     control.pending_source_for_test(),
     control.source_creation_for_test(active, PackageKeeper { process: starts[2].process,
         lifecycle_epoch: starts[2].lifecycle_epoch }, WorkspaceResourceIdentity::new(1, 1).unwrap(), content()),
     objects.source_creation(id).unwrap(), objects.source_observation(id).unwrap(),
     objects.source_factory_state(id).unwrap(), objects.source_business_pending(id).unwrap())
}

#[test]
fn source_result_actual_control_keeper_and_deadline_rejections_are_effect_free() {
    let (mut owner, starts) = ready();
    let target = owner.as_mut() as *mut Runtime;
    let (id, _, creation, calls) = unsafe { sealed(target, starts) };
    let good = request(creation);
    let now = Deadline::new(1002, 9);
    assert!(matches!(unsafe { Runtime::validate_source_result(target, starts[1].process,
        starts[2], good, now) }.unwrap(), FormalMmDelegatedResultProof::Source { .. }));
    // GrantCeiling has an inclusive deadline; expiry starts at the next tick.
    assert!(unsafe { Runtime::validate_source_result(target, starts[1].process,
        starts[2], good, Deadline::new(2000, 9)) }.is_ok());
    for case in 0..6 {
        let mut provider = starts[1].process;
        let mut caller = starts[2];
        let mut invalid = good;
        let mut at = now;
        let expected = match case {
            0 => { provider = starts[0].process; KernelStatus::WrongHandleType }
            1 => { caller = starts[0]; KernelStatus::StalePermit }
            2 => { caller.lifecycle_epoch = crate::lifecycle::LifecycleEpoch::new(
                caller.lifecycle_epoch.raw() + 1).unwrap(); KernelStatus::StalePermit }
            3 => { invalid.inline[1] += 1; KernelStatus::StalePermit }
            4 => { at.ticks = 2001; KernelStatus::DeadlineExceeded }
            5 => { at.clock_epoch += 1; KernelStatus::ClockEpochMismatch }
            _ => unreachable!(),
        };
        let before = unsafe { state(target, starts, id) };
        let call_count = calls();
        assert_eq!(unsafe { Runtime::validate_source_result(target, provider, caller, invalid, at) },
            Err(expected), "Source result admission boundary {case}");
        assert_eq!(unsafe { state(target, starts, id) }, before);
        assert_eq!(calls(), call_count);
    }
}

#[test]
fn source_result_current_grant_rejects_fault_injected_rights_budget_and_stamp() {
    for case in 0..3 {
        let (mut owner, starts) = ready();
        let target = owner.as_mut() as *mut Runtime;
        let (id, handle, creation, calls) = unsafe { sealed(target, starts) };
        let request = request(creation);
        let now = Deadline::new(1002, 9);
        let FormalMmDelegatedResultProof::Source { source_capability, .. } = unsafe {
            Runtime::validate_source_result(target, starts[1].process, starts[2], request, now)
        }.unwrap() else { panic!("actual occupied Source baseline"); };
        let mut grant = source_capability.grant;
        match case {
            0 => grant.bounds.rights = security::Rights::NONE,
            1 => grant.bounds.operation_budget_ceiling = 0,
            2 => grant.revocation.epoch += 1,
            _ => unreachable!(),
        }
        // Explicit faulty-capability fixture: release the original local reference, retain
        // exactly one from the live Source owner, and put that reference in its same MM table.
        // No production grant mutation or Source revocation lifecycle is claimed.
        unsafe {
            let objects = &mut *Runtime::objects_ptr(target);
            let table = (&mut *Runtime::lifecycle_ptr(target)).live_handles(starts[1].process).unwrap();
            table.close(handle, objects).unwrap();
            objects.retain(id.object()).unwrap();
            table.issue(id.object(), grant).unwrap();
        }
        let before = unsafe { state(target, starts, id) };
        let call_count = calls();
        assert_eq!(unsafe { Runtime::validate_source_result(target, starts[1].process,
            starts[2], request, now) }, Err(KernelStatus::OperationDenied));
        assert_eq!(unsafe { state(target, starts, id) }, before);
        assert_eq!(calls(), call_count);
    }
}

#[test]
fn source_result_prepared_phase_rechecks_original_escrow_proof_and_aborts_exactly() {
    let (mut owner, starts) = ready();
    let target = owner.as_mut() as *mut Runtime;
    let (id, handle, creation, calls) = unsafe { sealed(target, starts) };
    let request = request(creation);
    let now = Deadline::new(1002, 9);
    let proof = unsafe { Runtime::validate_source_result(target, starts[1].process,
        starts[2], request, now) }.unwrap();
    let before_prepare = unsafe { state(target, starts, id) };
    // The table-operation selector is synthetic; no received Reply/Invocation is claimed.
    let invocation = ObjectRef::new(HandleType::Invocation, 30, 1).unwrap();
    unsafe {
        let life = &mut *Runtime::lifecycle_ptr(target);
        let (provider, caller) = life.live_tables_mut(starts[1].process, starts[2].process).unwrap();
        let transfer = TransferRequest { source: handle, mode: TransferMode::Move,
            requested: GrantBounds::new(security::Rights::NONE, Deadline::new(0, 0), 0, 0) };
        assert_eq!(prepare_result_attachments(provider, caller, &[transfer], invocation,
            &mut *Runtime::objects_ptr(target), now), Ok(1));
    }
    assert_eq!(unsafe { Runtime::revalidate_source_result(target, starts[1].process,
        starts[2], request, now, invocation, proof) }, Ok(proof));
    for case in 0..6 {
        let mut operation = invocation;
        let mut at = now;
        let FormalMmDelegatedResultProof::Source { mut source_handle, mut source_capability } = proof
            else { panic!("Source proof"); };
        let expected = match case {
            0 => { operation.generation += 1; KernelStatus::StalePermit }
            1 => { let parts = source_handle.decode().unwrap(); source_handle = RawHandle::new(
                parts.slot, parts.generation + 1, parts.kind).unwrap(); KernelStatus::StalePermit }
            2 => { source_capability.grant.revocation.epoch += 1; KernelStatus::StalePermit }
            3 => { source_capability.object.generation += 1; KernelStatus::StalePermit }
            4 => { at.ticks = 2001; KernelStatus::DeadlineExceeded }
            5 => { at.clock_epoch += 1; KernelStatus::ClockEpochMismatch }
            _ => unreachable!(),
        };
        let before = unsafe { state(target, starts, id) };
        let call_count = calls();
        let invalid = FormalMmDelegatedResultProof::Source { source_handle, source_capability };
        assert_eq!(unsafe { Runtime::revalidate_source_result(target, starts[1].process,
            starts[2], request, at, operation, invalid) }, Err(expected));
        assert_eq!(unsafe { state(target, starts, id) }, before);
        assert_eq!(calls(), call_count);
    }
    unsafe {
        let life = &mut *Runtime::lifecycle_ptr(target);
        let (provider, caller) = life.live_tables_mut(starts[1].process, starts[2].process).unwrap();
        assert_eq!(abort_result_attachments(provider, caller, invocation,
            &mut *Runtime::objects_ptr(target)), Ok(1));
    }
    assert_eq!(unsafe { state(target, starts, id) }, before_prepare);
    assert_eq!(unsafe { Runtime::validate_source_result(target, starts[1].process,
        starts[2], request, now) }, Ok(proof));
}
