//! Real linked two-import ELF corpus, checked through package admission before
//! deriving code members. Host relocation bytes are not mapped/executed code.
use object::elf;
use packaging::dependency_bindings::{
    ContentBinding, ContentProvider, DependencyBindings, NativeCodeClosure, NativeCodeEdge,
    PackageInput,
};
use packaging::external_views::ExternalViews;
use packaging::initial_capability_bindings::{
    Deployment, DeploymentRealm, GrantChoice, GrantLimits, SlotChoice, Source,
};
use packaging::namespace_bindings::{
    ActionView, ActionVisibility, NamespaceBindings, NamespaceInput, TmpPolicy,
};
use packaging::native_capability_bindings::{InstanceInput, NativeCapabilityBindings};
use packaging::native_deployment_bindings::{
    NativeDeploymentBindings, UserLimits, WorkspaceIsolation, WorkspacePolicy,
};
use packaging::native_elf::NativeElfDeclarations;
use packaging::native_load::NativeLoadRecipe;
use packaging::native_load_plan::{NativeLoadPlacement, NativeLoadPlan};
use packaging::state_bindings::{self, StateBindings};
use shared::build_provenance::{provenance_signing_key_id, TrustedProvenanceKey};
use shared::entry_contract::Purpose;
use shared::environment_policy::EnvironmentPolicy;
use shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER;
use shared::resource_policy::ResourceLimits;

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

