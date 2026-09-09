//! Real linked two-import ELF corpus, checked through package admission before
//! deriving code members. Host relocation bytes are not mapped/executed code.
use object::elf;
use packaging::dependency_bindings::{
    ContentBinding, ContentProvider, DependencyBindings, NativeCodeClosure, NativeCodeEdge,
    PackageInput,
};
use packaging::native_elf::NativeElfDeclarations;
use packaging::native_load::NativeLoadRecipe;
use shared::build_provenance::{provenance_signing_key_id, TrustedProvenanceKey};

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!("fixtures/native-closure/", $name)).as_slice()
    };
}

fn package(entry: bool, stripped: bool) -> PackageInput<'static> {
    match (entry, stripped) {
        (true, false) => {
            const {
                PackageInput {
                    manifest: fixture!("e.manifest"),
                    objects: &[
                        fixture!("api.contract"),
                        fixture!("e.elf"),
                        fixture!("e.entry-contract"),
                    ],
                    provenance: fixture!("e.provenance"),
                }
            }
        }
        (true, true) => {
            const {
                PackageInput {
                    manifest: fixture!("e-no-sections.manifest"),
                    objects: &[
                        fixture!("api.contract"),
                        fixture!("e-no-sections.elf"),
                        fixture!("e.entry-contract"),
                    ],
                    provenance: fixture!("e-no-sections.provenance"),
                }
            }
        }
        (false, false) => {
            const {
                PackageInput {
                    manifest: fixture!("p.manifest"),
                    objects: &[
                        fixture!("api.contract"),
                        fixture!("p.elf"),
                        fixture!("p.elf"),
                    ],
                    provenance: fixture!("p.provenance"),
                }
            }
        }
        (false, true) => {
            const {
                PackageInput {
                    manifest: fixture!("p-no-sections.manifest"),
                    objects: &[
                        fixture!("api.contract"),
                        fixture!("p-no-sections.elf"),
                        fixture!("p-no-sections.elf"),
                    ],
                    provenance: fixture!("p-no-sections.provenance"),
                }
            }
        }
    }
}

fn cycle_package(node: u16, stripped: bool) -> PackageInput<'static> {
    macro_rules! input {
        ($stem:literal $(, $entry:literal)?) => {
            const {
                PackageInput {
                    manifest: include_bytes!(concat!(
                        "fixtures/native-closure/",
                        $stem,
                        ".manifest"
                    )),
                    objects: &[
                        fixture!("alpha.contract"),
                        fixture!("beta.contract"),
                        include_bytes!(concat!("fixtures/native-closure/", $stem, ".elf")),
                        $(fixture!($entry),)?
                    ],
                    provenance: include_bytes!(concat!(
                        "fixtures/native-closure/",
                        $stem,
                        ".provenance"
                    )),
                }
            }
        };
    }
    match (node, stripped) {
        (0, false) => input!("ce", "ce.entry-contract"),
        (0, true) => input!("ce-no-sections", "ce.entry-contract"),
        (1, false) => input!("ca"),
        (1, true) => input!("ca-no-sections"),
        (2, false) => input!("cb"),
        (2, true) => input!("cb-no-sections"),
        _ => unreachable!(),
    }
}

fn check<'a>(inputs: &[PackageInput<'a>], bindings: &[ContentBinding]) -> DependencyBindings<'a> {
    let public = *include_bytes!("fixtures/native-closure/builder.pub");
    let key = TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap();
    DependencyBindings::check(inputs, bindings, &[], 1, &[key]).unwrap()
}

fn binding(root: u16, slot: u32, provider: u16, executable: u16) -> ContentBinding {
    ContentBinding {
        consumer: root,
        slot,
        provider: Some(ContentProvider {
            node: provider,
            export: 0,
            executable: Some(executable),
        }),
    }
}

fn edge(slot: u32, provider: u16) -> NativeCodeEdge {
    NativeCodeEdge {
        consumer: 0,
        slot,
        provider,
        export: 0,
    }
}

