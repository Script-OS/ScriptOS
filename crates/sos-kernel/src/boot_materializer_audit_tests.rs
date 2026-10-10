//! Original producer/staging rollback with an authenticated, synthetic M1-local Host source.
//! The fixture is not a production SYSTEM9 source or a Guest execution receipt.

extern crate std;

use super::*;
use crate::{
    boot_generation::{
        prepare_boot_generation_materialization,
        tests::{
            advance_four_root_fixture_to_launch_drafts, bind_test_inventory, boxed_materializer,
            heap_four_root_lifecycle, heap_memory_control, FixtureBootResidentGateway,
        },
        verify_authenticated_boot_bundle, verify_boot_root_plans,
    },
    endpoint::EndpointArena,
    fault::{FaultDispatchAuthority, ResidentCapabilityKey, ResidentPageAuthority},
    invocation::InvocationAuthority,
    lifecycle::{BootStartPublicationEffects, NoopPublication},
    objects::ObjectAuthority,
    wait::WaitCore,
};
use core::mem::ManuallyDrop;
use std::{boxed::Box, format, string::String, vec::Vec};

type Lifecycle = StartCommitAuthority<4, 4, 4, 8, 4, 4, NoopPublication<4, 8>, 68>;
type Materializer = BootRootMaterializer<13, 356, 32>;
type Pages = ResidentPageAuthority<388, 1>;
type Fault = FaultDispatchAuthority<4, 4, MAX_LAYOUT_MAPPINGS>;

struct World<const ENDPOINTS: usize> {
    // Negative tests deliberately retain their rejected journal: they cannot claim page/D90
    // reclamation of an externally revoked observation or a started root. Positive tests call
    // the original published-page rollback and explicitly drop these retired owners.
    materializer: ManuallyDrop<Box<Materializer>>,
    resident: ManuallyDrop<Box<Pages>>,
    lifecycle: Box<Lifecycle>,
    ledger: BootGenerationLedger,
    gateway: FixtureBootResidentGateway,
    fault: Fault,
    endpoints: EndpointArena<ENDPOINTS, 4>,
    waits: WaitCore<4, 4, 0>,
    permits: PublicationPermitArena<0>,
    handoff: BootMemoryHandoffAuthority,
    memory_control: Box<MemoryControlAuthority>,
    facets: BootMachineFacetAuthority,
    devices: DeviceAuthority<0, 0>,
    invocations: InvocationArena<4>,
    producer_result: Result<(), BootMaterializerError>,
}

