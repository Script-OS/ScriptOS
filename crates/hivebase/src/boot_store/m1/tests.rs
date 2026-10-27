//! Synthetic control/source/auth inputs; tiny bundles are not machine-approved root artifacts.
extern crate std;
use super::super::tests::{
    device_aperture, kernel_profile, machine_resource, provenance_keys, ranges, root,
};
use super::super::{BootControlAuthority, BootMachinePolicy};
use super::*;
use ed25519_dalek::SigningKey;
use shared::{
    boot_bundle::{
        boot_bundle_digest, boot_object_digest, BootBundleView, BootObjectKind,
        BOOT_BUNDLE_HEADER_BYTES, BOOT_BUNDLE_MAGIC, BOOT_BUNDLE_VERSION,
        BOOT_DEPENDENCY_RECORD_BYTES, BOOT_OBJECT_ALIGNMENT, BOOT_OBJECT_RECORD_BYTES,
        BOOT_PAYLOAD_ALIGNMENT, BOOT_ROOT_RECORD_BYTES, ROOT_FLAG_PM_GENESIS,
    },
    boot_kernel::{KernelBootstrapPlacementProfile, KernelBootstrapPlacementWindow},
    boot_policy::{
        BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile,
        M1BootTopologyPolicyProfile, M1RawStoreCallerBinding, M1RawStorePolicyProfile,
        M1WorkspaceBootPolicyProfile, MachineBootRootMemoryPolicy, MachineBootRootProfile,
        MachineDevicePolicyProfile, MachineHandlePublicationProfile, MachineInitialHandlePolicy,
        MachineMemoryReserves, MachineSystemLaunchIssuerProfile, M1_RAW_STORE_CALLERS,
    },
    boot_slot::TrustedBootKey,
    bootstrap_catalog::CatalogBinding,
    m1_boot_source::{
        m1_boot_source_digest, M1BootSourcePolicy, M1BootSourceView,
        M1_BOOT_SOURCE_HEADER_BLOCK_BYTES, M1_BOOT_SOURCE_HEADER_BYTES, M1_BOOT_SOURCE_MAGIC,
        M1_BOOT_SOURCE_SLOT_OFFSET, M1_BOOT_SOURCE_VERSION,
    },
    machine_generation::MachineGenerationManifest,
    platform_resource::canonical_platform_resource_digest,
    raw_store::RawStoreDomainId,
    resource_policy::MemoryPageLimits,
};
use std::{boxed::Box, vec, vec::Vec};

// Reuse the existing `root(role, dependency, pm, handoff, seed)` helper. Test builds may
// expose it `pub(super)`. These policy roots have valid runtime-memory declarations.
fn synthetic_workspace(
    system: bool,
    workspace_id: u64,
    approval: [[u8; 32]; 3],
) -> M1WorkspaceBootPolicyProfile<'static> {
    let n = if system { 9 } else { 4 };
    let roots: Vec<MachineBootRootProfile<'static>> = (0..n)
        .map(|i| {
            let dep = match (system, i) {
                (_, 0) => 0,
                (_, 1) => 1,
                (_, 2) => 1 << 1,
                (true, 3 | 4) => 1 << 2,
                (true, 5) => (1 << 2) | (1 << 3),
                (true, 6) => (1 << 2) | (1 << 4),
                (true, 7) => (1 << 2) | (1 << 5),
                (true, _) => (1 << 2) | (1 << 5) | (1 << 7),
                (false, _) => 1 << 2,
            };
            let mut r = root(i as u64 + 1, dep, i == 0, i == 1, i as u8 + 1);
            r.system_workspace_id = workspace_id;
            r.kernel_abi_revision = shared::kernel_abi::KERNEL_ABI_REVISION;
            // M1 policy requires device publication only for SYSTEM Block and RNG.
            if system && (i == 3 || i == 4) {
                let block = i == 3;
                let digest = [0x90 + i as u8; 32];
                let handle = Box::leak(Box::new([MachineInitialHandlePolicy {
                    initial_handle_plan_digest: r.initial_handle_plan_digest,
                    handle_index: 0,
                    deadline_window_ticks: 10,
                    publication: MachineHandlePublicationProfile::Device(
                        MachineDevicePolicyProfile {
                            platform_resource_digest: digest,
                            device_class: if block {
                                shared::device_gateway::DeviceClass::Block
                            } else {
                                shared::device_gateway::DeviceClass::Entropy
                            },
                            isolation: shared::device_gateway::DmaIsolation::NoIommuBounce,
                            grant_rights: shared::device_gateway::DEVICE_RIGHT_MAP_MMIO,
                            activation_policy_revision: 1,
                            normal_block_start_lba: if block { 10_240 } else { 0 },
                            logical_block_bytes: if block { 512 } else { 0 },
                        },
                    ),
                }]));
                r.initial_handles = handle;
                r.initial_handle_count = 1;
            } else if system && i == n - 1 {
                r.initial_handles = Box::leak(Box::new([MachineInitialHandlePolicy {
                    initial_handle_plan_digest: r.initial_handle_plan_digest,
                    handle_index: 0,
                    deadline_window_ticks: 10,
                    publication: MachineHandlePublicationProfile::SystemLaunchIssuer(
                        MachineSystemLaunchIssuerProfile {
        checked_source: None,
                            workspace_id: r.system_workspace_id,
                            workspace_generation: r.workspace_generation,
                            owner_role_id: r.root_role_id,
                            kernel_abi_revision: r.kernel_abi_revision,
                            execution_class: r.execution_class,
                            child_ceiling: 1,
                            draft_ceiling: 1,
                            staged_ceiling: 1,
                        },
                    ),
                }]));
                r.initial_handle_count = 1;
            }
            r
        })
        .collect();
    let roots: &'static mut [MachineBootRootProfile<'static>] = Box::leak(roots.into_boxed_slice());
    let limits = MemoryPageLimits {
        virtual_pages: 1024,
        preserve_pages: 512,
        resident_pages: 256,
    };
    let root_memory: &'static [MachineBootRootMemoryPolicy] = Box::leak(
        (0..n)
            .map(|i| MachineBootRootMemoryPolicy {
                root_role_id: roots[i].root_role_id,
                limits,
            })
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let memory = Box::leak(Box::new(BootServiceSetMemoryPolicyProfile {
        workspace: limits,
        reserves: MachineMemoryReserves {
            machine_pages: 512,
            workspace_pages: 512,
            pager_pages: 128,
            reclaim_pages: 64,
        },
        roots: root_memory,
    }));
    let set = BootServiceSetPolicyProfile::new_with_runtime_memory(roots, memory).unwrap();
    M1WorkspaceBootPolicyProfile::new(system, set, approval[0], approval[1], approval[2]).unwrap()
}

