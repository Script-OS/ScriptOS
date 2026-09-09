//! A real two-library dependency cycle; seed DSOs are link inputs only.
use super::*;

const CA_ID: [u8; 32] = [0xC1; 32];
const CB_ID: [u8; 32] = [0xC2; 32];

fn contract(out: &Path, stem: &str, name: &'static [u8]) -> Vec<u8> {
    let mut bytes = vec![0; abi::MAX_BYTES];
    let size = abi::encode(RecordKind::RuntimeCode,
        &[Symbol { name, version: b"SOS_CYCLE_1", kind: 2, alignment: 2, size: 0 }],
        &["int function(int depth); exact SOS_CYCLE_1 symbol version.",
          "RISC-V LP64 integer calling convention; no variadic calls or unwind.",
          "Signed 32-bit int, alignment 4; no exposed aggregates or TLS.",
          "No pointers, handles or ownership are transferred.",
          "For depth 0..16 returns a positive integer; outside this range returns 0.",
          "Reentrant; recursively calls its exact bound peer with depth minus one. No constructors or mutable state."],
        &mut bytes).unwrap();
    bytes.truncate(size);
    fs::write(out.join(format!("{stem}.contract")), &bytes).unwrap();
    bytes
}

fn content(raw: &[u8], id: [u8; 32], contract: &[u8]) -> Vec<u8> {
    let symbols = DynamicSymbols::parse(raw).unwrap();
    assert_eq!(symbols.needed().len(), 1);
    let mut bytes = vec![0; req::MAX_BYTES];
    let size = req::encode(
        &[PackageContentRequirement {
            slot: 1,
            kind: RecordKind::RuntimeCode,
            optional: false,
            provider_package_id: id,
            version: VersionRange::exact(PackageVersion::new(1, 0, 0)),
            abi_contract: ContentAbiContract::parse(contract).unwrap().digest(),
            symbol_version_set_digest: symbols.requirement_digest(0).unwrap(),
            optional_revision_pin: [0; 32],
        }],
        &mut bytes,
    )
    .unwrap();
    bytes.truncate(size);
    bytes
}

