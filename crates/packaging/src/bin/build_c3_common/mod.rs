use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};

use ed25519_dalek::pkcs8::DecodePrivateKey;
use ed25519_dalek::SigningKey;
use packaging::assembler_root::{
    build_assembler_root_artifact, AssemblerRootArtifact, AssemblerRootBuildPolicy,
};
use packaging::c3_system_boot::{
    build_audit_root_artifact, build_c4_block_driver_root_artifact, build_c4_entropy_root_artifact,
    build_c4_mm_root_artifact, build_c4_pm_root_artifact, build_c4_raw_store_root_artifact,
    build_c4_rng_driver_root_artifact, C3SystemRootArtifact, C3SystemRootBuildPolicy,
};
use packaging::credential_root::{
    build_credential_root_artifact, CredentialRootArtifact, CredentialRootBuildPolicy,
};
use packaging::entropy_root::{EntropyRootArtifact, EntropyRootBuildPolicy};
use packaging::identity_root::{
    build_identity_root_artifact, IdentityRootArtifact, IdentityRootBuildPolicy,
};
use packaging::package_root::{
    build_package_root_artifact, PackageRootArtifact, PackageRootBuildPolicy,
};
use packaging::system_root_package::{NativeBuildContract, SystemRootBuildProvenance};

pub(crate) const MACHINE_ROOT_USAGE: &str =
    "--pm-elf PATH --mm-elf PATH --audit-elf PATH --block-elf PATH \
--rng-elf PATH --raw-store-elf PATH --entropy-elf PATH --stack-bytes BYTES \
--package-elf PATH --identity-elf PATH --credential-elf PATH --assembler-elf PATH \
--system-workspace-id ID --workspace-generation N --identity-policy-revision N \
--charge-policy-revision N --compiler-contract TEXT --target-spec PATH --cargo-contract TEXT \
--ordinary-codegen-contract TEXT --ordinary-linker-script PATH \
--audit-codegen-contract TEXT --audit-linker-script PATH \
--driver-codegen-contract TEXT --driver-linker-script PATH \
--raw-codegen-contract TEXT --raw-linker-script PATH \
--entropy-codegen-contract TEXT --entropy-linker-script PATH \
--package-codegen-contract TEXT --package-linker-script PATH \
--identity-codegen-contract TEXT --identity-linker-script PATH \
--credential-codegen-contract TEXT --credential-linker-script PATH \
--assembler-codegen-contract TEXT --assembler-linker-script PATH \
--source-revision-digest HEX32 --source-content-digest HEX32 \
--build-environment-digest HEX32 --builder-identity HEX32 \
--provenance-signing-key PKCS8.der";

const C3_OBJECTS_PER_ROOT: u32 = 4;
const PM_ROOT_INDEX: u32 = 0;
const MM_ROOT_INDEX: u32 = 1;
const AUDIT_ROOT_INDEX: u32 = 2;
const BLOCK_ROOT_INDEX: u32 = 3;
const RNG_ROOT_INDEX: u32 = 4;
const RAW_STORE_ROOT_INDEX: u32 = 5;
const ENTROPY_ROOT_INDEX: u32 = 6;
const PACKAGE_ROOT_INDEX: u32 = 7;
const IDENTITY_ROOT_INDEX: u32 = 8;
const CREDENTIAL_ROOT_INDEX: u32 = 9;
const ASSEMBLER_ROOT_INDEX: u32 = 10;

