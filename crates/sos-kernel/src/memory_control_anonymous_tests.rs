extern crate std;
use super::*;
use crate::lifecycle::{
    anonymous_test_freeze as freeze, anonymous_test_live, anonymous_test_publish,
    anonymous_test_request, testutil, NoopPublication,
};
use shared::kernel_abi::{AbsoluteDeadline, CapInvokeControl, VirtualLayoutReservationId};

type Life = StartCommitAuthority<2, 2, 2, 4, 2, 2, NoopPublication, 34>;
type Resident = ResidentPageAuthority<8, 2>;
fn resident() -> Resident {
    Resident::new(crate::fault::ResidentCapabilityKey::for_test())
}
type Fault = FaultDispatchAuthority<2, 2, { crate::lifecycle::MAX_LAYOUT_MAPPINGS }>;
const REGISTRY: [u8; 32] = [0x42; 32];

#[test]
fn unarmed_reserve_publication_and_preserve_keep_original_identity_and_fault_gate() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::publish_live_layouts_into_fault(&life, Fault::unarmed());
    let mut resident = resident();
    let vm = crate::lifecycle::anonymous_test_vm_capacity(&life);
    let mapping = crate::lifecycle::MappingId::new(u64::from(request.mapping_id)).unwrap();
    let mut wire = None;
    let prepared = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            request,
            workspace(),
            |action, found| {
                assert_eq!(action, WorkspaceMemoryAction::Prepare);
                assert_eq!(found.operation_id, request.operation_id);
                wire = Some(found);
                Ok(MemoryOperationState::Prepared)
            },
        )
        .unwrap();
    assert_eq!(prepared.state, MemoryOperationState::Prepared);
    assert_eq!(
        control.anonymous_import.unwrap().last_operation_id,
        request.operation_id
    );
    assert_eq!(control.anonymous_operations.iter().flatten().count(), 1);
    assert_eq!(
        fault.published_view_observation(start.address_space, mapping),
        Err(KernelStatus::InvalidHandle)
    );
    let committed = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Commit,
                ..request
            },
            workspace(),
            |action, found| {
                assert_eq!(action, WorkspaceMemoryAction::Commit);
                assert_eq!(Some(found), wire);
                Ok(MemoryOperationState::Committed)
            },
        )
        .unwrap();
    assert_eq!(committed.state, MemoryOperationState::Committed);
    let record = control
        .committed_anonymous_layout_to_publish(request.operation_id)
        .unwrap()
        .unwrap();
    anonymous_test_publish(&life, &mut fault, record);
    assert_eq!(
        fault
            .published_view_observation(start.address_space, mapping)
            .unwrap()
            .state,
        crate::fault::MappingViewState::Reserved
    );
    assert_eq!(crate::lifecycle::anonymous_test_vm_capacity(&life), vm);
    assert_eq!(fault.preflight_boot_key_install(), Ok(()));
    let thread = crate::wait::ThreadKey::new(start.thread.slot, start.thread.generation).unwrap();
    assert_eq!(
        fault.dispatch_fault(
            thread,
            request.gva,
            0,
            crate::fault::AccessKind::Write,
            crate::fault::FaultKind::NotPresent,
            false,
        ),
        crate::fault::DispatchDecision::Rejected(crate::fault::FaultRejectReason::ReplyKeyUnarmed)
    );
    assert_eq!(fault.address_space_pending(start.address_space), Ok(0));
    assert_eq!(
        fault.fault_state(thread),
        Ok(crate::fault::FaultWaitPhase::Bound)
    );
    // Explicit Preserve installs its committed range through the production resident/VM gate.
    // It does not authenticate, deliver or complete a fault.
    let preserve = MemoryControlAnonymousRequest {
        operation_id: request.operation_id + 1,
        method: MemoryControlAnonymousMethod::Preserve,
        ..request
    };
    for (action, state) in [
        (
            WorkspaceMemoryAction::Prepare,
            MemoryOperationState::Prepared,
        ),
        (
            WorkspaceMemoryAction::Commit,
            MemoryOperationState::Committed,
        ),
    ] {
        let result = transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            MemoryControlAnonymousRequest { action, ..preserve },
            Ok(state),
        )
        .unwrap();
        assert_eq!(result.state, state);
    }
    for _ in 0..2 {
        control
            .materialize_committed_preserve_range(
                &mut life,
                &fault,
                &mut resident,
                generation(),
                |_| Ok(()),
                preserve.operation_id,
                preserve_materialization_step,
            )
            .unwrap();
    }
    for gva in (preserve.gva..preserve.gva + preserve.length).step_by(crate::vm::PAGE_SIZE as usize)
    {
        let selected = control
            .committed_anonymous_page(&life, &resident, generation(), start, gva, |_| Ok(()))
            .unwrap();
        assert_eq!(
            resident.backing_operation(selected.page()),
            Some(preserve.operation_id)
        );
    }
    assert_eq!(fault.preflight_boot_key_install(), Ok(()));
    assert_eq!(fault.address_space_pending(start.address_space), Ok(0));
}

#[test]
fn unarmed_invalid_layout_is_still_a_definitive_rejection() {
    let (mut control, mut life, _start, request) = setup();
    let mut fault = testutil::publish_live_layouts_into_fault(&life, Fault::unarmed());
    let mut resident = resident();
    let bad = MemoryControlAnonymousRequest {
        mapping_epoch: request.mapping_epoch + 1,
        ..request
    };
    let rejected = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            bad,
            workspace(),
            |_, _| panic!("stale layout reached HS"),
        )
        .unwrap();
    assert_eq!(
        (rejected.state, rejected.rejection),
        (MemoryOperationState::Aborted, KernelStatus::StalePermit)
    );
    assert_eq!(
        control.anonymous_import.unwrap().last_operation_id,
        request.operation_id
    );
    assert_eq!(fault.preflight_boot_key_install(), Ok(()));
}

#[test]
fn unarmed_target_exit_cannot_be_revived_by_later_arm() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::publish_live_layouts_into_fault(&life, Fault::unarmed());
    let mut resident = resident();
    freeze(&mut life, &mut fault, start);
    fault
        .arm(crate::fault::FaultCapabilityKey::for_test())
        .unwrap();
    let rejected = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            request,
            workspace(),
            |_, _| panic!("exited target reached HS"),
        )
        .unwrap();
    assert_eq!(rejected.state, MemoryOperationState::Aborted);
    // start_fact admits only Live; D90 has already removed the current StartFact.
    assert_eq!(rejected.rejection, KernelStatus::InvalidHandle);
    assert!(control
        .anonymous_operations
        .iter()
        .flatten()
        .all(|op| op.projection.is_none()));
}

#[test]
fn absent_terminal_ack_retires_locally_without_reopening_operation_or_identity() {
    let (mut control, mut life, _start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    let aborted = transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        request,
        Err(WorkspaceMemoryExchangeFailure::NotSent(
            KernelStatus::DeadlineExceeded,
        )),
    )
    .unwrap();
    assert_eq!(aborted.state, MemoryOperationState::Aborted);
    assert!(control.anonymous_operations[0].unwrap().workspace.is_none());
    let ack = MemoryControlAnonymousRequest {
        action: WorkspaceMemoryAction::Acknowledge,
        ..request
    };
    let result = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            ack,
            workspace(),
            |_, _| panic!("proven-absent operation reached HS"),
        )
        .unwrap();
    assert_eq!(result.state, MemoryOperationState::Acknowledged);
    assert_eq!(result.refunded_resident_pages, 0);
    assert!(control.anonymous_operations.iter().all(Option::is_none));
    let bounds = control.anonymous_import.unwrap();
    let old_ack = transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        ack,
        Err(WorkspaceMemoryExchangeFailure::Uncertain),
    )
    .unwrap();
    assert_eq!(old_ack, acknowledged_observation(request.operation_id, 0));
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            request,
            Ok(MemoryOperationState::Prepared)
        ),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            MemoryControlAnonymousRequest {
                operation_id: 999,
                ..ack
            },
            Ok(MemoryOperationState::Acknowledged)
        ),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(control.anonymous_import, Some(bounds));
    // A new operation cannot use the forgotten original object or mapping namespace.
    let reused = transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        MemoryControlAnonymousRequest {
            operation_id: request.operation_id + 1,
            ..request
        },
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    assert_eq!(
        (reused.state, reused.rejection),
        (MemoryOperationState::Aborted, KernelStatus::StalePermit)
    );
}

#[test]
fn prepared_ack_and_changed_exact_key_never_retire_or_touch_hs() {
    let (mut control, mut life, _start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        request,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    let retained = control.anonymous_operations;
    for (request, expected) in [
        (
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Acknowledge,
                ..request
            },
            KernelStatus::WrongState,
        ),
        (
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Acknowledge,
                mapping_id: request.mapping_id + 1,
                ..request
            },
            KernelStatus::StalePermit,
        ),
    ] {
        assert_eq!(
            control.transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                request,
                workspace(),
                |_, _| panic!("invalid ACK reached HS")
            ),
            Err(expected)
        );
        assert_eq!(control.anonymous_operations, retained);
    }
}

#[test]
fn acknowledged_live_source_survives_until_decommit_then_drains_lost_ack() {
    let (mut control, mut life, start, mut resident, preserve, mut fault) =
        committed_fault_fixture();
    let ack = MemoryControlAnonymousRequest {
        action: WorkspaceMemoryAction::Acknowledge,
        ..preserve
    };
    let acknowledged = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            ack,
            workspace(),
            |_, _| panic!("live source must remain at HS"),
        )
        .unwrap();
    assert_eq!(acknowledged.state, MemoryOperationState::Acknowledged);
    assert!(
        control.anonymous_operations[1]
            .unwrap()
            .upstream_acknowledged
    );
    assert!(control
        .committed_anonymous_page(&life, &resident, generation(), start, preserve.gva, |_| Ok(
            ()
        ))
        .is_ok());
    let discard = MemoryControlAnonymousRequest {
        operation_id: 9,
        method: MemoryControlAnonymousMethod::Decommit,
        ..preserve
    };
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        discard,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        MemoryControlAnonymousRequest {
            action: WorkspaceMemoryAction::Commit,
            ..discard
        },
        Ok(MemoryOperationState::Committed),
    )
    .unwrap();
    assert_eq!(
        control.anonymous_operations[1].unwrap().phase,
        AnonymousPhase::Released
    );
    let discard_ack = MemoryControlAnonymousRequest {
        action: WorkspaceMemoryAction::Acknowledge,
        ..discard
    };
    let before = control.anonymous_operations;
    assert_eq!(
        control.transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            discard_ack,
            workspace(),
            |action, wire| {
                assert_eq!(action, WorkspaceMemoryAction::Acknowledge);
                assert_eq!(wire.operation_id, preserve.operation_id);
                Err(WorkspaceMemoryExchangeFailure::Uncertain)
            }
        ),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(control.anonymous_operations, before);
    assert_eq!(
        control.transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            discard_ack,
            workspace(),
            |action, wire| {
                assert_eq!(action, WorkspaceMemoryAction::Acknowledge);
                assert_eq!(wire.operation_id, preserve.operation_id);
                Ok(MemoryOperationState::Acknowledged)
            }
        ),
        Err(KernelStatus::WouldBlock)
    );
    assert!(control.anonymous_operations[1].is_none());
    assert_eq!(control.anonymous_operations[2], before[2]);
    assert_eq!(
        control
            .transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                discard_ack,
                workspace(),
                |action, wire| {
                    assert_eq!(action, WorkspaceMemoryAction::Acknowledge);
                    assert_eq!(wire.operation_id, discard.operation_id);
                    Ok(MemoryOperationState::Acknowledged)
                }
            )
            .unwrap()
            .state,
        MemoryOperationState::Acknowledged
    );
    assert!(control.anonymous_operations[2].is_none());
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            discard,
            Ok(MemoryOperationState::Committed)
        ),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            discard_ack,
            Err(WorkspaceMemoryExchangeFailure::Uncertain)
        )
        .unwrap()
        .lifecycle_epoch,
        0
    );
}

#[test]
fn repeated_decommit_ack_cycles_reuse_three_kernel_slots_beyond_capacity() {
    let (mut control, mut life, _start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    commit_virtual(&mut control, &mut life, &mut fault, &mut resident, request);
    let free = crate::lifecycle::anonymous_test_vm_capacity(&life);
    for cycle in 0..130 {
        let preserve = MemoryControlAnonymousRequest {
            operation_id: 8 + cycle * 2,
            method: MemoryControlAnonymousMethod::Preserve,
            ..request
        };
        let discard = MemoryControlAnonymousRequest {
            operation_id: 9 + cycle * 2,
            method: MemoryControlAnonymousMethod::Decommit,
            ..request
        };
        for operation in [preserve, discard] {
            transact(
                &mut control,
                &mut life,
                &mut fault,
                &mut resident,
                operation,
                Ok(MemoryOperationState::Prepared),
            )
            .unwrap();
            transact(
                &mut control,
                &mut life,
                &mut fault,
                &mut resident,
                MemoryControlAnonymousRequest {
                    action: WorkspaceMemoryAction::Commit,
                    ..operation
                },
                Ok(MemoryOperationState::Committed),
            )
            .unwrap();
        }
        assert!(control.anonymous_operations[3..]
            .iter()
            .all(Option::is_none));
        for operation in [preserve, discard] {
            assert_eq!(
                transact(
                    &mut control,
                    &mut life,
                    &mut fault,
                    &mut resident,
                    MemoryControlAnonymousRequest {
                        action: WorkspaceMemoryAction::Acknowledge,
                        ..operation
                    },
                    Ok(MemoryOperationState::Acknowledged)
                )
                .unwrap()
                .state,
                MemoryOperationState::Acknowledged
            );
            assert_eq!(
                transact(
                    &mut control,
                    &mut life,
                    &mut fault,
                    &mut resident,
                    operation,
                    Ok(MemoryOperationState::Prepared)
                ),
                Err(KernelStatus::StalePermit)
            );
        }
        assert!(control.anonymous_operations[1..]
            .iter()
            .all(Option::is_none));
        assert_eq!(crate::lifecycle::anonymous_test_vm_capacity(&life), free);
        assert_eq!(
            control.anonymous_import.unwrap().last_operation_id,
            discard.operation_id
        );
    }
}

#[test]
fn live_virtual_release_retains_unknown_result_and_requires_its_own_ack() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    commit_virtual(&mut control, &mut life, &mut fault, &mut resident, request);
    let projection = control.anonymous_operations[0].unwrap().projection.unwrap();
    let ack = MemoryControlAnonymousRequest {
        action: WorkspaceMemoryAction::Acknowledge,
        ..request
    };
    control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            ack,
            workspace(),
            |_, _| panic!("committed Virtual stays at HS"),
        )
        .unwrap();
    assert!(
        control.anonymous_operations[0]
            .unwrap()
            .upstream_acknowledged
    );
    let release = MemoryControlAnonymousRequest {
        action: WorkspaceMemoryAction::Release,
        ..request
    };
    assert_eq!(
        control.transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            release,
            workspace(),
            |action, wire| {
                assert_eq!(action, WorkspaceMemoryAction::Release);
                assert_eq!(wire.operation_id, request.operation_id);
                assert!(matches!(wire.method, MemoryMethod::VirtualReserve { .. }));
                Err(WorkspaceMemoryExchangeFailure::Uncertain)
            }
        ),
        Err(KernelStatus::WouldBlock)
    );
    let retained = control.anonymous_operations[0].unwrap();
    assert_eq!(retained.phase, AnonymousPhase::ReleasePending);
    assert!(!retained.upstream_acknowledged);
    assert_eq!(
        fault
            .retained_anonymous_view(start, projection.mapping())
            .unwrap()
            .state,
        crate::fault::MappingViewState::Closing
    );
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            ack,
            Ok(MemoryOperationState::Acknowledged)
        ),
        Err(KernelStatus::WrongState)
    );
    assert_eq!(control.anonymous_operations[0], Some(retained));
    let released = transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        release,
        Ok(MemoryOperationState::Released),
    )
    .unwrap();
    assert_eq!(released.state, MemoryOperationState::Released);
    assert_eq!(released.refunded_resident_pages, 0);
    assert!(fault
        .retained_anonymous_view(start, projection.mapping())
        .is_err());
    assert_eq!(
        control.transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            release,
            workspace(),
            |_, _| panic!("Released replay resent")
        ),
        Ok(released)
    );
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            ack,
            Err(WorkspaceMemoryExchangeFailure::Uncertain)
        ),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            release,
            Ok(MemoryOperationState::Committed)
        ),
        Ok(released)
    );
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            ack,
            Ok(MemoryOperationState::Acknowledged)
        )
        .unwrap()
        .state,
        MemoryOperationState::Acknowledged
    );
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            release,
            Ok(MemoryOperationState::Released)
        ),
        Err(KernelStatus::StalePermit)
    );
    let next = MemoryControlAnonymousRequest {
        operation_id: request.operation_id + 1,
        reservation: VirtualLayoutReservationId::new(
            request.reservation.slot(),
            request.reservation.generation() + 1,
        )
        .unwrap(),
        object: shared::boot_memory_import::BootMemoryImportIdentity {
            slot: request.object.slot + 1,
            ..request.object
        },
        mapping_id: request.mapping_id + 1,
        ..request
    };
    commit_virtual(&mut control, &mut life, &mut fault, &mut resident, next);
    assert!(life
        .committed_anonymous_layout(
            start,
            MemoryControlAnonymousRequest {
                method: MemoryControlAnonymousMethod::Preserve,
                ..next
            }
        )
        .is_ok());
}

#[test]
fn nonempty_live_release_rejects_only_this_attempt_and_keeps_original_source() {
    let (mut control, mut life, start, mut resident, preserve, mut fault) =
        committed_fault_fixture();
    let original = control.anonymous_operations[0].unwrap();
    let before = control.anonymous_operations;
    let rejection = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Release,
                ..original.request
            },
            workspace(),
            |_, _| panic!("nonempty reservation reached HS Release"),
        )
        .unwrap();
    assert_eq!(
        (rejection.state, rejection.rejection),
        (MemoryOperationState::Aborted, KernelStatus::OperationDenied)
    );
    assert_eq!(control.anonymous_operations, before);
    assert!(control
        .committed_anonymous_page(&life, &resident, generation(), start, preserve.gva, |_| Ok(
            ()
        ))
        .is_ok());
}

#[test]
fn live_release_unknown_can_finish_through_original_d90_journal() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    commit_virtual(&mut control, &mut life, &mut fault, &mut resident, request);
    let release = MemoryControlAnonymousRequest {
        action: WorkspaceMemoryAction::Release,
        ..request
    };
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            release,
            Err(WorkspaceMemoryExchangeFailure::Uncertain)
        ),
        Err(KernelStatus::WouldBlock)
    );
    control.release(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap());
    freeze(&mut life, &mut fault, start);
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |action, wire| {
                assert_eq!(action, WorkspaceMemoryAction::Release);
                assert_eq!(wire.operation_id, request.operation_id);
                Ok(MemoryOperationState::Released)
            }
        ),
        Ok(true)
    );
    assert!(!control.anonymous_exit_complete());
    assert_eq!(
        control.anonymous_operations[0].unwrap().phase,
        AnonymousPhase::Released
    );
    let retained = control.anonymous_operations;
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |action, _| {
                assert_eq!(action, WorkspaceMemoryAction::Acknowledge);
                Err(WorkspaceMemoryExchangeFailure::Uncertain)
            }
        ),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(control.anonymous_operations, retained);
    acknowledge_exited(&mut control, &mut life, &mut fault, &mut resident);
}

