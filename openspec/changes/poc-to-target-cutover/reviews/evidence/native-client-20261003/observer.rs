//! Compile-only observation of the original authority-free request constructors.
//! This crate never invokes a trap or accesses either encoded address.
#![forbid(unsafe_code)]

use runtime_native::trap::TrapCall;
use shared::kernel_abi::{AbsoluteDeadline, KernelStatus, RawHandle};

pub fn receive_from_shared_slice(
    endpoint: RawHandle,
    bytes: &[u8],
    deadline: AbsoluteDeadline,
) -> Result<TrapCall, KernelStatus> {
    TrapCall::endpoint_receive(endpoint, bytes.as_ptr() as u64, bytes.len() as u64, deadline)
}

pub fn request_outlives_local_storage(
    endpoint: RawHandle,
    deadline: AbsoluteDeadline,
) -> Result<TrapCall, KernelStatus> {
    let bytes = [0u8; 480];
    TrapCall::endpoint_receive(endpoint, bytes.as_ptr() as u64, bytes.len() as u64, deadline)
}
