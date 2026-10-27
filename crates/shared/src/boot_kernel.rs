//! Canonical SoS kernel bootstrap-plan v1 contract.
//!
//! This decoder is authority-free. It validates the signed load-ready intent but cannot choose
//! guest/host physical placement, reserve frames, publish a G-stage root, or authorize kernel
//! execution.

use crate::boot_bundle::{MAX_BOOT_BUNDLE_BYTES, MAX_BOOT_OBJECTS};
use crate::boot_private_handoff::{
    BOOT_PRIVATE_CONTROL_BACKING_BYTES, BOOT_PRIVATE_CONTROL_WINDOW_BASE,
    BOOT_PRIVATE_SOURCE_WINDOW_BASE,
};

pub const KERNEL_BOOTSTRAP_PLAN_MAGIC: [u8; 8] = *b"SOSKERN1";
pub const KERNEL_BOOTSTRAP_PLAN_VERSION: u16 = 1;
pub const KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES: usize = 128;
pub const KERNEL_BOOTSTRAP_MAPPING_BYTES: usize = 64;
pub const KERNEL_BOOTSTRAP_FLAGS: u32 = (1 << 0) | (1 << 1) | (1 << 2);
pub const KERNEL_BOOTSTRAP_MIN_MAPPINGS: u32 = 4;
pub const KERNEL_BOOTSTRAP_MAX_MAPPINGS: u32 = 12;
pub const KERNEL_BOOTSTRAP_PLACEMENT_GROUPS: u32 = 3;
pub const KERNEL_PAGE_BYTES: u64 = 4096;
pub const KERNEL_GSTAGE_ROOT_BRANCH_BYTES: u64 = 1 << 30;
/// One pre-reserved 4KiB G-stage leaf table is the current C3 device-aperture ceiling.
/// This is machine policy, not a Native ABI promise.
pub const KERNEL_DEVICE_APERTURE_MAX_BYTES: u64 = 2 * 1024 * 1024;
pub const KERNEL_BOOTSTRAP_IDENTITY_ADDRESS_END: u64 = 1 << 38;
pub const SCRIPTOS_KERNEL_IMAGE_ABI_REVISION: u32 = 1;
pub const KERNEL_BOOTSTRAP_ABI_REVISION: u32 = 1;
pub const HIVEBASE_KERNEL_LOADER_POLICY_REVISION: u32 = 1;
pub const KERNEL_BOOTSTRAP_ENTRY_FEATURES_V1: u64 = 0;
/// Fixed QEMU native boot routes, in SYSTEM/normal order. These are immutable platform facts,
/// not a constructor or permission to select another workspace from a guest payload.
pub const QEMU_VIRT_BOOT_VMIDS: [u16; 2] = [1, 2];
pub const QEMU_VIRT_BOOT_WORKSPACE_GENERATION: u32 = 1;
pub const QEMU_VIRT_BOOT_DECISION_VHART: u64 = 1;
/// Exact RV64 VS entry status: UXL=2 (VU XLEN=64), all other bits zero. UXL is WARL and
/// may be a read-only copy of hstatus.VSXL; a literal zero is not a valid RV64 entry contract.
pub const KERNEL_BOOTSTRAP_ENTRY_VSSTATUS: u64 = 2 << 32;
pub const KERNEL_BOOTSTRAP_BINDING_DIGEST_DOMAIN: &[u8] = b"ScriptOS KernelBootstrapBinding v1\0";
pub const BOOT_GENERATION_MATERIALIZED_DIGEST_DOMAIN: &[u8] =
    b"ScriptOS BootGenerationMaterialized v1\0";

const PERMISSION_READ: u16 = 1 << 0;
const PERMISSION_WRITE: u16 = 1 << 1;
const PERMISSION_EXECUTE: u16 = 1 << 2;
const KNOWN_PERMISSIONS: u16 = PERMISSION_READ | PERMISSION_WRITE | PERMISSION_EXECUTE;

/// One machine-approved guest-physical placement window for a kernel bootstrap group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelBootstrapPlacementWindow {
    start: u64,
    end: u64,
}

impl KernelBootstrapPlacementWindow {
    pub const fn new(start: u64, end: u64) -> Option<Self> {
        if start == 0
            || start >= end
            || end > KERNEL_BOOTSTRAP_IDENTITY_ADDRESS_END
            || start % KERNEL_PAGE_BYTES != 0
            || end % KERNEL_PAGE_BYTES != 0
        {
            None
        } else {
            Some(Self { start, end })
        }
    }

    pub const fn start(self) -> u64 {
        self.start
    }

    pub const fn end(self) -> u64 {
        self.end
    }
}

/// Machine-approved guest-physical range reserved exclusively for Device MMIO apertures.
///
/// The current C3 implementation deliberately fits the complete range in one Sv39x4 L0 table so
/// HiveBase can reserve the full page-table topology before entering the SoS kernel. The range is
/// independent of host MMIO addresses and must not overlap kernel or boot-private G-stage windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelDeviceApertureProfile {
    start: u64,
    end: u64,
}

