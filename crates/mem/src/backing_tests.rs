extern crate std;

use super::*;
use std::vec::Vec;

#[test]
fn empty_maintenance_selects_only_committed_local_empty_runs() {
    with_reserved(5, |heap| {
        let commit = heap.prepare_commit(0, 4).unwrap();
        unsafe { heap.finish_backing_change(commit) }.unwrap();
        let live = heap.alloc(PAGE).unwrap();
        let remote = heap.alloc(32).unwrap();
        unsafe {
            heap.dealloc_from(
                remote,
                Owner {
                    thread: 8,
                    epoch: 12,
                },
            )
        }
        .unwrap();
        let change = heap.prepare_empty_decommit(MAX_PAGES).unwrap().unwrap();
        assert_eq!(change.range(), (2, 2));
        assert_eq!(
            heap.prepare_empty_decommit(MAX_PAGES),
            Err(Error::BackingPending)
        );
        unsafe { heap.finish_backing_change(change) }.unwrap();
        assert_eq!(heap.prepare_empty_decommit(MAX_PAGES), Ok(None));
        assert_eq!(heap.committed_bytes(), 2 * PAGE);
        assert_eq!(heap.collect_remote(1), Ok(1));
        let change = heap.prepare_empty_decommit(MAX_PAGES).unwrap().unwrap();
        assert_eq!(change.range(), (1, 1));
        unsafe { heap.finish_backing_change(change) }.unwrap();
        unsafe { heap.dealloc(live) }.unwrap();
        let change = heap.prepare_empty_decommit(MAX_PAGES).unwrap().unwrap();
        assert_eq!(change.range(), (0, 1));
        unsafe { heap.finish_backing_change(change) }.unwrap();
        assert!(heap.can_release());
    });
}

#[test]
fn bounded_empty_maintenance_preserves_live_and_quarantined_pages_atomically() {
    with_reserved(4, |heap| {
        let commit = heap.prepare_commit(0, 4).unwrap();
        unsafe { heap.finish_backing_change(commit) }.unwrap();
        let live = heap.alloc(PAGE).unwrap();
        let remote = heap.alloc(32).unwrap();
        unsafe {
            heap.dealloc_from(
                remote,
                Owner {
                    thread: 8,
                    epoch: 12,
                },
            )
        }
        .unwrap();

        let free = heap.free_pages;
        let committed = heap.committed_pages;
        assert_eq!(heap.prepare_empty_decommit(0), Err(Error::InvalidRange));
        assert_eq!(
            heap.prepare_empty_decommit(MAX_PAGES + 1),
            Err(Error::InvalidRange)
        );
        assert_eq!(heap.committed_bytes(), 4 * PAGE);
        assert_eq!(heap.free_pages, free);
        assert_eq!(heap.committed_pages, committed);
        assert!(heap.pending_change().is_none());

        let change = heap.prepare_empty_decommit(1).unwrap().unwrap();
        assert_eq!(change.range(), (2, 1));
        assert_eq!(heap.prepare_empty_decommit(1), Err(Error::BackingPending));
        assert_eq!(heap.collect_remote(2), Err(Error::BackingPending));
        assert_eq!(heap.committed_bytes(), 4 * PAGE);
        unsafe { heap.abort_backing_change(change) }.unwrap();

        assert_eq!(heap.collect_remote(1), Ok(1));
        let change = heap.prepare_empty_decommit(1).unwrap().unwrap();
        assert_eq!(change.range(), (1, 1));
        unsafe { heap.finish_backing_change(change) }.unwrap();
        assert_eq!(heap.committed_bytes(), 3 * PAGE);
        assert_eq!(heap.prepare_decommit(0, 1), Err(Error::NotEmpty));
        unsafe { heap.dealloc(live) }.unwrap();
    });
}