pub(crate) type ArgumentMap = BTreeMap<String, OsString>;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct MachineRootArguments {
    pub(crate) pm_elf: PathBuf,
    pub(crate) mm_elf: PathBuf,
    pub(crate) audit_elf: PathBuf,
    pub(crate) block_elf: PathBuf,
    pub(crate) rng_elf: PathBuf,
    pub(crate) raw_store_elf: PathBuf,
    pub(crate) entropy_elf: PathBuf,
    pub(crate) package_elf: PathBuf,
    pub(crate) identity_elf: PathBuf,
    pub(crate) credential_elf: PathBuf,
    pub(crate) assembler_elf: PathBuf,
    pub(crate) stack_bytes: u64,
    pub(crate) system_workspace_id: u64,
    pub(crate) workspace_generation: u32,
    pub(crate) identity_policy_revision: u32,
    pub(crate) charge_policy_revision: u32,
    compiler_contract: String,
    target_spec: PathBuf,
    cargo_contract: String,
    ordinary_build: BuildClassArguments,
    audit_build: BuildClassArguments,
    driver_build: BuildClassArguments,
    raw_build: BuildClassArguments,
    entropy_build: BuildClassArguments,
    package_build: BuildClassArguments,
    identity_build: BuildClassArguments,
    credential_build: BuildClassArguments,
    assembler_build: BuildClassArguments,
    source_revision_digest: [u8; 32],
    source_content_digest: [u8; 32],
    build_environment_digest: [u8; 32],
    builder_identity: [u8; 32],
    provenance_signing_key: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
struct BuildClassArguments {
    codegen_contract: String,
    linker_script: PathBuf,
}

pub(crate) struct MachineRootArtifacts {
    pub(crate) pm: C3SystemRootArtifact,
    pub(crate) mm: C3SystemRootArtifact,
    pub(crate) audit: C3SystemRootArtifact,
    pub(crate) block: C3SystemRootArtifact,
    pub(crate) rng: C3SystemRootArtifact,
    pub(crate) raw_store: C3SystemRootArtifact,
    pub(crate) entropy: EntropyRootArtifact,
    pub(crate) package: PackageRootArtifact,
    pub(crate) identity: IdentityRootArtifact,
    pub(crate) credential: CredentialRootArtifact,
    pub(crate) assembler: AssemblerRootArtifact,
}

impl MachineRootArguments {
    pub(crate) fn take_from(arguments: &mut ArgumentMap) -> Result<Self, String> {
        Ok(Self {
            pm_elf: take_path(arguments, "--pm-elf")?,
            mm_elf: take_path(arguments, "--mm-elf")?,
            audit_elf: take_path(arguments, "--audit-elf")?,
            block_elf: take_path(arguments, "--block-elf")?,
            rng_elf: take_path(arguments, "--rng-elf")?,
            raw_store_elf: take_path(arguments, "--raw-store-elf")?,
            entropy_elf: take_path(arguments, "--entropy-elf")?,
            package_elf: take_path(arguments, "--package-elf")?,
            identity_elf: take_path(arguments, "--identity-elf")?,
            credential_elf: take_path(arguments, "--credential-elf")?,
            assembler_elf: take_path(arguments, "--assembler-elf")?,
            stack_bytes: take_u64(arguments, "--stack-bytes", "stack bytes")?,
            system_workspace_id: take_nonzero_u64(
                arguments,
                "--system-workspace-id",
                "system workspace id",
            )?,
            workspace_generation: take_nonzero_u32(
                arguments,
                "--workspace-generation",
                "workspace generation",
            )?,
            identity_policy_revision: take_nonzero_u32(
                arguments,
                "--identity-policy-revision",
                "identity policy revision",
            )?,
            charge_policy_revision: take_nonzero_u32(
                arguments,
                "--charge-policy-revision",
                "charge policy revision",
            )?,
            compiler_contract: take_nonempty_text(
                arguments,
                "--compiler-contract",
                "compiler contract",
            )?,
            target_spec: take_path(arguments, "--target-spec")?,
            cargo_contract: take_nonempty_text(arguments, "--cargo-contract", "Cargo contract")?,
            ordinary_build: BuildClassArguments {
                codegen_contract: take_nonempty_text(
                    arguments,
                    "--ordinary-codegen-contract",
                    "ordinary codegen contract",
                )?,
                linker_script: take_path(arguments, "--ordinary-linker-script")?,
            },
            audit_build: BuildClassArguments {
                codegen_contract: take_nonempty_text(
                    arguments,
                    "--audit-codegen-contract",
                    "audit codegen contract",
                )?,
                linker_script: take_path(arguments, "--audit-linker-script")?,
            },
            driver_build: BuildClassArguments {
                codegen_contract: take_nonempty_text(
                    arguments,
                    "--driver-codegen-contract",
                    "driver codegen contract",
                )?,
                linker_script: take_path(arguments, "--driver-linker-script")?,
            },
            raw_build: BuildClassArguments {
                codegen_contract: take_nonempty_text(
                    arguments,
                    "--raw-codegen-contract",
                    "raw codegen contract",
                )?,
                linker_script: take_path(arguments, "--raw-linker-script")?,
            },
            entropy_build: BuildClassArguments {
                codegen_contract: take_nonempty_text(
                    arguments,
                    "--entropy-codegen-contract",
                    "entropy codegen contract",
                )?,
                linker_script: take_path(arguments, "--entropy-linker-script")?,
            },
            package_build: BuildClassArguments {
                codegen_contract: take_nonempty_text(
                    arguments,
                    "--package-codegen-contract",
                    "package codegen contract",
                )?,
                linker_script: take_path(arguments, "--package-linker-script")?,
            },
            identity_build: BuildClassArguments {
                codegen_contract: take_nonempty_text(
                    arguments,
                    "--identity-codegen-contract",
                    "identity codegen contract",
                )?,
                linker_script: take_path(arguments, "--identity-linker-script")?,
            },
            credential_build: BuildClassArguments {
                codegen_contract: take_nonempty_text(
                    arguments,
                    "--credential-codegen-contract",
                    "credential codegen contract",
                )?,
                linker_script: take_path(arguments, "--credential-linker-script")?,
            },
            assembler_build: BuildClassArguments {
                codegen_contract: take_nonempty_text(
                    arguments,
                    "--assembler-codegen-contract",
                    "assembler codegen contract",
                )?,
                linker_script: take_path(arguments, "--assembler-linker-script")?,
            },
            source_revision_digest: take_digest(
                arguments,
                "--source-revision-digest",
                "source revision digest",
            )?,
            source_content_digest: take_digest(
                arguments,
                "--source-content-digest",
                "source content digest",
            )?,
            build_environment_digest: take_digest(
                arguments,
                "--build-environment-digest",
                "build environment digest",
            )?,
            builder_identity: take_digest(arguments, "--builder-identity", "builder identity")?,
            provenance_signing_key: take_path(arguments, "--provenance-signing-key")?,
        })
    }

    fn root_policy(&self, root_index: u32) -> C3SystemRootBuildPolicy {
        C3SystemRootBuildPolicy {
            root_image_bytes_object: root_image_object_index(root_index),
            stack_bytes: self.stack_bytes,
            system_workspace_id: self.system_workspace_id,
            workspace_generation: self.workspace_generation,
            identity_policy_revision: self.identity_policy_revision,
            charge_policy_revision: self.charge_policy_revision,
        }
    }

    fn entropy_policy(&self) -> EntropyRootBuildPolicy {
        EntropyRootBuildPolicy {
            root_image_bytes_object: root_image_object_index(ENTROPY_ROOT_INDEX),
            stack_bytes: self.stack_bytes,
            system_workspace_id: self.system_workspace_id,
            workspace_generation: self.workspace_generation,
            identity_policy_revision: self.identity_policy_revision,
            charge_policy_revision: self.charge_policy_revision,
        }
    }

    fn package_policy(&self) -> PackageRootBuildPolicy {
        PackageRootBuildPolicy {
            root_image_bytes_object: root_image_object_index(PACKAGE_ROOT_INDEX),
            stack_bytes: self.stack_bytes,
            system_workspace_id: self.system_workspace_id,
            workspace_generation: self.workspace_generation,
            identity_policy_revision: self.identity_policy_revision,
            charge_policy_revision: self.charge_policy_revision,
        }
    }

    fn identity_policy(&self) -> IdentityRootBuildPolicy {
        IdentityRootBuildPolicy {
            root_image_bytes_object: root_image_object_index(IDENTITY_ROOT_INDEX),
            stack_bytes: self.stack_bytes,
            system_workspace_id: self.system_workspace_id,
            workspace_generation: self.workspace_generation,
            identity_policy_revision: self.identity_policy_revision,
            charge_policy_revision: self.charge_policy_revision,
        }
    }

    fn credential_policy(&self) -> CredentialRootBuildPolicy {
        CredentialRootBuildPolicy {
            root_image_bytes_object: root_image_object_index(CREDENTIAL_ROOT_INDEX),
            stack_bytes: self.stack_bytes,
            system_workspace_id: self.system_workspace_id,
            workspace_generation: self.workspace_generation,
            identity_policy_revision: self.identity_policy_revision,
            charge_policy_revision: self.charge_policy_revision,
        }
    }

    fn assembler_policy(&self) -> AssemblerRootBuildPolicy {
        AssemblerRootBuildPolicy {
            root_image_bytes_object: root_image_object_index(ASSEMBLER_ROOT_INDEX),
            stack_bytes: self.stack_bytes,
            system_workspace_id: self.system_workspace_id,
            workspace_generation: self.workspace_generation,
            identity_policy_revision: self.identity_policy_revision,
            charge_policy_revision: self.charge_policy_revision,
        }
    }

    fn provenance<'a>(
        &'a self,
        signing_key: &'a SigningKey,
        target_spec: &'a [u8],
        codegen_contract: &'a str,
        linker_script: &'a [u8],
    ) -> SystemRootBuildProvenance<'a> {
        SystemRootBuildProvenance {
            source_revision_digest: self.source_revision_digest,
            source_content_digest: self.source_content_digest,
            native_build: NativeBuildContract {
                compiler: self.compiler_contract.as_bytes(),
                target_spec,
                cargo: self.cargo_contract.as_bytes(),
                codegen: codegen_contract.as_bytes(),
                linker_script,
            },
            build_environment_digest: self.build_environment_digest,
            builder_identity: self.builder_identity,
            trust_policy_epoch: packaging::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
            signing_key,
        }
    }
}

