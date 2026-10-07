//! D123/D124 decision-hart raw-slot startup orchestration.
//!
//! This module owns no policy, transport journal, source allocator, kernel allocator or handoff
//! state of its own. It only moves the existing typed authorities through their documented order.

use shared::boot_control::BOOT_CONTROL_RECORD_BYTES;
use shared::machine_generation::MachineGenerationManifest;

use crate::boot_block::BootBlockTransportError;
use crate::boot_kernel::{
    prepare_kernel_bootstrap, KernelBootstrapMachineProfile, KernelBootstrapMaterializationError,
};
use crate::boot_private_handoff::{BootPrivateHandoffOwner, BootPrivateHandoffOwnerError};
use crate::boot_reservation::{prepare_handoff_page, prepare_resident_arena, BootReservationError};
use crate::boot_store::{
    m1::{M1BootControlAuthority, M1BootSourceBufferSeal},
    AuthenticatedBootSlot, BootControlAuthority, BootMachinePolicy, BootReadTicket,
    BootSourceBufferSeal, BootSourceLeaseAuthority, BootStoreError, PolicyBoundBootStoreIo,
};

// QEMU virt exposes a 10MHz time CSR. This is one whole-attempt deadline, not a fresh allowance
// per request, so a device cannot retain bootstrap ownership indefinitely by making slow progress.
const QEMU_VIRT_BOOT_ATTEMPT_TIMEOUT_TICKS: u64 = 300_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RawBootError {
    Store(BootStoreError),
    Transport(BootBlockTransportError),
    Reservation(BootReservationError),
    Kernel(KernelBootstrapMaterializationError),
    Handoff(BootPrivateHandoffOwnerError),
    DeadlineExpired,
    CounterOverflow,
}

impl From<BootStoreError> for RawBootError {
    fn from(error: BootStoreError) -> Self {
        Self::Store(error)
    }
}

impl From<BootBlockTransportError> for RawBootError {
    fn from(error: BootBlockTransportError) -> Self {
        Self::Transport(error)
    }
}

impl From<BootReservationError> for RawBootError {
    fn from(error: BootReservationError) -> Self {
        Self::Reservation(error)
    }
}

impl From<KernelBootstrapMaterializationError> for RawBootError {
    fn from(error: KernelBootstrapMaterializationError) -> Self {
        Self::Kernel(error)
    }
}

impl From<BootPrivateHandoffOwnerError> for RawBootError {
    fn from(error: BootPrivateHandoffOwnerError) -> Self {
        Self::Handoff(error)
    }
}

pub(crate) fn start_formal_generation(manifest: MachineGenerationManifest<'static, '_>) -> ! {
    let started = crate::csr::read_time() as u64;
    match publish_formal_generation(manifest, started) {
        Ok(()) => {
            // Stable observation point for the raw-slot harness. This is deliberately emitted
            // after owner installation and before the formal-kernel transition; it is not an
            // authority, receipt, or digest input.
            crate::console::putstr(
                "[hivebase] formal raw-slot authenticated source + private owner installed; entering formal kernel\n",
            );
            crate::boot_private_handoff::enter_formal_kernel(|| check_deadline(started).is_ok())
        }
        Err(error) => {
            crate::console::putstr("[hivebase] formal raw-slot boot FAILED at ");
            crate::console::putstr(error.stage());
            crate::console::putstr("; authority retained fail-closed\n");
            crate::console::halt()
        }
    }
}

// Return all preparation scratch before the initial-entry path publishes a local owner.
#[inline(never)]
fn publish_formal_generation(
    manifest: MachineGenerationManifest<'static, '_>,
    started: u64,
) -> Result<(), RawBootError> {
    let source = acquire_authenticated_source(manifest, started)?;
    check_deadline(started)?;
    if source.current_m1_source().is_some() {
        BootPrivateHandoffOwner::prepare_m1_and_install(source, manifest)?;
        check_deadline(started)?;
        return Ok(());
    }
    let presentation = source
        .current_presentation()
        .ok_or(RawBootError::Store(BootStoreError::InvalidSourceSeal))?;
    let decision_hart =
        u64::try_from(crate::mp::init_hart_id()).map_err(|_| RawBootError::CounterOverflow)?;
    let profile = KernelBootstrapMachineProfile::qemu_virt_m1_system_boot(
        presentation.machine_policy_digest(),
        decision_hart,
        manifest
            .kernel_bootstrap_profile()
            .ok_or(RawBootError::Store(BootStoreError::InvalidPolicy))?,
        manifest.kernel_device_aperture(),
    )?;
    check_deadline(started)?;
    let page = prepare_handoff_page(profile.workspace())?;
    let kernel = {
        let source_view = source
            .kernel_materialization_source()
            .ok_or(RawBootError::Store(BootStoreError::InvalidSourceSeal))?;
        let prepared = prepare_kernel_bootstrap(&source_view, profile)?;
        crate::boot_kernel::materialize_kernel_bootstrap(prepared, &page)?
    };
    check_deadline(started)?;
    let resident = prepare_resident_arena(profile.workspace())?;
    BootPrivateHandoffOwner::prepare_and_install(page, source, kernel, resident, manifest)?;
    check_deadline(started)?;
    Ok(())
}

