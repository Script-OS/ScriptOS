//! Canonical PackageRevision production for closed-world Native SYSTEM roots.
//!
//! Root role, generation, object ordinal, stack sizing and grants are deployment policy and are
//! intentionally absent from the package identity. The producer binds immutable package content,
//! executable interfaces, the exact Native build contract and runtime PackageRevision dependencies,
//! then feeds the derived identity to the authority-free root ELF converter.

use shared::{
    boot_root::{ROOT_LOADER_POLICY_REVISION, ROOT_STARTUP_ABI_REVISION},
    kernel_abi::{TrapAbiClass, KERNEL_ABI_REVISION},
    startup_abi::EntryContractId,
};

use crate::root_elf::{
    build_root_elf_artifact, RootElfArtifact, RootElfBuildError, RootElfBuildPolicy,
};

const NATIVE_BUILD_CONTRACT_DOMAIN: &[u8] = b"ScriptOS Native Build Contract v1\0";
const SYSTEM_ROOT_PACKAGE_REVISION_DOMAIN: &[u8] = b"ScriptOS SYSTEM Root PackageRevision v1\0";
pub const MAX_SYSTEM_ROOT_PACKAGE_DEPENDENCIES: usize = 9;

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

/// One exact runtime dependency binding from the package manifest.
///
/// `slot` is the stable, nonzero DependencySlotId local to this package, not a package-list index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemRootPackageDependency {
    pub slot: u32,
    pub package_revision_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemRootPackagePolicy<'a> {
    pub root_image_bytes_object: u32,
    pub stack_bytes: u64,
    pub entry_contract: EntryContractId,
    pub ready_contract_digest: [u8; 32],
    pub native_build: NativeBuildContract<'a>,
    /// Exact runtime dependency bindings sorted by strictly increasing DependencySlotId.
    pub dependencies: &'a [SystemRootPackageDependency],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemRootPackageArtifact {
    pub package_revision_digest: [u8; 32],
    pub plan: Vec<u8>,
    pub image: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SystemRootPackageBuildError {
    EmptyBuildContract,
    InvalidReadyContract,
    InvalidDependencySet,
    SizeOverflow,
    Root(RootElfBuildError),
}

impl From<RootElfBuildError> for SystemRootPackageBuildError {
    fn from(error: RootElfBuildError) -> Self {
        Self::Root(error)
    }
}

/// Build one SYSTEM root package and its derived signed-bundle objects in a single identity chain.
pub fn build_system_root_package_artifact(
    elf: &[u8],
    policy: SystemRootPackagePolicy<'_>,
) -> Result<SystemRootPackageArtifact, SystemRootPackageBuildError> {
    let native_build_contract_digest = native_build_contract_digest(policy.native_build)?;
    let package_revision_digest = system_root_package_revision_digest(
        elf,
        native_build_contract_digest,
        policy.entry_contract,
        policy.ready_contract_digest,
        policy.dependencies,
    )?;
    let RootElfArtifact { plan, image } = build_root_elf_artifact(
        elf,
        RootElfBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            package_revision_digest,
            entry_contract: policy.entry_contract,
        },
    )?;
    Ok(SystemRootPackageArtifact {
        package_revision_digest,
        plan,
        image,
    })
}