// Consume the selected members and match each checked slot back to the ELF's
// actual NEEDED ordinal. No caller-supplied extra provider or implicit SONAME
// resolver is involved. This is a test adapter, not an authoritative LoadPlan.
fn verify_relocations(inputs: &[PackageInput<'_>], closure: &NativeCodeClosure) {
    let raw: Vec<_> = closure
        .members()
        .iter()
        .map(|m| inputs[m.node as usize].objects[m.object as usize])
        .collect();
    let recipes: Vec<_> = raw
        .iter()
        .map(|raw| NativeLoadRecipe::parse(raw).unwrap())
        .collect();
    let bases: Vec<_> = (0..recipes.len())
        .map(|i| 0x100_0000 + i as u64 * 0x100_0000)
        .collect();
    let mut checked_imports = 0;
    for (index, recipe) in recipes.iter().enumerate() {
        let notes = NativeElfDeclarations::parse(raw[index]).unwrap();
        let mut providers = vec![None; recipe.symbols().needed().len()];
        for edge in closure
            .edges()
            .iter()
            .filter(|edge| edge.consumer as usize == index)
        {
            let ordinal = (0..notes.imports().len())
                .map(|i| notes.imports().get(i).unwrap())
                .find(|(_, requirement)| requirement.slot == edge.slot)
                .unwrap()
                .0 as usize;
            assert!(providers[ordinal].replace(edge.provider as usize).is_none());
        }
        let providers: Vec<_> = providers.into_iter().map(Option::unwrap).collect();
        let bindings: Vec<_> = providers.iter().map(|&i| (&recipes[i], bases[i])).collect();
        let size = recipe.image_bytes() as usize;
        let mut image = vec![0xa5; size + 16];
        assert_eq!(
            recipe.materialize(bases[index], &bindings, &mut image),
            Ok(size)
        );
        assert_eq!(&image[size..], &[0xa5; 16]);
        for relocation in recipe.relocations() {
            let expected = if relocation.kind == elf::R_RISCV_RELATIVE {
                bases[index].checked_add_signed(relocation.addend).unwrap()
            } else {
                assert!(matches!(
                    relocation.kind,
                    elf::R_RISCV_64 | elf::R_RISCV_JUMP_SLOT
                ));
                let import = recipe
                    .symbols()
                    .imports()
                    .iter()
                    .find(|s| s.dynsym_index == relocation.symbol)
                    .unwrap();
                let provider = providers[import.needed_ordinal as usize];
                let export = recipes[provider]
                    .symbols()
                    .exports()
                    .iter()
                    .find(|s| s.name == import.name && s.version == import.version)
                    .unwrap();
                checked_imports += 1;
                (bases[provider] + export.value)
                    .checked_add_signed(relocation.addend)
                    .unwrap()
            };
            let at = relocation.offset as usize;
            assert_eq!(
                u64::from_le_bytes(image[at..at + 8].try_into().unwrap()),
                expected
            );
        }
        for page in (0..recipe.image_bytes()).step_by(4096) {
            if let Some(flags) = recipe.final_page_flags(page) {
                assert_ne!(flags & (elf::PF_W | elf::PF_X), elf::PF_W | elf::PF_X);
            }
        }
    }
    assert!(checked_imports >= 2);
}

#[test]
fn real_two_imports_preserve_shared_variant_distinct_variants_and_distinct_nodes() {
    for stripped in [false, true] {
        let inputs = [
            package(true, stripped),
            package(false, stripped),
            package(false, stripped),
        ];
        let root = NativeElfDeclarations::parse(inputs[0].objects[1]).unwrap();
        let symbols = root.check_dynamic_symbols().unwrap();
        assert_eq!(symbols.needed().len(), 2);
        for ordinal in 0..2 {
            assert!(symbols
                .imports()
                .iter()
                .any(|s| s.needed_ordinal == ordinal));
        }
        let mut projections = Vec::new();
        for (second_node, second_variant, expected_members) in
            [(1, 0, 2), (1, 1, 3), (2, 0, 3), (2, 1, 3)]
        {
            let bindings = [
                binding(0, 1, 1, 0),
                binding(0, 2, second_node, second_variant),
            ];
            let graph = check(&inputs, &bindings);
            let closure = graph.native_code_closure(0, 0, 0).unwrap();
            let closure = graph
                .check_native_code_projection(0, &closure.code_projection())
                .unwrap();
            assert_eq!(closure.members().len(), expected_members);
            assert_eq!(closure.members()[1].node, 1);
            assert_eq!(closure.members()[1].executable, 0);
            assert_eq!(
                closure.edges(),
                &[
                    edge(1, 1),
                    edge(2, if expected_members == 2 { 1 } else { 2 })
                ]
            );
            if expected_members == 3 {
                let last = &closure.members()[2];
                assert_eq!(
                    (last.node, last.executable, last.object),
                    (second_node, second_variant, second_variant + 1)
                );
                assert_eq!(last.package_revision, closure.members()[1].package_revision);
                assert_eq!(last.object_hash, closure.members()[1].object_hash);
            }
            assert!(closure.services().is_empty());
            verify_relocations(&inputs, &closure);
            projections.push(closure.code_projection());
        }
        for i in 0..projections.len() {
            for j in 0..i {
                assert_ne!(projections[i], projections[j]);
            }
        }
        // The same selected executables/objects can belong to one package node
        // or two identical package nodes. Only that topology field changes.
        let differing: Vec<_> = projections[1]
            .iter()
            .zip(&projections[3])
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(differing, [4 + 72 + 16 + 72]);
    }
}

#[test]
fn shared_and_distinct_code_topology_survives_every_input_node_permutation() {
    for (second_node, variant) in [(1, 0), (1, 1), (2, 0), (2, 1)] {
        let inputs = [
            package(true, false),
            package(false, false),
            package(false, false),
        ];
        let original = check(
            &inputs,
            &[binding(0, 1, 1, 0), binding(0, 2, second_node, variant)],
        )
        .native_code_closure(0, 0, 0)
        .unwrap()
        .code_projection();
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let renamed = |node| order.iter().position(|&n| n == node).unwrap() as u16;
            let inputs = order.map(|n| package(n == 0, false));
            let root = renamed(0);
            let graph = check(
                &inputs,
                &[
                    binding(root, 1, renamed(1), 0),
                    binding(root, 2, renamed(second_node), variant),
                ],
            );
            let closure = graph.native_code_closure(root, 0, 0).unwrap();
            let closure = graph
                .check_native_code_projection(root, &closure.code_projection())
                .unwrap();
            assert_eq!(closure.code_projection(), original);
        }
    }
}

