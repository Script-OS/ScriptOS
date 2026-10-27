//! Canonical BootService root plan v3 object contracts.
//!
//! These decoders are authority-free. They reject ambiguous bytes and expose signed intent, but
//! they do not approve machine policy, mint runtime identities/handles, or reserve resident pages.

use crate::boot_bundle::{MAX_BOOT_BUNDLE_BYTES, MAX_BOOT_OBJECTS};
use crate::device_gateway::{DEVICE_INTERFACE_ID, DEVICE_INTERFACE_REVISION, DEVICE_KNOWN_RIGHTS};
use crate::kernel_abi::{
    ExecutionClass, TrapAbiClass, AUDIT_STREAM_INTERFACE_ID, AUDIT_STREAM_INTERFACE_REVISION,
    AUDIT_STREAM_KNOWN_RIGHTS, BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION, C3_MEMORY_CONTROL_INTERFACE_ID,
    C3_MEMORY_CONTROL_INTERFACE_REVISION, C3_MEMORY_CONTROL_KNOWN_RIGHTS,
    C4_MEMORY_CONTROL_INTERFACE_ID, C4_MEMORY_CONTROL_INTERFACE_REVISION,
    C4_MEMORY_CONTROL_KNOWN_RIGHTS, CLOCK_RIGHT_READ_NOW,
};
#[cfg(test)]
use crate::kernel_abi::{
    MEMORY_CONTROL_INTERFACE_ID, MEMORY_CONTROL_INTERFACE_REVISION, MEMORY_CONTROL_KNOWN_RIGHTS,
};
use crate::memory_security::MemorySecurityClass;
use crate::resource_policy::MemoryPageLimits;
use crate::startup_abi::{
    StartupDataError, StartupDataView, StartupEnvironment, STARTUP_ABI_REVISION,
    STARTUP_DATA_HEADER_BYTES, STARTUP_DATA_MAX_BYTES,
};

pub const ROOT_IMAGE_PLAN_MAGIC: [u8; 8] = *b"SOSRIMG3";
pub const ROOT_IMAGE_PLAN_VERSION: u16 = 3;
pub const ROOT_IMAGE_PLAN_HEADER_BYTES: usize = 128;
pub const ROOT_IMAGE_MAPPING_BYTES: usize = 64;
pub const ROOT_IMAGE_FLAG_WIRED_ONLY: u32 = 1;
pub const MAX_ROOT_IMAGE_MAPPINGS: usize = 9;
pub const ROOT_PAGE_BYTES: u64 = 4096;
pub const NO_MAPPING_INDEX: u32 = u32::MAX;
/// Exact StartupBlock contract accepted by BootServiceSet root plan v3.
pub const ROOT_STARTUP_ABI_REVISION: u16 = STARTUP_ABI_REVISION;
/// Exact offline ELF-to-page-template policy accepted by BootServiceSet root plan v3.
pub const ROOT_LOADER_POLICY_REVISION: u32 = 1;

pub const BOOT_EXECUTION_CONTEXT_MAGIC: [u8; 8] = *b"SOSXCTX1";
pub const BOOT_EXECUTION_CONTEXT_VERSION: u16 = 1;
pub const BOOT_EXECUTION_CONTEXT_BYTES: usize = 128;
pub const BOOT_EXECUTION_CONTEXT_FLAG_SYSTEM_ROOT: u32 = 1;

pub const INITIAL_HANDLE_PLAN_MAGIC: [u8; 8] = *b"SOSIHPL5";
pub const INITIAL_HANDLE_PLAN_VERSION: u16 = 5;
pub const INITIAL_HANDLE_PLAN_HEADER_BYTES: usize = 64;
pub const INITIAL_HANDLE_RECORD_BYTES: usize = 64;
pub const MAX_INITIAL_HANDLE_ENTRIES: usize = 32;
pub const NO_ROOT_INDEX: u32 = u32::MAX;
pub const MAX_BOOT_ENDPOINT_QUEUE_UNITS: u32 = 64;
pub const MAX_BOOT_DELEGATION_DEPTH: u8 = 8;

const PERMISSION_READ: u16 = 1 << 0;
const PERMISSION_WRITE: u16 = 1 << 1;
const PERMISSION_EXECUTE: u16 = 1 << 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootRootPlanError {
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
    InvalidSecurityClass,
    InvalidMapping,
    InvalidPlacementOrder,
    PlacementOverlap,
    InvalidSourcePacking,
    InvalidImageObject,
    InvalidEntry,
    InvalidStack,
    InvalidTls,
    InvalidStartupData,
    StartupData(StartupDataError),
    InvalidExecutionContext,
    InvalidHandleSource,
    InvalidHandleEntry,
    InvalidHandleOrder,
}

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootImageMappingKind {
    SealedImage = 1,
    PrivateImage = 2,
    ZeroedPrivate = 3,
    Stack = 4,
}

impl RootImageMappingKind {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::SealedImage),
            2 => Some(Self::PrivateImage),
            3 => Some(Self::ZeroedPrivate),
            4 => Some(Self::Stack),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootImagePermissions(u16);

impl RootImagePermissions {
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
        self.0 & 0x00ff
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootImagePlanHeader {
    pub execution_class: ExecutionClass,
    pub kernel_abi_revision: u32,
    pub trap_abi_class: TrapAbiClass,
    pub startup_abi_revision: u16,
    pub loader_policy_revision: u32,
    pub mapping_count: u32,
    pub root_image_bytes_object: u32,
    pub entry_mapping_index: u32,
    pub stack_mapping_index: u32,
    pub tls_mapping_index: u32,
    pub placement_group_count: u32,
    pub entry_offset: u64,
    /// Highest permitted initial SP offset within the stack mapping. The boot
    /// sealer chooses the final lower 16-byte-aligned offset using its approved
    /// stack-randomization policy; signed intent never selects the final SP.
    pub initial_sp_top_offset: u64,
    pub tls_offset: u64,
    pub package_revision_digest: [u8; 32],
    pub startup_mapping_index: u32,
    pub env_mapping_index: u32,
    pub startup_data_offset: u32,
    pub startup_data_bytes: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootImageMapping {
    pub kind: RootImageMappingKind,
    pub permissions: RootImagePermissions,
    pub security_class: MemorySecurityClass,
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
pub struct RootImagePlanView<'a> {
    bytes: &'a [u8],
    header: RootImagePlanHeader,
    expected_image_bytes: u64,
}

impl<'a> RootImagePlanView<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, BootRootPlanError> {
        if bytes.len() < ROOT_IMAGE_PLAN_HEADER_BYTES {
            return Err(BootRootPlanError::Truncated);
        }
        if bytes[0..8] != ROOT_IMAGE_PLAN_MAGIC {
            return Err(BootRootPlanError::InvalidMagic);
        }
        let version = read_u16(bytes, 8)?;
        if version != ROOT_IMAGE_PLAN_VERSION {
            return Err(BootRootPlanError::UnsupportedVersion(version));
        }
        if read_u16(bytes, 10)? as usize != ROOT_IMAGE_PLAN_HEADER_BYTES
            || read_u16(bytes, 16)? as usize != ROOT_IMAGE_MAPPING_BYTES
        {
            return Err(BootRootPlanError::InvalidHeader);
        }
        if read_u32(bytes, 12)? != ROOT_IMAGE_FLAG_WIRED_ONLY {
            return Err(BootRootPlanError::UnknownFlags);
        }
        let execution_class = ExecutionClass::from_raw(read_u16(bytes, 18)? as u32)
            .filter(|class| *class == ExecutionClass::NativeRv64Integer)
            .ok_or(BootRootPlanError::InvalidHeader)?;
        let trap_abi_class =
            TrapAbiClass::from_raw(read_u16(bytes, 24)?).ok_or(BootRootPlanError::InvalidHeader)?;
        let mapping_count = read_u32(bytes, 32)?;
        if !(2..=MAX_ROOT_IMAGE_MAPPINGS as u32).contains(&mapping_count) {
            return Err(BootRootPlanError::CapacityExceeded);
        }
        let expected_len = ROOT_IMAGE_PLAN_HEADER_BYTES
            .checked_add(
                (mapping_count as usize)
                    .checked_mul(ROOT_IMAGE_MAPPING_BYTES)
                    .ok_or(BootRootPlanError::InvalidLength)?,
            )
            .ok_or(BootRootPlanError::InvalidLength)?;
        if bytes.len() != expected_len {
            return Err(BootRootPlanError::InvalidLength);
        }

        let mut package_revision_digest = [0u8; 32];
        package_revision_digest.copy_from_slice(exact_slice(bytes, 80, 32)?);
        if digest_is_zero(&package_revision_digest) {
            return Err(BootRootPlanError::ZeroDigest);
        }
        let header = RootImagePlanHeader {
            execution_class,
            kernel_abi_revision: read_u32(bytes, 20)?,
            trap_abi_class,
            startup_abi_revision: read_u16(bytes, 26)?,
            loader_policy_revision: read_u32(bytes, 28)?,
            mapping_count,
            root_image_bytes_object: read_u32(bytes, 36)?,
            entry_mapping_index: read_u32(bytes, 40)?,
            stack_mapping_index: read_u32(bytes, 44)?,
            tls_mapping_index: read_u32(bytes, 48)?,
            placement_group_count: read_u32(bytes, 52)?,
            entry_offset: read_u64(bytes, 56)?,
            initial_sp_top_offset: read_u64(bytes, 64)?,
            tls_offset: read_u64(bytes, 72)?,
            package_revision_digest,
            startup_mapping_index: read_u32(bytes, 112)?,
            env_mapping_index: read_u32(bytes, 116)?,
            startup_data_offset: read_u32(bytes, 120)?,
            startup_data_bytes: read_u32(bytes, 124)?,
        };
        if header.kernel_abi_revision == 0
            || header.startup_abi_revision != ROOT_STARTUP_ABI_REVISION
            || header.loader_policy_revision == 0
            || header.root_image_bytes_object >= MAX_BOOT_OBJECTS as u32
            || header.placement_group_count == 0
            || header.placement_group_count > header.mapping_count
            || header.entry_mapping_index >= header.mapping_count
            || header.stack_mapping_index >= header.mapping_count
            || header.entry_mapping_index == header.stack_mapping_index
            || header.startup_mapping_index >= header.mapping_count
            || header.startup_mapping_index == header.entry_mapping_index
            || header.startup_mapping_index == header.stack_mapping_index
            || header.tls_mapping_index != NO_MAPPING_INDEX
                && header.tls_mapping_index >= header.mapping_count
            || header.tls_mapping_index == header.startup_mapping_index
            || header.env_mapping_index != NO_MAPPING_INDEX
            || header.startup_data_bytes < STARTUP_DATA_HEADER_BYTES as u32
            || header.startup_data_bytes as usize > STARTUP_DATA_MAX_BYTES
        {
            return Err(BootRootPlanError::InvalidHeader);
        }

        let mut view = Self {
            bytes,
            header,
            expected_image_bytes: 0,
        };
        view.expected_image_bytes = view.validate_mappings()?;
        Ok(view)
    }

