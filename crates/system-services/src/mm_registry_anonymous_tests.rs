extern crate std;

use super::super::tests::{bulk_fixture, driver_caller, fixture};
use super::*;
use shared::{
    fault_ipc::{FaultAccess, MemoryFaultKind, ReceivedFaultEnvelope},
    kernel_abi::ReceivedSubjectKind,
};

type Registry = MmBootRegistry<2, 2, 2>;

fn registry() -> Registry {
    let mut registry = Registry::new();
    registry
        .stage(BootMemoryImportStreamView::parse(&fixture()).unwrap())
        .unwrap();
    registry.mark_ready().unwrap();
    registry
}

fn reserve(id: u64, pages: u32) -> MmSystemMemoryRequest {
    MmSystemMemoryRequest::ReserveAnonymous {
        request: MmSystemMemoryRequestId::new(id).unwrap(),
        spec: MmAnonymousReservationSpec::new(pages, 12).unwrap(),
    }
}

fn commit(id: u64, object: MmAnonymousOperation, start: u64, pages: u64) -> MmSystemMemoryRequest {
    MmSystemMemoryRequest::CommitAnonymous {
        request: MmSystemMemoryRequestId::new(id).unwrap(),
        reservation: object.reservation(),
        range: MmAnonymousPageRange::new(start, pages).unwrap(),
    }
}

fn decommit(
    id: u64,
    object: MmAnonymousOperation,
    start: u64,
    pages: u64,
) -> MmSystemMemoryRequest {
    MmSystemMemoryRequest::DecommitAnonymous {
        request: MmSystemMemoryRequestId::new(id).unwrap(),
        reservation: object.reservation(),
        range: MmAnonymousPageRange::new(start, pages).unwrap(),
    }
}

fn release(id: u64, object: MmAnonymousOperation) -> MmSystemMemoryRequest {
    MmSystemMemoryRequest::ReleaseAnonymous {
        request: MmSystemMemoryRequestId::new(id).unwrap(),
        reservation: object.reservation(),
    }
}

fn committed_reservation(registry: &mut Registry, pages: u32) -> MmAnonymousOperation {
    let operation = registry
        .prepare_anonymous_admission(driver_caller(), reserve(1, pages))
        .unwrap();
    registry
        .commit_anonymous_admission_after_kernel_commit(operation, 11, 0)
        .unwrap()
}

#[test]
fn never_started_request_gap_allows_next_authenticated_request_and_rejects_retired_id() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    // Caller retired ID2 before its MM Start. The original provider sees only higher ID3.
    let request = commit(3, reserved, 0, 1);
    let mut actions = std::vec::Vec::new();
    let reply = registry
        .handle_anonymous_admission(driver_caller(), request, |wire| {
            actions.push(wire.action);
            raw_observation(
                wire.operation_id,
                11,
                if wire.action == WorkspaceMemoryAction::Prepare {
                    1
                } else {
                    2
                },
                KernelStatus::Success,
            )
        })
        .unwrap();
    assert_eq!(
        reply,
        MmSystemMemoryReply::Committed {
            reservation: reserved.reservation()
        }
    );
    assert_eq!(
        actions,
        [
            WorkspaceMemoryAction::Prepare,
            WorkspaceMemoryAction::Commit
        ]
    );
    assert_eq!(registry.layout(0).unwrap().request_high_water, 3);
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1), |_| {
                panic!("retired lower ID reached kernel")
            })
            .unwrap(),
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::StaleRequest)
    );
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), request, |_| {
                panic!("exact terminal replay reached kernel")
            })
            .unwrap(),
        reply
    );
}

fn assert_usage(registry: &Registry, virtual_pages: u64, preserve_pages: u64, resident_pages: u64) {
    assert_eq!(
        registry.memory_usage(0),
        Some(MemoryPageLimits {
            virtual_pages,
            preserve_pages,
            resident_pages,
        })
    );
}

fn anonymous_fault(operation: MmAnonymousOperation, page_gva: u64) -> ReceivedFaultEnvelope {
    use shared::fault_ipc::{FaultIdentity, FaultOwner, FaultReplyCapability};
    let requester = operation.requester();
    let process = requester.process();
    let fault = FaultIdentity {
        slot: 7,
        generation: 1,
    };
    let mut cap_bytes = [0; FaultReplyCapability::BYTE_LEN];
    cap_bytes[..8].copy_from_slice(&fault.raw().to_le_bytes());
    cap_bytes[8..].fill(0xa5);
    let owner = FaultOwner {
        subject_kind: ReceivedSubjectKind::BootRoot,
        subject_id: requester.root_role(),
        subject_generation: requester.boot_generation(),
        workspace: requester.workspace(),
        package_instance: requester.package_instance(),
    };
    ReceivedFaultEnvelope {
        fault,
        process: FaultIdentity {
            slot: process.slot,
            generation: process.generation,
        },
        lifecycle_epoch: operation.lifecycle_epoch().unwrap_or(11),
        thread: FaultIdentity {
            slot: 8,
            generation: 1,
        },
        address_space: FaultIdentity {
            slot: operation.address_space().slot,
            generation: operation.address_space().generation,
        },
        pager_epoch: 1,
        mapping_epoch: 99,
        mapping_id: operation.object().mapping_id(),
        page_gva,
        instruction_pc: 0,
        access: FaultAccess::Read,
        kind: MemoryFaultKind::NotPresent,
        origin: owner,
        charge_owner: owner,
        reply: FaultReplyCapability::from_bytes(cap_bytes).unwrap(),
    }
}

#[test]
fn pinned_dma_and_anonymous_admission_share_request_identity() {
    let caller = driver_caller();
    let mut registry = registry();
    let profile = DmaWindowProfileKey::new(17).unwrap();
    let first = registry
        .prepare_pinned_dma_window_publication(
            caller,
            MmSystemMemoryRequestId::new(1).unwrap(),
            profile,
        )
        .unwrap();
    assert_eq!(
        registry.prepare_anonymous_admission(caller, reserve(1, 1)),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
    registry.commit_pinned_dma_window_publication(first);
    let anonymous = registry
        .prepare_anonymous_admission(caller, reserve(2, 1))
        .unwrap();
    let anonymous = registry
        .commit_anonymous_admission_after_kernel_commit(anonymous, 11, 0)
        .unwrap();
    assert_eq!(
        registry.prepare_pinned_dma_window_publication(
            caller,
            MmSystemMemoryRequestId::new(2).unwrap(),
            DmaWindowProfileKey::new(18).unwrap(),
        ),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
    let pending = registry
        .prepare_pinned_dma_window_publication(
            caller,
            MmSystemMemoryRequestId::new(3).unwrap(),
            DmaWindowProfileKey::new(18).unwrap(),
        )
        .unwrap();
    assert_eq!(
        registry.prepare_anonymous_admission(caller, reserve(4, 1)),
        Err(MmRuntimeLayoutError::WrongPhase)
    );
    assert_eq!(
        registry
            .handle_anonymous_release(caller, release(4, anonymous), |_| {
                panic!("conflicting release reached kernel")
            })
            .unwrap(),
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::WrongPhase)
    );
    assert_eq!(registry.layout(0).unwrap().request_high_water, 3);
    registry.commit_pinned_dma_window_publication(pending);
    assert_eq!(
        registry
            .handle_anonymous_release(caller, release(3, anonymous), |_| {
                panic!("reused DMA request reached kernel")
            })
            .unwrap(),
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::StaleRequest)
    );
}

// Only this local MM transition is exercised here. Synthetic terminal kernel outcomes are not
// evidence that an actual MemoryControl capability, workspace promise, PTE or fault path exists.
#[test]
fn key_wait_keeps_one_prepared_request_until_the_original_kernel_transaction_completes() {
    use runtime_native::trap::KernelCallError;
    let mut registry = registry();
    let request = reserve(1, 4);
    let mut wire = None;
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), request, |found| {
                wire = Some(found);
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
            })
            .unwrap(),
        pending_reply()
    );
    let operation = registry
        .prepare_anonymous_admission(driver_caller(), request)
        .unwrap();
    let next = registry.next_layout_operation;
    assert_eq!(operation.lifecycle_epoch(), None);
    for _ in 0..4 {
        registry
            .progress_pending_anonymous(|found| {
                assert_eq!(Some(found), wire);
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
            })
            .unwrap();
        assert_eq!(
            registry
                .prepare_anonymous_admission(driver_caller(), request)
                .unwrap(),
            operation
        );
        assert_eq!(registry.next_layout_operation, next);
        assert_usage(&registry, 7, 1, 1);
    }
    // The real kernel arm transition is covered in memory_control's peer test. This MM test
    // injects only its resulting Prepared/Committed observations, not a fabricated Ready fact.
    let mut actions = std::vec::Vec::new();
    registry
        .progress_pending_anonymous(|found| {
            assert_eq!(
                found,
                MemoryControlAnonymousRequest {
                    action: found.action,
                    ..wire.unwrap()
                }
            );
            actions.push(found.action);
            raw_observation(
                found.operation_id,
                11,
                if found.action == WorkspaceMemoryAction::Prepare {
                    1
                } else {
                    2
                },
                KernelStatus::Success,
            )
        })
        .unwrap();
    assert_eq!(
        actions,
        [
            WorkspaceMemoryAction::Prepare,
            WorkspaceMemoryAction::Commit
        ]
    );
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), request, |_| panic!(
                "completed request replay reached kernel"
            ))
            .unwrap(),
        MmSystemMemoryReply::Reserved {
            reservation: operation.reservation(),
            gva: operation.gva()
        }
    );
    assert_eq!(registry.next_layout_operation, next);
    assert_eq!(registry.anonymous_operations.iter().flatten().count(), 1);
    assert_usage(&registry, 7, 1, 1);
}

#[test]
fn pending_key_reserve_does_not_block_another_requester_bulk_window() {
    use runtime_native::trap::KernelCallError;
    let mut registry = Registry::new();
    registry
        .stage(BootMemoryImportStreamView::parse(&bulk_fixture()).unwrap())
        .unwrap();
    registry.mark_ready().unwrap();
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), reserve(1, 1), |_| {
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
            })
            .unwrap(),
        pending_reply()
    );
    let pending = registry.anonymous_operations;
    assert_eq!(
        registry.prepare_degraded_bulk_buffer_window_reservation(
            driver_caller(),
            MmSystemMemoryRequestId::new(2).unwrap(),
            BulkBufferProfileKey::new(17).unwrap(),
        ),
        Err(MmRuntimeLayoutError::WrongPhase)
    );
    let caller = ReceivedCallerIdentity {
        process_slot: 9,
        subject_role: 3,
        ..driver_caller()
    };
    let request = MmSystemMemoryRequestId::new(1).unwrap();
    let profile = BulkBufferProfileKey::new(17).unwrap();
    let MmRuntimeLayoutReserveDecision::Project(prepared) = registry
        .prepare_degraded_bulk_buffer_window_reservation(caller, request, profile)
        .unwrap()
    else {
        panic!("other requester must retain its normal publication path")
    };
    let target = prepared.record().bulk_buffer_target().unwrap();
    // Existing MM publication fixture: the kernel's wired-window/key independence is reviewed
    // separately. This validates requester serialization without inventing a real Entropy boot.
    let buffer = RawHandle::new(7, 1, HandleType::Buffer).unwrap();
    let published = registry.commit_bulk_buffer_window_publication(
        prepared,
        buffer,
        target.owner_gva(),
        target.length(),
    );
    assert_eq!(published.bulk_buffer_handle(), Some(buffer));
    assert!(
        matches!(registry.prepare_degraded_bulk_buffer_window_reservation(caller, request, profile),
        Ok(MmRuntimeLayoutReserveDecision::Ready(found)) if found == published)
    );
    assert_eq!(registry.anonymous_operations, pending);
    assert_eq!(registry.phase(), MmBootRegistryPhase::Active);
    assert_usage(&registry, 4, 1, 1);
}

