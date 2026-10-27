extern crate std;

use super::*;
use crate::{
    boot_resident_gateway::BootResidentTransportFailure, fault::ResidentCapabilityKey,
    lifecycle::BootGenerationId,
};
use shared::{
    device_gateway::WorkspaceResourceIdentity,
    kernel_abi::HandleType,
    package_catalog_service::NodePublication,
    package_manifest::{ObjectKind, OBJECT_HASH_DOMAIN},
    sealed_object::PERMISSION_READ,
    workspace_memory_gateway::{
        MappingIdentity, MemoryObjectIdentity, PageRange, WorkspaceMemoryPage,
        WorkspaceMemoryStatus, WorkspaceResidentPage, WORKSPACE_MEMORY_RESIDENT_BASE,
    },
};
use std::{cell::RefCell, rc::Rc, vec::Vec};

fn creation(virtual_id: u64, cache_id: u64, object_slot: u32, bytes: &[u8]) -> Creation {
    let mut hash = blake3::Hasher::new();
    hash.update(OBJECT_HASH_DOMAIN);
    hash.update(&(bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
    let content = ContentBinding {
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
        byte_length: bytes.len() as u64,
        maximum_permissions: PERMISSION_READ,
    };
    let virtual_reservation = MemoryOperationRequest {
        operation_id: virtual_id,
        machine_policy_epoch: 11,
        boot_generation: 3,
        logical_workspace_id: 17,
        logical_workspace_generation: 19,
        workspace: WorkspaceResourceIdentity::new(23, 29).unwrap(),
        object: MemoryObjectIdentity {
            slot: object_slot,
            generation: 37,
        },
        mapping: MappingIdentity {
            id: object_slot as u64 + 41,
            epoch: 43,
        },
        range: PageRange {
            base_page: 0,
            page_count: content.page_count(),
        },
        method: MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    };
    Creation {
        producer: SourceProducerKey {
            boot_generation: 3,
            control: ObjectRef::new(HandleType::MemoryControl, 0, 7).unwrap(),
            control_epoch: 11,
            process: ObjectRef::new(HandleType::Process, 1, 9).unwrap(),
            lifecycle_epoch: 13,
            operation_id: cache_id,
        },
        keeper: PackageKeeper {
            process: ObjectRef::new(HandleType::Process, 7, 9).unwrap(),
            lifecycle_epoch: LifecycleEpoch::new(13).unwrap(),
        },
        content,
        virtual_reservation,
        residency: MemoryOperationRequest {
            operation_id: cache_id,
            method: MemoryMethod::CacheResident { execute: false },
            ..virtual_reservation
        },
    }
}

fn begin<const S: usize, const H: usize>(
    owner: &mut SealedObjects<S>,
    table: &mut crate::capability::HandleTable<H>,
    creation: Creation,
) -> Result<SourceId, KernelStatus> {
    if let Some(id) = owner.find_creation(creation)? {
        return Ok(id);
    }
    let reservation = table.reserve_source_handle(creation.producer)?;
    match owner.begin(creation, reservation) {
        Ok(id) => Ok(id),
        Err((status, token)) => {
            table.cancel_source_handle_reservation(token);
            Err(status)
        }
    }
}

fn retire<const S: usize, const H: usize>(
    owner: &mut SealedObjects<S>,
    table: &mut crate::capability::HandleTable<H>,
    id: SourceId,
) -> Result<(), KernelStatus> {
    owner.preflight_cancelled_reservation(id, table)?;
    if let Some(token) = owner.cancelled_reservation(id)? {
        table.cancel_source_handle_reservation(token);
    }
    owner.retire(id)
}

fn pages<const P: usize>() -> ResidentPageAuthority<P, 1> {
    ResidentPageAuthority::new(ResidentCapabilityKey::for_test())
}

#[cfg(feature = "c4-memory-import")]
fn source_mm_import_fixture() -> std::vec::Vec<u64> {
    use shared::boot_memory_import::*;
    let size = expected_stream_words(1, 1, 1, 0).unwrap();
    let mut words = std::vec![0u64; size];
    let package_role =
        shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[shared::system_boot::PACKAGE_ROOT_INDEX];
    let pack = |low: u32, high: u32| u64::from(low) | (u64::from(high) << 32);
    let digest = |words: &mut [u64], start: usize, byte: u8| {
        for word in &mut words[start..start + 4] {
            *word = u64::from_le_bytes([byte; 8]);
        }
    };
    words[0] = BOOT_MEMORY_IMPORT_STREAM_MAGIC;
    words[1] = u64::from(BOOT_MEMORY_IMPORT_STREAM_REVISION);
    words[2] = size as u64;
    words[3] = pack(1, 1);
    words[4] = pack(1, 0);
    words[5] = 7;
    words[6] = 9;
    digest(&mut words, 7, 0x11);
    words[11] = pack(1, 1);
    words[12] = 2;
    words[13] = 2;
    digest(&mut words, 14, 0x22);
    BootMemoryImportPolicy {
        machine_policy_epoch: 1,
        system_workspace_id: 3,
        workspace_generation: 1,
        boot_service_set_policy_digest: [0x23; 32],
        workspace_limits: shared::resource_policy::MemoryPageLimits {
            virtual_pages: 128,
            preserve_pages: 128,
            resident_pages: 128,
        },
        reserves: shared::boot_policy::MachineMemoryReserves {
            machine_pages: 1,
            workspace_pages: 1,
            pager_pages: 1,
            reclaim_pages: 1,
        },
    }
    .encode(&mut words[24..38])
    .unwrap();

    let root_start = BOOT_MEMORY_IMPORT_HEADER_WORDS;
    words[root_start..root_start + 3].copy_from_slice(&[
        1,
        0,
        BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS as u64,
    ]);
    let root = &mut words[root_start + 3..root_start + 3 + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS];
    root[1] = package_role;
    root[2] = pack(3, 1);
    root[3] = 1;
    root[4] = 0x4000;
    root[5] = 0x4000_0000;
    digest(root, 6, 0x61);
    root[10] = 1;
    root[11] = pack(0, 1);
    digest(root, 12, 0x62);
    root[16..19].copy_from_slice(&[128, 128, 128]);

    let object_start = root_start + 3 + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS;
    words[object_start..object_start + 3].copy_from_slice(&[
        2,
        0,
        BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS as u64,
    ]);
    let object =
        &mut words[object_start + 3..object_start + 3 + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS];
    object[0] = 7;
    object[2] = pack(0, 1);
    object[3] = 1;
    object[4] = 1;
    object[5] = 1;
    object[6] = 3;
    object[7..12].copy_from_slice(&[2, 7, 2, 3, 4]);
    object[9] = package_role;
    object[12] = 0b11 << 16;
    object[13] = 1;
    object[14] = 0x4000;
    object[15] = 4096;
    object[16] = 4096;
    object[26] = 1;
    object[27] = 1;
    object[28] = pack(0, 1);
    object[31] = 1;
    object[32] = 3;
    object[33..38].copy_from_slice(&[2, 7, 2, 3, 4]);
    object[35] = package_role;
    object[38] = 0b11;
    object[39] = 0x4000;
    object[40] = 4096;
    object[42] = 4096;
    object[45] = pack(3, 1);

    let page_start = object_start + 3 + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS;
    words[page_start..page_start + 3].copy_from_slice(&[
        3,
        0,
        BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS as u64,
    ]);
    let page = &mut words[page_start + 3..];
    page[2] = 0x4000;
    page[3] = 7;
    page[4] = 9;
    page[7] = pack(0, 1);
    page[8] = 71;
    page[9] = 72;
    digest(page, 10, 0x73);
    page[14] = 1;
    let transfer = compute_transfer_digest(&words);
    for (index, chunk) in transfer.chunks_exact(8).enumerate() {
        words[18 + index] = u64::from_le_bytes(chunk.try_into().unwrap());
    }
    BootMemoryImportStreamView::parse(&words).unwrap();
    words
}

pub(crate) struct TransportState {
    pub(crate) calls: Vec<(WorkspaceMemoryAction, u64)>,
    pub(crate) fail: Option<(WorkspaceMemoryAction, u64)>,
    reject: Option<(WorkspaceMemoryAction, u64, WorkspaceMemoryStatus)>,
    scratch: [u8; 4096],
    resident_base: u64,
    pub(crate) unique_operation_backing: bool,
}
impl Default for TransportState {
    fn default() -> Self {
        Self {
            calls: Vec::new(),
            fail: None,
            reject: None,
            scratch: [0; 4096],
            resident_base: WORKSPACE_MEMORY_RESIDENT_BASE,
            unique_operation_backing: false,
        }
    }
}
pub(crate) struct Transport(Rc<RefCell<TransportState>>);
impl BootResidentExchangeTransport for Transport {
    fn publish_scratch(&mut self, page: &[u8; 4096]) -> Result<(), KernelStatus> {
        self.0.borrow_mut().scratch.copy_from_slice(page);
        Ok(())
    }
    fn exchange_in_place(
        &mut self,
        _: &mut [u8; 4096],
    ) -> Result<(), BootResidentTransportFailure> {
        panic!("source uses the original workspace gateway");
    }
    fn exchange_workspace_memory_in_place(
        &mut self,
        page: &mut [u8; 4096],
    ) -> Result<(), BootResidentTransportFailure> {
        let sent = WorkspaceMemoryPage::parse_digest_verified(page).unwrap();
        let key = (sent.action(), sent.request_parts().operation_id);
        let mut state = self.0.borrow_mut();
        state.calls.push(key);
        if state.fail == Some(key) {
            state.fail = None;
            return Err(BootResidentTransportFailure::Uncertain);
        }
        if let Some((action, id, status)) = state.reject {
            if key == (action, id) {
                state.reject = None;
                *page = WorkspaceMemoryPage::response(sent, status, None)
                    .unwrap()
                    .encode()
                    .unwrap();
                return Ok(());
            }
        }
        let operation_state = match sent.action() {
            WorkspaceMemoryAction::Prepare => MemoryOperationState::Prepared,
            WorkspaceMemoryAction::Commit
            | WorkspaceMemoryAction::Write
            | WorkspaceMemoryAction::Materialize => MemoryOperationState::Committed,
            WorkspaceMemoryAction::Seal => MemoryOperationState::Sealed,
            WorkspaceMemoryAction::Abort => MemoryOperationState::Aborted,
            WorkspaceMemoryAction::Release => MemoryOperationState::Released,
            WorkspaceMemoryAction::Acknowledge => MemoryOperationState::Acknowledged,
            _ => panic!("unexpected action"),
        };
        if sent.action() == WorkspaceMemoryAction::Write {
            let n = sent.payload_bytes() as usize;
            assert_eq!(
                shared::workspace_memory_gateway::cache_page_write_digest(&state.scratch[..n]),
                sent.payload_digest()
            );
            assert!(state.scratch[n..].iter().all(|b| *b == 0));
        }
        let response = if sent.action() == WorkspaceMemoryAction::Materialize {
            WorkspaceMemoryPage::materialized_response(
                sent,
                WorkspaceResidentPage {
                    guest_physical_address: state.resident_base
                        + (sent.page_index()
                            + if state.unique_operation_backing {
                                sent.request_parts().operation_id
                            } else {
                                0
                            }) * 4096,
                    lease_epoch: 47,
                },
                operation_state,
            )
            .unwrap()
        } else {
            WorkspaceMemoryPage::response(
                sent,
                WorkspaceMemoryStatus::Success,
                Some(operation_state),
            )
            .unwrap()
        };
        *page = response.encode().unwrap();
        Ok(())
    }
}
fn gateway() -> (
    BootResidentGatewayAdapter<Transport, 1>,
    Rc<RefCell<TransportState>>,
) {
    let state = Rc::new(RefCell::new(TransportState::default()));
    let mut gateway = BootResidentGatewayAdapter::for_test(
        Transport(state.clone()),
        BootGenerationId::new(3).unwrap(),
        9,
    );
    gateway.hivebase_workspace = Some(WorkspaceResourceIdentity::new(23, 29).unwrap());
    (gateway, state)
}

pub(crate) fn death_fixture_gateway(
    generation: BootGenerationId,
    workspace: WorkspaceResourceIdentity,
) -> (
    BootResidentGatewayAdapter<Transport, 1>,
    Rc<RefCell<TransportState>>,
) {
    let state = Rc::new(RefCell::new(TransportState::default()));
    state.borrow_mut().resident_base += 2048 * 4096;
    let mut gateway = BootResidentGatewayAdapter::for_test(Transport(state.clone()), generation, 9);
    gateway.hivebase_workspace = Some(workspace);
    (gateway, state)
}

/// Finite real Source owner and HS adapter for the actual IPC Move transaction tests.
pub(crate) fn sealed_reply_fixture<const H: usize>(
    objects: &mut crate::objects::ObjectAuthority<2, 480>,
    table: &mut HandleTable<H>,
) -> (SourceId, shared::kernel_abi::RawHandle) {
    use security::{Deadline, GrantBounds, GrantCeiling, Rights};
    let original = creation(100, 101, 31, &[0x7a]);
    let token = table.reserve_source_handle(original.producer).unwrap();
    let id = objects
        .begin_source(original, token)
        .map_err(|(status, _)| status)
        .unwrap();
    let mut resident = pages::<1>();
    let (mut gateway, _) = gateway();
    objects
        .drive_source_cache(id, GatewayAction::Provision, &mut resident, &mut gateway)
        .unwrap();
    objects
        .drive_source_cache(
            id,
            GatewayAction::Write {
                page_index: 0,
                bytes: &[0x7a],
            },
            &mut resident,
            &mut gateway,
        )
        .unwrap();
    let grant = GrantCeiling::new(
        GrantBounds::new(
            Rights::from_bits(shared::sealed_object::SOURCE_RIGHT_READ),
            Deadline::new(100, 1),
            1,
            0,
        ),
        id.revocation(),
    );
    let raw = objects
        .seal_source_into(id, table, grant, &mut resident, &mut gateway)
        .unwrap();
    (id, raw)
}

fn snapshot<const S: usize>(owner: &SealedObjects<S>) -> Vec<std::string::String> {
    owner
        .slots
        .iter()
        .map(|slot| match slot {
            Slot::Vacant { next_generation } => std::format!("vacant/{next_generation}"),
            Slot::Retired => std::string::String::from("retired"),
            Slot::OrdinaryOutput(output) => std::format!("output/{:?}/{}/{:?}", output.creation, output.generation, output.phase),
            Slot::Occupied(s) => std::format!(
                "{:?}/{}/{:?}/{}/{}/{:?}/{:?}/{}/{:?}/{:?}",
                s.creation,
                s.generation,
                s.phase,
                s.references,
                s.cache.hashed_pages,
                s.cache.virtual_custody,
                s.cache.cache_custody,
                s.cache.cache_reserved,
                s.cache.object_hash.finalize(),
                s.business_custody
            ),
        })
        .collect()
}

#[test]
fn factory_identity_uses_the_public_generation_slot_order_and_rejects_unrepresentable_generation() {
    let id = SourceId {
        slot: 7,
        generation: 3,
    };
    assert_eq!(id.identity(), 0x0000_0003_0000_0007);
    assert_eq!(SourceId::from_identity(0x0000_0003_0000_0007), Ok(id));
    assert_eq!(
        SourceId::from_identity(0),
        Err(KernelStatus::InvalidDescriptor)
    );
    assert_eq!(
        SourceId::from_identity(7),
        Err(KernelStatus::InvalidDescriptor)
    );
    let generation = shared::kernel_abi::RawHandle::GENERATION_MASK + 1;
    assert_eq!(
        SourceId::from_identity(generation << 32 | 7),
        Err(KernelStatus::InvalidDescriptor)
    );
}

#[test]
fn factory_cancel_closes_only_its_local_lease_and_selected_keeper() {
    use crate::capability::ObjectAccess;
    use security::{Deadline, GrantBounds, GrantCeiling, Rights};
    let mut table = HandleTable::<4>::new();
    let mut objects = crate::objects::ObjectAuthority::<2, 480>::new();
    let first = creation(100, 101, 31, &[0x7a]);
    let second = creation(102, 103, 32, &[0x7b]);
    let token = table.reserve_source_handle(first.producer).unwrap();
    let a = objects
        .begin_source(first, token)
        .map_err(|(status, _)| status)
        .unwrap();
    objects.register_source_business_custody(a).unwrap();
    let token = table.reserve_source_handle(second.producer).unwrap();
    let b = objects
        .begin_source(second, token)
        .map_err(|(status, _)| status)
        .unwrap();
    let mut resident = pages::<1>();
    let (mut gateway, state) = gateway();
    objects
        .drive_source_cache(a, GatewayAction::Provision, &mut resident, &mut gateway)
        .unwrap();
    objects
        .drive_source_cache(
            a,
            GatewayAction::Write {
                page_index: 0,
                bytes: &[0x7a],
            },
            &mut resident,
            &mut gateway,
        )
        .unwrap();
    let grant = GrantCeiling::new(
        GrantBounds::new(
            Rights::from_bits(shared::sealed_object::SOURCE_RIGHT_READ),
            Deadline::new(100, 1),
            1,
            0,
        ),
        a.revocation(),
    );
    let raw = objects
        .seal_source_into(a, &mut table, grant, &mut resident, &mut gateway)
        .unwrap();
    let before = table.snapshot_id();
    assert_eq!(
        objects.cancel_source_factory(a, &mut HandleTable::<4>::new()),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(table.snapshot_id(), before);
    assert_eq!(
        objects.source_factory_state(a),
        Ok(shared::memory_service::MmSourceFactoryState::Sealed)
    );
    objects.retain(a.object()).unwrap();
    let duplicate = table.issue(a.object(), grant).unwrap();
    assert_eq!(
        objects.cancel_source_factory(a, &mut table),
        Err(KernelStatus::WouldBlock)
    );
    table.close(duplicate, &mut objects).unwrap();
    objects.cancel_source_factory(a, &mut table).unwrap();
    assert_eq!(
        table.resolve(raw, HandleType::Source, Rights::NONE),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(
        objects.source_factory_state(b),
        Ok(shared::memory_service::MmSourceFactoryState::Building)
    );
    assert_eq!(objects.source_creation(b), Ok(second));
    state.borrow_mut().fail = Some((WorkspaceMemoryAction::Release, 101));
    assert!(objects
        .drive_source_cache(a, GatewayAction::Close, &mut resident, &mut gateway)
        .is_err());
    assert_eq!(
        objects.source_factory_state(a),
        Ok(shared::memory_service::MmSourceFactoryState::Closing)
    );
    state.borrow_mut().fail = None;
    objects
        .drive_source_cache(a, GatewayAction::Close, &mut resident, &mut gateway)
        .unwrap();
    objects.cancel_source_factory(a, &mut table).unwrap();
    assert_eq!(
        objects.source_factory_state(a),
        Ok(shared::memory_service::MmSourceFactoryState::Closed)
    );
    assert!(objects.source_business_pending(a).unwrap());
    assert_eq!(
        objects.source_factory_state(b),
        Ok(shared::memory_service::MmSourceFactoryState::Building)
    );
}

#[test]
fn unused_source_cache_evicts_after_last_consumer_and_waits_for_physical_ack() {
    use security::{Deadline, GrantBounds, GrantCeiling, Rights};
    use shared::memory_service::MmSourceFactoryState as State;
    let mut table = HandleTable::<2>::new();
    let mut objects = crate::objects::ObjectAuthority::<2, 480>::new();
    let original = creation(100, 101, 31, &[0x7a]);
    let token = table.reserve_source_handle(original.producer).unwrap();
    let id = objects.begin_source(original, token).map_err(|(status, _)| status).unwrap();
    objects.register_source_business_custody(id).unwrap();
    let mut resident = pages::<1>();
    let (mut gateway, state) = gateway();
    objects.drive_source_cache(id, GatewayAction::Provision, &mut resident, &mut gateway).unwrap();
    objects.drive_source_cache(id, GatewayAction::Write { page_index: 0, bytes: &[0x7a] },
        &mut resident, &mut gateway).unwrap();
    let grant = GrantCeiling::new(GrantBounds::new(
        Rights::from_bits(shared::sealed_object::SOURCE_RIGHT_READ), Deadline::new(100, 1), 1, 0),
        id.revocation());
    let raw = objects.seal_source_into(id, &mut table, grant, &mut resident, &mut gateway).unwrap();
    // Absence from MM's table cannot stand in for the original public/result-escrow refcount.
    assert_eq!(objects.evict_unused_source_cache(id, &mut HandleTable::<2>::new()), Ok(false));
    let duplicate = table.duplicate(raw, grant.bounds, &mut objects).unwrap();
    table.close(raw, &mut objects).unwrap();
    assert_eq!(objects.evict_unused_source_cache(id, &mut table), Ok(false));
    assert_eq!(objects.source_factory_state(id), Ok(State::Sealed));
    let calls = state.borrow().calls.len();
    table.close(duplicate, &mut objects).unwrap();
    assert_eq!(state.borrow().calls.len(), calls);
    assert_eq!(objects.evict_unused_source_cache(id, &mut table), Ok(true));
    assert_eq!(objects.source_factory_state(id), Ok(State::Closing));
    assert_eq!(objects.acknowledge_source_business(id), Err(KernelStatus::WrongState));
    state.borrow_mut().fail = Some((WorkspaceMemoryAction::Release, 101));
    assert!(matches!(objects.drive_source_cache(id, GatewayAction::Close, &mut resident, &mut gateway),
        Err(WorkspaceMemoryExchangeFailure::Uncertain)));
    assert_eq!(objects.source_factory_state(id), Ok(State::Closing));
    assert_eq!(objects.acknowledge_source_business(id), Err(KernelStatus::WrongState));
    objects.drive_source_cache(id, GatewayAction::Close, &mut resident, &mut gateway).unwrap();
    assert_eq!(objects.source_factory_state(id), Ok(State::Closed));
    assert!(objects.source_business_pending(id).unwrap());
    objects.acknowledge_source_business(id).unwrap();
    assert_eq!(objects.evict_unused_source_cache(id, &mut table), Ok(false));
}

#[test]
fn business_ack_replay_retains_original_closed_owner_and_reserved_token() {
    let mut table = crate::capability::HandleTable::<2>::new();
    let mut owner = SealedObjects::<2>::new();
    let original = creation(100, 101, 31, &[0x7a]);
    let id = begin(&mut owner, &mut table, original).unwrap();
    owner.register_business_custody(id).unwrap();
    assert_eq!(
        owner.acknowledge_business(id),
        Err(KernelStatus::WrongState)
    );
    owner.cancel_build(id).unwrap();
    let (mut gateway, state) = gateway();
    owner
        .drive(id, GatewayAction::Close, &mut pages::<1>(), &mut gateway)
        .unwrap();
    assert!(state.borrow().calls.is_empty());
    assert_eq!(
        owner.source(id).unwrap().business_custody,
        BusinessCustody::Waiting
    );
    assert!(owner.next_closure().is_none());
    assert_eq!(owner.retire(id), Err(KernelStatus::WrongState));

    let table_before = table.snapshot_id();
    // The original ACK commits; its caller may lose the result and retry the same SourceId.
    owner.acknowledge_business(id).unwrap();
    let acknowledged = snapshot(&owner);
    owner.acknowledge_business(id).unwrap();
    assert_eq!(snapshot(&owner), acknowledged);
    assert_eq!(
        owner.source(id).unwrap().business_custody,
        BusinessCustody::Acknowledged
    );
    assert_eq!(owner.creation(id), Ok(original));
    assert!(owner.business_pending(id).unwrap());
    assert!(owner.next_closure().is_none());
    assert_eq!(owner.retire(id), Err(KernelStatus::WrongState));
    assert_eq!(table.snapshot_id(), table_before);
    assert!(owner.source(id).unwrap().reservation.is_some());
    assert_eq!(
        owner.preflight_cancelled_reservation(id, &table),
        Err(KernelStatus::WrongState)
    );
    assert!(matches!(
        owner.cancelled_reservation(id),
        Err(KernelStatus::WrongState)
    ));
    assert!(owner.source(id).unwrap().reservation.is_some());
    assert_eq!(
        owner.acknowledge_business(SourceId {
            generation: id.generation + 1,
            ..id
        }),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(snapshot(&owner), acknowledged);

    // A vacant metadata slot is not an ACK receipt; rejection of a colliding admission
    // cannot retire A. The live joint admission must supply its own complete fence.
    assert_eq!(
        begin(&mut owner, &mut table, creation(101, 102, 32, &[0x7b])),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(snapshot(&owner), acknowledged);
    assert_eq!(table.snapshot_id(), table_before);
    assert!(!owner.generation_complete(3));
}

#[test]
fn factory_birth_fences_ack_retirement_after_both_original_capacities_and_table_snapshot() {
    use security::{Deadline, GrantBounds, GrantCeiling, Rights};
    let mut table = crate::capability::HandleTable::<2>::new();
    let mut owner = SealedObjects::<2>::new();
    let original = creation(100, 101, 31, &[0x7a]);
    let id = begin(&mut owner, &mut table, original).unwrap();
    owner.register_business_custody(id).unwrap();
    owner.cancel_build(id).unwrap();
    let (mut gateway, _) = gateway();
    owner
        .drive(id, GatewayAction::Close, &mut pages::<1>(), &mut gateway)
        .unwrap();
    let next = creation(102, 103, 32, &[0x7b]);
    assert!(matches!(
        owner.prepare_factory_birth(next, &table),
        Err(KernelStatus::WouldBlock)
    ));
    owner.acknowledge_business(id).unwrap();
    let before = snapshot(&owner);
    let table_before = table.snapshot_id();
    for invalid in [
        Creation {
            content: ContentBinding {
                byte_length: 0,
                ..next.content
            },
            ..next
        },
        creation(101, 102, 32, &[0x7b]),
    ] {
        assert!(owner.prepare_factory_birth(invalid, &table).is_err());
        assert_eq!(snapshot(&owner), before);
        assert_eq!(table.snapshot_id(), table_before);
    }
    let prepared = owner.prepare_factory_birth(next, &table).unwrap();
    let revocation = RevocationStamp::new(55, 1);
    table
        .issue(
            ObjectRef::new(HandleType::File, 55, 1).unwrap(),
            GrantCeiling::new(
                GrantBounds::new(Rights::from_bits(1), Deadline::new(100, 1), 1, 0),
                revocation,
            ),
        )
        .unwrap();
    assert_eq!(table.available(), 0);
    assert_eq!(
        owner.revalidate_factory_birth(&table, &prepared),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(snapshot(&owner), before);
    // The fresh proof can reclaim A's original unpublished token; no spare table slot is
    // manufactured, and B replaces the same original Source slot at its next generation.
    let prepared = owner.prepare_factory_birth(next, &table).unwrap();
    let next_id = owner.commit_factory_birth(&mut table, prepared);
    assert_eq!(
        next_id,
        SourceId {
            generation: id.generation + 1,
            ..id
        }
    );
    assert_eq!(owner.creation(id), Err(KernelStatus::StaleHandle));
    assert_eq!(
        owner.acknowledge_business(id),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(owner.creation(next_id), Ok(next));
    assert_eq!(
        owner.source(next_id).unwrap().business_custody,
        BusinessCustody::Waiting
    );
    assert_eq!(table.source_reservation_count(), 1);
    assert_eq!(table.available(), 0);
}

#[test]
fn factory_birth_cannot_spend_an_ack_fence_when_old_source_generation_is_exhausted() {
    let mut table = crate::capability::HandleTable::<1>::new();
    let mut owner = SealedObjects::<1>::new();
    owner.slots[0] = Slot::Vacant {
        next_generation: shared::kernel_abi::RawHandle::GENERATION_MASK as u32,
    };
    let id = begin(&mut owner, &mut table, creation(100, 101, 31, &[0x7a])).unwrap();
    owner.register_business_custody(id).unwrap();
    owner.cancel_build(id).unwrap();
    let (mut gateway, _) = gateway();
    owner
        .drive(id, GatewayAction::Close, &mut pages::<1>(), &mut gateway)
        .unwrap();
    owner.acknowledge_business(id).unwrap();
    let before = snapshot(&owner);
    let table_before = table.snapshot_id();
    assert!(matches!(
        owner.prepare_factory_birth(creation(102, 103, 32, &[0x7b]), &table),
        Err(KernelStatus::ResourceExhausted)
    ));
    assert_eq!(snapshot(&owner), before);
    assert_eq!(table.snapshot_id(), table_before);
    assert_eq!(table.source_reservation_count(), 1);
    assert_eq!(owner.creation(id).unwrap().producer.operation_id, 101);
}

#[test]
fn source_seal_adopts_original_slot_once_and_table_close_preserves_cache_keeper() {
    use crate::capability::{dispatch_source_meta, HandleTable, ObjectAccess};
    use crate::objects::ObjectAuthority;
    use security::{Deadline, GrantBounds, GrantCeiling, Rights};
    use shared::kernel_abi::{
        AbsoluteDeadline, CapInvokeControl, CapInvokeRequest, InvokeMode, META_OPERATION_CLOSE,
        META_OPERATION_DUPLICATE, META_OPERATION_RESTRICT,
    };
    let meta = |operation, target, descriptor| CapInvokeRequest {
        target,
        control: CapInvokeControl::new(operation, InvokeMode::Blocking, 0, 0).unwrap(),
        deadline: AbsoluteDeadline::new(0, 0),
        inline_words: [0; 2],
        descriptor,
    };
    let original = creation(100, 101, 31, &[0x7a]);
    for business in [false, true] {
        let mut table = HandleTable::<2>::new();
        let mut objects = ObjectAuthority::<2, 0>::new();
        let token = table.reserve_source_handle(original.producer).unwrap();
        let id = objects
            .begin_source(original, token)
            .map_err(|(status, _)| status)
            .unwrap();
        if business {
            objects.register_source_business_custody(id).unwrap();
        }
        let mut resident = pages::<2>();
        let (mut gateway, state) = gateway();
        objects
            .drive_source_cache(id, GatewayAction::Provision, &mut resident, &mut gateway)
            .unwrap();
        objects
            .drive_source_cache(
                id,
                GatewayAction::Write {
                    page_index: 0,
                    bytes: &[0x7a],
                },
                &mut resident,
                &mut gateway,
            )
            .unwrap();
        let grant = GrantCeiling::new(
            GrantBounds::new(
                Rights::from_bits(shared::sealed_object::SOURCE_RIGHT_READ),
                Deadline::new(100, 1),
                1,
                0,
            ),
            id.revocation(),
        );
        let before = table.snapshot_id();
        let calls = state.borrow().calls.len();
        let mut foreign = HandleTable::<2>::new();
        assert!(matches!(
            objects.seal_source_into(id, &mut foreign, grant, &mut resident, &mut gateway),
            Err(WorkspaceMemoryExchangeFailure::NotSent(
                KernelStatus::StalePermit
            ))
        ));
        let bad_grant = GrantCeiling {
            revocation: security::RevocationStamp::new(99, 1),
            ..grant
        };
        assert!(matches!(
            objects.seal_source_into(id, &mut table, bad_grant, &mut resident, &mut gateway),
            Err(WorkspaceMemoryExchangeFailure::NotSent(
                KernelStatus::OperationDenied
            ))
        ));
        assert_eq!(state.borrow().calls.len(), calls);
        assert_eq!(table.snapshot_id(), before);
        assert_eq!(
            objects.sealed_objects.source(id).unwrap().phase,
            Phase::Building
        );
        state.borrow_mut().fail = Some((WorkspaceMemoryAction::Seal, 101));
        assert!(matches!(
            objects.seal_source_into(id, &mut table, grant, &mut resident, &mut gateway),
            Err(WorkspaceMemoryExchangeFailure::Uncertain)
        ));
        assert_eq!(table.snapshot_id(), before);
        assert_eq!(table.pending(), 1);
        assert_eq!(objects.sealed_objects.source(id).unwrap().references, 0);
        let raw = objects
            .seal_source_into(id, &mut table, grant, &mut resident, &mut gateway)
            .unwrap();
        assert_eq!(raw.decode().unwrap().slot, 0);
        assert_eq!(raw.decode().unwrap().generation, 1);
        assert_eq!(table.pending(), 0);
        assert_eq!(
            table
                .resolve(raw, HandleType::Source, Rights::NONE)
                .unwrap()
                .object,
            id.object()
        );
        assert_eq!(objects.sealed_objects.source(id).unwrap().references, 2);
        assert!(objects.sealed_objects.source(id).unwrap().keeper_reference);
        let published = table.snapshot_id();
        let calls = state.borrow().calls.len();
        let sealed = snapshot(&objects.sealed_objects);
        assert!(matches!(
            objects.drive_source_cache(id, GatewayAction::Close, &mut resident, &mut gateway),
            Err(WorkspaceMemoryExchangeFailure::NotSent(KernelStatus::WrongState))
        ));
        assert_eq!(snapshot(&objects.sealed_objects), sealed);
        assert_eq!(table.snapshot_id(), published);
        assert_eq!(state.borrow().calls.len(), calls);
        assert!(matches!(
            objects.seal_source_into(id, &mut table, grant, &mut resident, &mut gateway),
            Err(WorkspaceMemoryExchangeFailure::NotSent(
                KernelStatus::WrongState
            ))
        ));
        assert_eq!(table.snapshot_id(), published);
        assert_eq!(state.borrow().calls.len(), calls);
        let duplicate = table.duplicate(raw, grant.bounds, &mut objects).unwrap();
        let before = table.snapshot_id();
        assert_eq!(
            dispatch_source_meta(
                &mut table,
                &mut objects,
                meta(META_OPERATION_CLOSE, raw, duplicate),
                Deadline::new(999, 9)
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(table.snapshot_id(), before);
        assert_eq!(objects.sealed_objects.source(id).unwrap().references, 3);
        assert_eq!(
            dispatch_source_meta(
                &mut table,
                &mut objects,
                meta(
                    META_OPERATION_CLOSE,
                    raw,
                    shared::kernel_abi::RawHandle::INVALID
                ),
                Deadline::new(999, 9)
            )
            .unwrap()
            .words,
            [KernelStatus::Success as u64, 0, 0, 0]
        );
        assert_eq!(objects.sealed_objects.source(id).unwrap().references, 2);
        assert!(objects.next_source_closure().is_none());
        assert_eq!(
            objects.preflight_final_reference_release(id.object(), 2),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            objects.preflight_final_reference_release(id.object(), 1),
            Ok(())
        );
        assert_eq!(
            dispatch_source_meta(
                &mut table,
                &mut objects,
                meta(
                    META_OPERATION_CLOSE,
                    raw,
                    shared::kernel_abi::RawHandle::INVALID
                ),
                Deadline::new(0, 0)
            ),
            Err(KernelStatus::StaleHandle)
        );
        assert!(!objects.close_source_keeper(PackageKeeper {
            lifecycle_epoch: LifecycleEpoch::new(14).unwrap(),
            ..original.keeper
        }));
        assert!(objects.close_source_keeper(original.keeper));
        assert!(!objects.close_source_keeper(original.keeper));
        assert_eq!(objects.sealed_objects.source(id).unwrap().references, 1);
        let waiting = snapshot(&objects.sealed_objects);
        let held_table = table.snapshot_id();
        let held_page = resident.cache_page(original.residency, 0).unwrap();
        let held_backing = resident.cache_backing(original.residency, 0).unwrap();
        for _ in 0..3 {
            // Keeper closure revoked use, but the real consumer's typed Close still owns
            // the remaining reference. Query's physical Close is a local wait, not fatal.
            assert!(matches!(
                objects.drive_source_cache(id, GatewayAction::Close, &mut resident, &mut gateway),
                Err(WorkspaceMemoryExchangeFailure::NotSent(KernelStatus::WouldBlock))
            ));
            assert_eq!(snapshot(&objects.sealed_objects), waiting);
            assert!(!objects.sealed_objects.source(id).unwrap().keeper_reference);
            assert_eq!(table.snapshot_id(), held_table);
            assert_eq!(resident.cache_page(original.residency, 0), Ok(held_page));
            assert_eq!(resident.cache_backing(original.residency, 0), Ok(held_backing));
            assert_eq!(state.borrow().calls.len(), calls);
            assert!(objects.next_source_closure().is_none());
        }
        assert!(objects.current_revocation(id.object()).is_err());
        let before = table.snapshot_id();
        for operation in [META_OPERATION_RESTRICT, META_OPERATION_DUPLICATE] {
            assert_eq!(
                dispatch_source_meta(
                    &mut table,
                    &mut objects,
                    meta(operation, duplicate, shared::kernel_abi::RawHandle::INVALID),
                    Deadline::new(50, 1)
                ),
                Err(KernelStatus::WrongState)
            );
            assert_eq!(table.snapshot_id(), before);
        }
        assert!(objects.next_source_closure().is_none());
        assert_eq!(
            dispatch_source_meta(
                &mut table,
                &mut objects,
                meta(
                    META_OPERATION_CLOSE,
                    duplicate,
                    shared::kernel_abi::RawHandle::INVALID
                ),
                Deadline::new(999, 9)
            )
            .unwrap()
            .words,
            [KernelStatus::Success as u64, 0, 0, 0]
        );
        assert_eq!(state.borrow().calls.len(), calls);
        assert_eq!(objects.sealed_objects.source(id).unwrap().references, 0);
        assert!(objects.current_revocation(id.object()).is_err());
        assert_eq!(objects.next_source_closure(), Some(id));
        assert_eq!(objects.retire_source(id), Err(KernelStatus::WrongState));
        state.borrow_mut().fail = Some((WorkspaceMemoryAction::Release, 101));
        assert!(matches!(
            objects.drive_source_cache(id, GatewayAction::Close, &mut resident, &mut gateway),
            Err(WorkspaceMemoryExchangeFailure::Uncertain)
        ));
        assert_eq!(objects.next_source_closure(), Some(id));
        assert!(!objects.source_generation_complete(3));
        objects
            .drive_source_cache(id, GatewayAction::Close, &mut resident, &mut gateway)
            .unwrap();
        if business {
            assert_eq!(objects.retire_source(id), Err(KernelStatus::WrongState));
            objects.acknowledge_source_business(id).unwrap();
            assert!(objects.next_source_closure().is_none());
            assert!(!objects.source_generation_complete(3));
            assert!(objects
                .sealed_objects
                .source(id)
                .unwrap()
                .reservation
                .is_none());
            let next = creation(102, 103, 32, &[0x7b]);
            let prepared = objects.prepare_source_factory_birth(next, &table).unwrap();
            let next_id = objects.commit_source_factory_birth(&mut table, prepared);
            assert_eq!(
                next_id,
                SourceId {
                    generation: id.generation + 1,
                    ..id
                }
            );
            assert_eq!(objects.source_creation(next_id), Ok(next));
            assert_eq!(
                objects.acknowledge_source_business(id),
                Err(KernelStatus::StaleHandle)
            );
        } else {
            objects.retire_source(id).unwrap();
            assert!(objects.source_generation_complete(3));
        }
        assert_eq!(
            objects.current_revocation(id.object()),
            Err(KernelStatus::StaleHandle)
        );
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn live_mm_recovery_joins_keeper_death_physical_close_and_business_ack() {
    use crate::capability::{dispatch_source_meta, HandleTable};
    use crate::objects::ObjectAuthority;
    use runtime_native::trap::{KernelCallError, KernelCallSuccess};
    use scriptos_system_services::mm_registry::MmBootRegistry;
    use security::{Deadline, GrantBounds, GrantCeiling, Rights};
    use shared::{
        boot_memory_import::BootMemoryImportStreamView,
        kernel_abi::{
            AbsoluteDeadline, CapInvokeControl, CapInvokeRequest, InvokeMode, RawHandle,
            ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind, META_OPERATION_CLOSE,
        },
        memory_control_source::{
            MemoryControlSourceAction as Action, MemoryControlSourceObservation,
        },
        memory_service::{
            MmSourceFactoryRequest as Request, MmSourceFactoryState as State,
            MmSystemMemoryRequestId,
        },
    };

    // The actual boot import parser and original MM registry establish this Package requester's
    // operation IDs. The Host bridge below uses the original kernel Source/HS owners; it does
    // not claim to run the RV64-only MemoryControl trap authentication.
    let words = source_mm_import_fixture();
    let mut mm = MmBootRegistry::<3, 3, 3>::new();
    mm.stage(BootMemoryImportStreamView::parse(&words).unwrap())
        .unwrap();
    mm.mark_ready().unwrap();
    let caller = ReceivedCallerIdentity {
        process_slot: 3,
        process_generation: 1,
        subject_kind: ReceivedSubjectKind::BootRoot,
        issuer_kind: ReceivedIssuerKind::BootServiceSet,
        subject_primary: 7,
        subject_role: shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS
            [shared::system_boot::PACKAGE_ROOT_INDEX],
        workspace_id: 3,
        workspace_generation: 1,
        package_instance_id: 4,
        issuer_revision: 7,
    };
    let binding = RawHandle::new(6, 1, HandleType::Buffer).unwrap();
    let begin = |number| Request::Begin {
        request: MmSystemMemoryRequestId::new(number).unwrap(),
        byte_length: 1,
        binding,
    };
    let mut table = HandleTable::<4>::new();
    let mut objects = ObjectAuthority::<3, 0>::new();
    let mut resident = pages::<3>();
    let (mut gateway, hs) = gateway();
    hs.borrow_mut().unique_operation_backing = true;
    let mut source_ids = [None; 2];
    let mut creations = [None; 2];
    let mut remaining_handle = RawHandle::INVALID;
    for (index, number) in [(0, 1), (1, 2)] {
        let operation = mm.prepare_source_factory(caller, begin(number)).unwrap();
        let mut source = creation(
            operation.virtual_operation(),
            operation.operation(),
            operation.object().slot,
            &[0x7a + index as u8],
        );
        source.virtual_reservation.object.generation = operation.object().generation;
        source.residency.object.generation = operation.object().generation;
        source.virtual_reservation.mapping.id = operation.mapping_id();
        source.residency.mapping.id = operation.mapping_id();
        if index == 1 {
            source.keeper.lifecycle_epoch = LifecycleEpoch::new(14).unwrap();
        }
        let reserved = table.reserve_source_handle(source.producer).unwrap();
        let id = objects
            .begin_source(source, reserved)
            .map_err(|(error, _)| error)
            .unwrap();
        objects.register_source_business_custody(id).unwrap();
        objects
            .drive_source_cache(id, GatewayAction::Provision, &mut resident, &mut gateway)
            .unwrap_or_else(|error| {
                panic!(
                    "source {index} provision {error:?}; calls={:?}",
                    hs.borrow().calls
                )
            });
        if index == 0 {
            objects
                .drive_source_cache(
                    id,
                    GatewayAction::Write {
                        page_index: 0,
                        bytes: &[0x7a],
                    },
                    &mut resident,
                    &mut gateway,
                )
                .unwrap();
            let grant = GrantCeiling::new(
                GrantBounds::new(
                    Rights::from_bits(shared::sealed_object::SOURCE_RIGHT_READ),
                    Deadline::new(100, 1),
                    1,
                    0,
                ),
                id.revocation(),
            );
            let handle = objects
                .seal_source_into(id, &mut table, grant, &mut resident, &mut gateway)
                .unwrap();
            let duplicate = table.duplicate(handle, grant.bounds, &mut objects).unwrap();
            remaining_handle = duplicate;
            assert_eq!(objects.source_factory_state(id), Ok(State::Sealed));
            let close = |target| CapInvokeRequest {
                target,
                control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0; 2],
                descriptor: RawHandle::INVALID,
            };
            // A consumer still owns one typed reference after keeper death.
            assert!(objects.close_source_keeper(source.keeper));
            dispatch_source_meta(
                &mut table,
                &mut objects,
                close(handle),
                Deadline::new(999, 9),
            )
            .unwrap();
            assert_eq!(objects.sealed_objects.source(id).unwrap().references, 1);
            // The remaining consumer closes later in the same test.
        }
        let observed = mm
            .observe_source_factory(
                operation,
                id.identity(),
                objects.source_factory_state(id).unwrap(),
            )
            .unwrap();
        assert!(!observed.settled());
        source_ids[index] = Some(id);
        creations[index] = Some(source);
    }
    let first = source_ids[0].unwrap();
    let second = source_ids[1].unwrap();
    let first_creation = creations[0].unwrap();
    let second_creation = creations[1].unwrap();
    assert_eq!(objects.source_factory_state(first), Ok(State::Closing));
    assert_eq!(objects.source_factory_state(second), Ok(State::Building));
    let held_page = resident.cache_page(first_creation.residency, 0).unwrap();
    let held_backing = resident.cache_backing(first_creation.residency, 0).unwrap();
    let calls_before = hs.borrow().calls.len();
    let first_operation = first_creation.residency.operation_id;
    let second_operation = second_creation.residency.operation_id;
    let mut selected = std::vec::Vec::new();
    for _ in 0..4 {
        mm.progress_pending_source(|control| {
            assert_eq!(control.action, Action::Query);
            selected.push(control.residency_operation);
            let id = if control.residency_operation == first_operation {
                first
            } else {
                second
            };
            assert_eq!(control.source_identity, id.identity());
            if id == first {
                assert!(matches!(
                    objects.drive_source_cache(
                        id,
                        GatewayAction::Close,
                        &mut resident,
                        &mut gateway
                    ),
                    Err(WorkspaceMemoryExchangeFailure::NotSent(
                        KernelStatus::WouldBlock
                    ))
                ));
                return Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
            }
            Ok(KernelCallSuccess {
                words: MemoryControlSourceObservation {
                    source_identity: id.identity(),
                    state: objects.source_factory_state(id).unwrap(),
                    source: None,
                }
                .words()
                .unwrap(),
            })
        })
        .unwrap();
    }
    assert_eq!(
        selected,
        [
            first_operation,
            second_operation,
            first_operation,
            second_operation
        ]
    );
    assert_eq!(
        resident.cache_page(first_creation.residency, 0),
        Ok(held_page)
    );
    assert_eq!(
        resident.cache_backing(first_creation.residency, 0),
        Ok(held_backing)
    );
    assert_eq!(hs.borrow().calls.len(), calls_before);
    assert_eq!(
        mm.prepare_source_factory(caller, begin(1))
            .unwrap()
            .settled(),
        false
    );
    assert_eq!(
        mm.prepare_source_factory(caller, begin(2))
            .unwrap()
            .settled(),
        false
    );

    assert_eq!(
        table
            .resolve(remaining_handle, HandleType::Source, Rights::NONE)
            .unwrap()
            .object,
        first.object()
    );
    dispatch_source_meta(
        &mut table,
        &mut objects,
        CapInvokeRequest {
            target: remaining_handle,
            control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                .unwrap(),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0; 2],
            descriptor: RawHandle::INVALID,
        },
        Deadline::new(999, 9),
    )
    .unwrap();
    assert_eq!(objects.sealed_objects.source(first).unwrap().references, 0);
    hs.borrow_mut().fail = Some((WorkspaceMemoryAction::Release, first_operation));
    let mut ack_sent = 0;
    let mut lost_ack_reply = true;
    macro_rules! progress {
        () => {
            mm.progress_pending_source(|control| {
                let id = if control.residency_operation == first_operation {
                    first
                } else {
                    second
                };
                assert_eq!(control.source_identity, id.identity());
                match control.action {
                    Action::Query => {
                        if id == first && objects.source_factory_state(id) == Ok(State::Closing) {
                            match objects.drive_source_cache(
                                id,
                                GatewayAction::Close,
                                &mut resident,
                                &mut gateway,
                            ) {
                                Ok(_) => {}
                                Err(WorkspaceMemoryExchangeFailure::NotSent(status)) => {
                                    return Err(KernelCallError::Kernel(status));
                                }
                                Err(WorkspaceMemoryExchangeFailure::Uncertain)
                                | Err(WorkspaceMemoryExchangeFailure::Rejected(_)) => {
                                    return Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
                                }
                            }
                        }
                    }
                    Action::Acknowledge => {
                        assert_eq!(id, first);
                        objects.acknowledge_source_business(id).unwrap();
                        ack_sent += 1;
                        if lost_ack_reply {
                            lost_ack_reply = false;
                            return Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
                        }
                    }
                    _ => panic!("recovery must use the original Query/ACK"),
                }
                Ok(KernelCallSuccess {
                    words: MemoryControlSourceObservation {
                        source_identity: id.identity(),
                        state: objects.source_factory_state(id).unwrap(),
                        source: None,
                    }
                    .words()
                    .unwrap(),
                })
            })
        };
    }
    // Unknown physical Release, a fair query of the other live Source, then exact Close.
    progress!().unwrap();
    assert_eq!(objects.source_factory_state(first), Ok(State::Closing));
    assert!(!mm
        .prepare_source_factory(caller, begin(1))
        .unwrap()
        .settled());
    progress!().unwrap();
    assert_eq!(objects.source_factory_state(second), Ok(State::Building));
    progress!().unwrap();
    assert_eq!(objects.source_factory_state(first), Ok(State::Closed));
    assert!(mm
        .prepare_source_factory(caller, begin(1))
        .unwrap()
        .awaits_terminal_ack());
    assert_eq!(ack_sent, 1);
    assert_eq!(objects.source_business_pending(first), Ok(true));
    progress!().unwrap(); // second remains live and fair
    progress!().unwrap(); // replay the same already-accepted ACK
    assert_eq!(ack_sent, 2);
    assert!(!mm
        .prepare_source_factory(caller, begin(1))
        .unwrap()
        .awaits_terminal_ack());
    assert_eq!(objects.source_factory_state(second), Ok(State::Building));
    assert_eq!(
        resident.cache_page(first_creation.residency, 0),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(
        resident.cache_backing(first_creation.residency, 0),
        Err(KernelStatus::StaleHandle)
    );
}

#[test]
fn cross_method_operation_collisions_are_atomic_in_every_retained_phase() {
    for (held_ids, proposed_ids) in [((100, 101), (101, 102)), ((100, 102), (99, 100))] {
        for phase in [Phase::Building, Phase::Closing, Phase::PhysicallyClosed] {
            let mut table = crate::capability::HandleTable::<32>::new();
            let mut owner = SealedObjects::<2>::new();
            let original = creation(held_ids.0, held_ids.1, 31, &[0x7a]);
            let id = begin(&mut owner, &mut table, original).unwrap();
            if phase != Phase::Building {
                owner.cancel_build(id).unwrap();
            }
            if phase == Phase::PhysicallyClosed {
                let (mut gateway, state) = gateway();
                owner
                    .drive(id, GatewayAction::Close, &mut pages::<1>(), &mut gateway)
                    .unwrap();
                assert!(state.borrow().calls.is_empty());
            }
            let before = snapshot(&owner);
            assert_eq!(
                begin(
                    &mut owner,
                    &mut table,
                    creation(proposed_ids.0, proposed_ids.1, 32, &[0x7b])
                ),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(snapshot(&owner), before);
            assert_eq!(
                begin(&mut owner, &mut table, original),
                if phase == Phase::Building {
                    Ok(id)
                } else {
                    Err(KernelStatus::AlreadyCompleted)
                }
            );
            assert_eq!(snapshot(&owner), before);
            let next = begin(&mut owner, &mut table, creation(200, 201, 33, &[0x7c])).unwrap();
            assert_eq!(
                next,
                SourceId {
                    slot: 1,
                    generation: 1
                }
            );
        }
    }
}

#[test]
fn in_place_initialization_writes_actual_slots_and_preserves_surrounding_storage() {
    struct Storage {
        before: u64,
        source: MaybeUninit<SealedObjects<2>>,
        after: u64,
    }
    let mut storage = Storage {
        before: 0x1234,
        source: MaybeUninit::uninit(),
        after: 0x5678,
    };
    SealedObjects::init_in_place(&mut storage.source);
    let mut table = crate::capability::HandleTable::<32>::new();
    let mut owner = unsafe { storage.source.assume_init() };
    assert_eq!((storage.before, storage.after), (0x1234, 0x5678));
    assert_eq!(
        begin(&mut owner, &mut table, creation(100, 101, 31, &[0x7a])).unwrap(),
        SourceId {
            slot: 0,
            generation: 1
        }
    );
    assert_eq!(
        begin(&mut owner, &mut table, creation(102, 103, 32, &[0x7b])).unwrap(),
        SourceId {
            slot: 1,
            generation: 1
        }
    );
    assert_eq!(
        begin(&mut owner, &mut table, creation(104, 105, 33, &[0x7c])),
        Err(KernelStatus::ResourceExhausted)
    );
}

#[test]
fn first_prepare_not_sent_closes_locally_but_uncertain_cache_prepare_retains_custody() {
    let original = creation(100, 101, 31, &[0x7a]);
    let mut table = crate::capability::HandleTable::<32>::new();
    let mut owner = SealedObjects::<1>::new();
    let id = begin(&mut owner, &mut table, original).unwrap();
    let mut resident = pages::<1>();
    let (mut gateway, state) = gateway();
    gateway.hivebase_workspace = None;
    assert!(matches!(
        owner.drive(id, GatewayAction::Provision, &mut resident, &mut gateway),
        Err(WorkspaceMemoryExchangeFailure::NotSent(
            KernelStatus::WrongState
        ))
    ));
    assert_eq!(
        owner.source(id).unwrap().cache.virtual_custody,
        BackingCustody::Unsent
    );
    owner.cancel_build(id).unwrap();
    owner
        .drive(id, GatewayAction::Close, &mut resident, &mut gateway)
        .unwrap();
    assert!(state.borrow().calls.is_empty());
    assert_eq!(owner.source(id).unwrap().phase, Phase::PhysicallyClosed);
    assert_eq!(
        resident.cache_page(original.residency, 0),
        Err(KernelStatus::StaleHandle)
    );
    retire(&mut owner, &mut table, id).unwrap();
    assert_eq!(owner.creation(id), Err(KernelStatus::StaleHandle));
    let next = begin(&mut owner, &mut table, original).unwrap();
    assert_eq!(next.generation, 2);
    gateway.hivebase_workspace = Some(original.residency.workspace);
    state.borrow_mut().fail = Some((WorkspaceMemoryAction::Prepare, 101));
    assert!(matches!(
        owner.drive(next, GatewayAction::Provision, &mut resident, &mut gateway),
        Err(WorkspaceMemoryExchangeFailure::Uncertain)
    ));
    let page = resident.cache_page(original.residency, 0).unwrap();
    gateway.hivebase_workspace = None;
    owner.cancel_build(next).unwrap();
    assert!(matches!(
        owner.drive(next, GatewayAction::Close, &mut resident, &mut gateway),
        Err(WorkspaceMemoryExchangeFailure::NotSent(
            KernelStatus::WrongState
        ))
    ));
    assert_eq!(
        owner.source(next).unwrap().cache.cache_custody,
        BackingCustody::Prepare
    );
    assert_eq!(
        owner.source(next).unwrap().cache.virtual_custody,
        BackingCustody::Committed
    );
    assert_eq!(resident.cache_page(original.residency, 0), Ok(page));
    assert_eq!(
        retire(&mut owner, &mut table, next),
        Err(KernelStatus::WrongState)
    );
    assert_eq!(
        state.borrow().calls,
        [
            (WorkspaceMemoryAction::Prepare, 100),
            (WorkspaceMemoryAction::Commit, 100),
            (WorkspaceMemoryAction::Prepare, 101)
        ]
    );
    gateway.hivebase_workspace = Some(original.residency.workspace);
    owner
        .drive(next, GatewayAction::Close, &mut resident, &mut gateway)
        .unwrap();
    assert_eq!(owner.source(next).unwrap().phase, Phase::PhysicallyClosed);
    assert!(state
        .borrow()
        .calls
        .contains(&(WorkspaceMemoryAction::Abort, 101)));
    assert!(!state
        .borrow()
        .calls
        .contains(&(WorkspaceMemoryAction::Commit, 101)));
}

#[test]
fn authenticated_prepare_absence_is_terminal_and_never_recreates_for_cleanup() {
    for operation in [100, 101] {
        for unknown in [false, true] {
            let original = creation(100, 101, 31, &[0x7a]);
            let mut table = crate::capability::HandleTable::<32>::new();
            let mut owner = SealedObjects::<1>::new();
            let id = begin(&mut owner, &mut table, original).unwrap();
            let mut resident = pages::<1>();
            let (mut gateway, state) = gateway();
            if unknown {
                state.borrow_mut().fail = Some((WorkspaceMemoryAction::Prepare, operation));
                assert!(matches!(
                    owner.drive(id, GatewayAction::Provision, &mut resident, &mut gateway),
                    Err(WorkspaceMemoryExchangeFailure::Uncertain)
                ));
            }
            state.borrow_mut().reject = Some((
                WorkspaceMemoryAction::Prepare,
                operation,
                WorkspaceMemoryStatus::ResourceExhausted,
            ));
            assert!(matches!(
                owner.drive(id, GatewayAction::Provision, &mut resident, &mut gateway),
                Err(WorkspaceMemoryExchangeFailure::Rejected(
                    WorkspaceMemoryStatus::ResourceExhausted
                ))
            ));
            let source = owner.source(id).unwrap();
            assert_eq!(source.phase, Phase::Closing);
            assert_eq!(
                if operation == 100 {
                    source.cache.virtual_custody
                } else {
                    source.cache.cache_custody
                },
                BackingCustody::Absent
            );
            let calls = state.borrow().calls.len();
            assert!(matches!(
                owner.drive(id, GatewayAction::Provision, &mut resident, &mut gateway),
                Err(WorkspaceMemoryExchangeFailure::NotSent(
                    KernelStatus::WrongState
                ))
            ));
            assert_eq!(state.borrow().calls.len(), calls);
            owner
                .drive(id, GatewayAction::Close, &mut resident, &mut gateway)
                .unwrap();
            assert_eq!(owner.source(id).unwrap().phase, Phase::PhysicallyClosed);
            assert!(!owner.source(id).unwrap().cache.cache_reserved);
            assert_eq!(
                resident.cache_page(original.residency, 0),
                Err(KernelStatus::StaleHandle)
            );
            assert!(state.borrow().calls[calls..]
                .iter()
                .all(|(_, id)| *id != operation));
            if operation == 100 {
                assert_eq!(state.borrow().calls.len(), calls);
            } else {
                assert_eq!(
                    &state.borrow().calls[calls..],
                    &[
                        (WorkspaceMemoryAction::Release, 100),
                        (WorkspaceMemoryAction::Acknowledge, 100)
                    ]
                );
            }
            assert_eq!(
                begin(&mut owner, &mut table, original),
                Err(KernelStatus::AlreadyCompleted)
            );
        }
    }
}

#[test]
fn ambiguous_stale_after_unknown_preserves_the_cache_until_real_absence_is_proven() {
    let original = creation(100, 101, 31, &[0x7a]);
    let mut table = crate::capability::HandleTable::<32>::new();
    let mut owner = SealedObjects::<1>::new();
    let id = begin(&mut owner, &mut table, original).unwrap();
    let mut resident = pages::<1>();
    let (mut gateway, state) = gateway();
    state.borrow_mut().fail = Some((WorkspaceMemoryAction::Prepare, 101));
    assert!(matches!(
        owner.drive(id, GatewayAction::Provision, &mut resident, &mut gateway),
        Err(WorkspaceMemoryExchangeFailure::Uncertain)
    ));
    let page = resident.cache_page(original.residency, 0).unwrap();
    owner.cancel_build(id).unwrap();
    state.borrow_mut().reject = Some((
        WorkspaceMemoryAction::Prepare,
        101,
        WorkspaceMemoryStatus::Stale,
    ));
    assert!(matches!(
        owner.drive(id, GatewayAction::Close, &mut resident, &mut gateway),
        Err(WorkspaceMemoryExchangeFailure::Rejected(
            WorkspaceMemoryStatus::Stale
        ))
    ));
    assert_eq!(owner.source(id).unwrap().phase, Phase::Closing);
    assert_eq!(
        owner.source(id).unwrap().cache.cache_custody,
        BackingCustody::Prepare
    );
    assert_eq!(resident.cache_page(original.residency, 0), Ok(page));
    assert_eq!(
        retire(&mut owner, &mut table, id),
        Err(KernelStatus::WrongState)
    );
    assert!(!state
        .borrow()
        .calls
        .contains(&(WorkspaceMemoryAction::Release, 100)));
    state.borrow_mut().reject = Some((
        WorkspaceMemoryAction::Prepare,
        101,
        WorkspaceMemoryStatus::ResourceExhausted,
    ));
    owner
        .drive(id, GatewayAction::Close, &mut resident, &mut gateway)
        .unwrap();
    assert_eq!(owner.source(id).unwrap().phase, Phase::PhysicallyClosed);
    assert_eq!(
        resident.cache_page(original.residency, 0),
        Err(KernelStatus::StaleHandle)
    );
}

#[test]
fn first_commit_not_sent_restores_prepared_and_cancellation_aborts_without_commit() {
    let original = creation(100, 101, 31, &[0x7a]);
    let mut table = crate::capability::HandleTable::<32>::new();
    let mut owner = SealedObjects::<1>::new();
    let id = begin(&mut owner, &mut table, original).unwrap();
    let (mut gateway, state) = gateway();
    let source = owner.source_mut(id).unwrap();
    source.cache.virtual_custody = BackingCustody::Prepare;
    resolve_prepare_or_commit(
        &mut source.cache.virtual_custody,
        original.virtual_reservation,
        &mut gateway,
    )
    .unwrap();
    gateway.hivebase_workspace = None;
    let mut resident = pages::<1>();
    assert!(matches!(
        owner.drive(id, GatewayAction::Provision, &mut resident, &mut gateway),
        Err(WorkspaceMemoryExchangeFailure::NotSent(
            KernelStatus::WrongState
        ))
    ));
    assert_eq!(
        owner.source(id).unwrap().cache.virtual_custody,
        BackingCustody::Prepared
    );
    owner.cancel_build(id).unwrap();
    gateway.hivebase_workspace = Some(original.residency.workspace);
    assert!(owner
        .drive(id, GatewayAction::Close, &mut pages::<1>(), &mut gateway)
        .is_err());
    // Use the actual retained RP reservation for closure; a different arena cannot cancel it.
    assert_eq!(owner.source(id).unwrap().phase, Phase::Closing);
    assert_eq!(
        state.borrow().calls,
        [(WorkspaceMemoryAction::Prepare, 100)]
    );
    owner
        .drive(id, GatewayAction::Close, &mut resident, &mut gateway)
        .unwrap();
    assert_eq!(owner.source(id).unwrap().phase, Phase::PhysicallyClosed);
    assert_eq!(
        state.borrow().calls,
        [
            (WorkspaceMemoryAction::Prepare, 100),
            (WorkspaceMemoryAction::Abort, 100),
            (WorkspaceMemoryAction::Acknowledge, 100)
        ]
    );
}

#[test]
fn actual_write_intent_hashes_prefix_once_and_last_reference_waits_for_both_acks() {
    let body = std::vec![0x7a; 4096 + 7];
    let original = creation(100, 101, 31, &body);
    let mut table = crate::capability::HandleTable::<32>::new();
    let mut owner = SealedObjects::<1>::new();
    let id = begin(&mut owner, &mut table, original).unwrap();
    let mut resident = pages::<2>();
    let (mut gateway, state) = gateway();
    owner
        .drive(id, GatewayAction::Provision, &mut resident, &mut gateway)
        .unwrap();
    let before = snapshot(&owner);
    assert!(matches!(
        owner.drive(
            id,
            GatewayAction::Write {
                page_index: 1,
                bytes: &body[4096..]
            },
            &mut resident,
            &mut gateway
        ),
        Err(WorkspaceMemoryExchangeFailure::NotSent(
            KernelStatus::OperationDenied
        ))
    ));
    assert_eq!(snapshot(&owner), before);
    state.borrow_mut().fail = Some((WorkspaceMemoryAction::Write, 101));
    assert!(matches!(
        owner.drive(
            id,
            GatewayAction::Write {
                page_index: 0,
                bytes: &body[..4096]
            },
            &mut resident,
            &mut gateway
        ),
        Err(WorkspaceMemoryExchangeFailure::Uncertain)
    ));
    assert_eq!(owner.source(id).unwrap().cache.hashed_pages, 1);
    let hash = owner.source(id).unwrap().cache.object_hash.finalize();
    let changed = [0x7b; 4096];
    assert!(matches!(
        owner.drive(
            id,
            GatewayAction::Write {
                page_index: 0,
                bytes: &changed
            },
            &mut resident,
            &mut gateway
        ),
        Err(WorkspaceMemoryExchangeFailure::NotSent(
            KernelStatus::OperationDenied
        ))
    ));
    assert_eq!(owner.source(id).unwrap().cache.object_hash.finalize(), hash);
    assert!(owner
        .drive(id, GatewayAction::Seal, &mut resident, &mut gateway)
        .is_err());
    owner
        .drive(
            id,
            GatewayAction::Write {
                page_index: 0,
                bytes: &body[..4096],
            },
            &mut resident,
            &mut gateway,
        )
        .unwrap();
    assert_eq!(owner.source(id).unwrap().cache.object_hash.finalize(), hash);
    assert!(owner
        .drive(
            id,
            GatewayAction::Write {
                page_index: 1,
                bytes: &[0x7a; 8]
            },
            &mut resident,
            &mut gateway
        )
        .is_err());
    owner
        .drive(
            id,
            GatewayAction::Write {
                page_index: 1,
                bytes: &body[4096..],
            },
            &mut resident,
            &mut gateway,
        )
        .unwrap();
    let owned = owner
        .drive(id, GatewayAction::Seal, &mut resident, &mut gateway)
        .unwrap()
        .unwrap();
    assert_eq!(owned.id, id);
    assert_eq!(owner.observation(id).unwrap().content, original.content);
    let calls = state.borrow().calls.len();
    assert!(matches!(
        owner.drive(id, GatewayAction::Seal, &mut resident, &mut gateway),
        Err(WorkspaceMemoryExchangeFailure::NotSent(
            KernelStatus::AlreadyCompleted
        ))
    ));
    assert_eq!(state.borrow().calls.len(), calls);
    owner.retain(id).unwrap();
    owner.release(id);
    owner.close_keeper(original.keeper);
    assert_eq!(owner.retain(id), Err(KernelStatus::WrongState));
    assert_eq!(owner.observation(id), Err(KernelStatus::WrongState));
    owner.preflight_release(id, 1).unwrap();
    owner.release(id);
    state.borrow_mut().fail = Some((WorkspaceMemoryAction::Acknowledge, 101));
    assert!(matches!(
        owner.drive(id, GatewayAction::Close, &mut resident, &mut gateway),
        Err(WorkspaceMemoryExchangeFailure::Uncertain)
    ));
    assert_eq!(
        retire(&mut owner, &mut table, id),
        Err(KernelStatus::WrongState)
    );
    assert!(resident
        .reserved_cache_operation(original.residency)
        .is_ok());
    assert!(!state
        .borrow()
        .calls
        .contains(&(WorkspaceMemoryAction::Release, 100)));
    state.borrow_mut().fail = Some((WorkspaceMemoryAction::Acknowledge, 100));
    assert!(matches!(
        owner.drive(id, GatewayAction::Close, &mut resident, &mut gateway),
        Err(WorkspaceMemoryExchangeFailure::Uncertain)
    ));
    assert!(resident
        .reserved_cache_operation(original.residency)
        .is_err());
    assert_eq!(
        retire(&mut owner, &mut table, id),
        Err(KernelStatus::WrongState)
    );
    owner
        .drive(id, GatewayAction::Close, &mut resident, &mut gateway)
        .unwrap();
    assert_eq!(owner.source(id).unwrap().phase, Phase::PhysicallyClosed);
    let calls = state.borrow().calls.len();
    owner
        .drive(id, GatewayAction::Close, &mut resident, &mut gateway)
        .unwrap();
    assert_eq!(state.borrow().calls.len(), calls);
    table
        .validate_source_handle_reservation(&owned.reservation)
        .unwrap();
    table.cancel_source_handle_reservation(owned.reservation);
    assert!(table.is_quiescent());
    retire(&mut owner, &mut table, id).unwrap();
    assert_eq!(owner.creation(id), Err(KernelStatus::StaleHandle));
}

#[test]
fn source_observation_uses_current_owned_grant_and_never_changes_original_custody() {
    use crate::capability::{HandleTable, ObjectAccess};
    use crate::objects::ObjectAuthority;
    use security::{Deadline, Rights};
    use shared::kernel_abi::{AbsoluteDeadline, CapInvokeControl, CapInvokeRequest, InvokeMode, RawHandle};
    let read = |target| CapInvokeRequest {
        target,
        control: CapInvokeControl::new(shared::sealed_object::SOURCE_OPERATION_READ_OBSERVATION,
            InvokeMode::Blocking, 2, 0).unwrap(),
        deadline: AbsoluteDeadline::new(200, 1),
        inline_words: [0x4000, shared::sealed_object::OBSERVATION_BYTES as u64],
        descriptor: RawHandle::INVALID,
    };
    let mut objects = ObjectAuthority::<2, 480>::new();
    let mut table = HandleTable::<2>::new();
    let (id, raw) = sealed_reply_fixture(&mut objects, &mut table);
    let expected = objects.source_observation(id).unwrap();
    let content = |target, offset: u64, bytes: usize| CapInvokeRequest {
        control: CapInvokeControl::new(shared::sealed_object::SOURCE_OPERATION_READ_CONTENT,
            InvokeMode::Blocking, 2, 0).unwrap(),
        inline_words: [0x4000, offset << 32 | bytes as u64], ..read(target)
    };
    let cache = objects.source_creation(id).unwrap().residency;

    let before = snapshot(&objects.sealed_objects);
    let table_before = table.snapshot_id();
    for now in [Deadline::new(50, 1), Deadline::new(100, 1)] {
        assert_eq!(objects.prepare_source_observation(&table, read(raw), now), Ok(expected));
        assert_eq!(objects.prepare_source_content(&table, content(raw, 0, 1), now), Ok(cache));
    }
    for (now, status) in [(Deadline::new(101, 1), KernelStatus::DeadlineExceeded),
        (Deadline::new(50, 2), KernelStatus::ClockEpochMismatch),
        (Deadline::new(200, 1), KernelStatus::DeadlineExceeded)] {
        assert_eq!(objects.prepare_source_observation(&table, read(raw), now), Err(status));
        assert_eq!(objects.prepare_source_content(&table, content(raw, 0, 1), now), Err(status));
    }
    for (offset, bytes) in [(1, 1), (0, 2), (0, 0), (0, 481), (4095, 2)] {
        assert_eq!(objects.prepare_source_content(&table, content(raw, offset, bytes), Deadline::new(50, 1)),
            Err(KernelStatus::InvalidDescriptor));
    }
    let mut invalid = read(raw);
    invalid.deadline = AbsoluteDeadline::new(50, 1);
    assert_eq!(objects.prepare_source_observation(&table, invalid, Deadline::new(50, 1)),
        Err(KernelStatus::DeadlineExceeded));
    let parts = raw.decode().unwrap();
    let stale = RawHandle::new(parts.slot, parts.generation + 1, HandleType::Source).unwrap();
    assert_eq!(objects.prepare_source_observation(&table, read(stale), Deadline::new(50, 1)),
        Err(KernelStatus::StaleHandle));
    assert_eq!(objects.prepare_source_content(&table, content(stale, 0, 1), Deadline::new(50, 1)),
        Err(KernelStatus::StaleHandle));
    assert_eq!(snapshot(&objects.sealed_objects), before);
    assert_eq!(table.snapshot_id(), table_before);
    // Explicit one-field faulty-grant fixtures still use the original live Source and retain.
    for case in 0..4 {
        let original = table.resolve(raw, HandleType::Source, Rights::NONE).unwrap().grant;
        let mut grant = original;
        match case {
            0 => grant.bounds.rights = Rights::NONE,
            1 => grant.bounds.operation_budget_ceiling = 0,
            2 => grant.revocation.epoch += 1,
            3 => grant.bounds.deadline.clock_epoch += 1,
            _ => unreachable!(),
        }
        let mut faulty = HandleTable::<1>::new();
        objects.retain(id.object()).unwrap();
        let handle = faulty.issue(id.object(), grant).unwrap();
        let owner_before = snapshot(&objects.sealed_objects);
        let local_before = faulty.snapshot_id();
        assert_eq!(objects.prepare_source_observation(&faulty, read(handle), Deadline::new(50, 1)),
            Err(if case == 3 { KernelStatus::ClockEpochMismatch } else { KernelStatus::OperationDenied }));
        assert_eq!(objects.prepare_source_content(&faulty, content(handle, 0, 1), Deadline::new(50, 1)),
            Err(if case == 3 { KernelStatus::ClockEpochMismatch } else { KernelStatus::OperationDenied }));
        assert_eq!(snapshot(&objects.sealed_objects), owner_before);
        assert_eq!(faulty.snapshot_id(), local_before);
        faulty.close(handle, &mut objects).unwrap();
    }
    // Fault-injected original owner phase is rejected before use; no authority is reconstructed.
    for phase in [Phase::Building, Phase::Sealing, Phase::Closing, Phase::PhysicallyClosed] {
        objects.sealed_objects.source_mut(id).unwrap().phase = phase;
        let before = snapshot(&objects.sealed_objects);
        assert_eq!(objects.prepare_source_observation(&table, read(raw), Deadline::new(50, 1)),
            Err(KernelStatus::WrongState));
        assert_eq!(objects.prepare_source_content(&table, content(raw, 0, 1), Deadline::new(50, 1)),
            Err(KernelStatus::WrongState));
        assert_eq!(snapshot(&objects.sealed_objects), before);
    }
    objects.sealed_objects.source_mut(id).unwrap().phase = Phase::Sealed;
    assert_eq!(snapshot(&objects.sealed_objects), before);
    assert!(objects.close_source_keeper(objects.source_creation(id).unwrap().keeper));
    let before = snapshot(&objects.sealed_objects);
    assert_eq!(objects.prepare_source_observation(&table, read(raw), Deadline::new(50, 1)),
        Err(KernelStatus::WrongState));
    assert_eq!(objects.prepare_source_content(&table, content(raw, 0, 1), Deadline::new(50, 1)),
        Err(KernelStatus::WrongState));
    assert_eq!(snapshot(&objects.sealed_objects), before);
    table.close(raw, &mut objects).unwrap();
    assert_eq!(objects.next_source_closure(), Some(id));
}
