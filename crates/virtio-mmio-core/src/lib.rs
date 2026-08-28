//! Authority-free modern VirtIO MMIO transport mechanism.
//!
//! This crate owns only the common reset, feature-negotiation, split-queue activation and
//! interrupt-closure algorithms. It discovers no device, maps no register, owns no DMA memory and
//! grants no capability. Device-specific configuration and request formats remain in driver
//! layers.

#![no_std]

pub const VIRTIO_MMIO_REQUIRED_BYTES: u64 = 0x100;
pub const VIRTIO_F_VERSION_1: u64 = 1 << 32;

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

pub const STATUS_ACKNOWLEDGE: u32 = 1;
pub const STATUS_DRIVER: u32 = 2;
pub const STATUS_DRIVER_OK: u32 = 4;
pub const STATUS_FEATURES_OK: u32 = 8;
pub const STATUS_DEVICE_NEEDS_RESET: u32 = 64;
pub const STATUS_FAILED: u32 = 128;

pub const VIRTIO_MMIO_MAGIC: u32 = 0x7472_6976;
pub const VIRTIO_MMIO_VERSION_MODERN: u32 = 2;
const RESET_POLL_LIMIT: usize = 64;
const MAX_SPLIT_QUEUE_SIZE: u32 = 32_768;

pub trait ModernMmioRegisterAccess {
    fn read32(&mut self, offset: u32) -> u32;
    fn write32(&mut self, offset: u32, value: u32);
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
            None
        } else {
            Some(Self {
                descriptor_table,
                driver_ring,
                device_ring,
            })
        }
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

/// Caller-selected transport facts. They contain no device identity or resource authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModernTransportPolicy {
    device_id: u32,
    queue_index: u16,
    queue_size: u32,
    required_features: u64,
    optional_features: u64,
    forbidden_features: u64,
}

impl ModernTransportPolicy {
    pub const fn new(
        device_id: u32,
        queue_index: u16,
        queue_size: u32,
        required_features: u64,
        optional_features: u64,
        forbidden_features: u64,
    ) -> Option<Self> {
        if device_id == 0
            || queue_size == 0
            || queue_size > MAX_SPLIT_QUEUE_SIZE
            || !queue_size.is_power_of_two()
            || required_features & VIRTIO_F_VERSION_1 == 0
            || required_features & optional_features != 0
            || required_features & forbidden_features != 0
            || optional_features & forbidden_features != 0
        {
            None
        } else {
            Some(Self {
                device_id,
                queue_index,
                queue_size,
                required_features,
                optional_features,
                forbidden_features,
            })
        }
    }

    pub const fn device_id(self) -> u32 {
        self.device_id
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

/// Immutable transport observation after FEATURES_OK, queue Ready and DRIVER_OK all hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModernTransportConfiguration {
    vendor_id: u32,
    offered_features: u64,
    negotiated_features: u64,
    queue_size_max: u32,
}

impl ModernTransportConfiguration {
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModernTransportError {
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
    DriverActivationFailed,
    TransportFailed,
    InterruptClosureFailed,
}

/// Reset status only. The caller still owns MMIO, queue memory and the physical device.
pub fn reset_device<R: ModernMmioRegisterAccess>(
    registers: &mut R,
) -> Result<(), ModernTransportError> {
    registers.write32(REG_STATUS, 0);
    for _ in 0..RESET_POLL_LIMIT {
        if registers.read32(REG_STATUS) == 0 {
            return Ok(());
        }
    }
    Err(ModernTransportError::DeviceResetFailed)
}

/// Reset a device already proven modern and verify that the selected queue is no longer Ready.
pub fn reset_modern_device<R: ModernMmioRegisterAccess>(
    registers: &mut R,
    queue_index: u16,
) -> Result<(), ModernTransportError> {
    reset_device(registers)?;
    registers.write32(REG_QUEUE_SEL, u32::from(queue_index));
    if registers.read32(REG_QUEUE_READY) == 0 {
        Ok(())
    } else {
        Err(ModernTransportError::DeviceResetFailed)
    }
}

/// Activate one already initialized and exclusively owned queue after a successful reset.
pub fn activate_after_reset<R: ModernMmioRegisterAccess>(
    registers: &mut R,
    policy: ModernTransportPolicy,
    queue: SplitQueuePlacement,
) -> Result<ModernTransportConfiguration, ModernTransportError> {
    if !queue_spans_are_disjoint(policy.queue_size, queue) {
        return Err(ModernTransportError::InvalidQueuePlacement);
    }
    if registers.read32(REG_MAGIC_VALUE) != VIRTIO_MMIO_MAGIC {
        return Err(ModernTransportError::WrongMagic);
    }
    if registers.read32(REG_VERSION) != VIRTIO_MMIO_VERSION_MODERN {
        return Err(ModernTransportError::UnsupportedTransportVersion);
    }
    if registers.read32(REG_DEVICE_ID) != policy.device_id {
        return Err(ModernTransportError::WrongDevice);
    }
    let vendor_id = registers.read32(REG_VENDOR_ID);

    write_status(registers, STATUS_ACKNOWLEDGE)?;
    write_status(registers, STATUS_ACKNOWLEDGE | STATUS_DRIVER)?;

    let offered_features = read_device_features(registers);
    if offered_features & policy.required_features != policy.required_features {
        return Err(ModernTransportError::MissingRequiredFeature);
    }
    if offered_features & policy.forbidden_features != 0 {
        return Err(ModernTransportError::ForbiddenFeature);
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
        return Err(ModernTransportError::DriverActivationFailed);
    }
    if feature_status & STATUS_FEATURES_OK == 0 {
        return Err(ModernTransportError::FeatureNegotiationRejected);
    }
    if feature_status & (STATUS_ACKNOWLEDGE | STATUS_DRIVER) != STATUS_ACKNOWLEDGE | STATUS_DRIVER {
        return Err(ModernTransportError::DriverActivationFailed);
    }

    registers.write32(REG_QUEUE_SEL, u32::from(policy.queue_index));
    if registers.read32(REG_QUEUE_READY) != 0 {
        return Err(ModernTransportError::QueueAlreadyActive);
    }
    let queue_size_max = registers.read32(REG_QUEUE_NUM_MAX);
    if queue_size_max < policy.queue_size {
        return Err(ModernTransportError::QueueTooSmall);
    }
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
        return Err(ModernTransportError::QueueActivationFailed);
    }

