//! D124 modern-only VirtIO MMIO boot block transport.
//!
//! This module owns transport/config negotiation, not device selection, boot policy, storage
//! layout or DMA-memory allocation.  The caller must obtain one exact resource from D121/D123 and
//! pass queue addresses backed by an already pinned boot reservation.  Version 1 legacy registers
//! are intentionally absent.

#![allow(dead_code)]

#[cfg(not(target_arch = "riscv64"))]
use core::sync::atomic::{compiler_fence, Ordering};
use shared::device_gateway::PhysicalDeviceId;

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
// EVENT_IDX is not negotiated, so neither ring contains its optional trailing event field.
const BOOT_DRIVER_RING_BYTES: u64 = 4 + BOOT_VIRTQUEUE_SIZE as u64 * 2;
const BOOT_DEVICE_RING_BYTES: u64 = 4 + BOOT_VIRTQUEUE_SIZE as u64 * 8;
const RESET_POLL_LIMIT: usize = 64;
const CONFIG_SNAPSHOT_LIMIT: usize = 8;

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
    ResourceBusy,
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

/// Three split-ring regions from one already pinned, boot-reserved allocation.  This value proves
/// layout only; the unsafe constructor's caller remains responsible for physical ownership,
/// zeroing and lifetime.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BootVirtqueueMemory {
    descriptor_table: u64,
    driver_ring: u64,
    device_ring: u64,
    reservation_epoch: u64,
}

impl BootVirtqueueMemory {
    /// # Safety
    ///
    /// All three ranges must be disjoint subranges of one live `Wired + Pinned`, VU-invisible boot
    /// reservation owned exclusively by this adapter.  They must stay pinned until reset/quiesce.
    pub(crate) unsafe fn from_pinned_boot_reservation(
        descriptor_table: u64,
        driver_ring: u64,
        device_ring: u64,
        reservation_epoch: u64,
    ) -> Option<Self> {
        if reservation_epoch == 0
            || descriptor_table == 0
            || driver_ring == 0
            || device_ring == 0
            || descriptor_table % 16 != 0
            || driver_ring % 2 != 0
            || device_ring % 4 != 0
            || !range_is_valid(descriptor_table, BOOT_DESC_BYTES)
            || !range_is_valid(driver_ring, BOOT_DRIVER_RING_BYTES)
            || !range_is_valid(device_ring, BOOT_DEVICE_RING_BYTES)
            || ranges_overlap(
                descriptor_table,
                BOOT_DESC_BYTES,
                driver_ring,
                BOOT_DRIVER_RING_BYTES,
            )
            || ranges_overlap(
                descriptor_table,
                BOOT_DESC_BYTES,
                device_ring,
                BOOT_DEVICE_RING_BYTES,
            )
            || ranges_overlap(
                driver_ring,
                BOOT_DRIVER_RING_BYTES,
                device_ring,
                BOOT_DEVICE_RING_BYTES,
            )
        {
            None
        } else {
            Some(Self {
                descriptor_table,
                driver_ring,
                device_ring,
                reservation_epoch,
            })
        }
    }

