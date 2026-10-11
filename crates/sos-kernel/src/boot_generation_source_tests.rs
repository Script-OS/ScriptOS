// Finite Host custody/death checks. Ready/Process/D90 come from the original three-root
// production fixture. Content and HS transport are fixtures; this is no Package IPC/factory
// or Guest acceptance.
use super::*;
use crate::objects::{PackageKeeper, SourceGatewayAction};
use shared::{
    package_catalog_service::NodePublication,
    package_manifest::ObjectKind,
    sealed_object::{ContentBinding, PERMISSION_READ},
    workspace_memory_gateway::WorkspaceMemoryAction,
};

fn content() -> ContentBinding {
    let mut hash = blake3::Hasher::new();
    hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    hash.update(&1u64.to_le_bytes());
    hash.update(&[0x7a]);
    ContentBinding {
        store_id: [1; 32],
        publication: NodePublication {
            revision: [2; 32],
            winner_record_id: [3; 32],
            ref_sequence: 4,
        },
        trust_epoch: 5,
        object_index: 0,
        kind: ObjectKind::Content,
        object_hash: *hash.finalize().as_bytes(),
        byte_length: 1,
        maximum_permissions: PERMISSION_READ,
    }
}

#[test]
fn ready_mm_fatal_retains_unknown_prepare_seal_and_closed_source_until_frozen_table_cancel() {
    use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure;
    use crate::memory_control::MemoryControlPhase;
    for case in 0..3 {
        let (mut f, _pm, mm, keeper) = ready_pager_boot(true);
        let keeper = keeper.unwrap();
        let original = f.ledger.retained_mm_memory_control_fact().unwrap();
        let workspace = WorkspaceResourceIdentity::new(1, 1).unwrap();
        let owner = PackageKeeper {
            process: keeper.process,
            lifecycle_epoch: keeper.lifecycle_epoch,
        };
        let creation =
            f.memory_control
                .source_creation_for_test(original, owner, workspace, content());
        let id = f
            .memory_control
            .reserve_source_producer(
                original,
                f.lifecycle.as_mut(),
                f.objects.as_mut(),
                creation,
                workspace,
                |active| f.ledger.validate_active_memory_control(active),
            )
            .unwrap();
        let (mut gateway, physical) =
            crate::objects::source_death_fixture_gateway(original.generation(), workspace);
        if case == 0 {
            physical.borrow_mut().fail = Some((
                WorkspaceMemoryAction::Prepare,
                creation.virtual_reservation.operation_id,
            ));
            assert!(matches!(
                f.objects.drive_source_cache(
                    id,
                    SourceGatewayAction::Provision,
                    f.resident.authority_mut().unwrap(),
                    &mut gateway
                ),
                Err(WorkspaceMemoryExchangeFailure::Uncertain)
            ));
        } else if case == 1 {
            f.objects
                .drive_source_cache(
                    id,
                    SourceGatewayAction::Provision,
                    f.resident.authority_mut().unwrap(),
                    &mut gateway,
                )
                .unwrap();
            f.memory_control
                .settle_source_prepare_barrier(&f.objects, id)
                .unwrap();
            f.objects
                .drive_source_cache(
                    id,
                    SourceGatewayAction::Write {
                        page_index: 0,
                        bytes: &[0x7a],
                    },
                    f.resident.authority_mut().unwrap(),
                    &mut gateway,
                )
                .unwrap();
            physical.borrow_mut().fail =
                Some((WorkspaceMemoryAction::Seal, creation.residency.operation_id));
            assert!(matches!(
                f.objects.drive_source_cache(
                    id,
                    SourceGatewayAction::Seal,
                    f.resident.authority_mut().unwrap(),
                    &mut gateway
                ),
                Err(WorkspaceMemoryExchangeFailure::Uncertain)
            ));
        } else {
            f.objects.cancel_source_build(id).unwrap();
            f.objects
                .drive_source_cache(
                    id,
                    SourceGatewayAction::Close,
                    f.resident.authority_mut().unwrap(),
                    &mut gateway,
                )
                .unwrap();
        }
        let table = f
            .lifecycle
            .initial_handle_table_snapshot(mm.process)
            .unwrap();
        let pending = f.memory_control.pending_source_for_test();
        let next = f
            .memory_control
            .source_creation_for_test(original, owner, workspace, content());
        let calls = physical.borrow().calls.len();
        let mut endpoints = EndpointAuthority::new(&mut f.endpoint_arena, &mut f.endpoint_waits);
        let exit = ExitOperationId::new(0xD901).unwrap();
        // Ordinary D90 still rejects the exact same SourceReserved table.
        let mut ordinary = MaybeUninit::uninit();
        assert!(unsafe {
            f.lifecycle
                .prepare_d90_exit_freeze_without_child_abort_into(
                    &f.fault,
                    mm.process,
                    exit,
                    TerminationCause::Fault,
                    TerminationActor::Kernel,
                    11,
                    endpoints.wait_core(),
                    ordinary.as_mut_ptr(),
                )
        }
        .is_err());
        // An owner that omits the original Source cannot produce coverage.
        assert!(crate::boot_start::prepare_boot_mm_exit_d90(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &ObjectAuthority::<0, 0>::new(),
            f.boot.handoff_authority(),
            &endpoints,
            &f.fault,
            mm.process,
            exit,
            TerminationCause::Fault,
            TerminationActor::Kernel,
            11
        )
        .is_err());
        // This NoopPublication fixture has not yet bound MM into WaitCore. The real D90
        // gate rejects that omission before touching Source, control or the canonical table.
        assert!(matches!(
            crate::boot_start::prepare_boot_mm_exit_d90(
                &f.ledger,
                f.lifecycle.as_ref(),
                &f.memory_control,
                f.objects.as_ref(),
                f.boot.handoff_authority(),
                &endpoints,
                &f.fault,
                mm.process,
                exit,
                TerminationCause::Fault,
                TerminationActor::Kernel,
                11
            ),
            Err(crate::boot_start::BootRootExitError::AuthorityRejected(
                KernelStatus::StaleHandle
            ))
        ));
        assert_eq!(f.memory_control.phase(), MemoryControlPhase::Active);
        assert_eq!(
            f.lifecycle
                .initial_handle_table_snapshot(mm.process)
                .unwrap(),
            table
        );
        assert_eq!(f.memory_control.pending_source_for_test(), pending);
        assert_eq!(physical.borrow().calls.len(), calls);
        endpoints
            .wait_core_mut()
            .bind_thread(ThreadKey::new(mm.thread.slot, mm.thread.generation).unwrap())
            .unwrap();
        // A later original handoff failure must precede Source Closing/control revoke/freeze.
        let plan = crate::boot_start::prepare_boot_mm_exit_d90(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            f.objects.as_ref(),
            f.boot.handoff_authority(),
            &endpoints,
            &f.fault,
            mm.process,
            exit,
            TerminationCause::Fault,
            TerminationActor::Kernel,
            11,
        )
        .unwrap();
        assert!(crate::boot_start::commit_boot_mm_d90(
            &mut f.ledger,
            f.lifecycle.as_mut(),
            &mut f.memory_control,
            f.objects.as_mut(),
            &BootMemoryHandoffAuthority::new(),
            &mut endpoints,
            &mut f.fault,
            plan
        )
        .is_err());
        assert_eq!(f.memory_control.phase(), MemoryControlPhase::Active);
        assert_eq!(
            f.lifecycle.process_lifecycle(mm.process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(
            f.lifecycle
                .initial_handle_table_snapshot(mm.process)
                .unwrap(),
            table
        );
        assert_eq!(f.memory_control.pending_source_for_test(), pending);
        assert_eq!(physical.borrow().calls.len(), calls);
        let plan = crate::boot_start::prepare_boot_mm_exit_d90(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            f.objects.as_ref(),
            f.boot.handoff_authority(),
            &endpoints,
            &f.fault,
            mm.process,
            exit,
            TerminationCause::Fault,
            TerminationActor::Kernel,
            11,
        )
        .unwrap();
        let terminal = crate::boot_start::commit_boot_mm_d90(
            &mut f.ledger,
            f.lifecycle.as_mut(),
            &mut f.memory_control,
            f.objects.as_mut(),
            f.boot.handoff_authority(),
            &mut endpoints,
            &mut f.fault,
            plan,
        )
        .unwrap();
        assert_eq!(terminal.value().process, mm.process);
        assert_eq!(f.memory_control.phase(), MemoryControlPhase::Revoking);
        assert_eq!(
            f.lifecycle.process_lifecycle(mm.process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            f.lifecycle
                .initial_handle_table_snapshot(mm.process)
                .unwrap(),
            table
        );
        assert_eq!(f.memory_control.pending_source_for_test(), pending);
        assert_eq!(
            f.memory_control
                .source_creation_for_test(original, owner, workspace, content()),
            next
        );
        assert_eq!(physical.borrow().calls.len(), calls);
        assert!(!f
            .objects
            .source_generation_complete(original.generation().raw()));
        assert!(matches!(
            f.objects.drive_source_cache(
                id,
                SourceGatewayAction::Seal,
                f.resident.authority_mut().unwrap(),
                &mut gateway
            ),
            Err(WorkspaceMemoryExchangeFailure::NotSent(_))
        ));
        // Exact D90 replay does not repeat the revocation or change table/custody.
        let replay = crate::boot_start::prepare_boot_mm_exit_d90(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            f.objects.as_ref(),
            f.boot.handoff_authority(),
            &endpoints,
            &f.fault,
            mm.process,
            exit,
            TerminationCause::Fault,
            TerminationActor::Kernel,
            11,
        )
        .unwrap();
        let replay = crate::boot_start::commit_boot_mm_d90(
            &mut f.ledger,
            f.lifecycle.as_mut(),
            &mut f.memory_control,
            f.objects.as_mut(),
            f.boot.handoff_authority(),
            &mut endpoints,
            &mut f.fault,
            replay,
        )
        .unwrap();
        assert_eq!(replay.value(), terminal.value());
        assert!(replay.wakes().as_slice().is_empty());
        assert_eq!(
            f.lifecycle
                .initial_handle_table_snapshot(mm.process)
                .unwrap(),
            table
        );
        if case != 2 {
            assert_eq!(
                f.memory_control.cancel_exited_source_producer_reservation(
                    f.lifecycle.as_mut(),
                    f.objects.as_mut(),
                    original,
                    id
                ),
                Err(KernelStatus::WrongState)
            );
            assert_eq!(f.memory_control.pending_source_for_test(), pending);
        }
        // The original physical owner receives the later exact terminal, then the canonical
        // frozen table consumes its own token. No new MM or old creating Reply is involved.
        f.objects
            .drive_source_cache(
                id,
                SourceGatewayAction::Close,
                f.resident.authority_mut().unwrap(),
                &mut gateway,
            )
            .unwrap();
        f.memory_control
            .cancel_exited_source_producer_reservation(
                f.lifecycle.as_mut(),
                f.objects.as_mut(),
                original,
                id,
            )
            .unwrap();
        assert_eq!(f.memory_control.pending_source_for_test(), None);
        assert_eq!(
            f.lifecycle
                .process_handle_table(mm.process)
                .unwrap()
                .source_reservation_count(),
            0
        );
        let ended = f
            .lifecycle
            .initial_handle_table_snapshot(mm.process)
            .unwrap();
        f.memory_control
            .cancel_exited_source_producer_reservation(
                f.lifecycle.as_mut(),
                f.objects.as_mut(),
                original,
                id,
            )
            .unwrap();
        assert_eq!(
            f.lifecycle
                .initial_handle_table_snapshot(mm.process)
                .unwrap(),
            ended
        );
        f.objects.retire_source(id).unwrap();
        assert!(f
            .objects
            .source_generation_complete(original.generation().raw()));
        assert_eq!(
            f.memory_control.cancel_exited_source_producer_reservation(
                f.lifecycle.as_mut(),
                f.objects.as_mut(),
                original,
                id
            ),
            Err(KernelStatus::StaleHandle)
        );
        if case == 2 {
            assert_eq!(physical.borrow().calls.len(), 0);
        }
    }
}