#[test]
fn synthetic_workspace_requires_the_current_unique_system_assembler_issuer() {
    let approval = [[0x31; 32], [0x32; 32], [0x33; 32]];
    let system = synthetic_workspace(true, 11, approval).roots();
    let normal = synthetic_workspace(false, 12, approval).roots();
    for profile in [system, normal] {
        assert!(profile.roots().iter().all(|root| {
            root.kernel_abi_revision == shared::kernel_abi::KERNEL_ABI_REVISION
        }));
    }
    assert!(normal.roots().iter().all(|root| root.initial_handles.is_empty()));
    let assembler = system.roots().len() - 1;
    for field in 0..5 {
        let mut roots = system.roots().to_vec();
        let mut handles = roots[assembler].initial_handles.to_vec();
        match field {
            0 => handles[0].publication = MachineHandlePublicationProfile::None,
            1 => handles.push(MachineInitialHandlePolicy {
                handle_index: 1,
                ..handles[0]
            }),
            2 => {
                let mut wrong_member = handles[0];
                wrong_member.initial_handle_plan_digest = roots[2].initial_handle_plan_digest;
                if let MachineHandlePublicationProfile::SystemLaunchIssuer(ref mut issuer) =
                    wrong_member.publication
                {
                    issuer.owner_role_id = roots[2].root_role_id;
                }
                roots[2].initial_handles = Box::leak(Box::new([wrong_member]));
                roots[2].initial_handle_count = 1;
            }
            3 => {
                if let MachineHandlePublicationProfile::SystemLaunchIssuer(ref mut issuer) =
                    handles[0].publication
                {
                    issuer.kernel_abi_revision = shared::kernel_abi::KERNEL_ABI_REVISION - 1;
                }
            }
            _ => roots[assembler].kernel_abi_revision = shared::kernel_abi::KERNEL_ABI_REVISION - 1,
        }
        roots[assembler].initial_handle_count = handles.len() as u32;
        roots[assembler].initial_handles = Box::leak(handles.into_boxed_slice());
        let set = BootServiceSetPolicyProfile::new_with_runtime_memory(
            &roots,
            system.runtime_memory().unwrap(),
        );
        if field == 0 || field == 2 {
            assert!(set.is_some(), "field {field}: valid roots must reach the roster gate");
        }
        assert!(
            set.and_then(|set| {
                M1WorkspaceBootPolicyProfile::new(true, set, approval[0], approval[1], approval[2])
            })
            .is_none(),
            "field {field}"
        );
    }
    let mut roots = normal.roots().to_vec();
    let normal_assembler = roots.len() - 1;
    let owner = roots[normal_assembler];
    let mut handle = system.roots()[assembler].initial_handles[0];
    handle.initial_handle_plan_digest = owner.initial_handle_plan_digest;
    if let MachineHandlePublicationProfile::SystemLaunchIssuer(ref mut issuer) = handle.publication {
        issuer.workspace_id = owner.system_workspace_id;
        issuer.workspace_generation = owner.workspace_generation;
        issuer.owner_role_id = owner.root_role_id;
        issuer.kernel_abi_revision = owner.kernel_abi_revision;
        issuer.execution_class = owner.execution_class;
    }
    roots[normal_assembler].initial_handles = Box::leak(Box::new([handle]));
    roots[normal_assembler].initial_handle_count = 1;
    let set = BootServiceSetPolicyProfile::new_with_runtime_memory(
        &roots,
        normal.runtime_memory().unwrap(),
    )
    .unwrap();
    assert!(
        M1WorkspaceBootPolicyProfile::new(false, set, approval[0], approval[1], approval[2]).is_none()
    );
}

// Put in the test body so the local ed25519 SigningKey and roster agree. The test can pass
// `manifest` to `BootMachinePolicy::from_manifest`/admission while `signing` prepares headers.
pub(crate) fn manifest_with_kernel_approvals<'keys>(
    keys: &'keys [TrustedBootKey],
    system: [[u8; 32]; 3],
    normal: [[u8; 32]; 3],
) -> MachineGenerationManifest<'keys, 'static> {
    let system = synthetic_workspace(true, 11, system);
    let normal = synthetic_workspace(false, 12, normal);
    let rows: [M1RawStoreCallerBinding; 9] = core::array::from_fn(|i| M1RawStoreCallerBinding {
        caller: M1_RAW_STORE_CALLERS[i],
        domain: RawStoreDomainId::new(i as u64 + 1).unwrap(),
        operation_mask: 1,
    });
    let topology = M1BootTopologyPolicyProfile::new(
        system,
        normal,
        M1RawStorePolicyProfile::new(&rows).unwrap(),
    )
    .unwrap();
    let p0 = kernel_profile();
    let p1 = KernelBootstrapPlacementProfile::new([
        KernelBootstrapPlacementWindow::new(0x5000_0000, 0x5800_0000).unwrap(),
        KernelBootstrapPlacementWindow::new(0x5800_0000, 0x6800_0000).unwrap(),
        KernelBootstrapPlacementWindow::new(0x6800_0000, 0x7000_0000).unwrap(),
    ])
    .unwrap();
    let (control, slots) = ranges();
    MachineGenerationManifest::new_m1(
        7,
        machine_resource(),
        canonical_platform_resource_digest(machine_resource()),
        512,
        control,
        slots,
        [p0, p1],
        device_aperture(),
        3,
        keys,
        1,
        provenance_keys(),
        topology,
        CatalogBinding::new([1; 32], [2; 32], 128, [3; 32]).unwrap(),
    )
    .unwrap()
}

pub(crate) fn manifest<'keys>(
    keys: &'keys [TrustedBootKey],
) -> MachineGenerationManifest<'keys, 'static> {
    manifest_with_kernel_approvals(
        keys,
        [[0x31; 32], [0x32; 32], [0x33; 32]],
        [[0x31; 32], [0x32; 32], [0x33; 32]],
    )
}

pub(crate) fn keys() -> ([TrustedBootKey; 1], SigningKey) {
    let signing = SigningKey::from_bytes(&[0x73; 32]);
    let trusted = TrustedBootKey::new([0x44; 32], signing.verifying_key().to_bytes()).unwrap();
    ([trusted], signing)
}

// Tiny canonical inner bundles only for control/source parser and authentication tests.
fn put_u16(b: &mut [u8], o: usize, x: u16) {
    b[o..o + 2].copy_from_slice(&x.to_le_bytes());
}
fn put_u32(b: &mut [u8], o: usize, x: u32) {
    b[o..o + 4].copy_from_slice(&x.to_le_bytes());
}
fn put_u64(b: &mut [u8], o: usize, x: u64) {
    b[o..o + 8].copy_from_slice(&x.to_le_bytes());
}
fn align(n: usize, a: usize) -> usize {
    (n + a - 1) & !(a - 1)
}

