use super::*;
use crate::boot_resident_gateway::workspace_memory_tests::{
    exchange_cache_materialization, exchange_cache_operation, exchange_cache_write, Mode,
};
use shared::workspace_memory_gateway::{
    MappingIdentity, MemoryObjectIdentity, PageRange, WorkspaceResidentPage,
    WORKSPACE_MEMORY_RESIDENT_BASE,
};

#[test]
fn cache_copy_intent_survives_unknown_and_rejects_body_change_and_delayed_generation() {
    let mut arena = pages::<2>();
    let request = request();
    arena.reserve_cache_pages(request).unwrap();
    let backing = WorkspaceResidentPage {
        guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE,
        lease_epoch: 41,
    };
    let materialized = exchange_cache_materialization(
        arena.reserved_cache_page(request, 0).unwrap(),
        Mode::Materialized(backing),
    )
    .unwrap();
    arena.bind_cache_backing(materialized).unwrap();
    let body = [0x7a];
    let write = arena.prepare_cache_write_page(request, 0, &body).unwrap();
    assert!(matches!(
        exchange_cache_write(write, &body, Mode::Uncertain),
        Err(crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Uncertain)
    ));
    assert!(matches!(
        arena.prepare_cache_write_page(request, 0, &[0x7b]),
        Err(KernelStatus::OperationDenied)
    ));
    assert!(matches!(
        arena.prepare_cache_write_page(request, 0, &[0x7a, 0]),
        Err(KernelStatus::OperationDenied)
    ));
    let write = arena.prepare_cache_write_page(request, 0, &body).unwrap();
    let receipt = exchange_cache_write(write, &body, Mode::Committed).unwrap();
    arena.consume_cache_write(receipt).unwrap();
    let delayed = exchange_cache_write(
        arena.prepare_cache_write_page(request, 0, &body).unwrap(),
        &body,
        Mode::Committed,
    )
    .unwrap();
    let release = exchange_cache_operation(
        arena.reserved_cache_operation(request).unwrap(),
        WorkspaceMemoryAction::Release,
        Mode::Released,
    )
    .unwrap();
    arena.consume_cache_closure(release).unwrap();
    let ack = exchange_cache_operation(
        arena.reserved_cache_operation(request).unwrap(),
        WorkspaceMemoryAction::Acknowledge,
        Mode::Acknowledged,
    )
    .unwrap();
    arena.consume_cache_closure(ack).unwrap();
    arena.reserve_cache_pages(request).unwrap();
    let reused = exchange_cache_materialization(
        arena.reserved_cache_page(request, 0).unwrap(),
        Mode::Materialized(backing),
    )
    .unwrap();
    arena.bind_cache_backing(reused).unwrap();
    assert_eq!(
        arena.consume_cache_write(delayed),
        Err(KernelStatus::StaleHandle)
    );
    assert!(matches!(
        arena.pages[arena.cache_page(request, 0).unwrap().slot_for_authority() as usize],
        ResidentPageSlot::CacheBacked {
            content: CachePageContent::Empty,
            ..
        }
    ));
}

fn request() -> MemoryOperationRequest {
    MemoryOperationRequest {
        operation_id: 7,
        machine_policy_epoch: 11,
        boot_generation: 3,
        logical_workspace_id: 17,
        logical_workspace_generation: 19,
        workspace: WorkspaceResourceIdentity::new(23, 29).unwrap(),
        object: MemoryObjectIdentity {
            slot: 31,
            generation: 37,
        },
        mapping: MappingIdentity { id: 41, epoch: 43 },
        range: PageRange {
            base_page: 0,
            page_count: 2,
        },
        method: MemoryMethod::CacheResident { execute: true },
    }
}

fn pages<const P: usize>() -> ResidentPageAuthority<P, 1> {
    ResidentPageAuthority::new(ResidentCapabilityKey::for_test())
}

