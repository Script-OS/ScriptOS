//! Focused tests for publication of an anonymous resident backing.
#![cfg(feature = "c4-memory-import")]

use super::*;
use crate::boot_resident_gateway::workspace_memory_tests::Mode;
use crate::memory_control::committed_fixture;

fn materialized_page() -> shared::workspace_memory_gateway::WorkspaceResidentPage {
    shared::workspace_memory_gateway::WorkspaceResidentPage {
        guest_physical_address: shared::workspace_memory_gateway::WORKSPACE_MEMORY_RESIDENT_BASE,
        lease_epoch: 41,
    }
}

#[test]
fn anonymous_backing_replay_consumes_the_reserved_slot_once() {
    let (control, life, start, mut resident, request) = committed_fixture();
    let first = control
        .committed_anonymous_page(
            &life,
            &resident,
            BootGenerationId::new(7).unwrap(),
            start,
            request.gva,
            |_| Ok(()),
        )
        .unwrap();
    let page = first.page();
    let identity = first.identity();
    // Exhaust every remaining vacant slot through the real anonymous reservation path.
    let mut operation = 1000;
    while resident
        .pages
        .iter()
        .any(|slot| matches!(slot, ResidentPageSlot::Vacant { .. }))
    {
        let filler = AnonymousResidentPageIdentity {
            boot_generation: BootGenerationId::new(7).unwrap(),
            operation_id: operation,
            object: identity.object,
            page_index: operation as u64,
        };
        resident.reserve_anonymous_page(filler).unwrap();
        operation += 1;
    }

    let (receipt, calls) =
        crate::boot_resident_gateway::workspace_memory_tests::exchange_materialization(
            first,
            Mode::Materialized(materialized_page()),
        );
    assert_eq!(calls, 1);
    let receipt = receipt.unwrap();
    let resolved = resident.bind_anonymous_backing(receipt).unwrap();
    assert_eq!(resolved.resident_id(), page);

    // A lost local result is retried by re-reading the real journal after Live publication.
    let second = control
        .committed_anonymous_page(
            &life,
            &resident,
            BootGenerationId::new(7).unwrap(),
            start,
            request.gva,
            |_| Ok(()),
        )
        .unwrap();

    let (receipt, calls) =
        crate::boot_resident_gateway::workspace_memory_tests::exchange_materialization(
            second,
            Mode::Materialized(materialized_page()),
        );
    assert_eq!(calls, 1);
    let resolved_again = resident.bind_anonymous_backing(receipt.unwrap()).unwrap();
    assert_eq!(resolved_again, resolved);
    assert_eq!(resident.anonymous_page(identity), Ok(page));
    assert_eq!(
        resident.anonymous_page_owner(
            identity.boot_generation,
            identity.object,
            identity.page_index,
        ),
        Ok(Some((identity, page)))
    );
}

