//! Evidence capture for the local Native corpus builder; never a policy source.
use ed25519_dalek::{pkcs8::DecodePrivateKey, Signer, SigningKey};
use shared::build_provenance::*;
use shared::package_manifest::PackageManifest;
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

fn tool_path(out: &Path, name: &str) -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").expect("PATH"))
        .map(|dir| out.join(dir).join(name))
        .find(|p| p.is_file())
        // Preserve argv[0]: ld.lld can be a symlink to the generic lld driver.
        .expect("required LLVM tool missing")
}
pub(super) fn run(out: &Path, name: &str, args: &[&str]) {
    let tool = tool_path(out, name);
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out.join("codegen.record"))
        .unwrap();
    writeln!(log, "cwd={out:?}\ntool={tool:?}\nargv={args:?}").unwrap();
    assert!(
        Command::new(tool)
            .args(args)
            .current_dir(out)
            .status()
            .unwrap()
            .success(),
        "{name}"
    );
}
pub(super) fn read_key(path: &Path) -> SigningKey {
    SigningKey::from_pkcs8_der(&fs::read(path).expect("read test provenance PKCS#8 DER key"))
        .expect("invalid provenance key")
}
fn digest_input(label: &[u8], bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ScriptOS Build Provenance Input v1\0");
    h.update(&(label.len() as u64).to_le_bytes());
    h.update(label);
    h.update(&(bytes.len() as u64).to_le_bytes());
    h.update(bytes);
    *h.finalize().as_bytes()
}
fn record(out: &Path, name: &str, bytes: &[u8]) -> [u8; 32] {
    fs::write(out.join(format!("{name}.record")), bytes).unwrap();
    *blake3::hash(bytes).as_bytes()
}
pub(super) fn finish(out: &Path, key: &SigningKey) {
    // This is the exact LLVM source/input snapshot, plus the coordinator source
    // for review. It is not a claim that all host build dependencies are archived.
    let mut sources = BTreeMap::new();
    sources.insert(
        "generator.rs".to_owned(),
        include_bytes!("../build-native-content-corpus.rs").to_vec(),
    );
    sources.insert(
        "provenance.rs".to_owned(),
        include_bytes!("provenance.rs").to_vec(),
    );
    for entry in fs::read_dir(out).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if [".S", ".map", ".bin", ".contract"]
            .iter()
            .any(|suffix| name.ends_with(suffix))
        {
            sources.insert(name, fs::read(entry.path()).unwrap());
        }
    }
    let mut index = String::from("ScriptOS corpus source snapshot v1\n");
    let mut archive = Vec::new();
    archive.extend_from_slice(&(sources.len() as u32).to_le_bytes());
    for (name, bytes) in sources {
        index.push_str(&format!("{name}: {}\n", blake3::hash(&bytes).to_hex()));
        archive.extend_from_slice(&(name.len() as u32).to_le_bytes());
        archive.extend_from_slice(name.as_bytes());
        archive.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        archive.extend_from_slice(&bytes);
    }
    let source_revision_digest = record(out, "source-revision", index.as_bytes());
    let source_content_digest = record(out, "source-content", &archive);
    let mut compiler = String::from("ScriptOS corpus compiler observations v1\n");
    for name in ["clang", "ld.lld", "llvm-objcopy"] {
        let path = tool_path(out, name);
        let version = Command::new(&path).arg("--version").output().unwrap();
        assert!(version.status.success());
        compiler.push_str(&format!(
            "tool={name}\npath={path:?}\nbinary-blake3={}\nstdout={:?}\nstderr={:?}\n",
            blake3::hash(&fs::read(&path).unwrap()).to_hex(),
            String::from_utf8(version.stdout).unwrap(),
            String::from_utf8(version.stderr).unwrap()
        ));
    }
    record(out, "compiler", compiler.as_bytes());
    let target =
        b"ScriptOS Clang Target Input v1\ntriple=riscv64-unknown-elf\nmarch=rv64imac\nmabi=lp64\n";
    record(out, "target-spec", target);
    let cargo = b"ScriptOS Cargo Input v1\nmode=not-used\n";
    record(out, "cargo", cargo);
    let codegen = fs::read(out.join("codegen.record")).unwrap();
    // Default lld layout is identified by the observed lld binary. Its version
    // script is a separate actual input; there is no custom layout script.
    let mut linker =
        b"ScriptOS corpus linker inputs v1\nlayout=lld-default\nversion-script=answer.map\n"
            .to_vec();
    linker.extend_from_slice(&fs::read(out.join("answer.map")).unwrap());
    record(out, "linker-script", &linker);
    let environment=format!("ScriptOS corpus declared environment v1\nos={}\narch={}\noutput-directory={out:?}\ninput-set=output directory and tool observations; not a hermetic-host assertion\n",std::env::consts::OS,std::env::consts::ARCH);
    let build_environment_digest = record(out, "environment", environment.as_bytes());
    let public = key.verifying_key().to_bytes();
    fs::write(out.join("builder.pub"), public).unwrap();
    let builder = format!(
        "ScriptOS local native-content corpus test builder v1\npublic-key-blake3={}\n",
        blake3::hash(&public).to_hex()
    );
    let builder_identity = record(out, "builder", builder.as_bytes());
    let signing_key_id = provenance_signing_key_id(public);
    let trusted = TrustedProvenanceKey::new(signing_key_id, public).unwrap();
    for stem in [
        "consumer",
        "consumer-no-sections",
        "provider1",
        "provider1-no-sections",
        "provider2",
        "provider2-no-sections",
    ] {
        let manifest = fs::read(out.join(format!("{stem}.manifest"))).unwrap();
        let manifest = PackageManifest::parse(&manifest).unwrap();
        let payload = BuildProvenancePayload {
            trust_policy_epoch: 1,
            package_revision_digest: manifest.revision_digest(),
            source_revision_digest,
            source_content_digest,
            compiler_identity_digest: digest_input(b"compiler", compiler.as_bytes()),
            target_spec_digest: digest_input(b"target-spec", target),
            cargo_invocation_digest: digest_input(b"cargo", cargo),
            codegen_flags_digest: digest_input(b"codegen", &codegen),
            linker_script_digest: digest_input(b"linker-script", &linker),
            build_environment_digest,
            builder_identity,
        };
        let prefix = encode_build_provenance_signed_prefix(payload, signing_key_id).unwrap();
        let attestation =
            encode_build_provenance_attestation(prefix, key.sign(&prefix).to_bytes()).unwrap();
        let elf = fs::read(out.join(format!("{stem}.elf"))).unwrap();
        let contract = fs::read(out.join("answer.contract")).unwrap();
        packaging::native_elf::verify_package_provenance(
            &manifest,
            &[&contract, &elf],
            &attestation,
            1,
            &[trusted],
        )
        .unwrap();
        fs::write(out.join(format!("{stem}.provenance")), attestation).unwrap();
    }
}