fn with_reserved(count: usize, run: impl FnOnce(&mut Heap<'_>)) {
    let mut storage = std::vec![0u8; (count + 1) * PAGE];
    let offset = (PAGE - storage.as_ptr() as usize % PAGE) % PAGE;
    let base = unsafe { storage.as_mut_ptr().add(offset) };
    let mut control: Vec<_> = (0..count).map(|_| Page::EMPTY).collect();
    let owner = Owner {
        thread: 7,
        epoch: 11,
    };
    let mut heap =
        unsafe { Heap::new_reserved(base, count * PAGE, &mut control, owner, 0x7711) }.unwrap();
    run(&mut heap);
}

#[test]
fn reserved_pages_are_inert_until_exact_commit_finishes() {
    with_reserved(2, |heap| {
        assert_eq!(heap.committed_bytes(), 0);
        assert_eq!(heap.alloc(16), Err(Error::Exhausted));
        let change = heap.prepare_commit(0, 1).unwrap();
        assert_eq!(heap.alloc(16), Err(Error::Exhausted));
        unsafe { heap.finish_backing_change(change) }.unwrap();
        assert_eq!(heap.committed_bytes(), PAGE);
        assert!(heap.alloc(16).is_ok());
    });
}

#[test]
fn pending_decommit_quarantines_only_its_range_and_abort_restores_it() {
    with_reserved(2, |heap| {
        let first = heap.prepare_commit(0, 2).unwrap();
        unsafe { heap.finish_backing_change(first) }.unwrap();
        let live = heap.alloc(16).unwrap();
        let page0 = heap.prepare_decommit(0, 1);
        assert_eq!(page0, Err(Error::NotEmpty));
        unsafe { heap.dealloc(live) }.unwrap();
        let change = heap.prepare_decommit(0, 1).unwrap();
        assert_eq!(heap.alloc(2 * PAGE), Err(Error::Exhausted));
        assert!(heap.alloc(16).is_ok());
        unsafe { heap.abort_backing_change(change) }.unwrap();
        assert!(heap.alloc(16).is_ok());
    });
}

#[test]
fn wrong_selector_is_atomic_and_decommit_finish_clears_metadata() {
    with_reserved(1, |heap| {
        let commit = heap.prepare_commit(0, 1).unwrap();
        unsafe { heap.finish_backing_change(commit) }.unwrap();
        let p = heap.alloc(32).unwrap();
        let generation = heap.pages[0].generation;
        unsafe { heap.dealloc(p) }.unwrap();
        let change = heap.prepare_decommit(0, 1).unwrap();
        let mut wrong = change;
        wrong = BackingChange {
            epoch: wrong.epoch + 1,
            ..wrong
        };
        assert!(unsafe { heap.finish_backing_change(wrong) }.is_err());
        assert!(heap.pending_change().is_some());
        unsafe { heap.finish_backing_change(change) }.unwrap();
        assert_eq!(heap.committed_bytes(), 0);
        assert!(heap.can_release());
        let recommit = heap.prepare_commit(0, 1).unwrap();
        unsafe { heap.finish_backing_change(recommit) }.unwrap();
        let q = heap.alloc(16).unwrap();
        assert_eq!(heap.pages[0].generation, generation + 1);
        unsafe { heap.dealloc(q) }.unwrap();
    });
}

#[test]
fn large_preparation_commits_only_the_uncommitted_middle_run() {
    with_reserved(4, |heap| {
        let a = heap.prepare_commit(0, 1).unwrap();
        unsafe { heap.finish_backing_change(a) }.unwrap();
        let b = heap.prepare_commit(2, 1).unwrap();
        unsafe { heap.finish_backing_change(b) }.unwrap();
        let change = heap.prepare_allocation_commit(3 * PAGE).unwrap();
        assert_eq!(change.range(), (1, 1));
        unsafe { heap.finish_backing_change(change) }.unwrap();
        assert_eq!(heap.committed_bytes(), 3 * PAGE);
    });
}

#[test]
fn full_mask_and_repeated_transitions_remain_bounded() {
    with_reserved(MAX_PAGES, |heap| {
        let all = heap.prepare_commit(0, MAX_PAGES).unwrap();
        unsafe { heap.finish_backing_change(all) }.unwrap();
        assert_eq!(heap.committed_bytes(), MAX_PAGES * PAGE);
        let all = heap.prepare_decommit(0, MAX_PAGES).unwrap();
        unsafe { heap.finish_backing_change(all) }.unwrap();
        assert!(heap.can_release());
        assert_eq!(heap.prepare_commit(MAX_PAGES, 1), Err(Error::InvalidRange));
    });
}

#[test]
fn remote_publication_blocks_decommit_until_bounded_collection_drains_it() {
    with_reserved(1, |heap| {
        let change = heap.prepare_commit(0, 1).unwrap();
        unsafe { heap.finish_backing_change(change) }.unwrap();
        let pointer = heap.alloc(32).unwrap();
        let remote = Owner {
            thread: 8,
            epoch: 12,
        };
        unsafe { heap.dealloc_from(pointer, remote) }.unwrap();
        assert_eq!(heap.prepare_decommit(0, 1), Err(Error::NotEmpty));
        assert_eq!(heap.collect_remote(0), Ok(1));
        let change = heap.prepare_decommit(0, 1).unwrap();
        unsafe { heap.finish_backing_change(change) }.unwrap();
    });
}

#[test]
fn reserved_unmapped_sentinel_is_never_dereferenced_by_pending_or_failed_paths() {
    let mut pages = [Page::EMPTY];
    // Deliberately inaccessible. Constructor/prepare/quarantine/abort must only touch control.
    let mut heap = unsafe {
        Heap::new_reserved(
            PAGE as *mut u8,
            PAGE,
            &mut pages,
            Owner {
                thread: 1,
                epoch: 1,
            },
            8,
        )
    }
    .unwrap();
    assert_eq!(heap.alloc(32), Err(Error::Exhausted));
    let change = heap.prepare_commit(0, 1).unwrap();
    assert_eq!(heap.alloc(PAGE), Err(Error::Exhausted));
    assert_eq!(heap.collect_remote(0), Err(Error::BackingPending));
    assert_eq!(
        unsafe { heap.dealloc(NonNull::new(PAGE as *mut u8).unwrap()) },
        Err(Error::BackingPending)
    );
    unsafe { heap.abort_backing_change(change) }.unwrap();
    assert!(heap.can_release());
}

#[test]
fn later_page_failure_and_epoch_exhaustion_leave_all_queues_and_pending_unchanged() {
    with_reserved(2, |heap| {
        let change = heap.prepare_commit(0, 2).unwrap();
        unsafe { heap.finish_backing_change(change) }.unwrap();
        let first = heap.alloc(PAGE).unwrap();
        let second = heap.alloc(PAGE).unwrap();
        unsafe { heap.dealloc(first) }.unwrap();
        let free = heap.free_pages;
        assert_eq!(heap.prepare_decommit(0, 2), Err(Error::NotEmpty));
        assert_eq!(heap.free_pages, free);
        assert!(heap.pending_change().is_none());
        unsafe { heap.dealloc(second) }.unwrap();
        heap.backing_epoch = u64::MAX;
        let free = heap.free_pages;
        assert_eq!(heap.prepare_decommit(0, 2), Err(Error::GenerationExhausted));
        assert_eq!(heap.free_pages, free);
        assert!(heap.pending_change().is_none());
        assert_eq!(
            heap.prepare_decommit(usize::MAX, 2),
            Err(Error::InvalidRange)
        );
    });
}

#[test]
fn decommit_does_not_read_poisoned_payload_and_recommit_does_not_reuse_old_links() {
    with_reserved(1, |heap| {
        let c = heap.prepare_commit(0, 1).unwrap();
        unsafe { heap.finish_backing_change(c) }.unwrap();
        let p = heap.alloc(32).unwrap();
        unsafe { heap.dealloc(p) }.unwrap();
        let generation = heap.pages[0].generation;
        let change = heap.prepare_decommit(0, 1).unwrap();
        unsafe { heap.base.as_ptr().write_bytes(0xff, PAGE) };
        assert_eq!(heap.collect_remote(0), Err(Error::BackingPending));
        unsafe { heap.finish_backing_change(change) }.unwrap();
        for _ in 0..130 {
            let c = heap.prepare_commit(0, 1).unwrap();
            unsafe { heap.finish_backing_change(c) }.unwrap();
            let p = heap.alloc(32).unwrap();
            unsafe { heap.dealloc(p) }.unwrap();
            let d = heap.prepare_decommit(0, 1).unwrap();
            unsafe { heap.finish_backing_change(d) }.unwrap();
            assert!(heap.can_release());
        }
        assert_eq!(heap.pages[0].generation, generation + 130);
    });
}

#[test]
fn fresh_incarnation_reinitializes_old_control_and_rejects_old_selector() {
    let mut bytes = std::vec![0u8; 2 * PAGE];
    let offset = (PAGE - bytes.as_ptr() as usize % PAGE) % PAGE;
    let base = unsafe { bytes.as_mut_ptr().add(offset) };
    let mut control = [Page::EMPTY];
    let owner = Owner {
        thread: 9,
        epoch: 1,
    };
    let old = {
        let mut heap = unsafe { Heap::new(base, PAGE, &mut control, owner, 19) }.unwrap();
        let p = heap.alloc(32).unwrap();
        unsafe { heap.dealloc(p) }.unwrap();
        heap.prepare_decommit(0, 1).unwrap()
    };
    // External teardown already discarded the old backing. A new incarnation uses a fresh seed.
    let mut heap = unsafe { Heap::new_reserved(base, PAGE, &mut control, owner, 20) }.unwrap();
    assert!(heap.can_release());
    let new = heap.prepare_commit(0, 1).unwrap();
    assert_eq!(
        unsafe { heap.abort_backing_change(old) },
        Err(Error::InvalidRange)
    );
    assert_eq!(heap.pending_change(), Some(new));
    let wrong = BackingChange {
        seed: old.seed,
        ..new
    };
    assert_eq!(
        unsafe { heap.finish_backing_change(wrong) },
        Err(Error::InvalidRange)
    );
    unsafe { heap.finish_backing_change(new) }.unwrap();
    assert!(heap.alloc(32).is_ok());
}