// Keep transport/authentication temporaries out of the later kernel-owner publication frame.
// Both stages run on the same bounded HS boot stack, but their scratch lifetimes do not overlap.
#[inline(never)]
fn acquire_authenticated_source(
    manifest: MachineGenerationManifest<'static, '_>,
    started: u64,
) -> Result<BootSourceLeaseAuthority, RawBootError> {
    check_deadline(started)?;
    let policy = if manifest.m1_boot_topology().is_some() {
        BootMachinePolicy::from_m1_manifest(manifest)?
    } else {
        BootMachinePolicy::from_manifest(manifest)?
    };
    let adapter = crate::device::activate_protected_boot_block(policy.block_resource_digest())?;
    let admitted = policy.admit_device(adapter.resource_fact())?;
    let mut io = match PolicyBoundBootStoreIo::new(admitted, adapter) {
        Ok(io) => io,
        Err((error, adapter)) => {
            drop(adapter);
            return Err(error.into());
        }
    };
    check_deadline(started)?;

    if policy.is_m1() {
        return acquire_m1_authenticated_source(policy, admitted, &mut io, started);
    }

    let mut control_pages = [[0u8; BOOT_CONTROL_RECORD_BYTES]; 2];
    for page in 0..control_pages.len() {
        let ticket = io.begin_control_page_read(page as u8)?;
        wait_read(&mut io, &ticket, started)?;
        io.finish_fixed_read(ticket, &mut control_pages[page])?;
    }
    let mut control =
        BootControlAuthority::recover(admitted, &control_pages[0], &control_pages[1])?;

    let mut authenticated = [None; 2];
    for physical_slot in 0..authenticated.len() {
        let mut header = [0u8; BOOT_CONTROL_RECORD_BYTES];
        let ticket = io.begin_slot_header_read(physical_slot as u8)?;
        wait_read(&mut io, &ticket, started)?;
        io.finish_fixed_read(ticket, &mut header)?;
        authenticated[physical_slot] =
            authenticate_optional_header(&control, physical_slot as u8, &header)?;
    }

    let prepared = control.prepare_boot_attempt(authenticated)?;
    // Source capacity must exist before durable InFlight, but payload bytes remain unreadable until
    // that exact attempt has passed the WRITE+FLUSH linearization point.
    let mut source = io.reserve_selected_source(&prepared)?;
    let mut commit = control.begin_boot_attempt_commit(prepared, &mut io)?;
    let committed = loop {
        check_deadline(started)?;
        if let Some(committed) = control.poll_boot_attempt_commit(&mut commit, &mut io)? {
            break committed;
        }
        core::hint::spin_loop();
    };

    let mut source_offset = 0u64;
    let source_bytes =
        u64::try_from(source.visible_bytes()).map_err(|_| RawBootError::CounterOverflow)?;
    let mut scratch = [0u8; BOOT_CONTROL_RECORD_BYTES];
    while source_offset < source_bytes {
        let ticket = io.begin_selected_payload_read(committed, &source, source_offset)?;
        wait_read(&mut io, &ticket, started)?;
        let copied =
            io.finish_selected_payload_read(ticket, committed, &mut source, &mut scratch)?;
        if copied == 0 {
            return Err(RawBootError::Store(BootStoreError::BootIoFailed));
        }
        source_offset = source_offset
            .checked_add(u64::from(copied))
            .ok_or(RawBootError::CounterOverflow)?;
    }
    if source_offset != source_bytes {
        return Err(RawBootError::Store(BootStoreError::BootIoFailed));
    }

    let verified = control.verify_committed_payload(committed, &source)?;
    check_deadline(started)?;
    io.begin_quiesce()?;
    let quiesced = io.finish_quiesce()?;
    check_deadline(started)?;
    let seal = BootSourceBufferSeal::from_quiesced_reader(quiesced, verified, source)
        .map_err(|(error, _quiesced, _source)| RawBootError::Store(error))?;
    let mut authority = BootSourceLeaseAuthority::new(policy.block_resource_digest())
        .ok_or(RawBootError::Store(BootStoreError::InvalidSourceSeal))?;
    authority
        .mint(committed, seal)
        .map_err(|(error, _seal)| RawBootError::Store(error))?;
    check_deadline(started)?;
    Ok(authority)
}

