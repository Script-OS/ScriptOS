//! ELF/header/note declaration corpus. These carriers are NOT admitted programs.
use object::read::elf::{FileHeader, ProgramHeader};
use object::{elf, LittleEndian};
use packaging::native_elf::{Error, NativeElfDeclarations};
use shared::native_notes::{self, ImportsNote};
use shared::package_manifest::{self, PackageManifest};

const ELF: &[u8] = include_bytes!("fixtures/native-notes/carrier.elf");
const STRIPPED: &[u8] = include_bytes!("fixtures/native-notes/carrier-no-sections.elf");
const MANIFEST: &[u8] = include_bytes!("../../shared/tests/fixtures/package-manifest-v2.bin");

fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn put64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}
fn note_layout(raw: &[u8]) -> (usize, usize, usize) {
    let header = elf::FileHeader64::<LittleEndian>::parse(raw).unwrap();
    for (index, ph) in header
        .program_headers(LittleEndian, raw)
        .unwrap()
        .iter()
        .enumerate()
    {
        if ph.p_type(LittleEndian) == elf::PT_NOTE {
            return (
                64 + index * 56,
                ph.p_offset(LittleEndian) as usize,
                ph.p_filesz(LittleEndian) as usize,
            );
        }
    }
    panic!("fixture must have notes");
}
fn reject(raw: &[u8], error: Error) {
    assert_eq!(NativeElfDeclarations::parse(raw).err(), Some(error));
}
fn manifest_for(raw: &[u8], content: u64, services: u64) -> Vec<u8> {
    let mut manifest = MANIFEST.to_vec();
    put64(&mut manifest, 128 + 8, raw.len() as u64);
    manifest[128 + 16..128 + 48].copy_from_slice(&package_manifest::object_hash(raw));
    put64(&mut manifest, 1648 + 184, content);
    put64(&mut manifest, 1648 + 192, services);
    manifest
}

#[test]
fn linked_rv64_notes_survive_removal_of_all_section_headers() {
    for raw in [ELF, STRIPPED] {
        let declarations = NativeElfDeclarations::parse(raw).unwrap();
        assert_eq!(declarations.abi().roles, 3);
        assert_eq!(declarations.abi().native_abi, [0x66; 16]);
        assert_eq!(declarations.abi().target_profile, [0x55; 32]);
        assert!(declarations.imports().is_empty());
        let manifest = manifest_for(raw, 0, 0);
        declarations
            .check_manifest(&PackageManifest::parse(&manifest).unwrap(), 0)
            .unwrap();
    }
    let mut unaligned = vec![0];
    unaligned.extend_from_slice(STRIPPED);
    assert!(NativeElfDeclarations::parse(&unaligned[1..]).is_ok());
    assert_eq!(&STRIPPED[40..48], &[0; 8]);
    assert_eq!(&STRIPPED[58..64], &[0; 6]);
    // Fixture profiles are opaque declarations. They do not name supported targets.
}

#[test]
fn header_and_program_header_fail_closed() {
    for (offset, value) in [
        (4, 1),
        (5, 2),
        (6, 2),
        (7, 3),
        (8, 1),
        (9, 1),
        (16, 2),
        (18, 62),
        (20, 2),
        (48, 5),
        (52, 63),
        (54, 55),
    ] {
        let mut bad = ELF.to_vec();
        bad[offset] = value;
        assert!(
            NativeElfDeclarations::parse(&bad).is_err(),
            "offset {offset}"
        );
    }
    for count in [0u16, 257, u16::MAX] {
        let mut bad = ELF.to_vec();
        bad[56..58].copy_from_slice(&count.to_le_bytes());
        reject(&bad, Error::UnsupportedHeader);
    }
    for offset in [0u64, 63, 65, u64::MAX - 7] {
        let mut bad = ELF.to_vec();
        put64(&mut bad, 32, offset);
        assert!(NativeElfDeclarations::parse(&bad).is_err());
    }
    for len in 0..64 + 9 * 56 {
        assert!(NativeElfDeclarations::parse(&ELF[..len]).is_err());
    }
    for kind in [elf::PT_INTERP, elf::PT_SHLIB, 0x6000_1234, 0x7000_1234] {
        let mut bad = ELF.to_vec();
        put32(&mut bad, 64, kind);
        reject(&bad, Error::UnsupportedProgramHeader);
    }
}