#[test]
fn anonymous_page_owner_blocks_closing_reuse_and_advances_after_refund() {
    let mut resident = ResidentPageAuthority::<4, 1>::new(ResidentCapabilityKey::for_test());
    let identity = AnonymousResidentPageIdentity {
        boot_generation: BootGenerationId::new(7).unwrap(),
        operation_id: 8,
        object: MemoryObjectId::new(70, 8).unwrap(),
        page_index: 0,
    };
    let page = resident.reserve_anonymous_page(identity).unwrap();
    assert_eq!(
        resident.anonymous_source_page_count(
            identity.boot_generation,
            identity.object,
            identity.operation_id,
            0,
            1,
        ),
        Ok(1)
    );
    let second_identity = AnonymousResidentPageIdentity {
        page_index: 1,
        ..identity
    };
    resident.reserve_anonymous_page(second_identity).unwrap();
    assert_eq!(
        resident.anonymous_source_page_count(
            identity.boot_generation,
            identity.object,
            identity.operation_id,
            0,
            2,
        ),
        Ok(2)
    );
    assert_eq!(
        resident.anonymous_source_page_count(
            identity.boot_generation,
            identity.object,
            identity.operation_id,
            0,
            1,
        ),
        Err(KernelStatus::OperationDenied)
    );
    resident.commit_anonymous_page_release(page, None);
    assert_eq!(
        resident.anonymous_page_owner(
            identity.boot_generation,
            identity.object,
            identity.page_index,
        ),
        Ok(Some((identity, page)))
    );
    // Closing custody remains part of the source count until the exact refund is consumed.
    assert_eq!(
        resident.anonymous_source_page_count(
            identity.boot_generation,
            identity.object,
            identity.operation_id,
            0,
            2,
        ),
        Ok(2)
    );
    assert_eq!(
        resident.reserve_anonymous_page(AnonymousResidentPageIdentity {
            operation_id: 9,
            ..identity
        }),
        Err(KernelStatus::OperationDenied)
    );

    resident.finish_anonymous_page_release(identity);
    assert_eq!(
        resident.anonymous_source_page_count(
            identity.boot_generation,
            identity.object,
            identity.operation_id,
            0,
            2,
        ),
        Ok(1)
    );
    let replacement = resident
        .reserve_anonymous_page(AnonymousResidentPageIdentity {
            operation_id: 10,
            ..identity
        })
        .unwrap();
    assert_eq!(replacement.slot_for_authority(), page.slot_for_authority());
    assert!(replacement.generation_for_authority() > page.generation_for_authority());
    assert_eq!(
        resident.anonymous_source_page_count(identity.boot_generation, identity.object, 10, 0, 1,),
        Ok(1)
    );

    let other_object = resident
        .reserve_anonymous_page(AnonymousResidentPageIdentity {
            operation_id: 11,
            object: MemoryObjectId::new(71, 8).unwrap(),
            ..identity
        })
        .unwrap();
    assert_ne!(
        other_object.slot_for_authority(),
        replacement.slot_for_authority()
    );
    let other_generation = resident
        .reserve_anonymous_page(AnonymousResidentPageIdentity {
            boot_generation: BootGenerationId::new(8).unwrap(),
            operation_id: 12,
            ..identity
        })
        .unwrap();
    assert_ne!(
        other_generation.slot_for_authority(),
        replacement.slot_for_authority()
    );
}

