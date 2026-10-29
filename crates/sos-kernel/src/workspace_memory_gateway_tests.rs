use super::*;
use shared::workspace_memory_gateway::{
    MappingIdentity, MemoryMethod, MemoryObjectIdentity, MemoryOperationRequest,
    MemoryOperationState, PageRange, WorkspaceMemoryAction, WorkspaceMemoryPage,
    WorkspaceMemoryStatus,
};

#[derive(Clone, Copy)]
pub(crate) enum Mode {
    Materialized(shared::workspace_memory_gateway::WorkspaceResidentPage),
    SealedMaterialized(shared::workspace_memory_gateway::WorkspaceResidentPage),
    ZeroLeaseEpoch,
    MissingResident,
    InvalidMaterializedState,
    DriftExecute,
    DriftPageIndex,
    Prepared,
    Committed,
    Sealed,
    Released,
    Acknowledged,
    Aborted,
    Reject,
    ResourceExhausted,
    Stale,
    Uncertain,
    Fatal,
    BadDigest,
    WrongCorrelation,
    WrongAction,
    EchoRequest,
    DriftOperation,
    DriftRange,
    DriftIdentity,
    DriftPrivateResident,
    DriftPrivateLease,
    DriftPrivatePayloadBytes,
    DriftPrivatePayloadDigest,
}
struct Fixture {
    mode: Mode,
    calls: usize,
}
impl BootResidentExchangeTransport for Fixture {
    fn publish_scratch(
        &mut self,
        page: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), KernelStatus> {
        assert_eq!(page[0], 0x7a);
        assert!(page[1..].iter().all(|byte| *byte == 0));
        Ok(())
    }
    fn exchange_in_place(
        &mut self,
        _: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentTransportFailure> {
        panic!("old resident protocol must not be used")
    }
    fn exchange_workspace_memory_in_place(
        &mut self,
        page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentTransportFailure> {
        self.calls += 1;
        let sent = WorkspaceMemoryPage::parse_digest_verified(page).unwrap();
        match self.mode {
            Mode::Materialized(backing) | Mode::SealedMaterialized(backing) => {
                *page = WorkspaceMemoryPage::materialized_response(
                    sent,
                    backing,
                    match self.mode {
                        Mode::SealedMaterialized(_) => MemoryOperationState::Sealed,
                        _ => MemoryOperationState::Committed,
                    },
                )
                .unwrap()
                .encode()
                .unwrap();
                Ok(())
            }
            Mode::ZeroLeaseEpoch
            | Mode::MissingResident
            | Mode::InvalidMaterializedState
            | Mode::DriftExecute => {
                *page = success_response(sent);
                match self.mode {
                    Mode::ZeroLeaseEpoch => page[256..264].fill(0),
                    Mode::MissingResident => page[248..264].fill(0),
                    Mode::InvalidMaterializedState => {
                        page[22..24].copy_from_slice(&1u16.to_le_bytes())
                    }
                    Mode::DriftExecute => page[216] ^= 1,
                    _ => unreachable!(),
                }
                if matches!(self.mode, Mode::DriftExecute) {
                    resign(page);
                } else {
                    // Recompute the wire digest without the fixture's canonical-success assertion.
                    digest_reply(page);
                }
                Ok(())
            }
            Mode::DriftPageIndex => {
                *page = success_response(sent);
                page[240] ^= 1;
                resign(page);
                Ok(())
            }
            Mode::Uncertain => Err(BootResidentTransportFailure::Uncertain),
            Mode::Fatal => Err(BootResidentTransportFailure::Fatal(
                KernelStatus::ProviderDead,
            )),
            Mode::BadDigest => {
                page[64] ^= 1;
                Ok(())
            }
            Mode::WrongCorrelation => {
                *page = success_response(sent);
                page[32] ^= 1;
                resign(page);
                Ok(())
            }
            Mode::WrongAction => {
                let other = WorkspaceMemoryPage::request(
                    WorkspaceMemoryAction::Observe,
                    sent.request_parts(),
                )
                .unwrap();
                *page = success_response(other);
                page[32..64].copy_from_slice(&sent.message_digest());
                resign(page);
                Ok(())
            }
            Mode::EchoRequest => Ok(()),
            Mode::DriftOperation | Mode::DriftRange | Mode::DriftIdentity => {
                *page = success_response(sent);
                let offset = match self.mode {
                    Mode::DriftOperation => 128,
                    Mode::DriftRange => {
                        if matches!(
                            sent.request_parts().method,
                            MemoryMethod::CacheResident { .. }
                        ) {
                            128 + 80 // Cache base_page is MBZ; vary the still-canonical length.
                        } else {
                            128 + 72
                        }
                    }
                    _ => 128 + 40,
                };
                page[offset] ^= 1;
                resign(page);
                Ok(())
            }
            Mode::DriftPrivateResident | Mode::DriftPrivateLease
            | Mode::DriftPrivatePayloadBytes | Mode::DriftPrivatePayloadDigest => {
                *page = success_response(sent);
                let offset = match self.mode {
                    Mode::DriftPrivateResident => 249, // another aligned page
                    Mode::DriftPrivateLease => 256,
                    Mode::DriftPrivatePayloadBytes => 264,
                    _ => 272,
                };
                page[offset] ^= if matches!(self.mode, Mode::DriftPrivateResident) { 0x10 } else { 1 };
                resign(page);
                Ok(())
            }
            Mode::Reject | Mode::ResourceExhausted | Mode::Stale => {
                let status = match self.mode {
                    Mode::ResourceExhausted => WorkspaceMemoryStatus::ResourceExhausted,
                    Mode::Stale => WorkspaceMemoryStatus::Stale,
                    _ => WorkspaceMemoryStatus::Conflict,
                };
                *page = WorkspaceMemoryPage::response(sent, status, None)
                    .unwrap()
                    .encode()
                    .unwrap();
                Ok(())
            }
            Mode::Prepared
            | Mode::Committed
            | Mode::Sealed
            | Mode::Released
            | Mode::Acknowledged
            | Mode::Aborted => {
                let state = match self.mode {
                    Mode::Prepared => MemoryOperationState::Prepared,
                    Mode::Committed => MemoryOperationState::Committed,
                    Mode::Sealed => MemoryOperationState::Sealed,
                    Mode::Released => MemoryOperationState::Released,
                    Mode::Acknowledged => MemoryOperationState::Acknowledged,
                    _ => MemoryOperationState::Aborted,
                };
                *page = WorkspaceMemoryPage::response(
                    sent,
                    WorkspaceMemoryStatus::Success,
                    Some(state),
                )
                .unwrap()
                .encode()
                .unwrap();
                Ok(())
            }
        }
    }
}

fn resign(page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES]) {
    digest_reply(page);
    // These are structurally valid HS responses. The adapter must reject exact tuple drift,
    // not merely fail the codec's owner/phase/digest validation.
    let response = WorkspaceMemoryPage::parse_digest_verified(page).unwrap();
    assert_eq!(response.owner(), ResidentGatewayOwner::HiveBase);
    assert_eq!(response.status(), WorkspaceMemoryStatus::Success);
    assert!(matches!(
        response.state(),
        Some(MemoryOperationState::Prepared | MemoryOperationState::Committed
            | MemoryOperationState::Released)
    ));
}
fn digest_reply(page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES]) {
    page[64..96].fill(0);
    let mut h = blake3::Hasher::new();
    h.update(shared::workspace_memory_gateway::WORKSPACE_MEMORY_GATEWAY_DIGEST_DOMAIN);
    h.update(&page[..64]);
    h.update(&[0; 32]);
    h.update(&page[96..shared::workspace_memory_gateway::WORKSPACE_MEMORY_GATEWAY_CANONICAL_BYTES]);
    page[64..96].copy_from_slice(h.finalize().as_bytes());
}
fn request() -> MemoryOperationRequest {
    MemoryOperationRequest {
        operation_id: 7,
        machine_policy_epoch: 11,
        boot_generation: 3,
        logical_workspace_id: 17,
        logical_workspace_generation: 19,
        workspace: shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap(),
        object: MemoryObjectIdentity {
            slot: 31,
            generation: 37,
        },
        mapping: MappingIdentity { id: 41, epoch: 43 },
        range: PageRange {
            base_page: 1000,
            page_count: 2,
        },
        method: MemoryMethod::PreserveCommit,
    }
}
fn adapter(mode: Mode) -> BootResidentGatewayAdapter<Fixture, 1> {
    let mut adapter = BootResidentGatewayAdapter::for_test(
        Fixture { mode, calls: 0 },
        crate::lifecycle::BootGenerationId::new(3).unwrap(),
        9,
    );
    adapter.hivebase_workspace =
        Some(shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap());
    adapter
}