impl KernelDeviceApertureProfile {
    pub const fn new(start: u64, end: u64) -> Option<Self> {
        if start == 0
            || start >= end
            || end > KERNEL_BOOTSTRAP_IDENTITY_ADDRESS_END
            || start % KERNEL_PAGE_BYTES != 0
            || end % KERNEL_PAGE_BYTES != 0
            || end - start > KERNEL_DEVICE_APERTURE_MAX_BYTES
            || start >> 21 != (end - 1) >> 21
        {
            return None;
        }
        let private_end = match BOOT_PRIVATE_CONTROL_WINDOW_BASE
            .checked_add(BOOT_PRIVATE_CONTROL_BACKING_BYTES)
        {
            Some(end) => end,
            None => return None,
        };
        let branch_start = start & !(KERNEL_GSTAGE_ROOT_BRANCH_BYTES - 1);
        let branch_end = match branch_start.checked_add(KERNEL_GSTAGE_ROOT_BRANCH_BYTES) {
            Some(end) => end,
            None => return None,
        };
        if ranges_overlap_bytes(
            branch_start,
            branch_end,
            BOOT_PRIVATE_SOURCE_WINDOW_BASE,
            private_end,
        ) {
            None
        } else {
            Some(Self { start, end })
        }
    }

    pub const fn start(self) -> u64 {
        self.start
    }

    pub const fn end(self) -> u64 {
        self.end
    }

    pub const fn page_count(self) -> u32 {
        ((self.end - self.start) / KERNEL_PAGE_BYTES) as u32
    }

    /// The current raw-boot implementation gives Device an exclusive Sv39x4 root branch. This is
    /// deliberately wider than the visible aperture and prevents a future kernel placement from
    /// silently sharing the Device-owned L1 table.
    pub const fn gstage_root_branch_start(self) -> u64 {
        self.start & !(KERNEL_GSTAGE_ROOT_BRANCH_BYTES - 1)
    }

    pub const fn gstage_root_branch_end(self) -> u64 {
        self.gstage_root_branch_start() + KERNEL_GSTAGE_ROOT_BRANCH_BYTES
    }
}

/// Exact machine-private placement profile shared by HiveBase and the formal SoS kernel.
///
/// Group order is fixed by `KernelBootstrapPlan`: image, bootstrap stack, then VS page tables.
/// This value is build-time policy input, not a bundle field or caller-selectable address source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelBootstrapPlacementProfile {
    windows: [KernelBootstrapPlacementWindow; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize],
}

impl KernelBootstrapPlacementProfile {
    pub const fn new(
        windows: [KernelBootstrapPlacementWindow; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize],
    ) -> Option<Self> {
        let private_start = BOOT_PRIVATE_SOURCE_WINDOW_BASE;
        let private_end = match BOOT_PRIVATE_CONTROL_WINDOW_BASE
            .checked_add(BOOT_PRIVATE_CONTROL_BACKING_BYTES)
        {
            Some(end) => end,
            None => return None,
        };
        let mut left = 0;
        while left < windows.len() {
            if ranges_overlap_bytes(
                windows[left].start,
                windows[left].end,
                private_start,
                private_end,
            ) {
                return None;
            }
            let mut right = left + 1;
            while right < windows.len() {
                if ranges_overlap_bytes(
                    windows[left].start,
                    windows[left].end,
                    windows[right].start,
                    windows[right].end,
                ) {
                    return None;
                }
                right += 1;
            }
            left += 1;
        }
        Some(Self { windows })
    }

    pub const fn windows(
        self,
    ) -> [KernelBootstrapPlacementWindow; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize] {
        self.windows
    }

    pub const fn window(self, group: usize) -> Option<KernelBootstrapPlacementWindow> {
        if group < self.windows.len() {
            Some(self.windows[group])
        } else {
            None
        }
    }
}

/// Exact integer-register image for the first VS-Bare instruction of bootstrap ABI v1.1.
///
/// These words are execution coordinates, not authority. HiveBase may construct this value only
/// from its live kernel execution record; the SoS kernel must still cross-check the three group
/// bases against the signed plan, current PC/SP and the machine-private placement profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelBootstrapEntryRegisters {
    words: [u64; 8],
}

