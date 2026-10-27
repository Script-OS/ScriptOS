//! Package one already-built ordinary Native Entry ELF.
//!
//! Usage:
//! - cargo run -p packaging --example build-native-service-package -- ELF OUTPUT_DIR KEY_PKCS8_DER BUILD_FACTS_DIR ENTRY_CONTRACT_HEX
//! - cargo run -p packaging --example build-native-service-package -- notes OUTPUT_DIR ENTRY_CONTRACT_HEX
//! The output directory must be new. The private key is read from the external DER file and is
//! never copied into the package. BUILD_FACTS_DIR contains retained, observed build records;
//! the packager signs their digests without inventing upstream build facts.
use ed25519_dalek::{pkcs8::DecodePrivateKey, Signer, SigningKey};
use shared::{
    build_provenance::{
        encode_build_provenance_attestation, encode_build_provenance_signed_prefix,
        provenance_signing_key_id, BuildProvenancePayload, BuildProvenanceView,
        BUILD_PROVENANCE_BYTES,
    },
    entry_contract::{self, EntryContract, EnvironmentMode, Input, Presence, Purpose, Slot},
    kernel_abi::HandleType,
    native_notes::{self, AbiNote, ImportsNote},
    package_manifest::{self, *},
    package_requirements::{self, PackageContentRequirements, PackageVersion},
    package_service_requirements::{self, PackageServiceRequirements},
    startup_abi::EntryContractId,
};
use std::{env, fs, path::Path};

const TRUST_POLICY_EPOCH: u64 = 1;

fn contract_id(value: &std::ffi::OsStr) -> [u8; 16] {
    let text = value.to_str().expect("entry contract ID must be UTF-8 hex");
    assert_eq!(text.len(), 32, "entry contract ID must be 16 bytes of hex");
    let mut id = [0; 16];
    for (byte, pair) in id.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
        *byte = u8::from_str_radix(core::str::from_utf8(pair).expect("hex pair"), 16)
            .expect("entry contract ID must be hex");
    }
    assert_ne!(id, [0; 16], "entry contract ID must be nonzero");
    id
}

fn input_digest(label: &[u8], bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ScriptOS Offline Native Package Input v1\0");
    h.update(&(label.len() as u64).to_le_bytes());
    h.update(label);
    h.update(&(bytes.len() as u64).to_le_bytes());
    h.update(bytes);
    *h.finalize().as_bytes()
}

fn fact_digest(label: &[u8], bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ScriptOS Build Provenance Input v1\0");
    h.update(&(label.len() as u64).to_le_bytes());
    h.update(label);
    h.update(&(bytes.len() as u64).to_le_bytes());
    h.update(bytes);
    *h.finalize().as_bytes()
}

fn assembly_octets(bytes: &[u8]) -> String {
    let mut output = String::new();
    for chunk in bytes.chunks(16) {
        output.push_str(".byte ");
        for (index, byte) in chunk.iter().enumerate() {
            if index != 0 {
                output.push(',');
            }
            output.push_str(&format!("0x{byte:02x}"));
        }
        output.push('\n');
    }
    output
}

fn entry_slots(contract: [u8; 16]) -> Vec<shared::entry_contract::Slot> {
    if contract == shared::service_bindings::IDENTITY_ORDINARY_ENTRY_CONTRACT_ID.bytes() {
        shared::service_bindings::identity_entry_slots().to_vec()
    } else if contract == shared::service_bindings::CREDENTIAL_ORDINARY_ENTRY_CONTRACT_ID.bytes() {
        shared::service_bindings::credential_entry_slots().to_vec()
    } else if contract == shared::uart_driver::UART_ENTRY_CONTRACT_ID.bytes() {
        shared::uart_driver::entry_slots(shared::uart_driver::mm_interface()).to_vec()
    } else if contract == shared::terminal_service::TERMINAL_ENTRY_CONTRACT_ID.bytes() {
        shared::terminal_service::entry_slots().to_vec()
    } else if contract == shared::environment_service::ENTRY_ID.bytes() {
        shared::environment_service::entry_slots().to_vec()
    } else if contract == shared::vfs_service::ENTRY_ID.bytes() {
        shared::vfs_service::entry_slots().to_vec()
    } else if contract == shared::environment_actions::ENTRY_ID.bytes() {
        shared::environment_actions::entry_slots().to_vec()
    } else if contract == shared::file_actions::ENTRY_ID.bytes() {
        shared::file_actions::entry_slots().to_vec()
    } else if contract == shared::shell_entry::ENTRY_ID.bytes() {
        shared::shell_entry::entry_slots().to_vec()
    } else {
        [
            Slot {
                target_slot: 0,
                kind: HandleType::Process,
                purpose: Purpose::ProcessSelf,
                presence: Presence::Required,
                interface: None,
            },
            Slot {
                target_slot: 1,
                kind: HandleType::Namespace,
                purpose: Purpose::Namespace,
                presence: Presence::Required,
                interface: None,
            },
        ]
        .to_vec()
    }
}

