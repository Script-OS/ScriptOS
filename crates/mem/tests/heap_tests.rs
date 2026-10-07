//! H2 public API regression tests for page-local ownership and recycling.

#[path = "support/mod.rs"]
mod support;

use mem::{Error, Owner, PAGE, SIZE_CLASSES};
use std::alloc::Layout;
use std::collections::HashSet;
use std::ptr::NonNull;
use support::{with_heap, OWNER, REMOTE};

fn page_of(ptr: NonNull<u8>, base: *mut u8) -> usize {
    (ptr.as_ptr() as usize - base as usize) / PAGE
}

#[test]
fn every_published_class_has_its_own_safe_page() {
    with_heap(SIZE_CLASSES.len(), |heap, base| {
        let mut blocks = Vec::new();
        let mut pages = HashSet::new();
        for &size in &SIZE_CLASSES {
            let p = heap.alloc(size as usize).expect("class allocation");
            assert!(pages.insert(page_of(p, base)));
            unsafe { std::ptr::write_bytes(p.as_ptr(), size as u8, size as usize) };
            blocks.push((p, size as usize));
        }
        for (p, size) in blocks {
            let bytes = unsafe { std::slice::from_raw_parts(p.as_ptr(), size) };
            assert!(bytes.iter().all(|&v| v == size as u8));
            assert_eq!(unsafe { heap.dealloc(p) }, Ok(()));
        }
    });
}

#[test]
fn layout_alignment_selects_an_aligned_class_and_reuses_multiple_slots() {
    with_heap(2, |heap, base| {
        let class48 = Layout::from_size_align(48, 16).unwrap();
        let first = heap
            .alloc_layout(class48)
            .expect("48-byte class allocation");
        assert_eq!(heap.stats().allocated_bytes, 48);
        assert_eq!(unsafe { heap.dealloc(first) }, Ok(()));

        let aligned = Layout::from_size_align(48, 32).unwrap();
        let first = heap
            .alloc_layout(aligned)
            .expect("aligned class allocation");
        let second = heap.alloc_layout(aligned).expect("second aligned slot");
        assert_eq!((first.as_ptr() as usize) % 32, 0);
        assert_eq!((second.as_ptr() as usize) % 32, 0);
        assert_ne!(first, second);
        assert_eq!(heap.stats().requested_bytes, 96);
        assert_eq!(heap.stats().allocated_bytes, 128);
        assert_eq!((first.as_ptr() as usize - base as usize) % PAGE, 0);

        assert_eq!(unsafe { heap.dealloc(first) }, Ok(()));
        assert_eq!(unsafe { heap.dealloc(second) }, Ok(()));
        let reused = heap.alloc_layout(aligned).expect("aligned page reuse");
        assert_eq!(reused, first);
        assert_eq!(unsafe { heap.dealloc(reused) }, Ok(()));
    });
}

#[test]
fn layout_rejects_invalid_size_or_alignment_without_accounting_changes() {
    with_heap(2, |heap, _| {
        let before = heap.stats();
        assert_eq!(
            heap.alloc_layout(Layout::from_size_align(0, 1).unwrap()),
            Err(Error::InvalidSize)
        );
        assert_eq!(
            heap.alloc_layout(Layout::from_size_align(16, PAGE * 2).unwrap()),
            Err(Error::InvalidSize)
        );
        assert_eq!(heap.stats(), before);
    });
}

#[test]
fn page_alignment_uses_exact_page_capacity_and_frees_for_large_range() {
    with_heap(2, |heap, base| {
        let layout = Layout::from_size_align(16, PAGE).unwrap();
        let first = heap.alloc_layout(layout).expect("page-aligned allocation");
        let second = heap
            .alloc_layout(layout)
            .expect("second page-aligned allocation");
        assert_eq!((first.as_ptr() as usize - base as usize) % PAGE, 0);
        assert_eq!((second.as_ptr() as usize - base as usize) % PAGE, 0);
        assert_ne!(first, second);
        assert_eq!(heap.stats().requested_bytes, 32);
        assert_eq!(heap.stats().allocated_bytes, 2 * PAGE);
        let before = heap.stats();
        assert_eq!(heap.alloc_layout(layout), Err(Error::Exhausted));
        assert_eq!(heap.stats(), before);
        assert_eq!(unsafe { heap.dealloc(first) }, Ok(()));
        assert_eq!(unsafe { heap.dealloc(second) }, Ok(()));
        let large = heap
            .alloc(PAGE + 1)
            .expect("the two empty pages form a large range");
        assert_eq!(heap.stats().allocated_bytes, 2 * PAGE);
        assert_eq!(unsafe { heap.dealloc(large) }, Ok(()));
        assert_eq!(heap.remaining(), 2 * PAGE);
    });
}