fn unbound_adapter(mode: Mode) -> BootResidentGatewayAdapter<Fixture, 1> {
    BootResidentGatewayAdapter::for_test(
        Fixture { mode, calls: 0 },
        crate::lifecycle::BootGenerationId::new(3).unwrap(),
        9,
    )
}
fn pending_parts() -> BootResidentGatewayParts {
    BootResidentGatewayParts {
        owner: ResidentGatewayOwner::SoS,
        operation: ResidentGatewayOperation::Acquire,
        status: ResidentGatewayStatus::Request,
        page_kind: ResidentGatewayPageKind::Semantic,
        content_policy: ResidentGatewayContentPolicy::None,
        operation_id: 8,
        target_operation: 0,
        correlation_digest: [0; 32],
        boot_generation: 3,
        source_lease_epoch: 9,
        workspace: 0,
        resident_slot: 1,
        resident_generation: 1,
        root_index: 0,
        mapping_index: 0,
        page_index: 0,
        address_space_slot: 1,
        address_space_generation: 1,
        source_bytes: 0,
        object_slot: 1,
        object_generation: 1,
        object_page_index: 0,
        byte_offset: 0,
        page_count: 0,
        gpa: 0,
        seal_epoch: 0,
        failure_reason: 0,
        binding_digest: [0; 32],
        source_digest: [0; 32],
        transfer_digest: [0; 32],
        content_digest: [0; 32],
        receipt_digest: [0; 32],
        resource_workspace: 0,
    }
}

