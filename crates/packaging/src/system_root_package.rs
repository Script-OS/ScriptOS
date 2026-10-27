//! Canonical PackageRevision production for closed-world Native SYSTEM roots.
//!
//! Root role, generation, object ordinal, stack sizing and grants are deployment policy and are
//! intentionally absent from the package identity. The producer binds immutable package content,
//! executable runtime semantics and the fixed empty dependency-requirement set, then emits the
//! build inputs as a separate signed provenance object. Provenance can change admission policy,
//! never package identity.

use ed25519_dalek::{Signer, SigningKey};
use shared::{
    boot_root::{ROOT_LOADER_POLICY_REVISION, ROOT_STARTUP_ABI_REVISION},
    build_provenance::{
        encode_build_provenance_attestation, encode_build_provenance_signed_prefix,
        provenance_signing_key_id, verify_build_provenance_attestation, BuildProvenanceError,
        BuildProvenancePayload, TrustedProvenanceKey, BUILD_PROVENANCE_BYTES,
    },
    kernel_abi::{TrapAbiClass, KERNEL_ABI_REVISION},
    startup_abi::EntryContractId,
    system_boot::SCRIPTOS_NATIVE_RV64_SEMANTIC_PROFILE_ID,
};

use crate::root_elf::{
    build_audit_root_elf_artifact, build_m1_pm_root_elf_artifact, build_root_elf_artifact,
    AuditRootElfBuildPolicy, RootElfArtifact, RootElfBuildError, RootElfBuildPolicy,
};

const SYSTEM_ROOT_PACKAGE_REVISION_DOMAIN: &[u8] = b"ScriptOS SYSTEM Root PackageRevision v2\0";
const PROVENANCE_INPUT_DIGEST_DOMAIN: &[u8] = b"ScriptOS Build Provenance Input v1\0";

/// Exact inputs which generated one ScriptOS Native ELF.
///
/// These byte strings are package metadata, not executable authority. The formal producer passes
/// the same compiler, Cargo/build-std and codegen contracts that it used for the actual build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeBuildContract<'a> {
    pub compiler: &'a [u8],
    pub target_spec: &'a [u8],
    pub cargo: &'a [u8],
    pub codegen: &'a [u8],
    pub linker_script: &'a [u8],
}

