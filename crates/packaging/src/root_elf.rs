//! ScriptOS BootServiceSet Native ELF to canonical root page-template conversion.
//!
//! This is an offline host mechanism. It does not select a package, role, workspace, grants or
//! authority. It accepts one already-selected, relocation-free RV64 PIE and emits only the
//! `RootImagePlan + RootImageBytes` pair consumed by the signed boot bundle. SoS never parses ELF.

use shared::{
    boot_bundle::MAX_BOOT_BUNDLE_BYTES,
    boot_root::{
        RootImageMappingKind, MAX_ROOT_IMAGE_MAPPINGS, NO_MAPPING_INDEX,
        ROOT_LOADER_POLICY_REVISION, ROOT_PAGE_BYTES, ROOT_STARTUP_ABI_REVISION,
    },
    kernel_abi::{TrapAbiClass, KERNEL_ABI_REVISION},
    memory_security::MemorySecurityClass,
    startup_abi::{
        EntryContractId, StartupDataView, StartupEnvironment, STARTUP_DATA_HEADER_BYTES,
    },
};

use crate::{
    boot_root::{
        encode_m1_pm_startup_data, encode_no_environment_startup_data, encode_root_image_plan,
        BootRootEncodeError, RootImageMappingSpec, RootImagePlanSpec,
    },
    elf_page_template::{
        build_rv64_pic_page_template, ElfPageTemplateError, ElfRelocationPolicy, PageTemplateBudget,
    },
};

const DRIVER_DMA_START_SYMBOL: &[u8] = b"__scriptos_driver_dma_start";
const RAW_STORE_READ_BUFFER_START_SYMBOL: &[u8] = b"__scriptos_raw_store_read_buffer_start";
const RAW_STORE_WRITE_BUFFER_START_SYMBOL: &[u8] = b"__scriptos_raw_store_write_buffer_start";
const RAW_STORE_SCRATCH_START_SYMBOL: &[u8] = b"__scriptos_raw_store_scratch_start";
const RAW_STORE_STAGING_START_SYMBOL: &[u8] = b"__scriptos_raw_store_staging_start";
const RAW_STORE_STAGING_END_SYMBOL: &[u8] = b"__scriptos_raw_store_staging_end";
const AUDIT_RAW_START_SYMBOL: &[u8] = b"__scriptos_m1_audit_raw_start";
const AUDIT_SPOOL_START_SYMBOL: &[u8] = b"__scriptos_audit_spool_start";
const IDENTITY_RAW_READ_BUFFER_START_SYMBOL: &[u8] = b"__scriptos_identity_read_buffer_start";
const PACKAGE_RAW_READ_BUFFER_START_SYMBOL: &[u8] = b"__scriptos_package_read_buffer_start";
const PACKAGE_SOURCE_BUFFER_START_SYMBOL: &[u8] = b"__scriptos_package_source_buffer_start";
const CREDENTIAL_STATE_START_SYMBOL: &[u8] = b"__scriptos_credential_state_start";
const CREDENTIAL_RAW_READ_START_SYMBOL: &[u8] = b"__scriptos_credential_raw_read_start";
const CREDENTIAL_IDENTITY_READ_START_SYMBOL: &[u8] = b"__scriptos_credential_identity_read_start";
const ASSEMBLER_CATALOG_READ_START_SYMBOL: &[u8] = b"__scriptos_assembler_catalog_read_start";
const ASSEMBLER_RAW_READ_START_SYMBOL: &[u8] = b"__scriptos_assembler_raw_read_start";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootElfBuildPolicy {
    pub root_image_bytes_object: u32,
    pub stack_bytes: u64,
    pub package_revision_digest: [u8; 32],
    pub entry_contract: EntryContractId,
    /// Require one dedicated zero-file-byte RW+NX load mapping of this many pages.
    pub driver_dma_page_count: Option<u32>,
    /// Require two distinct dedicated zero-file-byte RW+NX mappings of this many pages each.
    pub raw_store_bulk_buffer_page_count: Option<u32>,
    /// Exact provider-private staging tail in the Secret scratch load: C3 zero, C4/M1 256/576 pages.
    pub raw_store_staging_page_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootElfArtifact {
    pub plan: Vec<u8>,
    pub image: Vec<u8>,
    /// Build-time evidence only. The signed plan remains the runtime authority.
    pub driver_dma_mapping_index: Option<u32>,
    /// Build-time evidence only, ordered as block-read then block-write.
    pub raw_store_bulk_mapping_indices: Option<[u32; 2]>,
    /// Entropy mode only: state, source scratch and ordinary control mapping indices.
    pub entropy_mapping_indices: Option<[u32; 3]>,
    /// Audit mode only: exact zero-file-byte RW+NX spool mapping.
    pub audit_spool_mapping_index: Option<u32>,
    /// M1 SYSTEM Audit only: exclusive Ordinary RawStore owner window.
    pub audit_raw_mapping_index: Option<u32>,
    /// Identity mode only: exact zero-file-byte RW+NX raw-read mapping.
    pub identity_raw_mapping_index: Option<u32>,
    /// Package mode only: distinct exact zero-file-byte RW+NX Raw and MM Source windows.
    pub package_mapping_indices: Option<[u32; 2]>,
    /// Credential mode only: state, raw-read and Identity-response mapping indices.
    pub credential_mapping_indices: Option<[u32; 3]>,
    /// Assembler mode only: catalog and raw mapping indices.
    pub assembler_mapping_indices: Option<[u32; 2]>,
    /// SYSTEM M1 only: MM ReadBorrowed canonical ordinary-input transfer window.
    pub assembler_ordinary_mapping_index: Option<u32>,
    /// NORMAL M1 only: MM Borrow window for the Terminal peer client.
    pub assembler_terminal_mapping_index: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntropyRootElfBuildPolicy {
    pub root_image_bytes_object: u32,
    pub stack_bytes: u64,
    pub package_revision_digest: [u8; 32],
    pub entry_contract: EntryContractId,
}

pub type AuditRootElfBuildPolicy = EntropyRootElfBuildPolicy;
pub type IdentityRootElfBuildPolicy = EntropyRootElfBuildPolicy;
pub type PackageRootElfBuildPolicy = EntropyRootElfBuildPolicy;
pub type CredentialRootElfBuildPolicy = EntropyRootElfBuildPolicy;
pub type AssemblerRootElfBuildPolicy = EntropyRootElfBuildPolicy;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RootElfBuildError {
    MalformedElf,
    WrongFormat,
    FixedAddressImage,
    UnsupportedArchitecture,
    UnsupportedElfFlags,
    RuntimeRelocation,
    DynamicImport,
    InvalidRelocation,
    InvalidDynamicMetadata,
    InvalidGotMetadata,
    UnsupportedProgramHeader,
    InvalidPolicy,
    InvalidSegment,
    SegmentOverlap,
    InvalidEntry,
    InvalidDriverDmaWindow,
    InvalidRawStoreBulkWindows,
    InvalidRawStoreBuildProfile,
    InvalidAssemblerBuildProfile,
    InvalidEntropyWindow,
    InvalidAuditSpool,
    InvalidIdentityRawWindow,
    InvalidPackageWindows,
    InvalidCredentialWindows,
    InvalidAssemblerWindows,
    InvalidMmHeap,
    SizeOverflow,
    Plan(BootRootEncodeError),
}

/// Match the consumer's inspectable, read-only M1 RawStore compile input before signing bytes.
/// Native provenance still approves the executable code; this check only binds its profile data.
pub(crate) fn check_m1_raw_store_elf_build_profile(
    elf: &[u8],
    profile: Option<shared::boot_policy::M1RawStoreRootBuildProfile>,
) -> Result<(), RootElfBuildError> {
    let expected = profile.map(|profile| profile.elf_metadata());
    check_readonly_build_profile(
        elf,
        b"__scriptos_m1_raw_store_build_profile",
        expected.as_ref().map(|bytes| bytes.as_slice()),
    )
}

pub(crate) fn check_m1_assembler_elf_build_profile(
    elf: &[u8],
    profile: Option<shared::boot_policy::M1AssemblerRootBuildProfile>,
) -> Result<(), RootElfBuildError> {
    // Hard cut: the old raw-only Assembler input does not identify its workspace/local role.
    check_m1_raw_store_elf_build_profile(elf, None)?;
    let expected = profile.map(|profile| profile.elf_metadata());
    check_readonly_build_profile(
        elf,
        b"__scriptos_m1_assembler_build_profile",
        expected.as_ref().map(|bytes| bytes.as_slice()),
    )
    .map_err(|error| match error {
        RootElfBuildError::InvalidRawStoreBuildProfile => {
            RootElfBuildError::InvalidAssemblerBuildProfile
        }
        other => other,
    })
}

fn check_readonly_build_profile(
    elf: &[u8],
    symbol_name: &[u8],
    expected: Option<&[u8]>,
) -> Result<(), RootElfBuildError> {
    use object::{Object, ObjectSection, ObjectSegment, ObjectSymbol, SectionFlags, SegmentFlags};
    let file = object::File::parse(elf).map_err(|_| RootElfBuildError::MalformedElf)?;
    let mut symbols = file
        .symbols()
        .filter(|symbol| symbol.name_bytes().ok() == Some(symbol_name));
    let Some(expected) = expected else {
        return if symbols.next().is_none() {
            Ok(())
        } else {
            Err(RootElfBuildError::InvalidRawStoreBuildProfile)
        };
    };
    let symbol = symbols
        .next()
        .ok_or(RootElfBuildError::InvalidRawStoreBuildProfile)?;
    if symbols.next().is_some()
        || symbol.is_undefined()
        || symbol.is_common()
        || symbol.section_index().is_none()
        || symbol.size() != expected.len() as u64
    {
        return Err(RootElfBuildError::InvalidRawStoreBuildProfile);
    }
    let section = file
        .section_by_index(symbol.section_index().unwrap())
        .map_err(|_| RootElfBuildError::MalformedElf)?;
    if section.name_bytes().ok() != Some(b".rodata")
        || !matches!(section.flags(), SectionFlags::Elf { sh_flags } if sh_flags & 0b111 == 0b010)
        || section
            .data_range(symbol.address(), symbol.size())
            .map_err(|_| RootElfBuildError::MalformedElf)?
            != Some(expected)
    {
        return Err(RootElfBuildError::InvalidRawStoreBuildProfile);
    }
    let mut bytes = None;
    for segment in file.segments() {
        if let Some(data) = segment
            .data_range(symbol.address(), symbol.size())
            .map_err(|_| RootElfBuildError::MalformedElf)?
        {
            if bytes.is_some() || segment.flags() != (SegmentFlags::Elf { p_flags: 4 }) {
                return Err(RootElfBuildError::InvalidRawStoreBuildProfile);
            }
            bytes = Some(data);
        }
    }
    if bytes != Some(expected) {
        return Err(RootElfBuildError::InvalidRawStoreBuildProfile);
    }
    Ok(())
}

impl From<ElfPageTemplateError> for RootElfBuildError {
    fn from(error: ElfPageTemplateError) -> Self {
        match error {
            ElfPageTemplateError::MalformedElf => Self::MalformedElf,
            ElfPageTemplateError::WrongFormat => Self::WrongFormat,
            ElfPageTemplateError::FixedAddressImage => Self::FixedAddressImage,
            ElfPageTemplateError::UnsupportedArchitecture => Self::UnsupportedArchitecture,
            ElfPageTemplateError::UnsupportedElfFlags => Self::UnsupportedElfFlags,
            ElfPageTemplateError::RuntimeRelocation => Self::RuntimeRelocation,
            ElfPageTemplateError::DynamicImport => Self::DynamicImport,
            ElfPageTemplateError::InvalidRelocation => Self::InvalidRelocation,
            ElfPageTemplateError::InvalidDynamicMetadata => Self::InvalidDynamicMetadata,
            ElfPageTemplateError::InvalidGotMetadata => Self::InvalidGotMetadata,
            ElfPageTemplateError::UnsupportedProgramHeader => Self::UnsupportedProgramHeader,
            ElfPageTemplateError::InvalidSegment => Self::InvalidSegment,
            ElfPageTemplateError::SegmentOverlap => Self::SegmentOverlap,
            ElfPageTemplateError::InvalidEntry => Self::InvalidEntry,
            ElfPageTemplateError::MappingLimitExceeded
            | ElfPageTemplateError::ResourceLimitExceeded => Self::InvalidPolicy,
            ElfPageTemplateError::SizeOverflow => Self::SizeOverflow,
        }
    }
}

impl From<BootRootEncodeError> for RootElfBuildError {
    fn from(error: BootRootEncodeError) -> Self {
        Self::Plan(error)
    }
}

/// Convert one closed-world BootServiceSet root ELF into its canonical signed-bundle objects.
pub fn build_root_elf_artifact(
    elf: &[u8],
    policy: RootElfBuildPolicy,
) -> Result<RootElfArtifact, RootElfBuildError> {
    if policy.entry_contract == shared::system_boot::BLOCK_DRIVER_ENTRY_CONTRACT_ID {
        return build_root_elf_artifact_with_absent_startup(elf, policy, RootElfMode::BlockDriver);
    }
    if policy.entry_contract == shared::system_boot::RAW_STORE_ENTRY_CONTRACT_ID {
        return build_root_elf_artifact_with_absent_startup(elf, policy, RootElfMode::RawStore);
    }
    build_root_elf_artifact_with_absent_startup(elf, policy, RootElfMode::Default)
}

/// Convert the same M1 PM ELF for either local roster. The signed image carries the only
/// system/normal selector; package identity remains the digest of the unchanged ELF and contract.
pub fn build_m1_pm_root_elf_artifact(
    elf: &[u8],
    policy: RootElfBuildPolicy,
    system: bool,
) -> Result<RootElfArtifact, RootElfBuildError> {
    if policy.entry_contract != shared::system_boot::PM_ENTRY_CONTRACT_ID
        || policy.driver_dma_page_count.is_some()
        || policy.raw_store_bulk_buffer_page_count.is_some()
        || policy.raw_store_staging_page_count != 0
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    let startup = encode_m1_pm_startup_data(system)?;
    build_root_elf_artifact_from_startup(elf, policy, RootElfMode::Default, &startup)
}

/// Convert the Entropy root ELF. Unlike the generic producer, all writable PT_LOADs must be the
/// three named, exact one-page windows exported by the ELF itself; no synthetic mapping is added.
pub fn build_entropy_root_elf_artifact(
    elf: &[u8],
    policy: EntropyRootElfBuildPolicy,
    startup_data: Option<&[u8]>,
) -> Result<RootElfArtifact, RootElfBuildError> {
    if policy.stack_bytes < ROOT_PAGE_BYTES
        || policy.stack_bytes % ROOT_PAGE_BYTES != 0
        || policy.stack_bytes > MAX_BOOT_BUNDLE_BYTES as u64
        || policy.package_revision_digest == [0; 32]
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    let root_policy = RootElfBuildPolicy {
        root_image_bytes_object: policy.root_image_bytes_object,
        stack_bytes: policy.stack_bytes,
        package_revision_digest: policy.package_revision_digest,
        entry_contract: policy.entry_contract,
        driver_dma_page_count: None,
        raw_store_bulk_buffer_page_count: None,
        raw_store_staging_page_count: 0,
    };
    match startup_data {
        Some(startup) => {
            build_root_elf_artifact_from_startup(elf, root_policy, RootElfMode::Entropy, startup)
        }
        None => build_root_elf_artifact_with_absent_startup(elf, root_policy, RootElfMode::Entropy),
    }
}

/// Convert the M1 RawStore ELF with its checked profile and optional ordinary caller table.
/// The source table is StartupData and remains outside the ELF PackageRevision.
pub fn build_m1_raw_store_root_elf_artifact(
    elf: &[u8],
    policy: RootElfBuildPolicy,
    profile: shared::boot_policy::M1RawStoreRootBuildProfile,
    startup_data: &[u8],
) -> Result<RootElfArtifact, RootElfBuildError> {
    if policy.entry_contract != shared::system_boot::RAW_STORE_ENTRY_CONTRACT_ID
        || policy.driver_dma_page_count.is_some()
        || policy.raw_store_bulk_buffer_page_count
            != Some(shared::system_boot::RAW_STORE_BLOCK_BUFFER_PAGE_COUNT)
        || policy.raw_store_staging_page_count
            != shared::boot_policy::M1RawStoreRootBuildProfile::STAGING_PAGE_COUNT
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    check_m1_raw_store_elf_build_profile(elf, Some(profile))?;
    build_root_elf_artifact_from_startup(elf, policy, RootElfMode::RawStore, startup_data)
}

pub fn build_audit_root_elf_artifact(
    elf: &[u8],
    policy: AuditRootElfBuildPolicy,
) -> Result<RootElfArtifact, RootElfBuildError> {
    if policy.stack_bytes < ROOT_PAGE_BYTES
        || policy.stack_bytes % ROOT_PAGE_BYTES != 0
        || policy.package_revision_digest == [0; 32]
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    check_m1_audit_elf_build_profile(elf, None)?;
    build_root_elf_artifact_with_absent_startup(
        elf,
        RootElfBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            package_revision_digest: policy.package_revision_digest,
            entry_contract: policy.entry_contract,
            driver_dma_page_count: None,
            raw_store_bulk_buffer_page_count: None,
            raw_store_staging_page_count: 0,
        },
        RootElfMode::Audit { durable: false },
    )
}

pub fn build_m1_audit_root_elf_artifact(
    elf: &[u8],
    policy: AuditRootElfBuildPolicy,
    profile: shared::boot_policy::M1RawStoreRootBuildProfile,
) -> Result<RootElfArtifact, RootElfBuildError> {
    if policy.entry_contract != shared::system_boot::M1_AUDIT_ENTRY_CONTRACT_ID {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    check_m1_audit_elf_build_profile(elf, Some(profile))?;
    build_root_elf_artifact_with_absent_startup(
        elf,
        RootElfBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            package_revision_digest: policy.package_revision_digest,
            entry_contract: policy.entry_contract,
            driver_dma_page_count: None,
            raw_store_bulk_buffer_page_count: None,
            raw_store_staging_page_count: 0,
        },
        RootElfMode::Audit { durable: true },
    )
}

pub(crate) fn check_m1_audit_elf_build_profile(
    elf: &[u8],
    profile: Option<shared::boot_policy::M1RawStoreRootBuildProfile>,
) -> Result<(), RootElfBuildError> {
    let expected = profile.map(|profile| profile.elf_metadata());
    check_readonly_build_profile(
        elf,
        b"__scriptos_m1_audit_build_profile",
        expected.as_ref().map(|bytes| bytes.as_slice()),
    )
}

/// Convert the Identity root ELF. The fixed Identity entry contract is part of the formal
/// producer boundary; the ELF must export one exact zero-file-byte RW+NX 4KiB raw-read window.
pub fn build_identity_root_elf_artifact(
    elf: &[u8],
    policy: IdentityRootElfBuildPolicy,
) -> Result<RootElfArtifact, RootElfBuildError> {
    if policy.stack_bytes < ROOT_PAGE_BYTES
        || policy.stack_bytes % ROOT_PAGE_BYTES != 0
        || policy.package_revision_digest == [0; 32]
        || policy.entry_contract != shared::system_boot::IDENTITY_ENTRY_CONTRACT_ID
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    build_root_elf_artifact_with_absent_startup(
        elf,
        RootElfBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            package_revision_digest: policy.package_revision_digest,
            entry_contract: shared::system_boot::IDENTITY_ENTRY_CONTRACT_ID,
            driver_dma_page_count: None,
            raw_store_bulk_buffer_page_count: None,
            raw_store_staging_page_count: 0,
        },
        RootElfMode::Identity,
    )
}