#[test]
fn cache_and_anonymous_probes_share_capacity_without_scanning_boot_prefix() {
    let mut arena = pages::<257>();
    let generation = BootGenerationId::new(3).unwrap();
    for index in 0..128 {
        let page = arena.reserve_boot_page(
            BootResidentPageIdentity::new(generation, 1, 0, 0, index).unwrap(),
        ).unwrap();
        assert_eq!(page.page().slot_for_authority(), index);
    }
    let anonymous = AnonymousResidentPageIdentity {
        boot_generation: generation, operation_id: 9,
        object: MemoryObjectId::new(77, 1).unwrap(), page_index: 0,
    };
    let anonymous_page = arena.reserve_anonymous_page(anonymous).unwrap();
    let request = MemoryOperationRequest {
        range: PageRange { base_page: 0, page_count: 32 }, ..request()
    };
    arena.reserve_cache_pages(request).unwrap();
    let cache_pages: [_; 32] = core::array::from_fn(|index| {
        arena.cache_page(request, index as u64).unwrap()
    });
    arena.release_reserved_anonymous_page(anonymous, anonymous_page);
    for (index, page) in cache_pages.iter().enumerate() {
        assert_eq!(arena.cache_page(request, index as u64), Ok(*page));
    }
    arena.cancel_absent_cache_reservation(request).unwrap();
    let reused = arena.reserve_anonymous_page(anonymous).unwrap();
    assert_eq!(arena.anonymous_page(anonymous), Ok(reused));
    assert!(arena.runtime_probe_span < 64, "span {}", arena.runtime_probe_span);
}

fn materialize<const P: usize>(
    pages: &mut ResidentPageAuthority<P, 1>,
    request: MemoryOperationRequest,
    index: u64,
    gpa: u64,
    epoch: u64,
    sealed: bool,
) -> Result<vm::ResolvedResidentPage, KernelStatus> {
    let backing = WorkspaceResidentPage {
        guest_physical_address: gpa,
        lease_epoch: epoch,
    };
    let mode = if sealed {
        Mode::SealedMaterialized(backing)
    } else {
        Mode::Materialized(backing)
    };
    let reserved = pages.reserved_cache_page(request, index)?;
    let receipt = exchange_cache_materialization(reserved, mode)
        .unwrap_or_else(|_| panic!("authenticated page"));
    pages.bind_cache_backing(receipt)
}

fn operation<const P: usize>(
    pages: &ResidentPageAuthority<P, 1>,
    request: MemoryOperationRequest,
    action: WorkspaceMemoryAction,
    mode: Mode,
) -> CacheResidentOperationReceipt {
    let reserved = pages
        .reserved_cache_operation(request)
        .unwrap_or_else(|_| panic!("original cache operation reservation"));
    exchange_cache_operation(reserved, action, mode)
        .unwrap_or_else(|_| panic!("authenticated operation"))
}

#[test]
fn cache_reservation_is_whole_object_atomic_and_exact_replay() {
    let request = request();
    let mut insufficient = pages::<1>();
    assert_eq!(
        insufficient.reserve_cache_pages(request),
        Err(KernelStatus::ResourceExhausted)
    );
    assert!(matches!(
        insufficient.pages[0],
        ResidentPageSlot::Vacant { next_generation: 1 }
    ));

    let mut pages = pages::<2>();
    pages.reserve_cache_pages(request).unwrap();
    let first = pages.cache_page(request, 0).unwrap();
    pages.reserve_cache_pages(request).unwrap();
    assert_eq!(pages.cache_page(request, 0), Ok(first));
    for changed in [
        MemoryOperationRequest {
            method: MemoryMethod::CacheResident { execute: false },
            ..request
        },
        MemoryOperationRequest {
            operation_id: 8,
            ..request
        },
        MemoryOperationRequest {
            object: MemoryObjectIdentity {
                slot: 32,
                ..request.object
            },
            ..request
        },
    ] {
        assert_eq!(
            pages.reserve_cache_pages(changed),
            Err(KernelStatus::OperationDenied)
        );
    }
    assert_eq!(pages.cache_page(request, 0), Ok(first));
}

