//! Canonical BootService bundle v1.1 wire contract.
//!
//! This module is intentionally authority-free.  It rejects non-canonical byte images and
//! exposes decoded facts, but it does not authenticate a disk, mint a BootGenerationId, verify
//! root-plan semantics, or publish any lifecycle state.  The exact format is specified by
//! `docs/interfaces/storage-formats/boot-bundle-v1.1.md`.

use core::convert::TryFrom;

pub const BOOT_BUNDLE_MAGIC: [u8; 8] = *b"SOSBNDL1";
pub const BOOT_BUNDLE_VERSION: u16 = 1;
pub const BOOT_BUNDLE_HEADER_BYTES: usize = 96;
pub const BOOT_ROOT_RECORD_BYTES: usize = 64;
pub const BOOT_DEPENDENCY_RECORD_BYTES: usize = 8;
pub const BOOT_OBJECT_RECORD_BYTES: usize = 64;
pub const BOOT_PAYLOAD_ALIGNMENT: usize = 4096;
pub const BOOT_OBJECT_ALIGNMENT: usize = 8;
pub const MAX_BOOT_BUNDLE_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_BOOT_ROOTS: usize = 16;
pub const MAX_BOOT_DEPENDENCIES: usize = 64;
pub const MAX_BOOT_OBJECTS: usize = 64;
pub const MIN_BOOT_OBJECTS: usize = 6;
pub const ROOT_FLAG_PM_GENESIS: u32 = 1;
pub const BOOT_BUNDLE_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootBundle v1\0";
pub const BOOT_OBJECT_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootObject v1\0";

#[cfg(feature = "boot-handoff")]
pub fn boot_bundle_digest(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BOOT_BUNDLE_DIGEST_DOMAIN);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    *hasher.update(bytes).finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn boot_object_digest(kind: BootObjectKind, bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BOOT_OBJECT_DIGEST_DOMAIN);
    hasher.update(&kind.raw().to_le_bytes());
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    *hasher.update(bytes).finalize().as_bytes()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootBundleCapacity {
    Bytes,
    Roots,
    Dependencies,
    Objects,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootBundleError {
    Truncated,
    InvalidMagic,
    UnsupportedVersion(u16),
    InvalidHeader,
    UnknownFlags,
    NonZeroReserved,
    CapacityExceeded {
        class: BootBundleCapacity,
        required: u64,
        ceiling: u64,
    },
    NonCanonicalLayout,
    NonZeroPadding,
    InvalidRoot,
    DuplicateRootRole,
    InvalidPmRoot,
    InvalidObjectKind,
    InvalidKernelObjectSet,
    InvalidObjectReference,
    InvalidObjectRange,
    ZeroObjectDigest,
    InvalidDependency,
    DuplicateDependency,
    DependencyCycle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootBundleHeader {
    pub bundle_bytes: u64,
    pub generation_sequence: u64,
    pub root_count: u32,
    pub dependency_count: u32,
    pub object_count: u32,
    pub root_table_offset: u64,
    pub dependency_table_offset: u64,
    pub object_table_offset: u64,
    pub payload_offset: u64,
    pub payload_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootRootRecord {
    pub root_role_id: u64,
    pub flags: u32,
    pub kernel_abi_revision: u32,
    pub root_image_plan_object: u32,
    pub execution_context_object: u32,
    pub initial_handle_plan_object: u32,
    pub first_dependency: u32,
    pub dependency_count: u32,
}

impl BootRootRecord {
    pub const fn is_pm_genesis(self) -> bool {
        self.flags & ROOT_FLAG_PM_GENESIS != 0
    }
}

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootObjectKind {
    RootImagePlan = 1,
    ExecutionContext = 2,
    InitialHandlePlan = 3,
    RootImageBytes = 4,
    KernelBootstrapPlan = 5,
    KernelImageBytes = 6,
}

impl BootObjectKind {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::RootImagePlan),
            2 => Some(Self::ExecutionContext),
            3 => Some(Self::InitialHandlePlan),
            4 => Some(Self::RootImageBytes),
            5 => Some(Self::KernelBootstrapPlan),
            6 => Some(Self::KernelImageBytes),
            _ => None,
        }
    }

    pub const fn raw(self) -> u16 {
        self as u16
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootObjectRecord {
    pub kind: BootObjectKind,
    pub offset: u64,
    pub bytes: u64,
    pub digest: [u8; 32],
}

/// Exact identity of one local M1 source. This copyable data is not a source loan, authenticity
/// receipt or closure permit. Only the protected HiveBase parent can attach it to a backing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1LocalSourceIdentity {
    boot_attempt: u64,
    physical_slot_generation: u64,
    source_lease_epoch: u64,
    source_digest: [u8; 32],
    system: bool,
    workspace_id: u64,
    local_offset: u64,
    local_bytes: u64,
    local_digest: [u8; 32],
}

impl M1LocalSourceIdentity {
    /// Validate identity data decoded from a protected handoff. This does not authenticate its
    /// origin; the parent seal and kernel-private transport must supply that authority.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        boot_attempt: u64,
        physical_slot_generation: u64,
        source_lease_epoch: u64,
        source_digest: [u8; 32],
        system: bool,
        workspace_id: u64,
        local_offset: u64,
        local_bytes: u64,
        local_digest: [u8; 32],
    ) -> Option<Self> {
        let Some(end) = local_offset.checked_add(local_bytes) else {
            return None;
        };
        if boot_attempt == 0
            || physical_slot_generation == 0
            || source_lease_epoch == 0
            || workspace_id == 0
            || digest_is_zero(&source_digest)
            || digest_is_zero(&local_digest)
            || local_bytes == 0
            || local_bytes > MAX_BOOT_BUNDLE_BYTES as u64
            || local_offset % 4096 != 0
            || (system && local_offset != 4096)
            || (!system && local_offset < 8192)
            || end > 2 * MAX_BOOT_BUNDLE_BYTES as u64 + 8191
        {
            return None;
        }
        Some(Self {
            boot_attempt,
            physical_slot_generation,
            source_lease_epoch,
            source_digest,
            system,
            workspace_id,
            local_offset,
            local_bytes,
            local_digest,
        })
    }

    /// Canonical complete tuple used by private handoff and local binding/cleanup digests.
    /// The seven bytes after VM kind are reserved zero; kind 0 is never a local M1 identity.
    pub fn canonical_bytes(self) -> [u8; 120] {
        let mut bytes = [0; 120];
        bytes[0..8].copy_from_slice(&self.boot_attempt.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.physical_slot_generation.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.source_lease_epoch.to_le_bytes());
        bytes[24..56].copy_from_slice(&self.source_digest);
        bytes[56] = if self.system { 1 } else { 2 };
        bytes[64..72].copy_from_slice(&self.workspace_id.to_le_bytes());
        bytes[72..80].copy_from_slice(&self.local_offset.to_le_bytes());
        bytes[80..88].copy_from_slice(&self.local_bytes.to_le_bytes());
        bytes[88..120].copy_from_slice(&self.local_digest);
        bytes
    }

    pub fn from_canonical_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != 120 || bytes[57..64].iter().any(|b| *b != 0) {
            return None;
        }
        let system = match bytes[56] {
            1 => true,
            2 => false,
            _ => return None,
        };
        let word = |offset| {
            Some(u64::from_le_bytes(
                bytes.get(offset..offset + 8)?.try_into().ok()?,
            ))
        };
        Self::new(
            word(0)?,
            word(8)?,
            word(16)?,
            bytes[24..56].try_into().ok()?,
            system,
            word(64)?,
            word(72)?,
            word(80)?,
            bytes[88..120].try_into().ok()?,
        )
    }

    pub const fn boot_attempt(self) -> u64 {
        self.boot_attempt
    }
    pub const fn physical_slot_generation(self) -> u64 {
        self.physical_slot_generation
    }
    pub const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }
    pub const fn source_digest(self) -> [u8; 32] {
        self.source_digest
    }
    pub const fn is_system(self) -> bool {
        self.system
    }
    pub const fn workspace_id(self) -> u64 {
        self.workspace_id
    }
    pub const fn local_offset(self) -> u64 {
        self.local_offset
    }
    pub const fn local_bytes(self) -> u64 {
        self.local_bytes
    }
    pub const fn local_digest(self) -> [u8; 32] {
        self.local_digest
    }
}