/// Convert the Package root ELF. StartupData is an independent machine projection, not ELF
/// content; the caller supplies already-encoded Package provisioning bytes.
pub fn build_package_root_elf_artifact(
    elf: &[u8],
    policy: PackageRootElfBuildPolicy,
    startup_data: &[u8],
) -> Result<RootElfArtifact, RootElfBuildError> {
    if policy.stack_bytes < ROOT_PAGE_BYTES
        || policy.stack_bytes % ROOT_PAGE_BYTES != 0
        || policy.package_revision_digest == [0; 32]
        || policy.entry_contract != shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    build_root_elf_artifact_from_startup(
        elf,
        RootElfBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            package_revision_digest: policy.package_revision_digest,
            entry_contract: shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID,
            driver_dma_page_count: None,
            raw_store_bulk_buffer_page_count: None,
            raw_store_staging_page_count: 0,
        },
        RootElfMode::Package,
        startup_data,
    )
}

/// Convert the Credential root ELF. Its two secret windows and classified stack are part of the
/// formal producer boundary; the Identity response window remains Ordinary.
pub fn build_credential_root_elf_artifact(
    elf: &[u8],
    policy: CredentialRootElfBuildPolicy,
) -> Result<RootElfArtifact, RootElfBuildError> {
    if policy.stack_bytes < ROOT_PAGE_BYTES
        || policy.stack_bytes % ROOT_PAGE_BYTES != 0
        || policy.package_revision_digest == [0; 32]
        || policy.entry_contract != shared::system_boot::CREDENTIAL_ENTRY_CONTRACT_ID
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    build_root_elf_artifact_with_absent_startup(
        elf,
        RootElfBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            package_revision_digest: policy.package_revision_digest,
            entry_contract: shared::system_boot::CREDENTIAL_ENTRY_CONTRACT_ID,
            driver_dma_page_count: None,
            raw_store_bulk_buffer_page_count: None,
            raw_store_staging_page_count: 0,
        },
        RootElfMode::Credential,
    )
}

/// Convert the assembler root ELF. StartupData is an independent machine projection, not ELF
/// content; the caller supplies already-encoded assembler provisioning bytes.
pub fn build_assembler_root_elf_artifact(
    elf: &[u8],
    policy: AssemblerRootElfBuildPolicy,
    startup_data: &[u8],
    profile: Option<shared::boot_policy::M1AssemblerRootBuildProfile>,
) -> Result<RootElfArtifact, RootElfBuildError> {
    check_m1_assembler_elf_build_profile(elf, profile)?;
    if policy.stack_bytes < ROOT_PAGE_BYTES
        || policy.stack_bytes % ROOT_PAGE_BYTES != 0
        || policy.package_revision_digest == [0; 32]
        || policy.entry_contract != shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    build_root_elf_artifact_from_startup(
        elf,
        RootElfBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            package_revision_digest: policy.package_revision_digest,
            entry_contract: shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
            driver_dma_page_count: None,
            raw_store_bulk_buffer_page_count: None,
            raw_store_staging_page_count: 0,
        },
        RootElfMode::Assembler { profile },
        startup_data,
    )
}