impl KernelBootstrapEntryRegisters {
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        decision_vhart: u64,
        image_group_base: u64,
        stack_group_base: u64,
        page_table_group_base: u64,
        bootstrap_abi_revision: u64,
        feature_flags: u64,
        extension_descriptor_base: u64,
        extension_descriptor_bytes: u64,
    ) -> Option<Self> {
        if decision_vhart == 0
            || !page_aligned_nonzero(image_group_base)
            || !page_aligned_nonzero(stack_group_base)
            || !page_aligned_nonzero(page_table_group_base)
            || image_group_base == stack_group_base
            || image_group_base == page_table_group_base
            || stack_group_base == page_table_group_base
            || bootstrap_abi_revision != KERNEL_BOOTSTRAP_ABI_REVISION as u64
            || feature_flags != KERNEL_BOOTSTRAP_ENTRY_FEATURES_V1
            || extension_descriptor_base != 0
            || extension_descriptor_bytes != 0
        {
            None
        } else {
            Some(Self {
                words: [
                    decision_vhart,
                    image_group_base,
                    stack_group_base,
                    page_table_group_base,
                    bootstrap_abi_revision,
                    feature_flags,
                    extension_descriptor_base,
                    extension_descriptor_bytes,
                ],
            })
        }
    }

    pub const fn from_words(words: [u64; 8]) -> Option<Self> {
        Self::new(
            words[0], words[1], words[2], words[3], words[4], words[5], words[6], words[7],
        )
    }

    pub const fn words(self) -> [u64; 8] {
        self.words
    }

    pub const fn decision_vhart(self) -> u64 {
        self.words[0]
    }

    pub const fn group_bases(self) -> [u64; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize] {
        [self.words[1], self.words[2], self.words[3]]
    }

    pub const fn bootstrap_abi_revision(self) -> u32 {
        self.words[4] as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelBootstrapPlanError {
    Truncated,
    InvalidMagic,
    UnsupportedVersion(u16),
    InvalidHeader,
    UnknownFlags,
    NonZeroReserved,
    InvalidLength,
    CapacityExceeded,
    ZeroDigest,
    InvalidMappingKind,
    InvalidPermissions,
    InvalidMapping,
    InvalidPlacementOrder,
    PlacementOverlap,
    InvalidSourcePacking,
    InvalidImageObject,
    InvalidEntry,
    InvalidStack,
    InvalidPageTables,
}

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelExecutionClass {
    NativeRv64Integer = 1,
}

impl KernelExecutionClass {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::NativeRv64Integer),
            _ => None,
        }
    }
}

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelBootstrapMappingKind {
    SealedImage = 1,
    PrivateImage = 2,
    ZeroedPrivate = 3,
    BootstrapStack = 4,
    BootstrapPageTables = 5,
}

impl KernelBootstrapMappingKind {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::SealedImage),
            2 => Some(Self::PrivateImage),
            3 => Some(Self::ZeroedPrivate),
            4 => Some(Self::BootstrapStack),
            5 => Some(Self::BootstrapPageTables),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelBootstrapPermissions(u16);

impl KernelBootstrapPermissions {
    pub const fn read(self) -> bool {
        self.0 & PERMISSION_READ != 0
    }

    pub const fn write(self) -> bool {
        self.0 & PERMISSION_WRITE != 0
    }

    pub const fn execute(self) -> bool {
        self.0 & PERMISSION_EXECUTE != 0
    }