fn tiny_bundle(generation_sequence: u64) -> Vec<u8> {
    let kinds = [
        BootObjectKind::RootImagePlan,
        BootObjectKind::ExecutionContext,
        BootObjectKind::InitialHandlePlan,
        BootObjectKind::RootImagePlan,
        BootObjectKind::ExecutionContext,
        BootObjectKind::InitialHandlePlan,
        BootObjectKind::RootImageBytes,
        BootObjectKind::KernelBootstrapPlan,
        BootObjectKind::KernelImageBytes,
    ];
    let roots_off = BOOT_BUNDLE_HEADER_BYTES;
    let deps_off = roots_off + 2 * BOOT_ROOT_RECORD_BYTES;
    let objects_off = deps_off + BOOT_DEPENDENCY_RECORD_BYTES;
    let payload_off = align(
        objects_off + kinds.len() * BOOT_OBJECT_RECORD_BYTES,
        BOOT_PAYLOAD_ALIGNMENT,
    );
    let mut offsets = Vec::new();
    let mut cursor = payload_off;
    for _ in kinds {
        cursor = align(cursor, BOOT_OBJECT_ALIGNMENT);
        offsets.push(cursor);
        cursor += 8;
    }
    let mut b = vec![0; cursor];
    b[..8].copy_from_slice(&BOOT_BUNDLE_MAGIC);
    put_u16(&mut b, 8, BOOT_BUNDLE_VERSION);
    put_u16(&mut b, 10, BOOT_BUNDLE_HEADER_BYTES as u16);
    put_u64(&mut b, 16, cursor as u64);
    put_u64(&mut b, 24, generation_sequence);
    put_u32(&mut b, 32, 2);
    put_u32(&mut b, 36, 1);
    put_u32(&mut b, 40, kinds.len() as u32);
    put_u64(&mut b, 48, roots_off as u64);
    put_u64(&mut b, 56, deps_off as u64);
    put_u64(&mut b, 64, objects_off as u64);
    put_u64(&mut b, 72, payload_off as u64);
    put_u64(&mut b, 80, (cursor - payload_off) as u64);
    for (i, role) in [10u64, 20].into_iter().enumerate() {
        let o = roots_off + i * BOOT_ROOT_RECORD_BYTES;
        put_u64(&mut b, o, role);
        put_u32(&mut b, o + 8, if i == 0 { ROOT_FLAG_PM_GENESIS } else { 0 });
        put_u32(&mut b, o + 12, 1);
        put_u32(&mut b, o + 16, (i * 3) as u32);
        put_u32(&mut b, o + 20, (i * 3 + 1) as u32);
        put_u32(&mut b, o + 24, (i * 3 + 2) as u32);
        put_u32(&mut b, o + 28, if i == 0 { 0 } else { 0 });
        put_u32(&mut b, o + 32, if i == 0 { 0 } else { 1 });
    }
    put_u32(&mut b, deps_off, 0);
    for (i, kind) in kinds.into_iter().enumerate() {
        let record = objects_off + i * BOOT_OBJECT_RECORD_BYTES;
        let object = [i as u8 + 1];
        let digest = boot_object_digest(kind, &object);
        put_u16(&mut b, record, kind.raw());
        put_u64(&mut b, record + 8, offsets[i] as u64);
        put_u64(&mut b, record + 16, 1);
        b[record + 24..record + 56].copy_from_slice(&digest);
        b[offsets[i]] = object[0];
    }
    BootBundleView::parse(&b).unwrap();
    b
}

pub(crate) fn source(policy: M1BootSourcePolicy) -> Vec<u8> {
    let system = tiny_bundle(policy.generation_sequence);
    let normal = tiny_bundle(policy.generation_sequence);
    let system_off = M1_BOOT_SOURCE_HEADER_BLOCK_BYTES;
    let system_end = system_off + system.len();
    let normal_off = align(system_end, M1_BOOT_SOURCE_HEADER_BLOCK_BYTES);
    let end = normal_off + normal.len();
    let mut b = vec![0; end];
    b[..8].copy_from_slice(&M1_BOOT_SOURCE_MAGIC);
    put_u16(&mut b, 8, M1_BOOT_SOURCE_VERSION);
    put_u16(&mut b, 10, M1_BOOT_SOURCE_HEADER_BYTES as u16);
    put_u64(&mut b, 16, end as u64);
    put_u64(&mut b, 24, policy.generation_sequence);
    b[32..64].copy_from_slice(&policy.topology_policy_digest);
    put_u64(&mut b, 64, policy.system_workspace_id);
    put_u64(&mut b, 72, policy.normal_workspace_id);
    put_u64(&mut b, 80, system_off as u64);
    put_u64(&mut b, 88, system.len() as u64);
    b[96..128].copy_from_slice(&boot_bundle_digest(&system));
    put_u64(&mut b, 128, normal_off as u64);
    put_u64(&mut b, 136, normal.len() as u64);
    b[144..176].copy_from_slice(&boot_bundle_digest(&normal));
    b[system_off..system_end].copy_from_slice(&system);
    b[normal_off..end].copy_from_slice(&normal);
    assert!(M1_BOOT_SOURCE_SLOT_OFFSET + end as u64 <= policy.protected_slot_bytes);
    let digest = m1_boot_source_digest(&b);
    M1BootSourceView::parse(&b, policy, &digest).unwrap();
    b
}

fn admitted(keys: &[TrustedBootKey]) -> AdmittedBootMachinePolicy<'_> {
    let policy = BootMachinePolicy::from_m1_manifest(manifest(keys)).unwrap();
    policy
        .admit_device(super::super::BootBlockResourceFact::for_test(
            policy.block_resource_digest(),
            512,
            20_000,
        ))
        .unwrap()
}

pub(crate) fn signed_header(
    policy: M1BootSourcePolicy,
    source: &[u8],
    slot_generation: u64,
    signing: &SigningKey,
    key_id: [u8; 32],
) -> [u8; 4096] {
    use ed25519_dalek::Signer;
    use shared::m1_boot_slot::*;
    let mut b = [0; 4096];
    b[..8].copy_from_slice(&M1_BOOT_SLOT_MAGIC);
    put_u16(&mut b, 8, M1_BOOT_SLOT_VERSION);
    put_u16(&mut b, 10, M1_BOOT_SLOT_HEADER_BYTES as u16);
    put_u16(&mut b, 12, M1_BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519);
    put_u64(&mut b, 16, policy.protected_slot_bytes);
    put_u64(&mut b, 24, slot_generation);
    put_u64(&mut b, 32, policy.generation_sequence);
    put_u64(&mut b, 40, M1_BOOT_SLOT_SOURCE_OFFSET);
    put_u64(&mut b, 48, source.len() as u64);
    b[64..96].copy_from_slice(&key_id);
    b[96..128].copy_from_slice(&m1_boot_source_digest(source));
    let signature = signing.sign(&b[..128]);
    b[128..192].copy_from_slice(&signature.to_bytes());
    b
}

