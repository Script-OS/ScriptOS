//! Authority-free modern VirtIO MMIO block transport mechanism.
//!
//! The crate neither discovers devices nor owns MMIO, interrupts, DMA memory or a block
//! namespace. Callers must already hold those authorities and supply one exact register adapter
//! plus a validated split-queue placement. The same mechanism is used by HiveBase's protected
//! boot reader and the later VU block driver; policy and lifetime closure stay in those adapters.

#![no_std]

pub const VIRTIO_MMIO_REQUIRED_BYTES: u64 = 0x118;
pub const VIRTIO_F_VERSION_1: u64 = 1 << 32;
pub const VIRTIO_BLK_F_RO: u64 = 1 << 5;
pub const VIRTIO_BLK_F_BLK_SIZE: u64 = 1 << 6;
pub const VIRTIO_BLK_F_FLUSH: u64 = 1 << 9;

pub const REG_MAGIC_VALUE: u32 = 0x000;
pub const REG_VERSION: u32 = 0x004;
pub const REG_DEVICE_ID: u32 = 0x008;
pub const REG_VENDOR_ID: u32 = 0x00c;
pub const REG_DEVICE_FEATURES: u32 = 0x010;
pub const REG_DEVICE_FEATURES_SEL: u32 = 0x014;
pub const REG_DRIVER_FEATURES: u32 = 0x020;
pub const REG_DRIVER_FEATURES_SEL: u32 = 0x024;
pub const REG_QUEUE_SEL: u32 = 0x030;
pub const REG_QUEUE_NUM_MAX: u32 = 0x034;
pub const REG_QUEUE_NUM: u32 = 0x038;
pub const REG_QUEUE_READY: u32 = 0x044;
pub const REG_QUEUE_NOTIFY: u32 = 0x050;
pub const REG_INTERRUPT_STATUS: u32 = 0x060;
pub const REG_INTERRUPT_ACK: u32 = 0x064;
pub const REG_STATUS: u32 = 0x070;
pub const REG_QUEUE_DESC_LOW: u32 = 0x080;
pub const REG_QUEUE_DESC_HIGH: u32 = 0x084;
pub const REG_QUEUE_DRIVER_LOW: u32 = 0x090;
pub const REG_QUEUE_DRIVER_HIGH: u32 = 0x094;
pub const REG_QUEUE_DEVICE_LOW: u32 = 0x0a0;
pub const REG_QUEUE_DEVICE_HIGH: u32 = 0x0a4;
pub const REG_CONFIG_GENERATION: u32 = 0x0fc;
pub const REG_CONFIG_CAPACITY_LOW: u32 = 0x100;
pub const REG_CONFIG_CAPACITY_HIGH: u32 = 0x104;
pub const REG_CONFIG_BLOCK_SIZE: u32 = 0x114;

pub const STATUS_ACKNOWLEDGE: u32 = 1;
pub const STATUS_DRIVER: u32 = 2;
pub const STATUS_DRIVER_OK: u32 = 4;
pub const STATUS_FEATURES_OK: u32 = 8;
pub const STATUS_DEVICE_NEEDS_RESET: u32 = 64;
pub const STATUS_FAILED: u32 = 128;

const VIRTIO_MMIO_MAGIC: u32 = 0x7472_6976;
const VIRTIO_MMIO_VERSION_MODERN: u32 = 2;
const VIRTIO_DEVICE_BLOCK: u32 = 2;
const RESET_POLL_LIMIT: usize = 64;
const CONFIG_SNAPSHOT_LIMIT: usize = 8;
const MAX_SPLIT_QUEUE_SIZE: u32 = 32_768;

pub trait ModernBlockRegisterAccess {
    fn read32(&mut self, offset: u32) -> u32;
    fn write32(&mut self, offset: u32, value: u32);
}

/// Caller-selected transport policy. It contains no device or resource identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModernBlockPolicy {
    queue_index: u16,
    queue_size: u32,
    required_features: u64,
    optional_features: u64,
    forbidden_features: u64,
}