pub(crate) fn build_machine_root_artifacts(
    arguments: &MachineRootArguments,
) -> Result<MachineRootArtifacts, String> {
    let pm_elf = read_file(&arguments.pm_elf, "PM ELF")?;
    let mm_elf = read_file(&arguments.mm_elf, "MM ELF")?;
    let audit_elf = read_file(&arguments.audit_elf, "Audit ELF")?;
    let block_elf = read_file(&arguments.block_elf, "block-driver ELF")?;
    let rng_elf = read_file(&arguments.rng_elf, "RNG-driver ELF")?;
    let raw_store_elf = read_file(&arguments.raw_store_elf, "raw-store ELF")?;
    let entropy_elf = read_file(&arguments.entropy_elf, "entropy ELF")?;
    let package_elf = read_file(&arguments.package_elf, "package ELF")?;
    let identity_elf = read_file(&arguments.identity_elf, "identity ELF")?;
    let credential_elf = read_file(&arguments.credential_elf, "credential ELF")?;
    let assembler_elf = read_file(&arguments.assembler_elf, "assembler ELF")?;

    let target_spec = read_file(&arguments.target_spec, "Native target spec")?;
    let ordinary_linker_script = read_file(
        &arguments.ordinary_build.linker_script,
        "ordinary linker script",
    )?;
    let driver_linker_script = read_file(
        &arguments.driver_build.linker_script,
        "driver linker script",
    )?;
    let audit_linker_script =
        read_file(&arguments.audit_build.linker_script, "audit linker script")?;
    let raw_linker_script = read_file(&arguments.raw_build.linker_script, "raw linker script")?;
    let entropy_linker_script = read_file(
        &arguments.entropy_build.linker_script,
        "entropy linker script",
    )?;
    let package_linker_script = read_file(
        &arguments.package_build.linker_script,
        "package linker script",
    )?;
    let identity_linker_script = read_file(
        &arguments.identity_build.linker_script,
        "identity linker script",
    )?;
    let credential_linker_script = read_file(
        &arguments.credential_build.linker_script,
        "credential linker script",
    )?;
    let assembler_linker_script = read_file(
        &arguments.assembler_build.linker_script,
        "assembler linker script",
    )?;
    let signing_key_der = read_file(&arguments.provenance_signing_key, "provenance signing key")?;
    let signing_key = SigningKey::from_pkcs8_der(&signing_key_der)
        .map_err(|_| "provenance signing key is not canonical Ed25519 PKCS#8 DER".to_owned())?;
    if !packaging::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS
        .iter()
        .any(|key| key.public_key() == signing_key.verifying_key().to_bytes())
    {
        return Err("provenance signing key is not in the compiled machine roster".to_owned());
    }

    let pm = build_c4_pm_root_artifact(
        &pm_elf,
        arguments.root_policy(PM_ROOT_INDEX),
        arguments.provenance(
            &signing_key,
            &target_spec,
            &arguments.ordinary_build.codegen_contract,
            &ordinary_linker_script,
        ),
    )
    .map_err(|error| format!("PM root artifact rejected: {error:?}"))?;
    let mm = build_c4_mm_root_artifact(
        &mm_elf,
        arguments.root_policy(MM_ROOT_INDEX),
        arguments.provenance(
            &signing_key,
            &target_spec,
            &arguments.ordinary_build.codegen_contract,
            &ordinary_linker_script,
        ),
        packaging::qemu_virt_m1_c3::bootstrap_catalog_binding(),
        &packaging::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
        None,
    )
    .map_err(|error| format!("MM root artifact rejected: {error:?}"))?;
    let audit = build_audit_root_artifact(
        &audit_elf,
        arguments.root_policy(AUDIT_ROOT_INDEX),
        arguments.provenance(
            &signing_key,
            &target_spec,
            &arguments.audit_build.codegen_contract,
            &audit_linker_script,
        ),
    )
    .map_err(|error| format!("Audit root artifact rejected: {error:?}"))?;
    let block = build_c4_block_driver_root_artifact(
        &block_elf,
        arguments.root_policy(BLOCK_ROOT_INDEX),
        arguments.provenance(
            &signing_key,
            &target_spec,
            &arguments.driver_build.codegen_contract,
            &driver_linker_script,
        ),
    )
    .map_err(|error| format!("block-driver root artifact rejected: {error:?}"))?;
    let rng = build_c4_rng_driver_root_artifact(
        &rng_elf,
        arguments.root_policy(RNG_ROOT_INDEX),
        arguments.provenance(
            &signing_key,
            &target_spec,
            &arguments.driver_build.codegen_contract,
            &driver_linker_script,
        ),
    )
    .map_err(|error| format!("RNG-driver root artifact rejected: {error:?}"))?;
    let raw_store = build_c4_raw_store_root_artifact(
        &raw_store_elf,
        arguments.root_policy(RAW_STORE_ROOT_INDEX),
        arguments.provenance(
            &signing_key,
            &target_spec,
            &arguments.raw_build.codegen_contract,
            &raw_linker_script,
        ),
    )
    .map_err(|error| format!("raw-store root artifact rejected: {error:?}"))?;
    let entropy = build_c4_entropy_root_artifact(
        &entropy_elf,
        arguments.entropy_policy(),
        arguments.provenance(
            &signing_key,
            &target_spec,
            &arguments.entropy_build.codegen_contract,
            &entropy_linker_script,
        ),
    )
    .map_err(|error| format!("entropy root artifact rejected: {error:?}"))?;

    let catalog = packaging::qemu_virt_m1_c3::bootstrap_catalog_binding();
    let package = build_package_root_artifact(
        &package_elf,
        arguments.package_policy(),
        arguments.provenance(
            &signing_key,
            &target_spec,
            &arguments.package_build.codegen_contract,
            &package_linker_script,
        ),
        catalog,
        &packaging::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
    )
    .map_err(|error| format!("package root artifact rejected: {error:?}"))?;
    let identity = build_identity_root_artifact(
        &identity_elf,
        arguments.identity_policy(),
        arguments.provenance(
            &signing_key,
            &target_spec,
            &arguments.identity_build.codegen_contract,
            &identity_linker_script,
        ),
    )
    .map_err(|error| format!("identity root artifact rejected: {error:?}"))?;
    let credential = build_credential_root_artifact(
        &credential_elf,
        arguments.credential_policy(),
        arguments.provenance(
            &signing_key,
            &target_spec,
            &arguments.credential_build.codegen_contract,
            &credential_linker_script,
        ),
    )
    .map_err(|error| format!("credential root artifact rejected: {error:?}"))?;
    let assembler = build_assembler_root_artifact(
        &assembler_elf,
        arguments.assembler_policy(),
        arguments.provenance(
            &signing_key,
            &target_spec,
            &arguments.assembler_build.codegen_contract,
            &assembler_linker_script,
        ),
        catalog,
        &packaging::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
    )
    .map_err(|error| format!("assembler root artifact rejected: {error:?}"))?;

    Ok(MachineRootArtifacts {
        pm,
        mm,
        audit,
        block,
        rng,
        raw_store,
        entropy,
        package,
        identity,
        credential,
        assembler,
    })
}

