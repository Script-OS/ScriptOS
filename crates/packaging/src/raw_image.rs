//! Host-only protected raw-image construction.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use ed25519_dalek::pkcs8::DecodePrivateKey;
use ed25519_dalek::{Signer, SigningKey};
use shared::boot_bundle::{boot_bundle_digest, BootBundleView};
use shared::boot_control::{BootControlState, BootSlotIdentity};
use shared::boot_slot::{
    authenticate_boot_slot_header, verify_boot_slot_payload, TrustedBootRoster,
    BOOT_SLOT_BUNDLE_OFFSET, BOOT_SLOT_HEADER_BLOCK_BYTES, BOOT_SLOT_HEADER_BYTES, BOOT_SLOT_MAGIC,
    BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519, BOOT_SLOT_VERSION,
};
use shared::build_provenance::provenance_signing_key_id;
use shared::machine_generation::{MachineBootRange, MachineGenerationManifest};

use crate::atomic_file::{AtomicNewFile, AtomicPublishError};
use crate::c3_generation::BootBundleAssembly;

const INITIAL_RECORD_GENERATION: u64 = 1;
const INITIAL_PHYSICAL_SLOT_GENERATION: u64 = 1;

#[derive(Debug)]
pub enum RawImageBuildError {
    Io(io::Error),
    InvalidManifest,
    MachinePolicyMismatch,
    InvalidBundle,
    M1Source(crate::m1_boot_source::M1SignedSlotPrepareError),
    PackageDomainMismatch,
    ImageReadbackMismatch,
    BootstrapProvision(crate::bootstrap_provision::Error),
    BundleTooLarge,
    InvalidSigningKey,
    SigningRoleCollision,
    SigningKeyNotTrusted,
    ImageTooSmall,
    ImageSizeMisaligned,
    MachineImageSizeMismatch,
    OutputAlreadyExists,
    PublishIndeterminate {
        publish_error: io::Error,
        rollback_error: io::Error,
    },
    AddressOverflow,
}

impl fmt::Display for RawImageBuildError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "I/O failed: {error}"),
            Self::InvalidManifest => formatter.write_str("machine manifest validation failed"),
            Self::MachinePolicyMismatch => {
                formatter.write_str("assembled bundle belongs to another machine policy")
            }
            Self::BootstrapProvision(error) => write!(formatter, "bootstrap catalog provisioning rejected: {error:?}"),
            Self::InvalidBundle => formatter.write_str("boot bundle is not canonical"),
            Self::M1Source(error) => write!(formatter, "M1 signed source rejected: {error:?}"),
            Self::PackageDomainMismatch => formatter.write_str("M1 SystemPackage domain differs from the bootstrap provisioner"),
            Self::ImageReadbackMismatch => formatter.write_str("staged M1 image differs from its exact source/control/geometry"),
            Self::BundleTooLarge => formatter.write_str("boot bundle exceeds the protected slot"),
            Self::InvalidSigningKey => {
                formatter.write_str("external Ed25519 PKCS#8 DER is invalid")
            }
            Self::SigningRoleCollision => formatter.write_str(
                "boot signing key is also used by a C3 root build-provenance attestation",
            ),
            Self::SigningKeyNotTrusted => {
                formatter.write_str("external signing key is absent from the manifest roster")
            }
            Self::ImageTooSmall => {
                formatter.write_str("raw image does not contain every protected range")
            }
            Self::MachineImageSizeMismatch => formatter.write_str("raw image size differs from the finite machine provisioning input"),
            Self::ImageSizeMisaligned => {
                formatter.write_str("raw image size is not logical-block aligned")
            }
            Self::OutputAlreadyExists => {
                formatter.write_str("output already exists; builder never overwrites artifacts")
            }
            Self::PublishIndeterminate {
                publish_error,
                rollback_error,
            } => write!(
                formatter,
                "raw-image publication state is indeterminate (publish: {publish_error}; rollback: {rollback_error})"
            ),
            Self::AddressOverflow => {
                formatter.write_str("raw image address calculation overflowed")
            }
        }
    }
}

impl std::error::Error for RawImageBuildError {}