impl ModernBlockPolicy {
    pub const fn new(
        queue_index: u16,
        queue_size: u32,
        required_features: u64,
        optional_features: u64,
        forbidden_features: u64,
    ) -> Option<Self> {
        if queue_size == 0
            || queue_size > MAX_SPLIT_QUEUE_SIZE
            || !queue_size.is_power_of_two()
            || required_features & VIRTIO_F_VERSION_1 == 0
            || required_features & optional_features != 0
            || required_features & forbidden_features != 0
            || optional_features & forbidden_features != 0
        {
            return None;
        }
        Some(Self {
            queue_index,
            queue_size,
            required_features,
            optional_features,
            forbidden_features,
        })
    }

    pub const fn queue_index(self) -> u16 {
        self.queue_index
    }

    pub const fn queue_size(self) -> u32 {
        self.queue_size
    }

    pub const fn required_features(self) -> u64 {
        self.required_features
    }

    pub const fn optional_features(self) -> u64 {
        self.optional_features
    }

    pub const fn forbidden_features(self) -> u64 {
        self.forbidden_features
    }
}

/// Exact device-visible addresses for one already pinned split queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitQueuePlacement {
    descriptor_table: u64,
    driver_ring: u64,
    device_ring: u64,
}

impl SplitQueuePlacement {
    pub const fn new(descriptor_table: u64, driver_ring: u64, device_ring: u64) -> Option<Self> {
        if descriptor_table == 0
            || !descriptor_table.is_multiple_of(16)
            || driver_ring == 0
            || !driver_ring.is_multiple_of(2)
            || device_ring == 0
            || !device_ring.is_multiple_of(4)
        {
            return None;
        }
        Some(Self {
            descriptor_table,
            driver_ring,
            device_ring,
        })
    }

    pub const fn descriptor_table(self) -> u64 {
        self.descriptor_table
    }

    pub const fn driver_ring(self) -> u64 {
        self.driver_ring
    }

    pub const fn device_ring(self) -> u64 {
        self.device_ring
    }
}

/// Immutable observation produced after FEATURES_OK, queue activation and DRIVER_OK all hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModernBlockConfiguration {
    vendor_id: u32,
    offered_features: u64,
    negotiated_features: u64,
    queue_size_max: u32,
    logical_block_bytes: u32,
    capacity_sectors: u64,
    capacity_blocks: u64,
}

impl ModernBlockConfiguration {
    pub const fn vendor_id(self) -> u32 {
        self.vendor_id
    }

    pub const fn offered_features(self) -> u64 {
        self.offered_features
    }

    pub const fn negotiated_features(self) -> u64 {
        self.negotiated_features
    }

    pub const fn queue_size_max(self) -> u32 {
        self.queue_size_max
    }

    pub const fn logical_block_bytes(self) -> u32 {
        self.logical_block_bytes
    }

    pub const fn capacity_sectors(self) -> u64 {
        self.capacity_sectors
    }