pub(crate) fn collect_arguments(
    mut arguments: impl Iterator<Item = OsString>,
) -> Result<ArgumentMap, String> {
    let mut collected = ArgumentMap::new();
    while let Some(flag) = arguments.next() {
        let flag = flag
            .into_string()
            .map_err(|_| "argument name is not UTF-8".to_owned())?;
        let value = arguments
            .next()
            .ok_or_else(|| format!("missing value for {flag}"))?;
        if collected.insert(flag.clone(), value).is_some() {
            return Err(format!("duplicate {flag}"));
        }
    }
    Ok(collected)
}

pub(crate) fn take_path(arguments: &mut ArgumentMap, flag: &str) -> Result<PathBuf, String> {
    arguments
        .remove(flag)
        .map(PathBuf::from)
        .ok_or_else(|| format!("missing {flag}"))
}

pub(crate) fn take_u64(arguments: &mut ArgumentMap, flag: &str, name: &str) -> Result<u64, String> {
    let value = take_value(arguments, flag)?;
    parse_u64(&value, name)
}

pub(crate) fn take_nonzero_u64(
    arguments: &mut ArgumentMap,
    flag: &str,
    name: &str,
) -> Result<u64, String> {
    let value = take_u64(arguments, flag, name)?;
    if value == 0 {
        Err(format!("{name} must be nonzero"))
    } else {
        Ok(value)
    }
}

