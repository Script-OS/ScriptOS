//! Genuine Kernel creator/CacheObject/RP state exchanging with the original HS
//! FrameLedger and workspace journal. Only physical RAM/G-stage is a Host fixture.
use super::*;
use crate::{
    boot_resident_gateway::{
        BootResidentExchangeTransport, BootResidentGatewayAdapter, BootResidentTransportFailure,
        WorkspaceMemoryExchangeFailure,
    },
    frame_ledger::{FrameLedger, Interval, WorkspaceFrameLease, FRAME_BYTES},
    objects::{ObjectAuthority, SealedCacheAction},
    workspace_memory::{
        write_cache_page_contents, WorkspaceExtentAccess, WorkspaceMemoryBinding,
        WorkspaceMemoryDataPlane, WorkspaceMemoryError, WorkspaceMemoryJournal,
        WorkspaceMemoryUsage,
    },
};
use shared::{
    boot_policy::MachineMemoryReserves,
    resource_policy::MemoryPageLimits,
    workspace_memory_gateway::{
        MemoryOperationState, WorkspaceMemoryAction as Action, WorkspaceMemoryPage,
        WorkspaceMemoryStatus, WorkspaceResidentPage, WORKSPACE_MEMORY_RESIDENT_BASE,
    },
};
use std::{boxed::Box, cell::RefCell, rc::Rc, vec, vec::Vec};

const EXTENTS: usize = 8;
type Journal = WorkspaceMemoryJournal<8, EXTENTS>;

struct PhysicalData {
    frames: [Option<Box<[u8]>>; EXTENTS],
    leaves: [Option<(u64, WorkspaceExtentAccess)>; EXTENTS],
    copies: usize,
    seals: usize,
    releases: usize,
}

impl PhysicalData {
    fn new() -> Self {
        Self {
            frames: core::array::from_fn(|_| None),
            leaves: [None; EXTENTS],
            copies: 0,
            seals: 0,
            releases: 0,
        }
    }

    fn page(&self, backing: WorkspaceResidentPage) -> &[u8] {
        let offset = backing
            .guest_physical_address
            .checked_sub(WORKSPACE_MEMORY_RESIDENT_BASE)
            .unwrap() as usize;
        let slot = offset / FRAME_BYTES;
        let within = offset % FRAME_BYTES;
        assert_eq!(self.leaves[slot].unwrap().0, backing.lease_epoch);
        &self.frames[slot].as_ref().unwrap()[within..within + 4096]
    }
}

impl WorkspaceMemoryDataPlane for PhysicalData {
    fn preflight(
        &self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        mapped: bool,
    ) -> Result<(), WorkspaceMemoryError> {
        if self.leaves[slot] == mapped.then_some((lease.epoch(), WorkspaceExtentAccess::Mutable)) {
            Ok(())
        } else {
            Err(WorkspaceMemoryError::LedgerInvariant)
        }
    }

    fn commit_materialize(
        &mut self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        page: usize,
        mapped: bool,
    ) {
        self.preflight(slot, lease, mapped).unwrap();
        if !mapped {
            let frame =
                self.frames[slot].get_or_insert_with(|| vec![0xcd; FRAME_BYTES].into_boxed_slice());
            frame.fill(0);
        } else {
            self.frames[slot].as_mut().unwrap()[page * 4096..(page + 1) * 4096].fill(0);
        }
        self.leaves[slot] = Some((lease.epoch(), WorkspaceExtentAccess::Mutable));
    }

    fn commit_cache_write(
        &mut self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        page: usize,
        bytes: &[u8],
    ) {
        self.preflight(slot, lease, true).unwrap();
        let frame = self.frames[slot].as_mut().unwrap();
        let destination: &mut [u8; 4096] = (&mut frame[page * 4096..(page + 1) * 4096])
            .try_into()
            .unwrap();
        write_cache_page_contents(destination, bytes);
        self.copies += 1;
    }

    fn copy_cache_page(
        &self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        page: usize,
        out: &mut [u8; 4096],
    ) {
        assert_eq!(self.leaves[slot].unwrap().0, lease.epoch());
        out.copy_from_slice(&self.frames[slot].as_ref().unwrap()[page * 4096..(page + 1) * 4096]);
    }

    fn preflight_sealed(
        &self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        execute: bool,
    ) -> Result<(), WorkspaceMemoryError> {
        if self.leaves[slot] == Some((lease.epoch(), WorkspaceExtentAccess::Sealed { execute })) {
            Ok(())
        } else {
            Err(WorkspaceMemoryError::LedgerInvariant)
        }
    }

