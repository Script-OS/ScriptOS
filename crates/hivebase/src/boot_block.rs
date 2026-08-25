//! D124 modern-only VirtIO MMIO boot block transport.
//!
//! This module owns transport/config negotiation, not device selection, boot policy, storage
//! layout or DMA-memory allocation.  The caller must obtain one exact resource from D121/D123 and
//! pass queue addresses backed by an already pinned boot reservation.  Version 1 legacy registers
//! are intentionally absent.

#![allow(dead_code)]

use core::ptr::NonNull;
#[cfg(not(target_arch = "riscv64"))]
use core::sync::atomic::{compiler_fence, Ordering};
use shared::device_gateway::PhysicalDeviceId;

use crate::boot_reservation::{
    BootQueueReservation, BootReservationError, BOOT_QUEUE_VISIBLE_BYTES,
};
use crate::boot_store::{
    AuthorizedBootControlFlush, AuthorizedBootControlWrite, AuthorizedBootRead,
};

const VIRTIO_MMIO_MAGIC: u32 = 0x7472_6976;
const VIRTIO_MMIO_VERSION_MODERN: u32 = 2;
const VIRTIO_DEVICE_BLOCK: u32 = 2;

const REG_MAGIC_VALUE: u32 = 0x000;
const REG_VERSION: u32 = 0x004;
const REG_DEVICE_ID: u32 = 0x008;
const REG_VENDOR_ID: u32 = 0x00c;
const REG_DEVICE_FEATURES: u32 = 0x010;
const REG_DEVICE_FEATURES_SEL: u32 = 0x014;
const REG_DRIVER_FEATURES: u32 = 0x020;
const REG_DRIVER_FEATURES_SEL: u32 = 0x024;
const REG_QUEUE_SEL: u32 = 0x030;
const REG_QUEUE_NUM_MAX: u32 = 0x034;
const REG_QUEUE_NUM: u32 = 0x038;
const REG_QUEUE_READY: u32 = 0x044;
const REG_QUEUE_NOTIFY: u32 = 0x050;
const REG_INTERRUPT_STATUS: u32 = 0x060;
const REG_INTERRUPT_ACK: u32 = 0x064;
const REG_STATUS: u32 = 0x070;
const REG_QUEUE_DESC_LOW: u32 = 0x080;
const REG_QUEUE_DESC_HIGH: u32 = 0x084;
const REG_QUEUE_DRIVER_LOW: u32 = 0x090;
const REG_QUEUE_DRIVER_HIGH: u32 = 0x094;
const REG_QUEUE_DEVICE_LOW: u32 = 0x0a0;
const REG_QUEUE_DEVICE_HIGH: u32 = 0x0a4;
const REG_CONFIG_GENERATION: u32 = 0x0fc;
const REG_CONFIG_CAPACITY_LOW: u32 = 0x100;
const REG_CONFIG_CAPACITY_HIGH: u32 = 0x104;
const REG_CONFIG_BLOCK_SIZE: u32 = 0x114;
const REQUIRED_MMIO_BYTES: u64 = 0x118;

const STATUS_ACKNOWLEDGE: u32 = 1;
const STATUS_DRIVER: u32 = 2;
const STATUS_DRIVER_OK: u32 = 4;
const STATUS_FEATURES_OK: u32 = 8;
const STATUS_DEVICE_NEEDS_RESET: u32 = 64;
const STATUS_FAILED: u32 = 128;

const VIRTIO_BLK_F_RO: u64 = 1 << 5;
const VIRTIO_BLK_F_BLK_SIZE: u64 = 1 << 6;
const VIRTIO_BLK_F_FLUSH: u64 = 1 << 9;
const VIRTIO_F_VERSION_1: u64 = 1 << 32;
const REQUIRED_FEATURES: u64 = VIRTIO_F_VERSION_1 | VIRTIO_BLK_F_BLK_SIZE | VIRTIO_BLK_F_FLUSH;

pub(crate) const BOOT_VIRTQUEUE_SIZE: u32 = 8;
const BOOT_DESC_BYTES: u64 = BOOT_VIRTQUEUE_SIZE as u64 * 16;
// Modern split-ring allocation always reserves the trailing event field even when EVENT_IDX is not
// negotiated; in that case the field is ignored rather than omitted (VirtIO 1.4 section 2.7).
const BOOT_DRIVER_RING_BYTES: u64 = 6 + BOOT_VIRTQUEUE_SIZE as u64 * 2;
const BOOT_DEVICE_RING_BYTES: u64 = 6 + BOOT_VIRTQUEUE_SIZE as u64 * 8;
const BOOT_DESC_OFFSET: u64 = 0x000;
const BOOT_DRIVER_RING_OFFSET: u64 = 0x080;
const BOOT_DEVICE_RING_OFFSET: u64 = 0x098;
const BOOT_REQUEST_HEADER_OFFSET: u64 = 0x0e0;
const BOOT_REQUEST_STATUS_OFFSET: u64 = 0x0f0;
const BOOT_BOUNCE_OFFSET: u64 = 0x200;
const BOOT_REQUEST_HEADER_BYTES: u64 = 16;
const BOOT_REQUEST_STATUS_BYTES: u64 = 1;
const BOOT_BOUNCE_BYTES: usize = 4096;
pub(crate) const BOOT_VIRTQUEUE_RESERVATION_BYTES: u64 = BOOT_QUEUE_VISIBLE_BYTES as u64;
const _: () = {
    assert!(BOOT_DESC_OFFSET + BOOT_DESC_BYTES <= BOOT_DRIVER_RING_OFFSET);
    assert!(BOOT_DRIVER_RING_OFFSET + BOOT_DRIVER_RING_BYTES <= BOOT_DEVICE_RING_OFFSET);
    assert!(BOOT_DEVICE_RING_OFFSET + BOOT_DEVICE_RING_BYTES <= BOOT_REQUEST_HEADER_OFFSET);
    assert!(BOOT_REQUEST_HEADER_OFFSET + BOOT_REQUEST_HEADER_BYTES <= BOOT_REQUEST_STATUS_OFFSET);
    assert!(BOOT_REQUEST_STATUS_OFFSET + BOOT_REQUEST_STATUS_BYTES <= BOOT_BOUNCE_OFFSET);
    assert!(BOOT_BOUNCE_OFFSET + BOOT_BOUNCE_BYTES as u64 <= BOOT_VIRTQUEUE_RESERVATION_BYTES);
};
const RESET_POLL_LIMIT: usize = 64;
const CONFIG_SNAPSHOT_LIMIT: usize = 8;

const VIRTQ_DESC_F_NEXT: u16 = 1;
const VIRTQ_DESC_F_WRITE: u16 = 2;
const VIRTIO_BLK_T_IN: u32 = 0;
const VIRTIO_BLK_T_OUT: u32 = 1;
const VIRTIO_BLK_T_FLUSH: u32 = 4;
const VIRTIO_BLK_S_OK: u8 = 0;
const VIRTIO_BLK_S_IOERR: u8 = 1;
const VIRTIO_BLK_S_UNSUPP: u8 = 2;
const VIRTIO_BLK_S_SENTINEL: u8 = u8::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootBlockTransportError {
    InvalidMmioResource,
    DeviceResetFailed,
    WrongMagic,
    UnsupportedTransportVersion,
    WrongDevice,
    MissingRequiredFeature,
    ReadOnlyDevice,
    FeatureNegotiationRejected,
    QueueAlreadyActive,
    QueueTooSmall,
    QueueActivationFailed,
    UnstableConfiguration,
    InvalidBlockGeometry,
    CapacityOverflow,
    DriverActivationFailed,
    TransportFailed,
    ResourceBusy,
    BootMemoryExhausted,
    BootMemoryQuarantined,
    InvalidRequest,
    RequestOutOfRange,
    RequestIdExhausted,
    RequestJournalFaulted,
    CompletionMismatch,
    DeviceIoError,
    UnsupportedRequest,
    QuiesceIncomplete,
    InterruptClosureFailed,
}

pub(crate) trait VirtioMmioRegisters {
    fn read32(&mut self, offset: u32) -> u32;
    fn write32(&mut self, offset: u32, value: u32);
}

/// Volatile access to one exact D121 MMIO byte resource.  It does not own or grant the resource;
/// construction remains unsafe until the device authority has proved exclusive bootstrap
/// ownership of this range.
pub(crate) struct VolatileVirtioMmio {
    base: *mut u8,
}

impl VolatileVirtioMmio {
    /// # Safety
    ///
    /// `base..base+bytes` must be the exact live D121 resource selected by D123, mapped writable
    /// in HiveBase, and exclusively owned for the entire returned value's lifetime.
    pub(crate) unsafe fn from_exact_resource(base: u64, bytes: u64) -> Option<Self> {
        if base == 0
            || base % 4 != 0
            || bytes < REQUIRED_MMIO_BYTES
            || base.checked_add(bytes).is_none()
        {
            return None;
        }
        let end = base.checked_add(bytes)?;
        let base = usize::try_from(base).ok()?;
        usize::try_from(end).ok()?;
        Some(Self {
            base: base as *mut u8,
        })
    }
}

impl VirtioMmioRegisters for VolatileVirtioMmio {
    fn read32(&mut self, offset: u32) -> u32 {
        device_fence();
        // SAFETY: the constructor bounds the exact mapping through the last offset used by this
        // module; all call sites use aligned constants in that range.
        let value =
            unsafe { core::ptr::read_volatile(self.base.add(offset as usize) as *const u32) };
        device_fence();
        value
    }

