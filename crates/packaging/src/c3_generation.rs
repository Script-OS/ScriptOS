//! Host-only canonical BootBundle assembly through one encoder and semantic verifier.
//!
//! The live seven-root entry takes the unique checked machine manifest internally. The eleven-root
//! construction entry revalidates complete C4 artifacts against independent provisioning before
//! using the same object layout. It cannot cross the live raw publisher's machine-digest gate.
//! It does not sign a slot, publish a generation or accept caller-selected object layout. It
//! retains only the private provenance signing-role facts needed to prevent boot-key reuse.

use shared::{
    boot_bundle::{
        boot_bundle_digest, boot_object_digest, BootBundleError, BootBundleView, BootObjectKind,
    },
    boot_kernel::{KernelBootstrapPlanError, KernelBootstrapPlanView},
    boot_policy::{BootServiceSetPolicyProfile, MachineBootRootProfile},
    boot_root::{BootRootPlanError, RootImagePlanView},
    machine_generation::MachineGenerationManifestError,
};

use crate::{
    boot_bundle::{
        encode_boot_bundle, BootBundleEncodeError, BootBundleObject, BootBundleRoot, BootBundleSpec,
    },
    c3_system_boot::C3SystemRootArtifact,
    entropy_root::EntropyRootArtifact,
    kernel_elf::KernelElfArtifact,
};

const C3_ROOT_COUNT: usize = shared::system_boot::C3_SYSTEM_ROOT_COUNT as usize;
const OBJECTS_PER_ROOT: u32 = 4;
const C3_KERNEL_PLAN_OBJECT_INDEX: u32 = OBJECTS_PER_ROOT * C3_ROOT_COUNT as u32;
pub const C3_KERNEL_IMAGE_OBJECT_INDEX: u32 = C3_KERNEL_PLAN_OBJECT_INDEX + 1;

/// Host-only assembled BootBundle plus exact read-only facts derived from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootBundleAssembly {
    bytes: Vec<u8>,
    generation_sequence: u64,
    machine_policy_digest: [u8; 32],
    bundle_digest: [u8; 32],
    provenance_signing_key_ids: Vec<[u8; 32]>,
}

impl BootBundleAssembly {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub const fn generation_sequence(&self) -> u64 {
        self.generation_sequence
    }

    pub const fn machine_policy_digest(&self) -> [u8; 32] {
        self.machine_policy_digest
    }

    pub const fn bundle_digest(&self) -> [u8; 32] {
        self.bundle_digest
    }

    pub(crate) fn collides_with_provenance_signing_key(&self, key_id: [u8; 32]) -> bool {
        self.provenance_signing_key_ids.contains(&key_id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BootBundleAssemblyError {
    C4Profile(crate::c4_profile::C4ProfileError),
    InvalidArtifact {
        root_index: usize,
    },
    InvalidArtifactProfile,
    InvalidManifest(MachineGenerationManifestError),
    InvalidProvenance {
        root_index: usize,
        error: shared::build_provenance::BuildProvenanceError,
    },
    ManifestProfileMismatch {
        root_index: usize,
    },
    InvalidRootPlan {
        root_index: usize,
        error: BootRootPlanError,
    },
    InvalidKernelPlan(KernelBootstrapPlanError),
    InvalidBundleSemantics(&'static str),
    Encode(BootBundleEncodeError),
    Decode(BootBundleError),
}

impl From<BootBundleEncodeError> for BootBundleAssemblyError {
    fn from(error: BootBundleEncodeError) -> Self {
        Self::Encode(error)
    }
}

impl From<BootBundleError> for BootBundleAssemblyError {
    fn from(error: BootBundleError) -> Self {
        Self::Decode(error)
    }
}

/// Assemble the one canonical C3 BootBundle from the exact seven root artifacts and kernel pair.
///
/// The argument order is the canonical C3 root-table order. Machine policy, object layout, root
/// order and dependency expansion are fixed and are not accepted from the caller.
#[allow(clippy::too_many_arguments)]
pub fn assemble_exact_seven_c3_boot_bundle(
    pm: &C3SystemRootArtifact,
    mm: &C3SystemRootArtifact,
    audit: &C3SystemRootArtifact,
    block: &C3SystemRootArtifact,
    rng: &C3SystemRootArtifact,
    raw_store: &C3SystemRootArtifact,
    entropy: &EntropyRootArtifact,
    kernel: &KernelElfArtifact,
    generation_sequence: u64,
) -> Result<BootBundleAssembly, BootBundleAssemblyError> {
    let manifest = crate::qemu_virt_m1_c3::manifest();
    manifest
        .validate()
        .map_err(BootBundleAssemblyError::InvalidManifest)?;

    let profiles = [
        pm.machine_boot_root_profile()
            .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 0 })?,
        mm.machine_boot_root_profile()
            .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 1 })?,
        audit
            .machine_boot_root_profile()
            .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 2 })?,
        block
            .machine_boot_root_profile()
            .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 3 })?,
        rng.machine_boot_root_profile()
            .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 4 })?,
        raw_store
            .machine_boot_root_profile()
            .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 5 })?,
        entropy
            .machine_boot_root_profile()
            .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 6 })?,
    ];
    let derived_profile = BootServiceSetPolicyProfile::new(&profiles)
        .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
    let manifest_profile = manifest
        .boot_service_set_policy()
        .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
    compare_manifest_profile(manifest_profile, derived_profile)?;
    let provenance_policy = manifest.provenance_policy();
    let provenance_signing_key_ids = provenance_signing_key_ids(
        [pm, mm, audit, block, rng, raw_store],
        entropy,
        provenance_policy,
    )?;

    let plans = [
        pm.plan(),
        mm.plan(),
        audit.plan(),
        block.plan(),
        rng.plan(),
        raw_store.plan(),
        entropy.plan(),
    ];
    let images = [
        pm.image(),
        mm.image(),
        audit.image(),
        block.image(),
        rng.image(),
        raw_store.image(),
        entropy.image(),
    ];
    for (root_index, (&plan_bytes, &image_bytes)) in plans.iter().zip(images.iter()).enumerate() {
        let expected_image_object = root_image_object_index(root_index as u32);
        let plan = RootImagePlanView::parse(plan_bytes)
            .map_err(|error| BootBundleAssemblyError::InvalidRootPlan { root_index, error })?;
        plan.validate_image_bytes(expected_image_object, image_bytes)
            .map_err(|error| BootBundleAssemblyError::InvalidRootPlan { root_index, error })?;
    }

    let kernel_plan = KernelBootstrapPlanView::parse(kernel.plan())
        .map_err(BootBundleAssemblyError::InvalidKernelPlan)?;
    kernel_plan
        .validate_image_object(C3_KERNEL_IMAGE_OBJECT_INDEX, kernel.image().len() as u64)
        .map_err(BootBundleAssemblyError::InvalidKernelPlan)?;
    if kernel_plan.header().kernel_image_bytes_object != C3_KERNEL_IMAGE_OBJECT_INDEX {
        return Err(BootBundleAssemblyError::InvalidBundleSemantics(
            "kernel image object index is not the canonical C3 slot",
        ));
    }

    let spec = build_bundle_spec(
        &profiles,
        &seven_root_objects([pm, mm, audit, block, rng, raw_store], entropy),
        kernel,
        generation_sequence,
    );
    let bytes = encode_boot_bundle(&spec)?;
    verify_bundle_semantics(
        &bytes,
        &profiles,
        &seven_root_objects([pm, mm, audit, block, rng, raw_store], entropy),
        kernel,
        generation_sequence,
    )?;

    Ok(BootBundleAssembly {
        bundle_digest: boot_bundle_digest(&bytes),
        bytes,
        generation_sequence,
        machine_policy_digest: manifest.policy_digest(),
        provenance_signing_key_ids: provenance_signing_key_ids.to_vec(),
    })
}