/// A machine-trust observation delivered over the authenticated HiveBase→SoS handoff.
///
/// Possessing equal bytes in VU memory is not authority.  The SoS consumer must only accept this
/// value from its private boot handoff and must still recompute the exact bundle digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootBundleAuthenticityReceipt {
    boot_attempt: u64,
    physical_slot_generation: u64,
    trust_policy_epoch: u64,
    generation_sequence: u64,
    bundle_bytes: u64,
    bundle_digest: [u8; 32],
    m1_local_source: Option<M1LocalSourceIdentity>,
}

/// Identity of the protected, immutable source lease carrying authenticated bundle bytes.
///
/// This is a private HiveBase→SoS handoff fact, not a disk field or a capability.  The enclosing
/// handoff authority guarantees that the exact source remains read-only, VU-invisible and
/// DMA-quiesced until SoS returns either the matching resident-materialization closure or an exact
/// post-cleanup rollback closure. The epoch only prevents lease/buffer ABA; equal-shaped values
/// arriving through ordinary IPC have no authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootBundleSourceLeaseReceipt {
    boot_attempt: u64,
    physical_slot_generation: u64,
    source_lease_epoch: u64,
    bundle_bytes: u64,
    bundle_digest: [u8; 32],
    m1_local_source: Option<M1LocalSourceIdentity>,
}

/// HiveBase 对 exact boot-source lease 已完成撤销的持久回执。
///
/// 这仍只是 private handoff 上的事实，不是 capability。HiveBase 必须以
/// `(boot_generation, source_lease_epoch, bundle_digest, operation_digest)` 为幂等键：
/// 重放同一请求返回同一回执，任一字段不同则拒绝。SoS 只有收到这份回执后才可把
/// generation 从 `SourceReleasePending` 推进到 `RootsMaterialized`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootBundleSourceReleaseReceipt {
    boot_attempt: u64,
    physical_slot_generation: u64,
    source_lease_epoch: u64,
    boot_generation: u64,
    bundle_digest: [u8; 32],
    operation_digest: [u8; 32],
    root_set_digest: [u8; 32],
    m1_local_source: Option<M1LocalSourceIdentity>,
}

/// HiveBase 对一个已完成本地清理的失败 boot generation 撤销 exact source lease 的
/// 持久回执。它与成功 resident-set release 分型，幂等键中的最后一项是本地 authority
/// cleanup 产生的 `rollback_digest`，不能拿成功路径的 materialized operation digest 替代。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootBundleSourceRollbackReceipt {
    boot_attempt: u64,
    physical_slot_generation: u64,
    source_lease_epoch: u64,
    boot_generation: u64,
    bundle_digest: [u8; 32],
    rollback_digest: [u8; 32],
    m1_local_source: Option<M1LocalSourceIdentity>,
}

impl BootBundleSourceReleaseReceipt {
    pub const fn from_m1_local(
        identity: M1LocalSourceIdentity,
        boot_generation: u64,
        operation_digest: [u8; 32],
        root_set_digest: [u8; 32],
    ) -> Option<Self> {
        if boot_generation == 0
            || digest_is_zero(&operation_digest)
            || digest_is_zero(&root_set_digest)
        {
            return None;
        }
        Some(Self {
            boot_attempt: identity.boot_attempt(),
            physical_slot_generation: identity.physical_slot_generation(),
            source_lease_epoch: identity.source_lease_epoch(),
            boot_generation,
            bundle_digest: identity.local_digest(),
            operation_digest,
            root_set_digest,
            m1_local_source: Some(identity),
        })
    }

    pub const fn m1_local_source(self) -> Option<M1LocalSourceIdentity> {
        self.m1_local_source
    }

    pub const fn new(
        boot_attempt: u64,
        physical_slot_generation: u64,
        source_lease_epoch: u64,
        boot_generation: u64,
        bundle_digest: [u8; 32],
        operation_digest: [u8; 32],
    ) -> Option<Self> {
        if boot_attempt == 0
            || physical_slot_generation == 0
            || source_lease_epoch == 0
            || boot_generation == 0
            || digest_is_zero(&bundle_digest)
            || digest_is_zero(&operation_digest)
        {
            None
        } else {
            Some(Self {
                m1_local_source: None,
                root_set_digest: [0; 32],
                boot_attempt,
                physical_slot_generation,
                source_lease_epoch,
                boot_generation,
                bundle_digest,
                operation_digest,
            })
        }
    }

    pub const fn boot_attempt(self) -> u64 {
        self.boot_attempt
    }

    pub const fn physical_slot_generation(self) -> u64 {
        self.physical_slot_generation
    }

    pub const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }

    pub const fn boot_generation(self) -> u64 {
        self.boot_generation
    }

    pub const fn bundle_digest(self) -> [u8; 32] {
        self.bundle_digest
    }

    pub const fn root_set_digest(self) -> [u8; 32] {
        self.root_set_digest
    }

    pub const fn operation_digest(self) -> [u8; 32] {
        self.operation_digest
    }
}

impl BootBundleSourceRollbackReceipt {
    pub const fn from_m1_local(
        identity: M1LocalSourceIdentity,
        boot_generation: u64,
        rollback_digest: [u8; 32],
    ) -> Option<Self> {
        if boot_generation == 0 || digest_is_zero(&rollback_digest) {
            return None;
        }
        Some(Self {
            boot_attempt: identity.boot_attempt(),
            physical_slot_generation: identity.physical_slot_generation(),
            source_lease_epoch: identity.source_lease_epoch(),
            boot_generation,
            bundle_digest: identity.local_digest(),
            rollback_digest,
            m1_local_source: Some(identity),
        })
    }