    pub const fn capacity_blocks(self) -> u64 {
        self.capacity_blocks
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModernBlockTransportError {
    InvalidQueuePlacement,
    DeviceResetFailed,
    WrongMagic,
    UnsupportedTransportVersion,
    WrongDevice,
    MissingRequiredFeature,
    ForbiddenFeature,
    FeatureNegotiationRejected,
    QueueAlreadyActive,
    QueueTooSmall,
    QueueActivationFailed,
    UnstableConfiguration,
    InvalidBlockGeometry,
    CapacityOverflow,
    DriverActivationFailed,
    TransportFailed,
    InterruptClosureFailed,
}

/// Reset status only. The caller still owns MMIO, queue memory and the physical device.
pub fn reset_device<R: ModernBlockRegisterAccess>(
    registers: &mut R,
) -> Result<(), ModernBlockTransportError> {
    registers.write32(REG_STATUS, 0);
    for _ in 0..RESET_POLL_LIMIT {
        if registers.read32(REG_STATUS) == 0 {
            return Ok(());
        }
    }
    Err(ModernBlockTransportError::DeviceResetFailed)
}

/// Reset a device already proven to be modern and verify that queue zero is no longer Ready.
pub fn reset_modern_device<R: ModernBlockRegisterAccess>(
    registers: &mut R,
    queue_index: u16,
) -> Result<(), ModernBlockTransportError> {
    reset_device(registers)?;
    registers.write32(REG_QUEUE_SEL, u32::from(queue_index));
    if registers.read32(REG_QUEUE_READY) == 0 {
        Ok(())
    } else {
        Err(ModernBlockTransportError::DeviceResetFailed)
    }
}

/// Activate after the caller has reset the device and initialized its exclusively owned queue
/// memory. On error the caller must reset again before releasing or reusing that memory.
pub fn activate_after_reset<R: ModernBlockRegisterAccess>(
    registers: &mut R,
    policy: ModernBlockPolicy,
    queue: SplitQueuePlacement,
) -> Result<ModernBlockConfiguration, ModernBlockTransportError> {
    if !queue_spans_are_disjoint(policy.queue_size, queue) {
        return Err(ModernBlockTransportError::InvalidQueuePlacement);
    }
    if registers.read32(REG_MAGIC_VALUE) != VIRTIO_MMIO_MAGIC {
        return Err(ModernBlockTransportError::WrongMagic);
    }
    if registers.read32(REG_VERSION) != VIRTIO_MMIO_VERSION_MODERN {
        return Err(ModernBlockTransportError::UnsupportedTransportVersion);
    }
    if registers.read32(REG_DEVICE_ID) != VIRTIO_DEVICE_BLOCK {
        return Err(ModernBlockTransportError::WrongDevice);
    }
    let vendor_id = registers.read32(REG_VENDOR_ID);

    write_status(registers, STATUS_ACKNOWLEDGE)?;
    write_status(registers, STATUS_ACKNOWLEDGE | STATUS_DRIVER)?;

    let offered_features = read_device_features(registers);
    if offered_features & policy.required_features != policy.required_features {
        return Err(ModernBlockTransportError::MissingRequiredFeature);
    }
    if offered_features & policy.forbidden_features != 0 {
        return Err(ModernBlockTransportError::ForbiddenFeature);
    }
    let negotiated_features =
        policy.required_features | (offered_features & policy.optional_features);
    write_driver_features(registers, negotiated_features);
    registers.write32(
        REG_STATUS,
        STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK,
    );
    let feature_status = registers.read32(REG_STATUS);
    if feature_status & (STATUS_DEVICE_NEEDS_RESET | STATUS_FAILED) != 0 {
        return Err(ModernBlockTransportError::DriverActivationFailed);
    }
    if feature_status & STATUS_FEATURES_OK == 0 {
        return Err(ModernBlockTransportError::FeatureNegotiationRejected);
    }
    if feature_status & (STATUS_ACKNOWLEDGE | STATUS_DRIVER) != STATUS_ACKNOWLEDGE | STATUS_DRIVER {
        return Err(ModernBlockTransportError::DriverActivationFailed);
    }

    registers.write32(REG_QUEUE_SEL, u32::from(policy.queue_index));
    if registers.read32(REG_QUEUE_READY) != 0 {
        return Err(ModernBlockTransportError::QueueAlreadyActive);
    }
    let queue_size_max = registers.read32(REG_QUEUE_NUM_MAX);
    if queue_size_max < policy.queue_size {
        return Err(ModernBlockTransportError::QueueTooSmall);
    }
    let (capacity_sectors, logical_block_bytes, capacity_blocks) =
        read_stable_block_config(registers, negotiated_features)?;

    registers.write32(REG_QUEUE_NUM, policy.queue_size);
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
        return Err(ModernBlockTransportError::QueueActivationFailed);
    }

    write_status(
        registers,
        STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK,
    )?;
    ensure_operational(registers)?;
    Ok(ModernBlockConfiguration {
        vendor_id,
        offered_features,
        negotiated_features,
        queue_size_max,
        logical_block_bytes,
        capacity_sectors,
        capacity_blocks,
    })
}

pub fn ensure_operational<R: ModernBlockRegisterAccess>(
    registers: &mut R,
) -> Result<(), ModernBlockTransportError> {
    let status = registers.read32(REG_STATUS);
    let required = STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK;
    if status & required != required || status & (STATUS_DEVICE_NEEDS_RESET | STATUS_FAILED) != 0 {
        Err(ModernBlockTransportError::TransportFailed)
    } else {
        Ok(())
    }
}

pub fn notify_queue<R: ModernBlockRegisterAccess>(registers: &mut R, queue_index: u16) {
    registers.write32(REG_QUEUE_NOTIFY, u32::from(queue_index));
}

pub fn close_interrupt_path<R: ModernBlockRegisterAccess>(
    registers: &mut R,
) -> Result<(), ModernBlockTransportError> {
    let pending = registers.read32(REG_INTERRUPT_STATUS);
    if pending & !0b11 != 0 {
        return Err(ModernBlockTransportError::InterruptClosureFailed);
    }
    if pending != 0 {
        registers.write32(REG_INTERRUPT_ACK, pending);
    }
    if registers.read32(REG_INTERRUPT_STATUS) != 0 {
        return Err(ModernBlockTransportError::InterruptClosureFailed);
    }
    Ok(())
}

fn write_status<R: ModernBlockRegisterAccess>(
    registers: &mut R,
    status: u32,
) -> Result<(), ModernBlockTransportError> {
    registers.write32(REG_STATUS, status);
    let actual = registers.read32(REG_STATUS);
    if actual & status != status || actual & (STATUS_DEVICE_NEEDS_RESET | STATUS_FAILED) != 0 {
        Err(ModernBlockTransportError::DriverActivationFailed)
    } else {
        Ok(())
    }
}

fn read_device_features<R: ModernBlockRegisterAccess>(registers: &mut R) -> u64 {
    registers.write32(REG_DEVICE_FEATURES_SEL, 0);
    let low = u64::from(registers.read32(REG_DEVICE_FEATURES));
    registers.write32(REG_DEVICE_FEATURES_SEL, 1);
    let high = u64::from(registers.read32(REG_DEVICE_FEATURES));
    low | (high << 32)
}

fn write_driver_features<R: ModernBlockRegisterAccess>(registers: &mut R, features: u64) {
    registers.write32(REG_DRIVER_FEATURES_SEL, 0);
    registers.write32(REG_DRIVER_FEATURES, features as u32);
    registers.write32(REG_DRIVER_FEATURES_SEL, 1);
    registers.write32(REG_DRIVER_FEATURES, (features >> 32) as u32);
}

fn read_stable_block_config<R: ModernBlockRegisterAccess>(
    registers: &mut R,
    negotiated_features: u64,
) -> Result<(u64, u32, u64), ModernBlockTransportError> {
    for _ in 0..CONFIG_SNAPSHOT_LIMIT {
        let before = registers.read32(REG_CONFIG_GENERATION);
        let capacity_sectors = u64::from(registers.read32(REG_CONFIG_CAPACITY_LOW))
            | (u64::from(registers.read32(REG_CONFIG_CAPACITY_HIGH)) << 32);
        let logical_block_bytes = if negotiated_features & VIRTIO_BLK_F_BLK_SIZE != 0 {
            registers.read32(REG_CONFIG_BLOCK_SIZE)
        } else {
            512
        };
        let after = registers.read32(REG_CONFIG_GENERATION);
        if before != after {
            continue;
        }
        if !valid_logical_block_size(logical_block_bytes) || capacity_sectors == 0 {
            return Err(ModernBlockTransportError::InvalidBlockGeometry);
        }
        let capacity_bytes = capacity_sectors
            .checked_mul(512)
            .ok_or(ModernBlockTransportError::CapacityOverflow)?;
        if capacity_bytes % u64::from(logical_block_bytes) != 0 {
            return Err(ModernBlockTransportError::InvalidBlockGeometry);
        }
        let capacity_blocks = capacity_bytes / u64::from(logical_block_bytes);
        if capacity_blocks == 0 {
            return Err(ModernBlockTransportError::InvalidBlockGeometry);
        }
        return Ok((capacity_sectors, logical_block_bytes, capacity_blocks));
    }
    Err(ModernBlockTransportError::UnstableConfiguration)
}

fn write_u64<R: ModernBlockRegisterAccess>(registers: &mut R, low: u32, high: u32, value: u64) {
    registers.write32(low, value as u32);
    registers.write32(high, (value >> 32) as u32);
}

fn queue_spans_are_disjoint(queue_size: u32, placement: SplitQueuePlacement) -> bool {
    let descriptor_bytes = u64::from(queue_size) * 16;
    // Split rings retain their trailing event field even when EVENT_IDX is not negotiated.
    let driver_bytes = 6 + u64::from(queue_size) * 2;
    let device_bytes = 6 + u64::from(queue_size) * 8;
    let Some(descriptor_end) = placement.descriptor_table.checked_add(descriptor_bytes) else {
        return false;
    };
    let Some(driver_end) = placement.driver_ring.checked_add(driver_bytes) else {
        return false;
    };
    let Some(device_end) = placement.device_ring.checked_add(device_bytes) else {
        return false;
    };
    ranges_disjoint(
        placement.descriptor_table,
        descriptor_end,
        placement.driver_ring,
        driver_end,
    ) && ranges_disjoint(
        placement.descriptor_table,
        descriptor_end,
        placement.device_ring,
        device_end,
    ) && ranges_disjoint(
        placement.driver_ring,
        driver_end,
        placement.device_ring,
        device_end,
    )
}

const fn ranges_disjoint(left_start: u64, left_end: u64, right_start: u64, right_end: u64) -> bool {
    left_end <= right_start || right_end <= left_start
}

const fn valid_logical_block_size(bytes: u32) -> bool {
    bytes >= 512 && bytes <= 4096 && bytes.is_power_of_two()
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGISTER_WORDS: usize = 0x200 / 4;
    const REQUIRED: u64 = VIRTIO_F_VERSION_1 | VIRTIO_BLK_F_BLK_SIZE | VIRTIO_BLK_F_FLUSH;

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
            }
        }
    }

    impl ModernBlockRegisterAccess for MockRegisters {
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
                REG_INTERRUPT_ACK => {
                    self.words[REG_INTERRUPT_STATUS as usize / 4] &= !value;
                }
                _ => self.words[offset as usize / 4] = value,
            }
        }
    }

    fn policy() -> ModernBlockPolicy {
        ModernBlockPolicy::new(0, 8, REQUIRED, 0, VIRTIO_BLK_F_RO).unwrap()
    }

    fn queue() -> SplitQueuePlacement {
        SplitQueuePlacement::new(0x1000, 0x1080, 0x1098).unwrap()
    }

    #[test]
    fn policy_and_queue_placement_are_checked_without_authority_claims() {
        assert!(ModernBlockPolicy::new(0, 0, REQUIRED, 0, VIRTIO_BLK_F_RO).is_none());
        assert!(ModernBlockPolicy::new(0, 3, REQUIRED, 0, VIRTIO_BLK_F_RO).is_none());
        assert!(ModernBlockPolicy::new(0, 8, REQUIRED & !VIRTIO_F_VERSION_1, 0, 0).is_none());
        assert!(ModernBlockPolicy::new(0, 8, REQUIRED, VIRTIO_BLK_F_FLUSH, 0).is_none());
        assert!(SplitQueuePlacement::new(0, 0x1080, 0x1098).is_none());
        assert!(SplitQueuePlacement::new(0x1001, 0x1080, 0x1098).is_none());
        let mut registers = MockRegisters::modern(REQUIRED);
        assert_eq!(
            activate_after_reset(
                &mut registers,
                policy(),
                SplitQueuePlacement::new(0x1000, 0x1070, 0x1098).unwrap(),
            ),
            Err(ModernBlockTransportError::InvalidQueuePlacement)
        );
    }

    #[test]
    fn modern_activation_negotiates_exact_features_and_geometry() {
        let mut registers = MockRegisters::modern(REQUIRED | (1 << 28) | (1 << 34));
        reset_device(&mut registers).unwrap();
        let configured = activate_after_reset(&mut registers, policy(), queue()).unwrap();
        assert_eq!(configured.vendor_id(), 0x554d_4551);
        assert_eq!(
            configured.offered_features(),
            REQUIRED | (1 << 28) | (1 << 34)
        );
        assert_eq!(configured.negotiated_features(), REQUIRED);
        assert_eq!(configured.queue_size_max(), 128);
        assert_eq!(configured.logical_block_bytes(), 4096);
        assert_eq!(configured.capacity_sectors(), 32_768);
        assert_eq!(configured.capacity_blocks(), 4096);
        assert_eq!(registers.driver_features, REQUIRED);
        ensure_operational(&mut registers).unwrap();
        reset_modern_device(&mut registers, 0).unwrap();
    }

    #[test]
    fn legacy_features_and_unstable_geometry_fail_closed() {
        let mut legacy = MockRegisters::modern(REQUIRED);
        legacy.words[REG_VERSION as usize / 4] = 1;
        assert_eq!(
            activate_after_reset(&mut legacy, policy(), queue()),
            Err(ModernBlockTransportError::UnsupportedTransportVersion)
        );

        for missing in [
            VIRTIO_F_VERSION_1,
            VIRTIO_BLK_F_BLK_SIZE,
            VIRTIO_BLK_F_FLUSH,
        ] {
            let mut registers = MockRegisters::modern(REQUIRED & !missing);
            assert_eq!(
                activate_after_reset(&mut registers, policy(), queue()),
                Err(ModernBlockTransportError::MissingRequiredFeature)
            );
        }

        let mut read_only = MockRegisters::modern(REQUIRED | VIRTIO_BLK_F_RO);
        assert_eq!(
            activate_after_reset(&mut read_only, policy(), queue()),
            Err(ModernBlockTransportError::ForbiddenFeature)
        );

        let mut unstable = MockRegisters::modern(REQUIRED);
        unstable.unstable_config = true;
        assert_eq!(
            activate_after_reset(&mut unstable, policy(), queue()),
            Err(ModernBlockTransportError::UnstableConfiguration)
        );
    }

    #[test]
    fn rejected_features_queue_and_reset_remain_structured() {
        let mut rejected = MockRegisters::modern(REQUIRED);
        rejected.reject_features = true;
        assert_eq!(
            activate_after_reset(&mut rejected, policy(), queue()),
            Err(ModernBlockTransportError::FeatureNegotiationRejected)
        );

        let mut queue_rejected = MockRegisters::modern(REQUIRED);
        queue_rejected.reject_queue_ready = true;
        assert_eq!(
            activate_after_reset(&mut queue_rejected, policy(), queue()),
            Err(ModernBlockTransportError::QueueActivationFailed)
        );

        let mut reset_failed = MockRegisters::modern(REQUIRED);
        reset_failed.fail_reset = true;
        assert_eq!(
            reset_device(&mut reset_failed),
            Err(ModernBlockTransportError::DeviceResetFailed)
        );
    }

    #[test]
    fn interrupt_closure_rejects_unknown_status_bits() {
        let mut registers = MockRegisters::modern(REQUIRED);
        registers.words[REG_INTERRUPT_STATUS as usize / 4] = 0b11;
        close_interrupt_path(&mut registers).unwrap();
        registers.words[REG_INTERRUPT_STATUS as usize / 4] = 0b100;
        assert_eq!(
            close_interrupt_path(&mut registers),
            Err(ModernBlockTransportError::InterruptClosureFailed)
        );
    }
}