/// Construct the complete eleven-root bundle through the existing object encoder/verifier.
///
/// The independent manifest and CatalogBinding precede artifact production. This joins every
/// original profile and attestation to them, then retains the verified signing roles in the same
/// opaque assembly used by publication. The current seven-root publisher rejects its different
/// construction digest. Kernel embedded-policy, physical admission and target cutover are still
/// separate gates; this function does not sign or publish the resulting bytes.
#[allow(clippy::too_many_arguments)]
pub fn assemble_c4_boot_bundle(
    manifest: shared::machine_generation::MachineGenerationManifest<'_, '_>,
    pm: &C3SystemRootArtifact,
    mm: &C3SystemRootArtifact,
    audit: &C3SystemRootArtifact,
    block: &C3SystemRootArtifact,
    rng: &C3SystemRootArtifact,
    raw_store: &C3SystemRootArtifact,
    entropy: &EntropyRootArtifact,
    package: &crate::package_root::PackageRootArtifact,
    identity: &crate::identity_root::IdentityRootArtifact,
    credential: &crate::credential_root::CredentialRootArtifact,
    assembler: &crate::assembler_root::AssemblerRootArtifact,
    catalog: shared::bootstrap_catalog::CatalogBinding,
    kernel: &KernelElfArtifact,
    generation_sequence: u64,
) -> Result<BootBundleAssembly, BootBundleAssemblyError> {
    let (machine_policy_digest, provenance_signing_key_ids) =
        crate::c4_profile::validate_c4_generation_inputs(
            manifest, pm, mm, audit, block, rng, raw_store, entropy, package, identity, credential,
            assembler, catalog,
        )
        .map_err(BootBundleAssemblyError::C4Profile)?;
    let manifest_profile =
        manifest
            .boot_service_set_policy()
            .ok_or(BootBundleAssemblyError::C4Profile(
                crate::c4_profile::C4ProfileError::InvalidProfile,
            ))?;
    let profiles: &[MachineBootRootProfile<'_>;
         shared::system_boot::C4_SYSTEM_ROOT_COUNT as usize] = manifest_profile
        .roots()
        .try_into()
        .expect("the complete C4 gate validated the exact root count");
    KernelBootstrapPlanView::parse(kernel.plan())
        .and_then(|plan| {
            plan.validate_image_object(
                shared::system_boot::C4_KERNEL_IMAGE_OBJECT_INDEX,
                kernel.image().len() as u64,
            )
        })
        .map_err(BootBundleAssemblyError::InvalidKernelPlan)?;
    let objects = [
        [
            pm.plan(),
            pm.execution_context(),
            pm.initial_handle_plan(),
            pm.image(),
        ],
        [
            mm.plan(),
            mm.execution_context(),
            mm.initial_handle_plan(),
            mm.image(),
        ],
        [
            audit.plan(),
            audit.execution_context(),
            audit.initial_handle_plan(),
            audit.image(),
        ],
        [
            block.plan(),
            block.execution_context(),
            block.initial_handle_plan(),
            block.image(),
        ],
        [
            rng.plan(),
            rng.execution_context(),
            rng.initial_handle_plan(),
            rng.image(),
        ],
        [
            raw_store.plan(),
            raw_store.execution_context(),
            raw_store.initial_handle_plan(),
            raw_store.image(),
        ],
        [
            entropy.plan(),
            entropy.execution_context(),
            entropy.initial_handle_plan(),
            entropy.image(),
        ],
        [
            package.plan(),
            package.execution_context(),
            package.initial_handle_plan(),
            package.image(),
        ],
        [
            identity.plan(),
            identity.execution_context(),
            identity.initial_handle_plan(),
            identity.image(),
        ],
        [
            credential.plan(),
            credential.execution_context(),
            credential.initial_handle_plan(),
            credential.image(),
        ],
        [
            assembler.plan(),
            assembler.execution_context(),
            assembler.initial_handle_plan(),
            assembler.image(),
        ],
    ];
    let spec = build_bundle_spec(profiles, &objects, kernel, generation_sequence);
    let bytes = encode_boot_bundle(&spec)?;
    verify_bundle_semantics(&bytes, profiles, &objects, kernel, generation_sequence)?;
    Ok(BootBundleAssembly {
        bundle_digest: boot_bundle_digest(&bytes),
        bytes,
        generation_sequence,
        machine_policy_digest,
        provenance_signing_key_ids: provenance_signing_key_ids.to_vec(),
    })
}

