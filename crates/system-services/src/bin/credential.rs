//! Credential recovery, first enrollment and live login on the sole consuming provider loop.
//! The original classified state, two owner windows and serial MM client remain process-owned.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
core::arch::global_asm!(include_str!(env!("SCRIPTOS_CREDENTIAL_NOTES_S")));

#[cfg(target_os = "scriptos")]
mod native {
    use core::ptr;

    use runtime_native::{
        memory::AnonymousMemory,
        trap::{
            invoke, BootMonotonicInstant, IpcWaitResult, KernelCallError, KernelCallSuccess,
            TrapCall,
        },
        StartupContext,
    };
    use scriptos_system_services::{
        credential_activation::{self, Error as ActivationError},
        credential_recovery::{RecoveredHistory, RecoveryError},
        credential_runtime::{self, KdfError, ReadError, ReceivedCredential},
        credential_verify::{self, Outcome as VerifyOutcome, SessionSlot},
        kernel_call_failure_status,
    };
    use shared::{
        credential_record, credential_service as service, identity_service,
        kernel_abi::{BulkBufferProfileKey, HandleType, KernelStatus, RawHandle},
        startup_abi::StartupEnvironment,
        system_boot::*,
    };
    use zeroize::Zeroize;

    const BLOCKLIST: &[u8] =
        include_bytes!("../../../../machines/qemu-virt-m1-password-blocklist.txt");

    #[derive(Clone, Copy)]
    #[repr(u32)]
    enum Stage {
        Entry = 1,
        Context = 3,
        Memory = 4,
        Recovery = 5,
        Ready = 6,
        Wait = 7,
        Receive = 8,
        Enrollment = 9,
    }

    extern "C" {
        static __scriptos_credential_state_start: u8;
        static __scriptos_credential_raw_read_start: u8;
        static __scriptos_credential_identity_read_start: u8;
    }

    const STATE_BYTES: usize = CREDENTIAL_STATE_PAGE_COUNT as usize * 4096;
    const _: [(); STATE_BYTES - core::mem::size_of::<RecoveredHistory>()] =
        [(); STATE_BYTES - core::mem::size_of::<RecoveredHistory>()];

    runtime_native::scriptos_native_entry!(credential_main);