#[test]
fn reservation_uses_imported_identity_and_original_layout_with_guard_charge() {
    let mut registry = registry();
    let header = registry.header().unwrap();
    assert_usage(&registry, 1, 1, 1);
    let prepared = registry
        .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
        .unwrap();
    assert_eq!(
        prepared.object().object(),
        BootMemoryImportIdentity {
            slot: header.next_object_slot,
            generation: header.object_generation_high_water,
        }
    );
    assert_eq!(prepared.object().mapping_id(), header.next_mapping_id);
    assert_eq!(
        prepared.object().security_scope(),
        Some(registry.root(0).unwrap().security_scope)
    );
    assert_eq!(
        prepared.object().security_class(),
        MemorySecurityClass::Ordinary
    );
    assert_eq!(prepared.requester().workspace_generation(), 1);
    assert_eq!(
        prepared.address_space(),
        registry.root(0).unwrap().address_space
    );
    assert_eq!(prepared.state(), MmAnonymousOperationState::Prepared);
    assert_eq!(prepared.lifecycle_epoch(), None);
    assert_eq!(registry.header(), Some(header)); // the immutable import is not rewritten
    assert_eq!(registry.runtime_layout_count(), 1);
    assert_eq!(registry.layout(0).unwrap().regions().count(), 2);
    assert_eq!(
        registry.device_layout_reservation(prepared.reservation()),
        Err(MmRuntimeLayoutError::WrongPhase)
    );
    let MmRuntimeLayoutSlot::Projecting(layout) = registry.runtime_layouts[0] else {
        panic!()
    };
    assert_eq!(layout.region.guard_low_size(), 4096);
    assert_eq!(layout.region.guard_high_size(), 4096);
    assert_eq!(layout.region.kind(), RegionKind::PrivateData);
    assert_eq!(layout.entropy_quality(), 0);
    assert_usage(&registry, 7, 1, 1);
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), reserve(1, 4)),
        Ok(prepared)
    );
    assert_eq!(registry.next_layout_operation, 2);
    assert_usage(&registry, 7, 1, 1);
}

#[test]
fn prepared_range_survives_unknown_outcomes_and_blocks_all_new_owner_layout_work() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let request = commit(2, reserved, 1, 2);
    let prepared = registry
        .prepare_anonymous_admission(driver_caller(), request)
        .unwrap();
    assert_usage(&registry, 7, 3, 1);
    for _ in 0..3 {
        assert_eq!(
            registry.prepare_anonymous_admission(driver_caller(), request),
            Ok(prepared)
        );
    }
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), reserve(3, 1)),
        Err(MmRuntimeLayoutError::WrongPhase)
    );
    assert!(matches!(
        registry.prepare_degraded_device_layout_reservation(
            driver_caller(),
            MmSystemMemoryRequestId::new(3).unwrap(),
            MmDeviceLayoutSpec::new(1, 12, true).unwrap()
        ),
        Err(MmRuntimeLayoutError::WrongPhase)
    ));
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), commit(2, reserved, 0, 2)),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
    assert_usage(&registry, 7, 3, 1);
    let committed = registry
        .commit_anonymous_admission_after_kernel_commit(prepared, 11, 0)
        .unwrap();
    assert_eq!(
        registry.commit_anonymous_admission_after_kernel_commit(prepared, 11, 0),
        Ok(committed)
    );
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), request),
        Ok(committed)
    );
    assert_eq!(
        registry.abort_anonymous_admission_after_kernel_abort(
            prepared,
            MmSystemMemoryProviderStatus::Unavailable
        ),
        Err(MmRuntimeLayoutError::WrongPhase)
    );
    assert_usage(&registry, 7, 3, 3);
}

#[test]
fn exact_page_range_defers_overlap_to_kernel_and_rejects_bounds_without_charge() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let first = registry
        .prepare_anonymous_admission(driver_caller(), commit(2, reserved, 1, 2))
        .unwrap();
    registry
        .commit_anonymous_admission_after_kernel_commit(first, 11, 0)
        .unwrap();
    // Only kernel/HS current owners can distinguish an overlap from a recommit after discard.
    // A definite kernel abort refunds MM's provisional charge and retains its request tombstone.
    for (id, base, count) in [(3, 0, 2), (4, 2, 2), (5, 0, 4)] {
        let pending = registry
            .prepare_anonymous_admission(driver_caller(), commit(id, reserved, base, count))
            .unwrap();
        assert_usage(&registry, 7, 3 + count, 3);
        registry
            .abort_anonymous_admission_after_kernel_abort(
                pending,
                MmSystemMemoryProviderStatus::Unavailable,
            )
            .unwrap();
        assert_usage(&registry, 7, 3, 3);
    }
    for bad in [commit(6, reserved, 4, 1), commit(6, reserved, 3, 2)] {
        assert_eq!(
            registry.prepare_anonymous_admission(driver_caller(), bad),
            Err(MmRuntimeLayoutError::InvalidRequest)
        );
    }
    assert_usage(&registry, 7, 3, 3);
    let left = registry
        .prepare_anonymous_admission(driver_caller(), commit(6, reserved, 0, 1))
        .unwrap();
    registry
        .commit_anonymous_admission_after_kernel_commit(left, 11, 0)
        .unwrap();
    let right = registry
        .prepare_anonymous_admission(driver_caller(), commit(7, reserved, 3, 1))
        .unwrap();
    registry
        .commit_anonymous_admission_after_kernel_commit(right, 11, 0)
        .unwrap();
    assert_usage(&registry, 7, 5, 5);
}

#[test]
fn confirmed_abort_retains_tombstone_and_never_reuses_object_mapping_or_reservation_generation() {
    let mut registry = registry();
    let first = registry
        .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
        .unwrap();
    let aborted = registry
        .abort_anonymous_admission_after_kernel_abort(
            first,
            MmSystemMemoryProviderStatus::Unavailable,
        )
        .unwrap();
    assert_usage(&registry, 1, 1, 1);
    assert_eq!(registry.runtime_layout_count(), 0);
    assert_eq!(registry.layout(0).unwrap().regions().count(), 1);
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), reserve(1, 4)),
        Ok(aborted)
    );
    assert_eq!(
        registry.abort_anonymous_admission_after_kernel_abort(
            first,
            MmSystemMemoryProviderStatus::Unavailable
        ),
        Ok(aborted)
    );
    assert_eq!(
        registry.commit_anonymous_admission_after_kernel_commit(first, 11, 0),
        Err(MmRuntimeLayoutError::WrongPhase)
    );
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), reserve(1, 3)),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
    let second = registry
        .prepare_anonymous_admission(driver_caller(), reserve(2, 4))
        .unwrap();
    assert_eq!(second.reservation().slot(), first.reservation().slot());
    assert_eq!(
        second.reservation().generation(),
        first.reservation().generation() + 1
    );
    assert_eq!(
        second.object().object().slot,
        first.object().object().slot + 1
    );
    assert_eq!(
        second.object().mapping_id(),
        first.object().mapping_id() + 1
    );
    assert_eq!(second.operation().raw(), first.operation().raw() + 1);
    assert_usage(&registry, 7, 1, 1);
}

#[test]
fn aborted_commit_refunds_only_its_exact_child_delta() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let first = registry
        .prepare_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1))
        .unwrap();
    registry
        .commit_anonymous_admission_after_kernel_commit(first, 11, 0)
        .unwrap();
    assert_usage(&registry, 7, 2, 2);
    let second = registry
        .prepare_anonymous_admission(driver_caller(), commit(3, reserved, 1, 3))
        .unwrap();
    assert_usage(&registry, 7, 5, 2);
    let aborted = registry
        .abort_anonymous_admission_after_kernel_abort(
            second,
            MmSystemMemoryProviderStatus::Unavailable,
        )
        .unwrap();
    assert_eq!(
        registry.abort_anonymous_admission_after_kernel_abort(
            second,
            MmSystemMemoryProviderStatus::Unavailable
        ),
        Ok(aborted)
    );
    assert_usage(&registry, 7, 2, 2);
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), commit(3, reserved, 1, 3)),
        Ok(aborted)
    );
    let retry = registry
        .prepare_anonymous_admission(driver_caller(), commit(4, reserved, 1, 3))
        .unwrap();
    registry
        .commit_anonymous_admission_after_kernel_commit(retry, 11, 0)
        .unwrap();
    assert_usage(&registry, 7, 5, 5);
}

#[test]
fn root_ceilings_include_boot_actuals_guards_and_prepared_preserve_but_not_parent_authority() {
    let mut registry = registry();
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .virtual_pages = 6;
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), reserve(1, 4)),
        Err(MmRuntimeLayoutError::CapacityExceeded)
    );
    assert_usage(&registry, 1, 1, 1);
    assert_eq!(registry.next_memory_object_slot, 1);
    assert_eq!(registry.next_mapping_id, 2);
    assert_eq!(registry.next_layout_operation, 1);
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .virtual_pages = 7;
    let reserved = committed_reservation(&mut registry, 4);
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .preserve_pages = 2;
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), commit(2, reserved, 0, 2)),
        Err(MmRuntimeLayoutError::CapacityExceeded)
    );
    assert_usage(&registry, 7, 1, 1);
    assert_eq!(registry.next_layout_operation, 2);
    assert_eq!(registry.layouts[0].as_ref().unwrap().request_high_water, 1);
    let prepared = registry
        .prepare_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1))
        .unwrap();
    assert_usage(&registry, 7, 2, 1);
    assert_eq!(prepared.state(), MmAnonymousOperationState::Prepared);
}

#[test]
fn first_receive_and_replays_reject_workspace_generation_and_process_drift() {
    let mut registry = registry();
    let caller = driver_caller();
    let stale_workspace = ReceivedCallerIdentity {
        workspace_generation: 2,
        ..caller
    };
    assert_eq!(
        registry.prepare_anonymous_admission(stale_workspace, reserve(1, 4)),
        Err(MmRuntimeLayoutError::UnauthorizedCaller)
    );
    assert_usage(&registry, 1, 1, 1);
    let prepared = registry
        .prepare_anonymous_admission(caller, reserve(1, 4))
        .unwrap();
    for stale in [
        stale_workspace,
        ReceivedCallerIdentity {
            process_generation: 2,
            ..caller
        },
    ] {
        assert_eq!(
            registry.prepare_anonymous_admission(stale, reserve(1, 4)),
            Err(MmRuntimeLayoutError::UnauthorizedCaller)
        );
    }
    assert_eq!(
        registry.commit_anonymous_admission_after_kernel_commit(prepared, 0, 0),
        Err(MmRuntimeLayoutError::WrongPhase)
    );
    registry
        .commit_anonymous_admission_after_kernel_commit(prepared, 11, 0)
        .unwrap();
    assert_eq!(
        registry.commit_anonymous_admission_after_kernel_commit(prepared, 12, 0),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
    let next = registry
        .prepare_anonymous_admission(caller, commit(2, prepared, 0, 1))
        .unwrap();
    assert_eq!(
        registry.commit_anonymous_admission_after_kernel_commit(next, 12, 0),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
    assert_eq!(
        registry.prepare_anonymous_admission(caller, commit(2, prepared, 0, 1)),
        Ok(next)
    );
    assert_usage(&registry, 7, 2, 1);
}

#[test]
fn wrong_target_or_method_cannot_reclassify_an_existing_layout_or_request() {
    let mut registry = registry();
    let request_id = MmSystemMemoryRequestId::new(1).unwrap();
    let MmRuntimeLayoutReserveDecision::Project(device) = registry
        .prepare_degraded_device_layout_reservation(
            driver_caller(),
            request_id,
            MmDeviceLayoutSpec::new(4, 12, true).unwrap(),
        )
        .unwrap()
    else {
        panic!()
    };
    let device = registry.commit_device_layout_projection(device);
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), reserve(1, 4)),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
    let bad = MmSystemMemoryRequest::CommitAnonymous {
        request: MmSystemMemoryRequestId::new(2).unwrap(),
        reservation: device.id(),
        range: MmAnonymousPageRange::new(0, 1).unwrap(),
    };
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), bad),
        Err(MmRuntimeLayoutError::StaleReservation)
    );
    assert_usage(&registry, 7, 1, 1);
    let anonymous = registry
        .prepare_anonymous_admission(driver_caller(), reserve(2, 4))
        .unwrap();
    registry
        .commit_anonymous_admission_after_kernel_commit(anonymous, 11, 0)
        .unwrap();
    assert!(matches!(
        registry.prepare_degraded_device_layout_reservation(
            driver_caller(),
            MmSystemMemoryRequestId::new(2).unwrap(),
            MmDeviceLayoutSpec::new(4, 12, true).unwrap()
        ),
        Err(MmRuntimeLayoutError::StaleRequest)
    ));
    assert!(registry
        .runtime_layout_release_target(
            driver_caller(),
            MmSystemMemoryRequestId::new(2).unwrap(),
            anonymous.reservation()
        )
        .is_err());
    let release = MmSystemMemoryRequest::ReleaseAnonymous {
        request: MmSystemMemoryRequestId::new(3).unwrap(),
        reservation: anonymous.reservation(),
    };
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), release),
        Err(MmRuntimeLayoutError::InvalidRequest)
    );
}

