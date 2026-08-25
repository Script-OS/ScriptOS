//! Host-only protected raw-image construction.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use ed25519_dalek::pkcs8::DecodePrivateKey;
use ed25519_dalek::{Signer, SigningKey};
use shared::boot_bundle::{boot_bundle_digest, BootBundleView};
use shared::boot_control::{BootControlState, BootSlotIdentity};
use shared::boot_slot::{
    authenticate_boot_slot_header, verify_boot_slot_payload, TrustedBootRoster,
    BOOT_SLOT_BUNDLE_OFFSET, BOOT_SLOT_HEADER_BLOCK_BYTES, BOOT_SLOT_HEADER_BYTES, BOOT_SLOT_MAGIC,
    BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519, BOOT_SLOT_VERSION,
};
use shared::machine_generation::{MachineBootRange, MachineGenerationManifest};

const INITIAL_RECORD_GENERATION: u64 = 1;
const INITIAL_PHYSICAL_SLOT_GENERATION: u64 = 1;

#[derive(Debug)]
pub enum RawImageBuildError {
    Io(io::Error),
    InvalidManifest,
    InvalidBundle,
    BundleTooLarge,
    InvalidSigningKey,
    SigningKeyNotTrusted,
    ImageTooSmall,
    ImageSizeMisaligned,
    OutputAlreadyExists,
    AddressOverflow,
}

impl fmt::Display for RawImageBuildError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "I/O failed: {error}"),
            Self::InvalidManifest => formatter.write_str("machine manifest validation failed"),
            Self::InvalidBundle => formatter.write_str("boot bundle is not canonical"),
            Self::BundleTooLarge => formatter.write_str("boot bundle exceeds the protected slot"),
            Self::InvalidSigningKey => {
                formatter.write_str("external Ed25519 PKCS#8 DER is invalid")
            }
            Self::SigningKeyNotTrusted => {
                formatter.write_str("external signing key is absent from the manifest roster")
            }
            Self::ImageTooSmall => {
                formatter.write_str("raw image does not contain every protected range")
            }
            Self::ImageSizeMisaligned => {
                formatter.write_str("raw image size is not logical-block aligned")
            }
            Self::OutputAlreadyExists => {
                formatter.write_str("output already exists; builder never overwrites artifacts")
            }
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

pub struct RawImageBuildSpec<'a> {
    pub manifest: MachineGenerationManifest<'a>,
    pub bundle_path: &'a Path,
    pub signing_key_path: &'a Path,
    pub output_path: &'a Path,
    pub image_bytes: u64,
}

/// Build a new image atomically without ever overwriting an existing output path.
pub fn build_raw_image(spec: RawImageBuildSpec<'_>) -> Result<(), RawImageBuildError> {
    spec.manifest
        .validate()
        .map_err(|_| RawImageBuildError::InvalidManifest)?;
    validate_image_geometry(spec.manifest, spec.image_bytes)?;

    let bundle = fs::read(spec.bundle_path)?;
    let bundle_view =
        BootBundleView::parse(&bundle).map_err(|_| RawImageBuildError::InvalidBundle)?;
    let slot_bytes = spec.manifest.slots()[0]
        .bytes(spec.manifest.logical_block_bytes())
        .ok_or(RawImageBuildError::AddressOverflow)?;
    let bundle_bytes =
        u64::try_from(bundle.len()).map_err(|_| RawImageBuildError::BundleTooLarge)?;
    if bundle_bytes
        .checked_add(BOOT_SLOT_BUNDLE_OFFSET)
        .is_none_or(|end| end > slot_bytes)
    {
        return Err(RawImageBuildError::BundleTooLarge);
    }

    let signing_der = fs::read(spec.signing_key_path)?;
    let signing = SigningKey::from_pkcs8_der(&signing_der)
        .map_err(|_| RawImageBuildError::InvalidSigningKey)?;
    let public_key = signing.verifying_key().to_bytes();
    let trusted_key = spec
        .manifest
        .trusted_keys()
        .iter()
        .find(|key| key.public_key() == public_key)
        .copied()
        .ok_or(RawImageBuildError::SigningKeyNotTrusted)?;

    let bundle_digest = boot_bundle_digest(&bundle);
    let header = encode_signed_slot_header(
        slot_bytes,
        INITIAL_PHYSICAL_SLOT_GENERATION,
        bundle_view.header().generation_sequence,
        trusted_key.key_id(),
        bundle_digest,
        &bundle,
        &signing,
    )?;
    let roster = TrustedBootRoster::new(
        spec.manifest.machine_policy_epoch(),
        spec.manifest.trusted_keys(),
    )
    .map_err(|_| RawImageBuildError::InvalidManifest)?;
    let authenticated = authenticate_boot_slot_header(&header, slot_bytes, roster)
        .map_err(|_| RawImageBuildError::InvalidSigningKey)?;
    verify_boot_slot_payload(authenticated, &bundle)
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
        machine_policy_epoch: spec.manifest.machine_policy_epoch(),
        machine_policy_digest: spec.manifest.policy_digest(),
        last_boot_attempt: 0,
        candidate_attempts_started: 0,
        last_good: Some(identity),
        candidate: None,
        in_flight: None,
    }
    .encode()
    .map_err(|_| RawImageBuildError::InvalidManifest)?;

    let mut output = AtomicNewFile::create(spec.output_path, spec.image_bytes)?;
    write_range(
        output.file_mut(),
        spec.manifest.control_pages()[0],
        spec.manifest.logical_block_bytes(),
        &control,
    )?;
    write_range(
        output.file_mut(),
        spec.manifest.slots()[0],
        spec.manifest.logical_block_bytes(),
        &header,
    )?;
    write_at(
        output.file_mut(),
        range_byte_offset(
            spec.manifest.slots()[0],
            spec.manifest.logical_block_bytes(),
        )?
        .checked_add(BOOT_SLOT_BUNDLE_OFFSET)
        .ok_or(RawImageBuildError::AddressOverflow)?,
        &bundle,
    )?;
    output.publish()
}