    pub(crate) const fn reservation_epoch(&self) -> u64 {
        self.reservation_epoch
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

/// Live queue ownership.  Dropping without an explicit handoff resets the device best-effort;
/// callers needing a quiesce receipt must later use the request-aware closure path rather than
/// treating Drop as proof.
#[must_use = "a live boot queue must be explicitly quiesced or retained by its owner"]
pub(crate) struct ReadyModernVirtioBlock<R: VirtioMmioRegisters> {
    registers: Option<R>,
    resource: BootBlockResourceFact,
    queue_reservation_epoch: u64,
    reset_complete: bool,
}

impl<R: VirtioMmioRegisters> ReadyModernVirtioBlock<R> {
    pub(crate) const fn resource_fact(&self) -> BootBlockResourceFact {
        self.resource
    }

    pub(crate) const fn queue_reservation_epoch(&self) -> u64 {
        self.queue_reservation_epoch
    }

    /// Reset the transport and return its register owner.  This proves the MMIO reset handshake,
    /// but by itself is not a D123 source-seal/quiesce receipt because request/DMA journals are not
    /// yet part of this slice.
    pub(crate) fn reset_in_place(&mut self) -> Result<(), BootBlockTransportError> {
        if self.reset_complete {
            return Ok(());
        }
        let registers = self
            .registers
            .as_mut()
            .expect("live adapter must own its register bank");
        reset_modern_device(registers)?;
        self.reset_complete = true;
        Ok(())
    }

    #[cfg(test)]
    fn into_reset_registers(mut self) -> Result<R, BootBlockTransportError> {
        self.reset_in_place()?;
        Ok(self
            .registers
            .take()
            .expect("reset test adapter must retain its register bank"))
    }
}

impl<R: VirtioMmioRegisters> Drop for ReadyModernVirtioBlock<R> {
    fn drop(&mut self) {
        if !self.reset_complete {
            let Some(registers) = self.registers.as_mut() else {
                return;
            };
            let _ = reset_modern_device(registers);
        }
    }
}

/// Perform the only D124 activation path.  The resource digest has already been selected from the
/// D121 inventory by D123; disk bytes and device enumeration never supply it.
pub(crate) fn activate_modern_virtio_block<R: VirtioMmioRegisters>(
    mut registers: R,
    resource_digest: [u8; 32],
    physical_device: PhysicalDeviceId,
    resource_revision: u64,
    queue: BootVirtqueueMemory,
) -> Result<ReadyModernVirtioBlock<R>, BootBlockTransportError> {
    if digest_is_zero(&resource_digest) || resource_revision == 0 {
        return Err(BootBlockTransportError::InvalidMmioResource);
    }
    reset_device(&mut registers)?;
    let queue_reservation_epoch = queue.reservation_epoch();
    let result = activate_after_reset(
        &mut registers,
        resource_digest,
        physical_device,
        resource_revision,
        &queue,
    );
    match result {
        Ok(resource) => Ok(ReadyModernVirtioBlock {
            registers: Some(registers),
            resource,
            queue_reservation_epoch,
            reset_complete: false,
        }),
        Err(error) => {
            let reset = match error {
                BootBlockTransportError::WrongMagic
                | BootBlockTransportError::UnsupportedTransportVersion
                | BootBlockTransportError::WrongDevice => reset_device(&mut registers),
                _ => reset_modern_device(&mut registers),
            };
            if reset.is_err() {
                Err(BootBlockTransportError::DeviceResetFailed)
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
        queue.descriptor_table,
    );
    write_u64(
        registers,
        REG_QUEUE_DRIVER_LOW,
        REG_QUEUE_DRIVER_HIGH,
        queue.driver_ring,
    );
    write_u64(
        registers,
        REG_QUEUE_DEVICE_LOW,
        REG_QUEUE_DEVICE_HIGH,
        queue.device_ring,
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

const fn range_is_valid(start: u64, bytes: u64) -> bool {
    bytes != 0 && start.checked_add(bytes).is_some()
}

const fn ranges_overlap(left: u64, left_bytes: u64, right: u64, right_bytes: u64) -> bool {
    left < right + right_bytes && right < left + left_bytes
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
                _ => self.words[offset as usize / 4] = value,
            }
        }
    }

    fn queue() -> BootVirtqueueMemory {
        // SAFETY: test-only disjoint aligned synthetic physical ranges.
        unsafe {
            BootVirtqueueMemory::from_pinned_boot_reservation(0x1000, 0x2000, 0x3000, 9).unwrap()
        }
    }

    fn activate(
        registers: MockRegisters,
    ) -> Result<ReadyModernVirtioBlock<MockRegisters>, BootBlockTransportError> {
        activate_modern_virtio_block(
            registers,
            [7; 32],
            PhysicalDeviceId::new(2, 3).unwrap(),
            5,
            queue(),
        )
    }

    #[test]
    fn modern_activation_negotiates_only_required_features_and_converts_capacity() {
        let registers = MockRegisters::modern(REQUIRED_FEATURES | (1 << 28) | (1 << 34));
        let ready = activate(registers).unwrap();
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
            activate(wrong_magic).err().unwrap(),
            BootBlockTransportError::WrongMagic
        );

        let mut legacy = MockRegisters::modern(REQUIRED_FEATURES);
        legacy.words[REG_VERSION as usize / 4] = 1;
        assert_eq!(
            activate(legacy).err().unwrap(),
            BootBlockTransportError::UnsupportedTransportVersion
        );

        let mut wrong = MockRegisters::modern(REQUIRED_FEATURES);
        wrong.words[REG_DEVICE_ID as usize / 4] = 4;
        assert_eq!(
            activate(wrong).err().unwrap(),
            BootBlockTransportError::WrongDevice
        );

        for missing in [
            VIRTIO_F_VERSION_1,
            VIRTIO_BLK_F_BLK_SIZE,
            VIRTIO_BLK_F_FLUSH,
        ] {
            assert_eq!(
                activate(MockRegisters::modern(REQUIRED_FEATURES & !missing))
                    .err()
                    .unwrap(),
                BootBlockTransportError::MissingRequiredFeature
            );
        }

        assert_eq!(
            activate(MockRegisters::modern(REQUIRED_FEATURES | VIRTIO_BLK_F_RO,))
                .err()
                .unwrap(),
            BootBlockTransportError::ReadOnlyDevice
        );
    }

    #[test]
    fn queue_feature_and_config_failures_never_leave_driver_ready() {
        let mut small = MockRegisters::modern(REQUIRED_FEATURES);
        small.words[REG_QUEUE_NUM_MAX as usize / 4] = 4;
        assert_eq!(
            activate(small).err().unwrap(),
            BootBlockTransportError::QueueTooSmall
        );

        let mut rejected = MockRegisters::modern(REQUIRED_FEATURES);
        rejected.reject_features = true;
        assert_eq!(
            activate(rejected).err().unwrap(),
            BootBlockTransportError::FeatureNegotiationRejected
        );

        let mut unstable = MockRegisters::modern(REQUIRED_FEATURES);
        unstable.unstable_config = true;
        assert_eq!(
            activate(unstable).err().unwrap(),
            BootBlockTransportError::UnstableConfiguration
        );

        let mut invalid = MockRegisters::modern(REQUIRED_FEATURES);
        invalid.words[REG_CONFIG_BLOCK_SIZE as usize / 4] = 2048;
        invalid.words[REG_CONFIG_CAPACITY_LOW as usize / 4] = 3;
        assert_eq!(
            activate(invalid).err().unwrap(),
            BootBlockTransportError::InvalidBlockGeometry
        );

        let mut overflow = MockRegisters::modern(REQUIRED_FEATURES);
        overflow.words[REG_CONFIG_CAPACITY_LOW as usize / 4] = u32::MAX;
        overflow.words[REG_CONFIG_CAPACITY_HIGH as usize / 4] = u32::MAX;
        assert_eq!(
            activate(overflow).err().unwrap(),
            BootBlockTransportError::CapacityOverflow
        );

        let mut queue_rejected = MockRegisters::modern(REQUIRED_FEATURES);
        queue_rejected.reject_queue_ready = true;
        assert_eq!(
            activate(queue_rejected).err().unwrap(),
            BootBlockTransportError::QueueActivationFailed
        );

        let mut reset_failed = MockRegisters::modern(REQUIRED_FEATURES);
        reset_failed.fail_reset = true;
        assert_eq!(
            activate(reset_failed).err().unwrap(),
            BootBlockTransportError::DeviceResetFailed
        );
    }

    #[test]
    fn pinned_queue_layout_is_exact_and_disjoint() {
        // SAFETY: constructors are exercised only with synthetic values and no MMIO/DMA occurs.
        unsafe {
            assert!(
                BootVirtqueueMemory::from_pinned_boot_reservation(0x1000, 0x2000, 0x3000, 1)
                    .is_some()
            );
            assert!(
                BootVirtqueueMemory::from_pinned_boot_reservation(0x1000, 0x1040, 0x3000, 1)
                    .is_none()
            );
            assert!(
                BootVirtqueueMemory::from_pinned_boot_reservation(0x1001, 0x2000, 0x3000, 1)
                    .is_none()
            );
            assert!(BootVirtqueueMemory::from_pinned_boot_reservation(
                u64::MAX - 63,
                0x2000,
                0x3000,
                1,
            )
            .is_none());
        }
    }
}