    pub const fn bits(self) -> u16 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelBootstrapPlanHeader {
    pub execution_class: KernelExecutionClass,
    pub kernel_abi_revision: u32,
    pub bootstrap_abi_revision: u32,
    pub loader_policy_revision: u32,
    pub mapping_count: u32,
    pub kernel_image_bytes_object: u32,
    pub entry_mapping_index: u32,
    pub stack_mapping_index: u32,
    pub page_table_mapping_index: u32,
    pub placement_group_count: u32,
    pub entry_offset: u64,
    pub initial_sp_top_offset: u64,
    pub kernel_revision_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelBootstrapMapping {
    pub kind: KernelBootstrapMappingKind,
    pub permissions: KernelBootstrapPermissions,
    pub placement_group: u32,
    pub relative_offset: u64,
    pub memory_bytes: u64,
    pub alignment: u64,
    pub source_offset: u64,
    pub source_bytes: u64,
    pub guard_low_bytes: u64,
    pub guard_high_bytes: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct KernelBootstrapPlanView<'a> {
    bytes: &'a [u8],
    header: KernelBootstrapPlanHeader,
    expected_image_bytes: u64,
}

impl<'a> KernelBootstrapPlanView<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, KernelBootstrapPlanError> {
        if bytes.len() < KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES {
            return Err(KernelBootstrapPlanError::Truncated);
        }
        if bytes[0..8] != KERNEL_BOOTSTRAP_PLAN_MAGIC {
            return Err(KernelBootstrapPlanError::InvalidMagic);
        }
        let version = read_u16(bytes, 8)?;
        if version != KERNEL_BOOTSTRAP_PLAN_VERSION {
            return Err(KernelBootstrapPlanError::UnsupportedVersion(version));
        }
        if read_u16(bytes, 10)? as usize != KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES
            || read_u16(bytes, 16)? as usize != KERNEL_BOOTSTRAP_MAPPING_BYTES
        {
            return Err(KernelBootstrapPlanError::InvalidHeader);
        }
        if read_u32(bytes, 12)? != KERNEL_BOOTSTRAP_FLAGS {
            return Err(KernelBootstrapPlanError::UnknownFlags);
        }
        if read_u64(bytes, 72)? != 0 || !all_zero(exact_slice(bytes, 112, 16)?) {
            return Err(KernelBootstrapPlanError::NonZeroReserved);
        }

        let execution_class = KernelExecutionClass::from_raw(read_u16(bytes, 18)?)
            .ok_or(KernelBootstrapPlanError::InvalidHeader)?;
        let mapping_count = read_u32(bytes, 32)?;
        if !(KERNEL_BOOTSTRAP_MIN_MAPPINGS..=KERNEL_BOOTSTRAP_MAX_MAPPINGS).contains(&mapping_count)
        {
            return Err(KernelBootstrapPlanError::CapacityExceeded);
        }
        let expected_len = KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES
            .checked_add(
                (mapping_count as usize)
                    .checked_mul(KERNEL_BOOTSTRAP_MAPPING_BYTES)
                    .ok_or(KernelBootstrapPlanError::InvalidLength)?,
            )
            .ok_or(KernelBootstrapPlanError::InvalidLength)?;
        if bytes.len() != expected_len {
            return Err(KernelBootstrapPlanError::InvalidLength);
        }

        let mut kernel_revision_digest = [0u8; 32];
        kernel_revision_digest.copy_from_slice(exact_slice(bytes, 80, 32)?);
        if digest_is_zero(&kernel_revision_digest) {
            return Err(KernelBootstrapPlanError::ZeroDigest);
        }
        let header = KernelBootstrapPlanHeader {
            execution_class,
            kernel_abi_revision: read_u32(bytes, 20)?,
            bootstrap_abi_revision: read_u32(bytes, 24)?,
            loader_policy_revision: read_u32(bytes, 28)?,
            mapping_count,
            kernel_image_bytes_object: read_u32(bytes, 36)?,
            entry_mapping_index: read_u32(bytes, 40)?,
            stack_mapping_index: read_u32(bytes, 44)?,
            page_table_mapping_index: read_u32(bytes, 48)?,
            placement_group_count: read_u32(bytes, 52)?,
            entry_offset: read_u64(bytes, 56)?,
            initial_sp_top_offset: read_u64(bytes, 64)?,
            kernel_revision_digest,
        };
        if header.kernel_abi_revision != SCRIPTOS_KERNEL_IMAGE_ABI_REVISION
            || header.bootstrap_abi_revision != KERNEL_BOOTSTRAP_ABI_REVISION
            || header.loader_policy_revision != HIVEBASE_KERNEL_LOADER_POLICY_REVISION
            || header.kernel_image_bytes_object >= MAX_BOOT_OBJECTS as u32
            || header.placement_group_count != KERNEL_BOOTSTRAP_PLACEMENT_GROUPS
            || header.entry_mapping_index >= header.mapping_count
            || header.stack_mapping_index >= header.mapping_count
            || header.page_table_mapping_index >= header.mapping_count
            || header.entry_mapping_index == header.stack_mapping_index
            || header.entry_mapping_index == header.page_table_mapping_index
            || header.stack_mapping_index == header.page_table_mapping_index
        {
            return Err(KernelBootstrapPlanError::InvalidHeader);
        }

        let mut view = Self {
            bytes,
            header,
            expected_image_bytes: 0,
        };
        view.expected_image_bytes = view.validate_mappings()?;
        Ok(view)
    }

    pub const fn header(self) -> KernelBootstrapPlanHeader {
        self.header
    }

    pub const fn expected_image_bytes(self) -> u64 {
        self.expected_image_bytes
    }

    pub fn mapping(self, index: usize) -> Result<KernelBootstrapMapping, KernelBootstrapPlanError> {
        if index >= self.header.mapping_count as usize {
            return Err(KernelBootstrapPlanError::InvalidMapping);
        }
        let offset = KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES
            .checked_add(
                index
                    .checked_mul(KERNEL_BOOTSTRAP_MAPPING_BYTES)
                    .ok_or(KernelBootstrapPlanError::InvalidMapping)?,
            )
            .ok_or(KernelBootstrapPlanError::InvalidMapping)?;
        let record = exact_slice(self.bytes, offset, KERNEL_BOOTSTRAP_MAPPING_BYTES)?;
        let kind = KernelBootstrapMappingKind::from_raw(read_u16(record, 0)?)
            .ok_or(KernelBootstrapPlanError::InvalidMappingKind)?;
        let raw_permissions = read_u16(record, 2)?;
        if raw_permissions & !KNOWN_PERMISSIONS != 0 {
            return Err(KernelBootstrapPlanError::InvalidPermissions);
        }
        Ok(KernelBootstrapMapping {
            kind,
            permissions: KernelBootstrapPermissions(raw_permissions),
            placement_group: read_u32(record, 4)?,
            relative_offset: read_u64(record, 8)?,
            memory_bytes: read_u64(record, 16)?,
            alignment: read_u64(record, 24)?,
            source_offset: read_u64(record, 32)?,
            source_bytes: read_u64(record, 40)?,
            guard_low_bytes: read_u64(record, 48)?,
            guard_high_bytes: read_u64(record, 56)?,
        })
    }

    pub fn validate_image_object(
        self,
        object_index: u32,
        object_bytes: u64,
    ) -> Result<(), KernelBootstrapPlanError> {
        if object_index != self.header.kernel_image_bytes_object
            || object_bytes != self.expected_image_bytes
            || object_bytes == 0
            || object_bytes % KERNEL_PAGE_BYTES != 0
        {
            return Err(KernelBootstrapPlanError::InvalidImageObject);
        }
        Ok(())
    }

