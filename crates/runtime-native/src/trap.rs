//! Typed client-side encoding for the ScriptOS Native kernel ABI.
//!
//! This module owns no kernel object, capability or execution authority. It converts the shared
//! canonical request types into the exact `a0..a7` register contract and decodes only the four
//! result registers. There is deliberately no public arbitrary-call escape hatch: new ABI
//! operations must first acquire a shared decoder schema and a typed wrapper here.

use shared::kernel_abi::{
    decode_request, AbsoluteDeadline, CapInvokeRequest, CurrentExecutionRequest,
    DecodedKernelRequest, KernelCall, KernelStatus, RawHandle, TrapRequestWords, WaitArguments,
    WaitControlRequest, WaitControlWord, WaitOperation,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrapCall {
    call: KernelCall,
    words: TrapRequestWords,
}

impl TrapCall {
    pub fn cap_invoke(request: CapInvokeRequest) -> Result<Self, KernelStatus> {
        let words = TrapRequestWords {
            words: [
                request.target.raw(),
                request.control.raw(),
                request.deadline.ticks,
                u64::from(request.deadline.clock_epoch),
                request.inline_words[0],
                request.inline_words[1],
                request.descriptor.raw(),
            ],
        };
        validate_round_trip(
            KernelCall::CapInvoke,
            words,
            DecodedKernelRequest::CapInvoke(request),
        )
    }

    pub fn wait_control(request: WaitControlRequest) -> Result<Self, KernelStatus> {
        let mut words = [0u64; 7];
        words[0] = request.control.raw();
        words[1] = request.deadline.ticks;
        words[2] = u64::from(request.deadline.clock_epoch);
        match request.arguments {
            WaitArguments::Many {
                spec_count: _,
                spec_buffer,
            } => {
                words[6] = spec_buffer.raw();
            }
            WaitArguments::One {
                target,
                interests,
                expected,
            } => {
                words[3] = target.raw();
                words[4] = u64::from(interests);
                words[5] = expected;
            }
            WaitArguments::AtomicWait {
                local_va,
                expected,
                width,
            } => {
                words[3] = local_va;
                words[4] = expected;
                words[5] = width as u64;
            }
            WaitArguments::AtomicWake {
                local_va,
                maximum_count,
                width,
            } => {
                words[3] = local_va;
                words[4] = maximum_count;
                words[5] = width as u64;
            }
        }
        validate_round_trip(
            KernelCall::WaitControl,
            TrapRequestWords { words },
            DecodedKernelRequest::WaitControl(request),
        )
    }

    pub fn current_execution(request: CurrentExecutionRequest) -> Result<Self, KernelStatus> {
        let mut words = [0u64; 7];
        words[0] = request.operation() as u64;
        match request {
            CurrentExecutionRequest::Yield => {}
            CurrentExecutionRequest::ThreadExit { status } => {
                words[1] = u64::from(status);
            }
            CurrentExecutionRequest::ProcessExitDeclare {
                status,
                requested_reason,
            } => {
                words[1] = u64::from(status);
                words[2] = u64::from(requested_reason);
            }
            CurrentExecutionRequest::BootRootReady {
                ready_contract_digest,
            } => {
                for (index, chunk) in ready_contract_digest.chunks_exact(8).enumerate() {
                    words[index + 1] = u64::from_le_bytes(
                        chunk
                            .try_into()
                            .expect("chunks_exact produces eight-byte words"),
                    );
                }
            }
        }
        let words = TrapRequestWords { words };
        validate_round_trip(
            KernelCall::CurrentExecution,
            words,
            DecodedKernelRequest::CurrentExecution(request),
        )
    }

    pub fn yield_now() -> Self {
        Self::current_execution(CurrentExecutionRequest::Yield)
            .expect("the fixed Yield request is canonical")
    }

    /// Construct the canonical inline fast path for one typed wait source.
    pub fn wait_one(
        target: RawHandle,
        interests: u32,
        expected: u64,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        Self::wait_control(WaitControlRequest {
            control: WaitControlWord::new(WaitOperation::WaitOne, 0)
                .expect("WaitOne has the canonical zero spec count"),
            deadline,
            arguments: WaitArguments::One {
                target,
                interests,
                expected,
            },
        })
    }

    pub fn thread_exit(status: u32) -> Self {
        Self::current_execution(CurrentExecutionRequest::ThreadExit { status })
            .expect("the fixed ThreadExit request is canonical")
    }

    pub fn process_exit_declare(status: u32, requested_reason: u32) -> Self {
        Self::current_execution(CurrentExecutionRequest::ProcessExitDeclare {
            status,
            requested_reason,
        })
        .expect("the fixed ProcessExitDeclare request is canonical")
    }

    /// Declare an initialized ordinary BootRoot interface contract. The digest is the only
    /// caller-provided fact; the kernel derives generation/root/process/start identity from the
    /// current Live StartFact and rejects SYSTEM MM at its private handoff boundary.
    pub fn boot_root_ready(ready_contract_digest: [u8; 32]) -> Result<Self, KernelStatus> {
        Self::current_execution(CurrentExecutionRequest::BootRootReady {
            ready_contract_digest,
        })
    }

    pub const fn call(self) -> KernelCall {
        self.call
    }

    pub const fn words(self) -> TrapRequestWords {
        self.words
    }
}

fn validate_round_trip(
    call: KernelCall,
    words: TrapRequestWords,
    expected: DecodedKernelRequest,
) -> Result<TrapCall, KernelStatus> {
    let decoded = decode_request(call as u64, words)?;
    if decoded != expected {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(TrapCall { call, words })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelCallError {
    Kernel(KernelStatus),
    UnknownKernelStatus(u64),
    NonCanonicalFailure(KernelStatus),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelCallSuccess {
    pub words: [u64; 3],
}

impl KernelCallSuccess {
    pub fn from_result_words(words: [u64; 4]) -> Result<Self, KernelCallError> {
        let status = KernelStatus::from_raw(words[0])
            .ok_or(KernelCallError::UnknownKernelStatus(words[0]))?;
        if status == KernelStatus::Success {
            Ok(Self {
                words: [words[1], words[2], words[3]],
            })
        } else if words[1..] != [0, 0, 0] {
            Err(KernelCallError::NonCanonicalFailure(status))
        } else {
            Err(KernelCallError::Kernel(status))
        }
    }
}

/// Execute one already-canonical Native ABI request.
///
/// Only ScriptOS target builds expose the hardware entry. Host code can construct and inspect
/// [`TrapCall`] for deterministic tests, but cannot accidentally execute an architecture-specific
/// trap. Kernel failures remain distinct from an unknown result status, which indicates ABI drift
/// or a corrupted boundary rather than a provider error.
#[cfg(target_os = "scriptos")]
pub fn invoke(call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
    let request = call.words.words;
    let mut a0 = request[0];
    let mut a1 = request[1];
    let mut a2 = request[2];
    let mut a3 = request[3];
    // SAFETY: TrapCall can only be constructed after the shared canonical decoder accepts the
    // exact register image. The kernel owns validation and all authority effects; this assembly
    // merely performs the documented VU ecall and captures its four result registers.
    unsafe {
        core::arch::asm!(
            "ecall",
            inlateout("a0") a0,
            inlateout("a1") a1,
            inlateout("a2") a2,
            inlateout("a3") a3,
            in("a4") request[4],
            in("a5") request[5],
            in("a6") request[6],
            in("a7") call.call as u64,
            options(nostack)
        );
    }
    KernelCallSuccess::from_result_words([a0, a1, a2, a3])
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use shared::kernel_abi::{AtomicWidth, CapInvokeControl, HandleType, InvokeMode, OperationId};

    #[test]
    fn typed_calls_round_trip_through_the_shared_decoder() {
        let target = RawHandle::new(7, 3, HandleType::Endpoint).unwrap();
        let request = CapInvokeRequest {
            target,
            control: CapInvokeControl::new(OperationId(9), InvokeMode::Blocking, 2, 0).unwrap(),
            deadline: AbsoluteDeadline::new(100, 4),
            inline_words: [11, 12],
            descriptor: RawHandle::INVALID,
        };
        let call = TrapCall::cap_invoke(request).unwrap();
        assert_eq!(call.call(), KernelCall::CapInvoke);
        assert_eq!(
            decode_request(call.call() as u64, call.words()),
            Ok(DecodedKernelRequest::CapInvoke(request))
        );

        let wait = WaitControlRequest {
            control: WaitControlWord::new(WaitOperation::AtomicWait, 0).unwrap(),
            deadline: AbsoluteDeadline::new(200, 5),
            arguments: WaitArguments::AtomicWait {
                local_va: 0x4000,
                expected: 17,
                width: AtomicWidth::U64,
            },
        };
        assert!(matches!(
            decode_request(
                TrapCall::wait_control(wait).unwrap().call() as u64,
                TrapCall::wait_control(wait).unwrap().words()
            ),
            Ok(DecodedKernelRequest::WaitControl(found)) if found == wait
        ));
        let wait_one_target = RawHandle::new(9, 2, HandleType::StartPermit).unwrap();
        let wait_one =
            TrapCall::wait_one(wait_one_target, 3, 7, AbsoluteDeadline::new(250, 5)).unwrap();
        assert_eq!(
            decode_request(wait_one.call() as u64, wait_one.words()),
            Ok(DecodedKernelRequest::WaitControl(WaitControlRequest {
                control: WaitControlWord::new(WaitOperation::WaitOne, 0).unwrap(),
                deadline: AbsoluteDeadline::new(250, 5),
                arguments: WaitArguments::One {
                    target: wait_one_target,
                    interests: 3,
                    expected: 7,
                },
            }))
        );
        assert_eq!(
            decode_request(
                TrapCall::yield_now().call() as u64,
                TrapCall::yield_now().words()
            ),
            Ok(DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::Yield
            ))
        );

        let ready = TrapCall::boot_root_ready([0x5a; 32]).unwrap();
        assert_eq!(
            decode_request(ready.call() as u64, ready.words()),
            Ok(DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::BootRootReady {
                    ready_contract_digest: [0x5a; 32],
                }
            ))
        );
    }

    #[test]
    fn client_rejects_noncanonical_typed_structs_and_unknown_results() {
        assert_eq!(
            TrapCall::boot_root_ready([0; 32]),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            KernelCallSuccess::from_result_words([u64::MAX, 1, 2, 3]),
            Err(KernelCallError::UnknownKernelStatus(u64::MAX))
        );
        assert_eq!(
            KernelCallSuccess::from_result_words([KernelStatus::ProviderDead as u64, 1, 2, 3]),
            Err(KernelCallError::NonCanonicalFailure(
                KernelStatus::ProviderDead
            ))
        );
        assert_eq!(
            KernelCallSuccess::from_result_words([KernelStatus::ProviderDead as u64, 0, 0, 0]),
            Err(KernelCallError::Kernel(KernelStatus::ProviderDead))
        );
        assert_eq!(
            KernelCallSuccess::from_result_words([KernelStatus::Success as u64, 1, 2, 3]),
            Ok(KernelCallSuccess { words: [1, 2, 3] })
        );
    }
}