    pub const fn header(self) -> RootImagePlanHeader {
        self.header
    }

    pub const fn expected_image_bytes(self) -> u64 {
        self.expected_image_bytes
    }

    /// Initial Wired demand in the existing 4KiB ceiling dimensions. Guards occupy virtual
    /// pages only; private/zero/stack contents need preservation, and every mapped page is
    /// resident. This is a plan projection, not a reservation, runtime ledger or approval.
    pub fn memory_page_usage(self) -> Result<MemoryPageLimits, BootRootPlanError> {
        let mut usage = MemoryPageLimits {
            virtual_pages: 0,
            preserve_pages: 0,
            resident_pages: 0,
        };
        let add = |left: u64, right: u64| {
            left.checked_add(right)
                .ok_or(BootRootPlanError::CapacityExceeded)
        };
        for index in 0..self.header.mapping_count as usize {
            let mapping = self.mapping(index)?;
            let pages = mapping.memory_bytes / ROOT_PAGE_BYTES;
            let virtual_pages = add(
                add(pages, mapping.guard_low_bytes / ROOT_PAGE_BYTES)?,
                mapping.guard_high_bytes / ROOT_PAGE_BYTES,
            )?;
            usage.virtual_pages = add(usage.virtual_pages, virtual_pages)?;
            usage.resident_pages = add(usage.resident_pages, pages)?;
            if mapping.kind != RootImageMappingKind::SealedImage {
                usage.preserve_pages = add(usage.preserve_pages, pages)?;
            }
        }
        Ok(usage)
    }