    pub const fn m1_local_source(self) -> Option<M1LocalSourceIdentity> {
        self.m1_local_source
    }

    pub const fn new(
        boot_attempt: u64,
        physical_slot_generation: u64,
        source_lease_epoch: u64,
        boot_generation: u64,
        bundle_digest: [u8; 32],
        rollback_digest: [u8; 32],
    ) -> Option<Self> {
        if boot_attempt == 0
            || physical_slot_generation == 0
            || source_lease_epoch == 0
            || boot_generation == 0
            || digest_is_zero(&bundle_digest)
            || digest_is_zero(&rollback_digest)
        {
            None
        } else {
            Some(Self {
                m1_local_source: None,
                boot_attempt,
                physical_slot_generation,
                source_lease_epoch,
                boot_generation,
                bundle_digest,
                rollback_digest,
            })
        }
    }

    pub const fn boot_attempt(self) -> u64 {
        self.boot_attempt
    }

    pub const fn physical_slot_generation(self) -> u64 {
        self.physical_slot_generation
    }

    pub const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }

    pub const fn boot_generation(self) -> u64 {
        self.boot_generation
    }

    pub const fn bundle_digest(self) -> [u8; 32] {
        self.bundle_digest
    }

    pub const fn rollback_digest(self) -> [u8; 32] {
        self.rollback_digest
    }
}

impl BootBundleSourceLeaseReceipt {
    pub const fn from_m1_local(identity: M1LocalSourceIdentity) -> Self {
        Self {
            boot_attempt: identity.boot_attempt(),
            physical_slot_generation: identity.physical_slot_generation(),
            source_lease_epoch: identity.source_lease_epoch(),
            bundle_bytes: identity.local_bytes(),
            bundle_digest: identity.local_digest(),
            m1_local_source: Some(identity),
        }
    }

    pub const fn m1_local_source(self) -> Option<M1LocalSourceIdentity> {
        self.m1_local_source
    }

    pub const fn new(
        boot_attempt: u64,
        physical_slot_generation: u64,
        source_lease_epoch: u64,
        bundle_bytes: u64,
        bundle_digest: [u8; 32],
    ) -> Option<Self> {
        if boot_attempt == 0
            || physical_slot_generation == 0
            || source_lease_epoch == 0
            || bundle_bytes == 0
            || digest_is_zero(&bundle_digest)
        {
            None
        } else {
            Some(Self {
                m1_local_source: None,
                boot_attempt,
                physical_slot_generation,
                source_lease_epoch,
                bundle_bytes,
                bundle_digest,
            })
        }
    }

    pub const fn boot_attempt(self) -> u64 {
        self.boot_attempt
    }

    pub const fn physical_slot_generation(self) -> u64 {
        self.physical_slot_generation
    }

    pub const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }

    pub const fn bundle_bytes(self) -> u64 {
        self.bundle_bytes
    }

    pub const fn bundle_digest(self) -> [u8; 32] {
        self.bundle_digest
    }
}

impl BootBundleAuthenticityReceipt {
    pub const fn from_m1_local(
        identity: M1LocalSourceIdentity,
        trust_policy_epoch: u64,
        generation_sequence: u64,
    ) -> Option<Self> {
        if trust_policy_epoch == 0 || generation_sequence == 0 {
            return None;
        }
        Some(Self {
            boot_attempt: identity.boot_attempt(),
            physical_slot_generation: identity.physical_slot_generation(),
            trust_policy_epoch,
            generation_sequence,
            bundle_bytes: identity.local_bytes(),
            bundle_digest: identity.local_digest(),
            m1_local_source: Some(identity),
        })
    }

    pub const fn m1_local_source(self) -> Option<M1LocalSourceIdentity> {
        self.m1_local_source
    }

    pub const fn new(
        boot_attempt: u64,
        physical_slot_generation: u64,
        trust_policy_epoch: u64,
        generation_sequence: u64,
        bundle_bytes: u64,
        bundle_digest: [u8; 32],
    ) -> Option<Self> {
        if boot_attempt == 0
            || physical_slot_generation == 0
            || trust_policy_epoch == 0
            || generation_sequence == 0
            || bundle_bytes == 0
            || digest_is_zero(&bundle_digest)
        {
            None
        } else {
            Some(Self {
                m1_local_source: None,
                boot_attempt,
                physical_slot_generation,
                trust_policy_epoch,
                generation_sequence,
                bundle_bytes,
                bundle_digest,
            })
        }
    }

    pub const fn boot_attempt(self) -> u64 {
        self.boot_attempt
    }

    pub const fn physical_slot_generation(self) -> u64 {
        self.physical_slot_generation
    }

    pub const fn trust_policy_epoch(self) -> u64 {
        self.trust_policy_epoch
    }

    pub const fn generation_sequence(self) -> u64 {
        self.generation_sequence
    }

    pub const fn bundle_bytes(self) -> u64 {
        self.bundle_bytes
    }