    fn write32(&mut self, offset: u32, value: u32) {
        device_fence();
        // SAFETY: same exact-resource and aligned-offset argument as `read32`.
        unsafe { core::ptr::write_volatile(self.base.add(offset as usize) as *mut u32, value) };
        device_fence();
    }
}

/// One exact, fixed-size queue/request/bounce reservation. CPU and device addresses are kept
/// distinct: QEMU M1 currently supplies a coherent HPA-backed mapping, but the request engine never
/// infers identity mapping. Moving this token into the adapter retains the pinned lifetime proof
/// until reset/quiesce; there is no legacy three-address constructor.
#[derive(Debug)]
pub(crate) struct BootVirtqueueMemory {
    cpu_base: NonNull<u8>,
    device_base: u64,
    reservation_epoch: u64,
    owner: Option<BootQueueReservation>,
}

impl BootVirtqueueMemory {
    /// Consume the only production reservation token. CPU and device mappings are separate facts
    /// even when the current QEMU HS-Bare profile gives them the same numeric base.
    pub(crate) fn from_boot_reservation(reservation: BootQueueReservation) -> Self {
        Self {
            cpu_base: reservation.cpu_base(),
            device_base: reservation.device_base(),
            reservation_epoch: reservation.epoch(),
            owner: Some(reservation),
        }
    }

    #[cfg(test)]
    unsafe fn from_test_reservation(
        cpu_base: *mut u8,
        device_base: u64,
        reservation_bytes: u64,
        reservation_epoch: u64,
    ) -> Option<Self> {
        let cpu_base = NonNull::new(cpu_base)?;
        let cpu_start = cpu_base.as_ptr() as usize;
        if reservation_epoch == 0
            || reservation_bytes != BOOT_VIRTQUEUE_RESERVATION_BYTES
            || cpu_start % 4096 != 0
            || device_base == 0
            || device_base % 4096 != 0
            || cpu_start
                .checked_add(BOOT_VIRTQUEUE_RESERVATION_BYTES as usize)
                .is_none()
            || device_base
                .checked_add(BOOT_VIRTQUEUE_RESERVATION_BYTES)
                .is_none()
        {
            return None;
        }
        Some(Self {
            cpu_base,
            device_base,
            reservation_epoch,
            owner: None,
        })
    }

    pub(crate) const fn reservation_epoch(&self) -> u64 {
        self.reservation_epoch
    }

    fn commit_live(&mut self) -> Result<(), BootBlockTransportError> {
        match self.owner.as_mut() {
            Some(owner) => owner
                .commit_live()
                .map_err(boot_reservation_transport_error),
            None => Ok(()),
        }
    }

    fn close_after_reset(&mut self) -> Result<(), BootBlockTransportError> {
        match self.owner.as_mut() {
            Some(owner) => match owner.close_after_reset() {
                Ok(()) => Ok(()),
                Err(_) => {
                    let _ = owner.quarantine();
                    Err(BootBlockTransportError::BootMemoryQuarantined)
                }
            },
            None => Ok(()),
        }
    }

    fn abort_unexposed(&mut self) -> Result<(), BootBlockTransportError> {
        match self.owner.as_mut() {
            Some(owner) => match owner.abort_unexposed() {
                Ok(()) => Ok(()),
                Err(_) => {
                    let _ = owner.quarantine();
                    Err(BootBlockTransportError::BootMemoryQuarantined)
                }
            },
            None => Ok(()),
        }
    }

    fn quarantine(&mut self) {
        if let Some(owner) = self.owner.as_mut() {
            let _ = owner.quarantine();
        }
    }

    const fn descriptor_table_address(&self) -> u64 {
        self.device_base + BOOT_DESC_OFFSET
    }

    const fn driver_ring_address(&self) -> u64 {
        self.device_base + BOOT_DRIVER_RING_OFFSET
    }

    const fn device_ring_address(&self) -> u64 {
        self.device_base + BOOT_DEVICE_RING_OFFSET
    }

    const fn request_header_address(&self) -> u64 {
        self.device_base + BOOT_REQUEST_HEADER_OFFSET
    }

    const fn request_status_address(&self) -> u64 {
        self.device_base + BOOT_REQUEST_STATUS_OFFSET
    }

    const fn bounce_address(&self) -> u64 {
        self.device_base + BOOT_BOUNCE_OFFSET
    }

    fn initialize_for_activation(&mut self) {
        // The transport has already completed reset before this runs, so no device can still own a
        // write path into this reservation. Zeroing also establishes the required ring flags/idx.
        unsafe {
            core::ptr::write_bytes(
                self.cpu_base.as_ptr(),
                0,
                BOOT_VIRTQUEUE_RESERVATION_BYTES as usize,
            );
        }
        dma_release_fence();
    }

    unsafe fn pointer_at(&self, offset: u64) -> *mut u8 {
        self.cpu_base.as_ptr().add(offset as usize)
    }

    fn write_u8(&mut self, offset: u64, value: u8) {
        unsafe { core::ptr::write_volatile(self.pointer_at(offset), value) }
    }

    fn read_u8(&self, offset: u64) -> u8 {
        unsafe { core::ptr::read_volatile(self.pointer_at(offset)) }
    }

    fn write_u16(&mut self, offset: u64, value: u16) {
        debug_assert_eq!(offset % 2, 0);
        unsafe { core::ptr::write_volatile(self.pointer_at(offset) as *mut u16, value.to_le()) }
    }

    fn read_u16(&self, offset: u64) -> u16 {
        debug_assert_eq!(offset % 2, 0);
        u16::from_le(unsafe { core::ptr::read_volatile(self.pointer_at(offset) as *const u16) })
    }

    fn write_u32(&mut self, offset: u64, value: u32) {
        debug_assert_eq!(offset % 4, 0);
        unsafe { core::ptr::write_volatile(self.pointer_at(offset) as *mut u32, value.to_le()) }
    }

    fn read_u32(&self, offset: u64) -> u32 {
        debug_assert_eq!(offset % 4, 0);
        u32::from_le(unsafe { core::ptr::read_volatile(self.pointer_at(offset) as *const u32) })
    }

    fn write_u64(&mut self, offset: u64, value: u64) {
        debug_assert_eq!(offset % 8, 0);
        unsafe { core::ptr::write_volatile(self.pointer_at(offset) as *mut u64, value.to_le()) }
    }

    fn copy_to_bounce(&mut self, source: &[u8]) {
        unsafe {
            core::ptr::copy_nonoverlapping(
                source.as_ptr(),
                self.pointer_at(BOOT_BOUNCE_OFFSET),
                source.len(),
            );
        }
    }

    fn copy_from_bounce(&self, destination: &mut [u8]) {
        unsafe {
            core::ptr::copy_nonoverlapping(
                self.pointer_at(BOOT_BOUNCE_OFFSET),
                destination.as_mut_ptr(),
                destination.len(),
            );
        }
    }
}

/// Immutable fact produced only after modern feature negotiation, a stable config snapshot and
/// queue/DRIVER_OK activation all succeed.  It is an observation, not MMIO or DMA authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootBlockResourceFact {
    resource_digest: [u8; 32],
    physical_device: PhysicalDeviceId,
    resource_revision: u64,
    vendor_id: u32,
    offered_features: u64,
    queue_size_max: u32,
    logical_block_bytes: u32,
    capacity_sectors: u64,
    capacity_blocks: u64,
}

impl BootBlockResourceFact {
    pub(crate) const fn resource_digest(self) -> [u8; 32] {
        self.resource_digest
    }

    pub(crate) const fn physical_device(self) -> PhysicalDeviceId {
        self.physical_device
    }

    pub(crate) const fn resource_revision(self) -> u64 {
        self.resource_revision
    }

    pub(crate) const fn vendor_id(self) -> u32 {
        self.vendor_id
    }

    pub(crate) const fn offered_features(self) -> u64 {
        self.offered_features
    }

    pub(crate) const fn negotiated_features(self) -> u64 {
        REQUIRED_FEATURES
    }

    pub(crate) const fn queue_size(self) -> u32 {
        BOOT_VIRTQUEUE_SIZE
    }

    pub(crate) const fn queue_size_max(self) -> u32 {
        self.queue_size_max
    }

    pub(crate) const fn logical_block_bytes(self) -> u32 {
        self.logical_block_bytes
    }

    pub(crate) const fn capacity_sectors(self) -> u64 {
        self.capacity_sectors
    }

    pub(crate) const fn capacity_blocks(self) -> u64 {
        self.capacity_blocks
    }