    pub fn mapping(self, index: usize) -> Result<RootImageMapping, BootRootPlanError> {
        if index >= self.header.mapping_count as usize {
            return Err(BootRootPlanError::InvalidMapping);
        }
        let offset = ROOT_IMAGE_PLAN_HEADER_BYTES
            .checked_add(
                index
                    .checked_mul(ROOT_IMAGE_MAPPING_BYTES)
                    .ok_or(BootRootPlanError::InvalidMapping)?,
            )
            .ok_or(BootRootPlanError::InvalidMapping)?;
        let record = exact_slice(self.bytes, offset, ROOT_IMAGE_MAPPING_BYTES)?;
        let kind = RootImageMappingKind::from_raw(read_u16(record, 0)?)
            .ok_or(BootRootPlanError::InvalidMappingKind)?;
        let raw_permissions = read_u16(record, 2)?;
        if raw_permissions & 0x00f8 != 0 {
            return Err(BootRootPlanError::InvalidPermissions);
        }
        let security_class = MemorySecurityClass::from_raw((raw_permissions >> 8) as u64)
            .ok_or(BootRootPlanError::InvalidSecurityClass)?;
        Ok(RootImageMapping {
            kind,
            permissions: RootImagePermissions(raw_permissions & 0x00ff),
            security_class,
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

    /// Exact resident window geometry shared by host construction and semantic verification.
    /// This checks signed image facts only; it grants no Buffer, DMA or Endpoint authority.
    pub fn boot_resident_window_mapping_matches(self, mapping_index: u32, page_count: u32) -> bool {
        let Some(expected_bytes) = (page_count as u64).checked_mul(ROOT_PAGE_BYTES) else {
            return false;
        };
        let Ok(mapping) = self.mapping(mapping_index as usize) else {
            return false;
        };
        let header = self.header();
        mapping_index != header.entry_mapping_index
            && mapping_index != header.stack_mapping_index
            && mapping_index != header.tls_mapping_index
            && mapping_index != header.startup_mapping_index
            && mapping_index != header.env_mapping_index
            && mapping.kind == RootImageMappingKind::ZeroedPrivate
            && mapping.permissions.read()
            && mapping.permissions.write()
            && !mapping.permissions.execute()
            && mapping.memory_bytes == expected_bytes
            && mapping.source_offset == 0
            && mapping.source_bytes == 0
            && mapping.guard_low_bytes == 0
            && mapping.guard_high_bytes == 0
    }

    pub fn validate_image_object(
        self,
        object_index: u32,
        object_bytes: u64,
    ) -> Result<(), BootRootPlanError> {
        if object_index != self.header.root_image_bytes_object
            || object_bytes != self.expected_image_bytes
        {
            return Err(BootRootPlanError::InvalidImageObject);
        }
        Ok(())
    }

    pub fn validate_image_bytes(
        self,
        object_index: u32,
        image_bytes: &'a [u8],
    ) -> Result<StartupDataView<'a>, BootRootPlanError> {
        self.validate_image_object(object_index, image_bytes.len() as u64)?;
        let startup = self.mapping(self.header.startup_mapping_index as usize)?;
        let offset = startup
            .source_offset
            .checked_add(self.header.startup_data_offset as u64)
            .ok_or(BootRootPlanError::InvalidStartupData)?;
        let end = offset
            .checked_add(self.header.startup_data_bytes as u64)
            .ok_or(BootRootPlanError::InvalidStartupData)?;
        let offset = usize::try_from(offset).map_err(|_| BootRootPlanError::InvalidStartupData)?;
        let end = usize::try_from(end).map_err(|_| BootRootPlanError::InvalidStartupData)?;
        let startup = StartupDataView::parse(
            image_bytes
                .get(offset..end)
                .ok_or(BootRootPlanError::InvalidStartupData)?,
        )
        .map_err(BootRootPlanError::StartupData)?;
        if startup.header().environment != StartupEnvironment::NoEnvironment {
            return Err(BootRootPlanError::InvalidStartupData);
        }
        Ok(startup)
    }

    fn validate_mappings(self) -> Result<u64, BootRootPlanError> {
        let mut previous_group = 0u32;
        let mut previous_reservation_end = 0u64;
        let mut expected_source = 0u64;
        let mut stack_count = 0u32;

        for index in 0..self.header.mapping_count as usize {
            let mapping = self.mapping(index)?;
            if mapping.placement_group >= self.header.placement_group_count
                || mapping.memory_bytes == 0
                || mapping.memory_bytes > MAX_BOOT_BUNDLE_BYTES as u64
                || mapping.memory_bytes % ROOT_PAGE_BYTES != 0
                || mapping.relative_offset % ROOT_PAGE_BYTES != 0
                || mapping.alignment < ROOT_PAGE_BYTES
                || !mapping.alignment.is_power_of_two()
                || mapping.relative_offset % mapping.alignment != 0
                || mapping.guard_low_bytes % ROOT_PAGE_BYTES != 0
                || mapping.guard_high_bytes % ROOT_PAGE_BYTES != 0
                || !mapping.permissions.read()
                || mapping.permissions.write() && mapping.permissions.execute()
            {
                return Err(BootRootPlanError::InvalidMapping);
            }
            match mapping.kind {
                RootImageMappingKind::SealedImage => {
                    if mapping.permissions.write()
                        || mapping.guard_low_bytes != 0
                        || mapping.guard_high_bytes != 0
                    {
                        return Err(BootRootPlanError::InvalidPermissions);
                    }
                    if mapping.security_class == MemorySecurityClass::SystemSecret {
                        return Err(BootRootPlanError::InvalidSecurityClass);
                    }
                    expected_source = validate_source(mapping, expected_source)?;
                }
                RootImageMappingKind::PrivateImage => {
                    if mapping.permissions.execute()
                        || mapping.guard_low_bytes != 0
                        || mapping.guard_high_bytes != 0
                    {
                        return Err(BootRootPlanError::InvalidPermissions);
                    }
                    if mapping.security_class == MemorySecurityClass::SystemSecret {
                        return Err(BootRootPlanError::InvalidSecurityClass);
                    }
                    expected_source = validate_source(mapping, expected_source)?;
                }
                RootImageMappingKind::ZeroedPrivate => {
                    if mapping.permissions.execute()
                        || mapping.source_offset != 0
                        || mapping.source_bytes != 0
                        || mapping.guard_low_bytes != 0
                        || mapping.guard_high_bytes != 0
                    {
                        return Err(BootRootPlanError::InvalidMapping);
                    }
                    if mapping.security_class == MemorySecurityClass::SystemSecret
                        && (mapping.permissions.bits() != PERMISSION_READ | PERMISSION_WRITE)
                    {
                        return Err(BootRootPlanError::InvalidSecurityClass);
                    }
                }
                RootImageMappingKind::Stack => {
                    stack_count += 1;
                    if mapping.permissions.bits() != PERMISSION_READ | PERMISSION_WRITE
                        || mapping.source_offset != 0
                        || mapping.source_bytes != 0
                        || mapping.guard_low_bytes < ROOT_PAGE_BYTES
                        || mapping.guard_high_bytes < ROOT_PAGE_BYTES
                    {
                        return Err(BootRootPlanError::InvalidStack);
                    }
                    for other in 0..self.header.mapping_count as usize {
                        if other != index
                            && self.mapping(other)?.placement_group == mapping.placement_group
                        {
                            return Err(BootRootPlanError::InvalidStack);
                        }
                    }
                }
            }

            let reservation_start = mapping
                .relative_offset
                .checked_sub(mapping.guard_low_bytes)
                .ok_or(BootRootPlanError::InvalidPlacementOrder)?;
            let reservation_end = mapping
                .relative_offset
                .checked_add(mapping.memory_bytes)
                .and_then(|end| end.checked_add(mapping.guard_high_bytes))
                .ok_or(BootRootPlanError::InvalidPlacementOrder)?;
            if index == 0 {
                if mapping.placement_group != 0 || reservation_start != 0 {
                    return Err(BootRootPlanError::InvalidPlacementOrder);
                }
            } else if mapping.placement_group == previous_group {
                if reservation_start < previous_reservation_end {
                    return Err(BootRootPlanError::PlacementOverlap);
                }
            } else if mapping.placement_group != previous_group + 1 || reservation_start != 0 {
                return Err(BootRootPlanError::InvalidPlacementOrder);
            }
            previous_group = mapping.placement_group;
            previous_reservation_end = reservation_end;
        }
        if previous_group + 1 != self.header.placement_group_count || stack_count != 1 {
            return Err(BootRootPlanError::InvalidMapping);
        }

        let entry = self.mapping(self.header.entry_mapping_index as usize)?;
        if entry.kind != RootImageMappingKind::SealedImage
            || !entry.permissions.execute()
            || self.header.entry_offset >= entry.memory_bytes
            || self.header.entry_offset & 1 != 0
        {
            return Err(BootRootPlanError::InvalidEntry);
        }
        let stack = self.mapping(self.header.stack_mapping_index as usize)?;
        if stack.kind != RootImageMappingKind::Stack
            || self.header.initial_sp_top_offset == 0
            || self.header.initial_sp_top_offset >= stack.memory_bytes
            || self.header.initial_sp_top_offset % 16 != 0
        {
            return Err(BootRootPlanError::InvalidStack);
        }
        match self.header.tls_mapping_index {
            NO_MAPPING_INDEX if self.header.tls_offset == 0 => {}
            NO_MAPPING_INDEX => return Err(BootRootPlanError::InvalidTls),
            index => {
                let tls = self.mapping(index as usize)?;
                if !matches!(
                    tls.kind,
                    RootImageMappingKind::PrivateImage | RootImageMappingKind::ZeroedPrivate
                ) || !tls.permissions.write()
                    || tls.permissions.execute()
                    || self.header.tls_offset >= tls.memory_bytes
                {
                    return Err(BootRootPlanError::InvalidTls);
                }
            }
        }
        let startup = self.mapping(self.header.startup_mapping_index as usize)?;
        let startup_end = (self.header.startup_data_offset as u64)
            .checked_add(self.header.startup_data_bytes as u64)
            .ok_or(BootRootPlanError::InvalidStartupData)?;
        if startup.kind != RootImageMappingKind::SealedImage
            || startup.permissions.bits() != PERMISSION_READ
            || self.header.startup_data_offset as u64 >= startup.memory_bytes
            || startup_end > startup.memory_bytes
        {
            return Err(BootRootPlanError::InvalidStartupData);
        }
        Ok(expected_source)
    }
}

fn validate_source(
    mapping: RootImageMapping,
    expected_source: u64,
) -> Result<u64, BootRootPlanError> {
    if mapping.source_offset != expected_source || mapping.source_bytes != mapping.memory_bytes {
        return Err(BootRootPlanError::InvalidSourcePacking);
    }
    expected_source
        .checked_add(mapping.source_bytes)
        .ok_or(BootRootPlanError::InvalidSourcePacking)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootExecutionContextPlan {
    pub root_role_id: u64,
    pub system_workspace_id: u64,
    pub workspace_generation: u32,
    pub identity_policy_revision: u32,
    pub charge_policy_revision: u32,
    pub package_revision_digest: [u8; 32],
}

impl BootExecutionContextPlan {
    pub fn parse(bytes: &[u8]) -> Result<Self, BootRootPlanError> {
        if bytes.len() < BOOT_EXECUTION_CONTEXT_BYTES {
            return Err(BootRootPlanError::Truncated);
        }
        if bytes.len() != BOOT_EXECUTION_CONTEXT_BYTES {
            return Err(BootRootPlanError::InvalidLength);
        }
        if bytes[0..8] != BOOT_EXECUTION_CONTEXT_MAGIC {
            return Err(BootRootPlanError::InvalidMagic);
        }
        let version = read_u16(bytes, 8)?;
        if version != BOOT_EXECUTION_CONTEXT_VERSION {
            return Err(BootRootPlanError::UnsupportedVersion(version));
        }
        if read_u16(bytes, 10)? as usize != BOOT_EXECUTION_CONTEXT_BYTES {
            return Err(BootRootPlanError::InvalidHeader);
        }
        if read_u32(bytes, 12)? != BOOT_EXECUTION_CONTEXT_FLAG_SYSTEM_ROOT {
            return Err(BootRootPlanError::UnknownFlags);
        }
        if read_u32(bytes, 44)? != 0 || !all_zero(exact_slice(bytes, 80, 48)?) {
            return Err(BootRootPlanError::NonZeroReserved);
        }
        let mut package_revision_digest = [0u8; 32];
        package_revision_digest.copy_from_slice(exact_slice(bytes, 48, 32)?);
        let plan = Self {
            root_role_id: read_u64(bytes, 16)?,
            system_workspace_id: read_u64(bytes, 24)?,
            workspace_generation: read_u32(bytes, 32)?,
            identity_policy_revision: read_u32(bytes, 36)?,
            charge_policy_revision: read_u32(bytes, 40)?,
            package_revision_digest,
        };
        if plan.root_role_id == 0
            || plan.system_workspace_id == 0
            || plan.workspace_generation == 0
            || plan.identity_policy_revision == 0
            || plan.charge_policy_revision == 0
            || digest_is_zero(&plan.package_revision_digest)
        {
            return Err(BootRootPlanError::InvalidExecutionContext);
        }
        Ok(plan)
    }
}

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootHandleSourceKind {
    ProcessSelf = 1,
    /// Ordinary SYSTEM factory bound by independent machine policy to this exact BootRoot.
    SystemLaunchIssuer = 12,
    RootStartPermit = 2,
    EndpointProvider = 3,
    EndpointClient = 4,
    HiveBaseGateway = 5,
    BootMonotonicClock = 6,
    BootMemoryHandoff = 7,
    /// A driver-local DeviceHandle request. The signed plan names only a symbolic resource key
    /// and a grant ceiling; the exact platform-resource digest, class and isolation policy come
    /// from the trusted machine profile and the runtime PhysicalDeviceId comes from Frozen
    /// inventory. It is never a disk-selected physical device.
    Device = 8,
    /// Exact SYSTEM MM root-pinned runtime kernel-control requirement. The plan carries only
    /// MemoryControl v3 interface/rights/budget intent; every runtime binding is kernel-minted.
    MemoryControl = 9,
    /// Exact generation-scoped AuditStream requirement. The runtime object and source are
    /// kernel-minted; the signed plan carries only its fixed interface and grant ceiling.
    AuditStream = 10,
    /// M1 import from the SYSTEM bundle of the same machine-approved parent source.
    /// The resource key is that provider's symbolic key, never a runtime export/ObjectRef.
    /// No local root index, kernel revision, channel incarnation or process ID is signed here.
    M1SystemEndpointClient = 11,
}

impl BootHandleSourceKind {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::ProcessSelf),
            2 => Some(Self::RootStartPermit),
            3 => Some(Self::EndpointProvider),
            4 => Some(Self::EndpointClient),
            5 => Some(Self::HiveBaseGateway),
            6 => Some(Self::BootMonotonicClock),
            7 => Some(Self::BootMemoryHandoff),
            8 => Some(Self::Device),
            9 => Some(Self::MemoryControl),
            10 => Some(Self::AuditStream),
            11 => Some(Self::M1SystemEndpointClient),
            12 => Some(Self::SystemLaunchIssuer),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitialHandlePlanHeader {
    pub entry_count: u32,
    pub grant_policy_revision: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitialHandleIntent {
    pub target_slot: u32,
    pub source_kind: BootHandleSourceKind,
    pub resource_key: u64,
    pub source_root_index: u32,
    pub interface_revision: u32,
    pub rights: u64,
    pub operation_budget: u64,
    pub delegation_depth: u8,
    pub resource_units: u32,
    pub interface_id: [u64; 2],
}

#[derive(Clone, Copy, Debug)]
pub struct InitialHandlePlanView<'a> {
    bytes: &'a [u8],
    header: InitialHandlePlanHeader,
}

impl<'a> InitialHandlePlanView<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, BootRootPlanError> {
        if bytes.len() < INITIAL_HANDLE_PLAN_HEADER_BYTES {
            return Err(BootRootPlanError::Truncated);
        }
        if bytes[0..8] != INITIAL_HANDLE_PLAN_MAGIC {
            return Err(BootRootPlanError::InvalidMagic);
        }
        let version = read_u16(bytes, 8)?;
        if version != INITIAL_HANDLE_PLAN_VERSION {
            return Err(BootRootPlanError::UnsupportedVersion(version));
        }
        if read_u16(bytes, 10)? as usize != INITIAL_HANDLE_PLAN_HEADER_BYTES
            || read_u16(bytes, 16)? as usize != INITIAL_HANDLE_RECORD_BYTES
        {
            return Err(BootRootPlanError::InvalidHeader);
        }
        if read_u32(bytes, 12)? != 0 {
            return Err(BootRootPlanError::UnknownFlags);
        }
        if read_u16(bytes, 18)? != 0 || !all_zero(exact_slice(bytes, 28, 36)?) {
            return Err(BootRootPlanError::NonZeroReserved);
        }
        let entry_count = read_u32(bytes, 20)?;
        if entry_count > MAX_INITIAL_HANDLE_ENTRIES as u32 {
            return Err(BootRootPlanError::CapacityExceeded);
        }
        let expected_len = INITIAL_HANDLE_PLAN_HEADER_BYTES
            .checked_add(
                (entry_count as usize)
                    .checked_mul(INITIAL_HANDLE_RECORD_BYTES)
                    .ok_or(BootRootPlanError::InvalidLength)?,
            )
            .ok_or(BootRootPlanError::InvalidLength)?;
        if bytes.len() != expected_len {
            return Err(BootRootPlanError::InvalidLength);
        }
        let header = InitialHandlePlanHeader {
            entry_count,
            grant_policy_revision: read_u32(bytes, 24)?,
        };
        if header.grant_policy_revision == 0 {
            return Err(BootRootPlanError::InvalidHeader);
        }
        let view = Self { bytes, header };
        let mut previous_slot = None;
        for index in 0..entry_count as usize {
            let intent = view.intent(index)?;
            if intent.target_slot >= MAX_INITIAL_HANDLE_ENTRIES as u32
                || previous_slot.is_some_and(|slot| intent.target_slot <= slot)
            {
                return Err(BootRootPlanError::InvalidHandleOrder);
            }
            previous_slot = Some(intent.target_slot);
            validate_handle_shape(intent)?;
        }
        Ok(view)
    }

    pub const fn header(self) -> InitialHandlePlanHeader {
        self.header
    }

    pub fn intent(self, index: usize) -> Result<InitialHandleIntent, BootRootPlanError> {
        if index >= self.header.entry_count as usize {
            return Err(BootRootPlanError::InvalidHandleEntry);
        }
        let offset = INITIAL_HANDLE_PLAN_HEADER_BYTES
            .checked_add(
                index
                    .checked_mul(INITIAL_HANDLE_RECORD_BYTES)
                    .ok_or(BootRootPlanError::InvalidHandleEntry)?,
            )
            .ok_or(BootRootPlanError::InvalidHandleEntry)?;
        let record = exact_slice(self.bytes, offset, INITIAL_HANDLE_RECORD_BYTES)?;
        if read_u16(record, 6)? != 0 || !all_zero(exact_slice(record, 41, 3)?) {
            return Err(BootRootPlanError::NonZeroReserved);
        }
        let source_kind = BootHandleSourceKind::from_raw(read_u16(record, 4)?)
            .ok_or(BootRootPlanError::InvalidHandleSource)?;
        Ok(InitialHandleIntent {
            target_slot: read_u32(record, 0)?,
            source_kind,
            resource_key: read_u64(record, 8)?,
            source_root_index: read_u32(record, 16)?,
            interface_revision: read_u32(record, 20)?,
            rights: read_u64(record, 24)?,
            operation_budget: read_u64(record, 32)?,
            delegation_depth: record[40],
            resource_units: read_u32(record, 44)?,
            interface_id: [read_u64(record, 48)?, read_u64(record, 56)?],
        })
    }

    /// Resolve the exact process-local HandleTable slot rather than an encoding-order index.
    pub fn intent_at_slot(
        self,
        target_slot: u32,
    ) -> Result<InitialHandleIntent, BootRootPlanError> {
        for index in 0..self.header.entry_count as usize {
            let intent = self.intent(index)?;
            if intent.target_slot == target_slot {
                return Ok(intent);
            }
            if intent.target_slot > target_slot {
                break;
            }
        }
        Err(BootRootPlanError::InvalidHandleEntry)
    }
}

/// Authority-free consistency error in one bundle's local Endpoint intents.
/// Authentication, machine grant approval and typed publication remain caller-owned gates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootEndpointGraphError {
    Bundle(crate::boot_bundle::BootBundleError),
    RootPlan {
        root_index: u32,
        error: BootRootPlanError,
    },
    DuplicateEndpointProvider {
        resource_key: u64,
    },
    MissingEndpointProvider {
        root_index: u32,
        resource_key: u64,
    },
    EndpointContractMismatch {
        root_index: u32,
        resource_key: u64,
    },
    EndpointDependencyMissing {
        root_index: u32,
        provider_index: u32,
    },
}

