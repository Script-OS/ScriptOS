//! ScriptOS Native RV64 process entry boundary.
//!
//! This crate owns no launch, mapping or handle authority. It only turns the kernel-published
//! EntryContract registers into a bounded, canonical [`StartupContext`]. Native applications and
//! SYSTEM services share this exact boundary; their service policy remains in the assembler or
//! machine-generation manifest.

#![no_std]

#[cfg(feature = "c4-memory-import")]
pub mod heap;
#[cfg(feature = "c4-memory-import")]
pub mod memory;
pub mod trap;
pub mod namespace;

use shared::startup_abi::{
    StartupDataError, StartupDataView, STARTUP_ABI_REVISION, STARTUP_DATA_HEADER_BYTES,
    STARTUP_DATA_MAX_BYTES,
};

/// 单线程静态可变性的最小包装：本运行时所有 service bin 均为单线程、
/// 无中断重入，静态可变单元由此获得 Sync。跨线程使用是未定义行为。
#[repr(transparent)]
pub struct SyncCell<T>(core::cell::UnsafeCell<T>);
// SAFETY: 依赖上述单线程运行时契约；UnsafeCell 只在该前提下把静态单元变为 Sync。
unsafe impl<T> Sync for SyncCell<T> {}
impl<T> SyncCell<T> {
    pub const fn new(value: T) -> Self { Self(core::cell::UnsafeCell::new(value)) }
    pub fn get(&self) -> &mut T { unsafe { &mut *self.0.get() } }
    /// 裸指针视图：仅用于向内核调用传递地址参数，不解引用；借用契约与 [`SyncCell::get`] 相同。
    pub const fn get_ptr(&self) -> *mut T { self.0.get() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupContextError {
    UnsupportedRevision,
    InvalidAddress,
    InvalidLength,
    InvalidData(StartupDataError),
}

#[derive(Clone, Copy, Debug)]
pub struct StartupContext<'a> {
    data: StartupDataView<'a>,
}

impl<'a> StartupContext<'a> {
    pub fn parse(bytes: &'a [u8], revision: usize) -> Result<Self, StartupContextError> {
        if revision != usize::from(STARTUP_ABI_REVISION) {
            return Err(StartupContextError::UnsupportedRevision);
        }
        if !(STARTUP_DATA_HEADER_BYTES..=STARTUP_DATA_MAX_BYTES).contains(&bytes.len()) {
            return Err(StartupContextError::InvalidLength);
        }
        let data = StartupDataView::parse(bytes).map_err(StartupContextError::InvalidData)?;
        Ok(Self { data })
    }

    /// Decode the process-lifetime immutable mapping published in `a0/a1/a2`.
    ///
    /// # Safety
    ///
    /// `data_va..data_va+data_bytes` must be the readable, process-lifetime StartupData range
    /// established by the kernel's successful StartCommit. The Native entry macro is the only
    /// intended caller; ordinary application code should use [`StartupContext::parse`] for
    /// already-borrowed bytes.
    pub unsafe fn from_entry_registers(
        data_va: usize,
        data_bytes: usize,
        revision: usize,
    ) -> Result<StartupContext<'static>, StartupContextError> {
        if data_va == 0
            || !(STARTUP_DATA_HEADER_BYTES..=STARTUP_DATA_MAX_BYTES).contains(&data_bytes)
            || data_va.checked_add(data_bytes).is_none()
        {
            return Err(StartupContextError::InvalidAddress);
        }
        // SAFETY: the caller proves the exact immutable mapping lifetime and bounds above mirror
        // the public EntryContract ceiling before forming the slice.
        let bytes = unsafe { core::slice::from_raw_parts(data_va as *const u8, data_bytes) };
        StartupContext::parse(bytes, revision)
    }

    pub const fn data(self) -> StartupDataView<'a> {
        self.data
    }
}