fn validate_image_geometry(
    manifest: MachineGenerationManifest<'_>,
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

struct AtomicNewFile {
    file: File,
    temporary_path: PathBuf,
    output_path: PathBuf,
    published: bool,
}

impl AtomicNewFile {
    fn create(output_path: &Path, bytes: u64) -> Result<Self, RawImageBuildError> {
        if output_path.exists() {
            return Err(RawImageBuildError::OutputAlreadyExists);
        }
        let mut temporary = output_path.as_os_str().to_os_string();
        temporary.push(format!(".{}.tmp", std::process::id()));
        let temporary_path = PathBuf::from(temporary);
        let file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary_path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(RawImageBuildError::OutputAlreadyExists);
            }
            Err(error) => return Err(error.into()),
        };
        let output = Self {
            file,
            temporary_path,
            output_path: output_path.to_path_buf(),
            published: false,
        };
        output.file.set_len(bytes)?;
        Ok(output)
    }

    fn file_mut(&mut self) -> &mut File {
        &mut self.file
    }

    fn publish(mut self) -> Result<(), RawImageBuildError> {
        self.file.sync_all()?;
        match fs::hard_link(&self.temporary_path, &self.output_path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(RawImageBuildError::OutputAlreadyExists);
            }
            Err(error) => return Err(error.into()),
        }
        if let Some(parent) = self
            .output_path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            if let Err(error) = File::open(parent).and_then(|directory| directory.sync_all()) {
                let _ = fs::remove_file(&self.output_path);
                let _ = File::open(parent).and_then(|directory| directory.sync_all());
                return Err(error.into());
            }
        }
        self.published = true;
        let _ = fs::remove_file(&self.temporary_path);
        Ok(())
    }
}

impl Drop for AtomicNewFile {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_file(&self.temporary_path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::sync::atomic::{AtomicU64, Ordering};

    use ed25519_dalek::SigningKey;
    use shared::boot_bundle::{
        boot_object_digest, BootObjectKind, BOOT_BUNDLE_HEADER_BYTES, BOOT_BUNDLE_MAGIC,
        BOOT_BUNDLE_VERSION, BOOT_OBJECT_ALIGNMENT, BOOT_OBJECT_RECORD_BYTES,
        BOOT_PAYLOAD_ALIGNMENT, BOOT_ROOT_RECORD_BYTES, ROOT_FLAG_PM_GENESIS,
    };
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
        assert!(validate_image_geometry(manifest, 64 * 1024 * 1024).is_ok());
        assert!(matches!(
            validate_image_geometry(manifest, 32 * 1024 * 1024),
            Err(RawImageBuildError::ImageTooSmall)
        ));
        assert!(matches!(
            validate_image_geometry(manifest, 64 * 1024 * 1024 + 1),
            Err(RawImageBuildError::ImageSizeMisaligned)
        ));
    }

