//! Local Audit owner. Both M1 instances seal and publish bounded prefixes through their
//! actual Raw endpoint, while their streams and exclusive domains remain workspace-local.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
use runtime_native::{
    trap::{
        invoke, AuditStreamDrainSuccess, BootMonotonicInstant, IpcWaitResult, KernelCallError,
        KernelCallSuccess, TrapCall,
    },
    StartupContext,
};
#[cfg(target_os = "scriptos")]
use shared::{
    kernel_abi::{AbsoluteDeadline, KernelStatus},
    startup_abi::StartupEnvironment,
    system_boot::{
        audit_boot_clock_handle, audit_failure_digest, audit_stream_handle,
        AUDIT_SPOOL_RECORD_BYTES,
    },
};

#[cfg(all(target_os = "scriptos", not(feature = "m1-audit-durable")))]
use shared::system_boot::{
    audit_ready_contract_digest, AUDIT_ENTRY_CONTRACT_ID, AUDIT_SPOOL_BYTES,
};

#[cfg(target_os = "scriptos")]
unsafe extern "C" {
    static mut __scriptos_audit_spool_start: u8;
}

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(audit_main);

#[cfg(target_os = "scriptos")]
fn audit_main(context: StartupContext<'static>) -> ! {
    #[cfg(feature = "m1-audit-durable")]
    {
        durable::run(context)
    }
    #[cfg(not(feature = "m1-audit-durable"))]
    {
        collector_main(context)
    }
}

#[cfg(all(target_os = "scriptos", feature = "m1-audit-durable"))]
mod durable {
    use super::*;
    use runtime_native::trap::{process_boot_context_from_call_success, AuditStreamPrefixSuccess};
    use scriptos_system_services::audit_persistence::{self, RawCallError};
    use shared::{
        audit_checkpoint::{Header, HEADER_BYTES},
        audit_record::INVOCATION_AUDIT_RECORD_BYTES,
        boot_policy::M1RawStoreCaller,
        system_boot::*,
    };

    mod machine {
        include!(env!("SCRIPTOS_M1_AUDIT_PROFILE_RS"));
    }
    #[no_mangle]
    #[link_section = ".scriptos.audit.profile"]
    pub static __scriptos_m1_audit_build_profile: [u8;
        shared::boot_policy::M1RawStoreRootBuildProfile::ELF_METADATA_BYTES] =
        machine::PROFILE.elf_metadata();

    unsafe extern "C" {
        static __scriptos_m1_audit_raw_start: u8;
    }

