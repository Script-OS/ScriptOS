#![no_std]
use core::ptr::write_volatile;
use core::sync::atomic::{fence, Ordering};
// Reduced compiler observation only: the production path is checked separately.
// Pointer inputs stand in for distinct admitted DMA memory and MMIO regions.
#[no_mangle]
pub unsafe extern "C" fn publication_lowering(ring: *mut u16, idx: *mut u16, next: u16, notify: *mut u32) {
    unsafe { write_volatile(ring, 0) };
    fence(Ordering::Release);
    unsafe { write_volatile(idx, next) };
    unsafe { write_volatile(notify, 0) };
}
