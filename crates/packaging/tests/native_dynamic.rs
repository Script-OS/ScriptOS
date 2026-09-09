use object::read::elf::{FileHeader, ProgramHeader};
use object::{elf, LittleEndian};
use packaging::native_dynamic::{DynamicSymbols, Error};
use shared::native_notes::{encode_imports, ImportsNote};
use shared::package_requirements::{
    self, PackageContentRequirement, PackageContentRequirements, PackageVersion, RecordKind,
    VersionRange,
};

const CONSUMER: &[u8] = include_bytes!("fixtures/native-symbols/consumer-versioned");
const STRIPPED: &[u8] = include_bytes!("fixtures/native-symbols/consumer-versioned.no-sections");
const UNVERSIONED: &[u8] = include_bytes!("fixtures/native-symbols/consumer-unversioned");
const PROVIDER1: &[u8] = include_bytes!("fixtures/native-symbols/provider1.so");
const PROVIDER2: &[u8] = include_bytes!("fixtures/native-symbols/provider2.so");
const PROVIDER_STRIPPED: &[u8] = include_bytes!("fixtures/native-symbols/provider1.so.no-sections");
const PROVIDER2_STRIPPED: &[u8] =
    include_bytes!("fixtures/native-symbols/provider2.so.no-sections");
const MULTI: &[u8] = include_bytes!("fixtures/native-closure/e.elf");
const MULTI_STRIPPED: &[u8] = include_bytes!("fixtures/native-closure/e-no-sections.elf");

fn p32(b: &mut [u8], at: usize, n: u32) {
    b[at..at + 4].copy_from_slice(&n.to_le_bytes());
}
fn p64(b: &mut [u8], at: usize, n: u64) {
    b[at..at + 8].copy_from_slice(&n.to_le_bytes());
}
fn r64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn headers(b: &[u8]) -> &[elf::ProgramHeader64<LittleEndian>] {
    elf::FileHeader64::<LittleEndian>::parse(b)
        .unwrap()
        .program_headers(LittleEndian, b)
        .unwrap()
}
fn dynamic(b: &[u8]) -> (usize, usize) {
    let h = headers(b)
        .iter()
        .find(|p| p.p_type(LittleEndian) == elf::PT_DYNAMIC)
        .unwrap();
    (
        h.p_offset(LittleEndian) as usize,
        h.p_filesz(LittleEndian) as usize,
    )
}
fn tag(b: &[u8], kind: u32) -> usize {
    let (offset, size) = dynamic(b);
    (offset..offset + size)
        .step_by(16)
        .find(|&i| r64(b, i) == kind as u64)
        .unwrap()
}
fn file_offset(b: &[u8], address: u64) -> usize {
    let p = headers(b)
        .iter()
        .find(|p| {
            p.p_type(LittleEndian) == elf::PT_LOAD
                && address >= p.p_vaddr(LittleEndian)
                && address < p.p_vaddr(LittleEndian) + p.p_filesz(LittleEndian)
        })
        .unwrap();
    (p.p_offset(LittleEndian) + address - p.p_vaddr(LittleEndian)) as usize
}
fn tagged_offset(b: &[u8], kind: u32) -> usize {
    file_offset(b, r64(b, tag(b, kind) + 8))
}

fn interleave_two_verneed_records(mut raw: Vec<u8>) -> Vec<u8> {
    let at = tagged_offset(&raw, elf::DT_VERNEED);
    // The real lld fixture is H0,H1,A0,A1. Relocate those same four records
    // to H0,A0,H1,A1 and update each relative header/aux offset.
    assert_eq!(
        u32::from_le_bytes(raw[at + 12..at + 16].try_into().unwrap()),
        16
    );
    let mut table = [0; 64];
    table[..16].copy_from_slice(&raw[at..at + 16]);
    table[16..32].copy_from_slice(&raw[at + 32..at + 48]);
    table[32..48].copy_from_slice(&raw[at + 16..at + 32]);
    table[48..].copy_from_slice(&raw[at + 48..at + 64]);
    p32(&mut table, 8, 16);
    p32(&mut table, 12, 32);
    p32(&mut table, 40, 16);
    p32(&mut table, 44, 0);
    p32(&mut table, 28, 0);
    p32(&mut table, 60, 0);
    raw[at..at + table.len()].copy_from_slice(&table);
    raw
}