    fn validate_mappings(self) -> Result<u64, KernelBootstrapPlanError> {
        let mut previous_group = 0u32;
        let mut previous_reservation_end = 0u64;
        let mut expected_source = 0u64;
        let mut sealed_count = 0u32;
        let mut executable_count = 0u32;
        let mut writable_state_count = 0u32;
        let mut stack_count = 0u32;
        let mut page_table_count = 0u32;

        for index in 0..self.header.mapping_count as usize {
            let mapping = self.mapping(index)?;
            if mapping.placement_group >= KERNEL_BOOTSTRAP_PLACEMENT_GROUPS
                || mapping.memory_bytes == 0
                || (mapping.kind != KernelBootstrapMappingKind::ZeroedPrivate
                    && mapping.memory_bytes > MAX_BOOT_BUNDLE_BYTES as u64)
                || mapping.memory_bytes % KERNEL_PAGE_BYTES != 0
                || mapping.relative_offset % KERNEL_PAGE_BYTES != 0
                || mapping.alignment < KERNEL_PAGE_BYTES
                || !mapping.alignment.is_power_of_two()
                || mapping.relative_offset % mapping.alignment != 0
                || mapping.guard_low_bytes % KERNEL_PAGE_BYTES != 0
                || mapping.guard_high_bytes % KERNEL_PAGE_BYTES != 0
                || !mapping.permissions.read()
                || mapping.permissions.write() && mapping.permissions.execute()
            {
                return Err(KernelBootstrapPlanError::InvalidMapping);
            }

            match mapping.kind {
                KernelBootstrapMappingKind::SealedImage => {
                    sealed_count += 1;
                    executable_count += u32::from(mapping.permissions.execute());
                    if mapping.placement_group != 0
                        || mapping.permissions.write()
                        || mapping.guard_low_bytes != 0
                        || mapping.guard_high_bytes != 0
                    {
                        return Err(KernelBootstrapPlanError::InvalidPermissions);
                    }
                    expected_source = validate_source(mapping, expected_source)?;
                }
                KernelBootstrapMappingKind::PrivateImage => {
                    writable_state_count += 1;
                    if mapping.placement_group != 0
                        || mapping.permissions.bits() != PERMISSION_READ | PERMISSION_WRITE
                        || mapping.guard_low_bytes != 0
                        || mapping.guard_high_bytes != 0
                    {
                        return Err(KernelBootstrapPlanError::InvalidPermissions);
                    }
                    expected_source = validate_source(mapping, expected_source)?;
                }
                KernelBootstrapMappingKind::ZeroedPrivate => {
                    writable_state_count += 1;
                    if mapping.placement_group != 0
                        || mapping.permissions.bits() != PERMISSION_READ | PERMISSION_WRITE
                        || mapping.source_offset != 0
                        || mapping.source_bytes != 0
                        || mapping.guard_low_bytes != 0
                        || mapping.guard_high_bytes != 0
                    {
                        return Err(KernelBootstrapPlanError::InvalidMapping);
                    }
                }
                KernelBootstrapMappingKind::BootstrapStack => {
                    stack_count += 1;
                    if mapping.placement_group != 1
                        || mapping.relative_offset != mapping.guard_low_bytes
                        || mapping.permissions.bits() != PERMISSION_READ | PERMISSION_WRITE
                        || mapping.source_offset != 0
                        || mapping.source_bytes != 0
                        || mapping.guard_low_bytes < KERNEL_PAGE_BYTES
                        || mapping.guard_high_bytes < KERNEL_PAGE_BYTES
                    {
                        return Err(KernelBootstrapPlanError::InvalidStack);
                    }
                }
                KernelBootstrapMappingKind::BootstrapPageTables => {
                    page_table_count += 1;
                    if mapping.placement_group != 2
                        || mapping.relative_offset != 0
                        || mapping.permissions.bits() != PERMISSION_READ | PERMISSION_WRITE
                        || mapping.source_offset != 0
                        || mapping.source_bytes != 0
                        || mapping.guard_low_bytes != 0
                        || mapping.guard_high_bytes != 0
                    {
                        return Err(KernelBootstrapPlanError::InvalidPageTables);
                    }
                }
            }

            let reservation_start = mapping
                .relative_offset
                .checked_sub(mapping.guard_low_bytes)
                .ok_or(KernelBootstrapPlanError::InvalidPlacementOrder)?;
            let reservation_end = mapping
                .relative_offset
                .checked_add(mapping.memory_bytes)
                .and_then(|end| end.checked_add(mapping.guard_high_bytes))
                .ok_or(KernelBootstrapPlanError::InvalidPlacementOrder)?;
            if index == 0 {
                if mapping.placement_group != 0 || reservation_start != 0 {
                    return Err(KernelBootstrapPlanError::InvalidPlacementOrder);
                }
            } else if mapping.placement_group == previous_group {
                if reservation_start < previous_reservation_end {
                    return Err(KernelBootstrapPlanError::PlacementOverlap);
                }
            } else if mapping.placement_group != previous_group + 1 || reservation_start != 0 {
                return Err(KernelBootstrapPlanError::InvalidPlacementOrder);
            }
            previous_group = mapping.placement_group;
            previous_reservation_end = reservation_end;
        }

        if previous_group + 1 != KERNEL_BOOTSTRAP_PLACEMENT_GROUPS
            || sealed_count == 0
            || executable_count == 0
            || writable_state_count == 0
            || stack_count != 1
            || page_table_count != 1
            || expected_source == 0
            || expected_source % KERNEL_PAGE_BYTES != 0
        {
            return Err(KernelBootstrapPlanError::InvalidMapping);
        }

        let entry = self.mapping(self.header.entry_mapping_index as usize)?;
        if entry.kind != KernelBootstrapMappingKind::SealedImage
            || !entry.permissions.execute()
            || self.header.entry_offset >= entry.memory_bytes
            || self.header.entry_offset & 1 != 0
        {
            return Err(KernelBootstrapPlanError::InvalidEntry);
        }
        let stack = self.mapping(self.header.stack_mapping_index as usize)?;
        if stack.kind != KernelBootstrapMappingKind::BootstrapStack
            || self.header.initial_sp_top_offset != stack.memory_bytes
        {
            return Err(KernelBootstrapPlanError::InvalidStack);
        }
        if self
            .mapping(self.header.page_table_mapping_index as usize)?
            .kind
            != KernelBootstrapMappingKind::BootstrapPageTables
        {
            return Err(KernelBootstrapPlanError::InvalidPageTables);
        }
        Ok(expected_source)
    }
}