#[test]
fn note_segment_bounds_padding_owner_and_required_set_are_checked() {
    let (ph, offset, len) = note_layout(ELF);
    for truncated in 0..len {
        let mut bad = ELF.to_vec();
        put64(&mut bad, ph + 32, truncated as u64);
        put64(&mut bad, ph + 40, truncated as u64);
        assert!(
            NativeElfDeclarations::parse(&bad).is_err(),
            "note prefix {truncated}"
        );
    }
    for (at, value) in [
        (ph + 8, u64::MAX),
        (ph + 32, u64::MAX),
        (ph + 40, 1),
        (ph + 48, 8),
    ] {
        let mut bad = ELF.to_vec();
        put64(&mut bad, at, value);
        reject(&bad, Error::InvalidNoteSegment);
    }
    let mut bad = ELF.to_vec();
    put32(&mut bad, ph + 4, elf::PF_R | elf::PF_W);
    reject(&bad, Error::InvalidNoteSegment);
    for at in [offset, offset + 4] {
        let mut bad = ELF.to_vec();
        put32(&mut bad, at, u32::MAX);
        reject(&bad, Error::MalformedNote);
    }
    for at in [offset + 21, offset + 22, offset + 23] {
        let mut bad = ELF.to_vec();
        bad[at] = 1;
        reject(&bad, Error::MalformedNote);
    }
    let mut bad = ELF.to_vec();
    bad[offset + 12] = b'X';
    reject(&bad, Error::UnsupportedNote);
    let mut bad = ELF.to_vec();
    put32(&mut bad, offset + 8, 3);
    reject(&bad, Error::UnsupportedNote);
    let mut bad = ELF.to_vec();
    put32(&mut bad, offset + 280 + 8, native_notes::NT_SOS_ABI);
    reject(&bad, Error::DuplicateNote);
    let mut bad = ELF.to_vec();
    let copied_ph = bad[ph..ph + 56].to_vec();
    bad[64..120].copy_from_slice(&copied_ph);
    reject(&bad, Error::DuplicateNote);
    let mut bad = ELF.to_vec();
    put32(&mut bad, ph, elf::PT_NULL);
    // SHT_NOTE remains valid, but is not a substitute for PT_NOTE.
    reject(&bad, Error::MissingNote);
    let mut bad = ELF.to_vec();
    bad[offset + 24 + 192] ^= 1;
    reject(&bad, Error::ImportsDigestMismatch);
    let mut bad = ELF.to_vec();
    bad[offset + 24 + 8] = 2;
    reject(&bad, Error::InvalidDeclaration);
}

#[test]
fn manifest_checks_exact_object_and_executable_declarations() {
    let declarations = NativeElfDeclarations::parse(ELF).unwrap();
    let canonical = manifest_for(ELF, 0, 0);
    for offset in [
        128 + 8,
        128 + 16,
        1648 + 8,
        1648 + 40,
        1648 + 48,
        1648 + 88,
        1648 + 120,
        1648 + 152,
        1648 + 184,
        1648 + 192,
    ] {
        let mut bad = canonical.clone();
        bad[offset] ^= 1;
        let manifest = PackageManifest::parse(&bad).unwrap();
        assert_eq!(
            declarations.check_manifest(&manifest, 0),
            Err(Error::ManifestMismatch),
            "offset {offset}"
        );
    }
    let manifest = PackageManifest::parse(&canonical).unwrap();
    assert_eq!(
        declarations.check_manifest(&manifest, 1),
        Err(Error::ManifestMismatch)
    );
    assert_eq!(
        declarations.check_manifest(&manifest, usize::MAX),
        Err(Error::ManifestMismatch)
    );
    // Stripping changes raw ObjectHash while preserving both declarations.
    assert_eq!(
        NativeElfDeclarations::parse(STRIPPED)
            .unwrap()
            .check_manifest(&manifest, 0),
        Err(Error::ManifestMismatch)
    );
}

#[test]
fn nonempty_requirements_are_exact_subsets_not_chosen_providers() {
    let manifest = PackageManifest::parse(MANIFEST).unwrap();
    let mut imports_bytes = [0; 1024];
    let len = native_notes::encode_imports(manifest.content(), &[0], &mut imports_bytes).unwrap();
    let imports = ImportsNote::parse(&imports_bytes[..len]).unwrap();
    let mut abi = NativeElfDeclarations::parse(ELF).unwrap().abi();
    abi.imports_digest = imports.digest();
    abi.service_requirements_digest =
        native_notes::service_requirements_digest(manifest.services());
    let mut abi_bytes = [0; 256];
    abi.encode(&mut abi_bytes).unwrap();
    let mut raw = ELF.to_vec();
    while raw.len() % 4 != 0 {
        raw.push(0);
    }
    let start = raw.len();
    for (kind, desc) in [(1u32, abi_bytes.as_slice()), (2, imports.as_bytes())] {
        raw.extend_from_slice(&9u32.to_le_bytes());
        raw.extend_from_slice(&(desc.len() as u32).to_le_bytes());
        raw.extend_from_slice(&kind.to_le_bytes());
        raw.extend_from_slice(b"ScriptOS\0\0\0\0");
        raw.extend_from_slice(desc);
    }
    let (ph, _, _) = note_layout(ELF);
    let size = raw.len() - start;
    put64(&mut raw, ph + 8, start as u64);
    put64(&mut raw, ph + 32, size as u64);
    put64(&mut raw, ph + 40, size as u64);
    let declarations = NativeElfDeclarations::parse(&raw).unwrap();
    let canonical = manifest_for(&raw, 1, 1);
    declarations
        .check_manifest(&PackageManifest::parse(&canonical).unwrap(), 0)
        .unwrap();
    // The next stage now rejects this exact synthetic carrier: matching note /
    // manifest declarations do not replace missing DT_NEEDED and dynamic facts.
    assert_eq!(
        declarations.check_dynamic_symbols().err(),
        Some(packaging::native_dynamic::Error::Requirement)
    );
    for offset in [
        2408 + 24 + 8,
        2408 + 24 + 40,
        2408 + 24 + 64,
        2408 + 24 + 96,
        2408 + 24 + 128,
        2592 + 24 + 24,
    ] {
        let mut bad = canonical.clone();
        bad[offset] ^= 1;
        let manifest = PackageManifest::parse(&bad).unwrap();
        assert_eq!(
            declarations.check_manifest(&manifest, 0),
            Err(Error::ManifestMismatch)
        );
    }
}
