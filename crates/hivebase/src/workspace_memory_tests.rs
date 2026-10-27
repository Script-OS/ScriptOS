extern crate std;

use core::mem::MaybeUninit;
use shared::workspace_memory_gateway::WorkspaceMemoryAction;

use shared::boot_policy::MachineMemoryReserves;
use shared::device_gateway::WorkspaceResourceIdentity;
use shared::resource_policy::MemoryPageLimits;

use super::*;
use crate::frame_ledger::{Interval, FRAME_BYTES};

type Journal = WorkspaceMemoryJournal<8, 8>;

struct NoMaterialization;
impl WorkspaceMemoryDataPlane for NoMaterialization {
    fn copy_cache_page(&self, _: usize, _: &WorkspaceFrameLease, _: usize, _: &mut [u8; 4096]) {
        panic!("this fixture has no sealed cache contents");
    }

    fn commit_cache_write(&mut self, _: usize, _: &WorkspaceFrameLease, _: usize, _: &[u8]) {
        panic!("private-only data plane wrote cache contents")
    }

    fn preflight(
        &self,
        _: usize,
        _: &WorkspaceFrameLease,
        _: bool,
    ) -> Result<(), WorkspaceMemoryError> {
        panic!("invalid/non-materialize request reached physical data plane")
    }
    fn preflight_sealed(
        &self,
        _: usize,
        _: &WorkspaceFrameLease,
        _: bool,
    ) -> Result<(), WorkspaceMemoryError> {
        panic!("private-only data plane used for sealed cache")
    }
    fn commit_seal(&mut self, _: usize, _: &WorkspaceFrameLease, _: bool) {
        panic!("private-only data plane sealed cache")
    }
    fn commit_materialize(&mut self, _: usize, _: &WorkspaceFrameLease, _: usize, _: bool) {
        panic!("invalid/non-materialize request published backing")
    }
    fn commit_release(
        &mut self,
        _: usize,
        _: &WorkspaceFrameLease,
        _: core::ops::Range<usize>,
        _: bool,
        _: bool,
        _: bool,
    ) {
        panic!("non-release request reached backing release")
    }
}

fn workspace(slot: u32, generation: u32) -> WorkspaceResourceIdentity {
    WorkspaceResourceIdentity::new(slot, generation).unwrap()
}

fn binding(
    physical: WorkspaceResourceIdentity,
    limits: MemoryPageLimits,
) -> WorkspaceMemoryBinding {
    WorkspaceMemoryBinding {
        machine_policy_epoch: 11,
        boot_service_set_policy_digest: [7; 32],
        boot_generation: 13,
        logical_workspace_id: 17,
        logical_workspace_generation: 19,
        physical_workspace: physical,
        limits,
        reserves: MachineMemoryReserves {
            machine_pages: 0,
            workspace_pages: 0,
            pager_pages: 0,
            reclaim_pages: 0,
        },
    }
}

fn request(
    id: u64,
    physical: WorkspaceResourceIdentity,
    object: MemoryObjectIdentity,
    mapping: MappingIdentity,
    base_page: u64,
    page_count: u64,
    method: MemoryMethod,
) -> MemoryOperationRequest {
    MemoryOperationRequest {
        operation_id: id,
        machine_policy_epoch: 11,
        boot_generation: 13,
        logical_workspace_id: 17,
        logical_workspace_generation: 19,
        workspace: physical,
        object,
        mapping,
        range: PageRange {
            base_page,
            page_count,
        },
        method,
    }
}

fn journal() -> (Journal, FrameLedger) {
    journal_with_frames(8)
}

fn journal_with_frames(frame_count: usize) -> (Journal, FrameLedger) {
    let mut storage = MaybeUninit::<Journal>::uninit();
    let journal = Journal::init_in_place(&mut storage);
    let physical = workspace(3, 1);
    let limits = MemoryPageLimits {
        virtual_pages: 4096,
        preserve_pages: 4096,
        resident_pages: 4096,
    };
    let mut ledger = FrameLedger::build(
        &[Interval::from_start_bytes(0x8000_0000, frame_count * FRAME_BYTES).unwrap()],
        &[],
    )
    .unwrap();
    journal
        .bind(
            &mut ledger,
            binding(physical, limits),
            WorkspaceMemoryUsage::default(),
        )
        .unwrap();
    (unsafe { storage.assume_init() }, ledger)
}

#[test]
fn guards_quota_and_logical_physical_identity_are_checked() {
    let (mut journal, mut ledger) = journal();
    let object = MemoryObjectIdentity {
        slot: 1,
        generation: 1,
    };
    let mapping = MappingIdentity { id: 1, epoch: 1 };
    let physical = workspace(3, 1);
    let req = request(
        1,
        physical,
        object,
        mapping,
        100,
        8,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 2,
            guard_high_pages: 3,
        },
    );
    assert_eq!(
        journal.prepare(&mut ledger, req).unwrap().state,
        MemoryOperationState::Prepared
    );
    assert_eq!(journal.usage().virtual_pages, 13);

    let mut wrong = req;
    wrong.workspace = workspace(4, 1);
    assert_eq!(journal.observe(wrong), Err(WorkspaceMemoryError::Stale));
    let mut logical_wrong = req;
    logical_wrong.logical_workspace_id += 1;
    assert_eq!(
        journal.observe(logical_wrong),
        Err(WorkspaceMemoryError::Stale)
    );
}

#[test]
fn one_private_stack_data_page_with_two_guards_charges_three_virtual_pages() {
    let (mut journal, mut ledger) = journal();
    let reserve = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        0,
        1,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 1,
            guard_high_pages: 1,
        },
    );
    journal.prepare(&mut ledger, reserve).unwrap();
    assert_eq!(journal.usage().virtual_pages, 3);
    journal.commit(&ledger, reserve).unwrap();
    assert_eq!(journal.usage().virtual_pages, 3);
    assert_eq!(
        journal.observe(reserve).unwrap().request.range.page_count,
        1
    );
}