pub fn native_build_contract_digest(
    contract: NativeBuildContract<'_>,
) -> Result<[u8; 32], SystemRootPackageBuildError> {
    if contract.compiler.is_empty()
        || contract.target_spec.is_empty()
        || contract.cargo.is_empty()
        || contract.codegen.is_empty()
        || contract.linker_script.is_empty()
    {
        return Err(SystemRootPackageBuildError::EmptyBuildContract);
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(NATIVE_BUILD_CONTRACT_DOMAIN);
    hash_bytes(&mut hasher, contract.compiler)?;
    hash_bytes(&mut hasher, contract.target_spec)?;
    hash_bytes(&mut hasher, contract.cargo)?;
    hash_bytes(&mut hasher, contract.codegen)?;
    hash_bytes(&mut hasher, contract.linker_script)?;
    Ok(*hasher.finalize().as_bytes())
}

pub fn system_root_package_revision_digest(
    elf: &[u8],
    native_build_contract_digest: [u8; 32],
    entry_contract: EntryContractId,
    ready_contract_digest: [u8; 32],
    dependencies: &[SystemRootPackageDependency],
) -> Result<[u8; 32], SystemRootPackageBuildError> {
    if ready_contract_digest == [0; 32] {
        return Err(SystemRootPackageBuildError::InvalidReadyContract);
    }
    if dependencies.len() > MAX_SYSTEM_ROOT_PACKAGE_DEPENDENCIES
        || dependencies
            .iter()
            .any(|dependency| dependency.slot == 0 || dependency.package_revision_digest == [0; 32])
        || dependencies
            .windows(2)
            .any(|pair| pair[0].slot >= pair[1].slot)
    {
        return Err(SystemRootPackageBuildError::InvalidDependencySet);
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(SYSTEM_ROOT_PACKAGE_REVISION_DOMAIN);
    hasher.update(&KERNEL_ABI_REVISION.to_le_bytes());
    hasher.update(&(TrapAbiClass::ScriptOsNative as u32).to_le_bytes());
    hasher.update(&ROOT_STARTUP_ABI_REVISION.to_le_bytes());
    hasher.update(&ROOT_LOADER_POLICY_REVISION.to_le_bytes());
    hasher.update(&entry_contract.bytes());
    hasher.update(&ready_contract_digest);
    hasher.update(&native_build_contract_digest);
    let dependency_count =
        u32::try_from(dependencies.len()).map_err(|_| SystemRootPackageBuildError::SizeOverflow)?;
    hasher.update(&dependency_count.to_le_bytes());
    for dependency in dependencies {
        hasher.update(&dependency.slot.to_le_bytes());
        hasher.update(&dependency.package_revision_digest);
    }
    hash_bytes(&mut hasher, elf)?;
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

    fn policy<'a>(dependencies: &'a [SystemRootPackageDependency]) -> SystemRootPackagePolicy<'a> {
        SystemRootPackagePolicy {
            root_image_bytes_object: 3,
            stack_bytes: 64 * 1024,
            entry_contract: EntryContractId::new([0xC3; 16]).unwrap(),
            ready_contract_digest: [0x52; 32],
            native_build: NativeBuildContract {
                compiler: b"rustc exact",
                target_spec: b"target exact",
                cargo: b"cargo exact",
                codegen: b"flags exact",
                linker_script: b"link exact",
            },
            dependencies,
        }
    }

    #[test]
    fn package_identity_is_written_into_the_derived_root_plan() {
        let artifact = build_system_root_package_artifact(&fixture_elf(), policy(&[])).unwrap();
        let plan = shared::boot_root::RootImagePlanView::parse(&artifact.plan).unwrap();
        assert_eq!(
            plan.header().package_revision_digest,
            artifact.package_revision_digest
        );
        assert_ne!(artifact.package_revision_digest, [0; 32]);
        assert_eq!(
            artifact.package_revision_digest,
            [
                30, 101, 238, 229, 167, 65, 254, 157, 15, 63, 173, 131, 38, 103, 143, 235, 246,
                210, 74, 248, 99, 29, 159, 137, 181, 118, 117, 197, 165, 153, 8, 1,
            ]
        );
    }

    #[test]
    fn code_interface_build_and_dependency_drift_change_identity() {
        let elf = fixture_elf();
        let baseline = build_system_root_package_artifact(&elf, policy(&[]))
            .unwrap()
            .package_revision_digest;

        let mut changed_code = elf.clone();
        changed_code[0x1000] ^= 1;
        assert_ne!(
            build_system_root_package_artifact(&changed_code, policy(&[]))
                .unwrap()
                .package_revision_digest,
            baseline
        );

        let mut changed_interface = policy(&[]);
        changed_interface.ready_contract_digest = [0x53; 32];
        assert_ne!(
            build_system_root_package_artifact(&elf, changed_interface)
                .unwrap()
                .package_revision_digest,
            baseline
        );

        let mut changed_build = policy(&[]);
        changed_build.native_build.codegen = b"different flags";
        assert_ne!(
            build_system_root_package_artifact(&elf, changed_build)
                .unwrap()
                .package_revision_digest,
            baseline
        );

        assert_ne!(
            build_system_root_package_artifact(
                &elf,
                policy(&[SystemRootPackageDependency {
                    slot: 1,
                    package_revision_digest: [0xD1; 32],
                }]),
            )
            .unwrap()
            .package_revision_digest,
            baseline
        );
    }

    #[test]
    fn deployment_policy_does_not_change_package_identity() {
        let elf = fixture_elf();
        let baseline = build_system_root_package_artifact(&elf, policy(&[])).unwrap();
        let mut deployment = policy(&[]);
        deployment.root_image_bytes_object = 9;
        deployment.stack_bytes = 128 * 1024;
        let changed = build_system_root_package_artifact(&elf, deployment).unwrap();
        assert_eq!(
            changed.package_revision_digest,
            baseline.package_revision_digest
        );
        assert_ne!(changed.plan, baseline.plan);
    }

    #[test]
    fn empty_build_zero_ready_and_invalid_dependencies_fail_closed() {
        let elf = fixture_elf();
        let mut empty_build = policy(&[]);
        empty_build.native_build.compiler = b"";
        assert_eq!(
            build_system_root_package_artifact(&elf, empty_build).unwrap_err(),
            SystemRootPackageBuildError::EmptyBuildContract
        );

        let mut zero_ready = policy(&[]);
        zero_ready.ready_contract_digest = [0; 32];
        assert_eq!(
            build_system_root_package_artifact(&elf, zero_ready).unwrap_err(),
            SystemRootPackageBuildError::InvalidReadyContract
        );

        assert_eq!(
            build_system_root_package_artifact(
                &elf,
                policy(&[SystemRootPackageDependency {
                    slot: 1,
                    package_revision_digest: [0; 32],
                }]),
            )
            .unwrap_err(),
            SystemRootPackageBuildError::InvalidDependencySet
        );

        assert_eq!(
            build_system_root_package_artifact(
                &elf,
                policy(&[
                    SystemRootPackageDependency {
                        slot: 2,
                        package_revision_digest: [2; 32],
                    },
                    SystemRootPackageDependency {
                        slot: 1,
                        package_revision_digest: [1; 32],
                    },
                ]),
            )
            .unwrap_err(),
            SystemRootPackageBuildError::InvalidDependencySet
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
