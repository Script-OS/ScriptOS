//! MEM-1 host tests: size-class reuse, large path, OOM, double-free.

use mem::{Heap, MAX_CLASS, PAGE, SIZE_CLASSES};
use std::ptr::NonNull;

fn with_heap(size: usize, f: impl FnOnce(&mut Heap)) {
    let mut buf = vec![0u8; size + ALIGN_PAD];
    let raw = buf.as_mut_ptr() as usize;
    let aligned = (raw + 7) & !7;
    let off = aligned - raw;
    let mut heap = unsafe { Heap::new(buf.as_mut_ptr().add(off), size) };
    f(&mut heap);
}

const ALIGN_PAD: usize = 16;

#[test]
fn size_zero_is_none() {
    with_heap(4096, |h| {
        assert!(h.alloc(0).is_none());
    });
}

#[test]
fn small_alloc_is_eight_aligned_and_writable() {
    with_heap(4096, |h| {
        let p = h.alloc(8).expect("8-byte alloc");
        assert_eq!(p.as_ptr() as usize % 16, 0);
        unsafe { p.as_ptr().write(0x42) };
        assert_eq!(unsafe { p.as_ptr().read() }, 0x42);
        unsafe { h.dealloc(p) };
    });
}

#[test]
fn class_free_reuses_same_pointer() {
    with_heap(4096, |h| {
        let a = h.alloc(24).unwrap();
        let first = a.as_ptr();
        unsafe { h.dealloc(a) };
        let b = h.alloc(24).unwrap();
        assert_eq!(b.as_ptr(), first, "per-class free list must reuse");
        unsafe { h.dealloc(b) };
    });
}

#[test]
fn two_live_allocs_are_distinct() {
    with_heap(4096, |h| {
        let a = h.alloc(16).unwrap();
        let b = h.alloc(16).unwrap();
        assert_ne!(a.as_ptr(), b.as_ptr());
        unsafe {
            h.dealloc(a);
            h.dealloc(b);
        }
    });
}

#[test]
fn classes_do_not_cross_reuse() {
    with_heap(4096, |h| {
        // Keep one 16-byte live so the page is not recycled; the freed
        // 16-byte slot must not be handed to a 64-byte request.
        let keep = h.alloc(16).unwrap();
        let small = h.alloc(16).unwrap();
        let small_p = small.as_ptr();
        unsafe { h.dealloc(small) };
        let big = h.alloc(64).unwrap();
        assert_ne!(
            big.as_ptr(),
            small_p,
            "a 64-byte request must not pop the 16-byte free list"
        );
        unsafe {
            h.dealloc(big);
            h.dealloc(keep);
        }
    });
}

#[test]
fn every_published_class_roundtrips() {
    with_heap(16 * 1024, |h| {
        for &c in &SIZE_CLASSES {
            let p = h.alloc(c as usize).expect("class alloc");
            unsafe {
                p.as_ptr().write_bytes(0x5C, c as usize);
                h.dealloc(p);
            }
        }
    });
}

#[test]
fn large_alloc_and_reuse() {
    with_heap(16 * 1024, |h| {
        let n = MAX_CLASS + 64;
        let a = h.alloc(n).expect("large alloc");
        assert_eq!(a.as_ptr() as usize % 16, 0);
        let first = a.as_ptr();
        unsafe { h.dealloc(a) };
        let b = h.alloc(n).expect("large reuse");
        assert_eq!(b.as_ptr(), first);
        unsafe { h.dealloc(b) };
    });
}

#[test]
fn oom_when_arena_exhausted() {
    with_heap(48, |h| {
        let first = h.alloc(16);
        assert!(first.is_some());
        // 48-byte arena: first class-16 takes 16+16=32; class-32 needs 48.
        assert!(h.alloc(32).is_none());
        assert!(h.remaining() < 40);
    });
}

#[test]
fn double_free_is_noop() {
    with_heap(4096, |h| {
        let p = h.alloc(32).unwrap();
        unsafe {
            h.dealloc(p);
            h.dealloc(p);
        }
        // Still able to allocate afterwards (list not corrupted).
        let q = h.alloc(32).unwrap();
        unsafe { h.dealloc(q) };
    });
}

#[test]
fn split_mode_class_low_large_high() {
    with_heap(2 * PAGE, |h| {
        let c = h.alloc(16).expect("class");
        let n = MAX_CLASS + 64;
        let l = h.alloc(n).expect("large from high end");
        assert!((c.as_ptr() as usize) < (l.as_ptr() as usize));
        unsafe {
            h.dealloc(c);
            h.dealloc(l);
        }
    });
}

#[test]
fn empty_page_is_recycled_for_other_class() {
    // Fill a 64KiB page with class-16, free all, then a 1024-byte request
    // must succeed (page returned; not stuck as 16-byte free slots).
    with_heap(PAGE, |h| {
        let mut live = Vec::new();
        while let Some(p) = h.alloc(16) {
            live.push(p);
        }
        assert!(live.len() > 10, "page should hold many class-16 blocks");
        assert!(h.alloc(1024).is_none(), "page full of class-16");
        for p in live {
            unsafe { h.dealloc(p) };
        }
        let p = h.alloc(1024).expect("empty page recycled for class-1024");
        unsafe { h.dealloc(p) };
    });
}

#[test]
fn large_adjacent_free_coalesces_into_bigger_block() {
    // Two sequential large allocs sit next to each other. Free both, then
    // ask for more than either payload — only a merged block can serve it.
    let n = MAX_CLASS + 64;
    with_heap(8 * 1024, |h| {
        let a = h.alloc(n).expect("large a");
        let b = h.alloc(n).expect("large b");
        unsafe {
            h.dealloc(a);
            h.dealloc(b);
        }
        let need = n + 16 + 64;
        let c = h.alloc(need).expect("coalesced large must fit");
        assert_eq!(c.as_ptr() as usize % 16, 0);
        unsafe { h.dealloc(c) };
    });
}

#[test]
fn foreign_pointer_is_noop() {
    with_heap(4096, |h| {
        let mut stack = 0u64;
        unsafe { h.dealloc(NonNull::new_unchecked(&mut stack as *mut u64 as *mut u8)) };
        assert!(h.alloc(16).is_some());
    });
}