fn encode_entry_contract(contract: [u8; 16]) -> Vec<u8> {
    let slots = entry_slots(contract);
    let shell = contract == shared::shell_entry::ENTRY_ID.bytes();
    let input = Input {
        id: EntryContractId::new(contract).expect("nonzero contract ID"),
        environment: if shell {
            EnvironmentMode::Keys
        } else {
            EnvironmentMode::NoEnvironment
        },
        slots: &slots,
        environment_keys: if shell {
            &shared::shell_entry::ENVIRONMENT_KEYS
        } else {
            &[]
        },
    };
    let mut bytes = vec![0; entry_contract::MAX_BYTES];
    let length = entry_contract::encode(&input, &mut bytes).expect("encode contract");
    bytes.truncate(length);
    let parsed = EntryContract::parse(&bytes).expect("parse encoded entry contract");
    assert_eq!(parsed.environment(), input.environment);
    assert_eq!(parsed.slot_count(), slots.len());
    bytes
}

fn encode_service_requirements(contract: [u8; 16]) -> Vec<u8> {
    let requirements =
        if contract == shared::service_bindings::CREDENTIAL_ORDINARY_ENTRY_CONTRACT_ID.bytes() {
            vec![shared::service_bindings::identity_interface()]
        } else if contract == shared::terminal_service::TERMINAL_ENTRY_CONTRACT_ID.bytes() {
            vec![
                shared::service_bindings::credential_interface(),
                shared::service_bindings::identity_interface(),
            ]
        } else {
            Vec::new()
        };
    let mut bytes = vec![
        0;
        package_service_requirements::HEADER_BYTES
            + requirements.len() * package_service_requirements::RECORD_BYTES
    ];
    let length = package_service_requirements::encode(&requirements, &mut bytes)
        .expect("encode service requirements");
    bytes.truncate(length);
    bytes
}

fn encode_provided_interface(contract: [u8; 16]) -> Option<Vec<u8>> {
    let encode = if contract
        == shared::service_bindings::IDENTITY_ORDINARY_ENTRY_CONTRACT_ID.bytes()
    {
        shared::service_bindings::encode_identity_interface
    } else if contract == shared::service_bindings::CREDENTIAL_ORDINARY_ENTRY_CONTRACT_ID.bytes() {
        shared::service_bindings::encode_credential_interface
    } else if contract == shared::environment_service::ENTRY_ID.bytes() {
        shared::environment_service::encode_interface
    } else if contract == shared::vfs_service::ENTRY_ID.bytes() {
        shared::vfs_service::encode_interface
    } else if contract == shared::terminal_service::TERMINAL_ENTRY_CONTRACT_ID.bytes() {
        shared::service_bindings::encode_terminal_interface
    } else {
        return None;
    };
    let mut bytes = vec![0; shared::service_bindings::CONTRACT_SCRATCH_BYTES];
    let length = encode(&mut bytes).expect("encode ordinary provider interface contract");
    bytes.truncate(length);
    Some(bytes)
}