fn setup() -> (
    MemoryControlAuthority,
    Life,
    StartFact,
    MemoryControlAnonymousRequest,
) {
    setup_with(|_| {})
}

fn setup_with(change: impl FnMut(&mut crate::lifecycle::SealedLayout)) -> (
    MemoryControlAuthority, Life, StartFact, MemoryControlAnonymousRequest,
) {
    let (life, start) = anonymous_test_live(change);
    let request = anonymous_test_request(start);
    let mut control = MemoryControlAuthority::new();
    let object = control
        .mint(
            generation(),
            1,
            RootRoleId::new(2).unwrap(),
            start.process,
            start.lifecycle_epoch,
            start.address_space,
            REGISTRY,
            0,
            0,
        )
        .unwrap();
    let policy = BootMemoryImportPolicy {
        system_workspace_id: 20,
        ..crate::boot_generation::memory_policy_for_test()
    };
    control
        .stage_anonymous_import(object, policy, request.import_digest, 70, 8, 90, 0x7001)
        .unwrap();
    control.commit_initial_table_binding(object, HandleTable::<4>::new().snapshot_id());
    let activation = control.preflight_activate(object, start, REGISTRY).unwrap();
    control.commit_activate(activation);
    (control, life, start, request)
}
fn generation() -> BootGenerationId {
    BootGenerationId::new(7).unwrap()
}
fn workspace() -> Result<WorkspaceResourceIdentity, KernelStatus> {
    Ok(WorkspaceResourceIdentity::new(23, 29).unwrap())
}

fn transact<const RP: usize, const RA: usize>(
    control: &mut MemoryControlAuthority,
    life: &mut Life,
    fault: &mut Fault,
    resident: &mut ResidentPageAuthority<RP, RA>,
    request: MemoryControlAnonymousRequest,
    result: Result<MemoryOperationState, WorkspaceMemoryExchangeFailure>,
) -> Result<MemoryControlAnonymousObservation, KernelStatus> {
    control.transact_anonymous(
        life,
        fault,
        resident,
        generation(),
        request,
        workspace(),
        |_, _| result,
    )
}

pub(crate) fn transact_with_exchange<const RP: usize, const RA: usize>(
    control: &mut MemoryControlAuthority, life: &mut Life, fault: &mut Fault,
    resident: &mut ResidentPageAuthority<RP, RA>, request: MemoryControlAnonymousRequest,
    exchange: impl FnMut(WorkspaceMemoryAction, MemoryOperationRequest)
        -> Result<MemoryOperationState, WorkspaceMemoryExchangeFailure>,
) -> Result<MemoryControlAnonymousObservation, KernelStatus> {
    control.transact_anonymous(life, fault, resident, generation(), request, workspace(), exchange)
}

#[test]
fn real_placement_prepare_commit_preserve_replays_and_immutable_wire() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    let mut wire = None;
    let prepared = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            request,
            workspace(),
            |action, found| {
                assert_eq!(action, WorkspaceMemoryAction::Prepare);
                assert_eq!(found.machine_policy_epoch, 3);
                assert_eq!(found.boot_generation, 7);
                assert_eq!(found.logical_workspace_id, 20);
                assert_eq!(found.workspace, workspace().unwrap());
                assert_eq!(
                    found.range,
                    PageRange {
                        base_page: 0,
                        page_count: 2
                    }
                );
                wire = Some(found);
                Ok(MemoryOperationState::Prepared)
            },
        )
        .unwrap();
    assert_eq!(prepared.state, MemoryOperationState::Prepared);
    assert_eq!(prepared.lifecycle_epoch, start.lifecycle_epoch.raw());
    let commit = MemoryControlAnonymousRequest {
        action: WorkspaceMemoryAction::Commit,
        ..request
    };
    let committed = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            commit,
            Err(KernelStatus::ProviderDead),
            |action, found| {
                assert_eq!(action, WorkspaceMemoryAction::Commit);
                assert_eq!(Some(found), wire);
                Ok(MemoryOperationState::Committed)
            },
        )
        .unwrap();
    assert_eq!(committed.state, MemoryOperationState::Committed);
    let published = control
        .committed_anonymous_layout_to_publish(request.operation_id)
        .unwrap()
        .expect("committed Reserve must expose its layout for publication");
    anonymous_test_publish(&life, &mut fault, published);
    for action in [
        WorkspaceMemoryAction::Prepare,
        WorkspaceMemoryAction::Commit,
        WorkspaceMemoryAction::Observe,
        WorkspaceMemoryAction::Abort,
    ] {
        assert_eq!(
            control.transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                MemoryControlAnonymousRequest { action, ..request },
                workspace(),
                |_, _| panic!("terminal replay sent")
            ),
            Ok(committed)
        );
    }
    let preserve = MemoryControlAnonymousRequest {
        operation_id: 8,
        method: MemoryControlAnonymousMethod::Preserve,
        base_page: 1,
        page_count: 1,
        ..request
    };
    assert_eq!(
        life.committed_anonymous_layout(start, preserve).unwrap(),
        control.anonymous_operations[0].unwrap().projection.unwrap()
    );
    let preserved = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            preserve,
            workspace(),
            |_, found| {
                assert_eq!(found.method, MemoryMethod::PreserveCommit);
                assert_eq!(
                    found.range,
                    PageRange {
                        base_page: 1,
                        page_count: 1
                    }
                );
                Ok(MemoryOperationState::Prepared)
            },
        )
        .unwrap();
    assert_eq!(preserved.state, MemoryOperationState::Prepared);
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Commit,
                ..preserve
            },
            Ok(MemoryOperationState::Committed)
        )
        .unwrap()
        .state,
        MemoryOperationState::Committed
    );
}

#[test]
fn unknown_prepare_cannot_be_refunded_by_later_not_sent_or_generic_stale() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    for failure in [
        WorkspaceMemoryExchangeFailure::Uncertain,
        WorkspaceMemoryExchangeFailure::NotSent(KernelStatus::ProviderDead),
        WorkspaceMemoryExchangeFailure::Rejected(WorkspaceMemoryStatus::Stale),
    ] {
        assert_eq!(
            transact(
                &mut control,
                &mut life,
                &mut fault,
                &mut resident,
                request,
                Err(failure)
            ),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(
            life.prepare_anonymous_layout(&mut fault, start, request),
            Ok(control.anonymous_operations[0].unwrap().projection.unwrap())
        );
    }
    let next = MemoryControlAnonymousRequest {
        operation_id: 8,
        object: BootMemoryImportIdentity {
            slot: 71,
            ..request.object
        },
        mapping_id: 91,
        reservation: VirtualLayoutReservationId::new(1, 1).unwrap(),
        gva: 0x6000_0000,
        ..request
    };
    assert_eq!(
        control.transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            next,
            workspace(),
            |_, _| panic!("overtook unknown")
        ),
        Err(KernelStatus::WouldBlock)
    );
    let observation = transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        request,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    assert_eq!(observation.state, MemoryOperationState::Prepared);
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            next,
            Ok(MemoryOperationState::Prepared)
        )
        .unwrap()
        .state,
        MemoryOperationState::Prepared
    );
}

#[test]
fn proven_absent_prepare_closes_reissue_and_releases_only_original_placement() {
    for unknown in [false, true] {
        let (mut control, mut life, start, request) = setup();
        let mut fault = testutil::fault_for_live_layouts(&life);
        let mut resident = resident();
        if unknown {
            assert_eq!(
                transact(
                    &mut control,
                    &mut life,
                    &mut fault,
                    &mut resident,
                    request,
                    Err(WorkspaceMemoryExchangeFailure::Uncertain)
                ),
                Err(KernelStatus::WouldBlock)
            );
        }
        let aborted = transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            request,
            Err(WorkspaceMemoryExchangeFailure::Rejected(
                WorkspaceMemoryStatus::ResourceExhausted,
            )),
        )
        .unwrap();
        assert_eq!(aborted.state, MemoryOperationState::Aborted);
        assert_eq!(aborted.rejection, KernelStatus::ResourceExhausted);
        assert_eq!(
            control.transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                request,
                workspace(),
                |_, _| panic!("reissued rejected operation")
            ),
            Ok(aborted)
        );
        assert_eq!(
            life.prepare_anonymous_layout(&mut fault, start, request),
            Err(KernelStatus::StaleHandle)
        );
        let next = MemoryControlAnonymousRequest {
            operation_id: 8,
            object: BootMemoryImportIdentity {
                slot: 71,
                ..request.object
            },
            mapping_id: 91,
            reservation: VirtualLayoutReservationId::new(0, 2).unwrap(),
            ..request
        };
        assert_eq!(
            transact(
                &mut control,
                &mut life,
                &mut fault,
                &mut resident,
                next,
                Ok(MemoryOperationState::Prepared)
            )
            .unwrap()
            .state,
            MemoryOperationState::Prepared
        );
    }
}

#[test]
fn cancel_unknown_prepare_keeps_intent_until_exact_abort_and_preserve_abort_keeps_layout() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            request,
            Err(WorkspaceMemoryExchangeFailure::Uncertain)
        ),
        Err(KernelStatus::WouldBlock)
    );
    let abort = MemoryControlAnonymousRequest {
        action: WorkspaceMemoryAction::Abort,
        ..request
    };
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            abort,
            Ok(MemoryOperationState::Prepared)
        ),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            request,
            Err(WorkspaceMemoryExchangeFailure::NotSent(
                KernelStatus::ProviderDead
            ))
        ),
        Err(KernelStatus::WouldBlock)
    );
    let aborted = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            request,
            workspace(),
            |action, _| {
                assert_eq!(action, WorkspaceMemoryAction::Abort);
                Ok(MemoryOperationState::Aborted)
            },
        )
        .unwrap();
    assert_eq!(aborted.state, MemoryOperationState::Aborted);
    assert_eq!(
        life.prepare_anonymous_layout(&mut fault, start, request),
        Err(KernelStatus::StaleHandle)
    );
    let request = MemoryControlAnonymousRequest {
        operation_id: 8,
        mapping_id: 91,
        object: BootMemoryImportIdentity {
            slot: 71,
            ..request.object
        },
        reservation: VirtualLayoutReservationId::new(0, 2).unwrap(),
        ..request
    };
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        request,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        MemoryControlAnonymousRequest {
            action: WorkspaceMemoryAction::Commit,
            ..request
        },
        Ok(MemoryOperationState::Committed),
    )
    .unwrap();
    let preserve = MemoryControlAnonymousRequest {
        operation_id: 9,
        method: MemoryControlAnonymousMethod::Preserve,
        ..request
    };
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        preserve,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        MemoryControlAnonymousRequest {
            action: WorkspaceMemoryAction::Abort,
            ..preserve
        },
        Ok(MemoryOperationState::Aborted),
    )
    .unwrap();
    assert!(life.committed_anonymous_layout(start, preserve).is_ok());
}

#[test]
fn exited_target_aborts_before_commit_intent_but_recovers_an_unknown_commit() {
    for sent_commit in [false, true] {
        let (mut control, mut life, start, request) = setup();
        let mut fault = testutil::fault_for_live_layouts(&life);
        let mut resident = resident();
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            request,
            Ok(MemoryOperationState::Prepared),
        )
        .unwrap();
        let commit = MemoryControlAnonymousRequest {
            action: WorkspaceMemoryAction::Commit,
            ..request
        };
        if sent_commit {
            assert_eq!(
                transact(
                    &mut control,
                    &mut life,
                    &mut fault,
                    &mut resident,
                    commit,
                    Err(WorkspaceMemoryExchangeFailure::Uncertain)
                ),
                Err(KernelStatus::WouldBlock)
            );
        }
        freeze(&mut life, &mut fault, start);
        let result = control
            .transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                commit,
                workspace(),
                |action, _| {
                    assert_eq!(
                        action,
                        if sent_commit {
                            WorkspaceMemoryAction::Commit
                        } else {
                            WorkspaceMemoryAction::Abort
                        }
                    );
                    Ok(if sent_commit {
                        MemoryOperationState::Committed
                    } else {
                        MemoryOperationState::Aborted
                    })
                },
            )
            .unwrap();
        assert_eq!(result.lifecycle_epoch, start.lifecycle_epoch.raw());
        if sent_commit {
            assert_eq!(result.state, MemoryOperationState::Committed);
            assert!(life
                .exited_runtime_layout_to_reclaim(generation(), start.address_space)
                .is_err());
        } else {
            assert_eq!(result.rejection, KernelStatus::ProcessExiting);
            assert_eq!(
                life.exited_runtime_layout_to_reclaim(generation(), start.address_space),
                Ok(None)
            );
        }
    }
}

#[test]
fn same_operation_cannot_change_any_selector_and_precheck_failures_are_terminal() {
    let (mut control, mut life, _, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        request,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    let original = request.to_words().unwrap();
    for index in 1..15 {
        let mut changed = original;
        // Alter selectors without introducing an action-only change.
        changed[index] ^= if index == 6 {
            1
        } else if index == 7 || index == 8 {
            4096
        } else {
            1
        };
        if let Ok(changed) = MemoryControlAnonymousRequest::decode(&changed) {
            assert_eq!(
                control.transact_anonymous(
                    &mut life,
                    &mut fault,
                    &mut resident,
                    generation(),
                    changed,
                    workspace(),
                    |_, _| panic!("changed request sent")
                ),
                Err(KernelStatus::StalePermit)
            );
        }
    }
    let stale = MemoryControlAnonymousRequest {
        operation_id: 8,
        ..request
    };
    let rejected = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            stale,
            workspace(),
            |_, _| panic!("reused imported ids"),
        )
        .unwrap();
    assert_eq!(rejected.state, MemoryOperationState::Aborted);
    assert_eq!(rejected.lifecycle_epoch, 0);
    assert_eq!(
        control.transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            stale,
            workspace(),
            |_, _| panic!()
        ),
        Ok(rejected)
    );
}

#[test]
fn journal_capacity_never_discards_tombstones_and_cannot_mutate_placement() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    for index in 0..ANONYMOUS_OPERATION_CAPACITY {
        let failed = MemoryControlAnonymousRequest {
            operation_id: index as u64 + 1,
            object: BootMemoryImportIdentity {
                slot: 1,
                ..request.object
            },
            ..request
        };
        let result = control
            .transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                failed,
                workspace(),
                |_, _| panic!(),
            )
            .unwrap();
        assert_eq!(result.state, MemoryOperationState::Aborted);
    }
    assert_eq!(
        control.transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            MemoryControlAnonymousRequest {
                operation_id: 129,
                ..request
            },
            workspace(),
            |_, _| panic!()
        ),
        Err(KernelStatus::ResourceExhausted)
    );
    assert!(life
        .prepare_anonymous_layout(&mut fault, start, request)
        .is_ok());
    std::println!(
        "MemoryControl={} anonymous_entry={} journal={} bytes",
        core::mem::size_of::<MemoryControlAuthority>(),
        core::mem::size_of::<Option<AnonymousOperation>>(),
        core::mem::size_of::<Option<AnonymousOperation>>() * ANONYMOUS_OPERATION_CAPACITY
    );
}

#[test]
fn dispatch_enforces_exact_active_capability_grant_ledger_and_descriptor_before_transport() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    let object = ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap();
    let mut objects = ObjectAuthority::<8, 256, 1, 1>::new();
    let mut table = HandleTable::<8>::new();
    let grant = |rights, budget, revocation| {
        GrantCeiling::new(
            GrantBounds {
                rights,
                deadline: Deadline::new(150, 3),
                operation_budget_ceiling: budget,
                delegation_depth: 0,
            },
            revocation,
        )
    };
    let right = Rights::from_bits(shared::kernel_abi::MEMORY_CONTROL_RIGHT_TRANSACT_ANONYMOUS);
    let handle = table
        .issue(
            object,
            grant(right, 2, control.current_revocation(object).unwrap()),
        )
        .unwrap();
    let mut bytes = [0; 120];
    for (i, word) in request.to_words().unwrap().iter().enumerate() {
        bytes[i * 8..i * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    let buffer = objects.mint_buffer(&bytes).unwrap();
    let descriptor = table
        .issue(
            buffer,
            grant(BUFFER_READ, 0, objects.current_revocation(buffer).unwrap()),
        )
        .unwrap();
    let invoke = CapInvokeRequest {
        target: handle,
        descriptor,
        control: CapInvokeControl::new(
            shared::kernel_abi::MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS,
            InvokeMode::Blocking,
            0,
            0,
        )
        .unwrap(),
        deadline: AbsoluteDeadline::new(100, 3),
        inline_words: [0, 0],
    };
    let wrong = StartFact {
        start_commit_sequence: start.start_commit_sequence + 1,
        ..start
    };
    for current in [wrong, start] {
        let result = control.dispatch_anonymous(
            &mut life,
            current,
            &table,
            &objects,
            &mut fault,
            &mut resident,
            invoke,
            Deadline::new(50, 3),
            |_| Err(KernelStatus::StalePermit),
            workspace(),
            |_, _| panic!("unvalidated authority"),
        );
        assert_eq!(result.words[0], KernelStatus::StalePermit as u64);
        assert!(control.anonymous_operations.iter().all(Option::is_none));
    }
    let narrow = table
        .issue(
            object,
            grant(
                Rights::from_bits(1),
                2,
                control.current_revocation(object).unwrap(),
            ),
        )
        .unwrap();
    let limited = table
        .issue(
            object,
            grant(right, 1, control.current_revocation(object).unwrap()),
        )
        .unwrap();
    for target in [narrow, limited] {
        let result = control.dispatch_anonymous(
            &mut life,
            start,
            &table,
            &objects,
            &mut fault,
            &mut resident,
            CapInvokeRequest { target, ..invoke },
            Deadline::new(50, 3),
            |_| Ok(()),
            workspace(),
            |_, _| panic!("bad grant sent"),
        );
        assert_ne!(result.words[0], KernelStatus::Success as u64);
        assert!(control.anonymous_operations.iter().all(Option::is_none));
    }
    let truncated = objects.mint_buffer(&bytes[..112]).unwrap();
    let truncated_handle = table
        .issue(
            truncated,
            grant(
                BUFFER_READ,
                0,
                objects.current_revocation(truncated).unwrap(),
            ),
        )
        .unwrap();
    for invalid in [
        CapInvokeRequest {
            descriptor: truncated_handle,
            ..invoke
        },
        CapInvokeRequest {
            inline_words: [1, 0],
            ..invoke
        },
        CapInvokeRequest {
            deadline: AbsoluteDeadline::new(49, 3),
            ..invoke
        },
        CapInvokeRequest {
            deadline: AbsoluteDeadline::new(100, 4),
            ..invoke
        },
    ] {
        let result = control.dispatch_anonymous(
            &mut life,
            start,
            &table,
            &objects,
            &mut fault,
            &mut resident,
            invalid,
            Deadline::new(50, 3),
            |_| Ok(()),
            workspace(),
            |_, _| panic!("malformed invocation sent"),
        );
        assert_ne!(result.words[0], KernelStatus::Success as u64);
        assert!(control.anonymous_operations.iter().all(Option::is_none));
    }
    let result = control.dispatch_anonymous(
        &mut life,
        start,
        &table,
        &objects,
        &mut fault,
        &mut resident,
        invoke,
        Deadline::new(50, 3),
        |_| Ok(()),
        workspace(),
        |_, _| Ok(MemoryOperationState::Prepared),
    );
    assert_eq!(result.words[0], KernelStatus::Success as u64);
    assert_eq!(
        MemoryControlAnonymousObservation::from_result_words(result.words[1..].try_into().unwrap())
            .unwrap()
            .state,
        MemoryOperationState::Prepared
    );
    control.release(object);
    let retained = control.anonymous_operations;
    let result = control.dispatch_anonymous(
        &mut life,
        start,
        &table,
        &objects,
        &mut fault,
        &mut resident,
        invoke,
        Deadline::new(50, 3),
        |_| Ok(()),
        workspace(),
        |_, _| panic!("Revoking sent"),
    );
    assert_ne!(result.words[0], KernelStatus::Success as u64);
    assert_eq!(control.anonymous_operations, retained);
}

fn commit_virtual<const RP: usize, const RA: usize>(
    control: &mut MemoryControlAuthority,
    life: &mut Life,
    fault: &mut Fault,
    resident: &mut ResidentPageAuthority<RP, RA>,
    request: MemoryControlAnonymousRequest,
) {
    transact(
        control,
        life,
        fault,
        resident,
        request,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    transact(
        control,
        life,
        fault,
        resident,
        MemoryControlAnonymousRequest {
            action: WorkspaceMemoryAction::Commit,
            ..request
        },
        Ok(MemoryOperationState::Committed),
    )
    .unwrap();
    let record = control
        .committed_anonymous_layout_to_publish(request.operation_id)
        .unwrap()
        .expect("committed Reserve must expose its layout for publication");
    anonymous_test_publish(life, fault, record);
}

#[test]
fn preserve_before_view_publication_is_rejected_without_hs_or_capacity_effect() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();

    // Commit the virtual reservation only.  The outer Ready/MM authorization
    // is intentionally absent, so the Prepared fault view must remain hidden.
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        request,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        MemoryControlAnonymousRequest {
            action: WorkspaceMemoryAction::Commit,
            ..request
        },
        Ok(MemoryOperationState::Committed),
    )
    .unwrap();
    assert!(control
        .committed_anonymous_layout_to_publish(request.operation_id)
        .unwrap()
        .is_some());

    let preserve = MemoryControlAnonymousRequest {
        operation_id: 8,
        method: MemoryControlAnonymousMethod::Preserve,
        base_page: 0,
        page_count: 1,
        ..request
    };
    let free_before = crate::lifecycle::anonymous_test_vm_capacity(&life);
    let mut hs_called = false;
    let result = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            preserve,
            workspace(),
            |_, _| {
                hs_called = true;
                panic!("unpublished Preserve reached HS");
            },
        )
        .unwrap();
    assert_eq!(
        (result.state, result.rejection),
        (MemoryOperationState::Aborted, KernelStatus::OperationDenied)
    );
    assert!(!hs_called);
    assert_eq!(
        crate::lifecycle::anonymous_test_vm_capacity(&life),
        free_before
    );
    assert_eq!(
        resident.anonymous_reserved_page(page_identity(preserve, 0)),
        Err(KernelStatus::StaleHandle)
    );
    assert!(life.committed_anonymous_layout(start, preserve).is_ok());
}