#[test]
fn metadata_and_identity_exhaustion_fail_before_charging_or_placing() {
    for exhaustion in 0..4 {
        let mut registry = registry();
        match exhaustion {
            0 => registry.next_memory_object_slot = u32::MAX,
            1 => registry.next_mapping_id = 1u64 << 32,
            2 => registry.next_layout_operation = 0,
            3 => registry
                .runtime_layouts
                .fill_with(|| MmRuntimeLayoutSlot::Retired),
            _ => unreachable!(),
        }
        assert_eq!(
            registry.prepare_anonymous_admission(driver_caller(), reserve(1, 4)),
            Err(MmRuntimeLayoutError::CapacityExceeded)
        );
        assert_usage(&registry, 1, 1, 1);
        assert!(registry.anonymous_operations.iter().all(Option::is_none));
        assert_eq!(registry.layout(0).unwrap().regions().count(), 1);
    }
    let mut registry = registry();
    for id in 1..=MM_ANONYMOUS_OPERATION_CAPACITY as u64 {
        let operation = registry
            .prepare_anonymous_admission(driver_caller(), reserve(id, 1))
            .unwrap();
        registry
            .abort_anonymous_admission_after_kernel_abort(
                operation,
                MmSystemMemoryProviderStatus::Unavailable,
            )
            .unwrap();
    }
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), reserve(129, 1)),
        Err(MmRuntimeLayoutError::CapacityExceeded)
    );
    assert_usage(&registry, 1, 1, 1);
    assert_eq!(registry.layout(0).unwrap().regions().count(), 1);
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), reserve(1, 1)),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
}

#[test]
fn independent_root_child_ceilings_do_not_issue_a_workspace_promise() {
    let mut registry = Registry::new();
    registry
        .stage(BootMemoryImportStreamView::parse(&bulk_fixture()).unwrap())
        .unwrap();
    registry.mark_ready().unwrap();
    // The parent currently has two boot pages. Each child can prepare locally; HS must still
    // arbitrate their overlapping ceilings. This local test never fabricates that arbitration.
    registry
        .header
        .as_mut()
        .unwrap()
        .memory_policy
        .workspace_limits
        .virtual_pages = 7;
    registry
        .header
        .as_mut()
        .unwrap()
        .memory_policy
        .workspace_limits
        .resident_pages = 2;
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .virtual_pages = 7;
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .resident_pages = 2;
    registry.roots[1]
        .as_mut()
        .unwrap()
        .memory_limits
        .virtual_pages = 7;
    registry.roots[1]
        .as_mut()
        .unwrap()
        .memory_limits
        .resident_pages = 2;
    let first = registry
        .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
        .unwrap();
    let other = ReceivedCallerIdentity {
        subject_role: 3,
        process_slot: 9,
        ..driver_caller()
    };
    let second = registry
        .prepare_anonymous_admission(other, reserve(1, 4))
        .unwrap();
    assert_eq!(first.state(), MmAnonymousOperationState::Prepared);
    assert_eq!(second.state(), MmAnonymousOperationState::Prepared);
    assert_eq!(registry.memory_usage(0).unwrap().virtual_pages, 7);
    assert_eq!(registry.memory_usage(1).unwrap().virtual_pages, 7);
    assert_eq!(registry.memory_usage(0).unwrap().resident_pages, 1);
    assert_eq!(registry.memory_usage(1).unwrap().resident_pages, 1);
    registry
        .commit_anonymous_admission_after_kernel_commit(first, 11, 0)
        .unwrap();
    let first_commit = registry
        .prepare_anonymous_admission(driver_caller(), commit(2, first, 0, 1))
        .unwrap();
    registry
        .commit_anonymous_admission_after_kernel_commit(first_commit, 11, 0)
        .unwrap();
    // A pending Preserve on the bulk owner must also close its older bulk projection entrance.
    registry
        .commit_anonymous_admission_after_kernel_commit(second, 11, 0)
        .unwrap();
    let pending = registry
        .prepare_anonymous_admission(other, commit(2, second, 0, 1))
        .unwrap();
    assert!(matches!(
        registry.prepare_degraded_bulk_buffer_window_reservation(
            other,
            MmSystemMemoryRequestId::new(3).unwrap(),
            BulkBufferProfileKey::new(17).unwrap()
        ),
        Err(MmRuntimeLayoutError::WrongPhase)
    ));
    assert_eq!(pending.state(), MmAnonymousOperationState::Prepared);
}

#[test]
fn anonymous_security_class_cannot_downgrade_a_secret_root_heap() {
    let mut registry = registry();
    // Simulates the already verified owned import classification. A caller has no corresponding
    // selector in either request variant. Ordinary control windows do not downgrade the heap.
    registry.objects[0].as_mut().unwrap().security_class = MemorySecurityClass::SystemSecret;
    let operation = registry
        .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
        .unwrap();
    assert_eq!(
        operation.object().security_class(),
        MemorySecurityClass::SystemSecret
    );
    assert_eq!(
        operation.object().security_scope(),
        Some(registry.root(0).unwrap().security_scope)
    );
}

#[cfg(feature = "package-verification")]
#[test]
fn ordinary_anonymous_uses_layout_policy_and_kernel_derived_scope() {
    let mut registry = registry();
    let caller = ReceivedCallerIdentity {
        subject_kind: ReceivedSubjectKind::System,
        issuer_kind: ReceivedIssuerKind::Assembler,
        subject_primary: 19,
        subject_role: 23,
        package_instance_id: 23,
        issuer_revision: 19,
        ..driver_caller()
    };
    // Placement metadata only: the kernel still owns physical creation and security scope.
    // Index2 exceeds this fixture's imported root capacity and must never index roots[2].
    let source = shared::caller_source::CallerSource::new([0x27; 32], 1).unwrap();
    let mut layout = MmAddressSpaceLayout::from_root(registry.root(0).unwrap());
    layout.root_index = None;
    layout.address_space = BootMemoryImportIdentity { slot: 31, generation: 3 };
    layout.ordinary_target = Some(MmOrdinaryLayoutTarget {
        user:None,entry:shared::system_boot::CREDENTIAL_ENTRY_CONTRACT_ID,
        assembly_revision: caller.subject_primary,
        package_instance: caller.package_instance_id,
        workspace: caller.workspace_id,
        workspace_generation: caller.workspace_generation,
        transferred: true,
        checked_source: source,
    });
    layout.ordinary_memory_profile = Some(shared::boot_policy::MachineOrdinaryMemoryPolicyProfile {
        source_object_id: source.source_object_id,
        instance: source.instance,
        image_member: 0,
        image_offset: 0x14000,
        image_page_count: 25,
        image_security_class: MemorySecurityClass::SystemSecret,
        stack_security_class: MemorySecurityClass::SystemSecret,
        anonymous_security_class: MemorySecurityClass::SystemSecret,
    });
    layout.memory_usage = MemoryPageLimits { virtual_pages: 1, preserve_pages: 1, resident_pages: 1 };
    layout.initial_memory_usage = layout.memory_usage;
    layout.memory_limits = MemoryPageLimits { virtual_pages: 4, preserve_pages: 1, resident_pages: 1 };
    registry.layouts[2] = Some(layout);
    assert_eq!(registry.prepare_anonymous_admission(caller, reserve(1, 2)),
        Err(MmRuntimeLayoutError::CapacityExceeded));
    assert_eq!(registry.memory_usage(2).unwrap().virtual_pages, 1);
    let operation = registry.prepare_anonymous_admission(caller, reserve(1, 1)).unwrap();
    assert_eq!(operation.address_space(), BootMemoryImportIdentity { slot: 31, generation: 3 });
    assert_eq!(operation.object().security_class(), MemorySecurityClass::SystemSecret);
    assert_eq!(operation.object().security_scope(), None);
    assert_eq!(registry.memory_usage(2).unwrap().virtual_pages, 4);
    assert_eq!(registry.boot_resident_baseline(2), 1);
    assert_eq!(registry.boot_preserve_baseline(2), Ok(1));
}

#[test]
fn resident_quota_reserves_prepared_demand_and_charges_terminal_commit() {
    let mut registry = registry();
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .resident_pages = 2;
    let reserved = committed_reservation(&mut registry, 4);
    let first = registry
        .prepare_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1))
        .unwrap();
    // Prepared demand consumes the only page above the imported resident observation.
    assert_eq!(registry.memory_usage(0).unwrap().resident_pages, 1);
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), commit(3, reserved, 1, 1)),
        Err(MmRuntimeLayoutError::WrongPhase)
    );
    registry
        .abort_anonymous_admission_after_kernel_abort(
            first,
            MmSystemMemoryProviderStatus::Unavailable,
        )
        .unwrap();
    // The terminal tombstone no longer contributes demand, and the child preserve charge is
    // refunded. This is still only an MM-local future-demand observation.
    let retry = registry
        .prepare_anonymous_admission(driver_caller(), commit(3, reserved, 1, 1))
        .unwrap();
    registry
        .commit_anonymous_admission_after_kernel_commit(retry, 11, 0)
        .unwrap();
    assert_eq!(registry.memory_usage(0).unwrap().resident_pages, 2);
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), commit(4, reserved, 2, 1)),
        Err(MmRuntimeLayoutError::CapacityExceeded)
    );
}

#[test]
fn anonymous_page_range_reaches_native_invocation_as_an_immutable_descriptor() {
    use runtime_native::trap::TrapCall;
    use shared::kernel_abi::{
        decode_request, AbsoluteDeadline, DecodedKernelRequest, InvocationDescriptorHeader,
        KernelStatus, KERNEL_ABI_REVISION,
    };
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let request = commit(2, reserved, 1, 2);
    let bytes = request.encode_buffer_descriptor().unwrap();
    let header = InvocationDescriptorHeader::from_le_bytes(
        bytes[..InvocationDescriptorHeader::BYTE_LEN]
            .try_into()
            .unwrap(),
    );
    assert_eq!(header.abi_revision, KERNEL_ABI_REVISION);
    assert_eq!(header.word_count, 2);
    assert_eq!(header.attachment_count, 0);
    assert_eq!(header.attachments_offset, 0);
    assert_eq!(header.total_bytes as usize, bytes.len());
    assert_eq!(
        &bytes[InvocationDescriptorHeader::BYTE_LEN..],
        &[1u64.to_le_bytes(), 2u64.to_le_bytes()].concat()
    );
    let endpoint = RawHandle::new(1, 1, HandleType::Endpoint).unwrap();
    let descriptor = RawHandle::new(2, 1, HandleType::Buffer).unwrap();
    let deadline = AbsoluteDeadline::new(100, 1);
    assert_eq!(
        TrapCall::mm_system_memory_invoke_start(endpoint, request, RawHandle::INVALID, deadline),
        Err(KernelStatus::InvalidDescriptor)
    );
    let call =
        TrapCall::mm_system_memory_invoke_start(endpoint, request, descriptor, deadline).unwrap();
    let DecodedKernelRequest::CapInvoke(decoded) =
        decode_request(call.call() as u64, call.words()).unwrap()
    else {
        panic!()
    };
    assert_eq!(decoded.inline_words, request.inline_words());
    assert_eq!(decoded.descriptor, descriptor);
    assert_eq!(decoded.deadline, deadline);
    assert_eq!(reserve(3, 4).encode_buffer_descriptor(), None);
}

#[test]
fn device_and_bulk_aliases_share_the_original_owner_virtual_ceiling() {
    let mut registry = registry();
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .virtual_pages = 6;
    let spec = MmDeviceLayoutSpec::new(4, 12, true).unwrap();
    let id = MmSystemMemoryRequestId::new(1).unwrap();
    assert!(matches!(
        registry.prepare_degraded_device_layout_reservation(driver_caller(), id, spec),
        Err(MmRuntimeLayoutError::CapacityExceeded)
    ));
    assert_usage(&registry, 1, 1, 1);
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .virtual_pages = 7;
    let MmRuntimeLayoutReserveDecision::Project(prepared) = registry
        .prepare_degraded_device_layout_reservation(driver_caller(), id, spec)
        .unwrap()
    else {
        panic!()
    };
    assert_usage(&registry, 7, 1, 1);
    registry.abort_runtime_layout_projection(prepared);
    assert_usage(&registry, 1, 1, 1);
    let MmRuntimeLayoutReserveDecision::Project(prepared) = registry
        .prepare_degraded_device_layout_reservation(driver_caller(), id, spec)
        .unwrap()
    else {
        panic!()
    };
    let record = registry.commit_device_layout_projection(prepared);
    let released = registry
        .prepare_device_layout_release(driver_caller(), id, record.id())
        .unwrap()
        .unwrap();
    registry.commit_runtime_layout_release_after_ack(released);
    assert_usage(&registry, 1, 1, 1);
    assert_eq!(
        registry
            .prepare_device_layout_release(driver_caller(), id, record.id())
            .unwrap(),
        None
    );

    let mut bulk = Registry::new();
    bulk.stage(BootMemoryImportStreamView::parse(&bulk_fixture()).unwrap())
        .unwrap();
    bulk.mark_ready().unwrap();
    bulk.roots[1].as_mut().unwrap().memory_limits.virtual_pages = 3;
    let caller = ReceivedCallerIdentity {
        subject_role: 3,
        ..driver_caller()
    };
    let key = BulkBufferProfileKey::new(17).unwrap();
    assert!(matches!(
        bulk.prepare_degraded_bulk_buffer_window_reservation(caller, id, key),
        Err(MmRuntimeLayoutError::CapacityExceeded)
    ));
    bulk.roots[1].as_mut().unwrap().memory_limits.virtual_pages = 4;
    let MmRuntimeLayoutReserveDecision::Project(prepared) = bulk
        .prepare_degraded_bulk_buffer_window_reservation(caller, id, key)
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(bulk.memory_usage(0).unwrap().virtual_pages, 1);
    assert_eq!(bulk.memory_usage(1).unwrap().virtual_pages, 4);
    bulk.abort_runtime_layout_projection(prepared);
    assert_eq!(bulk.memory_usage(0).unwrap().virtual_pages, 1);
    assert_eq!(bulk.memory_usage(1).unwrap().virtual_pages, 1);
}