    #[cfg(test)]
    pub(crate) const fn for_test(
        resource_digest: [u8; 32],
        logical_block_bytes: u32,
        capacity_blocks: u64,
    ) -> Self {
        Self {
            resource_digest,
            physical_device: match PhysicalDeviceId::new(0, 1) {
                Some(device) => device,
                None => unreachable!(),
            },
            resource_revision: 1,
            vendor_id: 1,
            offered_features: REQUIRED_FEATURES,
            queue_size_max: BOOT_VIRTQUEUE_SIZE,
            logical_block_bytes,
            capacity_sectors: capacity_blocks * (logical_block_bytes as u64 / 512),
            capacity_blocks,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootBlockRequestKind {
    Read,
    Write,
    Flush,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BootBlockRequestRecord {
    request_id: u64,
    kind: BootBlockRequestKind,
    logical_lba: u64,
    logical_blocks: u32,
    byte_len: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootBlockRequestState {
    Idle,
    Pending(BootBlockRequestRecord),
    Completed(BootBlockRequestRecord),
    Faulted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootBlockCompletion {
    request_id: u64,
    queue_reservation_epoch: u64,
    kind: BootBlockRequestKind,
    logical_lba: u64,
    logical_blocks: u32,
    transferred_bytes: u32,
}

impl BootBlockCompletion {
    pub(crate) const fn request_id(self) -> u64 {
        self.request_id
    }

    pub(crate) const fn queue_reservation_epoch(self) -> u64 {
        self.queue_reservation_epoch
    }

    pub(crate) const fn kind(self) -> BootBlockRequestKind {
        self.kind
    }

    pub(crate) const fn logical_lba(self) -> u64 {
        self.logical_lba
    }

    pub(crate) const fn logical_blocks(self) -> u32 {
        self.logical_blocks
    }

    pub(crate) const fn transferred_bytes(self) -> u32 {
        self.transferred_bytes
    }

    #[cfg(test)]
    pub(crate) const fn for_test(
        request_id: u64,
        queue_reservation_epoch: u64,
        kind: BootBlockRequestKind,
        logical_lba: u64,
        logical_blocks: u32,
        transferred_bytes: u32,
    ) -> Self {
        Self {
            request_id,
            queue_reservation_epoch,
            kind,
            logical_lba,
            logical_blocks,
            transferred_bytes,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootBlockPoll {
    Pending,
    Completed(BootBlockCompletion),
}

/// Exact transport-local closure proposal produced after the request journal is empty, reset has
/// been observed, QueueReady is zero and the polling-only interrupt path is clear. Queue backing
/// remains owned until physical-device authority preflights this proposal; only the later
/// infallible joint commit may turn it into a handoff receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootBlockQuiesceFact {
    resource: BootBlockResourceFact,
    queue_reservation_epoch: u64,
    last_retired_request_id: u64,
}

impl BootBlockQuiesceFact {
    pub(crate) const fn resource(self) -> BootBlockResourceFact {
        self.resource
    }

    pub(crate) const fn queue_reservation_epoch(self) -> u64 {
        self.queue_reservation_epoch
    }

    pub(crate) const fn last_retired_request_id(self) -> u64 {
        self.last_retired_request_id
    }

    #[cfg(test)]
    pub(crate) const fn for_test(
        resource: BootBlockResourceFact,
        queue_reservation_epoch: u64,
        last_retired_request_id: u64,
    ) -> Self {
        Self {
            resource,
            queue_reservation_epoch,
            last_retired_request_id,
        }
    }
}

/// Live queue ownership. Dropping only attempts a transport reset; the enclosing physical-device
/// owner must remain owned/quarantined. Callers needing a quiesce receipt must use the
/// request-aware closure path rather than treating Drop as proof.
#[must_use = "a live boot queue must be explicitly quiesced or retained by its owner"]
pub(crate) struct ReadyModernVirtioBlock<R: VirtioMmioRegisters> {
    registers: Option<R>,
    resource: BootBlockResourceFact,
    queue: BootVirtqueueMemory,
    next_request_id: u64,
    available_index: u16,
    last_used_index: u16,
    request_state: BootBlockRequestState,
    accepting_requests: bool,
    reset_complete: bool,
}

impl<R: VirtioMmioRegisters> ReadyModernVirtioBlock<R> {
    pub(crate) const fn resource_fact(&self) -> BootBlockResourceFact {
        self.resource
    }

    pub(crate) const fn queue_reservation_epoch(&self) -> u64 {
        self.queue.reservation_epoch()
    }

    pub(crate) fn submit_authorized_read(
        &mut self,
        authorized: &AuthorizedBootRead,
    ) -> Result<u64, BootBlockTransportError> {
        self.submit_read(authorized.logical_lba(), authorized.logical_blocks())
    }

    pub(crate) fn submit_authorized_control_write(
        &mut self,
        authorized: &AuthorizedBootControlWrite<'_>,
    ) -> Result<u64, BootBlockTransportError> {
        let block_bytes = self.resource.logical_block_bytes as usize;
        if usize::try_from(authorized.logical_blocks())
            .ok()
            .and_then(|blocks| blocks.checked_mul(block_bytes))
            != Some(authorized.page().len())
        {
            return Err(BootBlockTransportError::InvalidRequest);
        }
        self.submit_write(authorized.logical_lba(), authorized.page())
    }

    pub(crate) fn submit_authorized_control_flush(
        &mut self,
        _authorized: &AuthorizedBootControlFlush,
    ) -> Result<u64, BootBlockTransportError> {
        self.submit_flush()
    }

    fn submit_read(
        &mut self,
        logical_lba: u64,
        logical_blocks: u32,
    ) -> Result<u64, BootBlockTransportError> {
        self.submit_request(
            BootBlockRequestKind::Read,
            logical_lba,
            logical_blocks,
            None,
        )
    }

    fn submit_write(
        &mut self,
        logical_lba: u64,
        data: &[u8],
    ) -> Result<u64, BootBlockTransportError> {
        let block_bytes = self.resource.logical_block_bytes as usize;
        if data.is_empty() || data.len() % block_bytes != 0 {
            return Err(BootBlockTransportError::InvalidRequest);
        }
        let logical_blocks = u32::try_from(data.len() / block_bytes)
            .map_err(|_| BootBlockTransportError::InvalidRequest)?;
        self.submit_request(
            BootBlockRequestKind::Write,
            logical_lba,
            logical_blocks,
            Some(data),
        )
    }

    fn submit_flush(&mut self) -> Result<u64, BootBlockTransportError> {
        self.submit_request(BootBlockRequestKind::Flush, 0, 0, None)
    }

    /// Observe at most one used entry. This method never waits: platform policy may call it from a
    /// timer-deadline polling loop or after an IRQ wake without changing the journal state machine.
    pub(crate) fn poll_completion(
        &mut self,
        request_id: u64,
    ) -> Result<BootBlockPoll, BootBlockTransportError> {
        if self.reset_complete {
            return Err(BootBlockTransportError::RequestJournalFaulted);
        }
        let request = match self.request_state {
            BootBlockRequestState::Pending(request) if request.request_id == request_id => request,
            BootBlockRequestState::Completed(request) if request.request_id == request_id => {
                return Ok(BootBlockPoll::Completed(self.completion_for(request)));
            }
            BootBlockRequestState::Pending(_) | BootBlockRequestState::Completed(_) => {
                return Err(BootBlockTransportError::InvalidRequest);
            }
            BootBlockRequestState::Idle => return Err(BootBlockTransportError::InvalidRequest),
            BootBlockRequestState::Faulted => {
                return Err(BootBlockTransportError::RequestJournalFaulted);
            }
        };
        if let Err(error) = self.ensure_transport_operational() {
            return self.fail_completion(error);
        }

        let observed_used = self.queue.read_u16(BOOT_DEVICE_RING_OFFSET + 2);
        if observed_used == self.last_used_index {
            return Ok(BootBlockPoll::Pending);
        }
        let expected_used = self.last_used_index.wrapping_add(1);
        if observed_used != expected_used {
            return self.fail_completion(BootBlockTransportError::CompletionMismatch);
        }

        dma_acquire_fence();
        let used_slot = u64::from(self.last_used_index % BOOT_VIRTQUEUE_SIZE as u16);
        let used_offset = BOOT_DEVICE_RING_OFFSET + 4 + used_slot * 8;
        let descriptor_head = self.queue.read_u32(used_offset);
        let used_len = self.queue.read_u32(used_offset + 4);
        if descriptor_head != 0 {
            return self.fail_completion(BootBlockTransportError::CompletionMismatch);
        }

        let max_writable = match request.kind {
            BootBlockRequestKind::Read => request.byte_len.saturating_add(1),
            BootBlockRequestKind::Write | BootBlockRequestKind::Flush => 1,
        };
        if used_len == 0 || used_len > max_writable {
            return self.fail_completion(BootBlockTransportError::CompletionMismatch);
        }
        let status = self.queue.read_u8(BOOT_REQUEST_STATUS_OFFSET);
        let status_error = match status {
            VIRTIO_BLK_S_OK if used_len == max_writable => None,
            VIRTIO_BLK_S_OK | VIRTIO_BLK_S_SENTINEL => {
                Some(BootBlockTransportError::CompletionMismatch)
            }
            VIRTIO_BLK_S_IOERR => Some(BootBlockTransportError::DeviceIoError),
            VIRTIO_BLK_S_UNSUPP => Some(BootBlockTransportError::UnsupportedRequest),
            _ => Some(BootBlockTransportError::CompletionMismatch),
        };
        if let Some(error) = status_error {
            return self.fail_completion(error);
        }

        self.last_used_index = expected_used;
        self.request_state = BootBlockRequestState::Completed(request);
        Ok(BootBlockPoll::Completed(self.completion_for(request)))
    }

    /// Copy an already completed READ from the private bounce. Exact length prevents callers from
    /// silently treating a prefix as a complete logical-block result.
    pub(crate) fn copy_completed_read(
        &self,
        request_id: u64,
        destination: &mut [u8],
    ) -> Result<(), BootBlockTransportError> {
        let request = match self.request_state {
            BootBlockRequestState::Completed(request)
                if request.request_id == request_id
                    && request.kind == BootBlockRequestKind::Read =>
            {
                request
            }
            BootBlockRequestState::Faulted => {
                return Err(BootBlockTransportError::RequestJournalFaulted);
            }
            _ => return Err(BootBlockTransportError::InvalidRequest),
        };
        if destination.len() != request.byte_len as usize {
            return Err(BootBlockTransportError::InvalidRequest);
        }
        dma_acquire_fence();
        self.queue.copy_from_bounce(destination);
        Ok(())
    }

    /// Retire the exact completion and permit the next request. READ data must be copied before
    /// this call if it is needed; the next submission may overwrite the bounce immediately.
    pub(crate) fn retire_completion(
        &mut self,
        request_id: u64,
    ) -> Result<BootBlockCompletion, BootBlockTransportError> {
        let request = match self.request_state {
            BootBlockRequestState::Completed(request) if request.request_id == request_id => {
                request
            }
            BootBlockRequestState::Faulted => {
                return Err(BootBlockTransportError::RequestJournalFaulted);
            }
            _ => return Err(BootBlockTransportError::InvalidRequest),
        };
        let completion = self.completion_for(request);
        self.request_state = BootBlockRequestState::Idle;
        Ok(completion)
    }

    fn submit_request(
        &mut self,
        kind: BootBlockRequestKind,
        logical_lba: u64,
        logical_blocks: u32,
        write_data: Option<&[u8]>,
    ) -> Result<u64, BootBlockTransportError> {
        if self.reset_complete {
            return Err(BootBlockTransportError::RequestJournalFaulted);
        }
        if !self.accepting_requests {
            return Err(BootBlockTransportError::QuiesceIncomplete);
        }
        match self.request_state {
            BootBlockRequestState::Idle => {}
            BootBlockRequestState::Faulted => {
                return Err(BootBlockTransportError::RequestJournalFaulted);
            }
            BootBlockRequestState::Pending(_) | BootBlockRequestState::Completed(_) => {
                return Err(BootBlockTransportError::ResourceBusy);
            }
        }
        if let Err(error) = self.ensure_transport_operational() {
            self.request_state = BootBlockRequestState::Faulted;
            return Err(error);
        }

        let (byte_len, sector) = match kind {
            BootBlockRequestKind::Read | BootBlockRequestKind::Write => {
                if logical_blocks == 0 {
                    return Err(BootBlockTransportError::InvalidRequest);
                }
                let end = logical_lba
                    .checked_add(u64::from(logical_blocks))
                    .ok_or(BootBlockTransportError::RequestOutOfRange)?;
                if end > self.resource.capacity_blocks {
                    return Err(BootBlockTransportError::RequestOutOfRange);
                }
                let byte_len = usize::try_from(logical_blocks)
                    .ok()
                    .and_then(|count| count.checked_mul(self.resource.logical_block_bytes as usize))
                    .ok_or(BootBlockTransportError::InvalidRequest)?;
                if byte_len == 0 || byte_len > BOOT_BOUNCE_BYTES {
                    return Err(BootBlockTransportError::InvalidRequest);
                }
                let sectors_per_block = u64::from(self.resource.logical_block_bytes / 512);
                let sector = logical_lba
                    .checked_mul(sectors_per_block)
                    .ok_or(BootBlockTransportError::RequestOutOfRange)?;
                (byte_len, sector)
            }
            BootBlockRequestKind::Flush => {
                if logical_lba != 0 || logical_blocks != 0 || write_data.is_some() {
                    return Err(BootBlockTransportError::InvalidRequest);
                }
                (0, 0)
            }
        };
        if self.next_request_id == u64::MAX {
            return Err(BootBlockTransportError::RequestIdExhausted);
        }
        match (kind, write_data) {
            (BootBlockRequestKind::Write, Some(data)) if data.len() == byte_len => {
                self.queue.copy_to_bounce(data);
            }
            (BootBlockRequestKind::Read | BootBlockRequestKind::Flush, None) => {}
            _ => return Err(BootBlockTransportError::InvalidRequest),
        }

        let request_id = self.next_request_id;
        self.next_request_id += 1;
        let request = BootBlockRequestRecord {
            request_id,
            kind,
            logical_lba,
            logical_blocks,
            byte_len: byte_len as u32,
        };

        self.queue.write_u32(
            BOOT_REQUEST_HEADER_OFFSET,
            match kind {
                BootBlockRequestKind::Read => VIRTIO_BLK_T_IN,
                BootBlockRequestKind::Write => VIRTIO_BLK_T_OUT,
                BootBlockRequestKind::Flush => VIRTIO_BLK_T_FLUSH,
            },
        );
        self.queue.write_u32(BOOT_REQUEST_HEADER_OFFSET + 4, 0);
        self.queue.write_u64(BOOT_REQUEST_HEADER_OFFSET + 8, sector);
        self.queue
            .write_u8(BOOT_REQUEST_STATUS_OFFSET, VIRTIO_BLK_S_SENTINEL);

        let data_descriptor = kind != BootBlockRequestKind::Flush;
        self.write_descriptor(
            0,
            self.queue.request_header_address(),
            BOOT_REQUEST_HEADER_BYTES as u32,
            VIRTQ_DESC_F_NEXT,
            if data_descriptor { 1 } else { 2 },
        );
        if data_descriptor {
            self.write_descriptor(
                1,
                self.queue.bounce_address(),
                byte_len as u32,
                VIRTQ_DESC_F_NEXT
                    | if kind == BootBlockRequestKind::Read {
                        VIRTQ_DESC_F_WRITE
                    } else {
                        0
                    },
                2,
            );
        }
        self.write_descriptor(
            2,
            self.queue.request_status_address(),
            BOOT_REQUEST_STATUS_BYTES as u32,
            VIRTQ_DESC_F_WRITE,
            0,
        );

        let available_slot = u64::from(self.available_index % BOOT_VIRTQUEUE_SIZE as u16);
        self.queue
            .write_u16(BOOT_DRIVER_RING_OFFSET + 4 + available_slot * 2, 0);
        dma_release_fence();
        let next_available = self.available_index.wrapping_add(1);
        self.request_state = BootBlockRequestState::Pending(request);
        self.queue
            .write_u16(BOOT_DRIVER_RING_OFFSET + 2, next_available);
        self.available_index = next_available;
        dma_release_fence();

        dma_acquire_fence();
        let notifications_suppressed = self.queue.read_u16(BOOT_DEVICE_RING_OFFSET) & 1 != 0;
        if !notifications_suppressed {
            self.registers
                .as_mut()
                .expect("live request journal must retain MMIO registers")
                .write32(REG_QUEUE_NOTIFY, 0);
        }
        Ok(request_id)
    }

    fn write_descriptor(&mut self, index: u16, address: u64, len: u32, flags: u16, next: u16) {
        let offset = BOOT_DESC_OFFSET + u64::from(index) * 16;
        self.queue.write_u64(offset, address);
        self.queue.write_u32(offset + 8, len);
        self.queue.write_u16(offset + 12, flags);
        self.queue.write_u16(offset + 14, next);
    }

    fn ensure_transport_operational(&mut self) -> Result<(), BootBlockTransportError> {
        let status = self
            .registers
            .as_mut()
            .expect("live request journal must retain MMIO registers")
            .read32(REG_STATUS);
        let required = STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK;
        if status & required != required
            || status & (STATUS_DEVICE_NEEDS_RESET | STATUS_FAILED) != 0
        {
            Err(BootBlockTransportError::TransportFailed)
        } else {
            Ok(())
        }
    }

    const fn completion_for(&self, request: BootBlockRequestRecord) -> BootBlockCompletion {
        BootBlockCompletion {
            request_id: request.request_id,
            queue_reservation_epoch: self.queue.reservation_epoch(),
            kind: request.kind,
            logical_lba: request.logical_lba,
            logical_blocks: request.logical_blocks,
            transferred_bytes: request.byte_len,
        }
    }

    fn fail_completion<T>(
        &mut self,
        error: BootBlockTransportError,
    ) -> Result<T, BootBlockTransportError> {
        self.request_state = BootBlockRequestState::Faulted;
        Err(error)
    }

    /// Reset before BootstrapOwned publication when activation commit fails. This is not a
    /// post-publication closure path and cannot be used once any request entered the journal.
    pub(crate) fn reset_before_owner_commit(&mut self) -> Result<(), BootBlockTransportError> {
        if self.reset_complete {
            return Ok(());
        }
        if self.request_state != BootBlockRequestState::Idle {
            return Err(BootBlockTransportError::ResourceBusy);
        }
        self.reset_for_quarantine()
    }

    /// Stop admission without discarding an in-flight journal entry. Completion polling, READ
    /// copy and exact retirement remain available while quiescing; all new submits fail closed.
    pub(crate) fn begin_quiesce(&mut self) -> Result<(), BootBlockTransportError> {
        if self.reset_complete {
            return Err(BootBlockTransportError::QuiesceIncomplete);
        }
        self.accepting_requests = false;
        Ok(())
    }

    /// Finish the formal transport closure. The caller may retry after Pending/Completed work has
    /// been polled, copied where required, and retired. A faulted journal cannot produce a receipt.
    pub(crate) fn prepare_quiesce_close(
        &mut self,
    ) -> Result<BootBlockQuiesceFact, BootBlockTransportError> {
        if self.accepting_requests
            || self.reset_complete
            || self.request_state != BootBlockRequestState::Idle
        {
            return Err(BootBlockTransportError::QuiesceIncomplete);
        }
        let registers = self
            .registers
            .as_mut()
            .expect("live adapter must own its register bank");
        reset_modern_device(registers)?;
        close_polling_interrupt_path(registers)?;
        dma_acquire_fence();
        self.reset_complete = true;
        self.request_state = BootBlockRequestState::Faulted;
        Ok(BootBlockQuiesceFact {
            resource: self.resource,
            queue_reservation_epoch: self.queue.reservation_epoch(),
            last_retired_request_id: self.next_request_id - 1,
        })
    }

    /// Close the queue only after physical-device authority has preflighted the exact proposal.
    /// Once this succeeds, the enclosing authority commit must be locally infallible.
    pub(crate) fn close_queue_after_quiesce(&mut self) -> Result<(), BootBlockTransportError> {
        if self.accepting_requests
            || !self.reset_complete
            || self.request_state != BootBlockRequestState::Faulted
        {
            return Err(BootBlockTransportError::QuiesceIncomplete);
        }
        self.queue.close_after_reset()
    }

    /// Best-effort transport stop used only while retaining/quarantining the physical owner. It is
    /// deliberately not a quiesce receipt and never authorizes queue-memory or source release.
    pub(crate) fn reset_for_quarantine(&mut self) -> Result<(), BootBlockTransportError> {
        if self.reset_complete {
            return Ok(());
        }
        let registers = self
            .registers
            .as_mut()
            .expect("live adapter must own its register bank");
        reset_modern_device(registers)?;
        self.accepting_requests = false;
        self.request_state = BootBlockRequestState::Faulted;
        self.reset_complete = true;
        Ok(())
    }

    /// Release queue backing only after this adapter has completed an exact reset. This is not a
    /// physical-device Quiesced receipt; the enclosing authority must close that owner as well.
    pub(crate) fn close_queue_after_reset(&mut self) -> Result<(), BootBlockTransportError> {
        if !self.reset_complete {
            return Err(BootBlockTransportError::ResourceBusy);
        }
        self.queue.close_after_reset()
    }

    #[cfg(test)]
    fn into_reset_registers(mut self) -> Result<R, BootBlockTransportError> {
        self.reset_before_owner_commit()?;
        Ok(self
            .registers
            .take()
            .expect("reset test adapter must retain its register bank"))
    }
}

impl<R: VirtioMmioRegisters> Drop for ReadyModernVirtioBlock<R> {
    fn drop(&mut self) {
        if !self.reset_complete {
            if let Some(registers) = self.registers.as_mut() {
                // A type-local Drop can only attempt to stop DMA. Its enclosing physical-device
                // owner must remain BootstrapOwned/Quarantined; this is never a closure receipt.
                let _ = reset_modern_device(registers);
            }
        }
        self.queue.quarantine();
    }
}

/// Perform the only D124 activation path.  The resource digest has already been selected from the
/// D121 inventory by D123; disk bytes and device enumeration never supply it.
pub(crate) fn activate_modern_virtio_block<R: VirtioMmioRegisters>(
    mut registers: R,
    resource_digest: [u8; 32],
    physical_device: PhysicalDeviceId,
    resource_revision: u64,
    mut queue: BootVirtqueueMemory,
) -> Result<ReadyModernVirtioBlock<R>, BootBlockTransportError> {
    if digest_is_zero(&resource_digest) || resource_revision == 0 {
        if queue.abort_unexposed().is_err() {
            queue.quarantine();
            return Err(BootBlockTransportError::BootMemoryQuarantined);
        }
        return Err(BootBlockTransportError::InvalidMmioResource);
    }
    if reset_device(&mut registers).is_err() {
        queue.quarantine();
        return Err(BootBlockTransportError::DeviceResetFailed);
    }
    queue.initialize_for_activation();
    let result = activate_after_reset(
        &mut registers,
        resource_digest,
        physical_device,
        resource_revision,
        &queue,
    );
    match result {
        Ok(resource) => {
            if queue.commit_live().is_err() {
                if reset_modern_device(&mut registers).is_err() {
                    queue.quarantine();
                    return Err(BootBlockTransportError::BootMemoryQuarantined);
                }
                if queue.close_after_reset().is_err() {
                    queue.quarantine();
                    return Err(BootBlockTransportError::BootMemoryQuarantined);
                }
                return Err(BootBlockTransportError::ResourceBusy);
            }
            Ok(ReadyModernVirtioBlock {
                registers: Some(registers),
                resource,
                queue,
                next_request_id: 1,
                available_index: 0,
                last_used_index: 0,
                request_state: BootBlockRequestState::Idle,
                accepting_requests: true,
                reset_complete: false,
            })
        }
        Err(error) => {
            let reset = match error {
                BootBlockTransportError::WrongMagic
                | BootBlockTransportError::UnsupportedTransportVersion
                | BootBlockTransportError::WrongDevice => reset_device(&mut registers),
                _ => reset_modern_device(&mut registers),
            };
            if reset.is_err() {
                queue.quarantine();
                Err(BootBlockTransportError::DeviceResetFailed)
            } else if queue.close_after_reset().is_err() {
                queue.quarantine();
                Err(BootBlockTransportError::BootMemoryQuarantined)
            } else {
                Err(error)
            }
        }
    }
}

fn activate_after_reset<R: VirtioMmioRegisters>(
    registers: &mut R,
    resource_digest: [u8; 32],
    physical_device: PhysicalDeviceId,
    resource_revision: u64,
    queue: &BootVirtqueueMemory,
) -> Result<BootBlockResourceFact, BootBlockTransportError> {
    if registers.read32(REG_MAGIC_VALUE) != VIRTIO_MMIO_MAGIC {
        return Err(BootBlockTransportError::WrongMagic);
    }
    if registers.read32(REG_VERSION) != VIRTIO_MMIO_VERSION_MODERN {
        return Err(BootBlockTransportError::UnsupportedTransportVersion);
    }
    if registers.read32(REG_DEVICE_ID) != VIRTIO_DEVICE_BLOCK {
        return Err(BootBlockTransportError::WrongDevice);
    }
    let vendor_id = registers.read32(REG_VENDOR_ID);

    write_status(registers, STATUS_ACKNOWLEDGE)?;
    write_status(registers, STATUS_ACKNOWLEDGE | STATUS_DRIVER)?;

    let offered_features = read_device_features(registers);
    if offered_features & REQUIRED_FEATURES != REQUIRED_FEATURES {
        return Err(BootBlockTransportError::MissingRequiredFeature);
    }
    if offered_features & VIRTIO_BLK_F_RO != 0 {
        return Err(BootBlockTransportError::ReadOnlyDevice);
    }
    write_driver_features(registers, REQUIRED_FEATURES);
    registers.write32(
        REG_STATUS,
        STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK,
    );
    let feature_status = registers.read32(REG_STATUS);
    if feature_status & (STATUS_DEVICE_NEEDS_RESET | STATUS_FAILED) != 0 {
        return Err(BootBlockTransportError::DriverActivationFailed);
    }
    if feature_status & STATUS_FEATURES_OK == 0 {
        return Err(BootBlockTransportError::FeatureNegotiationRejected);
    }
    if feature_status & (STATUS_ACKNOWLEDGE | STATUS_DRIVER) != STATUS_ACKNOWLEDGE | STATUS_DRIVER {
        return Err(BootBlockTransportError::DriverActivationFailed);
    }

    registers.write32(REG_QUEUE_SEL, 0);
    if registers.read32(REG_QUEUE_READY) != 0 {
        return Err(BootBlockTransportError::QueueAlreadyActive);
    }
    let queue_size_max = registers.read32(REG_QUEUE_NUM_MAX);
    if queue_size_max < BOOT_VIRTQUEUE_SIZE {
        return Err(BootBlockTransportError::QueueTooSmall);
    }

    let (capacity_sectors, logical_block_bytes, capacity_blocks) =
        read_stable_block_config(registers)?;

    registers.write32(REG_QUEUE_NUM, BOOT_VIRTQUEUE_SIZE);
    write_u64(
        registers,
        REG_QUEUE_DESC_LOW,
        REG_QUEUE_DESC_HIGH,
        queue.descriptor_table_address(),
    );
    write_u64(
        registers,
        REG_QUEUE_DRIVER_LOW,
        REG_QUEUE_DRIVER_HIGH,
        queue.driver_ring_address(),
    );
    write_u64(
        registers,
        REG_QUEUE_DEVICE_LOW,
        REG_QUEUE_DEVICE_HIGH,
        queue.device_ring_address(),
    );
    registers.write32(REG_QUEUE_READY, 1);
    if registers.read32(REG_QUEUE_READY) != 1 {
        return Err(BootBlockTransportError::QueueActivationFailed);
    }

    write_status(
        registers,
        STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK,
    )?;
    let status = registers.read32(REG_STATUS);
    let required_status =
        STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK;
    if status & required_status != required_status
        || status & (STATUS_DEVICE_NEEDS_RESET | STATUS_FAILED) != 0
    {
        return Err(BootBlockTransportError::DriverActivationFailed);
    }

    Ok(BootBlockResourceFact {
        resource_digest,
        physical_device,
        resource_revision,
        vendor_id,
        offered_features,
        queue_size_max,
        logical_block_bytes,
        capacity_sectors,
        capacity_blocks,
    })
}

fn reset_device<R: VirtioMmioRegisters>(registers: &mut R) -> Result<(), BootBlockTransportError> {
    registers.write32(REG_STATUS, 0);
    for _ in 0..RESET_POLL_LIMIT {
        if registers.read32(REG_STATUS) == 0 {
            return Ok(());
        }
    }
    Err(BootBlockTransportError::DeviceResetFailed)
}

fn reset_modern_device<R: VirtioMmioRegisters>(
    registers: &mut R,
) -> Result<(), BootBlockTransportError> {
    reset_device(registers)?;
    registers.write32(REG_QUEUE_SEL, 0);
    if registers.read32(REG_QUEUE_READY) == 0 {
        Ok(())
    } else {
        Err(BootBlockTransportError::DeviceResetFailed)
    }
}

fn close_polling_interrupt_path<R: VirtioMmioRegisters>(
    registers: &mut R,
) -> Result<(), BootBlockTransportError> {
    let pending = registers.read32(REG_INTERRUPT_STATUS);
    if pending & !0b11 != 0 {
        return Err(BootBlockTransportError::InterruptClosureFailed);
    }
    if pending != 0 {
        registers.write32(REG_INTERRUPT_ACK, pending);
    }
    if registers.read32(REG_INTERRUPT_STATUS) != 0 {
        return Err(BootBlockTransportError::InterruptClosureFailed);
    }
    Ok(())
}

fn write_status<R: VirtioMmioRegisters>(
    registers: &mut R,
    status: u32,
) -> Result<(), BootBlockTransportError> {
    registers.write32(REG_STATUS, status);
    let actual = registers.read32(REG_STATUS);
    if actual & status != status || actual & (STATUS_DEVICE_NEEDS_RESET | STATUS_FAILED) != 0 {
        Err(BootBlockTransportError::DriverActivationFailed)
    } else {
        Ok(())
    }
}

fn read_device_features<R: VirtioMmioRegisters>(registers: &mut R) -> u64 {
    registers.write32(REG_DEVICE_FEATURES_SEL, 0);
    let low = registers.read32(REG_DEVICE_FEATURES) as u64;
    registers.write32(REG_DEVICE_FEATURES_SEL, 1);
    let high = registers.read32(REG_DEVICE_FEATURES) as u64;
    low | (high << 32)
}

fn write_driver_features<R: VirtioMmioRegisters>(registers: &mut R, features: u64) {
    registers.write32(REG_DRIVER_FEATURES_SEL, 0);
    registers.write32(REG_DRIVER_FEATURES, features as u32);
    registers.write32(REG_DRIVER_FEATURES_SEL, 1);
    registers.write32(REG_DRIVER_FEATURES, (features >> 32) as u32);
}

fn read_stable_block_config<R: VirtioMmioRegisters>(
    registers: &mut R,
) -> Result<(u64, u32, u64), BootBlockTransportError> {
    for _ in 0..CONFIG_SNAPSHOT_LIMIT {
        let before = registers.read32(REG_CONFIG_GENERATION);
        let capacity_sectors = u64::from(registers.read32(REG_CONFIG_CAPACITY_LOW))
            | (u64::from(registers.read32(REG_CONFIG_CAPACITY_HIGH)) << 32);
        let logical_block_bytes = registers.read32(REG_CONFIG_BLOCK_SIZE);
        let after = registers.read32(REG_CONFIG_GENERATION);
        if before != after {
            continue;
        }
        if !valid_logical_block_size(logical_block_bytes) || capacity_sectors == 0 {
            return Err(BootBlockTransportError::InvalidBlockGeometry);
        }
        let capacity_bytes = capacity_sectors
            .checked_mul(512)
            .ok_or(BootBlockTransportError::CapacityOverflow)?;
        if capacity_bytes % u64::from(logical_block_bytes) != 0 {
            return Err(BootBlockTransportError::InvalidBlockGeometry);
        }
        let capacity_blocks = capacity_bytes / u64::from(logical_block_bytes);
        if capacity_blocks == 0 {
            return Err(BootBlockTransportError::InvalidBlockGeometry);
        }
        return Ok((capacity_sectors, logical_block_bytes, capacity_blocks));
    }
    Err(BootBlockTransportError::UnstableConfiguration)
}

fn write_u64<R: VirtioMmioRegisters>(registers: &mut R, low: u32, high: u32, value: u64) {
    registers.write32(low, value as u32);
    registers.write32(high, (value >> 32) as u32);
}

#[inline]
fn device_fence() {
    #[cfg(target_arch = "riscv64")]
    // SAFETY: an I/O fence has no memory operand and preserves the execution environment.
    unsafe {
        core::arch::asm!("fence iorw, iorw", options(nostack, preserves_flags));
    }
    #[cfg(not(target_arch = "riscv64"))]
    compiler_fence(Ordering::SeqCst);
}

#[inline]
fn dma_release_fence() {
    #[cfg(target_arch = "riscv64")]
    // The bootstrap queue is coherent DMA memory on the admitted QEMU profile. A full fence is
    // intentionally stronger than the minimum: descriptor/data writes must precede avail.idx and
    // avail.idx must precede QueueNotify.
    unsafe {
        core::arch::asm!("fence rw, rw", options(nostack, preserves_flags));
    }
    #[cfg(not(target_arch = "riscv64"))]
    compiler_fence(Ordering::Release);
}

#[inline]
fn dma_acquire_fence() {
    #[cfg(target_arch = "riscv64")]
    // After observing used.idx, subsequent used-element/status/data reads must not move before it.
    unsafe {
        core::arch::asm!("fence rw, rw", options(nostack, preserves_flags));
    }
    #[cfg(not(target_arch = "riscv64"))]
    compiler_fence(Ordering::Acquire);
}

const fn valid_logical_block_size(bytes: u32) -> bool {
    bytes >= 512 && bytes <= 4096 && bytes.is_power_of_two()
}

const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut index = 0;
    while index < digest.len() {
        if digest[index] != 0 {
            return false;
        }
        index += 1;
    }
    true
}

pub(crate) const fn boot_reservation_transport_error(
    error: BootReservationError,
) -> BootBlockTransportError {
    match error {
        BootReservationError::Busy => BootBlockTransportError::ResourceBusy,
        BootReservationError::Exhausted => BootBlockTransportError::BootMemoryExhausted,
        BootReservationError::NotInitialized
        | BootReservationError::WrongHart
        | BootReservationError::UnsupportedPlatformMemoryProfile
        | BootReservationError::EpochRetired
        | BootReservationError::InvalidSize
        | BootReservationError::BackingAuthorityMismatch => {
            BootBlockTransportError::TransportFailed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGISTER_WORDS: usize = 0x200 / 4;

    struct MockRegisters {
        words: [u32; REGISTER_WORDS],
        device_features: u64,
        device_features_sel: u32,
        driver_features: u64,
        driver_features_sel: u32,
        reject_features: bool,
        reject_queue_ready: bool,
        fail_reset: bool,
        unstable_config: bool,
        config_reads: u32,
        reset_writes: u32,
        notifications: u32,
    }

    impl MockRegisters {
        fn modern(features: u64) -> Self {
            let mut words = [0; REGISTER_WORDS];
            words[REG_MAGIC_VALUE as usize / 4] = VIRTIO_MMIO_MAGIC;
            words[REG_VERSION as usize / 4] = VIRTIO_MMIO_VERSION_MODERN;
            words[REG_DEVICE_ID as usize / 4] = VIRTIO_DEVICE_BLOCK;
            words[REG_VENDOR_ID as usize / 4] = 0x554d_4551;
            words[REG_QUEUE_NUM_MAX as usize / 4] = 128;
            words[REG_CONFIG_CAPACITY_LOW as usize / 4] = 32_768;
            words[REG_CONFIG_BLOCK_SIZE as usize / 4] = 4096;
            Self {
                words,
                device_features: features,
                device_features_sel: 0,
                driver_features: 0,
                driver_features_sel: 0,
                reject_features: false,
                reject_queue_ready: false,
                fail_reset: false,
                unstable_config: false,
                config_reads: 0,
                reset_writes: 0,
                notifications: 0,
            }
        }
    }

    impl VirtioMmioRegisters for MockRegisters {
        fn read32(&mut self, offset: u32) -> u32 {
            match offset {
                REG_DEVICE_FEATURES => {
                    (self.device_features >> (self.device_features_sel * 32)) as u32
                }
                REG_CONFIG_GENERATION if self.unstable_config => {
                    self.config_reads += 1;
                    self.config_reads
                }
                _ => self.words[offset as usize / 4],
            }
        }

        fn write32(&mut self, offset: u32, value: u32) {
            match offset {
                REG_DEVICE_FEATURES_SEL => self.device_features_sel = value,
                REG_DRIVER_FEATURES_SEL => self.driver_features_sel = value,
                REG_DRIVER_FEATURES => {
                    let shift = self.driver_features_sel * 32;
                    let mask = u64::from(u32::MAX) << shift;
                    self.driver_features =
                        (self.driver_features & !mask) | (u64::from(value) << shift);
                }
                REG_STATUS => {
                    if value == 0 {
                        self.reset_writes += 1;
                    }
                    self.words[offset as usize / 4] = if value == 0 && self.fail_reset {
                        STATUS_FAILED
                    } else if self.reject_features && value & STATUS_FEATURES_OK != 0 {
                        value & !STATUS_FEATURES_OK
                    } else {
                        value
                    };
                    if value == 0 {
                        self.words[REG_QUEUE_READY as usize / 4] = 0;
                    }
                }
                REG_QUEUE_READY if value == 1 && self.reject_queue_ready => {
                    self.words[offset as usize / 4] = 0;
                }
                REG_QUEUE_NOTIFY => {
                    assert_eq!(value, 0);
                    self.notifications += 1;
                }
                REG_INTERRUPT_ACK => {
                    self.words[REG_INTERRUPT_STATUS as usize / 4] &= !value;
                }
                _ => self.words[offset as usize / 4] = value,
            }
        }
    }

    #[repr(C, align(4096))]
    struct TestDma([u8; BOOT_VIRTQUEUE_RESERVATION_BYTES as usize]);

    impl TestDma {
        const fn new() -> Self {
            Self([0; BOOT_VIRTQUEUE_RESERVATION_BYTES as usize])
        }
    }

    fn queue(memory: &mut TestDma) -> BootVirtqueueMemory {
        // SAFETY: the aligned test allocation remains live until the returned adapter is dropped;
        // synthetic device addresses are consumed only by MockRegisters.
        unsafe {
            BootVirtqueueMemory::from_test_reservation(
                memory.0.as_mut_ptr(),
                0x1000,
                BOOT_VIRTQUEUE_RESERVATION_BYTES,
                9,
            )
            .unwrap()
        }
    }

    fn activate(
        registers: MockRegisters,
        memory: &mut TestDma,
    ) -> Result<ReadyModernVirtioBlock<MockRegisters>, BootBlockTransportError> {
        activate_modern_virtio_block(
            registers,
            [7; 32],
            PhysicalDeviceId::new(2, 3).unwrap(),
            5,
            queue(memory),
        )
    }

    fn activation_error(registers: MockRegisters) -> BootBlockTransportError {
        let mut memory = TestDma::new();
        activate(registers, &mut memory).err().unwrap()
    }

    fn complete_request(
        ready: &mut ReadyModernVirtioBlock<MockRegisters>,
        used_index: u16,
        descriptor_head: u32,
        used_len: u32,
        status: u8,
    ) {
        let slot = u64::from(ready.last_used_index % BOOT_VIRTQUEUE_SIZE as u16);
        let used_offset = BOOT_DEVICE_RING_OFFSET + 4 + slot * 8;
        ready.queue.write_u32(used_offset, descriptor_head);
        ready.queue.write_u32(used_offset + 4, used_len);
        ready.queue.write_u8(BOOT_REQUEST_STATUS_OFFSET, status);
        dma_release_fence();
        ready
            .queue
            .write_u16(BOOT_DEVICE_RING_OFFSET + 2, used_index);
    }

    #[test]
    fn modern_activation_negotiates_only_required_features_and_converts_capacity() {
        let mut memory = TestDma::new();
        let registers = MockRegisters::modern(REQUIRED_FEATURES | (1 << 28) | (1 << 34));
        let ready = activate(registers, &mut memory).unwrap();
        let fact = ready.resource_fact();
        assert_eq!(fact.resource_digest(), [7; 32]);
        assert_eq!(fact.physical_device(), PhysicalDeviceId::new(2, 3).unwrap());
        assert_eq!(fact.resource_revision(), 5);
        assert_eq!(fact.negotiated_features(), REQUIRED_FEATURES);
        assert_eq!(fact.queue_size(), BOOT_VIRTQUEUE_SIZE);
        assert_eq!(fact.queue_size_max(), 128);
        assert_eq!(fact.logical_block_bytes(), 4096);
        assert_eq!(fact.capacity_sectors(), 32_768);
        assert_eq!(fact.capacity_blocks(), 4096);
        assert_eq!(ready.queue_reservation_epoch(), 9);
        let registers = ready.into_reset_registers().unwrap();
        assert_eq!(registers.driver_features, REQUIRED_FEATURES);
        assert_eq!(registers.words[REG_STATUS as usize / 4], 0);
        assert_eq!(registers.words[REG_QUEUE_READY as usize / 4], 0);
    }

    #[test]
    fn legacy_wrong_device_and_missing_features_fail_closed_and_reset() {
        let mut wrong_magic = MockRegisters::modern(REQUIRED_FEATURES);
        wrong_magic.words[REG_MAGIC_VALUE as usize / 4] = 0;
        assert_eq!(
            activation_error(wrong_magic),
            BootBlockTransportError::WrongMagic
        );

        let mut legacy = MockRegisters::modern(REQUIRED_FEATURES);
        legacy.words[REG_VERSION as usize / 4] = 1;
        assert_eq!(
            activation_error(legacy),
            BootBlockTransportError::UnsupportedTransportVersion
        );

        let mut wrong = MockRegisters::modern(REQUIRED_FEATURES);
        wrong.words[REG_DEVICE_ID as usize / 4] = 4;
        assert_eq!(
            activation_error(wrong),
            BootBlockTransportError::WrongDevice
        );

        for missing in [
            VIRTIO_F_VERSION_1,
            VIRTIO_BLK_F_BLK_SIZE,
            VIRTIO_BLK_F_FLUSH,
        ] {
            assert_eq!(
                activation_error(MockRegisters::modern(REQUIRED_FEATURES & !missing)),
                BootBlockTransportError::MissingRequiredFeature
            );
        }

        assert_eq!(
            activation_error(MockRegisters::modern(REQUIRED_FEATURES | VIRTIO_BLK_F_RO,)),
            BootBlockTransportError::ReadOnlyDevice
        );
    }

    #[test]
    fn queue_feature_and_config_failures_never_leave_driver_ready() {
        let mut small = MockRegisters::modern(REQUIRED_FEATURES);
        small.words[REG_QUEUE_NUM_MAX as usize / 4] = 4;
        assert_eq!(
            activation_error(small),
            BootBlockTransportError::QueueTooSmall
        );

        let mut rejected = MockRegisters::modern(REQUIRED_FEATURES);
        rejected.reject_features = true;
        assert_eq!(
            activation_error(rejected),
            BootBlockTransportError::FeatureNegotiationRejected
        );

        let mut unstable = MockRegisters::modern(REQUIRED_FEATURES);
        unstable.unstable_config = true;
        assert_eq!(
            activation_error(unstable),
            BootBlockTransportError::UnstableConfiguration
        );

        let mut invalid = MockRegisters::modern(REQUIRED_FEATURES);
        invalid.words[REG_CONFIG_BLOCK_SIZE as usize / 4] = 2048;
        invalid.words[REG_CONFIG_CAPACITY_LOW as usize / 4] = 3;
        assert_eq!(
            activation_error(invalid),
            BootBlockTransportError::InvalidBlockGeometry
        );

        let mut overflow = MockRegisters::modern(REQUIRED_FEATURES);
        overflow.words[REG_CONFIG_CAPACITY_LOW as usize / 4] = u32::MAX;
        overflow.words[REG_CONFIG_CAPACITY_HIGH as usize / 4] = u32::MAX;
        assert_eq!(
            activation_error(overflow),
            BootBlockTransportError::CapacityOverflow
        );

        let mut queue_rejected = MockRegisters::modern(REQUIRED_FEATURES);
        queue_rejected.reject_queue_ready = true;
        assert_eq!(
            activation_error(queue_rejected),
            BootBlockTransportError::QueueActivationFailed
        );

        let mut reset_failed = MockRegisters::modern(REQUIRED_FEATURES);
        reset_failed.fail_reset = true;
        assert_eq!(
            activation_error(reset_failed),
            BootBlockTransportError::DeviceResetFailed
        );
    }

    #[test]
    fn pinned_queue_layout_is_one_exact_move_only_reservation() {
        let mut memory = TestDma::new();
        let aligned = memory.0.as_mut_ptr();
        // SAFETY: constructors are exercised only with the live aligned test allocation; no device
        // receives the rejected variants.
        unsafe {
            assert!(BootVirtqueueMemory::from_test_reservation(
                aligned,
                0x2000,
                BOOT_VIRTQUEUE_RESERVATION_BYTES,
                1,
            )
            .is_some());
            assert!(BootVirtqueueMemory::from_test_reservation(
                aligned.add(1),
                0x2000,
                BOOT_VIRTQUEUE_RESERVATION_BYTES,
                1,
            )
            .is_none());
            assert!(BootVirtqueueMemory::from_test_reservation(
                aligned,
                0x2001,
                BOOT_VIRTQUEUE_RESERVATION_BYTES,
                1,
            )
            .is_none());
            assert!(BootVirtqueueMemory::from_test_reservation(
                aligned,
                0x2000,
                BOOT_VIRTQUEUE_RESERVATION_BYTES - 1,
                1,
            )
            .is_none());
            assert!(BootVirtqueueMemory::from_test_reservation(
                aligned,
                u64::MAX - 4095,
                BOOT_VIRTQUEUE_RESERVATION_BYTES,
                1,
            )
            .is_none());
        }
    }

    #[test]
    fn read_request_is_nonblocking_and_validates_exact_used_length() {
        let mut memory = TestDma::new();
        let mut ready = activate(MockRegisters::modern(REQUIRED_FEATURES), &mut memory).unwrap();

        let request = ready.submit_read(3, 1).unwrap();
        assert_eq!(request, 1);
        assert_eq!(
            ready.poll_completion(request).unwrap(),
            BootBlockPoll::Pending
        );
        assert_eq!(
            ready
                .registers
                .as_ref()
                .expect("live adapter")
                .notifications,
            1
        );
        assert_eq!(
            ready.queue.read_u16(BOOT_DESC_OFFSET + 12),
            VIRTQ_DESC_F_NEXT
        );
        assert_eq!(ready.queue.read_u16(BOOT_DESC_OFFSET + 14), 1);
        assert_eq!(
            ready.queue.read_u16(BOOT_DESC_OFFSET + 16 + 12),
            VIRTQ_DESC_F_NEXT | VIRTQ_DESC_F_WRITE
        );
        assert_eq!(
            ready.queue.read_u16(BOOT_DESC_OFFSET + 32 + 12),
            VIRTQ_DESC_F_WRITE
        );
        assert_eq!(
            ready.queue.read_u32(BOOT_REQUEST_HEADER_OFFSET),
            VIRTIO_BLK_T_IN
        );
        assert_eq!(ready.queue.read_u32(BOOT_REQUEST_HEADER_OFFSET + 8), 24);

        let expected = [0x5a; BOOT_BOUNCE_BYTES];
        ready.queue.copy_to_bounce(&expected);
        complete_request(
            &mut ready,
            1,
            0,
            BOOT_BOUNCE_BYTES as u32 + 1,
            VIRTIO_BLK_S_OK,
        );
        let completion = match ready.poll_completion(request).unwrap() {
            BootBlockPoll::Completed(completion) => completion,
            BootBlockPoll::Pending => panic!("completion was published"),
        };
        assert_eq!(completion.request_id(), request);
        assert_eq!(completion.queue_reservation_epoch(), 9);
        assert_eq!(completion.kind(), BootBlockRequestKind::Read);
        assert_eq!(completion.logical_lba(), 3);
        assert_eq!(completion.logical_blocks(), 1);
        assert_eq!(completion.transferred_bytes(), BOOT_BOUNCE_BYTES as u32);
        let mut actual = [0; BOOT_BOUNCE_BYTES];
        ready.copy_completed_read(request, &mut actual).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(ready.retire_completion(request).unwrap(), completion);
    }

    #[test]
    fn write_and_flush_use_distinct_descriptor_chains() {
        let mut memory = TestDma::new();
        let mut ready = activate(MockRegisters::modern(REQUIRED_FEATURES), &mut memory).unwrap();
        let data = [0xa5; BOOT_BOUNCE_BYTES];
        let write = ready.submit_write(4, &data).unwrap();
        assert_eq!(
            ready.queue.read_u16(BOOT_DESC_OFFSET + 16 + 12),
            VIRTQ_DESC_F_NEXT
        );
        let mut captured = [0; BOOT_BOUNCE_BYTES];
        ready.queue.copy_from_bounce(&mut captured);
        assert_eq!(captured, data);
        complete_request(&mut ready, 1, 0, 1, VIRTIO_BLK_S_OK);
        assert!(matches!(
            ready.poll_completion(write).unwrap(),
            BootBlockPoll::Completed(_)
        ));
        ready.retire_completion(write).unwrap();

        let flush = ready.submit_flush().unwrap();
        assert_eq!(ready.queue.read_u16(BOOT_DESC_OFFSET + 14), 2);
        assert_eq!(
            ready.queue.read_u32(BOOT_REQUEST_HEADER_OFFSET),
            VIRTIO_BLK_T_FLUSH
        );
        assert_eq!(ready.queue.read_u32(BOOT_REQUEST_HEADER_OFFSET + 8), 0);
        complete_request(&mut ready, 2, 0, 1, VIRTIO_BLK_S_OK);
        assert!(matches!(
            ready.poll_completion(flush).unwrap(),
            BootBlockPoll::Completed(_)
        ));
        ready.retire_completion(flush).unwrap();
    }

    #[test]
    fn completion_mismatch_poison_journal_and_request_bounds_fail_before_publish() {
        let mut memory = TestDma::new();
        let mut ready = activate(MockRegisters::modern(REQUIRED_FEATURES), &mut memory).unwrap();
        assert_eq!(
            ready.submit_read(ready.resource_fact().capacity_blocks(), 1),
            Err(BootBlockTransportError::RequestOutOfRange)
        );
        assert_eq!(
            ready.submit_read(0, 2),
            Err(BootBlockTransportError::InvalidRequest)
        );

        let request = ready.submit_read(0, 1).unwrap();
        complete_request(
            &mut ready,
            2,
            0,
            BOOT_BOUNCE_BYTES as u32 + 1,
            VIRTIO_BLK_S_OK,
        );
        assert_eq!(
            ready.poll_completion(request),
            Err(BootBlockTransportError::CompletionMismatch)
        );
        assert_eq!(
            ready.submit_flush(),
            Err(BootBlockTransportError::RequestJournalFaulted)
        );
    }

    #[test]
    fn short_success_and_device_status_fail_closed() {
        let mut short_memory = TestDma::new();
        let mut short =
            activate(MockRegisters::modern(REQUIRED_FEATURES), &mut short_memory).unwrap();
        let request = short.submit_read(0, 1).unwrap();
        complete_request(&mut short, 1, 0, 1, VIRTIO_BLK_S_OK);
        assert_eq!(
            short.poll_completion(request),
            Err(BootBlockTransportError::CompletionMismatch)
        );

        let mut io_memory = TestDma::new();
        let mut io = activate(MockRegisters::modern(REQUIRED_FEATURES), &mut io_memory).unwrap();
        let request = io.submit_flush().unwrap();
        complete_request(&mut io, 1, 0, 1, VIRTIO_BLK_S_IOERR);
        assert_eq!(
            io.poll_completion(request),
            Err(BootBlockTransportError::DeviceIoError)
        );

        let mut unsupported_memory = TestDma::new();
        let mut unsupported = activate(
            MockRegisters::modern(REQUIRED_FEATURES),
            &mut unsupported_memory,
        )
        .unwrap();
        let request = unsupported.submit_flush().unwrap();
        complete_request(&mut unsupported, 1, 0, 1, VIRTIO_BLK_S_UNSUPP);
        assert_eq!(
            unsupported.poll_completion(request),
            Err(BootBlockTransportError::UnsupportedRequest)
        );
    }

    #[test]
    fn indices_wrap_naturally_and_notification_suppression_is_observed() {
        let mut memory = TestDma::new();
        let mut ready = activate(MockRegisters::modern(REQUIRED_FEATURES), &mut memory).unwrap();
        ready.available_index = u16::MAX;
        ready.last_used_index = u16::MAX;
        ready.queue.write_u16(BOOT_DEVICE_RING_OFFSET + 2, u16::MAX);
        ready.queue.write_u16(BOOT_DEVICE_RING_OFFSET, 1);
        let request = ready.submit_flush().unwrap();
        assert_eq!(ready.available_index, 0);
        assert_eq!(
            ready
                .registers
                .as_ref()
                .expect("live adapter")
                .notifications,
            0
        );
        complete_request(&mut ready, 0, 0, 1, VIRTIO_BLK_S_OK);
        assert!(matches!(
            ready.poll_completion(request).unwrap(),
            BootBlockPoll::Completed(_)
        ));
        assert_eq!(ready.last_used_index, 0);
    }

    #[test]
    fn pending_request_cannot_use_idle_reset_and_transport_failure_is_distinct() {
        let mut memory = TestDma::new();
        let mut ready = activate(MockRegisters::modern(REQUIRED_FEATURES), &mut memory).unwrap();
        let request = ready.submit_read(0, 1).unwrap();
        assert_eq!(
            ready.reset_before_owner_commit(),
            Err(BootBlockTransportError::ResourceBusy)
        );
        ready.registers.as_mut().expect("live adapter").words[REG_STATUS as usize / 4] |=
            STATUS_DEVICE_NEEDS_RESET;
        assert_eq!(
            ready.poll_completion(request),
            Err(BootBlockTransportError::TransportFailed)
        );
        ready.reset_for_quarantine().unwrap();
        assert_eq!(
            ready.submit_flush(),
            Err(BootBlockTransportError::RequestJournalFaulted)
        );
    }

    #[test]
    fn quiesce_stops_admission_drains_exact_request_and_closes_interrupt_path() {
        let mut memory = TestDma::new();
        let mut ready = activate(MockRegisters::modern(REQUIRED_FEATURES), &mut memory).unwrap();
        let request = ready.submit_read(4, 1).unwrap();
        ready.begin_quiesce().unwrap();
        assert_eq!(
            ready.submit_flush(),
            Err(BootBlockTransportError::QuiesceIncomplete)
        );
        assert_eq!(
            ready.prepare_quiesce_close(),
            Err(BootBlockTransportError::QuiesceIncomplete)
        );

        complete_request(&mut ready, 1, 0, 4097, VIRTIO_BLK_S_OK);
        assert!(matches!(
            ready.poll_completion(request).unwrap(),
            BootBlockPoll::Completed(_)
        ));
        let mut destination = [0; 4096];
        ready
            .copy_completed_read(request, &mut destination)
            .unwrap();
        ready.retire_completion(request).unwrap();
        ready.registers.as_mut().unwrap().words[REG_INTERRUPT_STATUS as usize / 4] = 0b01;

        let fact = ready.prepare_quiesce_close().unwrap();
        assert_eq!(fact.queue_reservation_epoch(), 9);
        assert_eq!(fact.last_retired_request_id(), request);
        assert_eq!(fact.resource().resource_digest(), [7; 32]);
        assert_eq!(
            ready.registers.as_ref().unwrap().words[REG_INTERRUPT_STATUS as usize / 4],
            0
        );
        ready.close_queue_after_quiesce().unwrap();
    }

    #[test]
    fn unknown_interrupt_status_cannot_mint_quiesce_fact() {
        let mut memory = TestDma::new();
        let mut ready = activate(MockRegisters::modern(REQUIRED_FEATURES), &mut memory).unwrap();
        ready.begin_quiesce().unwrap();
        ready.registers.as_mut().unwrap().words[REG_INTERRUPT_STATUS as usize / 4] = 0b100;
        assert_eq!(
            ready.prepare_quiesce_close(),
            Err(BootBlockTransportError::InterruptClosureFailed)
        );
    }
}