    pub const fn bundle_digest(self) -> [u8; 32] {
        self.bundle_digest
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BootBundleView<'a> {
    bytes: &'a [u8],
    header: BootBundleHeader,
}

impl<'a> BootBundleView<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, BootBundleError> {
        let header = parse_header(bytes)?;
        let view = Self { bytes, header };
        view.validate_objects()?;
        view.validate_roots_and_dependencies()?;
        Ok(view)
    }

    pub const fn header(self) -> BootBundleHeader {
        self.header
    }

    pub const fn bytes(self) -> &'a [u8] {
        self.bytes
    }

    pub fn root(self, index: usize) -> Result<BootRootRecord, BootBundleError> {
        if index >= self.header.root_count as usize {
            return Err(BootBundleError::InvalidRoot);
        }
        let base =
            table_record_offset(self.header.root_table_offset, index, BOOT_ROOT_RECORD_BYTES)?;
        let record = exact_slice(self.bytes, base, BOOT_ROOT_RECORD_BYTES)?;
        if !all_zero(&record[36..64]) {
            return Err(BootBundleError::NonZeroReserved);
        }
        Ok(BootRootRecord {
            root_role_id: read_u64(record, 0)?,
            flags: read_u32(record, 8)?,
            kernel_abi_revision: read_u32(record, 12)?,
            root_image_plan_object: read_u32(record, 16)?,
            execution_context_object: read_u32(record, 20)?,
            initial_handle_plan_object: read_u32(record, 24)?,
            first_dependency: read_u32(record, 28)?,
            dependency_count: read_u32(record, 32)?,
        })
    }

    pub fn dependency(self, index: usize) -> Result<u32, BootBundleError> {
        if index >= self.header.dependency_count as usize {
            return Err(BootBundleError::InvalidDependency);
        }
        let base = table_record_offset(
            self.header.dependency_table_offset,
            index,
            BOOT_DEPENDENCY_RECORD_BYTES,
        )?;
        let record = exact_slice(self.bytes, base, BOOT_DEPENDENCY_RECORD_BYTES)?;
        if read_u32(record, 4)? != 0 {
            return Err(BootBundleError::NonZeroReserved);
        }
        read_u32(record, 0)
    }

    pub fn object(self, index: usize) -> Result<BootObjectRecord, BootBundleError> {
        if index >= self.header.object_count as usize {
            return Err(BootBundleError::InvalidObjectReference);
        }
        let base = table_record_offset(
            self.header.object_table_offset,
            index,
            BOOT_OBJECT_RECORD_BYTES,
        )?;
        let record = exact_slice(self.bytes, base, BOOT_OBJECT_RECORD_BYTES)?;
        let kind = BootObjectKind::from_raw(read_u16(record, 0)?)
            .ok_or(BootBundleError::InvalidObjectKind)?;
        if read_u16(record, 2)? != 0 || read_u32(record, 4)? != 0 || read_u64(record, 56)? != 0 {
            return Err(BootBundleError::NonZeroReserved);
        }
        let mut digest = [0u8; 32];
        digest.copy_from_slice(&record[24..56]);
        Ok(BootObjectRecord {
            kind,
            offset: read_u64(record, 8)?,
            bytes: read_u64(record, 16)?,
            digest,
        })
    }

    pub fn object_bytes(self, index: usize) -> Result<&'a [u8], BootBundleError> {
        let object = self.object(index)?;
        let offset = usize_from_u64(object.offset)?;
        let bytes = usize_from_u64(object.bytes)?;
        exact_slice(self.bytes, offset, bytes)
    }

    pub fn kernel_bootstrap_plan_object_index(self) -> Result<usize, BootBundleError> {
        self.unique_object_index(BootObjectKind::KernelBootstrapPlan)
    }

    pub fn kernel_image_bytes_object_index(self) -> Result<usize, BootBundleError> {
        self.unique_object_index(BootObjectKind::KernelImageBytes)
    }

    fn unique_object_index(self, kind: BootObjectKind) -> Result<usize, BootBundleError> {
        let mut found = None;
        for index in 0..self.header.object_count as usize {
            if self.object(index)?.kind == kind {
                if found.is_some() {
                    return Err(BootBundleError::InvalidKernelObjectSet);
                }
                found = Some(index);
            }
        }
        found.ok_or(BootBundleError::InvalidKernelObjectSet)
    }

    fn validate_objects(self) -> Result<(), BootBundleError> {
        let metadata_end = usize_from_u64(self.header.object_table_offset)?
            .checked_add(
                (self.header.object_count as usize)
                    .checked_mul(BOOT_OBJECT_RECORD_BYTES)
                    .ok_or(BootBundleError::InvalidHeader)?,
            )
            .ok_or(BootBundleError::InvalidHeader)?;
        let payload_offset = usize_from_u64(self.header.payload_offset)?;
        if !all_zero(exact_slice(
            self.bytes,
            metadata_end,
            payload_offset
                .checked_sub(metadata_end)
                .ok_or(BootBundleError::NonCanonicalLayout)?,
        )?) {
            return Err(BootBundleError::NonZeroPadding);
        }

        let mut expected_offset = payload_offset;
        for index in 0..self.header.object_count as usize {
            let object = self.object(index)?;
            if object.bytes == 0 || digest_is_zero(&object.digest) {
                return Err(if object.bytes == 0 {
                    BootBundleError::InvalidObjectRange
                } else {
                    BootBundleError::ZeroObjectDigest
                });
            }
            let offset = usize_from_u64(object.offset)?;
            let length = usize_from_u64(object.bytes)?;
            if offset != expected_offset || offset % BOOT_OBJECT_ALIGNMENT != 0 {
                return Err(BootBundleError::NonCanonicalLayout);
            }
            let end = offset
                .checked_add(length)
                .ok_or(BootBundleError::InvalidObjectRange)?;
            if end > self.bytes.len() {
                return Err(BootBundleError::InvalidObjectRange);
            }
            let aligned_end = align_up(end, BOOT_OBJECT_ALIGNMENT)?;
            if aligned_end > self.bytes.len() {
                return Err(BootBundleError::InvalidObjectRange);
            }
            if !all_zero(&self.bytes[end..aligned_end]) {
                return Err(BootBundleError::NonZeroPadding);
            }
            expected_offset = aligned_end;
        }
        if expected_offset != self.bytes.len() {
            return Err(BootBundleError::NonCanonicalLayout);
        }
        self.kernel_bootstrap_plan_object_index()?;
        self.kernel_image_bytes_object_index()?;
        Ok(())
    }

    fn validate_roots_and_dependencies(self) -> Result<(), BootBundleError> {
        let root_count = self.header.root_count as usize;
        let object_count = self.header.object_count as usize;
        let mut expected_dependency = 0usize;
        let mut pm_count = 0usize;

        for index in 0..root_count {
            let root = self.root(index)?;
            if root.root_role_id == 0
                || root.flags & !ROOT_FLAG_PM_GENESIS != 0
                || root.kernel_abi_revision == 0
            {
                return Err(BootBundleError::InvalidRoot);
            }
            for previous in 0..index {
                if self.root(previous)?.root_role_id == root.root_role_id {
                    return Err(BootBundleError::DuplicateRootRole);
                }
            }
            if root.is_pm_genesis() {
                pm_count += 1;
                if root.dependency_count != 0 {
                    return Err(BootBundleError::InvalidPmRoot);
                }
            }
            if root.first_dependency as usize != expected_dependency {
                return Err(BootBundleError::NonCanonicalLayout);
            }
            expected_dependency = expected_dependency
                .checked_add(root.dependency_count as usize)
                .ok_or(BootBundleError::InvalidDependency)?;
            if expected_dependency > self.header.dependency_count as usize {
                return Err(BootBundleError::InvalidDependency);
            }

            for (object_index, expected_kind) in [
                (
                    root.root_image_plan_object as usize,
                    BootObjectKind::RootImagePlan,
                ),
                (
                    root.execution_context_object as usize,
                    BootObjectKind::ExecutionContext,
                ),
                (
                    root.initial_handle_plan_object as usize,
                    BootObjectKind::InitialHandlePlan,
                ),
            ] {
                if object_index >= object_count || self.object(object_index)?.kind != expected_kind
                {
                    return Err(BootBundleError::InvalidObjectReference);
                }
            }

            let first = root.first_dependency as usize;
            let count = root.dependency_count as usize;
            for local in 0..count {
                let target = self.dependency(first + local)? as usize;
                if target >= root_count || target == index {
                    return Err(BootBundleError::InvalidDependency);
                }
                for previous in 0..local {
                    if self.dependency(first + previous)? as usize == target {
                        return Err(BootBundleError::DuplicateDependency);
                    }
                }
            }
        }

        if expected_dependency != self.header.dependency_count as usize {
            return Err(BootBundleError::NonCanonicalLayout);
        }
        if pm_count != 1 {
            return Err(BootBundleError::InvalidPmRoot);
        }

        let mut visit_state = [0u8; MAX_BOOT_ROOTS];
        for root in 0..root_count {
            visit_root(self, root, &mut visit_state)?;
        }
        Ok(())
    }
}