// These bridge tests use actual MM import/admission records and raw kernel result words. They
// validate MM's boundary and recovery, not a live Native/HS execution or resident allocation.
fn raw_observation(
    operation_id: u64,
    epoch: u64,
    state: u64,
    rejection: KernelStatus,
) -> Result<runtime_native::trap::KernelCallSuccess, runtime_native::trap::KernelCallError> {
    Ok(runtime_native::trap::KernelCallSuccess {
        words: [operation_id, epoch, state | ((rejection as u64) << 48)],
    })
}

#[test]
fn releasing_one_virtual_does_not_wait_for_another_live_virtual_ack() {
    let mut registry = registry();
    let first = committed_reservation(&mut registry, 4);
    let second = registry
        .prepare_anonymous_admission(driver_caller(), reserve(2, 1))
        .unwrap();
    let second = registry
        .commit_anonymous_admission_after_kernel_commit(second, 11, 0)
        .unwrap();
    assert_eq!(
        registry
            .handle_anonymous_release(driver_caller(), release(3, first), |wire| {
                assert_eq!(wire.action, WorkspaceMemoryAction::Release);
                assert_eq!(wire.operation_id, first.operation().raw());
                raw_observation(wire.operation_id, 11, 4, KernelStatus::Success)
            })
            .unwrap(),
        MmSystemMemoryReply::Released {
            reservation: first.reservation()
        }
    );
    registry
        .progress_pending_anonymous(|_| panic!("live Virtual cannot be ACKed away"))
        .unwrap();
    assert!(registry
        .anonymous_fault_target(anonymous_fault(second, second.gva()))
        .is_some());
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), reserve(2, 1)),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
    assert_usage(&registry, 4, 1, 1);
    assert_eq!(
        registry
            .handle_anonymous_release(driver_caller(), release(3, first), |_| {
                panic!("released result must replay without a second kernel call")
            })
            .unwrap(),
        MmSystemMemoryReply::Released {
            reservation: first.reservation()
        }
    );
}

#[test]
fn anonymous_release_reuses_reserve_operation_and_defers_kernel_ack_retirement() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let request = release(2, reserved);
    let mut seen = std::vec::Vec::new();
    let reply = registry
        .handle_anonymous_release(driver_caller(), request, |wire| {
            seen.push(wire);
            assert_eq!(wire.operation_id, reserved.operation().raw());
            assert_eq!(wire.action, WorkspaceMemoryAction::Release);
            assert_eq!(wire.method, MemoryControlAnonymousMethod::Reserve);
            raw_observation(wire.operation_id, 11, 4, KernelStatus::Success)
        })
        .unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        reply,
        MmSystemMemoryReply::Released {
            reservation: reserved.reservation()
        }
    );
    assert_usage(&registry, 1, 1, 1);
    assert!(registry
        .anonymous_fault_target(anonymous_fault(reserved, reserved.gva()))
        .is_none());

    // A later authenticated request is the explicit abandonment marker, but the old release
    // terminal is retired only after the same original kernel operation acknowledges it.
    let next = registry
        .prepare_anonymous_admission(driver_caller(), reserve(3, 1))
        .unwrap();
    assert_eq!(
        registry
            .handle_anonymous_release(driver_caller(), request, |_| {
                panic!("an explicitly abandoned terminal must not replay")
            })
            .unwrap(),
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::StaleRequest)
    );
    let mut acked = false;
    registry
        .progress_pending_anonymous(|wire| {
            acked = true;
            assert_eq!(wire.operation_id, reserved.operation().raw());
            assert_eq!(wire.action, WorkspaceMemoryAction::Acknowledge);
            raw_observation(wire.operation_id, 0, 5, KernelStatus::Success)
        })
        .unwrap();
    assert!(acked);
    assert!(registry
        .anonymous_operations
        .iter()
        .flatten()
        .all(|operation| operation.operation() != reserved.operation()));
    assert_eq!(next.state(), MmAnonymousOperationState::Prepared);
}

#[test]
fn rejected_anonymous_release_restores_reserved_layout_without_aborting_reserve() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let before = registry.memory_usage(0);
    let reply = registry
        .handle_anonymous_release(driver_caller(), release(2, reserved), |_| {
            raw_observation(
                reserved.operation().raw(),
                11,
                3,
                KernelStatus::OperationDenied,
            )
        })
        .unwrap();
    assert_eq!(
        reply,
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::NotAuthorized)
    );
    assert_eq!(registry.memory_usage(0), before);
    assert!(matches!(
        registry.runtime_layouts[reserved.reservation().slot() as usize],
        MmRuntimeLayoutSlot::Reserved(_)
    ));
    assert_eq!(registry.anonymous_operations.iter().flatten().count(), 1);
    let fault_target = registry
        .anonymous_fault_target(anonymous_fault(reserved, reserved.gva()))
        .expect("rejected Release must preserve routing to the live Virtual");
    assert_eq!(fault_target.operation(), reserved.operation());
    let retry = registry
        .handle_anonymous_admission(driver_caller(), commit(3, reserved, 0, 1), |_| {
            panic!("the rejected Release created no kernel operation and must not be ACKed")
        })
        .unwrap();
    assert_eq!(retry, pending_reply());
    registry
        .progress_pending_anonymous(|_| {
            panic!("a rejected Release has no kernel journal to acknowledge")
        })
        .unwrap();
    assert_eq!(registry.anonymous_operations.iter().flatten().count(), 2);
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), reserve(1, 4)),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
    assert!(registry
        .anonymous_fault_target(anonymous_fault(reserved, reserved.gva()))
        .is_some());
}

#[test]
fn unknown_anonymous_release_error_keeps_release_pending_for_replay() {
    use runtime_native::trap::KernelCallError;
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let before = registry.memory_usage(0);
    assert!(matches!(
        registry.handle_anonymous_release(driver_caller(), release(2, reserved), |_| {
            Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
        }),
        Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
    ));
    assert_eq!(registry.memory_usage(0), before);
    assert!(matches!(
        registry.runtime_layouts[reserved.reservation().slot() as usize],
        MmRuntimeLayoutSlot::ReleasePending(_)
    ));
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), reserve(1, 4), |_| {
                panic!("the old Reserve request must not replay during Release")
            })
            .unwrap(),
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::StaleRequest)
    );
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1), |_| {
                panic!("the Release request id already owns this client sequence")
            })
            .unwrap(),
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::StaleRequest)
    );
    let reply = registry
        .handle_anonymous_release(driver_caller(), release(2, reserved), |_| {
            raw_observation(reserved.operation().raw(), 11, 4, KernelStatus::Success)
        })
        .unwrap();
    assert_eq!(
        reply,
        MmSystemMemoryReply::Released {
            reservation: reserved.reservation()
        }
    );
}

#[test]
fn aborted_release_is_locally_replaced_only_by_a_higher_release() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    assert_eq!(
        registry
            .handle_anonymous_release(driver_caller(), release(2, reserved), |_| {
                raw_observation(
                    reserved.operation().raw(),
                    11,
                    3,
                    KernelStatus::OperationDenied,
                )
            })
            .unwrap(),
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::NotAuthorized)
    );
    let reply = registry
        .handle_anonymous_release(driver_caller(), release(3, reserved), |wire| {
            assert_eq!(wire.operation_id, reserved.operation().raw());
            assert_eq!(wire.action, WorkspaceMemoryAction::Release);
            raw_observation(wire.operation_id, 11, 4, KernelStatus::Success)
        })
        .unwrap();
    assert_eq!(
        reply,
        MmSystemMemoryReply::Released {
            reservation: reserved.reservation()
        }
    );
    assert_usage(&registry, 1, 1, 1);
}

#[test]
fn failed_release_replacement_keeps_original_replay_wrapper_until_full_preflight() {
    use runtime_native::trap::KernelCallError;
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    registry
        .handle_anonymous_release(driver_caller(), release(2, reserved), |wire| {
            raw_observation(wire.operation_id, 11, 3, KernelStatus::OperationDenied)
        })
        .unwrap();
    let slot = reserved.reservation().slot() as usize;
    let MmRuntimeLayoutSlot::Reserved(mut record) = registry.runtime_layouts[slot] else {
        panic!()
    };
    record.request_address_space.generation += 1;
    registry.runtime_layouts[slot] = MmRuntimeLayoutSlot::Reserved(record);
    assert_eq!(
        registry.handle_anonymous_release(driver_caller(), release(3, reserved), |_| {
            panic!("bad original tuple reached kernel Release")
        }),
        Err(KernelCallError::NonCanonicalSuccess)
    );
    let current = registry
        .anonymous_operations
        .iter()
        .flatten()
        .next()
        .unwrap();
    assert!(matches!(
        current.release,
        Some(MmAnonymousReleaseState::Aborted { .. })
    ));
    assert!(current.retire_requested);
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), reserve(1, 4)),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
    assert_usage(&registry, 7, 1, 1);
}

#[test]
fn higher_request_from_another_caller_does_not_retire_this_callers_terminal() {
    let mut registry = Registry::new();
    registry
        .stage(BootMemoryImportStreamView::parse(&bulk_fixture()).unwrap())
        .unwrap();
    registry.mark_ready().unwrap();
    let reserved = committed_reservation(&mut registry, 4);
    let committed = registry
        .handle_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1), |wire| {
            let state = match wire.action {
                WorkspaceMemoryAction::Prepare => 1,
                WorkspaceMemoryAction::Commit => 2,
                _ => panic!("only Prepare and Commit are admission actions"),
            };
            raw_observation(wire.operation_id, 11, state, KernelStatus::Success)
        })
        .unwrap();
    assert_eq!(
        committed,
        MmSystemMemoryReply::Committed {
            reservation: reserved.reservation()
        }
    );
    let other = ReceivedCallerIdentity {
        subject_role: 3,
        process_slot: 9,
        ..driver_caller()
    };
    registry
        .prepare_anonymous_admission(other, reserve(99, 1))
        .unwrap();
    let current = registry
        .anonymous_operations
        .iter()
        .flatten()
        .find(|operation| operation.request().request_id().raw() == 2)
        .copied()
        .unwrap();
    assert!(!current.retire_requested());
}

#[test]
fn anonymous_terminal_ack_reuses_operation_slots_beyond_capacity() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let mut acknowledgements = 0usize;
    for step in 0..260u64 {
        let request_id = step + 2;
        let request = if step % 2 == 0 {
            commit(request_id, reserved, 0, 1)
        } else {
            decommit(request_id, reserved, 0, 1)
        };
        let prepared = registry
            .prepare_anonymous_admission(driver_caller(), request)
            .unwrap();
        if step != 0 {
            assert_eq!(
                registry
                    .handle_anonymous_admission(driver_caller(), request, |_| {
                        panic!("a lower terminal must be acknowledged before retry")
                    })
                    .unwrap(),
                pending_reply()
            );
            registry
                .progress_pending_anonymous(|wire| {
                    acknowledgements += 1;
                    assert_eq!(wire.action, WorkspaceMemoryAction::Acknowledge);
                    raw_observation(wire.operation_id, 0, 5, KernelStatus::Success)
                })
                .unwrap();
        }
        let reply = registry
            .handle_anonymous_admission(driver_caller(), request, |wire| {
                let state = match wire.action {
                    WorkspaceMemoryAction::Prepare => 1,
                    WorkspaceMemoryAction::Commit => 2,
                    _ => panic!("only Prepare and Commit are admission actions"),
                };
                raw_observation(
                    wire.operation_id,
                    11,
                    if wire.action == WorkspaceMemoryAction::Commit
                        && wire.method == MemoryControlAnonymousMethod::Decommit
                    {
                        state | (1 << 16)
                    } else {
                        state
                    },
                    KernelStatus::Success,
                )
            })
            .unwrap();
        let expected = if step % 2 == 0 {
            MmSystemMemoryReply::Committed {
                reservation: reserved.reservation(),
            }
        } else {
            MmSystemMemoryReply::Decommitted {
                reservation: reserved.reservation(),
            }
        };
        assert_eq!(reply, expected);
        assert_eq!(prepared.request().request_id(), request.request_id());
        assert_eq!(
            registry.prepare_anonymous_admission(driver_caller(), reserve(1, 4)),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert!(registry.anonymous_operations.iter().flatten().count() <= 2);
        assert_usage(
            &registry,
            7,
            if step % 2 == 0 { 2 } else { 1 },
            if step % 2 == 0 { 2 } else { 1 },
        );
        if step != 0 {
            let old = if step % 2 == 0 {
                decommit(request_id - 1, reserved, 0, 1)
            } else {
                commit(request_id - 1, reserved, 0, 1)
            };
            assert_eq!(
                registry.prepare_anonymous_admission(driver_caller(), old),
                Err(MmRuntimeLayoutError::StaleRequest)
            );
        }
    }
    assert_eq!(acknowledgements, 259);
}