    #[test]
    fn complete_image_round_trips_and_refuses_overwrite() {
        let directory = TestDirectory::new();
        let bundle_path = directory.path.join("generation.bundle");
        let key_path = directory.path.join("signing-key.der");
        let output_path = directory.path.join("machine.raw");
        let bundle = canonical_bundle_fixture();
        fs::write(&bundle_path, &bundle).unwrap();

        let seed = [0x73; 32];
        let signing = SigningKey::from_bytes(&seed);
        fs::write(&key_path, pkcs8_der(seed)).unwrap();
        let trusted_keys =
            [TrustedBootKey::new([0x44; 32], signing.verifying_key().to_bytes()).unwrap()];
        let canonical = crate::qemu_virt_m1_c3::manifest();
        let manifest = MachineGenerationManifest::new(
            canonical.machine_policy_epoch(),
            canonical.boot_resource(),
            canonical.block_resource_digest(),
            canonical.logical_block_bytes(),
            canonical.control_pages(),
            canonical.slots(),
            canonical.candidate_attempt_ceiling(),
            &trusted_keys,
        )
        .unwrap();
        manifest.validate().unwrap();
        let image_bytes = 64 * 1024 * 1024;
        let spec = RawImageBuildSpec {
            manifest,
            bundle_path: &bundle_path,
            signing_key_path: &key_path,
            output_path: &output_path,
            image_bytes,
        };
        build_raw_image(spec).unwrap();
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

        assert!(matches!(
            build_raw_image(RawImageBuildSpec {
                manifest,
                bundle_path: &bundle_path,
                signing_key_path: &key_path,
                output_path: &output_path,
                image_bytes,
            }),
            Err(RawImageBuildError::OutputAlreadyExists)
        ));
    }

    fn canonical_bundle_fixture() -> Vec<u8> {
        const OBJECT_COUNT: usize = 6;
        let roots_offset = BOOT_BUNDLE_HEADER_BYTES;
        let dependencies_offset = roots_offset + BOOT_ROOT_RECORD_BYTES;
        let objects_offset = dependencies_offset;
        let payload_offset = align_up(
            objects_offset + OBJECT_COUNT * BOOT_OBJECT_RECORD_BYTES,
            BOOT_PAYLOAD_ALIGNMENT,
        );
        let payloads: [&[u8]; OBJECT_COUNT] = [
            b"root image plan",
            b"execution context",
            b"initial handle plan",
            b"root image bytes",
            b"kernel bootstrap plan",
            b"kernel image bytes",
        ];
        let kinds = [
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
            BootObjectKind::KernelBootstrapPlan,
            BootObjectKind::KernelImageBytes,
        ];
        let mut bytes = vec![0u8; payload_offset];
        let mut object_offset = payload_offset;
        for (index, payload) in payloads.iter().enumerate() {
            object_offset = align_up(object_offset, BOOT_OBJECT_ALIGNMENT);
            bytes.resize(object_offset, 0);
            let record = objects_offset + index * BOOT_OBJECT_RECORD_BYTES;
            put_u16(&mut bytes, record, kinds[index].raw());
            put_u64(&mut bytes, record + 8, object_offset as u64);
            put_u64(&mut bytes, record + 16, payload.len() as u64);
            bytes[record + 24..record + 56]
                .copy_from_slice(&boot_object_digest(kinds[index], payload));
            bytes.extend_from_slice(payload);
            object_offset += payload.len();
        }
        bytes.resize(align_up(bytes.len(), BOOT_OBJECT_ALIGNMENT), 0);
        let bundle_bytes = bytes.len();

        bytes[0..8].copy_from_slice(&BOOT_BUNDLE_MAGIC);
        put_u16(&mut bytes, 8, BOOT_BUNDLE_VERSION);
        put_u16(&mut bytes, 10, BOOT_BUNDLE_HEADER_BYTES as u16);
        put_u64(&mut bytes, 16, bundle_bytes as u64);
        put_u64(&mut bytes, 24, 9);
        put_u32(&mut bytes, 32, 1);
        put_u32(&mut bytes, 40, OBJECT_COUNT as u32);
        put_u64(&mut bytes, 48, roots_offset as u64);
        put_u64(&mut bytes, 56, dependencies_offset as u64);
        put_u64(&mut bytes, 64, objects_offset as u64);
        put_u64(&mut bytes, 72, payload_offset as u64);
        put_u64(&mut bytes, 80, (bundle_bytes - payload_offset) as u64);

        put_u64(&mut bytes, roots_offset, 10);
        put_u32(&mut bytes, roots_offset + 8, ROOT_FLAG_PM_GENESIS);
        put_u32(&mut bytes, roots_offset + 12, 1);
        put_u32(&mut bytes, roots_offset + 20, 1);
        put_u32(&mut bytes, roots_offset + 24, 2);
        BootBundleView::parse(&bytes).unwrap();
        bytes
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

    fn align_up(value: usize, alignment: usize) -> usize {
        value.div_ceil(alignment) * alignment
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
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