impl From<crate::boot_bundle::BootBundleError> for BootEndpointGraphError {
    fn from(error: crate::boot_bundle::BootBundleError) -> Self {
        Self::Bundle(error)
    }
}

/// Check existing local provider ownership, unique keys, client contracts and StartAfter
/// ancestry over a parsed bundle. EndpointClient always selects this same bundle; a matching
/// provider in another VM cannot satisfy it. PM genesis retains its existing ancestry exception.
/// The exact SYSTEM Audit v2 Raw sink edge is used after collecting Ready, never to start Audit.
/// This function does not approve cross-VM exports or mint a handle/publication/Ready fact.
pub fn validate_boot_endpoint_graph(
    view: crate::boot_bundle::BootBundleView<'_>,
) -> Result<(), BootEndpointGraphError> {
    let root_count = view.header().root_count as usize;
    for root_index in 0..root_count {
        let plan = endpoint_handle_plan(view, root_index)?;
        for index in 0..plan.header().entry_count as usize {
            let intent = plan
                .intent(index)
                .map_err(|error| BootEndpointGraphError::RootPlan {
                    root_index: root_index as u32,
                    error,
                })?;
            if (intent.source_kind == BootHandleSourceKind::EndpointProvider
                && intent.source_root_index as usize != root_index)
                || (intent.source_kind == BootHandleSourceKind::EndpointClient
                    && (intent.source_root_index as usize >= root_count
                        || intent.source_root_index as usize == root_index))
            {
                return Err(BootEndpointGraphError::MissingEndpointProvider {
                    root_index: root_index as u32,
                    resource_key: intent.resource_key,
                });
            }
        }
    }
    for provider_root in 0..root_count {
        let provider_plan = endpoint_handle_plan(view, provider_root)?;
        for provider_index in 0..provider_plan.header().entry_count as usize {
            let provider = provider_plan.intent(provider_index).map_err(|error| {
                BootEndpointGraphError::RootPlan {
                    root_index: provider_root as u32,
                    error,
                }
            })?;
            if provider.source_kind != BootHandleSourceKind::EndpointProvider {
                continue;
            }
            let mut provider_count = 0usize;
            for root in 0..root_count {
                let plan = endpoint_handle_plan(view, root)?;
                for index in 0..plan.header().entry_count as usize {
                    let candidate =
                        plan.intent(index)
                            .map_err(|error| BootEndpointGraphError::RootPlan {
                                root_index: root as u32,
                                error,
                            })?;
                    if candidate.source_kind == BootHandleSourceKind::EndpointProvider
                        && candidate.resource_key == provider.resource_key
                    {
                        provider_count += 1;
                    }
                }
            }
            if provider_count != 1 {
                return Err(BootEndpointGraphError::DuplicateEndpointProvider {
                    resource_key: provider.resource_key,
                });
            }
        }
    }

    for client_root in 0..root_count {
        let client_plan = endpoint_handle_plan(view, client_root)?;
        for client_index in 0..client_plan.header().entry_count as usize {
            let client = client_plan.intent(client_index).map_err(|error| {
                BootEndpointGraphError::RootPlan {
                    root_index: client_root as u32,
                    error,
                }
            })?;
            if client.source_kind != BootHandleSourceKind::EndpointClient {
                continue;
            }
            let provider_root = client.source_root_index as usize;
            let provider_plan = endpoint_handle_plan(view, provider_root)?;
            let mut exact_provider = None;
            for provider_index in 0..provider_plan.header().entry_count as usize {
                let candidate = provider_plan.intent(provider_index).map_err(|error| {
                    BootEndpointGraphError::RootPlan {
                        root_index: provider_root as u32,
                        error,
                    }
                })?;
                if candidate.source_kind == BootHandleSourceKind::EndpointProvider
                    && candidate.resource_key == client.resource_key
                {
                    exact_provider = Some(candidate);
                    break;
                }
            }
            let Some(provider) = exact_provider else {
                return Err(BootEndpointGraphError::MissingEndpointProvider {
                    root_index: client_root as u32,
                    resource_key: client.resource_key,
                });
            };
            if provider.interface_id != client.interface_id
                || provider.interface_revision != client.interface_revision
                || provider.resource_units != client.resource_units
            {
                return Err(BootEndpointGraphError::EndpointContractMismatch {
                    root_index: client_root as u32,
                    resource_key: client.resource_key,
                });
            }
            if !view.root(client_root)?.is_pm_genesis()
                && !root_depends_on(view, client_root, provider_root)?
                && !audit_post_ready_sink_edge(view, client_root, client)?
            {
                return Err(BootEndpointGraphError::EndpointDependencyMissing {
                    root_index: client_root as u32,
                    provider_index: provider_root as u32,
                });
            }
        }
    }
    Ok(())
}

fn audit_post_ready_sink_edge(
    view: crate::boot_bundle::BootBundleView<'_>,
    root_index: usize,
    client: InitialHandleIntent,
) -> Result<bool, BootEndpointGraphError> {
    use crate::{kernel_abi::ENDPOINT_RIGHT_INVOKE, raw_store_service as raw, system_boot::*};
    if root_index != C3_AUDIT_ROOT_INDEX as usize
        || client.target_slot != M1_AUDIT_RAW_CLIENT_SLOT
        || client.source_root_index != C3_RAW_STORE_ROOT_INDEX
        || client.interface_id != raw::RAW_STORE_SERVICE_INTERFACE_ID
        || client.interface_revision != raw::RAW_STORE_SERVICE_INTERFACE_REVISION
        || client.rights != ENDPOINT_RIGHT_INVOKE
        || client.operation_budget != 1
        || client.delegation_depth != 0
        || client.resource_units != RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS
        || view.root(C3_RAW_STORE_ROOT_INDEX as usize)?.root_role_id
            != QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize]
        || endpoint_handle_plan(view, root_index)?.header().entry_count as usize
            != M1_AUDIT_INITIAL_HANDLE_COUNT
    {
        return Ok(false);
    }
    let root = view.root(root_index)?;
    let plan = RootImagePlanView::parse(view.object_bytes(root.root_image_plan_object as usize)?)
        .map_err(|error| BootEndpointGraphError::RootPlan {
        root_index: root_index as u32,
        error,
    })?;
    let startup = plan
        .validate_image_bytes(
            plan.header().root_image_bytes_object,
            view.object_bytes(plan.header().root_image_bytes_object as usize)?,
        )
        .map_err(|error| BootEndpointGraphError::RootPlan {
            root_index: root_index as u32,
            error,
        })?;
    Ok(m1_audit_post_ready_sink_owner(
        root_index as u32,
        root.root_role_id,
        startup.header().entry_contract,
    ) && startup.header().argv_count == 0
        && startup.header().environment == StartupEnvironment::NoEnvironment
        && startup.require_absent_provisioning().is_ok())
}