    fn commit_seal(&mut self, slot: usize, lease: &WorkspaceFrameLease, execute: bool) {
        self.preflight(slot, lease, true).unwrap();
        self.leaves[slot] = Some((lease.epoch(), WorkspaceExtentAccess::Sealed { execute }));
        self.seals += 1;
    }

    fn commit_release(
        &mut self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        pages: core::ops::Range<usize>,
        was_mapped: bool,
        retain_mapping: bool,
        release_extent: bool,
    ) {
        assert_eq!(self.leaves[slot].is_some(), was_mapped);
        if was_mapped {
            assert_eq!(self.leaves[slot].unwrap().0, lease.epoch());
        }
        assert!(pages.start <= pages.end && pages.end <= FRAME_BYTES / 4096);
        if let Some(frame) = self.frames[slot].as_mut() {
            if release_extent {
                assert!(!retain_mapping);
                frame.fill(0);
            } else {
                frame[pages.start * 4096..pages.end * 4096].fill(0);
            }
        }
        if !retain_mapping {
            self.leaves[slot] = None;
        }
        self.releases += 1;
    }
}

struct Observation {
    sent: WorkspaceMemoryPage,
    scratch: [u8; 4096],
    response: WorkspaceMemoryPage,
}

struct State {
    journal: Journal,
    ledger: FrameLedger,
    data: PhysicalData,
    scratch: [u8; 4096],
    // Observations never participate in admission, reply construction or replay.
    exchanges: Vec<Observation>,
    lose_after: Option<(Action, u64)>,
}

impl State {
    fn new(binding: WorkspaceMemoryBinding) -> Self {
        let mut ledger = FrameLedger::build(
            &[Interval::from_start_bytes(0x8000_0000, EXTENTS * FRAME_BYTES).unwrap()],
            &[],
        )
        .unwrap();
        let mut storage = core::mem::MaybeUninit::<Journal>::uninit();
        Journal::init_in_place(&mut storage)
            .bind(&mut ledger, binding, WorkspaceMemoryUsage::default())
            .unwrap();
        Self {
            journal: unsafe { storage.assume_init() },
            ledger,
            data: PhysicalData::new(),
            scratch: [0; 4096],
            exchanges: Vec::new(),
            lose_after: None,
        }
    }
}

struct Transport(Rc<RefCell<State>>);

impl BootResidentExchangeTransport for Transport {
    fn publish_scratch(&mut self, bytes: &[u8; 4096]) -> Result<(), KernelStatus> {
        self.0.borrow_mut().scratch.copy_from_slice(bytes);
        Ok(())
    }

    fn take_scratch(&mut self, bytes: &mut [u8; 4096]) -> Result<(), KernelStatus> {
        bytes.copy_from_slice(&self.0.borrow().scratch);
        Ok(())
    }

    fn exchange_in_place(
        &mut self,
        _: &mut [u8; 4096],
    ) -> Result<(), BootResidentTransportFailure> {
        panic!("the retained Output uses only its original workspace gateway");
    }

    fn exchange_workspace_memory_in_place(
        &mut self,
        wire: &mut [u8; 4096],
    ) -> Result<(), BootResidentTransportFailure> {
        let sent = WorkspaceMemoryPage::parse_digest_verified(wire).unwrap();
        let mut state = self.0.borrow_mut();
        let scratch_before = state.scratch;
        {
            let State {
                journal,
                ledger,
                scratch,
                data,
                ..
            } = &mut *state;
            journal
                .exchange_page_with_scratch(ledger, wire, scratch, data)
                .unwrap();
        }
        let response = WorkspaceMemoryPage::parse_digest_verified(wire).unwrap();
        assert_eq!(response.status(), WorkspaceMemoryStatus::Success);
        assert_eq!(response.request_parts(), sent.request_parts());
        assert_eq!(response.correlation_digest(), sent.message_digest());
        state.exchanges.push(Observation {
            sent,
            scratch: scratch_before,
            response,
        });
        if state.lose_after == Some((sent.action(), sent.request_parts().operation_id)) {
            // The real journal/data plane already applied and encoded Success.
            // No cached response or replacement journal services the next attempt.
            state.lose_after = None;
            return Err(BootResidentTransportFailure::Uncertain);
        }
        Ok(())
    }
}

