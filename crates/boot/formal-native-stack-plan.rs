//! Build-time Native stack identity and geometry supplied to the original call-depth verifier.
//! It emits geometry and a per-root static call-depth ceiling; it does not analyze ELF depth.
use std::{env, fs, path::Path};

use packaging::system_root_package::system_root_package_revision_digest;
use shared::{
    boot_bundle::{boot_object_digest, BootBundleView, BootObjectKind},
    boot_policy::{M1BootEntryRole, M1WorkspaceBootPolicyProfile},
    boot_root::{RootImageMappingKind, RootImagePlanView},
    m1_boot_source::{m1_boot_source_digest, M1BootSourcePolicy, M1BootSourceView},
};

mod approved {
    include!(env!("SCRIPTOS_M1_MACHINE_MANIFEST_RS"));
}

const FORMAL_ROOT_STACK_BYTES: u64 = 131_072;

fn require_approved_object(kind: BootObjectKind, bytes: &[u8], approved_digest: [u8; 32]) {
    assert_eq!(
        boot_object_digest(kind, bytes),
        approved_digest,
        "actual object bytes differ from approved root"
    );
}

fn effective_stack_limit(top: u64, padding: u64) -> u64 {
    assert!(padding != 0 && padding % 16 == 0);
    assert!(top > padding);
    FORMAL_ROOT_STACK_BYTES.min(top - padding)
}

fn elf_name(role: M1BootEntryRole) -> &'static str {
    match role {
        M1BootEntryRole::ProcessManager => "pm",
        M1BootEntryRole::MemoryManager => "mm",
        M1BootEntryRole::Audit => "audit",
        M1BootEntryRole::Block => "block",
        M1BootEntryRole::Rng => "rng",
        M1BootEntryRole::RawStore => "raw-store",
        M1BootEntryRole::Entropy => "entropy",
        M1BootEntryRole::Package => "package",
        M1BootEntryRole::Assembler => "assembler",
    }
}