#[test]
fn native_client_replays_lost_terminal_through_actual_mm_journal_and_ack() {
    use runtime_native::memory::{AnonymousMemory, Progress};
    use runtime_native::trap::{KernelCallSuccess, TrapCall};
    use shared::kernel_abi::{
        decode_request, CurrentExecutionRequest, DecodedKernelRequest, HandleType,
        InvocationResultEnvelope, RawHandle, INVOCATION_OPERATION_TAKE_RESULT,
        MAX_HANDLE_ATTACHMENTS, META_OPERATION_CLOSE,
    };
    let h = |kind| RawHandle::new(kind as u32, 1, kind).unwrap();
    let mut native = AnonymousMemory::new(
        h(HandleType::Process),
        h(HandleType::Clock),
        h(HandleType::Endpoint),
        1,
        100,
        10,
    )
    .unwrap();
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let mut total_starts = 0;
    let mut total_closes = 0;
    let mut total_yields = 0;
    for step in 0..260u64 {
        let id = native.next_request_id().unwrap().raw();
        let request = if step % 2 == 0 {
            commit(id, reserved, 0, 1)
        } else {
            decommit(id, reserved, 0, 1)
        };
        native.begin(request).unwrap();
        let mut reply = None;
        let mut lose_terminal = step % 17 == 0;
        let mut done = false;
        for _ in 0..60 {
            // The real service progresses one retained operation between receive turns.
            registry
                .progress_pending_anonymous(|wire| {
                    raw_observation(
                        wire.operation_id,
                        if wire.action == WorkspaceMemoryAction::Acknowledge {
                            0
                        } else {
                            11
                        },
                        match wire.action {
                            WorkspaceMemoryAction::Prepare => 1,
                            WorkspaceMemoryAction::Acknowledge => 5,
                            _ => {
                                if wire.method == MemoryControlAnonymousMethod::Decommit {
                                    2 | (1 << 16)
                                } else {
                                    2
                                }
                            }
                        },
                        KernelStatus::Success,
                    )
                })
                .unwrap();
            let progress = native.poll_with(&mut |call: TrapCall| {
                let words = match decode_request(call.call() as u64, call.words()).unwrap() {
                    DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
                        assert!(reply.is_none(), "Yield follows exact Invocation Close");
                        total_yields += 1;
                        [0; 3]
                    }
                    DecodedKernelRequest::WaitControl(_) => [0, 1, 0],
                    DecodedKernelRequest::CapInvoke(call) => match call
                        .target
                        .decode()
                        .unwrap()
                        .kind
                    {
                        HandleType::Clock => [1000, 1, 0],
                        HandleType::Process => {
                            let expected = request.encode_buffer_descriptor().unwrap();
                            assert_eq!(call.inline_words[1], expected.len() as u64);
                            let actual = unsafe {
                                core::slice::from_raw_parts(
                                    call.inline_words[0] as *const u8,
                                    expected.len(),
                                )
                            };
                            assert_eq!(actual, expected);
                            [h(HandleType::Buffer).raw(), expected.len() as u64, 0]
                        }
                        HandleType::Buffer => {
                            assert_eq!(call.control.operation(), META_OPERATION_CLOSE);
                            [0; 3]
                        }
                        HandleType::Endpoint => {
                            assert!(reply.is_none());
                            assert_eq!(call.inline_words, request.inline_words());
                            assert_eq!(call.control.operation(), request.operation());
                            total_starts += 1;
                            reply = Some(
                                registry
                                    .handle_anonymous_admission(driver_caller(), request, |wire| {
                                        raw_observation(
                                            wire.operation_id,
                                            11,
                                            match wire.action {
                                                WorkspaceMemoryAction::Prepare => 1,
                                                WorkspaceMemoryAction::Acknowledge => 5,
                                                _ => {
                                                    if wire.method == MemoryControlAnonymousMethod::Decommit {
                                                        2 | (1 << 16)
                                                    } else {
                                                        2
                                                    }
                                                }
                                            },
                                            KernelStatus::Success,
                                        )
                                    })
                                    .unwrap(),
                            );
                            [h(HandleType::Invocation).raw(), 0, 0]
                        }
                        HandleType::Invocation
                            if call.control.operation() == INVOCATION_OPERATION_TAKE_RESULT =>
                        {
                            let result = reply.unwrap();
                            let mut envelope = InvocationResultEnvelope {
                                transport_status: KernelStatus::Success,
                                provider_status: 0,
                                delivery_status: KernelStatus::Success,
                                result_attachment_count: 0,
                                delivered_attachment_count: 0,
                                inline_words: [0; 2],
                                attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
                            };
                            if lose_terminal && !matches!(result, MmSystemMemoryReply::Failed(_)) {
                                lose_terminal = false;
                                envelope.transport_status = KernelStatus::AuditUnavailable;
                            } else {
                                match result {
                                    MmSystemMemoryReply::Committed { reservation }
                                    | MmSystemMemoryReply::Decommitted { reservation } => {
                                        envelope.inline_words[0] = reservation.raw()
                                    }
                                    MmSystemMemoryReply::Failed(status) => {
                                        envelope.provider_status = status as u32
                                    }
                                    _ => panic!("unexpected reply"),
                                }
                            }
                            let bytes = unsafe {
                                core::slice::from_raw_parts_mut(
                                    call.inline_words[0] as *mut u8,
                                    call.inline_words[1] as usize,
                                )
                            };
                            [envelope.encode(bytes).unwrap() as u64, 0, 0]
                        }
                        HandleType::Invocation => {
                            assert_eq!(call.control.operation(), META_OPERATION_CLOSE);
                            assert!(reply.take().is_some());
                            total_closes += 1;
                            [0; 3]
                        }
                        _ => panic!("unexpected handle"),
                    },
                    _ => panic!("unexpected syscall"),
                };
                Ok(KernelCallSuccess { words })
            });
            if let Ok(Progress::Completed {
                request: actual,
                reply: terminal,
            }) = progress
            {
                assert_eq!(actual, request);
                assert_eq!(
                    terminal,
                    if step % 2 == 0 {
                        MmSystemMemoryReply::Committed {
                            reservation: reserved.reservation(),
                        }
                    } else {
                        MmSystemMemoryReply::Decommitted {
                            reservation: reserved.reservation(),
                        }
                    }
                );
                done = true;
                break;
            }
            assert_eq!(native.pending_request(), Some(request));
        }
        assert!(done);
        assert!(registry.anonymous_operations.iter().flatten().count() <= 2);
        assert_usage(
            &registry,
            7,
            if step % 2 == 0 { 2 } else { 1 },
            if step % 2 == 0 { 2 } else { 1 },
        );
    }
    assert!(total_starts > 260);
    assert_eq!(total_starts, total_closes);
    assert!(total_yields > 0);
    assert_eq!(registry.next_layout_operation, 262);
}

#[test]
fn unknown_anonymous_ack_keeps_terminal_record_until_exact_ack() {
    use runtime_native::trap::KernelCallError;
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    registry
        .handle_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1), |wire| {
            let state = match wire.action {
                WorkspaceMemoryAction::Prepare => 1,
                WorkspaceMemoryAction::Commit => 2,
                _ => panic!("only Prepare and Commit are admission actions"),
            };
            raw_observation(wire.operation_id, 11, state, KernelStatus::Success)
        })
        .unwrap();
    let next = registry
        .prepare_anonymous_admission(driver_caller(), decommit(3, reserved, 0, 1))
        .unwrap();
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), decommit(3, reserved, 0, 1), |_| {
                panic!("the lower terminal must be resolved first")
            })
            .unwrap(),
        pending_reply()
    );
    let before = registry.anonymous_operations;
    for status in [KernelStatus::WouldBlock, KernelStatus::DeadlineExceeded] {
        registry
            .progress_pending_anonymous(|wire| {
                assert_eq!(wire.action, WorkspaceMemoryAction::Acknowledge);
                Err(KernelCallError::Kernel(status))
            })
            .unwrap();
        assert_eq!(registry.anonymous_operations, before);
        assert_usage(&registry, 7, 2, 2);
    }
    for (epoch, state) in [(11, 2), (12, 5)] {
        assert!(matches!(
            registry.progress_pending_anonymous(|wire| {
                raw_observation(wire.operation_id, epoch, state, KernelStatus::Success)
            }),
            Err(KernelCallError::NonCanonicalSuccess)
        ));
        assert_eq!(registry.anonymous_operations, before);
        assert_usage(&registry, 7, 2, 2);
    }
    assert!(registry
        .anonymous_operations
        .iter()
        .flatten()
        .any(|operation| operation.request().request_id().raw() == 2));
    registry
        .progress_pending_anonymous(|wire| {
            raw_observation(wire.operation_id, 0, 5, KernelStatus::Success)
        })
        .unwrap();
    assert!(registry
        .anonymous_operations
        .iter()
        .flatten()
        .all(|operation| operation.request().request_id().raw() != 2));
    assert_eq!(
        next.request().request_id(),
        MmSystemMemoryRequestId::new(3).unwrap()
    );
}

#[test]
fn aborted_reserve_is_acknowledged_before_a_higher_prepare_can_progress() {
    use runtime_native::trap::KernelCallError;
    let mut registry = registry();
    let failed = registry
        .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
        .unwrap();
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), reserve(1, 4), |wire| {
                raw_observation(wire.operation_id, 0, 3, KernelStatus::ResourceExhausted)
            })
            .unwrap(),
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::CapacityExceeded)
    );
    let next_request = reserve(2, 1);
    let next = registry
        .prepare_anonymous_admission(driver_caller(), next_request)
        .unwrap();
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), next_request, |_| {
                panic!("the aborted lower Reserve must be acknowledged first")
            })
            .unwrap(),
        pending_reply()
    );
    assert!(matches!(
        registry.progress_pending_anonymous(|wire| {
            raw_observation(wire.operation_id, 0, 3, KernelStatus::OperationDenied)
        }),
        Err(KernelCallError::NonCanonicalSuccess)
    ));
    assert!(registry
        .anonymous_operations
        .iter()
        .flatten()
        .any(|operation| operation.operation() == failed.operation()));
    registry
        .progress_pending_anonymous(|wire| {
            raw_observation(wire.operation_id, 0, 5, KernelStatus::Success)
        })
        .unwrap();
    assert!(registry
        .anonymous_operations
        .iter()
        .flatten()
        .all(|operation| operation.operation() != failed.operation()));
    registry
        .handle_anonymous_admission(driver_caller(), next_request, |wire| {
            let state = match wire.action {
                WorkspaceMemoryAction::Prepare => 1,
                WorkspaceMemoryAction::Commit => 2,
                _ => panic!("only Prepare and Commit are admission actions"),
            };
            raw_observation(wire.operation_id, 11, state, KernelStatus::Success)
        })
        .unwrap();
    let fresh = registry
        .prepare_anonymous_admission(driver_caller(), reserve(3, 1))
        .unwrap();
    assert_eq!(fresh.state(), MmAnonymousOperationState::Prepared);
    assert_eq!(next.request().request_id(), next_request.request_id());
}

fn pending_reply() -> MmSystemMemoryReply {
    MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending)
}

#[test]
fn bridge_uses_original_identity_and_only_terminal_commit_reports_success() {
    let mut registry = registry();
    let operation = registry
        .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
        .unwrap();
    let mut seen = std::vec::Vec::new();
    let reply = registry
        .handle_anonymous_admission(driver_caller(), reserve(1, 4), |request| {
            seen.push(request);
            let words = request.to_words().unwrap();
            assert_eq!(
                &words[..6],
                &[
                    1,
                    0x1_0000_0008,
                    0x1_0000_0003,
                    operation.reservation.raw(),
                    0x1_0000_0001,
                    2
                ]
            );
            assert_eq!(&words[7..11], &[operation.gva, 4 * 4096, 0, 4]);
            assert_eq!(request.import_digest, operation.import_digest);
            assert_eq!(request.mapping_epoch, 1);
            assert_eq!(request.method, MemoryControlAnonymousMethod::Reserve);
            raw_observation(
                request.operation_id,
                11,
                if request.action == WorkspaceMemoryAction::Prepare {
                    1
                } else {
                    2
                },
                KernelStatus::Success,
            )
        })
        .unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].action, WorkspaceMemoryAction::Prepare);
    assert_eq!(
        seen[1],
        MemoryControlAnonymousRequest {
            action: WorkspaceMemoryAction::Commit,
            ..seen[0]
        }
    );
    assert_eq!(
        reply,
        MmSystemMemoryReply::Reserved {
            reservation: operation.reservation,
            gva: operation.gva,
        }
    );
    assert_eq!(
        registry
            .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
            .unwrap()
            .state(),
        MmAnonymousOperationState::Committed
    );
    assert_usage(&registry, 7, 1, 1);
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), reserve(1, 4), |_| {
                panic!("terminal replay must not issue another kernel call")
            })
            .unwrap(),
        reply
    );
}

