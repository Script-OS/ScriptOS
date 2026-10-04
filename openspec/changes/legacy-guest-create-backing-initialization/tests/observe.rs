#![allow(dead_code)]
#[path = "context_fixture.rs"]
mod context;

mod console {
    pub fn putstr(_: &str) {}
    pub fn putdec(_: usize) {}
    pub fn puthex(_: usize) {}
}

pub fn hs_note() -> bool {
    false
}

mod frames {
    pub const FRAME: usize = 2 * 1024 * 1024;
    pub fn mark_used(_: usize, _: usize) {}
    pub fn mark_free(_: usize, _: usize) {}
}

mod mmu {
    pub unsafe fn build_identity_map(_: usize, _: usize, _: usize, _: usize) {}
    pub unsafe fn build_offset_map(_: usize, _: usize, _: usize, _: usize, _: usize) {}
    pub unsafe fn build_shared_map(_: usize, _: usize, _: usize, _: usize) {}
    pub unsafe fn build_ramdisk_map(_: usize, _: usize, _: usize, _: usize) {}
    pub unsafe fn build_mmio_map(_: usize, _: usize, _: usize, _: usize) {}
    pub unsafe fn build_bclone_map(_: usize, _: usize) {}
    pub unsafe fn build_bramdisk_map(_: usize, _: usize) {}
}

#[cfg(feature = "original-allocator")]
#[path = "alloc.rs"]
mod alloc;

#[cfg(not(feature = "original-allocator"))]
mod alloc {
    use core::sync::atomic::{AtomicUsize, Ordering};
    pub const REGION_ALLOC_BASE: usize = 0;
    #[derive(Debug, PartialEq, Eq)]
    pub enum AllocError {
        OutOfRegion,
        OutOfPageTables,
    }
    static BASE: AtomicUsize = AtomicUsize::new(0);
    static SIZE: AtomicUsize = AtomicUsize::new(0);
    static REGION: AtomicUsize = AtomicUsize::new(0);
    static PT: AtomicUsize = AtomicUsize::new(0);
    pub fn set_base(base: usize) {
        BASE.store(base, Ordering::SeqCst);
    }
    pub fn region_alloc(size: usize) -> Result<(usize, usize), AllocError> {
        let available = SIZE.load(Ordering::SeqCst);
        if size > available || REGION.swap(1, Ordering::SeqCst) != 0 {
            return Err(AllocError::OutOfRegion);
        }
        Ok((BASE.load(Ordering::SeqCst), available))
    }
    pub fn region_free(start: usize, _: usize) -> bool {
        start == BASE.load(Ordering::SeqCst) && REGION.swap(0, Ordering::SeqCst) == 1
    }
    pub fn region_free_total() -> usize {
        if REGION.load(Ordering::SeqCst) == 0 {
            SIZE.load(Ordering::SeqCst)
        } else {
            0
        }
    }
    pub fn pt_alloc() -> Result<(usize, usize), AllocError> {
        if PT.swap(1, Ordering::SeqCst) != 0 {
            Err(AllocError::OutOfPageTables)
        } else {
            Ok((0x10000, 0x14000))
        }
    }
    pub fn pt_free(root: usize) -> bool {
        root == 0x10000 && PT.swap(0, Ordering::SeqCst) == 1
    }
    pub fn test_reset(base: usize, size: usize) {
        set_base(base);
        SIZE.store(size, Ordering::SeqCst);
        REGION.store(0, Ordering::SeqCst);
        PT.store(0, Ordering::SeqCst);
    }
    pub fn test_deny_region(deny: bool) {
        SIZE.store(if deny { 0 } else { 2 * 1024 * 1024 }, Ordering::SeqCst);
    }
}

#[path = "lifecycle.rs"]
mod lifecycle;

struct Arena {
    ptr: core::ptr::NonNull<u8>,
    layout: std::alloc::Layout,
}
impl Arena {
    fn new(size: usize) -> Self {
        let layout = std::alloc::Layout::from_size_align(size, 2 * 1024 * 1024).unwrap();
        let ptr = core::ptr::NonNull::new(unsafe { std::alloc::alloc_zeroed(layout) }).unwrap();
        Self { ptr, layout }
    }
    fn start(&self) -> usize {
        self.ptr.as_ptr() as usize
    }
    fn bytes(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.layout.size()) }
    }
}
impl Drop for Arena {
    fn drop(&mut self) {
        unsafe { std::alloc::dealloc(self.ptr.as_ptr(), self.layout) }
    }
}

