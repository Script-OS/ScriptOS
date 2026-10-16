//! Observed inputs for the assembly-only Native closure corpus. This records a
//! local build; it does not claim a hermetic toolchain or execution admission.
use ed25519_dalek::{Signer, SigningKey};
use shared::build_provenance::*;
use shared::package_manifest::PackageManifest;
use std::{collections::BTreeMap, fs, path::Path, process::Command};

fn record(out: &Path, name: &str, bytes: &[u8]) -> [u8; 32] {
    fs::write(out.join(format!("{name}.record")), bytes).unwrap();
    *blake3::hash(bytes).as_bytes()
}

pub(super) fn finish(out: &Path, stems: &[&str], key: &SigningKey) {
    let mut sources = BTreeMap::from([
        (
            "entry_contract.rs".to_owned(),
            include_bytes!("entry_contract.rs").to_vec(),
        ),
        (
            "closure_cycle.rs".to_owned(),
            include_bytes!("closure_cycle.rs").to_vec(),
        ),
        (
            "generator.rs".to_owned(),
            include_bytes!("../build-native-closure-corpus.rs").to_vec(),
        ),
        (
            "closure_provenance.rs".to_owned(),
            include_bytes!("closure_provenance.rs").to_vec(),
        ),
    ]);
    for entry in fs::read_dir(out).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if name.starts_with("map")
            || matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("S" | "bin" | "contract" | "entry-contract")
            )
        {
            sources.insert(name.to_owned(), fs::read(path).unwrap());
        }
    }
    let mut archive = Vec::new();
    archive.extend_from_slice(&(sources.len() as u32).to_le_bytes());
    let mut index = String::from("ScriptOS Native closure source snapshot v1\n");
    for (name, bytes) in &sources {
        index.push_str(&format!("{name}: {}\n", blake3::hash(bytes)));
        archive.extend_from_slice(&(name.len() as u32).to_le_bytes());
        archive.extend_from_slice(name.as_bytes());
        archive.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        archive.extend_from_slice(bytes);
    }
    let source_revision_digest = record(out, "source-revision", index.as_bytes());
    let source_content_digest = record(out, "source-content", &archive);
    let mut compiler = String::from("ScriptOS Native closure LLVM observations v1\n");
    for name in ["clang", "ld.lld", "llvm-objcopy"] {
        let path = super::tool(out, name);
        let version = Command::new(&path).arg("--version").output().unwrap();
        assert!(version.status.success());
        compiler.push_str(&format!(
            "name={name}\npath={path:?}\nbinary-blake3={}\nstdout={:?}\nstderr={:?}\n",
            blake3::hash(&fs::read(&path).unwrap()),
            String::from_utf8(version.stdout).unwrap(),
            String::from_utf8(version.stderr).unwrap()
        ));
    }
    let compiler_identity_digest = record(out, "compiler", compiler.as_bytes());
    let target_spec_digest = record(out, "target-spec", b"Native payloads: fixed assembly CLI --target=riscv64-unknown-elf -march=rv64imac -mabi=lp64; lld -z max-page-size=4096.\nThe actual selected assembly compiler or explicitly labeled adapter, its compiler identity and any custom target are observed in compiler.record. Actual argv is in commands.record; adapter expansions, when present, are in integrated-assembler.record. The Host generator is not a Native payload.\n");
    let generator = std::env::current_exe().unwrap();
    let invocation = format!("Native assembly objects and final links come from the recorded tool commands; compiler.record identifies an explicitly labeled adapter when one is selected. The Cargo-built Host generator is not a Native payload.\nHost generator executable={generator:?}\nHost generator blake3={}\nargv={:?}\n", blake3::hash(&fs::read(&generator).unwrap()), std::env::args_os().collect::<Vec<_>>());
    let cargo_invocation_digest = record(out, "cargo", invocation.as_bytes());
    let commands = fs::read(out.join("commands.record")).unwrap();
    let codegen_flags_digest = *blake3::hash(&commands).as_bytes();
    let mut linker =
        b"Default lld layout from observed linker binary; all command flags in commands.record.\n"
            .to_vec();
    for (name, bytes) in sources.iter().filter(|(name, _)| name.starts_with("map")) {
        linker.extend_from_slice(&(name.len() as u32).to_le_bytes());
        linker.extend_from_slice(name.as_bytes());
        linker.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        linker.extend_from_slice(bytes);
    }
    let linker_script_digest = record(out, "linker-script", &linker);
    let environment = format!("Local, non-hermetic corpus build.\nos={}\narch={}\noutput={out:?}\ngenerator={generator:?}\n", std::env::consts::OS, std::env::consts::ARCH);
    let build_environment_digest = record(out, "environment", environment.as_bytes());
    let public = key.verifying_key().to_bytes();
    fs::write(out.join("builder.pub"), public).unwrap();
    let builder_identity = record(
        out,
        "builder",
        format!(
            "ScriptOS Native closure test builder v1\npublic-key-blake3={}\n",
            blake3::hash(&public)
        )
        .as_bytes(),
    );
    for stem in stems {
        let bytes = fs::read(out.join(format!("{stem}.manifest"))).unwrap();
        let manifest = PackageManifest::parse(&bytes).unwrap();
        let payload = BuildProvenancePayload {
            trust_policy_epoch: 1,
            package_revision_digest: manifest.revision_digest(),
            source_revision_digest,
            source_content_digest,
            compiler_identity_digest,
            target_spec_digest,
            cargo_invocation_digest,
            codegen_flags_digest,
            linker_script_digest,
            build_environment_digest,
            builder_identity,
        };
        let id = provenance_signing_key_id(public);
        let prefix = encode_build_provenance_signed_prefix(payload, id).unwrap();
        let attestation =
            encode_build_provenance_attestation(prefix, key.sign(&prefix).to_bytes()).unwrap();
        let trusted = TrustedProvenanceKey::new(id, public).unwrap();
        verify_build_provenance_attestation(
            &attestation,
            manifest.revision_digest(),
            1,
            &[trusted],
        )
        .unwrap();
        fs::write(out.join(format!("{stem}.provenance")), attestation).unwrap();
    }
}