impl<const E: usize> World<E> {
    fn new(staged: bool) -> Self {
        let (bytes, policy, receipt, lease) =
            crate::formal_bootstrap::local_compiler_tests::audit_peer_rollback_fixture();
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &policy).unwrap();
        let source = prepare_boot_generation_materialization(semantic, lease).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        assert_eq!(transaction.blueprint().requirements.memory_objects, 13);
        assert_eq!(transaction.blueprint().requirements.mapping_records, 13);
        assert_eq!(transaction.blueprint().requirements.resident_pages(), 356);
        assert_eq!(transaction.blueprint().requirements.endpoint_objects, 1);
        let mut materializer =
            ManuallyDrop::new(boxed_materializer::<13, 356, 32>(&transaction).unwrap());
        let mut lifecycle = heap_four_root_lifecycle();
        let mut resident =
            ManuallyDrop::new(Box::new(Pages::new(ResidentCapabilityKey::for_test())));
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = Fault::armed_for_test();
        advance_four_root_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut gateway,
        );
        let mut endpoints = EndpointArena::<E, 4>::new();
        let mut waits = WaitCore::<4, 4, 0>::new();
        let mut permits = PublicationPermitArena::<0>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut facets = BootMachineFacetAuthority::new();
        let mut devices = DeviceAuthority::<0, 0>::new();
        let mut invocations = InvocationArena::<4>::new();
        let mut endpoint_authority = EndpointAuthority::new(&mut endpoints, &mut waits);
        let producer_result = materializer.prepare_initial_handle_producers(
            &mut transaction,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut permits,
            &mut handoff,
            &mut memory_control,
            &mut facets,
            &mut devices,
            &mut invocations,
        );
        if staged {
            assert_eq!(producer_result, Ok(()));
            materializer
                .stage_prepared_initial_handles(
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut permits,
                    &mut handoff,
                    &mut memory_control,
                    &mut facets,
                    &mut devices,
                    &mut invocations,
                )
                .unwrap();
            materializer
                .commit_resident_receipts(&mut transaction)
                .unwrap();
        }
        drop(transaction);
        Self {
            materializer,
            resident,
            lifecycle,
            ledger,
            gateway,
            fault,
            endpoints,
            waits,
            permits,
            handoff,
            memory_control,
            facets,
            devices,
            invocations,
            producer_result,
        }
    }

    fn abort(&mut self) -> Result<(), BootMaterializerError> {
        let mut endpoints = EndpointAuthority::new(&mut self.endpoints, &mut self.waits);
        self.materializer.abort_initial_handle_staging(
            &mut self.lifecycle,
            &mut endpoints,
            &mut self.permits,
            &mut self.handoff,
            &mut self.memory_control,
            &mut self.facets,
            &mut self.devices,
            &mut self.invocations,
        )
    }

    fn whole_cleanup_preflight(&mut self) -> Result<(), BootMaterializerError> {
        let mut endpoints = EndpointAuthority::new(&mut self.endpoints, &mut self.waits);
        self.materializer.preflight_complete_initial_handle_cleanup(
            &mut endpoints,
            &mut self.handoff,
            &mut self.memory_control,
            &mut self.facets,
            &mut self.devices,
            &self.invocations,
            true,
        )
    }

    fn audit(&self) -> ObjectRef {
        self.materializer
            .initial_handle_object(C3_AUDIT_ROOT_INDEX as usize, 0)
            .unwrap()
    }

    fn remint_audit(&mut self) -> ObjectRef {
        let draft = self
            .materializer
            .root_launch_draft(C3_AUDIT_ROOT_INDEX as usize)
            .unwrap();
        self.invocations
            .mint_audit_stream(
                self.materializer.generation,
                C3_AUDIT_ROOT_INDEX,
                draft.role(),
                draft.process(),
                draft.lifecycle_epoch(),
                draft.address_space(),
                AUDIT_SPOOL_RECORD_CAPACITY,
            )
            .unwrap()
    }

    // Snapshot initialized observation fields only. Linear tokens are observed, never copied;
    // raw owner bytes/padding/entropy are never read. These projections cover every journal
    // field/table/typed producer that the initial-handle abort can mutate.
    fn snapshot(&mut self) -> String {
        let m = &self.materializer;
        let journal = format!(
            "{:?} {:?} {:?} {:?} {:?} {:?} {:?}",
            m.phase,
            m.initial_handle_objects,
            m.root_initial_handle_deadlines,
            m.root_initial_handle_snapshots,
            m.prepared_initial_handle_count,
            m.initial_handles
                .iter()
                .map(|token| token.as_ref().map(|t| t.object()))
                .collect::<Vec<_>>(),
            (m.endpoint_count, m.endpoint_journal)
        );
        let counters = format!(
            "{:?} {:?} {:?}",
            (
                m.owned_address_space_count,
                m.reserved_launch_count,
                m.drafted_launch_count,
                m.reserved_mapping_count,
                m.reserved_page_count,
                m.initial_view_token_count
            ),
            (
                m.object_count,
                m.next_root_index,
                m.next_mapping_id,
                m.next_security_scope_id,
                m.next_package_instance_id,
                m.bulk_window_count,
                m.next_capacity_root_index,
                m.next_backing_page,
                m.next_content_page
            ),
            (
                m.rollback_released_objects,
                m.rollback_released_mappings,
                m.rollback_released_pages,
                m.rollback_released_root_launches,
                m.rollback_released_address_spaces
            )
        );
        let roots = (0..4)
            .map(|index| {
                let draft = m.root_launch_draft(index).unwrap();
                let table = self
                    .lifecycle
                    .process_handle_table(draft.process())
                    .unwrap();
                format!(
                    "{:?} {:?} {:?} {:?} {:?} {:?}",
                    (
                        table.snapshot_id(),
                        table.pending(),
                        table.occupied(),
                        table.is_quiescent()
                    ),
                    self.lifecycle.process_lifecycle(draft.process()),
                    self.lifecycle.thread_lifecycle(draft.thread()),
                    self.lifecycle.address_space_phase(
                        ObjectRef::new(
                            HandleType::AddressSpace,
                            draft.address_space().slot,
                            draft.address_space().generation
                        )
                        .unwrap()
                    ),
                    self.lifecycle.authority_usage(draft.authority()),
                    self.lifecycle.boot_root_initial_handle_snapshot(draft)
                )
            })
            .collect::<Vec<_>>();
        let mut endpoints = EndpointAuthority::new(&mut self.endpoints, &mut self.waits);
        let router = BootObjectRouter::new_with_audit(
            &mut endpoints,
            &mut self.handoff,
            &mut self.memory_control,
            &mut self.facets,
            Some(&mut self.devices),
            &mut self.invocations,
        );
        let objects = m
            .initial_handle_objects
            .iter()
            .flatten()
            .map(|object| {
                if matches!(object.kind, HandleType::Process | HandleType::StartPermit) {
                    format!("{:?}", object)
                } else {
                    format!("{:?} {:?}", object, router.current_revocation(*object))
                }
            })
            .collect::<Vec<_>>();
        drop(router);
        let return_checks = m
            .initial_handle_objects
            .iter()
            .flatten()
            .map(|object| match object.kind {
                HandleType::BootMemoryHandoff => self.handoff.preflight_unpublished_return(*object),
                HandleType::MemoryControl => {
                    self.memory_control.preflight_unpublished_return(*object)
                }
                HandleType::Clock | HandleType::HiveBaseGateway => {
                    self.facets.preflight_unpublished_return(*object)
                }
                HandleType::AuditStream => {
                    self.invocations.preflight_audit_unpublished_return(*object)
                }
                _ => Ok(()),
            })
            .collect::<Vec<_>>();
        let peer = m.initial_handle_object(3, 0).unwrap();
        let peer_return = m.preflight_initial_endpoint_return(&endpoints, 3, 0, peer, None);
        let permit_checks = m.preflight_endpoint_permit_abort(&self.permits);
        format!(
            "{journal} {counters} {roots:?} {objects:?} {return_checks:?} {peer_return:?} \
            {permit_checks:?} {:?} {:?} {:?} {:?}",
            self.handoff.phase(),
            self.memory_control.phase(),
            self.ledger.phase(),
            self.ledger.health()
        )
    }

    fn retire(mut self) {
        let mut endpoints = EndpointAuthority::new(&mut self.endpoints, &mut self.waits);
        let receipt = self
            .materializer
            .rollback_published_pages(
                Some(&mut self.ledger),
                &mut self.lifecycle,
                &mut self.fault,
                &mut self.gateway,
                &mut ObjectAuthority::<0, 0>::new(),
                endpoints.wait_core_mut(),
                &mut self.resident,
            )
            .unwrap()
            .retired_receipt()
            .unwrap();
        assert_eq!(receipt.released_objects(), 13);
        assert_eq!(receipt.released_pages(), 356);
        assert_eq!(self.ledger.phase(), BootGenerationPhase::InventoryBound);
        // SAFETY: original rollback has retired the materializer and returned all page tokens.
        unsafe {
            ManuallyDrop::drop(&mut self.materializer);
            ManuallyDrop::drop(&mut self.resident);
        }
    }

    fn activate_audit(&mut self) -> crate::lifecycle::StartFact {
        let audit = self.audit();
        let m = &self.materializer;
        let pm = m.root_launch_draft(0).unwrap();
        let mut endpoints = EndpointAuthority::new(&mut self.endpoints, &mut self.waits);
        let router = BootObjectRouter::new_with_audit(
            &mut endpoints,
            &mut self.handoff,
            &mut self.memory_control,
            &mut self.facets,
            Some(&mut self.devices),
            &mut self.invocations,
        );
        let pm_plan = self
            .lifecycle
            .preflight_boot_start_commit(
                pm,
                None,
                m.root_initial_handle_snapshots[0].unwrap(),
                &router,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let effects = BootStartPublicationEffects {
            provides_ipc: false,
            requires_device_reclaim: false,
        };
        let pm_start = self
            .lifecycle
            .commit_boot_start_with(pm_plan, effects, |_, _| {});
        let draft = m.root_launch_draft(2).unwrap();
        let table = m.root_initial_handle_snapshots[2].unwrap();
        let plan = self
            .lifecycle
            .preflight_boot_start_commit(
                draft,
                Some(pm_start.process),
                table,
                &router,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        drop(router);
        let mut authority =
            InvocationAuthority::new(&mut self.invocations, endpoints.wait_core_mut());
        let activation = authority
            .preflight_audit_stream_activation(
                audit,
                m.generation,
                C3_AUDIT_ROOT_INDEX,
                draft.role(),
                draft.process(),
                draft.lifecycle_epoch(),
                draft.address_space(),
                table,
            )
            .unwrap();
        self.lifecycle
            .commit_boot_start_with(plan, effects, |start, _| {
                assert_eq!(
                    authority.commit_audit_stream_activation(activation, start),
                    audit
                );
            })
    }
}

#[test]
fn later_peer_producer_failure_returns_the_already_minted_audit_stream() {
    let mut world = World::<0>::new(false);
    assert_eq!(
        world.producer_result,
        Err(BootMaterializerError::AuthorityRejected(
            KernelStatus::ResourceExhausted
        ))
    );
    assert_eq!(
        world.materializer.phase,
        BootMaterializerPhase::LaunchDraftsFailed
    );
    assert_eq!(world.materializer.prepared_initial_handle_count, 0);
    assert!(world
        .materializer
        .initial_handles
        .iter()
        .all(Option::is_none));
    assert!(world
        .materializer
        .initial_handle_objects
        .iter()
        .all(Option::is_none));
    assert_eq!(
        world.handoff.phase(),
        crate::boot_memory_handoff::BootMemoryHandoffPhase::Vacant
    );
    assert_eq!(
        world.memory_control.phase(),
        crate::memory_control::MemoryControlPhase::Vacant
    );
    let old = ObjectRef::new(HandleType::AuditStream, 0, 1).unwrap();
    assert_eq!(
        world.invocations.current_revocation(old),
        Err(KernelStatus::StaleHandle)
    );
    // Only the real producer could have advanced the initially vacant arena from generation 1.
    let next = world.remint_audit();
    assert_eq!(next.generation, 2);
    world.invocations.release(next);
    world.retire();
}

#[test]
fn prepared_audit_producers_abort_once_and_return_all_typed_owners() {
    let mut world = World::<1>::new(false);
    assert_eq!(world.producer_result, Ok(()));
    let audit = world.audit();
    assert_eq!(
        world.invocations.preflight_audit_unpublished_return(audit),
        Ok(())
    );
    assert_eq!(world.abort(), Ok(()));
    assert_eq!(world.abort(), Err(BootMaterializerError::WrongPhase));
    assert_eq!(
        world.invocations.current_revocation(audit),
        Err(KernelStatus::StaleHandle)
    );
    let next = world.remint_audit();
    assert_eq!(next.generation, audit.generation + 1);
    world.invocations.release(next);
    world.retire();
}

#[test]
fn staged_audit_abort_clears_every_table_and_advances_generation_once() {
    let mut world = World::<1>::new(true);
    let audit = world.audit();
    assert_eq!(
        world.invocations.preflight_audit_unpublished_return(audit),
        Ok(())
    );
    assert_eq!(world.abort(), Ok(()));
    let tables = (0..4)
        .map(|index| {
            let draft = world.materializer.root_launch_draft(index).unwrap();
            world
                .lifecycle
                .process_handle_table(draft.process())
                .unwrap()
                .snapshot_id()
        })
        .collect::<Vec<_>>();
    for index in 0..4 {
        let draft = world.materializer.root_launch_draft(index).unwrap();
        assert!(world
            .lifecycle
            .process_handle_table(draft.process())
            .unwrap()
            .is_quiescent());
    }
    assert_eq!(world.abort(), Err(BootMaterializerError::WrongPhase));
    assert_eq!(
        (0..4)
            .map(|index| {
                let draft = world.materializer.root_launch_draft(index).unwrap();
                world
                    .lifecycle
                    .process_handle_table(draft.process())
                    .unwrap()
                    .snapshot_id()
            })
            .collect::<Vec<_>>(),
        tables
    );
    assert_eq!(
        world.invocations.current_revocation(audit),
        Err(KernelStatus::StaleHandle)
    );
    let next = world.remint_audit();
    assert_eq!(next.generation, audit.generation + 1);
    world.invocations.release(next);
    world.retire();
}

#[test]
fn stale_staged_audit_rejects_the_whole_abort_before_earlier_root_effects() {
    let mut world = World::<1>::new(true);
    let audit = world.audit();
    // Adversarial original-owner revocation, without modifying journal or table observations.
    world.invocations.release(audit);
    let before = world.snapshot();
    assert_eq!(
        world.abort(),
        Err(BootMaterializerError::AuthorityRejected(
            KernelStatus::StaleHandle
        ))
    );
    assert_eq!(world.snapshot(), before);
    assert_eq!(
        world.whole_cleanup_preflight(),
        Err(BootMaterializerError::AuthorityRejected(
            KernelStatus::StaleHandle
        ))
    );
    assert_eq!(world.snapshot(), before);
    let next = world.remint_audit();
    assert_eq!(next.generation, audit.generation + 1);
    world.invocations.release(next);
}

#[test]
fn actually_started_active_audit_rejects_unpublished_whole_graph_cleanup() {
    let mut world = World::<1>::new(true);
    let audit = world.audit();
    let start = world.activate_audit();
    assert_eq!(
        start.process,
        world.materializer.root_launch_draft(2).unwrap().process()
    );
    let source = world
        .invocations
        .resolve_wait_source(
            audit,
            Rights::from_bits(shared::kernel_abi::AUDIT_STREAM_RIGHT_WAIT),
            shared::kernel_abi::AUDIT_STREAM_READABLE,
        )
        .unwrap();
    let before_source = world.waits.source_snapshot(source).unwrap();
    let before = world.snapshot();
    // Full abort rejects at the already consumed lifecycle permit. The original shared typed
    // graph preflight must independently reject Active rather than accepting its live stamp.
    assert!(matches!(
        world.abort(),
        Err(BootMaterializerError::AuthorityRejected(_))
    ));
    assert_eq!(world.snapshot(), before);
    assert_eq!(
        world.whole_cleanup_preflight(),
        Err(BootMaterializerError::AuthorityRejected(
            KernelStatus::StaleHandle
        ))
    );
    assert_eq!(world.snapshot(), before);
    assert_eq!(world.waits.source_snapshot(source).unwrap(), before_source);
    assert!(world.invocations.current_revocation(audit).is_ok());
}