fn emit_workspace(
    workspace_name: &str,
    workspace: M1WorkspaceBootPolicyProfile<'static>,
    bundle: BootBundleView<'_>,
    source_workspace_id: u64,
    inputs: &Path,
) {
    let roles = workspace.roles();
    let roots = workspace.roots().roots();
    assert_eq!(bundle.header().root_count as usize, roles.len());
    assert_eq!(roots.len(), roles.len());
    assert_eq!(source_workspace_id, roots[0].system_workspace_id);

    for index in 0..roles.len() {
        let role = roles[index];
        let approved_root = workspace
            .roots()
            .root(index)
            .expect("approved topology root index");
        assert_eq!(approved_root.root_role_id, roots[index].root_role_id);
        assert_eq!(approved_root.system_workspace_id, source_workspace_id);

        let record = bundle.root(index).expect("canonical source root record");
        assert_eq!(record.root_role_id, approved_root.root_role_id);
        assert_eq!(
            record.kernel_abi_revision,
            approved_root.kernel_abi_revision
        );
        let plan_object_index = record.root_image_plan_object as usize;
        let plan_object = bundle
            .object(plan_object_index)
            .expect("root plan object reference");
        assert_eq!(plan_object.kind, BootObjectKind::RootImagePlan);
        assert_eq!(plan_object.digest, approved_root.root_image_plan_digest);
        let plan_bytes = bundle
            .object_bytes(plan_object_index)
            .expect("root plan object bytes");
        require_approved_object(
            BootObjectKind::RootImagePlan,
            plan_bytes,
            approved_root.root_image_plan_digest,
        );
        let plan = RootImagePlanView::parse(plan_bytes).expect("canonical root image plan");
        let header = plan.header();
        assert_eq!(header.execution_class, approved_root.execution_class);
        assert_eq!(
            header.kernel_abi_revision,
            approved_root.kernel_abi_revision
        );
        assert_eq!(header.trap_abi_class, approved_root.trap_abi_class);
        assert_eq!(
            header.startup_abi_revision,
            approved_root.startup_abi_revision
        );
        assert_eq!(
            header.loader_policy_revision,
            approved_root.loader_policy_revision
        );
        assert_eq!(
            header.package_revision_digest,
            approved_root.package_revision_digest
        );
        assert_ne!(header.package_revision_digest, [0; 32]);
        assert_ne!(approved_root.ready_contract_digest, [0; 32]);

        let image_object_index = header.root_image_bytes_object as usize;
        let image_object = bundle
            .object(image_object_index)
            .expect("plan image object reference");
        assert_eq!(image_object.kind, BootObjectKind::RootImageBytes);
        assert_eq!(image_object.digest, approved_root.root_image_bytes_digest);
        assert_eq!(plan.expected_image_bytes(), image_object.bytes);
        let image_bytes = bundle
            .object_bytes(image_object_index)
            .expect("root image bytes");
        require_approved_object(
            BootObjectKind::RootImageBytes,
            image_bytes,
            approved_root.root_image_bytes_digest,
        );
        let startup = plan
            .validate_image_bytes(header.root_image_bytes_object, image_bytes)
            .expect("canonical image and StartupData");
        let entry_contract = startup.header().entry_contract;
        assert_eq!(entry_contract, approved_root.entry_contract);

        let elf_path = inputs
            .join(workspace_name)
            .join(format!("{}.elf", elf_name(role)));
        let elf = fs::read(&elf_path).expect("approved input ELF exists and is readable");
        let computed_revision = system_root_package_revision_digest(
            &elf,
            entry_contract,
            approved_root.ready_contract_digest,
        )
        .expect("canonical Native PackageRevision calculation");
        assert_eq!(computed_revision, header.package_revision_digest);
        assert_eq!(computed_revision, approved_root.package_revision_digest);

        let stack_mapping_index = header.stack_mapping_index as usize;
        let stack = plan
            .mapping(stack_mapping_index)
            .expect("plan stack mapping index");
        assert_eq!(stack.kind, RootImageMappingKind::Stack);
        let padding = approved_root.max_stack_random_padding;
        let top = header.initial_sp_top_offset;
        let effective_limit = effective_stack_limit(top, padding);
        let usable = top - padding;

        println!(
            "{}\t{}\t{:?}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            workspace_name,
            index,
            role,
            approved_root.root_role_id,
            plan_object_index,
            stack_mapping_index,
            stack.memory_bytes,
            top,
            padding,
            usable,
            effective_limit,
        );
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    assert_eq!(
        args.len(),
        4,
        "usage: helper <source.bin> <inputs-dir> <generation-sequence>"
    );
    let source_bytes = fs::read(&args[1]).expect("source.bin readable");
    let inputs = Path::new(&args[2]);
    let generation_sequence: u64 = args[3].parse().expect("generation sequence is a u64");

    let manifest = approved::manifest();
    manifest
        .validate()
        .expect("approved complete machine manifest");
    let topology = manifest.m1_boot_topology().expect("complete M1 topology");
    let policy = M1BootSourcePolicy::from_manifest(manifest, generation_sequence)
        .expect("manifest-derived source policy");
    let source_digest = m1_boot_source_digest(&source_bytes);
    let source = M1BootSourceView::parse(&source_bytes, policy, &source_digest)
        .expect("canonical machine source and bundles");
    assert_eq!(source.generation_sequence(), generation_sequence);
    assert_eq!(
        source.system_workspace_id(),
        topology.system().roots().roots()[0].system_workspace_id
    );
    assert_eq!(
        source.normal_workspace_id(),
        topology.normal().roots().roots()[0].system_workspace_id
    );

    println!("workspace\troot_index\trole\trole_id\tplan_object_index\tstack_mapping_index\tstack_memory_bytes\tinitial_sp_top_offset\tmax_stack_random_padding\tmin_usable_offset\teffective_limit_bytes");
    emit_workspace(
        "system",
        topology.system(),
        source.system_bundle(),
        source.system_workspace_id(),
        inputs,
    );
    emit_workspace(
        "normal",
        topology.normal(),
        source.normal_bundle(),
        source.normal_workspace_id(),
        inputs,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use packaging::root_elf::{build_m1_audit_root_elf_artifact, AuditRootElfBuildPolicy};

    fn source_fixture() -> Vec<u8> {
        fs::read(env!("SCRIPTOS_M1_STACK_TEST_SOURCE")).unwrap()
    }

    fn audit_fixture() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let source_bytes = source_fixture();
        let manifest = approved::manifest();
        let sequence = env!("SCRIPTOS_M1_STACK_TEST_SEQUENCE").parse().unwrap();
        let source = M1BootSourceView::parse(
            &source_bytes,
            M1BootSourcePolicy::from_manifest(manifest, sequence).unwrap(),
            &m1_boot_source_digest(&source_bytes),
        )
        .unwrap();
        let bundle = source.system_bundle();
        let plan = bundle
            .object_bytes(bundle.root(2).unwrap().root_image_plan_object as usize)
            .unwrap();
        let parsed = RootImagePlanView::parse(plan).unwrap();
        let image = bundle
            .object_bytes(parsed.header().root_image_bytes_object as usize)
            .unwrap();
        let elf =
            fs::read(Path::new(env!("SCRIPTOS_M1_STACK_TEST_INPUTS")).join("system/audit.elf"))
                .unwrap();
        (plan.to_vec(), image.to_vec(), elf)
    }

    #[test]
    fn shortened_mapping_keeps_revision_but_cannot_substitute_approved_plan() {
        let (plan_bytes, _, elf) = audit_fixture();
        let plan = RootImagePlanView::parse(&plan_bytes).unwrap();
        let topology = approved::manifest().m1_boot_topology().unwrap();
        let root = topology.system().roots().root(2).unwrap();
        let shorter = build_m1_audit_root_elf_artifact(
            &elf,
            AuditRootElfBuildPolicy {
                root_image_bytes_object: plan.header().root_image_bytes_object,
                stack_bytes: 4096,
                package_revision_digest: root.package_revision_digest,
                entry_contract: root.entry_contract,
            },
            topology.raw_store_root_build_profile(),
        )
        .unwrap();
        let short_plan = RootImagePlanView::parse(&shorter.plan).unwrap();
        assert_eq!(
            short_plan.header().package_revision_digest,
            plan.header().package_revision_digest
        );
        assert_eq!(
            effective_stack_limit(
                short_plan.header().initial_sp_top_offset,
                root.max_stack_random_padding
            ),
            3824
        );
        assert!(std::panic::catch_unwind(|| require_approved_object(
            BootObjectKind::RootImagePlan,
            &shorter.plan,
            root.root_image_plan_digest,
        ))
        .is_err());
    }

    #[test]
    fn canonical_plan_with_lower_sp_cannot_reuse_approved_object_digest() {
        let (mut plan, _, _) = audit_fixture();
        let root = approved::manifest()
            .m1_boot_topology()
            .unwrap()
            .system()
            .roots()
            .root(2)
            .unwrap();
        plan[64..72].copy_from_slice(&4096u64.to_le_bytes());
        assert_eq!(
            RootImagePlanView::parse(&plan)
                .unwrap()
                .header()
                .initial_sp_top_offset,
            4096
        );
        assert!(std::panic::catch_unwind(|| require_approved_object(
            BootObjectKind::RootImagePlan,
            &plan,
            root.root_image_plan_digest,
        ))
        .is_err());
    }

    #[test]
    fn image_payload_change_is_rejected_even_when_startup_remains_canonical() {
        let (plan, mut image, _) = audit_fixture();
        let root = approved::manifest()
            .m1_boot_topology()
            .unwrap()
            .system()
            .roots()
            .root(2)
            .unwrap();
        let plan = RootImagePlanView::parse(&plan).unwrap();
        image[0] ^= 1;
        plan.validate_image_bytes(plan.header().root_image_bytes_object, &image)
            .unwrap();
        assert!(std::panic::catch_unwind(|| require_approved_object(
            BootObjectKind::RootImageBytes,
            &image,
            root.root_image_bytes_digest,
        ))
        .is_err());
    }

    #[test]
    fn complete_elf_byte_change_cannot_reuse_package_revision() {
        let (_, _, mut elf) = audit_fixture();
        let root = approved::manifest()
            .m1_boot_topology()
            .unwrap()
            .system()
            .roots()
            .root(2)
            .unwrap();
        assert_eq!(
            system_root_package_revision_digest(
                &elf,
                root.entry_contract,
                root.ready_contract_digest
            )
            .unwrap(),
            root.package_revision_digest
        );
        let last = elf.len() - 1;
        elf[last] ^= 1;
        assert_ne!(
            system_root_package_revision_digest(
                &elf,
                root.entry_contract,
                root.ready_contract_digest
            )
            .unwrap(),
            root.package_revision_digest
        );
    }

    #[test]
    fn another_entry_or_ready_cannot_substitute_the_same_elf_revision() {
        let (_, _, elf) = audit_fixture();
        let topology = approved::manifest().m1_boot_topology().unwrap();
        let root = topology.system().roots().root(2).unwrap();
        let other = topology.system().roots().root(0).unwrap();
        assert_ne!(
            system_root_package_revision_digest(
                &elf,
                other.entry_contract,
                root.ready_contract_digest
            )
            .unwrap(),
            root.package_revision_digest
        );
        assert_ne!(
            system_root_package_revision_digest(
                &elf,
                root.entry_contract,
                other.ready_contract_digest
            )
            .unwrap(),
            root.package_revision_digest
        );
    }

    #[test]
    fn padding_exhaustion_is_rejected_and_large_mapping_does_not_raise_ceiling() {
        assert!(std::panic::catch_unwind(|| effective_stack_limit(256, 256)).is_err());
        assert!(std::panic::catch_unwind(|| effective_stack_limit(256, 272)).is_err());
        assert!(std::panic::catch_unwind(|| effective_stack_limit(65520, 0)).is_err());
        assert_eq!(effective_stack_limit(65520, 256), 65264);
        assert_eq!(effective_stack_limit(131056, 256), 130800);
        assert_eq!(effective_stack_limit(524272, 256), 131072);
    }
}