fn dead(handle: usize) {
    unsafe {
        lifecycle::ctx_mut(handle).unwrap().state = context::GuestState::Dead;
    }
}

#[cfg(not(feature = "original-allocator"))]
#[test]
fn reuse_clears_complete_actual_region_and_preserves_new_image() {
    let mut arena = Arena::new(2 * 1024 * 1024);
    alloc::test_reset(arena.start(), arena.layout.size());
    let old_image = [0x11u8; 256];
    let new_image = [0x22u8; 19];
    let old = lifecycle::create("old", 2 * 1024 * 1024, old_image.as_ptr(), unsafe {
        old_image.as_ptr().add(old_image.len())
    })
    .unwrap();
    arena.bytes()[512..544].fill(0xa5);
    dead(old);
    lifecycle::destroy(old).unwrap();

    let new = lifecycle::create("new", 2 * 1024 * 1024, new_image.as_ptr(), unsafe {
        new_image.as_ptr().add(new_image.len())
    })
    .unwrap();
    let ctx = lifecycle::ctx(new).unwrap();
    assert_eq!(ctx.region_start, arena.start());
    assert_eq!(ctx.region_size, arena.layout.size());
    assert_eq!(ctx.state, context::GuestState::Ready);
    assert_eq!(ctx.image_len, new_image.len());
    assert_eq!(&arena.bytes()[..new_image.len()], &new_image);
    assert!(
        arena.bytes()[new_image.len()..]
            .iter()
            .all(|byte| *byte == 0),
        "all bytes after the new image, including the old image tail and marker, must be zero"
    );
    println!("PASS reuse clears full actual region; image bytes preserved");
    dead(new);
    lifecycle::destroy(new).unwrap();
}

#[cfg(not(feature = "original-allocator"))]
#[test]
fn identity_fixture_clears_complete_region_before_image_copy() {
    let mut arena = Arena::new(2 * 1024 * 1024);
    arena.bytes().fill(0x5a);
    alloc::test_reset(arena.start(), arena.layout.size());
    let image = [0x33u8; 32];
    let handle = lifecycle::create_fixture(
        "fixture",
        arena.start(),
        arena.layout.size(),
        image.as_ptr(),
        unsafe { image.as_ptr().add(image.len()) },
    )
    .unwrap();
    assert_eq!(&arena.bytes()[..image.len()], &image);
    assert!(
        arena.bytes()[image.len()..].iter().all(|byte| *byte == 0),
        "identity fixture must clear the complete backing after copying the image"
    );
    println!("PASS identity fixture clears complete backing; image bytes preserved");
    dead(handle);
    lifecycle::destroy(handle).unwrap();
}

#[cfg(not(feature = "original-allocator"))]
#[test]
fn running_guest_destroy_refuses_without_releasing_backing_or_page_tables() {
    let arena = Arena::new(2 * 1024 * 1024);
    alloc::test_reset(arena.start(), arena.layout.size());
    let image = [0x44u8; 8];
    let handle = lifecycle::create("running", 2 * 1024 * 1024, image.as_ptr(), unsafe {
        image.as_ptr().add(image.len())
    })
    .unwrap();
    unsafe {
        lifecycle::ctx_mut(handle).unwrap().state = context::GuestState::Running { hart: 0 };
    }
    assert_eq!(lifecycle::destroy(handle), Err(lifecycle::BadHandle));
    assert_eq!(alloc::region_free_total(), 0);
    assert_eq!(alloc::pt_alloc(), Err(alloc::AllocError::OutOfPageTables));
    assert_eq!(lifecycle::ctx(handle).unwrap().region_start, arena.start());
    println!("PASS Running destroy refusal retains guest, region, and page tables");
    dead(handle);
    lifecycle::destroy(handle).unwrap();
}

#[cfg(feature = "original-allocator")]
fn allocator_arena() -> Arena {
    const FIRST: usize = 16 * 1024 * 1024;
    const SECOND: usize = 30 * 1024 * 1024;
    let arena = Arena::new(FIRST + SECOND);
    alloc::init();
    alloc::test_override_regions(arena.start(), FIRST, arena.start() + FIRST, SECOND);
    arena
}