fn parse_header(bytes: &[u8]) -> Result<BootBundleHeader, BootBundleError> {
    if bytes.len() < BOOT_BUNDLE_HEADER_BYTES {
        return Err(BootBundleError::Truncated);
    }
    if bytes.len() > MAX_BOOT_BUNDLE_BYTES {
        return Err(BootBundleError::CapacityExceeded {
            class: BootBundleCapacity::Bytes,
            required: bytes.len() as u64,
            ceiling: MAX_BOOT_BUNDLE_BYTES as u64,
        });
    }
    if bytes[0..8] != BOOT_BUNDLE_MAGIC {
        return Err(BootBundleError::InvalidMagic);
    }
    let version = read_u16(bytes, 8)?;
    if version != BOOT_BUNDLE_VERSION {
        return Err(BootBundleError::UnsupportedVersion(version));
    }
    if read_u16(bytes, 10)? as usize != BOOT_BUNDLE_HEADER_BYTES {
        return Err(BootBundleError::InvalidHeader);
    }
    if read_u32(bytes, 12)? != 0 {
        return Err(BootBundleError::UnknownFlags);
    }
    if read_u32(bytes, 44)? != 0 || read_u64(bytes, 88)? != 0 {
        return Err(BootBundleError::NonZeroReserved);
    }

    let header = BootBundleHeader {
        bundle_bytes: read_u64(bytes, 16)?,
        generation_sequence: read_u64(bytes, 24)?,
        root_count: read_u32(bytes, 32)?,
        dependency_count: read_u32(bytes, 36)?,
        object_count: read_u32(bytes, 40)?,
        root_table_offset: read_u64(bytes, 48)?,
        dependency_table_offset: read_u64(bytes, 56)?,
        object_table_offset: read_u64(bytes, 64)?,
        payload_offset: read_u64(bytes, 72)?,
        payload_bytes: read_u64(bytes, 80)?,
    };
    if header.bundle_bytes != bytes.len() as u64 || header.generation_sequence == 0 {
        return Err(BootBundleError::InvalidHeader);
    }
    check_count(
        BootBundleCapacity::Roots,
        header.root_count as u64,
        1,
        MAX_BOOT_ROOTS as u64,
    )?;
    check_count(
        BootBundleCapacity::Dependencies,
        header.dependency_count as u64,
        0,
        MAX_BOOT_DEPENDENCIES as u64,
    )?;
    check_count(
        BootBundleCapacity::Objects,
        header.object_count as u64,
        MIN_BOOT_OBJECTS as u64,
        MAX_BOOT_OBJECTS as u64,
    )?;

    let roots_end = BOOT_BUNDLE_HEADER_BYTES
        .checked_add(
            (header.root_count as usize)
                .checked_mul(BOOT_ROOT_RECORD_BYTES)
                .ok_or(BootBundleError::InvalidHeader)?,
        )
        .ok_or(BootBundleError::InvalidHeader)?;
    let dependencies_end = roots_end
        .checked_add(
            (header.dependency_count as usize)
                .checked_mul(BOOT_DEPENDENCY_RECORD_BYTES)
                .ok_or(BootBundleError::InvalidHeader)?,
        )
        .ok_or(BootBundleError::InvalidHeader)?;
    let objects_end = dependencies_end
        .checked_add(
            (header.object_count as usize)
                .checked_mul(BOOT_OBJECT_RECORD_BYTES)
                .ok_or(BootBundleError::InvalidHeader)?,
        )
        .ok_or(BootBundleError::InvalidHeader)?;
    let payload_offset = align_up(objects_end, BOOT_PAYLOAD_ALIGNMENT)?;
    let payload_bytes = bytes
        .len()
        .checked_sub(payload_offset)
        .ok_or(BootBundleError::InvalidHeader)?;
    if payload_bytes == 0
        || header.root_table_offset != BOOT_BUNDLE_HEADER_BYTES as u64
        || header.dependency_table_offset != roots_end as u64
        || header.object_table_offset != dependencies_end as u64
        || header.payload_offset != payload_offset as u64
        || header.payload_bytes != payload_bytes as u64
    {
        return Err(BootBundleError::NonCanonicalLayout);
    }
    Ok(header)
}

fn visit_root(
    view: BootBundleView<'_>,
    root_index: usize,
    state: &mut [u8; MAX_BOOT_ROOTS],
) -> Result<(), BootBundleError> {
    match state[root_index] {
        1 => return Err(BootBundleError::DependencyCycle),
        2 => return Ok(()),
        _ => {}
    }
    state[root_index] = 1;
    let root = view.root(root_index)?;
    let first = root.first_dependency as usize;
    for local in 0..root.dependency_count as usize {
        let dependency = view.dependency(first + local)? as usize;
        visit_root(view, dependency, state)?;
    }
    state[root_index] = 2;
    Ok(())
}

fn check_count(
    class: BootBundleCapacity,
    value: u64,
    minimum: u64,
    ceiling: u64,
) -> Result<(), BootBundleError> {
    if value < minimum || value > ceiling {
        Err(BootBundleError::CapacityExceeded {
            class,
            required: value,
            ceiling,
        })
    } else {
        Ok(())
    }
}

fn table_record_offset(
    table_offset: u64,
    index: usize,
    record_bytes: usize,
) -> Result<usize, BootBundleError> {
    usize_from_u64(table_offset)?
        .checked_add(
            index
                .checked_mul(record_bytes)
                .ok_or(BootBundleError::InvalidHeader)?,
        )
        .ok_or(BootBundleError::InvalidHeader)
}