#[test]
fn anonymous_page_owner_rejects_duplicate_corrupt_location() {
    let mut resident = ResidentPageAuthority::<3, 1>::new(ResidentCapabilityKey::for_test());
    let identity = AnonymousResidentPageIdentity {
        boot_generation: BootGenerationId::new(7).unwrap(),
        operation_id: 8,
        object: MemoryObjectId::new(70, 8).unwrap(),
        page_index: 0,
    };
    let page = resident.reserve_anonymous_page(identity).unwrap();
    let duplicate = (page.slot_for_authority() as usize + 1) % 3;
    resident.pages[duplicate] = ResidentPageSlot::AnonymousReserved {
        generation: 1,
        identity,
        closing: false,
    };
    resident.anonymous_probe_span = 2;
    assert_eq!(
        resident.anonymous_page_owner(
            identity.boot_generation,
            identity.object,
            identity.page_index,
        ),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(
        resident.anonymous_source_page_count(
            identity.boot_generation,
            identity.object,
            identity.operation_id,
            0,
            1,
        ),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(resident.anonymous_page(identity), Ok(page));
}

#[test]
fn anonymous_materialization_rejects_wrong_gateway_page_facts_and_keeps_reservations() {
    let (control, life, start, mut resident, request) = committed_fixture();
    let first = control
        .committed_anonymous_page(
            &life,
            &resident,
            BootGenerationId::new(7).unwrap(),
            start,
            request.gva,
            |_| Ok(()),
        )
        .unwrap();
    let first_identity = first.identity();
    let first_page = first.page();
    let first_receipt =
        crate::boot_resident_gateway::workspace_memory_tests::exchange_materialization(
            first,
            Mode::Materialized(materialized_page()),
        )
        .0
        .unwrap();
    resident.bind_anonymous_backing(first_receipt).unwrap();

    for mode in [Mode::DriftPageIndex, Mode::DriftOperation, Mode::ZeroLeaseEpoch] {
        let second = control
            .committed_anonymous_page(
                &life,
                &resident,
                BootGenerationId::new(7).unwrap(),
                start,
                request.gva + 4096,
                |_| Ok(()),
            )
            .unwrap();
        let identity = second.identity();
        let page = second.page();
        let (result, calls) =
            crate::boot_resident_gateway::workspace_memory_tests::exchange_materialization(
                second, mode,
            );
        assert_eq!(calls, 1);
        assert!(matches!(
            result,
            Err(crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Uncertain)
        ));
        assert_eq!(resident.anonymous_page(first_identity), Ok(first_page));
        assert_eq!(resident.anonymous_reserved_page(identity), Ok(page));
    }
}

#[test]
fn detach_digest_changes_when_anonymous_origin_changes() {
    let page = vm::ResidentPageId::new(0, 1).unwrap();
    let resolved = vm::ResolvedResidentPage::new(
        page,
        shared::workspace_memory_gateway::WORKSPACE_MEMORY_RESIDENT_BASE,
    )
    .unwrap();
    let claims = ResidentPageClaims {
        object: MemoryObjectId::new(1, 1).unwrap(),
        object_page_index: 0,
        share: PageShareMode::Private,
        security_class: MemorySecurityClass::Ordinary,
        security_scope: SecurityScopeId::new(1).unwrap(),
        workspace: WorkspaceId::new(1).unwrap(),
        source: ResidentPageSource::OwnedInitialized,
    };
    let fact = ResidentDetachFact::<1> {
        teardown_key: ResidentTeardownKey::new(
            ObjectRef::new(HandleType::Process, 1, 1).unwrap(),
            ExitOperationId::new(1).unwrap(),
            LifecycleEpoch::new(1).unwrap(),
            AddressSpaceId::new(1, 1).unwrap(),
        )
        .unwrap(),
        page,
        resolved,
        backing_operation: 1,
        hivebase_workspace: WorkspaceResourceIdentity::new(1, 1).unwrap(),
        origin: ResidentBackingOrigin::Anonymous {
            generation: BootGenerationId::new(7).unwrap(),
            lease_epoch: 1,
        },
        content_operation: 1,
        content_digest: [1; 32],
        seal_epoch: 1,
        claims,
        disposition: ResidentDetachDispositionKind::RequiresScrub,
        detached_attachment_count: 0,
        remaining_attachment_count: 0,
        attachments_before_detach: [None],
    };
    let mut first = blake3::Hasher::new();
    hash_resident_detach_fact(&mut first, fact);
    for (generation, lease_epoch) in [(8, 1), (7, 2)] {
        let mut second = blake3::Hasher::new();
        hash_resident_detach_fact(
            &mut second,
            ResidentDetachFact {
                origin: ResidentBackingOrigin::Anonymous {
                    generation: BootGenerationId::new(generation).unwrap(),
                    lease_epoch,
                },
                ..fact
            },
        );
        assert_ne!(first.finalize(), second.finalize());
    }
}

#[test]
fn anonymous_live_replay_preserves_state_and_rejects_backing_drift() {
    let (control, life, start, mut resident, request) = committed_fixture();
    let project = |resident: &ResidentPageAuthority<8, 2>| {
        control
            .committed_anonymous_page(
                &life,
                resident,
                BootGenerationId::new(7).unwrap(),
                start,
                request.gva,
                |_| Ok(()),
            )
            .unwrap()
    };
    let first = project(&resident);
    let page = first.page();
    let identity = first.identity();
    let mapping = first.mapping();
    let receipt = crate::boot_resident_gateway::workspace_memory_tests::exchange_materialization(
        first,
        Mode::Materialized(materialized_page()),
    )
    .0
    .unwrap();
    let resolved = resident.bind_anonymous_backing(receipt).unwrap();
    assert_eq!(
        resident.source(page),
        Some(ResidentPageSource::OwnedInitialized)
    );
    assert!(resident.boot_fact(page).is_none());
    let slot = page.slot_for_authority() as usize;
    // Inject already-installed owner state: this test covers receipt replay, not VM installation.
    if let ResidentPageSlot::Live {
        authorization_epoch,
        private_owner,
        attachments,
        ..
    } = &mut resident.pages[slot]
    {
        *authorization_epoch = 17;
        *private_owner = Some(start.address_space);
        attachments[0] = Some(ResidentAttachment {
            address_space: start.address_space,
            mapping: mapping.id,
            mapping_epoch: mapping.generation,
            gva: request.gva,
            charge_owner: mapping.charge_owner,
        });
    } else {
        panic!("expected Live");
    }
    let snapshot = |slot| match slot {
        ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            resolved,
            backing_operation,
            hivebase_workspace,
            origin,
            content_operation,
            content_digest,
            seal_epoch,
            mutation,
            dma_pin_prepared,
            dma_pin,
            bulk_custody,
            private_owner,
            attachments,
        } => (
            (
                generation,
                authorization_epoch,
                claims,
                resolved,
                backing_operation,
                hivebase_workspace,
                origin,
            ),
            (
                content_operation,
                content_digest,
                seal_epoch,
                mutation,
                dma_pin_prepared,
                dma_pin,
                bulk_custody,
                private_owner,
                attachments,
            ),
        ),
        _ => panic!("expected Live"),
    };
    let before = snapshot(resident.pages[slot]);
    for backing in [
        materialized_page(),
        shared::workspace_memory_gateway::WorkspaceResidentPage {
            guest_physical_address: shared::workspace_memory_gateway::WORKSPACE_MEMORY_RESIDENT_BASE
                + 4096,
            ..materialized_page()
        },
        shared::workspace_memory_gateway::WorkspaceResidentPage {
            lease_epoch: 42,
            ..materialized_page()
        },
    ] {
        let receipt =
            crate::boot_resident_gateway::workspace_memory_tests::exchange_materialization(
                project(&resident),
                Mode::Materialized(backing),
            )
            .0
            .unwrap();
        let result = resident.bind_anonymous_backing(receipt);
        assert_eq!(
            result,
            if backing == materialized_page() {
                Ok(resolved)
            } else {
                Err(KernelStatus::StaleHandle)
            }
        );
        assert_eq!(snapshot(resident.pages[slot]), before);
    }
    assert_eq!(
        resident.reserve_anonymous_page(identity),
        Err(KernelStatus::AlreadyCompleted)
    );
}

#[test]
fn frozen_anonymous_exit_cancels_exact_pending_without_unbinding_and_replays() {
    let (_control, life, start, _resident, request, mut fault) =
        crate::memory_control::committed_fault_fixture();
    let mapping = life
        .committed_anonymous_layout(start, request)
        .unwrap()
        .mapping();
    let thread = ThreadKey::new(start.thread.slot, start.thread.generation).unwrap();

    let captured = fault.dispatch_fault(
        thread,
        mapping.base,
        mapping.base + 0x100,
        AccessKind::Read,
        FaultKind::NotPresent,
        false,
    );
    assert!(matches!(captured, DispatchDecision::Captured(_)));
    let space = start.address_space;
    assert_eq!(fault.address_space_pending(space), Ok(1));
    fault.freeze_address_space(space).unwrap();

    let pending_slot = fault.threads[thread.slot as usize];
    let actual_pending = fault.address_spaces[space.slot as usize].pending;
    fault.address_spaces[space.slot as usize].pending += 1;
    assert!(fault
        .preflight_exited_anonymous_view(start, mapping)
        .is_err());
    assert!(fault.threads[thread.slot as usize] == pending_slot);
    fault.address_spaces[space.slot as usize].pending = actual_pending;
    let FaultWaitSlot::Pending {
        generation,
        mut record,
    } = pending_slot
    else {
        unreachable!()
    };
    record.mapping_epoch = mapping.generation;
    fault.threads[thread.slot as usize] = FaultWaitSlot::Pending { generation, record };
    assert!(fault
        .preflight_exited_anonymous_view(start, mapping)
        .is_err());
    fault.threads[thread.slot as usize] = pending_slot;
    record.binding.origin.package_instance = PackageInstanceId::new(999).unwrap();
    fault.threads[thread.slot as usize] = FaultWaitSlot::Pending { generation, record };
    assert!(fault
        .preflight_exited_anonymous_view(start, mapping)
        .is_err());
    fault.threads[thread.slot as usize] = pending_slot;
    let view = fault
        .preflight_exited_anonymous_view(start, mapping)
        .unwrap();
    assert_ne!(view.epoch, mapping.generation);
    let next_epoch = fault.address_spaces[space.slot as usize].next_epoch;
    fault.commit_exited_anonymous_faults(start, mapping);
    assert_eq!(fault.address_space_pending(space), Ok(0));
    fault.commit_exited_anonymous_faults(start, mapping);
    assert_eq!(fault.address_space_pending(space), Ok(0));
    assert!(matches!(
        fault.threads[thread.slot as usize],
        FaultWaitSlot::Terminal {
            outcome: FaultReplyOutcome::Cancelled,
            ..
        }
    ));
    fault.release_exited_anonymous_view(start, mapping);
    assert_eq!(
        fault.address_spaces[space.slot as usize].next_epoch,
        next_epoch
    );
    assert_eq!(
        fault.address_space_fault_phase(space).unwrap(),
        AddressSpaceFaultPhase::Frozen
    );
}

#[test]
fn live_anonymous_range_preflight_blocks_only_matching_pending_pages() {
    let (_control, life, start, _resident, request, mut fault) =
        crate::memory_control::committed_fault_fixture();
    let mapping = life
        .committed_anonymous_layout(start, request)
        .unwrap()
        .mapping();
    let thread = ThreadKey::new(start.thread.slot, start.thread.generation).unwrap();

    // A pending fault in the second page does not block closing the first page, and the
    // effect-free preflight leaves the original FaultWait/pending budget untouched.
    assert!(matches!(
        fault.dispatch_fault(
            thread,
            mapping.base + vm::PAGE_SIZE,
            mapping.base + vm::PAGE_SIZE,
            AccessKind::Read,
            FaultKind::NotPresent,
            false,
        ),
        DispatchDecision::Captured(_)
    ));
    let pending_slot = fault.threads[thread.slot as usize];
    let pending_count = fault.address_spaces[start.address_space.slot as usize].pending;
    assert!(fault
        .preflight_live_anonymous_range(start, mapping, request.base_page, 1)
        .is_ok());
    assert!(fault.threads[thread.slot as usize] == pending_slot);
    assert_eq!(
        fault.address_spaces[start.address_space.slot as usize].pending,
        pending_count
    );
    assert_eq!(
        fault.preflight_live_anonymous_range(start, mapping, request.base_page + 1, 1),
        Err(KernelStatus::OperationDenied)
    );

    // Delivery is only a bit transition in the same original slot; a delivered fault still
    // blocks its exact range and cannot be made disappear by a decommit preflight.
    let route = match fault.address_spaces[start.address_space.slot as usize].pager_mode {
        Some(InitialPagerMode::ServicePager(route)) => route,
        _ => panic!("anonymous fixture must publish a service pager"),
    };
    let delivery = fault
        .preflight_next_fault_delivery(route.endpoint, route.pager, route.epoch)
        .unwrap();
    fault.commit_fault_delivery(delivery);
    assert_eq!(
        fault.preflight_live_anonymous_range(start, mapping, request.base_page + 1, 1),
        Err(KernelStatus::OperationDenied)
    );
}

#[test]
fn live_empty_virtual_release_marks_closing_and_replays_without_reopening() {
    let (_control, life, start, _resident, request, mut fault) =
        crate::memory_control::committed_fault_fixture();
    let mapping = life
        .committed_anonymous_layout(start, request)
        .unwrap()
        .mapping();
    let view = fault
        .preflight_live_anonymous_layout_release(start, mapping)
        .unwrap();
    assert_eq!(view.state, MappingViewState::Reserved);
    fault.commit_live_anonymous_layout_release(start, mapping);
    assert_eq!(
        fault
            .preflight_live_anonymous_layout_release(start, mapping)
            .unwrap()
            .state,
        MappingViewState::Closing
    );
    assert!(fault
        .preflight_anonymous_view_publication(
            start,
            mapping,
            match fault.address_spaces[start.address_space.slot as usize].pager_mode {
                Some(InitialPagerMode::ServicePager(binding)) => binding,
                _ => panic!("anonymous fixture must publish a service pager"),
            },
        )
        .is_err());
    fault.finish_live_anonymous_layout_release(start, mapping);
    assert!(fault.retained_anonymous_view(start, mapping).is_err());
}

#[test]
fn live_anonymous_range_preflight_rejects_corrupt_count_epoch_and_phase() {
    let (_control, life, start, _resident, request, mut fault) =
        crate::memory_control::committed_fault_fixture();
    let mapping = life
        .committed_anonymous_layout(start, request)
        .unwrap()
        .mapping();
    let thread = ThreadKey::new(start.thread.slot, start.thread.generation).unwrap();
    assert!(matches!(
        fault.dispatch_fault(
            thread,
            mapping.base,
            mapping.base,
            AccessKind::Read,
            FaultKind::NotPresent,
            false,
        ),
        DispatchDecision::Captured(_)
    ));

    let original = fault.threads[thread.slot as usize];
    let FaultWaitSlot::Pending {
        generation,
        mut record,
    } = original
    else {
        unreachable!()
    };
    record.mapping_epoch = record.mapping_epoch.wrapping_add(1).max(1);
    fault.threads[thread.slot as usize] = FaultWaitSlot::Pending { generation, record };
    assert_eq!(
        fault.preflight_live_anonymous_range(start, mapping, request.base_page, 1),
        Err(KernelStatus::StalePermit)
    );
    fault.threads[thread.slot as usize] = original;

    let space_index = start.address_space.slot as usize;
    fault.address_spaces[space_index].pending += 1;
    assert_eq!(
        fault.preflight_live_anonymous_range(start, mapping, request.base_page, 1),
        Err(KernelStatus::StalePermit)
    );
    fault.address_spaces[space_index].pending -= 1;

    let view_index = fault.address_spaces[start.address_space.slot as usize]
        .views
        .iter()
        .position(|entry| entry.is_some_and(|view| view.mapping == mapping.id))
        .unwrap();
    let original_view = fault.address_spaces[start.address_space.slot as usize].views[view_index];
    fault.address_spaces[start.address_space.slot as usize].views[view_index] =
        Some(KernelMappingView {
            state: MappingViewState::Prepared,
            ..original_view.unwrap()
        });
    assert_eq!(
        fault.preflight_live_anonymous_range(start, mapping, request.base_page, 1),
        Err(KernelStatus::OperationDenied)
    );
    fault.address_spaces[start.address_space.slot as usize].views[view_index] = original_view;

    fault.freeze_address_space(start.address_space).unwrap();
    assert_eq!(
        fault.preflight_live_anonymous_range(start, mapping, request.base_page, 1),
        Err(KernelStatus::OperationDenied)
    );
}

#[test]
fn live_anonymous_range_preflight_blocks_d130_and_rejects_bad_ranges() {
    let (_control, life, start, _resident, request, mut fault) =
        crate::memory_control::committed_fault_fixture();
    let mapping = life
        .committed_anonymous_layout(start, request)
        .unwrap()
        .mapping();
    assert_eq!(
        fault.preflight_live_anonymous_range(start, mapping, request.base_page, 0),
        Err(KernelStatus::InvalidDescriptor)
    );
    assert_eq!(
        fault.preflight_live_anonymous_range(start, mapping, request.base_page + 2, 1),
        Err(KernelStatus::OperationDenied)
    );

    let key = ResidentTeardownKey::new(
        start.process,
        ExitOperationId::new(91).unwrap(),
        start.lifecycle_epoch,
        start.address_space,
    )
    .unwrap();
    let digest = [0x55; 32];
    fault.commit_d130_owner_reservation(
        start.address_space,
        start.process,
        start.lifecycle_epoch,
        AddressSpaceFaultPhase::Published,
        key,
        digest,
    );
    assert_eq!(
        fault.preflight_live_anonymous_range(start, mapping, request.base_page, 1),
        Err(KernelStatus::WouldBlock)
    );
    let reservation = fault.finish_d130_reservation(key, digest, 1);
    fault.release_d130_fault_reservation(reservation);
}

#[test]
fn anonymous_reclaim_custody_rejects_old_reply_and_legacy_scrub() {
    let (control, life, start, mut resident, request) = committed_fixture();
    let project = |resident: &ResidentPageAuthority<8, 2>| {
        control
            .committed_anonymous_page(
                &life,
                resident,
                BootGenerationId::new(7).unwrap(),
                start,
                request.gva,
                |_| Ok(()),
            )
            .unwrap()
    };
    let first = project(&resident);
    let page = first.page();
    let identity = first.identity();
    let mapping = first.mapping();
    let receipt = crate::boot_resident_gateway::workspace_memory_tests::exchange_materialization(
        first,
        Mode::Materialized(materialized_page()),
    )
    .0
    .unwrap();
    resident.bind_anonymous_backing(receipt).unwrap();
    let legacy = ScrubbedResidentReceipt::from_hivebase(page, request.operation_id).unwrap();
    assert!(matches!(
        resident.prepare_recycle(page, &legacy),
        Err(KernelStatus::OperationDenied)
    ));
    let bulk_reply =
        crate::boot_resident_gateway::workspace_memory_tests::exchange_materialization(
            project(&resident),
            Mode::Materialized(materialized_page()),
        )
        .0
        .unwrap();
    let old_receipt =
        crate::boot_resident_gateway::workspace_memory_tests::exchange_materialization(
            project(&resident),
            Mode::Materialized(materialized_page()),
        )
        .0
        .unwrap();
    let slot = page.slot_for_authority() as usize;
    if let ResidentPageSlot::Live {
        private_owner,
        attachments,
        ..
    } = &mut resident.pages[slot]
    {
        *private_owner = Some(start.address_space);
        attachments[0] = Some(ResidentAttachment {
            address_space: start.address_space,
            mapping: mapping.id,
            mapping_epoch: mapping.generation,
            gva: request.gva,
            charge_owner: mapping.charge_owner,
        });
    }
    let key = ResidentTeardownKey::new(
        start.process,
        ExitOperationId::new(80).unwrap(),
        start.lifecycle_epoch,
        start.address_space,
    )
    .unwrap();
    let (prepared, _) = resident.prepare_address_space_detach(page, key).unwrap();
    let fact = resident.commit_address_space_detach(prepared).unwrap();
    assert_eq!(
        resident.anonymous_page_owner(
            identity.boot_generation,
            identity.object,
            identity.page_index,
        ),
        Ok(Some((identity, page)))
    );
    let bad_detached_page = vm::ResidentPageId::new(
        page.slot_for_authority() as u32 + 1,
        page.generation_for_authority(),
    )
    .unwrap();
    resident.pages[slot] = ResidentPageSlot::Detached {
        fact: ResidentDetachFact {
            page: bad_detached_page,
            ..fact
        },
    };
    assert_eq!(
        resident.anonymous_page_owner(
            identity.boot_generation,
            identity.object,
            identity.page_index,
        ),
        Err(KernelStatus::OperationDenied)
    );
    resident.pages[slot] = ResidentPageSlot::Detached { fact };
    assert_eq!(
        resident.bind_anonymous_backing(old_receipt),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(
        resident.reserve_anonymous_page(identity),
        Err(KernelStatus::AlreadyCompleted)
    );
    assert_eq!(
        resident.anonymous_materialization_page(identity),
        Err(KernelStatus::WouldBlock)
    );
    assert!(matches!(
        resident.prepare_detached_recycle(key, page, &legacy),
        Err(KernelStatus::OperationDenied)
    ));
    assert!(
        matches!(resident.pages[slot], ResidentPageSlot::Detached { fact: current } if current == fact)
    );
    // Inject the other terminal custody shape; no bulk/PTE publication is claimed here.
    let attachment = fact.attachments_before_detach[0].unwrap();
    let revoked = ResidentBulkRevokedFact {
        buffer: ObjectRef::new(HandleType::Buffer, 0, 1).unwrap(),
        invocation: ObjectRef::new(HandleType::Invocation, 0, 1).unwrap(),
        operation_sequence: 1,
        reservation: request.reservation,
        canonical_page_index: 0,
        resident_set_digest: [3; 32],
        page,
        resolved: fact.resolved,
        backing_operation: fact.backing_operation,
        hivebase_workspace: fact.hivebase_workspace,
        origin: fact.origin,
        claims: fact.claims,
        owner_attachment: attachment,
        provider_attachment: attachment,
        mode: PageShareMode::WriteTransferred,
    };
    resident.pages[slot] = ResidentPageSlot::BulkRevoked { fact: revoked, anonymous_release: false };
    assert_eq!(
        resident.anonymous_page_owner(
            identity.boot_generation,
            identity.object,
            identity.page_index,
        ),
        Ok(Some((identity, page)))
    );
    resident.pages[slot] = ResidentPageSlot::BulkRevoked {
        anonymous_release: false,
        fact: ResidentBulkRevokedFact {
            page: bad_detached_page,
            ..revoked
        },
    };
    assert_eq!(
        resident.anonymous_page_owner(
            identity.boot_generation,
            identity.object,
            identity.page_index,
        ),
        Err(KernelStatus::OperationDenied)
    );
    resident.pages[slot] = ResidentPageSlot::BulkRevoked { fact: revoked, anonymous_release: false };
    assert_eq!(
        resident.bind_anonymous_backing(bulk_reply),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(
        resident.reserve_anonymous_page(identity),
        Err(KernelStatus::AlreadyCompleted)
    );
    assert_eq!(
        resident.anonymous_materialization_page(identity),
        Err(KernelStatus::WouldBlock)
    );
    assert!(
        matches!(resident.pages[slot], ResidentPageSlot::BulkRevoked { fact: current, .. } if current == revoked)
    );
}


#[test]
fn anonymous_hash_collisions_keep_owners_across_deleted_slots_and_reuse() {
    let mut resident = ResidentPageAuthority::<17, 1>::new(ResidentCapabilityKey::for_test());
    let first = AnonymousResidentPageIdentity {
        boot_generation: BootGenerationId::new(7).unwrap(),
        operation_id: 8,
        object: MemoryObjectId::new(70, 8).unwrap(),
        page_index: 0,
    };
    let bucket = ResidentPageAuthority::<17, 1>::anonymous_page_bucket(
        first.boot_generation, first.object, first.page_index,
    );
    let colliding = (1..1000).find(|&index| {
        ResidentPageAuthority::<17, 1>::anonymous_page_bucket(
            first.boot_generation, first.object, index,
        ) == bucket
    }).unwrap();
    let second = AnonymousResidentPageIdentity { page_index: colliding, ..first };
    let first_page = resident.reserve_anonymous_page(first).unwrap();
    let second_page = resident.reserve_anonymous_page(second).unwrap();
    assert_ne!(first_page, second_page);
    assert_eq!(resident.anonymous_probe_span, 2);
    resident.release_reserved_anonymous_page(first, first_page);
    assert_eq!(resident.anonymous_reserved_page(second), Ok(second_page));
    assert_eq!(resident.anonymous_page(second), Ok(second_page));
    assert_eq!(resident.anonymous_page_owner(second.boot_generation, second.object,
        second.page_index), Ok(Some((second, second_page))));
    assert_eq!(resident.reserve_anonymous_page(second), Err(KernelStatus::AlreadyCompleted));
    let foreign = AnonymousResidentPageIdentity { operation_id: second.operation_id + 1, ..second };
    assert_eq!(resident.reserve_anonymous_page(foreign), Err(KernelStatus::OperationDenied));
    let reused = resident.reserve_anonymous_page(first).unwrap();
    assert_eq!(reused.slot_for_authority(), first_page.slot_for_authority());
    assert_ne!(reused.generation_for_authority(), first_page.generation_for_authority());
    assert_eq!(resident.anonymous_reserved_page(second), Ok(second_page));
    let mut empty = ResidentPageAuthority::<0, 1>::new(ResidentCapabilityKey::for_test());
    assert_eq!(empty.reserve_anonymous_page(first), Err(KernelStatus::ResourceExhausted));
}


#[test]
fn boot_occupancy_does_not_turn_anonymous_lookup_into_a_long_prefix_scan() {
    let mut resident = ResidentPageAuthority::<257, 1>::new(ResidentCapabilityKey::for_test());
    let generation = BootGenerationId::new(7).unwrap();
    for index in 0..128 {
        let page = resident.reserve_boot_page(BootResidentPageIdentity::new(generation, 1, 0, 0, index)
            .unwrap()).unwrap();
        assert_eq!(page.page().slot_for_authority(), index);
    }
    for page_index in 0..32 {
        let identity = AnonymousResidentPageIdentity {
            boot_generation: generation, operation_id: 8,
            object: MemoryObjectId::new(70, 8).unwrap(), page_index,
        };
        let page = resident.reserve_anonymous_page(identity).unwrap();
        assert_eq!(resident.anonymous_page_owner(generation, identity.object, page_index),
            Ok(Some((identity, page))));
    }
    // This fixed mixed boot/anonymous workload must not regress to scanning a dense boot
    // prefix. The bound checks this fixture's probe work, not production admission capacity.
    assert!(resident.anonymous_probe_span < 64, "span {}", resident.anonymous_probe_span);
}

#[test]
fn anonymous_probe_reaches_every_slot_in_prime_and_composite_arenas() {
    fn check<const PAGES: usize>() {
        let mut seen = [false; PAGES];
        for distance in 0..PAGES {
            let slot = ResidentPageAuthority::<PAGES, 1>::anonymous_page_slot(0, distance);
            assert!(!seen[slot], "repeated slot {slot} in capacity {PAGES}");
            seen[slot] = true;
        }
        assert!(seen.iter().all(|visited| *visited));
    }
    check::<0>();
    check::<1>();
    check::<15>();
    check::<256>();
    check::<257>();
    check::<20480>();
}