/// Build-history inputs which are signed separately from PackageRevision. The source and
/// environment fields identify immutable external records; the producer never accepts an
/// unstructured string as either identity.
pub struct SystemRootBuildProvenance<'a> {
    pub source_revision_digest: [u8; 32],
    pub source_content_digest: [u8; 32],
    pub native_build: NativeBuildContract<'a>,
    pub build_environment_digest: [u8; 32],
    pub builder_identity: [u8; 32],
    pub trust_policy_epoch: u64,
    pub signing_key: &'a SigningKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemRootPackagePolicy {
    pub root_image_bytes_object: u32,
    pub stack_bytes: u64,
    pub entry_contract: EntryContractId,
    pub ready_contract_digest: [u8; 32],
    /// Deployment-time admission requirement for a dedicated driver DMA mapping.
    pub driver_dma_page_count: Option<u32>,
    /// Deployment-time admission requirement for the raw-store read/write bulk mappings.
    pub raw_store_bulk_buffer_page_count: Option<u32>,
    /// Exact staging capacity bound by the selected RawStore Ready contract.
    pub raw_store_staging_page_count: u32,
    pub audit_spool: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemRootPackageArtifact {
    pub package_revision_digest: [u8; 32],
    pub plan: Vec<u8>,
    pub image: Vec<u8>,
    pub driver_dma_mapping_index: Option<u32>,
    pub raw_store_bulk_mapping_indices: Option<[u32; 2]>,
    pub audit_spool_mapping_index: Option<u32>,
    pub audit_raw_mapping_index: Option<u32>,
    pub build_provenance_attestation: [u8; BUILD_PROVENANCE_BYTES],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SystemRootPackageBuildError {
    EmptyBuildContract,
    InvalidReadyContract,
    InvalidProvenance(BuildProvenanceError),
    SizeOverflow,
    Root(RootElfBuildError),
}

impl From<RootElfBuildError> for SystemRootPackageBuildError {
    fn from(error: RootElfBuildError) -> Self {
        Self::Root(error)
    }
}

impl From<BuildProvenanceError> for SystemRootPackageBuildError {
    fn from(error: BuildProvenanceError) -> Self {
        Self::InvalidProvenance(error)
    }
}

/// Build one SYSTEM root package and its derived signed-bundle objects in a single identity chain.
pub fn build_system_root_package_artifact(
    elf: &[u8],
    policy: SystemRootPackagePolicy,
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<SystemRootPackageArtifact, SystemRootPackageBuildError> {
    build_system_root_package_artifact_inner(elf, policy, provenance, None, None, None)
}

/// M1 PM uses the same ELF/package identity in both VMs while signing a distinct local-roster
/// StartupData image for each. All other package and provenance checks stay on the common path.
pub fn build_m1_pm_root_package_artifact(
    elf: &[u8],
    policy: SystemRootPackagePolicy,
    provenance: SystemRootBuildProvenance<'_>,
    system: bool,
) -> Result<SystemRootPackageArtifact, SystemRootPackageBuildError> {
    if policy.entry_contract != shared::system_boot::PM_ENTRY_CONTRACT_ID
        || policy.audit_spool
        || policy.driver_dma_page_count.is_some()
        || policy.raw_store_bulk_buffer_page_count.is_some()
        || policy.raw_store_staging_page_count != 0
    {
        return Err(SystemRootPackageBuildError::Root(
            RootElfBuildError::InvalidPolicy,
        ));
    }
    if policy.ready_contract_digest != shared::system_boot::pm_ready_contract_digest() {
        return Err(SystemRootPackageBuildError::InvalidReadyContract);
    }
    build_system_root_package_artifact_inner(elf, policy, provenance, Some(system), None, None)
}

/// Build the M1 RawStore package using the same checked compile profile as its Native target.
pub fn build_m1_raw_store_root_package_artifact(
    elf: &[u8],
    policy: SystemRootPackagePolicy,
    provenance: SystemRootBuildProvenance<'_>,
    profile: shared::boot_policy::M1RawStoreRootBuildProfile,
    startup_data: Option<&[u8]>,
) -> Result<SystemRootPackageArtifact, SystemRootPackageBuildError> {
    if policy.entry_contract != shared::system_boot::RAW_STORE_ENTRY_CONTRACT_ID
        || policy.audit_spool
        || policy.driver_dma_page_count.is_some()
        || policy.raw_store_bulk_buffer_page_count
            != Some(shared::system_boot::RAW_STORE_BLOCK_BUFFER_PAGE_COUNT)
    {
        return Err(SystemRootPackageBuildError::Root(
            RootElfBuildError::InvalidPolicy,
        ));
    }
    crate::root_elf::check_m1_raw_store_elf_build_profile(elf, Some(profile))?;
    build_system_root_package_artifact_inner(
        elf,
        policy,
        provenance,
        None,
        Some(profile),
        startup_data,
    )
}

/// Both local Audit instances use the original RawStore input, without provider staging authority.
pub fn build_m1_audit_root_package_artifact(
    elf: &[u8],
    policy: SystemRootPackagePolicy,
    provenance: SystemRootBuildProvenance<'_>,
    profile: shared::boot_policy::M1RawStoreRootBuildProfile,
    system: bool,
) -> Result<SystemRootPackageArtifact, SystemRootPackageBuildError> {
    if !policy.audit_spool
        || policy.entry_contract != shared::system_boot::M1_AUDIT_ENTRY_CONTRACT_ID
        || policy.driver_dma_page_count.is_some()
        || policy.raw_store_bulk_buffer_page_count.is_some()
        || policy.raw_store_staging_page_count != 0
        || policy.ready_contract_digest
            != shared::system_boot::m1_audit_ready_contract_digest(profile, system)
    {
        return Err(SystemRootPackageBuildError::InvalidReadyContract);
    }
    build_system_root_package_artifact_inner(elf, policy, provenance, None, Some(profile), None)
}

/// MM input follows the original package revision and detached provenance owner.
pub fn build_m1_mm_root_package_artifact(
    elf: &[u8],
    policy: SystemRootPackagePolicy,
    provenance: SystemRootBuildProvenance<'_>,
    startup: &[u8],
) -> Result<SystemRootPackageArtifact, SystemRootPackageBuildError> {
    build_system_root_package_artifact_inner(elf, policy, provenance, None, None, Some(startup))
}

fn build_system_root_package_artifact_inner(
    elf: &[u8],
    policy: SystemRootPackagePolicy,
    provenance: SystemRootBuildProvenance<'_>,
    m1_pm_system: Option<bool>,
    m1_raw_store: Option<shared::boot_policy::M1RawStoreRootBuildProfile>,
    startup_override: Option<&[u8]>,
) -> Result<SystemRootPackageArtifact, SystemRootPackageBuildError> {
    if policy.entry_contract == shared::system_boot::RAW_STORE_ENTRY_CONTRACT_ID {
        if policy.audit_spool {
            return Err(SystemRootPackageBuildError::Root(
                RootElfBuildError::InvalidPolicy,
            ));
        }
        let expected_staging = if let Some(profile) = m1_raw_store {
            if policy.ready_contract_digest
                != shared::system_boot::m1_raw_store_ready_contract_digest(profile)
            {
                return Err(SystemRootPackageBuildError::InvalidReadyContract);
            }
            shared::boot_policy::M1RawStoreRootBuildProfile::STAGING_PAGE_COUNT
        } else if policy.ready_contract_digest
            == shared::system_boot::raw_store_ready_contract_digest()
        {
            0
        } else if policy.ready_contract_digest
            == shared::system_boot::c4_raw_store_ready_contract_digest()
        {
            shared::system_boot::C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT
        } else {
            return Err(SystemRootPackageBuildError::InvalidReadyContract);
        };
        if policy.raw_store_staging_page_count != expected_staging {
            return Err(SystemRootPackageBuildError::InvalidReadyContract);
        }
    } else if policy.raw_store_staging_page_count != 0 {
        return Err(SystemRootPackageBuildError::Root(
            RootElfBuildError::InvalidPolicy,
        ));
    }
    let package_revision_digest = system_root_package_revision_digest(
        elf,
        policy.entry_contract,
        policy.ready_contract_digest,
    )?;
    let artifact = if policy.audit_spool {
        if policy.driver_dma_page_count.is_some()
            || policy.raw_store_bulk_buffer_page_count.is_some()
        {
            return Err(SystemRootPackageBuildError::Root(
                RootElfBuildError::InvalidPolicy,
            ));
        }
        let elf_policy = AuditRootElfBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            package_revision_digest,
            entry_contract: policy.entry_contract,
        };
        match m1_raw_store {
            Some(profile) => {
                crate::root_elf::build_m1_audit_root_elf_artifact(elf, elf_policy, profile)?
            }
            None => build_audit_root_elf_artifact(elf, elf_policy)?,
        }
    } else {
        let elf_policy = RootElfBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            package_revision_digest,
            entry_contract: policy.entry_contract,
            driver_dma_page_count: policy.driver_dma_page_count,
            raw_store_bulk_buffer_page_count: policy.raw_store_bulk_buffer_page_count,
            raw_store_staging_page_count: policy.raw_store_staging_page_count,
        };
        if let Some(startup) = startup_override {
            if policy.entry_contract == shared::system_boot::MM_ENTRY_CONTRACT_ID {
                crate::root_elf::build_mm_root_elf_artifact(elf, elf_policy, startup)?
            } else if let Some(profile) = m1_raw_store {
                crate::root_elf::build_m1_raw_store_root_elf_artifact(
                    elf, elf_policy, profile, startup,
                )?
            } else {
                return Err(SystemRootPackageBuildError::Root(
                    RootElfBuildError::InvalidPolicy,
                ));
            }
        } else {
            match m1_pm_system {
                Some(system) => build_m1_pm_root_elf_artifact(elf, elf_policy, system)?,
                None => build_root_elf_artifact(elf, elf_policy)?,
            }
        }
    };
    let RootElfArtifact {
        plan,
        image,
        driver_dma_mapping_index,
        raw_store_bulk_mapping_indices,
        entropy_mapping_indices: _,
        audit_spool_mapping_index,
        audit_raw_mapping_index,
        identity_raw_mapping_index: _,
        package_mapping_indices: _,
        credential_mapping_indices: _,
        assembler_mapping_indices: _,
        assembler_ordinary_mapping_index: _,
        assembler_terminal_mapping_index: _,
    } = artifact;
    let build_provenance_attestation =
        build_provenance_attestation(package_revision_digest, provenance)?;
    Ok(SystemRootPackageArtifact {
        package_revision_digest,
        plan,
        image,
        driver_dma_mapping_index,
        raw_store_bulk_mapping_indices,
        audit_spool_mapping_index,
        audit_raw_mapping_index,
        build_provenance_attestation,
    })
}