fn frame_stats(ledger: &FrameLedger) -> [u64; 11] {
    let s = ledger.stats();
    [
        s.source_ram_ranges as u64,
        s.raw_ram_bytes,
        s.alignment_tail_bytes,
        s.frames as u64,
        s.reserved as u64,
        s.allocated as u64,
        s.free as u64,
        s.legacy_runtime_frames as u64,
        s.live_boot_frames as u64,
        s.live_workspace_frames as u64,
        s.quarantined_frames as u64,
    ]
}

#[test]
fn retained_output_real_hs_applied_lost_write_replays_identical_bytes_then_seals_and_refunds() {
    use WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
    let (mut world, mut control, active, child) = fixture();
    let assembler = world.owner();
    let key = retained_validate(&world, &mut control, active, child, 501);
    let pool = world.authority.address_space_free_pool_pages();
    let table = world
        .authority
        .handles(active.start().process)
        .unwrap()
        .snapshot_id();
    let space = retained_begin(&mut world, &mut control, active, child, 501, key)
        .address_space
        .unwrap();
    let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
    let body = [0x97; 4096];
    let mut objects = ObjectAuthority::<1, 480>::new();
    let id = control
        .prepare_retained_ordinary_output(
            &world.authority,
            &mut objects,
            active,
            key,
            assembler,
            child,
            LaunchOperationId::new(501).unwrap(),
            Deadline::new(50, 3),
            workspace,
            retained_output_page_spec(&body),
        )
        .unwrap();
    let creation = objects.ordinary_output_creation(id).unwrap();
    // Finite HS policy/RAM fixture, not production BootServiceSet admission. The
    // exact operation names and original creator owner are minted by Kernel above.
    let state = Rc::new(RefCell::new(State::new(WorkspaceMemoryBinding {
        machine_policy_epoch: creation.virtual_reservation.machine_policy_epoch,
        boot_service_set_policy_digest: [0x7d; 32],
        boot_generation: active.generation().raw(),
        logical_workspace_id: active.start().context.workspace.workspace.raw(),
        logical_workspace_generation: active.start().context.workspace.generation,
        physical_workspace: workspace,
        limits: MemoryPageLimits {
            virtual_pages: 4096,
            preserve_pages: 4096,
            resident_pages: 4096,
        },
        reserves: MachineMemoryReserves {
            machine_pages: 0,
            workspace_pages: 0,
            pager_pages: 0,
            reclaim_pages: 0,
        },
    })));
    let baseline_frames = frame_stats(&state.borrow().ledger);
    let mut gateway = BootResidentGatewayAdapter::<_, 1>::for_test(
        Transport(state.clone()),
        active.generation(),
        9,
    );
    gateway.hivebase_workspace = Some(workspace);
    objects
        .drive_ordinary_output(
            id,
            creation.owner,
            SealedCacheAction::Provision,
            &mut world.resident,
            &mut gateway,
        )
        .unwrap();
    control
        .settle_ordinary_output_prepare_barrier(&objects, id)
        .unwrap();
    let (resolved, lease_epoch, _) = world.resident.cache_backing(creation.residency, 0).unwrap();
    let backing = WorkspaceResidentPage {
        guest_physical_address: resolved.gpa_for_authority(),
        lease_epoch,
    };
    let charged_usage = state.borrow().journal.usage();
    let charged_frames = frame_stats(&state.borrow().ledger);
    assert_eq!(
        charged_usage,
        WorkspaceMemoryUsage {
            virtual_pages: 1,
            preserve_pages: 0,
            resident_pages: 1
        }
    );
    assert_eq!(state.borrow().ledger.stats().live_workspace_frames, 1);
    assert!(state
        .borrow()
        .data
        .page(backing)
        .iter()
        .all(|byte| *byte == 0));
    let reservation = world
        .resident
        .reserved_cache_operation(creation.residency)
        .unwrap()
        .reservation_digest();
    let namespace = control
        .prepare_ordinary_output_namespace(active, workspace, 1, false)
        .unwrap();
    let mut sender = body;
    control
        .snapshot_ordinary_output_page_for_test(
            &world.authority,
            &objects,
            active,
            key,
            0,
            0,
            0x4000,
            &sender,
            Deadline::new(50, 3),
        )
        .unwrap();
    state.borrow_mut().lose_after = Some((Action::Write, creation.residency.operation_id));
    assert!(matches!(
        control.drive_retained_ordinary_output_write(
            &world.authority,
            &mut objects,
            &mut world.resident,
            &mut gateway,
            active,
            key,
            0,
            0,
            Deadline::new(50, 3)
        ),
        Err(Uncertain)
    ));
    assert_eq!(state.borrow().data.copies, 1);
    assert_eq!(state.borrow().data.page(backing), &body);
    assert_eq!(
        world
            .resident
            .validate_cache_contents(creation.residency, 4096),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(control.ordinary_output_test_intent().1, &body);
    sender.fill(0xe3);
    control
        .snapshot_ordinary_output_page_for_test(
            &world.authority,
            &objects,
            active,
            key,
            0,
            0,
            0x4000,
            &sender,
            Deadline::new(50, 3),
        )
        .unwrap();
    control
        .drive_retained_ordinary_output_write(
            &world.authority,
            &mut objects,
            &mut world.resident,
            &mut gateway,
            active,
            key,
            0,
            0,
            Deadline::new(50, 3),
        )
        .unwrap();
    {
        let state = state.borrow();
        let writes: Vec<_> = state
            .exchanges
            .iter()
            .filter(|entry| entry.sent.action() == Action::Write)
            .collect();
        assert_eq!(writes.len(), 2);
        assert_eq!(writes[0].sent, writes[1].sent);
        assert_eq!(writes[0].sent.page_index(), 0);
        assert_eq!(writes[0].sent.resident(), Some(backing));
        assert_eq!(writes[0].sent.payload_bytes(), 4096);
        assert_eq!(
            writes[0].sent.payload_digest(),
            shared::workspace_memory_gateway::cache_page_write_digest(&body)
        );
        for write in writes {
            assert_eq!(write.scratch, body);
            assert_eq!(
                write.response.state(),
                Some(MemoryOperationState::Committed)
            );
        }
        // The original HS Write contract permits re-copying the same bytes.
        assert_eq!(state.data.copies, 2);
        assert_eq!(state.data.page(backing), &body);
        assert_eq!(state.journal.usage(), charged_usage);
        assert_eq!(frame_stats(&state.ledger), charged_frames);
    }
    assert_eq!(
        world
            .resident
            .validate_cache_contents(creation.residency, 4096),
        Ok(())
    );
    assert_eq!(control.ordinary_output_test_intent(), (None, &[0; 4096]));
    let unchanged = control
        .prepare_ordinary_output_namespace(active, workspace, 1, false)
        .unwrap();
    assert_eq!(
        unchanged.virtual_reservation(),
        namespace.virtual_reservation()
    );
    assert_eq!(unchanged.backing(), namespace.backing());
    assert_eq!(unchanged.security_scope(), namespace.security_scope());
    assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
    state.borrow_mut().lose_after = Some((Action::Seal, creation.residency.operation_id));
    assert!(matches!(
        objects.drive_ordinary_output(
            id,
            creation.owner,
            SealedCacheAction::Seal,
            &mut world.resident,
            &mut gateway
        ),
        Err(Uncertain)
    ));
    assert_eq!(
        state
            .borrow()
            .journal
            .observe(creation.residency)
            .unwrap()
            .state,
        MemoryOperationState::Sealed
    );
    assert_eq!(
        world
            .resident
            .cache_backing(creation.residency, 0)
            .unwrap()
            .2,
        MemoryOperationState::Committed
    );
    objects
        .drive_ordinary_output(
            id,
            creation.owner,
            SealedCacheAction::Seal,
            &mut world.resident,
            &mut gateway,
        )
        .unwrap();
    assert_eq!(state.borrow().data.seals, 1);
    assert_eq!(state.borrow().data.copies, 2);
    assert_eq!(
        world
            .resident
            .cache_backing(creation.residency, 0)
            .unwrap()
            .2,
        MemoryOperationState::Sealed
    );
    let calls = state.borrow().exchanges.len();
    assert!(matches!(
        objects.drive_ordinary_output(
            id,
            creation.owner,
            SealedCacheAction::Seal,
            &mut world.resident,
            &mut gateway
        ),
        Err(NotSent(KernelStatus::AlreadyCompleted))
    ));
    assert_eq!(state.borrow().exchanges.len(), calls);
    gateway
        .read_cache_page(creation.residency, 0, backing, 0..4096, |bytes| {
            assert_eq!(bytes, &body);
            let mut hash = blake3::Hasher::new();
            hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
            hash.update(&4096u64.to_le_bytes());
            hash.update(bytes);
            assert_eq!(hash.finalize().as_bytes(), &creation.object_hash);
            Ok(())
        })
        .unwrap();
    objects.close_ordinary_output(id, creation.owner).unwrap();
    for failure in [
        (Action::Release, creation.residency.operation_id),
        (Action::Acknowledge, creation.residency.operation_id),
        (
            Action::Acknowledge,
            creation.virtual_reservation.operation_id,
        ),
    ] {
        state.borrow_mut().lose_after = Some(failure);
        assert!(matches!(
            objects.drive_ordinary_output(
                id,
                creation.owner,
                SealedCacheAction::Close,
                &mut world.resident,
                &mut gateway
            ),
            Err(Uncertain)
        ));
        assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
        if failure.1 == creation.residency.operation_id {
            assert_eq!(
                world
                    .resident
                    .reserved_cache_operation(creation.residency)
                    .unwrap()
                    .reservation_digest(),
                reservation
            );
        } else {
            // The preceding known cache ACK has legitimately refunded the RP;
            // the original Output owner still holds the unknown virtual ACK.
            assert!(world
                .resident
                .reserved_cache_operation(creation.residency)
                .is_err());
        }
        assert_eq!(
            control
                .retained_ordinary_creator_lease_mut(active, key)
                .unwrap()
                .ordinary_output(0)
                .unwrap()
                .id,
            id
        );
        assert!(!objects.source_generation_complete(active.generation().raw()));
        assert_eq!(
            control.retire_retained_ordinary_output(
                &world.authority,
                &mut objects,
                active,
                key,
                0,
                id
            ),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            control.cancel_retained_building_ordinary_creator(
                &mut world.authority,
                active,
                key,
                &mut world.fault,
                &mut world.resident
            ),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(
            control.acknowledge_retained_ordinary_creator(active, key),
            Err(KernelStatus::WouldBlock)
        );
        let state = state.borrow();
        assert_eq!(state.data.releases, 1);
        assert!(state
            .data
            .frames
            .iter()
            .flatten()
            .all(|frame| frame.iter().all(|byte| *byte == 0)));
        assert!(state.data.leaves.iter().all(Option::is_none));
        assert_eq!(state.journal.usage().resident_pages, 0);
        assert_eq!(frame_stats(&state.ledger), baseline_frames);
    }
    objects
        .drive_ordinary_output(
            id,
            creation.owner,
            SealedCacheAction::Close,
            &mut world.resident,
            &mut gateway,
        )
        .unwrap();
    {
        let state = state.borrow();
        let closes: Vec<_> = state
            .exchanges
            .iter()
            .filter(|entry| matches!(entry.sent.action(), Action::Release | Action::Acknowledge))
            .map(|entry| (entry.sent.action(), entry.sent.request_parts()))
            .collect();
        assert_eq!(
            closes,
            vec![
                (Action::Release, creation.residency),
                (Action::Release, creation.residency),
                (Action::Acknowledge, creation.residency),
                (Action::Acknowledge, creation.residency),
                (Action::Release, creation.virtual_reservation),
                (Action::Acknowledge, creation.virtual_reservation),
                (Action::Acknowledge, creation.virtual_reservation),
            ]
        );
        assert_eq!(
            state.journal.observe(creation.residency),
            Err(WorkspaceMemoryError::NotFound)
        );
        assert_eq!(
            state.journal.observe(creation.virtual_reservation),
            Err(WorkspaceMemoryError::NotFound)
        );
    }
    assert!(!objects.source_generation_complete(active.generation().raw()));
    control
        .retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id)
        .unwrap();
    assert!(objects.source_generation_complete(active.generation().raw()));
    assert_eq!(objects.next_source_closure(), None);
    assert_eq!(
        state.borrow().journal.usage(),
        WorkspaceMemoryUsage::default()
    );
    assert_eq!(frame_stats(&state.borrow().ledger), baseline_frames);
    assert_eq!(state.borrow().data.releases, 1);
    assert!(world.resident.cache_backing(creation.residency, 0).is_err());
    let AddressSpaceSlot::Building { root, .. } =
        world.authority.address_spaces[space.slot as usize]
    else {
        panic!()
    };
    assert_eq!(world.authority.vm.first_4k_leaf(root), Ok(None));
    let terminal = control
        .cancel_retained_building_ordinary_creator(
            &mut world.authority,
            active,
            key,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    assert!(matches!(
        terminal.phase,
        RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))
    ));
    control
        .acknowledge_retained_ordinary_creator(active, key)
        .unwrap();
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    assert_eq!(
        world
            .authority
            .handles(active.start().process)
            .unwrap()
            .snapshot_id(),
        table
    );
    assert_eq!(
        world
            .authority
            .handles(active.start().process)
            .unwrap()
            .source_reservation_count(),
        0
    );
}