#[test]
fn cache_backing_requires_exact_reservation_and_preserves_lease_and_sealed_state() {
    let request = request();
    let unreserved = pages::<2>();
    let unreserved_page = unreserved.reserved_cache_page(request, 0);
    assert!(unreserved_page.is_err());

    let mut pages = pages::<2>();
    pages.reserve_cache_pages(request).unwrap();
    let resolved = materialize(
        &mut pages,
        request,
        0,
        WORKSPACE_MEMORY_RESIDENT_BASE,
        41,
        false,
    )
    .unwrap();
    assert_eq!(
        materialize(
            &mut pages,
            request,
            0,
            WORKSPACE_MEMORY_RESIDENT_BASE,
            41,
            true
        ),
        Ok(resolved)
    );
    let sealed = pages.cache_backing(request, 0).unwrap();
    assert_eq!(sealed, (resolved, 41, MemoryOperationState::Sealed));
    for (gpa, epoch, sealed_reply) in [
        (WORKSPACE_MEMORY_RESIDENT_BASE, 41, false),
        (WORKSPACE_MEMORY_RESIDENT_BASE, 42, true),
        (WORKSPACE_MEMORY_RESIDENT_BASE + 4096, 41, true),
    ] {
        assert_eq!(
            materialize(&mut pages, request, 0, gpa, epoch, sealed_reply),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(pages.cache_backing(request, 0), Ok(sealed));
    }
    assert!(pages.authorize_install(resolved.resident_id()).is_err());
    let scrubbed =
        ScrubbedResidentReceipt::from_hivebase(resolved.resident_id(), request.operation_id)
            .unwrap();
    assert!(pages
        .prepare_recycle(resolved.resident_id(), &scrubbed)
        .is_err());
}

#[test]
fn cache_materialization_rejects_wrong_gateway_page_facts_and_keeps_reservations() {
    let request = request();
    let mut pages = pages::<3>();
    pages.reserve_cache_pages(request).unwrap();
    let first = materialize(
        &mut pages,
        request,
        0,
        WORKSPACE_MEMORY_RESIDENT_BASE,
        41,
        false,
    )
    .unwrap();
    let second_page = pages.cache_page(request, 1).unwrap();
    for mode in [Mode::DriftPageIndex, Mode::DriftOperation, Mode::ZeroLeaseEpoch] {
        let reserved = pages.reserved_cache_page(request, 1).unwrap();
        assert!(exchange_cache_materialization(reserved, mode).is_err());
        assert_eq!(
            pages.cache_backing(request, 0),
            Ok((first, 41, MemoryOperationState::Committed))
        );
        assert_eq!(pages.cache_page(request, 1), Ok(second_page));
        assert_eq!(pages.cache_backing(request, 1), Err(KernelStatus::WouldBlock));
    }
}

#[test]
fn cache_seal_checks_all_local_pages_before_publishing_permissions() {
    let request = request();
    let mut pages = pages::<2>();
    pages.reserve_cache_pages(request).unwrap();
    materialize(
        &mut pages,
        request,
        0,
        WORKSPACE_MEMORY_RESIDENT_BASE,
        41,
        false,
    )
    .unwrap();
    let early_seal = operation(&pages, request, WorkspaceMemoryAction::Seal, Mode::Sealed);
    assert_eq!(
        pages.consume_cache_seal(early_seal),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(
        pages.cache_backing(request, 0).unwrap().2,
        MemoryOperationState::Committed
    );
    materialize(
        &mut pages,
        request,
        1,
        WORKSPACE_MEMORY_RESIDENT_BASE + 4096,
        41,
        false,
    )
    .unwrap();
    let seal = operation(&pages, request, WorkspaceMemoryAction::Seal, Mode::Sealed);
    pages.consume_cache_seal(seal).unwrap();
    let seal_replay = operation(&pages, request, WorkspaceMemoryAction::Seal, Mode::Sealed);
    pages.consume_cache_seal(seal_replay).unwrap();
    for index in 0..2 {
        assert_eq!(
            pages.cache_backing(request, index).unwrap().2,
            MemoryOperationState::Sealed
        );
    }
    let wrong_closure = operation(&pages, request, WorkspaceMemoryAction::Seal, Mode::Sealed);
    assert_eq!(
        pages.consume_cache_closure(wrong_closure),
        Err(KernelStatus::OperationDenied)
    );
}

#[test]
fn cache_unknown_wrong_owner_and_release_keep_capacity_until_ack() {
    let request = request();
    let mut pages = pages::<2>();
    pages.reserve_cache_pages(request).unwrap();
    let id = pages.cache_page(request, 0).unwrap();
    let reserved = pages.reserved_cache_page(request, 0).unwrap();
    assert!(exchange_cache_materialization(reserved, Mode::Uncertain).is_err());
    assert_eq!(pages.cache_page(request, 0), Ok(id));
    materialize(
        &mut pages,
        request,
        0,
        WORKSPACE_MEMORY_RESIDENT_BASE,
        41,
        false,
    )
    .unwrap();
    let held = pages.cache_backing(request, 0).unwrap();
    let wrong_abort = operation(&pages, request, WorkspaceMemoryAction::Abort, Mode::Aborted);
    assert_eq!(
        pages.consume_cache_closure(wrong_abort),
        Err(KernelStatus::OperationDenied)
    );

    let wrong = MemoryOperationRequest {
        method: MemoryMethod::CacheResident { execute: false },
        ..request
    };
    let mut wrong_owner = self::pages::<2>();
    wrong_owner.reserve_cache_pages(wrong).unwrap();
    let wrong_release = operation(
        &wrong_owner,
        wrong,
        WorkspaceMemoryAction::Release,
        Mode::Released,
    );
    assert_eq!(
        pages.consume_cache_closure(wrong_release),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(pages.cache_backing(request, 0), Ok(held));

    let stale_materialization = exchange_cache_materialization(
        pages.reserved_cache_page(request, 1).unwrap(),
        Mode::Materialized(WorkspaceResidentPage {
            guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE + 4096,
            lease_epoch: 41,
        }),
    )
    .unwrap();
    let stale_release = operation(
        &pages,
        request,
        WorkspaceMemoryAction::Release,
        Mode::Released,
    );
    let stale_seal = operation(&pages, request, WorkspaceMemoryAction::Seal, Mode::Sealed);
    let stale_materialization_after_ack = exchange_cache_materialization(
        pages.reserved_cache_page(request, 1).unwrap(),
        Mode::Materialized(WorkspaceResidentPage {
            guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE + 4096,
            lease_epoch: 41,
        }),
    )
    .unwrap();
    let stale_release_after_ack = operation(
        &pages,
        request,
        WorkspaceMemoryAction::Release,
        Mode::Released,
    );
    let stale_seal_after_ack =
        operation(&pages, request, WorkspaceMemoryAction::Seal, Mode::Sealed);
    assert_eq!(pages.consume_cache_closure(stale_release), Ok(1));
    assert!(matches!(
        pages.pages[0],
        ResidentPageSlot::CacheClosed { .. }
    ));
    assert!(matches!(
        pages.pages[1],
        ResidentPageSlot::CacheClosed { .. }
    ));
    assert_eq!(
        pages.reserve_cache_pages(request),
        Err(KernelStatus::AlreadyCompleted)
    );
    assert_eq!(
        pages.bind_cache_backing(stale_materialization),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(
        pages.consume_cache_seal(stale_seal),
        Err(KernelStatus::AlreadyCompleted)
    );
    let duplicate_release = operation(
        &pages,
        request,
        WorkspaceMemoryAction::Release,
        Mode::Released,
    );
    assert_eq!(
        pages.consume_cache_closure(duplicate_release),
        Err(KernelStatus::AlreadyCompleted)
    );

    let acknowledgement = operation(
        &pages,
        request,
        WorkspaceMemoryAction::Acknowledge,
        Mode::Acknowledged,
    );
    pages.consume_cache_closure(acknowledgement).unwrap();
    pages.reserve_cache_pages(request).unwrap();
    let new_id = pages.cache_page(request, 0).unwrap();
    assert_ne!(new_id, id);
    let new_materialization = exchange_cache_materialization(
        pages.reserved_cache_page(request, 0).unwrap(),
        Mode::Materialized(WorkspaceResidentPage {
            guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE,
            lease_epoch: 42,
        }),
    )
    .unwrap();
    assert_eq!(
        pages
            .bind_cache_backing(new_materialization)
            .unwrap()
            .resident_id(),
        new_id
    );
    assert_eq!(
        pages.bind_cache_backing(stale_materialization_after_ack),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(
        pages.consume_cache_closure(stale_release_after_ack),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(
        pages.consume_cache_seal(stale_seal_after_ack),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(pages.cache_page(request, 0), Ok(new_id));
}

#[test]
fn prepared_cache_abort_closes_then_acknowledgement_advances_generation() {
    let request = request();
    let mut pages = pages::<2>();
    pages.reserve_cache_pages(request).unwrap();
    let abort = operation(&pages, request, WorkspaceMemoryAction::Abort, Mode::Aborted);
    assert_eq!(pages.consume_cache_closure(abort), Ok(0));
    assert!(pages
        .pages
        .iter()
        .all(|slot| matches!(slot, ResidentPageSlot::CacheClosed { .. })));
    assert_eq!(
        pages.reserve_cache_pages(request),
        Err(KernelStatus::AlreadyCompleted)
    );
    let acknowledgement = operation(
        &pages,
        request,
        WorkspaceMemoryAction::Acknowledge,
        Mode::Acknowledged,
    );
    pages.consume_cache_closure(acknowledgement).unwrap();
    assert!(pages
        .pages
        .iter()
        .all(|slot| matches!(slot, ResidentPageSlot::Vacant { next_generation: 2 })));
}