fn provenance_signing_key_ids(
    system_roots: [&C3SystemRootArtifact; 6],
    entropy: &EntropyRootArtifact,
    policy: shared::machine_generation::ProvenanceTrustPolicy<'_>,
) -> Result<[[u8; 32]; C3_ROOT_COUNT], BootBundleAssemblyError> {
    let attestations = [
        system_roots[0].build_provenance_attestation().as_slice(),
        system_roots[1].build_provenance_attestation().as_slice(),
        system_roots[2].build_provenance_attestation().as_slice(),
        system_roots[3].build_provenance_attestation().as_slice(),
        system_roots[4].build_provenance_attestation().as_slice(),
        system_roots[5].build_provenance_attestation().as_slice(),
        entropy.build_provenance_attestation().as_slice(),
    ];
    let expected_revisions = [
        system_roots[0].package_revision_digest(),
        system_roots[1].package_revision_digest(),
        system_roots[2].package_revision_digest(),
        system_roots[3].package_revision_digest(),
        system_roots[4].package_revision_digest(),
        system_roots[5].package_revision_digest(),
        entropy.package_revision_digest(),
    ];
    let mut key_ids = [[0; 32]; C3_ROOT_COUNT];
    for (root_index, (attestation, expected_revision)) in
        attestations.into_iter().zip(expected_revisions).enumerate()
    {
        key_ids[root_index] = policy
            .verify(attestation, expected_revision)
            .map_err(|error| BootBundleAssemblyError::InvalidProvenance { root_index, error })?
            .signing_key_id();
    }
    Ok(key_ids)
}

fn compare_manifest_profile(
    manifest_profile: BootServiceSetPolicyProfile<'_>,
    derived_profile: BootServiceSetPolicyProfile<'_>,
) -> Result<(), BootBundleAssemblyError> {
    let manifest_roots = manifest_profile.roots();
    let derived_roots = derived_profile.roots();
    if manifest_roots.len() != C3_ROOT_COUNT || derived_roots.len() != C3_ROOT_COUNT {
        return Err(BootBundleAssemblyError::InvalidBundleSemantics(
            "C3 exact-seven profile must contain exactly seven roots",
        ));
    }
    for root_index in 0..C3_ROOT_COUNT {
        if !root_profiles_equal(manifest_roots[root_index], derived_roots[root_index]) {
            return Err(BootBundleAssemblyError::ManifestProfileMismatch { root_index });
        }
    }
    if manifest_profile.pm_root_index() != derived_profile.pm_root_index()
        || manifest_profile.memory_handoff_root_index()
            != derived_profile.memory_handoff_root_index()
        || manifest_profile.policy_digest() != derived_profile.policy_digest()
    {
        return Err(BootBundleAssemblyError::InvalidBundleSemantics(
            "manifest profile digest does not match derived exact-seven profile",
        ));
    }
    Ok(())
}