fn validate_native_build_contract(
    contract: NativeBuildContract<'_>,
) -> Result<(), SystemRootPackageBuildError> {
    if contract.compiler.is_empty()
        || contract.target_spec.is_empty()
        || contract.cargo.is_empty()
        || contract.codegen.is_empty()
        || contract.linker_script.is_empty()
    {
        return Err(SystemRootPackageBuildError::EmptyBuildContract);
    }
    Ok(())
}

pub fn system_root_package_revision_digest(
    elf: &[u8],
    entry_contract: EntryContractId,
    ready_contract_digest: [u8; 32],
) -> Result<[u8; 32], SystemRootPackageBuildError> {
    if ready_contract_digest == [0; 32] {
        return Err(SystemRootPackageBuildError::InvalidReadyContract);
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(SYSTEM_ROOT_PACKAGE_REVISION_DOMAIN);
    hasher.update(&SCRIPTOS_NATIVE_RV64_SEMANTIC_PROFILE_ID);
    hasher.update(&KERNEL_ABI_REVISION.to_le_bytes());
    hasher.update(&(TrapAbiClass::ScriptOsNative as u32).to_le_bytes());
    hasher.update(&ROOT_STARTUP_ABI_REVISION.to_le_bytes());
    hasher.update(&ROOT_LOADER_POLICY_REVISION.to_le_bytes());
    hasher.update(&entry_contract.bytes());
    hasher.update(&ready_contract_digest);
    // The current closed-world root loader admits no runtime package requirements. Keep the empty
    // canonical set explicit in the v2 preimage rather than accepting a caller-selected graph.
    hasher.update(&0u32.to_le_bytes());
    hash_bytes(&mut hasher, elf)?;
    Ok(*hasher.finalize().as_bytes())
}

pub(crate) fn build_provenance_attestation(
    package_revision_digest: [u8; 32],
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<[u8; BUILD_PROVENANCE_BYTES], SystemRootPackageBuildError> {
    validate_native_build_contract(provenance.native_build)?;
    let public_key = provenance.signing_key.verifying_key().to_bytes();
    let signing_key_id = provenance_signing_key_id(public_key);
    let payload = BuildProvenancePayload {
        trust_policy_epoch: provenance.trust_policy_epoch,
        package_revision_digest,
        source_revision_digest: provenance.source_revision_digest,
        source_content_digest: provenance.source_content_digest,
        compiler_identity_digest: digest_provenance_input(
            b"compiler",
            provenance.native_build.compiler,
        )?,
        target_spec_digest: digest_provenance_input(
            b"target-spec",
            provenance.native_build.target_spec,
        )?,
        cargo_invocation_digest: digest_provenance_input(b"cargo", provenance.native_build.cargo)?,
        codegen_flags_digest: digest_provenance_input(b"codegen", provenance.native_build.codegen)?,
        linker_script_digest: digest_provenance_input(
            b"linker-script",
            provenance.native_build.linker_script,
        )?,
        build_environment_digest: provenance.build_environment_digest,
        builder_identity: provenance.builder_identity,
    };
    let prefix = encode_build_provenance_signed_prefix(payload, signing_key_id)?;
    let bytes = encode_build_provenance_attestation(
        prefix,
        provenance.signing_key.sign(&prefix).to_bytes(),
    )?;
    let trusted = TrustedProvenanceKey::new(signing_key_id, public_key).ok_or(
        SystemRootPackageBuildError::InvalidProvenance(BuildProvenanceError::ZeroIdentity),
    )?;
    let verified = verify_build_provenance_attestation(
        &bytes,
        package_revision_digest,
        provenance.trust_policy_epoch,
        &[trusted],
    )?;
    if verified.signing_key_id() != signing_key_id {
        return Err(SystemRootPackageBuildError::InvalidProvenance(
            BuildProvenanceError::UnknownSigningKey,
        ));
    }
    Ok(bytes)
}

/// Digest one signed build-provenance input record: the "ScriptOS Build Provenance Input v1"
/// domain string, then the length-prefixed label and record bytes. Empty records are rejected;
/// every producer of these digests must reuse this exact preimage.
pub fn digest_provenance_input(
    label: &[u8],
    bytes: &[u8],
) -> Result<[u8; 32], SystemRootPackageBuildError> {
    if bytes.is_empty() {
        return Err(SystemRootPackageBuildError::EmptyBuildContract);
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(PROVENANCE_INPUT_DIGEST_DOMAIN);
    hash_bytes(&mut hasher, label)?;
    hash_bytes(&mut hasher, bytes)?;
    Ok(*hasher.finalize().as_bytes())
}

fn hash_bytes(
    hasher: &mut blake3::Hasher,
    bytes: &[u8],
) -> Result<(), SystemRootPackageBuildError> {
    let length =
        u64::try_from(bytes.len()).map_err(|_| SystemRootPackageBuildError::SizeOverflow)?;
    hasher.update(&length.to_le_bytes());
    hasher.update(bytes);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elf_page_template::{PF_R, PF_W, PF_X};

    const PT_LOAD: u32 = 1;
    const PT_GNU_STACK: u32 = 0x6474_e551;
    const ELF_HEADER_BYTES: usize = 64;
    const PROGRAM_HEADER_BYTES: usize = 56;

    fn fixture_elf() -> Vec<u8> {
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

    fn policy() -> SystemRootPackagePolicy {
        SystemRootPackagePolicy {
            root_image_bytes_object: 3,
            stack_bytes: 64 * 1024,
            entry_contract: EntryContractId::new([0xC3; 16]).unwrap(),
            ready_contract_digest: [0x52; 32],
            driver_dma_page_count: None,
            raw_store_bulk_buffer_page_count: None,
            raw_store_staging_page_count: 0,
            audit_spool: false,
        }
    }

    fn provenance<'a>(
        signing_key: &'a SigningKey,
        codegen: &'a [u8],
    ) -> SystemRootBuildProvenance<'a> {
        SystemRootBuildProvenance {
            source_revision_digest: [0x61; 32],
            source_content_digest: [0x62; 32],
            native_build: NativeBuildContract {
                compiler: b"rustc exact",
                target_spec: b"target exact",
                cargo: b"cargo exact",
                codegen,
                linker_script: b"link exact",
            },
            build_environment_digest: [0x63; 32],
            builder_identity: [0x64; 32],
            trust_policy_epoch: 7,
            signing_key,
        }
    }

    #[test]
    fn m1_pm_reuses_one_elf_identity_with_two_approved_local_startup_images() {
        let signing = SigningKey::from_bytes(&[0x53; 32]);
        let elf = fixture_elf();
        let mut pm = policy();
        pm.entry_contract = shared::system_boot::PM_ENTRY_CONTRACT_ID;
        pm.ready_contract_digest = shared::system_boot::pm_ready_contract_digest();
        let normal =
            build_m1_pm_root_package_artifact(&elf, pm, provenance(&signing, b"m1-pm"), false)
                .unwrap();
        let system =
            build_m1_pm_root_package_artifact(&elf, pm, provenance(&signing, b"m1-pm"), true)
                .unwrap();
        assert_eq!(
            normal.package_revision_digest,
            system.package_revision_digest
        );
        assert_eq!(normal.plan, system.plan);
        assert_ne!(normal.image, system.image);
        for (artifact, expected) in [
            (&normal, shared::system_boot::M1_PM_NORMAL_ARGUMENT),
            (&system, shared::system_boot::M1_PM_SYSTEM_ARGUMENT),
        ] {
            let plan = shared::boot_root::RootImagePlanView::parse(&artifact.plan).unwrap();
            let startup = plan
                .validate_image_bytes(pm.root_image_bytes_object, &artifact.image)
                .unwrap();
            assert_eq!(startup.argument(0).unwrap(), expected);
            assert!(startup.require_absent_provisioning().is_ok());
        }
        pm.ready_contract_digest = [1; 32];
        assert_eq!(
            build_m1_pm_root_package_artifact(&elf, pm, provenance(&signing, b"m1-pm"), false,)
                .unwrap_err(),
            SystemRootPackageBuildError::InvalidReadyContract
        );
    }

    #[test]
    #[ignore = "requires SCRIPTOS_M1_PM_ELF from the pinned RV64 M1 PM build"]
    fn m1_pm_real_elf_converts_to_both_local_startup_images() {
        let path = std::env::var("SCRIPTOS_M1_PM_ELF").expect("real M1 PM ELF path is required");
        let elf = std::fs::read(path).expect("real M1 PM ELF must be readable");
        let signing = SigningKey::from_bytes(&[0x53; 32]);
        let mut pm = policy();
        pm.entry_contract = shared::system_boot::PM_ENTRY_CONTRACT_ID;
        pm.ready_contract_digest = shared::system_boot::pm_ready_contract_digest();
        let normal =
            build_m1_pm_root_package_artifact(&elf, pm, provenance(&signing, b"m1-pm"), false)
                .unwrap();
        let system =
            build_m1_pm_root_package_artifact(&elf, pm, provenance(&signing, b"m1-pm"), true)
                .unwrap();
        assert_eq!(
            normal.package_revision_digest,
            system.package_revision_digest
        );
        assert_ne!(normal.image, system.image);
        for (artifact, expected) in [
            (&normal, shared::system_boot::M1_PM_NORMAL_ARGUMENT),
            (&system, shared::system_boot::M1_PM_SYSTEM_ARGUMENT),
        ] {
            let plan = shared::boot_root::RootImagePlanView::parse(&artifact.plan).unwrap();
            assert_eq!(
                plan.validate_image_bytes(pm.root_image_bytes_object, &artifact.image)
                    .unwrap()
                    .argument(0)
                    .unwrap(),
                expected
            );
        }
    }

    #[test]
    fn raw_store_ready_and_staging_capacity_must_agree_before_signing() {
        let signing = SigningKey::from_bytes(&[0x53; 32]);
        let mut raw = policy();
        raw.entry_contract = shared::system_boot::RAW_STORE_ENTRY_CONTRACT_ID;
        raw.raw_store_bulk_buffer_page_count = Some(1);
        for (ready, capacity, elf) in [
            (
                shared::system_boot::raw_store_ready_contract_digest(),
                0,
                crate::root_elf::tests::raw_store_fixture_elf(),
            ),
            (
                shared::system_boot::c4_raw_store_ready_contract_digest(),
                256,
                crate::root_elf::tests::c4_raw_store_fixture_elf(),
            ),
        ] {
            raw.ready_contract_digest = ready;
            raw.raw_store_staging_page_count = capacity;
            build_system_root_package_artifact(&elf, raw, provenance(&signing, b"test")).unwrap();
            raw.raw_store_staging_page_count = 256 - capacity;
            assert_eq!(
                build_system_root_package_artifact(&elf, raw, provenance(&signing, b"test"))
                    .unwrap_err(),
                SystemRootPackageBuildError::InvalidReadyContract
            );
        }
        // A valid C3 ELF and zero-capacity policy must never acquire a C4 Ready attestation.
        raw.ready_contract_digest = shared::system_boot::c4_raw_store_ready_contract_digest();
        raw.raw_store_staging_page_count = 0;
        assert_eq!(
            build_system_root_package_artifact(
                &crate::root_elf::tests::raw_store_fixture_elf(),
                raw,
                provenance(&signing, b"test")
            )
            .unwrap_err(),
            SystemRootPackageBuildError::InvalidReadyContract
        );
        // Selecting another producer mode must not bypass the exact RawStore ELF checks.
        for (ready, capacity) in [
            (shared::system_boot::raw_store_ready_contract_digest(), 0),
            (
                shared::system_boot::c4_raw_store_ready_contract_digest(),
                256,
            ),
        ] {
            let disguised_audit = SystemRootPackagePolicy {
                ready_contract_digest: ready,
                raw_store_staging_page_count: capacity,
                raw_store_bulk_buffer_page_count: None,
                audit_spool: true,
                ..raw
            };
            assert_eq!(
                build_system_root_package_artifact(
                    &crate::root_elf::tests::audit_fixture_elf(),
                    disguised_audit,
                    provenance(&signing, b"test")
                )
                .unwrap_err(),
                SystemRootPackageBuildError::Root(RootElfBuildError::InvalidPolicy)
            );
        }
        raw.ready_contract_digest = [0x52; 32];
        assert_eq!(
            build_system_root_package_artifact(
                &crate::root_elf::tests::raw_store_fixture_elf(),
                raw,
                provenance(&signing, b"test")
            )
            .unwrap_err(),
            SystemRootPackageBuildError::InvalidReadyContract
        );
        let mut other = policy();
        other.raw_store_staging_page_count = 256;
        assert_eq!(
            build_system_root_package_artifact(
                &fixture_elf(),
                other,
                provenance(&signing, b"test")
            )
            .unwrap_err(),
            SystemRootPackageBuildError::Root(RootElfBuildError::InvalidPolicy)
        );
    }

    #[test]
    fn package_identity_is_written_into_the_derived_root_plan() {
        let signing = SigningKey::from_bytes(&[0x53; 32]);
        let artifact = build_system_root_package_artifact(
            &fixture_elf(),
            policy(),
            provenance(&signing, b"flags exact"),
        )
        .unwrap();
        let plan = shared::boot_root::RootImagePlanView::parse(&artifact.plan).unwrap();
        assert_eq!(
            plan.header().package_revision_digest,
            artifact.package_revision_digest
        );
        assert_ne!(artifact.package_revision_digest, [0; 32]);
        assert_eq!(
            artifact.package_revision_digest,
            [
                // Fixed root preimage with the independently approved ordinary-service catalog.
                219, 99, 49, 138, 151, 219, 34, 75, 165, 10, 212, 81, 114, 28, 102, 4, 179, 60, 1,
                217, 217, 112, 251, 147, 167, 37, 76, 179, 226, 107, 243, 202,
            ]
        );
        let view = shared::build_provenance::BuildProvenanceView::parse(
            &artifact.build_provenance_attestation,
        )
        .unwrap();
        assert_eq!(
            view.payload().package_revision_digest,
            artifact.package_revision_digest
        );
    }

    #[test]
    fn code_and_interface_drift_change_identity() {
        let elf = fixture_elf();
        let signing = SigningKey::from_bytes(&[0x53; 32]);
        let baseline = build_system_root_package_artifact(
            &elf,
            policy(),
            provenance(&signing, b"flags exact"),
        )
        .unwrap()
        .package_revision_digest;

        let mut changed_code = elf.clone();
        changed_code[0x1000] ^= 1;
        assert_ne!(
            build_system_root_package_artifact(
                &changed_code,
                policy(),
                provenance(&signing, b"flags exact"),
            )
            .unwrap()
            .package_revision_digest,
            baseline
        );

        let mut changed_interface = policy();
        changed_interface.ready_contract_digest = [0x53; 32];
        assert_ne!(
            build_system_root_package_artifact(
                &elf,
                changed_interface,
                provenance(&signing, b"flags exact"),
            )
            .unwrap()
            .package_revision_digest,
            baseline
        );
    }

    #[test]
    fn build_history_changes_attestation_without_changing_package_revision() {
        let elf = fixture_elf();
        let signing = SigningKey::from_bytes(&[0x53; 32]);
        let baseline = build_system_root_package_artifact(
            &elf,
            policy(),
            provenance(&signing, b"flags exact"),
        )
        .unwrap();
        let changed = build_system_root_package_artifact(
            &elf,
            policy(),
            provenance(&signing, b"different flags"),
        )
        .unwrap();
        assert_eq!(
            changed.package_revision_digest,
            baseline.package_revision_digest
        );
        assert_eq!(changed.plan, baseline.plan);
        assert_eq!(changed.image, baseline.image);
        assert_ne!(
            changed.build_provenance_attestation,
            baseline.build_provenance_attestation
        );
    }

    #[test]
    fn deployment_policy_does_not_change_package_identity() {
        let elf = fixture_elf();
        let signing = SigningKey::from_bytes(&[0x53; 32]);
        let baseline = build_system_root_package_artifact(
            &elf,
            policy(),
            provenance(&signing, b"flags exact"),
        )
        .unwrap();
        let mut deployment = policy();
        deployment.root_image_bytes_object = 9;
        deployment.stack_bytes = 128 * 1024;
        let changed = build_system_root_package_artifact(
            &elf,
            deployment,
            provenance(&signing, b"flags exact"),
        )
        .unwrap();
        assert_eq!(
            changed.package_revision_digest,
            baseline.package_revision_digest
        );
        assert_ne!(changed.plan, baseline.plan);
    }

    #[test]
    fn empty_build_and_zero_ready_fail_closed() {
        let elf = fixture_elf();
        let signing = SigningKey::from_bytes(&[0x53; 32]);
        let mut empty_build = provenance(&signing, b"flags exact");
        empty_build.native_build.compiler = b"";
        assert_eq!(
            build_system_root_package_artifact(&elf, policy(), empty_build).unwrap_err(),
            SystemRootPackageBuildError::EmptyBuildContract
        );

        let mut zero_ready = policy();
        zero_ready.ready_contract_digest = [0; 32];
        assert_eq!(
            build_system_root_package_artifact(
                &elf,
                zero_ready,
                provenance(&signing, b"flags exact"),
            )
            .unwrap_err(),
            SystemRootPackageBuildError::InvalidReadyContract
        );

        let mut zero_source = provenance(&signing, b"flags exact");
        zero_source.source_content_digest = [0; 32];
        assert_eq!(
            build_system_root_package_artifact(&elf, policy(), zero_source).unwrap_err(),
            SystemRootPackageBuildError::InvalidProvenance(BuildProvenanceError::ZeroIdentity)
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn program_header(
        elf: &mut [u8],
        index: usize,
        kind: u32,
        flags: u32,
        offset: u64,
        virtual_address: u64,
        file_size: u64,
        memory_size: u64,
    ) {
        let base = ELF_HEADER_BYTES + index * PROGRAM_HEADER_BYTES;
        put_u32(elf, base, kind);
        put_u32(elf, base + 4, flags);
        put_u64(elf, base + 8, offset);
        put_u64(elf, base + 16, virtual_address);
        put_u64(elf, base + 24, virtual_address);
        put_u64(elf, base + 32, file_size);
        put_u64(elf, base + 40, memory_size);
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