#[test]
fn real_multi_imports_accept_both_grouped_and_interleaved_version_records() {
    for raw in [MULTI, MULTI_STRIPPED] {
        let original = DynamicSymbols::parse(raw).unwrap();
        assert_eq!(original.needed().len(), 2);
        assert_eq!(original.imports().len(), 2);
        assert!(original.imports().iter().all(|s| !s.version.is_empty()));
        let interleaved_raw = interleave_two_verneed_records(raw.to_vec());
        assert_ne!(interleaved_raw, raw);
        let interleaved = DynamicSymbols::parse(&interleaved_raw).unwrap();
        assert_eq!(interleaved.needed(), original.needed());
        assert_eq!(interleaved.imports(), original.imports());
    }
}

#[test]
fn version_record_headers_and_aux_ranges_fail_closed() {
    let raw = MULTI.to_vec();
    let at = tagged_offset(&raw, elf::DT_VERNEED);
    for (offset, value) in [
        (8, 17),          // unaligned vn_aux
        (8, 0xffff_fffc), // aligned but outside the PT_LOAD image
        (8, 16),          // points at the next header, not an aux record
        (24, 16),         // both headers share the first aux record
        (12, 0),          // count says two headers but the first ends early
        (28, 16),         // final header must terminate its chain
        (24, 20),         // second auxiliary record partially overlaps the first
        (44, 8),          // first auxiliary chain must terminate at its declared count
        (60, 16),         // last auxiliary chain must terminate at its declared count
    ] {
        let mut bad = raw.clone();
        p32(&mut bad, at + offset, value);
        assert!(
            DynamicSymbols::parse(&bad).is_err(),
            "version mutation at {offset}"
        );
    }
}

#[test]
fn actual_versioned_import_matches_two_explicit_providers_after_strip() {
    let original = DynamicSymbols::parse(CONSUMER).unwrap();
    assert_eq!(original.needed(), &[b"libanswer.so".as_slice()]);
    assert_eq!(original.imports().len(), 1);
    let symbol = original.imports()[0];
    assert_eq!(
        (
            symbol.name,
            symbol.version,
            symbol.kind,
            symbol.size,
            symbol.needed_ordinal
        ),
        (
            b"answer".as_slice(),
            b"SOS_TEST_1".as_slice(),
            elf::STT_FUNC,
            0,
            0
        )
    );
    for raw in [CONSUMER, STRIPPED] {
        let consumer = DynamicSymbols::parse(raw).unwrap();
        assert_eq!(consumer.imports(), original.imports());
        assert_eq!(
            consumer.requirement_digest(0),
            original.requirement_digest(0)
        );
        for raw in [PROVIDER1, PROVIDER2, PROVIDER_STRIPPED, PROVIDER2_STRIPPED] {
            let provider = DynamicSymbols::parse(raw).unwrap();
            assert_eq!(provider.exports().len(), 1);
            assert!(!provider.exports()[0].default_version);
            assert_eq!(consumer.check_provider_symbols(0, &provider), Ok(()));
        }
    }
    assert_ne!(PROVIDER1, PROVIDER2);
    assert_eq!(
        original.check_provider_symbols(0, &original),
        Err(Error::Provider)
    );
    assert_eq!(original.requirement_digest(1), Err(Error::Requirement));
    assert_eq!(
        DynamicSymbols::parse(UNVERSIONED).err(),
        Some(Error::UnversionedImport)
    );
    let mut unaligned = vec![0];
    unaligned.extend_from_slice(STRIPPED);
    assert_eq!(
        DynamicSymbols::parse(&unaligned[1..]).unwrap().imports(),
        original.imports()
    );
}