fn page_identity(
    request: MemoryControlAnonymousRequest,
    page_index: u64,
) -> crate::fault::AnonymousResidentPageIdentity {
    crate::fault::AnonymousResidentPageIdentity {
        boot_generation: generation(),
        operation_id: request.operation_id,
        object: crate::lifecycle::MemoryObjectId::new(
            request.object.slot,
            request.object.generation,
        )
        .unwrap(),
        page_index,
    }
}

#[test]
fn preserve_unknown_and_frozen_target_hold_capacity_until_exact_terminal_abort() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    commit_virtual(&mut control, &mut life, &mut fault, &mut resident, request);
    let preserve = MemoryControlAnonymousRequest {
        operation_id: 8,
        method: MemoryControlAnonymousMethod::Preserve,
        ..request
    };
    for failure in [
        WorkspaceMemoryExchangeFailure::Uncertain,
        WorkspaceMemoryExchangeFailure::NotSent(KernelStatus::DeadlineExceeded),
        WorkspaceMemoryExchangeFailure::Rejected(WorkspaceMemoryStatus::Stale),
    ] {
        assert_eq!(
            transact(
                &mut control,
                &mut life,
                &mut fault,
                &mut resident,
                preserve,
                Err(failure)
            ),
            Err(KernelStatus::WouldBlock)
        );
        for page in 0..2 {
            assert!(resident
                .anonymous_reserved_page(page_identity(preserve, page))
                .is_ok());
        }
    }
    let page = resident
        .anonymous_reserved_page(page_identity(preserve, 0))
        .unwrap();
    freeze(&mut life, &mut fault, start);
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Abort,
                ..preserve
            },
            Ok(MemoryOperationState::Prepared)
        ),
        Err(KernelStatus::WouldBlock)
    );
    let result = transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        preserve,
        Ok(MemoryOperationState::Aborted),
    )
    .unwrap();
    assert_eq!(result.state, MemoryOperationState::Aborted);
    assert_eq!(result.lifecycle_epoch, start.lifecycle_epoch.raw());
    for index in 0..2 {
        assert_eq!(
            resident.anonymous_reserved_page(page_identity(preserve, index)),
            Err(KernelStatus::StaleHandle)
        );
    }
    assert_eq!(
        control.transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            preserve,
            workspace(),
            |_, _| panic!("terminal abort reissued")
        ),
        Ok(result)
    );
    let newer = resident
        .reserve_anonymous_page(page_identity(
            MemoryControlAnonymousRequest {
                operation_id: 9,
                ..preserve
            },
            0,
        ))
        .unwrap();
    assert_eq!(newer.slot_for_authority(), page.slot_for_authority());
    assert!(newer.generation_for_authority() > page.generation_for_authority());
}

#[test]
fn preserve_capacity_rejection_precedes_hs_and_committed_capacity_survives_replay() {
    fn check<const RP: usize>() {
        let (mut control, mut life, _start, request) = setup();
        let mut fault = testutil::fault_for_live_layouts(&life);
        let mut resident =
            ResidentPageAuthority::<RP, 2>::new(crate::fault::ResidentCapabilityKey::for_test());
        commit_virtual(&mut control, &mut life, &mut fault, &mut resident, request);
        let preserve = MemoryControlAnonymousRequest {
            operation_id: 8,
            method: MemoryControlAnonymousMethod::Preserve,
            ..request
        };
        // Existing owners consume all but one slot; a two-page promise must never reach HS.
        let mut existing = std::vec::Vec::new();
        for index in 0..RP - 1 {
            let identity = page_identity(
                MemoryControlAnonymousRequest {
                    operation_id: 99,
                    ..preserve
                },
                u64::try_from(index).unwrap() + 2,
            );
            existing.push((identity, resident.reserve_anonymous_page(identity).unwrap()));
        }
        let rejected = control
            .transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                preserve,
                workspace(),
                |_, _| panic!("metadata failure reached HS"),
            )
            .unwrap();
        assert_eq!(
            (rejected.state, rejected.rejection),
            (
                MemoryOperationState::Aborted,
                KernelStatus::ResourceExhausted
            )
        );
        for (identity, page) in existing {
            assert_eq!(resident.anonymous_reserved_page(identity), Ok(page));
            resident.release_reserved_anonymous_page(identity, page);
        }
        assert_eq!(
            control.transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                preserve,
                workspace(),
                |_, _| panic!("rejected operation revived")
            ),
            Ok(rejected)
        );
        let preserve = MemoryControlAnonymousRequest {
            operation_id: 9,
            ..preserve
        };
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            preserve,
            Ok(MemoryOperationState::Prepared),
        )
        .unwrap();
        let committed = transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Commit,
                ..preserve
            },
            Ok(MemoryOperationState::Committed),
        )
        .unwrap();
        for action in [
            WorkspaceMemoryAction::Prepare,
            WorkspaceMemoryAction::Observe,
            WorkspaceMemoryAction::Abort,
        ] {
            assert_eq!(
                control.transact_anonymous(
                    &mut life,
                    &mut fault,
                    &mut resident,
                    generation(),
                    MemoryControlAnonymousRequest { action, ..preserve },
                    workspace(),
                    |_, _| panic!("committed replay reissued")
                ),
                Ok(committed)
            );
        }
        for index in 0..2 {
            assert!(resident
                .anonymous_reserved_page(page_identity(preserve, index))
                .is_ok());
        }
        let overlap = control
            .transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                MemoryControlAnonymousRequest {
                    operation_id: 10,
                    ..preserve
                },
                workspace(),
                |_, _| panic!("overlap reached HS"),
            )
            .unwrap();
        assert_eq!(overlap.state, MemoryOperationState::Aborted);
        for index in 0..2 {
            assert!(resident
                .anonymous_reserved_page(page_identity(preserve, index))
                .is_ok());
        }
    }
    check::<8>();
    #[cfg(feature = "c4-memory-import")]
    check::<{ crate::fault::PRODUCTION_RESIDENT_PAGES }>();
}

#[test]
fn unknown_decommit_disjoint_preserve_never_outruns_resident_metadata() {
    // The exchange closure is only a boundary stub: Uncertain models a lost HS Commit reply,
    // while Prepared/Aborted/Committed model the exact canonical HS observations used below.
    for (filler_count, materialized) in [(7usize, false), (6, false), (7, true), (6, true)] {
        let (mut control, mut life, start, mut request) = setup();
        request.length = 4 * crate::vm::PAGE_SIZE;
        request.page_count = 4;
        let mut fault = testutil::fault_for_live_layouts(&life);
        let mut resident = resident();
        commit_virtual(&mut control, &mut life, &mut fault, &mut resident, request);

        let preserve = MemoryControlAnonymousRequest {
            operation_id: 8,
            method: MemoryControlAnonymousMethod::Preserve,
            page_count: 1,
            ..request
        };
        for (action, state) in [
            (
                WorkspaceMemoryAction::Prepare,
                Ok(MemoryOperationState::Prepared),
            ),
            (
                WorkspaceMemoryAction::Commit,
                Ok(MemoryOperationState::Committed),
            ),
        ] {
            transact(
                &mut control,
                &mut life,
                &mut fault,
                &mut resident,
                MemoryControlAnonymousRequest { action, ..preserve },
                state,
            )
            .unwrap();
        }
        let old_identity = page_identity(preserve, 0);
        let old_page = if materialized {
            // Also exercise Live -> AnonymousRelease, with HS backing observed but no PTE.
            materialize_live_test_page(
                &control,
                &mut life,
                &mut fault,
                &mut resident,
                start,
                preserve,
                0,
                false,
            )
        } else {
            resident.anonymous_reserved_page(old_identity).unwrap()
        };
        let discard = MemoryControlAnonymousRequest {
            operation_id: 9,
            method: MemoryControlAnonymousMethod::Decommit,
            page_count: 1,
            ..preserve
        };
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            discard,
            Ok(MemoryOperationState::Prepared),
        )
        .unwrap();
        assert_eq!(
            transact(
                &mut control,
                &mut life,
                &mut fault,
                &mut resident,
                MemoryControlAnonymousRequest {
                    action: WorkspaceMemoryAction::Commit,
                    ..discard
                },
                Err(WorkspaceMemoryExchangeFailure::Uncertain),
            ),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(
            control.anonymous_operations[2].unwrap().phase,
            AnonymousPhase::CommitPending
        );
        assert_eq!(resident.closed_anonymous_page(old_identity), Ok(old_page));
        assert_eq!(
            resident.anonymous_page_owner(
                generation(),
                old_identity.object,
                old_identity.page_index
            ),
            Ok(Some((old_identity, old_page)))
        );
        let source_before = control.anonymous_operations[1];

        // Fill the remaining resident arena with unrelated retained identities. They model
        // other promises and must survive the failed disjoint admission unchanged.
        let mut fillers = std::vec::Vec::new();
        for index in 0..filler_count {
            let filler = page_identity(
                MemoryControlAnonymousRequest {
                    operation_id: 100 + index as u64,
                    ..preserve
                },
                100 + index as u64,
            );
            let page = resident.reserve_anonymous_page(filler).unwrap();
            fillers.push((filler, page));
        }
        let disjoint = MemoryControlAnonymousRequest {
            operation_id: 10,
            base_page: 1,
            page_count: if filler_count == 7 { 1 } else { 2 },
            ..preserve
        };
        let rejected = control
            .transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                disjoint,
                workspace(),
                |_, _| panic!("resident metadata failure reached HS Prepare"),
            )
            .unwrap();
        assert_eq!(
            (rejected.state, rejected.rejection),
            (
                MemoryOperationState::Aborted,
                KernelStatus::ResourceExhausted
            )
        );
        assert_eq!(resident.closed_anonymous_page(old_identity), Ok(old_page));
        assert_eq!(control.anonymous_operations[1], source_before);
        for (identity, page) in &fillers {
            assert_eq!(
                resident.anonymous_page_owner(generation(), identity.object, identity.page_index),
                Ok(Some((*identity, *page)))
            );
        }
        for page_index in 1..3 {
            assert_eq!(
                resident.anonymous_reserved_page(page_identity(disjoint, page_index)),
                Err(KernelStatus::StaleHandle)
            );
        }

        if filler_count == 6 {
            // One real Vacant slot admits one page. A second page fails locally and rolls back
            // the prefix, so HS is never asked to prepare a partial promise.
            let available = MemoryControlAnonymousRequest {
                operation_id: 11,
                base_page: 1,
                page_count: 1,
                ..preserve
            };
            let prepared = transact(
                &mut control,
                &mut life,
                &mut fault,
                &mut resident,
                available,
                Ok(MemoryOperationState::Prepared),
            )
            .unwrap();
            assert_eq!(prepared.state, MemoryOperationState::Prepared);
            let available_page = page_identity(available, 1);
            let available_resident = resident.anonymous_reserved_page(available_page).unwrap();
            assert_eq!(
                resident.anonymous_page_owner(
                    generation(),
                    available_page.object,
                    available_page.page_index
                ),
                Ok(Some((available_page, available_resident)))
            );
            let aborted = transact(
                &mut control,
                &mut life,
                &mut fault,
                &mut resident,
                MemoryControlAnonymousRequest {
                    action: WorkspaceMemoryAction::Abort,
                    ..available
                },
                Ok(MemoryOperationState::Aborted),
            )
            .unwrap();
            assert_eq!(aborted.state, MemoryOperationState::Aborted);
            assert_eq!(
                resident.anonymous_reserved_page(available_page),
                Err(KernelStatus::StaleHandle)
            );
            assert_eq!(
                resident.anonymous_page_owner(
                    generation(),
                    available_page.object,
                    available_page.page_index
                ),
                Ok(None)
            );
        }

        let committed = transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Commit,
                ..discard
            },
            Ok(MemoryOperationState::Committed),
        )
        .unwrap();
        assert_eq!(committed.state, MemoryOperationState::Committed);
        assert_eq!(
            resident.anonymous_page_owner(generation(), old_identity.object, 0),
            Ok(None)
        );
        let replacement_identity = page_identity(
            MemoryControlAnonymousRequest {
                operation_id: 12,
                ..preserve
            },
            0,
        );
        let replacement = resident
            .reserve_anonymous_page(replacement_identity)
            .unwrap();
        assert_eq!(
            replacement.slot_for_authority(),
            old_page.slot_for_authority()
        );
        assert!(replacement.generation_for_authority() > old_page.generation_for_authority());
        for (identity, page) in fillers {
            assert_eq!(
                resident.anonymous_page_owner(generation(), identity.object, identity.page_index),
                Ok(Some((identity, page)))
            );
        }
    }
}

#[test]
fn preserve_target_exit_obeys_original_commit_intent_for_metadata_retention() {
    for commit_sent in [false, true] {
        let (mut control, mut life, start, request) = setup();
        let mut fault = testutil::fault_for_live_layouts(&life);
        let mut resident = resident();
        commit_virtual(&mut control, &mut life, &mut fault, &mut resident, request);
        let preserve = MemoryControlAnonymousRequest {
            operation_id: 8,
            method: MemoryControlAnonymousMethod::Preserve,
            ..request
        };
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            preserve,
            Ok(MemoryOperationState::Prepared),
        )
        .unwrap();
        let commit = MemoryControlAnonymousRequest {
            action: WorkspaceMemoryAction::Commit,
            ..preserve
        };
        if commit_sent {
            assert_eq!(
                transact(
                    &mut control,
                    &mut life,
                    &mut fault,
                    &mut resident,
                    commit,
                    Err(WorkspaceMemoryExchangeFailure::Uncertain)
                ),
                Err(KernelStatus::WouldBlock)
            );
        }
        freeze(&mut life, &mut fault, start);
        let result = control
            .transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                commit,
                Err(KernelStatus::ProviderDead),
                |action, wire| {
                    assert_eq!(wire.operation_id, preserve.operation_id);
                    assert_eq!(
                        action,
                        if commit_sent {
                            WorkspaceMemoryAction::Commit
                        } else {
                            WorkspaceMemoryAction::Abort
                        }
                    );
                    Ok(if commit_sent {
                        MemoryOperationState::Committed
                    } else {
                        MemoryOperationState::Aborted
                    })
                },
            )
            .unwrap();
        assert_eq!(
            result.state,
            if commit_sent {
                MemoryOperationState::Committed
            } else {
                MemoryOperationState::Aborted
            }
        );
        for index in 0..2 {
            assert_eq!(
                resident
                    .anonymous_reserved_page(page_identity(preserve, index))
                    .is_ok(),
                commit_sent
            );
        }
    }
}

#[test]
fn proven_absent_preserve_refunds_metadata_without_releasing_virtual_placement() {
    for (unknown, failure) in [
        (
            false,
            WorkspaceMemoryExchangeFailure::NotSent(KernelStatus::DeadlineExceeded),
        ),
        (
            false,
            WorkspaceMemoryExchangeFailure::Rejected(WorkspaceMemoryStatus::InvalidRequest),
        ),
        (
            true,
            WorkspaceMemoryExchangeFailure::Rejected(WorkspaceMemoryStatus::ResourceExhausted),
        ),
    ] {
        let (mut control, mut life, start, request) = setup();
        let mut fault = testutil::fault_for_live_layouts(&life);
        let mut resident = resident();
        commit_virtual(&mut control, &mut life, &mut fault, &mut resident, request);
        let preserve = MemoryControlAnonymousRequest {
            operation_id: 8,
            method: MemoryControlAnonymousMethod::Preserve,
            ..request
        };
        if unknown {
            assert_eq!(
                transact(
                    &mut control,
                    &mut life,
                    &mut fault,
                    &mut resident,
                    preserve,
                    Err(WorkspaceMemoryExchangeFailure::Uncertain)
                ),
                Err(KernelStatus::WouldBlock)
            );
        }
        let result = transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            preserve,
            Err(failure),
        )
        .unwrap();
        assert_eq!(result.state, MemoryOperationState::Aborted);
        for index in 0..2 {
            assert_eq!(
                resident.anonymous_reserved_page(page_identity(preserve, index)),
                Err(KernelStatus::StaleHandle)
            );
        }
        assert!(life.committed_anonymous_layout(start, preserve).is_ok());
        assert_eq!(
            control.transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                preserve,
                workspace(),
                |_, _| panic!("proven-absent operation revived")
            ),
            Ok(result)
        );
        let next = MemoryControlAnonymousRequest {
            operation_id: 9,
            ..preserve
        };
        let prepared = transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            next,
            Ok(MemoryOperationState::Prepared),
        )
        .unwrap();
        assert_eq!(prepared.state, MemoryOperationState::Prepared);
    }
}

/// Exercise the actual Reserve/Preserve journal and original VM/resident reservations.
/// Consumers still obtain the short-lived projection by calling the production selector.
pub(crate) fn committed_fixture() -> (
    MemoryControlAuthority,
    Life,
    StartFact,
    Resident,
    MemoryControlAnonymousRequest,
) {
    let (control, life, start, resident, request, _fault) = committed_fault_fixture();
    (control, life, start, resident, request)
}