#[test]
fn class16_fills_page_then_moves_without_overlap() {
    with_heap(2, |heap, base| {
        let mut blocks = Vec::with_capacity(PAGE / 16 + 1);
        for _ in 0..PAGE / 16 {
            let p = heap.alloc(16).expect("all page slots must allocate");
            unsafe { std::ptr::write_bytes(p.as_ptr(), 0xa5, 16) };
            blocks.push(p);
        }
        let next = heap.alloc(16).expect("the next page must be selected");
        assert_ne!(page_of(next, base), page_of(blocks[0], base));
        assert!(
            unsafe { std::slice::from_raw_parts(blocks[0].as_ptr(), 16) }
                .iter()
                .all(|&v| v == 0xa5)
        );
        assert_eq!(unsafe { heap.dealloc(next) }, Ok(()));
        for p in blocks {
            assert_eq!(unsafe { heap.dealloc(p) }, Ok(()));
        }
    });
}

#[test]
fn empty_page_can_change_class_and_be_reused() {
    with_heap(2, |heap, base| {
        let first = heap.alloc(16).expect("initial class");
        let first_page = page_of(first, base);
        assert_eq!(unsafe { heap.dealloc(first) }, Ok(()));
        let large_class = heap.alloc(1024).expect("recycled page");
        assert_eq!(page_of(large_class, base), first_page);
        let class16_again = heap.alloc(16).expect("different class gets a page");
        assert_ne!(page_of(class16_again, base), first_page);
        assert_eq!(unsafe { heap.dealloc(class16_again) }, Ok(()));
        assert_eq!(unsafe { heap.dealloc(large_class) }, Ok(()));
    });
}

#[test]
fn large_range_requires_exact_aligned_head() {
    with_heap(4, |heap, base| {
        let request = PAGE * 2 + 123;
        let p = heap.alloc(request).expect("large allocation");
        assert_eq!(p.as_ptr() as usize % PAGE, base as usize % PAGE);
        let tail = unsafe { NonNull::new_unchecked(p.as_ptr().add(PAGE)) };
        assert_eq!(unsafe { heap.dealloc(tail) }, Err(Error::InvalidPointer));
        assert_eq!(unsafe { heap.dealloc(p) }, Ok(()));
        let reused = heap.alloc(request).expect("freed range is reusable");
        assert_eq!(reused.as_ptr(), p.as_ptr());
        assert_eq!(unsafe { heap.dealloc(reused) }, Ok(()));
    });
}

#[test]
fn local_deferred_slot_does_not_preempt_allocation_batch() {
    with_heap(1, |heap, _| {
        let keep = heap.alloc(16).expect("live page anchor");
        let first = heap.alloc(16).expect("first slot");
        assert_eq!(unsafe { heap.dealloc(first) }, Ok(()));
        let second = heap.alloc(16).expect("batch has fresh slots");
        assert_ne!(second.as_ptr(), first.as_ptr());
        assert_eq!(unsafe { heap.dealloc(second) }, Ok(()));
        let mut rest = Vec::new();
        for _ in 0..30 {
            rest.push(heap.alloc(16).expect("remaining batch slots"));
        }
        let recycled = heap.alloc(16).expect("deferred local slot");
        assert_eq!(recycled.as_ptr(), first.as_ptr());
        assert_eq!(unsafe { heap.dealloc(recycled) }, Ok(()));
        for p in rest {
            assert_eq!(unsafe { heap.dealloc(p) }, Ok(()));
        }
        assert_eq!(unsafe { heap.dealloc(keep) }, Ok(()));
    });
}

#[test]
fn wrong_epoch_same_thread_is_rejected_without_accounting_change() {
    with_heap(1, |heap, _| {
        let p = heap.alloc(24).expect("allocation");
        let before = heap.stats();
        let wrong = Owner {
            thread: OWNER.thread,
            epoch: OWNER.epoch + 1,
        };
        assert_eq!(
            unsafe { heap.dealloc_from(p, wrong) },
            Err(Error::InvalidOwner)
        );
        assert_eq!(heap.stats(), before);
        assert_eq!(unsafe { heap.dealloc(p) }, Ok(()));
    });
}