#[test]
fn independent_projection_and_note_digest_bind_real_symbols() {
    let consumer = DynamicSymbols::parse(CONSUMER).unwrap();
    let mut projection = 1u32.to_le_bytes().to_vec();
    projection.extend_from_slice(&6u16.to_le_bytes());
    projection.extend_from_slice(b"answer");
    projection.extend_from_slice(&10u16.to_le_bytes());
    projection.extend_from_slice(b"SOS_TEST_1");
    projection.extend_from_slice(&[2, 0, 0, 0, 0, 0, 0, 0]);
    projection.extend_from_slice(&0u64.to_le_bytes());
    let mut preimage = b"ScriptOS Native Symbol Requirements v1\0".to_vec();
    preimage.extend_from_slice(&(projection.len() as u64).to_le_bytes());
    preimage.extend_from_slice(&projection);
    let digest = *blake3::hash(&preimage).as_bytes();
    assert_eq!(consumer.requirement_digest(0), Ok(digest));
    let mut requirement = PackageContentRequirement {
        slot: 9,
        kind: RecordKind::RuntimeCode,
        optional: false,
        provider_package_id: [1; 32],
        version: VersionRange::new(PackageVersion::new(1, 0, 0), None),
        abi_contract: [2; 32],
        symbol_version_set_digest: digest,
        optional_revision_pin: [0; 32],
    };
    let mut table = [0; 184];
    let mut note_bytes = [0; 212];
    for good in [true, false] {
        if !good {
            requirement.symbol_version_set_digest[0] ^= 1;
        }
        package_requirements::encode(&[requirement], &mut table).unwrap();
        let content = PackageContentRequirements::parse(&table).unwrap();
        encode_imports(&content, &[0], &mut note_bytes).unwrap();
        let note = ImportsNote::parse(&note_bytes).unwrap();
        assert_eq!(
            consumer.check_imports_note(&note),
            if good {
                Ok(())
            } else {
                Err(Error::Requirement)
            }
        );
    }
    let carrier = packaging::native_elf::NativeElfDeclarations::parse(include_bytes!(
        "fixtures/native-notes/carrier.elf"
    ))
    .unwrap();
    assert!(carrier
        .check_dynamic_symbols()
        .unwrap()
        .imports()
        .is_empty());
}

#[test]
fn malformed_dynamic_addresses_counts_and_aliases_are_rejected() {
    for kind in [
        elf::DT_HASH,
        elf::DT_STRTAB,
        elf::DT_SYMTAB,
        elf::DT_VERSYM,
        elf::DT_VERNEED,
    ] {
        let mut bad = CONSUMER.to_vec();
        let i = tag(&bad, kind);
        p64(&mut bad, i + 8, u64::MAX - 3);
        assert!(DynamicSymbols::parse(&bad).is_err(), "tag {kind}");
    }
    for kind in [elf::DT_STRSZ, elf::DT_SYMENT, elf::DT_VERNEEDNUM] {
        let mut bad = CONSUMER.to_vec();
        let i = tag(&bad, kind);
        p64(&mut bad, i + 8, u64::MAX);
        assert!(DynamicSymbols::parse(&bad).is_err());
    }
    let mut bad = CONSUMER.to_vec();
    let i = tag(&bad, elf::DT_FLAGS);
    p64(&mut bad, i, elf::DT_NEEDED as u64);
    let needed = r64(CONSUMER, tag(CONSUMER, elf::DT_NEEDED) + 8);
    p64(&mut bad, i + 8, needed);
    assert_eq!(DynamicSymbols::parse(&bad).err(), Some(Error::Ambiguous));
    let mut bad = CONSUMER.to_vec();
    let i = tag(&bad, elf::DT_NULL);
    p64(&mut bad, i + 8, 1);
    assert_eq!(DynamicSymbols::parse(&bad).err(), Some(Error::Dynamic));
    let hash = tagged_offset(CONSUMER, elf::DT_HASH);
    for count in [0, 4097, u32::MAX] {
        let mut bad = CONSUMER.to_vec();
        p32(&mut bad, hash + 4, count);
        assert_eq!(DynamicSymbols::parse(&bad).err(), Some(Error::Capacity));
    }
    let mut bad = CONSUMER.to_vec();
    p32(&mut bad, hash + 8, u32::MAX);
    assert_eq!(DynamicSymbols::parse(&bad).err(), Some(Error::Hash));
    // Overlapping a second LOAD must not select the first matching translation.
    let mut bad = CONSUMER.to_vec();
    let ph = headers(CONSUMER)
        .iter()
        .position(|p| p.p_type(LittleEndian) == elf::PT_LOAD)
        .unwrap();
    let copy = bad[64 + ph * 56..64 + (ph + 1) * 56].to_vec();
    bad[64..120].copy_from_slice(&copy);
    assert!(DynamicSymbols::parse(&bad).is_err());
}