#[test]
fn success_terminal_states_are_imported_and_old_transport_is_unused() {
    for (mode, action, state) in [
        (
            Mode::Prepared,
            WorkspaceMemoryAction::Prepare,
            MemoryOperationState::Prepared,
        ),
        (
            Mode::Committed,
            WorkspaceMemoryAction::Commit,
            MemoryOperationState::Committed,
        ),
        (
            Mode::Aborted,
            WorkspaceMemoryAction::Abort,
            MemoryOperationState::Aborted,
        ),
    ] {
        let mut a = adapter(mode);
        assert_eq!(a.exchange_workspace_memory(action, request()), Ok(state));
        assert_eq!(a.exchange_workspace_memory(action, request()), Ok(state));
        assert_eq!(a.transport.calls, 2);
        assert_eq!(a.next_operation, 1);
        assert_eq!(a.request_slot, RequestSlot::Empty);
        assert!(a
            .records
            .iter()
            .all(|record| record.phase == CorrelationPhase::Empty));
    }
}
#[test]
fn digest_verified_rejection_is_rejected_and_never_abort_receipt() {
    let mut a = adapter(Mode::Reject);
    assert_eq!(
        a.exchange_workspace_memory(WorkspaceMemoryAction::Abort, request()),
        Err(WorkspaceMemoryExchangeFailure::Rejected(
            WorkspaceMemoryStatus::Conflict
        ))
    );
}
#[test]
fn transport_and_authenticated_shape_failures_are_uncertain() {
    for mode in [
        Mode::Uncertain,
        Mode::Fatal,
        Mode::BadDigest,
        Mode::WrongCorrelation,
        Mode::WrongAction,
        Mode::DriftOperation,
        Mode::DriftRange,
        Mode::DriftIdentity,
        Mode::EchoRequest,
    ] {
        let mut a = adapter(mode);
        assert_eq!(
            a.exchange_workspace_memory(WorkspaceMemoryAction::Prepare, request()),
            Err(WorkspaceMemoryExchangeFailure::Uncertain)
        );
        assert_eq!(a.transport.calls, 1);
    }
}
#[test]
fn stale_quarantine_and_pending_are_not_sent_or_reallocated() {
    let mut a = adapter(Mode::Committed);
    let mut stale = request();
    stale.boot_generation = 4;
    assert!(matches!(
        a.exchange_workspace_memory(WorkspaceMemoryAction::Commit, stale),
        Err(WorkspaceMemoryExchangeFailure::NotSent(_))
    ));
    assert_eq!(a.transport.calls, 0);
    a.quarantined = true;
    assert!(matches!(
        a.exchange_workspace_memory(WorkspaceMemoryAction::Commit, request()),
        Err(WorkspaceMemoryExchangeFailure::NotSent(_))
    ));
    assert_eq!(a.transport.calls, 0);
    a.quarantined = false;
    a.request_slot = RequestSlot::PendingUncertain(pending_parts());
    assert!(matches!(
        a.exchange_workspace_memory(WorkspaceMemoryAction::Commit, request()),
        Err(WorkspaceMemoryExchangeFailure::NotSent(_))
    ));
    assert_eq!(a.transport.calls, 0);
    assert_eq!(a.next_operation, 1);
}