fn validate_source(
    mapping: KernelBootstrapMapping,
    expected_source: u64,
) -> Result<u64, KernelBootstrapPlanError> {
    if mapping.source_offset != expected_source || mapping.source_bytes != mapping.memory_bytes {
        return Err(KernelBootstrapPlanError::InvalidSourcePacking);
    }
    expected_source
        .checked_add(mapping.source_bytes)
        .ok_or(KernelBootstrapPlanError::InvalidSourcePacking)
}

#[cfg(feature = "boot-handoff")]
#[allow(clippy::too_many_arguments)]
pub fn kernel_bootstrap_binding_digest(
    bundle_digest: [u8; 32],
    kernel_plan_object_index: u32,
    kernel_plan_object_digest: [u8; 32],
    kernel_image_object_index: u32,
    kernel_image_object_digest: [u8; 32],
    header: KernelBootstrapPlanHeader,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(KERNEL_BOOTSTRAP_BINDING_DIGEST_DOMAIN);
    hasher.update(&bundle_digest);
    hasher.update(&kernel_plan_object_index.to_le_bytes());
    hasher.update(&kernel_plan_object_digest);
    hasher.update(&kernel_image_object_index.to_le_bytes());
    hasher.update(&kernel_image_object_digest);
    hasher.update(&header.kernel_revision_digest);
    hasher.update(&header.kernel_abi_revision.to_le_bytes());
    hasher.update(&header.bootstrap_abi_revision.to_le_bytes());
    hasher.update(&header.loader_policy_revision.to_le_bytes());
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn boot_generation_materialized_digest(
    boot_generation_id: u64,
    kernel_binding_digest: [u8; 32],
    root_set_digest: [u8; 32],
) -> Option<[u8; 32]> {
    if boot_generation_id == 0
        || digest_is_zero(&kernel_binding_digest)
        || digest_is_zero(&root_set_digest)
    {
        return None;
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(BOOT_GENERATION_MATERIALIZED_DIGEST_DOMAIN);
    hasher.update(&boot_generation_id.to_le_bytes());
    hasher.update(&kernel_binding_digest);
    hasher.update(&root_set_digest);
    Some(*hasher.finalize().as_bytes())
}

fn exact_slice(
    bytes: &[u8],
    offset: usize,
    length: usize,
) -> Result<&[u8], KernelBootstrapPlanError> {
    let end = offset
        .checked_add(length)
        .ok_or(KernelBootstrapPlanError::Truncated)?;
    bytes
        .get(offset..end)
        .ok_or(KernelBootstrapPlanError::Truncated)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, KernelBootstrapPlanError> {
    let field = exact_slice(bytes, offset, 2)?;
    Ok(u16::from_le_bytes([field[0], field[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, KernelBootstrapPlanError> {
    let field = exact_slice(bytes, offset, 4)?;
    Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, KernelBootstrapPlanError> {
    let field = exact_slice(bytes, offset, 8)?;
    Ok(u64::from_le_bytes([
        field[0], field[1], field[2], field[3], field[4], field[5], field[6], field[7],
    ]))
}

const fn page_aligned_nonzero(value: u64) -> bool {
    value != 0 && value % KERNEL_PAGE_BYTES == 0
}

const fn ranges_overlap_bytes(
    left_start: u64,
    left_end: u64,
    right_start: u64,
    right_end: u64,
) -> bool {
    left_start < right_end && right_start < left_end
}

const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut index = 0;
    let mut nonzero = 0u8;
    while index < digest.len() {
        nonzero |= digest[index];
        index += 1;
    }
    nonzero == 0
}

fn all_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;
    use std::vec::Vec;

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn put_mapping(
        bytes: &mut [u8],
        index: usize,
        kind: KernelBootstrapMappingKind,
        permissions: u16,
        group: u32,
        relative_offset: u64,
        memory_bytes: u64,
        source_offset: u64,
        source_bytes: u64,
        guard_low: u64,
        guard_high: u64,
    ) {
        let base = KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES + index * KERNEL_BOOTSTRAP_MAPPING_BYTES;
        put_u16(bytes, base, kind as u16);
        put_u16(bytes, base + 2, permissions);
        put_u32(bytes, base + 4, group);
        put_u64(bytes, base + 8, relative_offset);
        put_u64(bytes, base + 16, memory_bytes);
        put_u64(bytes, base + 24, KERNEL_PAGE_BYTES);
        put_u64(bytes, base + 32, source_offset);
        put_u64(bytes, base + 40, source_bytes);
        put_u64(bytes, base + 48, guard_low);
        put_u64(bytes, base + 56, guard_high);
    }

    fn valid_plan() -> Vec<u8> {
        let mut bytes =
            vec![0u8; KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES + 5 * KERNEL_BOOTSTRAP_MAPPING_BYTES];
        bytes[0..8].copy_from_slice(&KERNEL_BOOTSTRAP_PLAN_MAGIC);
        put_u16(&mut bytes, 8, KERNEL_BOOTSTRAP_PLAN_VERSION);
        put_u16(&mut bytes, 10, KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES as u16);
        put_u32(&mut bytes, 12, KERNEL_BOOTSTRAP_FLAGS);
        put_u16(&mut bytes, 16, KERNEL_BOOTSTRAP_MAPPING_BYTES as u16);
        put_u16(
            &mut bytes,
            18,
            KernelExecutionClass::NativeRv64Integer as u16,
        );
        put_u32(&mut bytes, 20, SCRIPTOS_KERNEL_IMAGE_ABI_REVISION);
        put_u32(&mut bytes, 24, KERNEL_BOOTSTRAP_ABI_REVISION);
        put_u32(&mut bytes, 28, HIVEBASE_KERNEL_LOADER_POLICY_REVISION);
        put_u32(&mut bytes, 32, 5);
        put_u32(&mut bytes, 36, 9);
        put_u32(&mut bytes, 40, 0);
        put_u32(&mut bytes, 44, 3);
        put_u32(&mut bytes, 48, 4);
        put_u32(&mut bytes, 52, KERNEL_BOOTSTRAP_PLACEMENT_GROUPS);
        put_u64(&mut bytes, 56, 0x100);
        put_u64(&mut bytes, 64, KERNEL_PAGE_BYTES);
        bytes[80..112].fill(0xA5);
        put_mapping(
            &mut bytes,
            0,
            KernelBootstrapMappingKind::SealedImage,
            PERMISSION_READ | PERMISSION_EXECUTE,
            0,
            0,
            KERNEL_PAGE_BYTES,
            0,
            KERNEL_PAGE_BYTES,
            0,
            0,
        );
        put_mapping(
            &mut bytes,
            1,
            KernelBootstrapMappingKind::PrivateImage,
            PERMISSION_READ | PERMISSION_WRITE,
            0,
            KERNEL_PAGE_BYTES,
            KERNEL_PAGE_BYTES,
            KERNEL_PAGE_BYTES,
            KERNEL_PAGE_BYTES,
            0,
            0,
        );
        put_mapping(
            &mut bytes,
            2,
            KernelBootstrapMappingKind::ZeroedPrivate,
            PERMISSION_READ | PERMISSION_WRITE,
            0,
            2 * KERNEL_PAGE_BYTES,
            KERNEL_PAGE_BYTES,
            0,
            0,
            0,
            0,
        );
        put_mapping(
            &mut bytes,
            3,
            KernelBootstrapMappingKind::BootstrapStack,
            PERMISSION_READ | PERMISSION_WRITE,
            1,
            KERNEL_PAGE_BYTES,
            KERNEL_PAGE_BYTES,
            0,
            0,
            KERNEL_PAGE_BYTES,
            KERNEL_PAGE_BYTES,
        );
        put_mapping(
            &mut bytes,
            4,
            KernelBootstrapMappingKind::BootstrapPageTables,
            PERMISSION_READ | PERMISSION_WRITE,
            2,
            0,
            2 * KERNEL_PAGE_BYTES,
            0,
            0,
            0,
            0,
        );
        bytes
    }

    #[test]
    fn canonical_kernel_plan_decodes() {
        let bytes = valid_plan();
        let plan = KernelBootstrapPlanView::parse(&bytes).unwrap();
        assert_eq!(plan.header().kernel_image_bytes_object, 9);
        assert_eq!(plan.expected_image_bytes(), 2 * KERNEL_PAGE_BYTES);
        assert_eq!(
            plan.mapping(4).unwrap().kind,
            KernelBootstrapMappingKind::BootstrapPageTables
        );
        assert_eq!(plan.validate_image_object(9, 8192), Ok(()));
    }

    #[test]
    fn bootstrap_entry_registers_reserve_future_extension_shape() {
        let registers = KernelBootstrapEntryRegisters::new(
            7,
            0x4000_0000,
            0x6000_0000,
            0x7000_0000,
            KERNEL_BOOTSTRAP_ABI_REVISION as u64,
            KERNEL_BOOTSTRAP_ENTRY_FEATURES_V1,
            0,
            0,
        )
        .unwrap();
        assert_eq!(
            registers.words(),
            [7, 0x4000_0000, 0x6000_0000, 0x7000_0000, 1, 0, 0, 0]
        );
        assert_eq!(
            KernelBootstrapEntryRegisters::from_words(registers.words()),
            Some(registers)
        );

        for invalid in [
            [0, 0x4000_0000, 0x6000_0000, 0x7000_0000, 1, 0, 0, 0],
            [7, 0x4000_0001, 0x6000_0000, 0x7000_0000, 1, 0, 0, 0],
            [7, 0x4000_0000, 0x4000_0000, 0x7000_0000, 1, 0, 0, 0],
            [7, 0x4000_0000, 0x6000_0000, 0x7000_0000, 2, 0, 0, 0],
            [
                7,
                0x4000_0000,
                0x6000_0000,
                0x7000_0000,
                0x1_0000_0001,
                0,
                0,
                0,
            ],
            [7, 0x4000_0000, 0x6000_0000, 0x7000_0000, 1, 1, 0, 0],
            [7, 0x4000_0000, 0x6000_0000, 0x7000_0000, 1, 0, 1, 0],
            [7, 0x4000_0000, 0x6000_0000, 0x7000_0000, 1, 0, 0, 1],
        ] {
            assert!(KernelBootstrapEntryRegisters::from_words(invalid).is_none());
        }
    }

    #[test]
    fn revisions_wx_entry_and_source_packing_fail_closed() {
        let mut revision = valid_plan();
        put_u32(&mut revision, 24, KERNEL_BOOTSTRAP_ABI_REVISION + 1);
        assert_eq!(
            KernelBootstrapPlanView::parse(&revision).unwrap_err(),
            KernelBootstrapPlanError::InvalidHeader
        );

        let mut wx = valid_plan();
        put_u16(
            &mut wx,
            KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES + 2,
            PERMISSION_READ | PERMISSION_WRITE | PERMISSION_EXECUTE,
        );
        assert_eq!(
            KernelBootstrapPlanView::parse(&wx).unwrap_err(),
            KernelBootstrapPlanError::InvalidMapping
        );

        let mut entry = valid_plan();
        put_u32(&mut entry, 40, 1);
        assert_eq!(
            KernelBootstrapPlanView::parse(&entry).unwrap_err(),
            KernelBootstrapPlanError::InvalidEntry
        );

        let mut source = valid_plan();
        put_u64(
            &mut source,
            KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES + KERNEL_BOOTSTRAP_MAPPING_BYTES + 32,
            0,
        );
        assert_eq!(
            KernelBootstrapPlanView::parse(&source).unwrap_err(),
            KernelBootstrapPlanError::InvalidSourcePacking
        );
    }

    #[test]
    fn stack_page_table_and_overlap_rules_fail_closed() {
        let mut stack = valid_plan();
        put_u64(
            &mut stack,
            KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES + 3 * KERNEL_BOOTSTRAP_MAPPING_BYTES + 48,
            0,
        );
        assert_eq!(
            KernelBootstrapPlanView::parse(&stack).unwrap_err(),
            KernelBootstrapPlanError::InvalidStack
        );

        let mut tables = valid_plan();
        put_u32(&mut tables, 48, 3);
        assert_eq!(
            KernelBootstrapPlanView::parse(&tables).unwrap_err(),
            KernelBootstrapPlanError::InvalidHeader
        );

        let mut overlap = valid_plan();
        put_u64(
            &mut overlap,
            KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES + KERNEL_BOOTSTRAP_MAPPING_BYTES + 8,
            0,
        );
        assert_eq!(
            KernelBootstrapPlanView::parse(&overlap).unwrap_err(),
            KernelBootstrapPlanError::PlacementOverlap
        );
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn binding_and_materialized_digests_are_domain_separated() {
        let bytes = valid_plan();
        let plan = KernelBootstrapPlanView::parse(&bytes).unwrap();
        let binding =
            kernel_bootstrap_binding_digest([1; 32], 8, [2; 32], 9, [3; 32], plan.header());
        assert_ne!(binding, [0; 32]);
        assert_ne!(
            boot_generation_materialized_digest(7, binding, [4; 32]).unwrap(),
            binding
        );
        assert!(boot_generation_materialized_digest(0, binding, [4; 32]).is_none());
    }
}