/// Terminal local failure used before a process can obtain a reporting endpoint.
#[cold]
pub fn entry_contract_failure() -> ! {
    #[cfg(target_arch = "riscv64")]
    // SAFETY: an invalid immutable entry contract cannot be recovered locally and no service
    // endpoint is known yet. A guaranteed illegal instruction transfers control to the kernel's
    // normal process-fault/death path instead of burning a VU scheduling slice forever.
    unsafe {
        core::arch::asm!("unimp", options(noreturn));
    }
    #[cfg(not(target_arch = "riscv64"))]
    loop {
        core::hint::spin_loop();
    }
}

/// Install the only ScriptOS Native v1 `_start` sequence and bridge it to a typed Rust function.
///
/// The supplied function must have type `fn(StartupContext<'static>) -> !`. `_start` preserves
/// `sp`, `tp`, and `a0..a2`, establishes `gp` PC-relatively, and never invents a CRT stack, argv,
/// environment, handle vector or fallback ABI.
#[macro_export]
macro_rules! scriptos_native_entry {
    ($main:path) => {
        core::arch::global_asm!(
            r#"
                .section .text.scriptos_native_entry, "ax"
                .balign 4
                .option push
                .option norelax

                .globl _start
                .type _start, @function
            _start:
                lla gp, __global_pointer$
                tail __scriptos_native_rust_entry
                .size _start, .-_start

                .option pop
                .section .note.GNU-stack, "", @progbits
            "#
        );

        /// # Safety
        ///
        /// Call exactly once as the initial process entry, with `data_va..data_va+data_bytes`
        /// naming the initialized, readable, immutable StartupData mapping published by a
        /// successful StartCommit. That mapping must remain valid for the process lifetime;
        /// `revision` must be the matching Startup ABI revision. `_start` receives these
        /// registers from the kernel. A Rust caller must establish the same contract.
        #[no_mangle]
        unsafe extern "C" fn __scriptos_native_rust_entry(
            data_va: usize,
            data_bytes: usize,
            revision: usize,
        ) -> ! {
            // SAFETY: the bridge's caller establishes the initial-entry and mapping contract
            // above. StartCommit seals and rechecks those facts for the `_start` path.
            let context = unsafe {
                $crate::StartupContext::from_entry_registers(data_va, data_bytes, revision)
            }
            .unwrap_or_else(|_| $crate::entry_contract_failure());
            $main(context)
        }

        #[panic_handler]
        fn __scriptos_native_panic(_info: &core::panic::PanicInfo<'_>) -> ! {
            $crate::entry_contract_failure()
        }
    };
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use shared::startup_abi::{
        STARTUP_ARG_RECORD_BYTES, STARTUP_DATA_FLAG_NO_ENVIRONMENT, STARTUP_DATA_MAGIC,
    };
    use std::vec;

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn startup_data() -> std::vec::Vec<u8> {
        let mut bytes = vec![0u8; STARTUP_DATA_HEADER_BYTES];
        bytes[..8].copy_from_slice(&STARTUP_DATA_MAGIC);
        put_u16(&mut bytes, 8, STARTUP_ABI_REVISION);
        put_u16(&mut bytes, 10, STARTUP_DATA_HEADER_BYTES as u16);
        put_u32(&mut bytes, 12, STARTUP_DATA_FLAG_NO_ENVIRONMENT);
        put_u32(&mut bytes, 16, STARTUP_DATA_HEADER_BYTES as u32);
        put_u16(&mut bytes, 24, STARTUP_ARG_RECORD_BYTES as u16);
        put_u32(&mut bytes, 28, STARTUP_DATA_HEADER_BYTES as u32);
        put_u32(&mut bytes, 32, STARTUP_DATA_HEADER_BYTES as u32);
        bytes[40..56].fill(0xC3);
        bytes
    }

    #[test]
    fn canonical_startup_context_is_authority_free_and_exact_revision() {
        let bytes = startup_data();
        let context = StartupContext::parse(&bytes, STARTUP_ABI_REVISION as usize).unwrap();
        assert_eq!(context.data().header().entry_contract.bytes(), [0xC3; 16]);
        assert_eq!(
            StartupContext::parse(&bytes, STARTUP_ABI_REVISION as usize + 1).unwrap_err(),
            StartupContextError::UnsupportedRevision
        );
    }
}
