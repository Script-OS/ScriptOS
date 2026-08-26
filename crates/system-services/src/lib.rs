//! ScriptOS Native SYSTEM service implementations.
//!
//! This crate is the target BootServiceSet service family. It is intentionally separate from the
//! frozen `sos-services` regression runtime: no PID routing, legacy Message, QEMU-loader address,
//! scenario branch or raw syscall is accepted here.

#![no_std]

use runtime_native::trap::KernelCallError;
use shared::kernel_abi::KernelStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum PmBootstrapFailureStage {
    EntryContract = 1,
    Clock = 2,
    Ready = 3,
    Deadline = 4,
    PermitWait = 5,
    PermitTerminal = 6,
    StartCommit = 7,
    PermitClose = 8,
}

pub const fn kernel_call_failure_status(error: KernelCallError) -> KernelStatus {
    match error {
        KernelCallError::Kernel(status) => status,
        KernelCallError::UnknownKernelStatus(_)
        | KernelCallError::NonCanonicalSuccess
        | KernelCallError::NonCanonicalFailure(_) => KernelStatus::AbiRevisionMismatch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundary_corruption_is_not_downgraded_to_a_provider_error() {
        assert_eq!(
            kernel_call_failure_status(KernelCallError::UnknownKernelStatus(99)),
            KernelStatus::AbiRevisionMismatch
        );
        assert_eq!(
            kernel_call_failure_status(KernelCallError::Kernel(KernelStatus::ProviderDead)),
            KernelStatus::ProviderDead
        );
    }
}