#[test]
fn version_chains_hashes_flags_and_undefined_kinds_fail_closed() {
    let need = tagged_offset(CONSUMER, elf::DT_VERNEED);
    for at in [
        need,
        need + 2,
        need + 4,
        need + 8,
        need + 12,
        need + 16,
        need + 20,
        need + 22,
        need + 24,
        need + 28,
    ] {
        let mut bad = CONSUMER.to_vec();
        bad[at] ^= 0x80;
        assert!(DynamicSymbols::parse(&bad).is_err(), "version offset {at}");
    }
    let sym = tagged_offset(CONSUMER, elf::DT_SYMTAB) + 24;
    for (at, value, error) in [
        (sym + 4, 0x22, Error::WeakImport),
        (sym + 4, 0x10, Error::Symbol),
        (sym + 5, 2, Error::Symbol),
        (sym + 8, 1, Error::Symbol),
        (sym + 16, 1, Error::Symbol),
    ] {
        let mut bad = CONSUMER.to_vec();
        bad[at] = value;
        assert_eq!(DynamicSymbols::parse(&bad).err(), Some(error));
    }
    let versym = tagged_offset(CONSUMER, elf::DT_VERSYM) + 2;
    for version in [0u16, 1, 3, 0x8002] {
        let mut bad = CONSUMER.to_vec();
        bad[versym..versym + 2].copy_from_slice(&version.to_le_bytes());
        assert!(DynamicSymbols::parse(&bad).is_err());
    }
    let def = tagged_offset(PROVIDER1, elf::DT_VERDEF);
    for at in [def, def + 2, def + 4, def + 6, def + 8, def + 12, def + 16] {
        let mut bad = PROVIDER1.to_vec();
        bad[at] ^= 0x80;
        assert!(DynamicSymbols::parse(&bad).is_err(), "definition {at}");
    }
}

#[test]
fn type_size_visibility_and_exact_version_are_separate_constraints() {
    let consumer = DynamicSymbols::parse(CONSUMER).unwrap();
    let provider_sym = tagged_offset(PROVIDER1, elf::DT_SYMTAB) + 24;
    let consumer_sym = tagged_offset(CONSUMER, elf::DT_SYMTAB) + 24;
    let mut hidden = PROVIDER1.to_vec();
    hidden[provider_sym + 5] = elf::STV_HIDDEN;
    assert_eq!(DynamicSymbols::parse(&hidden).err(), Some(Error::Symbol));
    let mut protected = PROVIDER1.to_vec();
    protected[provider_sym + 5] = elf::STV_PROTECTED;
    assert_eq!(
        consumer.check_provider_symbols(0, &DynamicSymbols::parse(&protected).unwrap()),
        Ok(())
    );
    let mut wrong_version = PROVIDER1.to_vec();
    let name = wrong_version
        .windows(10)
        .position(|s| s == b"SOS_TEST_1")
        .unwrap();
    wrong_version[name + 9] = b'2';
    let def = tagged_offset(PROVIDER1, elf::DT_VERDEF);
    let next = u32::from_le_bytes(PROVIDER1[def + 16..def + 20].try_into().unwrap()) as usize;
    let hash = u32::from_le_bytes(
        PROVIDER1[def + next + 8..def + next + 12]
            .try_into()
            .unwrap(),
    );
    p32(&mut wrong_version, def + next + 8, hash + 1);
    assert_eq!(
        consumer.check_provider_symbols(0, &DynamicSymbols::parse(&wrong_version).unwrap()),
        Err(Error::Provider)
    );
    for kind in [elf::STT_OBJECT, elf::STT_TLS] {
        let mut consumer_raw = CONSUMER.to_vec();
        consumer_raw[consumer_sym + 4] = 0x10 | kind;
        p64(&mut consumer_raw, consumer_sym + 16, 8);
        let data_consumer = DynamicSymbols::parse(&consumer_raw).unwrap();
        assert_ne!(
            data_consumer.requirement_digest(0),
            consumer.requirement_digest(0)
        );
        assert_eq!(
            data_consumer.check_provider_symbols(0, &DynamicSymbols::parse(PROVIDER1).unwrap()),
            Err(Error::Provider)
        );
        for size in [8, 16] {
            let mut provider_raw = PROVIDER1.to_vec();
            provider_raw[provider_sym + 4] = 0x10 | kind;
            p64(&mut provider_raw, provider_sym + 16, size);
            let provider = DynamicSymbols::parse(&provider_raw).unwrap();
            assert_eq!(
                data_consumer.check_provider_symbols(0, &provider),
                if size == 8 {
                    Ok(())
                } else {
                    Err(Error::Provider)
                }
            );
        }
        // These are synthetic symbol mutations. They do not demonstrate PT_TLS,
        // data placement or the corresponding relocation model working.
    }
}

#[test]
fn truncation_cannot_hide_required_file_backed_data() {
    for raw in [CONSUMER, PROVIDER1] {
        let end = headers(raw)
            .iter()
            .filter(|p| p.p_type(LittleEndian) == elf::PT_LOAD)
            .map(|p| p.p_offset(LittleEndian) + p.p_filesz(LittleEndian))
            .max()
            .unwrap() as usize;
        for len in 0..end {
            assert!(DynamicSymbols::parse(&raw[..len]).is_err(), "prefix {len}");
        }
    }
}