const PAGE: u64 = 4096;
const R: u16 = 1;
const W: u16 = 2;
const X: u16 = 4;
// Five mappings are the smallest valid plan shape (sealed/private/zeroed + stack + page tables).
// This is copied mechanically from shared::boot_kernel::tests::valid_plan, parameterizing revision
// and image index (37 SYSTEM, 17 NORMAL). Image payload is two pages as that plan requires.
fn kernel_plan(revision: [u8; 32], image_object: u32) -> Vec<u8> {
    use shared::boot_kernel::{
        KernelExecutionClass, HIVEBASE_KERNEL_LOADER_POLICY_REVISION,
        KERNEL_BOOTSTRAP_ABI_REVISION, KERNEL_BOOTSTRAP_FLAGS,
        KERNEL_BOOTSTRAP_MAPPING_BYTES as MAPPING, KERNEL_BOOTSTRAP_PLACEMENT_GROUPS,
        KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES as HEADER, KERNEL_BOOTSTRAP_PLAN_MAGIC as MAGIC,
        KERNEL_BOOTSTRAP_PLAN_VERSION as VERSION, SCRIPTOS_KERNEL_IMAGE_ABI_REVISION,
    };
    let mut b = vec![0; HEADER + 5 * MAPPING];
    b[..8].copy_from_slice(&MAGIC);
    put_u16(&mut b, 8, VERSION);
    put_u16(&mut b, 10, HEADER as u16);
    put_u32(&mut b, 12, KERNEL_BOOTSTRAP_FLAGS);
    put_u16(&mut b, 16, MAPPING as u16);
    put_u16(&mut b, 18, KernelExecutionClass::NativeRv64Integer as u16);
    put_u32(&mut b, 20, SCRIPTOS_KERNEL_IMAGE_ABI_REVISION);
    put_u32(&mut b, 24, KERNEL_BOOTSTRAP_ABI_REVISION);
    put_u32(&mut b, 28, HIVEBASE_KERNEL_LOADER_POLICY_REVISION);
    put_u32(&mut b, 32, 5);
    put_u32(&mut b, 36, image_object);
    put_u32(&mut b, 40, 0);
    put_u32(&mut b, 44, 3);
    put_u32(&mut b, 48, 4);
    put_u32(&mut b, 52, KERNEL_BOOTSTRAP_PLACEMENT_GROUPS);
    put_u64(&mut b, 56, 0x100);
    put_u64(&mut b, 64, PAGE);
    b[80..112].copy_from_slice(&revision);
    let specs = [
        (
            shared::boot_kernel::KernelBootstrapMappingKind::SealedImage,
            R | X,
            0,
            0,
            PAGE,
            0,
            PAGE,
            0,
            0,
        ),
        (
            shared::boot_kernel::KernelBootstrapMappingKind::PrivateImage,
            R | W,
            0,
            PAGE,
            PAGE,
            PAGE,
            PAGE,
            0,
            0,
        ),
        (
            shared::boot_kernel::KernelBootstrapMappingKind::ZeroedPrivate,
            R | W,
            0,
            2 * PAGE,
            PAGE,
            0,
            0,
            0,
            0,
        ),
        (
            shared::boot_kernel::KernelBootstrapMappingKind::BootstrapStack,
            R | W,
            1,
            PAGE,
            PAGE,
            0,
            0,
            PAGE,
            PAGE,
        ),
        (
            shared::boot_kernel::KernelBootstrapMappingKind::BootstrapPageTables,
            R | W,
            2,
            0,
            2 * PAGE,
            0,
            0,
            0,
            0,
        ),
    ];
    for (i, (kind, perms, group, rel, mem, src, len, low, high)) in specs.into_iter().enumerate() {
        let o = HEADER + i * MAPPING;
        put_u16(&mut b, o, kind as u16);
        put_u16(&mut b, o + 2, perms);
        put_u32(&mut b, o + 4, group);
        put_u64(&mut b, o + 8, rel);
        put_u64(&mut b, o + 16, mem);
        put_u64(&mut b, o + 24, PAGE);
        put_u64(&mut b, o + 32, src);
        put_u64(&mut b, o + 40, len);
        put_u64(&mut b, o + 48, low);
        put_u64(&mut b, o + 56, high);
    }
    let parsed = shared::boot_kernel::KernelBootstrapPlanView::parse(&b).unwrap();
    parsed
        .validate_image_object(image_object, 2 * PAGE)
        .unwrap();
    b
}

#[derive(Clone)]
pub(crate) struct KernelPair {
    revision: [u8; 32],
    plan: Vec<u8>,
    image: Vec<u8>,
}
pub(crate) fn pair(revision: [u8; 32], image_index: u32) -> KernelPair {
    KernelPair {
        revision,
        plan: kernel_plan(revision, image_index),
        image: vec![revision[0]; (2 * PAGE) as usize],
    }
}

