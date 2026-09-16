//! Build real Native code closure fixtures: shared variants and a runtime cycle.
use ed25519_dalek::{pkcs8::DecodePrivateKey, SigningKey};
use packaging::native_dynamic::DynamicSymbols;
use shared::content_abi_contract::{self as abi, ContentAbiContract, Symbol};
use shared::native_notes::{self, AbiNote, ImportsNote};
use shared::package_manifest::{self as pm, *};
use shared::package_requirements::{self as req, *};
use shared::package_service_requirements::{self as svc, PackageServiceRequirements};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[path = "support/closure_cycle.rs"]
mod cycle;
#[path = "support/entry_contract.rs"]
mod entry_contract;
#[path = "support/closure_provenance.rs"]
mod provenance;

const P_ID: [u8; 32] = [0xD1; 32];
const E_ID: [u8; 32] = [0xE3; 32];

fn tool(_out: &Path, name: &str) -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|p| p.join(name))
        .find(|p| p.is_file())
        .unwrap_or_else(|| panic!("missing {name}"))
}
fn run(out: &Path, name: &str, args: &[String]) {
    let path = tool(out, name);
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out.join("commands.record"))
        .unwrap();
    use std::io::Write;
    writeln!(log, "tool={path:?}\nargv={args:?}").unwrap();
    assert!(
        Command::new(path)
            .args(args)
            .current_dir(out)
            .status()
            .unwrap()
            .success(),
        "{name}"
    );
}
fn asm(out: &Path, stem: &str) {
    run(
        out,
        "clang",
        &[
            "--target=riscv64-unknown-elf".into(),
            "-march=rv64imac".into(),
            "-mabi=lp64".into(),
            "-c".into(),
            format!("{stem}.S"),
            "-o".into(),
            format!("{stem}.o"),
        ],
    );
}
fn link(
    out: &Path,
    stem: &str,
    object_stem: &str,
    soname: Option<&str>,
    version_script: Option<&str>,
    libs: &[&str],
    note: bool,
) {
    let mut a: Vec<String> = [
        "-z",
        "now",
        "-z",
        "relro",
        "--hash-style=sysv",
        "--no-dynamic-linker",
        "--build-id=none",
        "-z",
        "max-page-size=4096",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    if let Some(soname) = soname {
        a.extend([
            "-shared".into(),
            "-soname".into(),
            soname.into(),
            format!("--version-script={}", version_script.unwrap_or("map")),
        ]);
    } else {
        a.extend([
            "-pie".into(),
            "-e".into(),
            "_start".into(),
            "--no-as-needed".into(),
        ]);
    }
    a.extend(libs.iter().map(|s| (*s).to_owned()));
    a.push(format!("{object_stem}.o"));
    if note {
        a.push(format!("{stem}-note.o"));
    }
    a.extend(["-o".into(), format!("{stem}.elf")]);
    run(out, "ld.lld", &a);
}
fn write_note(
    out: &Path,
    stem: &str,
    roles: u8,
    content: &[u8],
    service: &PackageServiceRequirements<'_>,
) -> AbiNote {
    let content = req::PackageContentRequirements::parse(content).unwrap();
    let ordinals: Vec<u32> = (0..content.len() as u32).collect();
    let mut imports = vec![
        0;
        native_notes::IMPORTS_HEADER_BYTES
            + native_notes::IMPORTS_RECORD_BYTES * content.len()
            + content.as_bytes().len()
    ];
    let n = native_notes::encode_imports(&content, &ordinals, &mut imports).unwrap();
    imports.truncate(n);
    let note = AbiNote {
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
    note.encode(&mut abi_bytes).unwrap();
    fs::write(out.join(format!("{stem}-abi.bin")), abi_bytes).unwrap();
    fs::write(out.join(format!("{stem}-imports.bin")), imports).unwrap();
    fs::write(out.join(format!("{stem}-note.S")), format!(
        ".section .note.scriptos.abi,\"a\",@note\n.balign 4\n.long 9,256,1\n.asciz \"ScriptOS\"\n.balign 4\n.incbin \"{stem}-abi.bin\"\n.section .note.scriptos.imports,\"a\",@note\n.balign 4\n.long 9,{n},2\n.asciz \"ScriptOS\"\n.balign 4\n.incbin \"{stem}-imports.bin\"\n.section .note.GNU-stack,\"\",@progbits\n" )).unwrap();
    asm(out, &format!("{stem}-note"));
    note
}
fn executable(note: AbiNote, object: u32, content_requirements: u64) -> Executable {
    Executable {
        object,
        format: Format::NativeElf,
        roles: note.roles,
        target_profile: note.target_profile,
        required_features: note.required_features,
        native_abi: note.native_abi,
        kernel_abi: note.kernel_abi,
        trap_abi: note.trap_abi,
        startup_abi: note.startup_abi,
        entry_contract: note.entry_contract,
        loader_profile: note.loader_profile,
        abi_requirement: note.abi_requirement,
        derived_policy: note.derived_policy,
        content_requirements,
        service_requirements: 0,
    }
}
fn encode_manifest(
    out: &Path,
    stem: &str,
    id: [u8; 32],
    objects: &[Object<'_>],
    raw_objects: &[&[u8]],
    execs: &[Executable],
    exports: &[Export<'_>],
    entries: &[Entry<'_>],
    content: &[u8],
    service: &PackageServiceRequirements<'_>,
    version: PackageVersion,
) -> [u8; 32] {
    let content = req::PackageContentRequirements::parse(content).unwrap();
    let names: Vec<_> = (0..content.len())
        .map(|i| format!("dependency-{}", content.get(i).unwrap().slot))
        .collect();
    let aliases: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(i, name)| ContentAlias {
            slot: content.get(i).unwrap().slot,
            name,
        })
        .collect();
    let input = ManifestInput {
        package_id: id,
        version,
        objects,
        executables: execs,
        entries,
        exports,
        interfaces: &[],
        states: &[],
        aliases: &aliases,
        content: &content,
        services: service,
    };
    let mut bytes = vec![0; pm::MAX_BYTES];
    let n = pm::encode(&input, &mut bytes).unwrap();
    bytes.truncate(n);
    let revision = PackageManifest::parse(&bytes).unwrap().revision_digest();
    let parsed = PackageManifest::parse(&bytes).unwrap();
    packaging::native_profile::check_package(&parsed, raw_objects).unwrap();
    fs::write(out.join(format!("{stem}.manifest")), bytes).unwrap();
    revision
}
fn main() {
    let mut args = std::env::args_os().skip(1);
    let out = PathBuf::from(args.next().expect("fresh output directory"));
    let key =
        SigningKey::from_pkcs8_der(&fs::read(args.next().expect("PKCS8 key")).unwrap()).unwrap();
    assert!(args.next().is_none(), "unexpected argument");
    fs::create_dir(&out).unwrap();
    let out = fs::canonicalize(out).unwrap();
    fs::write(
        out.join("map"),
        "LEFT_1 { global: answer; local: *; };\nRIGHT_1 { global: answer_alt; local: *; };\n",
    )
    .unwrap();
    fs::write(
        out.join("map-left"),
        "LEFT_1 { global: answer; local: *; };\n",
    )
    .unwrap();
    fs::write(
        out.join("map-right"),
        "RIGHT_1 { global: answer_alt; local: *; };\n",
    )
    .unwrap();
    let mut contract = vec![0; abi::MAX_BYTES];
    let n = abi::encode(
        RecordKind::RuntimeCode,
        &[
            Symbol {
                name: b"answer",
                version: b"LEFT_1",
                kind: 2,
                alignment: 2,
                size: 0,
            },
            Symbol {
                name: b"answer_alt",
                version: b"RIGHT_1",
                kind: 2,
                alignment: 2,
                size: 0,
            },
        ],
        &[
            "C11: int answer(void), version LEFT_1; int answer_alt(void), version RIGHT_1.",
            "RISC-V LP64 integer calling convention; no variadic calls, exceptions or unwind.",
            "Signed 32-bit int, alignment 4; no exposed aggregates, objects, pointers or TLS.",
            "No parameters, handles or owned memory are transferred.",
            "answer returns 1; answer_alt returns 2. No error result.",
            "Reentrant and thread-safe; no mutable state, constructors, destructors or initialization.",
        ],
        &mut contract,
    )
    .unwrap();
    contract.truncate(n);
    fs::write(out.join("api.contract"), &contract).unwrap();
    fs::write(out.join("a.S"), ".text\n.globl answer\n.type answer,@function\nanswer:\nli a0,1\nret\n.size answer,.-answer\n.symver answer,answer@LEFT_1\n").unwrap();
    fs::write(out.join("b.S"), ".text\n.globl answer_alt\n.type answer_alt,@function\nanswer_alt:\nli a0,2\nret\n.size answer_alt,.-answer_alt\n.symver answer_alt,answer_alt@RIGHT_1\n").unwrap();
    fs::write(
        out.join("e.S"),
        ".symver answer,answer@LEFT_1\n.symver answer_alt,answer_alt@RIGHT_1\n.text\n.globl _start\n_start:\nret\n.data\n.quad answer\n.quad answer_alt\n",
    )
    .unwrap();
    fs::write(out.join("p.S"), ".text\n.globl answer\n.type answer,@function\nanswer:\nli a0,1\nret\n.size answer,.-answer\n.symver answer,answer@LEFT_1\n.globl answer_alt\n.type answer_alt,@function\nanswer_alt:\nli a0,2\nret\n.size answer_alt,.-answer_alt\n.symver answer_alt,answer_alt@RIGHT_1\n").unwrap();
    for stem in ["a", "b", "e", "p"] {
        asm(&out, stem);
    }
    let mut empty_content = [0u8; 24];
    req::encode(&[], &mut empty_content).unwrap();
    let mut empty_service = [0u8; 24];
    svc::encode(&[], &mut empty_service).unwrap();
    let service = svc::PackageServiceRequirements::parse(&empty_service).unwrap();
    let p_note = write_note(&out, "p", ROLE_RUNTIME, &empty_content, &service);
    link(
        &out,
        "a",
        "a",
        Some("libleft.so"),
        Some("map-left"),
        &[],
        false,
    );
    link(
        &out,
        "b",
        "b",
        Some("libright.so"),
        Some("map-right"),
        &[],
        false,
    );
    link(
        &out,
        "p",
        "p",
        Some("libprovider.so"),
        Some("map"),
        &[],
        true,
    );
    link(&out, "e-seed", "e", None, None, &["a.elf", "b.elf"], false);
    let seed = fs::read(out.join("e-seed.elf")).unwrap();
    let dynamic =
        DynamicSymbols::parse(&seed).unwrap_or_else(|e| panic!("seed dynamic parse failed: {e:?}"));
    let mut content = vec![0; req::MAX_BYTES];
    let count = req::encode(
        &[
            PackageContentRequirement {
                slot: 1,
                kind: RecordKind::RuntimeCode,
                optional: false,
                provider_package_id: P_ID,
                version: VersionRange::exact(PackageVersion::new(1, 0, 0)),
                abi_contract: ContentAbiContract::parse(&contract).unwrap().digest(),
                symbol_version_set_digest: dynamic.requirement_digest(0).unwrap(),
                optional_revision_pin: [0; 32],
            },
            PackageContentRequirement {
                slot: 2,
                kind: RecordKind::RuntimeCode,
                optional: false,
                provider_package_id: P_ID,
                version: VersionRange::exact(PackageVersion::new(1, 0, 0)),
                abi_contract: ContentAbiContract::parse(&contract).unwrap().digest(),
                symbol_version_set_digest: dynamic.requirement_digest(1).unwrap(),
                optional_revision_pin: [0; 32],
            },
        ],
        &mut content,
    )
    .unwrap();
    content.truncate(count);
    let e_note = write_note(&out, "e", ROLE_ENTRY, &content, &service);
    link(&out, "e", "e", None, None, &["a.elf", "b.elf"], true);
    for stem in ["p", "e"] {
        run(
            &out,
            "llvm-objcopy",
            &[
                "--strip-sections".into(),
                format!("{stem}.elf"),
                format!("{stem}-no-sections.elf"),
            ],
        );
    }
    for (stem, provider) in [
        ("p", true),
        ("p-no-sections", true),
        ("e", false),
        ("e-no-sections", false),
    ] {
        let raw = fs::read(out.join(format!("{stem}.elf"))).unwrap();
        let entry_raw = (!provider).then(|| entry_contract::encode_core(e_note.entry_contract));
        let mut objects = vec![
            Object {
                path: "contracts/api",
                kind: ObjectKind::AbiContract,
                byte_length: contract.len() as u64,
                hash: pm::object_hash(&contract),
            },
            Object {
                path: if provider {
                    "lib/a.so"
                } else {
                    "program/entry"
                },
                kind: ObjectKind::NativeElf,
                byte_length: raw.len() as u64,
                hash: pm::object_hash(&raw),
            },
        ];
        let mut raws = vec![contract.as_slice(), raw.as_slice()];
        let note = if provider { p_note } else { e_note };
        let mut execs = vec![executable(note, 1, if provider { 0 } else { 3 })];
        if provider {
            objects.push(Object {
                path: "lib/b.so",
                ..objects[1]
            });
            raws.push(&raw);
            execs.push(executable(note, 2, 0));
        } else if let Some(ref entry_raw) = entry_raw {
            fs::write(out.join(format!("{stem}.entry-contract")), entry_raw).unwrap();
            objects.push(Object {
                path: "z/entry.contract",
                kind: ObjectKind::Metadata,
                byte_length: entry_raw.len() as u64,
                hash: pm::object_hash(entry_raw),
            });
            raws.push(entry_raw.as_slice());
        }
        let exports: Vec<_> = provider
            .then_some(Export {
                name: "provider",
                kind: RecordKind::RuntimeCode,
                objects: [6, 0, 0, 0],
                abi_contract: ContentAbiContract::parse(&contract).unwrap().digest(),
            })
            .into_iter()
            .collect();
        let entries: Vec<_> = (!provider)
            .then_some(Entry {
                name: "main",
                variants: 1,
                contract: note.entry_contract,
                ready_contract: [0; 32],
                contract_object: 2,
            })
            .into_iter()
            .collect();
        encode_manifest(
            &out,
            stem,
            if provider { P_ID } else { E_ID },
            &objects,
            &raws,
            &execs,
            &exports,
            &entries,
            if provider { &empty_content } else { &content },
            &service,
            PackageVersion::new(1, 0, 0),
        );
    }
    let mut stems = vec!["p", "p-no-sections", "e", "e-no-sections"];
    stems.extend(cycle::build(&out, &service));
    provenance::finish(&out, &stems, &key);
}