/// The MM arena is one ordinary RootImage mapping, charged exactly once.
pub fn build_mm_root_elf_artifact(
    elf: &[u8],
    policy: RootElfBuildPolicy,
    startup_data: &[u8],
) -> Result<RootElfArtifact, RootElfBuildError> {
    if policy.entry_contract != shared::system_boot::MM_ENTRY_CONTRACT_ID
        || policy.driver_dma_page_count.is_some()
        || policy.raw_store_bulk_buffer_page_count.is_some()
        || policy.raw_store_staging_page_count != 0
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    build_root_elf_artifact_from_startup(elf, policy, RootElfMode::Mm, startup_data)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RootElfMode {
    Default,
    Mm,
    BlockDriver,
    RawStore,
    Entropy,
    Audit {
        durable: bool,
    },
    Identity,
    Package,
    Credential,
    Assembler {
        profile: Option<shared::boot_policy::M1AssemblerRootBuildProfile>,
    },
}

fn build_root_elf_artifact_with_absent_startup(
    elf: &[u8],
    policy: RootElfBuildPolicy,
    mode: RootElfMode,
) -> Result<RootElfArtifact, RootElfBuildError> {
    let startup = encode_no_environment_startup_data(policy.entry_contract)?;
    build_root_elf_artifact_from_startup(elf, policy, mode, &startup)
}

fn build_root_elf_artifact_from_startup(
    elf: &[u8],
    policy: RootElfBuildPolicy,
    mode: RootElfMode,
    startup_data: &[u8],
) -> Result<RootElfArtifact, RootElfBuildError> {
    if policy.stack_bytes < ROOT_PAGE_BYTES
        || policy.stack_bytes % ROOT_PAGE_BYTES != 0
        || policy.stack_bytes > MAX_BOOT_BUNDLE_BYTES as u64
        || policy.package_revision_digest == [0; 32]
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    check_boot_root_startup(startup_data, policy.entry_contract, mode)?;
    let has_raw_store_bulk = policy.raw_store_bulk_buffer_page_count.is_some();
    if has_raw_store_bulk && !matches!(mode, RootElfMode::RawStore) {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    if (!matches!(mode, RootElfMode::RawStore) && policy.raw_store_staging_page_count != 0)
        || ![
            0,
            shared::system_boot::C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT,
            shared::boot_policy::M1RawStoreRootBuildProfile::STAGING_PAGE_COUNT,
        ]
        .contains(&policy.raw_store_staging_page_count)
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    if matches!(
        mode,
        RootElfMode::Entropy | RootElfMode::Audit { .. } | RootElfMode::Credential
    ) && (policy.driver_dma_page_count.is_some() || has_raw_store_bulk)
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    if matches!(mode, RootElfMode::Default)
        && policy.driver_dma_page_count.is_some()
        && has_raw_store_bulk
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    if matches!(mode, RootElfMode::BlockDriver)
        && (policy.driver_dma_page_count != Some(shared::system_boot::BLOCK_DRIVER_DMA_PAGE_COUNT)
            || has_raw_store_bulk)
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    if matches!(mode, RootElfMode::RawStore)
        && (policy.driver_dma_page_count.is_some()
            || policy.raw_store_bulk_buffer_page_count
                != Some(shared::system_boot::RAW_STORE_BLOCK_BUFFER_PAGE_COUNT))
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    let terminal_window =
        matches!(mode, RootElfMode::Assembler { profile: Some(profile) } if !profile.system());
    let required_symbols: &[&[u8]] = if matches!(mode, RootElfMode::Mm) {
        &[b"__scriptos_mm_heap_start"]
    } else if matches!(mode, RootElfMode::Entropy) {
        &[
            b"__scriptos_entropy_state_start",
            b"__scriptos_entropy_source_scratch_start",
            b"__scriptos_entropy_control_start",
        ]
    } else if matches!(mode, RootElfMode::Audit { durable: true }) {
        &[AUDIT_SPOOL_START_SYMBOL, AUDIT_RAW_START_SYMBOL]
    } else if matches!(mode, RootElfMode::Audit { .. }) {
        &[AUDIT_SPOOL_START_SYMBOL]
    } else if matches!(mode, RootElfMode::Identity) {
        &[IDENTITY_RAW_READ_BUFFER_START_SYMBOL]
    } else if matches!(mode, RootElfMode::Package) {
        &[
            PACKAGE_RAW_READ_BUFFER_START_SYMBOL,
            PACKAGE_SOURCE_BUFFER_START_SYMBOL,
        ]
    } else if matches!(mode, RootElfMode::Credential) {
        &[
            CREDENTIAL_STATE_START_SYMBOL,
            CREDENTIAL_RAW_READ_START_SYMBOL,
            CREDENTIAL_IDENTITY_READ_START_SYMBOL,
        ]
    } else if terminal_window {
        &[
            ASSEMBLER_CATALOG_READ_START_SYMBOL,
            ASSEMBLER_RAW_READ_START_SYMBOL,
            b"__scriptos_assembler_ordinary_read_start",
            b"__scriptos_assembler_terminal_read_start",
        ]
    } else if matches!(mode, RootElfMode::Assembler { .. }) {
        &[
            ASSEMBLER_CATALOG_READ_START_SYMBOL,
            ASSEMBLER_RAW_READ_START_SYMBOL,
            b"__scriptos_assembler_ordinary_read_start",
        ]
    } else if policy.driver_dma_page_count.is_some() {
        &[DRIVER_DMA_START_SYMBOL]
    } else if policy.raw_store_bulk_buffer_page_count.is_some() {
        &[
            RAW_STORE_READ_BUFFER_START_SYMBOL,
            RAW_STORE_WRITE_BUFFER_START_SYMBOL,
            RAW_STORE_SCRATCH_START_SYMBOL,
            RAW_STORE_STAGING_START_SYMBOL,
            RAW_STORE_STAGING_END_SYMBOL,
        ]
    } else {
        &[]
    };
    let template = build_rv64_pic_page_template(
        elf,
        required_symbols,
        ElfRelocationPolicy::NoRelocations,
        PageTemplateBudget {
            final_mapping_limit: MAX_ROOT_IMAGE_MAPPINGS,
            additional_mapping_count: 2,
            additional_source_bytes: ROOT_PAGE_BYTES,
        },
    )
    .map_err(|error| match (mode, error) {
        (RootElfMode::RawStore, ElfPageTemplateError::MappingLimitExceeded) => {
            RootElfBuildError::InvalidRawStoreBulkWindows
        }
        (_, error) => error.into(),
    })?;
    if !template.has_non_executable_stack_declaration {
        return Err(RootElfBuildError::UnsupportedProgramHeader);
    }
    if has_raw_store_bulk && template.mappings.len() != 6 {
        return Err(RootElfBuildError::InvalidRawStoreBulkWindows);
    }
    if template.mappings.len().checked_add(2) > Some(MAX_ROOT_IMAGE_MAPPINGS) {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    let entropy_mapping_indices = if matches!(mode, RootElfMode::Entropy) {
        let mut found = [0u32; 3];
        for (symbol_index, declared_start) in template.required_absolute_symbols.iter().enumerate()
        {
            let declared_start = declared_start.ok_or(RootElfBuildError::InvalidEntropyWindow)?;
            let mut exact = None;
            for (index, mapping) in template.mappings.iter().enumerate() {
                let shape = mapping.relative_offset == declared_start
                    && mapping.source_offset == 0
                    && mapping.source_bytes == 0
                    && mapping.read
                    && mapping.write
                    && !mapping.execute
                    && mapping.memory_bytes == ROOT_PAGE_BYTES
                    && mapping.alignment >= ROOT_PAGE_BYTES;
                if shape && exact.replace(index).is_some() {
                    return Err(RootElfBuildError::InvalidEntropyWindow);
                }
            }
            let index = exact.ok_or(RootElfBuildError::InvalidEntropyWindow)?;
            if index == template.entry_mapping_index
                || found[..symbol_index].contains(&(index as u32))
            {
                return Err(RootElfBuildError::InvalidEntropyWindow);
            }
            found[symbol_index] = index as u32;
        }
        if template
            .mappings
            .iter()
            .enumerate()
            .any(|(index, mapping)| mapping.write && !found.contains(&(index as u32)))
        {
            return Err(RootElfBuildError::InvalidEntropyWindow);
        }
        Some(found)
    } else {
        None
    };
    let audit_raw_mapping_index = if matches!(mode, RootElfMode::Audit { durable: true }) {
        let start =
            template.required_absolute_symbols[1].ok_or(RootElfBuildError::InvalidAuditSpool)?;
        let index = zeroed_rw_mapping_at(
            &template.mappings,
            start,
            shared::system_boot::M1_AUDIT_RAW_WINDOW_BYTES as u64,
        )
        .ok_or(RootElfBuildError::InvalidAuditSpool)?;
        if index == template.entry_mapping_index {
            return Err(RootElfBuildError::InvalidAuditSpool);
        }
        Some(index as u32)
    } else {
        None
    };
    let audit_spool_mapping_index = if matches!(mode, RootElfMode::Audit { .. }) {
        let declared_start =
            template.required_absolute_symbols[0].ok_or(RootElfBuildError::InvalidAuditSpool)?;
        let mut exact = None;
        for (index, mapping) in template.mappings.iter().enumerate() {
            let shape = mapping.relative_offset == declared_start
                && mapping.source_offset == 0
                && mapping.source_bytes == 0
                && mapping.read
                && mapping.write
                && !mapping.execute
                && mapping.memory_bytes
                    == if matches!(mode, RootElfMode::Audit { durable: true }) {
                        shared::system_boot::M1_AUDIT_SPOOL_BYTES
                    } else {
                        shared::system_boot::AUDIT_SPOOL_BYTES
                    }
                && mapping.alignment >= ROOT_PAGE_BYTES;
            if shape && exact.replace(index).is_some() {
                return Err(RootElfBuildError::InvalidAuditSpool);
            }
        }
        let index = exact.ok_or(RootElfBuildError::InvalidAuditSpool)?;
        if index == template.entry_mapping_index
            || audit_raw_mapping_index == Some(index as u32)
            || template
                .mappings
                .iter()
                .enumerate()
                .any(|(found, mapping)| {
                    mapping.write && found != index && audit_raw_mapping_index != Some(found as u32)
                })
        {
            return Err(RootElfBuildError::InvalidAuditSpool);
        }
        Some(index as u32)
    } else {
        None
    };
    let identity_raw_mapping_index = if matches!(mode, RootElfMode::Identity) {
        let declared_start = template.required_absolute_symbols[0]
            .ok_or(RootElfBuildError::InvalidIdentityRawWindow)?;
        let index = zeroed_rw_mapping_at(&template.mappings, declared_start, ROOT_PAGE_BYTES)
            .ok_or(RootElfBuildError::InvalidIdentityRawWindow)?;
        if index == template.entry_mapping_index {
            return Err(RootElfBuildError::InvalidIdentityRawWindow);
        }
        Some(u32::try_from(index).map_err(|_| RootElfBuildError::SizeOverflow)?)
    } else {
        None
    };
    let package_mapping_indices = if matches!(mode, RootElfMode::Package) {
        let sizes = [
            shared::system_boot::PACKAGE_RAW_READ_WINDOW_BYTES as u64,
            shared::system_boot::PACKAGE_SOURCE_WINDOW_BYTES as u64,
        ];
        let mut found = [0u32; 2];
        for (symbol, size) in sizes.into_iter().enumerate() {
            let declared_start = template.required_absolute_symbols[symbol]
                .ok_or(RootElfBuildError::InvalidPackageWindows)?;
            let index = zeroed_rw_mapping_at(&template.mappings, declared_start, size)
                .ok_or(RootElfBuildError::InvalidPackageWindows)?;
            if index == template.entry_mapping_index || (symbol != 0 && found[0] == index as u32) {
                return Err(RootElfBuildError::InvalidPackageWindows);
            }
            found[symbol] = u32::try_from(index).map_err(|_| RootElfBuildError::SizeOverflow)?;
        }
        Some(found)
    } else {
        None
    };
    let credential_mapping_indices = if matches!(mode, RootElfMode::Credential) {
        let expected = [
            u64::from(shared::system_boot::CREDENTIAL_STATE_PAGE_COUNT)
                .checked_mul(ROOT_PAGE_BYTES)
                .ok_or(RootElfBuildError::InvalidCredentialWindows)?,
            ROOT_PAGE_BYTES,
            ROOT_PAGE_BYTES,
        ];
        let mut found = [0u32; 3];
        for (symbol_index, declared_start) in template.required_absolute_symbols.iter().enumerate()
        {
            let declared_start =
                declared_start.ok_or(RootElfBuildError::InvalidCredentialWindows)?;
            let index =
                zeroed_rw_mapping_at(&template.mappings, declared_start, expected[symbol_index])
                    .ok_or(RootElfBuildError::InvalidCredentialWindows)?;
            if found[..symbol_index].contains(&(index as u32))
                || index == template.entry_mapping_index
            {
                return Err(RootElfBuildError::InvalidCredentialWindows);
            }
            found[symbol_index] = index as u32;
        }
        if template
            .mappings
            .iter()
            .enumerate()
            .any(|(index, mapping)| mapping.write && !found.contains(&(index as u32)))
        {
            return Err(RootElfBuildError::InvalidCredentialWindows);
        }
        Some(found)
    } else {
        None
    };
    if matches!(mode, RootElfMode::Mm) {
        let start =
            template.required_absolute_symbols[0].ok_or(RootElfBuildError::InvalidMmHeap)?;
        let index = zeroed_rw_mapping_at(
            &template.mappings,
            start,
            shared::system_boot::MM_BOOT_WIRED_HEAP_BYTES as u64,
        )
        .ok_or(RootElfBuildError::InvalidMmHeap)?;
        if index == template.entry_mapping_index
            || start % (32 * 1024) != 0
            || template.mappings[index].alignment < 32 * 1024
        {
            return Err(RootElfBuildError::InvalidMmHeap);
        }
    }
    let assembler_mapping_indices = if matches!(mode, RootElfMode::Assembler { .. }) {
        let expected = [
            u64::from(shared::system_boot::ASSEMBLER_CATALOG_BULK_PAGE_COUNT) * ROOT_PAGE_BYTES,
            u64::from(shared::system_boot::ASSEMBLER_RAW_READ_PAGE_COUNT) * ROOT_PAGE_BYTES,
        ];
        let mut found = [0u32; 2];
        for (symbol_index, declared_start) in template
            .required_absolute_symbols
            .iter()
            .take(2)
            .enumerate()
        {
            let declared_start =
                declared_start.ok_or(RootElfBuildError::InvalidAssemblerWindows)?;
            let index =
                zeroed_rw_mapping_at(&template.mappings, declared_start, expected[symbol_index])
                    .ok_or(RootElfBuildError::InvalidAssemblerWindows)?;
            if found[..symbol_index].contains(&(index as u32))
                || index == template.entry_mapping_index
            {
                return Err(RootElfBuildError::InvalidAssemblerWindows);
            }
            found[symbol_index] = index as u32;
        }
        Some(found)
    } else {
        None
    };
    let assembler_ordinary_mapping_index = match mode {
        RootElfMode::Assembler { profile } if profile.is_some() => {
            let start = template.required_absolute_symbols[2]
                .ok_or(RootElfBuildError::InvalidAssemblerWindows)?;
            let index = zeroed_rw_mapping_at(
                &template.mappings,
                start,
                u64::from(shared::system_boot::ASSEMBLER_ORDINARY_PAGE_COUNT) * ROOT_PAGE_BYTES,
            )
            .ok_or(RootElfBuildError::InvalidAssemblerWindows)? as u32;
            if assembler_mapping_indices.unwrap().contains(&index)
                || index == template.entry_mapping_index as u32
            {
                return Err(RootElfBuildError::InvalidAssemblerWindows);
            }
            Some(index)
        }
        RootElfMode::Assembler { .. } => {
            if template.required_absolute_symbols[2].is_some() {
                return Err(RootElfBuildError::InvalidAssemblerWindows);
            }
            None
        }
        _ => None,
    };
    let assembler_terminal_mapping_index = if terminal_window {
        let start = template.required_absolute_symbols[3]
            .ok_or(RootElfBuildError::InvalidAssemblerWindows)?;
        let index = zeroed_rw_mapping_at(
            &template.mappings,
            start,
            u64::from(shared::system_boot::ASSEMBLER_TERMINAL_PAGE_COUNT) * ROOT_PAGE_BYTES,
        )
        .ok_or(RootElfBuildError::InvalidAssemblerWindows)? as u32;
        if assembler_mapping_indices.unwrap().contains(&index)
            || Some(index) == assembler_ordinary_mapping_index
            || index == template.entry_mapping_index as u32
        {
            return Err(RootElfBuildError::InvalidAssemblerWindows);
        }
        Some(index)
    } else {
        None
    };
    let driver_dma_mapping_index = match policy.driver_dma_page_count {
        None => None,
        Some(page_count) => {
            let expected_bytes = u64::from(page_count)
                .checked_mul(ROOT_PAGE_BYTES)
                .filter(|bytes| *bytes != 0)
                .ok_or(RootElfBuildError::InvalidPolicy)?;
            let declared_start = template.required_absolute_symbols[0]
                .ok_or(RootElfBuildError::InvalidDriverDmaWindow)?;
            let mut exact_mapping = None;
            for (index, mapping) in template.mappings.iter().enumerate() {
                let has_dma_shape = mapping.source_offset == 0
                    && mapping.source_bytes == 0
                    && mapping.read
                    && mapping.write
                    && !mapping.execute
                    && mapping.memory_bytes == expected_bytes
                    && mapping.alignment >= ROOT_PAGE_BYTES;
                if has_dma_shape {
                    if exact_mapping.replace(index).is_some() {
                        return Err(RootElfBuildError::InvalidDriverDmaWindow);
                    }
                }
            }
            let index = exact_mapping.ok_or(RootElfBuildError::InvalidDriverDmaWindow)?;
            if template.mappings[index].relative_offset != declared_start
                || index == template.entry_mapping_index
            {
                return Err(RootElfBuildError::InvalidDriverDmaWindow);
            }
            Some(u32::try_from(index).map_err(|_| RootElfBuildError::SizeOverflow)?)
        }
    };
    let raw_store_bulk_mapping_indices = match policy.raw_store_bulk_buffer_page_count {
        None => None,
        Some(page_count) => {
            let expected_bytes = u64::from(page_count)
                .checked_mul(ROOT_PAGE_BYTES)
                .filter(|bytes| *bytes != 0)
                .ok_or(RootElfBuildError::InvalidPolicy)?;
            let error = RootElfBuildError::InvalidRawStoreBulkWindows;
            let read_start = template.required_absolute_symbols[0].ok_or(error.clone())?;
            let write_start = template.required_absolute_symbols[1].ok_or(error.clone())?;
            let read_index = zeroed_rw_mapping_at(&template.mappings, read_start, expected_bytes)
                .ok_or(error.clone())?;
            let write_index = zeroed_rw_mapping_at(&template.mappings, write_start, expected_bytes)
                .ok_or(error)?;
            if read_index == write_index
                || read_index == template.entry_mapping_index
                || write_index == template.entry_mapping_index
                || template
                    .mappings
                    .iter()
                    .enumerate()
                    .any(|(index, mapping)| {
                        mapping.write
                            && mapping.source_bytes == 0
                            && index != read_index
                            && index != write_index
                            && index != template.entry_mapping_index
                            && template.required_absolute_symbols[2]
                                .is_none_or(|start| mapping.relative_offset != start)
                    })
                || template
                    .mappings
                    .iter()
                    .filter(|mapping| mapping.execute)
                    .count()
                    != 1
                || template
                    .mappings
                    .iter()
                    .filter(|mapping| mapping.read && !mapping.write && !mapping.execute)
                    .count()
                    != 1
                || template
                    .mappings
                    .iter()
                    .filter(|mapping| mapping.write)
                    .count()
                    != 4
            {
                return Err(RootElfBuildError::InvalidRawStoreBulkWindows);
            }
            let indices = [
                u32::try_from(read_index).map_err(|_| RootElfBuildError::SizeOverflow)?,
                u32::try_from(write_index).map_err(|_| RootElfBuildError::SizeOverflow)?,
            ];
            Some(indices)
        }
    };
    let raw_store_scratch_mapping_index = if matches!(mode, RootElfMode::RawStore) {
        let start = template.required_absolute_symbols[2]
            .ok_or(RootElfBuildError::InvalidRawStoreBulkWindows)?;
        let mut found = None;
        for (index, mapping) in template.mappings.iter().enumerate() {
            if mapping.relative_offset == start
                && mapping.source_offset == 0
                && mapping.source_bytes == 0
                && mapping.read
                && mapping.write
                && !mapping.execute
                && mapping.memory_bytes >= ROOT_PAGE_BYTES
                && mapping.memory_bytes % ROOT_PAGE_BYTES == 0
                && mapping.alignment >= ROOT_PAGE_BYTES
            {
                if found.replace(index).is_some() {
                    return Err(RootElfBuildError::InvalidRawStoreBulkWindows);
                }
            }
        }
        let index = found.ok_or(RootElfBuildError::InvalidRawStoreBulkWindows)?;
        let staging_start = template.required_absolute_symbols[3]
            .ok_or(RootElfBuildError::InvalidRawStoreBulkWindows)?;
        let staging_end = template.required_absolute_symbols[4]
            .ok_or(RootElfBuildError::InvalidRawStoreBulkWindows)?;
        let scratch = &template.mappings[index];
        let expected_staging_bytes =
            u64::from(policy.raw_store_staging_page_count) * ROOT_PAGE_BYTES;
        // Metadata and payload share one Secret mapping. The payload is an exact aligned tail,
        // never an ordinary-data extension, bulk alias, or separately uncharged mapping.
        if staging_start % ROOT_PAGE_BYTES != 0
            || staging_end.checked_sub(staging_start) != Some(expected_staging_bytes)
            || scratch.relative_offset.checked_add(scratch.memory_bytes) != Some(staging_end)
            || staging_start
                .checked_sub(scratch.relative_offset)
                .is_none_or(|bytes| bytes < ROOT_PAGE_BYTES)
        {
            return Err(RootElfBuildError::InvalidRawStoreBulkWindows);
        }
        if index == template.entry_mapping_index
            || raw_store_bulk_mapping_indices
                .is_some_and(|indices| indices.contains(&(index as u32)))
        {
            return Err(RootElfBuildError::InvalidRawStoreBulkWindows);
        }
        Some(index as u32)
    } else {
        None
    };

    let mut mappings: Vec<_> = template
        .mappings
        .iter()
        .enumerate()
        .map(|(index, mapping)| RootImageMappingSpec {
            kind: if matches!(mode, RootElfMode::Entropy) {
                if mapping.source_bytes == 0 {
                    RootImageMappingKind::ZeroedPrivate
                } else {
                    RootImageMappingKind::SealedImage
                }
            } else if mapping.source_bytes == 0 {
                RootImageMappingKind::ZeroedPrivate
            } else if mapping.write {
                RootImageMappingKind::PrivateImage
            } else {
                RootImageMappingKind::SealedImage
            },
            security_class: if entropy_mapping_indices
                .is_some_and(|indices| indices[0] == index as u32 || indices[1] == index as u32)
                || credential_mapping_indices
                    .is_some_and(|indices| indices[0] == index as u32 || indices[1] == index as u32)
                || (matches!(mode, RootElfMode::BlockDriver)
                    && driver_dma_mapping_index == Some(index as u32))
                || (matches!(mode, RootElfMode::RawStore)
                    && (raw_store_scratch_mapping_index == Some(index as u32)
                        || raw_store_bulk_mapping_indices
                            .is_some_and(|indices| indices.contains(&(index as u32)))))
            {
                MemorySecurityClass::SystemSecret
            } else {
                MemorySecurityClass::Ordinary
            },
            read: mapping.read,
            write: mapping.write,
            execute: mapping.execute,
            placement_group: 0,
            relative_offset: mapping.relative_offset,
            memory_bytes: mapping.memory_bytes,
            alignment: mapping.alignment,
            source_offset: mapping.source_offset,
            source_bytes: mapping.source_bytes,
            guard_low_bytes: 0,
            guard_high_bytes: 0,
        })
        .collect();
    let entropy_mapping_indices =
        entropy_mapping_indices.map(|indices| [indices[0], indices[1], indices[2]]);
    let startup_mapping_index = mappings.len();
    let startup_source_offset =
        u64::try_from(template.image.len()).map_err(|_| RootElfBuildError::SizeOverflow)?;
    mappings.push(RootImageMappingSpec {
        kind: RootImageMappingKind::SealedImage,
        security_class: MemorySecurityClass::Ordinary,
        read: true,
        write: false,
        execute: false,
        placement_group: 1,
        relative_offset: 0,
        memory_bytes: ROOT_PAGE_BYTES,
        alignment: ROOT_PAGE_BYTES,
        source_offset: startup_source_offset,
        source_bytes: ROOT_PAGE_BYTES,
        guard_low_bytes: 0,
        guard_high_bytes: 0,
    });
    let stack_mapping_index = mappings.len();
    mappings.push(RootImageMappingSpec {
        kind: RootImageMappingKind::Stack,
        security_class: if matches!(
            mode,
            RootElfMode::BlockDriver
                | RootElfMode::RawStore
                | RootElfMode::Entropy
                | RootElfMode::Credential
        ) {
            MemorySecurityClass::SystemSecret
        } else {
            MemorySecurityClass::Ordinary
        },
        read: true,
        write: true,
        execute: false,
        placement_group: 2,
        relative_offset: ROOT_PAGE_BYTES,
        memory_bytes: policy.stack_bytes,
        alignment: ROOT_PAGE_BYTES,
        source_offset: 0,
        source_bytes: 0,
        guard_low_bytes: ROOT_PAGE_BYTES,
        guard_high_bytes: ROOT_PAGE_BYTES,
    });

    let initial_sp_top_offset = policy
        .stack_bytes
        .checked_sub(16)
        .ok_or(RootElfBuildError::InvalidPolicy)?;
    let plan = encode_root_image_plan(&RootImagePlanSpec {
        kernel_abi_revision: KERNEL_ABI_REVISION,
        trap_abi_class: TrapAbiClass::ScriptOsNative,
        startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
        loader_policy_revision: ROOT_LOADER_POLICY_REVISION,
        root_image_bytes_object: policy.root_image_bytes_object,
        entry_mapping_index: template.entry_mapping_index as u32,
        stack_mapping_index: stack_mapping_index as u32,
        tls_mapping_index: NO_MAPPING_INDEX,
        entry_offset: template.entry_offset,
        initial_sp_top_offset,
        tls_offset: 0,
        startup_mapping_index: startup_mapping_index as u32,
        env_mapping_index: NO_MAPPING_INDEX,
        startup_data_offset: 0,
        startup_data_bytes: u32::try_from(startup_data.len())
            .map_err(|_| RootElfBuildError::SizeOverflow)?,
        package_revision_digest: policy.package_revision_digest,
        mappings,
    })?;
    let mut image = template.image;
    let page_start = image.len();
    image.resize(
        page_start
            .checked_add(ROOT_PAGE_BYTES as usize)
            .ok_or(RootElfBuildError::SizeOverflow)?,
        0,
    );
    image[page_start..page_start + startup_data.len()].copy_from_slice(&startup_data);

    Ok(RootElfArtifact {
        plan,
        image,
        driver_dma_mapping_index,
        raw_store_bulk_mapping_indices,
        entropy_mapping_indices,
        audit_spool_mapping_index,
        audit_raw_mapping_index,
        identity_raw_mapping_index,
        package_mapping_indices,
        credential_mapping_indices,
        assembler_mapping_indices,
        assembler_ordinary_mapping_index,
        assembler_terminal_mapping_index,
    })
}

fn check_boot_root_startup(
    startup_data: &[u8],
    entry_contract: EntryContractId,
    mode: RootElfMode,
) -> Result<(), RootElfBuildError> {
    if startup_data.len() < STARTUP_DATA_HEADER_BYTES
        || startup_data.len() > ROOT_PAGE_BYTES as usize
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    let view =
        StartupDataView::parse(startup_data).map_err(|_| RootElfBuildError::InvalidPolicy)?;
    let m1_pm_argument = matches!(mode, RootElfMode::Default)
        && entry_contract == shared::system_boot::PM_ENTRY_CONTRACT_ID
        && view.header().argv_count == 1
        && view
            .argument(0)
            .ok()
            .and_then(shared::system_boot::m1_pm_root_count)
            .is_some();
    let m1_assembler_arguments = match mode {
        RootElfMode::Assembler {
            profile: Some(profile),
        } if profile.source_selection().is_some() => view
            .assembler_boot_provisioning()
            .ok()
            .is_some_and(|provisioned| {
                provisioned.source_selection() == profile.source_selection()
            }),
        _ => false,
    };
    if view.header().entry_contract != entry_contract
        || (view.header().argv_count != 0 && !m1_pm_argument && !m1_assembler_arguments)
        || view.header().environment != StartupEnvironment::NoEnvironment
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    match mode {
        RootElfMode::Mm => {
            view.mm_boot_provisioning()
                .map_err(|_| RootElfBuildError::InvalidPolicy)?;
        }
        RootElfMode::Package => {
            view.package_boot_provisioning()
                .map_err(|_| RootElfBuildError::InvalidPolicy)?;
        }
        RootElfMode::Assembler { profile } => {
            let provisioned = view
                .assembler_boot_provisioning()
                .map_err(|_| RootElfBuildError::InvalidPolicy)?;
            if provisioned.source_selection()
                != profile.and_then(|profile| profile.source_selection())
            {
                return Err(RootElfBuildError::InvalidPolicy);
            }
        }
        RootElfMode::RawStore => {
            if let Ok(configuration) = view.service_provisioning() {
                if shared::raw_store_caller_bindings::CallerBindings::parse(configuration).is_none()
                {
                    return Err(RootElfBuildError::InvalidPolicy);
                }
            } else {
                view.require_absent_provisioning()
                    .map_err(|_| RootElfBuildError::InvalidPolicy)?;
            }
        }
        RootElfMode::Entropy => {
            if let Ok(configuration) = view.service_provisioning() {
                if shared::caller_source::CallerSource::decode(configuration).is_none() {
                    return Err(RootElfBuildError::InvalidPolicy);
                }
            } else {
                view.require_absent_provisioning()
                    .map_err(|_| RootElfBuildError::InvalidPolicy)?;
            }
        }
        _ => {
            if entry_contract == shared::system_boot::MM_ENTRY_CONTRACT_ID {
                return Err(RootElfBuildError::InvalidPolicy);
            }
            view.require_absent_provisioning()
                .map_err(|_| RootElfBuildError::InvalidPolicy)?;
        }
    }
    Ok(())
}

fn zeroed_rw_mapping_at(
    mappings: &[crate::elf_page_template::ElfLoadMapping],
    declared_start: u64,
    expected_bytes: u64,
) -> Option<usize> {
    mappings.iter().position(|mapping| {
        mapping.relative_offset == declared_start
            && mapping.source_offset == 0
            && mapping.source_bytes == 0
            && mapping.read
            && mapping.write
            && !mapping.execute
            && mapping.memory_bytes == expected_bytes
            && mapping.alignment >= ROOT_PAGE_BYTES
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::elf_page_template::{PF_R, PF_W, PF_X};
    use shared::boot_root::RootImagePlanView;

    const PT_LOAD: u32 = 1;
    const PT_GNU_STACK: u32 = 0x6474_e551;

    const ELF_HEADER_BYTES: usize = 64;
    const PROGRAM_HEADER_BYTES: usize = 56;

    fn test_catalog_binding() -> shared::bootstrap_catalog::CatalogBinding {
        shared::bootstrap_catalog::CatalogBinding::new([1; 32], [2; 32], 146, [3; 32]).unwrap()
    }

    fn package_trust_preimage() -> Vec<u8> {
        let mut bytes = vec![0u8; 16 + 64];
        bytes[..8].copy_from_slice(&7u64.to_le_bytes());
        bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
        bytes[16..48].fill(0x11);
        bytes[48..80].fill(0x22);
        bytes
    }

    fn package_startup_data() -> Vec<u8> {
        crate::boot_root::encode_package_boot_provisioning_startup_data(
            shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID,
            test_catalog_binding(),
            &package_trust_preimage(),
        )
        .unwrap()
    }

    fn assembler_startup_data() -> Vec<u8> {
        crate::boot_root::encode_assembler_boot_provisioning_startup_data(
            shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
            test_catalog_binding(),
            &package_trust_preimage(),
        )
        .unwrap()
    }

    fn build_package(
        elf: &[u8],
        policy: PackageRootElfBuildPolicy,
    ) -> Result<RootElfArtifact, RootElfBuildError> {
        build_package_root_elf_artifact(elf, policy, &package_startup_data())
    }

    fn build_assembler(
        elf: &[u8],
        policy: AssemblerRootElfBuildPolicy,
    ) -> Result<RootElfArtifact, RootElfBuildError> {
        build_assembler_root_elf_artifact(elf, policy, &assembler_startup_data(), None)
    }

    pub(crate) fn fixture_elf() -> Vec<u8> {
        let mut elf = vec![0u8; 0x3000];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2;
        elf[5] = 1;
        elf[6] = 1;
        put_u16(&mut elf, 16, 3);
        put_u16(&mut elf, 18, 243);
        put_u32(&mut elf, 20, 1);
        put_u64(&mut elf, 24, 0);
        put_u64(&mut elf, 32, ELF_HEADER_BYTES as u64);
        put_u32(&mut elf, 48, 1);
        put_u16(&mut elf, 52, ELF_HEADER_BYTES as u16);
        put_u16(&mut elf, 54, PROGRAM_HEADER_BYTES as u16);
        put_u16(&mut elf, 56, 4);
        program_header(&mut elf, 0, PT_LOAD, PF_R | PF_X, 0x1000, 0, 4096, 4096);
        program_header(&mut elf, 1, PT_LOAD, PF_R, 0x2000, 0x1000, 4096, 4096);
        program_header(&mut elf, 2, PT_LOAD, PF_R | PF_W, 0x3000, 0x2000, 0, 4096);
        program_header(&mut elf, 3, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0);
        elf[0x1000..0x2000].fill(0x13);
        elf[0x2000..0x3000].fill(0x24);
        elf
    }

    fn policy() -> RootElfBuildPolicy {
        RootElfBuildPolicy {
            root_image_bytes_object: 3,
            stack_bytes: 64 * 1024,
            package_revision_digest: [0xA5; 32],
            entry_contract: EntryContractId::new([0xC3; 16]).unwrap(),
            driver_dma_page_count: None,
            raw_store_bulk_buffer_page_count: None,
            raw_store_staging_page_count: 0,
        }
    }

    #[test]
    fn rv64_pie_becomes_canonical_wired_root_pair() {
        let artifact = build_root_elf_artifact(&fixture_elf(), policy()).unwrap();
        assert_eq!(artifact.image.len(), 3 * ROOT_PAGE_BYTES as usize);
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        assert_eq!(plan.header().kernel_abi_revision, KERNEL_ABI_REVISION);
        assert_eq!(
            plan.header().startup_abi_revision,
            ROOT_STARTUP_ABI_REVISION
        );
        assert_eq!(
            plan.header().loader_policy_revision,
            ROOT_LOADER_POLICY_REVISION
        );
        assert_eq!(plan.header().mapping_count, 5);
        assert_eq!(
            plan.mapping(0).unwrap().kind,
            RootImageMappingKind::SealedImage
        );
        assert_eq!(
            plan.mapping(2).unwrap().kind,
            RootImageMappingKind::ZeroedPrivate
        );
        assert_eq!(
            plan.mapping(3).unwrap().kind,
            RootImageMappingKind::SealedImage
        );
        assert!(!plan.mapping(3).unwrap().permissions.execute());
        assert_eq!(plan.mapping(4).unwrap().kind, RootImageMappingKind::Stack);
        assert_eq!(
            plan.validate_image_bytes(policy().root_image_bytes_object, &artifact.image)
                .unwrap()
                .header()
                .entry_contract,
            EntryContractId::new([0xC3; 16]).unwrap()
        );
        assert_eq!(plan.expected_image_bytes(), artifact.image.len() as u64);
    }

    #[test]
    fn dynamic_tls_unknown_headers_and_zero_package_fail_closed() {
        for header_type in [2, 3, 7, 0x6474_e550, 0x6000_0000] {
            let mut elf = fixture_elf();
            put_u32(
                &mut elf,
                ELF_HEADER_BYTES + 3 * PROGRAM_HEADER_BYTES,
                header_type,
            );
            assert_eq!(
                build_root_elf_artifact(&elf, policy()).unwrap_err(),
                RootElfBuildError::UnsupportedProgramHeader
            );
        }

        let mut executable_stack = fixture_elf();
        put_u32(
            &mut executable_stack,
            ELF_HEADER_BYTES + 3 * PROGRAM_HEADER_BYTES + 4,
            PF_R | PF_W | PF_X,
        );
        assert_eq!(
            build_root_elf_artifact(&executable_stack, policy()).unwrap_err(),
            RootElfBuildError::UnsupportedProgramHeader
        );

        let mut missing_stack_declaration = fixture_elf();
        put_u16(&mut missing_stack_declaration, 56, 3);
        assert_eq!(
            build_root_elf_artifact(&missing_stack_declaration, policy()).unwrap_err(),
            RootElfBuildError::UnsupportedProgramHeader
        );

        let mut invalid = policy();
        invalid.package_revision_digest = [0; 32];
        assert_eq!(
            build_root_elf_artifact(&fixture_elf(), invalid).unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
    }

    #[test]
    fn driver_dma_mapping_requires_the_unique_declared_zeroed_load() {
        let mut driver_policy = policy();
        driver_policy.driver_dma_page_count = Some(2);
        let elf = driver_fixture_elf();
        let artifact = build_root_elf_artifact(&elf, driver_policy).unwrap();
        assert_eq!(artifact.driver_dma_mapping_index, Some(3));
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        let dma = plan.mapping(3).unwrap();
        assert_eq!(dma.kind, RootImageMappingKind::ZeroedPrivate);
        assert!(dma.permissions.read());
        assert!(dma.permissions.write());
        assert!(!dma.permissions.execute());
        assert_eq!(dma.memory_bytes, 2 * ROOT_PAGE_BYTES);

        let mut wrong_size = driver_policy;
        wrong_size.driver_dma_page_count = Some(1);
        assert_eq!(
            build_root_elf_artifact(&elf, wrong_size).unwrap_err(),
            RootElfBuildError::InvalidDriverDmaWindow
        );
        assert_eq!(
            build_root_elf_artifact(&fixture_elf(), driver_policy).unwrap_err(),
            RootElfBuildError::InvalidDriverDmaWindow
        );
    }

    #[test]
    fn block_driver_classifies_only_dma_and_stack_as_system_secret() {
        let policy = RootElfBuildPolicy {
            root_image_bytes_object: 3,
            stack_bytes: 64 * 1024,
            package_revision_digest: [0xB3; 32],
            entry_contract: shared::system_boot::BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            driver_dma_page_count: Some(shared::system_boot::BLOCK_DRIVER_DMA_PAGE_COUNT),
            raw_store_bulk_buffer_page_count: None,
            raw_store_staging_page_count: 0,
        };
        for invalid in [
            RootElfBuildPolicy {
                driver_dma_page_count: None,
                ..policy
            },
            RootElfBuildPolicy {
                driver_dma_page_count: Some(1),
                ..policy
            },
            RootElfBuildPolicy {
                raw_store_bulk_buffer_page_count: Some(1),
                ..policy
            },
        ] {
            assert_eq!(
                build_root_elf_artifact(&driver_fixture_elf(), invalid).unwrap_err(),
                RootElfBuildError::InvalidPolicy
            );
        }
        let artifact = build_root_elf_artifact(&driver_fixture_elf(), policy).unwrap();
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        let dma_index = artifact.driver_dma_mapping_index.unwrap();
        for index in 0..plan.header().mapping_count {
            let expected = if index == dma_index || index == plan.header().stack_mapping_index {
                MemorySecurityClass::SystemSecret
            } else {
                MemorySecurityClass::Ordinary
            };
            assert_eq!(
                plan.mapping(index as usize).unwrap().security_class,
                expected
            );
        }
    }

    #[test]
    fn raw_store_bulk_mappings_require_two_distinct_declared_zeroed_loads() {
        let mut raw_store_policy = policy();
        raw_store_policy.entry_contract = shared::system_boot::RAW_STORE_ENTRY_CONTRACT_ID;
        raw_store_policy.raw_store_bulk_buffer_page_count = Some(1);
        let elf = raw_store_fixture_elf();
        let artifact = build_root_elf_artifact(&elf, raw_store_policy).unwrap();
        assert_eq!(artifact.raw_store_bulk_mapping_indices, Some([3, 4]));
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        for index in [3, 4] {
            let mapping = plan.mapping(index).unwrap();
            assert_eq!(mapping.kind, RootImageMappingKind::ZeroedPrivate);
            assert!(mapping.permissions.read());
            assert!(mapping.permissions.write());
            assert!(!mapping.permissions.execute());
            assert_eq!(mapping.memory_bytes, ROOT_PAGE_BYTES);
            assert_eq!(mapping.security_class, MemorySecurityClass::SystemSecret);
        }
        assert_eq!(plan.header().mapping_count, 8);
        assert_eq!(
            plan.mapping(5).unwrap().security_class,
            MemorySecurityClass::SystemSecret
        );
        assert_eq!(
            plan.mapping(6).unwrap().security_class,
            MemorySecurityClass::Ordinary
        );
        assert_eq!(
            plan.mapping(7).unwrap().security_class,
            MemorySecurityClass::SystemSecret
        );

        let mut wrong_entry = raw_store_policy;
        wrong_entry.entry_contract = EntryContractId::new([0xC3; 16]).unwrap();
        assert_eq!(
            build_root_elf_artifact(&elf, wrong_entry).unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
        let mut scratch_source = elf.clone();
        put_u64(
            &mut scratch_source,
            ELF_HEADER_BYTES + 5 * PROGRAM_HEADER_BYTES + 32,
            1,
        );
        assert_eq!(
            build_root_elf_artifact(&scratch_source, raw_store_policy).unwrap_err(),
            RootElfBuildError::InvalidRawStoreBulkWindows
        );
        let mut scratch_alias = elf.clone();
        put_u64(&mut scratch_alias, 0x3150, 0x3000);
        assert_eq!(
            build_root_elf_artifact(&scratch_alias, raw_store_policy).unwrap_err(),
            RootElfBuildError::InvalidRawStoreBulkWindows
        );

        let mut wrong_size = raw_store_policy;
        wrong_size.raw_store_bulk_buffer_page_count = Some(2);
        assert_eq!(
            build_root_elf_artifact(&elf, wrong_size).unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
        assert_eq!(
            build_root_elf_artifact(&fixture_elf(), raw_store_policy).unwrap_err(),
            RootElfBuildError::InvalidRawStoreBulkWindows
        );
        let mut aliased_symbols = elf.clone();
        put_u64(&mut aliased_symbols, 0x3138, 0x3000);
        assert_eq!(
            build_root_elf_artifact(&aliased_symbols, raw_store_policy).unwrap_err(),
            RootElfBuildError::InvalidRawStoreBulkWindows
        );

        let mut conflicting = raw_store_policy;
        conflicting.driver_dma_page_count = Some(1);
        assert_eq!(
            build_root_elf_artifact(&elf, conflicting).unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
        // Scratch capacity comes from the signed plan, not a second bulk page budget.
        let mut expanded_scratch = elf.clone();
        put_u64(
            &mut expanded_scratch,
            ELF_HEADER_BYTES + 5 * PROGRAM_HEADER_BYTES + 40,
            256 * ROOT_PAGE_BYTES,
        );
        let scratch_end = 0x5000 + 256 * ROOT_PAGE_BYTES;
        put_u64(&mut expanded_scratch, 0x3168, scratch_end);
        put_u64(&mut expanded_scratch, 0x3180, scratch_end);
        let expanded = build_root_elf_artifact(&expanded_scratch, raw_store_policy).unwrap();
        assert_eq!(
            RootImagePlanView::parse(&expanded.plan)
                .unwrap()
                .mapping(5)
                .unwrap()
                .memory_bytes,
            256 * ROOT_PAGE_BYTES
        );

        let mut extra_staging = elf.clone();
        put_u16(&mut extra_staging, 56, 8);
        program_header(
            &mut extra_staging,
            6,
            PT_LOAD,
            PF_R | PF_W,
            0,
            0x6000,
            0,
            4096,
        );
        program_header(&mut extra_staging, 7, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0);
        assert_eq!(
            build_root_elf_artifact(&extra_staging, raw_store_policy).unwrap_err(),
            RootElfBuildError::InvalidRawStoreBulkWindows
        );

        let mut hidden_staging = elf.clone();
        program_header(
            &mut hidden_staging,
            2,
            PT_LOAD,
            PF_R | PF_W,
            0,
            0x2000,
            0,
            256 * 4096,
        );
        program_header(
            &mut hidden_staging,
            3,
            PT_LOAD,
            PF_R | PF_W,
            0,
            0x102000,
            0,
            4096,
        );
        program_header(
            &mut hidden_staging,
            4,
            PT_LOAD,
            PF_R | PF_W,
            0,
            0x103000,
            0,
            4096,
        );
        program_header(
            &mut hidden_staging,
            5,
            PT_LOAD,
            PF_R | PF_W,
            0,
            0x104000,
            0,
            4096,
        );
        put_u64(&mut hidden_staging, 0x3150, 0x104000);
        put_u64(&mut hidden_staging, 0x3120, 0x102000);
        put_u64(&mut hidden_staging, 0x3138, 0x103000);
        assert_eq!(
            build_root_elf_artifact(&hidden_staging, raw_store_policy).unwrap_err(),
            RootElfBuildError::InvalidRawStoreBulkWindows
        );
    }

    pub(crate) fn entropy_fixture_elf() -> Vec<u8> {
        let mut elf = vec![0u8; 0x3300];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2;
        elf[5] = 1;
        elf[6] = 1;
        put_u16(&mut elf, 16, 3);
        put_u16(&mut elf, 18, 243);
        put_u32(&mut elf, 20, 1);
        put_u64(&mut elf, 24, 0);
        put_u64(&mut elf, 32, ELF_HEADER_BYTES as u64);
        put_u64(&mut elf, 40, 0x3000);
        put_u32(&mut elf, 48, 1);
        put_u16(&mut elf, 52, ELF_HEADER_BYTES as u16);
        put_u16(&mut elf, 54, PROGRAM_HEADER_BYTES as u16);
        put_u16(&mut elf, 56, 6);
        put_u16(&mut elf, 58, 64);
        put_u16(&mut elf, 60, 4);
        put_u16(&mut elf, 62, 3);
        program_header(&mut elf, 0, PT_LOAD, PF_R | PF_X, 0x1000, 0, 4096, 4096);
        program_header(&mut elf, 1, PT_LOAD, PF_R, 0x2000, 0x1000, 4096, 4096);
        program_header(&mut elf, 2, PT_LOAD, PF_R | PF_W, 0, 0x2000, 0, 4096);
        program_header(&mut elf, 3, PT_LOAD, PF_R | PF_W, 0, 0x3000, 0, 4096);
        program_header(&mut elf, 4, PT_LOAD, PF_R | PF_W, 0, 0x4000, 0, 4096);
        program_header(&mut elf, 5, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0);
        elf[0x1000..0x2000].fill(0x13);
        elf[0x2000..0x3000].fill(0x24);

        let state = b"__scriptos_entropy_state_start";
        let source = b"__scriptos_entropy_source_scratch_start";
        let control = b"__scriptos_entropy_control_start";
        let mut names = vec![0u8];
        let state_offset = names.len() as u32;
        names.extend_from_slice(state);
        names.push(0);
        let source_offset = names.len() as u32;
        names.extend_from_slice(source);
        names.push(0);
        let control_offset = names.len() as u32;
        names.extend_from_slice(control);
        names.push(0);
        section_header(&mut elf, 1, 2, 0x3100, 96, 2, 1, 8, 24);
        section_header(&mut elf, 2, 3, 0x3160, names.len() as u64, 0, 0, 1, 0);
        let section_names = b"\0.symtab\0.strtab\0.shstrtab\0";
        section_header(
            &mut elf,
            3,
            3,
            0x3200,
            section_names.len() as u64,
            0,
            0,
            1,
            0,
        );
        for (offset, name, value) in [
            (0x3118, state_offset, 0x2000),
            (0x3130, source_offset, 0x3000),
            (0x3148, control_offset, 0x4000),
        ] {
            put_u32(&mut elf, offset, name);
            elf[offset + 4] = 0x11;
            put_u16(&mut elf, offset + 6, 0xfff1);
            put_u64(&mut elf, offset + 8, value);
        }
        elf[0x3160..0x3160 + names.len()].copy_from_slice(&names);
        elf[0x3200..0x3200 + section_names.len()].copy_from_slice(section_names);
        elf
    }

    pub(crate) fn credential_fixture_elf() -> Vec<u8> {
        let mut elf = entropy_fixture_elf();
        put_u64(
            &mut elf,
            ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES + 40,
            u64::from(shared::system_boot::CREDENTIAL_STATE_PAGE_COUNT) * ROOT_PAGE_BYTES,
        );
        put_u64(
            &mut elf,
            ELF_HEADER_BYTES + 3 * PROGRAM_HEADER_BYTES + 16,
            0x1a000,
        );
        put_u64(
            &mut elf,
            ELF_HEADER_BYTES + 4 * PROGRAM_HEADER_BYTES + 16,
            0x1b000,
        );
        let names = [
            b"__scriptos_credential_state_start".as_slice(),
            b"__scriptos_credential_raw_read_start".as_slice(),
            b"__scriptos_credential_identity_read_start".as_slice(),
        ];
        let mut strings = vec![0u8];
        let mut offsets = [0u32; 3];
        for (index, name) in names.iter().enumerate() {
            offsets[index] = strings.len() as u32;
            strings.extend_from_slice(name);
            strings.push(0);
        }
        elf[0x3160..0x3160 + 96].fill(0);
        elf[0x3160..0x3160 + strings.len()].copy_from_slice(&strings);
        put_u64(&mut elf, 0x30a0, strings.len() as u64);
        for (index, offset) in offsets.into_iter().enumerate() {
            put_u32(&mut elf, 0x3118 + index * 24, offset);
        }
        put_u64(&mut elf, 0x3118 + 1 * 24 + 8, 0x1a000);
        put_u64(&mut elf, 0x3118 + 2 * 24 + 8, 0x1b000);
        elf
    }

    pub(crate) fn entropy_policy() -> EntropyRootElfBuildPolicy {
        EntropyRootElfBuildPolicy {
            root_image_bytes_object: 3,
            stack_bytes: 64 * 1024,
            package_revision_digest: [0x5a; 32],
            entry_contract: EntryContractId::new([0xC3; 16]).unwrap(),
        }
    }

    #[test]
    fn entropy_elf_requires_exact_secret_and_control_windows() {
        let artifact =
            build_entropy_root_elf_artifact(&entropy_fixture_elf(), entropy_policy(), None)
                .unwrap();
        let indices = artifact.entropy_mapping_indices.unwrap();
        assert_eq!(indices, [2, 3, 4]);
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        assert_eq!(
            plan.mapping(2).unwrap().security_class,
            MemorySecurityClass::SystemSecret
        );
        assert_eq!(
            plan.mapping(3).unwrap().security_class,
            MemorySecurityClass::SystemSecret
        );
        assert_eq!(
            plan.mapping(4).unwrap().security_class,
            MemorySecurityClass::Ordinary
        );
        assert_eq!(
            plan.mapping(plan.header().stack_mapping_index as usize)
                .unwrap()
                .security_class,
            MemorySecurityClass::SystemSecret
        );
    }

    #[test]
    fn entropy_elf_rejects_missing_alias_bad_shape_and_extra_writable_loads() {
        let mut missing = entropy_fixture_elf();
        missing[0x3160 + 1] = b'X';
        assert_eq!(
            build_entropy_root_elf_artifact(&missing, entropy_policy(), None).unwrap_err(),
            RootElfBuildError::InvalidEntropyWindow
        );

        let mut alias = entropy_fixture_elf();
        put_u64(&mut alias, 0x3150, 0x2000);
        assert_eq!(
            build_entropy_root_elf_artifact(&alias, entropy_policy(), None).unwrap_err(),
            RootElfBuildError::InvalidEntropyWindow
        );

        let mut wrong_permissions = entropy_fixture_elf();
        put_u32(&mut wrong_permissions, 64 + 4 * 56 + 4, PF_R);
        assert_eq!(
            build_entropy_root_elf_artifact(&wrong_permissions, entropy_policy(), None)
                .unwrap_err(),
            RootElfBuildError::InvalidSegment
        );

        let mut wx = entropy_fixture_elf();
        put_u32(&mut wx, 64 + 4 * 56 + 4, PF_R | PF_W | PF_X);
        assert_eq!(
            build_entropy_root_elf_artifact(&wx, entropy_policy(), None).unwrap_err(),
            RootElfBuildError::InvalidSegment
        );

        let mut wrong_size = entropy_fixture_elf();
        put_u64(&mut wrong_size, 64 + 4 * 56 + 40, 8192);
        assert_eq!(
            build_entropy_root_elf_artifact(&wrong_size, entropy_policy(), None).unwrap_err(),
            RootElfBuildError::InvalidEntropyWindow
        );

        let mut nonzero = entropy_fixture_elf();
        put_u64(&mut nonzero, 64 + 4 * 56 + 8, 0x1000);
        put_u64(&mut nonzero, 64 + 4 * 56 + 32, 1);
        assert_eq!(
            build_entropy_root_elf_artifact(&nonzero, entropy_policy(), None).unwrap_err(),
            RootElfBuildError::InvalidEntropyWindow
        );

        let mut extra = entropy_fixture_elf();
        put_u32(&mut extra, 64 + 56 + 4, PF_R | PF_W);
        assert_eq!(
            build_entropy_root_elf_artifact(&extra, entropy_policy(), None).unwrap_err(),
            RootElfBuildError::InvalidEntropyWindow
        );
    }

    pub(crate) fn driver_fixture_elf() -> Vec<u8> {
        let mut elf = vec![0u8; 0x3200];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2;
        elf[5] = 1;
        elf[6] = 1;
        put_u16(&mut elf, 16, 3);
        put_u16(&mut elf, 18, 243);
        put_u32(&mut elf, 20, 1);
        put_u64(&mut elf, 24, 0);
        put_u64(&mut elf, 32, ELF_HEADER_BYTES as u64);
        put_u64(&mut elf, 40, 0x3000);
        put_u32(&mut elf, 48, 1);
        put_u16(&mut elf, 52, ELF_HEADER_BYTES as u16);
        put_u16(&mut elf, 54, PROGRAM_HEADER_BYTES as u16);
        put_u16(&mut elf, 56, 5);
        put_u16(&mut elf, 58, 64);
        put_u16(&mut elf, 60, 4);
        put_u16(&mut elf, 62, 3);
        program_header(&mut elf, 0, PT_LOAD, PF_R | PF_X, 0x1000, 0, 4096, 4096);
        program_header(&mut elf, 1, PT_LOAD, PF_R, 0x2000, 0x1000, 4096, 4096);
        program_header(&mut elf, 2, PT_LOAD, PF_R | PF_W, 0x3000, 0x2000, 0, 4096);
        program_header(&mut elf, 3, PT_LOAD, PF_R | PF_W, 0, 0x3000, 0, 8192);
        program_header(&mut elf, 4, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0);
        elf[0x1000..0x2000].fill(0x13);
        elf[0x2000..0x3000].fill(0x24);

        section_header(&mut elf, 1, 2, 0x3100, 48, 2, 1, 8, 24);
        let symbol_name = b"\0__scriptos_driver_dma_start\0";
        section_header(&mut elf, 2, 3, 0x3130, symbol_name.len() as u64, 0, 0, 1, 0);
        let section_names = b"\0.symtab\0.strtab\0.shstrtab\0";
        section_header(
            &mut elf,
            3,
            3,
            0x3160,
            section_names.len() as u64,
            0,
            0,
            1,
            0,
        );
        put_u32(&mut elf, 0x3040, 1);
        put_u32(&mut elf, 0x3080, 9);
        put_u32(&mut elf, 0x30c0, 17);
        put_u32(&mut elf, 0x3118, 1);
        elf[0x311c] = 0x11;
        put_u16(&mut elf, 0x311e, 0xfff1);
        put_u64(&mut elf, 0x3120, 0x3000);
        elf[0x3130..0x3130 + symbol_name.len()].copy_from_slice(symbol_name);
        elf[0x3160..0x3160 + section_names.len()].copy_from_slice(section_names);
        elf
    }

    pub(crate) fn audit_fixture_elf() -> Vec<u8> {
        let mut elf = driver_fixture_elf();
        // Remove the driver's ordinary writable page; Audit owns only its spool.
        elf.copy_within(
            ELF_HEADER_BYTES + 3 * PROGRAM_HEADER_BYTES
                ..ELF_HEADER_BYTES + 5 * PROGRAM_HEADER_BYTES,
            ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES,
        );
        put_u16(&mut elf, 56, 4);
        put_u64(
            &mut elf,
            ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES + 40,
            shared::system_boot::AUDIT_SPOOL_BYTES,
        );
        let old_name = b"\0__scriptos_driver_dma_start\0";
        let new_name = b"\0__scriptos_audit_spool_start\0";
        elf[0x3130..0x3130 + old_name.len()].fill(0);
        elf[0x3130..0x3130 + new_name.len()].copy_from_slice(new_name);
        put_u64(&mut elf, 0x3000 + 2 * 64 + 32, new_name.len() as u64);
        elf
    }

    #[test]
    fn audit_spool_requires_the_unique_named_exact_zeroed_mapping() {
        let policy = AuditRootElfBuildPolicy {
            root_image_bytes_object: 11,
            stack_bytes: 64 * 1024,
            package_revision_digest: [0xA6; 32],
            entry_contract: shared::system_boot::AUDIT_ENTRY_CONTRACT_ID,
        };
        let artifact = build_audit_root_elf_artifact(&audit_fixture_elf(), policy).unwrap();
        let mapping_index = artifact.audit_spool_mapping_index.unwrap();
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        let mapping = plan.mapping(mapping_index as usize).unwrap();
        assert_eq!(mapping.kind, RootImageMappingKind::ZeroedPrivate);
        assert_eq!(mapping.memory_bytes, shared::system_boot::AUDIT_SPOOL_BYTES);
        assert!(mapping.permissions.read());
        assert!(mapping.permissions.write());
        assert!(!mapping.permissions.execute());

        let mut wrong_size = audit_fixture_elf();
        put_u64(
            &mut wrong_size,
            ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES + 40,
            shared::system_boot::AUDIT_SPOOL_BYTES - ROOT_PAGE_BYTES,
        );
        assert_eq!(
            build_audit_root_elf_artifact(&wrong_size, policy).unwrap_err(),
            RootElfBuildError::InvalidAuditSpool
        );
    }

    #[test]
    fn credential_requires_exact_secret_and_identity_windows() {
        let policy = CredentialRootElfBuildPolicy {
            root_image_bytes_object: 11,
            stack_bytes: 64 * 1024,
            package_revision_digest: [0xC4; 32],
            entry_contract: shared::system_boot::CREDENTIAL_ENTRY_CONTRACT_ID,
        };
        let artifact =
            build_credential_root_elf_artifact(&credential_fixture_elf(), policy).unwrap();
        let indices = artifact.credential_mapping_indices.unwrap();
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        assert_eq!(
            plan.mapping(indices[0] as usize).unwrap().memory_bytes,
            u64::from(shared::system_boot::CREDENTIAL_STATE_PAGE_COUNT) * ROOT_PAGE_BYTES
        );
        assert_eq!(
            plan.mapping(indices[1] as usize).unwrap().memory_bytes,
            ROOT_PAGE_BYTES
        );
        assert_eq!(
            plan.mapping(indices[2] as usize).unwrap().memory_bytes,
            ROOT_PAGE_BYTES
        );
        assert_eq!(
            plan.mapping(indices[0] as usize).unwrap().security_class,
            MemorySecurityClass::SystemSecret
        );
        assert_eq!(
            plan.mapping(indices[1] as usize).unwrap().security_class,
            MemorySecurityClass::SystemSecret
        );
        assert_eq!(
            plan.mapping(indices[2] as usize).unwrap().security_class,
            MemorySecurityClass::Ordinary
        );
        assert_eq!(
            plan.mapping(plan.header().stack_mapping_index as usize)
                .unwrap()
                .security_class,
            MemorySecurityClass::SystemSecret
        );

        let wrong_entry = credential_fixture_elf();
        assert_eq!(
            build_credential_root_elf_artifact(
                &wrong_entry,
                CredentialRootElfBuildPolicy {
                    entry_contract: shared::system_boot::IDENTITY_ENTRY_CONTRACT_ID,
                    ..policy
                }
            )
            .unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
        let mut missing = credential_fixture_elf();
        put_u32(&mut missing, 0x3118, 0);
        assert_eq!(
            build_credential_root_elf_artifact(&missing, policy).unwrap_err(),
            RootElfBuildError::InvalidCredentialWindows
        );
        let mut alias = credential_fixture_elf();
        put_u32(&mut alias, 0x3148, 1);
        assert_eq!(
            build_credential_root_elf_artifact(&alias, policy).unwrap_err(),
            RootElfBuildError::InvalidCredentialWindows
        );
        let mut source = credential_fixture_elf();
        put_u64(
            &mut source,
            ELF_HEADER_BYTES + 3 * PROGRAM_HEADER_BYTES + 32,
            1,
        );
        assert_eq!(
            build_credential_root_elf_artifact(&source, policy).unwrap_err(),
            RootElfBuildError::InvalidCredentialWindows
        );
        let mut size = credential_fixture_elf();
        put_u64(
            &mut size,
            ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES + 40,
            4096,
        );
        assert_eq!(
            build_credential_root_elf_artifact(&size, policy).unwrap_err(),
            RootElfBuildError::InvalidCredentialWindows
        );
        let mut extra = credential_fixture_elf();
        program_header(&mut extra, 6, PT_LOAD, PF_R | PF_W, 0, 0x1c000, 0, 4096);
        put_u16(&mut extra, 56, 7);
        assert_eq!(
            build_credential_root_elf_artifact(&extra, policy).unwrap_err(),
            RootElfBuildError::InvalidCredentialWindows
        );
    }

    #[test]
    #[ignore = "requires SCRIPTOS_FORMAL_CREDENTIAL_ELF to name the built Native ELF"]
    fn credential_real_elf_has_the_formal_root_shape() {
        let path = std::env::var("SCRIPTOS_FORMAL_CREDENTIAL_ELF")
            .expect("SCRIPTOS_FORMAL_CREDENTIAL_ELF must name an absolute Credential ELF path");
        assert!(std::path::Path::new(&path).is_absolute());
        let elf = std::fs::read(path).expect("read formal Credential ELF");
        let policy = CredentialRootElfBuildPolicy {
            root_image_bytes_object: 39,
            stack_bytes: 512 * 1024,
            package_revision_digest: [0xC4; 32],
            entry_contract: shared::system_boot::CREDENTIAL_ENTRY_CONTRACT_ID,
        };
        let artifact = build_credential_root_elf_artifact(&elf, policy).unwrap();
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        plan.validate_image_bytes(policy.root_image_bytes_object, &artifact.image)
            .unwrap();
        let indices = artifact.credential_mapping_indices.unwrap();
        assert_eq!(
            plan.mapping(indices[0] as usize).unwrap().security_class,
            MemorySecurityClass::SystemSecret
        );
        assert_eq!(
            plan.mapping(indices[1] as usize).unwrap().security_class,
            MemorySecurityClass::SystemSecret
        );
        assert_eq!(
            plan.mapping(indices[2] as usize).unwrap().security_class,
            MemorySecurityClass::Ordinary
        );
        assert_eq!(
            plan.mapping(plan.header().stack_mapping_index as usize)
                .unwrap()
                .security_class,
            MemorySecurityClass::SystemSecret
        );
        assert_eq!(
            plan.mapping(plan.header().entry_mapping_index as usize)
                .unwrap()
                .kind,
            RootImageMappingKind::SealedImage
        );
    }

    pub(crate) fn identity_fixture_elf() -> Vec<u8> {
        let mut elf = audit_fixture_elf();
        put_u64(
            &mut elf,
            ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES + 40,
            ROOT_PAGE_BYTES,
        );
        let old_name = b"\0__scriptos_audit_spool_start\0";
        let new_name = b"\0__scriptos_identity_read_buffer_start\0";
        elf[0x3130..0x3130 + old_name.len()].fill(0);
        elf[0x3130..0x3130 + new_name.len()].copy_from_slice(new_name);
        put_u64(&mut elf, 0x30a0, new_name.len() as u64);
        elf
    }

    fn identity_policy() -> IdentityRootElfBuildPolicy {
        IdentityRootElfBuildPolicy {
            root_image_bytes_object: 13,
            stack_bytes: 64 * 1024,
            package_revision_digest: [0xA7; 32],
            entry_contract: shared::system_boot::IDENTITY_ENTRY_CONTRACT_ID,
        }
    }

    #[test]
    fn identity_requires_the_named_exact_raw_page() {
        let mut wrong_entry = identity_policy();
        wrong_entry.entry_contract = shared::system_boot::ENTROPY_ENTRY_CONTRACT_ID;
        assert_eq!(
            build_identity_root_elf_artifact(&identity_fixture_elf(), wrong_entry).unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
        let artifact =
            build_identity_root_elf_artifact(&identity_fixture_elf(), identity_policy()).unwrap();
        assert_eq!(artifact.identity_raw_mapping_index, Some(2));
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        let mapping = plan.mapping(2).unwrap();
        assert_eq!(mapping.kind, RootImageMappingKind::ZeroedPrivate);
        assert_eq!(mapping.security_class, MemorySecurityClass::Ordinary);
        assert_eq!(mapping.memory_bytes, ROOT_PAGE_BYTES);
        assert_eq!(
            plan.validate_image_bytes(identity_policy().root_image_bytes_object, &artifact.image)
                .unwrap()
                .header()
                .entry_contract,
            shared::system_boot::IDENTITY_ENTRY_CONTRACT_ID
        );
    }

    #[test]
    fn identity_rejects_nonzero_length_or_nonabsolute_raw_window() {
        let mut source = identity_fixture_elf();
        put_u64(
            &mut source,
            ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES + 8,
            0x2000,
        );
        put_u64(
            &mut source,
            ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES + 32,
            1,
        );
        assert_eq!(
            build_identity_root_elf_artifact(&source, identity_policy()).unwrap_err(),
            RootElfBuildError::InvalidIdentityRawWindow
        );

        let mut length = identity_fixture_elf();
        put_u64(
            &mut length,
            ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES + 40,
            2 * ROOT_PAGE_BYTES,
        );
        assert_eq!(
            build_identity_root_elf_artifact(&length, identity_policy()).unwrap_err(),
            RootElfBuildError::InvalidIdentityRawWindow
        );

        let mut symbol = identity_fixture_elf();
        put_u16(&mut symbol, 0x3118 + 6, 1);
        assert_eq!(
            build_identity_root_elf_artifact(&symbol, identity_policy()).unwrap_err(),
            RootElfBuildError::InvalidIdentityRawWindow
        );
    }

    pub(crate) fn package_fixture_elf() -> Vec<u8> {
        let mut elf = identity_fixture_elf();
        elf.resize(0x3400, 0);
        put_u16(&mut elf, 56, 5);
        program_header(
            &mut elf,
            2,
            PT_LOAD,
            PF_R | PF_W,
            0,
            0x3000,
            0,
            shared::system_boot::PACKAGE_RAW_READ_WINDOW_BYTES as u64,
        );
        program_header(
            &mut elf,
            3,
            PT_LOAD,
            PF_R | PF_W,
            0,
            0x14000,
            0,
            shared::system_boot::PACKAGE_SOURCE_WINDOW_BYTES as u64,
        );
        program_header(&mut elf, 4, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0);
        let names =
            b"\0__scriptos_package_read_buffer_start\0__scriptos_package_source_buffer_start\0";
        let source_name = 1 + b"__scriptos_package_read_buffer_start".len() + 1;
        section_header(&mut elf, 1, 2, 0x3100, 72, 2, 1, 8, 24);
        section_header(&mut elf, 2, 3, 0x3200, names.len() as u64, 0, 0, 1, 0);
        let section_names = b"\0.symtab\0.strtab\0.shstrtab\0";
        section_header(
            &mut elf,
            3,
            3,
            0x3300,
            section_names.len() as u64,
            0,
            0,
            1,
            0,
        );
        elf[0x3130..0x3148].fill(0);
        put_u32(&mut elf, 0x3130, source_name as u32);
        elf[0x3134] = 0x11;
        put_u16(&mut elf, 0x3136, 0xfff1);
        put_u64(&mut elf, 0x3138, 0x14000);
        elf[0x3200..0x3200 + names.len()].copy_from_slice(names);
        elf[0x3300..0x3300 + section_names.len()].copy_from_slice(section_names);
        elf
    }

    fn package_policy() -> PackageRootElfBuildPolicy {
        PackageRootElfBuildPolicy {
            root_image_bytes_object: 13,
            stack_bytes: 64 * 1024,
            package_revision_digest: [0xA8; 32],
            entry_contract: shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID,
        }
    }

    #[test]
    fn package_requires_the_named_exact_raw_window() {
        let mut wrong_entry = package_policy();
        wrong_entry.entry_contract = shared::system_boot::IDENTITY_ENTRY_CONTRACT_ID;
        assert_eq!(
            build_package(&package_fixture_elf(), wrong_entry).unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
        let artifact = build_package(&package_fixture_elf(), package_policy()).unwrap();
        assert_eq!(artifact.package_mapping_indices, Some([2, 3]));
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        let mapping = plan.mapping(2).unwrap();
        assert_eq!(mapping.kind, RootImageMappingKind::ZeroedPrivate);
        assert_eq!(mapping.security_class, MemorySecurityClass::Ordinary);
        assert_eq!(
            mapping.memory_bytes,
            shared::system_boot::PACKAGE_RAW_READ_WINDOW_BYTES as u64
        );
        assert_eq!(
            plan.validate_image_bytes(package_policy().root_image_bytes_object, &artifact.image)
                .unwrap()
                .header()
                .entry_contract,
            shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID
        );
    }

    #[test]
    fn package_rejects_nonzero_length_or_nonabsolute_raw_window() {
        let mut source = package_fixture_elf();
        put_u64(
            &mut source,
            ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES + 8,
            0x2000,
        );
        put_u64(
            &mut source,
            ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES + 32,
            1,
        );
        assert_eq!(
            build_package(&source, package_policy()).unwrap_err(),
            RootElfBuildError::InvalidPackageWindows
        );

        for bytes in [
            ROOT_PAGE_BYTES,
            2 * ROOT_PAGE_BYTES,
            shared::system_boot::PACKAGE_RAW_READ_WINDOW_BYTES as u64 + ROOT_PAGE_BYTES,
        ] {
            let mut length = package_fixture_elf();
            put_u64(
                &mut length,
                ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES + 40,
                bytes,
            );
            assert_eq!(
                build_package(&length, package_policy()).unwrap_err(),
                RootElfBuildError::InvalidPackageWindows
            );
        }

        let mut symbol = package_fixture_elf();
        put_u16(&mut symbol, 0x3118 + 6, 1);
        assert_eq!(
            build_package(&symbol, package_policy()).unwrap_err(),
            RootElfBuildError::InvalidPackageWindows
        );
        // Two named symbols cannot publish the same owner window under different profiles.
        let mut alias = package_fixture_elf();
        put_u64(&mut alias, 0x3138, 0x3000);
        assert_eq!(
            build_package(&alias, package_policy()).unwrap_err(),
            RootElfBuildError::InvalidPackageWindows
        );
        let mut source_length = package_fixture_elf();
        put_u64(
            &mut source_length,
            ELF_HEADER_BYTES + 3 * PROGRAM_HEADER_BYTES + 40,
            ROOT_PAGE_BYTES,
        );
        assert_eq!(
            build_package(&source_length, package_policy()).unwrap_err(),
            RootElfBuildError::InvalidPackageWindows
        );
    }

    #[test]
    fn package_and_assembler_reject_absent_or_cross_kind_startup() {
        let absent =
            encode_no_environment_startup_data(shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID)
                .unwrap();
        assert_eq!(
            build_package_root_elf_artifact(&package_fixture_elf(), package_policy(), &absent)
                .unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
        assert_eq!(
            build_package_root_elf_artifact(
                &package_fixture_elf(),
                package_policy(),
                &assembler_startup_data()
            )
            .unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
        assert_eq!(
            build_assembler_root_elf_artifact(
                &assembler_fixture_elf(),
                assembler_policy(),
                &package_startup_data(),
                None,
            )
            .unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
    }

    pub(crate) fn assembler_fixture_elf() -> Vec<u8> {
        let catalog_bytes = shared::package_catalog_service::WINDOW_BYTES as u64;
        let catalog_start = 0x2000u64;
        let raw_start = catalog_start + catalog_bytes;
        let mut elf = entropy_fixture_elf();
        let names = [
            b"__scriptos_assembler_catalog_read_start".as_slice(),
            b"__scriptos_assembler_raw_read_start".as_slice(),
        ];
        let mut strings = vec![0u8];
        for (index, name) in names.iter().enumerate() {
            put_u32(&mut elf, 0x3118 + index * 24, strings.len() as u32);
            strings.extend_from_slice(name);
            strings.push(0);
        }
        elf[0x3160..0x3160 + 96].fill(0);
        elf[0x3160..0x3160 + strings.len()].copy_from_slice(&strings);
        put_u64(&mut elf, 0x30a0, strings.len() as u64);
        put_u64(&mut elf, 0x3060, 72); // Null symbol plus the two named owner windows.
        program_header(
            &mut elf,
            2,
            PT_LOAD,
            PF_R | PF_W,
            0,
            catalog_start,
            0,
            catalog_bytes,
        );
        program_header(
            &mut elf,
            3,
            PT_LOAD,
            PF_R | PF_W,
            0,
            raw_start,
            0,
            ROOT_PAGE_BYTES,
        );
        program_header(&mut elf, 4, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0);
        put_u16(&mut elf, 56, 5);
        put_u64(&mut elf, 0x3130 + 8, raw_start);
        elf
    }

    pub(crate) fn assembler_terminal_fixture_elf() -> Vec<u8> {
        let mut elf = assembler_ordinary_fixture_elf();
        let catalog_bytes = shared::package_catalog_service::WINDOW_BYTES as u64;
        let raw_start = 0x2000u64 + catalog_bytes;
        let ordinary_start = raw_start + ROOT_PAGE_BYTES;
        let terminal_start = ordinary_start + 3 * ROOT_PAGE_BYTES;
        let mut strings = elf
            [0x3160..0x3160 + u64::from_le_bytes(elf[0x30a0..0x30a8].try_into().unwrap()) as usize]
            .to_vec();
        let symbol_name = b"__scriptos_assembler_terminal_read_start\0";
        put_u32(&mut elf, 0x3118 + 3 * 24, strings.len() as u32);
        elf[0x3160 + 4] = 0x11;
        put_u16(&mut elf, 0x3160 + 6, 0xfff1);
        put_u64(&mut elf, 0x3160 + 8, terminal_start);
        strings.extend_from_slice(symbol_name);
        let section_names = elf[0x3200..0x3200 + 27].to_vec();
        elf.resize(0x3400, 0);
        elf[0x3200..0x3200 + strings.len()].copy_from_slice(&strings);
        elf[0x3300..0x3300 + section_names.len()].copy_from_slice(&section_names);
        put_u64(&mut elf, 0x30a0, strings.len() as u64);
        put_u64(&mut elf, 0x3080 + 24, 0x3200);
        put_u64(&mut elf, 0x30c0 + 24, 0x3300);
        put_u64(&mut elf, 0x3060, 120);
        put_u64(&mut elf, 0x3148 + 8, ordinary_start + ROOT_PAGE_BYTES);
        put_u64(&mut elf, 0x3160 + 8, terminal_start);
        put_u64(
            &mut elf,
            ELF_HEADER_BYTES + 4 * PROGRAM_HEADER_BYTES + 16,
            ordinary_start + ROOT_PAGE_BYTES,
        );
        put_u64(
            &mut elf,
            ELF_HEADER_BYTES + 4 * PROGRAM_HEADER_BYTES + 40,
            2 * ROOT_PAGE_BYTES,
        );
        program_header(
            &mut elf,
            5,
            PT_LOAD,
            PF_R | PF_W,
            0,
            terminal_start,
            0,
            ROOT_PAGE_BYTES,
        );
        program_header(&mut elf, 6, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0);
        put_u16(&mut elf, 56, 7);
        elf
    }

    pub(crate) fn assembler_ordinary_fixture_elf() -> Vec<u8> {
        let mut elf = assembler_fixture_elf();
        let catalog_bytes = shared::package_catalog_service::WINDOW_BYTES as u64;
        let raw_start = 0x2000u64 + catalog_bytes;
        let ordinary_start = raw_start + ROOT_PAGE_BYTES;
        let mut strings = vec![0u8];
        for (index, name) in [
            b"__scriptos_assembler_catalog_read_start".as_slice(),
            b"__scriptos_assembler_raw_read_start".as_slice(),
            b"__scriptos_assembler_ordinary_read_start".as_slice(),
        ]
        .iter()
        .enumerate()
        {
            put_u32(&mut elf, 0x3118 + index * 24, strings.len() as u32);
            strings.extend_from_slice(name);
            strings.push(0);
        }
        elf[0x3160..0x3160 + strings.len()].copy_from_slice(&strings);
        put_u64(&mut elf, 0x30a0, strings.len() as u64);
        put_u64(&mut elf, 0x3060, 96);
        put_u64(&mut elf, 0x3148 + 8, ordinary_start);
        program_header(
            &mut elf,
            4,
            PT_LOAD,
            PF_R | PF_W,
            0,
            ordinary_start,
            0,
            2 * ROOT_PAGE_BYTES,
        );
        program_header(&mut elf, 5, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0);
        put_u16(&mut elf, 56, 6);
        elf
    }

    #[test]
    fn ordinary_transfer_window_is_system_only_and_uses_the_original_root_account() {
        let startup = assembler_startup_data();
        let profile = shared::boot_policy::M1AssemblerRootBuildProfile::new(
            crate::qemu_virt_m1_c3::m1_raw_store_root_profile(),
            true,
            11,
        )
        .unwrap();
        let elf = crate::assembler_root::tests::m1_workspace_assembler_fixture_elf(profile);
        let artifact =
            build_assembler_root_elf_artifact(&elf, assembler_policy(), &startup, Some(profile))
                .unwrap();
        assert_eq!(artifact.assembler_mapping_indices, Some([2, 3]));
        assert_eq!(artifact.assembler_ordinary_mapping_index, Some(4));
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        assert!(plan.boot_resident_window_mapping_matches(4, 2));
        let normal = build_assembler(&assembler_fixture_elf(), assembler_policy()).unwrap();
        let baseline = RootImagePlanView::parse(&normal.plan)
            .unwrap()
            .memory_page_usage()
            .unwrap();
        let actual = plan.memory_page_usage().unwrap();
        assert_eq!(actual.virtual_pages, baseline.virtual_pages + 2);
        assert_eq!(actual.preserve_pages, baseline.preserve_pages + 2);
        assert_eq!(actual.resident_pages, baseline.resident_pages + 2);
        assert!(
            build_assembler_root_elf_artifact(&elf, assembler_policy(), &startup, None).is_err()
        );
        assert!(build_assembler_root_elf_artifact(
            &assembler_fixture_elf(),
            assembler_policy(),
            &startup,
            Some(profile)
        )
        .is_err());
        let mut alias = elf.clone();
        put_u64(&mut alias, 0x4000 + 3 * 24 + 8, 0x2000);
        assert!(build_assembler_root_elf_artifact(
            &alias,
            assembler_policy(),
            &startup,
            Some(profile)
        )
        .is_err());
    }

    pub(crate) fn mm_fixture_elf() -> Vec<u8> {
        let mut elf = assembler_fixture_elf();
        let name = b"__scriptos_mm_heap_start";
        elf[0x3160..0x3160 + 96].fill(0);
        elf[0x3161..0x3161 + name.len()].copy_from_slice(name);
        put_u64(&mut elf, 0x30a0, (name.len() + 2) as u64);
        put_u64(&mut elf, 0x3060, 48); // Null + sole heap symbol.
        put_u64(&mut elf, 0x3118 + 8, 0x8000);
        program_header(
            &mut elf,
            2,
            PT_LOAD,
            PF_R | PF_W,
            0,
            0x8000,
            0,
            shared::system_boot::MM_BOOT_WIRED_HEAP_BYTES as u64,
        );
        put_u64(
            &mut elf,
            ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES + 48,
            32 * 1024,
        );
        program_header(&mut elf, 3, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0);
        put_u16(&mut elf, 56, 4);
        elf
    }

    #[test]
    fn mm_heap_and_independent_startup_are_required_and_charged_once() {
        let startup = crate::boot_root::encode_mm_boot_provisioning_with_source(
            shared::system_boot::MM_ENTRY_CONTRACT_ID,
            crate::qemu_virt_m1_c3::bootstrap_catalog_binding(),
            None,
            &package_trust_preimage(),
        )
        .unwrap();
        let p = RootElfBuildPolicy {
            entry_contract: shared::system_boot::MM_ENTRY_CONTRACT_ID,
            root_image_bytes_object: 7,
            ..policy()
        };
        let elf = mm_fixture_elf();
        let artifact = build_mm_root_elf_artifact(&elf, p, &startup).unwrap();
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        let heap = (0..plan.header().mapping_count as usize)
            .map(|i| plan.mapping(i).unwrap())
            .find(|m| m.memory_bytes == shared::system_boot::MM_BOOT_WIRED_HEAP_BYTES as u64)
            .unwrap();
        assert_eq!(
            heap.kind,
            shared::boot_root::RootImageMappingKind::ZeroedPrivate
        );
        assert_eq!(heap.security_class, MemorySecurityClass::Ordinary);
        assert!(heap.permissions.read() && heap.permissions.write() && !heap.permissions.execute());
        assert_eq!(heap.source_bytes, 0);
        assert_eq!(heap.alignment, 32768);
        let usage = plan.memory_page_usage().unwrap();
        assert!(
            usage.resident_pages
                >= shared::system_boot::MM_BOOT_WIRED_HEAP_BYTES as u64 / ROOT_PAGE_BYTES
                && usage.preserve_pages
                    >= shared::system_boot::MM_BOOT_WIRED_HEAP_BYTES as u64 / ROOT_PAGE_BYTES
        );
        let view = plan.validate_image_bytes(7, &artifact.image).unwrap();
        assert!(view.assembler_boot_provisioning().is_err());
        view.mm_boot_provisioning().unwrap();
        assert_eq!(
            crate::m1_boot_source::minimum_startup_memory_usage(
                true,
                shared::boot_policy::M1BootEntryRole::MemoryManager,
                usage,
                view
            )
            .unwrap(),
            usage
        );
        let absent = encode_no_environment_startup_data(p.entry_contract).unwrap();
        assert!(build_mm_root_elf_artifact(&elf, p, &absent).is_err());
        assert!(build_root_elf_artifact(&elf, p).is_err());
        assert!(build_mm_root_elf_artifact(&elf, p, &assembler_startup_data()).is_err());
        assert!(build_mm_root_elf_artifact(&fixture_elf(), p, &startup).is_err());
        for bad in 0..3 {
            let mut wrong = elf.clone();
            let header = ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES;
            match bad {
                0 => put_u64(&mut wrong, header + 40, 1024 * 1024),
                1 => put_u64(&mut wrong, header + 48, 4096),
                _ => put_u32(&mut wrong, header + 4, PF_R | PF_W | PF_X),
            }
            assert!(build_mm_root_elf_artifact(&wrong, p, &startup).is_err());
        }
    }

    fn assembler_policy() -> AssemblerRootElfBuildPolicy {
        AssemblerRootElfBuildPolicy {
            root_image_bytes_object: 13,
            stack_bytes: 64 * 1024,
            package_revision_digest: [0xA9; 32],
            entry_contract: shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
        }
    }

    #[test]
    fn assembler_requires_two_named_ordinary_windows() {
        let mut wrong_entry = assembler_policy();
        wrong_entry.entry_contract = shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID;
        assert_eq!(
            build_assembler(&assembler_fixture_elf(), wrong_entry).unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
        let artifact = build_assembler(&assembler_fixture_elf(), assembler_policy()).unwrap();
        assert_eq!(artifact.assembler_mapping_indices, Some([2, 3]));
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        for (index, bytes) in [
            (2usize, shared::package_catalog_service::WINDOW_BYTES as u64),
            (3, ROOT_PAGE_BYTES),
        ] {
            let mapping = plan.mapping(index).unwrap();
            assert_eq!(mapping.kind, RootImageMappingKind::ZeroedPrivate);
            assert_eq!(mapping.security_class, MemorySecurityClass::Ordinary);
            assert_eq!(mapping.memory_bytes, bytes);
            assert_eq!(mapping.source_bytes, 0);
        }
        assert_eq!(
            plan.mapping(plan.header().stack_mapping_index as usize)
                .unwrap()
                .security_class,
            MemorySecurityClass::Ordinary
        );
        assert_eq!(
            plan.validate_image_bytes(assembler_policy().root_image_bytes_object, &artifact.image)
                .unwrap()
                .header()
                .entry_contract,
            shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
        );
    }

    #[test]
    fn assembler_rejects_invalid_windows_and_allows_ordinary_data() {
        let mut missing = assembler_fixture_elf();
        put_u32(&mut missing, 0x3118, 0);
        assert_eq!(
            build_assembler(&missing, assembler_policy()).unwrap_err(),
            RootElfBuildError::InvalidAssemblerWindows
        );
        let mut alias = assembler_fixture_elf();
        put_u64(&mut alias, 0x3118 + 24 + 8, 0x2000);
        assert_eq!(
            build_assembler(&alias, assembler_policy()).unwrap_err(),
            RootElfBuildError::InvalidAssemblerWindows
        );
        let mut source = assembler_fixture_elf();
        put_u64(
            &mut source,
            ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES + 32,
            1,
        );
        assert_eq!(
            build_assembler(&source, assembler_policy()).unwrap_err(),
            RootElfBuildError::InvalidAssemblerWindows
        );
        let mut length = assembler_fixture_elf();
        put_u64(
            &mut length,
            ELF_HEADER_BYTES + 3 * PROGRAM_HEADER_BYTES + 40,
            2 * ROOT_PAGE_BYTES,
        );
        assert_eq!(
            build_assembler(&length, assembler_policy()).unwrap_err(),
            RootElfBuildError::InvalidAssemblerWindows
        );
        let mut extra = assembler_fixture_elf();
        let extra_start =
            0x2000 + shared::package_catalog_service::WINDOW_BYTES as u64 + 2 * ROOT_PAGE_BYTES;
        program_header(
            &mut extra,
            5,
            PT_LOAD,
            PF_R | PF_W,
            0,
            extra_start,
            0,
            ROOT_PAGE_BYTES,
        );
        put_u16(&mut extra, 56, 6);
        let extra_artifact = build_assembler(&extra, assembler_policy()).unwrap();
        assert_eq!(extra_artifact.assembler_mapping_indices, Some([2, 3]));
    }

    #[test]
    fn raw_store_staging_is_an_exact_secret_scratch_tail() {
        let mut c4_policy = policy();
        c4_policy.entry_contract = shared::system_boot::RAW_STORE_ENTRY_CONTRACT_ID;
        c4_policy.raw_store_bulk_buffer_page_count = Some(1);
        c4_policy.raw_store_staging_page_count =
            shared::system_boot::C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT;
        let elf = c4_raw_store_fixture_elf();
        let artifact = build_root_elf_artifact(&elf, c4_policy).unwrap();
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        let scratch = plan.mapping(5).unwrap();
        assert_eq!(plan.header().mapping_count, 8);
        assert_eq!(artifact.raw_store_bulk_mapping_indices, Some([3, 4]));
        assert_eq!(scratch.memory_bytes, 257 * ROOT_PAGE_BYTES);
        assert_eq!(scratch.kind, RootImageMappingKind::ZeroedPrivate);
        assert_eq!(scratch.security_class, MemorySecurityClass::SystemSecret);
        assert!(shared::system_boot::raw_store_storage_security_classes_match(plan, [3, 4]));

        let mut c3_policy = c4_policy;
        c3_policy.raw_store_staging_page_count = 0;
        assert_eq!(
            build_root_elf_artifact(&elf, c3_policy).unwrap_err(),
            RootElfBuildError::InvalidRawStoreBulkWindows
        );
        assert_eq!(
            build_root_elf_artifact(&raw_store_fixture_elf(), c4_policy).unwrap_err(),
            RootElfBuildError::InvalidRawStoreBulkWindows
        );

        // Same-sized spans are insufficient: the exact tail must be aligned, contained, and
        // leave metadata before it. Neither an uncharged suffix nor a bulk alias is accepted.
        for (start, end) in [
            (0x6001, 0x106001),
            (0x5000, 0x105000),
            (0x7000, 0x107000),
            (0x6000, 0x105000),
            (0x6000, 0x107000),
            (0x3000, 0x103000),
            (0x106000, 0x6000),
        ] {
            let mut changed = elf.clone();
            put_u64(&mut changed, 0x3168, start);
            put_u64(&mut changed, 0x3180, end);
            assert_eq!(
                build_root_elf_artifact(&changed, c4_policy).unwrap_err(),
                RootElfBuildError::InvalidRawStoreBulkWindows
            );
        }
        // A tail consuming the entire scratch mapping cannot also hold runtime metadata.
        let mut no_metadata = elf.clone();
        put_u64(
            &mut no_metadata,
            ELF_HEADER_BYTES + 5 * PROGRAM_HEADER_BYTES + 40,
            256 * ROOT_PAGE_BYTES,
        );
        put_u64(&mut no_metadata, 0x3168, 0x5000);
        put_u64(&mut no_metadata, 0x3180, 0x105000);
        assert_eq!(
            build_root_elf_artifact(&no_metadata, c4_policy).unwrap_err(),
            RootElfBuildError::InvalidRawStoreBulkWindows
        );
        for symbol in [0x3160, 0x3178] {
            let mut missing = elf.clone();
            put_u32(&mut missing, symbol, 0);
            assert_eq!(
                build_root_elf_artifact(&missing, c4_policy).unwrap_err(),
                RootElfBuildError::InvalidRawStoreBulkWindows
            );
        }
        for count in [1, 255, 257, u32::MAX] {
            let mut wrong = c4_policy;
            wrong.raw_store_staging_page_count = count;
            assert_eq!(
                build_root_elf_artifact(&elf, wrong).unwrap_err(),
                RootElfBuildError::InvalidPolicy
            );
        }
        let mut other_root = policy();
        other_root.raw_store_staging_page_count = 256;
        assert_eq!(
            build_root_elf_artifact(&fixture_elf(), other_root).unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
    }

    pub(crate) fn raw_store_fixture_elf() -> Vec<u8> {
        let mut elf = vec![0u8; 0x4300];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2;
        elf[5] = 1;
        elf[6] = 1;
        put_u16(&mut elf, 16, 3);
        put_u16(&mut elf, 18, 243);
        put_u32(&mut elf, 20, 1);
        put_u64(&mut elf, 24, 0);
        put_u64(&mut elf, 32, ELF_HEADER_BYTES as u64);
        put_u64(&mut elf, 40, 0x3000);
        put_u32(&mut elf, 48, 1);
        put_u16(&mut elf, 52, ELF_HEADER_BYTES as u16);
        put_u16(&mut elf, 54, PROGRAM_HEADER_BYTES as u16);
        put_u16(&mut elf, 56, 7);
        put_u16(&mut elf, 58, 64);
        put_u16(&mut elf, 60, 4);
        put_u16(&mut elf, 62, 3);
        program_header(&mut elf, 0, PT_LOAD, PF_R | PF_X, 0x1000, 0, 4096, 4096);
        program_header(&mut elf, 1, PT_LOAD, PF_R, 0x2000, 0x1000, 4096, 4096);
        program_header(&mut elf, 2, PT_LOAD, PF_R | PF_W, 0x4000, 0x2000, 16, 4096);
        program_header(&mut elf, 3, PT_LOAD, PF_R | PF_W, 0, 0x3000, 0, 4096);
        program_header(&mut elf, 4, PT_LOAD, PF_R | PF_W, 0, 0x4000, 0, 4096);
        program_header(&mut elf, 5, PT_LOAD, PF_R | PF_W, 0, 0x5000, 0, 4096);
        program_header(&mut elf, 6, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0);
        elf[0x1000..0x2000].fill(0x13);
        elf[0x2000..0x3000].fill(0x24);
        elf[0x4000..0x4010].fill(0x35);

        section_header(&mut elf, 1, 2, 0x3100, 144, 2, 1, 8, 24);
        let read_name = b"__scriptos_raw_store_read_buffer_start";
        let write_name = b"__scriptos_raw_store_write_buffer_start";
        let scratch_name = b"__scriptos_raw_store_scratch_start";
        let mut symbol_names = Vec::new();
        symbol_names.push(0);
        symbol_names.extend_from_slice(read_name);
        symbol_names.push(0);
        let write_name_offset = symbol_names.len() as u32;
        symbol_names.extend_from_slice(write_name);
        symbol_names.push(0);
        let scratch_name_offset = symbol_names.len() as u32;
        symbol_names.extend_from_slice(scratch_name);
        symbol_names.push(0);
        let staging_start_name_offset = symbol_names.len() as u32;
        symbol_names.extend_from_slice(RAW_STORE_STAGING_START_SYMBOL);
        symbol_names.push(0);
        let staging_end_name_offset = symbol_names.len() as u32;
        symbol_names.extend_from_slice(RAW_STORE_STAGING_END_SYMBOL);
        symbol_names.push(0);
        section_header(
            &mut elf,
            2,
            3,
            0x3200,
            symbol_names.len() as u64,
            0,
            0,
            1,
            0,
        );
        let section_names = b"\0.symtab\0.strtab\0.shstrtab\0";
        section_header(
            &mut elf,
            3,
            3,
            0x3400,
            section_names.len() as u64,
            0,
            0,
            1,
            0,
        );
        put_u32(&mut elf, 0x3040, 1);
        put_u32(&mut elf, 0x3080, 9);
        put_u32(&mut elf, 0x30c0, 17);
        put_u32(&mut elf, 0x3118, 1);
        elf[0x311c] = 0x11;
        put_u16(&mut elf, 0x311e, 0xfff1);
        put_u64(&mut elf, 0x3120, 0x3000);
        put_u32(&mut elf, 0x3130, write_name_offset);
        elf[0x3134] = 0x11;
        put_u16(&mut elf, 0x3136, 0xfff1);
        put_u64(&mut elf, 0x3138, 0x4000);
        put_u32(&mut elf, 0x3148, scratch_name_offset);
        elf[0x314c] = 0x11;
        put_u16(&mut elf, 0x314e, 0xfff1);
        put_u64(&mut elf, 0x3150, 0x5000);
        put_u32(&mut elf, 0x3160, staging_start_name_offset);
        elf[0x3164] = 0x11;
        put_u16(&mut elf, 0x3166, 0xfff1);
        put_u64(&mut elf, 0x3168, 0x6000);
        put_u32(&mut elf, 0x3178, staging_end_name_offset);
        elf[0x317c] = 0x11;
        put_u16(&mut elf, 0x317e, 0xfff1);
        put_u64(&mut elf, 0x3180, 0x6000);
        elf[0x3200..0x3200 + symbol_names.len()].copy_from_slice(&symbol_names);
        elf[0x3400..0x3400 + section_names.len()].copy_from_slice(section_names);
        elf
    }

    pub(crate) fn c4_raw_store_fixture_elf() -> Vec<u8> {
        let mut elf = raw_store_fixture_elf();
        let staging_bytes =
            u64::from(shared::system_boot::C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT)
                * ROOT_PAGE_BYTES;
        put_u64(
            &mut elf,
            ELF_HEADER_BYTES + 5 * PROGRAM_HEADER_BYTES + 40,
            ROOT_PAGE_BYTES + staging_bytes,
        );
        put_u64(&mut elf, 0x3180, 0x6000 + staging_bytes);
        elf
    }

    #[allow(clippy::too_many_arguments)]
    fn section_header(
        elf: &mut [u8],
        index: usize,
        section_type: u32,
        offset: u64,
        size: u64,
        link: u32,
        info: u32,
        alignment: u64,
        entry_bytes: u64,
    ) {
        let base = 0x3000 + index * 64;
        put_u32(elf, base + 4, section_type);
        put_u64(elf, base + 24, offset);
        put_u64(elf, base + 32, size);
        put_u32(elf, base + 40, link);
        put_u32(elf, base + 44, info);
        put_u64(elf, base + 48, alignment);
        put_u64(elf, base + 56, entry_bytes);
    }

    #[allow(clippy::too_many_arguments)]
    fn program_header(
        elf: &mut [u8],
        index: usize,
        header_type: u32,
        flags: u32,
        offset: u64,
        address: u64,
        file_bytes: u64,
        memory_bytes: u64,
    ) {
        let base = ELF_HEADER_BYTES + index * PROGRAM_HEADER_BYTES;
        put_u32(elf, base, header_type);
        put_u32(elf, base + 4, flags);
        put_u64(elf, base + 8, offset);
        put_u64(elf, base + 16, address);
        put_u64(elf, base + 24, address);
        put_u64(elf, base + 32, file_bytes);
        put_u64(elf, base + 40, memory_bytes);
        put_u64(elf, base + 48, 4096);
    }

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }
}