fn with_checked_plan(
    inputs: &[PackageInput<'static>],
    bindings: &[ContentBinding],
    root: u16,
    run: impl FnOnce(&NativeLoadPlan<'_>, &NativeDeploymentBindings<'_, '_>),
) {
    let graph = check(inputs, bindings);
    let state_inputs: Vec<_> = inputs
        .iter()
        .map(|input| state_bindings::PackageInput {
            manifest: input.manifest,
            objects: input.objects,
            workspace: 7,
            user: Some(11),
        })
        .collect();
    let states = StateBindings::check(&state_inputs, &[]).unwrap();
    let views = ExternalViews::check(&[]).unwrap();
    let namespace = NamespaceBindings::check(
        &graph,
        &states,
        &views,
        NamespaceInput {
            node: root,
            workspace: 7,
            user: Some(11),
            deployment: "consumer",
            actions: ActionView {
                assembler_deployment: "assembler",
                visibility: ActionVisibility::AllAuthorized,
            },
            tmp: TmpPolicy {
                max_bytes: 0,
                max_entries: 0,
            },
            aliases: &[],
            data: &[],
            mounts: &[],
        },
    )
    .unwrap();
    let contract = graph.entry_contract(root, 0).unwrap();
    let choices: Vec<_> = (0..contract.slot_count())
        .map(|index| {
            let slot = contract.slot(index).unwrap();
            let source = match slot.purpose {
                Purpose::ProcessSelf => Source::ProcessSelf,
                Purpose::Namespace => Source::Namespace,
                _ => panic!("unexpected service slot in native closure fixture"),
            };
            SlotChoice {
                target_slot: slot.target_slot,
                grant: Some(GrantChoice {
                    source,
                    limits: GrantLimits {
                        rights: if matches!(source, Source::ProcessSelf) {
                            PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER
                        } else {
                            0
                        },
                        operation_budget: 1,
                        max_lease_ticks: 1,
                        delegation_depth: 0,
                    },
                }),
            }
        })
        .collect();
    let capabilities = NativeCapabilityBindings::check(
        &graph,
        &[InstanceInput {
            root,
            entry: 0,
            executable: 0,
            deployment: Deployment {
                workspace: 7,
                realm: DeploymentRealm::User(11),
                key: "consumer",
            },
            namespace: &namespace,
            uses: &[],
            policies: &[],
            choices: &choices,
            environment: EnvironmentPolicy::NoEnvironment,
        }],
        &[],
    )
    .unwrap();
    let limits = ResourceLimits {
        period_ns: 1_000,
        cpu_time_ns: 1_000,
        io_bytes: 0,
        virtual_pages: 8,
        preserve_pages: 8,
        resident_pages: 8,
        io_queue_entries: 0,
        processes: 1,
        threads: 1,
        handle_entries: 2,
        inbound_invocations: 0,
    };
    let owner = WorkspacePolicy {
        workspace: 7,
        isolation: WorkspaceIsolation::VirtualMachine,
        assembler_deployment: "assembler",
        limits,
    };
    let deployment = NativeDeploymentBindings::check(
        &capabilities,
        &[owner],
        &[UserLimits {
            workspace: 7,
            user: 11,
            limits,
        }],
        &[limits],
        &[],
        &[],
    )
    .unwrap();
    let plan = NativeLoadPlan::check(&deployment, owner, 0).unwrap();
    run(&plan, &deployment);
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

fn assert_plan_member_materializes(placement: &NativeLoadPlacement<'_, '_>, index: usize) {
    let plan = placement.plan();
    let bases = placement.bases();
    let member = &plan.members()[index];
    assert_eq!(
        member.relocations().len(),
        member.recipe().relocations().len()
    );
    let size = member.recipe().image_bytes() as usize;
    let mut image = vec![0xa5; size + 16];
    assert_eq!(placement.materialize(index as u16, &mut image), Ok(size));
    assert_eq!(&image[size..], &[0xa5; 16]);
    for offset in (0..member.recipe().image_bytes()).step_by(4096) {
        let mut page = [0xa5; 4096];
        if member.recipe().final_page_flags(offset).is_some() {
            placement
                .materialize_page(index as u16, offset, &mut page)
                .unwrap();
            assert_eq!(&page[..], &image[offset as usize..offset as usize + 4096]);
        } else {
            assert!(placement
                .materialize_page(index as u16, offset, &mut page)
                .is_err());
            assert_eq!(page, [0xa5; 4096]);
        }
    }
    for bound in member.relocations() {
        let value = bases[usize::from(bound.target_member)]
            .checked_add(bound.value)
            .unwrap();
        let at = bound.offset as usize;
        assert_eq!(
            u64::from_le_bytes(image[at..at + 8].try_into().unwrap()),
            value
        );
    }
    for (raw, bound) in member
        .recipe()
        .relocations()
        .iter()
        .zip(member.relocations())
    {
        assert_eq!(bound.offset, raw.offset);
        let (target, value) = if raw.kind == elf::R_RISCV_RELATIVE {
            (index as u16, raw.addend as u64)
        } else if let Some(import) = member
            .recipe()
            .symbols()
            .imports()
            .iter()
            .find(|import| import.dynsym_index == raw.symbol)
        {
            let target = member.providers()[import.needed_ordinal as usize];
            let export = plan.members()[usize::from(target)]
                .recipe()
                .symbols()
                .exports()
                .iter()
                .find(|export| export.name == import.name && export.version == import.version)
                .unwrap();
            (target, export.value.checked_add_signed(raw.addend).unwrap())
        } else {
            panic!("unexpected local relocation in native closure fixture")
        };
        assert_eq!((bound.target_member, bound.value), (target, value));
    }

    for segment in member.recipe().segments() {
        let file_end = (segment.address + segment.file_bytes) as usize;
        let memory_end = (segment.address + segment.memory_bytes) as usize;
        for offset in file_end..memory_end {
            let relocated = member.relocations().iter().any(|relocation| {
                let start = relocation.offset as usize;
                offset >= start && offset < start + 8
            });
            if !relocated {
                assert_eq!(image[offset], 0, "nonzero BSS at {offset:#x}");
            }
        }
    }
    for page in (0..member.recipe().image_bytes()).step_by(4096) {
        let expected = member
            .recipe()
            .segments()
            .iter()
            .find(|segment| {
                let start = segment.address & !(4096 - 1);
                let end = (segment.address + segment.memory_bytes + 4095) & !(4096 - 1);
                page >= start && page < end
            })
            .map(|segment| {
                let (relro_start, relro_end) = member.recipe().relro_pages();
                if page >= relro_start && page < relro_end {
                    elf::PF_R
                } else {
                    segment.flags
                }
            });
        assert_eq!(member.recipe().final_page_flags(page), expected);
    }
    assert_eq!(member.recipe().final_page_flags(4095), None);
    assert_eq!(
        member
            .recipe()
            .final_page_flags(member.recipe().image_bytes()),
        None
    );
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
fn checked_load_plan_binds_real_members_and_relocations() {
    for stripped in [false, true] {
        for (second_node, second_variant, expected_members) in
            [(1, 0, 2), (1, 1, 3), (2, 0, 3), (2, 1, 3)]
        {
            let inputs = [
                package(true, stripped),
                package(false, stripped),
                package(false, stripped),
            ];
            let bindings = [
                binding(0, 1, 1, 0),
                binding(0, 2, second_node, second_variant),
            ];
            let graph = check(&inputs, &bindings);
            let closure = graph.native_code_closure(0, 0, 0).unwrap();
            with_checked_plan(&inputs, &bindings, 0, |plan, _deployment| {
                assert_eq!(plan.members().len(), expected_members);
                assert_eq!(
                    plan.members()[0].providers(),
                    &[1, if expected_members == 2 { 1 } else { 2 }]
                );
                let bases: Vec<_> = (0..plan.members().len())
                    .map(|i| 0x100_0000 + i as u64 * 0x100_0000)
                    .collect();
                let placement = plan.place(&bases).unwrap();
                for index in 0..plan.members().len() {
                    assert_plan_member_materializes(&placement, index);
                }
                assert_eq!(plan.members().len(), closure.members().len());
                for (index, member) in plan.members().iter().enumerate() {
                    let raw = inputs[closure.members()[index].node as usize].objects
                        [closure.members()[index].object as usize];
                    let declarations = NativeElfDeclarations::parse(raw).unwrap();
                    let mut expected = vec![u16::MAX; member.providers().len()];
                    for i in 0..declarations.imports().len() {
                        let (ordinal, requirement) = declarations.imports().get(i).unwrap();
                        let edge = closure
                            .edges()
                            .iter()
                            .find(|edge| {
                                usize::from(edge.consumer) == index && edge.slot == requirement.slot
                            })
                            .unwrap();
                        expected[ordinal as usize] = edge.provider;
                    }
                    assert_eq!(member.providers(), expected);
                }
            });
        }
    }
}

#[test]
fn checked_load_plan_projection_tracks_topology_but_survives_node_relabelling_and_cycles() {
    let make = |second_node| {
        let inputs = [
            package(true, false),
            package(false, false),
            package(false, false),
        ];
        let bindings = [binding(0, 1, 1, 0), binding(0, 2, second_node, 0)];
        let mut value = None;
        with_checked_plan(&inputs, &bindings, 0, |plan, _| {
            value = Some((plan.projection(), plan.content_digest()));
        });
        value.unwrap()
    };
    let (shared_projection, shared_digest) = make(1);
    let (distinct_projection, distinct_digest) = make(2);
    assert_ne!(shared_projection, distinct_projection);
    assert_ne!(shared_digest, distinct_digest);

    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let renamed = |node| order.iter().position(|&n| n == node).unwrap() as u16;
        let inputs = order.map(|node| package(node == 0, false));
        let bindings = [
            binding(renamed(0), 1, renamed(1), 0),
            binding(renamed(0), 2, renamed(1), 0),
        ];
        with_checked_plan(&inputs, &bindings, renamed(0), |plan, _| {
            assert_eq!(plan.projection(), shared_projection);
            assert_eq!(plan.content_digest(), shared_digest);
        });
    }

    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let renamed = |node| order.iter().position(|&n| n == node).unwrap() as u16;
        let inputs = order.map(|node| cycle_package(node, false));
        let mut bindings = vec![
            binding(renamed(0), 1, renamed(1), 0),
            binding(renamed(1), 1, renamed(2), 0),
            binding(renamed(2), 1, renamed(1), 0),
        ];
        bindings.sort_by_key(|binding| (binding.consumer, binding.slot));
        with_checked_plan(&inputs, &bindings, renamed(0), |plan, _| {
            assert_eq!(plan.members().len(), 3);
            assert_eq!(plan.members()[0].providers(), &[1]);
            assert_eq!(plan.members()[1].providers(), &[2]);
            assert_eq!(plan.members()[2].providers(), &[1]);
        });
    }
}

#[test]
fn checked_load_plan_rejects_overlap_of_distinct_identical_members_without_output_write() {
    let inputs = [
        package(true, false),
        package(false, false),
        package(false, false),
    ];
    let bindings = [binding(0, 1, 1, 0), binding(0, 2, 2, 0)];
    with_checked_plan(&inputs, &bindings, 0, |plan, _deployment| {
        let assert_place_failure = |bases: &[u64], member, expected| {
            let output_bytes = plan.members()[member as usize].recipe().image_bytes() as usize;
            let mut output = vec![0xa5; output_bytes + 16];
            let before = output.clone();
            assert_eq!(
                plan.place(bases)
                    .and_then(|placement| placement.materialize(member, &mut output)),
                Err(expected)
            );
            assert_eq!(output, before);
        };
        let assert_failure =
            |placement: &NativeLoadPlacement<'_, '_>, member, output_len, expected| {
                let mut output = vec![0xa5; output_len];
                let before = output.clone();
                assert_eq!(placement.materialize(member, &mut output), Err(expected));
                assert_eq!(output, before);
            };
        // Placement validates every member, including a later member that has
        // not been requested for materialization.
        assert_place_failure(
            &[0x100_0000, 0x200_0000, 0x200_0000],
            0,
            packaging::native_load_plan::Error::Recipe(packaging::native_load::Error::Overlap),
        );
        assert_place_failure(
            &[0x100_0001, 0x200_0000, 0x300_0000],
            0,
            packaging::native_load_plan::Error::Recipe(packaging::native_load::Error::Address),
        );
        assert_place_failure(
            &[u64::MAX, 0x200_0000, 0x300_0000],
            0,
            packaging::native_load_plan::Error::Recipe(packaging::native_load::Error::Address),
        );
        assert_place_failure(
            &[0x100_0000, 0x200_0000, 0x300_0001],
            0,
            packaging::native_load_plan::Error::Recipe(packaging::native_load::Error::Address),
        );
        assert_place_failure(
            &[0x100_0000, 0x200_0000, u64::MAX],
            0,
            packaging::native_load_plan::Error::Recipe(packaging::native_load::Error::Address),
        );
        assert_place_failure(
            &[0x100_0000, 0x200_0000],
            0,
            packaging::native_load_plan::Error::Reference,
        );
        assert_place_failure(
            &[0x100_0000, 0x200_0000, 0x300_0000, 0x400_0000],
            0,
            packaging::native_load_plan::Error::Reference,
        );

        let bases = [0x100_0000, 0x200_0000, 0x300_0000];
        let placement = plan.place(&bases).unwrap();
        assert_failure(
            &placement,
            0,
            plan.members()[0].recipe().image_bytes() as usize - 1,
            packaging::native_load_plan::Error::Recipe(
                packaging::native_load::Error::OutputTooSmall,
            ),
        );
        assert_failure(
            &placement,
            99,
            plan.members()[0].recipe().image_bytes() as usize + 16,
            packaging::native_load_plan::Error::Reference,
        );
        for index in 0..plan.members().len() {
            assert_plan_member_materializes(&placement, index);
        }
    });

    let inputs = [
        cycle_package(0, false),
        cycle_package(1, false),
        cycle_package(2, false),
    ];
    let bindings = [
        binding(0, 1, 1, 0),
        binding(1, 1, 2, 0),
        binding(2, 1, 1, 0),
    ];
    with_checked_plan(&inputs, &bindings, 0, |plan, _deployment| {
        let bases = [0x100_0001, 0x200_0000, 0x300_0000];
        let mut output = vec![0xa5; plan.members()[1].recipe().image_bytes() as usize + 16];
        let before = output.clone();
        assert_eq!(
            plan.place(&bases)
                .and_then(|placement| placement.materialize(1, &mut output)),
            Err(packaging::native_load_plan::Error::Recipe(
                packaging::native_load::Error::Address
            ))
        );
        assert_eq!(output, before);
    });
}

#[test]
#[ignore = "explicit host geometry observation; no timing threshold or guest budget claim"]
fn checked_placement_materializes_scaled_real_closures() {
    use std::hint::black_box;
    use std::time::Instant;

    for count in [4usize, 8, 16, 32, 64] {
        let inputs: Vec<_> = (0..count)
            .map(|node| {
                cycle_package(
                    if node == 0 {
                        0
                    } else if node % 2 == 1 {
                        1
                    } else {
                        2
                    },
                    false,
                )
            })
            .collect();
        let choices: Vec<_> = (0..count)
            .map(|node| {
                let provider = if node + 1 < count { node + 1 } else { node - 1 };
                binding(node as u16, 1, provider as u16, 0)
            })
            .collect();
        with_checked_plan(&inputs, &choices, 0, |plan, _| {
            assert_eq!(plan.members().len(), count);
            let bases: Vec<_> = (0..count)
                .map(|index| 0x100_0000 + index as u64 * 0x100_0000)
                .collect();
            let placement = plan.place(&bases).unwrap();
            let mut outputs: Vec<_> = plan
                .members()
                .iter()
                .map(|member| vec![0xa5; member.recipe().image_bytes() as usize + 16])
                .collect();
            for (index, output) in outputs.iter_mut().enumerate() {
                assert_plan_member_materializes(&placement, index);
                let providers: Vec<_> = plan.members()[index]
                    .providers()
                    .iter()
                    .map(|&provider| {
                        (
                            plan.members()[provider as usize].recipe(),
                            bases[provider as usize],
                        )
                    })
                    .collect();
                let mut expected = output.clone();
                let size = plan.members()[index]
                    .recipe()
                    .materialize(bases[index], &providers, &mut expected)
                    .unwrap();
                assert_eq!(placement.materialize(index as u16, output), Ok(size));
                assert_eq!(output, &expected);
            }
            let rounds = 100usize;
            let mut samples_ns = Vec::new();
            for _ in 0..3 {
                let start = Instant::now();
                for _ in 0..rounds {
                    // Include one complete placement check in every batch.
                    let placement = plan.place(black_box(&bases)).unwrap();
                    for (index, output) in outputs.iter_mut().enumerate() {
                        assert!(
                            black_box(placement.materialize(index as u16, black_box(output)))
                                .is_ok()
                        );
                    }
                }
                samples_ns.push(start.elapsed().as_nanos());
            }
            println!(
                "PLACEMENT members={count} rounds={rounds} trials=3 samples_ns={samples_ns:?} whole_closure_overlap_pairs={} image_bytes={}",
                count * (count - 1) / 2,
                plan.members().iter().map(|member| member.recipe().image_bytes()).sum::<u64>()
            );
        });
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
        let mut plan_original = None;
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
            with_checked_plan(&inputs, &choices, renamed(0), |plan, _| {
                assert_eq!(plan.members().len(), 3);
                let bases = [0x100_0000, 0x200_0000, 0x300_0000];
                let placement = plan.place(&bases).unwrap();
                for index in 0..plan.members().len() {
                    assert_plan_member_materializes(&placement, index);
                }
                let projection = plan.projection();
                let digest = plan.content_digest();
                if let Some((previous_projection, previous_digest)) = &plan_original {
                    assert_eq!(&projection, previous_projection);
                    assert_eq!(&digest, previous_digest);
                }
                plan_original = Some((projection, digest));
            });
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