    write_status(
        registers,
        STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK,
    )?;
    ensure_operational(registers)?;
    Ok(ModernTransportConfiguration {
        vendor_id,
        offered_features,
        negotiated_features,
        queue_size_max,
    })
}

pub fn ensure_operational<R: ModernMmioRegisterAccess>(
    registers: &mut R,
) -> Result<(), ModernTransportError> {
    let status = registers.read32(REG_STATUS);
    let required = STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK;
    if status & required != required || status & (STATUS_DEVICE_NEEDS_RESET | STATUS_FAILED) != 0 {
        Err(ModernTransportError::TransportFailed)
    } else {
        Ok(())
    }
}

pub fn notify_queue<R: ModernMmioRegisterAccess>(registers: &mut R, queue_index: u16) {
    registers.write32(REG_QUEUE_NOTIFY, u32::from(queue_index));
}

pub fn close_interrupt_path<R: ModernMmioRegisterAccess>(
    registers: &mut R,
) -> Result<(), ModernTransportError> {
    let pending = registers.read32(REG_INTERRUPT_STATUS);
    if pending & !0b11 != 0 {
        return Err(ModernTransportError::InterruptClosureFailed);
    }
    if pending != 0 {
        registers.write32(REG_INTERRUPT_ACK, pending);
    }
    if registers.read32(REG_INTERRUPT_STATUS) != 0 {
        return Err(ModernTransportError::InterruptClosureFailed);
    }
    Ok(())
}

fn write_status<R: ModernMmioRegisterAccess>(
    registers: &mut R,
    status: u32,
) -> Result<(), ModernTransportError> {
    registers.write32(REG_STATUS, status);
    let actual = registers.read32(REG_STATUS);
    if actual & status != status || actual & (STATUS_DEVICE_NEEDS_RESET | STATUS_FAILED) != 0 {
        Err(ModernTransportError::DriverActivationFailed)
    } else {
        Ok(())
    }
}

fn read_device_features<R: ModernMmioRegisterAccess>(registers: &mut R) -> u64 {
    registers.write32(REG_DEVICE_FEATURES_SEL, 0);
    let low = u64::from(registers.read32(REG_DEVICE_FEATURES));
    registers.write32(REG_DEVICE_FEATURES_SEL, 1);
    let high = u64::from(registers.read32(REG_DEVICE_FEATURES));
    low | (high << 32)
}

fn write_driver_features<R: ModernMmioRegisterAccess>(registers: &mut R, features: u64) {
    registers.write32(REG_DRIVER_FEATURES_SEL, 0);
    registers.write32(REG_DRIVER_FEATURES, features as u32);
    registers.write32(REG_DRIVER_FEATURES_SEL, 1);
    registers.write32(REG_DRIVER_FEATURES, (features >> 32) as u32);
}

fn write_u64<R: ModernMmioRegisterAccess>(registers: &mut R, low: u32, high: u32, value: u64) {
    registers.write32(low, value as u32);
    registers.write32(high, (value >> 32) as u32);
}

fn queue_spans_are_disjoint(queue_size: u32, placement: SplitQueuePlacement) -> bool {
    let descriptor_bytes = u64::from(queue_size) * 16;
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

#[cfg(test)]
mod tests {
    use super::*;

    const REGISTER_WORDS: usize = 0x100 / 4;
    const DEVICE_ID: u32 = 4;
    const REQUIRED: u64 = VIRTIO_F_VERSION_1;

    struct MockRegisters {
        words: [u32; REGISTER_WORDS],
        device_features: u64,
        device_features_sel: u32,
        driver_features: u64,
        driver_features_sel: u32,
    }

    impl MockRegisters {
        fn modern(features: u64) -> Self {
            let mut words = [0; REGISTER_WORDS];
            words[REG_MAGIC_VALUE as usize / 4] = VIRTIO_MMIO_MAGIC;
            words[REG_VERSION as usize / 4] = VIRTIO_MMIO_VERSION_MODERN;
            words[REG_DEVICE_ID as usize / 4] = DEVICE_ID;
            words[REG_VENDOR_ID as usize / 4] = 0x554d_4551;
            words[REG_QUEUE_NUM_MAX as usize / 4] = 8;
            Self {
                words,
                device_features: features,
                device_features_sel: 0,
                driver_features: 0,
                driver_features_sel: 0,
            }
        }
    }

    impl ModernMmioRegisterAccess for MockRegisters {
        fn read32(&mut self, offset: u32) -> u32 {
            match offset {
                REG_DEVICE_FEATURES => {
                    if self.device_features_sel == 0 {
                        self.device_features as u32
                    } else {
                        (self.device_features >> 32) as u32
                    }
                }
                _ => self.words[offset as usize / 4],
            }
        }

        fn write32(&mut self, offset: u32, value: u32) {
            match offset {
                REG_DEVICE_FEATURES_SEL => self.device_features_sel = value,
                REG_DRIVER_FEATURES_SEL => self.driver_features_sel = value,
                REG_DRIVER_FEATURES => {
                    if self.driver_features_sel == 0 {
                        self.driver_features =
                            (self.driver_features & !u32::MAX as u64) | u64::from(value);
                    } else {
                        self.driver_features =
                            (self.driver_features & u32::MAX as u64) | (u64::from(value) << 32);
                    }
                }
                REG_STATUS if value == 0 => {
                    self.words[REG_STATUS as usize / 4] = 0;
                    self.words[REG_QUEUE_READY as usize / 4] = 0;
                }
                REG_INTERRUPT_ACK => self.words[REG_INTERRUPT_STATUS as usize / 4] &= !value,
                _ => self.words[offset as usize / 4] = value,
            }
        }
    }

    fn policy() -> ModernTransportPolicy {
        ModernTransportPolicy::new(DEVICE_ID, 0, 8, REQUIRED, 0, 0).unwrap()
    }

    fn placement() -> SplitQueuePlacement {
        SplitQueuePlacement::new(0x1000, 0x1080, 0x10a0).unwrap()
    }

    #[test]
    fn modern_transport_activates_exact_device_and_queue() {
        let mut registers = MockRegisters::modern(REQUIRED);
        reset_device(&mut registers).unwrap();
        let configuration = activate_after_reset(&mut registers, policy(), placement()).unwrap();
        assert_eq!(configuration.vendor_id(), 0x554d_4551);
        assert_eq!(configuration.negotiated_features(), REQUIRED);
        assert_eq!(configuration.queue_size_max(), 8);
        assert_eq!(registers.driver_features, REQUIRED);
        assert_eq!(registers.read32(REG_QUEUE_READY), 1);
        ensure_operational(&mut registers).unwrap();
    }

    #[test]
    fn wrong_device_feature_or_overlapping_queue_fails_closed() {
        let mut wrong = MockRegisters::modern(REQUIRED);
        wrong.words[REG_DEVICE_ID as usize / 4] = DEVICE_ID + 1;
        assert_eq!(
            activate_after_reset(&mut wrong, policy(), placement()),
            Err(ModernTransportError::WrongDevice)
        );

        let mut missing = MockRegisters::modern(0);
        assert_eq!(
            activate_after_reset(&mut missing, policy(), placement()),
            Err(ModernTransportError::MissingRequiredFeature)
        );

        let overlapping = SplitQueuePlacement::new(0x1000, 0x1010, 0x1020).unwrap();
        let mut registers = MockRegisters::modern(REQUIRED);
        assert_eq!(
            activate_after_reset(&mut registers, policy(), overlapping),
            Err(ModernTransportError::InvalidQueuePlacement)
        );
    }

    #[test]
    fn reset_and_interrupt_closure_are_explicit() {
        let mut registers = MockRegisters::modern(REQUIRED);
        registers.words[REG_QUEUE_READY as usize / 4] = 1;
        reset_modern_device(&mut registers, 0).unwrap();
        assert_eq!(registers.read32(REG_QUEUE_READY), 0);

        registers.words[REG_INTERRUPT_STATUS as usize / 4] = 0b11;
        close_interrupt_path(&mut registers).unwrap();
        assert_eq!(registers.read32(REG_INTERRUPT_STATUS), 0);

        registers.words[REG_INTERRUPT_STATUS as usize / 4] = 0b100;
        assert_eq!(
            close_interrupt_path(&mut registers),
            Err(ModernTransportError::InterruptClosureFailed)
        );
    }
}