#[test]
fn preserve_reuses_one_real_extent_and_replay_is_idempotent() {
    let (mut journal, mut ledger) = journal();
    let physical = workspace(3, 1);
    let object = MemoryObjectIdentity {
        slot: 2,
        generation: 1,
    };
    let mapping = MappingIdentity { id: 2, epoch: 1 };
    let reserve = request(
        1,
        physical,
        object,
        mapping,
        0,
        512,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    journal.prepare(&mut ledger, reserve).unwrap();
    journal.commit(&ledger, reserve).unwrap();
    let before = ledger.stats();
    let first = request(
        2,
        physical,
        object,
        mapping,
        4,
        1,
        MemoryMethod::PreserveCommit,
    );
    let second = request(
        3,
        physical,
        object,
        mapping,
        5,
        1,
        MemoryMethod::PreserveCommit,
    );
    let a = journal.prepare(&mut ledger, first).unwrap();
    let b = journal.prepare(&mut ledger, second).unwrap();
    assert_eq!(
        ledger.stats().live_workspace_frames,
        before.live_workspace_frames + 1
    );
    assert_eq!(a, journal.prepare(&mut ledger, first).unwrap());
    assert_eq!(
        journal.commit(&ledger, first).unwrap().state,
        MemoryOperationState::Committed
    );
    assert_eq!(
        journal.commit(&ledger, first).unwrap().state,
        MemoryOperationState::Committed
    );
    assert_eq!(b.request.range.base_page, 5);
}

#[test]
fn cross_extent_capacity_failure_is_atomic_and_prepared_abort_releases() {
    let (mut journal, mut ledger) = journal_with_frames(1);
    let physical = workspace(3, 1);
    let object = MemoryObjectIdentity {
        slot: 3,
        generation: 1,
    };
    let mapping = MappingIdentity { id: 3, epoch: 1 };
    let reserve = request(
        1,
        physical,
        object,
        mapping,
        0,
        1024,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    journal.prepare(&mut ledger, reserve).unwrap();
    journal.commit(&ledger, reserve).unwrap();
    let before = ledger.stats();
    let cross = request(
        2,
        physical,
        object,
        mapping,
        511,
        513,
        MemoryMethod::PreserveCommit,
    );
    assert!(journal.prepare(&mut ledger, cross).is_err());
    assert_eq!(
        ledger.stats().live_workspace_frames,
        before.live_workspace_frames
    );
    let one = request(
        3,
        physical,
        object,
        mapping,
        7,
        1,
        MemoryMethod::PreserveCommit,
    );
    journal.prepare(&mut ledger, one).unwrap();
    assert_eq!(
        journal.abort(&mut ledger, one).unwrap().state,
        MemoryOperationState::Aborted
    );
    assert_eq!(
        journal.abort(&mut ledger, one).unwrap().state,
        MemoryOperationState::Aborted
    );
    assert_eq!(
        journal.commit(&ledger, one),
        Err(WorkspaceMemoryError::WrongState)
    );
}

#[test]
fn recovery_reserves_consume_real_extents_and_ordinary_claim_cannot_borrow_them() {
    let mut storage = MaybeUninit::<Journal>::uninit();
    let journal = Journal::init_in_place(&mut storage);
    let physical = workspace(8, 1);
    let binding = WorkspaceMemoryBinding {
        reserves: MachineMemoryReserves {
            machine_pages: 1,
            workspace_pages: 1,
            pager_pages: 1,
            reclaim_pages: 1,
        },
        ..binding(
            physical,
            MemoryPageLimits {
                virtual_pages: 4096,
                preserve_pages: 4096,
                resident_pages: 4096,
            },
        )
    };
    let mut ledger = FrameLedger::build(
        &[Interval::from_start_bytes(0x8000_0000, 4 * FRAME_BYTES).unwrap()],
        &[],
    )
    .unwrap();
    journal
        .bind(&mut ledger, binding, WorkspaceMemoryUsage::default())
        .unwrap();
    assert_eq!(ledger.stats().live_workspace_frames, 4);
    let req = request(
        1,
        physical,
        MemoryObjectIdentity {
            slot: 4,
            generation: 1,
        },
        MappingIdentity { id: 4, epoch: 1 },
        0,
        1,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    journal.prepare(&mut ledger, req).unwrap();
    journal.commit(&ledger, req).unwrap();
    let preserve = request(
        2,
        physical,
        req.object,
        req.mapping,
        0,
        1,
        MemoryMethod::PreserveCommit,
    );
    assert_eq!(
        journal.prepare(&mut ledger, preserve),
        Err(WorkspaceMemoryError::Capacity)
    );
}

fn reserve(id: u64, slot: u32, pages: u64) -> MemoryOperationRequest {
    request(
        id,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot,
            generation: 1,
        },
        MappingIdentity {
            id: slot as u64 + 1,
            epoch: 1,
        },
        0,
        pages,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    )
}

fn preserve(
    id: u64,
    reserve: MemoryOperationRequest,
    base: u64,
    pages: u64,
) -> MemoryOperationRequest {
    MemoryOperationRequest {
        operation_id: id,
        range: PageRange {
            base_page: base,
            page_count: pages,
        },
        method: MemoryMethod::PreserveCommit,
        ..reserve
    }
}

#[test]
fn parent_quota_competes_across_objects_and_refunds_only_prepared() {
    let (mut journal, mut ledger) = journal();
    let a = reserve(1, 1, 3000);
    journal.prepare(&mut ledger, a).unwrap();
    let b = reserve(2, 2, 1097);
    assert_eq!(
        journal.prepare(&mut ledger, b),
        Err(WorkspaceMemoryError::Capacity)
    );
    assert_eq!(journal.usage().virtual_pages, 3000);
    journal.abort(&mut ledger, a).unwrap();
    journal.prepare(&mut ledger, b).unwrap();
    journal.commit(&ledger, b).unwrap();
    assert_eq!(
        journal.abort(&mut ledger, b),
        Err(WorkspaceMemoryError::WrongState)
    );
    assert_eq!(journal.usage().virtual_pages, 1097);
    assert_eq!(ledger.stats().allocated, 0);
}

#[test]
fn duplicate_object_slot_or_mapping_id_cannot_reset_generation() {
    let (mut journal, mut ledger) = journal();
    let a = reserve(1, 1, 20);
    journal.prepare(&mut ledger, a).unwrap();
    journal.commit(&ledger, a).unwrap();
    for mut b in [reserve(2, 1, 10), reserve(2, 2, 10)] {
        b.object.generation += 1;
        b.mapping = MappingIdentity {
            epoch: 2,
            ..a.mapping
        };
        assert_eq!(
            journal.prepare(&mut ledger, b),
            Err(WorkspaceMemoryError::Conflict)
        );
    }
    let b = MemoryOperationRequest {
        object: MemoryObjectIdentity {
            generation: 2,
            ..a.object
        },
        ..reserve(2, 8, 10)
    };
    assert_eq!(
        journal.prepare(&mut ledger, b),
        Err(WorkspaceMemoryError::Conflict)
    );
    assert_eq!(journal.usage().virtual_pages, 20);
}

#[test]
fn preserve_needs_committed_reserve_exact_mapping_and_nonoverlapping_range() {
    let (mut journal, mut ledger) = journal();
    let a = reserve(1, 1, 1024);
    journal.prepare(&mut ledger, a).unwrap();
    let p = preserve(2, a, 511, 2);
    assert_eq!(
        journal.prepare(&mut ledger, p),
        Err(WorkspaceMemoryError::Conflict)
    );
    journal.commit(&ledger, a).unwrap();
    for bad in [
        MemoryOperationRequest {
            mapping: MappingIdentity {
                epoch: 2,
                ..a.mapping
            },
            ..p
        },
        preserve(2, a, 1023, 2),
    ] {
        assert_eq!(
            journal.prepare(&mut ledger, bad),
            Err(WorkspaceMemoryError::Conflict)
        );
    }
    journal.prepare(&mut ledger, p).unwrap();
    assert_eq!(ledger.stats().live_workspace_frames, 2);
    assert_eq!(
        journal.prepare(&mut ledger, preserve(3, a, 512, 1)),
        Err(WorkspaceMemoryError::Overlap)
    );
    assert_eq!(journal.usage().preserve_pages, 2);
}

#[test]
fn abort_one_prepared_page_retains_neighbor_commit_and_terminal_replay() {
    let (mut journal, mut ledger) = journal();
    let a = reserve(1, 1, 512);
    journal.prepare(&mut ledger, a).unwrap();
    journal.commit(&ledger, a).unwrap();
    let p = preserve(2, a, 4, 1);
    let q = preserve(3, a, 5, 1);
    journal.prepare(&mut ledger, p).unwrap();
    let committed = journal.commit(&ledger, p).unwrap();
    journal.prepare(&mut ledger, q).unwrap();
    let aborted = journal.abort(&mut ledger, q).unwrap();
    assert_eq!(journal.usage().preserve_pages, 1);
    assert_eq!(ledger.stats().live_workspace_frames, 1);
    assert_eq!(journal.prepare(&mut ledger, p), Ok(committed));
    assert_eq!(journal.observe(p), Ok(committed));
    assert_eq!(journal.prepare(&mut ledger, q), Ok(aborted));
    assert_eq!(journal.observe(q), Ok(aborted));
    journal.prepare(&mut ledger, preserve(4, a, 5, 1)).unwrap();
    assert_eq!(ledger.stats().live_workspace_frames, 1);
}

#[test]
fn operation_id_conflicts_and_old_context_are_effect_free() {
    let (mut journal, mut ledger) = journal();
    let a = reserve(5, 1, 10);
    journal.prepare(&mut ledger, a).unwrap();
    let mut changed = a;
    changed.range.page_count += 1;
    assert_eq!(
        journal.prepare(&mut ledger, changed),
        Err(WorkspaceMemoryError::Conflict)
    );
    assert_eq!(
        journal.commit(&ledger, changed),
        Err(WorkspaceMemoryError::Conflict)
    );
    assert_eq!(
        journal.abort(&mut ledger, changed),
        Err(WorkspaceMemoryError::Conflict)
    );
    assert_eq!(
        journal.observe(changed),
        Err(WorkspaceMemoryError::Conflict)
    );
    assert_eq!(
        journal.prepare(&mut ledger, reserve(4, 2, 1)),
        Err(WorkspaceMemoryError::Stale)
    );
    for field in 0..4 {
        let mut stale = a;
        match field {
            0 => stale.machine_policy_epoch += 1,
            1 => stale.boot_generation += 1,
            2 => stale.logical_workspace_generation += 1,
            _ => stale.workspace = workspace(3, 2),
        }
        assert_eq!(
            journal.prepare(&mut ledger, stale),
            Err(WorkspaceMemoryError::Stale)
        );
    }
    assert_eq!(journal.usage().virtual_pages, 10);
    assert_eq!(ledger.stats().allocated, 0);
}

#[test]
fn overflow_and_invalid_identity_are_rejected_before_effects() {
    let (mut journal, mut ledger) = journal();
    let a = reserve(1, 1, 1);
    let mut invalid = [a; 8];
    invalid[0].range.page_count = 0;
    invalid[1].range = PageRange {
        base_page: u64::MAX,
        page_count: 1,
    };
    invalid[2].range.page_count = MAX_PAGES + 1;
    invalid[3].method = MemoryMethod::VirtualReserve {
        guard_low_pages: u64::MAX,
        guard_high_pages: 1,
    };
    invalid[4].object.generation = 0;
    invalid[5].mapping.epoch = 0;
    invalid[6].mapping.id = 0;
    invalid[7].operation_id = 0;
    for r in invalid {
        assert_eq!(
            journal.prepare(&mut ledger, r),
            Err(WorkspaceMemoryError::InvalidRequest)
        );
    }
    assert_eq!(journal.usage(), WorkspaceMemoryUsage::default());
    assert_eq!(ledger.stats().allocated, 0);
}

#[test]
fn journal_tombstones_exhaust_metadata_without_erasing_old_operation() {
    let (mut journal, mut ledger) = journal();
    for id in 1..=8 {
        let r = reserve(id, id as u32, 1);
        journal.prepare(&mut ledger, r).unwrap();
        journal.abort(&mut ledger, r).unwrap();
    }
    assert_eq!(
        journal.prepare(&mut ledger, reserve(9, 9, 1)),
        Err(WorkspaceMemoryError::JournalFull)
    );
    assert_eq!(
        journal.observe(reserve(1, 1, 1)).unwrap().state,
        MemoryOperationState::Aborted
    );
    assert_eq!(journal.usage(), WorkspaceMemoryUsage::default());
}

#[test]
fn physical_capacity_failure_preserves_an_existing_committed_lease() {
    let (mut journal, mut ledger) = journal();
    let a = reserve(1, 1, 4096);
    journal.prepare(&mut ledger, a).unwrap();
    journal.commit(&ledger, a).unwrap();
    let p = preserve(2, a, 0, 1);
    journal.prepare(&mut ledger, p).unwrap();
    journal.commit(&ledger, p).unwrap();
    // The full range needs eight extents but only seven further free physical frames exist.
    // Fill those frames with another physical owner, leaving the existing committed bit intact.
    let other = ledger.claim_workspace_extent(7, workspace(6, 1)).unwrap();
    assert_eq!(
        journal.prepare(&mut ledger, preserve(3, a, 511, 513)),
        Err(WorkspaceMemoryError::Capacity)
    );
    assert_eq!(journal.usage().preserve_pages, 1);
    assert_eq!(
        journal.observe(p).unwrap().state,
        MemoryOperationState::Committed
    );
    assert!(ledger.owns_workspace_extent(&other));
}

#[test]
fn independent_initial_usage_is_charged_once_and_binding_cannot_be_reset() {
    let mut storage = MaybeUninit::<Journal>::uninit();
    let journal = Journal::init_in_place(&mut storage);
    let mut ledger = FrameLedger::build(
        &[Interval::from_start_bytes(0x8000_0000, FRAME_BYTES).unwrap()],
        &[],
    )
    .unwrap();
    let b = binding(
        workspace(3, 1),
        MemoryPageLimits {
            virtual_pages: 9,
            preserve_pages: 4,
            resident_pages: 7,
        },
    );
    let usage = WorkspaceMemoryUsage {
        virtual_pages: 9,
        preserve_pages: 4,
        resident_pages: 7,
    };
    journal.bind(&mut ledger, b, usage).unwrap();
    assert_eq!(
        journal.bind(&mut ledger, b, WorkspaceMemoryUsage::default()),
        Err(WorkspaceMemoryError::Conflict)
    );
    assert_eq!(journal.usage(), usage);
    assert_eq!(ledger.stats().allocated, 0); // Boot backing is retained by the original arena.
    assert_eq!(
        journal.prepare(&mut ledger, reserve(1, 1, 1)),
        Err(WorkspaceMemoryError::Capacity)
    );
}

#[test]
fn fragmented_recovery_claim_failure_rolls_back_prior_classes() {
    let mut storage = MaybeUninit::<Journal>::uninit();
    let journal = Journal::init_in_place(&mut storage);
    let mut ledger = FrameLedger::build(
        &[Interval::from_start_bytes(0x8000_0000, 7 * FRAME_BYTES).unwrap()],
        &[],
    )
    .unwrap();
    let frames: [usize; 7] = core::array::from_fn(|_| ledger.allocate_at_or_above(0).unwrap());
    for i in [0, 2, 4, 6] {
        assert!(ledger.free(frames[i]));
    }
    let mut b = binding(
        workspace(3, 1),
        MemoryPageLimits {
            virtual_pages: 10,
            preserve_pages: 10,
            resident_pages: 0,
        },
    );
    b.reserves.machine_pages = 1;
    b.reserves.workspace_pages = 513; // Two contiguous frames, unavailable despite enough free.
    assert_eq!(
        journal.bind(&mut ledger, b, WorkspaceMemoryUsage::default()),
        Err(WorkspaceMemoryError::Capacity)
    );
    assert_eq!(ledger.stats().free, 4);
    assert_eq!(ledger.stats().live_workspace_frames, 0);
    assert_eq!(
        journal.prepare(&mut ledger, reserve(1, 1, 1)),
        Err(WorkspaceMemoryError::Unbound)
    );
}

#[test]
fn preserve_parent_quota_competes_across_child_objects() {
    let mut storage = MaybeUninit::<Journal>::uninit();
    let journal = Journal::init_in_place(&mut storage);
    let mut ledger = FrameLedger::build(
        &[Interval::from_start_bytes(0x8000_0000, 8 * FRAME_BYTES).unwrap()],
        &[],
    )
    .unwrap();
    journal
        .bind(
            &mut ledger,
            binding(
                workspace(3, 1),
                MemoryPageLimits {
                    virtual_pages: 100,
                    preserve_pages: 2,
                    resident_pages: 100,
                },
            ),
            WorkspaceMemoryUsage::default(),
        )
        .unwrap();
    let a = reserve(1, 1, 10);
    let b = reserve(2, 2, 10);
    for r in [a, b] {
        journal.prepare(&mut ledger, r).unwrap();
        journal.commit(&ledger, r).unwrap();
    }
    let p = preserve(3, a, 0, 2);
    let q = preserve(4, b, 0, 1);
    journal.prepare(&mut ledger, p).unwrap();
    assert_eq!(
        journal.prepare(&mut ledger, q),
        Err(WorkspaceMemoryError::Capacity)
    );
    assert_eq!(ledger.stats().live_workspace_frames, 1);
    journal.abort(&mut ledger, p).unwrap();
    journal.prepare(&mut ledger, q).unwrap();
    assert_eq!(journal.usage().preserve_pages, 1);
    assert_eq!(journal.usage().resident_pages, 0);
    assert_eq!(ledger.stats().live_workspace_frames, 1);
}

#[test]
fn extent_metadata_failure_precedes_any_physical_claim_or_mask_change() {
    let mut storage = MaybeUninit::<WorkspaceMemoryJournal<8, 1>>::uninit();
    let journal = WorkspaceMemoryJournal::init_in_place(&mut storage);
    let mut ledger = FrameLedger::build(
        &[Interval::from_start_bytes(0x8000_0000, 8 * FRAME_BYTES).unwrap()],
        &[],
    )
    .unwrap();
    journal
        .bind(
            &mut ledger,
            binding(
                workspace(3, 1),
                MemoryPageLimits {
                    virtual_pages: 1024,
                    preserve_pages: 1024,
                    resident_pages: 1024,
                },
            ),
            WorkspaceMemoryUsage::default(),
        )
        .unwrap();
    let a = reserve(1, 1, 1024);
    journal.prepare(&mut ledger, a).unwrap();
    journal.commit(&ledger, a).unwrap();
    let p = preserve(2, a, 0, 1);
    journal.prepare(&mut ledger, p).unwrap();
    journal.commit(&ledger, p).unwrap();
    assert_eq!(
        journal.prepare(&mut ledger, preserve(3, a, 511, 2)),
        Err(WorkspaceMemoryError::JournalFull)
    );
    assert_eq!(journal.usage().preserve_pages, 1);
    assert_eq!(ledger.stats().live_workspace_frames, 1);
    journal
        .prepare(&mut ledger, preserve(4, a, 511, 1))
        .unwrap();
    assert_eq!(ledger.stats().live_workspace_frames, 1);
}

#[test]
fn wrong_physical_ledger_cannot_commit_or_refund_a_prepared_promise() {
    let (mut journal, mut ledger) = journal();
    let a = reserve(1, 1, 512);
    journal.prepare(&mut ledger, a).unwrap();
    journal.commit(&ledger, a).unwrap();
    let p = preserve(2, a, 0, 1);
    let prepared = journal.prepare(&mut ledger, p).unwrap();
    let mut wrong = FrameLedger::empty();
    assert_eq!(
        journal.commit(&wrong, p),
        Err(WorkspaceMemoryError::LedgerInvariant)
    );
    assert_eq!(
        journal.abort(&mut wrong, p),
        Err(WorkspaceMemoryError::LedgerInvariant)
    );
    assert_eq!(journal.observe(p), Ok(prepared));
    assert_eq!(journal.usage().preserve_pages, 1);
    assert_eq!(ledger.stats().live_workspace_frames, 1);
}

fn ledger_snapshot(ledger: &FrameLedger) -> [u64; 11] {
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

fn exchange(
    journal: &mut Journal,
    ledger: &mut FrameLedger,
    action: shared::workspace_memory_gateway::WorkspaceMemoryAction,
    request: MemoryOperationRequest,
) -> shared::workspace_memory_gateway::WorkspaceMemoryPage {
    use shared::workspace_memory_gateway::WorkspaceMemoryPage;
    let sent = WorkspaceMemoryPage::request(action, request).unwrap();
    let mut bytes = sent.encode().unwrap();
    journal
        .exchange_page(ledger, &mut bytes, &mut NoMaterialization)
        .unwrap();
    let response = WorkspaceMemoryPage::parse_digest_verified(&bytes).unwrap();
    assert_eq!(response.action(), action);
    assert_eq!(response.request_parts(), request);
    assert_eq!(response.correlation_digest(), sent.message_digest());
    response
}

#[test]
fn wire_retry_after_lost_prepare_and_commit_observes_original_physical_claim() {
    use shared::workspace_memory_gateway::{
        WorkspaceMemoryAction as A, WorkspaceMemoryStatus as S,
    };
    let (mut journal, mut ledger) = journal();
    let reserve = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        0,
        512,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 1,
            guard_high_pages: 1,
        },
    );
    let before = ledger_snapshot(&ledger);
    exchange(&mut journal, &mut ledger, A::Prepare, reserve); // reply deliberately discarded
    assert_eq!(journal.usage().virtual_pages, 514);
    let retry = exchange(&mut journal, &mut ledger, A::Prepare, reserve);
    assert_eq!(retry.state(), Some(MemoryOperationState::Prepared));
    assert_eq!(journal.usage().virtual_pages, 514);
    assert_eq!(ledger_snapshot(&ledger), before);
    exchange(&mut journal, &mut ledger, A::Commit, reserve);
    let preserve = MemoryOperationRequest {
        operation_id: 2,
        range: PageRange {
            base_page: 7,
            page_count: 2,
        },
        method: MemoryMethod::PreserveCommit,
        ..reserve
    };
    exchange(&mut journal, &mut ledger, A::Prepare, preserve);
    let claimed = ledger_snapshot(&ledger);
    assert_eq!(claimed[6] + 1, before[6]);
    assert_eq!(journal.usage().preserve_pages, 2);
    exchange(&mut journal, &mut ledger, A::Commit, preserve); // commit reply lost
    for action in [A::Prepare, A::Commit, A::Observe] {
        let response = exchange(&mut journal, &mut ledger, action, preserve);
        assert_eq!(response.status(), S::Success);
        assert_eq!(response.state(), Some(MemoryOperationState::Committed));
        assert_eq!(ledger_snapshot(&ledger), claimed);
        assert_eq!(journal.usage().preserve_pages, 2);
    }
    let rejected = exchange(&mut journal, &mut ledger, A::Abort, preserve);
    assert_eq!(rejected.status(), S::WrongState);
    assert_eq!(rejected.state(), None);
    assert_eq!(ledger_snapshot(&ledger), claimed);
    assert_eq!(journal.usage().preserve_pages, 2);
}

#[test]
fn wire_errors_never_fabricate_abort_and_confirmed_abort_refunds_once() {
    use shared::workspace_memory_gateway::{
        WorkspaceMemoryAction as A, WorkspaceMemoryStatus as S,
    };
    let (mut journal, mut ledger) = journal();
    let req = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        0,
        8,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 1,
            guard_high_pages: 1,
        },
    );
    let missing = exchange(&mut journal, &mut ledger, A::Observe, req);
    assert_eq!((missing.status(), missing.state()), (S::Stale, None));
    exchange(&mut journal, &mut ledger, A::Prepare, req);
    let before = (journal.usage(), ledger_snapshot(&ledger));
    for action in [A::Prepare, A::Commit, A::Abort, A::Observe] {
        let changed = MemoryOperationRequest {
            range: PageRange {
                page_count: 7,
                ..req.range
            },
            ..req
        };
        let rejected = exchange(&mut journal, &mut ledger, action, changed);
        assert_eq!((rejected.status(), rejected.state()), (S::Conflict, None));
        let wrong = MemoryOperationRequest {
            logical_workspace_generation: 20,
            ..req
        };
        let rejected = exchange(&mut journal, &mut ledger, action, wrong);
        assert_eq!((rejected.status(), rejected.state()), (S::Stale, None));
        assert_eq!((journal.usage(), ledger_snapshot(&ledger)), before);
    }
    exchange(&mut journal, &mut ledger, A::Abort, req); // terminal reply lost
    for action in [A::Abort, A::Observe, A::Prepare] {
        let response = exchange(&mut journal, &mut ledger, action, req);
        assert_eq!(response.state(), Some(MemoryOperationState::Aborted));
        assert_eq!(journal.usage().virtual_pages, 0);
        assert_eq!(ledger_snapshot(&ledger), before.1);
    }
    let huge = MemoryOperationRequest {
        operation_id: 2,
        object: MemoryObjectIdentity {
            slot: 2,
            generation: 1,
        },
        mapping: MappingIdentity { id: 2, epoch: 1 },
        range: PageRange {
            base_page: 0,
            page_count: 4096,
        },
        ..req
    };
    let rejected = exchange(&mut journal, &mut ledger, A::Prepare, huge);
    assert_eq!(
        (rejected.status(), rejected.state()),
        (S::ResourceExhausted, None)
    );
    assert_eq!(journal.observe(huge), Err(WorkspaceMemoryError::NotFound));
    assert_eq!(journal.usage().virtual_pages, 0);
}