pub(crate) fn committed_secret_input_fixture() -> (
    MemoryControlAuthority, Life, StartFact, StartFact, Resident, MemoryControlAnonymousRequest, Fault,
) {
    let (mut control, mut life, start, request) = setup_with(|layout| {
        for record in layout.mappings.iter_mut().flatten() {
            if matches!(record.binding.kind, crate::lifecycle::MappingObjectKind::Anonymous | crate::lifecycle::MappingObjectKind::Stack) {
                record.binding.security_class = shared::memory_security::MemorySecurityClass::SystemSecret;
            }
        }
    });
    let provider = crate::lifecycle::anonymous_test_live_in(&mut life, RootRoleId::new(3).unwrap(), |_| {});
    let request = MemoryControlAnonymousRequest { length: 4096, page_count: 1, ..request };
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    commit_virtual(&mut control, &mut life, &mut fault, &mut resident, request);
    let preserve = MemoryControlAnonymousRequest { operation_id: 8, method: MemoryControlAnonymousMethod::Preserve, ..request };
    for (action, state) in [(WorkspaceMemoryAction::Prepare, MemoryOperationState::Prepared),
        (WorkspaceMemoryAction::Commit, MemoryOperationState::Committed)] {
        transact(&mut control, &mut life, &mut fault, &mut resident,
            MemoryControlAnonymousRequest { action, ..preserve }, Ok(state)).unwrap();
    }
    materialize_live_test_page(&control, &mut life, &mut fault, &mut resident, start, preserve, 0, true);
    (control, life, start, provider, resident, preserve, fault)
}

pub(crate) fn committed_fault_fixture() -> (
    MemoryControlAuthority,
    Life,
    StartFact,
    Resident,
    MemoryControlAnonymousRequest,
    Fault,
) {
    committed_fixture_with_fault(Fault::armed_for_test())
}

pub(crate) fn committed_fixture_with_fault(
    fault: Fault,
) -> (
    MemoryControlAuthority,
    Life,
    StartFact,
    Resident,
    MemoryControlAnonymousRequest,
    Fault,
) {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::publish_live_layouts_into_fault(&life, fault);
    let mut resident = resident();
    commit_virtual(&mut control, &mut life, &mut fault, &mut resident, request);
    let preserve = MemoryControlAnonymousRequest {
        operation_id: 8,
        method: MemoryControlAnonymousMethod::Preserve,
        ..request
    };
    for (action, state) in [
        (
            WorkspaceMemoryAction::Prepare,
            MemoryOperationState::Prepared,
        ),
        (
            WorkspaceMemoryAction::Commit,
            MemoryOperationState::Committed,
        ),
    ] {
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            MemoryControlAnonymousRequest { action, ..preserve },
            Ok(state),
        )
        .unwrap();
    }
    (control, life, start, resident, preserve, fault)
}

#[test]
fn committed_page_selector_requires_exact_live_control_target_and_preserve() {
    let (control, life, start, resident, request) = committed_fixture();
    let selected = control
        .committed_anonymous_page(&life, &resident, generation(), start, request.gva, |_| {
            Ok(())
        })
        .unwrap();
    assert_eq!(selected.start(), start);
    assert_eq!(selected.request().operation_id, 8);
    assert_eq!(selected.page_index(), 0);
    assert_eq!(
        selected.page(),
        resident
            .anonymous_reserved_page(selected.identity())
            .unwrap()
    );
    for gva in [
        request.gva - 4096,
        request.gva + request.length,
        request.gva + request.length + 4096,
    ] {
        assert_eq!(
            control.committed_anonymous_page(
                &life,
                &resident,
                generation(),
                start,
                gva,
                |_| Ok(())
            ),
            Err(KernelStatus::OperationDenied)
        );
    }
    assert_eq!(
        control.committed_anonymous_page(
            &life,
            &resident,
            generation(),
            start,
            request.gva + 1,
            |_| Ok(())
        ),
        Err(KernelStatus::InvalidDescriptor)
    );
    assert_eq!(
        control.committed_anonymous_page(
            &life,
            &resident,
            BootGenerationId::new(8).unwrap(),
            start,
            request.gva,
            |_| panic!("stale generation reached ledger")
        ),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(
        control.committed_anonymous_page(
            &life,
            &resident,
            generation(),
            start,
            request.gva,
            |_| Err(KernelStatus::ProviderDead)
        ),
        Err(KernelStatus::ProviderDead)
    );
    let wrong = StartFact {
        lifecycle_epoch: LifecycleEpoch::new(start.lifecycle_epoch.raw() + 1).unwrap(),
        ..start
    };
    assert_eq!(
        control.committed_anonymous_page(
            &life,
            &resident,
            generation(),
            wrong,
            request.gva,
            |_| panic!("stale target reached ledger")
        ),
        Err(KernelStatus::StalePermit)
    );
    let mut control = control;
    for phase in [
        AnonymousPhase::Prepared,
        AnonymousPhase::CommitPending,
        AnonymousPhase::Aborted(KernelStatus::ProviderDead),
    ] {
        control.anonymous_operations[1].as_mut().unwrap().phase = phase;
        assert_eq!(
            control.committed_anonymous_page(
                &life,
                &resident,
                generation(),
                start,
                request.gva,
                |_| Ok(())
            ),
            Err(KernelStatus::OperationDenied)
        );
    }
}

#[test]
fn committed_page_selector_rejects_control_revocation_and_target_exit() {
    let (mut control, mut life, start, resident, request) = committed_fixture();
    let fact = control
        .committed_anonymous_page(&life, &resident, generation(), start, request.gva, |_| {
            Ok(())
        })
        .unwrap();
    let revoke = control
        .preflight_revoke(fact.active().object(), start)
        .unwrap();
    control.commit_begin_revocation(revoke);
    assert_eq!(
        control.committed_anonymous_page(
            &life,
            &resident,
            generation(),
            start,
            request.gva,
            |_| panic!("revoked control reached gateway")
        ),
        Err(KernelStatus::ProviderDead)
    );
    let (control, _, _, _, _) = committed_fixture();
    let mut fault = testutil::fault_for_live_layouts(&life);
    freeze(&mut life, &mut fault, start);
    assert!(control
        .committed_anonymous_page(
            &life,
            &resident,
            generation(),
            start,
            request.gva,
            |_| panic!("exiting target reached gateway")
        )
        .is_err());
}

/// Stand-in for the production boot step: HS publishes one exact zeroed page per
/// Materialize with a page-index-derived backing address, so two committed pages bind
/// distinct real backing exactly like the fault path's receipts.
struct PreservePageMaterialization;
impl crate::boot_resident_gateway::BootResidentExchangeTransport for PreservePageMaterialization {
    fn publish_scratch(
        &mut self,
        _: &[u8; shared::boot_resident_gateway::BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), KernelStatus> {
        panic!("old resident protocol must not be used")
    }
    fn exchange_in_place(
        &mut self,
        _: &mut [u8; shared::boot_resident_gateway::BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), crate::boot_resident_gateway::BootResidentTransportFailure> {
        panic!("old resident protocol must not be used")
    }
    fn exchange_workspace_memory_in_place(
        &mut self,
        page: &mut [u8; shared::boot_resident_gateway::BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), crate::boot_resident_gateway::BootResidentTransportFailure> {
        use shared::workspace_memory_gateway::{
            WorkspaceMemoryPage, WorkspaceResidentPage, WORKSPACE_MEMORY_RESIDENT_BASE,
        };
        let sent = WorkspaceMemoryPage::parse_digest_verified(page).unwrap();
        let backing = WorkspaceResidentPage {
            guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE
                + sent.page_index() * crate::vm::PAGE_SIZE,
            lease_epoch: 5,
        };
        *page = WorkspaceMemoryPage::materialized_response(
            sent,
            backing,
            MemoryOperationState::Committed,
        )
        .unwrap()
        .encode()
        .unwrap();
        Ok(())
    }
}

fn preserve_materialization_step(
    committed: CommittedAnonymousPage,
) -> Result<crate::boot_resident_gateway::AnonymousResidentBackingReceipt, KernelStatus> {
    use crate::boot_resident_gateway::{
        BootResidentGatewayAdapter, WorkspaceMemoryExchangeFailure,
    };
    let mut adapter =
        BootResidentGatewayAdapter::<_, 1>::for_test(PreservePageMaterialization, generation(), 9);
    adapter.hivebase_workspace = Some(workspace().unwrap());
    adapter
        .materialize_anonymous_page(committed)
        .map_err(|failure| match failure {
            WorkspaceMemoryExchangeFailure::NotSent(status) => status,
            _ => KernelStatus::WouldBlock,
        })
}

#[test]
fn committed_preserve_materializes_every_page_before_caller_success() {
    let (control, mut life, start, mut resident, request, fault) = committed_fault_fixture();
    // The journal projection names the original caller StartFact, virtual base and
    // committed range.
    let (caller_start, base_gva, range) = control
        .committed_anonymous_preserve_to_materialize(request.operation_id)
        .unwrap()
        .unwrap();
    assert_eq!(caller_start, start);
    assert_eq!(base_gva, request.gva);
    assert_eq!(
        range,
        PageRange {
            base_page: 0,
            page_count: 2,
        }
    );
    // Reserve and Decommit journals never materialize; unknown ids stay stale.
    let reserve_id = anonymous_test_request(start).operation_id;
    assert_eq!(
        control
            .committed_anonymous_preserve_to_materialize(reserve_id)
            .unwrap(),
        None
    );
    assert_eq!(
        control.committed_anonymous_preserve_to_materialize(99),
        Err(KernelStatus::StalePermit)
    );
    // Before materialization no committed page carries backing yet.
    for page_index in range.base_page..range.base_page + range.page_count {
        let selected = control
            .committed_anonymous_page(
                &life,
                &resident,
                generation(),
                start,
                base_gva + page_index * crate::vm::PAGE_SIZE,
                |_| Ok(()),
            )
            .unwrap();
        assert_eq!(selected.request().operation_id, request.operation_id);
        assert_eq!(resident.backing_operation(selected.page()), None);
    }
    let materialize_range =
        |control: &MemoryControlAuthority, life: &mut Life, resident: &mut Resident| {
            control.materialize_committed_preserve_range(
                life,
                &fault,
                resident,
                generation(),
                |_| Ok(()),
                request.operation_id,
                preserve_materialization_step,
            )
        };
    materialize_range(&control, &mut life, &mut resident).unwrap();
    // Every committed page now carries its exact bound resident backing.
    for page_index in range.base_page..range.base_page + range.page_count {
        let selected = control
            .committed_anonymous_page(
                &life,
                &resident,
                generation(),
                start,
                base_gva + page_index * crate::vm::PAGE_SIZE,
                |_| Ok(()),
            )
            .unwrap();
        assert_eq!(selected.page_index(), page_index);
        assert_eq!(
            resident.backing_operation(selected.page()),
            Some(request.operation_id),
            "committed page {page_index} must carry bound backing"
        );
    }
    // A retried Committed observation replays the same idempotent sequence.
    materialize_range(&control, &mut life, &mut resident).unwrap();
    for page_index in range.base_page..range.base_page + range.page_count {
        let selected = control
            .committed_anonymous_page(
                &life,
                &resident,
                generation(),
                start,
                base_gva + page_index * crate::vm::PAGE_SIZE,
                |_| Ok(()),
            )
            .unwrap();
        assert_eq!(
            resident.backing_operation(selected.page()),
            Some(request.operation_id)
        );
    }
}

#[test]
fn committed_preserve_materialization_targets_journal_caller_start_not_driver() {
    // D426: MM may advance the final Preserve Commit on the caller's behalf through
    // progress_pending_anonymous, so the driving thread's StartFact (a stand-in MM
    // fact here) differs from the Reserve projection's original caller StartFact.
    // The materialization target must come from the journal, never from the driver.
    let (control, mut life, start, mut resident, request, fault) = committed_fault_fixture();
    let (caller_start, base_gva, range) = control
        .committed_anonymous_preserve_to_materialize(request.operation_id)
        .unwrap()
        .unwrap();
    // The journal names the original caller, exactly the fixture's Reserve projection.
    assert_eq!(caller_start, start);
    let driver_start = StartFact {
        lifecycle_epoch: LifecycleEpoch::new(start.lifecycle_epoch.raw() + 1).unwrap(),
        ..start
    };
    assert_ne!(driver_start, caller_start);
    // The driver fact is not an input at all: the selector validates the original
    // caller's liveness and binds backing under the journal's caller StartFact.
    control
        .materialize_committed_preserve_range(
            &mut life,
            &fault,
            &mut resident,
            generation(),
            |_| Ok(()),
            request.operation_id,
            preserve_materialization_step,
        )
        .unwrap();
    for page_index in range.base_page..range.base_page + range.page_count {
        let selected = control
            .committed_anonymous_page(
                &life,
                &resident,
                generation(),
                caller_start,
                base_gva + page_index * crate::vm::PAGE_SIZE,
                |_| Ok(()),
            )
            .unwrap();
        assert_eq!(
            resident.backing_operation(selected.page()),
            Some(request.operation_id),
            "MM-driven commit must bind backing for the original caller's page {page_index}"
        );
    }
}

#[test]
fn committed_preserve_materializes_ranges_larger_than_sixteen_pages() {
    // A single Preserve commit is bounded only by the MM provider's resident-page
    // admission, never by a fixed 64KiB caller range: the journal's committed range
    // is the sole length source and every admitted page must materialize. 32 pages
    // exceeds the erroneous 16-page caller bound that used to panic here.
    const PAGE_COUNT: u64 = 32;
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    // The Preserve admission reserves one resident slot per committed page; the
    // fixture's 8-page arena cannot hold 32, so this test owns a larger arena.
    let mut resident =
        ResidentPageAuthority::<48, 2>::new(crate::fault::ResidentCapabilityKey::for_test());
    let mut reserve = request;
    reserve.length = PAGE_COUNT * crate::vm::PAGE_SIZE;
    reserve.page_count = PAGE_COUNT;
    let preserve = MemoryControlAnonymousRequest {
        operation_id: 8,
        method: MemoryControlAnonymousMethod::Preserve,
        ..reserve
    };
    commit_virtual(&mut control, &mut life, &mut fault, &mut resident, reserve);
    for (action, state) in [
        (
            WorkspaceMemoryAction::Prepare,
            MemoryOperationState::Prepared,
        ),
        (
            WorkspaceMemoryAction::Commit,
            MemoryOperationState::Committed,
        ),
    ] {
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            MemoryControlAnonymousRequest { action, ..preserve },
            Ok(state),
        )
        .unwrap();
    }
    let (caller_start, base_gva, range) = control
        .committed_anonymous_preserve_to_materialize(preserve.operation_id)
        .unwrap()
        .unwrap();
    assert_eq!(caller_start, start);
    assert_eq!(base_gva, request.gva);
    assert_eq!(
        range,
        PageRange {
            base_page: 0,
            page_count: PAGE_COUNT,
        }
    );
    assert!(
        range.page_count >= 17,
        "range must exceed the deleted 16-page bound"
    );
    // Before materialization no committed page carries backing yet.
    for page_index in range.base_page..range.base_page + range.page_count {
        let selected = control
            .committed_anonymous_page(
                &life,
                &resident,
                generation(),
                start,
                base_gva + page_index * crate::vm::PAGE_SIZE,
                |_| Ok(()),
            )
            .unwrap();
        assert_eq!(selected.page_index(), page_index);
        assert_eq!(resident.backing_operation(selected.page()), None);
    }
    control
        .materialize_committed_preserve_range(
            &mut life,
            &fault,
            &mut resident,
            generation(),
            |_| Ok(()),
            preserve.operation_id,
            preserve_materialization_step,
        )
        .unwrap();
    // Every committed page now carries its exact bound resident backing.
    for page_index in range.base_page..range.base_page + range.page_count {
        let selected = control
            .committed_anonymous_page(
                &life,
                &resident,
                generation(),
                start,
                base_gva + page_index * crate::vm::PAGE_SIZE,
                |_| Ok(()),
            )
            .unwrap();
        assert_eq!(
            resident.backing_operation(selected.page()),
            Some(preserve.operation_id),
            "committed page {page_index} must carry bound backing"
        );
    }
    // A retried Committed observation replays the same idempotent sequence.
    control
        .materialize_committed_preserve_range(
            &mut life,
            &fault,
            &mut resident,
            generation(),
            |_| Ok(()),
            preserve.operation_id,
            preserve_materialization_step,
        )
        .unwrap();
}

#[test]
fn exited_committed_preserve_releases_before_virtual_and_reuses_resident_generation() {
    let (mut control, mut life, start, mut resident, preserve, mut fault) =
        committed_fault_fixture();
    let identity = page_identity(preserve, 0);
    let old_page = resident.anonymous_page(identity).unwrap();
    control.release(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap());
    freeze(&mut life, &mut fault, start);

    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |action, wire| {
                assert_eq!(action, WorkspaceMemoryAction::Release);
                assert_eq!(wire.operation_id, preserve.operation_id);
                Ok(MemoryOperationState::Released)
            },
        ),
        Ok(true)
    );
    assert_eq!(
        control.anonymous_operations[1].unwrap().phase,
        AnonymousPhase::Released
    );
    assert_eq!(
        resident.anonymous_page(identity),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(
        resident.anonymous_reserved_page(identity),
        Err(KernelStatus::StaleHandle)
    );
    let reused = resident
        .reserve_anonymous_page(page_identity(
            MemoryControlAnonymousRequest {
                operation_id: 9,
                ..preserve
            },
            0,
        ))
        .unwrap();
    assert_eq!(reused.slot_for_authority(), old_page.slot_for_authority());
    assert!(reused.generation_for_authority() > old_page.generation_for_authority());
    // A raw resident-owner fixture outside the journal must still block Virtual release.
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |_, _| panic!("orphan resident reached HS")
        ),
        Err(KernelStatus::OperationDenied)
    );
    resident.release_reserved_anonymous_page(
        page_identity(
            MemoryControlAnonymousRequest {
                operation_id: 9,
                ..preserve
            },
            0,
        ),
        reused,
    );

    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |action, wire| {
                assert_eq!(action, WorkspaceMemoryAction::Release);
                assert_eq!(wire.operation_id, 7);
                Ok(MemoryOperationState::Released)
            },
        ),
        Ok(true)
    );
    assert_eq!(
        control.anonymous_operations[0].unwrap().phase,
        AnonymousPhase::Released
    );
    acknowledge_exited(&mut control, &mut life, &mut fault, &mut resident);
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |_, _| panic!("terminal journal replay sent"),
        ),
        Ok(false)
    );
}

#[test]
fn exited_preserve_release_failures_keep_release_pending_and_closed_resident() {
    for failure in [
        WorkspaceMemoryExchangeFailure::Uncertain,
        WorkspaceMemoryExchangeFailure::Rejected(WorkspaceMemoryStatus::Stale),
    ] {
        let (mut control, mut life, start, mut resident, preserve, mut fault) =
            committed_fault_fixture();
        let identity = page_identity(preserve, 0);
        let page = resident.anonymous_page(identity).unwrap();
        control.release(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap());
        freeze(&mut life, &mut fault, start);
        assert_eq!(
            control.progress_exited_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                None,
                |action, wire| {
                    assert_eq!(action, WorkspaceMemoryAction::Release);
                    assert_eq!(wire.operation_id, preserve.operation_id);
                    Err(failure)
                },
            ),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(
            control.anonymous_operations[1].unwrap().phase,
            AnonymousPhase::ReleasePending
        );
        assert_eq!(resident.closed_anonymous_page(identity), Ok(page));
        assert_eq!(resident.anonymous_page(identity), Ok(page));
        assert_eq!(
            resident.anonymous_reserved_page(identity),
            Err(KernelStatus::StaleHandle)
        );
    }

    let (mut control, mut life, start, mut resident, preserve, mut fault) =
        committed_fault_fixture();
    let identity = page_identity(preserve, 0);
    let page = resident.anonymous_page(identity).unwrap();
    control.release(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap());
    freeze(&mut life, &mut fault, start);
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |_, _| Ok(MemoryOperationState::Committed),
        ),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(
        control.anonymous_operations[1].unwrap().phase,
        AnonymousPhase::ReleasePending
    );
    assert_eq!(resident.closed_anonymous_page(identity), Ok(page));
    assert_eq!(resident.anonymous_page(identity), Ok(page));
}