#[test]
fn remote_free_stays_charged_until_collection_and_duplicate_is_rejected() {
    with_heap(1, |heap, base| {
        let p = heap.alloc(32).expect("allocation");
        unsafe { std::ptr::write_bytes(p.as_ptr(), 0x5c, 32) };
        let before = heap.stats();
        assert_eq!(unsafe { heap.dealloc_from(p, REMOTE) }, Ok(()));
        assert_eq!(heap.stats(), before);
        assert!(matches!(
            unsafe { heap.dealloc_from(p, REMOTE) },
            Err(Error::InvalidPointer | Error::Corrupt)
        ));
        let n = heap.collect_remote(page_of(p, base)).expect("collect");
        assert_eq!(n, 1);
        assert_eq!(heap.stats().live_blocks, 0);
        assert!(matches!(
            unsafe { heap.dealloc_from(p, REMOTE) },
            Err(Error::InvalidPointer | Error::Corrupt)
        ));
    });
}

#[test]
fn remote_collection_is_bounded_to_32_entries() {
    with_heap(1, |heap, base| {
        let mut blocks = Vec::new();
        for _ in 0..33 {
            blocks.push(heap.alloc(16).expect("small allocation"));
        }
        for p in &blocks {
            assert_eq!(unsafe { heap.dealloc_from(*p, REMOTE) }, Ok(()));
        }
        assert_eq!(heap.stats().live_blocks, 33);
        assert_eq!(heap.collect_remote(page_of(blocks[0], base)), Ok(32));
        assert_eq!(heap.stats().live_blocks, 1);
        assert_eq!(heap.collect_remote(page_of(blocks[0], base)), Ok(1));
        assert_eq!(heap.stats().live_blocks, 0);
    });
}

#[test]
fn oom_preserves_live_payload_and_stats() {
    with_heap(1, |heap, _| {
        let p = heap.alloc(512).expect("live sentinel");
        unsafe { std::ptr::write_bytes(p.as_ptr(), 0xd7, 512) };
        let before = heap.stats();
        assert_eq!(heap.alloc(PAGE), Err(Error::Exhausted));
        assert_eq!(heap.stats(), before);
        assert!(unsafe { std::slice::from_raw_parts(p.as_ptr(), 512) }
            .iter()
            .all(|&v| v == 0xd7));
        assert_eq!(unsafe { heap.dealloc(p) }, Ok(()));
    });
}

#[test]
fn invalid_and_interior_frees_leave_live_block_untouched() {
    with_heap(1, |heap, base| {
        let p = heap.alloc(64).expect("allocation");
        unsafe { std::ptr::write_bytes(p.as_ptr(), 0x91, 64) };
        let outside = unsafe { NonNull::new_unchecked(base.add(PAGE)) };
        let before = heap.stats();
        assert_eq!(unsafe { heap.dealloc(outside) }, Err(Error::InvalidPointer));
        let interior = unsafe { NonNull::new_unchecked(p.as_ptr().add(16)) };
        assert_eq!(
            unsafe { heap.dealloc(interior) },
            Err(Error::InvalidPointer)
        );
        assert_eq!(heap.stats(), before);
        assert!(unsafe { std::slice::from_raw_parts(p.as_ptr(), 64) }
            .iter()
            .all(|&v| v == 0x91));
        assert_eq!(unsafe { heap.dealloc(p) }, Ok(()));
    });
}

#[test]
fn stats_return_to_zero_while_peaks_remain_observable() {
    with_heap(3, |heap, _| {
        let a = heap.alloc(17).expect("small");
        let b = heap.alloc(PAGE + 1).expect("large");
        let peak = heap.stats();
        assert!(peak.requested_bytes >= 18);
        assert!(peak.allocated_bytes >= peak.requested_bytes);
        assert_eq!(unsafe { heap.dealloc(a) }, Ok(()));
        assert_eq!(unsafe { heap.dealloc(b) }, Ok(()));
        let final_stats = heap.stats();
        assert_eq!(final_stats.requested_bytes, 0);
        assert_eq!(final_stats.allocated_bytes, 0);
        assert_eq!(final_stats.live_blocks, 0);
        assert_eq!(final_stats.peak_requested_bytes, peak.peak_requested_bytes);
        assert_eq!(final_stats.peak_allocated_bytes, peak.peak_allocated_bytes);
    });
}

#[test]
fn full_64_page_mask_supports_exact_whole_arena_and_rejects_overflow() {
    with_heap(mem::MAX_PAGES, |heap, _| {
        let full = heap.alloc(mem::MAX_PAGES * PAGE).unwrap();
        assert_eq!(heap.remaining(), 0);
        let before = heap.stats();
        assert_eq!(heap.alloc(usize::MAX), Err(Error::InvalidSize));
        assert_eq!(heap.alloc(16), Err(Error::Exhausted));
        assert_eq!(heap.stats(), before);
        unsafe { heap.dealloc(full) }.unwrap();
        assert_eq!(heap.remaining(), mem::MAX_PAGES * PAGE);
        assert_eq!(heap.stats().live_blocks, 0);
    });
}