#[test]
fn wire_response_and_corrupted_request_are_effect_free_at_hs_entry() {
    use shared::workspace_memory_gateway::{
        WorkspaceMemoryAction as A, WorkspaceMemoryGatewayError as E, WorkspaceMemoryPage,
        WorkspaceMemoryStatus as S,
    };
    let (mut journal, mut ledger) = journal();
    let req = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        0,
        8,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 1,
            guard_high_pages: 1,
        },
    );
    let sent = WorkspaceMemoryPage::request(A::Prepare, req).unwrap();
    let mut response =
        WorkspaceMemoryPage::response(sent, S::Success, Some(MemoryOperationState::Prepared))
            .unwrap()
            .encode()
            .unwrap();
    let before = (journal.usage(), ledger_snapshot(&ledger));
    assert_eq!(
        journal.exchange_page(&mut ledger, &mut response, &mut NoMaterialization),
        Err(E::InvalidCombination)
    );
    let mut corrupted = sent.encode().unwrap();
    corrupted[128] ^= 1;
    assert_eq!(
        journal.exchange_page(&mut ledger, &mut corrupted, &mut NoMaterialization),
        Err(E::InvalidDigest)
    );
    assert_eq!((journal.usage(), ledger_snapshot(&ledger)), before);
    assert_eq!(journal.observe(req), Err(WorkspaceMemoryError::NotFound));
}

#[test]
fn prepare_capacity_status_proves_absence_and_exact_recovery_precedes_full_journal() {
    use shared::workspace_memory_gateway::{
        WorkspaceMemoryAction as A, WorkspaceMemoryStatus as S,
    };
    let (mut journal, mut ledger) = journal();
    let first = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        0,
        1,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 1,
            guard_high_pages: 1,
        },
    );
    for id in 1..=8 {
        let next = MemoryOperationRequest {
            operation_id: id,
            object: MemoryObjectIdentity {
                slot: id as u32,
                generation: 1,
            },
            mapping: MappingIdentity { id, epoch: 1 },
            ..first
        };
        assert_eq!(
            exchange(&mut journal, &mut ledger, A::Prepare, next).state(),
            Some(MemoryOperationState::Prepared)
        );
    }
    // The kernel may have lost any prior reply. An existing operation must still return its
    // exact state when journal capacity is exhausted; otherwise ResourceExhausted could cause
    // the kernel to close reissue and release a placement whose HS promise remained charged.
    let before = (journal.usage(), ledger_snapshot(&ledger));
    for (action, state) in [
        (A::Prepare, MemoryOperationState::Prepared),
        (A::Commit, MemoryOperationState::Committed),
        (A::Prepare, MemoryOperationState::Committed),
    ] {
        let response = exchange(&mut journal, &mut ledger, action, first);
        assert_eq!(
            (response.status(), response.state()),
            (S::Success, Some(state))
        );
    }
    let absent = MemoryOperationRequest {
        operation_id: 9,
        object: MemoryObjectIdentity {
            slot: 9,
            generation: 1,
        },
        mapping: MappingIdentity { id: 9, epoch: 1 },
        ..first
    };
    let response = exchange(&mut journal, &mut ledger, A::Prepare, absent);
    assert_eq!(
        (response.status(), response.state()),
        (S::ResourceExhausted, None)
    );
    assert_eq!(journal.observe(absent), Err(WorkspaceMemoryError::NotFound));
    assert_eq!((journal.usage(), ledger_snapshot(&ledger)), before);
    let second = MemoryOperationRequest {
        operation_id: 2,
        object: MemoryObjectIdentity {
            slot: 2,
            generation: 1,
        },
        mapping: MappingIdentity { id: 2, epoch: 1 },
        ..first
    };
    assert_eq!(
        exchange(&mut journal, &mut ledger, A::Abort, second).state(),
        Some(MemoryOperationState::Aborted)
    );
    assert_eq!(
        exchange(&mut journal, &mut ledger, A::Prepare, second).state(),
        Some(MemoryOperationState::Aborted)
    );
}

#[test]
fn resident_parent_headroom_includes_prepared_and_committed_children_without_resident_charge() {
    let mut storage = MaybeUninit::<Journal>::uninit();
    let journal = Journal::init_in_place(&mut storage);
    let mut ledger = FrameLedger::build(
        &[Interval::from_start_bytes(0x8000_0000, 8 * FRAME_BYTES).unwrap()],
        &[],
    )
    .unwrap();
    let initial = WorkspaceMemoryUsage {
        virtual_pages: 3,
        preserve_pages: 2,
        resident_pages: 3,
    };
    journal
        .bind(
            &mut ledger,
            binding(
                workspace(3, 1),
                MemoryPageLimits {
                    virtual_pages: 100,
                    preserve_pages: 100,
                    resident_pages: 6,
                },
            ),
            initial,
        )
        .unwrap();
    let a = reserve(1, 1, 10);
    let b = reserve(2, 2, 10);
    for request in [a, b] {
        journal.prepare(&mut ledger, request).unwrap();
        journal.commit(&ledger, request).unwrap();
    }
    let p = preserve(3, a, 0, 2);
    journal.prepare(&mut ledger, p).unwrap();
    let q = preserve(4, b, 0, 2);
    let snapshot = (
        journal.usage(),
        ledger_snapshot(&ledger),
        journal.last_operation_id,
    );
    assert_eq!(
        journal.prepare(&mut ledger, q),
        Err(WorkspaceMemoryError::Capacity)
    );
    assert_eq!(journal.observe(q), Err(WorkspaceMemoryError::NotFound));
    assert_eq!(
        (
            journal.usage(),
            ledger_snapshot(&ledger),
            journal.last_operation_id
        ),
        snapshot
    );
    journal.commit(&ledger, p).unwrap();
    assert_eq!(
        journal.prepare(&mut ledger, q),
        Err(WorkspaceMemoryError::Capacity)
    );
    let q = preserve(4, b, 0, 1);
    journal.prepare(&mut ledger, q).unwrap();
    // Existing boot mutable pages are already in Resident; adding initial Preserve again
    // would wrongly reject this exact boundary (3 actual + 2 + 1 future == 6).
    assert_eq!(journal.usage().preserve_pages, 5);
    assert_eq!(journal.usage().resident_pages, initial.resident_pages);
    assert_eq!(
        journal.prepare(&mut ledger, p).unwrap().state,
        MemoryOperationState::Committed
    );
    assert_eq!(
        journal.prepare(&mut ledger, q).unwrap().state,
        MemoryOperationState::Prepared
    );
    let r = preserve(5, a, 2, 1);
    assert_eq!(
        journal.prepare(&mut ledger, r),
        Err(WorkspaceMemoryError::Capacity)
    );
    let aborted = journal.abort(&mut ledger, q).unwrap();
    assert_eq!(journal.abort(&mut ledger, q), Ok(aborted));
    assert_eq!(journal.prepare(&mut ledger, q), Ok(aborted));
    journal.prepare(&mut ledger, r).unwrap();
    assert_eq!(journal.usage().resident_pages, initial.resident_pages);
    assert_eq!(journal.usage().preserve_pages, 5);
}

#[test]
fn zero_resident_ceiling_rejects_preserve_before_physical_or_journal_publication() {
    let (mut journal, mut ledger) = journal();
    journal.binding.as_mut().unwrap().limits.resident_pages = 0;
    let r = reserve(1, 1, 8);
    journal.prepare(&mut ledger, r).unwrap();
    journal.commit(&ledger, r).unwrap();
    let p = preserve(2, r, 0, 1);
    let snapshot = (
        journal.usage(),
        ledger_snapshot(&ledger),
        journal.last_operation_id,
    );
    use shared::workspace_memory_gateway::{
        WorkspaceMemoryAction as A, WorkspaceMemoryStatus as S,
    };
    let result = exchange(&mut journal, &mut ledger, A::Prepare, p);
    assert_eq!(
        (result.status(), result.state()),
        (S::ResourceExhausted, None)
    );
    assert_eq!(journal.observe(p), Err(WorkspaceMemoryError::NotFound));
    assert_eq!(
        (
            journal.usage(),
            ledger_snapshot(&ledger),
            journal.last_operation_id
        ),
        snapshot
    );
    assert!(journal.extents.iter().all(Option::is_none));
}

#[test]
fn exact_transport_closure_returns_resident_headroom_but_does_not_refund_preserve() {
    let (mut journal, mut ledger) = journal();
    journal.binding.as_mut().unwrap().limits.resident_pages = 4;
    // The original boot owner charged two temporary transport pages and two semantic pages.
    journal.usage = WorkspaceMemoryUsage {
        virtual_pages: 4,
        preserve_pages: 2,
        resident_pages: 4,
    };
    let r = reserve(1, 1, 8);
    journal.prepare(&mut ledger, r).unwrap();
    journal.commit(&ledger, r).unwrap();
    let p = preserve(2, r, 0, 2);
    assert_eq!(
        journal.prepare(&mut ledger, p),
        Err(WorkspaceMemoryError::Capacity)
    );
    journal.release_boot_transport_pages(2);
    journal.prepare(&mut ledger, p).unwrap();
    journal.commit(&ledger, p).unwrap();
    assert_eq!(journal.usage().resident_pages, 2);
    assert_eq!(journal.usage().preserve_pages, 4);
    assert_eq!(
        journal.prepare(&mut ledger, preserve(3, r, 2, 1)),
        Err(WorkspaceMemoryError::Capacity)
    );
}

#[test]
fn materialization_rejects_noncommitted_or_nonexact_pages_before_data_plane() {
    let (mut journal, mut ledger) = journal();
    let reserve = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        0,
        512,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    journal.prepare(&mut ledger, reserve).unwrap();
    journal.commit(&ledger, reserve).unwrap();
    let preserve = MemoryOperationRequest {
        operation_id: 2,
        method: MemoryMethod::PreserveCommit,
        range: PageRange {
            base_page: 7,
            page_count: 2,
        },
        ..reserve
    };
    journal.prepare(&mut ledger, preserve).unwrap();
    assert_eq!(
        journal.materialize(&ledger, reserve, 0, &mut NoMaterialization),
        Err(WorkspaceMemoryError::WrongState)
    );
    assert_eq!(
        journal.materialize(&ledger, preserve, 7, &mut NoMaterialization),
        Err(WorkspaceMemoryError::WrongState)
    );
    journal.commit(&ledger, preserve).unwrap();
    for page in [0, 6, 9, 512, u64::MAX] {
        assert_eq!(
            journal.materialize(&ledger, preserve, page, &mut NoMaterialization),
            Err(WorkspaceMemoryError::InvalidRequest)
        );
    }
    let changed = MemoryOperationRequest {
        mapping: MappingIdentity { id: 1, epoch: 2 },
        ..preserve
    };
    assert_eq!(
        journal.materialize(&ledger, changed, 7, &mut NoMaterialization),
        Err(WorkspaceMemoryError::Conflict)
    );
    let changed = MemoryOperationRequest {
        workspace: workspace(3, 2),
        ..preserve
    };
    assert_eq!(
        journal.materialize(&ledger, changed, 7, &mut NoMaterialization),
        Err(WorkspaceMemoryError::Stale)
    );
    assert_eq!(journal.usage().resident_pages, 0);
}