pub(crate) fn reject_unknown(arguments: &ArgumentMap) -> Result<(), String> {
    if let Some(flag) = arguments.keys().next() {
        Err(format!("unknown argument {flag}"))
    } else {
        Ok(())
    }
}

fn take_nonzero_u32(arguments: &mut ArgumentMap, flag: &str, name: &str) -> Result<u32, String> {
    let value = parse_u32(&take_value(arguments, flag)?, name)?;
    if value == 0 {
        Err(format!("{name} must be nonzero"))
    } else {
        Ok(value)
    }
}

fn take_nonempty_text(
    arguments: &mut ArgumentMap,
    flag: &str,
    name: &str,
) -> Result<String, String> {
    let text = take_value(arguments, flag)?
        .into_string()
        .map_err(|_| format!("{name} is not UTF-8"))?;
    if text.is_empty() {
        Err(format!("{name} must be nonempty"))
    } else {
        Ok(text)
    }
}

fn take_digest(arguments: &mut ArgumentMap, flag: &str, name: &str) -> Result<[u8; 32], String> {
    parse_digest(&take_value(arguments, flag)?, name)
}

fn take_value(arguments: &mut ArgumentMap, flag: &str) -> Result<OsString, String> {
    arguments
        .remove(flag)
        .ok_or_else(|| format!("missing {flag}"))
}