// Canonical four root objects per roster entry, followed by one plan/image pair. The kernel plan
// references its actual final image object (SYSTEM plan36/image37, NORMAL plan16/image17); object digests cover bytes.
fn full_bundle(sequence: u64, roots: usize, kernel: &KernelPair) -> Vec<u8> {
    let mut kinds = Vec::new();
    for _ in 0..roots {
        kinds.extend([
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
        ]);
    }
    let plan_index = (roots * 4) as u32;
    let image_index = plan_index + 1;
    kinds.extend([
        BootObjectKind::KernelBootstrapPlan,
        BootObjectKind::KernelImageBytes,
    ]);
    let root_off = BOOT_BUNDLE_HEADER_BYTES;
    let deps_off = root_off + roots * BOOT_ROOT_RECORD_BYTES;
    let objects_off = deps_off + dependency_count(roots) * BOOT_DEPENDENCY_RECORD_BYTES;
    let payload_off = align(
        objects_off + kinds.len() * BOOT_OBJECT_RECORD_BYTES,
        BOOT_PAYLOAD_ALIGNMENT,
    );
    let mut object_data = Vec::new();
    for (i, kind) in kinds.iter().copied().enumerate() {
        object_data.push(match kind {
            BootObjectKind::KernelBootstrapPlan => kernel.plan.clone(),
            BootObjectKind::KernelImageBytes => kernel.image.clone(),
            _ => vec![i as u8 + 1],
        });
    }
    let mut offsets = Vec::new();
    let mut cursor = payload_off;
    for bytes in &object_data {
        cursor = align(cursor, BOOT_OBJECT_ALIGNMENT);
        offsets.push(cursor);
        cursor += bytes.len();
        cursor = align(cursor, BOOT_OBJECT_ALIGNMENT);
    }
    let deps: Vec<Vec<u32>> = (0..roots)
        .map(|i| match i {
            0 => vec![],
            1 => vec![0],
            2 => vec![1],
            3 | 4 => vec![2],
            5 => vec![2, 3],
            6 => vec![2, 4],
            7 => vec![2, 5],
            8 => vec![2, 5, 7],
            _ => vec![i as u32 - 1],
        })
        .collect();
    let mut b = vec![0; cursor];
    b[..8].copy_from_slice(&BOOT_BUNDLE_MAGIC);
    put_u16(&mut b, 8, BOOT_BUNDLE_VERSION);
    put_u16(&mut b, 10, BOOT_BUNDLE_HEADER_BYTES as u16);
    put_u64(&mut b, 16, cursor as u64);
    put_u64(&mut b, 24, sequence);
    put_u32(&mut b, 32, roots as u32);
    put_u32(&mut b, 36, dependency_count(roots) as u32);
    put_u32(&mut b, 40, kinds.len() as u32);
    put_u64(&mut b, 48, root_off as u64);
    put_u64(&mut b, 56, deps_off as u64);
    put_u64(&mut b, 64, objects_off as u64);
    put_u64(&mut b, 72, payload_off as u64);
    put_u64(&mut b, 80, (cursor - payload_off) as u64);
    let mut dep_cursor = 0;
    for i in 0..roots {
        let o = root_off + i * BOOT_ROOT_RECORD_BYTES;
        put_u64(&mut b, o, (i + 1) as u64);
        put_u32(&mut b, o + 8, if i == 0 { ROOT_FLAG_PM_GENESIS } else { 0 });
        put_u32(&mut b, o + 12, 1);
        put_u32(&mut b, o + 16, (4 * i) as u32);
        put_u32(&mut b, o + 20, (4 * i + 1) as u32);
        put_u32(&mut b, o + 24, (4 * i + 2) as u32);
        put_u32(&mut b, o + 28, dep_cursor as u32);
        put_u32(&mut b, o + 32, deps[i].len() as u32);
        for d in &deps[i] {
            put_u32(
                &mut b,
                deps_off + dep_cursor * BOOT_DEPENDENCY_RECORD_BYTES,
                *d,
            );
            dep_cursor += 1;
        }
    }
    for i in 0..kinds.len() {
        let o = objects_off + i * BOOT_OBJECT_RECORD_BYTES;
        let bytes = &object_data[i];
        put_u16(&mut b, o, kinds[i] as u16);
        put_u64(&mut b, o + 8, offsets[i] as u64);
        put_u64(&mut b, o + 16, bytes.len() as u64);
        b[o + 24..o + 56].copy_from_slice(&boot_object_digest(kinds[i], bytes));
        b[offsets[i]..offsets[i] + bytes.len()].copy_from_slice(bytes);
    }
    BootBundleView::parse(&b).unwrap();
    b
}
fn dependency_count(roots: usize) -> usize {
    match roots {
        9 => 13,
        4 => 3,
        _ => unreachable!(),
    }
}

pub(crate) fn source_with_kernel_pairs(
    policy: M1BootSourcePolicy,
    system: KernelPair,
    normal: KernelPair,
) -> Vec<u8> {
    let sys = full_bundle(policy.generation_sequence, 9, &system);
    let norm = full_bundle(policy.generation_sequence, 4, &normal);
    let so = M1_BOOT_SOURCE_HEADER_BLOCK_BYTES;
    let se = so + sys.len();
    let no = align(se, M1_BOOT_SOURCE_HEADER_BLOCK_BYTES);
    let end = no + norm.len();
    let mut b = vec![0; end];
    b[..8].copy_from_slice(&M1_BOOT_SOURCE_MAGIC);
    put_u16(&mut b, 8, M1_BOOT_SOURCE_VERSION);
    put_u16(&mut b, 10, M1_BOOT_SOURCE_HEADER_BYTES as u16);
    put_u64(&mut b, 16, end as u64);
    put_u64(&mut b, 24, policy.generation_sequence);
    b[32..64].copy_from_slice(&policy.topology_policy_digest);
    put_u64(&mut b, 64, policy.system_workspace_id);
    put_u64(&mut b, 72, policy.normal_workspace_id);
    put_u64(&mut b, 80, so as u64);
    put_u64(&mut b, 88, sys.len() as u64);
    b[96..128].copy_from_slice(&boot_bundle_digest(&sys));
    put_u64(&mut b, 128, no as u64);
    put_u64(&mut b, 136, norm.len() as u64);
    b[144..176].copy_from_slice(&boot_bundle_digest(&norm));
    b[so..se].copy_from_slice(&sys);
    b[no..end].copy_from_slice(&norm);
    assert!(M1_BOOT_SOURCE_SLOT_OFFSET + end as u64 <= policy.protected_slot_bytes);
    let digest = m1_boot_source_digest(&b);
    M1BootSourceView::parse(&b, policy, &digest).unwrap();
    b
}

pub(crate) fn approval(pair: &KernelPair) -> [[u8; 32]; 3] {
    [
        pair.revision,
        boot_object_digest(BootObjectKind::KernelBootstrapPlan, &pair.plan),
        boot_object_digest(BootObjectKind::KernelImageBytes, &pair.image),
    ]
}

// Canonical envelope and approved kernel pairs, with model root bytes. This is not a
// complete root semantic/provenance artifact or production ELF fixture.
#[cfg(feature = "c4-memory-import")]
pub(crate) fn approved_source_setup(
    keys: &[TrustedBootKey],
) -> (M1BootControlAuthority<'_>, M1PreparedBootAttempt, Vec<u8>) {
    let system = pair([0x61; 32], 37);
    let normal = pair([0x62; 32], 17);
    let manifest = manifest_with_kernel_approvals(keys, approval(&system), approval(&normal));
    let policy = BootMachinePolicy::from_m1_manifest(manifest).unwrap();
    let bytes = source_with_kernel_pairs(policy.m1_source_policy(21).unwrap(), system, normal);
    setup_signed_source(keys, manifest, bytes)
}

#[cfg(feature = "c4-memory-import")]
fn setup_signed_source<'a>(
    keys: &'a [TrustedBootKey],
    manifest: MachineGenerationManifest<'a, 'static>,
    bytes: Vec<u8>,
) -> (M1BootControlAuthority<'a>, M1PreparedBootAttempt, Vec<u8>) {
    let policy = BootMachinePolicy::from_m1_manifest(manifest).unwrap();
    let admitted = policy
        .admit_device(super::super::BootBlockResourceFact::for_test(
            policy.block_resource_digest(),
            512,
            20_000,
        ))
        .unwrap();
    let identity =
        M1SourceIdentity::new(1, 11, 21, bytes.len() as u64, m1_boot_source_digest(&bytes))
            .unwrap();
    let state = M1BootControlState {
        record_generation: 8,
        machine_policy_epoch: 7,
        machine_policy_digest: policy.policy_digest(),
        last_boot_attempt: 12,
        candidate_attempts_started: 0,
        last_good: None,
        candidate: Some(identity),
        in_flight: None,
    };
    let authority = M1BootControlAuthority::recover(
        admitted,
        &state.encode(policy.slot_bytes()).unwrap(),
        &[0; 4096],
    )
    .unwrap();
    let (_, signing) = self::keys();
    let header = signed_header(
        policy.m1_source_policy(21).unwrap(),
        &bytes,
        11,
        &signing,
        [0x44; 32],
    );
    let selected = authority.authenticate_slot_header(1, &header).unwrap();
    let prepared = authority
        .prepare_boot_attempt([None, Some(selected)])
        .unwrap();
    // Keep authority unchanged: callers either execute production WRITE/FLUSH, or explicitly
    // install next_state only for a value-level source gate test.
    (authority, prepared, bytes)
}