#[test]
fn materialized_pages_are_not_charged_again_as_future_resident_demand() {
    struct Data(usize);
    impl WorkspaceMemoryDataPlane for Data {
        fn copy_cache_page(&self, _: usize, _: &WorkspaceFrameLease, _: usize, _: &mut [u8; 4096]) {
            panic!("this fixture has no sealed cache contents");
        }

        fn commit_cache_write(&mut self, _: usize, _: &WorkspaceFrameLease, _: usize, _: &[u8]) {
            panic!("private-only data plane wrote cache contents")
        }

        fn preflight(
            &self,
            _: usize,
            _: &WorkspaceFrameLease,
            _: bool,
        ) -> Result<(), WorkspaceMemoryError> {
            Ok(())
        }
        fn preflight_sealed(
            &self,
            _: usize,
            _: &WorkspaceFrameLease,
            _: bool,
        ) -> Result<(), WorkspaceMemoryError> {
            panic!("private-only data plane used for sealed cache")
        }
        fn commit_seal(&mut self, _: usize, _: &WorkspaceFrameLease, _: bool) {
            panic!("private-only data plane sealed cache")
        }
        fn commit_materialize(&mut self, _: usize, _: &WorkspaceFrameLease, _: usize, _: bool) {
            self.0 += 1;
        }
        fn commit_release(
            &mut self,
            _: usize,
            _: &WorkspaceFrameLease,
            _: core::ops::Range<usize>,
            _: bool,
            _: bool,
            _: bool,
        ) {
            panic!("unexpected release")
        }
    }
    let (mut journal, mut ledger) = journal();
    journal.binding.as_mut().unwrap().limits.resident_pages = 2;
    let reserve = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        0,
        512,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    journal.prepare(&mut ledger, reserve).unwrap();
    journal.commit(&ledger, reserve).unwrap();
    let first = MemoryOperationRequest {
        operation_id: 2,
        method: MemoryMethod::PreserveCommit,
        range: PageRange {
            base_page: 7,
            page_count: 1,
        },
        ..reserve
    };
    journal.prepare(&mut ledger, first).unwrap();
    journal.commit(&ledger, first).unwrap();
    let mut data = Data(0);
    let backing = journal.materialize(&ledger, first, 7, &mut data).unwrap();
    assert_eq!(
        journal.materialize(&ledger, first, 7, &mut data),
        Ok(backing)
    );
    assert_eq!(data.0, 1);
    assert_eq!(journal.usage().resident_pages, 1);
    let second = MemoryOperationRequest {
        operation_id: 3,
        range: PageRange {
            base_page: 8,
            page_count: 1,
        },
        ..first
    };
    journal.prepare(&mut ledger, second).unwrap();
    journal.commit(&ledger, second).unwrap();
    journal.materialize(&ledger, second, 8, &mut data).unwrap();
    let third = MemoryOperationRequest {
        operation_id: 4,
        range: PageRange {
            base_page: 9,
            page_count: 1,
        },
        ..first
    };
    assert_eq!(
        journal.prepare(&mut ledger, third),
        Err(WorkspaceMemoryError::Capacity)
    );
    assert_eq!(journal.usage().resident_pages, 2);
    assert_eq!(journal.usage().preserve_pages, 2);
    assert_eq!(data.0, 2);
}

#[derive(Default)]
struct ReleaseData {
    fail_slot: Option<usize>,
    releases: std::vec::Vec<(usize, core::ops::Range<usize>, bool, bool, bool)>,
}
impl WorkspaceMemoryDataPlane for ReleaseData {
    fn copy_cache_page(&self, _: usize, _: &WorkspaceFrameLease, _: usize, _: &mut [u8; 4096]) {
        panic!("this fixture has no sealed cache contents");
    }

    fn commit_cache_write(&mut self, _: usize, _: &WorkspaceFrameLease, _: usize, _: &[u8]) {
        panic!("private-only data plane wrote cache contents")
    }

    fn preflight(
        &self,
        slot: usize,
        _: &WorkspaceFrameLease,
        _: bool,
    ) -> Result<(), WorkspaceMemoryError> {
        if self.fail_slot == Some(slot) {
            Err(WorkspaceMemoryError::LedgerInvariant)
        } else {
            Ok(())
        }
    }
    fn preflight_sealed(
        &self,
        _: usize,
        _: &WorkspaceFrameLease,
        _: bool,
    ) -> Result<(), WorkspaceMemoryError> {
        panic!("private-only data plane used for sealed cache")
    }
    fn commit_seal(&mut self, _: usize, _: &WorkspaceFrameLease, _: bool) {
        panic!("private-only data plane sealed cache")
    }
    fn commit_materialize(&mut self, _: usize, _: &WorkspaceFrameLease, _: usize, _: bool) {}
    fn commit_release(
        &mut self,
        slot: usize,
        _: &WorkspaceFrameLease,
        pages: core::ops::Range<usize>,
        mapped: bool,
        retain: bool,
        release: bool,
    ) {
        self.releases.push((slot, pages, mapped, retain, release));
    }
}

fn release_fixture() -> (
    Journal,
    FrameLedger,
    MemoryOperationRequest,
    MemoryOperationRequest,
) {
    let (mut j, mut ledger) = journal();
    let reserve = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        0,
        1024,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 1,
            guard_high_pages: 1,
        },
    );
    j.prepare(&mut ledger, reserve).unwrap();
    j.commit(&ledger, reserve).unwrap();
    let preserve = MemoryOperationRequest {
        operation_id: 2,
        range: PageRange {
            base_page: 508,
            page_count: 8,
        },
        method: MemoryMethod::PreserveCommit,
        ..reserve
    };
    j.prepare(&mut ledger, preserve).unwrap();
    j.commit(&ledger, preserve).unwrap();
    (j, ledger, reserve, preserve)
}

#[test]
fn release_preflights_entire_range_before_any_scrub_or_refund() {
    let (mut j, mut ledger, reserve, preserve) = release_fixture();
    let mut data = ReleaseData::default();
    j.materialize(&ledger, preserve, 509, &mut data).unwrap();
    j.materialize(&ledger, preserve, 514, &mut data).unwrap();
    let usage = j.usage();
    let stats = ledger_snapshot(&ledger);
    data.fail_slot = Some(1);
    assert_eq!(
        j.release(&mut ledger, preserve, &mut data),
        Err(WorkspaceMemoryError::LedgerInvariant)
    );
    assert!(data.releases.is_empty());
    assert_eq!(j.usage(), usage);
    assert_eq!(ledger_snapshot(&ledger), stats);
    assert_eq!(
        j.observe(preserve).unwrap().state,
        MemoryOperationState::Committed
    );
    assert_eq!(
        j.release(&mut ledger, reserve, &mut data),
        Err(WorkspaceMemoryError::WrongState)
    );
    data.fail_slot = None;
    let response = j.release(&mut ledger, preserve, &mut data).unwrap();
    assert_eq!(response.state, MemoryOperationState::Released);
    assert_eq!(data.releases.len(), 2);
    assert_eq!(j.usage().preserve_pages, 0);
    assert_eq!(j.usage().resident_pages, 0);
    assert_eq!(ledger.stats().live_workspace_frames, 0);
    // Lost reply replays the old terminal observation without touching a now-free/reused slot.
    assert_eq!(j.release(&mut ledger, preserve, &mut data), Ok(response));
    assert_eq!(j.observe(preserve), Ok(response));
    assert_eq!(data.releases.len(), 2);
    for action in [
        WorkspaceMemoryAction::Prepare,
        WorkspaceMemoryAction::Commit,
        WorkspaceMemoryAction::Abort,
        WorkspaceMemoryAction::Materialize,
    ] {
        let result = match action {
            WorkspaceMemoryAction::Prepare => j.prepare(&mut ledger, preserve),
            WorkspaceMemoryAction::Commit => j.commit(&ledger, preserve),
            WorkspaceMemoryAction::Abort => j.abort(&mut ledger, preserve),
            WorkspaceMemoryAction::Materialize => j
                .materialize(&ledger, preserve, 509, &mut data)
                .map(|_| response),
            _ => unreachable!(),
        };
        assert_eq!(result, Err(WorkspaceMemoryError::WrongState));
    }
    assert_eq!(
        j.release(&mut ledger, reserve, &mut data).unwrap().state,
        MemoryOperationState::Released
    );
    assert_eq!(j.usage(), WorkspaceMemoryUsage::default());
}

#[test]
fn release_keeps_sibling_residents_and_reserved_extent_then_returns_headroom() {
    let (mut j, mut ledger, _, preserve) = release_fixture();
    let sibling = MemoryOperationRequest {
        operation_id: 3,
        range: PageRange {
            base_page: 507,
            page_count: 1,
        },
        ..preserve
    };
    j.prepare(&mut ledger, sibling).unwrap();
    j.commit(&ledger, sibling).unwrap();
    let mut data = ReleaseData::default();
    j.materialize(&ledger, preserve, 509, &mut data).unwrap();
    j.materialize(&ledger, sibling, 507, &mut data).unwrap();
    let live = j.materialize(&ledger, sibling, 507, &mut data).unwrap();
    j.release(&mut ledger, preserve, &mut data).unwrap();
    assert_eq!(data.releases[0], (0, 508..512, true, true, false));
    assert_eq!(data.releases[1], (1, 0..4, false, false, true));
    assert_eq!(ledger.stats().live_workspace_frames, 1);
    assert_eq!(j.usage().preserve_pages, 1);
    assert_eq!(j.usage().resident_pages, 1);
    assert_eq!(j.materialize(&ledger, sibling, 507, &mut data), Ok(live));
    // Both actual Resident and unmaterialized demand were returned exactly once.
    j.binding.as_mut().unwrap().limits.resident_pages = 2;
    let next = MemoryOperationRequest {
        operation_id: 4,
        range: PageRange {
            base_page: 509,
            page_count: 1,
        },
        ..preserve
    };
    j.prepare(&mut ledger, next).unwrap();
    j.commit(&ledger, next).unwrap();
    j.materialize(&ledger, next, 509, &mut data).unwrap();
    let next_usage = j.usage();
    j.release(&mut ledger, preserve, &mut data).unwrap();
    assert_eq!(j.usage(), next_usage); // old range tombstone cannot release the new promise
    j.release(&mut ledger, sibling, &mut data).unwrap();
    assert_eq!(j.usage().preserve_pages, 1);
    assert_eq!(j.usage().resident_pages, 1);
}

#[test]
fn release_rejects_prepared_partial_stale_and_overlapping_owner() {
    let (mut j, mut ledger, reserve, preserve) = release_fixture();
    let mut data = ReleaseData::default();
    let sibling = MemoryOperationRequest {
        operation_id: 3,
        range: PageRange {
            base_page: 0,
            page_count: 1,
        },
        ..preserve
    };
    j.prepare(&mut ledger, sibling).unwrap();
    assert_eq!(
        j.release(&mut ledger, sibling, &mut data),
        Err(WorkspaceMemoryError::WrongState)
    );
    let partial = MemoryOperationRequest {
        range: PageRange {
            base_page: 508,
            page_count: 4,
        },
        ..preserve
    };
    assert_eq!(
        j.release(&mut ledger, partial, &mut data),
        Err(WorkspaceMemoryError::Conflict)
    );
    let stale = MemoryOperationRequest {
        boot_generation: preserve.boot_generation + 1,
        ..preserve
    };
    assert_eq!(
        j.release(&mut ledger, stale, &mut data),
        Err(WorkspaceMemoryError::Stale)
    );
    let before = j.usage();
    let stats = ledger_snapshot(&ledger);
    let slot = j.find_op(sibling).unwrap();
    j.ops[slot].as_mut().unwrap().request.range = preserve.range; // adversarial journal overlap
    assert_eq!(
        j.release(&mut ledger, preserve, &mut data),
        Err(WorkspaceMemoryError::LedgerInvariant)
    );
    assert_eq!(j.usage(), before);
    assert_eq!(ledger_snapshot(&ledger), stats);
    assert!(data.releases.is_empty());
    j.ops[slot].as_mut().unwrap().request = sibling;
    j.release(&mut ledger, preserve, &mut data).unwrap();
    assert_eq!(
        j.release(&mut ledger, reserve, &mut data),
        Err(WorkspaceMemoryError::WrongState)
    );
    j.abort(&mut ledger, sibling).unwrap();
    assert_eq!(
        j.release(&mut ledger, sibling, &mut data),
        Err(WorkspaceMemoryError::WrongState)
    );
    j.release(&mut ledger, reserve, &mut data).unwrap();
    let reused = MemoryOperationRequest {
        operation_id: 4,
        ..reserve
    };
    assert_eq!(
        j.prepare(&mut ledger, reused),
        Err(WorkspaceMemoryError::Stale)
    );
    let advanced = MemoryOperationRequest {
        object: MemoryObjectIdentity {
            generation: 2,
            ..reused.object
        },
        mapping: MappingIdentity {
            epoch: 2,
            ..reused.mapping
        },
        ..reused
    };
    j.prepare(&mut ledger, advanced).unwrap();
    let used = j.usage();
    j.release(&mut ledger, reserve, &mut data).unwrap();
    assert_eq!(j.usage(), used);
}