fn exact_slice(bytes: &[u8], offset: usize, length: usize) -> Result<&[u8], BootBundleError> {
    let end = offset
        .checked_add(length)
        .ok_or(BootBundleError::Truncated)?;
    bytes.get(offset..end).ok_or(BootBundleError::Truncated)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, BootBundleError> {
    let field = exact_slice(bytes, offset, 2)?;
    Ok(u16::from_le_bytes([field[0], field[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, BootBundleError> {
    let field = exact_slice(bytes, offset, 4)?;
    Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, BootBundleError> {
    let field = exact_slice(bytes, offset, 8)?;
    Ok(u64::from_le_bytes([
        field[0], field[1], field[2], field[3], field[4], field[5], field[6], field[7],
    ]))
}

fn usize_from_u64(value: u64) -> Result<usize, BootBundleError> {
    usize::try_from(value).map_err(|_| BootBundleError::InvalidHeader)
}

fn align_up(value: usize, alignment: usize) -> Result<usize, BootBundleError> {
    value
        .checked_add(alignment - 1)
        .map(|end| end & !(alignment - 1))
        .ok_or(BootBundleError::InvalidHeader)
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

    fn valid_bundle() -> Vec<u8> {
        let root_count = 2usize;
        let dependency_count = 1usize;
        let object_count = 9usize;
        let roots_offset = BOOT_BUNDLE_HEADER_BYTES;
        let dependencies_offset = roots_offset + root_count * BOOT_ROOT_RECORD_BYTES;
        let objects_offset = dependencies_offset + dependency_count * BOOT_DEPENDENCY_RECORD_BYTES;
        let payload_offset = align_up(
            objects_offset + object_count * BOOT_OBJECT_RECORD_BYTES,
            BOOT_PAYLOAD_ALIGNMENT,
        )
        .unwrap();
        let mut bytes = vec![0u8; payload_offset];
        let payloads: [&[u8]; 9] = [
            b"pm image plan",
            b"pm execution",
            b"pm handles",
            b"store image plan",
            b"store execution",
            b"store handles",
            b"native image bytes",
            b"kernel bootstrap plan",
            b"kernel image bytes",
        ];
        let kinds = [
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
            BootObjectKind::KernelBootstrapPlan,
            BootObjectKind::KernelImageBytes,
        ];
        let mut object_offset = payload_offset;
        for (index, payload) in payloads.iter().enumerate() {
            object_offset = align_up(object_offset, BOOT_OBJECT_ALIGNMENT).unwrap();
            bytes.resize(object_offset, 0);
            let record = objects_offset + index * BOOT_OBJECT_RECORD_BYTES;
            put_u16(&mut bytes, record, kinds[index].raw());
            put_u64(&mut bytes, record + 8, object_offset as u64);
            put_u64(&mut bytes, record + 16, payload.len() as u64);
            bytes[record + 24..record + 56].fill((index + 1) as u8);
            bytes.extend_from_slice(payload);
            object_offset += payload.len();
        }
        bytes.resize(align_up(bytes.len(), BOOT_OBJECT_ALIGNMENT).unwrap(), 0);

        bytes[0..8].copy_from_slice(&BOOT_BUNDLE_MAGIC);
        put_u16(&mut bytes, 8, BOOT_BUNDLE_VERSION);
        put_u16(&mut bytes, 10, BOOT_BUNDLE_HEADER_BYTES as u16);
        let bundle_bytes = bytes.len() as u64;
        let payload_bytes = (bytes.len() - payload_offset) as u64;
        put_u64(&mut bytes, 16, bundle_bytes);
        put_u64(&mut bytes, 24, 7);
        put_u32(&mut bytes, 32, root_count as u32);
        put_u32(&mut bytes, 36, dependency_count as u32);
        put_u32(&mut bytes, 40, object_count as u32);
        put_u64(&mut bytes, 48, roots_offset as u64);
        put_u64(&mut bytes, 56, dependencies_offset as u64);
        put_u64(&mut bytes, 64, objects_offset as u64);
        put_u64(&mut bytes, 72, payload_offset as u64);
        put_u64(&mut bytes, 80, payload_bytes);

        put_u64(&mut bytes, roots_offset, 10);
        put_u32(&mut bytes, roots_offset + 8, ROOT_FLAG_PM_GENESIS);
        put_u32(&mut bytes, roots_offset + 12, 1);
        put_u32(&mut bytes, roots_offset + 16, 0);
        put_u32(&mut bytes, roots_offset + 20, 1);
        put_u32(&mut bytes, roots_offset + 24, 2);

        let second = roots_offset + BOOT_ROOT_RECORD_BYTES;
        put_u64(&mut bytes, second, 20);
        put_u32(&mut bytes, second + 12, 1);
        put_u32(&mut bytes, second + 16, 3);
        put_u32(&mut bytes, second + 20, 4);
        put_u32(&mut bytes, second + 24, 5);
        put_u32(&mut bytes, second + 28, 0);
        put_u32(&mut bytes, second + 32, 1);
        put_u32(&mut bytes, dependencies_offset, 0);
        bytes
    }

    #[test]
    fn canonical_bundle_decodes_without_native_layout() {
        let bytes = valid_bundle();
        let view = BootBundleView::parse(&bytes).unwrap();
        assert_eq!(view.header().generation_sequence, 7);
        assert!(view.root(0).unwrap().is_pm_genesis());
        assert_eq!(view.root(1).unwrap().root_role_id, 20);
        assert_eq!(view.dependency(0), Ok(0));
        assert_eq!(view.object(6).unwrap().kind, BootObjectKind::RootImageBytes);
        assert_eq!(view.object_bytes(6), Ok(&b"native image bytes"[..]));
        assert_eq!(view.kernel_bootstrap_plan_object_index(), Ok(7));
        assert_eq!(view.kernel_image_bytes_object_index(), Ok(8));
    }

    #[test]
    fn noncanonical_offsets_padding_and_reserved_bits_fail_closed() {
        let mut wrong_offset = valid_bundle();
        let roots_offset = BOOT_BUNDLE_HEADER_BYTES;
        let object_offset = read_u64(&wrong_offset, 64).unwrap() as usize;
        put_u64(&mut wrong_offset, object_offset + 8, 0);
        assert_eq!(
            BootBundleView::parse(&wrong_offset).unwrap_err(),
            BootBundleError::NonCanonicalLayout
        );

        let mut padding = valid_bundle();
        let payload_offset = read_u64(&padding, 72).unwrap() as usize;
        padding[payload_offset - 1] = 1;
        assert_eq!(
            BootBundleView::parse(&padding).unwrap_err(),
            BootBundleError::NonZeroPadding
        );

        let mut reserved = valid_bundle();
        reserved[roots_offset + 63] = 1;
        assert_eq!(
            BootBundleView::parse(&reserved).unwrap_err(),
            BootBundleError::NonZeroReserved
        );
    }

    #[test]
    fn roles_pm_and_object_kinds_are_exact() {
        let mut duplicate_role = valid_bundle();
        let second = BOOT_BUNDLE_HEADER_BYTES + BOOT_ROOT_RECORD_BYTES;
        put_u64(&mut duplicate_role, second, 10);
        assert_eq!(
            BootBundleView::parse(&duplicate_role).unwrap_err(),
            BootBundleError::DuplicateRootRole
        );

        let mut second_pm = valid_bundle();
        put_u32(&mut second_pm, second + 8, ROOT_FLAG_PM_GENESIS);
        assert_eq!(
            BootBundleView::parse(&second_pm).unwrap_err(),
            BootBundleError::InvalidPmRoot
        );

        let mut wrong_kind = valid_bundle();
        let objects_offset = read_u64(&wrong_kind, 64).unwrap() as usize;
        put_u16(
            &mut wrong_kind,
            objects_offset,
            BootObjectKind::RootImageBytes.raw(),
        );
        assert_eq!(
            BootBundleView::parse(&wrong_kind).unwrap_err(),
            BootBundleError::InvalidObjectReference
        );
    }

    #[test]
    fn kernel_pair_is_global_unique_and_mandatory() {
        let objects_offset = read_u64(&valid_bundle(), 64).unwrap() as usize;

        let mut missing_plan = valid_bundle();
        put_u16(
            &mut missing_plan,
            objects_offset + 7 * BOOT_OBJECT_RECORD_BYTES,
            BootObjectKind::RootImageBytes.raw(),
        );
        assert_eq!(
            BootBundleView::parse(&missing_plan).unwrap_err(),
            BootBundleError::InvalidKernelObjectSet
        );

        let mut duplicate_plan = valid_bundle();
        put_u16(
            &mut duplicate_plan,
            objects_offset + 8 * BOOT_OBJECT_RECORD_BYTES,
            BootObjectKind::KernelBootstrapPlan.raw(),
        );
        assert_eq!(
            BootBundleView::parse(&duplicate_plan).unwrap_err(),
            BootBundleError::InvalidKernelObjectSet
        );

        let mut old_object_floor = valid_bundle();
        put_u32(&mut old_object_floor, 40, (MIN_BOOT_OBJECTS - 1) as u32);
        assert_eq!(
            BootBundleView::parse(&old_object_floor).unwrap_err(),
            BootBundleError::CapacityExceeded {
                class: BootBundleCapacity::Objects,
                required: (MIN_BOOT_OBJECTS - 1) as u64,
                ceiling: MAX_BOOT_OBJECTS as u64,
            }
        );
    }

    #[test]
    fn header_version_flags_capacity_and_digest_presence_fail_closed() {
        let bytes = valid_bundle();
        assert_eq!(
            BootBundleView::parse(&bytes[..BOOT_BUNDLE_HEADER_BYTES - 1]).unwrap_err(),
            BootBundleError::Truncated
        );

        let mut version = bytes.clone();
        put_u16(&mut version, 8, BOOT_BUNDLE_VERSION + 1);
        assert_eq!(
            BootBundleView::parse(&version).unwrap_err(),
            BootBundleError::UnsupportedVersion(BOOT_BUNDLE_VERSION + 1)
        );

        let mut flags = bytes.clone();
        put_u32(&mut flags, 12, 1);
        assert_eq!(
            BootBundleView::parse(&flags).unwrap_err(),
            BootBundleError::UnknownFlags
        );

        let mut too_many_roots = bytes.clone();
        put_u32(&mut too_many_roots, 32, MAX_BOOT_ROOTS as u32 + 1);
        assert_eq!(
            BootBundleView::parse(&too_many_roots).unwrap_err(),
            BootBundleError::CapacityExceeded {
                class: BootBundleCapacity::Roots,
                required: MAX_BOOT_ROOTS as u64 + 1,
                ceiling: MAX_BOOT_ROOTS as u64,
            }
        );

        let mut zero_digest = bytes;
        let objects_offset = read_u64(&zero_digest, 64).unwrap() as usize;
        zero_digest[objects_offset + 24..objects_offset + 56].fill(0);
        assert_eq!(
            BootBundleView::parse(&zero_digest).unwrap_err(),
            BootBundleError::ZeroObjectDigest
        );
    }

    #[test]
    fn dependency_self_duplicate_and_cycle_fail_closed() {
        let dependencies_offset = BOOT_BUNDLE_HEADER_BYTES + 2 * BOOT_ROOT_RECORD_BYTES;
        let second = BOOT_BUNDLE_HEADER_BYTES + BOOT_ROOT_RECORD_BYTES;

        let mut self_edge = valid_bundle();
        put_u32(&mut self_edge, dependencies_offset, 1);
        assert_eq!(
            BootBundleView::parse(&self_edge).unwrap_err(),
            BootBundleError::InvalidDependency
        );

        let mut duplicate = valid_bundle();
        let old_objects_offset = read_u64(&duplicate, 64).unwrap() as usize;
        let object_table_bytes = 9 * BOOT_OBJECT_RECORD_BYTES;
        let duplicate_objects_offset = old_objects_offset + BOOT_DEPENDENCY_RECORD_BYTES;
        duplicate.copy_within(
            old_objects_offset..old_objects_offset + object_table_bytes,
            duplicate_objects_offset,
        );
        put_u32(&mut duplicate, 36, 2);
        put_u64(&mut duplicate, 64, duplicate_objects_offset as u64);
        put_u32(&mut duplicate, second + 32, 2);
        put_u32(&mut duplicate, dependencies_offset, 0);
        put_u32(
            &mut duplicate,
            dependencies_offset + BOOT_DEPENDENCY_RECORD_BYTES,
            0,
        );
        assert_eq!(
            BootBundleView::parse(&duplicate).unwrap_err(),
            BootBundleError::DuplicateDependency
        );

        let mut cycle = valid_bundle();
        let old_objects_offset = read_u64(&cycle, 64).unwrap() as usize;
        let third = BOOT_BUNDLE_HEADER_BYTES + 2 * BOOT_ROOT_RECORD_BYTES;
        let cycle_dependencies_offset = BOOT_BUNDLE_HEADER_BYTES + 3 * BOOT_ROOT_RECORD_BYTES;
        let cycle_objects_offset = cycle_dependencies_offset + 2 * BOOT_DEPENDENCY_RECORD_BYTES;
        cycle.copy_within(
            old_objects_offset..old_objects_offset + object_table_bytes,
            cycle_objects_offset,
        );
        cycle[third..cycle_objects_offset].fill(0);
        put_u32(&mut cycle, 32, 3);
        put_u32(&mut cycle, 36, 2);
        put_u64(&mut cycle, 56, cycle_dependencies_offset as u64);
        put_u64(&mut cycle, 64, cycle_objects_offset as u64);
        put_u32(&mut cycle, second + 28, 0);
        put_u32(&mut cycle, second + 32, 1);
        put_u64(&mut cycle, third, 30);
        put_u32(&mut cycle, third + 12, 1);
        put_u32(&mut cycle, third + 16, 3);
        put_u32(&mut cycle, third + 20, 4);
        put_u32(&mut cycle, third + 24, 5);
        put_u32(&mut cycle, third + 28, 1);
        put_u32(&mut cycle, third + 32, 1);
        put_u32(&mut cycle, cycle_dependencies_offset, 2);
        put_u32(
            &mut cycle,
            cycle_dependencies_offset + BOOT_DEPENDENCY_RECORD_BYTES,
            1,
        );
        assert_eq!(
            BootBundleView::parse(&cycle).unwrap_err(),
            BootBundleError::DependencyCycle
        );
    }

    #[test]
    fn receipt_rejects_zero_authority_facts() {
        assert!(BootBundleAuthenticityReceipt::new(0, 1, 1, 1, 4096, [1; 32]).is_none());
        assert!(BootBundleAuthenticityReceipt::new(1, 1, 1, 1, 4096, [0; 32]).is_none());
        assert!(BootBundleAuthenticityReceipt::new(1, 2, 3, 4, 4096, [5; 32]).is_some());
        assert!(BootBundleSourceLeaseReceipt::new(1, 2, 0, 4096, [5; 32]).is_none());
        assert!(BootBundleSourceLeaseReceipt::new(1, 2, 4, 4096, [0; 32]).is_none());
        assert!(BootBundleSourceLeaseReceipt::new(1, 2, 4, 4096, [5; 32]).is_some());
        assert!(BootBundleSourceReleaseReceipt::new(1, 2, 4, 0, [5; 32], [6; 32]).is_none());
        assert!(BootBundleSourceReleaseReceipt::new(1, 2, 4, 7, [5; 32], [0; 32]).is_none());
        assert!(BootBundleSourceReleaseReceipt::new(1, 2, 4, 7, [5; 32], [6; 32]).is_some());
        assert!(BootBundleSourceRollbackReceipt::new(1, 2, 4, 7, [5; 32], [0; 32]).is_none());
        assert!(BootBundleSourceRollbackReceipt::new(1, 2, 4, 7, [5; 32], [7; 32]).is_some());
    }

    fn local_identity(system: bool) -> M1LocalSourceIdentity {
        M1LocalSourceIdentity::new(
            2,
            3,
            4,
            [0x31; 32],
            system,
            if system { 11 } else { 12 },
            if system { 4096 } else { 8192 },
            4096,
            [0x42; 32],
        )
        .unwrap()
    }

    #[test]
    fn m1_local_identity_has_canonical_nine_fact_round_trip_and_rejects_incomplete_bytes() {
        for system in [true, false] {
            let identity = local_identity(system);
            let bytes = identity.canonical_bytes();
            assert_eq!(bytes.len(), 120);
            assert_eq!(u64::from_le_bytes(bytes[0..8].try_into().unwrap()), 2);
            assert_eq!(u64::from_le_bytes(bytes[8..16].try_into().unwrap()), 3);
            assert_eq!(u64::from_le_bytes(bytes[16..24].try_into().unwrap()), 4);
            assert_eq!(&bytes[24..56], &[0x31; 32]);
            assert_eq!(bytes[56], if system { 1 } else { 2 });
            assert!(bytes[57..64].iter().all(|byte| *byte == 0));
            assert_eq!(
                u64::from_le_bytes(bytes[64..72].try_into().unwrap()),
                if system { 11 } else { 12 }
            );
            assert_eq!(
                u64::from_le_bytes(bytes[72..80].try_into().unwrap()),
                if system { 4096 } else { 8192 }
            );
            assert_eq!(u64::from_le_bytes(bytes[80..88].try_into().unwrap()), 4096);
            assert_eq!(&bytes[88..120], &[0x42; 32]);
            assert_eq!(
                M1LocalSourceIdentity::from_canonical_bytes(&bytes),
                Some(identity)
            );

            for range in [
                0..8,
                8..16,
                16..24,
                24..56,
                56..57,
                64..72,
                72..80,
                80..88,
                88..120,
            ] {
                let mut missing = bytes;
                missing[range].fill(0);
                assert_eq!(M1LocalSourceIdentity::from_canonical_bytes(&missing), None);
            }
            let mut reserved = bytes;
            reserved[57] = 1;
            assert_eq!(M1LocalSourceIdentity::from_canonical_bytes(&reserved), None);
        }
        assert_eq!(M1LocalSourceIdentity::from_canonical_bytes(&[0; 119]), None);
        assert_eq!(M1LocalSourceIdentity::from_canonical_bytes(&[0; 121]), None);
    }

    #[test]
    fn m1_source_and_binding_receipts_preserve_local_vs_outer_digest_domains() {
        let identity = local_identity(true);
        assert_ne!(identity.source_digest(), identity.local_digest());

        let lease = BootBundleSourceLeaseReceipt::from_m1_local(identity);
        assert_eq!(lease.m1_local_source(), Some(identity));
        assert_eq!(lease.boot_attempt(), identity.boot_attempt());
        assert_eq!(
            lease.physical_slot_generation(),
            identity.physical_slot_generation()
        );
        assert_eq!(lease.source_lease_epoch(), identity.source_lease_epoch());
        assert_eq!(lease.bundle_bytes(), identity.local_bytes());
        assert_eq!(lease.bundle_digest(), identity.local_digest());

        let authenticity = BootBundleAuthenticityReceipt::from_m1_local(identity, 5, 6).unwrap();
        assert_eq!(authenticity.m1_local_source(), Some(identity));
        assert_eq!(authenticity.boot_attempt(), identity.boot_attempt());
        assert_eq!(
            authenticity.physical_slot_generation(),
            identity.physical_slot_generation()
        );
        assert_eq!(authenticity.bundle_bytes(), identity.local_bytes());
        assert_eq!(authenticity.bundle_digest(), identity.local_digest());

        let root_set_digest = [0x75; 32];
        let release =
            BootBundleSourceReleaseReceipt::from_m1_local(identity, 7, [0x53; 32], root_set_digest)
                .unwrap();
        assert_eq!(release.m1_local_source(), Some(identity));
        assert_eq!(release.source_lease_epoch(), identity.source_lease_epoch());
        assert_eq!(release.bundle_digest(), identity.local_digest());
        assert_eq!(release.root_set_digest(), root_set_digest);
        assert!(
            BootBundleSourceReleaseReceipt::from_m1_local(identity, 7, [0x53; 32], [0; 32],)
                .is_none()
        );

        let rollback =
            BootBundleSourceRollbackReceipt::from_m1_local(identity, 7, [0x64; 32]).unwrap();
        assert_eq!(rollback.m1_local_source(), Some(identity));
        assert_eq!(rollback.source_lease_epoch(), identity.source_lease_epoch());
        assert_eq!(rollback.bundle_digest(), identity.local_digest());

        assert_eq!(
            BootBundleSourceLeaseReceipt::new(
                identity.boot_attempt(),
                identity.physical_slot_generation(),
                identity.source_lease_epoch(),
                identity.local_bytes(),
                identity.local_digest()
            )
            .unwrap()
            .m1_local_source(),
            None,
            "legacy-shaped constructors do not synthesize the local source identity"
        );
        assert_eq!(identity.source_digest(), [0x31; 32]);
        assert_eq!(identity.local_digest(), [0x42; 32]);
    }
}