#[test]
fn exited_pending_operations_recover_original_commit_protocol_before_release() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = self::resident();
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            request,
            Err(WorkspaceMemoryExchangeFailure::Uncertain),
        ),
        Err(KernelStatus::WouldBlock)
    );
    control.release(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap());
    freeze(&mut life, &mut fault, start);
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |action, _| {
                assert_eq!(action, WorkspaceMemoryAction::Prepare);
                Ok(MemoryOperationState::Prepared)
            },
        ),
        Ok(true)
    );
    assert!(matches!(
        control.anonymous_operations[0].unwrap().phase,
        AnonymousPhase::AbortPending(KernelStatus::OperationDenied)
    ));
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |action, _| {
                assert_eq!(action, WorkspaceMemoryAction::Abort);
                Ok(MemoryOperationState::Aborted)
            },
        ),
        Ok(true)
    );
    assert!(matches!(
        control.anonymous_operations[0].unwrap().phase,
        AnonymousPhase::Aborted(KernelStatus::OperationDenied)
    ));

    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = self::resident();
    commit_virtual(&mut control, &mut life, &mut fault, &mut resident, request);
    let preserve = MemoryControlAnonymousRequest {
        operation_id: 8,
        method: MemoryControlAnonymousMethod::Preserve,
        ..request
    };
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        preserve,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Commit,
                ..preserve
            },
            Err(WorkspaceMemoryExchangeFailure::Uncertain),
        ),
        Err(KernelStatus::WouldBlock)
    );
    control.release(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap());
    freeze(&mut life, &mut fault, start);
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |action, wire| {
                assert_eq!(action, WorkspaceMemoryAction::Commit);
                assert_eq!(wire.operation_id, preserve.operation_id);
                Ok(MemoryOperationState::Committed)
            },
        ),
        Ok(true)
    );
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |action, wire| {
                assert_eq!(action, WorkspaceMemoryAction::Release);
                assert_eq!(wire.operation_id, preserve.operation_id);
                Ok(MemoryOperationState::Released)
            },
        ),
        Ok(true)
    );
}

#[test]
fn exited_reserve_late_commit_keeps_prepared_view_and_live_targets_are_rejected() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = self::resident();
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        request,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Commit,
                ..request
            },
            Err(WorkspaceMemoryExchangeFailure::Uncertain),
        ),
        Err(KernelStatus::WouldBlock)
    );
    let projection = control.anonymous_operations[0].unwrap().projection.unwrap();
    assert_eq!(
        fault
            .retained_anonymous_view(start, projection.mapping())
            .unwrap()
            .state,
        crate::fault::MappingViewState::Prepared
    );
    control.release(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap());
    freeze(&mut life, &mut fault, start);
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |action, _| {
                assert_eq!(action, WorkspaceMemoryAction::Commit);
                Ok(MemoryOperationState::Committed)
            },
        ),
        Ok(true)
    );
    assert_eq!(
        fault
            .retained_anonymous_view(start, projection.mapping())
            .unwrap()
            .state,
        crate::fault::MappingViewState::Prepared
    );
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |action, _| {
                assert_eq!(action, WorkspaceMemoryAction::Release);
                Ok(MemoryOperationState::Released)
            },
        ),
        Ok(true)
    );

    let (mut control, mut life, _start, mut resident, _request, mut fault) =
        committed_fault_fixture();
    let mut exchanges = 0;
    assert!(control
        .progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |_, _| {
                exchanges += 1;
                Ok(MemoryOperationState::Released)
            },
        )
        .is_err());
    assert_eq!(exchanges, 0);

    control.release(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap());
    let mut exchanges = 0;
    assert!(control
        .progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |_, _| {
                exchanges += 1;
                Ok(MemoryOperationState::Released)
            },
        )
        .is_err());
    assert_eq!(exchanges, 0);
}

#[test]
fn committed_page_selector_uses_current_owner_in_an_immutable_source_hole() {
    let (mut control, mut life, start, mut resident, first, mut fault) = committed_fault_fixture();
    let original = control.anonymous_operations[1].unwrap();
    let projection = original.projection.unwrap();
    let old = control
        .committed_anonymous_page(&life, &resident, generation(), start, first.gva, |_| Ok(()))
        .unwrap();
    // Construct the post-discard owner/VM snapshot with the original dormant release primitive.
    // This test proves source selection, not a live HS Decommit transaction or receipt.
    life.abort_anonymous_preserve(
        &mut resident,
        projection,
        MemoryControlAnonymousRequest {
            page_count: 1,
            ..first
        },
    );
    let second = MemoryControlAnonymousRequest {
        operation_id: first.operation_id + 1,
        page_count: 1,
        action: WorkspaceMemoryAction::Prepare,
        ..first
    };
    for (action, state) in [
        (
            WorkspaceMemoryAction::Prepare,
            MemoryOperationState::Prepared,
        ),
        (
            WorkspaceMemoryAction::Commit,
            MemoryOperationState::Committed,
        ),
    ] {
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            MemoryControlAnonymousRequest { action, ..second },
            Ok(state),
        )
        .unwrap();
    }
    assert_eq!(control.anonymous_operations[1], Some(original));
    let replacement = control
        .committed_anonymous_page(&life, &resident, generation(), start, first.gva, |_| Ok(()))
        .unwrap();
    assert_eq!(replacement.request().operation_id, second.operation_id);
    assert_ne!(replacement.page(), old.page());
    let adjacent = control
        .committed_anonymous_page(
            &life,
            &resident,
            generation(),
            start,
            first.gva + 4096,
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(adjacent.request().operation_id, first.operation_id);
    assert_eq!(adjacent.page_index(), 1);
    // An owner is a locator into this exact journal, never sufficient HS authorization alone.
    control.anonymous_operations[2] = None;
    assert_eq!(
        control
            .committed_anonymous_page(&life, &resident, generation(), start, first.gva, |_| Ok(())),
        Err(KernelStatus::OperationDenied)
    );
}

#[test]
fn committed_page_selector_requires_original_virtual_and_exact_source_projection() {
    let (mut control, life, start, resident, request) = committed_fixture();
    let original_virtual = control.anonymous_operations[0].unwrap();
    control.anonymous_operations[0].as_mut().unwrap().phase = AnonymousPhase::ReleasePending;
    assert_eq!(
        control.committed_anonymous_page(
            &life,
            &resident,
            generation(),
            start,
            request.gva,
            |_| Ok(())
        ),
        Err(KernelStatus::OperationDenied)
    );
    control.anonymous_operations[0] = Some(original_virtual);
    let source = control.anonymous_operations[1].unwrap();
    control.anonymous_operations[1].as_mut().unwrap().projection = None;
    assert_eq!(
        control.committed_anonymous_page(
            &life,
            &resident,
            generation(),
            start,
            request.gva,
            |_| Ok(())
        ),
        Err(KernelStatus::StalePermit)
    );
    control.anonymous_operations[1] = Some(source);
    control.anonymous_operations[2] = Some(source);
    assert_eq!(
        control.committed_anonymous_page(
            &life,
            &resident,
            generation(),
            start,
            request.gva,
            |_| Ok(())
        ),
        Err(KernelStatus::StalePermit)
    );
}

fn materialize_live_test_page(
    control: &MemoryControlAuthority,
    life: &mut Life,
    fault: &mut Fault,
    resident: &mut Resident,
    start: StartFact,
    request: MemoryControlAnonymousRequest,
    page_index: u64,
    install: bool,
) -> crate::vm::ResidentPageId {
    use crate::boot_resident_gateway::workspace_memory_tests::{exchange_materialization, Mode};
    use crate::fault::{AccessKind, DispatchDecision, FaultKind, FaultReplyOutcome, PagerEpoch};
    let gva = request.gva + page_index * 4096;
    let selected = control
        .committed_anonymous_page(life, resident, generation(), start, gva, |_| Ok(()))
        .unwrap();
    let page = selected.page();
    let resolved = resident
        .bind_anonymous_backing(
            exchange_materialization(
                selected,
                Mode::Materialized(shared::workspace_memory_gateway::WorkspaceResidentPage {
                    guest_physical_address:
                        shared::workspace_memory_gateway::WORKSPACE_MEMORY_RESIDENT_BASE
                            + page_index * 4096,
                    lease_epoch: 41,
                }),
            )
            .0
            .unwrap(),
        )
        .unwrap();
    if install {
        let selected = control
            .committed_anonymous_page(life, resident, generation(), start, gva, |_| Ok(()))
            .unwrap();
        let thread =
            crate::wait::ThreadKey::new(start.thread.slot, start.thread.generation).unwrap();
        assert!(matches!(
            fault.dispatch_fault(
                thread,
                gva,
                0x4008,
                AccessKind::Write,
                FaultKind::NotPresent,
                false
            ),
            DispatchDecision::Captured(_)
        ));
        // The existing committed_fault_fixture explicitly configures this mechanical raw pager.
        let pager = ObjectRef::new(HandleType::Process, 5, 1).unwrap();
        let delivery = fault
            .preflight_next_fault_delivery(
                ObjectRef::new(HandleType::Endpoint, 5, 1).unwrap(),
                pager,
                PagerEpoch::new(1).unwrap(),
            )
            .unwrap();
        let context = fault.commit_fault_delivery(delivery);
        assert_eq!(
            life.reply_anonymous_fault_install(
                fault,
                resident,
                pager,
                start,
                context,
                &selected,
                resolved,
                |_, outcome| assert_eq!(outcome, FaultReplyOutcome::Installed)
            ),
            Ok(FaultReplyOutcome::Installed)
        );
        assert!(resident.has_attachment(
            start.address_space,
            context.mapping,
            context.mapping_epoch
        ));
    }
    page
}

#[test]
fn live_decommit_unknown_keeps_closed_sources_and_refunds_only_mapped_pages() {
    use crate::fault::{AccessKind, DispatchDecision, FaultKind};
    let (mut control, mut life, start, mut resident, preserve, mut fault) =
        committed_fault_fixture();
    let mapped = materialize_live_test_page(
        &control,
        &mut life,
        &mut fault,
        &mut resident,
        start,
        preserve,
        0,
        true,
    );
    let dormant = materialize_live_test_page(
        &control,
        &mut life,
        &mut fault,
        &mut resident,
        start,
        preserve,
        1,
        false,
    );
    let original = control.anonymous_operations[1].unwrap();
    let discard = MemoryControlAnonymousRequest {
        operation_id: 9,
        method: MemoryControlAnonymousMethod::Decommit,
        action: WorkspaceMemoryAction::Prepare,
        ..preserve
    };
    let prepared = transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        discard,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    assert_eq!(
        (prepared.state, prepared.refunded_resident_pages),
        (MemoryOperationState::Prepared, 0)
    );
    assert_eq!(
        control.committed_anonymous_page(
            &life,
            &resident,
            generation(),
            start,
            preserve.gva,
            |_| Ok(())
        ),
        Err(KernelStatus::WouldBlock)
    );
    let commit = MemoryControlAnonymousRequest {
        action: WorkspaceMemoryAction::Commit,
        ..discard
    };
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            commit,
            Err(WorkspaceMemoryExchangeFailure::Uncertain)
        ),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(
        control.anonymous_operations[2].unwrap().phase,
        AnonymousPhase::CommitPending
    );
    assert_eq!(
        control.anonymous_operations[2]
            .unwrap()
            .refunded_resident_pages,
        1
    );
    assert_eq!(control.anonymous_operations[1], Some(original));
    assert_eq!(
        resident.closed_anonymous_page(page_identity(preserve, 0)),
        Ok(mapped)
    );
    assert_eq!(
        resident.closed_anonymous_page(page_identity(preserve, 1)),
        Ok(dormant)
    );
    let thread = crate::wait::ThreadKey::new(start.thread.slot, start.thread.generation).unwrap();
    assert!(matches!(
        fault.dispatch_fault(
            thread,
            preserve.gva,
            0x4010,
            AccessKind::Read,
            FaultKind::NotPresent,
            false
        ),
        DispatchDecision::Captured(_)
    ));
    assert_eq!(
        control.committed_anonymous_page(
            &life,
            &resident,
            generation(),
            start,
            preserve.gva,
            |_| Ok(())
        ),
        Err(KernelStatus::WouldBlock)
    );
    for outcome in [
        Err(WorkspaceMemoryExchangeFailure::NotSent(
            KernelStatus::DeadlineExceeded,
        )),
        Ok(MemoryOperationState::Prepared),
    ] {
        assert_eq!(
            control.transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                MemoryControlAnonymousRequest {
                    action: WorkspaceMemoryAction::Abort,
                    ..discard
                },
                workspace(),
                |action, wire| {
                    assert_eq!(action, WorkspaceMemoryAction::Commit);
                    assert_eq!(wire.method, MemoryMethod::Decommit);
                    outcome
                }
            ),
            Err(KernelStatus::WouldBlock)
        );
    }
    let committed = transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        discard,
        Ok(MemoryOperationState::Committed),
    )
    .unwrap();
    assert_eq!(
        (committed.state, committed.refunded_resident_pages),
        (MemoryOperationState::Committed, 1)
    );
    assert_eq!(control.anonymous_operations[1].unwrap().discarded_pages, 2);
    assert_eq!(
        control.anonymous_operations[1].unwrap().phase,
        AnonymousPhase::Released
    );
    assert_eq!(
        resident.anonymous_page(page_identity(preserve, 0)),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(
        resident.anonymous_page(page_identity(preserve, 1)),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(fault.address_space_pending(start.address_space), Ok(1));
    assert_eq!(
        control.committed_anonymous_page(
            &life,
            &resident,
            generation(),
            start,
            preserve.gva,
            |_| Ok(())
        ),
        Err(KernelStatus::WrongState)
    );
    assert_eq!(
        control.transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            commit,
            workspace(),
            |_, _| panic!("terminal discard reissued")
        ),
        Ok(committed)
    );
    control.release(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap());
    freeze(&mut life, &mut fault, start);
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |action, wire| {
                assert_eq!(action, WorkspaceMemoryAction::Release);
                assert_eq!(
                    wire.method,
                    MemoryMethod::VirtualReserve {
                        guard_low_pages: 1,
                        guard_high_pages: 1
                    }
                );
                Ok(MemoryOperationState::Released)
            }
        ),
        Ok(true)
    );
    acknowledge_exited(&mut control, &mut life, &mut fault, &mut resident);
}

#[test]
fn live_decommit_new_fault_before_close_aborts_without_consuming_pending_or_sources() {
    use crate::fault::{AccessKind, DispatchDecision, FaultKind};
    let (mut control, mut life, start, mut resident, preserve, mut fault) =
        committed_fault_fixture();
    let discard = MemoryControlAnonymousRequest {
        operation_id: 9,
        method: MemoryControlAnonymousMethod::Decommit,
        action: WorkspaceMemoryAction::Prepare,
        page_count: 1,
        ..preserve
    };
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        discard,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    let thread = crate::wait::ThreadKey::new(start.thread.slot, start.thread.generation).unwrap();
    assert!(matches!(
        fault.dispatch_fault(
            thread,
            preserve.gva,
            0x4008,
            AccessKind::Read,
            FaultKind::NotPresent,
            false
        ),
        DispatchDecision::Captured(_)
    ));
    let aborted = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Commit,
                ..discard
            },
            workspace(),
            |action, _| {
                assert_eq!(action, WorkspaceMemoryAction::Abort);
                Ok(MemoryOperationState::Aborted)
            },
        )
        .unwrap();
    assert_eq!(
        (
            aborted.state,
            aborted.rejection,
            aborted.refunded_resident_pages
        ),
        (
            MemoryOperationState::Aborted,
            KernelStatus::OperationDenied,
            0
        )
    );
    assert_eq!(fault.address_space_pending(start.address_space), Ok(1));
    assert!(control
        .committed_anonymous_page(&life, &resident, generation(), start, preserve.gva, |_| Ok(
            ()
        ))
        .is_ok());
    assert_eq!(control.anonymous_operations[1].unwrap().discarded_pages, 0);
    let rejected = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            MemoryControlAnonymousRequest {
                operation_id: 10,
                ..discard
            },
            workspace(),
            |_, _| panic!("existing pending reached HS"),
        )
        .unwrap();
    assert_eq!(rejected.state, MemoryOperationState::Aborted);
}

#[test]
fn live_decommit_receipt_preserves_recommit_and_proves_holes_for_d90() {
    let (mut control, mut life, start, mut resident, preserve, mut fault) =
        committed_fault_fixture();
    let old_page = resident.anonymous_page(page_identity(preserve, 0)).unwrap();
    let discard = MemoryControlAnonymousRequest {
        operation_id: 9,
        method: MemoryControlAnonymousMethod::Decommit,
        action: WorkspaceMemoryAction::Prepare,
        page_count: 1,
        ..preserve
    };
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        discard,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    let discarded = transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        MemoryControlAnonymousRequest {
            action: WorkspaceMemoryAction::Commit,
            ..discard
        },
        Ok(MemoryOperationState::Committed),
    )
    .unwrap();
    let replacement = MemoryControlAnonymousRequest {
        operation_id: 10,
        action: WorkspaceMemoryAction::Prepare,
        page_count: 1,
        ..preserve
    };
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        replacement,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        MemoryControlAnonymousRequest {
            action: WorkspaceMemoryAction::Commit,
            ..replacement
        },
        Ok(MemoryOperationState::Committed),
    )
    .unwrap();
    let selected = control
        .committed_anonymous_page(&life, &resident, generation(), start, preserve.gva, |_| {
            Ok(())
        })
        .unwrap();
    assert_eq!(selected.request().operation_id, replacement.operation_id);
    assert_ne!(selected.page(), old_page);
    assert_eq!(
        control.transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            discard,
            workspace(),
            |_, _| panic!("old discard erased recommit")
        ),
        Ok(discarded)
    );
    assert!(resident
        .anonymous_page(page_identity(replacement, 0))
        .is_ok());
    assert_eq!(
        control.anonymous_operations[1]
            .unwrap()
            .request
            .operation_id,
        preserve.operation_id
    );
    assert_eq!(
        control.anonymous_operations[1].unwrap().request.page_count,
        2
    );
    assert_eq!(control.anonymous_operations[1].unwrap().discarded_pages, 1);
    // D90 no longer relies on retaining this completed discard record forever.
    control.anonymous_operations[2] = None;
    control.release(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap());
    freeze(&mut life, &mut fault, start);
    let original = control.anonymous_operations[1].unwrap();
    control.anonymous_operations[1]
        .as_mut()
        .unwrap()
        .discarded_pages = 0;
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |_, _| panic!("unproven source hole reached HS")
        ),
        Err(KernelStatus::StalePermit)
    );
    control.anonymous_operations[1] = Some(original);
    let mut released = std::vec::Vec::new();
    while !control.anonymous_exit_complete() {
        control
            .progress_exited_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                None,
                |action, wire| match action {
                    WorkspaceMemoryAction::Release => {
                        released.push(wire.operation_id);
                        Ok(MemoryOperationState::Released)
                    }
                    WorkspaceMemoryAction::Acknowledge => Ok(MemoryOperationState::Acknowledged),
                    _ => panic!("D90 only releases or acknowledges these terminal sources"),
                },
            )
            .unwrap();
    }
    assert_eq!(
        released,
        [preserve.operation_id, replacement.operation_id, 7]
    );
}