fn root_depends_on(
    view: crate::boot_bundle::BootBundleView<'_>,
    root_index: usize,
    target: usize,
) -> Result<bool, BootEndpointGraphError> {
    let mut pending = [0usize; crate::boot_bundle::MAX_BOOT_ROOTS];
    let mut pending_count = 1usize;
    let mut seen = [false; crate::boot_bundle::MAX_BOOT_ROOTS];
    pending[0] = root_index;
    seen[root_index] = true;
    while pending_count != 0 {
        pending_count -= 1;
        let current = pending[pending_count];
        let root = view.root(current)?;
        for local in 0..root.dependency_count as usize {
            let dependency = view.dependency(root.first_dependency as usize + local)? as usize;
            if dependency == target {
                return Ok(true);
            }
            if !seen[dependency] {
                seen[dependency] = true;
                pending[pending_count] = dependency;
                pending_count += 1;
            }
        }
    }
    Ok(false)
}

fn endpoint_handle_plan<'a>(
    view: crate::boot_bundle::BootBundleView<'a>,
    root_index: usize,
) -> Result<InitialHandlePlanView<'a>, BootEndpointGraphError> {
    let root = view.root(root_index)?;
    InitialHandlePlanView::parse(view.object_bytes(root.initial_handle_plan_object as usize)?)
        .map_err(|error| BootEndpointGraphError::RootPlan {
            root_index: root_index as u32,
            error,
        })
}

fn validate_handle_shape(intent: InitialHandleIntent) -> Result<(), BootRootPlanError> {
    let interface_zero = intent.interface_id == [0, 0];
    if intent.delegation_depth > MAX_BOOT_DELEGATION_DEPTH {
        return Err(BootRootPlanError::InvalidHandleEntry);
    }
    match intent.source_kind {
        BootHandleSourceKind::SystemLaunchIssuer => {
            if intent.resource_key != 0 || intent.source_root_index != NO_ROOT_INDEX
                || intent.interface_revision != 0 || !interface_zero
                || intent.rights != crate::kernel_abi::LAUNCH_AUTHORITY_RIGHT_NARROW_SYSTEM
                || intent.operation_budget != 1 || intent.delegation_depth != 0
                || intent.resource_units != 0
            {
                return Err(BootRootPlanError::InvalidHandleEntry);
            }
        }
        BootHandleSourceKind::ProcessSelf => {
            if intent.resource_key != 0
                || intent.source_root_index != NO_ROOT_INDEX
                || intent.interface_revision != crate::kernel_abi::PROCESS_SELF_INTERFACE_REVISION
                || intent.interface_id != crate::kernel_abi::PROCESS_SELF_INTERFACE_ID
                || intent.rights == 0
                || intent.rights & !crate::kernel_abi::PROCESS_SELF_SUPPORTED_RIGHTS != 0
                || intent.operation_budget == 0
                || intent.delegation_depth != 0
                || intent.resource_units != 0
            {
                return Err(BootRootPlanError::InvalidHandleEntry);
            }
        }
        BootHandleSourceKind::RootStartPermit => {
            if intent.resource_key != 0
                || intent.source_root_index == NO_ROOT_INDEX
                || intent.interface_revision != 0
                || !interface_zero
                || intent.rights != 0
                || intent.operation_budget != 0
                || intent.delegation_depth != 0
                || intent.resource_units != 0
            {
                return Err(BootRootPlanError::InvalidHandleEntry);
            }
        }
        BootHandleSourceKind::EndpointProvider | BootHandleSourceKind::EndpointClient => {
            if intent.resource_key == 0
                || intent.source_root_index == NO_ROOT_INDEX
                || intent.interface_revision == 0
                || interface_zero
                || intent.rights == 0
                || intent.operation_budget == 0
                || !(1..=MAX_BOOT_ENDPOINT_QUEUE_UNITS).contains(&intent.resource_units)
            {
                return Err(BootRootPlanError::InvalidHandleEntry);
            }
        }
        BootHandleSourceKind::M1SystemEndpointClient => {
            let package = intent.interface_id == crate::package_catalog_service::INTERFACE_ID
                && intent.interface_revision == crate::package_catalog_service::INTERFACE_REVISION;
            let raw = intent.interface_id
                == crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID
                && intent.interface_revision
                    == crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION;
            let terminal = intent.interface_id == crate::terminal_service::INTERFACE_ID
                && intent.interface_revision == crate::terminal_service::INTERFACE_REVISION;
            if intent.resource_key == 0
                || intent.source_root_index != NO_ROOT_INDEX
                || (!package && !raw && !terminal)
                || intent.rights != crate::kernel_abi::ENDPOINT_RIGHT_INVOKE
                || intent.operation_budget == 0
                || intent.delegation_depth != 0
                || !(1..=MAX_BOOT_ENDPOINT_QUEUE_UNITS).contains(&intent.resource_units)
            {
                return Err(BootRootPlanError::InvalidHandleEntry);
            }
        }
        BootHandleSourceKind::HiveBaseGateway => {
            if intent.resource_key == 0
                || intent.source_root_index != NO_ROOT_INDEX
                || intent.interface_revision == 0
                || interface_zero
                || intent.rights == 0
                || intent.operation_budget == 0
                || intent.delegation_depth != 0
                || intent.resource_units != 0
            {
                return Err(BootRootPlanError::InvalidHandleEntry);
            }
        }
        BootHandleSourceKind::BootMonotonicClock => {
            if intent.resource_key != 0
                || intent.source_root_index != NO_ROOT_INDEX
                || intent.interface_revision != BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION
                || intent.interface_id != BOOT_MONOTONIC_CLOCK_INTERFACE_ID
                || intent.rights != CLOCK_RIGHT_READ_NOW
                || intent.operation_budget == 0
                || intent.delegation_depth != 0
                || intent.resource_units != 0
            {
                return Err(BootRootPlanError::InvalidHandleEntry);
            }
        }
        BootHandleSourceKind::BootMemoryHandoff => {
            if intent.resource_key != 0
                || intent.source_root_index != NO_ROOT_INDEX
                || intent.interface_revision != 0
                || !interface_zero
                || intent.rights != 0
                || intent.operation_budget != 0
                || intent.delegation_depth != 0
                || intent.resource_units != 0
            {
                return Err(BootRootPlanError::InvalidHandleEntry);
            }
        }
        BootHandleSourceKind::Device => {
            if intent.resource_key == 0
                || intent.source_root_index != NO_ROOT_INDEX
                || intent.interface_revision != DEVICE_INTERFACE_REVISION
                || intent.interface_id != DEVICE_INTERFACE_ID
                || intent.rights == 0
                || intent.rights & !DEVICE_KNOWN_RIGHTS != 0
                || intent.operation_budget == 0
                || intent.delegation_depth != 0
                || intent.resource_units != 0
            {
                return Err(BootRootPlanError::InvalidHandleEntry);
            }
        }
        BootHandleSourceKind::MemoryControl => {
            if intent.resource_key != 0
                || intent.source_root_index != NO_ROOT_INDEX
                || !memory_control_triplet_valid(intent)
                || intent.operation_budget == 0
                || intent.delegation_depth != 0
                || intent.resource_units != 0
            {
                return Err(BootRootPlanError::InvalidHandleEntry);
            }
        }
        BootHandleSourceKind::AuditStream => {
            if intent.resource_key != 0
                || intent.source_root_index != NO_ROOT_INDEX
                || intent.interface_revision != AUDIT_STREAM_INTERFACE_REVISION
                || intent.interface_id != AUDIT_STREAM_INTERFACE_ID
                || intent.rights != AUDIT_STREAM_KNOWN_RIGHTS
                || intent.operation_budget == 0
                || intent.delegation_depth != 0
                || intent.resource_units != 0
            {
                return Err(BootRootPlanError::InvalidHandleEntry);
            }
        }
    }
    Ok(())
}

fn memory_control_triplet_valid(intent: InitialHandleIntent) -> bool {
    (intent.interface_id == C3_MEMORY_CONTROL_INTERFACE_ID
        && intent.interface_revision == C3_MEMORY_CONTROL_INTERFACE_REVISION
        && intent.rights == C3_MEMORY_CONTROL_KNOWN_RIGHTS)
        || (intent.interface_id == C4_MEMORY_CONTROL_INTERFACE_ID
            && intent.interface_revision == C4_MEMORY_CONTROL_INTERFACE_REVISION
            && intent.rights == C4_MEMORY_CONTROL_KNOWN_RIGHTS)
}