fn decommit_fixture() -> (
    Journal,
    FrameLedger,
    MemoryOperationRequest,
    MemoryOperationRequest,
) {
    let (mut j, mut ledger) = journal();
    let reserve = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        0,
        1024,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    j.prepare(&mut ledger, reserve).unwrap();
    j.commit(&ledger, reserve).unwrap();
    let preserve = MemoryOperationRequest {
        operation_id: 2,
        range: PageRange {
            base_page: 0,
            page_count: 8,
        },
        method: MemoryMethod::PreserveCommit,
        ..reserve
    };
    j.prepare(&mut ledger, preserve).unwrap();
    j.commit(&ledger, preserve).unwrap();
    (j, ledger, reserve, preserve)
}

fn cross_extent_decommit_fixture() -> (
    Journal,
    FrameLedger,
    MemoryOperationRequest,
    MemoryOperationRequest,
) {
    let (mut j, mut ledger) = journal();
    let reserve = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        0,
        1024,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    j.prepare(&mut ledger, reserve).unwrap();
    j.commit(&ledger, reserve).unwrap();
    let preserve = MemoryOperationRequest {
        operation_id: 2,
        range: PageRange {
            base_page: 510,
            page_count: 4,
        },
        method: MemoryMethod::PreserveCommit,
        ..reserve
    };
    j.prepare(&mut ledger, preserve).unwrap();
    j.commit(&ledger, preserve).unwrap();
    (j, ledger, reserve, preserve)
}

fn decommit_request(
    operation_id: u64,
    source: MemoryOperationRequest,
    base_page: u64,
    page_count: u64,
) -> MemoryOperationRequest {
    MemoryOperationRequest {
        operation_id,
        range: PageRange {
            base_page,
            page_count,
        },
        method: MemoryMethod::Decommit,
        ..source
    }
}

#[test]
fn partial_decommit_reclaims_owner_pages_and_old_release_keeps_recommit() {
    let (mut j, mut ledger, reserve, preserve) = decommit_fixture();
    let mut data = ReleaseData::default();
    j.materialize(&ledger, preserve, 0, &mut data).unwrap();
    j.materialize(&ledger, preserve, 2, &mut data).unwrap();

    let discard = decommit_request(3, preserve, 2, 2);
    let usage = j.usage();
    let stats = ledger_snapshot(&ledger);
    assert_eq!(
        j.prepare(&mut ledger, discard).unwrap().state,
        MemoryOperationState::Prepared
    );
    assert_eq!(j.usage(), usage);
    assert_eq!(ledger_snapshot(&ledger), stats);
    assert_eq!(
        j.materialize(&ledger, preserve, 3, &mut data),
        Err(WorkspaceMemoryError::WrongState)
    );

    assert_eq!(
        j.commit_decommit(&mut ledger, discard, &mut data)
            .unwrap()
            .state,
        MemoryOperationState::Committed
    );
    assert_eq!(j.usage().preserve_pages, 6);
    assert_eq!(j.usage().resident_pages, 1);
    assert_eq!(
        j.observe(preserve).unwrap().state,
        MemoryOperationState::Committed
    );

    let recommit = MemoryOperationRequest {
        operation_id: 4,
        range: PageRange {
            base_page: 2,
            page_count: 2,
        },
        method: MemoryMethod::PreserveCommit,
        ..preserve
    };
    j.prepare(&mut ledger, recommit).unwrap();
    j.commit(&ledger, recommit).unwrap();
    j.materialize(&ledger, recommit, 2, &mut data).unwrap();
    j.materialize(&ledger, recommit, 3, &mut data).unwrap();
    j.release(&mut ledger, preserve, &mut data).unwrap();
    assert_eq!(
        j.observe(preserve).unwrap().state,
        MemoryOperationState::Released
    );
    assert_eq!(
        j.observe(recommit).unwrap().state,
        MemoryOperationState::Committed
    );
    assert_eq!(j.usage().preserve_pages, 2);
    assert_eq!(j.usage().resident_pages, 2);
    assert!(j.materialize(&ledger, recommit, 2, &mut data).is_ok());
    assert_eq!(
        j.release(&mut ledger, reserve, &mut data),
        Err(WorkspaceMemoryError::WrongState)
    );
}

#[test]
fn acknowledge_retires_only_terminal_unowned_records_and_replays_after_deletion() {
    let (mut journal, mut ledger, reserve, preserve) = release_fixture();
    let mut data = ReleaseData::default();
    journal.release(&mut ledger, preserve, &mut data).unwrap();
    assert_eq!(
        journal.acknowledge(&ledger, preserve),
        Ok(MemoryOperationState::Acknowledged)
    );
    assert_eq!(
        journal.observe(preserve),
        Err(WorkspaceMemoryError::NotFound)
    );
    // The tombstone is represented by the monotonic operation high-water, so a lost ACK is
    // idempotent without retaining a second terminal record.
    assert_eq!(
        journal.acknowledge(&ledger, preserve),
        Ok(MemoryOperationState::Acknowledged)
    );
    assert_eq!(
        journal.acknowledge(&ledger, reserve),
        Err(WorkspaceMemoryError::WrongState)
    );
}

#[test]
fn acknowledge_rejects_live_or_referenced_records_without_side_effects() {
    let (mut journal, mut ledger, _reserve, preserve) = release_fixture();
    let usage = journal.usage();
    let stats = ledger_snapshot(&ledger);
    assert_eq!(
        journal.acknowledge(&ledger, preserve),
        Err(WorkspaceMemoryError::WrongState)
    );
    assert_eq!(journal.usage(), usage);
    assert_eq!(ledger_snapshot(&ledger), stats);
    journal
        .release(&mut ledger, preserve, &mut ReleaseData::default())
        .unwrap();
    assert_eq!(
        journal.acknowledge(&ledger, preserve),
        Ok(MemoryOperationState::Acknowledged)
    );
}

#[test]
fn virtual_identity_high_water_survives_ack_and_requires_new_object_and_mapping() {
    let (mut journal, mut ledger) = journal();
    let physical = workspace(3, 1);
    let old = request(
        1,
        physical,
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        100,
        8,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    journal.prepare(&mut ledger, old).unwrap();
    journal.commit(&ledger, old).unwrap();
    journal
        .release(&mut ledger, old, &mut NoMaterialization)
        .unwrap();
    journal.acknowledge(&ledger, old).unwrap();

    let reused = MemoryOperationRequest {
        operation_id: 2,
        ..old
    };
    assert_eq!(
        journal.prepare(&mut ledger, reused),
        Err(WorkspaceMemoryError::Stale)
    );
    let new_identity = MemoryOperationRequest {
        operation_id: 3,
        object: MemoryObjectIdentity {
            slot: 1,
            generation: 2,
        },
        mapping: MappingIdentity { id: 1, epoch: 2 },
        ..old
    };
    assert_eq!(
        journal.prepare(&mut ledger, new_identity).unwrap().state,
        MemoryOperationState::Prepared
    );
}

#[test]
fn fresh_virtual_locators_are_not_ordered_by_another_owners_epoch() {
    let (mut journal, mut ledger) = journal();
    let first = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 9,
        },
        MappingIdentity { id: 1, epoch: 9 },
        100,
        8,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    journal.prepare(&mut ledger, first).unwrap();
    journal.commit(&ledger, first).unwrap();
    journal
        .release(&mut ledger, first, &mut NoMaterialization)
        .unwrap();
    journal.acknowledge(&ledger, first).unwrap();
    let next = MemoryOperationRequest {
        operation_id: 2,
        object: MemoryObjectIdentity {
            slot: 2,
            generation: 1,
        },
        mapping: MappingIdentity { id: 2, epoch: 1 },
        ..first
    };
    assert_eq!(
        journal.prepare(&mut ledger, next).unwrap().state,
        MemoryOperationState::Prepared
    );
    journal.abort(&mut ledger, next).unwrap();
    journal.acknowledge(&ledger, next).unwrap();
    for stale in [
        MemoryOperationRequest {
            operation_id: 3,
            object: first.object,
            ..next
        },
        MemoryOperationRequest {
            operation_id: 3,
            mapping: first.mapping,
            ..next
        },
    ] {
        assert_eq!(
            journal.prepare(&mut ledger, stale),
            Err(WorkspaceMemoryError::Stale)
        );
    }
}