#[cfg(feature = "original-allocator")]
fn empty_create(size: usize) -> Result<usize, lifecycle::CreateError> {
    let source = [0x66u8; 1];
    lifecycle::create("empty", size, source.as_ptr(), source.as_ptr())
}

#[cfg(feature = "original-allocator")]
fn available_pt_groups() -> usize {
    let mut roots = Vec::new();
    while let Ok((root, _)) = alloc::pt_alloc() {
        roots.push(root);
    }
    let count = roots.len();
    for root in roots {
        assert!(alloc::pt_free(root));
    }
    count
}

#[cfg(feature = "original-allocator")]
#[test]
fn exhausted_page_tables_roll_back_the_allocated_region() {
    let _arena = allocator_arena();
    let before = alloc::region_free_total();
    let mut roots = Vec::new();
    for _ in 0..alloc::PT_POOL_GROUPS {
        roots.push(alloc::pt_alloc().unwrap().0);
    }
    assert_eq!(
        empty_create(frames::FRAME),
        Err(lifecycle::CreateError::NoPageTable)
    );
    assert_eq!(alloc::region_free_total(), before);
    assert!(lifecycle::ctx(0).is_none());
    for root in roots {
        assert!(alloc::pt_free(root));
    }
    assert_eq!(available_pt_groups(), 64);
    println!("PASS page table exhaustion rolls back region allocation");
}

#[cfg(feature = "original-allocator")]
#[test]
fn full_guest_table_rolls_back_region_and_page_table() {
    let _arena = allocator_arena();
    let initial = alloc::region_free_total();
    let mut handles = Vec::new();
    for _ in 0..lifecycle::MAX_GUESTS {
        handles.push(empty_create(frames::FRAME).unwrap());
    }
    let before = alloc::region_free_total();
    assert_eq!(
        empty_create(frames::FRAME),
        Err(lifecycle::CreateError::GuestTableFull)
    );
    assert_eq!(alloc::region_free_total(), before);
    assert_eq!(available_pt_groups(), 56);
    for handle in handles {
        lifecycle::destroy(handle).unwrap();
    }
    assert_eq!(alloc::region_free_total(), initial);
    assert_eq!(available_pt_groups(), 64);
    println!("PASS full guest table rolls back both resources");
}

#[cfg(feature = "original-allocator")]
#[test]
fn region_exhaustion_preserves_page_tables_and_guest_slots() {
    let _arena = allocator_arena();
    let before = alloc::region_free_total();
    let oversized = alloc::REGION_ALLOC_END - alloc::REGION_ALLOC_BASE + frames::FRAME;
    assert_eq!(
        empty_create(oversized),
        Err(lifecycle::CreateError::NoRegion)
    );
    assert_eq!(alloc::region_free_total(), before);
    assert!(lifecycle::ctx(0).is_none());
    assert_eq!(available_pt_groups(), 64);
    println!("PASS region exhaustion preserves page tables and guest slots");
}

#[cfg(feature = "original-allocator")]
#[test]
fn create_clears_allocator_actual_length_when_it_exceeds_request() {
    const BACKING: usize = 32 * 1024 * 1024;
    const REQUEST: usize = 29 * 1024 * 1024;
    const IMAGE_LEN: usize = 23;
    let mut arena = Arena::new(BACKING);
    alloc::init();
    alloc::test_override_region(arena.start(), arena.layout.size());
    arena.bytes().fill(0xa5);
    let image = [0x7bu8; IMAGE_LEN];
    let handle = lifecycle::create("large", REQUEST, image.as_ptr(), unsafe {
        image.as_ptr().add(image.len())
    })
    .unwrap();
    let ctx = lifecycle::ctx(handle).unwrap();
    assert_eq!(ctx.region_size, 30 * 1024 * 1024);
    assert!(ctx.region_size > REQUEST);
    assert_eq!(&arena.bytes()[..IMAGE_LEN], &image);
    assert!(
        arena.bytes()[IMAGE_LEN..ctx.region_size]
            .iter()
            .all(|byte| *byte == 0),
        "the allocator returned 30 MiB; the whole returned span must be cleared"
    );
    assert!(
        arena.bytes()[ctx.region_size..]
            .iter()
            .all(|byte| *byte == 0xa5),
        "bytes outside the allocation must remain untouched"
    );
    println!(
        "PASS actual allocator length {} exceeds request {}; full returned span cleared",
        ctx.region_size, REQUEST
    );
    lifecycle::destroy(handle).unwrap();
}
