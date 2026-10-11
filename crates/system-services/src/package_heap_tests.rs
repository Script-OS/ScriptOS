//! Host test scope for the production NativeHeap allocation path. No boot authority.
extern crate std;

use crate::bootstrap_heap::{allocate_layout_reporting, dealloc_and_decommit_reporting};
use crate::package_runtime::tests::{with_catalog_heap, CatalogHeapMm};
use core::{alloc::Layout, cell::Cell, marker::PhantomData, ptr::NonNull};
use runtime_native::heap::NativeHeap;
use std::alloc::{GlobalAlloc, System};

std::thread_local! {
    static CONTEXT: Cell<(*mut State<'static, 'static>, usize, usize)> = const { Cell::new((core::ptr::null_mut(), 0, 0)) };
    static PAUSES: Cell<usize> = const { Cell::new(0) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static REENTRIES: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Snapshot {
    pub committed: usize,
    pub peak_committed: usize,
    pub requested: usize,
    pub peak_requested: usize,
    pub allocated: usize,
    pub peak_allocated: usize,
    pub live: usize,
    pub allocations: usize,
    pub failures: usize,
    pub decommits: usize,
}

struct State<'heap, 'storage> {
    heap: &'heap mut NativeHeap<'storage>,
    mm: &'heap mut CatalogHeapMm,
    peak_committed: usize,
    allocations: usize,
    failures: usize,
}

pub(crate) struct Pause;
impl Pause {
    pub(crate) fn new() -> Self {
        PAUSES.with(|p| p.set(p.get() + 1));
        Self
    }
}
impl Drop for Pause {
    fn drop(&mut self) {
        PAUSES.with(|p| p.set(p.get() - 1));
    }
}

struct Busy;
impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.with(|p| p.set(false));
    }
}

struct Guard<'scope, 'heap, 'storage> {
    marker: PhantomData<&'scope mut State<'heap, 'storage>>,
}
impl<'scope, 'heap, 'storage> Guard<'scope, 'heap, 'storage> {
    fn install(state: &'scope mut State<'heap, 'storage>) -> Self {
        assert!(CONTEXT.with(Cell::get).0.is_null());
        REENTRIES.with(|c| c.set(0));
        let start = state.mm.base as usize;
        // Erase only the TLS pointer's lifetimes. Guard retains the exclusive borrow of
        // caller-owned State; callbacks are synchronous and cannot use it after Guard drops.
        let pointer = state as *mut State<'heap, 'storage> as *mut State<'static, 'static>;
        CONTEXT.with(|c| {
            c.set((
                pointer,
                start,
                start + shared::system_boot::PACKAGE_HEAP_ARENA_BYTES,
            ))
        });
        Self {
            marker: PhantomData,
        }
    }
}
impl Drop for Guard<'_, '_, '_> {
    fn drop(&mut self) {
        CONTEXT.with(|c| c.set((core::ptr::null_mut(), 0, 0)));
        assert!(!BUSY.with(Cell::get));
        assert_eq!(PAUSES.with(Cell::get), 0);
        assert_eq!(REENTRIES.with(Cell::get), 0);
    }
}

struct Allocator;
// Each test thread has its own context. No Native pointer may leave its active scope.
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let (state, _, _) = CONTEXT
            .try_with(Cell::get)
            .unwrap_or((core::ptr::null_mut(), 0, 0));
        if state.is_null() || PAUSES.with(Cell::get) != 0 || std::thread::panicking() {
            return System.alloc(layout);
        }
        if BUSY.with(|b| b.replace(true)) {
            REENTRIES.with(|n| n.set(n.get() + 1));
            return core::ptr::null_mut();
        }
        let _busy = Busy;
        let state = &mut *state;
        state.allocations += 1;
        // A host fake may assert its wire contract. Never unwind through GlobalAlloc.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            allocate_layout_reporting(state.heap, layout, &mut |call| {
                let _pause = Pause::new();
                state.mm.execute(call)
            })
        }));
        state.peak_committed = state.peak_committed.max(state.heap.committed_bytes());
        match result {
            Ok(Ok(pointer)) => pointer.as_ptr(),
            _ => {
                state.failures += 1;
                core::ptr::null_mut()
            }
        }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        let (state, start, end) =
            CONTEXT
                .try_with(Cell::get)
                .unwrap_or((core::ptr::null_mut(), 0, 0));
        // Read only TLS scalars for host pointers: a paused fake may run during a mutable heap call.
        if state.is_null() || !(start..end).contains(&(pointer as usize)) {
            System.dealloc(pointer, layout);
            return;
        }
        if BUSY.with(|b| b.replace(true)) {
            std::process::abort();
        }
        let _busy = Busy;
        let state = &mut *state;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            dealloc_and_decommit_reporting(
                state.heap,
                NonNull::new_unchecked(pointer),
                &mut |call| {
                    let _pause = Pause::new();
                    state.mm.execute(call)
                },
            )
        }));
        if !matches!(result, Ok(Ok(()))) {
            std::process::abort();
        }
    }
}