fn parse_u32(value: &OsStr, name: &str) -> Result<u32, String> {
    value
        .to_str()
        .ok_or_else(|| format!("{name} is not UTF-8"))?
        .parse()
        .map_err(|_| format!("invalid {name}"))
}

fn parse_u64(value: &OsStr, name: &str) -> Result<u64, String> {
    value
        .to_str()
        .ok_or_else(|| format!("{name} is not UTF-8"))?
        .parse()
        .map_err(|_| format!("invalid {name}"))
}

fn parse_digest(value: &OsStr, name: &str) -> Result<[u8; 32], String> {
    let text = value
        .to_str()
        .ok_or_else(|| format!("{name} is not UTF-8"))?;
    if text.len() != 64 {
        return Err(format!("{name} must be exactly 64 hexadecimal characters"));
    }
    let mut digest = [0u8; 32];
    for (index, pair) in text.as_bytes().chunks_exact(2).enumerate() {
        digest[index] = (hex_nibble(pair[0], name)? << 4) | hex_nibble(pair[1], name)?;
    }
    if digest == [0; 32] {
        return Err(format!("{name} must be nonzero"));
    }
    Ok(digest)
}

fn hex_nibble(byte: u8, name: &str) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(format!("{name} must be hexadecimal")),
    }
}