    fn credential_main(context: StartupContext<'static>) -> ! {
        let data = context.data();
        let header = data.header();
        if header.entry_contract != CREDENTIAL_ENTRY_CONTRACT_ID
            || header.argv_count != 0
            || header.environment != StartupEnvironment::NoEnvironment
        {
            fail(Stage::Entry, KernelStatus::AbiRevisionMismatch, false);
        }

        let provider_handles = initial_handles();
        let handles = core::array::from_fn(|slot| provider_handles[slot]);
        let bindings = data
            .service_provisioning()
            .ok()
            .and_then(shared::service_bindings::ServiceBindings::parse)
            .unwrap_or_else(|| fail(Stage::Context, KernelStatus::InvalidDescriptor, false));

        let raw_page = raw_page_ptr();
        let identity_page = identity_page_ptr();
        let buffers =
            credential_runtime::acquire_windows(handles, raw_page as u64, identity_page as u64)
                .unwrap_or_else(|error| {
                    fail(Stage::Memory, kernel_call_failure_status(error), false)
                });

        // SAFETY: the linker reserves the aligned classified state region and both exact owner
        // pages; MM returns the corresponding sealed transfer handles.  The runtime wrapper
        // enforces terminal custody before exposing either page to the recovery checker.
        let history = unsafe {
            let state = state_address() as *mut RecoveredHistory;
            ptr::write(state, RecoveredHistory::new());
            &mut *state
        };
        // SAFETY: the two pointers refer only to the linker-owned one-page windows above.
        if let Err(error) = unsafe {
            credential_runtime::recover(
                history,
                handles,
                buffers[0],
                raw_page,
                buffers[1],
                identity_page,
            )
        } {
            let status = match error {
                RecoveryError::Source(ReadError::Kernel(error)) => {
                    kernel_call_failure_status(error)
                }
                _ => KernelStatus::WrongState,
            };
            fail(Stage::Recovery, status, false);
        }

        // SAFETY: identity_page is the exclusive Ordinary Identity owner mapping from Entry;
        // recovery has completed all transfers, and this thread has no outstanding invocation.
        unsafe { credential_runtime::report_ready(handles, identity_page) }
            .unwrap_or_else(|error| fail(Stage::Ready, kernel_call_failure_status(error), false));

        // The bootstrap acquired windows with requests1/2. This same owner advances every
        // later salt/workspace request and is retained intact if a request needs D90 cleanup.
        let mut memory = AnonymousMemory::new(
            handles[0],
            handles[2],
            handles[4],
            2,
            CREDENTIAL_CALL_DEADLINE_TICKS,
            CREDENTIAL_CALL_DEADLINE_TICKS,
        )
        .unwrap_or_else(|_| fail(Stage::Memory, KernelStatus::InvalidDescriptor, true));
        let mut scratch = [0; service::MAX_INPUT_BYTES];
        let mut sequence = 0;
        let mut session = SessionSlot::new();
        loop {
            let end = now(handles[2])
                .and_then(|instant| {
                    instant
                        .checked_add_ticks(CREDENTIAL_CALL_DEADLINE_TICKS)
                        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
                })
                .unwrap_or_else(|error| fail(Stage::Wait, kernel_call_failure_status(error), true));
            let wait = TrapCall::wait_endpoint_request(provider_handles[7], sequence, end)
                .unwrap_or_else(|status| fail(Stage::Wait, status, true));
            match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_endpoint_call_success) {
                Ok(observation) => sequence = observation.readiness_sequence(),
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => continue,
                Err(error) => fail(Stage::Wait, kernel_call_failure_status(error), true),
            }
            // Receive validates the real CallerSource edge, then observes the current NORMAL
            // pair before Describe; only an owned local Secret copy survives the next trap.
            let Some(received) = (unsafe {
                credential_runtime::receive_credential(
                    provider_handles,
                    bindings,
                    BLOCKLIST,
                    &mut scratch,
                )
            })
            .unwrap_or_else(|error| {
                scratch.zeroize();
                fail(Stage::Receive, kernel_call_failure_status(error), true)
            }) else {
                continue;
            };
            memory
                .set_query_binding(Some((received.deadline, received.reply)))
                .unwrap_or_else(|_| {
                    scratch.zeroize();
                    fail(Stage::Memory, KernelStatus::WrongState, true)
                });
            let reply = received.reply;
            let reply_end = received.deadline;
            let (status, words, reference) = unsafe {
                process_credential(
                    history,
                    handles,
                    buffers,
                    raw_page,
                    identity_page,
                    &mut memory,
                    &mut session,
                    provider_handles[7],
                    received,
                    &mut scratch,
                )
            }
            .unwrap_or_else(|status| fail(Stage::Enrollment, status, true));
            // A typed result proves all MM work returned/closed. Unknown outcomes exit above
            // with the original client and its pending state still retained on this stack.
            memory
                .set_query_binding(None)
                .unwrap_or_else(|_| fail(Stage::Memory, KernelStatus::WrongState, true));
            let result = if let Some(reference) = reference {
                // The real issuer keeps its original ref; only this actual child grant is replied.
                unsafe { session.reply(&handles, identity_page, reply_end, reply, reference) }
                    .unwrap_or_else(|error| {
                        fail(Stage::Enrollment, kernel_call_failure_status(error), true)
                    });
                Ok(())
            } else {
                let call =
                    TrapCall::reply_commit(reply, status as u32, words, RawHandle::INVALID, 0)
                        .unwrap_or_else(|status| fail(Stage::Enrollment, status, true));
                unsafe { invoke(call) }.and_then(KernelCallSuccess::expect_empty)
            };
            match result {
                Ok(())
                | Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded
                    | KernelStatus::Cancelled
                    | KernelStatus::StaleHandle
                    | KernelStatus::AlreadyCompleted,
                )) => {}
                Err(error) => fail(Stage::Enrollment, kernel_call_failure_status(error), true),
            }
        }
    }

    /// Both operations consume the same accepted local Secret copy; only Verify can mint a
    /// reference, after its live comparison and current-source rechecks, never after replay.
    unsafe fn process_credential(
        history: &mut RecoveredHistory,
        handles: [RawHandle; 7],
        buffers: [RawHandle; 2],
        raw_page: *mut u8,
        identity_page: *mut u8,
        memory: &mut AnonymousMemory,
        session: &mut SessionSlot,
        provider: RawHandle,
        received: ReceivedCredential,
        scratch: &mut [u8; service::MAX_INPUT_BYTES],
    ) -> Result<(service::Status, [u64; 2], Option<RawHandle>), KernelStatus> {
        if matches!(received.request, service::Request::EnrollFirst(_)) {
            return unsafe {
                process_enrollment(
                    history,
                    handles,
                    buffers,
                    raw_page,
                    identity_page,
                    memory,
                    received,
                    scratch,
                )
            }
            .map(|(status, words)| (status, words, None));
        }
        let result = (|| {
            let request = received.request.input();
            let bytes = &mut scratch[..request.payload_bytes as usize];
            let (login_length, password_length) = {
                let input =
                    service::Input::parse(bytes).map_err(|_| KernelStatus::InvalidDescriptor)?;
                if input.display_name.is_some() {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                (input.login_name.len(), input.password.len())
            };
            let password_offset = bytes.len() - password_length;
            let (public, password) = bytes.split_at_mut(password_offset);
            let login = core::str::from_utf8(
                &public[service::INPUT_HEADER_BYTES..service::INPUT_HEADER_BYTES + login_length],
            )
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
            let result = unsafe {
                credential_verify::verify_login(
                    history,
                    request.creation_operation,
                    received.origin,
                    login,
                    password,
                    (request.normal_workspace, request.normal_generation),
                    received.deadline,
                    memory,
                    handles,
                    buffers,
                    raw_page,
                    identity_page,
                    &mut |claims, origin| {
                        session.mint(
                            provider,
                            &handles,
                            identity_page,
                            received.deadline,
                            claims,
                            origin,
                        )
                    },
                )
            };
            let outcome = match result {
                Ok(outcome) => outcome,
                Err(credential_verify::Error::Binding) => VerifyOutcome::Rejected,
                Err(credential_verify::Error::Issuer(
                    KernelStatus::DeadlineExceeded
                    | KernelStatus::ClockEpochMismatch
                    | KernelStatus::OperationDenied,
                )) => VerifyOutcome::Rejected,
                Err(credential_verify::Error::Issuer(
                    KernelStatus::ResourceExhausted | KernelStatus::HandleTableFull,
                )) => VerifyOutcome::ResourceExhausted,
                Err(credential_verify::Error::Kernel(error)) => {
                    return Err(kernel_call_failure_status(error))
                }
                Err(_) => return Err(KernelStatus::WrongState),
            };
            Ok(match outcome {
                VerifyOutcome::Rejected => (service::Status::Rejected, [0; 2], None),
                VerifyOutcome::Unavailable => (service::Status::Unavailable, [0; 2], None),
                VerifyOutcome::ResourceExhausted => {
                    (service::Status::ResourceExhausted, [0; 2], None)
                }
                VerifyOutcome::Issued(reference) => {
                    (service::Status::Success, [0; 2], Some(reference))
                }
            })
        })();
        scratch.zeroize();
        result
    }

    /// All borrows here refer to wired local Secret storage. Received revocable bytes were
    /// copied and erased before Receive returned; no source-page slice enters this function.
    unsafe fn process_enrollment(
        history: &mut RecoveredHistory,
        handles: [RawHandle; 7],
        buffers: [RawHandle; 2],
        raw_page: *mut u8,
        identity_page: *mut u8,
        memory: &mut AnonymousMemory,
        received: ReceivedCredential,
        scratch: &mut [u8; service::MAX_INPUT_BYTES],
    ) -> Result<(service::Status, [u64; 2]), KernelStatus> {
        let request = received.request.input();
        let mut salt = [0; credential_record::SALT_BYTES];
        let mut verifier = [0; credential_record::VERIFIER_BYTES];
        let result = (|| {
            let store = history.store_id().ok_or(KernelStatus::WrongState)?;
            let bytes = &mut scratch[..request.payload_bytes as usize];
            let (login_len, display_len, password_len) = {
                let input =
                    service::Input::parse(bytes).map_err(|_| KernelStatus::InvalidDescriptor)?;
                (
                    input.login_name.len(),
                    input.display_name.map_or(0, str::len),
                    input.password.len(),
                )
            };
            // End the parser's shared password borrow, then split disjoint owned slices.
            let password_offset = bytes.len() - password_len;
            let (public, password) = bytes.split_at_mut(password_offset);
            let login_end = service::INPUT_HEADER_BYTES + login_len;
            let input = identity_service::FirstCreationInput {
                origin: received.origin,
                login_name: core::str::from_utf8(&public[service::INPUT_HEADER_BYTES..login_end])
                    .map_err(|_| KernelStatus::InvalidDescriptor)?,
                display_name: if display_len == 0 {
                    None
                } else {
                    Some(
                        core::str::from_utf8(&public[login_end..])
                            .map_err(|_| KernelStatus::InvalidDescriptor)?,
                    )
                },
            };
            // These request fields have already matched the actual protected NORMAL pair.
            let normal = (request.normal_workspace, request.normal_generation);
            let fresh = match credential_activation::requires_kdf(
                history,
                request.creation_operation,
                &input,
                normal,
                service::INITIAL_OWNER_RIGHTS,
                store,
                buffers[1],
            ) {
                Ok(fresh) => fresh,
                Err(ActivationError::Binding) => {
                    return Ok((service::Status::NotAuthorized, [0; 2]))
                }
                Err(ActivationError::Conflict) => return Ok((service::Status::Rejected, [0; 2])),
                Err(_) => return Err(KernelStatus::WrongState),
            };
            if fresh {
                match unsafe {
                    credential_runtime::generate_salt(
                        memory,
                        handles,
                        BulkBufferProfileKey::new(3).unwrap(),
                        identity_page,
                        &mut salt,
                    )
                } {
                    Ok(()) => {}
                    Err(KdfError::Entropy(_)) => return Ok((service::Status::Unavailable, [0; 2])),
                    Err(KdfError::Kernel(error)) => return Err(kernel_call_failure_status(error)),
                    Err(_) => return Err(KernelStatus::WrongState),
                }
                unsafe {
                    credential_runtime::derive_verifier(
                        memory,
                        identity_page,
                        password,
                        &salt,
                        &mut verifier,
                    )
                }
                .map_err(|error| match error {
                    KdfError::Kernel(error) => kernel_call_failure_status(error),
                    _ => KernelStatus::WrongState,
                })?;
            } else {
                password.zeroize();
            }
            match unsafe {
                credential_activation::enroll_first(
                    history,
                    handles,
                    request.creation_operation,
                    &input,
                    normal,
                    service::INITIAL_OWNER_RIGHTS,
                    store,
                    buffers[0],
                    raw_page,
                    buffers[1],
                    identity_page,
                    received.deadline,
                    &mut salt,
                    &mut verifier,
                )
            } {
                Ok(active) => Ok((
                    service::Status::Success,
                    [active.user_id, active.credential_generation],
                )),
                Err(ActivationError::Conflict) => Ok((service::Status::Rejected, [0; 2])),
                Err(_) => Err(KernelStatus::WrongState),
            }
        })();
        scratch.zeroize();
        salt.zeroize();
        verifier.zeroize();
        result
    }

    fn now(clock: shared::kernel_abi::RawHandle) -> Result<BootMonotonicInstant, KernelCallError> {
        let call = TrapCall::clock_now(clock).map_err(KernelCallError::Kernel)?;
        unsafe { invoke(call) }.and_then(BootMonotonicInstant::from_call_success)
    }

    fn state_address() -> u64 {
        let address: u64;
        // SAFETY: `lla` materializes the PC-relative address of the linker-defined classified
        // state region without introducing a writable GOT or a relative data relocation.
        unsafe {
            core::arch::asm!(
                "lla {address}, {symbol}",
                address = out(reg) address,
                symbol = sym __scriptos_credential_state_start,
                options(nostack, nomem)
            );
        }
        address
    }

    fn raw_page_ptr() -> *mut u8 {
        let address: u64;
        unsafe {
            core::arch::asm!(
                "lla {address}, {symbol}",
                address = out(reg) address,
                symbol = sym __scriptos_credential_raw_read_start,
                options(nostack, nomem)
            );
        }
        address as *mut u8
    }

    fn identity_page_ptr() -> *mut u8 {
        let address: u64;
        unsafe {
            core::arch::asm!(
                "lla {address}, {symbol}",
                address = out(reg) address,
                symbol = sym __scriptos_credential_identity_read_start,
                options(nostack, nomem)
            );
        }
        address as *mut u8
    }

    fn initial_handles() -> [RawHandle; 8] {
        let kinds = [
            HandleType::Process,
            HandleType::Namespace,
            HandleType::Clock,
            HandleType::Endpoint,
            HandleType::Endpoint,
            HandleType::Endpoint,
            HandleType::Endpoint,
            HandleType::Endpoint,
        ];
        core::array::from_fn(|slot| RawHandle::new(slot as u32, 1, kinds[slot]).unwrap())
    }

    fn fail(stage: Stage, status: KernelStatus, _ready: bool) -> ! {
        let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, stage as u32)) };
        runtime_native::entry_contract_failure()
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {
    panic!("scriptos-credential requires the ScriptOS Native target");
}
