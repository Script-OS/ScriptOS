//! Build linked ELF + notes + contracts + manifests in one fresh directory.
//! Uses the supported ordinary Native profile; application entry semantics are separate.
use packaging::native_dynamic::DynamicSymbols;
use shared::content_abi_contract::{self as contract, ContentAbiContract, Symbol};
use shared::native_notes::{self, AbiNote, ImportsNote};
use shared::package_manifest::{self as manifest, *};
use shared::package_requirements::{self as requirements, *};
use shared::package_service_requirements::{self as services, PackageServiceRequirements};
use std::{fs, path::Path};
#[path = "support/entry_contract.rs"]
mod entry_contract;
#[path = "support/provenance.rs"]
mod provenance;
use provenance::run;
fn assemble(out: &Path, stem: &str) {
    run(
        out,
        "clang",
        &[
            "--target=riscv64-unknown-elf",
            "-march=rv64imac",
            "-mabi=lp64",
            "-c",
            &format!("{stem}.S"),
            "-o",
            &format!("{stem}.o"),
        ],
    );
}
fn link(out: &Path, stem: &str, provider: bool, notes: bool) {
    let mut args = vec![
        "-z",
        "now",
        "-z",
        "relro",
        "--hash-style=sysv",
        "--no-dynamic-linker",
        "--build-id=none",
        "-z",
        "max-page-size=4096",
    ];
    if provider {
        args.extend([
            "-shared",
            "-soname",
            "libanswer.so",
            "--version-script=answer.map",
        ]);
    } else {
        args.extend(["-pie", "-e", "_start", "--no-as-needed", "provider1.elf"]);
        args.extend([
            "--defsym=__global_pointer$=0x800",
            "--gc-sections",
            "--undefined=local_data",
            "--undefined=fixture_bss",
            "consumer.a",
        ]);
    }
    let object = format!("{}.o", if provider { stem } else { "consumer" });
    args.push(&object);
    if notes {
        args.push(if provider {
            "provider-note.o"
        } else {
            "consumer-note.o"
        });
    }
    let output = format!("{stem}.elf");
    args.extend(["-o", &output]);
    run(out, "ld.lld", &args);
}
fn note(
    out: &Path,
    stem: &str,
    roles: u8,
    content: &[u8],
    service: &PackageServiceRequirements<'_>,
) -> AbiNote {
    let content = PackageContentRequirements::parse(content).unwrap();
    let ordinals: Vec<u32> = (0..content.len() as u32).collect();
    let mut imports = vec![
        0;
        native_notes::IMPORTS_HEADER_BYTES
            + native_notes::IMPORTS_RECORD_BYTES * content.len()
            + content.as_bytes().len()
    ];
    let n = native_notes::encode_imports(&content, &ordinals, &mut imports).unwrap();
    imports.truncate(n);
    let abi = AbiNote {
        roles,
        link_model: 1,
        target_profile: shared::native_profile::RV64_TARGET,
        required_features: 0,
        native_abi: shared::native_profile::NATIVE_ABI,
        kernel_abi: shared::kernel_abi::KERNEL_ABI_REVISION,
        trap_abi: 1,
        startup_abi: shared::startup_abi::STARTUP_ABI_REVISION,
        entry_contract: if roles & ROLE_ENTRY != 0 {
            [0x77; 16]
        } else {
            [0; 16]
        },
        loader_profile: shared::native_profile::EAGER_PIC_NO_TLS,
        abi_requirement: shared::native_profile::abi_requirement_digest(),
        derived_policy: shared::native_profile::CLOSURE_CACHE,
        imports_digest: ImportsNote::parse(&imports).unwrap().digest(),
        service_requirements_digest: native_notes::service_requirements_digest(service),
    };
    let mut abi_bytes = [0; 256];
    abi.encode(&mut abi_bytes).unwrap();
    fs::write(out.join(format!("{stem}-abi.bin")), abi_bytes).unwrap();
    fs::write(out.join(format!("{stem}-imports.bin")), &imports).unwrap();
    fs::write(out.join(format!("{stem}-note.S")),format!(".section .note.scriptos.abi,\"a\",@note\n.balign 4\n.long 9,256,1\n.asciz \"ScriptOS\"\n.balign 4\n.incbin \"{stem}-abi.bin\"\n.section .note.scriptos.imports,\"a\",@note\n.balign 4\n.long 9,{n},2\n.asciz \"ScriptOS\"\n.balign 4\n.incbin \"{stem}-imports.bin\"\n.section .note.GNU-stack,\"\",@progbits\n")).unwrap();
    assemble(out, &format!("{stem}-note"));
    abi
}
fn write_manifest(
    out: &Path,
    stem: &str,
    provider: bool,
    version: u32,
    abi: AbiNote,
    content: &[u8],
    contract: &[u8],
    service: &PackageServiceRequirements<'_>,
) {
    let raw = fs::read(out.join(format!("{stem}.elf"))).unwrap();
    let entry_raw =
        (abi.roles & ROLE_ENTRY != 0).then(|| entry_contract::encode_core(abi.entry_contract));
    let mut objects = vec![
        Object {
            path: "contracts/answer",
            kind: ObjectKind::AbiContract,
            byte_length: contract.len() as u64,
            hash: manifest::object_hash(contract),
        },
        Object {
            path: if provider {
                "lib/answer.so"
            } else {
                "program/app"
            },
            kind: ObjectKind::NativeElf,
            byte_length: raw.len() as u64,
            hash: manifest::object_hash(&raw),
        },
    ];
    if let Some(ref entry_raw) = entry_raw {
        fs::write(out.join(format!("{stem}.entry-contract")), entry_raw).unwrap();
        objects.push(Object {
            path: "z/entry.contract",
            kind: ObjectKind::Metadata,
            byte_length: entry_raw.len() as u64,
            hash: manifest::object_hash(entry_raw),
        });
    }
    let executables = [Executable {
        object: 1,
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
        content_requirements: if provider { 0 } else { 1 },
        service_requirements: 0,
    }];
    let entries = [Entry {
        name: "main",
        variants: 1,
        contract: abi.entry_contract,
        ready_contract: [0; 32],
        contract_object: 2,
    }];
    let exports = [Export {
        name: "answer",
        kind: RecordKind::RuntimeCode,
        objects: [2, 0, 0, 0],
        abi_contract: ContentAbiContract::parse(contract).unwrap().digest(),
    }];
    let aliases = [ContentAlias {
        slot: 9,
        name: "answer",
    }];
    let content = PackageContentRequirements::parse(content).unwrap();
    let input = ManifestInput {
        package_id: if provider { [1; 32] } else { [2; 32] },
        version: PackageVersion::new(1, 0, version),
        objects: &objects,
        executables: &executables,
        entries: if provider { &[] } else { &entries },
        exports: if provider { &exports } else { &[] },
        interfaces: &[],
        states: &[],
        aliases: if provider { &[] } else { &aliases },
        content: &content,
        services: service,
    };
    let mut bytes = vec![0; manifest::MAX_BYTES];
    let n = manifest::encode(&input, &mut bytes).unwrap();
    bytes.truncate(n);
    let parsed = PackageManifest::parse(&bytes).unwrap();
    let mut raw_objects = vec![contract, raw.as_slice()];
    if let Some(ref entry_raw) = entry_raw {
        raw_objects.push(entry_raw.as_slice());
    }
    packaging::native_profile::check_package(&parsed, &raw_objects).unwrap();
    fs::write(out.join(format!("{stem}.manifest")), bytes).unwrap();
}
fn main() {
    let mut args = std::env::args_os().skip(1);
    let output = args.next().expect("fresh output directory required");
    let key_path = args
        .next()
        .expect("external test provenance PKCS#8 DER key required");
    assert!(args.next().is_none(), "unexpected argument");
    let key = provenance::read_key(Path::new(&key_path));
    fs::create_dir(&output).expect("output must be a fresh directory with an existing parent");
    let out = fs::canonicalize(&output).unwrap();
    let mut contract = vec![0; contract::MAX_BYTES];
    let n=contract::encode(RecordKind::RuntimeCode,&[Symbol {name:b"answer",version:b"SOS_TEST_1",kind:2,alignment:2,size:0}],&[
        "C11: int answer(void); exact symbol version SOS_TEST_1.",
        "RISC-V LP64 integer calling convention. No variadic calls, cross-boundary exceptions or unwind.",
        "int is signed 32-bit, alignment 4. No exposed aggregates, pointers, objects or TLS.",
        "No parameters, handles or owned memory are transferred.",
        "Returns a nonnegative implementation-defined integer; no error result.",
        "Reentrant and thread-safe; no mutable state, constructors, destructors or initialization."
    ],&mut contract).unwrap();
    contract.truncate(n);
    fs::write(out.join("answer.contract"), &contract).unwrap();
    let mut empty = [0; 24];
    requirements::encode(&[], &mut empty).unwrap();
    let mut service_bytes = [0; 24];
    services::encode(&[], &mut service_bytes).unwrap();
    let service = PackageServiceRequirements::parse(&service_bytes).unwrap();
    let provider_abi = note(&out, "provider", ROLE_RUNTIME, &empty, &service);
    fs::write(
        out.join("answer.map"),
        "SOS_TEST_1 { global: answer; local: *; };\n",
    )
    .unwrap();
    for i in 1..=2 {
        let stem = format!("provider{i}");
        fs::write(out.join(format!("{stem}.S")),format!(".text\n.globl answer\n.type answer,@function\nanswer:\nli a0,{i}\nret\n.size answer,.-answer\n.symver answer,answer@SOS_TEST_1\n")).unwrap();
        assemble(&out, &stem);
        link(&out, &stem, true, true);
    }
    provenance::build_consumer(&out);
    // Keep independent R_RISCV_64, RELATIVE and BSS coverage beside the Rust entry.
    fs::write(out.join("consumer.S"),".symver answer,answer@SOS_TEST_1\n.data\n.p2align 3\n.quad answer\n.globl local_data\n.hidden local_data\n.type local_data,@object\nlocal_data:\n.quad 0x1122334455667788\n.size local_data,8\n.quad local_data\n.bss\n.p2align 3\n.globl fixture_bss\n.hidden fixture_bss\nfixture_bss:\n.zero 16\n").unwrap();
    assemble(&out, "consumer");
    link(&out, "consumer-initial", false, false);
    let initial = fs::read(out.join("consumer-initial.elf")).unwrap();
    let digest = DynamicSymbols::parse(&initial)
        .unwrap()
        .requirement_digest(0)
        .unwrap();
    let mut content = [0; 184];
    requirements::encode(
        &[PackageContentRequirement {
            slot: 9,
            kind: RecordKind::RuntimeCode,
            optional: false,
            provider_package_id: [1; 32],
            version: VersionRange::new(
                PackageVersion::new(1, 0, 0),
                Some(PackageVersion::new(2, 0, 0)),
            ),
            abi_contract: ContentAbiContract::parse(&contract).unwrap().digest(),
            symbol_version_set_digest: digest,
            optional_revision_pin: [0; 32],
        }],
        &mut content,
    )
    .unwrap();
    let consumer_abi = note(&out, "consumer", ROLE_ENTRY, &content, &service);
    link(&out, "consumer", false, true);
    for (stem, provider, version, abi, requirements) in [
        ("provider1", true, 0, provider_abi, empty.as_slice()),
        ("provider2", true, 1, provider_abi, empty.as_slice()),
        ("consumer", false, 0, consumer_abi, content.as_slice()),
    ] {
        write_manifest(
            &out,
            stem,
            provider,
            version,
            abi,
            requirements,
            &contract,
            &service,
        );
        let stripped = format!("{stem}-no-sections");
        run(
            &out,
            "llvm-objcopy",
            &[
                "--strip-sections",
                &format!("{stem}.elf"),
                &format!("{stripped}.elf"),
            ],
        );
        write_manifest(
            &out,
            &stripped,
            provider,
            version,
            abi,
            requirements,
            &contract,
            &service,
        );
    }
    provenance::finish(&out, &key);
    // Disposable instruction-harness inputs. No MM mapping, seal or execution authority.
    let raw = fs::read(out.join("consumer.elf")).unwrap();
    let consumer = packaging::native_load::NativeLoadRecipe::parse(&raw).unwrap();
    let mut previous = None;
    for i in 1..=2 {
        let raw = fs::read(out.join(format!("provider{i}.elf"))).unwrap();
        let provider = packaging::native_load::NativeLoadRecipe::parse(&raw).unwrap();
        let mut image = vec![0; provider.image_bytes() as usize];
        provider.materialize(0x82000000, &[], &mut image).unwrap();
        fs::write(out.join(format!("provider{i}.image")), image).unwrap();
        let mut image = vec![0; consumer.image_bytes() as usize];
        consumer
            .materialize(0x81000000, &[(&provider, 0x82000000)], &mut image)
            .unwrap();
        // Both providers intentionally place answer at the same RVA. Selection changes code,
        // not this particular placement's numerical relocation values.
        if let Some(ref first) = previous {
            assert_eq!(first, &image);
        }
        previous = Some(image);
    }
    fs::write(out.join("consumer.image"), previous.unwrap()).unwrap();
    fs::write(
        out.join("consumer.entry"),
        format!("{:x}\n", 0x81000000 + consumer.entry().unwrap()),
    )
    .unwrap();
    let argument = b"native-content";
    let mut startup = vec![0u8; 136 + argument.len()];
    startup[..8].copy_from_slice(b"SOSSTRT1");
    for (offset, value) in [
        (8, shared::startup_abi::STARTUP_ABI_REVISION),
        (10, 128),
        (24, 8),
    ] {
        startup[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }
    let bytes = startup.len() as u32;
    for (offset, value) in [
        (12, 1u32),
        (16, bytes),
        (20, 1),
        (28, 128),
        (32, 136),
        (36, argument.len() as u32),
        (128, 136),
        (132, argument.len() as u32),
    ] {
        startup[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    startup[40..56].fill(0x77);
    startup[136..].copy_from_slice(argument);
    shared::startup_abi::StartupDataView::parse(&startup).unwrap();
    fs::write(out.join("startup.bin"), startup).unwrap();
}