fn emit_notes(output: &std::ffi::OsStr, contract_id: [u8; 16]) {
    let mut empty_content_bytes = [0; package_requirements::HEADER_BYTES];
    package_requirements::encode(&[], &mut empty_content_bytes)
        .expect("encode empty content requirements");
    let content = PackageContentRequirements::parse(&empty_content_bytes)
        .expect("parse empty content requirements");
    let ordinals: [u32; 0] = [];
    let mut imports_bytes =
        [0; native_notes::IMPORTS_HEADER_BYTES + package_requirements::HEADER_BYTES];
    let imports_len = native_notes::encode_imports(&content, &ordinals, &mut imports_bytes)
        .expect("encode empty imports note");
    let imports_bytes = &imports_bytes[..imports_len];
    let imports = ImportsNote::parse(imports_bytes).expect("parse empty imports note");
    let entry_bytes = encode_entry_contract(contract_id);

    let service_bytes = encode_service_requirements(contract_id);
    let services =
        PackageServiceRequirements::parse(&service_bytes).expect("parse service requirements");
    let abi = AbiNote {
        roles: native_notes::ROLE_ENTRY,
        link_model: 1,
        target_profile: shared::native_profile::RV64_TARGET,
        required_features: 0,
        native_abi: shared::native_profile::NATIVE_ABI,
        kernel_abi: shared::kernel_abi::KERNEL_ABI_REVISION,
        trap_abi: shared::kernel_abi::SCRIPTOS_NATIVE_TRAP_ABI,
        startup_abi: shared::startup_abi::STARTUP_ABI_REVISION,
        entry_contract: contract_id,
        loader_profile: shared::native_profile::EAGER_PIC_NO_TLS,
        abi_requirement: shared::native_profile::abi_requirement_digest(),
        derived_policy: shared::native_profile::CLOSURE_CACHE,
        imports_digest: imports.digest(),
        service_requirements_digest: native_notes::service_requirements_digest(&services),
    };
    let mut abi_bytes = [0; native_notes::ABI_BYTES];
    abi.encode(&mut abi_bytes)
        .expect("encode canonical ABI note");
    assert_eq!(AbiNote::parse(&abi_bytes).expect("parse ABI note"), abi);

    let output = Path::new(output);
    fs::create_dir(output).expect("notes output directory must be new");
    fs::write(output.join("abi.bin"), abi_bytes).expect("write ABI descriptor");
    fs::write(output.join("imports.bin"), imports_bytes).expect("write imports descriptor");
    fs::write(output.join("entry.contract"), entry_bytes).expect("write entry contract");
    fs::write(output.join("services.bin"), service_bytes).expect("write service requirements");
    if let Some(interface) = encode_provided_interface(contract_id) {
        fs::write(output.join("service.interface"), interface)
            .expect("write Identity interface contract");
    }
    fs::write(
        output.join("notes.S"),
        format!(
            ".section .note.scriptos.abi,\"a\",@note\n.balign 4\n.long 9,{ABI_BYTES},1\n.asciz \"ScriptOS\"\n.balign 4\n{abi_octets}.section .note.scriptos.imports,\"a\",@note\n.balign 4\n.long 9,{imports_len},2\n.asciz \"ScriptOS\"\n.balign 4\n{imports_octets}.section .note.GNU-stack,\"\",@progbits\n",
            ABI_BYTES = native_notes::ABI_BYTES,
            abi_octets = assembly_octets(&abi_bytes),
            imports_octets = assembly_octets(imports_bytes),
        ),
    )
    .expect("write assembly note source");
}

