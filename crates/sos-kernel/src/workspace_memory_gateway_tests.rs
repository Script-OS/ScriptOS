use super::*;
use shared::workspace_memory_gateway::{
    MappingIdentity, MemoryMethod, MemoryObjectIdentity, MemoryOperationRequest,
    MemoryOperationState, PageRange, WorkspaceMemoryAction, WorkspaceMemoryPage,
    WorkspaceMemoryStatus,
};

#[derive(Clone, Copy)]
pub(crate) enum Mode {
    Materialized(shared::workspace_memory_gateway::WorkspaceResidentPage),
    DriftPageIndex,
    Prepared,
    Committed,
    Aborted,
    Reject,
    Uncertain,
    Fatal,
    BadDigest,
    WrongCorrelation,
    WrongAction,
    EchoRequest,
    DriftOperation,
    DriftRange,
    DriftIdentity,
}
struct Fixture {
    mode: Mode,
    calls: usize,
}
impl BootResidentExchangeTransport for Fixture {
    fn publish_scratch(
        &mut self,
        _: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), KernelStatus> {
        panic!("old resident protocol must not be used")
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
            Mode::Materialized(backing) => {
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
                    Mode::DriftRange => 128 + 72,
                    _ => 128 + 40,
                };
                page[offset] ^= 1;
                resign(page);
                Ok(())
            }
            Mode::Reject => {
                *page = WorkspaceMemoryPage::response(sent, WorkspaceMemoryStatus::Conflict, None)
                    .unwrap()
                    .encode()
                    .unwrap();
                Ok(())
            }
            Mode::Prepared | Mode::Committed | Mode::Aborted => {
                let state = match self.mode {
                    Mode::Prepared => MemoryOperationState::Prepared,
                    Mode::Committed => MemoryOperationState::Committed,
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
    page[64..96].fill(0);
    let mut h = blake3::Hasher::new();
    h.update(shared::workspace_memory_gateway::WORKSPACE_MEMORY_GATEWAY_DIGEST_DOMAIN);
    h.update(&page[..64]);
    h.update(&[0; 32]);
    h.update(&page[96..]);
    page[64..96].copy_from_slice(h.finalize().as_bytes());
    // These are structurally valid HS responses. The adapter must reject exact tuple drift,
    // not merely fail the codec's owner/phase/digest validation.
    let response = WorkspaceMemoryPage::parse_digest_verified(page).unwrap();
    assert_eq!(response.owner(), ResidentGatewayOwner::HiveBase);
    assert_eq!(response.status(), WorkspaceMemoryStatus::Success);
    assert!(matches!(
        response.state(),
        Some(MemoryOperationState::Prepared | MemoryOperationState::Committed)
    ));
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
    if sent.action() == WorkspaceMemoryAction::Materialize {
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