#[test]
fn real_runtime_cycle_is_finite_and_all_members_relocate_after_node_relabelling() {
    for stripped in [false, true] {
        let mut original = None;
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let renamed = |node| order.iter().position(|&n| n == node).unwrap() as u16;
            let inputs = order.map(|n| cycle_package(n, stripped));
            let mut choices = [
                binding(renamed(0), 1, renamed(1), 0),
                binding(renamed(1), 1, renamed(2), 0),
                binding(renamed(2), 1, renamed(1), 0),
            ];
            choices.sort_by_key(|b| b.consumer);
            let graph = check(&inputs, &choices);
            let closure = graph.native_code_closure(renamed(0), 0, 0).unwrap();
            let closure = graph
                .check_native_code_projection(renamed(0), &closure.code_projection())
                .unwrap();
            assert_eq!(closure.members().len(), 3);
            assert_eq!(
                closure
                    .members()
                    .iter()
                    .map(|m| (m.node, m.executable, m.object))
                    .collect::<Vec<_>>(),
                (0..3).map(|n| (renamed(n), 0, 2)).collect::<Vec<_>>()
            );
            assert_eq!(
                closure.edges(),
                &[
                    edge(1, 1),
                    NativeCodeEdge {
                        consumer: 1,
                        provider: 2,
                        ..edge(1, 0)
                    },
                    NativeCodeEdge {
                        consumer: 2,
                        provider: 1,
                        ..edge(1, 0)
                    },
                ]
            );
            assert!(closure.services().is_empty());
            verify_relocations(&inputs, &closure);
            let bytes = closure.code_projection();
            if let Some(ref previous) = original {
                assert_eq!(&bytes, previous);
            }
            original = Some(bytes);
        }
    }
}

#[test]
fn signed_provenance_binds_actual_source_tool_and_command_records() {
    use packaging::native_elf::verify_package_provenance;
    use shared::package_manifest::PackageManifest;
    let public = *include_bytes!("fixtures/native-closure/builder.pub");
    let key = TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap();
    for stripped in [false, true] {
        for input in [
            package(true, stripped),
            package(false, stripped),
            cycle_package(0, stripped),
            cycle_package(1, stripped),
            cycle_package(2, stripped),
        ] {
            let manifest = PackageManifest::parse(input.manifest).unwrap();
            let fact =
                verify_package_provenance(&manifest, input.objects, input.provenance, 1, &[key])
                    .unwrap();
            let p = fact.payload();
            for (digest, record) in [
                (p.source_revision_digest, fixture!("source-revision.record")),
                (p.source_content_digest, fixture!("source-content.record")),
                (p.compiler_identity_digest, fixture!("compiler.record")),
                (p.target_spec_digest, fixture!("target-spec.record")),
                (p.cargo_invocation_digest, fixture!("cargo.record")),
                (p.codegen_flags_digest, fixture!("commands.record")),
                (p.linker_script_digest, fixture!("linker-script.record")),
                (p.build_environment_digest, fixture!("environment.record")),
                (p.builder_identity, fixture!("builder.record")),
            ] {
                assert_eq!(digest, *blake3::hash(record).as_bytes());
            }
        }
    }
    let archive = fixture!("source-content.record");
    let count = u32::from_le_bytes(archive[..4].try_into().unwrap());
    let mut cursor = 4;
    let mut index = String::from("ScriptOS Native closure source snapshot v1\n");
    let mut names = Vec::new();
    for _ in 0..count {
        let n = u32::from_le_bytes(archive[cursor..cursor + 4].try_into().unwrap()) as usize;
        cursor += 4;
        let name = std::str::from_utf8(&archive[cursor..cursor + n]).unwrap();
        cursor += n;
        let n = u64::from_le_bytes(archive[cursor..cursor + 8].try_into().unwrap()) as usize;
        cursor += 8;
        let bytes = &archive[cursor..cursor + n];
        cursor += n;
        index.push_str(&format!("{name}: {}\n", blake3::hash(bytes)));
        names.push(name);
    }
    assert_eq!(cursor, archive.len());
    assert_eq!(index.as_bytes(), fixture!("source-revision.record"));
    assert!(names.windows(2).all(|w| w[0] < w[1]));
    for name in [
        "generator.rs",
        "closure_provenance.rs",
        "closure_cycle.rs",
        "entry_contract.rs",
        "e.entry-contract",
        "ce.entry-contract",
        "a.S",
        "b.S",
        "p.S",
        "e.S",
        "ca.S",
        "cb.S",
        "ce.S",
        "cb-stub.S",
        "map",
        "map-ca",
        "map-cb",
        "ca-abi.bin",
        "e-imports.bin",
    ] {
        assert!(names.contains(&name), "missing actual build input {name}");
    }
}
