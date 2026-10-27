//! Single-thread wrapper of the original NativeHeap and MM transaction driver.
//! No backing, request stream or allocation policy is duplicated here.
use core::{
    alloc::{GlobalAlloc, Layout},
    cell::{Cell, RefCell},
    marker::PhantomData,
    ptr::NonNull,
};
use runtime_native::{
    heap::NativeHeap,
    trap::{invoke, KernelCallError},
};
/// Static provider-specific failure route. Monomorphized with the allocator so allocation
/// failures do not load and call a mutable function pointer from the heap object.
pub trait AllocationFailure {
    fn fail(error: KernelCallError) -> !;
}
pub struct NativeAllocator<F: AllocationFailure> {
    heap: RefCell<Option<NativeHeap<'static>>>,
    installed: Cell<bool>,
    failure: PhantomData<fn() -> F>,
}
// Entry grants one Thread; RefCell rejects re-entry across the original MM stream.
unsafe impl<F: AllocationFailure> Sync for NativeAllocator<F> {}
impl<F: AllocationFailure> NativeAllocator<F> {
    pub const fn new() -> Self {
        Self {
            heap: RefCell::new(None),
            installed: Cell::new(false),
            failure: PhantomData,
        }
    }
    pub fn install(&self, heap: NativeHeap<'static>) {
        self.installed.set(true);
        let mut cell = self
            .heap
            .try_borrow_mut()
            .unwrap_or_else(|_| self.fail(KernelCallError::NonCanonicalSuccess));
        if cell.is_some() {
            self.fail(KernelCallError::NonCanonicalSuccess);
        }
        *cell = Some(heap);
    }
    pub fn with_heap<T>(&self, f: impl FnOnce(&mut NativeHeap<'static>) -> T) -> T {
        let mut h = self
            .heap
            .try_borrow_mut()
            .unwrap_or_else(|_| self.fail(KernelCallError::NonCanonicalSuccess));
        f(h.as_mut()
            .unwrap_or_else(|| self.fail(KernelCallError::NonCanonicalSuccess)))
    }
    fn fail(&self, error: KernelCallError) -> ! {
        if self.installed.get() {
            F::fail(error)
        } else {
            runtime_native::entry_contract_failure()
        }
    }
}
unsafe impl<F: AllocationFailure> GlobalAlloc for NativeAllocator<F> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.with_heap(|h| unsafe {
            crate::bootstrap_heap::allocate_layout_with(h, layout, &mut |c| invoke(c))
        })
        .unwrap_or_else(|e| self.fail(e))
        .as_ptr()
    }
    unsafe fn dealloc(&self, p: *mut u8, _: Layout) {
        self.with_heap(|h| unsafe { h.dealloc(NonNull::new_unchecked(p)) })
            .unwrap_or_else(|_| self.fail(KernelCallError::NonCanonicalSuccess));
    }
}