impl From<io::Error> for RawImageBuildError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Sign the verified machine assembly and atomically publish its protected and provisioned data regions.
///
/// The opaque assembly is the only accepted bundle input. This function rebinds it to the unique
/// no-argument machine manifest before reading the boot signing key or creating a temporary file.
pub fn write_machine_raw_image(
    assembly: &BootBundleAssembly,
    boot_signing_key_path: &Path,
    output_path: &Path,
    image_bytes: u64,
    catalog: &[u8],
    packages: &[crate::bootstrap_provision::Package<'_>],
) -> Result<(), RawImageBuildError> {
    let manifest = crate::qemu_virt_m1_c3::manifest();
    if assembly.machine_policy_digest() != manifest.policy_digest() {
        return Err(RawImageBuildError::MachinePolicyMismatch);
    }
    if image_bytes != crate::qemu_virt_m1_c3::RAW_IMAGE_BYTES {
        return Err(RawImageBuildError::MachineImageSizeMismatch);
    }
    write_validated_bundle(
        Some(assembly),
        manifest,
        assembly.bytes(),
        assembly.generation_sequence(),
        assembly.bundle_digest(),
        boot_signing_key_path,
        output_path,
        image_bytes,
        Some((catalog, packages)),
    )
}

/// Publish a fresh M1 source and its exact initial control state in one new image.
/// The caller supplies the same post-ELF approved Manifest/source and finite machine image size.
/// This creates an offline image; it grants no runtime I/O or publication authority.
#[allow(clippy::too_many_arguments)]
pub fn write_m1_raw_image(
    manifest: MachineGenerationManifest<'_, '_>,
    source: &[u8],
    generation_sequence: u64,
    boot_signing_key_path: &Path,
    output_path: &Path,
    image_bytes: u64,
    catalog: &[u8],
    packages: &[crate::bootstrap_provision::Package<'_>],
    native_sources: &[&crate::boot_native_source::CheckedBootNativeSource],
    initial_blueprint: Option<&crate::bootstrap_provision::InitialBlueprintSeed<'_>>,
) -> Result<(), RawImageBuildError> {
    use crate::m1_boot_source::{prepare_m1_signed_slot, M1SignedSlotPrepareError};
    use shared::boot_policy::M1RawStoreCaller;
    use shared::m1_boot_control::{select_for_policy, M1BootControlState};
    use shared::m1_boot_slot::{
        authenticate_m1_boot_slot_header, verify_m1_boot_slot_payload,
        M1_BOOT_SLOT_HEADER_BLOCK_BYTES, M1_BOOT_SLOT_SOURCE_OFFSET,
    };
    use shared::m1_boot_source::M1BootSourcePolicy;

    manifest
        .validate()
        .map_err(|_| RawImageBuildError::InvalidManifest)?;
    let topology = manifest
        .m1_boot_topology()
        .ok_or(RawImageBuildError::InvalidManifest)?;
    let package = topology
        .raw_store()
        .bindings()
        .into_iter()
        .find(|row| row.caller == M1RawStoreCaller::SystemPackage)
        .ok_or(RawImageBuildError::InvalidManifest)?;
    if package.domain != shared::system_boot::PACKAGE_RAW_STORE_DOMAIN {
        return Err(RawImageBuildError::PackageDomainMismatch);
    }
    validate_image_geometry(manifest, image_bytes)?;
    let policy = M1BootSourcePolicy::from_manifest(manifest, generation_sequence)
        .ok_or(RawImageBuildError::InvalidManifest)?;
    let view = shared::m1_boot_source::M1BootSourceView::parse(
        source,
        policy,
        &shared::m1_boot_source::m1_boot_source_digest(source),
    )
    .map_err(|_| RawImageBuildError::InvalidManifest)?;
    let bundle = view.system_bundle();
    let image = bundle
        .object_bytes(35)
        .map_err(|_| RawImageBuildError::InvalidManifest)?;
    let approved = topology
        .system()
        .roots()
        .root(8)
        .ok_or(RawImageBuildError::InvalidManifest)?;
    if shared::boot_bundle::boot_object_digest(
        shared::boot_bundle::BootObjectKind::RootImageBytes,
        image,
    ) != approved.root_image_bytes_digest
    {
        return Err(RawImageBuildError::InvalidManifest);
    }
    let plan = shared::boot_root::RootImagePlanView::parse(
        bundle
            .object_bytes(32)
            .map_err(|_| RawImageBuildError::InvalidManifest)?,
    )
    .map_err(|_| RawImageBuildError::InvalidManifest)?;
    let provision = plan
        .validate_image_bytes(35, image)
        .map_err(|_| RawImageBuildError::InvalidManifest)?
        .assembler_boot_provisioning()
        .map_err(|_| RawImageBuildError::InvalidManifest)?;
    if provision.binding() != manifest.bootstrap_catalog_binding() {
        return Err(RawImageBuildError::InvalidManifest);
    }
    let native_source = native_sources.first().copied();
    let selected = provision.source_selection();
    if selected != native_source.map(|source| source.selection()) {
        return Err(RawImageBuildError::InvalidManifest);
    }
    if provision.initial_selection_object_id().map(|id| id.bytes())
        != initial_blueprint.map(|seed| shared::raw_store::raw_store_object_id(seed.selection))
    {
        return Err(RawImageBuildError::InvalidManifest);
    }
    if let Some(source) = native_source {
        source
            .selection()
            .check_source(source.bytes())
            .map_err(|_| RawImageBuildError::InvalidManifest)?;
        let profile = shared::boot_policy::M1AssemblerRootBuildProfile::new(
            topology.raw_store_root_build_profile(),
            true,
            approved.root_role_id,
        )
        .and_then(|profile| profile.with_source(source.selection()))
        .ok_or(RawImageBuildError::InvalidManifest)?;
        if source.selection().workspace() != approved.system_workspace_id
            || source.selection().workspace_generation() != approved.workspace_generation
            || shared::system_boot::m1_assembler_ready_contract_digest(profile)
                != approved.ready_contract_digest
        {
            return Err(RawImageBuildError::InvalidManifest);
        }
    }
    if native_sources.len() > 2 { return Err(RawImageBuildError::InvalidManifest); }
    let normal_bundle = view.normal_bundle();
    let normal_image = normal_bundle.object_bytes(15).map_err(|_| RawImageBuildError::InvalidManifest)?;
    let normal_plan = shared::boot_root::RootImagePlanView::parse(
        normal_bundle.object_bytes(12).map_err(|_| RawImageBuildError::InvalidManifest)?)
        .map_err(|_| RawImageBuildError::InvalidManifest)?;
    let normal_provision = normal_plan.validate_image_bytes(15, normal_image)
        .map_err(|_| RawImageBuildError::InvalidManifest)?.assembler_boot_provisioning()
        .map_err(|_| RawImageBuildError::InvalidManifest)?;
    if normal_provision.source_selection() != native_sources.get(1).map(|source| source.selection()) {
        return Err(RawImageBuildError::InvalidManifest);
    }
    let signing_der = fs::read(boot_signing_key_path)?;
    let signing = SigningKey::from_pkcs8_der(&signing_der)
        .map_err(|_| RawImageBuildError::InvalidSigningKey)?;
    let trusted_key = manifest
        .trusted_keys()
        .iter()
        .find(|key| key.public_key() == signing.verifying_key().to_bytes())
        .copied()
        .ok_or(RawImageBuildError::SigningKeyNotTrusted)?;
    let roster = TrustedBootRoster::new(manifest.machine_policy_epoch(), manifest.trusted_keys())
        .map_err(|_| RawImageBuildError::InvalidManifest)?;
    let prepared =
        prepare_m1_signed_slot(source, policy, 1, 0, &signing, trusted_key.key_id(), roster)
            .map_err(RawImageBuildError::M1Source)?;
    // Explicit fresh M1 initialization: one untested candidate, no asserted LastGood or pending attempt.
    // The second control page and slot remain zero in the newly allocated file.
    let initial = M1BootControlState {
        record_generation: 1,
        machine_policy_epoch: manifest.machine_policy_epoch(),
        machine_policy_digest: manifest.policy_digest(),
        last_boot_attempt: 0,
        candidate_attempts_started: 0,
        last_good: None,
        candidate: Some(prepared.identity),
        in_flight: None,
    };
    let control = initial
        .encode(policy.protected_slot_bytes)
        .map_err(|_| RawImageBuildError::InvalidManifest)?;
    let normal_start = manifest
        .normal_block_namespace_start_lba()
        .checked_mul(u64::from(manifest.logical_block_bytes()))
        .ok_or(RawImageBuildError::AddressOverflow)?;
    let normal_bytes = image_bytes
        .checked_sub(normal_start)
        .ok_or(RawImageBuildError::ImageTooSmall)?;
    let mut normal_name = output_path.as_os_str().to_os_string();
    normal_name.push(".normal");
    let mut normal = crate::bootstrap_provision::prepare_image(
        crate::raw_store_image::RawStoreImageBuildSpec {
            output_path: Path::new(&normal_name),
            capacity_blocks: normal_bytes / u64::from(manifest.logical_block_bytes()),
            logical_block_bytes: manifest.logical_block_bytes(),
            store_id: manifest.bootstrap_catalog_binding().store_id(),
        },
        catalog,
        manifest.bootstrap_catalog_binding(),
        packages,
        manifest.provenance_policy(),
        native_sources,
        initial_blueprint,
        None,
    )
    .map_err(RawImageBuildError::BootstrapProvision)?;
    let mut output =
        AtomicNewFile::create(output_path, image_bytes).map_err(map_atomic_file_error)?;
    let block = manifest.logical_block_bytes();
    write_range(
        output.file_mut(),
        manifest.control_pages()[0],
        block,
        &control,
    )?;
    write_range(
        output.file_mut(),
        manifest.slots()[0],
        block,
        &prepared.header,
    )?;
    let source_start = range_byte_offset(manifest.slots()[0], block)?
        .checked_add(M1_BOOT_SLOT_SOURCE_OFFSET)
        .ok_or(RawImageBuildError::AddressOverflow)?;
    write_at(output.file_mut(), source_start, source)?;
    let normal_file = normal.file_mut();
    if normal_file.metadata()?.len() != normal_bytes {
        return Err(RawImageBuildError::ImageReadbackMismatch);
    }
    normal_file.seek(SeekFrom::Start(0))?;
    output.file_mut().seek(SeekFrom::Start(normal_start))?;
    if io::copy(normal_file, output.file_mut())? != normal_bytes {
        return Err(RawImageBuildError::ImageReadbackMismatch);
    }
    // Authenticate actual staged bytes before the existing durable publication boundary.
    let mut header = [0; M1_BOOT_SLOT_HEADER_BLOCK_BYTES];
    output.file_mut().seek(SeekFrom::Start(range_byte_offset(
        manifest.slots()[0],
        block,
    )?))?;
    output.file_mut().read_exact(&mut header)?;
    let authenticated =
        authenticate_m1_boot_slot_header(&header, policy.protected_slot_bytes, roster)
            .map_err(|e| RawImageBuildError::M1Source(M1SignedSlotPrepareError::Slot(e)))?;
    let mut stored_source = vec![0; source.len()];
    output.file_mut().seek(SeekFrom::Start(source_start))?;
    output.file_mut().read_exact(&mut stored_source)?;
    verify_m1_boot_slot_payload(authenticated, &stored_source, policy)
        .map_err(|e| RawImageBuildError::M1Source(M1SignedSlotPrepareError::Slot(e)))?;
    let mut pages = [[0; shared::m1_boot_control::M1_BOOT_CONTROL_RECORD_BYTES]; 2];
    for (range, page) in manifest.control_pages().into_iter().zip(&mut pages) {
        output
            .file_mut()
            .seek(SeekFrom::Start(range_byte_offset(range, block)?))?;
        output.file_mut().read_exact(page)?;
    }
    let selected = select_for_policy(
        &pages[0],
        &pages[1],
        policy.protected_slot_bytes,
        manifest.machine_policy_epoch(),
        manifest.policy_digest(),
        manifest.candidate_attempt_ceiling(),
    )
    .map_err(|_| RawImageBuildError::ImageReadbackMismatch)?;
    if selected.state() != initial
        || header != prepared.header
        || stored_source != source
        || pages[1].iter().any(|byte| *byte != 0)
        || output.file_mut().metadata()?.len() != image_bytes
    {
        return Err(RawImageBuildError::ImageReadbackMismatch);
    }
    output.publish().map_err(map_publish_error)
}

#[allow(clippy::too_many_arguments)]
fn write_validated_bundle(
    exact_assembly: Option<&BootBundleAssembly>,
    manifest: MachineGenerationManifest<'_, '_>,
    bundle: &[u8],
    generation_sequence: u64,
    expected_bundle_digest: [u8; 32],
    boot_signing_key_path: &Path,
    output_path: &Path,
    image_bytes: u64,
    bootstrap: Option<(&[u8], &[crate::bootstrap_provision::Package<'_>])>,
) -> Result<(), RawImageBuildError> {
    manifest
        .validate()
        .map_err(|_| RawImageBuildError::InvalidManifest)?;
    if manifest.boot_service_set_policy().is_none() || manifest.kernel_bootstrap_profile().is_none()
    {
        return Err(RawImageBuildError::InvalidManifest);
    }
    validate_image_geometry(manifest, image_bytes)?;
    if boot_bundle_digest(bundle) != expected_bundle_digest {
        return Err(RawImageBuildError::InvalidBundle);
    }
    let bundle_view =
        BootBundleView::parse(bundle).map_err(|_| RawImageBuildError::InvalidBundle)?;
    if bundle_view.header().generation_sequence != generation_sequence {
        return Err(RawImageBuildError::InvalidBundle);
    }
    let slot_bytes = manifest.slots()[0]
        .bytes(manifest.logical_block_bytes())
        .ok_or(RawImageBuildError::AddressOverflow)?;
    let bundle_bytes =
        u64::try_from(bundle.len()).map_err(|_| RawImageBuildError::BundleTooLarge)?;
    if bundle_bytes
        .checked_add(BOOT_SLOT_BUNDLE_OFFSET)
        .is_none_or(|end| end > slot_bytes)
    {
        return Err(RawImageBuildError::BundleTooLarge);
    }

    let mut normal = bootstrap
        .map(|(catalog, packages)| {
            let normal_start = manifest
                .normal_block_namespace_start_lba()
                .checked_mul(u64::from(manifest.logical_block_bytes()))
                .ok_or(RawImageBuildError::AddressOverflow)?;
            let normal_bytes = image_bytes
                .checked_sub(normal_start)
                .ok_or(RawImageBuildError::ImageTooSmall)?;
            // Reuse the original private atomic file. This staging file is never published; Drop
            // removes it on every path, including boot-key rejection and final publication failure.
            let mut normal_name = output_path.as_os_str().to_os_string();
            normal_name.push(".normal");
            crate::bootstrap_provision::prepare_image(
                crate::raw_store_image::RawStoreImageBuildSpec {
                    output_path: Path::new(&normal_name),
                    capacity_blocks: normal_bytes / u64::from(manifest.logical_block_bytes()),
                    logical_block_bytes: manifest.logical_block_bytes(),
                    store_id: manifest.bootstrap_catalog_binding().store_id(),
                },
                catalog,
                manifest.bootstrap_catalog_binding(),
                packages,
                manifest.provenance_policy(),
                &[],
                None,
                None,
            )
            .map_err(RawImageBuildError::BootstrapProvision)
        })
        .transpose()?;

    let signing_der = fs::read(boot_signing_key_path)?;
    let signing = SigningKey::from_pkcs8_der(&signing_der)
        .map_err(|_| RawImageBuildError::InvalidSigningKey)?;
    let public_key = signing.verifying_key().to_bytes();
    if exact_assembly.is_some_and(|assembly| {
        assembly.collides_with_provenance_signing_key(provenance_signing_key_id(public_key))
    }) {
        return Err(RawImageBuildError::SigningRoleCollision);
    }
    let trusted_key = manifest
        .trusted_keys()
        .iter()
        .find(|key| key.public_key() == public_key)
        .copied()
        .ok_or(RawImageBuildError::SigningKeyNotTrusted)?;

    let bundle_digest = expected_bundle_digest;
    let header = encode_signed_slot_header(
        slot_bytes,
        INITIAL_PHYSICAL_SLOT_GENERATION,
        bundle_view.header().generation_sequence,
        trusted_key.key_id(),
        bundle_digest,
        bundle,
        &signing,
    )?;
    let roster = TrustedBootRoster::new(manifest.machine_policy_epoch(), manifest.trusted_keys())
        .map_err(|_| RawImageBuildError::InvalidManifest)?;
    let authenticated = authenticate_boot_slot_header(&header, slot_bytes, roster)
        .map_err(|_| RawImageBuildError::InvalidSigningKey)?;
    verify_boot_slot_payload(authenticated, bundle)
        .map_err(|_| RawImageBuildError::InvalidBundle)?;

    let identity = BootSlotIdentity::new(
        0,
        INITIAL_PHYSICAL_SLOT_GENERATION,
        bundle_view.header().generation_sequence,
        bundle_bytes,
        bundle_digest,
    )
    .ok_or(RawImageBuildError::InvalidBundle)?;
    let control = BootControlState {
        record_generation: INITIAL_RECORD_GENERATION,
        machine_policy_epoch: manifest.machine_policy_epoch(),
        machine_policy_digest: manifest.policy_digest(),
        last_boot_attempt: 0,
        candidate_attempts_started: 0,
        last_good: Some(identity),
        candidate: None,
        in_flight: None,
    }
    .encode()
    .map_err(|_| RawImageBuildError::InvalidManifest)?;

    let mut output =
        AtomicNewFile::create(output_path, image_bytes).map_err(map_atomic_file_error)?;
    write_range(
        output.file_mut(),
        manifest.control_pages()[0],
        manifest.logical_block_bytes(),
        &control,
    )?;
    write_range(
        output.file_mut(),
        manifest.slots()[0],
        manifest.logical_block_bytes(),
        &header,
    )?;
    write_at(
        output.file_mut(),
        range_byte_offset(manifest.slots()[0], manifest.logical_block_bytes())?
            .checked_add(BOOT_SLOT_BUNDLE_OFFSET)
            .ok_or(RawImageBuildError::AddressOverflow)?,
        bundle,
    )?;
    if let Some(ref mut normal) = normal {
        let normal = normal.file_mut();
        let start = manifest
            .normal_block_namespace_start_lba()
            .checked_mul(u64::from(manifest.logical_block_bytes()))
            .ok_or(RawImageBuildError::AddressOverflow)?;
        let expected = image_bytes
            .checked_sub(start)
            .ok_or(RawImageBuildError::ImageTooSmall)?;
        if normal.metadata()?.len() != expected {
            return Err(RawImageBuildError::ImageTooSmall);
        }
        normal.seek(SeekFrom::Start(0))?;
        output.file_mut().seek(SeekFrom::Start(start))?;
        if io::copy(normal, output.file_mut())? != expected {
            return Err(RawImageBuildError::ImageTooSmall);
        }
    }
    output.publish().map_err(map_publish_error)
}

fn map_atomic_file_error(error: io::Error) -> RawImageBuildError {
    if error.kind() == io::ErrorKind::AlreadyExists {
        RawImageBuildError::OutputAlreadyExists
    } else {
        RawImageBuildError::Io(error)
    }
}

fn map_publish_error(error: AtomicPublishError) -> RawImageBuildError {
    match error {
        AtomicPublishError::Io(error) => map_atomic_file_error(error),
        AtomicPublishError::OutputAlreadyExists => RawImageBuildError::OutputAlreadyExists,
        AtomicPublishError::PublishIndeterminate {
            publish_error,
            rollback_error,
        } => RawImageBuildError::PublishIndeterminate {
            publish_error,
            rollback_error,
        },
    }
}

fn validate_image_geometry(
    manifest: MachineGenerationManifest<'_, '_>,
    image_bytes: u64,
) -> Result<(), RawImageBuildError> {
    if image_bytes == 0 || image_bytes % u64::from(manifest.logical_block_bytes()) != 0 {
        return Err(RawImageBuildError::ImageSizeMisaligned);
    }
    let required_blocks = manifest
        .control_pages()
        .into_iter()
        .chain(manifest.slots())
        .map(MachineBootRange::end_lba)
        .max()
        .ok_or(RawImageBuildError::InvalidManifest)?;
    let required_bytes = required_blocks
        .checked_mul(u64::from(manifest.logical_block_bytes()))
        .ok_or(RawImageBuildError::AddressOverflow)?;
    if image_bytes < required_bytes {
        Err(RawImageBuildError::ImageTooSmall)
    } else {
        Ok(())
    }
}

fn encode_signed_slot_header(
    slot_bytes: u64,
    physical_slot_generation: u64,
    generation_sequence: u64,
    signing_key_id: [u8; 32],
    bundle_digest: [u8; 32],
    bundle: &[u8],
    signing: &SigningKey,
) -> Result<[u8; BOOT_SLOT_HEADER_BLOCK_BYTES], RawImageBuildError> {
    let bundle_bytes =
        u64::try_from(bundle.len()).map_err(|_| RawImageBuildError::BundleTooLarge)?;
    let mut header = [0u8; BOOT_SLOT_HEADER_BLOCK_BYTES];
    header[0..8].copy_from_slice(&BOOT_SLOT_MAGIC);
    put_u16(&mut header, 8, BOOT_SLOT_VERSION);
    put_u16(&mut header, 10, BOOT_SLOT_HEADER_BYTES as u16);
    put_u16(&mut header, 12, BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519);
    put_u64(&mut header, 16, slot_bytes);
    put_u64(&mut header, 24, physical_slot_generation);
    put_u64(&mut header, 32, generation_sequence);
    put_u64(&mut header, 40, BOOT_SLOT_BUNDLE_OFFSET);
    put_u64(&mut header, 48, bundle_bytes);
    header[64..96].copy_from_slice(&signing_key_id);
    header[96..128].copy_from_slice(&bundle_digest);
    let signature = signing.sign(&header[..128]);
    header[128..192].copy_from_slice(&signature.to_bytes());
    Ok(header)
}

fn write_range(
    file: &mut File,
    range: MachineBootRange,
    logical_block_bytes: u32,
    bytes: &[u8],
) -> Result<(), RawImageBuildError> {
    let capacity = range
        .bytes(logical_block_bytes)
        .ok_or(RawImageBuildError::AddressOverflow)?;
    if bytes.len() as u64 > capacity {
        return Err(RawImageBuildError::AddressOverflow);
    }
    write_at(file, range_byte_offset(range, logical_block_bytes)?, bytes)
}

fn range_byte_offset(
    range: MachineBootRange,
    logical_block_bytes: u32,
) -> Result<u64, RawImageBuildError> {
    range
        .start_lba()
        .checked_mul(u64::from(logical_block_bytes))
        .ok_or(RawImageBuildError::AddressOverflow)
}

fn write_at(file: &mut File, offset: u64, bytes: &[u8]) -> Result<(), RawImageBuildError> {
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(bytes)?;
    Ok(())
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use ed25519_dalek::SigningKey;
    use shared::boot_bundle::BootObjectKind;
    use shared::boot_control::{BootControlPage, BOOT_CONTROL_RECORD_BYTES};
    use shared::boot_slot::{BootSlotHeaderView, TrustedBootKey};
    use shared::machine_generation::MachineGenerationManifest;

    static TEST_DIRECTORY_SEQUENCE: AtomicU64 = AtomicU64::new(1);

    #[test]
    fn signed_header_round_trips_the_shared_authenticator() {
        let signing = SigningKey::from_bytes(&[0x73; 32]);
        let key_id = [0x44; 32];
        let public = signing.verifying_key().to_bytes();
        let bundle_digest = [0x55; 32];
        let header = encode_signed_slot_header(
            16 * 1024 * 1024,
            1,
            9,
            key_id,
            bundle_digest,
            &[0x66; 128],
            &signing,
        )
        .unwrap();
        let keys = [TrustedBootKey::new(key_id, public).unwrap()];
        let roster = TrustedBootRoster::new(1, &keys).unwrap();
        let authenticated =
            authenticate_boot_slot_header(&header, 16 * 1024 * 1024, roster).unwrap();
        assert_eq!(authenticated.generation_sequence, 9);
        assert_eq!(authenticated.bundle_digest, bundle_digest);
    }

    #[test]
    fn image_geometry_is_exact_and_block_aligned() {
        let manifest = crate::qemu_virt_m1_c3::manifest();
        assert!(validate_image_geometry(manifest, 96 * 1024 * 1024).is_ok());
        assert!(matches!(
            validate_image_geometry(manifest, 32 * 1024 * 1024),
            Err(RawImageBuildError::ImageTooSmall)
        ));
        assert!(matches!(
            validate_image_geometry(manifest, 96 * 1024 * 1024 + 1),
            Err(RawImageBuildError::ImageSizeMisaligned)
        ));
    }

    #[test]
    fn fixture_raw_layout_round_trips_and_refuses_overwrite() {
        let directory = TestDirectory::new();
        let key_path = directory.path.join("signing-key.der");
        let output_path = directory.path.join("machine.raw");
        let bundle = canonical_bundle_fixture();

        let seed = [0x73; 32];
        let signing = SigningKey::from_bytes(&seed);
        fs::write(&key_path, pkcs8_der(seed)).unwrap();
        let trusted_keys =
            [TrustedBootKey::new([0x44; 32], signing.verifying_key().to_bytes()).unwrap()];
        let canonical = crate::qemu_virt_m1_c3::manifest();
        let provenance_policy = canonical.provenance_policy();
        let manifest = MachineGenerationManifest::new(
            canonical.machine_policy_epoch(),
            canonical.boot_resource(),
            canonical.block_resource_digest(),
            canonical.logical_block_bytes(),
            canonical.control_pages(),
            canonical.slots(),
            canonical
                .kernel_bootstrap_profile()
                .expect("the canonical machine manifest has a single-kernel placement"),
            canonical.kernel_device_aperture(),
            canonical.candidate_attempt_ceiling(),
            &trusted_keys,
            provenance_policy.epoch(),
            provenance_policy.keys(),
            canonical
                .boot_service_set_policy()
                .expect("the canonical machine manifest has a single-kernel C4 profile"),
            shared::bootstrap_catalog::CatalogBinding::new(
                [0x69; 32],
                [
                    0x50, 0x4d, 0x59, 0x19, 0xec, 0x1d, 0xf5, 0xb8, 0x00, 0xf7, 0x69, 0x0f, 0x82,
                    0xb9, 0xd8, 0x3c, 0xc5, 0x84, 0xd4, 0x70, 0xe4, 0xbc, 0x0b, 0xc2, 0x80, 0x0e,
                    0x79, 0xae, 0xaf, 0x1b, 0x25, 0x03,
                ],
                268,
                [
                    0xa3, 0xb9, 0xe5, 0xc5, 0x48, 0xb7, 0xa3, 0xb6, 0x17, 0x9f, 0x6b, 0x3e, 0x06,
                    0x9c, 0xaf, 0x48, 0xc2, 0x15, 0x59, 0x0d, 0x79, 0x4b, 0x05, 0x26, 0xd4, 0x4d,
                    0x40, 0x42, 0xb0, 0x28, 0x52, 0x79,
                ],
            )
            .expect("valid synthetic consumer catalog binding"),
        )
        .unwrap();
        manifest.validate().unwrap();
        let image_bytes = 96 * 1024 * 1024;
        let catalog = include_bytes!("../tests/fixtures/bootstrap/m1-consumer-catalog.bin");
        let packages = crate::c3_generation::tests::catalog_packages();
        let normal_start =
            manifest.normal_block_namespace_start_lba() * u64::from(manifest.logical_block_bytes());
        let normal_bytes = image_bytes - normal_start;
        let mut publication_rows = Vec::new();
        let mut expected_normal = crate::bootstrap_provision::prepare_image(
            crate::raw_store_image::RawStoreImageBuildSpec {
                output_path: &directory.path.join("expected-normal"),
                capacity_blocks: normal_bytes / 512,
                logical_block_bytes: 512,
                store_id: manifest.bootstrap_catalog_binding().store_id(),
            },
            catalog,
            manifest.bootstrap_catalog_binding(),
            &packages,
            manifest.provenance_policy(),
            &[],
            None,
            Some(&mut publication_rows),
        )
        .unwrap();
        let native = crate::boot_native_source::qemu_system_source_fixture().unwrap();
        let projection =
            package_native_core::native_deployment_bindings::WorkspaceSelectionProjection::parse(
                native.bytes(),
            )
            .unwrap();
        let mut selected = Vec::new();
        for index in 0..projection.forest().node_count() {
            let revision = projection.forest().node(index).unwrap().revision();
            let row = publication_rows
                .iter()
                .find(|row| row.revision == revision)
                .copied()
                .unwrap();
            if !selected
                .iter()
                .any(|row: &shared::package_catalog_service::NodePublication| {
                    row.revision == revision
                })
            {
                selected.push(row);
            }
        }
        selected.sort_by_key(|row| row.revision);
        let mut record_bytes = vec![0; shared::native_assembly::MAX_BYTES];
        let record_len = shared::native_assembly::encode(
            shared::native_assembly::RecordInput {
                store_id: manifest.bootstrap_catalog_binding().store_id(),
                workspace: native.selection().workspace(),
                source_object_id: native.selection().action().source_object_id,
                source_bytes: native.bytes().len() as u64,
                publications: &selected,
            },
            &mut record_bytes,
        )
        .unwrap();
        let record =
            shared::native_assembly::NativeAssemblyRecord::parse(&record_bytes[..record_len])
                .unwrap();
        record.check_source(native.bytes()).unwrap();
        record
            .check_action_source(native.selection().action())
            .unwrap();
        let mut source_seed_rows = Vec::new();
        let _source_seed = crate::bootstrap_provision::prepare_image(
            crate::raw_store_image::RawStoreImageBuildSpec {
                output_path: &directory.path.join("expected-with-source"),
                capacity_blocks: normal_bytes / 512,
                logical_block_bytes: 512,
                store_id: manifest.bootstrap_catalog_binding().store_id(),
            },
            catalog,
            manifest.bootstrap_catalog_binding(),
            &packages,
            manifest.provenance_policy(),
            &[&native],
            None,
            Some(&mut source_seed_rows),
        )
        .unwrap();
        assert_eq!(publication_rows, source_seed_rows);
        let assembly_bytes = &record_bytes[..record_len];
        let assembly_id = record.raw_object_id();
        let source_id = native.selection().action().source_object_id;
        let mut dependencies = [assembly_id, source_id];
        dependencies.sort();
        let mut configuration_bytes = vec![0; 512];
        let configuration_len = shared::blueprint_selection::encode_configuration(
            native.selection().workspace(),
            1,
            record
                .target_reference(native.selection().action())
                .unwrap(),
            &dependencies,
            b"initial-payload",
            &mut configuration_bytes,
        )
        .unwrap();
        configuration_bytes.truncate(configuration_len);
        let configuration_id = shared::raw_store::raw_store_object_id(&configuration_bytes);
        let mut selection_bytes = [0; shared::blueprint_selection::SELECTION_BYTES];
        shared::blueprint_selection::SelectionRecord {
            store_id: manifest.bootstrap_catalog_binding().store_id(),
            workspace_id: native.selection().workspace(),
            next_configuration_object_id: configuration_id,
            last_usable_object_id: None,
        }
        .encode_into(&mut selection_bytes)
        .unwrap();
        let seed = crate::bootstrap_provision::InitialBlueprintSeed {
            assembly: assembly_bytes,
            configuration: &configuration_bytes,
            selection: &selection_bytes,
        };
        let mut final_rows = Vec::new();
        let mut blueprint_seed = crate::bootstrap_provision::prepare_image(
            crate::raw_store_image::RawStoreImageBuildSpec {
                output_path: &directory.path.join("expected-with-blueprint"),
                capacity_blocks: normal_bytes / 512,
                logical_block_bytes: 512,
                store_id: manifest.bootstrap_catalog_binding().store_id(),
            },
            catalog,
            manifest.bootstrap_catalog_binding(),
            &packages,
            manifest.provenance_policy(),
            &[&native],
            Some(&seed),
            Some(&mut final_rows),
        )
        .unwrap();
        assert_eq!(publication_rows, final_rows);
        let geometry =
            shared::raw_store::RawStoreGeometry::from_blocks(normal_bytes / 512, 512).unwrap();
        let segment_count = ((geometry.maximum_committed_capacity_bytes()
            - shared::raw_store::RAW_STORE_ARENA_OFFSET)
            / shared::raw_store::RAW_STORE_SEGMENT_BYTES) as usize;
        let mut ledger = vec![shared::raw_store::RawStoreSegmentPageLedger::EMPTY; segment_count];
        let mounted =
            crate::raw_store_mount::mount(blueprint_seed.file_mut(), geometry, &mut ledger)
                .unwrap();
        let ref_tree = mounted.current_ref_tree_closure().unwrap();
        // The first runtime Assembly writer creates Source and Record retention in order.
        // An older preseeded Record Ref would fail history recovery after that commit.
        assert!(matches!(
            crate::raw_store_mount::lookup_ref(
                blueprint_seed.file_mut(),
                mounted.anchor().committed_capacity_bytes,
                ref_tree,
                native.selection().domain().raw(),
                shared::native_assembly::retention_ref_key(
                    shared::native_assembly::RETENTION_RECORD,
                    assembly_id,
                ),
            ),
            Err(crate::raw_store_mount::Error::Format(
                shared::raw_store::RawStoreFormatError::TreeLookupNotFound
            ))
        ));
        for (kind, id) in [
            (
                shared::native_assembly::RETENTION_CONFIGURATION,
                configuration_id,
            ),
            (
                shared::native_assembly::RETENTION_SELECTION,
                shared::raw_store::raw_store_object_id(&selection_bytes),
            ),
        ] {
            let retained = crate::raw_store_mount::lookup_ref(
                blueprint_seed.file_mut(),
                mounted.anchor().committed_capacity_bytes,
                ref_tree,
                native.selection().domain().raw(),
                shared::native_assembly::retention_ref_key(kind, id),
            )
            .unwrap();
            assert_eq!(retained.object_id(), id);
            assert_ne!(retained.ref_sequence(), 0);
        }
        let mut stale_assembly = assembly_bytes.to_vec();
        stale_assembly[shared::native_assembly::HEADER_BYTES + 64] ^= 1;
        let stale = crate::bootstrap_provision::InitialBlueprintSeed {
            assembly: &stale_assembly,
            ..seed
        };
        assert!(matches!(
            crate::bootstrap_provision::prepare_image(
                crate::raw_store_image::RawStoreImageBuildSpec {
                    output_path: &directory.path.join("stale-blueprint"),
                    capacity_blocks: normal_bytes / 512,
                    logical_block_bytes: 512,
                    store_id: manifest.bootstrap_catalog_binding().store_id(),
                },
                catalog,
                manifest.bootstrap_catalog_binding(),
                &packages,
                manifest.provenance_policy(),
                &[&native],
                Some(&stale),
                None,
            ),
            Err(crate::bootstrap_provision::Error::Input)
        ));
        let mut forged_rows = selected.clone();
        forged_rows[0].ref_sequence += 1;
        let mut forged_assembly = vec![0; shared::native_assembly::MAX_BYTES];
        let forged_len = shared::native_assembly::encode(
            shared::native_assembly::RecordInput {
                store_id: manifest.bootstrap_catalog_binding().store_id(),
                workspace: native.selection().workspace(),
                source_object_id: source_id,
                source_bytes: native.bytes().len() as u64,
                publications: &forged_rows,
            },
            &mut forged_assembly,
        )
        .unwrap();
        forged_assembly.truncate(forged_len);
        let forged_record =
            shared::native_assembly::NativeAssemblyRecord::parse(&forged_assembly).unwrap();
        let mut forged_dependencies = [forged_record.raw_object_id(), source_id];
        forged_dependencies.sort();
        let mut forged_configuration = vec![0; 512];
        let forged_configuration_len = shared::blueprint_selection::encode_configuration(
            native.selection().workspace(),
            1,
            forged_record
                .target_reference(native.selection().action())
                .unwrap(),
            &forged_dependencies,
            b"initial-payload",
            &mut forged_configuration,
        )
        .unwrap();
        forged_configuration.truncate(forged_configuration_len);
        let mut forged_selection = [0; shared::blueprint_selection::SELECTION_BYTES];
        shared::blueprint_selection::SelectionRecord {
            store_id: manifest.bootstrap_catalog_binding().store_id(),
            workspace_id: native.selection().workspace(),
            next_configuration_object_id: shared::raw_store::raw_store_object_id(
                &forged_configuration,
            ),
            last_usable_object_id: None,
        }
        .encode_into(&mut forged_selection)
        .unwrap();
        let forged = crate::bootstrap_provision::InitialBlueprintSeed {
            assembly: &forged_assembly,
            configuration: &forged_configuration,
            selection: &forged_selection,
        };
        assert!(matches!(
            crate::bootstrap_provision::prepare_image(
                crate::raw_store_image::RawStoreImageBuildSpec {
                    output_path: &directory.path.join("forged-publication"),
                    capacity_blocks: normal_bytes / 512,
                    logical_block_bytes: 512,
                    store_id: manifest.bootstrap_catalog_binding().store_id(),
                },
                catalog,
                manifest.bootstrap_catalog_binding(),
                &packages,
                manifest.provenance_policy(),
                &[&native],
                Some(&forged),
                None,
            ),
            Err(crate::bootstrap_provision::Error::Input)
        ));
        write_validated_bundle(
            None,
            manifest,
            &bundle,
            9,
            boot_bundle_digest(&bundle),
            &key_path,
            &output_path,
            image_bytes,
            Some((catalog, &packages)),
        )
        .unwrap();
        assert_eq!(fs::metadata(&output_path).unwrap().len(), image_bytes);

        let mut image = File::open(&output_path).unwrap();
        let control = read_at::<{ BOOT_CONTROL_RECORD_BYTES }>(
            &mut image,
            range_byte_offset(manifest.control_pages()[0], manifest.logical_block_bytes()).unwrap(),
        );
        let state = BootControlPage::parse(&control).unwrap().state();
        assert_eq!(state.machine_policy_digest, manifest.policy_digest());
        assert_eq!(state.last_good.unwrap().physical_slot(), 0);
        assert!(state.candidate.is_none());
        assert!(state.in_flight.is_none());

        let slot_offset =
            range_byte_offset(manifest.slots()[0], manifest.logical_block_bytes()).unwrap();
        let header = read_at::<BOOT_SLOT_HEADER_BLOCK_BYTES>(&mut image, slot_offset);
        let slot_bytes = manifest.slots()[0]
            .bytes(manifest.logical_block_bytes())
            .unwrap();
        let parsed = BootSlotHeaderView::parse(&header, slot_bytes)
            .unwrap()
            .header();
        assert_eq!(parsed.generation_sequence, 9);
        let stored_bundle = read_bytes_at(
            &mut image,
            slot_offset + BOOT_SLOT_BUNDLE_OFFSET,
            bundle.len(),
        );
        assert_eq!(stored_bundle, bundle);

        let inactive_control = read_at::<{ BOOT_CONTROL_RECORD_BYTES }>(
            &mut image,
            range_byte_offset(manifest.control_pages()[1], manifest.logical_block_bytes()).unwrap(),
        );
        let inactive_slot = read_at::<BOOT_SLOT_HEADER_BLOCK_BYTES>(
            &mut image,
            range_byte_offset(manifest.slots()[1], manifest.logical_block_bytes()).unwrap(),
        );
        assert!(inactive_control.iter().all(|byte| *byte == 0));
        assert!(inactive_slot.iter().all(|byte| *byte == 0));
        // Compare every byte in the suffix with an independently prepared original store.
        // Control/B ranges above must remain untouched by the nonzero catalog/record seed.
        image.seek(SeekFrom::Start(normal_start)).unwrap();
        expected_normal.file_mut().seek(SeekFrom::Start(0)).unwrap();
        let mut actual = [0u8; 65536];
        let mut expected = [0u8; 65536];
        let mut remaining = normal_bytes;
        while remaining != 0 {
            let count = remaining.min(actual.len() as u64) as usize;
            image.read_exact(&mut actual[..count]).unwrap();
            expected_normal
                .file_mut()
                .read_exact(&mut expected[..count])
                .unwrap();
            assert_eq!(&actual[..count], &expected[..count]);
            remaining -= count as u64;
        }

        assert!(matches!(
            write_validated_bundle(
                None,
                manifest,
                &bundle,
                9,
                boot_bundle_digest(&bundle),
                &key_path,
                &output_path,
                image_bytes,
                None,
            ),
            Err(RawImageBuildError::OutputAlreadyExists)
        ));
    }

    #[test]
    fn m1_manifest_is_rejected_before_legacy_raw_provisioning() {
        let directory = TestDirectory::new();
        let output = directory.path.join("m1.raw");
        let missing_key = directory.path.join("absent-key.der");
        let manifest = crate::m1_boot_source::tests::approved_machine_fixture();
        // Invalid geometry, bundles and catalog would fail later preflights; none can select
        // the old writer for an M1 manifest, read a signing key or create a staging/output file.
        assert!(matches!(
            write_validated_bundle(
                None,
                manifest,
                &[],
                7,
                [0; 32],
                &missing_key,
                &output,
                1,
                Some((&[], &[])),
            ),
            Err(RawImageBuildError::InvalidManifest)
        ));
        assert!(!output.exists());
        assert!(!temporary_path(&output).exists());
        assert_eq!(fs::read_dir(&directory.path).unwrap().count(), 0);
    }

    #[test]
    fn m1_writer_preflights_kind_geometry_and_semantic_package_domain_before_io() {
        use shared::boot_policy::{M1BootTopologyPolicyProfile, M1RawStorePolicyProfile};
        let directory = TestDirectory::new();
        let output = directory.path.join("m1.raw");
        let missing_key = directory.path.join("absent-key.der");
        let call = |manifest, bytes| {
            write_m1_raw_image(
                manifest,
                &[],
                7,
                &missing_key,
                &output,
                bytes,
                &[],
                &[],
                &[],
                None,
            )
        };
        assert!(matches!(
            call(crate::qemu_virt_m1_c3::manifest(), 1),
            Err(RawImageBuildError::InvalidManifest)
        ));
        let manifest = crate::m1_boot_source::tests::approved_machine_fixture();
        assert!(matches!(
            call(manifest, 1),
            Err(RawImageBuildError::ImageSizeMisaligned)
        ));
        assert!(matches!(
            call(manifest, 4096),
            Err(RawImageBuildError::ImageTooSmall)
        ));
        let topology = manifest.m1_boot_topology().unwrap();
        let mut rows = topology.raw_store().bindings();
        // Keep all nine semantic callers and unique domains valid, but give Package the
        // Identity domain. This must fail at the explicit provisioner binding before I/O.
        let package_domain = rows[0].domain;
        rows[0].domain = rows[1].domain;
        rows[1].domain = package_domain;
        let changed = M1BootTopologyPolicyProfile::new(
            topology.system(),
            topology.normal(),
            M1RawStorePolicyProfile::new(&rows).unwrap(),
        )
        .unwrap();
        let wrong = MachineGenerationManifest::new_m1(
            manifest.machine_policy_epoch(),
            manifest.boot_resource(),
            manifest.block_resource_digest(),
            manifest.logical_block_bytes(),
            manifest.control_pages(),
            manifest.slots(),
            manifest.m1_kernel_bootstrap_profiles().unwrap(),
            manifest.kernel_device_aperture(),
            manifest.candidate_attempt_ceiling(),
            manifest.trusted_keys(),
            manifest.provenance_policy().epoch(),
            manifest.provenance_policy().keys(),
            changed,
            manifest.bootstrap_catalog_binding(),
        )
        .unwrap();
        wrong.validate().unwrap();
        assert!(matches!(
            call(wrong, crate::qemu_virt_m1_c3::RAW_IMAGE_BYTES),
            Err(RawImageBuildError::PackageDomainMismatch)
        ));
        assert_eq!(fs::read_dir(&directory.path).unwrap().count(), 0);
    }
    #[test]
    fn fixture_preflight_and_key_failures_create_no_raw_file() {
        let directory = TestDirectory::new();
        let missing_key = directory.path.join("missing-key.der");
        let untrusted_key = directory.path.join("untrusted-key.der");
        let output_path = directory.path.join("machine.raw");
        let bundle = canonical_bundle_fixture();
        let digest = boot_bundle_digest(&bundle);
        let manifest = crate::qemu_virt_m1_c3::manifest();

        assert!(matches!(
            write_validated_bundle(
                None,
                manifest,
                &bundle,
                9,
                digest,
                &missing_key,
                &output_path,
                96 * 1024 * 1024 + 1,
                None,
            ),
            Err(RawImageBuildError::ImageSizeMisaligned)
        ));
        assert!(!output_path.exists());

        assert!(matches!(
            write_validated_bundle(
                None,
                manifest,
                &bundle,
                9,
                [0; 32],
                &missing_key,
                &output_path,
                96 * 1024 * 1024,
                None,
            ),
            Err(RawImageBuildError::InvalidBundle)
        ));
        assert!(!output_path.exists());

        fs::write(&untrusted_key, pkcs8_der([0x73; 32])).unwrap();
        assert!(matches!(
            write_validated_bundle(
                None,
                manifest,
                &bundle,
                9,
                digest,
                &untrusted_key,
                &output_path,
                96 * 1024 * 1024,
                None,
            ),
            Err(RawImageBuildError::SigningKeyNotTrusted)
        ));
        assert!(!output_path.exists());
        assert!(!temporary_path(&output_path).exists());
    }

    #[test]
    fn publish_indeterminate_is_not_reported_as_existing_output() {
        let error = map_publish_error(AtomicPublishError::PublishIndeterminate {
            publish_error: io::Error::from(io::ErrorKind::Other),
            rollback_error: io::Error::from(io::ErrorKind::PermissionDenied),
        });
        assert!(matches!(
            error,
            RawImageBuildError::PublishIndeterminate { .. }
        ));
    }

    fn canonical_bundle_fixture() -> Vec<u8> {
        use crate::boot_bundle::{
            encode_boot_bundle, BootBundleObject, BootBundleRoot, BootBundleSpec,
        };

        encode_boot_bundle(&BootBundleSpec {
            generation_sequence: 9,
            roots: vec![BootBundleRoot {
                root_role_id: 10,
                pm_genesis: true,
                kernel_abi_revision: 1,
                root_image_plan_object: 0,
                execution_context_object: 1,
                initial_handle_plan_object: 2,
                dependencies: vec![],
            }],
            objects: [
                (BootObjectKind::RootImagePlan, b"root image plan".as_slice()),
                (
                    BootObjectKind::ExecutionContext,
                    b"execution context".as_slice(),
                ),
                (
                    BootObjectKind::InitialHandlePlan,
                    b"initial handle plan".as_slice(),
                ),
                (
                    BootObjectKind::RootImageBytes,
                    b"root image bytes".as_slice(),
                ),
                (
                    BootObjectKind::KernelBootstrapPlan,
                    b"kernel bootstrap plan".as_slice(),
                ),
                (
                    BootObjectKind::KernelImageBytes,
                    b"kernel image bytes".as_slice(),
                ),
            ]
            .into_iter()
            .map(|(kind, bytes)| BootBundleObject {
                kind,
                bytes: bytes.to_vec(),
            })
            .collect(),
        })
        .unwrap()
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

    fn read_at<const N: usize>(file: &mut File, offset: u64) -> [u8; N] {
        let mut bytes = [0u8; N];
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.read_exact(&mut bytes).unwrap();
        bytes
    }

    fn read_bytes_at(file: &mut File, offset: u64, length: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; length];
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.read_exact(&mut bytes).unwrap();
        bytes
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
                "scriptos-raw-image-test-{}-{sequence}",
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