#[test]
fn workspace_identity_is_required_and_caller_cannot_establish_it() {
    let mut unbound = unbound_adapter(Mode::Committed);
    assert_eq!(
        unbound.workspace_memory_identity(BootGenerationId::new(3).unwrap()),
        Err(KernelStatus::WrongState)
    );
    assert_eq!(
        unbound.exchange_workspace_memory(WorkspaceMemoryAction::Prepare, request()),
        Err(WorkspaceMemoryExchangeFailure::NotSent(
            KernelStatus::WrongState
        ))
    );
    assert_eq!(unbound.transport.calls, 0);
    let mut bound = adapter(Mode::Committed);
    assert_eq!(
        bound.workspace_memory_identity(BootGenerationId::new(4).unwrap()),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(
        bound
            .workspace_memory_identity(BootGenerationId::new(3).unwrap())
            .unwrap()
            .packed(),
        (29u64 << 32) | 23
    );
    let mut wrong = request();
    wrong.workspace = shared::device_gateway::WorkspaceResourceIdentity::new(24, 29).unwrap();
    assert_eq!(
        bound.exchange_workspace_memory(WorkspaceMemoryAction::Commit, wrong),
        Err(WorkspaceMemoryExchangeFailure::NotSent(
            KernelStatus::StalePermit
        ))
    );
    assert_eq!(bound.transport.calls, 0);
}

fn success_response(sent: WorkspaceMemoryPage) -> [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES] {
    if sent.action() == WorkspaceMemoryAction::Release {
        WorkspaceMemoryPage::response(sent, WorkspaceMemoryStatus::Success,
            Some(MemoryOperationState::Released)).unwrap().encode().unwrap()
    } else if matches!(sent.action(), WorkspaceMemoryAction::Write
        | WorkspaceMemoryAction::InitializePrivatePage | WorkspaceMemoryAction::AcknowledgePrivatePage) {
        WorkspaceMemoryPage::response(
            sent,
            WorkspaceMemoryStatus::Success,
            Some(MemoryOperationState::Committed),
        )
        .unwrap()
        .encode()
        .unwrap()
    } else if sent.action() == WorkspaceMemoryAction::Materialize {
        WorkspaceMemoryPage::materialized_response(
            sent,
            shared::workspace_memory_gateway::WorkspaceResidentPage {
                guest_physical_address:
                    shared::workspace_memory_gateway::WORKSPACE_MEMORY_RESIDENT_BASE,
                lease_epoch: 41,
            },
            MemoryOperationState::Committed,
        )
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
    }
}

pub(crate) fn exchange_materialization(
    committed: crate::memory_control::CommittedAnonymousPage,
    mode: Mode,
) -> (
    Result<AnonymousResidentBackingReceipt, WorkspaceMemoryExchangeFailure>,
    usize,
) {
    let mut a = BootResidentGatewayAdapter::<_, 1>::for_test(
        Fixture { mode, calls: 0 },
        BootGenerationId::new(7).unwrap(),
        9,
    );
    a.hivebase_workspace =
        Some(shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap());
    let result = a.materialize_anonymous_page(committed);
    assert_eq!(a.next_operation, 1);
    assert_eq!(a.request_slot, RequestSlot::Empty);
    (result, a.transport.calls)
}

#[test]
fn materialization_checks_authenticated_page_identity_and_never_refunds() {
    let (control, life, start, resident, request) = crate::memory_control::committed_fixture();
    for mode in [
        Mode::DriftPageIndex,
        Mode::WrongCorrelation,
        Mode::WrongAction,
        Mode::DriftOperation,
        Mode::DriftIdentity,
        Mode::BadDigest,
        Mode::EchoRequest,
        Mode::Uncertain,
        Mode::Fatal,
    ] {
        let selected = control
            .committed_anonymous_page(
                &life,
                &resident,
                BootGenerationId::new(7).unwrap(),
                start,
                request.gva,
                |_| Ok(()),
            )
            .unwrap();
        let page = selected.page();
        let identity = selected.identity();
        let (result, calls) = exchange_materialization(selected, mode);
        assert!(matches!(
            result,
            Err(WorkspaceMemoryExchangeFailure::Uncertain)
        ));
        assert_eq!(calls, 1);
        assert_eq!(resident.anonymous_reserved_page(identity), Ok(page));
    }
}

#[test]
fn private_initialization_replies_bind_exact_backing_payload_and_ack_nonce() {
    use shared::workspace_memory_gateway::{WorkspaceResidentPage, WORKSPACE_MEMORY_RESIDENT_BASE};
    // Protocol correlation only. No creator witness or Native initialization entry is minted.
    let backing = WorkspaceResidentPage {
        guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE + 4096,
        lease_epoch: 9,
    };
    let init = WorkspaceMemoryPage::initialize_private_page_request(
        request(), 1000, backing, &[0x7a, 0x31],
    ).unwrap();
    let ack = WorkspaceMemoryPage::acknowledge_private_page_request(
        request(), 1000, backing, init.message_digest(),
    ).unwrap();
    for sent in [init, ack] {
        let response = adapter(Mode::Committed).exchange_workspace_memory_page(sent).unwrap();
        assert_eq!(response.state(), Some(MemoryOperationState::Committed));
        assert_eq!(response.resident(), sent.resident());
        assert_eq!(response.payload_digest(), sent.payload_digest());
        for mode in [Mode::WrongCorrelation, Mode::WrongAction, Mode::BadDigest,
            Mode::DriftOperation, Mode::DriftIdentity, Mode::DriftPrivateResident,
            Mode::DriftPrivateLease, Mode::DriftPrivatePayloadDigest] {
            assert!(matches!(adapter(mode).exchange_workspace_memory_page(sent),
                Err(WorkspaceMemoryExchangeFailure::Uncertain)));
        }
    }
    // A different positive length is structurally valid, yet cannot authenticate this write.
    assert!(matches!(adapter(Mode::DriftPrivatePayloadBytes).exchange_workspace_memory_page(init),
        Err(WorkspaceMemoryExchangeFailure::Uncertain)));
}

fn cache_request(execute: bool) -> MemoryOperationRequest {
    MemoryOperationRequest {
        method: MemoryMethod::CacheResident { execute },
        range: PageRange {
            base_page: 0,
            page_count: 2,
        },
        ..request()
    }
}

pub(crate) fn exchange_cache_materialization(
    reserved: crate::fault::ReservedCachePage,
    mode: Mode,
) -> Result<CacheResidentBackingReceipt, WorkspaceMemoryExchangeFailure> {
    adapter(mode).materialize_cache_page(reserved)
}

pub(crate) fn exchange_cache_operation(
    reserved: crate::fault::ReservedCacheOperation,
    action: WorkspaceMemoryAction,
    mode: Mode,
) -> Result<CacheResidentOperationReceipt, WorkspaceMemoryExchangeFailure> {
    adapter(mode).exchange_cache_operation(action, reserved)
}

pub(crate) fn exchange_cache_write(
    write: crate::fault::PreparedCacheWritePage,
    bytes: &[u8],
    mode: Mode,
) -> Result<CachePageWriteReceipt, WorkspaceMemoryExchangeFailure> {
    adapter(mode).write_cache_page(write, bytes)
}

#[test]
fn cache_materialization_preserves_full_operation_page_lease_and_sealed_replay() {
    let backing = shared::workspace_memory_gateway::WorkspaceResidentPage {
        guest_physical_address: shared::workspace_memory_gateway::WORKSPACE_MEMORY_RESIDENT_BASE
            + 4096,
        lease_epoch: 109,
    };
    for execute in [false, true] {
        for (mode, state) in [
            (Mode::Materialized(backing), MemoryOperationState::Committed),
            (
                Mode::SealedMaterialized(backing),
                MemoryOperationState::Sealed,
            ),
        ] {
            let mut a = adapter(mode);
            let request = cache_request(execute);
            let receipt = a
                .materialize_cache_page(crate::fault::ReservedCachePage::for_test(request, 1))
                .unwrap_or_else(|_| panic!("cache reply"));
            assert_eq!(receipt.request(), request);
            assert_eq!(receipt.page_index(), 1);
            assert_eq!(receipt.backing(), backing);
            assert_eq!(receipt.state(), state);
            assert_eq!(a.transport.calls, 1);
            assert_eq!(a.next_operation, 1);
            assert_eq!(a.request_slot, RequestSlot::Empty);
        }
    }
}

#[test]
fn cache_materialization_rejects_local_invalid_requests_without_sending() {
    for (request, index) in [
        (request(), 1000),
        (cache_request(false), 2),
        (
            MemoryOperationRequest {
                range: PageRange {
                    base_page: 1,
                    page_count: 2,
                },
                ..cache_request(false)
            },
            1,
        ),
        (
            MemoryOperationRequest {
                boot_generation: 4,
                ..cache_request(false)
            },
            0,
        ),
    ] {
        let mut a = adapter(Mode::Uncertain);
        assert!(matches!(
            a.materialize_cache_page(crate::fault::ReservedCachePage::for_test(request, index)),
            Err(WorkspaceMemoryExchangeFailure::NotSent(_))
        ));
        assert_eq!(a.transport.calls, 0);
    }
}

#[test]
fn cache_materialization_rejects_uncorrelated_or_noncanonical_success() {
    for mode in [
        Mode::DriftPageIndex,
        Mode::WrongCorrelation,
        Mode::WrongAction,
        Mode::DriftOperation,
        Mode::DriftRange,
        Mode::DriftIdentity,
        Mode::DriftExecute,
        Mode::ZeroLeaseEpoch,
        Mode::MissingResident,
        Mode::InvalidMaterializedState,
        Mode::BadDigest,
        Mode::EchoRequest,
        Mode::Uncertain,
        Mode::Fatal,
    ] {
        let mut a = adapter(mode);
        assert!(matches!(
            a.materialize_cache_page(crate::fault::ReservedCachePage::for_test(
                cache_request(false),
                0
            )),
            Err(WorkspaceMemoryExchangeFailure::Uncertain)
        ));
        assert_eq!(a.transport.calls, 1);
        assert_eq!(a.next_operation, 1);
        assert_eq!(a.request_slot, RequestSlot::Empty);
    }
    let mut a = adapter(Mode::Reject);
    assert!(matches!(
        a.materialize_cache_page(crate::fault::ReservedCachePage::for_test(
            cache_request(false),
            0
        )),
        Err(WorkspaceMemoryExchangeFailure::Rejected(
            WorkspaceMemoryStatus::Conflict
        ))
    ));
}


#[test]
fn sealed_cache_read_checks_reply_and_scratch_before_consumer_and_always_erases() {
    struct ReadTransport { case: u8, scratch: [u8; 4096], clears: usize }
    impl BootResidentExchangeTransport for ReadTransport {
        fn publish_scratch(&mut self, page: &[u8; 4096]) -> Result<(), KernelStatus> {
            assert!(page.iter().all(|b| *b == 0));
            self.scratch.copy_from_slice(page); self.clears += 1; Ok(())
        }
        fn take_scratch(&mut self, page: &mut [u8; 4096]) -> Result<(), KernelStatus> {
            page.copy_from_slice(&self.scratch); self.scratch.fill(0); Ok(())
        }
        fn exchange_in_place(&mut self, _: &mut [u8; 4096]) -> Result<(), BootResidentTransportFailure> { panic!("private memory wire only") }
        fn exchange_workspace_memory_in_place(&mut self, page: &mut [u8; 4096]) -> Result<(), BootResidentTransportFailure> {
            let sent = WorkspaceMemoryPage::parse_digest_verified(page).unwrap();
            assert_eq!(sent.action(), WorkspaceMemoryAction::Read);
            if self.case == 7 { return Err(BootResidentTransportFailure::Uncertain); }
            self.scratch.fill(0x91);
            *page = if self.case == 6 {
                WorkspaceMemoryPage::response(sent, WorkspaceMemoryStatus::WrongState, None).unwrap()
            } else {
                WorkspaceMemoryPage::cache_read_response(sent, &self.scratch).unwrap()
            }.encode().unwrap();
            match self.case {
                1 => page[32] ^= 1,
                2 => page[256] ^= 1,
                3 => page[240] = 1,
                4 => page[152] ^= 1,
                5 => self.scratch[19] ^= 1,
                _ => {},
            }
            if (1..=4).contains(&self.case) { digest_reply(page); }
            Ok(())
        }
    }
    let request = cache_request(false);
    let backing = shared::workspace_memory_gateway::WorkspaceResidentPage {
        guest_physical_address: shared::workspace_memory_gateway::WORKSPACE_MEMORY_RESIDENT_BASE,
        lease_epoch: 47,
    };
    for case in 0..=8 {
        let mut adapter = BootResidentGatewayAdapter::<_, 1>::for_test(
            ReadTransport { case, scratch: [0xff; 4096], clears: 0 },
            crate::lifecycle::BootGenerationId::new(3).unwrap(), 9);
        adapter.hivebase_workspace = Some(request.workspace);
        let mut copies = 0;
        let result = adapter.read_cache_page(request, 0, backing, 137..617, |bytes| {
            copies += 1;
            assert_eq!(bytes, &[0x91; 480]);
            if case == 8 { Err(KernelStatus::InvalidUserBuffer) } else { Ok(()) }
        });
        assert_eq!(result, if case == 0 { Ok(()) } else if case == 8 {
            Err(KernelStatus::InvalidUserBuffer)
        } else { Err(KernelStatus::WouldBlock) });
        assert_eq!(copies, usize::from(case == 0 || case == 8));
        assert!(adapter.work_page.iter().all(|b| *b == 0));
        assert!(adapter.transport.scratch.iter().all(|b| *b == 0));
        assert_eq!(adapter.transport.clears, 1);
        assert_eq!(adapter.request_slot, RequestSlot::Empty);
    }
}

pub(crate) fn exchange_ordinary_stack_materialization(
    page: crate::memory_control::OrdinaryInitialStackPage,
    mode: Mode,
) -> (Result<OrdinaryInitialStackBackingReceipt, WorkspaceMemoryExchangeFailure>, usize) {
    let request = page.request();
    let mut adapter = BootResidentGatewayAdapter::<_, 1>::for_test(
        Fixture { mode, calls: 0 }, BootGenerationId::new(request.boot_generation).unwrap(), 9,
    );
    adapter.hivebase_workspace = Some(request.workspace);
    let result = adapter.materialize_ordinary_initial_stack_page(page);
    assert_eq!(adapter.next_operation, 1);
    assert_eq!(adapter.request_slot, RequestSlot::Empty);
    (result, adapter.transport.calls)
}

pub(crate) fn exchange_ordinary_stack_release(
    release: crate::memory_control::initial_stack::OrdinaryInitialStackRelease,
    mode: Mode,
) -> (Result<OrdinaryInitialStackReleaseReceipt, WorkspaceMemoryExchangeFailure>, usize) {
    let request = release.preserve();
    let mut adapter = BootResidentGatewayAdapter::<_, 1>::for_test(
        Fixture { mode, calls: 0 }, BootGenerationId::new(request.boot_generation).unwrap(), 9,
    );
    adapter.hivebase_workspace = Some(request.workspace);
    let result = adapter.release_ordinary_initial_stack(release);
    assert_eq!(adapter.next_operation, 1);
    assert_eq!(adapter.request_slot, RequestSlot::Empty);
    (result, adapter.transport.calls)
}

// Same original transport fixture for the four exact reserve/commit steps preceding a page.
pub(crate) fn exchange_ordinary_stack_operation(
    action: WorkspaceMemoryAction, request: MemoryOperationRequest, mode: Mode,
) -> (Result<MemoryOperationState, WorkspaceMemoryExchangeFailure>, usize) {
    let mut adapter = BootResidentGatewayAdapter::<_, 1>::for_test(
        Fixture { mode, calls: 0 }, BootGenerationId::new(request.boot_generation).unwrap(), 9,
    );
    adapter.hivebase_workspace = Some(request.workspace);
    let result = adapter.exchange_workspace_memory(action, request);
    (result, adapter.transport.calls)
}

pub(crate) fn exchange_ordinary_stack_cleanup(
    action: WorkspaceMemoryAction, request: MemoryOperationRequest, mode: Mode,
) -> (Result<OrdinaryInitialStackCleanupReceipt, WorkspaceMemoryExchangeFailure>,usize) {
    let mut adapter = BootResidentGatewayAdapter::<_,1>::for_test(Fixture {mode,calls:0},
        crate::lifecycle::BootGenerationId::new(request.boot_generation).unwrap(),9);
    adapter.hivebase_workspace = Some(request.workspace);
    let result = adapter.exchange_ordinary_initial_stack_cleanup(action,request);
    (result,adapter.transport.calls)
}