#[test]
fn tiny_journal_reuses_slots_for_many_terminal_decommit_cycles_without_aba() {
    type Tiny = WorkspaceMemoryJournal<3, 3>;
    let mut storage = MaybeUninit::<Tiny>::uninit();
    let journal = Tiny::init_in_place(&mut storage);
    let physical = workspace(3, 1);
    let limits = MemoryPageLimits {
        virtual_pages: 4096,
        preserve_pages: 4096,
        resident_pages: 4096,
    };
    let mut ledger = FrameLedger::build(
        &[Interval::from_start_bytes(0x8000_0000, 8 * FRAME_BYTES).unwrap()],
        &[],
    )
    .unwrap();
    journal
        .bind(
            &mut ledger,
            binding(physical, limits),
            WorkspaceMemoryUsage::default(),
        )
        .unwrap();
    let reserve = request(
        1,
        physical,
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        0,
        512,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    journal.prepare(&mut ledger, reserve).unwrap();
    journal.commit(&ledger, reserve).unwrap();

    let mut next_id = 2;
    for _ in 0..130 {
        let preserve = MemoryOperationRequest {
            operation_id: next_id,
            range: PageRange {
                base_page: 20,
                page_count: 1,
            },
            method: MemoryMethod::PreserveCommit,
            ..reserve
        };
        next_id += 1;
        journal.prepare(&mut ledger, preserve).unwrap();
        journal.commit(&ledger, preserve).unwrap();
        let discard = MemoryOperationRequest {
            operation_id: next_id,
            method: MemoryMethod::Decommit,
            ..preserve
        };
        next_id += 1;
        journal.prepare(&mut ledger, discard).unwrap();
        journal
            .commit_decommit(&mut ledger, discard, &mut ReleaseData::default())
            .unwrap();
        journal.acknowledge(&ledger, discard).unwrap();
        journal.acknowledge(&ledger, preserve).unwrap();
        assert_eq!(
            journal.usage(),
            WorkspaceMemoryUsage {
                virtual_pages: 512,
                preserve_pages: 0,
                resident_pages: 0
            }
        );
        assert_eq!(ledger.stats().live_workspace_frames, 0);
        assert!(journal.extents.iter().all(Option::is_none));
        assert_eq!(journal.last_operation_id, next_id - 1);
        for old in [preserve, discard] {
            assert_eq!(
                journal.acknowledge(&ledger, old),
                Ok(MemoryOperationState::Acknowledged)
            );
            assert_eq!(
                journal.prepare(&mut ledger, old),
                Err(WorkspaceMemoryError::Stale)
            );
        }
    }
    assert_eq!(journal.last_operation_id, next_id - 1);

    journal
        .release(&mut ledger, reserve, &mut ReleaseData::default())
        .unwrap();
    journal.acknowledge(&ledger, reserve).unwrap();
    let fresh = MemoryOperationRequest {
        operation_id: next_id,
        object: MemoryObjectIdentity {
            slot: 1,
            generation: 2,
        },
        mapping: MappingIdentity { id: 1, epoch: 2 },
        ..reserve
    };
    journal.prepare(&mut ledger, fresh).unwrap();
    assert_eq!(
        journal.prepare(&mut ledger, reserve),
        Err(WorkspaceMemoryError::Stale)
    );
}

#[test]
fn acknowledge_scans_unrelated_extent_before_deleting_terminal_record() {
    let (mut journal, mut ledger, reserve, preserve) = release_fixture();
    journal
        .release(&mut ledger, preserve, &mut ReleaseData::default())
        .unwrap();
    let other = MemoryOperationRequest {
        operation_id: 3,
        object: MemoryObjectIdentity {
            slot: 2,
            generation: 1,
        },
        mapping: MappingIdentity { id: 2, epoch: 1 },
        ..reserve
    };
    journal.prepare(&mut ledger, other).unwrap();
    journal.commit(&ledger, other).unwrap();
    let other_preserve = MemoryOperationRequest {
        operation_id: 4,
        range: PageRange {
            base_page: 509,
            page_count: 1,
        },
        method: MemoryMethod::PreserveCommit,
        ..other
    };
    journal.prepare(&mut ledger, other_preserve).unwrap();
    journal.commit(&ledger, other_preserve).unwrap();
    let extent = journal.extent_slot(other.object, 0).unwrap();
    journal.extents[extent].as_mut().unwrap().owners[0] = u8::MAX;
    assert_eq!(
        journal.acknowledge(&ledger, preserve),
        Err(WorkspaceMemoryError::LedgerInvariant)
    );
    assert!(journal.observe(preserve).is_ok());
}

#[test]
fn cross_extent_decommit_is_atomic_before_scrub_or_refund() {
    let (mut j, mut ledger, _, preserve) = cross_extent_decommit_fixture();
    let mut data = ReleaseData::default();
    let discard = decommit_request(3, preserve, 511, 2);
    j.prepare(&mut ledger, discard).unwrap();
    let usage = j.usage();
    let stats = ledger_snapshot(&ledger);
    data.fail_slot = Some(1);
    assert_eq!(
        j.commit_decommit(&mut ledger, discard, &mut data),
        Err(WorkspaceMemoryError::LedgerInvariant)
    );
    assert!(data.releases.is_empty());
    assert_eq!(j.usage(), usage);
    assert_eq!(ledger_snapshot(&ledger), stats);
    assert_eq!(
        j.observe(discard).unwrap().state,
        MemoryOperationState::Prepared
    );
    data.fail_slot = None;
    j.commit_decommit(&mut ledger, discard, &mut data).unwrap();
    assert_eq!(data.releases.len(), 2);
    assert_eq!(j.usage().preserve_pages, 2);
}

#[test]
fn decommit_can_span_committed_sources_without_touching_adjacent_pages() {
    let (mut j, mut ledger, _, first) = decommit_fixture();
    let second = MemoryOperationRequest {
        operation_id: 3,
        range: PageRange {
            base_page: 8,
            page_count: 4,
        },
        method: MemoryMethod::PreserveCommit,
        ..first
    };
    j.prepare(&mut ledger, second).unwrap();
    j.commit(&ledger, second).unwrap();
    let mut data = ReleaseData::default();
    j.materialize(&ledger, first, 6, &mut data).unwrap();
    j.materialize(&ledger, second, 8, &mut data).unwrap();
    let adjacent = j.materialize(&ledger, second, 9, &mut data).unwrap();

    let discard = decommit_request(4, first, 6, 3);
    j.prepare(&mut ledger, discard).unwrap();
    j.commit_decommit(&mut ledger, discard, &mut data).unwrap();
    assert_eq!(
        j.observe(first).unwrap().state,
        MemoryOperationState::Committed
    );
    assert_eq!(
        j.observe(second).unwrap().state,
        MemoryOperationState::Committed
    );
    assert_eq!(j.usage().preserve_pages, 9);
    assert_eq!(j.usage().resident_pages, 1);
    assert_eq!(j.materialize(&ledger, second, 9, &mut data), Ok(adjacent));
}

#[test]
fn decommit_gates_invalid_sources_overlaps_and_abort_without_effects() {
    let (mut j, mut ledger, reserve, preserve) = decommit_fixture();
    let mut data = ReleaseData::default();
    let missing = decommit_request(3, preserve, 8, 1);
    assert_eq!(
        j.prepare(&mut ledger, missing),
        Err(WorkspaceMemoryError::WrongState)
    );
    let wrong_mapping = MemoryOperationRequest {
        operation_id: 3,
        mapping: MappingIdentity { id: 1, epoch: 2 },
        ..decommit_request(3, preserve, 2, 1)
    };
    assert_eq!(
        j.prepare(&mut ledger, wrong_mapping),
        Err(WorkspaceMemoryError::InvalidRequest)
    );
    let wrong_object = MemoryOperationRequest {
        operation_id: 3,
        object: MemoryObjectIdentity {
            slot: 9,
            generation: 1,
        },
        ..decommit_request(3, preserve, 2, 1)
    };
    assert_eq!(
        j.prepare(&mut ledger, wrong_object),
        Err(WorkspaceMemoryError::InvalidRequest)
    );

    let second_reserve = MemoryOperationRequest {
        operation_id: 4,
        object: MemoryObjectIdentity {
            slot: 2,
            generation: 1,
        },
        mapping: MappingIdentity { id: 2, epoch: 1 },
        range: PageRange {
            base_page: 100,
            page_count: 8,
        },
        ..reserve
    };
    j.prepare(&mut ledger, second_reserve).unwrap();
    j.commit(&ledger, second_reserve).unwrap();
    let prepared_source = MemoryOperationRequest {
        operation_id: 5,
        method: MemoryMethod::PreserveCommit,
        ..second_reserve
    };
    j.prepare(&mut ledger, prepared_source).unwrap();
    assert_eq!(
        j.prepare(&mut ledger, decommit_request(6, prepared_source, 100, 1)),
        Err(WorkspaceMemoryError::WrongState)
    );
    j.abort(&mut ledger, prepared_source).unwrap();

    let first = decommit_request(7, preserve, 2, 2);
    let second = decommit_request(8, preserve, 3, 2);
    j.prepare(&mut ledger, first).unwrap();
    assert_eq!(
        j.prepare(&mut ledger, second),
        Err(WorkspaceMemoryError::Overlap)
    );
    let usage = j.usage();
    let stats = ledger_snapshot(&ledger);
    j.abort(&mut ledger, first).unwrap();
    assert_eq!(j.usage(), usage);
    assert_eq!(ledger_snapshot(&ledger), stats);
    assert_eq!(
        j.observe(first).unwrap().state,
        MemoryOperationState::Aborted
    );
    assert_eq!(
        j.commit_decommit(&mut ledger, first, &mut data),
        Err(WorkspaceMemoryError::WrongState)
    );
}

#[test]
fn full_decommit_releases_source_terminal_and_virtual_last() {
    let (mut j, mut ledger, reserve, preserve) = decommit_fixture();
    let mut data = ReleaseData::default();
    j.materialize(&ledger, preserve, 0, &mut data).unwrap();
    j.materialize(&ledger, preserve, 7, &mut data).unwrap();
    let discard = decommit_request(3, preserve, 0, 8);
    j.prepare(&mut ledger, discard).unwrap();
    j.commit_decommit(&mut ledger, discard, &mut data).unwrap();
    assert_eq!(
        j.observe(preserve).unwrap().state,
        MemoryOperationState::Released
    );
    assert_eq!(
        j.observe(discard).unwrap().state,
        MemoryOperationState::Committed
    );
    assert_eq!(
        j.usage(),
        WorkspaceMemoryUsage {
            virtual_pages: 1024,
            preserve_pages: 0,
            resident_pages: 0
        }
    );
    assert_eq!(ledger.stats().live_workspace_frames, 0);
    assert_eq!(data.releases, vec![(0, 0..8, true, false, true)]);
    assert_eq!(
        j.commit_decommit(&mut ledger, discard, &mut data)
            .unwrap()
            .state,
        MemoryOperationState::Committed
    );
    assert_eq!(data.releases.len(), 1);
    j.release(&mut ledger, reserve, &mut data).unwrap();
    assert_eq!(j.usage(), WorkspaceMemoryUsage::default());
}

#[test]
fn wire_commit_decommit_uses_the_real_data_plane() {
    use shared::workspace_memory_gateway::{WorkspaceMemoryAction, WorkspaceMemoryPage};
    let (mut j, mut ledger, _, preserve) = decommit_fixture();
    let discard = decommit_request(3, preserve, 2, 2);
    j.prepare(&mut ledger, discard).unwrap();
    let sent = WorkspaceMemoryPage::request(WorkspaceMemoryAction::Commit, discard).unwrap();
    let mut bytes = sent.encode().unwrap();
    let mut data = ReleaseData::default();
    j.exchange_page(&mut ledger, &mut bytes, &mut data).unwrap();
    let response = WorkspaceMemoryPage::parse_digest_verified(&bytes).unwrap();
    assert_eq!(
        response.status(),
        shared::workspace_memory_gateway::WorkspaceMemoryStatus::Success
    );
    assert_eq!(response.state(), Some(MemoryOperationState::Committed));
    assert_eq!(data.releases.len(), 1);
}

#[test]
fn decommit_refunds_only_remaining_promises_and_locks_only_owned_pages() {
    let (mut j, mut ledger, _, first) = decommit_fixture();
    j.binding.as_mut().unwrap().limits.resident_pages = 8;
    let mut data = ReleaseData::default();
    let discard = decommit_request(3, first, 2, 2);
    j.prepare(&mut ledger, discard).unwrap();
    assert_eq!(
        j.release(&mut ledger, first, &mut data),
        Err(WorkspaceMemoryError::WrongState)
    );
    assert!(data.releases.is_empty());
    j.commit_decommit(&mut ledger, discard, &mut data).unwrap();
    let second = MemoryOperationRequest {
        operation_id: 4,
        range: discard.range,
        method: MemoryMethod::PreserveCommit,
        ..first
    };
    // Every remaining promise must fit exactly: A has six pages, B has two.
    j.prepare(&mut ledger, second).unwrap();
    j.commit(&ledger, second).unwrap();
    assert_eq!(
        j.materialize(&ledger, first, 2, &mut data),
        Err(WorkspaceMemoryError::WrongState)
    );
    let second_discard = decommit_request(5, second, 2, 2);
    j.prepare(&mut ledger, second_discard).unwrap();
    // B's lock is inside A's immutable original range, but owns no current A page.
    j.release(&mut ledger, first, &mut data).unwrap();
    assert_eq!(j.usage().preserve_pages, 2);
    let stats = ledger_snapshot(&ledger);
    let calls = data.releases.len();
    j.commit_decommit(&mut ledger, discard, &mut NoMaterialization)
        .unwrap();
    assert_eq!(ledger_snapshot(&ledger), stats);
    assert_eq!(data.releases.len(), calls);
    j.abort(&mut ledger, second_discard).unwrap();
    j.materialize(&ledger, second, 2, &mut data).unwrap();
}

#[test]
fn disjoint_decommits_of_one_source_can_commit_in_either_order() {
    for reverse in [false, true] {
        let (mut j, mut ledger, _, first) = decommit_fixture();
        let left = decommit_request(3, first, 0, 4);
        let right = decommit_request(4, first, 4, 4);
        j.prepare(&mut ledger, left).unwrap();
        j.prepare(&mut ledger, right).unwrap();
        let order = if reverse {
            [right, left]
        } else {
            [left, right]
        };
        let mut data = ReleaseData::default();
        j.commit_decommit(&mut ledger, order[0], &mut data).unwrap();
        assert_eq!(
            j.observe(first).unwrap().state,
            MemoryOperationState::Committed
        );
        j.commit_decommit(&mut ledger, order[1], &mut data).unwrap();
        assert_eq!(
            j.observe(first).unwrap().state,
            MemoryOperationState::Released
        );
        assert_eq!(j.usage().preserve_pages, 0);
        assert_eq!(ledger.stats().live_workspace_frames, 0);
    }
}

#[derive(Default)]
struct CacheData {
    contents: std::collections::BTreeMap<(usize, usize), [u8; 4096]>,
    leaves: [Option<(u64, WorkspaceExtentAccess)>; 8],
    fail_slot: Option<usize>,
    stop_before_write: bool,
    writes: usize,
    seals: usize,
    releases: usize,
}

impl WorkspaceMemoryDataPlane for CacheData {
    fn copy_cache_page(
        &self,
        slot: usize,
        _: &WorkspaceFrameLease,
        page: usize,
        out: &mut [u8; 4096],
    ) {
        out.copy_from_slice(self.contents.get(&(slot, page)).unwrap_or(&[0; 4096]));
    }

    fn commit_cache_write(
        &mut self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        page: usize,
        bytes: &[u8],
    ) {
        self.preflight(slot, lease, true).unwrap();
        assert!(
            !self.stop_before_write,
            "test-only fail-stop at infallible copy boundary"
        );
        let mut contents = [0xa5; 4096];
        write_cache_page_contents(&mut contents, bytes);
        self.contents.insert((slot, page), contents);
        self.writes += 1;
    }
    fn preflight(
        &self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        mapped: bool,
    ) -> Result<(), WorkspaceMemoryError> {
        let expected = mapped.then_some((lease.epoch(), WorkspaceExtentAccess::Mutable));
        if self.fail_slot == Some(slot) || self.leaves[slot] != expected {
            return Err(WorkspaceMemoryError::LedgerInvariant);
        }
        Ok(())
    }
    fn preflight_sealed(
        &self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        execute: bool,
    ) -> Result<(), WorkspaceMemoryError> {
        if self.fail_slot == Some(slot)
            || self.leaves[slot] != Some((lease.epoch(), WorkspaceExtentAccess::Sealed { execute }))
        {
            return Err(WorkspaceMemoryError::LedgerInvariant);
        }
        Ok(())
    }
    fn commit_materialize(
        &mut self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        _: usize,
        mapped: bool,
    ) {
        self.preflight(slot, lease, mapped).unwrap();
        self.leaves[slot] = Some((lease.epoch(), WorkspaceExtentAccess::Mutable));
        self.writes += 1;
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
        _: core::ops::Range<usize>,
        mapped: bool,
        retain: bool,
        _: bool,
    ) {
        assert_eq!(self.leaves[slot].is_some(), mapped);
        if mapped {
            assert_eq!(self.leaves[slot].unwrap().0, lease.epoch());
        }
        if !retain {
            self.leaves[slot] = None;
        }
        self.releases += 1;
    }
}

#[test]
fn cache_writer_binds_actual_residency_payload_and_lease_before_copy_and_zero_tail() {
    use shared::workspace_memory_gateway::{WorkspaceMemoryPage, WorkspaceMemoryStatus};
    let (mut journal, mut ledger, _parent, request) = cache_fixture(2);
    let mut data = CacheData::default();
    let first = journal.materialize(&ledger, request, 0, &mut data).unwrap();
    let second_guess = shared::workspace_memory_gateway::WorkspaceResidentPage {
        guest_physical_address: first.guest_physical_address + 4096,
        ..first
    };
    let usage = journal.usage();
    for (index, backing, expected, actual) in [
        (1, second_guess, &[0x91][..], &[0x91][..]),
        (0, second_guess, &[0x91][..], &[0x91][..]),
        (
            0,
            shared::workspace_memory_gateway::WorkspaceResidentPage {
                lease_epoch: first.lease_epoch + 1,
                ..first
            },
            &[0x91][..],
            &[0x91][..],
        ),
        (0, first, &[0x91][..], &[0xff][..]),
    ] {
        let sent =
            WorkspaceMemoryPage::cache_write_request(request, index, backing, expected).unwrap();
        let mut wire = sent.encode().unwrap();
        journal
            .exchange_page_with_scratch(&mut ledger, &mut wire, &mut actual.to_vec(), &mut data)
            .unwrap();
        assert_ne!(
            WorkspaceMemoryPage::parse_digest_verified(&wire)
                .unwrap()
                .status(),
            WorkspaceMemoryStatus::Success
        );
        assert!(data.contents.is_empty());
        assert_eq!(journal.usage(), usage);
    }
    let second = journal.materialize(&ledger, request, 1, &mut data).unwrap();
    let mut body = [0x91; 137];
    let sent = WorkspaceMemoryPage::cache_write_request(request, 1, second, &body).unwrap();
    let usage = journal.usage();
    for _ in 0..2 {
        let mut wire = sent.encode().unwrap();
        journal
            .exchange_page_with_scratch(&mut ledger, &mut wire, &mut body, &mut data)
            .unwrap();
        let response = WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap();
        assert_eq!(response.status(), WorkspaceMemoryStatus::Success);
        assert_eq!(response.resident(), Some(second));
        let contents = &data.contents[&(0, 1)];
        assert_eq!(&contents[..body.len()], &body);
        assert!(contents[body.len()..].iter().all(|byte| *byte == 0));
        assert_eq!(journal.usage(), usage);
    }
    journal.seal(&ledger, request, &mut data).unwrap();
    let writes = data.writes;
    let mut wire = sent.encode().unwrap();
    journal
        .exchange_page_with_scratch(&mut ledger, &mut wire, &mut body, &mut data)
        .unwrap();
    assert_ne!(
        WorkspaceMemoryPage::parse_digest_verified(&wire)
            .unwrap()
            .status(),
        WorkspaceMemoryStatus::Success
    );
    assert_eq!(data.writes, writes);
    journal.release(&mut ledger, request, &mut data).unwrap();
    journal.acknowledge(&ledger, request).unwrap();
    wire = sent.encode().unwrap();
    journal
        .exchange_page_with_scratch(&mut ledger, &mut wire, &mut body, &mut data)
        .unwrap();
    assert_ne!(
        WorkspaceMemoryPage::parse_digest_verified(&wire)
            .unwrap()
            .status(),
        WorkspaceMemoryStatus::Success
    );
    assert_eq!(data.writes, writes);
}

fn cache_fixture(
    pages: u64,
) -> (
    Journal,
    FrameLedger,
    MemoryOperationRequest,
    MemoryOperationRequest,
) {
    cache_fixture_access(pages, true)
}

fn cache_fixture_access(
    pages: u64,
    execute: bool,
) -> (
    Journal,
    FrameLedger,
    MemoryOperationRequest,
    MemoryOperationRequest,
) {
    let (mut journal, mut ledger) = journal();
    journal.binding.as_mut().unwrap().limits.preserve_pages = 0;
    let parent = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        0,
        pages,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    journal.prepare(&mut ledger, parent).unwrap();
    journal.commit(&ledger, parent).unwrap();
    let cache = MemoryOperationRequest {
        operation_id: 2,
        method: MemoryMethod::CacheResident { execute },
        ..parent
    };
    journal.prepare(&mut ledger, cache).unwrap();
    journal.commit(&ledger, cache).unwrap();
    (journal, ledger, parent, cache)
}

#[test]
fn cache_resident_seal_and_release_preserve_exact_lease_without_preserve_charge() {
    let (mut journal, mut ledger, parent, cache) = cache_fixture(2);
    let mut data = CacheData::default();
    assert_eq!(journal.usage().preserve_pages, 0);
    assert_eq!(journal.usage().resident_pages, 0);
    assert_eq!(ledger.stats().live_workspace_frames, 1);
    let page = journal.materialize(&ledger, cache, 0, &mut data).unwrap();
    assert_eq!(
        journal.seal(&ledger, cache, &mut data),
        Err(WorkspaceMemoryError::WrongState)
    );
    journal.materialize(&ledger, cache, 1, &mut data).unwrap();
    assert_eq!(
        journal.seal(&ledger, cache, &mut data).unwrap().state,
        MemoryOperationState::Sealed
    );
    assert_eq!(data.writes, 2);
    assert_eq!(data.seals, 1);
    assert_eq!(
        journal.prepare(&mut ledger, cache).unwrap().state,
        MemoryOperationState::Sealed
    );
    assert_eq!(
        journal.commit(&ledger, cache).unwrap().state,
        MemoryOperationState::Sealed
    );
    assert_eq!(
        journal.seal(&ledger, cache, &mut data).unwrap().state,
        MemoryOperationState::Sealed
    );
    assert_eq!(
        journal.materialize(&ledger, cache, 0, &mut data).unwrap(),
        page
    );
    assert_eq!((data.writes, data.seals), (2, 1));
    assert_eq!(
        journal.acknowledge(&ledger, cache),
        Err(WorkspaceMemoryError::WrongState)
    );
    assert_eq!(
        journal.abort(&mut ledger, cache),
        Err(WorkspaceMemoryError::WrongState)
    );
    assert_eq!(
        journal.release(&mut ledger, parent, &mut data),
        Err(WorkspaceMemoryError::WrongState)
    );
    let changed = MemoryOperationRequest {
        method: MemoryMethod::CacheResident { execute: false },
        ..cache
    };
    assert_eq!(
        journal.seal(&ledger, changed, &mut data),
        Err(WorkspaceMemoryError::Conflict)
    );
    assert_eq!(
        journal
            .release(&mut ledger, cache, &mut data)
            .unwrap()
            .state,
        MemoryOperationState::Released
    );
    assert_eq!(journal.usage().resident_pages, 0);
    assert_eq!(journal.usage().preserve_pages, 0);
    assert_eq!(journal.usage().virtual_pages, 2);
    assert_eq!(ledger.stats().live_workspace_frames, 0);
    journal.release(&mut ledger, cache, &mut data).unwrap();
    assert_eq!(data.releases, 1);
    assert!(journal.materialize(&ledger, cache, 0, &mut data).is_err());
    assert!(journal.seal(&ledger, cache, &mut data).is_err());
    journal.release(&mut ledger, parent, &mut data).unwrap();
    assert_eq!(journal.usage(), WorkspaceMemoryUsage::default());
}

#[test]
fn cache_seal_preflights_all_extents_and_release_does_not_accept_writable_drift() {
    let (mut journal, mut ledger, _, cache) = cache_fixture(513);
    let mut data = CacheData::default();
    for page in 0..513 {
        journal
            .materialize(&ledger, cache, page, &mut data)
            .unwrap();
    }
    data.fail_slot = Some(1);
    let before = journal.usage();
    assert_eq!(
        journal.seal(&ledger, cache, &mut data),
        Err(WorkspaceMemoryError::LedgerInvariant)
    );
    assert_eq!(data.seals, 0);
    assert_eq!(
        journal.observe(cache).unwrap().state,
        MemoryOperationState::Committed
    );
    assert_eq!(journal.usage(), before);
    data.fail_slot = None;
    journal.seal(&ledger, cache, &mut data).unwrap();
    let sealed_second = data.leaves[1];
    data.leaves[1] = Some((sealed_second.unwrap().0, WorkspaceExtentAccess::Mutable));
    assert_eq!(
        journal.release(&mut ledger, cache, &mut data),
        Err(WorkspaceMemoryError::LedgerInvariant)
    );
    assert_eq!(data.releases, 0);
    assert_eq!(journal.usage(), before);
    assert_eq!(ledger.stats().live_workspace_frames, 2);
    data.leaves[1] = sealed_second;
    journal.release(&mut ledger, cache, &mut data).unwrap();
    assert_eq!(data.releases, 2);
    assert_eq!(journal.usage().resident_pages, 0);
    assert_eq!(ledger.stats().live_workspace_frames, 0);
}

#[test]
fn cache_whole_object_cannot_mix_with_private_preserve_or_decommit() {
    let (mut journal, mut ledger, _, cache) = cache_fixture(2);
    let usage = journal.usage();
    let private = MemoryOperationRequest {
        operation_id: 3,
        method: MemoryMethod::PreserveCommit,
        ..cache
    };
    assert_eq!(
        journal.prepare(&mut ledger, private),
        Err(WorkspaceMemoryError::Conflict)
    );
    let mut data = CacheData::default();
    journal.materialize(&ledger, cache, 0, &mut data).unwrap();
    let decommit = MemoryOperationRequest {
        operation_id: 3,
        range: PageRange {
            base_page: 0,
            page_count: 1,
        },
        method: MemoryMethod::Decommit,
        ..cache
    };
    assert_eq!(
        journal.prepare(&mut ledger, decommit),
        Err(WorkspaceMemoryError::WrongState)
    );
    let duplicate = MemoryOperationRequest {
        operation_id: 3,
        ..cache
    };
    assert_eq!(
        journal.prepare(&mut ledger, duplicate),
        Err(WorkspaceMemoryError::Conflict)
    );
    assert_eq!(journal.usage().virtual_pages, usage.virtual_pages);
    assert_eq!(journal.usage().preserve_pages, 0);
    assert_eq!(journal.usage().resident_pages, 1);
    assert_eq!(data.writes, 1);
    assert_eq!(ledger.stats().live_workspace_frames, 1);
}

#[test]
fn cache_parent_range_and_resident_admission_reject_before_claiming_frames() {
    let (mut journal, mut ledger) = journal();
    let parent = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        0,
        2,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    journal.prepare(&mut ledger, parent).unwrap();
    journal.commit(&ledger, parent).unwrap();
    let cache = MemoryOperationRequest {
        operation_id: 2,
        method: MemoryMethod::CacheResident { execute: false },
        ..parent
    };
    for bad in [
        MemoryOperationRequest {
            range: PageRange {
                base_page: 1,
                page_count: 1,
            },
            ..cache
        },
        MemoryOperationRequest {
            range: PageRange {
                base_page: 0,
                page_count: 1,
            },
            ..cache
        },
        MemoryOperationRequest {
            mapping: MappingIdentity { id: 2, epoch: 1 },
            ..cache
        },
    ] {
        assert!(journal.prepare(&mut ledger, bad).is_err());
        assert_eq!(ledger.stats().live_workspace_frames, 0);
    }
    journal.binding.as_mut().unwrap().limits.resident_pages = 1;
    assert_eq!(
        journal.prepare(&mut ledger, cache),
        Err(WorkspaceMemoryError::Capacity)
    );
    assert_eq!(ledger.stats().live_workspace_frames, 0);
    assert_eq!(journal.last_operation_id, 1);
    assert_eq!(
        journal.usage(),
        WorkspaceMemoryUsage {
            virtual_pages: 2,
            preserve_pages: 0,
            resident_pages: 0
        }
    );
}

#[test]
fn cache_reader_keeps_exact_sealed_owner_and_rejects_drift_before_copy() {
    use shared::workspace_memory_gateway::{WorkspaceMemoryPage, WorkspaceMemoryStatus};
    for execute in [false, true] {
        let (mut journal, mut ledger, _, request) = cache_fixture_access(2, execute);
        let mut data = CacheData::default();
        let first = journal.materialize(&ledger, request, 0, &mut data).unwrap();
        journal.materialize(&ledger, request, 1, &mut data).unwrap();
        let mut body = [0x91; 137];
        let mut wire = WorkspaceMemoryPage::cache_write_request(request, 0, first, &body)
            .unwrap()
            .encode()
            .unwrap();
        journal
            .exchange_page_with_scratch(&mut ledger, &mut wire, &mut body, &mut data)
            .unwrap();
        let read = WorkspaceMemoryPage::cache_read_request(request, 0, first).unwrap();
        let mut scratch = [0xff; 4096];
        wire = read.encode().unwrap();
        journal
            .exchange_page_with_scratch(&mut ledger, &mut wire, &mut scratch, &mut data)
            .unwrap();
        assert_ne!(
            WorkspaceMemoryPage::parse_digest_verified(&wire)
                .unwrap()
                .status(),
            WorkspaceMemoryStatus::Success
        );
        assert!(scratch.iter().all(|b| *b == 0));
        journal.seal(&ledger, request, &mut data).unwrap();
        let usage = journal.usage();
        let ledger_before = ledger_snapshot(&ledger);
        let receipt = journal.observe(request).unwrap();
        let calls = (data.writes, data.seals, data.releases);
        for case in 0..7 {
            let mut key = request;
            let mut backing = first;
            let mut page = 0;
            match case {
                1 => key.mapping.epoch += 1,
                2 => backing.lease_epoch += 1,
                3 => backing.guest_physical_address += 4096,
                4 => page = 1,
                5 => data.fail_slot = Some(0),
                6 => key.boot_generation += 1,
                _ => {}
            }
            wire = WorkspaceMemoryPage::cache_read_request(key, page, backing)
                .unwrap()
                .encode()
                .unwrap();
            scratch.fill(0xff);
            journal
                .exchange_page_with_scratch(&mut ledger, &mut wire, &mut scratch, &mut data)
                .unwrap();
            let response = WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap();
            if case == 0 {
                assert_eq!(response.status(), WorkspaceMemoryStatus::Success);
                assert_eq!(&scratch[..137], &body);
                assert!(scratch[137..].iter().all(|b| *b == 0));
                assert_eq!(
                    response.payload_digest(),
                    shared::workspace_memory_gateway::cache_page_read_digest(&scratch)
                );
            } else {
                assert_ne!(response.status(), WorkspaceMemoryStatus::Success);
                assert!(scratch.iter().all(|b| *b == 0));
                assert_eq!(response.payload_bytes(), 0);
                assert_eq!(response.payload_digest(), [0; 32]);
            }
            data.fail_slot = None;
            assert_eq!(journal.observe(request).unwrap(), receipt);
            assert_eq!(journal.usage(), usage);
            assert_eq!(ledger_snapshot(&ledger), ledger_before);
            assert_eq!((data.writes, data.seals, data.releases), calls);
        }
        journal.release(&mut ledger, request, &mut data).unwrap();
        for retired in [false, true] {
            if retired {
                journal.acknowledge(&ledger, request).unwrap();
            }
            wire = read.encode().unwrap();
            scratch.fill(0xff);
            journal
                .exchange_page_with_scratch(&mut ledger, &mut wire, &mut scratch, &mut data)
                .unwrap();
            assert_ne!(
                WorkspaceMemoryPage::parse_digest_verified(&wire)
                    .unwrap()
                    .status(),
                WorkspaceMemoryStatus::Success
            );
            assert!(scratch.iter().all(|b| *b == 0));
        }
    }
}

fn private_init_fixture(
    base: u64,
    pages: u64,
) -> (
    Journal,
    FrameLedger,
    MemoryOperationRequest,
    MemoryOperationRequest,
    CacheData,
) {
    let (mut journal, mut ledger) = journal();
    let parent = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        base,
        pages,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    journal.prepare(&mut ledger, parent).unwrap();
    journal.commit(&ledger, parent).unwrap();
    let preserve = MemoryOperationRequest {
        operation_id: 2,
        method: MemoryMethod::PreserveCommit,
        ..parent
    };
    journal.prepare(&mut ledger, preserve).unwrap();
    journal.commit(&ledger, preserve).unwrap();
    let mut data = CacheData::default();
    for index in base..base + pages {
        journal
            .materialize(&ledger, preserve, index, &mut data)
            .unwrap();
    }
    (journal, ledger, parent, preserve, data)
}

fn private_init_exchange(
    journal: &mut Journal,
    ledger: &mut FrameLedger,
    data: &mut CacheData,
    request: shared::workspace_memory_gateway::WorkspaceMemoryPage,
    scratch: &mut [u8],
) -> shared::workspace_memory_gateway::WorkspaceMemoryPage {
    use shared::workspace_memory_gateway::WorkspaceMemoryPage;
    let mut wire = request.encode().unwrap();
    journal
        .exchange_page_with_scratch(ledger, &mut wire, scratch, data)
        .unwrap();
    WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap()
}

#[test]
fn private_initialization_lost_replies_ack_replay_and_nonzero_page_cursor_are_exact() {
    use shared::workspace_memory_gateway::{WorkspaceMemoryPage, WorkspaceMemoryStatus};
    let (mut journal, mut ledger, _, preserve, mut data) = private_init_fixture(100, 2);
    let first = journal
        .materialize(&ledger, preserve, 100, &mut data)
        .unwrap();
    let second = journal
        .materialize(&ledger, preserve, 101, &mut data)
        .unwrap();
    let usage = journal.usage();
    let frames = ledger.stats();
    let mut bytes = [0x6a; 137];
    let init =
        WorkspaceMemoryPage::initialize_private_page_request(preserve, 100, first, &bytes).unwrap();
    let writes = data.writes;
    // The original HS operation actually applies; discard its reply, then replay the same wire.
    let _lost = private_init_exchange(&mut journal, &mut ledger, &mut data, init, &mut bytes);
    assert_eq!(data.writes, writes + 1);
    let reply = private_init_exchange(&mut journal, &mut ledger, &mut data, init, &mut bytes);
    assert_eq!(reply.status(), WorkspaceMemoryStatus::Success);
    assert_eq!(reply.correlation_digest(), init.message_digest());
    assert_eq!(data.writes, writes + 1);
    assert_eq!(&data.contents[&(0, 100)][..137], &bytes);
    assert!(data.contents[&(0, 100)][137..].iter().all(|b| *b == 0));
    let ack = WorkspaceMemoryPage::acknowledge_private_page_request(
        preserve,
        100,
        first,
        init.message_digest(),
    )
    .unwrap();
    let _lost_ack = private_init_exchange(&mut journal, &mut ledger, &mut data, ack, &mut []);
    let reply = private_init_exchange(&mut journal, &mut ledger, &mut data, ack, &mut []);
    assert_eq!(reply.status(), WorkspaceMemoryStatus::Success);
    assert_eq!(reply.state(), Some(MemoryOperationState::Committed));
    assert_eq!(reply.correlation_digest(), ack.message_digest());
    assert_ne!(reply.correlation_digest(), init.message_digest());
    assert_ne!(
        private_init_exchange(&mut journal, &mut ledger, &mut data, init, &mut bytes).status(),
        WorkspaceMemoryStatus::Success
    );
    let mut next_bytes = [0x91; 4096];
    let next =
        WorkspaceMemoryPage::initialize_private_page_request(preserve, 101, second, &next_bytes)
            .unwrap();
    assert_eq!(
        private_init_exchange(&mut journal, &mut ledger, &mut data, next, &mut next_bytes).status(),
        WorkspaceMemoryStatus::Success
    );
    assert_ne!(
        private_init_exchange(&mut journal, &mut ledger, &mut data, ack, &mut []).status(),
        WorkspaceMemoryStatus::Success
    );
    let next_ack = WorkspaceMemoryPage::acknowledge_private_page_request(
        preserve,
        101,
        second,
        next.message_digest(),
    )
    .unwrap();
    assert_eq!(
        private_init_exchange(&mut journal, &mut ledger, &mut data, next_ack, &mut []).status(),
        WorkspaceMemoryStatus::Success
    );
    assert_ne!(
        private_init_exchange(&mut journal, &mut ledger, &mut data, next, &mut next_bytes).status(),
        WorkspaceMemoryStatus::Success
    );
    assert_eq!(data.writes, writes + 2);
    assert_eq!(
        journal.ops[journal.find_op(preserve).unwrap()]
            .unwrap()
            .private_init_cursor,
        102
    );
    assert_eq!(journal.usage(), usage);
    let after = ledger.stats();
    assert_eq!(
        (
            after.source_ram_ranges,
            after.raw_ram_bytes,
            after.alignment_tail_bytes,
            after.frames,
            after.reserved,
            after.allocated,
            after.free,
            after.legacy_runtime_frames,
            after.live_boot_frames,
            after.live_workspace_frames,
            after.quarantined_frames,
        ),
        (
            frames.source_ram_ranges,
            frames.raw_ram_bytes,
            frames.alignment_tail_bytes,
            frames.frames,
            frames.reserved,
            frames.allocated,
            frames.free,
            frames.legacy_runtime_frames,
            frames.live_boot_frames,
            frames.live_workspace_frames,
            frames.quarantined_frames,
        )
    );
}

#[test]
fn private_initialization_rejects_wrong_intent_page_backing_and_ack_without_effects() {
    use shared::workspace_memory_gateway::{
        WorkspaceMemoryPage, WorkspaceMemoryStatus, WorkspaceResidentPage,
    };
    let (mut journal, mut ledger, _, preserve, mut data) = private_init_fixture(100, 2);
    let backing = journal
        .materialize(&ledger, preserve, 100, &mut data)
        .unwrap();
    let next = journal
        .materialize(&ledger, preserve, 101, &mut data)
        .unwrap();
    let mut bytes = [0x6a; 137];
    let init = WorkspaceMemoryPage::initialize_private_page_request(preserve, 100, backing, &bytes)
        .unwrap();
    let early_ack = WorkspaceMemoryPage::acknowledge_private_page_request(
        preserve,
        100,
        backing,
        init.message_digest(),
    )
    .unwrap();
    let op = journal.find_op(preserve).unwrap();
    let before = journal.ops[op];
    let writes = data.writes;
    for sent in [
        early_ack,
        WorkspaceMemoryPage::initialize_private_page_request(preserve, 101, next, &bytes).unwrap(),
        WorkspaceMemoryPage::initialize_private_page_request(preserve, 100, next, &bytes).unwrap(),
        WorkspaceMemoryPage::initialize_private_page_request(
            preserve,
            100,
            WorkspaceResidentPage {
                lease_epoch: backing.lease_epoch + 1,
                ..backing
            },
            &bytes,
        )
        .unwrap(),
        WorkspaceMemoryPage::initialize_private_page_request(
            MemoryOperationRequest {
                operation_id: preserve.operation_id + 1,
                ..preserve
            },
            100,
            backing,
            &bytes,
        )
        .unwrap(),
        WorkspaceMemoryPage::initialize_private_page_request(
            MemoryOperationRequest {
                mapping: MappingIdentity {
                    id: 99,
                    ..preserve.mapping
                },
                ..preserve
            },
            100,
            backing,
            &bytes,
        )
        .unwrap(),
        WorkspaceMemoryPage::initialize_private_page_request(
            MemoryOperationRequest {
                boot_generation: preserve.boot_generation + 1,
                ..preserve
            },
            100,
            backing,
            &bytes,
        )
        .unwrap(),
    ] {
        assert_ne!(
            private_init_exchange(&mut journal, &mut ledger, &mut data, sent, &mut bytes).status(),
            WorkspaceMemoryStatus::Success
        );
        assert_eq!(journal.ops[op], before);
        assert_eq!(data.writes, writes);
    }
    let mut wrong_bytes = [0x7b; 137];
    assert_ne!(
        private_init_exchange(&mut journal, &mut ledger, &mut data, init, &mut wrong_bytes)
            .status(),
        WorkspaceMemoryStatus::Success
    );
    assert_eq!(journal.ops[op], before);
    assert_eq!(
        private_init_exchange(&mut journal, &mut ledger, &mut data, init, &mut bytes).status(),
        WorkspaceMemoryStatus::Success
    );
    let applied = journal.ops[op];
    let writes = data.writes;
    let changed =
        WorkspaceMemoryPage::initialize_private_page_request(preserve, 100, backing, &wrong_bytes)
            .unwrap();
    assert_ne!(
        private_init_exchange(
            &mut journal,
            &mut ledger,
            &mut data,
            changed,
            &mut wrong_bytes
        )
        .status(),
        WorkspaceMemoryStatus::Success
    );
    for ack in [
        WorkspaceMemoryPage::acknowledge_private_page_request(preserve, 100, backing, [0x44; 32])
            .unwrap(),
        WorkspaceMemoryPage::acknowledge_private_page_request(
            preserve,
            101,
            next,
            init.message_digest(),
        )
        .unwrap(),
        WorkspaceMemoryPage::acknowledge_private_page_request(
            preserve,
            100,
            next,
            init.message_digest(),
        )
        .unwrap(),
    ] {
        assert_ne!(
            private_init_exchange(&mut journal, &mut ledger, &mut data, ack, &mut []).status(),
            WorkspaceMemoryStatus::Success
        );
        assert_eq!(journal.ops[op], applied);
    }
    data.fail_slot = Some(0);
    assert_ne!(
        private_init_exchange(&mut journal, &mut ledger, &mut data, init, &mut bytes).status(),
        WorkspaceMemoryStatus::Success
    );
    assert_eq!(journal.ops[op], applied);
    assert_eq!(data.writes, writes);
}

#[test]
fn private_initialization_release_closes_idle_intent_applied_and_page_acknowledged() {
    use shared::workspace_memory_gateway::{WorkspaceMemoryPage, WorkspaceMemoryStatus};
    for phase in [
        PrivateInitPhase::Idle,
        PrivateInitPhase::Intent,
        PrivateInitPhase::Applied,
        PrivateInitPhase::Acknowledged,
    ] {
        let (mut journal, mut ledger, parent, preserve, mut data) = private_init_fixture(100, 2);
        let backing = journal
            .materialize(&ledger, preserve, 100, &mut data)
            .unwrap();
        let mut bytes = [0x6a; 137];
        let init =
            WorkspaceMemoryPage::initialize_private_page_request(preserve, 100, backing, &bytes)
                .unwrap();
        let ack = WorkspaceMemoryPage::acknowledge_private_page_request(
            preserve,
            100,
            backing,
            init.message_digest(),
        )
        .unwrap();
        if phase == PrivateInitPhase::Intent {
            // A Host-only fail-stop injection at the original infallible data-plane boundary
            // exposes the retained intent. This does not claim HS can resume a production panic.
            data.stop_before_write = true;
            let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                private_init_exchange(&mut journal, &mut ledger, &mut data, init, &mut bytes)
            }));
            assert!(stopped.is_err());
            data.stop_before_write = false;
        } else if phase != PrivateInitPhase::Idle {
            assert_eq!(
                private_init_exchange(&mut journal, &mut ledger, &mut data, init, &mut bytes)
                    .status(),
                WorkspaceMemoryStatus::Success
            );
            if phase == PrivateInitPhase::Acknowledged {
                assert_eq!(
                    private_init_exchange(&mut journal, &mut ledger, &mut data, ack, &mut [])
                        .status(),
                    WorkspaceMemoryStatus::Success
                );
            }
        }
        assert_eq!(
            journal.ops[journal.find_op(preserve).unwrap()]
                .unwrap()
                .private_init_phase,
            phase
        );
        journal.release(&mut ledger, preserve, &mut data).unwrap();
        let writes = data.writes;
        for _ in 0..2 {
            assert_ne!(
                private_init_exchange(&mut journal, &mut ledger, &mut data, init, &mut bytes)
                    .status(),
                WorkspaceMemoryStatus::Success
            );
            assert_ne!(
                private_init_exchange(&mut journal, &mut ledger, &mut data, ack, &mut []).status(),
                WorkspaceMemoryStatus::Success
            );
        }
        journal.acknowledge(&ledger, preserve).unwrap();
        assert_ne!(
            private_init_exchange(&mut journal, &mut ledger, &mut data, init, &mut bytes).status(),
            WorkspaceMemoryStatus::Success
        );
        assert_ne!(
            private_init_exchange(&mut journal, &mut ledger, &mut data, ack, &mut []).status(),
            WorkspaceMemoryStatus::Success
        );
        journal.release(&mut ledger, parent, &mut data).unwrap();
        journal.acknowledge(&ledger, parent).unwrap();
        assert!(journal.ops.iter().all(Option::is_none));
        assert_eq!(data.writes, writes);
        assert_eq!(journal.usage(), WorkspaceMemoryUsage::default());
        assert_eq!(ledger.stats().free, 8);
    }
}