#[test]
fn bridge_recovers_lost_commit_without_client_retry_or_new_operation() {
    use runtime_native::trap::KernelCallError;
    let mut registry = registry();
    let mut seen = std::vec::Vec::new();
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), reserve(1, 4), |request| {
                seen.push(request);
                if request.action == WorkspaceMemoryAction::Prepare {
                    raw_observation(request.operation_id, 11, 1, KernelStatus::Success)
                } else {
                    Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
                }
            })
            .unwrap(),
        pending_reply()
    );
    assert_eq!(seen.len(), 2);
    let operation = registry
        .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
        .unwrap();
    assert_eq!(operation.lifecycle_epoch(), Some(11));
    assert_eq!(operation.state(), MmAnonymousOperationState::Prepared);
    assert_usage(&registry, 7, 1, 1);
    let before_next = registry.next_layout_operation;
    let mut calls = 0;
    registry
        .progress_pending_anonymous(|request| {
            calls += 1;
            assert_eq!(request, seen[0]);
            raw_observation(request.operation_id, 11, 2, KernelStatus::Success)
        })
        .unwrap();
    assert_eq!(calls, 1);
    assert_eq!(registry.next_layout_operation, before_next);
    registry
        .progress_pending_anonymous(|_| panic!("no pending operation remains"))
        .unwrap();
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), reserve(1, 4), |_| {
                panic!("the absent caller's later retry observes the existing terminal result")
            })
            .unwrap(),
        MmSystemMemoryReply::Reserved {
            reservation: operation.reservation,
            gva: operation.gva,
        }
    );
    assert_usage(&registry, 7, 1, 1);
}

#[test]
fn bridge_bare_failures_never_refund_unknown_work() {
    use runtime_native::trap::KernelCallError;
    let mut registry = registry();
    let operation = registry
        .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
        .unwrap();
    for status in [
        KernelStatus::WouldBlock,
        KernelStatus::DeadlineExceeded,
        KernelStatus::ClockEpochMismatch,
        KernelStatus::Cancelled,
        KernelStatus::AuditUnavailable,
        KernelStatus::ReentrantCall,
        KernelStatus::HandleTableFull,
        KernelStatus::ResourceExhausted,
    ] {
        assert_eq!(
            registry
                .handle_anonymous_admission(driver_caller(), reserve(1, 4), |_| {
                    Err(KernelCallError::Kernel(status))
                })
                .unwrap(),
            pending_reply()
        );
        assert_eq!(
            registry
                .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
                .unwrap(),
            operation
        );
        assert_usage(&registry, 7, 1, 1);
    }
    for error in [
        KernelCallError::Kernel(KernelStatus::ProviderDead),
        KernelCallError::Kernel(KernelStatus::WrongState),
        KernelCallError::UnknownKernelStatus(65535),
        KernelCallError::NonCanonicalFailure(KernelStatus::WouldBlock),
    ] {
        assert_eq!(
            registry.handle_anonymous_admission(driver_caller(), reserve(1, 4), |_| Err(error)),
            Err(error)
        );
        assert_eq!(
            registry
                .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
                .unwrap(),
            operation
        );
        assert_usage(&registry, 7, 1, 1);
    }
}

#[test]
fn bridge_correlated_abort_refunds_once_and_replays_original_rejection() {
    let mut registry = registry();
    let operation = registry
        .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
        .unwrap();
    let failed = MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::CapacityExceeded);
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), reserve(1, 4), |request| {
                raw_observation(request.operation_id, 0, 3, KernelStatus::ResourceExhausted)
            })
            .unwrap(),
        failed
    );
    assert_usage(&registry, 1, 1, 1);
    assert_eq!(registry.runtime_layout_count(), 0);
    for _ in 0..2 {
        assert_eq!(
            registry
                .handle_anonymous_admission(driver_caller(), reserve(1, 4), |_| {
                    panic!("aborted replay must keep the original reason without an exchange")
                })
                .unwrap(),
            failed
        );
        assert_usage(&registry, 1, 1, 1);
    }
    assert_eq!(
        registry.abort_anonymous_admission_after_kernel_abort(
            operation,
            MmSystemMemoryProviderStatus::Unavailable
        ),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
    assert_eq!(
        registry.abort_anonymous_admission_after_kernel_abort(
            operation,
            MmSystemMemoryProviderStatus::Pending
        ),
        Err(MmRuntimeLayoutError::InvalidRequest)
    );
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), reserve(1, 3), |_| {
                panic!("changed request id replay must not reach the kernel")
            })
            .unwrap(),
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::StaleRequest)
    );
}

#[test]
fn bridge_preserve_abort_keeps_the_original_reservation() {
    let mut registry = registry();
    let reservation = committed_reservation(&mut registry, 4);
    let request = commit(2, reservation, 1, 2);
    let mut calls = 0;
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), request, |wire| {
                calls += 1;
                assert_eq!(wire.method, MemoryControlAnonymousMethod::Preserve);
                assert_eq!(wire.reservation, reservation.reservation);
                assert_eq!(wire.object, reservation.object.object);
                assert_eq!(
                    (wire.gva, wire.length),
                    (reservation.gva, reservation.length)
                );
                assert_eq!((wire.base_page, wire.page_count), (1, 2));
                if wire.action == WorkspaceMemoryAction::Prepare {
                    raw_observation(wire.operation_id, 11, 1, KernelStatus::Success)
                } else {
                    raw_observation(wire.operation_id, 11, 3, KernelStatus::ProcessExiting)
                }
            })
            .unwrap(),
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Unavailable)
    );
    assert_eq!(calls, 2);
    assert_usage(&registry, 7, 1, 1);
    assert_eq!(registry.runtime_layout_count(), 1);
    assert!(registry
        .anonymous_layout(reservation.requester, reservation.reservation)
        .is_ok());
    registry
        .prepare_anonymous_admission(driver_caller(), commit(3, reservation, 1, 2))
        .unwrap();
    registry
        .progress_pending_anonymous(|wire| {
            assert_eq!(wire.action, WorkspaceMemoryAction::Acknowledge);
            assert_eq!(wire.operation_id, 2);
            raw_observation(wire.operation_id, 11, 5, KernelStatus::Success)
        })
        .unwrap();
    // A fresh preserve may fail before lifecycle projection; epoch zero remains a valid
    // terminal abort even when this root's previous reservation established epoch 11.
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), commit(3, reservation, 1, 2), |wire| {
                raw_observation(wire.operation_id, 0, 3, KernelStatus::ProcessExiting)
            })
            .unwrap(),
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Unavailable)
    );
    assert_usage(&registry, 7, 1, 1);
}

#[test]
fn bridge_rejects_wrong_operation_epoch_and_noncanonical_results_without_refund() {
    use runtime_native::trap::{KernelCallError, KernelCallSuccess};
    let mut registry = registry();
    let operation = registry
        .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
        .unwrap();
    let operation = registry
        .record_anonymous_kernel_prepared(operation, 11)
        .unwrap();
    for words in [
        [2, 11, 2],
        [1, 12, 2],
        [1, 12, 3 | ((KernelStatus::ProcessExiting as u64) << 48)],
        [1, 0, 2],
        [1, 11, 3],
        [1, 11, 4],
        [1, 11, 6],
        [1, 11, (1 << 63) | 2],
    ] {
        assert_eq!(
            registry.handle_anonymous_admission(driver_caller(), reserve(1, 4), |_| {
                Ok(KernelCallSuccess { words })
            }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            registry
                .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
                .unwrap(),
            operation
        );
        assert_usage(&registry, 7, 1, 1);
    }
    let mut calls = 0;
    assert_eq!(
        registry.handle_anonymous_admission(driver_caller(), reserve(1, 4), |wire| {
            calls += 1;
            raw_observation(wire.operation_id, 11, 1, KernelStatus::Success)
        }),
        Err(KernelCallError::NonCanonicalSuccess)
    );
    assert_eq!(calls, 2); // Prepared cannot be accepted as a successful Commit.
    assert_usage(&registry, 7, 1, 1);
}

#[test]
fn bridge_preflight_prevents_commit_when_original_layout_or_epoch_has_changed() {
    use runtime_native::trap::KernelCallError;
    for corrupt_epoch in [false, true] {
        let mut registry = registry();
        let operation = registry
            .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
            .unwrap();
        if corrupt_epoch {
            registry.layouts[0].as_mut().unwrap().lifecycle_epoch = Some(12);
        } else {
            let MmRuntimeLayoutSlot::Projecting(mut record) = registry.runtime_layouts[0] else {
                panic!()
            };
            record.layout_generation += 1;
            registry.runtime_layouts[0] = MmRuntimeLayoutSlot::Projecting(record);
        }
        let mut calls = 0;
        assert_eq!(
            registry.handle_anonymous_admission(driver_caller(), reserve(1, 4), |wire| {
                calls += 1;
                assert_eq!(wire.action, WorkspaceMemoryAction::Prepare);
                raw_observation(wire.operation_id, 11, 1, KernelStatus::Success)
            }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(calls, 1);
        assert_eq!(
            registry
                .prepare_anonymous_admission(driver_caller(), reserve(1, 4))
                .unwrap(),
            operation
        );
        assert_usage(&registry, 7, 1, 1);
    }
}

#[test]
fn bridge_later_caller_cannot_overtake_an_operation_absent_from_kernel() {
    use runtime_native::trap::KernelCallError;
    let mut registry = Registry::new();
    registry
        .stage(BootMemoryImportStreamView::parse(&bulk_fixture()).unwrap())
        .unwrap();
    registry.mark_ready().unwrap();
    let other = ReceivedCallerIdentity {
        subject_role: 3,
        process_slot: 9,
        ..driver_caller()
    };
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), reserve(1, 1), |_| {
                Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted)) // no snapshot, no kernel journal
            })
            .unwrap(),
        pending_reply()
    );
    assert_eq!(
        registry
            .handle_anonymous_admission(other, reserve(1, 1), |_| {
                panic!("later operation must not be sent before the earlier one is settled")
            })
            .unwrap(),
        pending_reply()
    );
    let mut seen = std::vec::Vec::new();
    // Each wait iteration settles at most one original transaction, independent of user retries.
    for expected in [1, 2] {
        registry
            .progress_pending_anonymous(|wire| {
                seen.push((wire.operation_id, wire.action));
                assert_eq!(wire.operation_id, expected);
                raw_observation(
                    wire.operation_id,
                    11,
                    if wire.action == WorkspaceMemoryAction::Prepare {
                        1
                    } else {
                        2
                    },
                    KernelStatus::Success,
                )
            })
            .unwrap();
        assert_eq!(seen.len(), expected as usize * 2);
    }
    registry
        .progress_pending_anonymous(|_| panic!("all operations are terminal"))
        .unwrap();
    assert_eq!(registry.next_layout_operation, 3);
    assert_eq!(registry.memory_usage(0).unwrap().virtual_pages, 4);
    assert_eq!(registry.memory_usage(1).unwrap().virtual_pages, 4);
}

#[test]
fn resident_ceiling_rejection_is_effect_free_and_never_enters_kernel_exchange() {
    let mut registry = registry();
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .resident_pages = 1;
    let reserved = committed_reservation(&mut registry, 4);
    let before = registry.memory_usage(0);
    let operation = registry.next_layout_operation;
    let high_water = registry.layouts[0].as_ref().unwrap().request_high_water;
    let journal_count = registry.anonymous_operations.iter().flatten().count();
    let reply = registry
        .handle_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1), |_| {
            panic!("resident ceiling rejection reached kernel")
        })
        .unwrap();
    assert_eq!(
        reply,
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::CapacityExceeded)
    );
    assert_eq!(registry.memory_usage(0), before);
    assert_eq!(registry.next_layout_operation, operation);
    assert_eq!(
        registry.layouts[0].as_ref().unwrap().request_high_water,
        high_water
    );
    assert_eq!(
        registry.anonymous_operations.iter().flatten().count(),
        journal_count
    );
    assert_eq!(
        registry
            .anonymous_layout(reserved.requester(), reserved.reservation())
            .unwrap()
            .id,
        reserved.reservation()
    );
}