#[test]
fn live_decommit_checks_later_source_before_unmapping_first_page() {
    let (mut control, mut life, start, mut resident, preserve, mut fault) =
        committed_fault_fixture();
    let discard = MemoryControlAnonymousRequest {
        operation_id: 9,
        method: MemoryControlAnonymousMethod::Decommit,
        action: WorkspaceMemoryAction::Prepare,
        page_count: 1,
        ..preserve
    };
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        discard,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        MemoryControlAnonymousRequest {
            action: WorkspaceMemoryAction::Commit,
            ..discard
        },
        Ok(MemoryOperationState::Committed),
    )
    .unwrap();
    let replacement = MemoryControlAnonymousRequest {
        operation_id: 10,
        action: WorkspaceMemoryAction::Prepare,
        page_count: 1,
        ..preserve
    };
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        replacement,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        MemoryControlAnonymousRequest {
            action: WorkspaceMemoryAction::Commit,
            ..replacement
        },
        Ok(MemoryOperationState::Committed),
    )
    .unwrap();
    let page = materialize_live_test_page(
        &control,
        &mut life,
        &mut fault,
        &mut resident,
        start,
        replacement,
        0,
        true,
    );
    let whole = MemoryControlAnonymousRequest {
        operation_id: 11,
        page_count: 2,
        ..discard
    };
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        whole,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    let source = control.anonymous_operations[1].unwrap();
    // Page zero is a healthy mapped replacement; only the later page's source loses its proof.
    control.anonymous_operations[1].as_mut().unwrap().projection = None;
    let aborted = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Commit,
                ..whole
            },
            workspace(),
            |action, _| {
                assert_eq!(action, WorkspaceMemoryAction::Abort);
                Ok(MemoryOperationState::Aborted)
            },
        )
        .unwrap();
    assert_eq!(
        (aborted.state, aborted.refunded_resident_pages),
        (MemoryOperationState::Aborted, 0)
    );
    let mapping = control.anonymous_operations[3]
        .unwrap()
        .projection
        .unwrap()
        .mapping();
    let epoch = fault.retained_anonymous_view(start, mapping).unwrap().epoch;
    assert!(resident.has_attachment(start.address_space, mapping.id, epoch));
    assert_eq!(
        resident.anonymous_page(page_identity(replacement, 0)),
        Ok(page)
    );
    assert!(resident
        .closed_anonymous_page(page_identity(replacement, 0))
        .is_err());
    assert_eq!(control.anonymous_operations[3].unwrap().discarded_pages, 0);
    control.anonymous_operations[1] = Some(source);
}

#[test]
fn live_decommit_d90_recovers_unknown_commit_before_releasing_sources() {
    let (mut control, mut life, start, mut resident, preserve, mut fault) =
        committed_fault_fixture();
    let discard = MemoryControlAnonymousRequest {
        operation_id: 9,
        method: MemoryControlAnonymousMethod::Decommit,
        action: WorkspaceMemoryAction::Prepare,
        page_count: 1,
        ..preserve
    };
    transact(
        &mut control,
        &mut life,
        &mut fault,
        &mut resident,
        discard,
        Ok(MemoryOperationState::Prepared),
    )
    .unwrap();
    assert_eq!(
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Commit,
                ..discard
            },
            Err(WorkspaceMemoryExchangeFailure::Uncertain)
        ),
        Err(KernelStatus::WouldBlock)
    );
    control.release(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap());
    freeze(&mut life, &mut fault, start);
    let mut observed = std::vec::Vec::new();
    while !control.anonymous_exit_complete() {
        control
            .progress_exited_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                None,
                |action, wire| {
                    if action == WorkspaceMemoryAction::Acknowledge {
                        return Ok(MemoryOperationState::Acknowledged);
                    }
                    observed.push((action, wire.operation_id));
                    Ok(if wire.method == MemoryMethod::Decommit {
                        MemoryOperationState::Committed
                    } else {
                        MemoryOperationState::Released
                    })
                },
            )
            .unwrap();
    }
    assert_eq!(
        observed,
        [
            (WorkspaceMemoryAction::Commit, 9),
            (WorkspaceMemoryAction::Release, preserve.operation_id),
            (WorkspaceMemoryAction::Release, 7)
        ]
    );
}

#[test]
fn live_decommit_disjoint_receipts_can_finish_out_of_order_on_one_source() {
    let (mut control, mut life, start, mut resident, preserve, mut fault) =
        committed_fault_fixture();
    let first = MemoryControlAnonymousRequest {
        operation_id: 9,
        method: MemoryControlAnonymousMethod::Decommit,
        action: WorkspaceMemoryAction::Prepare,
        page_count: 1,
        ..preserve
    };
    let second = MemoryControlAnonymousRequest {
        operation_id: 10,
        base_page: 1,
        ..first
    };
    for request in [first, second] {
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            request,
            Ok(MemoryOperationState::Prepared),
        )
        .unwrap();
    }
    for (index, request) in [second, first].into_iter().enumerate() {
        transact(
            &mut control,
            &mut life,
            &mut fault,
            &mut resident,
            MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Commit,
                ..request
            },
            Ok(MemoryOperationState::Committed),
        )
        .unwrap();
        assert_eq!(
            control.anonymous_operations[1].unwrap().discarded_pages,
            (index + 1) as u64
        );
    }
    assert_eq!(
        control.anonymous_operations[1].unwrap().phase,
        AnonymousPhase::Released
    );
    assert_eq!(
        control.committed_anonymous_page(
            &life,
            &resident,
            generation(),
            start,
            preserve.gva,
            |_| Ok(())
        ),
        Err(KernelStatus::WrongState)
    );
}

fn acknowledge_exited(
    control: &mut MemoryControlAuthority,
    life: &mut Life,
    fault: &mut Fault,
    resident: &mut Resident,
) {
    for _ in 0..ANONYMOUS_OPERATION_CAPACITY {
        if control.anonymous_exit_complete() {
            return;
        }
        assert_eq!(
            control.progress_exited_anonymous(
                life,
                fault,
                resident,
                generation(),
                None,
                |action, _| {
                    assert_eq!(action, WorkspaceMemoryAction::Acknowledge);
                    Ok(MemoryOperationState::Acknowledged)
                }
            ),
            Ok(true)
        );
    }
    assert!(control.anonymous_exit_complete());
}

#[test]
fn active_seed_anonymous_reclaim_preserves_live_mm_and_its_journal() {
    // Actual Life/Fault/Resident/MemoryControl owners; the pager projection and HS replies are
    // trusted finite fixtures. This does not prove the production ledger/native/guest gate.
    let mut life =
        StartCommitAuthority::<2, 2, 2, 4, 2, 2, NoopPublication, 68>::new(NoopPublication::new());
    let seed =
        crate::lifecycle::anonymous_test_live_in(&mut life, RootRoleId::new(2).unwrap(), |_| {});
    let mm =
        crate::lifecycle::anonymous_test_live_in(&mut life, RootRoleId::new(3).unwrap(), |_| {});
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    let reserve = anonymous_test_request(seed);
    let preserve = MemoryControlAnonymousRequest {
        operation_id: 8,
        method: MemoryControlAnonymousMethod::Preserve,
        ..reserve
    };
    let independent = MemoryControlAnonymousRequest {
        operation_id: 9,
        object: shared::boot_memory_import::BootMemoryImportIdentity {
            slot: 71,
            ..reserve.object
        },
        mapping_id: 91,
        reservation: VirtualLayoutReservationId::new(1, 1).unwrap(),
        ..anonymous_test_request(mm)
    };
    let mut control = MemoryControlAuthority::new();
    let object = control
        .mint(
            generation(),
            1,
            RootRoleId::new(3).unwrap(),
            mm.process,
            mm.lifecycle_epoch,
            mm.address_space,
            REGISTRY,
            0,
            0,
        )
        .unwrap();
    control
        .stage_anonymous_import(
            object,
            BootMemoryImportPolicy {
                system_workspace_id: 20,
                ..crate::boot_generation::memory_policy_for_test()
            },
            reserve.import_digest,
            70,
            8,
            90,
            0x7001,
        )
        .unwrap();
    control.commit_initial_table_binding(object, HandleTable::<4>::new().snapshot_id());
    let activation = control.preflight_activate(object, mm, REGISTRY).unwrap();
    let active = control.commit_activate(activation);
    for request in [reserve, preserve, independent] {
        for (action, state) in [
            (
                WorkspaceMemoryAction::Prepare,
                MemoryOperationState::Prepared,
            ),
            (
                WorkspaceMemoryAction::Commit,
                MemoryOperationState::Committed,
            ),
        ] {
            control
                .transact_anonymous(
                    &mut life,
                    &mut fault,
                    &mut resident,
                    generation(),
                    MemoryControlAnonymousRequest { action, ..request },
                    workspace(),
                    |_, _| Ok(state),
                )
                .unwrap();
            if action == WorkspaceMemoryAction::Commit
                && request.method == MemoryControlAnonymousMethod::Reserve
            {
                let projection = control
                    .committed_anonymous_layout_to_publish(request.operation_id)
                    .unwrap()
                    .unwrap();
                anonymous_test_publish(&life, &mut fault, projection);
            }
        }
    }
    let survivor = control.anonymous_operations[2].unwrap();
    let control_slot = control.slot;
    freeze(&mut life, &mut fault, seed);
    let termination = life.termination_fact(seed.process).unwrap();
    let before = control.anonymous_operations;
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            None,
            |_, _| panic!("Active cannot enter whole-generation recovery")
        ),
        Err(KernelStatus::WrongState)
    );
    let wrong = TerminationFact {
        status: termination.status + 1,
        ..termination
    };
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            Some(wrong),
            |_, _| panic!("torn Term reached HS")
        ),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(control.anonymous_operations, before);
    assert_eq!(
        control.progress_exited_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            Some(termination),
            |action, wire| {
                assert_eq!(
                    (action, wire.operation_id),
                    (WorkspaceMemoryAction::Release, preserve.operation_id)
                );
                Err(WorkspaceMemoryExchangeFailure::Uncertain)
            }
        ),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(
        control.anonymous_operations[1].unwrap().phase,
        AnonymousPhase::ReleasePending
    );
    let mut seen = std::vec::Vec::new();
    for _ in 0..8 {
        let progress = control
            .progress_exited_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                Some(termination),
                |action, wire| {
                    assert!(
                        wire.operation_id == reserve.operation_id
                            || wire.operation_id == preserve.operation_id
                    );
                    seen.push((action, wire.operation_id));
                    Ok(match action {
                        WorkspaceMemoryAction::Release => MemoryOperationState::Released,
                        WorkspaceMemoryAction::Acknowledge => MemoryOperationState::Acknowledged,
                        _ => panic!("unexpected recovery action"),
                    })
                },
            )
            .unwrap();
        assert_eq!(control.slot, control_slot);
        assert_eq!(control.active_fact(object, mm), Ok(active));
        assert_eq!(
            life.process_lifecycle(mm.process),
            Ok(crate::lifecycle::ProcessLifecycle::Live)
        );
        assert_eq!(control.anonymous_operations[2], Some(survivor));
        if !progress {
            break;
        }
    }
    assert_eq!(
        seen,
        [
            (WorkspaceMemoryAction::Release, 8),
            (WorkspaceMemoryAction::Release, 7),
            (WorkspaceMemoryAction::Acknowledge, 7),
            (WorkspaceMemoryAction::Acknowledge, 8)
        ]
    );
    assert_eq!(control.anonymous_operations.iter().flatten().count(), 1);
    assert_eq!(
        life.committed_anonymous_layout(
            mm,
            MemoryControlAnonymousRequest {
                method: MemoryControlAnonymousMethod::Preserve,
                ..independent
            }
        ),
        Ok(survivor.projection.unwrap())
    );
    assert!(!control.anonymous_exit_complete());
}

// The callback shares one original adapter between MM exchange and private binding query.
// Test-only closure plumbing holds no additional journal or refund authority.
pub(crate) fn assert_unknown_memory_survives_binding_query(
    mut exchange: impl FnMut(
        Option<(WorkspaceMemoryAction, MemoryOperationRequest)>,
    )
        -> Result<Option<MemoryOperationState>, WorkspaceMemoryExchangeFailure>,
) {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    for _ in 0..2 {
        assert_eq!(
            control.transact_anonymous(
                &mut life,
                &mut fault,
                &mut resident,
                generation(),
                request,
                workspace(),
                |action, wire| { exchange(Some((action, wire))).map(|v| v.unwrap()) }
            ),
            Err(KernelStatus::WouldBlock)
        );
        let operations = control.anonymous_operations;
        let import = control.anonymous_import;
        let capacity = crate::lifecycle::anonymous_test_vm_capacity(&life);
        let placement = life
            .prepare_anonymous_layout(&mut fault, start, request)
            .unwrap();
        assert_eq!(exchange(None), Ok(None));
        assert_eq!(control.anonymous_operations, operations);
        assert_eq!(control.anonymous_import, import);
        assert_eq!(
            crate::lifecycle::anonymous_test_vm_capacity(&life),
            capacity
        );
        assert_eq!(
            life.prepare_anonymous_layout(&mut fault, start, request),
            Ok(placement)
        );
    }
    let result = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            request,
            workspace(),
            |action, wire| exchange(Some((action, wire))).map(|v| v.unwrap()),
        )
        .unwrap();
    assert_eq!(result.state, MemoryOperationState::Prepared);
}

// Joint Source/anonymous admission uses the existing namespace and real HandleTable. These
// mechanism fixtures do not authenticate a Package IPC request or exercise a public factory.
fn source_creation_for_namespace(
    control: &MemoryControlAuthority,
    start: StartFact,
    request: MemoryControlAnonymousRequest,
) -> (ActiveMemoryControlFact, crate::objects::SourceCreation) {
    use shared::{
        package_catalog_service::NodePublication,
        package_manifest::ObjectKind,
        sealed_object::{ContentBinding, PERMISSION_READ},
    };
    let object = ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap();
    let active = control.active_fact(object, start).unwrap();
    let binding = control.anonymous_import.unwrap();
    let mut hasher = blake3::Hasher::new();
    hasher.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    hasher.update(&1u64.to_le_bytes());
    hasher.update(&[0x7a]);
    let virtual_reservation = MemoryOperationRequest {
        operation_id: request.operation_id + 1,
        machine_policy_epoch: binding.machine_policy_epoch,
        boot_generation: active.generation().raw(),
        logical_workspace_id: binding.workspace_id,
        logical_workspace_generation: binding.workspace_generation,
        workspace: workspace().unwrap(),
        object: MemoryObjectIdentity {
            slot: request.object.slot,
            generation: binding.object_generation,
        },
        mapping: MappingIdentity {
            id: u64::from(request.mapping_id),
            epoch: 1,
        },
        range: PageRange {
            base_page: 0,
            page_count: 1,
        },
        method: MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    };
    let residency = MemoryOperationRequest {
        operation_id: virtual_reservation.operation_id + 1,
        method: MemoryMethod::CacheResident { execute: false },
        ..virtual_reservation
    };
    (
        active,
        crate::objects::SourceCreation {
            producer: crate::capability::SourceProducerKey {
                boot_generation: active.generation().raw(),
                control: active.object(),
                control_epoch: active.control_epoch(),
                process: start.process,
                lifecycle_epoch: start.lifecycle_epoch.raw(),
                operation_id: residency.operation_id,
            },
            // Identity fixture only; public Begin must separately authenticate the actual Package
            // provider Invocation and keeper. This function never claims to be that composite.
            keeper: crate::objects::PackageKeeper {
                process: ObjectRef::new(HandleType::Process, 7, 9).unwrap(),
                lifecycle_epoch: LifecycleEpoch::new(13).unwrap(),
            },
            content: ContentBinding {
                store_id: [1; 32],
                publication: NodePublication {
                    revision: [2; 32],
                    winner_record_id: [3; 32],
                    ref_sequence: 4,
                },
                trust_epoch: 5,
                object_index: 0,
                kind: ObjectKind::Content,
                object_hash: *hasher.finalize().as_bytes(),
                byte_length: 1,
                maximum_permissions: PERMISSION_READ,
            },
            virtual_reservation,
            residency,
        },
    )
}

struct SourceUncertainTransport;
impl crate::boot_resident_gateway::BootResidentExchangeTransport for SourceUncertainTransport {
    fn publish_scratch(&mut self, _: &[u8; 4096]) -> Result<(), KernelStatus> {
        panic!("these admission fixtures never write Source bytes");
    }
    fn exchange_in_place(
        &mut self,
        _: &mut [u8; 4096],
    ) -> Result<(), crate::boot_resident_gateway::BootResidentTransportFailure> {
        panic!("Source uses WorkspaceMemory");
    }
    fn exchange_workspace_memory_in_place(
        &mut self,
        _: &mut [u8; 4096],
    ) -> Result<(), crate::boot_resident_gateway::BootResidentTransportFailure> {
        Err(crate::boot_resident_gateway::BootResidentTransportFailure::Uncertain)
    }
}
fn source_uncertain_gateway(
) -> crate::boot_resident_gateway::BootResidentGatewayAdapter<SourceUncertainTransport, 1> {
    let mut gateway = crate::boot_resident_gateway::BootResidentGatewayAdapter::for_test(
        SourceUncertainTransport,
        generation(),
        9,
    );
    gateway.hivebase_workspace = Some(workspace().unwrap());
    gateway
}

#[test]
fn source_reservation_advances_original_bounds_and_holds_prepare_order_until_physical_cancel() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    let mut objects = ObjectAuthority::<2, 480>::new();
    let (active, creation) = source_creation_for_namespace(&control, start, request);
    let id = control
        .reserve_source_producer(
            active,
            &mut life,
            &mut objects,
            creation,
            workspace().unwrap(),
            |_| Ok(()),
        )
        .unwrap();
    let held = control.anonymous_import.unwrap();
    assert_eq!(held.last_operation_id, creation.residency.operation_id);
    assert_eq!(
        held.next_object_slot,
        u64::from(creation.residency.object.slot) + 1
    );
    assert_eq!(held.next_mapping_id, creation.residency.mapping.id + 1);
    assert_eq!(held.pending_cache.and_then(CacheNamespacePending::source_id), Some(id));
    assert_eq!(
        (
            life.process_handle_table(start.process).unwrap().pending(),
            life.process_handle_table(start.process).unwrap().occupied()
        ),
        (1, 0)
    );
    let table_held = life.initial_handle_table_snapshot(start.process).unwrap();
    assert_eq!(
        control.reserve_source_producer(
            active,
            &mut life,
            &mut objects,
            creation,
            workspace().unwrap(),
            |_| Ok(())
        ),
        Ok(id)
    );
    assert_eq!(control.anonymous_import.unwrap(), held);
    assert_eq!(
        life.initial_handle_table_snapshot(start.process).unwrap(),
        table_held
    );
    let later = MemoryControlAnonymousRequest {
        operation_id: creation.residency.operation_id + 1,
        object: BootMemoryImportIdentity {
            slot: creation.residency.object.slot + 1,
            generation: creation.residency.object.generation,
        },
        mapping_id: creation.residency.mapping.id as u32 + 1,
        ..request
    };
    assert_eq!(
        control.transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            later,
            workspace(),
            |_, _| panic!("Source barrier precedes HS")
        ),
        Err(KernelStatus::WouldBlock)
    );
    control.settle_source_prepare_barrier(&objects, id).unwrap();
    assert_eq!(
        control.anonymous_import.unwrap().pending_cache.and_then(CacheNamespacePending::source_id),
        Some(id)
    );
    objects.cancel_source_build(id).unwrap();
    let mut gateway = source_uncertain_gateway();
    assert!(objects
        .drive_source_cache(
            id,
            crate::objects::SourceGatewayAction::Close,
            &mut resident,
            &mut gateway
        )
        .unwrap()
        .is_none());
    control
        .cancel_source_producer_reservation(&mut life, &mut objects, id)
        .unwrap();
    assert_eq!(
        control.anonymous_import.unwrap().pending_cache.and_then(CacheNamespacePending::source_id),
        None
    );
    assert!(life
        .process_handle_table(start.process)
        .unwrap()
        .is_quiescent());
    objects.retire_source(id).unwrap();
    // Cancellation never lowers the original highwaters; the later anonymous operation can
    // now pass admission, and its first HS request keeps its own exact identity.
    let result = control
        .transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            later,
            workspace(),
            |action, wire| {
                assert_eq!(action, WorkspaceMemoryAction::Prepare);
                assert_eq!(wire.operation_id, later.operation_id);
                Ok(MemoryOperationState::Prepared)
            },
        )
        .unwrap();
    assert_eq!(result.operation_id, later.operation_id);
    assert_eq!(result.state, MemoryOperationState::Prepared);
}