fn seven_root_objects<'a>(
    system_roots: [&'a C3SystemRootArtifact; 6],
    entropy: &'a EntropyRootArtifact,
) -> [[&'a [u8]; 4]; C3_ROOT_COUNT] {
    [
        [
            system_roots[0].plan(),
            system_roots[0].execution_context(),
            system_roots[0].initial_handle_plan(),
            system_roots[0].image(),
        ],
        [
            system_roots[1].plan(),
            system_roots[1].execution_context(),
            system_roots[1].initial_handle_plan(),
            system_roots[1].image(),
        ],
        [
            system_roots[2].plan(),
            system_roots[2].execution_context(),
            system_roots[2].initial_handle_plan(),
            system_roots[2].image(),
        ],
        [
            system_roots[3].plan(),
            system_roots[3].execution_context(),
            system_roots[3].initial_handle_plan(),
            system_roots[3].image(),
        ],
        [
            system_roots[4].plan(),
            system_roots[4].execution_context(),
            system_roots[4].initial_handle_plan(),
            system_roots[4].image(),
        ],
        [
            system_roots[5].plan(),
            system_roots[5].execution_context(),
            system_roots[5].initial_handle_plan(),
            system_roots[5].image(),
        ],
        [
            entropy.plan(),
            entropy.execution_context(),
            entropy.initial_handle_plan(),
            entropy.image(),
        ],
    ]
}

pub(crate) fn build_bundle_spec<const N: usize>(
    profiles: &[MachineBootRootProfile<'_>; N],
    objects: &[[&[u8]; 4]; N],
    kernel: &KernelElfArtifact,
    generation_sequence: u64,
) -> BootBundleSpec {
    let mut roots = Vec::with_capacity(N);
    let mut bundle_objects = Vec::with_capacity(N * OBJECTS_PER_ROOT as usize + 2);

    for (root_index, profile) in profiles.iter().copied().enumerate() {
        let root_index_u32 = root_index as u32;
        bundle_objects.push(object(
            BootObjectKind::RootImagePlan,
            objects[root_index][0],
        ));
        bundle_objects.push(object(
            BootObjectKind::ExecutionContext,
            objects[root_index][1],
        ));
        bundle_objects.push(object(
            BootObjectKind::InitialHandlePlan,
            objects[root_index][2],
        ));
        bundle_objects.push(object(
            BootObjectKind::RootImageBytes,
            objects[root_index][3],
        ));
        roots.push(BootBundleRoot {
            root_role_id: profile.root_role_id,
            pm_genesis: profile.pm_genesis,
            kernel_abi_revision: profile.kernel_abi_revision,
            root_image_plan_object: root_plan_object_index(root_index_u32),
            execution_context_object: root_execution_context_object_index(root_index_u32),
            initial_handle_plan_object: root_initial_handle_plan_object_index(root_index_u32),
            dependencies: dependency_indices(profile.direct_dependency_mask),
        });
    }

    bundle_objects.push(object(BootObjectKind::KernelBootstrapPlan, kernel.plan()));
    bundle_objects.push(object(BootObjectKind::KernelImageBytes, kernel.image()));

    BootBundleSpec {
        generation_sequence,
        roots,
        objects: bundle_objects,
    }
}

fn verify_bundle_semantics<const N: usize>(
    bytes: &[u8],
    profiles: &[MachineBootRootProfile<'_>; N],
    objects: &[[&[u8]; 4]; N],
    kernel: &KernelElfArtifact,
    generation_sequence: u64,
) -> Result<(), BootBundleAssemblyError> {
    let view = BootBundleView::parse(bytes)?;
    let header = view.header();
    let dependency_count: usize = profiles
        .iter()
        .map(|profile| profile.direct_dependency_mask.count_ones() as usize)
        .sum();
    if header.generation_sequence != generation_sequence
        || header.root_count as usize != N
        || header.dependency_count as usize != dependency_count
        || header.object_count as usize != N * OBJECTS_PER_ROOT as usize + 2
    {
        return Err(BootBundleAssemblyError::InvalidBundleSemantics(
            "bundle header does not match canonical root/object shape",
        ));
    }

    let mut dependency_cursor = 0usize;
    for (root_index, profile) in profiles.iter().copied().enumerate() {
        let root = view.root(root_index)?;
        let expected_dependencies = dependency_indices(profile.direct_dependency_mask);
        if root.root_role_id != profile.root_role_id
            || root.is_pm_genesis() != profile.pm_genesis
            || root.kernel_abi_revision != profile.kernel_abi_revision
            || root.root_image_plan_object != root_plan_object_index(root_index as u32)
            || root.execution_context_object
                != root_execution_context_object_index(root_index as u32)
            || root.initial_handle_plan_object
                != root_initial_handle_plan_object_index(root_index as u32)
            || root.first_dependency as usize != dependency_cursor
            || root.dependency_count as usize != expected_dependencies.len()
        {
            return Err(BootBundleAssemblyError::InvalidBundleSemantics(
                "root record does not match canonical layout",
            ));
        }
        for dependency in expected_dependencies {
            if view.dependency(dependency_cursor)? != dependency {
                return Err(BootBundleAssemblyError::InvalidBundleSemantics(
                    "dependency table does not match canonical low-bit expansion",
                ));
            }
            dependency_cursor += 1;
        }
    }
    if dependency_cursor != dependency_count {
        return Err(BootBundleAssemblyError::InvalidBundleSemantics(
            "dependency table length is not the canonical length",
        ));
    }

    for root_index in 0..N {
        let root_index_u32 = root_index as u32;
        let [plan_bytes, context_bytes, handle_bytes, image_bytes] = objects[root_index];
        verify_object(
            view,
            root_plan_object_index(root_index_u32),
            BootObjectKind::RootImagePlan,
            plan_bytes,
        )?;
        verify_object(
            view,
            root_execution_context_object_index(root_index_u32),
            BootObjectKind::ExecutionContext,
            context_bytes,
        )?;
        verify_object(
            view,
            root_initial_handle_plan_object_index(root_index_u32),
            BootObjectKind::InitialHandlePlan,
            handle_bytes,
        )?;
        verify_object(
            view,
            root_image_object_index(root_index_u32),
            BootObjectKind::RootImageBytes,
            image_bytes,
        )?;

        let profile = profiles[root_index];
        for (offset, digest) in [
            profile.root_image_plan_digest,
            profile.execution_context_digest,
            profile.initial_handle_plan_digest,
            profile.root_image_bytes_digest,
        ]
        .into_iter()
        .enumerate()
        {
            if view
                .object(root_index * OBJECTS_PER_ROOT as usize + offset)?
                .digest
                != digest
            {
                return Err(BootBundleAssemblyError::InvalidBundleSemantics(
                    "object digest does not match the independently validated root profile",
                ));
            }
        }

        let plan = RootImagePlanView::parse(
            view.object_bytes(root_plan_object_index(root_index_u32) as usize)?,
        )
        .map_err(|error| BootBundleAssemblyError::InvalidRootPlan { root_index, error })?;
        plan.validate_image_bytes(
            root_image_object_index(root_index_u32),
            view.object_bytes(root_image_object_index(root_index_u32) as usize)?,
        )
        .map_err(|error| BootBundleAssemblyError::InvalidRootPlan { root_index, error })?;
    }

    let kernel_plan_index = kernel_plan_object_index(N);
    let kernel_image_index = kernel_image_object_index(N);
    verify_object(
        view,
        kernel_plan_index,
        BootObjectKind::KernelBootstrapPlan,
        kernel.plan(),
    )?;
    verify_object(
        view,
        kernel_image_index,
        BootObjectKind::KernelImageBytes,
        kernel.image(),
    )?;
    let kernel_plan =
        KernelBootstrapPlanView::parse(view.object_bytes(kernel_plan_index as usize)?)
            .map_err(BootBundleAssemblyError::InvalidKernelPlan)?;
    kernel_plan
        .validate_image_object(
            kernel_image_index,
            view.object_bytes(kernel_image_index as usize)?.len() as u64,
        )
        .map_err(BootBundleAssemblyError::InvalidKernelPlan)?;

    Ok(())
}

fn verify_object(
    view: BootBundleView<'_>,
    object_index: u32,
    expected_kind: BootObjectKind,
    expected_bytes: &[u8],
) -> Result<(), BootBundleAssemblyError> {
    let record = view.object(object_index as usize)?;
    let bytes = view.object_bytes(object_index as usize)?;
    if record.kind != expected_kind
        || bytes != expected_bytes
        || record.bytes != expected_bytes.len() as u64
        || record.digest != boot_object_digest(expected_kind, expected_bytes)
    {
        return Err(BootBundleAssemblyError::InvalidBundleSemantics(
            "object table does not match expected artifact bytes",
        ));
    }
    Ok(())
}

fn object(kind: BootObjectKind, bytes: &[u8]) -> BootBundleObject {
    BootBundleObject {
        kind,
        bytes: bytes.to_vec(),
    }
}

fn dependency_indices(mask: u16) -> Vec<u32> {
    let mut dependencies = Vec::new();
    let mut bit = 0u32;
    while bit < 16 {
        if mask & (1u16 << bit) != 0 {
            dependencies.push(bit);
        }
        bit += 1;
    }
    dependencies
}

const fn root_plan_object_index(root_index: u32) -> u32 {
    OBJECTS_PER_ROOT * root_index
}

const fn root_execution_context_object_index(root_index: u32) -> u32 {
    root_plan_object_index(root_index) + 1
}

const fn root_initial_handle_plan_object_index(root_index: u32) -> u32 {
    root_plan_object_index(root_index) + 2
}

const fn root_image_object_index(root_index: u32) -> u32 {
    root_plan_object_index(root_index) + 3
}

const fn kernel_plan_object_index(root_count: usize) -> u32 {
    OBJECTS_PER_ROOT * root_count as u32
}

const fn kernel_image_object_index(root_count: usize) -> u32 {
    kernel_plan_object_index(root_count) + 1
}

pub(crate) fn root_profiles_equal(
    left: MachineBootRootProfile<'_>,
    right: MachineBootRootProfile<'_>,
) -> bool {
    left.root_role_id == right.root_role_id
        && left.direct_dependency_mask == right.direct_dependency_mask
        && left.pm_genesis == right.pm_genesis
        && left.memory_handoff_recipient == right.memory_handoff_recipient
        && left.root_image_plan_digest == right.root_image_plan_digest
        && left.execution_context_digest == right.execution_context_digest
        && left.initial_handle_plan_digest == right.initial_handle_plan_digest
        && left.root_image_bytes_digest == right.root_image_bytes_digest
        && left.package_revision_digest == right.package_revision_digest
        && left.ready_contract_digest == right.ready_contract_digest
        && left.entry_contract == right.entry_contract
        && left.execution_class == right.execution_class
        && left.kernel_abi_revision == right.kernel_abi_revision
        && left.trap_abi_class == right.trap_abi_class
        && left.startup_abi_revision == right.startup_abi_revision
        && left.loader_policy_revision == right.loader_policy_revision
        && left.system_workspace_id == right.system_workspace_id
        && left.workspace_generation == right.workspace_generation
        && left.identity_policy_revision == right.identity_policy_revision
        && left.charge_policy_revision == right.charge_policy_revision
        && left.grant_policy_revision == right.grant_policy_revision
        && left.initial_handle_count == right.initial_handle_count
        && left.launch_timeout_ticks == right.launch_timeout_ticks
        && left.layout_window_start == right.layout_window_start
        && left.layout_window_end == right.layout_window_end
        && left.max_stack_random_padding == right.max_stack_random_padding
        && left.initial_handles == right.initial_handles
        && left.driver_dma_windows == right.driver_dma_windows
        && left.bulk_buffer_windows == right.bulk_buffer_windows
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use ed25519_dalek::SigningKey;
    use shared::boot_bundle::BootBundleView;

    use super::*;
    use crate::{
        c3_system_boot::{
            build_audit_root_artifact, build_block_driver_root_artifact,
            build_entropy_root_artifact, build_mm_root_artifact, build_pm_root_artifact,
            build_raw_store_root_artifact, build_rng_driver_root_artifact, C3SystemRootBuildPolicy,
        },
        kernel_elf::{build_kernel_elf_artifact, KernelElfBuildPolicy},
        qemu_virt_m1_c3,
        raw_image::{write_machine_raw_image, RawImageBuildError},
        root_elf::tests::{
            audit_fixture_elf, driver_fixture_elf, entropy_fixture_elf, fixture_elf,
            raw_store_fixture_elf,
        },
        system_root_package::{NativeBuildContract, SystemRootBuildProvenance},
    };

    static TEST_DIRECTORY_SEQUENCE: AtomicU64 = AtomicU64::new(1);

    fn root_policy(image_object: u32) -> C3SystemRootBuildPolicy {
        C3SystemRootBuildPolicy {
            root_image_bytes_object: image_object,
            stack_bytes: 64 * 1024,
            system_workspace_id: 9,
            workspace_generation: 7,
            identity_policy_revision: 2,
            charge_policy_revision: 3,
        }
    }

    fn entropy_policy() -> crate::entropy_root::EntropyRootBuildPolicy {
        crate::entropy_root::EntropyRootBuildPolicy {
            root_image_bytes_object: 27,
            stack_bytes: 64 * 1024,
            system_workspace_id: 9,
            workspace_generation: 7,
            identity_policy_revision: 2,
            charge_policy_revision: 3,
        }
    }

    fn provenance_at_epoch<'a>(
        signing_key: &'a SigningKey,
        trust_policy_epoch: u64,
    ) -> SystemRootBuildProvenance<'a> {
        SystemRootBuildProvenance {
            source_revision_digest: [0x81; 32],
            source_content_digest: [0x82; 32],
            native_build: NativeBuildContract {
                compiler: b"rustc exact",
                target_spec: b"target exact",
                cargo: b"cargo exact",
                codegen: b"codegen exact",
                linker_script: b"link exact",
            },
            build_environment_digest: [0x83; 32],
            builder_identity: [0x84; 32],
            trust_policy_epoch,
            signing_key,
        }
    }

    fn provenance<'a>(signing_key: &'a SigningKey) -> SystemRootBuildProvenance<'a> {
        provenance_at_epoch(
            signing_key,
            qemu_virt_m1_c3::manifest().provenance_policy().epoch(),
        )
    }

    fn kernel_fixture_elf() -> Vec<u8> {
        crate::elf_page_template::tests::formal_fixture()
    }

    fn kernel_policy(image_object: u32) -> KernelElfBuildPolicy {
        KernelElfBuildPolicy {
            kernel_image_bytes_object: image_object,
            stack_bytes: 64 * 1024,
            page_table_bytes: 16 * 1024,
        }
    }

    fn build_exact_inputs() -> (
        C3SystemRootArtifact,
        C3SystemRootArtifact,
        C3SystemRootArtifact,
        C3SystemRootArtifact,
        C3SystemRootArtifact,
        C3SystemRootArtifact,
        EntropyRootArtifact,
        KernelElfArtifact,
    ) {
        let provenance_key = SigningKey::from_bytes(&[0x53; 32]);

        let pm =
            build_pm_root_artifact(&fixture_elf(), root_policy(3), provenance(&provenance_key))
                .unwrap();
        let mm = build_mm_root_artifact(
            &crate::root_elf::tests::mm_fixture_elf(),
            root_policy(7),
            provenance(&provenance_key),
            crate::qemu_virt_m1_c3::bootstrap_catalog_binding(),
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            None,
        )
        .unwrap();
        let audit = build_audit_root_artifact(
            &audit_fixture_elf(),
            root_policy(11),
            provenance(&provenance_key),
        )
        .unwrap();
        let block = build_block_driver_root_artifact(
            &driver_fixture_elf(),
            root_policy(15),
            provenance(&provenance_key),
        )
        .unwrap();
        let rng = build_rng_driver_root_artifact(
            &driver_fixture_elf(),
            root_policy(19),
            provenance(&provenance_key),
        )
        .unwrap();
        let raw = build_raw_store_root_artifact(
            &raw_store_fixture_elf(),
            root_policy(23),
            provenance(&provenance_key),
        )
        .unwrap();
        let entropy = build_entropy_root_artifact(
            &entropy_fixture_elf(),
            entropy_policy(),
            provenance(&provenance_key),
        )
        .unwrap();
        let kernel = build_kernel_elf_artifact(&kernel_fixture_elf(), kernel_policy(29)).unwrap();
        (pm, mm, audit, block, rng, raw, entropy, kernel)
    }

    fn fixture_assembly() -> BootBundleAssembly {
        let (pm, mm, audit, block, rng, raw, entropy, kernel) = build_exact_inputs();
        let profiles = [
            pm.machine_boot_root_profile().unwrap(),
            mm.machine_boot_root_profile().unwrap(),
            audit.machine_boot_root_profile().unwrap(),
            block.machine_boot_root_profile().unwrap(),
            rng.machine_boot_root_profile().unwrap(),
            raw.machine_boot_root_profile().unwrap(),
            entropy.machine_boot_root_profile().unwrap(),
        ];
        let objects = seven_root_objects([&pm, &mm, &audit, &block, &rng, &raw], &entropy);
        let bytes =
            encode_boot_bundle(&build_bundle_spec(&profiles, &objects, &kernel, 9)).unwrap();
        verify_bundle_semantics(&bytes, &profiles, &objects, &kernel, 9).unwrap();
        let provenance_signing_key_ids = provenance_signing_key_ids(
            [&pm, &mm, &audit, &block, &rng, &raw],
            &entropy,
            crate::test_machine_manifest().provenance_policy(),
        )
        .unwrap();
        let manifest = qemu_virt_m1_c3::manifest();
        BootBundleAssembly {
            bundle_digest: boot_bundle_digest(&bytes),
            bytes,
            generation_sequence: 9,
            machine_policy_digest: manifest.policy_digest(),
            provenance_signing_key_ids: provenance_signing_key_ids.to_vec(),
        }
    }

    #[test]
    fn checked_machine_profile_is_the_only_eleven_root_manifest_input() {
        let manifest = qemu_virt_m1_c3::manifest();
        let profile = manifest
            .boot_service_set_policy()
            .expect("the canonical machine manifest has a single-kernel C4 profile");
        let roots = profile.roots();
        assert_eq!(
            roots.len(),
            shared::system_boot::C4_SYSTEM_ROOT_COUNT as usize
        );
        assert_eq!(profile.pm_root_index(), 0);
        assert_eq!(profile.memory_handoff_root_index(), 1);
        assert_eq!(
            roots.iter().map(|r| r.root_role_id).collect::<Vec<_>>(),
            shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS
        );
        assert_eq!(
            roots
                .iter()
                .map(|r| r.direct_dependency_mask)
                .collect::<Vec<_>>(),
            shared::system_boot::C4_DIRECT_DEPENDENCY_MASKS
        );
        let memory = profile.runtime_memory().unwrap();
        assert_eq!(memory, &qemu_virt_m1_c3::SYSTEM_MEMORY_POLICY);
        assert_eq!(
            manifest.bootstrap_catalog_binding(),
            qemu_virt_m1_c3::bootstrap_catalog_binding()
        );
    }

    #[test]
    fn provenance_publication_requires_manifest_signer_and_epoch() {
        let (pm, mm, audit, block, rng, raw, entropy, _kernel) = build_exact_inputs();
        let policy = crate::test_machine_manifest().provenance_policy();

        let mut tampered = *pm.build_provenance_attestation();
        tampered[384] ^= 1;
        assert_eq!(
            policy.verify(&tampered, pm.package_revision_digest()),
            Err(shared::build_provenance::BuildProvenanceError::SignatureMismatch)
        );

        let unknown_signer = SigningKey::from_bytes(&[0x54; 32]);
        let unknown_pm =
            build_pm_root_artifact(&fixture_elf(), root_policy(3), provenance(&unknown_signer))
                .unwrap();
        assert!(matches!(
            provenance_signing_key_ids(
                [&unknown_pm, &mm, &audit, &block, &rng, &raw],
                &entropy,
                policy,
            ),
            Err(BootBundleAssemblyError::InvalidProvenance {
                root_index: 0,
                error: shared::build_provenance::BuildProvenanceError::UnknownSigningKey
            })
        ));

        let trusted_signer = SigningKey::from_bytes(&[0x53; 32]);
        let wrong_epoch_pm = build_pm_root_artifact(
            &fixture_elf(),
            root_policy(3),
            provenance_at_epoch(&trusted_signer, 8),
        )
        .unwrap();
        assert!(matches!(
            provenance_signing_key_ids(
                [&wrong_epoch_pm, &mm, &audit, &block, &rng, &raw],
                &entropy,
                policy,
            ),
            Err(BootBundleAssemblyError::InvalidProvenance {
                root_index: 0,
                error: shared::build_provenance::BuildProvenanceError::TrustPolicyEpochMismatch
            })
        ));
    }

    #[test]
    fn checked_machine_profile_places_every_c3_root_in_exclusive_layout_window() {
        let manifest = qemu_virt_m1_c3::manifest();
        let profile = manifest
            .boot_service_set_policy()
            .expect("the canonical machine manifest has a single-kernel C4 profile");
        let window_start = qemu_virt_m1_c3::C3_LAYOUT_WINDOW_START;
        let window_end = qemu_virt_m1_c3::C3_LAYOUT_WINDOW_END;
        let window_bytes = window_end.checked_sub(window_start).unwrap();

        assert_eq!(window_start, 0x0000_8000_0000);
        assert_eq!(
            window_end,
            shared::boot_private_handoff::BOOT_PRIVATE_SOURCE_WINDOW_BASE
        );
        assert!(profile.roots().iter().all(|root| {
            root.layout_window_start == window_start && root.layout_window_end == window_end
        }));

        let (pm, mm, audit, block, rng, raw, entropy, _) = build_exact_inputs();
        for plan_bytes in [
            pm.plan(),
            mm.plan(),
            audit.plan(),
            block.plan(),
            rng.plan(),
            raw.plan(),
            entropy.plan(),
        ] {
            let plan = RootImagePlanView::parse(plan_bytes).unwrap();
            for mapping_index in 0..plan.header().mapping_count as usize {
                let mapping = plan.mapping(mapping_index).unwrap();
                let reservation_end = mapping
                    .relative_offset
                    .checked_add(mapping.memory_bytes)
                    .and_then(|end| end.checked_add(mapping.guard_high_bytes))
                    .unwrap();
                assert!(reservation_end <= window_bytes);
            }
        }
    }

    #[test]
    fn canonical_layout_mechanism_roundtrips_fixture_artifacts() {
        let (pm, mm, audit, block, rng, raw, entropy, kernel) = build_exact_inputs();
        let profiles = [
            pm.machine_boot_root_profile().unwrap(),
            mm.machine_boot_root_profile().unwrap(),
            audit.machine_boot_root_profile().unwrap(),
            block.machine_boot_root_profile().unwrap(),
            rng.machine_boot_root_profile().unwrap(),
            raw.machine_boot_root_profile().unwrap(),
            entropy.machine_boot_root_profile().unwrap(),
        ];
        let objects = seven_root_objects([&pm, &mm, &audit, &block, &rng, &raw], &entropy);
        let spec = build_bundle_spec(&profiles, &objects, &kernel, 9);
        let bytes = encode_boot_bundle(&spec).unwrap();
        verify_bundle_semantics(&bytes, &profiles, &objects, &kernel, 9).unwrap();

        let view = BootBundleView::parse(&bytes).unwrap();
        assert_eq!(view.header().root_count, 7);
        assert_eq!(view.header().dependency_count, 6);
        assert_eq!(view.header().object_count, 30);
        assert_eq!(view.root(6).unwrap().first_dependency, 5);
        assert_eq!(view.dependency(5).unwrap(), 4);
        assert_eq!(view.header().generation_sequence, 9);
        assert_ne!(boot_bundle_digest(&bytes), [0; 32]);
    }

    #[test]
    fn semantic_verifier_rejects_reencoded_context_substitution() {
        let (pm, mm, audit, block, rng, raw, entropy, kernel) = build_exact_inputs();
        let profiles = [
            pm.machine_boot_root_profile().unwrap(),
            mm.machine_boot_root_profile().unwrap(),
            audit.machine_boot_root_profile().unwrap(),
            block.machine_boot_root_profile().unwrap(),
            rng.machine_boot_root_profile().unwrap(),
            raw.machine_boot_root_profile().unwrap(),
            entropy.machine_boot_root_profile().unwrap(),
        ];
        let mut objects = seven_root_objects([&pm, &mm, &audit, &block, &rng, &raw], &entropy);
        // Re-encoding makes bytes, object kind and object hash agree with each other. The
        // independent root profile must still catch an accidental cross-root substitution.
        assert_ne!(objects[6][1], objects[5][1]);
        objects[6][1] = objects[5][1];
        let bytes =
            encode_boot_bundle(&build_bundle_spec(&profiles, &objects, &kernel, 9)).unwrap();
        assert!(matches!(
            verify_bundle_semantics(&bytes, &profiles, &objects, &kernel, 9),
            Err(BootBundleAssemblyError::InvalidBundleSemantics(
                "object digest does not match the independently validated root profile"
            ))
        ));
    }

    #[test]
    fn checked_manifest_rejects_nonmatching_fixture_artifacts() {
        let (pm, mm, audit, block, rng, raw, entropy, kernel) = build_exact_inputs();

        assert!(matches!(
            assemble_exact_seven_c3_boot_bundle(
                &pm, &mm, &audit, &block, &rng, &raw, &entropy, &kernel, 9,
            ),
            Err(BootBundleAssemblyError::InvalidBundleSemantics(
                "C3 exact-seven profile must contain exactly seven roots"
            ))
        ));
    }

    #[test]
    fn noncanonical_root_and_kernel_object_indices_fail_their_typed_plans() {
        let signing_key = SigningKey::from_bytes(&[0x55; 32]);
        let pm = build_pm_root_artifact(&fixture_elf(), root_policy(5), provenance(&signing_key))
            .unwrap();
        let pm_plan = RootImagePlanView::parse(pm.plan()).unwrap();
        assert!(matches!(
            pm_plan.validate_image_bytes(root_image_object_index(0), pm.image()),
            Err(BootRootPlanError::InvalidImageObject)
        ));

        let kernel = build_kernel_elf_artifact(&kernel_fixture_elf(), kernel_policy(23)).unwrap();
        let kernel_plan = KernelBootstrapPlanView::parse(kernel.plan()).unwrap();
        assert!(matches!(
            kernel_plan
                .validate_image_object(C3_KERNEL_IMAGE_OBJECT_INDEX, kernel.image().len() as u64),
            Err(KernelBootstrapPlanError::InvalidImageObject)
        ));
    }

    #[test]
    fn boot_key_role_collision_is_path_independent_and_creates_no_output() {
        let assembly = fixture_assembly();
        let directory = TestDirectory::new();
        let original = directory.path.join("provenance-and-boot.der");
        let copied = directory.path.join("copied-boot.der");
        fs::write(&original, pkcs8_der([0x53; 32])).unwrap();
        fs::copy(&original, &copied).unwrap();
        let mut aliases = vec![original.clone(), copied];

        let hardlink = directory.path.join("hardlink-boot.der");
        fs::hard_link(&original, &hardlink).unwrap();
        aliases.push(hardlink);
        #[cfg(unix)]
        {
            let symlink = directory.path.join("symlink-boot.der");
            std::os::unix::fs::symlink(&original, &symlink).unwrap();
            aliases.push(symlink);
        }

        for (index, key_path) in aliases.iter().enumerate() {
            let output = directory.path.join(format!("collision-{index}.raw"));
            assert!(matches!(
                write_machine_raw_image(
                    &assembly,
                    key_path,
                    &output,
                    96 * 1024 * 1024,
                    include_bytes!("../../../machines/qemu-virt-m1-catalog.bin"),
                    &catalog_packages(),
                ),
                Err(RawImageBuildError::SigningRoleCollision)
            ));
            assert!(!output.exists());
            assert!(!temporary_path(&output).exists());
        }
    }

    #[test]
    fn catalog_rejection_precedes_key_io_and_normal_staging_is_always_removed() {
        let assembly = fixture_assembly();
        let directory = TestDirectory::new();
        let missing_key = directory.path.join("missing.der");
        let output = directory.path.join("machine.raw");
        assert!(matches!(
            write_machine_raw_image(&assembly, &missing_key, &output, 1u64 << 50, &[], &[],),
            Err(RawImageBuildError::MachineImageSizeMismatch)
        ));
        assert_eq!(fs::read_dir(&directory.path).unwrap().count(), 0);
        let catalog = include_bytes!("../../../machines/qemu-virt-m1-catalog.bin");
        let mut wrong = *catalog;
        wrong[wrong.len() - 1] ^= 1;
        for (bytes, packages, provision_error) in [
            (wrong.as_slice(), catalog_packages().as_slice(), true),
            (catalog.as_slice(), &[][..], true),
            (catalog.as_slice(), catalog_packages().as_slice(), false),
        ] {
            let error = write_machine_raw_image(
                &assembly,
                &missing_key,
                &output,
                96 * 1024 * 1024,
                bytes,
                packages,
            )
            .unwrap_err();
            if provision_error {
                assert!(matches!(error, RawImageBuildError::BootstrapProvision(_)));
            } else {
                assert!(matches!(error, RawImageBuildError::Io(_)));
            }
            assert_eq!(fs::read_dir(&directory.path).unwrap().count(), 0);
        }
    }

    pub(crate) fn catalog_packages() -> [crate::bootstrap_provision::Package<'static>; 2] {
        macro_rules! content {
            ($n:literal) => {
                include_bytes!(concat!("../tests/fixtures/native-content/", $n)).as_slice()
            };
        }
        macro_rules! proof {
            ($n:literal) => {
                include_bytes!(concat!("../tests/fixtures/native-provenance/", $n)).as_slice()
            };
        }
        const PACKAGES: [crate::bootstrap_provision::Package<'static>; 2] = [
            crate::bootstrap_provision::Package {
                manifest: content!("consumer.manifest"),
                objects: &[
                    content!("answer.contract"),
                    content!("consumer.elf"),
                    content!("consumer.entry-contract"),
                ],
                attestations: &[proof!("consumer.provenance")],
            },
            crate::bootstrap_provision::Package {
                manifest: content!("provider1.manifest"),
                objects: &[content!("answer.contract"), content!("provider1.elf")],
                attestations: &[proof!("provider1.provenance")],
            },
        ];
        PACKAGES
    }

    fn pkcs8_der(seed: [u8; 32]) -> [u8; 48] {
        let mut der = [0u8; 48];
        der[..16].copy_from_slice(&[
            0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22,
            0x04, 0x20,
        ]);
        der[16..].copy_from_slice(&seed);
        der
    }

    fn temporary_path(output: &Path) -> PathBuf {
        let mut temporary = output.as_os_str().to_os_string();
        temporary.push(format!(".{}.tmp", std::process::id()));
        PathBuf::from(temporary)
    }

    struct TestDirectory {
        path: PathBuf,
    }

    impl TestDirectory {
        fn new() -> Self {
            let sequence = TEST_DIRECTORY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "scriptos-c3-signing-role-test-{}-{sequence}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}