#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

pub(crate) fn snapshot() -> Snapshot {
    assert!(!BUSY.with(Cell::get));
    let state = CONTEXT.with(Cell::get).0;
    assert!(!state.is_null());
    // The same thread reads a copy; no allocator call occurs while these borrows are live.
    let state = unsafe { &*state };
    let heap = &*state.heap;
    let stats = heap.stats();
    Snapshot {
        committed: heap.committed_bytes(),
        peak_committed: state.peak_committed,
        requested: stats.requested_bytes,
        peak_requested: stats.peak_requested_bytes,
        allocated: stats.allocated_bytes,
        peak_allocated: stats.peak_allocated_bytes,
        live: stats.live_blocks,
        allocations: state.allocations,
        failures: state.failures,
        decommits: state.mm.decommit_ranges.len(),
    }
}

pub(crate) fn set_query_binding(
    binding: Option<(
        shared::kernel_abi::AbsoluteDeadline,
        shared::kernel_abi::RawHandle,
    )>,
) -> Result<(), runtime_native::heap::Error> {
    assert!(!BUSY.with(Cell::get));
    let state = CONTEXT.with(Cell::get).0;
    assert!(!state.is_null());
    // Same single-threaded exclusive TLS owner used by GlobalAlloc, without an allocation
    // or a callback while the NativeHeap borrow is live.
    unsafe { (&mut *state).heap.set_query_binding(binding) }
}

/// Borrow the same test allocator's MM stream without allocating or freeing Native storage.
pub(crate) fn with_heap<R>(run: impl FnOnce(&mut NativeHeap<'_>, &mut CatalogHeapMm) -> R) -> R {
    assert!(!BUSY.with(|busy| busy.replace(true)));
    let _busy = Busy;
    let _pause = Pause::new();
    let state = CONTEXT.with(Cell::get).0;
    assert!(!state.is_null());
    let state = unsafe { &mut *state };
    run(state.heap, state.mm)
}

/// Run the finite Entry-order probe with this thread's original NativeHeap frontend.
///
/// # Safety
/// All Native allocations must be destroyed in this scope; a panic payload is caught here.
/// No allocation or pointer may escape through captured state, TLS, leaks, or another thread.
pub(crate) unsafe fn with_native(run: impl FnOnce() -> [Snapshot; 5]) -> [Snapshot; 5] {
    let pages = shared::system_boot::PACKAGE_HEAP_ARENA_BYTES / runtime_native::heap::PAGE;
    with_catalog_heap(pages, |heap, mm| {
        let mut state = State {
            heap,
            mm,
            peak_committed: 0,
            allocations: 0,
            failures: 0,
        };
        let guard = Guard::install(&mut state);
        // A failed assertion may allocate its panic payload through this allocator. Catch
        // and destroy it before removing the context; never pass Native storage to libtest.
        let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
            Ok(result) => Some(result),
            Err(payload) => {
                drop(payload);
                None
            }
        };
        let final_state = snapshot();
        if final_state.live != 0 || final_state.failures != 0 {
            // A violated unsafe scope contract cannot safely fall back to System deallocation.
            std::process::abort();
        }
        drop(guard);
        assert_eq!(state.mm.reserve_pages, [512]);
        assert_eq!(
            state
                .mm
                .commit_ranges
                .iter()
                .map(|(_, count)| *count as usize)
                .sum::<usize>()
                .checked_sub(
                    state
                        .mm
                        .decommit_ranges
                        .iter()
                        .map(|(_, count)| *count as usize)
                        .sum()
                )
                .unwrap()
                * 4096,
            final_state.committed
        );
        result.expect("Native heap probe panicked; see the original assertion")
    })
}

#[test]
fn native_panic_payload_is_destroyed_before_context_reset() {
    // SAFETY: the sole Native allocation becomes the caught panic payload, never captured
    // outside this scope. The outer expected panic is created only after context reset.
    let panic = std::panic::catch_unwind(|| unsafe {
        with_native(|| std::panic::panic_any(std::boxed::Box::new([0xa5u8; 32])))
    })
    .unwrap_err();
    let message = panic
        .downcast_ref::<std::string::String>()
        .map(std::string::String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied());
    assert_eq!(
        message,
        Some("Native heap probe panicked; see the original assertion")
    );
    drop(panic);
    // SAFETY: this second scope runs on the same thread; its block is freed before exit.
    let second = unsafe {
        with_native(|| {
            let block = std::boxed::Box::new([0xa5u8; 32]);
            drop(block);
            [snapshot(); 5]
        })
    };
    assert_eq!(second[0].allocations, 1);
    assert_eq!(second[0].live, 0);
    assert_eq!(second[0].committed, 0);
}