#[test]
fn unknown_source_prepare_stays_a_barrier_after_cancel_and_never_frees_the_mm_slot() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    let mut objects = ObjectAuthority::<2, 480>::new();
    let (active, creation) = source_creation_for_namespace(&control, start, request);
    let id = control
        .reserve_source_producer(
            active,
            &mut life,
            &mut objects,
            creation,
            workspace().unwrap(),
            |_| Ok(()),
        )
        .unwrap();
    let mut gateway = source_uncertain_gateway();
    assert!(matches!(
        objects.drive_source_cache(
            id,
            crate::objects::SourceGatewayAction::Provision,
            &mut resident,
            &mut gateway
        ),
        Err(WorkspaceMemoryExchangeFailure::Uncertain)
    ));
    control.settle_source_prepare_barrier(&objects, id).unwrap();
    objects.cancel_source_build(id).unwrap();
    assert!(matches!(
        objects.drive_source_cache(
            id,
            crate::objects::SourceGatewayAction::Close,
            &mut resident,
            &mut gateway
        ),
        Err(WorkspaceMemoryExchangeFailure::Uncertain)
    ));
    control.settle_source_prepare_barrier(&objects, id).unwrap();
    assert_eq!(
        control.anonymous_import.unwrap().pending_cache.and_then(CacheNamespacePending::source_id),
        Some(id)
    );
    assert!(matches!(
        objects.cancelled_source_reservation(id),
        Err(KernelStatus::WrongState)
    ));
    let held = control.anonymous_import.unwrap();
    let table_held = life.initial_handle_table_snapshot(start.process).unwrap();
    assert_eq!(
        control.cancel_source_producer_reservation(&mut life, &mut objects, id),
        Err(KernelStatus::WrongState)
    );
    assert_eq!(control.anonymous_import.unwrap(), held);
    assert_eq!(
        life.initial_handle_table_snapshot(start.process).unwrap(),
        table_held
    );
    assert!(life
        .process_handle_table(start.process)
        .unwrap()
        .has_unpublished_staging());
    let later = MemoryControlAnonymousRequest {
        operation_id: creation.residency.operation_id + 1,
        ..request
    };
    assert_eq!(
        control.transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            later,
            workspace(),
            |_, _| panic!("unknown source cannot be overtaken")
        ),
        Err(KernelStatus::WouldBlock)
    );
}