    pub fn run(context: StartupContext<'static>) -> ! {
        let data = context.data();
        if data.header().entry_contract != M1_AUDIT_ENTRY_CONTRACT_ID
            || data.header().argv_count != 0
            || data.header().environment != StartupEnvironment::NoEnvironment
            || data.require_absent_provisioning().is_err()
        {
            fail_before_ready(1, KernelStatus::AbiRevisionMismatch);
        }
        let context_deadline = service_deadline(M1_AUDIT_CALL_DEADLINE_TICKS)
            .unwrap_or_else(|error| fail_before_ready(1, failure_status(error)));
        let own =
            TrapCall::process_describe_boot_context(audit_process_self_handle(), context_deadline)
                .map_err(KernelCallError::Kernel)
                .and_then(|call| unsafe { invoke(call) })
                .and_then(process_boot_context_from_call_success)
                .unwrap_or_else(|error| fail_before_ready(1, failure_status(error)));
        let system = own.system_workspace() != machine::PROFILE.normal_workspace_id();
        let binding = machine::PROFILE
            .boot_binding(if system {
                M1RawStoreCaller::SystemAudit
            } else {
                M1RawStoreCaller::NormalAudit
            })
            .unwrap();
        if Some(binding.operation_mask)
            != shared::raw_store_service::raw_store_boot_operation_mask(&M1_AUDIT_RAW_OPERATIONS)
        {
            fail_before_ready(1, KernelStatus::OperationDenied);
        }
        if own.root_role() != binding.root_role_id {
            fail_before_ready(1, KernelStatus::OperationDenied);
        }
        let page = raw_page();
        let mut buffer = None;
        let ready =
            TrapCall::boot_root_ready(m1_audit_ready_contract_digest(machine::PROFILE, system))
                .unwrap_or_else(|status| fail_before_ready(2, status));
        unsafe { invoke(ready) }
            .and_then(KernelCallSuccess::expect_empty)
            .unwrap_or_else(|error| fail_before_ready(2, failure_status(error)));
        // Collecting Ready precedes RawStore. Probe its mounted publication without a Buffer
        // or domain-charge scan; only a proven pre-Start refusal can be retried.
        let mut recovered = None;
        let mut count = 0usize;
        let mut acknowledged = 0u64;
        let mut readiness = 0u64;
        loop {
            while count < AUDIT_SPOOL_RECORD_CAPACITY as usize {
                let address =
                    spool_address() + HEADER_BYTES as u64 + count as u64 * AUDIT_SPOOL_RECORD_BYTES;
                let call = TrapCall::audit_stream_drain(audit_stream_handle(), address)
                    .unwrap_or_else(|_| fail_after_ready(4));
                // SAFETY: the exact local spool reserves the header and all 2048 record slots.
                // No Rust reference aliases the synchronous kernel copyout destination.
                match unsafe { invoke(call) }.and_then(AuditStreamDrainSuccess::from_call_success) {
                    Ok(result) if result.copied_bytes() == AUDIT_SPOOL_RECORD_BYTES => count += 1,
                    Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => break,
                    _ => fail_after_ready(4),
                }
            }
            if buffer.is_none() {
                match raw_call(
                    shared::raw_store_service::RawStoreEndpointRequest::ProbeReady,
                    &mut count,
                    &mut readiness,
                ) {
                    Ok(reply)
                        if reply.status()
                            == shared::raw_store_service::RawStoreProviderStatus::Success =>
                    {
                        let mut start_refused = false;
                        buffer = Some(
                            audit_persistence::acquire_window(page as u64, &mut |call| {
                                execute_collecting(
                                    call,
                                    &mut count,
                                    &mut readiness,
                                    &mut start_refused,
                                )
                            })
                            .unwrap_or_else(|_| fail_after_ready(6)),
                        );
                    }
                    Err(RawCallError::StartRefused(status))
                        if matches!(
                            status,
                            KernelStatus::OperationDenied | KernelStatus::WrongState
                        ) || (!system && status == KernelStatus::WouldBlock) =>
                    {}
                    _ => fail_after_ready(7),
                }
            }
            if recovered.is_none() {
                if let Some(buffer) = buffer {
                    recovered = Some(
                        unsafe {
                            audit_persistence::recover(
                                binding.domain,
                                own.system_workspace(),
                                own.root_role(),
                                own.boot_generation(),
                                buffer,
                                page,
                                &mut |request| {
                                    let mut start_refused = false;
                                    audit_persistence::call_raw_during_recovery(request, &mut |call| {
                                        execute_collecting(call, &mut count, &mut readiness, &mut start_refused)
                                    })
                                },
                            )
                        }
                        .unwrap_or_else(|_| fail_after_ready(7)),
                    );
                }
            }
            if let Some(state) = recovered.as_mut() {
                let progress = prefix(TrapCall::audit_stream_read_progress(
                    audit_stream_handle(),
                    own.boot_generation(),
                ));
                if progress.in_flight_cut != 0
                    || progress.cut.checked_sub(acknowledged)
                        != Some(u64::from(progress.delivered) + u64::from(progress.withdrawn))
                {
                    fail_after_ready(8);
                }
                let checkpoint = unsafe { invoke(TrapCall::audit_stream_read_boot_checkpoint(
                    audit_stream_handle(), own.boot_generation()).unwrap_or_else(|_| fail_after_ready(8))) }
                    .and_then(|result| shared::kernel_abi::BootCheckpointObservation::from_result_words(result.words)
                        .ok_or(KernelCallError::NonCanonicalSuccess))
                    .unwrap_or_else(|_| fail_after_ready(8));
                if checkpoint.acknowledged_cut != acknowledged { fail_after_ready(8); }
                let requested = checkpoint.cut;
                let boot_pending = checkpoint.pending();
                // Stop at the fixed business cut. Raw persistence and subsequent observations
                // are maintenance suffixes and cannot move this request's finish line.
                let closed = if boot_pending { progress.cut.min(requested) } else { progress.cut };
                // SAFETY: private records are fully initialized by Drain; the range ends within
                // the fixed spool and is never lent as RawStore's separate owner window.
                let selection = unsafe {
                    let records = core::slice::from_raw_parts_mut(
                        (spool_address() + HEADER_BYTES as u64)
                            as *mut [u8; INVOCATION_AUDIT_RECORD_BYTES],
                        count,
                    );
                    audit_persistence::select_prefix(records, acknowledged, closed)
                }
                .unwrap_or_else(|_| fail_after_ready(8));
                if let Some((cut, delivered)) = selection {
                    if cut - acknowledged >= shared::audit_checkpoint::MAX_RECORDS as u64
                        || boot_pending && cut == requested {
                        let session = match unsafe {
                            audit_persistence::preseal_session(
                                state.stream,
                                state.head,
                                buffer.unwrap(),
                                page,
                                &mut |request| raw_call(request, &mut count, &mut readiness),
                            )
                        } {
                            Ok(session) => session,
                            // The prefix is not sealed; after a known closed Start refusal the
                            // collector still owns these records, so observe again next loop.
                            Err(audit_persistence::Error::Source(RawCallError::StartRefused(
                                KernelStatus::WouldBlock,
                            ))) => continue,
                            Err(audit_persistence::Error::PhysicalCapacity) => {
                                fail_after_ready(11)
                            }
                            Err(_) => fail_after_ready(8),
                        };
                        let sealed = prefix(TrapCall::audit_stream_seal_prefix(
                            audit_stream_handle(),
                            own.boot_generation(),
                            cut,
                        ));
                        if sealed.cut != cut
                            || sealed.in_flight_cut != cut
                            || sealed.delivered as usize != delivered
                            || u64::from(sealed.delivered) + u64::from(sealed.withdrawn)
                                != cut - acknowledged
                        {
                            fail_after_ready(8);
                        }
                        let header = Header {
                            stream: state.stream,
                            previous: state.head.map(|head| head.reference()),
                            base_cut: acknowledged,
                            cut,
                            delivered: sealed.delivered,
                            withdrawn: sealed.withdrawn,
                        };
                        let committed = unsafe {
                            let bytes = core::slice::from_raw_parts_mut(
                                spool_address() as *mut u8,
                                HEADER_BYTES + delivered * INVOCATION_AUDIT_RECORD_BYTES,
                            );
                            let (header_bytes, records) = bytes.split_at_mut(HEADER_BYTES);
                            header
                                .encode_into(header_bytes.try_into().unwrap(), records)
                                .unwrap_or_else(|_| fail_after_ready(8));
                            audit_persistence::persist(
                                state.stream,
                                state.head,
                                session,
                                bytes,
                                buffer.unwrap(),
                                page,
                                &mut |request| raw_call(request, &mut count, &mut readiness),
                            )
                        }
                        .unwrap_or_else(|_| fail_after_ready(9));
                        if committed.prefix() != header {
                            fail_after_ready(9);
                        }
                        let ack = prefix(TrapCall::audit_stream_acknowledge_prefix(
                            audit_stream_handle(),
                            own.boot_generation(),
                            committed.prefix().cut,
                        ));
                        if ack.cut != cut
                            || ack.in_flight_cut != 0
                            || ack.delivered != sealed.delivered
                            || ack.withdrawn != sealed.withdrawn
                        {
                            fail_after_ready(10);
                        }
                        // Only the exact durable acknowledgement lets this owner retire its bytes.
                        // Later delivered records are sorted suffix and stay byte-identical.
                        unsafe {
                            let start = (spool_address() + HEADER_BYTES as u64) as *mut u8;
                            core::ptr::copy(
                                start.add(delivered * INVOCATION_AUDIT_RECORD_BYTES),
                                start,
                                (count - delivered) * INVOCATION_AUDIT_RECORD_BYTES,
                            );
                        }
                        count -= delivered;
                        acknowledged = cut;
                        state.head = Some(committed.head());
                        continue;
                    }
                }
            }
            let end = service_deadline(M1_AUDIT_IDLE_TICKS).unwrap_or_else(|_| fail_after_ready(5));
            let wait = TrapCall::wait_audit_stream_readable(audit_stream_handle(), readiness, end)
                .unwrap_or_else(|_| fail_after_ready(5));
            match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_audit_stream_call_success) {
                Ok(observation) => readiness = observation.readiness_sequence(),
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => {}
                Err(_) => fail_after_ready(5),
            }
        }
    }
    fn execute_collecting(
        call: TrapCall,
        count: &mut usize,
        readiness: &mut u64,
        start_refused: &mut bool,
    ) -> Result<KernelCallSuccess, KernelCallError> {
        let remaining = (AUDIT_SPOOL_RECORD_CAPACITY as usize)
            .checked_sub(*count)
            .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))?;
        // SAFETY: count includes every initialized record, including the sealed prefix. This
        // tail starts after that prefix and all retained records; a pending Raw invocation owns
        // only the separate raw page. The Raw transport never borrows this tail; synchronous
        // Drain copyout is its sole writer while the collecting callback lends it exclusively.
        let tail = unsafe {
            core::slice::from_raw_parts_mut(
                (spool_address() + HEADER_BYTES as u64 + *count as u64 * AUDIT_SPOOL_RECORD_BYTES)
                    as *mut [u8; INVOCATION_AUDIT_RECORD_BYTES],
                remaining,
            )
        };
        let mut drained = 0;
        let result = audit_persistence::invoke_collecting(
            call,
            tail,
            &mut drained,
            readiness,
            start_refused,
            &mut |call| unsafe { invoke(call) },
        );
        *count += drained;
        result
    }
    fn raw_call(
        request: shared::raw_store_service::RawStoreEndpointRequest,
        count: &mut usize,
        readiness: &mut u64,
    ) -> Result<shared::raw_store_service::RawStoreServiceReply, RawCallError> {
        let mut start_refused = false;
        audit_persistence::call_raw(request, &mut |call| {
            execute_collecting(call, count, readiness, &mut start_refused)
        })
    }
    fn prefix(call: Result<TrapCall, KernelStatus>) -> AuditStreamPrefixSuccess {
        call.map_err(KernelCallError::Kernel)
            .and_then(|call| unsafe { invoke(call) })
            .and_then(AuditStreamPrefixSuccess::from_call_success)
            .unwrap_or_else(|_| fail_after_ready(8))
    }
    fn raw_page() -> *mut u8 {
        let address: u64;
        unsafe {
            core::arch::asm!("lla {address}, {symbol}", address = out(reg) address,
            symbol = sym __scriptos_m1_audit_raw_start, options(nostack, nomem));
        }
        address as *mut u8
    }
}