#[test]
fn exact_resident_boundary_replays_before_demand_calculation_and_abort_does_not_double_refund() {
    let mut registry = registry();
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .resident_pages = 3;
    let reserved = committed_reservation(&mut registry, 4);
    let request = commit(2, reserved, 0, 2);
    let pending = registry
        .prepare_anonymous_admission(driver_caller(), request)
        .unwrap();
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), request),
        Ok(pending)
    );
    assert_usage(&registry, 7, 3, 1);
    let aborted = registry
        .abort_anonymous_admission_after_kernel_abort(
            pending,
            MmSystemMemoryProviderStatus::Unavailable,
        )
        .unwrap();
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), request),
        Ok(aborted)
    );
    assert_eq!(
        registry.abort_anonymous_admission_after_kernel_abort(
            pending,
            MmSystemMemoryProviderStatus::Unavailable
        ),
        Ok(aborted)
    );
    assert_usage(&registry, 7, 1, 1);
    let request = commit(3, reserved, 0, 2);
    let pending = registry
        .prepare_anonymous_admission(driver_caller(), request)
        .unwrap();
    let committed = registry
        .commit_anonymous_admission_after_kernel_commit(pending, 11, 0)
        .unwrap();
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), request),
        Ok(committed)
    );
    assert_usage(&registry, 7, 3, 3);
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), commit(4, reserved, 2, 1)),
        Err(MmRuntimeLayoutError::CapacityExceeded)
    );
    assert_usage(&registry, 7, 3, 3);
}

#[test]
fn unknown_explicit_commit_charges_once_and_decommit_replay_refunds_once() {
    use runtime_native::trap::KernelCallError;
    let mut registry = registry();
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .resident_pages = 3;
    let reserved = committed_reservation(&mut registry, 4);
    let request = commit(2, reserved, 0, 2);

    assert_eq!(
        registry.handle_anonymous_admission(driver_caller(), request, |wire| {
            if wire.action == WorkspaceMemoryAction::Prepare {
                raw_observation(wire.operation_id, 11, 1, KernelStatus::Success)
            } else {
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
            }
        }),
        Ok(pending_reply())
    );
    assert_usage(&registry, 7, 3, 1);
    let partial_fault = registry
        .anonymous_fault_target(anonymous_fault(reserved, reserved.gva()))
        .unwrap();
    assert!(registry.anonymous_fault_install_ready(partial_fault));
    registry
        .validate_anonymous_fault_install(partial_fault)
        .unwrap();
    assert_usage(&registry, 7, 3, 1);

    let committed = registry
        .handle_anonymous_admission(driver_caller(), request, |wire| {
            assert_eq!(wire.action, WorkspaceMemoryAction::Prepare);
            // Prepare recovers the exact unknown Commit terminal.
            raw_observation(wire.operation_id, 11, 2, KernelStatus::Success)
        })
        .unwrap();
    assert_eq!(
        committed,
        MmSystemMemoryReply::Committed {
            reservation: reserved.reservation(),
        }
    );
    assert_usage(&registry, 7, 3, 3);
    assert_eq!(
        registry.handle_anonymous_admission(driver_caller(), request, |_| {
            panic!("terminal replay must not charge or exchange again")
        }),
        Ok(committed)
    );
    let fault = registry.anonymous_fault_target(anonymous_fault(reserved, reserved.gva()));
    assert!(fault.is_some());
    assert!(registry.anonymous_fault_install_ready(fault.unwrap()));
    registry
        .validate_anonymous_fault_install(fault.unwrap())
        .unwrap();
    assert_usage(&registry, 7, 3, 3);
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), commit(3, reserved, 2, 1)),
        Err(MmRuntimeLayoutError::CapacityExceeded)
    );

    let discard = decommit(3, reserved, 0, 2);
    let prepared = registry
        .prepare_anonymous_admission(driver_caller(), discard)
        .unwrap();
    assert_usage(&registry, 7, 3, 3);
    let discarded = registry
        .commit_anonymous_admission_after_kernel_commit(prepared, 11, 2)
        .unwrap();
    assert_usage(&registry, 7, 1, 1);
    assert_eq!(
        registry
            .commit_anonymous_admission_after_kernel_commit(discarded, 11, 2)
            .unwrap(),
        discarded
    );
    assert_usage(&registry, 7, 1, 1);
}

#[test]
fn fault_target_requires_committed_identity_but_keeps_kernel_epoch_opaque() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let pending = registry
        .prepare_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1))
        .unwrap();
    let committed = registry
        .commit_anonymous_admission_after_kernel_commit(pending, 11, 0)
        .unwrap();
    let fault = anonymous_fault(reserved, reserved.gva());
    assert_eq!(
        registry.anonymous_fault_target(fault),
        Some(MmAnonymousOperation {
            retire_requested: true,
            ..reserved
        })
    );
    assert!(registry.anonymous_fault_install_ready(reserved));
    let mut wrong = fault;
    wrong.lifecycle_epoch += 1;
    assert_eq!(registry.anonymous_fault_target(wrong), None);
    wrong = fault;
    wrong.mapping_id += 1;
    assert_eq!(registry.anonymous_fault_target(wrong), None);
}

#[test]
fn fault_target_keeps_virtual_identity_across_preserve_states_and_rejects_bad_access() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let pending = registry
        .prepare_anonymous_admission(driver_caller(), commit(2, reserved, 1, 1))
        .unwrap();
    let mut fault = anonymous_fault(pending, pending.gva() + layout_core::PAGE_SIZE);
    assert_eq!(
        registry.anonymous_fault_target(fault),
        Some(MmAnonymousOperation {
            retire_requested: true,
            ..reserved
        })
    );
    registry
        .commit_anonymous_admission_after_kernel_commit(pending, 11, 0)
        .unwrap();
    fault = anonymous_fault(reserved, reserved.gva() + layout_core::PAGE_SIZE);
    assert_eq!(
        registry.anonymous_fault_target(fault),
        Some(MmAnonymousOperation {
            retire_requested: true,
            ..reserved
        })
    );
    fault.page_gva = reserved.gva() + 4 * layout_core::PAGE_SIZE;
    assert_eq!(registry.anonymous_fault_target(fault), None);
    fault = anonymous_fault(reserved, reserved.gva());
    fault.access = FaultAccess::Execute;
    assert_eq!(registry.anonymous_fault_target(fault), None);
    fault.access = FaultAccess::Read;
    fault.kind = MemoryFaultKind::CowWrite;
    assert_eq!(registry.anonymous_fault_target(fault), None);
}

#[test]
fn installed_fault_replay_does_not_charge_an_explicitly_committed_page() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let pending = registry
        .prepare_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1))
        .unwrap();
    let committed = registry
        .commit_anonymous_admission_after_kernel_commit(pending, 11, 0)
        .unwrap();
    assert_eq!(registry.memory_usage(0).unwrap().resident_pages, 2);
    assert!(registry.anonymous_fault_install_ready(reserved));
    registry.validate_anonymous_fault_install(reserved).unwrap();
    assert_eq!(registry.memory_usage(0).unwrap().resident_pages, 2);
    // Authenticated pending-fault completion after Preserve does not charge its PTE twice.
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .resident_pages = 2;
    registry.validate_anonymous_fault_install(reserved).unwrap();
    assert_eq!(registry.memory_usage(0).unwrap().resident_pages, 2);
    assert_eq!(
        registry.validate_anonymous_fault_install(committed),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
}

#[test]
fn actual_resident_install_does_not_double_count_an_already_committed_range() {
    let mut registry = registry();
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .resident_pages = 3;
    let reserved = committed_reservation(&mut registry, 4);
    let first = registry
        .prepare_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1))
        .unwrap();
    let first = registry
        .commit_anonymous_admission_after_kernel_commit(first, 11, 0)
        .unwrap();
    registry.validate_anonymous_fault_install(reserved).unwrap();
    // Demand is boot-page prefix (1) + committed promises (1) + this new page (1). The first
    // Preserve charged its page before this authenticated pending fault was completed.
    let second = registry
        .prepare_anonymous_admission(driver_caller(), commit(3, reserved, 1, 1))
        .unwrap();
    assert_eq!(second.state(), MmAnonymousOperationState::Prepared);
    assert_eq!(registry.memory_usage(0).unwrap().resident_pages, 2);
}

#[test]
fn decommit_is_exact_and_refunds_only_after_verified_commit() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let preserve = registry
        .prepare_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1))
        .unwrap();
    let preserve = registry
        .commit_anonymous_admission_after_kernel_commit(preserve, 11, 0)
        .unwrap();
    assert_usage(&registry, 7, 2, 2);

    let request = decommit(3, reserved, 0, 1);
    let prepared = registry
        .prepare_anonymous_admission(driver_caller(), request)
        .unwrap();
    assert_usage(&registry, 7, 2, 2);
    let committed = registry
        .commit_anonymous_admission_after_kernel_commit(prepared, 11, 1)
        .unwrap();
    assert_eq!(committed.refunded_resident_pages(), 1);
    assert_usage(&registry, 7, 1, 1);
    assert_eq!(
        committed.terminal_reply().unwrap(),
        MmSystemMemoryReply::Decommitted {
            reservation: reserved.reservation(),
        }
    );
    assert_usage(&registry, 7, 1, 1);
    assert_eq!(
        registry.prepare_anonymous_admission(driver_caller(), request),
        Ok(committed)
    );
    // A replay of the terminal fact has no second refund.
    assert_eq!(
        registry
            .commit_anonymous_admission_after_kernel_commit(committed, 11, 1)
            .unwrap(),
        committed
    );
    assert_usage(&registry, 7, 1, 1);
}

#[test]
fn decommit_prepare_keeps_usage_and_abort_does_not_refund_or_block_recommit() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let preserve = registry
        .prepare_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1))
        .unwrap();
    let preserve = registry
        .commit_anonymous_admission_after_kernel_commit(preserve, 11, 0)
        .unwrap();
    let before = registry.memory_usage(0);
    let pending = registry
        .prepare_anonymous_admission(driver_caller(), decommit(3, reserved, 0, 1))
        .unwrap();
    assert_eq!(registry.memory_usage(0), before);
    registry
        .abort_anonymous_admission_after_kernel_abort(
            pending,
            MmSystemMemoryProviderStatus::Unavailable,
        )
        .unwrap();
    assert_eq!(registry.memory_usage(0), before);
    // The old historical Commit range does not permanently block a new request after D abort.
    let retry = registry
        .prepare_anonymous_admission(driver_caller(), commit(4, reserved, 0, 1))
        .unwrap();
    assert_eq!(retry.state(), MmAnonymousOperationState::Prepared);
    let _ = preserve;
}

#[test]
fn decommit_bad_receipts_and_stale_placement_have_no_accounting_effect() {
    let mut registry = registry();
    let reserved = committed_reservation(&mut registry, 4);
    let preserve = registry
        .prepare_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1))
        .unwrap();
    registry
        .commit_anonymous_admission_after_kernel_commit(preserve, 11, 0)
        .unwrap();
    let pending = registry
        .prepare_anonymous_admission(driver_caller(), decommit(3, reserved, 0, 1))
        .unwrap();
    let before = registry.memory_usage(0);
    for (epoch, count, error) in [
        (12, 0, MmRuntimeLayoutError::StaleRequest),
        (11, 2, MmRuntimeLayoutError::InvalidRequest),
    ] {
        assert_eq!(
            registry.commit_anonymous_admission_after_kernel_commit(pending, epoch, count),
            Err(error)
        );
        assert_eq!(registry.memory_usage(0), before);
    }
    // Even an in-range refund cannot consume the immutable boot resident prefix.
    registry.layouts[0]
        .as_mut()
        .unwrap()
        .memory_usage
        .resident_pages = 1;
    let undercounted = registry.memory_usage(0);
    assert_eq!(
        registry.commit_anonymous_admission_after_kernel_commit(pending, 11, 1),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
    assert_eq!(registry.memory_usage(0), undercounted);
    registry.layouts[0].as_mut().unwrap().memory_usage = before.unwrap();
    let slot = reserved.reservation.slot() as usize;
    let placement = registry.runtime_layouts[slot].legacy_projection().unwrap();
    registry.runtime_layouts[slot] = MmRuntimeLayoutSlot::Retired;
    assert_eq!(
        registry.commit_anonymous_admission_after_kernel_commit(pending, 11, 0),
        Err(MmRuntimeLayoutError::WrongPhase)
    );
    assert_eq!(registry.memory_usage(0), before);
    registry.runtime_layouts[slot] = placement;
    let completed = registry
        .commit_anonymous_admission_after_kernel_commit(pending, 11, 1)
        .unwrap();
    assert_usage(&registry, 7, 1, 1);
    assert_eq!(
        registry.commit_anonymous_admission_after_kernel_commit(pending, 11, 1),
        Ok(completed)
    );
    assert_eq!(
        registry.commit_anonymous_admission_after_kernel_commit(pending, 11, 0),
        Err(MmRuntimeLayoutError::StaleRequest)
    );
    assert_usage(&registry, 7, 1, 1);
}

