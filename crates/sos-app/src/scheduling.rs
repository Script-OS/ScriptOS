//! 工作区单调时钟与调度。当前 QEMU virt 的时钟每秒计数一千万次。

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
pub use sos_services::syscall::{time as monotonic_ticks, yield_now, yield_wait};

#[cfg(all(target_arch = "wasm32", target_os = "none"))]
mod wasm {
    #[link(wasm_import_module = "env")]
    extern "C" {
        #[link_name = "monotonic_ticks"]
        fn clock() -> u64;
        #[link_name = "yield_now"]
        fn relinquish();
    }

    #[inline]
    pub fn monotonic_ticks() -> u64 {
        unsafe { clock() }
    }

    #[inline]
    pub fn yield_now() {
        unsafe { relinquish() }
    }

    #[inline]
    pub fn yield_wait(_max_ticks: u64) {
        yield_now();
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "none"))]
pub use wasm::{monotonic_ticks, yield_now, yield_wait};

#[cfg(not(target_os = "none"))]
pub fn monotonic_ticks() -> u64 {
    use std::{sync::OnceLock, time::Instant};
    static START: OnceLock<Instant> = OnceLock::new();
    (START.get_or_init(Instant::now).elapsed().as_nanos() / 100) as u64
}

#[cfg(not(target_os = "none"))]
pub use std::thread::yield_now;

#[cfg(not(target_os = "none"))]
#[inline]
pub fn yield_wait(_max_ticks: u64) {
    yield_now();
}