fn exact_slice(bytes: &[u8], offset: usize, length: usize) -> Result<&[u8], BootRootPlanError> {
    let end = offset
        .checked_add(length)
        .ok_or(BootRootPlanError::Truncated)?;
    bytes.get(offset..end).ok_or(BootRootPlanError::Truncated)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, BootRootPlanError> {
    let field = exact_slice(bytes, offset, 2)?;
    Ok(u16::from_le_bytes([field[0], field[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, BootRootPlanError> {
    let field = exact_slice(bytes, offset, 4)?;
    Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, BootRootPlanError> {
    let field = exact_slice(bytes, offset, 8)?;
    Ok(u64::from_le_bytes([
        field[0], field[1], field[2], field[3], field[4], field[5], field[6], field[7],
    ]))
}

fn digest_is_zero(digest: &[u8; 32]) -> bool {
    digest.iter().all(|byte| *byte == 0)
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

    fn valid_image_plan() -> Vec<u8> {
        let mut bytes = vec![0u8; ROOT_IMAGE_PLAN_HEADER_BYTES + 3 * ROOT_IMAGE_MAPPING_BYTES];
        bytes[0..8].copy_from_slice(&ROOT_IMAGE_PLAN_MAGIC);
        put_u16(&mut bytes, 8, ROOT_IMAGE_PLAN_VERSION);
        put_u16(&mut bytes, 10, ROOT_IMAGE_PLAN_HEADER_BYTES as u16);
        put_u32(&mut bytes, 12, ROOT_IMAGE_FLAG_WIRED_ONLY);
        put_u16(&mut bytes, 16, ROOT_IMAGE_MAPPING_BYTES as u16);
        put_u16(&mut bytes, 18, ExecutionClass::NativeRv64Integer as u16);
        put_u32(&mut bytes, 20, 1);
        put_u16(&mut bytes, 24, TrapAbiClass::ScriptOsNative as u16);
        put_u16(&mut bytes, 26, ROOT_STARTUP_ABI_REVISION);
        put_u32(&mut bytes, 28, ROOT_LOADER_POLICY_REVISION);
        put_u32(&mut bytes, 32, 3);
        put_u32(&mut bytes, 36, 3);
        put_u32(&mut bytes, 40, 0);
        put_u32(&mut bytes, 44, 2);
        put_u32(&mut bytes, 48, NO_MAPPING_INDEX);
        put_u32(&mut bytes, 52, 3);
        put_u64(&mut bytes, 56, 2);
        put_u64(&mut bytes, 64, 0x3ff0);
        bytes[80..112].fill(0xA5);
        put_u32(&mut bytes, 112, 1);
        put_u32(&mut bytes, 116, NO_MAPPING_INDEX);
        put_u32(&mut bytes, 124, STARTUP_DATA_HEADER_BYTES as u32);

        let code = ROOT_IMAGE_PLAN_HEADER_BYTES;
        put_u16(&mut bytes, code, RootImageMappingKind::SealedImage as u16);
        put_u16(&mut bytes, code + 2, PERMISSION_READ | PERMISSION_EXECUTE);
        put_u64(&mut bytes, code + 16, 0x2000);
        put_u64(&mut bytes, code + 24, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, code + 40, 0x2000);

        let startup = code + ROOT_IMAGE_MAPPING_BYTES;
        put_u16(
            &mut bytes,
            startup,
            RootImageMappingKind::SealedImage as u16,
        );
        put_u16(&mut bytes, startup + 2, PERMISSION_READ);
        put_u32(&mut bytes, startup + 4, 1);
        put_u64(&mut bytes, startup + 16, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, startup + 24, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, startup + 32, 2 * ROOT_PAGE_BYTES);
        put_u64(&mut bytes, startup + 40, ROOT_PAGE_BYTES);

        let stack = startup + ROOT_IMAGE_MAPPING_BYTES;
        put_u16(&mut bytes, stack, RootImageMappingKind::Stack as u16);
        put_u16(&mut bytes, stack + 2, PERMISSION_READ | PERMISSION_WRITE);
        put_u32(&mut bytes, stack + 4, 2);
        put_u64(&mut bytes, stack + 8, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, stack + 16, 0x4000);
        put_u64(&mut bytes, stack + 24, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, stack + 48, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, stack + 56, ROOT_PAGE_BYTES);
        bytes
    }

    fn valid_image_bytes() -> Vec<u8> {
        let mut bytes = vec![0u8; 3 * ROOT_PAGE_BYTES as usize];
        let startup = 2 * ROOT_PAGE_BYTES as usize;
        bytes[startup..startup + 8].copy_from_slice(&crate::startup_abi::STARTUP_DATA_MAGIC);
        put_u16(&mut bytes, startup + 8, ROOT_STARTUP_ABI_REVISION);
        put_u16(&mut bytes, startup + 10, STARTUP_DATA_HEADER_BYTES as u16);
        put_u32(
            &mut bytes,
            startup + 12,
            crate::startup_abi::STARTUP_DATA_FLAG_NO_ENVIRONMENT,
        );
        put_u32(&mut bytes, startup + 16, STARTUP_DATA_HEADER_BYTES as u32);
        put_u16(
            &mut bytes,
            startup + 24,
            crate::startup_abi::STARTUP_ARG_RECORD_BYTES as u16,
        );
        put_u32(&mut bytes, startup + 28, STARTUP_DATA_HEADER_BYTES as u32);
        put_u32(&mut bytes, startup + 32, STARTUP_DATA_HEADER_BYTES as u32);
        bytes[startup + 40..startup + 56].fill(0xC3);
        bytes
    }

    fn valid_context() -> Vec<u8> {
        let mut bytes = vec![0u8; BOOT_EXECUTION_CONTEXT_BYTES];
        bytes[0..8].copy_from_slice(&BOOT_EXECUTION_CONTEXT_MAGIC);
        put_u16(&mut bytes, 8, BOOT_EXECUTION_CONTEXT_VERSION);
        put_u16(&mut bytes, 10, BOOT_EXECUTION_CONTEXT_BYTES as u16);
        put_u32(&mut bytes, 12, BOOT_EXECUTION_CONTEXT_FLAG_SYSTEM_ROOT);
        put_u64(&mut bytes, 16, 7);
        put_u64(&mut bytes, 24, 9);
        put_u32(&mut bytes, 32, 1);
        put_u32(&mut bytes, 36, 2);
        put_u32(&mut bytes, 40, 3);
        bytes[48..80].fill(0xA5);
        bytes
    }

    fn valid_handle_plan() -> Vec<u8> {
        let mut bytes = vec![0u8; INITIAL_HANDLE_PLAN_HEADER_BYTES + INITIAL_HANDLE_RECORD_BYTES];
        bytes[0..8].copy_from_slice(&INITIAL_HANDLE_PLAN_MAGIC);
        put_u16(&mut bytes, 8, INITIAL_HANDLE_PLAN_VERSION);
        put_u16(&mut bytes, 10, INITIAL_HANDLE_PLAN_HEADER_BYTES as u16);
        put_u16(&mut bytes, 16, INITIAL_HANDLE_RECORD_BYTES as u16);
        put_u32(&mut bytes, 20, 1);
        put_u32(&mut bytes, 24, 1);
        let record = INITIAL_HANDLE_PLAN_HEADER_BYTES;
        put_u16(
            &mut bytes,
            record + 4,
            BootHandleSourceKind::ProcessSelf as u16,
        );
        put_u32(&mut bytes, record + 16, NO_ROOT_INDEX);
        put_u32(
            &mut bytes,
            record + 20,
            crate::kernel_abi::PROCESS_SELF_INTERFACE_REVISION,
        );
        put_u64(&mut bytes, record + 24, 1);
        put_u64(&mut bytes, record + 32, 1);
        put_u64(
            &mut bytes,
            record + 48,
            crate::kernel_abi::PROCESS_SELF_INTERFACE_ID[0],
        );
        put_u64(
            &mut bytes,
            record + 56,
            crate::kernel_abi::PROCESS_SELF_INTERFACE_ID[1],
        );
        bytes
    }

    fn device_handle_plan() -> Vec<u8> {
        let mut bytes = valid_handle_plan();
        let record = INITIAL_HANDLE_PLAN_HEADER_BYTES;
        put_u16(&mut bytes, record + 4, BootHandleSourceKind::Device as u16);
        put_u64(&mut bytes, record + 8, 0xD3);
        put_u32(&mut bytes, record + 16, NO_ROOT_INDEX);
        put_u32(&mut bytes, record + 20, DEVICE_INTERFACE_REVISION);
        put_u64(
            &mut bytes,
            record + 24,
            crate::device_gateway::DEVICE_RIGHT_MAP_MMIO
                | crate::device_gateway::DEVICE_RIGHT_BIND_DMA,
        );
        put_u64(&mut bytes, record + 32, 64);
        bytes[record + 40] = 0;
        put_u32(&mut bytes, record + 44, 0);
        put_u64(&mut bytes, record + 48, DEVICE_INTERFACE_ID[0]);
        put_u64(&mut bytes, record + 56, DEVICE_INTERFACE_ID[1]);
        bytes
    }

    #[test]
    fn canonical_root_plans_decode_without_native_layout() {
        let image_bytes = valid_image_plan();
        let image = RootImagePlanView::parse(&image_bytes).unwrap();
        assert_eq!(image.expected_image_bytes(), 0x3000);
        let image_object = valid_image_bytes();
        assert!(image.validate_image_bytes(3, &image_object).is_ok());
        assert_eq!(
            image.mapping(1).unwrap().kind,
            RootImageMappingKind::SealedImage
        );
        assert_eq!(image.mapping(2).unwrap().kind, RootImageMappingKind::Stack);
        assert_eq!(
            image.memory_page_usage().unwrap(),
            MemoryPageLimits {
                virtual_pages: 9,
                preserve_pages: 4,
                resident_pages: 7,
            }
        );
        let context = BootExecutionContextPlan::parse(&valid_context()).unwrap();
        assert_eq!(context.root_role_id, 7);
        let handle_bytes = valid_handle_plan();
        let handles = InitialHandlePlanView::parse(&handle_bytes).unwrap();
        assert_eq!(handles.header().entry_count, 1);
    }

    #[test]
    fn root_image_bytes_reject_noncanonical_startup_data() {
        let plan_bytes = valid_image_plan();
        let plan = RootImagePlanView::parse(&plan_bytes).unwrap();
        let mut image = valid_image_bytes();
        let startup = 2 * ROOT_PAGE_BYTES as usize;

        image[startup + 120] = 1;
        assert_eq!(
            plan.validate_image_bytes(3, &image).unwrap_err(),
            BootRootPlanError::StartupData(StartupDataError::InvalidProvisioning)
        );

        let mut image = valid_image_bytes();
        image[startup + 40..startup + 56].fill(0);
        assert_eq!(
            plan.validate_image_bytes(3, &image).unwrap_err(),
            BootRootPlanError::StartupData(StartupDataError::InvalidEntryContract)
        );
    }

    #[test]
    fn image_plan_rejects_wx_sparse_stack_source_alias_and_hidden_tail() {
        let valid = valid_image_plan();
        let mut wx = valid.clone();
        put_u16(
            &mut wx,
            ROOT_IMAGE_PLAN_HEADER_BYTES + 2,
            PERMISSION_READ | PERMISSION_WRITE | PERMISSION_EXECUTE,
        );
        assert!(matches!(
            RootImagePlanView::parse(&wx),
            Err(BootRootPlanError::InvalidMapping)
        ));

        let mut sparse = valid.clone();
        put_u64(
            &mut sparse,
            ROOT_IMAGE_PLAN_HEADER_BYTES + 2 * ROOT_IMAGE_MAPPING_BYTES + 40,
            ROOT_PAGE_BYTES,
        );
        assert!(RootImagePlanView::parse(&sparse).is_err());

        let mut misaligned = valid.clone();
        put_u64(
            &mut misaligned,
            ROOT_IMAGE_PLAN_HEADER_BYTES + 2 * ROOT_IMAGE_MAPPING_BYTES + 24,
            2 * ROOT_PAGE_BYTES,
        );
        assert_eq!(
            RootImagePlanView::parse(&misaligned).unwrap_err(),
            BootRootPlanError::InvalidMapping
        );

        let mut alias = valid.clone();
        put_u64(
            &mut alias,
            ROOT_IMAGE_PLAN_HEADER_BYTES + 32,
            ROOT_PAGE_BYTES,
        );
        assert_eq!(
            RootImagePlanView::parse(&alias).unwrap_err(),
            BootRootPlanError::InvalidSourcePacking
        );

        let mut tail = valid;
        tail.push(0);
        assert_eq!(
            RootImagePlanView::parse(&tail).unwrap_err(),
            BootRootPlanError::InvalidLength
        );

        let mut short_startup = valid_image_plan();
        put_u32(
            &mut short_startup,
            124,
            STARTUP_DATA_HEADER_BYTES as u32 - 1,
        );
        assert_eq!(
            RootImagePlanView::parse(&short_startup).unwrap_err(),
            BootRootPlanError::InvalidHeader
        );
    }

    #[test]
    fn image_plan_rejects_unknown_and_high_security_class_bits() {
        let valid = valid_image_plan();
        let mut old_magic = valid.clone();
        old_magic[0..8].copy_from_slice(b"SOSRIMG2");
        assert_eq!(
            RootImagePlanView::parse(&old_magic).unwrap_err(),
            BootRootPlanError::InvalidMagic
        );
        let mut unknown = valid.clone();
        put_u16(
            &mut unknown,
            ROOT_IMAGE_PLAN_HEADER_BYTES + 2,
            (2u16 << 8) | PERMISSION_READ | PERMISSION_EXECUTE,
        );
        assert_eq!(
            RootImagePlanView::parse(&unknown).unwrap_err(),
            BootRootPlanError::InvalidSecurityClass
        );

        let mut high_bits = valid;
        put_u16(
            &mut high_bits,
            ROOT_IMAGE_PLAN_HEADER_BYTES + 2,
            0x0200 | PERMISSION_READ | PERMISSION_EXECUTE,
        );
        assert_eq!(
            RootImagePlanView::parse(&high_bits).unwrap_err(),
            BootRootPlanError::InvalidSecurityClass
        );
    }

    #[test]
    fn image_plan_permissions_strip_security_class_from_internal_flags() {
        let mut encoded = valid_image_plan();
        let stack = ROOT_IMAGE_PLAN_HEADER_BYTES + 2 * ROOT_IMAGE_MAPPING_BYTES;
        put_u16(
            &mut encoded,
            stack + 2,
            (MemorySecurityClass::SystemSecret.raw() as u16) << 8
                | PERMISSION_READ
                | PERMISSION_WRITE,
        );
        let view = RootImagePlanView::parse(&encoded).unwrap();
        let mapping = view.mapping(2).unwrap();
        assert_eq!(mapping.security_class, MemorySecurityClass::SystemSecret);
        assert_eq!(
            mapping.permissions.bits(),
            PERMISSION_READ | PERMISSION_WRITE
        );
    }

    #[test]
    fn contexts_and_handles_reject_reserved_identity_and_authority_shape() {
        let mut context = valid_context();
        put_u64(&mut context, 16, 0);
        assert_eq!(
            BootExecutionContextPlan::parse(&context).unwrap_err(),
            BootRootPlanError::InvalidExecutionContext
        );

        let mut permit = valid_handle_plan();
        let record = INITIAL_HANDLE_PLAN_HEADER_BYTES;
        put_u16(
            &mut permit,
            record + 4,
            BootHandleSourceKind::RootStartPermit as u16,
        );
        put_u32(&mut permit, record + 16, 1);
        assert_eq!(
            InitialHandlePlanView::parse(&permit).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );

        let mut handoff = valid_handle_plan();
        put_u16(
            &mut handoff,
            record + 4,
            BootHandleSourceKind::BootMemoryHandoff as u16,
        );
        put_u32(&mut handoff, record + 16, NO_ROOT_INDEX);
        put_u32(&mut handoff, record + 20, 0);
        put_u64(&mut handoff, record + 24, 0);
        put_u64(&mut handoff, record + 32, 0);
        put_u64(&mut handoff, record + 48, 0);
        put_u64(&mut handoff, record + 56, 0);
        assert!(InitialHandlePlanView::parse(&handoff).is_ok());

        put_u64(&mut handoff, record + 8, 1);
        assert_eq!(
            InitialHandlePlanView::parse(&handoff).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );
    }

    #[test]
    fn process_self_intent_accepts_only_the_native_v2_contract_and_known_right_subsets() {
        let canonical = valid_handle_plan();
        assert!(InitialHandlePlanView::parse(&canonical).is_ok());
        let record = INITIAL_HANDLE_PLAN_HEADER_BYTES;

        let mut wrong_interface = canonical.clone();
        put_u64(&mut wrong_interface, record + 48, 1);
        assert_eq!(
            InitialHandlePlanView::parse(&wrong_interface).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );

        let mut wrong_revision = canonical.clone();
        put_u32(
            &mut wrong_revision,
            record + 20,
            crate::kernel_abi::PROCESS_SELF_INTERFACE_REVISION + 1,
        );
        assert_eq!(
            InitialHandlePlanView::parse(&wrong_revision).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );

        let mut least_rights = canonical.clone();
        put_u64(
            &mut least_rights,
            record + 24,
            crate::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
        );
        assert!(InitialHandlePlanView::parse(&least_rights).is_ok());

        let mut expanded_rights = canonical.clone();
        put_u64(
            &mut expanded_rights,
            record + 24,
            crate::kernel_abi::PROCESS_KNOWN_RIGHTS | (1 << 2),
        );
        assert_eq!(
            InitialHandlePlanView::parse(&expanded_rights).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );

        let mut no_rights = canonical;
        put_u64(&mut no_rights, record + 24, 0);
        assert_eq!(
            InitialHandlePlanView::parse(&no_rights).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );
    }

    #[test]
    fn initial_handle_lookup_uses_the_process_local_slot() {
        let mut sparse = valid_handle_plan();
        put_u32(&mut sparse, INITIAL_HANDLE_PLAN_HEADER_BYTES, 5);
        let view = InitialHandlePlanView::parse(&sparse).unwrap();
        assert_eq!(view.intent_at_slot(5).unwrap(), view.intent(0).unwrap());
        assert_eq!(
            view.intent_at_slot(0).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );
    }

    #[test]
    fn device_intent_is_symbolic_bounded_and_nontransferable() {
        let bytes = device_handle_plan();
        let view = InitialHandlePlanView::parse(&bytes).unwrap();
        let intent = view.intent(0).unwrap();
        assert_eq!(intent.source_kind, BootHandleSourceKind::Device);
        assert_eq!(intent.resource_key, 0xD3);
        assert_eq!(intent.source_root_index, NO_ROOT_INDEX);
        assert_eq!(intent.interface_revision, DEVICE_INTERFACE_REVISION);
        assert_eq!(intent.interface_id, DEVICE_INTERFACE_ID);

        let mut physical_id_attempt = bytes.clone();
        put_u32(
            &mut physical_id_attempt,
            INITIAL_HANDLE_PLAN_HEADER_BYTES + 16,
            3,
        );
        assert_eq!(
            InitialHandlePlanView::parse(&physical_id_attempt).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );

        let mut transferable = bytes.clone();
        transferable[INITIAL_HANDLE_PLAN_HEADER_BYTES + 40] = 1;
        assert_eq!(
            InitialHandlePlanView::parse(&transferable).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );

        let mut unknown_right = bytes;
        put_u64(
            &mut unknown_right,
            INITIAL_HANDLE_PLAN_HEADER_BYTES + 24,
            1 << 63,
        );
        assert_eq!(
            InitialHandlePlanView::parse(&unknown_right).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );
    }

    #[test]
    fn boot_monotonic_clock_intent_accepts_only_the_v1_contract() {
        let record = INITIAL_HANDLE_PLAN_HEADER_BYTES;
        let mut clock = valid_handle_plan();
        put_u16(
            &mut clock,
            record + 4,
            BootHandleSourceKind::BootMonotonicClock as u16,
        );
        put_u32(&mut clock, record + 16, NO_ROOT_INDEX);
        put_u32(
            &mut clock,
            record + 20,
            BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        );
        put_u64(&mut clock, record + 24, CLOCK_RIGHT_READ_NOW);
        put_u64(&mut clock, record + 32, 1);
        put_u64(
            &mut clock,
            record + 48,
            BOOT_MONOTONIC_CLOCK_INTERFACE_ID[0],
        );
        put_u64(
            &mut clock,
            record + 56,
            BOOT_MONOTONIC_CLOCK_INTERFACE_ID[1],
        );
        assert!(InitialHandlePlanView::parse(&clock).is_ok());

        let mut wrong_interface = clock.clone();
        put_u64(
            &mut wrong_interface,
            record + 56,
            BOOT_MONOTONIC_CLOCK_INTERFACE_ID[1] ^ 1,
        );
        assert_eq!(
            InitialHandlePlanView::parse(&wrong_interface).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );

        let mut unknown_right = clock;
        put_u64(
            &mut unknown_right,
            record + 24,
            CLOCK_RIGHT_READ_NOW | (1 << 1),
        );
        assert_eq!(
            InitialHandlePlanView::parse(&unknown_right).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );
    }

    #[test]
    fn memory_control_intent_is_exact_root_pinned_v3_and_storage_authority_is_rejected() {
        let record = INITIAL_HANDLE_PLAN_HEADER_BYTES;
        let mut control = valid_handle_plan();
        put_u16(
            &mut control,
            record + 4,
            BootHandleSourceKind::MemoryControl as u16,
        );
        put_u32(&mut control, record + 16, NO_ROOT_INDEX);
        put_u32(&mut control, record + 20, MEMORY_CONTROL_INTERFACE_REVISION);
        put_u64(&mut control, record + 24, MEMORY_CONTROL_KNOWN_RIGHTS);
        put_u64(&mut control, record + 32, 4096);
        put_u64(&mut control, record + 48, MEMORY_CONTROL_INTERFACE_ID[0]);
        put_u64(&mut control, record + 56, MEMORY_CONTROL_INTERFACE_ID[1]);
        let view = InitialHandlePlanView::parse(&control).unwrap();
        assert_eq!(
            view.intent(0).unwrap().source_kind,
            BootHandleSourceKind::MemoryControl
        );
        let mut c3 = control.clone();
        put_u32(&mut c3, record + 20, C3_MEMORY_CONTROL_INTERFACE_REVISION);
        put_u64(&mut c3, record + 24, C3_MEMORY_CONTROL_KNOWN_RIGHTS);
        put_u64(&mut c3, record + 48, C3_MEMORY_CONTROL_INTERFACE_ID[0]);
        put_u64(&mut c3, record + 56, C3_MEMORY_CONTROL_INTERFACE_ID[1]);
        assert!(InitialHandlePlanView::parse(&c3).is_ok());
        let mut mixed = control.clone();
        put_u32(
            &mut mixed,
            record + 20,
            C3_MEMORY_CONTROL_INTERFACE_REVISION,
        );
        put_u64(&mut mixed, record + 24, C4_MEMORY_CONTROL_KNOWN_RIGHTS);
        assert_eq!(
            InitialHandlePlanView::parse(&mixed).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );
        let mut mixed = control.clone();
        put_u32(
            &mut mixed,
            record + 20,
            C4_MEMORY_CONTROL_INTERFACE_REVISION,
        );
        put_u64(&mut mixed, record + 24, C3_MEMORY_CONTROL_KNOWN_RIGHTS);
        assert_eq!(
            InitialHandlePlanView::parse(&mixed).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );
        let mut bad_id = control.clone();
        put_u64(&mut bad_id, record + 48, 1);
        assert_eq!(
            InitialHandlePlanView::parse(&bad_id).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );
        let mut crossed_id = control.clone();
        let crossed = if cfg!(feature = "c4-memory-import") {
            C3_MEMORY_CONTROL_INTERFACE_ID
        } else {
            C4_MEMORY_CONTROL_INTERFACE_ID
        };
        put_u64(&mut crossed_id, record + 48, crossed[0]);
        put_u64(&mut crossed_id, record + 56, crossed[1]);
        assert_eq!(
            InitialHandlePlanView::parse(&crossed_id).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );

        let mut wrong_rights = control.clone();
        put_u64(
            &mut wrong_rights,
            record + 24,
            MEMORY_CONTROL_KNOWN_RIGHTS
                & !crate::kernel_abi::MEMORY_CONTROL_RIGHT_OBSERVE_DEVICE_LAYOUT,
        );
        assert_eq!(
            InitialHandlePlanView::parse(&wrong_rights).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );

        let mut resource_selected = control.clone();
        put_u64(&mut resource_selected, record + 8, 1);
        assert_eq!(
            InitialHandlePlanView::parse(&resource_selected).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );

        let mut v2 = control;
        v2[0..8].copy_from_slice(b"SOSIHPL2");
        put_u16(&mut v2, 8, 2);
        assert_eq!(
            InitialHandlePlanView::parse(&v2).unwrap_err(),
            BootRootPlanError::InvalidMagic
        );
    }

    #[test]
    fn audit_stream_intent_is_exact_root_pinned_and_v3_is_rejected() {
        let record = INITIAL_HANDLE_PLAN_HEADER_BYTES;
        let mut stream = valid_handle_plan();
        put_u16(
            &mut stream,
            record + 4,
            BootHandleSourceKind::AuditStream as u16,
        );
        put_u32(&mut stream, record + 16, NO_ROOT_INDEX);
        put_u32(&mut stream, record + 20, AUDIT_STREAM_INTERFACE_REVISION);
        put_u64(&mut stream, record + 24, AUDIT_STREAM_KNOWN_RIGHTS);
        put_u64(&mut stream, record + 32, 1);
        put_u64(&mut stream, record + 48, AUDIT_STREAM_INTERFACE_ID[0]);
        put_u64(&mut stream, record + 56, AUDIT_STREAM_INTERFACE_ID[1]);
        assert_eq!(
            InitialHandlePlanView::parse(&stream)
                .unwrap()
                .intent(0)
                .unwrap()
                .source_kind,
            BootHandleSourceKind::AuditStream
        );

        for offset in [8usize, 16, 40, 44] {
            let mut malformed = stream.clone();
            malformed[record + offset] = 1;
            assert_eq!(
                InitialHandlePlanView::parse(&malformed).unwrap_err(),
                BootRootPlanError::InvalidHandleEntry
            );
        }
        let mut wrong_rights = stream.clone();
        put_u64(
            &mut wrong_rights,
            record + 24,
            crate::kernel_abi::AUDIT_STREAM_RIGHT_DRAIN,
        );
        assert_eq!(
            InitialHandlePlanView::parse(&wrong_rights).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );
        let mut v3 = stream;
        v3[0..8].copy_from_slice(b"SOSIHPL3");
        put_u16(&mut v3, 8, 3);
        assert_eq!(
            InitialHandlePlanView::parse(&v3).unwrap_err(),
            BootRootPlanError::InvalidMagic
        );
    }
    // These are authority-free bytes/shape controls; they do not prove peer pairing or mint an import.

    fn valid_m1_peer_handle_plan() -> Vec<u8> {
        let mut bytes = valid_handle_plan();
        let record = INITIAL_HANDLE_PLAN_HEADER_BYTES;
        put_u16(
            &mut bytes,
            record + 4,
            BootHandleSourceKind::M1SystemEndpointClient as u16,
        );
        put_u64(&mut bytes, record + 8, 0xA55A);
        put_u32(&mut bytes, record + 16, NO_ROOT_INDEX);
        put_u32(
            &mut bytes,
            record + 20,
            crate::package_catalog_service::INTERFACE_REVISION,
        );
        put_u64(
            &mut bytes,
            record + 24,
            crate::kernel_abi::ENDPOINT_RIGHT_INVOKE,
        );
        put_u64(&mut bytes, record + 32, 1);
        bytes[record + 40] = 0;
        put_u32(&mut bytes, record + 44, 1);
        put_u64(
            &mut bytes,
            record + 48,
            crate::package_catalog_service::INTERFACE_ID[0],
        );
        put_u64(
            &mut bytes,
            record + 56,
            crate::package_catalog_service::INTERFACE_ID[1],
        );
        bytes
    }

    #[test]
    fn m1_system_peer_import_is_v5_typed_and_local_client_cannot_smuggle_no_root() {
        let canonical = valid_m1_peer_handle_plan();
        let intent = InitialHandlePlanView::parse(&canonical)
            .unwrap()
            .intent(0)
            .unwrap();
        assert_eq!(INITIAL_HANDLE_PLAN_MAGIC, *b"SOSIHPL5");
        assert_eq!(INITIAL_HANDLE_PLAN_VERSION, 5);
        assert_eq!(
            intent.source_kind,
            BootHandleSourceKind::M1SystemEndpointClient
        );
        assert_eq!(intent.source_root_index, NO_ROOT_INDEX);
        assert_eq!(
            intent.interface_id,
            crate::package_catalog_service::INTERFACE_ID
        );

        let mut local_kind = canonical.clone();
        put_u16(
            &mut local_kind,
            INITIAL_HANDLE_PLAN_HEADER_BYTES + 4,
            BootHandleSourceKind::EndpointClient as u16,
        );
        assert_eq!(
            InitialHandlePlanView::parse(&local_kind).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );

        let mut v4 = canonical;
        v4[0..8].copy_from_slice(b"SOSIHPL4");
        put_u16(&mut v4, 8, 4);
        assert_eq!(
            InitialHandlePlanView::parse(&v4).unwrap_err(),
            BootRootPlanError::InvalidMagic
        );
    }

    #[test]
    fn m1_system_peer_import_shape_rejects_unbounded_or_wrong_contract_fields() {
        let canonical = valid_m1_peer_handle_plan();
        let record = INITIAL_HANDLE_PLAN_HEADER_BYTES;
        let mut raw = canonical.clone();
        put_u32(
            &mut raw,
            record + 20,
            crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION,
        );
        put_u64(
            &mut raw,
            record + 48,
            crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID[0],
        );
        put_u64(
            &mut raw,
            record + 56,
            crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID[1],
        );
        assert_eq!(
            InitialHandlePlanView::parse(&raw)
                .unwrap()
                .intent(0)
                .unwrap()
                .interface_id,
            crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID
        );

        let rejected_fields = [
            (8, 0u64.to_le_bytes().to_vec()),
            (16, 0u32.to_le_bytes().to_vec()),
            (20, 99u32.to_le_bytes().to_vec()),
            (
                24,
                (crate::kernel_abi::ENDPOINT_RIGHT_INVOKE
                    | crate::kernel_abi::ENDPOINT_RIGHT_RECEIVE)
                    .to_le_bytes()
                    .to_vec(),
            ),
            (32, 0u64.to_le_bytes().to_vec()),
            (40, [1u8].to_vec()),
            (
                44,
                (crate::boot_root::MAX_BOOT_ENDPOINT_QUEUE_UNITS + 1)
                    .to_le_bytes()
                    .to_vec(),
            ),
        ];
        for (offset, replacement) in rejected_fields {
            let mut candidate = canonical.clone();
            candidate[record + offset..record + offset + replacement.len()]
                .copy_from_slice(&replacement);
            assert_eq!(
                InitialHandlePlanView::parse(&candidate).unwrap_err(),
                BootRootPlanError::InvalidHandleEntry,
                "field offset {offset}"
            );
        }

        let mut unknown_interface = canonical;
        put_u64(&mut unknown_interface, record + 48, 0xDEAD);
        assert_eq!(
            InitialHandlePlanView::parse(&unknown_interface).unwrap_err(),
            BootRootPlanError::InvalidHandleEntry
        );
    }
}
