//! H2 user-byte corruption cannot supply allocation identity or link addresses.
mod support;
use mem::{Error, Heap, Owner, Page, PAGE};
use std::ptr::NonNull;
use support::{with_heap, OWNER, REMOTE};

#[test]
fn foreign_and_uncarved_addresses_are_rejected_without_reading_them() {
    with_heap(2, |heap, base| {
        let live = heap.alloc(64).unwrap();
        let stats = heap.stats();
        for address in [
            1,
            usize::MAX,
            base as usize + 1,
            base as usize + PAGE - 16,
            base as usize + PAGE,
            base as usize + 2 * PAGE,
        ] {
            assert!(unsafe { heap.dealloc(NonNull::new(address as *mut u8).unwrap()) }.is_err());
            assert_eq!(heap.stats(), stats);
        }
        unsafe { heap.dealloc(live) }.unwrap();
    });
}

#[test]
fn plausible_old_headers_inside_payload_cannot_free_an_interior_pointer() {
    with_heap(1, |heap, _| {
        let live = heap.alloc(128).unwrap();
        unsafe {
            live.as_ptr().write_bytes(0xa5, 128);
            live.as_ptr().add(16).cast::<u32>().write(32);
            live.as_ptr().add(20).write(1);
            live.as_ptr().add(21).write(0xa5);
        }
        let before = unsafe { std::slice::from_raw_parts(live.as_ptr(), 128).to_vec() };
        let stats = heap.stats();
        for offset in [1, 16, 32, 64, 127] {
            let interior = unsafe { NonNull::new_unchecked(live.as_ptr().add(offset)) };
            assert_eq!(
                unsafe { heap.dealloc(interior) },
                Err(Error::InvalidPointer)
            );
        }
        assert_eq!(heap.stats(), stats);
        assert_eq!(
            unsafe { std::slice::from_raw_parts(live.as_ptr(), 128) },
            before
        );
        unsafe { heap.dealloc(live) }.unwrap();
    });
}

#[test]
fn foreign_heap_does_not_modify_another_heaps_first_block() {
    with_heap(1, |first, _| {
        with_heap(1, |second, _| {
            let pointer = second.alloc(32).unwrap();
            unsafe { pointer.as_ptr().write_bytes(0x37, 32) };
            let first_stats = first.stats();
            let second_stats = second.stats();
            assert!(unsafe { first.dealloc(pointer) }.is_err());
            assert_eq!(first.stats(), first_stats);
            assert_eq!(second.stats(), second_stats);
            assert!(unsafe { std::slice::from_raw_parts(pointer.as_ptr(), 32) }
                .iter()
                .all(|&b| b == 0x37));
            unsafe { second.dealloc(pointer) }.unwrap();
        })
    });
}

#[test]
fn damaged_allocation_link_never_becomes_a_pointer() {
    with_heap(1, |heap, base| {
        let first = heap.alloc(16).unwrap();
        // The next initialized free slot contains an encoded index, not a pointer.
        let link = unsafe { base.add(16).cast::<u64>() };
        let saved = unsafe { link.read() };
        let stats = heap.stats();
        for poison in [0, 1, u64::MAX, base as u64] {
            unsafe { link.write(poison) };
            assert_eq!(heap.alloc(16), Err(Error::Corrupt));
            assert_eq!(heap.stats(), stats);
        }
        unsafe { link.write(saved) };
        let second = heap.alloc(16).unwrap();
        assert_ne!(first, second);
        unsafe { heap.dealloc(first) }.unwrap();
        unsafe { heap.dealloc(second) }.unwrap();
    });
}

#[test]
fn damaged_remote_link_keeps_the_pending_block_charged() {
    with_heap(1, |heap, _| {
        let live = heap.alloc(32).unwrap();
        unsafe { heap.dealloc_from(live, REMOTE) }.unwrap();
        let saved = unsafe { live.as_ptr().cast::<u64>().read() };
        let stats = heap.stats();
        unsafe { live.as_ptr().cast::<u64>().write(u64::MAX) };
        assert_eq!(heap.collect_remote(0), Err(Error::Corrupt));
        assert_eq!(heap.stats(), stats);
        assert!(unsafe { heap.dealloc(live) }.is_err());
        unsafe { live.as_ptr().cast::<u64>().write(saved) };
        assert_eq!(heap.collect_remote(0), Ok(1));
        assert_eq!(heap.stats().live_blocks, 0);
    });
}

#[test]
fn copying_encoded_links_between_slots_is_rejected() {
    with_heap(1, |heap, base| {
        let keep = heap.alloc(16).unwrap();
        let second = unsafe { base.add(16).cast::<u64>() };
        let third = unsafe { base.add(32).cast::<u64>() };
        let saved = unsafe { second.read() };
        unsafe { second.write(third.read()) };
        assert_eq!(heap.alloc(16), Err(Error::Corrupt));
        unsafe { second.write(saved) };
        let next = heap.alloc(16).unwrap();
        unsafe { heap.dealloc(keep) }.unwrap();
        unsafe { heap.dealloc(next) }.unwrap();
    });
}

#[test]
fn constructor_rejects_incomplete_or_unaligned_arena_and_bad_owner() {
    let mut arena = vec![0u8; 2 * PAGE];
    let offset = (PAGE - arena.as_ptr() as usize % PAGE) % PAGE;
    let base = unsafe { arena.as_mut_ptr().add(offset) };
    let mut pages = [Page::EMPTY];
    for (start, len, owner, seed, expected) in [
        (unsafe { base.add(1) }, PAGE, OWNER, 1, Error::InvalidArena),
        (base, PAGE - 1, OWNER, 1, Error::InvalidArena),
        (base, 0, OWNER, 1, Error::InvalidArena),
        (
            base,
            PAGE,
            Owner { epoch: 0, ..OWNER },
            1,
            Error::InvalidOwner,
        ),
        (base, PAGE, OWNER, 0, Error::InvalidOwner),
    ] {
        assert!(
            matches!(unsafe { Heap::new(start, len, &mut pages, owner, seed) }, Err(e) if e == expected)
        );
    }
}