#[cfg(all(target_os = "scriptos", not(feature = "m1-audit-durable")))]
fn collector_main(context: StartupContext<'static>) -> ! {
    let data = context.data();
    let header = data.header();
    if header.entry_contract != AUDIT_ENTRY_CONTRACT_ID
        || header.argv_count != 0
        || header.environment != StartupEnvironment::NoEnvironment
        || data.require_absent_provisioning().is_err()
    {
        fail_before_ready(1, KernelStatus::AbiRevisionMismatch);
    }
    let ready = TrapCall::boot_root_ready(audit_ready_contract_digest())
        .unwrap_or_else(|status| fail_before_ready(2, status));
    unsafe { invoke(ready) }
        .and_then(KernelCallSuccess::expect_empty)
        .unwrap_or_else(|error| fail_before_ready(2, failure_status(error)));

    let mut offset = 0u64;
    let mut readiness_sequence = 0u64;
    loop {
        let wait_for_record = if offset == AUDIT_SPOOL_BYTES {
            true
        } else {
            let end = offset
                .checked_add(AUDIT_SPOOL_RECORD_BYTES)
                .filter(|end| *end <= AUDIT_SPOOL_BYTES)
                .unwrap_or_else(|| fail_after_ready(3));
            let target = spool_address() + offset;
            let drain = TrapCall::audit_stream_drain(audit_stream_handle(), target)
                .unwrap_or_else(|_| fail_after_ready(4));
            // SAFETY: the linker-reserved private spool is live and writable. The checked end
            // bounds the fixed synchronous copy, and no Rust reference aliases this range.
            match unsafe { invoke(drain) }.and_then(AuditStreamDrainSuccess::from_call_success) {
                Ok(result) => {
                    if result.copied_bytes() != AUDIT_SPOOL_RECORD_BYTES {
                        fail_after_ready(4);
                    }
                    offset = end;
                    false
                }
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => true,
                Err(_) => fail_after_ready(4),
            }
        };
        if wait_for_record {
            let deadline = service_deadline(1_000_000).unwrap_or_else(|_| fail_after_ready(5));
            let wait = TrapCall::wait_audit_stream_readable(
                audit_stream_handle(),
                readiness_sequence,
                deadline,
            )
            .unwrap_or_else(|_| fail_after_ready(5));
            match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_audit_stream_call_success) {
                Ok(observation) => readiness_sequence = observation.readiness_sequence(),
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => {}
                Err(_) => fail_after_ready(5),
            }
        }
    }
}