pub(crate) fn read_file(path: &Path, name: &str) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("cannot read {} {}: {error}", name, path.display()))
}

const fn root_image_object_index(root_index: u32) -> u32 {
    C3_OBJECTS_PER_ROOT * root_index + 3
}

// Exact ordinary test input selected by the checked QEMU machine catalog. These are complete
// signed Native packages; the original provisioner rechecks their content and current policy.
// They are host authoring inputs, never embedded in a SYSTEM executable or a fallback source.
pub(crate) fn bootstrap_packages() -> [packaging::bootstrap_provision::Package<'static>; 2] {
    macro_rules! content {
        ($name:literal) => {
            include_bytes!(concat!("../../../tests/fixtures/native-content/", $name)).as_slice()
        };
    }
    macro_rules! proof {
        ($name:literal) => {
            include_bytes!(concat!("../../../tests/fixtures/native-provenance/", $name)).as_slice()
        };
    }
    const PACKAGES: [packaging::bootstrap_provision::Package<'static>; 2] = [
        packaging::bootstrap_provision::Package {
            manifest: content!("consumer.manifest"),
            objects: &[
                content!("answer.contract"),
                content!("consumer.elf"),
                content!("consumer.entry-contract"),
            ],
            attestations: &[proof!("consumer.provenance")],
        },
        packaging::bootstrap_provision::Package {
            manifest: content!("provider1.manifest"),
            objects: &[content!("answer.contract"), content!("provider1.elf")],
            attestations: &[proof!("provider1.provenance")],
        },
    ];
    PACKAGES
}

#[cfg(test)]
pub(crate) fn valid_test_arguments() -> Vec<OsString> {
    [
        "--pm-elf",
        "pm.elf",
        "--mm-elf",
        "mm.elf",
        "--audit-elf",
        "audit.elf",
        "--block-elf",
        "block.elf",
        "--rng-elf",
        "rng.elf",
        "--raw-store-elf",
        "raw-store.elf",
        "--entropy-elf",
        "entropy.elf",
        "--package-elf",
        "package.elf",
        "--identity-elf",
        "identity.elf",
        "--credential-elf",
        "credential.elf",
        "--assembler-elf",
        "assembler.elf",
        "--stack-bytes",
        "65536",
        "--system-workspace-id",
        "9",
        "--workspace-generation",
        "7",
        "--identity-policy-revision",
        "2",
        "--charge-policy-revision",
        "3",
        "--compiler-contract",
        "rustc exact",
        "--target-spec",
        "targets/scriptos-rv64.json",
        "--cargo-contract",
        "cargo exact",
        "--ordinary-codegen-contract",
        "ordinary codegen exact",
        "--ordinary-linker-script",
        "ordinary.ld",
        "--audit-codegen-contract",
        "audit codegen exact",
        "--audit-linker-script",
        "audit.ld",
        "--driver-codegen-contract",
        "driver codegen exact",
        "--driver-linker-script",
        "driver.ld",
        "--raw-codegen-contract",
        "raw codegen exact",
        "--raw-linker-script",
        "raw.ld",
        "--entropy-codegen-contract",
        "entropy codegen exact",
        "--entropy-linker-script",
        "entropy.ld",
        "--package-codegen-contract",
        "package codegen exact",
        "--package-linker-script",
        "package.ld",
        "--identity-codegen-contract",
        "identity codegen exact",
        "--identity-linker-script",
        "identity.ld",
        "--credential-codegen-contract",
        "credential codegen exact",
        "--credential-linker-script",
        "credential.ld",
        "--assembler-codegen-contract",
        "assembler codegen exact",
        "--assembler-linker-script",
        "assembler.ld",
        "--source-revision-digest",
        "1123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "--source-content-digest",
        "2123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "--build-environment-digest",
        "3123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "--builder-identity",
        "4123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "--provenance-signing-key",
        "provenance-key.der",
    ]
    .into_iter()
    .map(OsString::from)
    .collect()
}