fn main() {
    let mut args = env::args_os().skip(1);
    let elf_path = args
        .next()
        .expect("usage: ELF OUTPUT_DIR KEY_PKCS8_DER BUILD_FACTS_DIR ENTRY_CONTRACT_HEX | notes OUTPUT_DIR ENTRY_CONTRACT_HEX");
    if elf_path == "notes" {
        let output = args.next().expect("usage: notes OUTPUT_DIR");
        let contract = contract_id(
            &args
                .next()
                .expect("usage: notes OUTPUT_DIR ENTRY_CONTRACT_HEX"),
        );
        assert!(args.next().is_none(), "unexpected argument");
        emit_notes(&output, contract);
        return;
    }
    let output = args.next().expect("usage: ELF OUTPUT_DIR KEY_PKCS8_DER");
    let key_path = args.next().expect("usage: ELF OUTPUT_DIR KEY_PKCS8_DER");
    let facts_dir = args
        .next()
        .expect("usage: ELF OUTPUT_DIR KEY_PKCS8_DER BUILD_FACTS_DIR");
    let contract = contract_id(&args.next().expect("missing ENTRY_CONTRACT_HEX"));
    assert!(args.next().is_none(), "unexpected argument");
    let elf = fs::read(&elf_path).expect("read input ELF");
    let key =
        SigningKey::from_pkcs8_der(&fs::read(&key_path).expect("read external PKCS#8 DER key"))
            .expect("invalid Ed25519 PKCS#8 DER key");

    let declarations = packaging::native_elf::NativeElfDeclarations::parse(&elf)
        .expect("input must contain canonical ScriptOS ABI and imports notes");
    packaging::native_load::NativeLoadRecipe::parse(&elf)
        .expect("input must have a supported ordinary Native load recipe");
    let abi = declarations.abi();
    assert_eq!(
        abi.roles, ROLE_ENTRY,
        "ELF must declare only the ordinary entry role"
    );
    assert_eq!(
        abi.entry_contract, contract,
        "ELF entry contract ID differs from selected contract"
    );
    assert_eq!(
        declarations.imports().len(),
        0,
        "ELF must have no content imports"
    );
    assert_eq!(
        declarations.imports().digest(),
        abi.imports_digest,
        "ELF imports note digest must match its ABI note"
    );

    let mut empty_content_bytes = [0; package_requirements::HEADER_BYTES];
    package_requirements::encode(&[], &mut empty_content_bytes)
        .expect("encode empty content requirements");
    let content = PackageContentRequirements::parse(&empty_content_bytes)
        .expect("empty content requirements must be canonical");
    let service_bytes = encode_service_requirements(contract);
    let services = PackageServiceRequirements::parse(&service_bytes)
        .expect("service requirements must be canonical");
    assert_eq!(
        abi.service_requirements_digest,
        native_notes::service_requirements_digest(&services),
        "ELF service requirements digest must match the selected entry"
    );

    let entry_bytes = encode_entry_contract(contract);
    let provided_interface = encode_provided_interface(contract);
    let mut objects = vec![
        Object {
            path: "metadata/entry.contract",
            kind: ObjectKind::Metadata,
            byte_length: entry_bytes.len() as u64,
            hash: package_manifest::object_hash(&entry_bytes),
        },
        Object {
            path: "program/main.elf",
            kind: ObjectKind::NativeElf,
            byte_length: elf.len() as u64,
            hash: package_manifest::object_hash(&elf),
        },
    ];
    if let Some(interface) = &provided_interface {
        objects.insert(
            0,
            Object {
                path: "contracts/service.interface",
                kind: ObjectKind::InterfaceContract,
                byte_length: interface.len() as u64,
                hash: package_manifest::object_hash(interface),
            },
        );
    }
    let services_mask = if services.len() == 64 {
        u64::MAX
    } else {
        (1u64 << services.len()) - 1
    };
    let executables = [Executable {
        object: if provided_interface.is_some() { 2 } else { 1 },
        format: Format::NativeElf,
        roles: abi.roles,
        target_profile: abi.target_profile,
        required_features: abi.required_features,
        native_abi: abi.native_abi,
        kernel_abi: abi.kernel_abi,
        trap_abi: abi.trap_abi,
        startup_abi: abi.startup_abi,
        entry_contract: abi.entry_contract,
        loader_profile: abi.loader_profile,
        abi_requirement: abi.abi_requirement,
        derived_policy: abi.derived_policy,
        content_requirements: 0,
        service_requirements: services_mask,
    }];
    let entries = [Entry {
        name: "main",
        contract_object: if provided_interface.is_some() { 1 } else { 0 },
        variants: 1,
        contract,
        ready_contract: [0; 32],
    }];
    let package_id = input_digest(b"package-id", &elf);
    let interfaces = provided_interface.as_ref().map(|bytes| {
        let contract = shared::interface_contract::InterfaceContract::parse(bytes)
            .expect("parse Identity interface contract");
        [ProvidedInterface {
            interface_id: contract.interface_id(),
            revision: contract.revision(),
            contract_object: 0,
            entry: 0,
            contract_digest: contract.digest(),
        }]
    });
    let manifest_input = ManifestInput {
        package_id,
        version: PackageVersion::new(1, 0, 0),
        objects: &objects,
        executables: &executables,
        entries: &entries,
        exports: &[],
        interfaces: interfaces.as_ref().map_or(&[], |items| &items[..]),
        states: &[],
        aliases: &[],
        content: &content,
        services: &services,
    };
    let mut manifest_bytes = vec![0; package_manifest::MAX_BYTES];
    let manifest_len = package_manifest::encode(&manifest_input, &mut manifest_bytes)
        .expect("encode canonical manifest");
    manifest_bytes.truncate(manifest_len);
    let manifest = PackageManifest::parse(&manifest_bytes).expect("parse encoded manifest");
    let object_bytes: Vec<&[u8]> = if let Some(interface) = &provided_interface {
        vec![interface, &entry_bytes, &elf]
    } else {
        vec![&entry_bytes, &elf]
    };
    packaging::native_profile::check_package(&manifest, &object_bytes)
        .expect("ELF must pass ordinary Native package checks");

    let facts_dir = Path::new(&facts_dir);
    let fact = |name: &str| {
        let path = facts_dir.join(format!("{name}.record"));
        let bytes =
            fs::read(&path).unwrap_or_else(|_| panic!("missing build fact: {}", path.display()));
        assert!(!bytes.is_empty(), "empty build fact: {}", path.display());
        bytes
    };
    let source_revision = fact("source-revision");
    let source_content = fact("source-content");
    let compiler = fact("compiler");
    let target = fact("target-spec");
    let cargo = fact("cargo");
    let codegen = fact("codegen");
    let linker = fact("linker-script");
    let environment = fact("environment");
    let builder = fact("builder");
    let public_key = key.verifying_key().to_bytes();
    let key_id = provenance_signing_key_id(public_key);
    let payload = BuildProvenancePayload {
        trust_policy_epoch: TRUST_POLICY_EPOCH,
        package_revision_digest: manifest.revision_digest(),
        source_revision_digest: *blake3::hash(&source_revision).as_bytes(),
        source_content_digest: *blake3::hash(&source_content).as_bytes(),
        compiler_identity_digest: fact_digest(b"compiler", &compiler),
        target_spec_digest: fact_digest(b"target-spec", &target),
        cargo_invocation_digest: fact_digest(b"cargo", &cargo),
        codegen_flags_digest: fact_digest(b"codegen", &codegen),
        linker_script_digest: fact_digest(b"linker-script", &linker),
        build_environment_digest: *blake3::hash(&environment).as_bytes(),
        builder_identity: *blake3::hash(&builder).as_bytes(),
    };
    let prefix = encode_build_provenance_signed_prefix(payload, key_id)
        .expect("encode canonical provenance prefix");
    let provenance = encode_build_provenance_attestation(prefix, key.sign(&prefix).to_bytes())
        .expect("encode signed provenance");
    assert_eq!(provenance.len(), BUILD_PROVENANCE_BYTES);
    BuildProvenanceView::parse(&provenance).expect("parse signed provenance");
    packaging::native_elf::verify_package_provenance(
        &manifest,
        &object_bytes,
        &provenance,
        TRUST_POLICY_EPOCH,
        &[
            shared::build_provenance::TrustedProvenanceKey::new(key_id, public_key)
                .expect("derive provenance trust key"),
        ],
    )
    .expect("verify package contents and external-key signature");

    let output = Path::new(&output);
    fs::create_dir(output).expect("output directory must be new");
    for object in objects.iter().zip(&object_bytes) {
        let (record, bytes) = object;
        let path = output.join(record.path);
        fs::create_dir_all(path.parent().expect("object path has parent"))
            .expect("create package object directory");
        fs::write(path, bytes).expect("write package object");
    }
    fs::write(output.join("package.manifest"), manifest_bytes).expect("write manifest");
    fs::write(output.join("package.provenance"), provenance).expect("write provenance");
}