#[test]
fn old_source_terminal_cannot_clear_a_later_prepare_and_cancel_survives_control_withdrawal() {
    let (mut control, mut life, start, request) = setup();
    let mut resident = resident();
    let mut objects = ObjectAuthority::<2, 480>::new();
    let (active, first) = source_creation_for_namespace(&control, start, request);
    let first_id = control
        .reserve_source_producer(
            active,
            &mut life,
            &mut objects,
            first,
            workspace().unwrap(),
            |_| Ok(()),
        )
        .unwrap();
    objects.cancel_source_build(first_id).unwrap();
    let mut gateway = source_uncertain_gateway();
    objects
        .drive_source_cache(
            first_id,
            crate::objects::SourceGatewayAction::Close,
            &mut resident,
            &mut gateway,
        )
        .unwrap();
    control
        .cancel_source_producer_reservation(&mut life, &mut objects, first_id)
        .unwrap();

    let (_, second) = source_creation_for_namespace(
        &control,
        start,
        MemoryControlAnonymousRequest {
            operation_id: first.residency.operation_id,
            object: BootMemoryImportIdentity {
                slot: first.residency.object.slot + 1,
                ..request.object
            },
            mapping_id: first.residency.mapping.id as u32 + 1,
            ..request
        },
    );
    let second_id = control
        .reserve_source_producer(
            active,
            &mut life,
            &mut objects,
            second,
            workspace().unwrap(),
            |_| Ok(()),
        )
        .unwrap();
    let later = control.anonymous_import.unwrap();
    let table_held = life.initial_handle_table_snapshot(start.process).unwrap();
    assert_eq!(later.pending_cache.and_then(CacheNamespacePending::source_id), Some(second_id));

    // Exact old terminal replay owns no table token and cannot settle another Source's gate.
    control
        .cancel_source_producer_reservation(&mut life, &mut objects, first_id)
        .unwrap();
    assert_eq!(control.anonymous_import.unwrap(), later);
    assert_eq!(
        life.initial_handle_table_snapshot(start.process).unwrap(),
        table_held
    );
    objects.retire_source(first_id).unwrap();

    let revoke = control.preflight_revoke(active.object(), start).unwrap();
    control.commit_begin_revocation(revoke);
    assert_eq!(control.phase(), MemoryControlPhase::Revoking);
    assert_eq!(
        control.reserve_source_producer(
            active,
            &mut life,
            &mut objects,
            second,
            workspace().unwrap(),
            |_| panic!("withdrawn control cannot admit Source creation"),
        ),
        Err(KernelStatus::ProviderDead)
    );
    assert_eq!(control.anonymous_import.unwrap(), later);
    objects.cancel_source_build(second_id).unwrap();
    objects
        .drive_source_cache(
            second_id,
            crate::objects::SourceGatewayAction::Close,
            &mut resident,
            &mut gateway,
        )
        .unwrap();
    control
        .cancel_source_producer_reservation(&mut life, &mut objects, second_id)
        .unwrap();
    assert_eq!(control.phase(), MemoryControlPhase::Revoking);
    assert_eq!(
        control.anonymous_import.unwrap().pending_cache.and_then(CacheNamespacePending::source_id),
        None
    );
    assert!(life
        .process_handle_table(start.process)
        .unwrap()
        .is_quiescent());
    objects.retire_source(second_id).unwrap();
    let bounds = control.anonymous_import.unwrap();
    let snapshot = life.initial_handle_table_snapshot(start.process).unwrap();
    assert_eq!(
        control.cancel_source_producer_reservation(&mut life, &mut objects, first_id),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(control.anonymous_import.unwrap(), bounds);
    assert_eq!(
        life.initial_handle_table_snapshot(start.process).unwrap(),
        snapshot
    );
}

#[test]
fn source_cannot_overtake_anonymous_unknown_prepare_or_spend_rejected_capacity() {
    let (mut control, mut life, start, request) = setup();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    let mut objects = ObjectAuthority::<2, 480>::new();
    let (active, mut creation) = source_creation_for_namespace(&control, start, request);
    assert_eq!(
        control.transact_anonymous(
            &mut life,
            &mut fault,
            &mut resident,
            generation(),
            request,
            workspace(),
            |_, _| Err(WorkspaceMemoryExchangeFailure::Uncertain)
        ),
        Err(KernelStatus::WouldBlock)
    );
    creation.virtual_reservation.object.slot += 1;
    creation.residency.object.slot += 1;
    creation.virtual_reservation.mapping.id += 1;
    creation.residency.mapping.id += 1;
    let bounds = control.anonymous_import.unwrap();
    let snapshot = life.initial_handle_table_snapshot(start.process).unwrap();
    assert_eq!(
        control.reserve_source_producer(
            active,
            &mut life,
            &mut objects,
            creation,
            workspace().unwrap(),
            |_| Ok(())
        ),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(control.anonymous_import.unwrap(), bounds);
    assert_eq!(
        life.initial_handle_table_snapshot(start.process).unwrap(),
        snapshot
    );
    assert_eq!(objects.find_source_creation(creation), Ok(None));
    let (mut control, mut life, start, request) = setup();
    let (active, creation) = source_creation_for_namespace(&control, start, request);
    let buffer = objects.mint_buffer(&[0x7a]).unwrap();
    let available = life
        .process_handle_table(start.process)
        .unwrap()
        .available();
    for index in 0..available {
        if index != 0 {
            objects.retain(buffer).unwrap();
        }
        life.live_handles(start.process)
            .unwrap()
            .issue(
                buffer,
                GrantCeiling::new(
                    GrantBounds::new(Rights::from_bits(1), Deadline::new(100, 3), 1, 0),
                    objects.current_revocation(buffer).unwrap(),
                ),
            )
            .unwrap();
    }
    let bounds = control.anonymous_import.unwrap();
    assert_eq!(
        control.reserve_source_producer(
            active,
            &mut life,
            &mut objects,
            creation,
            workspace().unwrap(),
            |_| Ok(())
        ),
        Err(KernelStatus::HandleTableFull)
    );
    assert_eq!(control.anonymous_import.unwrap(), bounds);
    let (mut control, mut life, start, request) = setup();
    let (active, creation) = source_creation_for_namespace(&control, start, request);
    let bounds = control.anonymous_import.unwrap();
    let snapshot = life.initial_handle_table_snapshot(start.process).unwrap();
    let mut empty_owner = ObjectAuthority::<0, 480>::new();
    assert_eq!(
        control.reserve_source_producer(
            active,
            &mut life,
            &mut empty_owner,
            creation,
            workspace().unwrap(),
            |_| Ok(())
        ),
        Err(KernelStatus::ResourceExhausted)
    );
    assert_eq!(control.anonymous_import.unwrap(), bounds);
    assert_eq!(
        life.initial_handle_table_snapshot(start.process).unwrap(),
        snapshot
    );
}

#[test]
fn source_admission_binds_current_mm_namespace_and_rejects_drift_before_any_reservation() {
    let (mut control, mut life, start, request) = setup();
    let (active, creation) = source_creation_for_namespace(&control, start, request);
    let mut objects = ObjectAuthority::<2, 480>::new();
    let bounds = control.anonymous_import.unwrap();
    let snapshot = life.initial_handle_table_snapshot(start.process).unwrap();
    for changed in [
        crate::objects::SourceCreation {
            producer: crate::capability::SourceProducerKey {
                control_epoch: active.control_epoch() + 1,
                ..creation.producer
            },
            ..creation
        },
        crate::objects::SourceCreation {
            producer: crate::capability::SourceProducerKey {
                lifecycle_epoch: start.lifecycle_epoch.raw() + 1,
                ..creation.producer
            },
            ..creation
        },
        crate::objects::SourceCreation {
            virtual_reservation: MemoryOperationRequest {
                logical_workspace_id: creation.virtual_reservation.logical_workspace_id + 1,
                ..creation.virtual_reservation
            },
            residency: MemoryOperationRequest {
                logical_workspace_id: creation.residency.logical_workspace_id + 1,
                ..creation.residency
            },
            ..creation
        },
        crate::objects::SourceCreation {
            virtual_reservation: MemoryOperationRequest {
                object: MemoryObjectIdentity {
                    generation: creation.virtual_reservation.object.generation + 1,
                    ..creation.virtual_reservation.object
                },
                ..creation.virtual_reservation
            },
            residency: MemoryOperationRequest {
                object: MemoryObjectIdentity {
                    generation: creation.residency.object.generation + 1,
                    ..creation.residency.object
                },
                ..creation.residency
            },
            ..creation
        },
    ] {
        assert_eq!(
            control.reserve_source_producer(
                active,
                &mut life,
                &mut objects,
                changed,
                workspace().unwrap(),
                |_| Ok(())
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(control.anonymous_import.unwrap(), bounds);
        assert_eq!(
            life.initial_handle_table_snapshot(start.process).unwrap(),
            snapshot
        );
        assert_eq!(objects.find_source_creation(changed), Ok(None));
    }
    assert_eq!(
        control.reserve_source_producer(
            active,
            &mut life,
            &mut objects,
            creation,
            workspace().unwrap(),
            |_| Err(KernelStatus::StalePermit)
        ),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(control.anonymous_import.unwrap(), bounds);
    assert_eq!(
        life.initial_handle_table_snapshot(start.process).unwrap(),
        snapshot
    );
}

#[test]
fn factory_birth_consumes_original_import_bounds_and_keeps_closed_ack_replay_until_next_birth() {
    let (mut control, mut life, start, request) = setup();
    let mut objects = ObjectAuthority::<2, 480>::new();
    let (active, creation) = source_creation_for_namespace(&control, start, request);
    let validate = |fact| if fact == active { Ok(()) } else { Err(KernelStatus::StalePermit) };
    let id = control.reserve_source_factory_producer(active, &mut life, &mut objects,
        creation, workspace().unwrap(), validate).unwrap();
    assert!(objects.source_business_pending(id).unwrap());
    let consumed = control.anonymous_import.unwrap();
    let query = shared::memory_control_source::MemoryControlSourceRequest {
        action: shared::memory_control_source::MemoryControlSourceAction::Query,
        reply: RawHandle::INVALID,
        virtual_operation: creation.virtual_reservation.operation_id,
        residency_operation: creation.residency.operation_id,
        object: creation.residency.object,
        mapping_id: creation.residency.mapping.id,
        source_identity: 0,
        buffer: RawHandle::INVALID,
    };
    assert_eq!(control.lookup_source_factory(active, &objects, query), Ok(Some(id)));
    assert_eq!(control.source_no_owner_receipt(active, &objects, query), Ok(false));
    assert_eq!(objects.source_factory_state(id), Ok(shared::memory_service::MmSourceFactoryState::Building));
    assert_eq!(control.lookup_source_factory(active, &objects,
        shared::memory_control_source::MemoryControlSourceRequest { source_identity: id.identity(), ..query }), Ok(Some(id)));
    for wrong in [
        shared::memory_control_source::MemoryControlSourceRequest { object: MemoryObjectIdentity { slot: query.object.slot+1, ..query.object }, ..query },
        shared::memory_control_source::MemoryControlSourceRequest { mapping_id: query.mapping_id+1, ..query },
    ] {
        assert_eq!(control.lookup_source_factory(active, &objects, wrong), Err(KernelStatus::StalePermit));
    }
    assert_eq!(control.lookup_source_factory(active, &objects,
        shared::memory_control_source::MemoryControlSourceRequest {
            virtual_operation: query.virtual_operation+4, residency_operation: query.residency_operation+4, ..query
        }), Ok(None));
    assert_eq!(consumed.last_operation_id, creation.residency.operation_id);
    assert_eq!(control.reserve_source_factory_producer(active, &mut life, &mut objects,
        creation, workspace().unwrap(), validate), Ok(id));
    assert_eq!(control.anonymous_import.unwrap(), consumed);
    objects.cancel_source_build(id).unwrap();
    let mut gateway = source_uncertain_gateway();
    objects.drive_source_cache(id, crate::objects::SourceGatewayAction::Close,
        &mut resident(), &mut gateway).unwrap();
    control.settle_source_prepare_barrier(&objects, id).unwrap();
    assert_eq!(control.lookup_source_factory(active, &objects, query), Ok(Some(id)));
    assert_eq!(objects.source_factory_state(id), Ok(shared::memory_service::MmSourceFactoryState::Closed));
    let held = control.anonymous_import.unwrap();
    let table = life.initial_handle_table_snapshot(start.process).unwrap();
    let virtual_reservation = MemoryOperationRequest {
        operation_id: creation.residency.operation_id+1,
        object: MemoryObjectIdentity { slot: creation.residency.object.slot+1, ..creation.residency.object },
        mapping: MappingIdentity { id: creation.residency.mapping.id+1, ..creation.residency.mapping },
        ..creation.virtual_reservation
    };
    let next = crate::objects::SourceCreation {
        producer: crate::capability::SourceProducerKey {
            operation_id: virtual_reservation.operation_id+1, ..creation.producer
        },
        virtual_reservation,
        residency: MemoryOperationRequest {
            operation_id: virtual_reservation.operation_id+1,
            method: creation.residency.method,
            ..virtual_reservation
        },
        ..creation
    };
    assert_eq!(control.reserve_source_factory_producer(active, &mut life, &mut objects,
        next, workspace().unwrap(), validate), Err(KernelStatus::WouldBlock));
    assert_eq!(control.consume_source_absence(active, &objects,
        shared::memory_control_source::MemoryControlSourceRequest {
            action: shared::memory_control_source::MemoryControlSourceAction::Cancel,
            virtual_operation: next.virtual_reservation.operation_id,
            residency_operation: next.residency.operation_id, object: next.residency.object,
            mapping_id: next.residency.mapping.id, ..query
        }, validate), Err(KernelStatus::WouldBlock));
    assert_eq!(control.anonymous_import.unwrap(), held);
    assert_eq!(life.initial_handle_table_snapshot(start.process).unwrap(), table);
    objects.acknowledge_source_business(id).unwrap();
    objects.acknowledge_source_business(id).unwrap();
    assert_eq!(objects.source_creation(id), Ok(creation));
    let next_id = control.reserve_source_factory_producer(active, &mut life, &mut objects,
        next, workspace().unwrap(), validate).unwrap();
    assert_eq!(next_id.slot, id.slot);
    assert_eq!(next_id.generation, id.generation+1);
    assert_eq!(objects.source_creation(id), Err(KernelStatus::StaleHandle));
    assert_eq!(control.lookup_source_factory(active, &objects,
        shared::memory_control_source::MemoryControlSourceRequest { source_identity: id.identity(), ..query }),
        Err(KernelStatus::StaleHandle));
    assert!(objects.source_business_pending(next_id).unwrap());
    assert_eq!(control.anonymous_import.unwrap().pending_cache.and_then(CacheNamespacePending::source_id), Some(next_id));
    assert_eq!(control.anonymous_import.unwrap().last_operation_id, next.residency.operation_id);
}

#[test]
fn consumed_source_absence_is_exact_and_cannot_be_reborn_or_inferred_from_a_prefix() {
    use shared::memory_control_source::{MemoryControlSourceAction, MemoryControlSourceRequest};
    let (mut control, mut life, start, request) = setup();
    let mut objects = ObjectAuthority::<2, 480>::new();
    let (active, creation) = source_creation_for_namespace(&control, start, request);
    let cancel = MemoryControlSourceRequest {
        action: MemoryControlSourceAction::Cancel, reply: RawHandle::INVALID,
        virtual_operation: creation.virtual_reservation.operation_id + 4,
        residency_operation: creation.residency.operation_id + 4,
        object: MemoryObjectIdentity { slot: creation.residency.object.slot + 2, ..creation.residency.object },
        mapping_id: creation.residency.mapping.id + 2,
        source_identity: 0, buffer: RawHandle::INVALID,
    };
    let initial = control.anonymous_import.unwrap();
    let table = life.initial_handle_table_snapshot(start.process).unwrap();
    assert_eq!(control.source_no_owner_receipt(active, &objects, cancel), Ok(false));
    assert_eq!(control.consume_source_absence(active, &objects,
        MemoryControlSourceRequest { action: MemoryControlSourceAction::Query, ..cancel }, |_| Ok(())),
        Err(KernelStatus::InvalidDescriptor));
    assert_eq!(control.consume_source_absence(active, &objects, cancel, |_| Err(KernelStatus::StalePermit)),
        Err(KernelStatus::StalePermit));
    assert_eq!(control.anonymous_import.unwrap(), initial);
    control.consume_source_absence(active, &objects, cancel, |_| Ok(())).unwrap();
    let consumed = control.anonymous_import.unwrap();
    assert_eq!(control.source_no_owner_receipt(active, &objects,
        MemoryControlSourceRequest { action: MemoryControlSourceAction::Query, ..cancel }), Ok(true));
    control.consume_source_absence(active, &objects, cancel, |_| Ok(())).unwrap();
    assert_eq!(control.anonymous_import.unwrap(), consumed);
    assert_eq!(life.initial_handle_table_snapshot(start.process).unwrap(), table);
    assert_eq!(objects.find_source_factory_producer(SourceNoOwner::key(active, cancel).producer), Ok(None));
    // IDs below the consumed bounds include holes, not negative receipts.
    for wrong in [
        MemoryControlSourceRequest { virtual_operation: cancel.virtual_operation - 2, residency_operation: cancel.residency_operation - 2, ..cancel },
        MemoryControlSourceRequest { object: MemoryObjectIdentity { slot: cancel.object.slot - 1, ..cancel.object }, ..cancel },
        MemoryControlSourceRequest { mapping_id: cancel.mapping_id - 1, ..cancel },
        MemoryControlSourceRequest { object: MemoryObjectIdentity { generation: cancel.object.generation + 1, ..cancel.object }, ..cancel },
    ] {
        assert_eq!(control.source_no_owner_receipt(active, &objects, wrong), Ok(false));
        assert_eq!(control.consume_source_absence(active, &objects, wrong, |_| Ok(())), Err(KernelStatus::StalePermit));
        assert_eq!(control.anonymous_import.unwrap(), consumed);
    }
    // Even the exact cancelled identity cannot acquire a Source later.
    let negative_virtual = MemoryOperationRequest {
        operation_id: cancel.virtual_operation, object: cancel.object,
        mapping: MappingIdentity { id: cancel.mapping_id, ..creation.virtual_reservation.mapping },
        ..creation.virtual_reservation
    };
    let negative_creation = crate::objects::SourceCreation {
        producer: SourceNoOwner::key(active, cancel).producer,
        virtual_reservation: negative_virtual,
        residency: MemoryOperationRequest { operation_id: cancel.residency_operation,
            method: creation.residency.method, ..negative_virtual },
        ..creation
    };
    assert_eq!(control.reserve_source_factory_producer(active, &mut life, &mut objects,
        negative_creation, workspace().unwrap(), |_| Ok(())), Err(KernelStatus::StalePermit));
    let next = MemoryControlSourceRequest {
        virtual_operation: cancel.residency_operation + 1, residency_operation: cancel.residency_operation + 2,
        object: MemoryObjectIdentity { slot: cancel.object.slot + 1, ..cancel.object }, mapping_id: cancel.mapping_id + 1,
        ..cancel
    };
    assert_eq!(control.consume_source_absence(active, &objects, next, |_| Err(KernelStatus::DeadlineExceeded)),
        Err(KernelStatus::DeadlineExceeded));
    assert_eq!(control.anonymous_import.unwrap(), consumed);
    control.consume_source_absence(active, &objects, next, |_| Ok(())).unwrap();
    assert_eq!(control.source_no_owner_receipt(active, &objects, next), Ok(true));
    assert_eq!(control.source_no_owner_receipt(active, &objects, cancel), Ok(false));
    assert_eq!(life.initial_handle_table_snapshot(start.process).unwrap(), table);
}


#[test]
fn ordinary_initial_namespace_is_pure_then_consumes_the_original_four_cursors() {
    let (mut control, _life, start, _) = setup();
    let active = control.active_fact(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap(), start).unwrap();
    let before = control.anonymous_import.unwrap();
    let prepared = control.prepare_ordinary_initial_namespace(active, workspace().unwrap(), 1, 1, 1).unwrap();
    let replay = control.prepare_ordinary_initial_namespace(active, workspace().unwrap(), 1, 1, 1).unwrap();
    assert_eq!(control.anonymous_import.unwrap(), before);
    assert_eq!(prepared.virtual_reservation(), replay.virtual_reservation());
    assert_eq!(prepared.security_scope().raw(), 0x7001);
    drop(replay);
    let (virtual_request, preserve) = control.commit_ordinary_initial_namespace(prepared);
    assert_eq!(virtual_request.object.slot, before.next_object_slot as u32);
    assert_eq!(virtual_request.mapping.id, before.next_mapping_id);
    assert_eq!(preserve.operation_id, virtual_request.operation_id + 1);
    assert_eq!(preserve.method, MemoryMethod::PreserveCommit);
    let next = control.prepare_ordinary_initial_namespace(active, workspace().unwrap(), 1, 1, 1).unwrap();
    assert_eq!(next.virtual_reservation().object.slot, virtual_request.object.slot + 1);
    assert_eq!(next.virtual_reservation().mapping.id, virtual_request.mapping.id + 1);
    assert_eq!(next.virtual_reservation().operation_id, preserve.operation_id + 1);
    assert_eq!(next.security_scope().raw(), 0x7002);
    assert!(control.anonymous_operations.iter().all(Option::is_none));
}

#[test]
fn ordinary_initial_namespace_rejects_pending_and_exhaustion_without_consuming_ids() {
    let (mut control, mut life, start, request) = setup();
    let active = control.active_fact(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap(), start).unwrap();
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut resident = resident();
    let _ = transact(&mut control, &mut life, &mut fault, &mut resident, request, Err(WorkspaceMemoryExchangeFailure::Uncertain));
    let before = control.anonymous_import.unwrap();
    assert_eq!(control.prepare_ordinary_initial_namespace(active, workspace().unwrap(), 1, 1, 1).err(), Some(KernelStatus::WouldBlock));
    assert_eq!(control.anonymous_import.unwrap(), before);
    let (mut control, _life, start, _) = setup();
    let active = control.active_fact(ObjectRef::new(HandleType::MemoryControl, 0, 1).unwrap(), start).unwrap();
    control.anonymous_import.as_mut().unwrap().next_security_scope = u64::MAX;
    let before = control.anonymous_import.unwrap();
    assert_eq!(control.prepare_ordinary_initial_namespace(active, workspace().unwrap(), 1, 1, 1).err(), Some(KernelStatus::ResourceExhausted));
    assert_eq!(control.anonymous_import.unwrap(), before);
}

/// Borrow the original owners from the ordinary fixture. This is an admission-only bridge:
/// no Package authentication or HS materialization is inferred from the Source identity fixture.
pub(crate) fn probe_ordinary_namespace_interleaving<
    const P:usize,const T:usize,const Q:usize,const H:usize,const AS:usize,const A:usize,
    PUB:ProcessPublicationAccess+ProcessHandleTableAccess<H>,const VM:usize,const FV:usize,
    const RP:usize,const RA:usize,
>(control:&mut MemoryControlAuthority,life:&mut StartCommitAuthority<P,T,Q,H,AS,A,PUB,VM>,
    fault:&mut FaultDispatchAuthority<T,AS,FV>,resident:&mut ResidentPageAuthority<RP,RA>,
    active:ActiveMemoryControlFact,objects:&mut ObjectAuthority<2,480>,kind:u8,blocked:bool,
)->(crate::objects::SourceCreation,MemoryControlAnonymousRequest) {
    let initial=control.anonymous_import.unwrap();
    let start=active.start();
    let mut anonymous=anonymous_test_request(start);
    anonymous.operation_id=initial.last_operation_id+1;
    anonymous.object.slot=initial.next_object_slot as u32;
    anonymous.object.generation=initial.object_generation;
    anonymous.mapping_id=initial.next_mapping_id as u32;
    anonymous.import_digest=initial.transfer_digest;
    let (_,seed)=source_creation_for_namespace(control,start,anonymous);
    let creation=control.source_creation_for_test(active,seed.keeper,workspace().unwrap(),seed.content);
    let cancel=shared::memory_control_source::MemoryControlSourceRequest {
        action:shared::memory_control_source::MemoryControlSourceAction::Cancel,
        reply:RawHandle::INVALID,virtual_operation:creation.virtual_reservation.operation_id,
        residency_operation:creation.residency.operation_id,object:creation.residency.object,
        mapping_id:creation.residency.mapping.id,source_identity:0,buffer:RawHandle::INVALID,
    };
    let table=life.initial_handle_table_snapshot(start.process).unwrap();
    let reservations=life.live_handles(start.process).unwrap().source_reservation_count();
    let mut seen=0;
    let owner=objects.prepare_source_mm_death(active,life.live_handles(start.process).unwrap(),
        |_|{seen+=1;Ok(())}).unwrap();
    let anonymous_slots=control.anonymous_operations;
    let capacity=life.address_space_free_pool_pages();
    let mut hs_calls=0;
    let mut invoke=|control:&mut MemoryControlAuthority,
        life:&mut StartCommitAuthority<P,T,Q,H,AS,A,PUB,VM>,
        fault:&mut FaultDispatchAuthority<T,AS,FV>,resident:&mut ResidentPageAuthority<RP,RA>,
        objects:&mut ObjectAuthority<2,480>|->Result<(),KernelStatus> {
        match kind {
            0=>control.reserve_source_producer(active,life,objects,creation,workspace().unwrap(),|_|Ok(())).map(|_|()),
            1=>control.reserve_source_factory_producer(active,life,objects,creation,workspace().unwrap(),|_|Ok(())).map(|_|()),
            2=>control.consume_source_absence(active,objects,cancel,|_|Ok(())),
            3=>control.transact_anonymous(life,fault,resident,active.generation(),anonymous,workspace(),
                |_,_|{hs_calls+=1;Ok(MemoryOperationState::Prepared)}).map(|observation| {
                    assert_eq!(observation.state,MemoryOperationState::Prepared,"{observation:?}");
                }),
            _=>panic!("only the four original admission paths"),
        }
    };
    let result=invoke(control,life,fault,resident,objects);
    if blocked {
        assert_eq!(result,Err(KernelStatus::WouldBlock),"kind {kind}");
        assert_eq!(invoke(control,life,fault,resident,objects),Err(KernelStatus::WouldBlock));
        assert_eq!(control.anonymous_import.unwrap(),initial);
        assert_eq!(control.anonymous_operations,anonymous_slots);
        assert_eq!(life.initial_handle_table_snapshot(start.process).unwrap(),table);
        assert_eq!(life.live_handles(start.process).unwrap().source_reservation_count(),reservations);
        let mut after_seen=0;
        let after=objects.prepare_source_mm_death(active,life.live_handles(start.process).unwrap(),
            |_|{after_seen+=1;Ok(())}).unwrap();
        assert!(owner==after);
        assert_eq!(seen,after_seen);
        assert_eq!(objects.find_source_creation(creation),Ok(None));
        assert_eq!(objects.find_source_factory_producer(creation.producer),Ok(None));
        assert_eq!(life.address_space_free_pool_pages(),capacity);
        assert_eq!(hs_calls,0);
    } else {
        assert_eq!(result,Ok(()),"kind {kind}");
        let admitted=control.anonymous_import.unwrap();
        assert_eq!(invoke(control,life,fault,resident,objects),Ok(()));
        assert_eq!(control.anonymous_import.unwrap(),admitted);
        if kind<2 {
            let id=objects.find_source_creation(creation).unwrap().unwrap();
            assert_eq!(id.slot,0);
            assert_eq!(id.generation,1);
            assert_eq!(life.live_handles(start.process).unwrap().source_reservation_count(),reservations+1);
        }
        if kind==2 {assert_eq!(control.source_no_owner_receipt(active,objects,cancel),Ok(true));}
        assert_eq!(hs_calls,if kind==3 {1}else{0});
    }
    (creation,anonymous)
}

pub(crate) struct OrdinaryNamespaceReplayPrefix {
    creation:crate::objects::SourceCreation,
    source:crate::objects::SourceId,
    anonymous:MemoryControlAnonymousRequest,
}

pub(crate) fn seed_ordinary_namespace_replay_prefix<
    const P:usize,const T:usize,const Q:usize,const H:usize,const AS:usize,const A:usize,
    PUB:ProcessPublicationAccess+ProcessHandleTableAccess<H>,const VM:usize,const FV:usize,
    const RP:usize,const RA:usize,
>(control:&mut MemoryControlAuthority,life:&mut StartCommitAuthority<P,T,Q,H,AS,A,PUB,VM>,
    fault:&mut FaultDispatchAuthority<T,AS,FV>,resident:&mut ResidentPageAuthority<RP,RA>,
    active:ActiveMemoryControlFact,objects:&mut ObjectAuthority<2,480>,
)->OrdinaryNamespaceReplayPrefix {
    let (_,seed)=source_creation_for_namespace(control,active.start(),anonymous_test_request(active.start()));
    let creation=control.source_creation_for_test(active,seed.keeper,workspace().unwrap(),seed.content);
    let source=control.reserve_source_factory_producer(active,life,objects,creation,workspace().unwrap(),|_|Ok(())).unwrap();
    objects.cancel_source_build(source).unwrap();
    let mut gateway=crate::boot_resident_gateway::BootResidentGatewayAdapter::<_,1>::for_test(
        SourceUncertainTransport,active.generation(),9);
    gateway.hivebase_workspace=Some(workspace().unwrap());
    assert!(objects.drive_source_cache(source,crate::objects::SourceGatewayAction::Close,
        resident,&mut gateway).unwrap().is_none());
    assert_eq!(objects.source_factory_state(source),Ok(shared::memory_service::MmSourceFactoryState::Closed));
    control.settle_source_prepare_barrier(objects,source).unwrap();
    assert!(!control.source_prepare_pending());
    let binding=control.anonymous_import.unwrap();
    let mut anonymous=anonymous_test_request(active.start());
    anonymous.operation_id=binding.last_operation_id+1;
    anonymous.object.slot=binding.next_object_slot as u32;
    anonymous.object.generation=binding.object_generation;
    anonymous.mapping_id=binding.next_mapping_id as u32;
    anonymous.import_digest=binding.transfer_digest;
    let mut hs=0;
    let prepared=control.transact_anonymous(life,fault,resident,active.generation(),anonymous,workspace(),
        |_,_|{hs+=1;Ok(MemoryOperationState::Prepared)}).unwrap();
    assert_eq!(prepared.state,MemoryOperationState::Prepared);
    assert_eq!(prepared.rejection,KernelStatus::Success);
    assert_eq!(hs,1);
    OrdinaryNamespaceReplayPrefix {creation,source,anonymous}
}

pub(crate) fn replay_ordinary_namespace_prefix<
    const P:usize,const T:usize,const Q:usize,const H:usize,const AS:usize,const A:usize,
    PUB:ProcessPublicationAccess+ProcessHandleTableAccess<H>,const VM:usize,const FV:usize,
    const RP:usize,const RA:usize,
>(control:&mut MemoryControlAuthority,life:&mut StartCommitAuthority<P,T,Q,H,AS,A,PUB,VM>,
    fault:&mut FaultDispatchAuthority<T,AS,FV>,resident:&mut ResidentPageAuthority<RP,RA>,
    active:ActiveMemoryControlFact,objects:&mut ObjectAuthority<2,480>,prefix:&OrdinaryNamespaceReplayPrefix,
) {
    let bounds=control.anonymous_import.unwrap();
    let anonymous=control.anonymous_operations;
    let table=life.initial_handle_table_snapshot(active.start().process).unwrap();
    let owner=objects.prepare_source_mm_death(active,life.live_handles(active.start().process).unwrap(),|_|Ok(())).unwrap();
    assert_eq!(control.reserve_source_factory_producer(active,life,objects,prefix.creation,
        workspace().unwrap(),|_|Ok(())),Err(KernelStatus::AlreadyCompleted));
    assert_eq!(control.reserve_source_producer(active,life,objects,prefix.creation,
        workspace().unwrap(),|_|Ok(())),Err(KernelStatus::AlreadyCompleted));
    let replay=control.transact_anonymous(life,fault,resident,active.generation(),prefix.anonymous,
        workspace(),|_,_|panic!("known original Prepared request must not perform another HS exchange")).unwrap();
    assert_eq!(replay.state,MemoryOperationState::Prepared);
    assert_eq!(replay.rejection,KernelStatus::Success);
    assert_eq!(control.anonymous_import.unwrap(),bounds);
    assert_eq!(control.anonymous_operations,anonymous);
    assert_eq!(life.initial_handle_table_snapshot(active.start().process).unwrap(),table);
    assert!(owner==objects.prepare_source_mm_death(active,life.live_handles(active.start().process).unwrap(),|_|Ok(())).unwrap());
    assert_eq!(objects.find_source_creation(prefix.creation),Err(KernelStatus::AlreadyCompleted));
    let query=shared::memory_control_source::MemoryControlSourceRequest {
        action:shared::memory_control_source::MemoryControlSourceAction::Query,
        reply:RawHandle::INVALID,virtual_operation:prefix.creation.virtual_reservation.operation_id,
        residency_operation:prefix.creation.residency.operation_id,object:prefix.creation.residency.object,
        mapping_id:prefix.creation.residency.mapping.id,source_identity:0,buffer:RawHandle::INVALID,
    };
    assert_eq!(control.lookup_source_factory(active,objects,query),Ok(Some(prefix.source)));
    assert_eq!(objects.source_factory_state(prefix.source),Ok(shared::memory_service::MmSourceFactoryState::Closed));
}

/// Use the actual profile publication journal around the integration fixture's already prepared
/// bulk mapping. The rest of the test drives the real HS close and ACK tails.
pub(crate) fn track_secret_bulk_publication(control: &mut MemoryControlAuthority,
    committed: &CommittedAnonymousPage, binding: crate::buffer::BulkBufferBinding, buffer: ObjectRef,
) {
    let profile = shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile {
        source_object_id: [0x42; 32], instance: 4, profile_key: binding.profile_key(),
        backing: shared::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous,
        page_count: 1, endpoint_client_slot: 4, mode: MachineBulkBufferMode::WriteTransferred,
        security_class: MemorySecurityClass::SystemSecret, operation_budget: 1, deadline_window_ticks: 100,
    };
    control.bulk_profiles[0] = Some(MemoryControlBulkProfileBinding::from_ordinary_machine_policy(profile).unwrap());
    control.bulk_profile_count = 1;
    control.bulk_profiles[0].as_mut().unwrap().commit_publication(binding.request_id(), committed.start(),
        binding.endpoint(), buffer, Some(binding.provider_reservation()), Some(committed.identity()));
}

pub(crate) fn secret_bulk_publication_state(control: &MemoryControlAuthority) -> (bool, bool, bool, u64) {
    match control.bulk_profiles[0].unwrap() {
        MemoryControlBulkProfileBinding::Ordinary { publication, last_request_id, .. } =>
            (publication.is_some(), publication.is_some_and(|p| p.projection_closed),
                publication.is_some_and(|p| p.physical_close_operation.is_some()), last_request_id),
        _ => unreachable!(),
    }
}