#[inline(never)]
fn acquire_m1_authenticated_source<'keys>(
    policy: BootMachinePolicy<'keys>,
    admitted: crate::boot_store::AdmittedBootMachinePolicy<'keys>,
    io: &mut PolicyBoundBootStoreIo<'keys>,
    started: u64,
) -> Result<BootSourceLeaseAuthority, RawBootError> {
    let mut control_pages = [[0u8; BOOT_CONTROL_RECORD_BYTES]; 2];
    for (page, destination) in control_pages.iter_mut().enumerate() {
        let ticket = io.begin_control_page_read(page as u8)?;
        wait_read(io, &ticket, started)?;
        io.finish_fixed_read(ticket, destination)?;
    }
    let mut control =
        M1BootControlAuthority::recover(admitted, &control_pages[0], &control_pages[1])?;

    let mut authenticated = [None; 2];
    for (physical_slot, output) in authenticated.iter_mut().enumerate() {
        let mut header = [0u8; BOOT_CONTROL_RECORD_BYTES];
        let ticket = io.begin_slot_header_read(physical_slot as u8)?;
        wait_read(io, &ticket, started)?;
        io.finish_fixed_read(ticket, &mut header)?;
        *output = match control.authenticate_slot_header(physical_slot as u8, &header) {
            Ok(slot) => Some(slot),
            Err(BootStoreError::SlotAuthenticationFailed) => None,
            Err(error) => return Err(error.into()),
        };
    }

    let prepared = control.prepare_boot_attempt(authenticated)?;
    // Allocate the exact source envelope before durable InFlight. Payload stays private until
    // WRITE and the matching same-queue FLUSH produce the committed attempt.
    let mut source = control.reserve_selected_source(&prepared, io)?;
    let mut commit = control.begin_boot_attempt_commit(prepared, io)?;
    let committed = loop {
        check_deadline(started)?;
        if let Some(committed) = control.poll_boot_attempt_commit(&mut commit, io)? {
            break committed;
        }
        core::hint::spin_loop();
    };

    let source_bytes =
        u64::try_from(source.visible_bytes()).map_err(|_| RawBootError::CounterOverflow)?;
    let mut source_offset = 0u64;
    let mut scratch = [0u8; BOOT_CONTROL_RECORD_BYTES];
    while source_offset < source_bytes {
        let ticket = control.begin_selected_payload_read(committed, io, &source, source_offset)?;
        wait_read(io, &ticket, started)?;
        let copied = control.finish_selected_payload_read(
            ticket,
            committed,
            io,
            &mut source,
            &mut scratch,
        )?;
        if copied == 0 {
            return Err(RawBootError::Store(BootStoreError::BootIoFailed));
        }
        source_offset = source_offset
            .checked_add(u64::from(copied))
            .ok_or(RawBootError::CounterOverflow)?;
    }
    if source_offset != source_bytes {
        return Err(RawBootError::Store(BootStoreError::BootIoFailed));
    }

    control.verify_committed_payload_bytes(committed, source.prepared_bytes())?;
    check_deadline(started)?;
    io.begin_quiesce()?;
    let quiesced = io.finish_quiesce()?;
    check_deadline(started)?;
    let seal = M1BootSourceBufferSeal::from_quiesced_reader(&control, committed, quiesced, source)
        .map_err(|(error, _quiesced, _source)| RawBootError::Store(error))?;

    let mut authority = BootSourceLeaseAuthority::new(policy.block_resource_digest())
        .ok_or(RawBootError::Store(BootStoreError::InvalidSourceSeal))?;
    authority
        .retain_m1_source(seal)
        .map_err(|(error, _seal)| RawBootError::Store(error))?;
    check_deadline(started)?;
    Ok(authority)
}

fn authenticate_optional_header(
    control: &BootControlAuthority<'_>,
    physical_slot: u8,
    header: &[u8; BOOT_CONTROL_RECORD_BYTES],
) -> Result<Option<AuthenticatedBootSlot>, RawBootError> {
    match control.authenticate_slot_header(physical_slot, header) {
        Ok(slot) => Ok(Some(slot)),
        Err(BootStoreError::SlotAuthenticationFailed) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn wait_read(
    io: &mut PolicyBoundBootStoreIo<'_>,
    ticket: &BootReadTicket,
    started: u64,
) -> Result<(), RawBootError> {
    loop {
        check_deadline(started)?;
        if io.poll_read(ticket)? {
            return check_deadline(started);
        }
        core::hint::spin_loop();
    }
}

fn check_deadline(started: u64) -> Result<(), RawBootError> {
    if (crate::csr::read_time() as u64).wrapping_sub(started)
        >= QEMU_VIRT_BOOT_ATTEMPT_TIMEOUT_TICKS
    {
        Err(RawBootError::DeadlineExpired)
    } else {
        Ok(())
    }
}

impl RawBootError {
    const fn stage(self) -> &'static str {
        match self {
            Self::Store(_) => "protected-store",
            Self::Transport(_) => "boot-block-transport",
            Self::Reservation(_) => "boot-reservation",
            Self::Kernel(_) => "kernel-materialization",
            Self::Handoff(_) => "private-handoff",
            Self::DeadlineExpired => "attempt-deadline",
            Self::CounterOverflow => "counter-conversion",
        }
    }
}