#[cfg(not(feature = "c4-memory-import"))]
#[test]
fn m1_policy_rejects_binary_without_memory_import() {
    let (keys, _) = keys();
    assert_eq!(
        BootMachinePolicy::from_m1_manifest(manifest(&keys)).unwrap_err(),
        BootStoreError::InvalidPolicy
    );
}

#[cfg(feature = "c4-memory-import")]
mod enabled {
    use super::*;

    fn state(policy: BootMachinePolicy<'_>, attempts: u32) -> M1BootControlState {
        M1BootControlState {
            record_generation: 8,
            machine_policy_epoch: policy.machine_policy_epoch(),
            machine_policy_digest: policy.policy_digest(),
            last_boot_attempt: 12,
            candidate_attempts_started: attempts,
            last_good: Some(M1SourceIdentity::new(0, 10, 20, 4096, [4; 32]).unwrap()),
            candidate: Some(M1SourceIdentity::new(1, 11, 21, 4096, [5; 32]).unwrap()),
            in_flight: None,
        }
    }
    fn authority(keys: &[TrustedBootKey], attempts: u32) -> M1BootControlAuthority<'_> {
        let admitted = admitted(keys);
        let page = state(admitted.policy(), attempts)
            .encode(admitted.policy().slot_bytes())
            .unwrap();
        M1BootControlAuthority::recover(admitted, &page, &[0; 4096]).unwrap()
    }
    // Selection-only synthetic authenticated values. Strict signature positives use signed_header.
    fn authenticated(
        a: &M1BootControlAuthority<'_>,
        identity: M1SourceIdentity,
    ) -> M1AuthenticatedBootSlot {
        M1AuthenticatedBootSlot {
            identity,
            boot_attempt: a.next_boot_attempt().unwrap(),
            trust_policy_epoch: a.admitted.policy().machine_policy_epoch(),
            machine_policy_digest: a.admitted.policy().policy_digest(),
            resource: a.admitted.resource(),
            header: M1BootSlotHeader {
                slot_bytes: a.admitted.policy().slot_bytes(),
                physical_slot_generation: identity.physical_slot_generation(),
                generation_sequence: identity.generation_sequence(),
                source_offset: 4096,
                source_bytes: identity.source_bytes(),
                signing_key_id: [0x44; 32],
                source_digest: identity.source_digest(),
                signature: [1; 64],
            },
        }
    }
    fn slots(a: &M1BootControlAuthority<'_>) -> [Option<M1AuthenticatedBootSlot>; 2] {
        [
            a.state.last_good.map(|i| authenticated(a, i)),
            a.state.candidate.map(|i| authenticated(a, i)),
        ]
    }

    #[test]
    fn manifest_selects_hard_format_and_both_placements_before_device_admission() {
        let (keys, _) = keys();
        let m = manifest(&keys);
        assert_eq!(
            BootMachinePolicy::from_manifest(m).unwrap_err(),
            BootStoreError::InvalidPolicy
        );
        let policy = BootMachinePolicy::from_m1_manifest(m).unwrap();
        assert!(policy.is_m1());
        assert!(policy.kernel_bootstrap_profile().is_none());
        let placements = m.m1_kernel_bootstrap_profiles().unwrap();
        assert_eq!(
            policy.m1_kernel_bootstrap_profile(true),
            Some(placements[0])
        );
        assert_eq!(
            policy.m1_kernel_bootstrap_profile(false),
            Some(placements[1])
        );
        assert_ne!(placements[0], placements[1]);
        assert_eq!(policy.m1_source_policy(0), None);
        assert_eq!(
            policy.m1_source_policy(21),
            M1BootSourcePolicy::from_manifest(m, 21)
        );
        let a = admitted(&keys);
        assert_eq!(
            BootControlAuthority::recover(a, &[0; 4096], &[0; 4096]).err(),
            Some(BootStoreError::InvalidPolicy)
        );
        let single = super::super::super::tests::policy(&keys)
            .admit_device(a.resource())
            .unwrap();
        assert_eq!(
            M1BootControlAuthority::recover(single, &[0; 4096], &[0; 4096]).err(),
            Some(BootStoreError::InvalidPolicy)
        );
    }

    #[test]
    fn recovery_filters_current_policy_before_generation_and_rejects_ties_and_v1() {
        let (keys, _) = keys();
        let a = admitted(&keys);
        let p = a.policy();
        let current = state(p, 0);
        let left = current.encode(p.slot_bytes()).unwrap();
        for change in 0..3 {
            let mut wrong = current;
            wrong.record_generation += 100;
            match change {
                0 => wrong.machine_policy_epoch += 1,
                1 => wrong.machine_policy_digest[0] ^= 1,
                _ => wrong.candidate_attempts_started = 4,
            };
            let right = wrong.encode(p.slot_bytes()).unwrap();
            assert_eq!(
                M1BootControlAuthority::recover(a, &left, &right)
                    .unwrap()
                    .state(),
                current
            );
            assert_eq!(
                M1BootControlAuthority::recover(a, &right, &left)
                    .unwrap()
                    .active_page,
                1
            );
        }
        assert_eq!(
            M1BootControlAuthority::recover(a, &left, &left).err(),
            Some(BootStoreError::InvalidControlState)
        );
        let mut v1 = left;
        v1[..8].copy_from_slice(b"SOSBCTL1");
        assert_eq!(
            M1BootControlAuthority::recover(a, &v1, &[0; 4096]).err(),
            Some(BootStoreError::InvalidControlState)
        );
    }

    #[test]
    fn strict_header_authentication_binds_signed_fields_and_current_roster() {
        let (keys, signing) = keys();
        let a = authority(&keys, 0);
        let policy = a.admitted.policy().m1_source_policy(21).unwrap();
        let bytes = source(policy);
        let header = signed_header(policy, &bytes, 11, &signing, [0x44; 32]);
        let slot = a.authenticate_slot_header(1, &header).unwrap();
        assert_eq!(slot.boot_attempt(), 13);
        assert_eq!(
            slot.identity().source_digest(),
            m1_boot_source_digest(&bytes)
        );
        for offset in [0, 8, 16, 24, 32, 48, 64, 96, 128, 192, 4095] {
            let mut wrong = header;
            wrong[offset] ^= 1;
            assert_eq!(
                a.authenticate_slot_header(1, &wrong).unwrap_err(),
                BootStoreError::SlotAuthenticationFailed
            );
        }
        assert_eq!(
            a.authenticate_slot_header(2, &header).unwrap_err(),
            BootStoreError::InvalidPhysicalSlot
        );
        assert_eq!(
            a.authenticate_slot_header(1, &header[..4095]).unwrap_err(),
            BootStoreError::SlotAuthenticationFailed
        );
        let other = SigningKey::from_bytes(&[0x74; 32]);
        let wrong = signed_header(policy, &bytes, 11, &other, [0x44; 32]);
        assert_eq!(
            a.authenticate_slot_header(1, &wrong).unwrap_err(),
            BootStoreError::SlotAuthenticationFailed
        );
    }

    #[test]
    fn candidate_attempt_ceiling_selects_last_good_and_never_mutates_until_commit() {
        let (keys, _) = keys();
        let a = authority(&keys, 0);
        let initial = a.state();
        let prepared = a.prepare_boot_attempt(slots(&a)).unwrap();
        assert_eq!(
            prepared.next_state().in_flight.unwrap().source,
            M1InFlightSource::Candidate
        );
        assert_eq!(prepared.next_state().candidate_attempts_started, 1);
        assert_eq!(a.state(), initial);
        let exhausted = authority(&keys, 3);
        let prepared = exhausted.prepare_boot_attempt(slots(&exhausted)).unwrap();
        assert_eq!(
            prepared.next_state().in_flight.unwrap().source,
            M1InFlightSource::LastGood
        );
        assert_eq!(prepared.next_state().candidate_attempts_started, 3);
        assert_eq!(
            exhausted
                .prepare_boot_attempt([None, slots(&exhausted)[1]])
                .unwrap_err(),
            BootStoreError::NoBootableSlot
        );
        let prepared = a.prepare_boot_attempt([slots(&a)[0], None]).unwrap();
        assert_eq!(
            prepared.next_state().in_flight.unwrap().source,
            M1InFlightSource::LastGood
        );
    }

    #[test]
    fn selection_rejects_slot_alias_stale_attempt_and_cross_machine_header() {
        let (keys, _) = keys();
        let a = authority(&keys, 0);
        let mut bad = slots(&a);
        bad[1].as_mut().unwrap().boot_attempt += 1;
        assert_eq!(
            a.prepare_boot_attempt(bad).unwrap_err(),
            BootStoreError::SlotIdentityMismatch
        );
        let mut bad = slots(&a);
        bad[1].as_mut().unwrap().machine_policy_digest[0] ^= 1;
        assert_eq!(
            a.prepare_boot_attempt(bad).unwrap_err(),
            BootStoreError::SlotIdentityMismatch
        );
        let mut bad = slots(&a);
        bad.swap(0, 1);
        assert_eq!(
            a.prepare_boot_attempt(bad).unwrap_err(),
            BootStoreError::SlotIdentityMismatch
        );
        let left = a.state.last_good.unwrap();
        let right = M1SourceIdentity::new(
            1,
            11,
            left.generation_sequence(),
            left.source_bytes(),
            left.source_digest(),
        )
        .unwrap();
        assert_eq!(
            a.prepare_boot_attempt([
                Some(authenticated(&a, left)),
                Some(authenticated(&a, right))
            ])
            .unwrap_err(),
            BootStoreError::SlotIdentityAlias
        );
    }

    #[test]
    fn attempt_and_record_overflow_are_effect_free() {
        let (keys, _) = keys();
        let mut a = authority(&keys, 0);
        a.state.last_boot_attempt = u64::from(u32::MAX);
        assert_eq!(
            a.next_boot_attempt().unwrap_err(),
            BootStoreError::CounterOverflow
        );
        a.state.last_boot_attempt = 12;
        a.state.record_generation = u64::MAX;
        let before = a.state();
        assert_eq!(
            a.prepare_boot_attempt(slots(&a)).unwrap_err(),
            BootStoreError::CounterOverflow
        );
        assert_eq!(a.state(), before);
    }

    #[test]
    fn prepared_digest_rejects_modified_page_and_identity_and_bounds_allocation() {
        let (keys, _) = keys();
        let a = authority(&keys, 0);
        let prepared = a.prepare_boot_attempt(slots(&a)).unwrap();
        assert_ne!(prepared.control_commit_digest(a.admitted).unwrap(), [0; 32]);
        assert_eq!(
            prepared
                .authorize_source_allocation()
                .unwrap()
                .visible_bytes,
            4096
        );
        let mut bad = a.prepare_boot_attempt(slots(&a)).unwrap();
        bad.page[32] ^= 1;
        assert_eq!(
            bad.control_commit_digest(a.admitted).unwrap_err(),
            BootStoreError::InvalidControlState
        );
        let mut bad = a.prepare_boot_attempt(slots(&a)).unwrap();
        bad.selected.header.source_bytes += 1;
        assert_eq!(
            bad.control_commit_digest(a.admitted).unwrap_err(),
            BootStoreError::StaleTransition
        );
        let mut bad = a.prepare_boot_attempt(slots(&a)).unwrap();
        bad.target_page = bad.base_page;
        assert_eq!(
            bad.control_commit_digest(a.admitted).unwrap_err(),
            BootStoreError::StaleTransition
        );
    }

    #[test]
    fn payload_requires_committed_state_and_exact_source_and_topology() {
        let (keys, signing) = keys();
        let mut a = authority(&keys, 0);
        let policy = a.admitted.policy().m1_source_policy(21).unwrap();
        let bytes = source(policy);
        let header = signed_header(policy, &bytes, 11, &signing, [0x44; 32]);
        let slot = a.authenticate_slot_header(1, &header).unwrap();
        a.state.candidate = Some(slot.identity());
        let prepared = a.prepare_boot_attempt([None, Some(slot)]).unwrap();
        // State-only fixture for the payload gate. Production durable I/O is exercised separately.
        let committed = M1CommittedBootAttempt {
            state: prepared.next_state(),
            selected: slot,
            queue_reservation_epoch: 7,
        };
        assert_eq!(
            a.verify_committed_payload_bytes(committed, &bytes)
                .unwrap_err(),
            BootStoreError::StaleTransition
        );
        a.state = committed.state;
        a.active_page = prepared.target_page();
        let view = a.verify_committed_payload_bytes(committed, &bytes).unwrap();
        assert_eq!(
            (view.system_workspace_id(), view.normal_workspace_id()),
            (11, 12)
        );
        assert_eq!(view.generation_sequence(), 21);
        let mut bad = bytes.clone();
        bad[4096] ^= 1;
        assert_eq!(
            a.verify_committed_payload_bytes(committed, &bad)
                .unwrap_err(),
            BootStoreError::SlotAuthenticationFailed
        );
        assert_eq!(
            a.verify_committed_payload_bytes(committed, &bytes[..bytes.len() - 1])
                .unwrap_err(),
            BootStoreError::SlotAuthenticationFailed
        );
        let mut wrong_policy = policy;
        wrong_policy.topology_policy_digest[0] ^= 1;
        let bad = source(wrong_policy);
        let header = signed_header(policy, &bad, 11, &signing, [0x44; 32]);
        let slot = a.authenticate_slot_header(1, &header).unwrap();
        a.state.candidate = Some(slot.identity());
        a.state.in_flight = None;
        let next = a.prepare_boot_attempt([None, Some(slot)]).unwrap();
        a.state = next.next_state();
        let bad_committed = M1CommittedBootAttempt {
            state: a.state,
            selected: slot,
            queue_reservation_epoch: 7,
        };
        assert_eq!(
            a.verify_committed_payload_bytes(bad_committed, &bad)
                .unwrap_err(),
            BootStoreError::SlotAuthenticationFailed
        );
    }
    fn state_only_committed(
        a: &mut M1BootControlAuthority<'_>,
        prepared: M1PreparedBootAttempt,
    ) -> M1CommittedBootAttempt {
        a.state = prepared.next_state();
        a.active_page = prepared.target_page();
        M1CommittedBootAttempt {
            state: a.state,
            selected: prepared.selected,
            queue_reservation_epoch: 7,
        }
    }

    #[test]
    fn complete_source_gate_requires_both_actual_approved_kernel_pairs() {
        let (keys, _) = keys();
        let (mut a, prepared, bytes) = approved_source_setup(&keys);
        let committed = state_only_committed(&mut a, prepared);
        let view = a.verify_committed_source_bytes(committed, &bytes).unwrap();
        assert_eq!(
            (
                view.system_bundle().header().root_count,
                view.normal_bundle().header().root_count
            ),
            (9, 4)
        );
        assert_eq!(
            a.admitted
                .policy()
                .m1_kernel_approval(true)
                .unwrap()
                .plan_index,
            36
        );
        assert_eq!(
            a.admitted
                .policy()
                .m1_kernel_approval(false)
                .unwrap()
                .image_index,
            17
        );
        let mut stale = committed;
        stale.queue_reservation_epoch = 0;
        assert_eq!(
            a.verify_committed_source_bytes(stale, &bytes).unwrap_err(),
            BootStoreError::StaleTransition
        );
        a.state.last_boot_attempt += 1;
        assert_eq!(
            a.verify_committed_source_bytes(committed, &bytes)
                .unwrap_err(),
            BootStoreError::StaleTransition
        );
    }

    #[test]
    fn signed_canonical_sources_reject_each_kernel_approval_and_plan_image_drift() {
        let (keys, _) = keys();
        // Every source is canonical, rehashed, re-signed and bound to its exact current
        // committed InFlight. Envelope authentication alone succeeds in every case.
        for system_side in [true, false] {
            for change in 0..8 {
                let mut system = pair([0x61; 32], 37);
                let mut normal = pair([0x62; 32], 17);
                let mut approved_system = approval(&system);
                let mut approved_normal = approval(&normal);
                let (pair, approved) = if system_side {
                    (&mut system, &mut approved_system)
                } else {
                    (&mut normal, &mut approved_normal)
                };
                match change {
                    0 => approved[0][0] ^= 1, // approved revision vs actual header
                    1 => approved[1][0] ^= 1, // actual plan digest
                    2 => approved[2][0] ^= 1, // actual image digest
                    3 => {
                        pair.plan[80] ^= 1;
                        approved[1] =
                            boot_object_digest(BootObjectKind::KernelBootstrapPlan, &pair.plan);
                    }
                    4 => {
                        put_u32(&mut pair.plan, 36, if system_side { 17 } else { 37 });
                        approved[1] =
                            boot_object_digest(BootObjectKind::KernelBootstrapPlan, &pair.plan);
                    }
                    5 => {
                        put_u64(&mut pair.plan, 128 + 32, pair.image.len() as u64);
                        approved[1] =
                            boot_object_digest(BootObjectKind::KernelBootstrapPlan, &pair.plan);
                    }
                    6 => {
                        pair.image.pop();
                        approved[2] =
                            boot_object_digest(BootObjectKind::KernelImageBytes, &pair.image);
                    }
                    _ => {
                        put_u16(&mut pair.plan, 128 + 2, R | W | X);
                        approved[1] =
                            boot_object_digest(BootObjectKind::KernelBootstrapPlan, &pair.plan);
                    }
                }
                let manifest =
                    manifest_with_kernel_approvals(&keys, approved_system, approved_normal);
                let policy = BootMachinePolicy::from_m1_manifest(manifest).unwrap();
                let bytes =
                    source_with_kernel_pairs(policy.m1_source_policy(21).unwrap(), system, normal);
                let (mut a, prepared, bytes) = setup_signed_source(&keys, manifest, bytes);
                let committed = state_only_committed(&mut a, prepared);
                a.verify_committed_payload_bytes(committed, &bytes).unwrap();
                assert_eq!(
                    a.verify_committed_source_bytes(committed, &bytes)
                        .unwrap_err(),
                    BootStoreError::SlotAuthenticationFailed,
                    "side={system_side}, change={change}"
                );
            }
        }
    }

    #[test]
    fn kernel_approval_rejects_wrong_roster_namespace_and_pair_substitution() {
        let system = pair([0x61; 32], 37);
        let normal = pair([0x62; 32], 17);
        let approval = M1KernelApproval {
            revision: system.revision,
            plan_index: 36,
            image_index: 37,
            plan_digest: self::approval(&system)[1],
            image_digest: self::approval(&system)[2],
        };
        let system_bytes = full_bundle(21, 9, &system);
        approval
            .verify(BootBundleView::parse(&system_bytes).unwrap())
            .unwrap();
        let normal_bytes = full_bundle(21, 4, &normal);
        assert_eq!(
            approval.verify(BootBundleView::parse(&normal_bytes).unwrap()),
            Err(BootStoreError::SlotAuthenticationFailed)
        );
        let swapped = pair(normal.revision, 37);
        let swapped_bytes = full_bundle(21, 9, &swapped);
        assert_eq!(
            approval.verify(BootBundleView::parse(&swapped_bytes).unwrap()),
            Err(BootStoreError::SlotAuthenticationFailed)
        );
        let tiny = tiny_bundle(21);
        assert_eq!(
            approval.verify(BootBundleView::parse(&tiny).unwrap()),
            Err(BootStoreError::SlotAuthenticationFailed)
        );
        for plan_index in [35, 37] {
            let wrong = M1KernelApproval {
                plan_index,
                ..approval
            };
            assert_eq!(
                wrong.verify(BootBundleView::parse(&system_bytes).unwrap()),
                Err(BootStoreError::SlotAuthenticationFailed)
            );
        }
        let wrong = M1KernelApproval {
            image_index: 36,
            ..approval
        };
        assert_eq!(
            wrong.verify(BootBundleView::parse(&system_bytes).unwrap()),
            Err(BootStoreError::SlotAuthenticationFailed)
        );
    }
}
