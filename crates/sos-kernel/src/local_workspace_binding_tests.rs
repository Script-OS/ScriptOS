use super::*;
use shared::local_workspace_channel::{
    binding::{self, BindingRequest, ChannelBinding},
    KernelInstance,
};

#[derive(Clone, Copy)]
enum Reply {
    None,
    Peer(KernelInstance),
    Advertised(KernelInstance, binding::EndpointAdvertisements),
    Drift,
    Malformed,
    Uncertain,
    Fatal,
}

struct FixtureTransport {
    replies: [Reply; 8],
    calls: usize,
    seen: [Option<BindingRequest>; 8],
}

impl FixtureTransport {
    fn new(replies: &[Reply]) -> Self {
        let mut script = [Reply::None; 8];
        script[..replies.len()].copy_from_slice(replies);
        Self {
            replies: script,
            calls: 0,
            seen: [None; 8],
        }
    }
}

impl BootResidentExchangeTransport for FixtureTransport {
    fn publish_scratch(
        &mut self,
        _page: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), KernelStatus> {
        panic!("binding refresh must not publish resident scratch")
    }

    fn exchange_in_place(
        &mut self,
        _page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentTransportFailure> {
        panic!("binding refresh must not exchange resident pages")
    }

    fn exchange_workspace_memory_in_place(
        &mut self,
        _page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentTransportFailure> {
        panic!("binding refresh must not exchange MemoryControl pages")
    }

    fn exchange_local_workspace_binding_in_place(
        &mut self,
        page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentTransportFailure> {
        let slot = self.calls;
        self.calls += 1;
        let request = binding::decode_request(page)
            .map_err(|_| BootResidentTransportFailure::Fatal(KernelStatus::InvalidDescriptor))?;
        self.seen[slot] = Some(request);
        match self.replies[slot] {
            Reply::None => binding::encode_reply(request, None, page)
                .map_err(|_| BootResidentTransportFailure::Fatal(KernelStatus::InvalidDescriptor)),
            Reply::Peer(peer) => binding::encode_reply(
                request,
                Some(ChannelBinding {
                    machine_epoch: request.machine_epoch,
                    channel_generation: 41,
                    local: request.local,
                    peer,
                    peer_exports: binding::NO_ADVERTISEMENTS,
                }),
                page,
            )
            .map_err(|_| BootResidentTransportFailure::Fatal(KernelStatus::InvalidDescriptor)),
            Reply::Advertised(peer, peer_exports) => binding::encode_reply(
                request,
                Some(ChannelBinding {
                    machine_epoch: request.machine_epoch,
                    channel_generation: 41,
                    local: request.local,
                    peer,
                    peer_exports,
                }),
                page,
            )
            .map_err(|_| BootResidentTransportFailure::Fatal(KernelStatus::InvalidDescriptor)),
            Reply::Drift => {
                let mut changed = request;
                changed.inventory_binding[0] ^= 1;
                binding::encode_reply(changed, None, page).map_err(|_| {
                    BootResidentTransportFailure::Fatal(KernelStatus::InvalidDescriptor)
                })
            }
            Reply::Malformed => {
                binding::encode_reply(request, None, page).map_err(|_| {
                    BootResidentTransportFailure::Fatal(KernelStatus::InvalidDescriptor)
                })?;
                page[0] ^= 1;
                Ok(())
            }
            Reply::Uncertain => Err(BootResidentTransportFailure::Uncertain),
            Reply::Fatal => Err(BootResidentTransportFailure::Fatal(
                KernelStatus::ResourceExhausted,
            )),
        }
    }
}

fn instance(workspace_id: u64, kernel_generation: u64, revision: u8) -> KernelInstance {
    KernelInstance {
        workspace_id,
        workspace_generation: 3,
        kernel_generation,
        kernel_revision: [revision; 32],
    }
}

fn request(local: KernelInstance) -> BindingRequest {
    BindingRequest {
        machine_epoch: 17,
        local,
        inventory_binding: [0x5a; 32],
        local_exports: shared::local_workspace_channel::binding::NO_ADVERTISEMENTS,
    }
}

fn adapter(
    replies: &[Reply],
    local: KernelInstance,
) -> BootResidentGatewayAdapter<FixtureTransport, 2> {
    let mut adapter = BootResidentGatewayAdapter::for_test(
        FixtureTransport::new(replies),
        BootGenerationId::new(local.kernel_generation).unwrap(),
        9,
    );
    adapter.channel_request = Some(request(local));
    adapter
}

fn channel(local: KernelInstance, peer: KernelInstance) -> ChannelBinding {
    ChannelBinding {
        machine_epoch: 17,
        channel_generation: 41,
        local,
        peer,
        peer_exports: binding::NO_ADVERTISEMENTS,
    }
}

#[test]
fn none_can_become_a_pair_in_each_direction_then_clear_again() {
    let system = instance(1, 10, 0x11);
    let normal = instance(2, 20, 0x22);
    let mut system_adapter = adapter(&[Reply::None, Reply::Peer(normal), Reply::None], system);
    assert_eq!(
        system_adapter.refresh_local_workspace_binding(binding::NO_ADVERTISEMENTS),
        Ok(None)
    );
    assert_eq!(system_adapter.channel_binding, None);
    assert_eq!(
        system_adapter.refresh_local_workspace_binding(binding::NO_ADVERTISEMENTS),
        Ok(Some(channel(system, normal)))
    );

    let mut normal_adapter = adapter(&[Reply::Peer(system)], normal);
    assert_eq!(
        normal_adapter.refresh_local_workspace_binding(binding::NO_ADVERTISEMENTS),
        Ok(Some(channel(normal, system)))
    );
    assert_eq!(normal_adapter.transport.seen[0], Some(request(normal)));

    assert_eq!(
        system_adapter.refresh_local_workspace_binding(binding::NO_ADVERTISEMENTS),
        Ok(None)
    );
    assert_eq!(system_adapter.channel_binding, None);
    assert_eq!(system_adapter.transport.calls, 3);
    assert_eq!(normal_adapter.transport.calls, 1);
}

#[test]
fn malformed_uncertain_and_fatal_refreshes_clear_only_the_observation() {
    let local = instance(1, 10, 0x11);
    for (reply, expected) in [
        (Reply::Malformed, KernelStatus::InvalidDescriptor),
        (Reply::Uncertain, KernelStatus::WouldBlock),
        (Reply::Fatal, KernelStatus::ResourceExhausted),
    ] {
        let mut adapter = adapter(&[reply], local);
        adapter.channel_binding = Some(channel(local, instance(2, 20, 0x22)));
        adapter.hivebase_workspace = Some(WorkspaceResourceIdentity::new(4, 8).unwrap());
        adapter.records[0] = CorrelationRecord {
            resident_generation: 6,
            phase: CorrelationPhase::ContentLive,
            acquire_operation: 13,
            identity: CorrelationIdentity::Semantic {
                workspace: 1,
                root_index: 2,
                mapping_index: 3,
                page_index: 4,
            },
        };
        let records = adapter.records;
        let request_slot = adapter.request_slot;
        let next_operation = adapter.next_operation;
        let hivebase_workspace = adapter.hivebase_workspace;

        assert_eq!(
            adapter.refresh_local_workspace_binding(binding::NO_ADVERTISEMENTS),
            Err(expected)
        );
        assert_eq!(adapter.channel_binding, None);
        assert_eq!(adapter.records, records);
        assert_eq!(adapter.request_slot, request_slot);
        assert_eq!(adapter.next_operation, next_operation);
        assert_eq!(adapter.hivebase_workspace, hivebase_workspace);
        assert!(!adapter.quarantined);
        assert_eq!(adapter.transport.calls, 1);
    }
}

#[test]
fn pending_uncertain_blocks_but_cached_rejection_survives_a_query() {
    let local = instance(1, 10, 0x11);
    let peer = instance(2, 20, 0x22);
    for rejected in [false, true] {
        let reply = if rejected {
            Reply::Peer(peer)
        } else {
            Reply::None
        };
        let mut adapter = adapter(&[reply], local);
        let mut resident_request = adapter.base_request(
            ResidentGatewayOperation::Acquire,
            ResidentGatewayPageKind::Semantic,
        );
        resident_request.operation_id = 31;
        adapter.request_slot = if rejected {
            RequestSlot::AuthenticatedRejected {
                request: resident_request,
                status: KernelStatus::ResourceExhausted,
            }
        } else {
            RequestSlot::PendingUncertain(resident_request)
        };
        adapter.channel_binding = Some(channel(local, instance(2, 20, 0x22)));
        adapter.work_page = [0xc7; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
        adapter.records[0] = CorrelationRecord {
            resident_generation: 6,
            phase: CorrelationPhase::BackingLive,
            acquire_operation: 31,
            identity: CorrelationIdentity::Semantic {
                workspace: 1,
                root_index: 2,
                mapping_index: 3,
                page_index: 4,
            },
        };
        let old_slot = adapter.request_slot;
        let old_page = adapter.work_page;
        let old_records = adapter.records;
        let old_next_operation = adapter.next_operation;

        if rejected {
            assert_eq!(
                adapter.refresh_local_workspace_binding(binding::NO_ADVERTISEMENTS),
                Ok(Some(channel(local, peer)))
            );
            assert_eq!(adapter.request_slot, old_slot);
            assert_eq!(adapter.records, old_records);
            assert_eq!(adapter.next_operation, old_next_operation);
            assert_eq!(adapter.transport.calls, 1);

            assert_eq!(
                adapter.exchange_request_classified(resident_request),
                // Current preflight returns the cached status through the Fatal wrapper
                // before the later AuthenticatedRejected match arm can run.
                Err(WireExchangeFailure::Fatal(KernelStatus::ResourceExhausted))
            );
            // A cached rejection is returned before the resident transport is entered.
            assert_eq!(adapter.transport.calls, 1);
            assert_eq!(adapter.request_slot, old_slot);
        } else {
            assert_eq!(
                adapter.refresh_local_workspace_binding(binding::NO_ADVERTISEMENTS),
                Err(KernelStatus::WouldBlock)
            );
            assert_eq!(adapter.request_slot, old_slot);
            assert_eq!(adapter.work_page, old_page);
            assert_eq!(adapter.records, old_records);
            assert_eq!(adapter.next_operation, old_next_operation);
            assert_eq!(adapter.transport.calls, 0);
        }
        assert_eq!(adapter.records, old_records);
        assert_eq!(adapter.next_operation, old_next_operation);
    }
}

#[test]
fn absent_non_m1_request_clears_observation_without_sending() {
    let local = instance(1, 10, 0x11);
    let mut adapter = adapter(&[Reply::None], local);
    adapter.channel_request = None;
    adapter.channel_binding = Some(channel(local, instance(2, 20, 0x22)));
    adapter.work_page = [0x91; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
    let old_page = adapter.work_page;
    let old_records = adapter.records;
    let old_next_operation = adapter.next_operation;

    assert_eq!(
        adapter.refresh_local_workspace_binding(binding::NO_ADVERTISEMENTS),
        Ok(None)
    );
    assert_eq!(adapter.channel_binding, None);
    assert_eq!(adapter.transport.calls, 0);
    assert_eq!(adapter.work_page, old_page);
    assert_eq!(adapter.records, old_records);
    assert_eq!(adapter.next_operation, old_next_operation);
}

#[test]
fn reply_with_exact_request_correlation_drift_is_rejected() {
    let local = instance(1, 10, 0x11);
    let mut adapter = adapter(&[Reply::Drift], local);
    adapter.channel_binding = Some(channel(local, instance(2, 20, 0x22)));
    let records = adapter.records;
    let next_operation = adapter.next_operation;

    assert_eq!(
        adapter.refresh_local_workspace_binding(binding::NO_ADVERTISEMENTS),
        Err(KernelStatus::InvalidDescriptor)
    );
    assert_eq!(adapter.channel_binding, None);
    assert_eq!(adapter.transport.calls, 1);
    assert_eq!(adapter.records, records);
    assert_eq!(adapter.next_operation, next_operation);
    assert!(!adapter.quarantined);
}

#[test]
fn request_projection_uses_retained_revision_and_logical_profile_not_source_epoch() {
    use crate::boot_generation::{boot_generation_blueprint_for_test, BootGenerationRequirements};
    use shared::boot_bundle::{M1LocalSourceIdentity, MAX_BOOT_ROOTS};
    use shared::boot_private_handoff::BootInventoryBindingFacts;
    let mut blueprint = boot_generation_blueprint_for_test(
        [0x21; 32],
        0,
        0,
        0,
        BootGenerationRequirements::default(),
        [None; MAX_BOOT_ROOTS],
    );
    blueprint.memory_policy.workspace_generation = 7;
    blueprint.kernel_revision_digest = [0x71; 32];
    let local =
        M1LocalSourceIdentity::new(1, 13, 19, [0x31; 32], true, 7, 4096, 4096, [0x21; 32]).unwrap();
    let facts = BootInventoryBindingFacts::new(
        5, 1, 13, 19, [0x21; 32], [0x41; 32], [0x51; 32], [0x61; 32], 1, 2,
    )
    .unwrap()
    .with_m1_local_source(Some(local))
    .unwrap();
    let bound = BootInventoryBoundReceipt::from_test(facts, 4096, 2, 3);
    let actual = ProductionBootResidentGateway::channel_request(bound, &blueprint)
        .unwrap()
        .unwrap();
    assert_eq!(actual.local.workspace_generation, 7);
    assert_eq!(actual.local.kernel_generation, 5);
    assert_ne!(actual.local.kernel_generation, facts.source_lease_epoch());
    assert_eq!(actual.local.kernel_revision, [0x71; 32]);
    assert_eq!(actual.inventory_binding, bound.binding_digest());
    for coordinate in 0..4 {
        let mut changed = blueprint;
        match coordinate {
            0 => changed.memory_policy.machine_policy_epoch += 1,
            1 => changed.memory_policy.system_workspace_id += 1,
            2 => changed.memory_policy.workspace_generation = 0,
            _ => changed.kernel_revision_digest = [0; 32],
        }
        assert!(ProductionBootResidentGateway::channel_request(bound, &changed).is_err());
    }
    let no_m1 = BootInventoryBindingFacts::new(
        5, 1, 13, 19, [0x21; 32], [0x41; 32], [0x51; 32], [0x61; 32], 1, 2,
    )
    .unwrap();
    let single = BootInventoryBoundReceipt::from_test(no_m1, 4096, 2, 3);
    assert_eq!(
        ProductionBootResidentGateway::channel_request(single, &blueprint),
        Ok(None)
    );
}

#[test]
fn shared_mailbox_query_preserves_original_unknown_mm_promise_and_recovery() {
    use shared::workspace_memory_gateway::{
        MemoryOperationState, WorkspaceMemoryPage, WorkspaceMemoryStatus,
    };
    struct Fixture {
        calls: usize,
        queries: usize,
        first: Option<shared::workspace_memory_gateway::MemoryOperationRequest>,
    }
    impl BootResidentExchangeTransport for Fixture {
        fn publish_scratch(
            &mut self,
            _: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
        ) -> Result<(), KernelStatus> {
            panic!("resident scratch")
        }
        fn exchange_in_place(
            &mut self,
            _: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
        ) -> Result<(), BootResidentTransportFailure> {
            panic!("resident exchange")
        }
        fn exchange_workspace_memory_in_place(
            &mut self,
            page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
        ) -> Result<(), BootResidentTransportFailure> {
            let sent = WorkspaceMemoryPage::parse_digest_verified(page).unwrap();
            let first = self.first.get_or_insert(sent.request_parts());
            assert_eq!(*first, sent.request_parts());
            self.calls += 1;
            if self.calls == 1 {
                return Err(BootResidentTransportFailure::Uncertain);
            }
            *page = if self.calls == 2 {
                WorkspaceMemoryPage::response(sent, WorkspaceMemoryStatus::Conflict, None)
                    .unwrap()
                    .encode()
                    .unwrap()
            } else {
                WorkspaceMemoryPage::response(
                    sent,
                    WorkspaceMemoryStatus::Success,
                    Some(MemoryOperationState::Prepared),
                )
                .unwrap()
                .encode()
                .unwrap()
            };
            Ok(())
        }
        fn exchange_local_workspace_binding_in_place(
            &mut self,
            page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
        ) -> Result<(), BootResidentTransportFailure> {
            let request = binding::decode_request(page).unwrap();
            self.queries += 1;
            binding::encode_reply(
                request,
                Some(channel(request.local, instance(21, 6, 0x61))),
                page,
            )
            .unwrap();
            Ok(())
        }
    }
    let mut adapter = BootResidentGatewayAdapter::<_, 2>::for_test(
        Fixture {
            calls: 0,
            queries: 0,
            first: None,
        },
        BootGenerationId::new(7).unwrap(),
        9,
    );
    adapter.hivebase_workspace = Some(WorkspaceResourceIdentity::new(23, 29).unwrap());
    adapter.channel_request = Some(request(instance(20, 7, 0x51)));
    crate::memory_control::assert_unknown_memory_survives_binding_query(|event| {
        if let Some((action, wire)) = event {
            adapter.exchange_workspace_memory(action, wire).map(Some)
        } else {
            assert!(adapter
                .refresh_local_workspace_binding(binding::NO_ADVERTISEMENTS)
                .unwrap()
                .is_some());
            Ok(None)
        }
    });
    assert_eq!(adapter.transport.calls, 3);
    assert_eq!(adapter.transport.queries, 2);
    assert_eq!(adapter.request_slot, RequestSlot::Empty);
    assert_eq!(adapter.next_operation, 1);
    assert!(!adapter.quarantined);
}

// Synthetic peer metadata, not an imported handle or a provider authority.
fn package_offer(instance: KernelInstance) -> binding::EndpointAdvertisement {
    use shared::kernel_abi::{ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind};
    binding::EndpointAdvertisement {
        export_id: 1,
        export_generation: 1 << 32,
        endpoint_epoch: 3,
        interface_id: shared::package_catalog_service::INTERFACE_ID,
        interface_revision: shared::package_catalog_service::INTERFACE_REVISION,
        operation_set_id: shared::package_catalog_service::OPERATION_SET_ID,
        invocation_policy_id: 13,
        policy_set_digest: [0x91; 32],
        operation_mask: 31,
        provider: ReceivedCallerIdentity {
            process_slot: 7,
            process_generation: 1,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: instance.workspace_generation,
            subject_primary: instance.kernel_generation,
            subject_role: 17,
            workspace_id: instance.workspace_id,
            package_instance_id: 27,
            issuer_revision: instance.kernel_generation,
        },
    }
}

#[test]
fn protected_query_carries_exact_local_offer_and_clears_peer_observations() {
    let local = instance(1, 10, 0x11);
    let peer = instance(2, 20, 0x22);
    let peer_exports = [Some(package_offer(peer)), None];
    let local_exports = [Some(package_offer(local)), None];
    let mut adapter = adapter(
        &[
            Reply::Advertised(peer, peer_exports),
            Reply::Peer(peer),
            Reply::None,
        ],
        local,
    );
    let records = adapter.records;
    let sequence = adapter.next_operation;
    let mut expected = channel(local, peer);
    expected.peer_exports = peer_exports;
    assert_eq!(
        adapter.refresh_local_workspace_binding(local_exports),
        Ok(Some(expected))
    );
    let mut sent = request(local);
    sent.local_exports = local_exports;
    assert_eq!(adapter.transport.seen[0], Some(sent));
    assert_eq!(
        adapter.refresh_local_workspace_binding(binding::NO_ADVERTISEMENTS),
        Ok(Some(channel(local, peer)))
    );
    assert_eq!(adapter.transport.seen[1], Some(request(local)));
    assert_eq!(
        adapter.refresh_local_workspace_binding(binding::NO_ADVERTISEMENTS),
        Ok(None)
    );
    assert_eq!(adapter.channel_binding, None);
    assert_eq!(adapter.channel_request, Some(request(local)));
    assert_eq!(adapter.records, records);
    assert_eq!(adapter.next_operation, sequence);
}

#[test]
fn invalid_local_advertisement_fails_before_exchange_and_clears_peer_observation() {
    let local = instance(1, 10, 0x11);
    let peer = instance(2, 20, 0x22);
    let mut adapter = adapter(&[Reply::Peer(peer)], local);
    adapter.channel_binding = Some(channel(local, peer));
    let old_page = adapter.work_page;
    let mut offer = package_offer(local);
    offer.provider.workspace_generation += 1;
    assert_eq!(
        adapter.refresh_local_workspace_binding([Some(offer), None]),
        Err(KernelStatus::InvalidDescriptor)
    );
    assert_eq!(adapter.transport.calls, 0);
    assert_eq!(adapter.channel_binding, None);
    assert_eq!(adapter.work_page, old_page);
    assert_eq!(adapter.channel_request, Some(request(local)));
}
