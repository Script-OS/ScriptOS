use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use ed25519_dalek::pkcs8::DecodePrivateKey;
use ed25519_dalek::SigningKey;
use packaging::system_root_package::{
    build_system_root_package_artifact, NativeBuildContract, SystemRootBuildProvenance,
    SystemRootPackageBuildError, SystemRootPackageDependency, SystemRootPackagePolicy,
};
use shared::system_boot::{
    block_driver_ready_contract_digest, mm_ready_contract_digest, pm_ready_contract_digest,
    raw_store_ready_contract_digest, rng_driver_ready_contract_digest, BLOCK_DRIVER_DMA_PAGE_COUNT,
    BLOCK_DRIVER_ENTRY_CONTRACT_ID, C3_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT,
    MM_ENTRY_CONTRACT_ID, PM_ENTRY_CONTRACT_ID, RAW_STORE_BLOCK_BUFFER_PAGE_COUNT,
    RAW_STORE_ENTRY_CONTRACT_ID, RNG_DRIVER_DMA_PAGE_COUNT, RNG_DRIVER_ENTRY_CONTRACT_ID,
};

fn main() {
    if let Err(error) = run() {
        eprintln!("build-system-root-artifact: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let arguments = parse_arguments(env::args_os().skip(1))?;
    if arguments.plan == arguments.image
        || arguments.plan == arguments.provenance
        || arguments.image == arguments.provenance
    {
        return Err("plan, image and provenance outputs must be pairwise distinct".into());
    }
    let elf = fs::read(&arguments.elf)
        .map_err(|error| format!("cannot read {}: {error}", arguments.elf.display()))?;
    let target_spec = fs::read(&arguments.target_spec).map_err(|error| {
        format!(
            "cannot read Native target spec {}: {error}",
            arguments.target_spec.display()
        )
    })?;
    let linker_script = fs::read(&arguments.linker_script).map_err(|error| {
        format!(
            "cannot read Native linker script {}: {error}",
            arguments.linker_script.display()
        )
    })?;
    let signing_key_der = fs::read(&arguments.provenance_signing_key).map_err(|error| {
        format!(
            "cannot read provenance signing key {}: {error}",
            arguments.provenance_signing_key.display()
        )
    })?;
    let signing_key = SigningKey::from_pkcs8_der(&signing_key_der)
        .map_err(|_| "provenance signing key is not canonical Ed25519 PKCS#8 DER")?;
    let artifact = build_system_root_package_artifact(
        &elf,
        SystemRootPackagePolicy {
            root_image_bytes_object: arguments.root_image_object,
            stack_bytes: arguments.stack_bytes,
            entry_contract: arguments.system_root_contract.entry_contract(),
            ready_contract_digest: arguments.system_root_contract.ready_contract_digest(),
            driver_dma_page_count: arguments.system_root_contract.driver_dma_page_count(),
            raw_store_bulk_buffer_page_count: arguments
                .system_root_contract
                .raw_store_bulk_buffer_page_count(),
            raw_store_object_put_staging_page_count: arguments
                .system_root_contract
                .raw_store_object_put_staging_page_count(),
            dependencies: &arguments.dependencies,
        },
        SystemRootBuildProvenance {
            source_revision_digest: arguments.source_revision_digest,
            source_content_digest: arguments.source_content_digest,
            native_build: NativeBuildContract {
                compiler: arguments.compiler_contract.as_bytes(),
                target_spec: &target_spec,
                cargo: arguments.cargo_contract.as_bytes(),
                codegen: arguments.codegen_contract.as_bytes(),
                linker_script: &linker_script,
            },
            build_environment_digest: arguments.build_environment_digest,
            builder_identity: arguments.builder_identity,
            trust_policy_epoch: arguments.provenance_trust_policy_epoch,
            signing_key: &signing_key,
        },
    )
    .map_err(format_build_error)?;

    write_new(&arguments.plan, &artifact.plan)?;
    if let Err(error) = write_new(&arguments.image, &artifact.image) {
        let _ = fs::remove_file(&arguments.plan);
        return Err(error);
    }
    if let Err(error) = write_new(
        &arguments.provenance,
        &artifact.build_provenance_attestation,
    ) {
        let _ = fs::remove_file(&arguments.image);
        let _ = fs::remove_file(&arguments.plan);
        return Err(error);
    }
    println!(
        "SYSTEM root package ready: revision={} plan={} bytes image={} bytes provenance={} bytes driver-dma-mapping={} raw-store-bulk-mappings={} raw-store-staging-mapping={}",
        format_digest(artifact.package_revision_digest),
        artifact.plan.len(),
        artifact.image.len(),
        artifact.build_provenance_attestation.len(),
        artifact
            .driver_dma_mapping_index
            .map_or_else(|| "none".to_owned(), |index| index.to_string()),
        artifact.raw_store_bulk_mapping_indices.map_or_else(
            || "none".to_owned(),
            |indices| format!("{},{}", indices[0], indices[1]),
        ),
        artifact
            .raw_store_object_put_staging_mapping_index
            .map_or_else(|| "none".to_owned(), |index| index.to_string())
    );
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct Arguments {
    elf: PathBuf,
    plan: PathBuf,
    image: PathBuf,
    provenance: PathBuf,
    root_image_object: u32,
    stack_bytes: u64,
    system_root_contract: SystemRootContract,
    compiler_contract: String,
    target_spec: PathBuf,
    cargo_contract: String,
    codegen_contract: String,
    linker_script: PathBuf,
    source_revision_digest: [u8; 32],
    source_content_digest: [u8; 32],
    build_environment_digest: [u8; 32],
    builder_identity: [u8; 32],
    provenance_trust_policy_epoch: u64,
    provenance_signing_key: PathBuf,
    dependencies: Vec<SystemRootPackageDependency>,
}

fn parse_arguments(mut arguments: impl Iterator<Item = OsString>) -> Result<Arguments, String> {
    let mut elf = None;
    let mut plan = None;
    let mut image = None;
    let mut provenance = None;
    let mut root_image_object = None;
    let mut stack_bytes = None;
    let mut system_root_contract = None;
    let mut compiler_contract = None;
    let mut target_spec = None;
    let mut cargo_contract = None;
    let mut codegen_contract = None;
    let mut linker_script = None;
    let mut source_revision_digest = None;
    let mut source_content_digest = None;
    let mut build_environment_digest = None;
    let mut builder_identity = None;
    let mut provenance_trust_policy_epoch = None;
    let mut provenance_signing_key = None;
    let mut dependencies = Vec::new();
    while let Some(flag) = arguments.next() {
        let value = arguments
            .next()
            .ok_or_else(|| format!("missing value for {}", flag.to_string_lossy()))?;
        match flag.to_str() {
            Some("--elf") => set_once(&mut elf, PathBuf::from(value), "--elf")?,
            Some("--plan") => set_once(&mut plan, PathBuf::from(value), "--plan")?,
            Some("--image") => set_once(&mut image, PathBuf::from(value), "--image")?,
            Some("--provenance") => {
                set_once(&mut provenance, PathBuf::from(value), "--provenance")?
            }
            Some("--root-image-object") => set_once(
                &mut root_image_object,
                parse_u32(&value, "root image object")?,
                "--root-image-object",
            )?,
            Some("--stack-bytes") => set_once(
                &mut stack_bytes,
                parse_u64(&value, "stack bytes")?,
                "--stack-bytes",
            )?,
            Some("--system-root-contract") => set_once(
                &mut system_root_contract,
                SystemRootContract::parse(&value)?,
                "--system-root-contract",
            )?,
            Some("--compiler-contract") => set_once(
                &mut compiler_contract,
                parse_nonempty_text(value, "compiler contract")?,
                "--compiler-contract",
            )?,
            Some("--target-spec") => {
                set_once(&mut target_spec, PathBuf::from(value), "--target-spec")?
            }
            Some("--cargo-contract") => set_once(
                &mut cargo_contract,
                parse_nonempty_text(value, "Cargo contract")?,
                "--cargo-contract",
            )?,
            Some("--codegen-contract") => set_once(
                &mut codegen_contract,
                parse_nonempty_text(value, "codegen contract")?,
                "--codegen-contract",
            )?,
            Some("--linker-script") => {
                set_once(&mut linker_script, PathBuf::from(value), "--linker-script")?
            }
            Some("--source-revision-digest") => set_once(
                &mut source_revision_digest,
                parse_digest(&value, "source revision digest")?,
                "--source-revision-digest",
            )?,
            Some("--source-content-digest") => set_once(
                &mut source_content_digest,
                parse_digest(&value, "source content digest")?,
                "--source-content-digest",
            )?,
            Some("--build-environment-digest") => set_once(
                &mut build_environment_digest,
                parse_digest(&value, "build environment digest")?,
                "--build-environment-digest",
            )?,
            Some("--builder-identity") => set_once(
                &mut builder_identity,
                parse_digest(&value, "builder identity")?,
                "--builder-identity",
            )?,
            Some("--provenance-trust-policy-epoch") => set_once(
                &mut provenance_trust_policy_epoch,
                parse_nonzero_u64(&value, "provenance trust policy epoch")?,
                "--provenance-trust-policy-epoch",
            )?,
            Some("--provenance-signing-key") => set_once(
                &mut provenance_signing_key,
                PathBuf::from(value),
                "--provenance-signing-key",
            )?,
            Some("--dependency-binding") => dependencies.push(parse_dependency_binding(&value)?),
            _ => return Err(format!("unknown argument {}", flag.to_string_lossy())),
        }
    }
    Ok(Arguments {
        elf: elf.ok_or("missing --elf")?,
        plan: plan.ok_or("missing --plan")?,
        image: image.ok_or("missing --image")?,
        provenance: provenance.ok_or("missing --provenance")?,
        root_image_object: root_image_object.ok_or("missing --root-image-object")?,
        stack_bytes: stack_bytes.ok_or("missing --stack-bytes")?,
        system_root_contract: system_root_contract.ok_or("missing --system-root-contract")?,
        compiler_contract: compiler_contract.ok_or("missing --compiler-contract")?,
        target_spec: target_spec.ok_or("missing --target-spec")?,
        cargo_contract: cargo_contract.ok_or("missing --cargo-contract")?,
        codegen_contract: codegen_contract.ok_or("missing --codegen-contract")?,
        linker_script: linker_script.ok_or("missing --linker-script")?,
        source_revision_digest: source_revision_digest.ok_or("missing --source-revision-digest")?,
        source_content_digest: source_content_digest.ok_or("missing --source-content-digest")?,
        build_environment_digest: build_environment_digest
            .ok_or("missing --build-environment-digest")?,
        builder_identity: builder_identity.ok_or("missing --builder-identity")?,
        provenance_trust_policy_epoch: provenance_trust_policy_epoch
            .ok_or("missing --provenance-trust-policy-epoch")?,
        provenance_signing_key: provenance_signing_key.ok_or("missing --provenance-signing-key")?,
        dependencies,
    })
}

fn set_once<T>(slot: &mut Option<T>, value: T, flag: &str) -> Result<(), String> {
    if slot.replace(value).is_some() {
        return Err(format!("duplicate {flag}"));
    }
    Ok(())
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

fn parse_nonzero_u64(value: &OsStr, name: &str) -> Result<u64, String> {
    let value = parse_u64(value, name)?;
    if value == 0 {
        Err(format!("{name} must be nonzero"))
    } else {
        Ok(value)
    }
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

fn parse_nonempty_text(value: OsString, name: &str) -> Result<String, String> {
    let text = value
        .into_string()
        .map_err(|_| format!("{name} is not UTF-8"))?;
    if text.is_empty() {
        return Err(format!("{name} must be nonempty"));
    }
    Ok(text)
}

fn parse_dependency_binding(value: &OsStr) -> Result<SystemRootPackageDependency, String> {
    let text = value.to_str().ok_or("dependency binding is not UTF-8")?;
    let (slot, digest) = text
        .split_once(':')
        .ok_or("dependency binding must be <nonzero-slot>:<revision-digest>")?;
    let slot = slot
        .parse::<u32>()
        .map_err(|_| "dependency slot must be an unsigned integer")?;
    if slot == 0 {
        return Err("dependency slot must be nonzero".into());
    }
    Ok(SystemRootPackageDependency {
        slot,
        package_revision_digest: parse_digest(OsStr::new(digest), "dependency revision digest")?,
    })
}

fn hex_nibble(byte: u8, name: &str) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(format!("{name} must be hexadecimal")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SystemRootContract {
    PmV1,
    MmV4,
    BlockV1,
    RngV1,
    RawStoreV1,
}

impl SystemRootContract {
    fn parse(value: &OsStr) -> Result<Self, String> {
        match value.to_str() {
            Some("pm-v1.1") => Ok(Self::PmV1),
            Some("mm-v4.1") => Ok(Self::MmV4),
            Some("block-v1.1") => Ok(Self::BlockV1),
            Some("rng-v1.1") => Ok(Self::RngV1),
            Some("raw-store-v1.1") => Ok(Self::RawStoreV1),
            Some(value) => Err(format!("unknown SYSTEM root contract {value}")),
            None => Err("SYSTEM root contract is not UTF-8".into()),
        }
    }

    fn entry_contract(self) -> shared::startup_abi::EntryContractId {
        match self {
            Self::PmV1 => PM_ENTRY_CONTRACT_ID,
            Self::MmV4 => MM_ENTRY_CONTRACT_ID,
            Self::BlockV1 => BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            Self::RngV1 => RNG_DRIVER_ENTRY_CONTRACT_ID,
            Self::RawStoreV1 => RAW_STORE_ENTRY_CONTRACT_ID,
        }
    }

    fn ready_contract_digest(self) -> [u8; 32] {
        match self {
            Self::PmV1 => pm_ready_contract_digest(),
            Self::MmV4 => mm_ready_contract_digest(),
            Self::BlockV1 => block_driver_ready_contract_digest(),
            Self::RngV1 => rng_driver_ready_contract_digest(),
            Self::RawStoreV1 => raw_store_ready_contract_digest(),
        }
    }

    fn driver_dma_page_count(self) -> Option<u32> {
        match self {
            Self::PmV1 | Self::MmV4 | Self::RawStoreV1 => None,
            Self::BlockV1 => Some(BLOCK_DRIVER_DMA_PAGE_COUNT),
            Self::RngV1 => Some(RNG_DRIVER_DMA_PAGE_COUNT),
        }
    }

    fn raw_store_bulk_buffer_page_count(self) -> Option<u32> {
        match self {
            Self::RawStoreV1 => Some(RAW_STORE_BLOCK_BUFFER_PAGE_COUNT),
            Self::PmV1 | Self::MmV4 | Self::BlockV1 | Self::RngV1 => None,
        }
    }

    fn raw_store_object_put_staging_page_count(self) -> Option<u32> {
        match self {
            Self::RawStoreV1 => Some(C3_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT),
            Self::PmV1 | Self::MmV4 | Self::BlockV1 | Self::RngV1 => None,
        }
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("cannot create {}: {error}", path.display()))?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(format!("cannot write {}: {error}", path.display()));
    }
    Ok(())
}

fn format_digest(digest: [u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(64);
    for byte in digest {
        text.push(HEX[(byte >> 4) as usize] as char);
        text.push(HEX[(byte & 0x0f) as usize] as char);
    }
    text
}

fn format_build_error(error: SystemRootPackageBuildError) -> String {
    format!("SYSTEM root package rejected: {error:?}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_arguments() -> Vec<OsString> {
        [
            "--elf",
            "root.elf",
            "--plan",
            "root.plan",
            "--image",
            "root.image",
            "--provenance",
            "root.provenance",
            "--root-image-object",
            "7",
            "--stack-bytes",
            "65536",
            "--system-root-contract",
            "pm-v1.1",
            "--compiler-contract",
            "rustc exact",
            "--target-spec",
            "targets/scriptos-rv64.json",
            "--cargo-contract",
            "build-std exact",
            "--codegen-contract",
            "rustflags exact",
            "--linker-script",
            "crates/runtime-native/linker.ld",
            "--source-revision-digest",
            "1123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "--source-content-digest",
            "2123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "--build-environment-digest",
            "3123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "--builder-identity",
            "4123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "--provenance-trust-policy-epoch",
            "7",
            "--provenance-signing-key",
            "provenance-key.der",
        ]
        .into_iter()
        .map(OsString::from)
        .collect()
    }

    #[test]
    fn parses_exact_closed_world_inputs() {
        let arguments = parse_arguments(valid_arguments().into_iter()).unwrap();
        assert_eq!(arguments.root_image_object, 7);
        assert_eq!(arguments.stack_bytes, 65536);
        assert_eq!(arguments.system_root_contract, SystemRootContract::PmV1);
        assert_eq!(arguments.compiler_contract, "rustc exact");
        assert_eq!(arguments.provenance_trust_policy_epoch, 7);
        assert_eq!(arguments.provenance, PathBuf::from("root.provenance"));
        assert!(arguments.dependencies.is_empty());
        assert_eq!(
            arguments.system_root_contract.entry_contract(),
            PM_ENTRY_CONTRACT_ID
        );
    }

    #[test]
    fn rejects_duplicate_and_noncanonical_digest_inputs() {
        let mut duplicate = valid_arguments();
        duplicate.extend([OsString::from("--stack-bytes"), OsString::from("4096")]);
        assert_eq!(
            parse_arguments(duplicate.into_iter()).unwrap_err(),
            "duplicate --stack-bytes"
        );

        for digest in [
            "00",
            "gg23456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "0000000000000000000000000000000000000000000000000000000000000000",
        ] {
            assert!(parse_digest(OsStr::new(digest), "digest").is_err());
        }

        let mut with_dependencies = valid_arguments();
        with_dependencies.extend([
            OsString::from("--dependency-binding"),
            OsString::from("1:2123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            OsString::from("--dependency-binding"),
            OsString::from("2:3123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
        ]);
        assert_eq!(
            parse_arguments(with_dependencies.into_iter())
                .unwrap()
                .dependencies
                .len(),
            2
        );
        assert!(parse_dependency_binding(OsStr::new(
            "0:2123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        ))
        .is_err());

        assert!(SystemRootContract::parse(OsStr::new("unknown-v1")).is_err());
    }

    #[test]
    fn rejects_pre_normalization_contract_names() {
        for legacy in ["pm-v1", "mm-v4", "block-v1", "rng-v1", "raw-store-v1"] {
            assert!(SystemRootContract::parse(OsStr::new(legacy)).is_err());
        }
    }

    #[test]
    fn mm_contract_selects_the_exact_entry_and_ready_contracts() {
        let contract = SystemRootContract::parse(OsStr::new("mm-v4.1")).unwrap();
        assert_eq!(contract, SystemRootContract::MmV4);
        assert_eq!(contract.entry_contract(), MM_ENTRY_CONTRACT_ID);
        assert_eq!(contract.ready_contract_digest(), mm_ready_contract_digest());
        assert!(SystemRootContract::parse(OsStr::new("mm-v2.1")).is_err());
    }

    #[test]
    fn block_contract_requires_the_exact_entry_ready_and_dma_shape() {
        let contract = SystemRootContract::parse(OsStr::new("block-v1.1")).unwrap();
        assert_eq!(contract, SystemRootContract::BlockV1);
        assert_eq!(contract.entry_contract(), BLOCK_DRIVER_ENTRY_CONTRACT_ID);
        assert_eq!(
            contract.ready_contract_digest(),
            block_driver_ready_contract_digest()
        );
        assert_eq!(
            contract.driver_dma_page_count(),
            Some(BLOCK_DRIVER_DMA_PAGE_COUNT)
        );
        assert_eq!(SystemRootContract::PmV1.driver_dma_page_count(), None);
        assert_eq!(SystemRootContract::MmV4.driver_dma_page_count(), None);
    }

    #[test]
    fn rng_contract_requires_the_exact_entry_ready_and_dma_shape() {
        let contract = SystemRootContract::parse(OsStr::new("rng-v1.1")).unwrap();
        assert_eq!(contract, SystemRootContract::RngV1);
        assert_eq!(contract.entry_contract(), RNG_DRIVER_ENTRY_CONTRACT_ID);
        assert_eq!(
            contract.ready_contract_digest(),
            rng_driver_ready_contract_digest()
        );
        assert_eq!(
            contract.driver_dma_page_count(),
            Some(RNG_DRIVER_DMA_PAGE_COUNT)
        );
    }

    #[test]
    fn raw_store_contract_requires_exact_entry_ready_and_two_bulk_mappings() {
        let contract = SystemRootContract::parse(OsStr::new("raw-store-v1.1")).unwrap();
        assert_eq!(contract, SystemRootContract::RawStoreV1);
        assert_eq!(contract.entry_contract(), RAW_STORE_ENTRY_CONTRACT_ID);
        assert_eq!(
            contract.ready_contract_digest(),
            raw_store_ready_contract_digest()
        );
        assert_eq!(contract.driver_dma_page_count(), None);
        assert_eq!(
            contract.raw_store_bulk_buffer_page_count(),
            Some(RAW_STORE_BLOCK_BUFFER_PAGE_COUNT)
        );
        assert_eq!(
            contract.raw_store_object_put_staging_page_count(),
            Some(C3_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT)
        );
        assert_eq!(
            SystemRootContract::PmV1.raw_store_bulk_buffer_page_count(),
            None
        );
        assert_eq!(
            SystemRootContract::PmV1.raw_store_object_put_staging_page_count(),
            None
        );
    }
}