pub(super) fn build(out: &Path, service: &PackageServiceRequirements<'_>) -> Vec<&'static str> {
    let alpha = contract(out, "alpha", b"alpha");
    let beta = contract(out, "beta", b"beta");
    for (stem, own, peer, amount) in [("ca", "alpha", "beta", 1), ("cb", "beta", "alpha", 2)] {
        fs::write(
            out.join(format!("map-{stem}")),
            format!("SOS_CYCLE_1 {{ global: {own}; local: *; }};\n"),
        )
        .unwrap();
        fs::write(out.join(format!("{stem}.S")), format!(
            ".symver {peer},{peer}@SOS_CYCLE_1\n.text\n.p2align 1\n.globl {own}\n.type {own},@function\n{own}:\nli t0,16\nbgtu a0,t0,2f\nbeqz a0,1f\naddi sp,sp,-16\nsd ra,8(sp)\naddi a0,a0,-1\ncall {peer}@plt\naddi a0,a0,{amount}\nld ra,8(sp)\naddi sp,sp,16\nret\n1: li a0,{amount}\nret\n2: li a0,0\nret\n.size {own},.-{own}\n.section .note.GNU-stack,\"\",@progbits\n"
        )).unwrap();
        asm(out, stem);
    }
    fs::write(out.join("cb-stub.S"), ".text\n.globl beta\n.type beta,@function\nbeta:\nli a0,2\nret\n.size beta,.-beta\n.section .note.GNU-stack,\"\",@progbits\n").unwrap();
    asm(out, "cb-stub");
    link(
        out,
        "cb-stub",
        "cb-stub",
        Some("libcycle-b.so"),
        Some("map-cb"),
        &[],
        false,
    );
    link(
        out,
        "ca-seed",
        "ca",
        Some("libcycle-a.so"),
        Some("map-ca"),
        &["cb-stub.elf"],
        false,
    );
    link(
        out,
        "cb-seed",
        "cb",
        Some("libcycle-b.so"),
        Some("map-cb"),
        &["ca-seed.elf"],
        false,
    );
    let ca_content = content(&fs::read(out.join("ca-seed.elf")).unwrap(), CB_ID, &beta);
    let cb_content = content(&fs::read(out.join("cb-seed.elf")).unwrap(), CA_ID, &alpha);
    let ca_note = write_note(out, "ca", ROLE_RUNTIME, &ca_content, service);
    let cb_note = write_note(out, "cb", ROLE_RUNTIME, &cb_content, service);
    link(
        out,
        "ca",
        "ca",
        Some("libcycle-a.so"),
        Some("map-ca"),
        &["cb-seed.elf"],
        true,
    );
    link(
        out,
        "cb",
        "cb",
        Some("libcycle-b.so"),
        Some("map-cb"),
        &["ca.elf"],
        true,
    );
    link(
        out,
        "ca",
        "ca",
        Some("libcycle-a.so"),
        Some("map-ca"),
        &["cb.elf"],
        true,
    );

    fs::write(out.join("ce.S"), ".symver alpha,alpha@SOS_CYCLE_1\n.text\n.globl _start\n_start:\nret\n.data\n.p2align 3\n.quad alpha\n.section .note.GNU-stack,\"\",@progbits\n").unwrap();
    asm(out, "ce");
    link(out, "ce-seed", "ce", None, None, &["ca.elf"], false);
    let ce_content = content(&fs::read(out.join("ce-seed.elf")).unwrap(), CA_ID, &alpha);
    let ce_note = write_note(out, "ce", ROLE_ENTRY, &ce_content, service);
    link(out, "ce", "ce", None, None, &["ca.elf"], true);

    let mut stems = Vec::new();
    for (stem, stripped, id, note, requirements, exported) in [
        (
            "ca",
            "ca-no-sections",
            CA_ID,
            ca_note,
            ca_content.as_slice(),
            Some(&alpha),
        ),
        (
            "cb",
            "cb-no-sections",
            CB_ID,
            cb_note,
            cb_content.as_slice(),
            Some(&beta),
        ),
        (
            "ce",
            "ce-no-sections",
            [0xC3; 32],
            ce_note,
            ce_content.as_slice(),
            None,
        ),
    ] {
        run(
            out,
            "llvm-objcopy",
            &[
                "--strip-sections".into(),
                format!("{stem}.elf"),
                format!("{stripped}.elf"),
            ],
        );
        for name in [stem, stripped] {
            let raw = fs::read(out.join(format!("{name}.elf"))).unwrap();
            let entry_raw = (note.roles & ROLE_ENTRY != 0)
                .then(|| super::entry_contract::encode_core(note.entry_contract));
            let mut objects = vec![
                Object {
                    path: "contracts/alpha",
                    kind: ObjectKind::AbiContract,
                    byte_length: alpha.len() as u64,
                    hash: pm::object_hash(&alpha),
                },
                Object {
                    path: "contracts/beta",
                    kind: ObjectKind::AbiContract,
                    byte_length: beta.len() as u64,
                    hash: pm::object_hash(&beta),
                },
                Object {
                    path: "program/code",
                    kind: ObjectKind::NativeElf,
                    byte_length: raw.len() as u64,
                    hash: pm::object_hash(&raw),
                },
            ];
            let mut raw_objects = vec![&alpha[..], &beta[..], raw.as_slice()];
            if let Some(ref entry_raw) = entry_raw {
                fs::write(out.join(format!("{name}.entry-contract")), entry_raw).unwrap();
                objects.push(Object {
                    path: "z/entry.contract",
                    kind: ObjectKind::Metadata,
                    byte_length: entry_raw.len() as u64,
                    hash: pm::object_hash(entry_raw),
                });
                raw_objects.push(entry_raw.as_slice());
            }
            let exports: Vec<_> = exported
                .into_iter()
                .map(|contract| Export {
                    name: "runtime",
                    kind: RecordKind::RuntimeCode,
                    objects: [4, 0, 0, 0],
                    abi_contract: ContentAbiContract::parse(contract).unwrap().digest(),
                })
                .collect();
            let entries: Vec<_> = (note.roles & ROLE_ENTRY != 0)
                .then_some(Entry {
                    name: "main",
                    variants: 1,
                    contract: note.entry_contract,
                    ready_contract: [0; 32],
                    contract_object: 3,
                })
                .into_iter()
                .collect();
            encode_manifest(
                out,
                name,
                id,
                &objects,
                &raw_objects,
                &[executable(note, 2, 1)],
                &exports,
                &entries,
                requirements,
                service,
                PackageVersion::new(1, 0, 0),
            );
            stems.push(name);
        }
    }
    stems
}