#[cfg(target_os = "scriptos")]
fn spool_address() -> u64 {
    let address: u64;
    // SAFETY: materialize the linker symbol relative to PC, as for Entropy's private pages.
    // A Rust static address would introduce a GOT and violate the zero-file-byte spool contract.
    unsafe {
        core::arch::asm!(
            "lla {address}, {symbol}",
            address = out(reg) address,
            symbol = sym __scriptos_audit_spool_start,
            options(nostack, nomem)
        );
    }
    address
}

#[cfg(target_os = "scriptos")]
fn service_deadline(relative_ticks: u64) -> Result<AbsoluteDeadline, KernelCallError> {
    let call = TrapCall::clock_now(audit_boot_clock_handle()).map_err(KernelCallError::Kernel)?;
    unsafe { invoke(call) }
        .and_then(BootMonotonicInstant::from_call_success)?
        .checked_add_ticks(relative_ticks)
        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

#[cfg(target_os = "scriptos")]
fn failure_status(error: KernelCallError) -> KernelStatus {
    match error {
        KernelCallError::Kernel(status) => status,
        _ => KernelStatus::AbiRevisionMismatch,
    }
}

#[cfg(target_os = "scriptos")]
fn fail_before_ready(stage: u32, status: KernelStatus) -> ! {
    if let Ok(call) =
        TrapCall::boot_root_ready_failed(status as u32, audit_failure_digest(stage, status as u32))
    {
        let _ = unsafe { invoke(call) };
    }
    runtime_native::entry_contract_failure()
}

#[cfg(target_os = "scriptos")]
fn fail_after_ready(stage: u32) -> ! {
    let _ = unsafe {
        invoke(TrapCall::process_exit_declare(
            KernelStatus::WrongState as u32,
            stage,
        ))
    };
    runtime_native::entry_contract_failure()
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}