#[test]
fn bridge_decommit_unknown_recovers_exact_receipt_before_recommit() {
    use runtime_native::trap::{KernelCallError, KernelCallSuccess};
    let mut registry = registry();
    registry.roots[0]
        .as_mut()
        .unwrap()
        .memory_limits
        .resident_pages = 2;
    let reserved = committed_reservation(&mut registry, 4);
    let preserve = registry
        .prepare_anonymous_admission(driver_caller(), commit(2, reserved, 0, 1))
        .unwrap();
    registry
        .commit_anonymous_admission_after_kernel_commit(preserve, 11, 0)
        .unwrap();
    registry.validate_anonymous_fault_install(reserved).unwrap();
    let request = decommit(3, reserved, 0, 1);
    registry
        .prepare_anonymous_admission(driver_caller(), request)
        .unwrap();
    registry
        .progress_pending_anonymous(|wire| {
            assert_eq!(wire.action, WorkspaceMemoryAction::Acknowledge);
            assert_eq!(wire.operation_id, preserve.operation.raw());
            raw_observation(wire.operation_id, 11, 5, KernelStatus::Success)
        })
        .unwrap();
    assert_eq!(
        registry.handle_anonymous_admission(driver_caller(), request, |wire| {
            assert_eq!(wire.method, MemoryControlAnonymousMethod::Decommit);
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
        }),
        Ok(pending_reply())
    );
    assert_usage(&registry, 7, 2, 2);
    assert!(!registry.anonymous_fault_install_ready(reserved));
    assert!(registry.anonymous_fault_accounting_pending(reserved));
    assert_eq!(
        registry
            .handle_anonymous_admission(driver_caller(), request, |wire| {
                // Independent ABI 10 raw producer: Committed=2, resident refund at bit 16.
                Ok(KernelCallSuccess {
                    words: [wire.operation_id, 11, 2 | (1 << 16)],
                })
            })
            .unwrap(),
        MmSystemMemoryReply::Decommitted {
            reservation: reserved.reservation()
        }
    );
    assert_usage(&registry, 7, 1, 1);
    assert!(!registry.anonymous_fault_accounting_pending(reserved));
    let replacement = registry
        .prepare_anonymous_admission(driver_caller(), commit(4, reserved, 0, 1))
        .unwrap();
    registry
        .commit_anonymous_admission_after_kernel_commit(replacement, 11, 0)
        .unwrap();
    assert_eq!(
        registry.anonymous_fault_target(anonymous_fault(reserved, reserved.gva())),
        Some(MmAnonymousOperation {
            retire_requested: true,
            ..reserved
        })
    );
    assert!(registry.anonymous_fault_install_ready(reserved));
    registry.validate_anonymous_fault_install(reserved).unwrap();
    registry
        .handle_anonymous_admission(driver_caller(), request, |_| {
            panic!("terminal discard reissued after replacement")
        })
        .unwrap();
    assert_usage(&registry, 7, 2, 2);
}

#[cfg(feature = "package-verification")]
#[test]
fn consumed_anonymous_bulk_waits_for_ack_then_reuses_the_next_slot_generation() {
    let mut registry = Registry::new();
    registry
        .stage(BootMemoryImportStreamView::parse(&bulk_fixture()).unwrap())
        .unwrap();
    registry.mark_ready().unwrap();
    let caller = ReceivedCallerIdentity { subject_role: 3, ..driver_caller() };
    for object in registry.objects.iter_mut().flatten() {
        if object.root_index == 1 && object.kind <= 1 {
            object.security_class = MemorySecurityClass::SystemSecret;
        }
    }

    let reserved = registry
        .prepare_anonymous_admission(caller, reserve(1, 1))
        .unwrap();
    let reserved = registry
        .commit_anonymous_admission_after_kernel_commit(reserved, 11, 0)
        .unwrap();
    let preserve = registry
        .prepare_anonymous_admission(caller, commit(2, reserved, 0, 1))
        .unwrap();
    let preserve = registry
        .commit_anonymous_admission_after_kernel_commit(preserve, 11, 0)
        .unwrap();
    let source = MmAnonymousBulkSource {
        requester: preserve.requester(),
        reservation: preserve.reservation(),
        operation: preserve.operation(),
        object: preserve.object(),
        address_space: preserve.address_space(),
        mapping_epoch: preserve.mapping_epoch(),
        gva: preserve.gva(),
        length: preserve.length(),
    };
    let decommit = registry
        .prepare_anonymous_admission(caller, decommit(3, reserved, 0, 1))
        .unwrap();
    registry
        .progress_pending_anonymous(|wire| {
            assert_eq!(wire.action, WorkspaceMemoryAction::Acknowledge);
            assert_eq!(wire.operation_id, preserve.operation().raw());
            raw_observation(wire.operation_id, 11, 5, KernelStatus::Success)
        })
        .unwrap();
    let decommit = registry
        .commit_anonymous_admission_after_kernel_commit(decommit, 11, 0)
        .unwrap();
    let decommit_index = registry
        .anonymous_operations
        .iter()
        .position(|entry| *entry == Some(decommit))
        .unwrap();
    registry.anonymous_operations[decommit_index] = Some(MmAnonymousOperation {
        retire_requested: true,
        ..decommit
    });

    let requester = decommit.requester();
    let profile = registry.bulk_window(1).unwrap();
    let owner_layout_index = 1;
    let provider_layout_index = profile.provider_root_index as usize;
    let owner_as = registry.layouts[owner_layout_index].as_ref().unwrap().address_space;
    let (provider_address_space, provider_layout_generation, provider_window_start, provider_window_end) = {
        let provider = registry.layouts[provider_layout_index].as_ref().unwrap();
        (provider.address_space, provider.layout_generation, provider.window_start, provider.window_end)
    };
    let checked_source = shared::caller_source::CallerSource::new([0x62; 32], 1).unwrap();
    let policy = shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile {
        source_object_id: [0x62; 32],
        instance: 2,
        profile_key: BulkBufferProfileKey::new(17).unwrap(),
        backing: shared::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous,
        page_count: 1,
        endpoint_client_slot: 1,
        mode: shared::boot_policy::MachineBulkBufferMode::WriteTransferred,
        security_class: MemorySecurityClass::SystemSecret,
        operation_budget: 1,
        deadline_window_ticks: 1,
    };
    let window = MmOrdinaryBulkWindow {
        policy,
        provider: crate::mm_ordinary_input::CheckedBulkProvider::Ordinary {
            source: checked_source,
            provider_slot: 1,
        },
        mapping_id: source.object.mapping_id(),
        gva: source.gva,
        bytes: layout_core::PAGE_SIZE,
        anonymous_source: Some(source),
    };
    let target = MmBulkBufferWindowTarget {
        requester,
        owner_address_space: owner_as,
        owner: MmBulkBufferWindowOwner::Ordinary { window },
        provider: MmBulkProviderPlacement {
            layout_index: provider_layout_index,
            address_space: provider_address_space,
            layout_generation: provider_layout_generation,
            window_start: provider_window_start,
            window_end: provider_window_end,
        },
    };
    let mut region_rng = layout_core::LayoutGenerator::deterministic(17).rng();
    let region = registry.layouts[provider_layout_index].as_mut().unwrap().regions.place(
            RegionKind::Shared,
            layout_core::PAGE_SIZE,
            layout_core::PAGE_SIZE,
            MM_BULK_BUFFER_LAYOUT_GUARD_BYTES,
            MM_BULK_BUFFER_LAYOUT_GUARD_BYTES,
            provider_window_start,
            provider_window_end,
            &mut region_rng,
        )
        .unwrap();
    let slot = 1usize;
    let bulk_request = MmSystemMemoryRequestId::new(4).unwrap();
    let record = MmRuntimeLayoutReservation {
        id: VirtualLayoutReservationId::new(slot as u32, 1).unwrap(),
        operation: MmLayoutOperationId(90),
        requester,
        request: bulk_request,
        previous_request_high_water: 3,
        boot_generation: registry.header.unwrap().generation,
        request_address_space: owner_as,
        address_space: provider_address_space,
        layout_generation: provider_layout_generation,
        region,
        purpose: MmRuntimeLayoutPurpose::BulkBuffer {
            target,
            buffer: Some(RawHandle::new(9, 1, HandleType::Buffer).unwrap()),
        },
        entropy_quality: 0,
        entropy_binding_digest: [0; 32],
    };
    assert_eq!(record.bulk_buffer_target().unwrap().requester(), decommit.requester());
    assert_eq!(source.reservation, decommit.reservation());
    assert_eq!(source.object, decommit.object());
    assert_eq!(source.address_space, decommit.address_space());
    assert_eq!(source.mapping_epoch, decommit.mapping_epoch());
    assert_eq!(source.gva, decommit.gva());
    assert_eq!(source.length, decommit.length());
    assert_eq!(record.request_address_space(), decommit.address_space());
    assert_eq!(record.region().size(), layout_core::PAGE_SIZE);
    assert!(record.bulk_buffer_handle().is_some());
    assert!(matches!(record.bulk_buffer_target().unwrap().owner, MmBulkBufferWindowOwner::Ordinary { window: MmOrdinaryBulkWindow { anonymous_source: Some(_), .. } }));
    registry.layouts[owner_layout_index].as_mut().unwrap().requester = Some(requester);
    registry.layouts[owner_layout_index].as_mut().unwrap().request_high_water = 4;
    registry.layouts[owner_layout_index].as_mut().unwrap().memory_usage.virtual_pages += 3;
    registry.roots[owner_layout_index].as_mut().unwrap().memory_limits.virtual_pages = u64::MAX / 4096;
    let charged_virtual = registry.layouts[owner_layout_index].as_ref().unwrap().memory_usage.virtual_pages;
    let provider_regions = registry.layouts[provider_layout_index].as_ref().unwrap().regions.regions().count();
    registry.runtime_layouts[slot] = MmRuntimeLayoutSlot::Reserved(record);

    registry
        .progress_pending_anonymous(|wire| {
            assert_eq!(wire.action, WorkspaceMemoryAction::Acknowledge);
            Err(runtime_native::trap::KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
        })
        .unwrap();
    assert!(matches!(registry.runtime_layouts[slot], MmRuntimeLayoutSlot::Reserved(current) if current == record));
    assert_eq!(registry.layouts[owner_layout_index].as_ref().unwrap().memory_usage.virtual_pages, charged_virtual);
    assert_eq!(registry.layouts[provider_layout_index].as_ref().unwrap().regions.regions().count(), provider_regions);
    assert_eq!(registry.layouts[owner_layout_index].as_ref().unwrap().request_high_water, 4);

    registry
        .progress_pending_anonymous(|wire| {
            assert_eq!(wire.action, WorkspaceMemoryAction::Acknowledge);
            assert_eq!(wire.operation_id, decommit.operation().raw());
            raw_observation(
                wire.operation_id,
                11,
                5, // MemoryOperationState::Acknowledged
                KernelStatus::Success,
            )
        })
        .unwrap();
    assert!(matches!(registry.runtime_layouts[slot], MmRuntimeLayoutSlot::Vacant { next_generation: 2 }));
    assert_eq!(registry.layouts[owner_layout_index].as_ref().unwrap().memory_usage.virtual_pages, charged_virtual - 3);
    assert_eq!(registry.layouts[provider_layout_index].as_ref().unwrap().regions.regions().count(), provider_regions - 1);
    assert_eq!(registry.layouts[owner_layout_index].as_ref().unwrap().request_high_water, 4);

    assert!(registry.bulk_buffer_window_target(caller, BulkBufferProfileKey::new(17).unwrap()).is_ok());
    assert!(registry.source_factory_available_slot(requester, MmSystemMemoryRequestId::new(5).unwrap()).is_ok());
    let usage = registry.memory_usage(owner_layout_index).unwrap();
    let limits = registry.runtime_memory_limits(owner_layout_index).unwrap();
    assert!(registry.preflight_runtime_virtual_charge(owner_layout_index, layout_core::PAGE_SIZE).is_ok(), "usage={usage:?} limits={limits:?}");
    let fresh = registry
        .prepare_degraded_bulk_buffer_window_reservation(
            caller,
            MmSystemMemoryRequestId::new(5).unwrap(),
            BulkBufferProfileKey::new(17).unwrap(),
        )
        .unwrap();
    let MmRuntimeLayoutReserveDecision::Project(fresh) = fresh else { panic!("fresh request must project") };
    assert_eq!(fresh.record().id(), VirtualLayoutReservationId::new(slot as u32, 2).unwrap());
    assert_eq!(registry.layouts[owner_layout_index].as_ref().unwrap().request_high_water, 5);
}