#[test]
fn private_initialization_requires_committed_preserve_before_any_data_plane_call() {
    use shared::workspace_memory_gateway::{
        WorkspaceMemoryPage, WorkspaceMemoryStatus, WorkspaceResidentPage,
        WORKSPACE_MEMORY_RESIDENT_BASE,
    };
    let (mut journal, mut ledger) = journal();
    let parent = request(
        1,
        workspace(3, 1),
        MemoryObjectIdentity {
            slot: 1,
            generation: 1,
        },
        MappingIdentity { id: 1, epoch: 1 },
        100,
        1,
        MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    );
    journal.prepare(&mut ledger, parent).unwrap();
    journal.commit(&ledger, parent).unwrap();
    let preserve = MemoryOperationRequest {
        operation_id: 2,
        method: MemoryMethod::PreserveCommit,
        ..parent
    };
    journal.prepare(&mut ledger, preserve).unwrap();
    let extent = journal.extents[0].as_ref().unwrap();
    let backing = WorkspaceResidentPage {
        guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE + 100 * PAGE_BYTES,
        lease_epoch: extent.lease.epoch(),
    };
    let mut bytes = [0x6a; 137];
    let init = WorkspaceMemoryPage::initialize_private_page_request(preserve, 100, backing, &bytes)
        .unwrap();
    let mut wire = init.encode().unwrap();
    let usage = journal.usage();
    let op = journal.find_op(preserve).unwrap();
    let before = journal.ops[op];
    // The original fixture panics if any physical preflight or copy is reached.
    journal
        .exchange_page_with_scratch(&mut ledger, &mut wire, &mut bytes, &mut NoMaterialization)
        .unwrap();
    assert_eq!(
        WorkspaceMemoryPage::parse_digest_verified(&wire)
            .unwrap()
            .status(),
        WorkspaceMemoryStatus::WrongState
    );
    assert_eq!(journal.ops[op], before);
    assert_eq!(journal.usage(), usage);
}
