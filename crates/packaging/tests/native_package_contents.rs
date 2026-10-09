use object::read::elf::{FileHeader, ProgramHeader};
use object::{elf, LittleEndian};
use packaging::native_elf::{check_package_contents, Error, NativeElfDeclarations};
use packaging::native_load::NativeLoadRecipe;
use shared::content_abi_contract::ContentAbiContract;
use shared::native_notes::ImportsNote;
use shared::package_manifest::{self as manifest, PackageManifest};

mod allocation_failure {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    // Only the checker closure on this test thread is armed. Other tests and the harness keep
    // using System; fixture construction and assertions run outside the injection window.
    thread_local! {
        static STATE: Cell<Option<(usize, usize, isize)>> = const { Cell::new(None) };
    }

    fn deny() -> bool {
        STATE
            .try_with(|state| {
                let Some((fail_at, count, live)) = state.get() else {
                    return false;
                };
                state.set(Some((fail_at, count + 1, live)));
                fail_at == count + 1
            })
            .unwrap_or(false)
    }

    fn live(delta: isize) {
        let _ = STATE.try_with(|state| {
            if let Some((fail_at, count, live)) = state.get() {
                state.set(Some((fail_at, count, live + delta)));
            }
        });
    }

    struct Allocator;
    unsafe impl GlobalAlloc for Allocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if deny() {
                return std::ptr::null_mut();
            }
            let pointer = unsafe { System.alloc(layout) };
            if !pointer.is_null() {
                live(1)
            }
            pointer
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            if deny() {
                return std::ptr::null_mut();
            }
            let pointer = unsafe { System.alloc_zeroed(layout) };
            if !pointer.is_null() {
                live(1)
            }
            pointer
        }
        unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            if deny() {
                return std::ptr::null_mut();
            }
            unsafe { System.realloc(pointer, layout, size) }
        }
        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            live(-1);
            unsafe { System.dealloc(pointer, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: Allocator = Allocator;

    pub fn run<T>(fail_at: usize, operation: impl FnOnce() -> T) -> (T, usize, isize) {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                STATE.with(|state| state.set(None));
            }
        }
        assert!(STATE
            .with(|state| state.replace(Some((fail_at, 0, 0))))
            .is_none());
        let reset = Reset;
        let result = operation();
        let (_, count, live) = STATE.with(Cell::get).unwrap();
        drop(reset);
        (result, count, live)
    }
}

const CONTRACT: &[u8] = include_bytes!("fixtures/native-content/answer.contract");
const ENTRY: &[u8] = include_bytes!("fixtures/native-content/consumer.entry-contract");
const CONSUMER: &[u8] = include_bytes!("fixtures/native-content/consumer.elf");
const CM: &[u8] = include_bytes!("fixtures/native-content/consumer.manifest");
const P1: &[u8] = include_bytes!("fixtures/native-content/provider1.elf");
const PM1: &[u8] = include_bytes!("fixtures/native-content/provider1.manifest");
const P2: &[u8] = include_bytes!("fixtures/native-content/provider2.elf");
const PM2: &[u8] = include_bytes!("fixtures/native-content/provider2.manifest");
const STRIPPED: [(&[u8], &[u8]); 3] = [
    (
        include_bytes!("fixtures/native-content/consumer-no-sections.elf"),
        include_bytes!("fixtures/native-content/consumer-no-sections.manifest"),
    ),
    (
        include_bytes!("fixtures/native-content/provider1-no-sections.elf"),
        include_bytes!("fixtures/native-content/provider1-no-sections.manifest"),
    ),
    (
        include_bytes!("fixtures/native-content/provider2-no-sections.elf"),
        include_bytes!("fixtures/native-content/provider2-no-sections.manifest"),
    ),
];
fn r64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn p64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}
fn r32(b: &[u8], o: usize) -> usize {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as usize
}
fn headers(b: &[u8]) -> &[elf::ProgramHeader64<LittleEndian>] {
    elf::FileHeader64::<LittleEndian>::parse(b)
        .unwrap()
        .program_headers(LittleEndian, b)
        .unwrap()
}
fn note(b: &[u8], kind: usize) -> (usize, usize) {
    for p in headers(b)
        .iter()
        .filter(|p| p.p_type(LittleEndian) == elf::PT_NOTE)
    {
        let mut at = p.p_offset(LittleEndian) as usize;
        let end = at + p.p_filesz(LittleEndian) as usize;
        while at < end {
            let start = (at + 12 + r32(b, at) + 3) & !3;
            let len = r32(b, at + 4);
            if r32(b, at + 8) == kind {
                return (start, len);
            }
            at = (start + len + 3) & !3;
        }
    }
    panic!("missing fixture note")
}
fn tag(b: &[u8], kind: u32) -> usize {
    let p = headers(b)
        .iter()
        .find(|p| p.p_type(LittleEndian) == elf::PT_DYNAMIC)
        .unwrap();
    let start = p.p_offset(LittleEndian) as usize;
    (start..start + p.p_filesz(LittleEndian) as usize)
        .step_by(16)
        .find(|&i| r64(b, i) == kind as u64)
        .unwrap()
}
fn table_start(bytes: &[u8], table: usize) -> usize {
    let m = PackageManifest::parse(bytes).unwrap();
    manifest::HEADER_BYTES
        + (0..table)
            .map(|i| m.counts()[i] * manifest::RECORD_BYTES[i])
            .sum::<usize>()
}
fn rehash(m: &mut [u8], object: usize, raw: &[u8]) {
    let at = manifest::HEADER_BYTES + object * manifest::RECORD_BYTES[0];
    p64(m, at + 8, raw.len() as u64);
    m[at + 16..at + 48].copy_from_slice(&manifest::object_hash(raw));
}
fn check(raw: &[u8], m: &[u8], contract: &[u8]) -> Result<(), Error> {
    let manifest = PackageManifest::parse(m).unwrap();
    let objects = if manifest.counts()[2] == 0 {
        vec![contract, raw]
    } else {
        vec![contract, raw, ENTRY]
    };
    check_package_contents(&manifest, &objects)
}
fn rewrite_consumer_requirement(raw: &mut [u8], m: &mut [u8], field: usize, value: [u8; 32]) {
    let (imports, len) = note(raw, 2);
    assert_eq!(len, 212);
    // Header24 + one ordinal4 + requirements header24 + record field.
    raw[imports + 52 + field..imports + 52 + field + 32].copy_from_slice(&value);
    let digest = ImportsNote::parse(&raw[imports..imports + len])
        .unwrap()
        .digest();
    let (abi, _) = note(raw, 1);
    raw[abi + 192..abi + 224].copy_from_slice(&digest);
    let at = table_start(m, 7) + 24 + field;
    m[at..at + 32].copy_from_slice(&value);
    rehash(m, 1, raw);
}

#[test]
fn actual_notes_manifests_contracts_and_relocations_form_consistent_self_inputs() {
    for ((raw, m), (stripped, sm)) in [(CONSUMER, CM), (P1, PM1), (P2, PM2)]
        .into_iter()
        .zip(STRIPPED)
    {
        assert_eq!(check(raw, m, CONTRACT), Ok(()));
        assert_eq!(check(stripped, sm, CONTRACT), Ok(()));
        assert_ne!(
            PackageManifest::parse(m).unwrap().revision_digest(),
            PackageManifest::parse(sm).unwrap().revision_digest()
        );
        assert_eq!(
            NativeElfDeclarations::parse(raw).unwrap().abi(),
            NativeElfDeclarations::parse(stripped).unwrap().abi()
        );
        assert_eq!(
            NativeLoadRecipe::parse(raw).unwrap().relocations(),
            NativeLoadRecipe::parse(stripped).unwrap().relocations()
        );
    }
    let consumer = NativeLoadRecipe::parse(CONSUMER).unwrap();
    let manifest = PackageManifest::parse(CM).unwrap();
    let requirement = manifest.content().get(0).unwrap();
    let mut revisions = Vec::new();
    for (raw, m) in [(P1, PM1), (P2, PM2)] {
        let provider = NativeLoadRecipe::parse(raw).unwrap();
        let m = PackageManifest::parse(m).unwrap();
        assert_eq!(m.package_id(), requirement.provider_package_id);
        assert!(requirement.version.contains(m.version()));
        assert_eq!(m.export(0).unwrap().abi_contract, requirement.abi_contract);
        assert_eq!(
            consumer
                .symbols()
                .check_provider_symbols(0, provider.symbols()),
            Ok(())
        );
        let mut image = vec![0; consumer.image_bytes() as usize];
        consumer
            .materialize(0x10000, &[(&provider, 0x80000)], &mut image)
            .unwrap();
        let answer = 0x80000 + provider.symbols().exports()[0].value;
        for r in consumer.relocations() {
            assert_eq!(
                r64(&image, r.offset as usize),
                if r.kind == elf::R_RISCV_RELATIVE {
                    0x10000 + r.addend as u64
                } else {
                    answer
                }
            );
        }
        revisions.push(m.revision_digest());
    }
    assert_ne!(revisions[0], revisions[1]);
    // A supported profile declaration still does not grant execution authority.
    assert_eq!(
        NativeElfDeclarations::parse(CONSUMER)
            .unwrap()
            .abi()
            .target_profile,
        shared::native_profile::RV64_TARGET
    );
}

#[test]
fn whole_object_set_and_raw_identity_are_mandatory() {
    let m = PackageManifest::parse(CM).unwrap();
    for objects in [
        vec![CONTRACT],
        vec![CONTRACT, CONSUMER, P1],
        vec![CONSUMER, CONTRACT],
        vec![CONTRACT, P1],
    ] {
        assert_eq!(
            check_package_contents(&m, &objects),
            Err(Error::ObjectContent)
        );
    }
    // Both are legitimate raw providers, but each has its own self hash.
    assert_eq!(check(P2, PM1, CONTRACT), Err(Error::ObjectContent));
    let mut raw = CONSUMER.to_vec();
    let (abi, _) = note(&raw, 1);
    raw[abi + 16] ^= 1;
    let mut m = CM.to_vec();
    rehash(&mut m, 1, &raw);
    assert_eq!(
        PackageManifest::parse(&m)
            .unwrap()
            .check_objects(|i| [CONTRACT, raw.as_slice(), ENTRY].get(i as usize).copied()),
        Ok(())
    );
    assert_eq!(check(&raw, &m, CONTRACT), Err(Error::ManifestMismatch));
    // A different executable format is rejected by this Native-only checker,
    // even when its manifest structure and raw hashes are mutually consistent.
    let mut m = CM.to_vec();
    let executable = table_start(&m, 1);
    let object = manifest::HEADER_BYTES + manifest::RECORD_BYTES[0];
    m[object + 2..object + 4].copy_from_slice(&5u16.to_le_bytes()); // WasmCore object
    m[executable + 4] = 3; // WasmCore format
    m[executable + 48..executable + 70].fill(0); // No Native/Kernel/Trap ABI
    assert_eq!(check(CONSUMER, &m, CONTRACT), Err(Error::UnsupportedFormat));
}

#[test]
fn mutually_matching_declarations_cannot_override_real_dynamic_facts() {
    let mut raw = CONSUMER.to_vec();
    let mut m = CM.to_vec();
    rewrite_consumer_requirement(&mut raw, &mut m, 96, [9; 32]);
    let declarations = NativeElfDeclarations::parse(&raw).unwrap();
    declarations
        .check_manifest(&PackageManifest::parse(&m).unwrap(), 0)
        .unwrap();
    NativeLoadRecipe::parse(&raw).unwrap();
    assert_eq!(check(&raw, &m, CONTRACT), Err(Error::DynamicMismatch));
    // Replace the whole self contract honestly, with matching note/manifest
    // digests. Actual imported name still must occur in that contract.
    let mut contract = CONTRACT.to_vec();
    contract[48] = b'z';
    let digest = ContentAbiContract::parse(&contract).unwrap().digest();
    let mut raw = CONSUMER.to_vec();
    let mut m = CM.to_vec();
    rewrite_consumer_requirement(&mut raw, &mut m, 64, digest);
    rehash(&mut m, 0, &contract);
    PackageManifest::parse(&m)
        .unwrap()
        .check_objects(|i| {
            [contract.as_slice(), raw.as_slice(), ENTRY]
                .get(i as usize)
                .copied()
        })
        .unwrap();
    NativeElfDeclarations::parse(&raw)
        .unwrap()
        .check_dynamic_symbols()
        .unwrap();
    assert_eq!(
        check(&raw, &m, &contract),
        Err(Error::ContentContractMismatch)
    );
    // An export's contract must be implemented by its masked member too.
    let mut m = PM1.to_vec();
    rehash(&mut m, 0, &contract);
    let at = table_start(&m, 3) + 40;
    m[at..at + 32].copy_from_slice(&digest);
    PackageManifest::parse(&m)
        .unwrap()
        .check_objects(|i| [contract.as_slice(), P1].get(i as usize).copied())
        .unwrap();
    assert_eq!(
        check(P1, &m, &contract),
        Err(Error::ContentContractMismatch)
    );
}

#[test]
fn entry_roles_and_load_permissions_are_joint_constraints() {
    let mut raw = CONSUMER.to_vec();
    let mut m = CM.to_vec();
    let at = tag(&raw, elf::DT_FLAGS_1) + 8;
    let flags = r64(&raw, at);
    p64(&mut raw, at, flags & !(elf::DF_1_PIE as u64));
    p64(&mut raw, 24, 0);
    rehash(&mut m, 1, &raw);
    assert_eq!(NativeLoadRecipe::parse(&raw).unwrap().entry(), None);
    NativeElfDeclarations::parse(&raw)
        .unwrap()
        .check_manifest(&PackageManifest::parse(&m).unwrap(), 0)
        .unwrap();
    assert_eq!(
        check(&raw, &m, CONTRACT),
        Err(Error::ExecutableRoleMismatch)
    );
    let mut raw = P1.to_vec();
    let mut m = PM1.to_vec();
    let entry = NativeLoadRecipe::parse(&raw).unwrap().symbols().exports()[0].value;
    let at = tag(&raw, elf::DT_FLAGS_1) + 8;
    let flags = r64(&raw, at);
    p64(&mut raw, at, flags | elf::DF_1_PIE as u64);
    p64(&mut raw, 24, entry);
    rehash(&mut m, 1, &raw);
    assert_eq!(
        check(&raw, &m, CONTRACT),
        Err(Error::ExecutableRoleMismatch)
    );
    let mut raw = CONSUMER.to_vec();
    let mut m = CM.to_vec();
    let ph = headers(&raw)
        .iter()
        .position(|p| p.p_type(LittleEndian) == elf::PT_LOAD && p.p_flags(LittleEndian) == 5)
        .unwrap();
    raw[64 + 56 * ph + 4..64 + 56 * ph + 8].copy_from_slice(&7u32.to_le_bytes());
    rehash(&mut m, 1, &raw);
    NativeElfDeclarations::parse(&raw)
        .unwrap()
        .check_manifest(&PackageManifest::parse(&m).unwrap(), 0)
        .unwrap();
    assert_eq!(check(&raw, &m, CONTRACT), Err(Error::InvalidLoadRecipe));
}

#[test]
fn supported_profile_gate_requires_matching_supported_declarations_and_real_attributes() {
    use packaging::native_profile::{check_package, Error as ProfileError};
    use shared::native_profile::Error as DeclarationError;
    for (raw, m) in [(CONSUMER, CM), (P1, PM1), (P2, PM2)]
        .into_iter()
        .chain(STRIPPED)
    {
        let manifest = PackageManifest::parse(m).unwrap();
        let objects = if manifest.counts()[2] == 0 {
            vec![CONTRACT, raw]
        } else {
            vec![CONTRACT, raw, ENTRY]
        };
        assert_eq!(check_package(&manifest, &objects), Ok(()));
    }
    // Coherent self hashes and matching declarations still cannot select support.
    for (note_field, manifest_field, error) in [
        (16, 8, DeclarationError::Target),
        (48, 40, DeclarationError::Features),
        (56, 48, DeclarationError::NativeAbi),
        (96, 88, DeclarationError::Loader),
        (128, 120, DeclarationError::AbiRequirement),
        (160, 152, DeclarationError::DerivedPolicy),
    ] {
        let mut raw = CONSUMER.to_vec();
        let mut m = CM.to_vec();
        let (abi, _) = note(&raw, 1);
        let executable = table_start(&m, 1);
        raw[abi + note_field] ^= 1;
        m[executable + manifest_field] ^= 1;
        rehash(&mut m, 1, &raw);
        assert_eq!(check(&raw, &m, CONTRACT), Ok(()));
        assert_eq!(
            check_package(
                &PackageManifest::parse(&m).unwrap(),
                &[CONTRACT, &raw, ENTRY]
            ),
            Err(ProfileError::Declaration(error))
        );
    }
    // Attribute content is checked even though the old consistency-only layers
    // recognize this program-header type without interpreting its target facts.
    let mut raw = CONSUMER.to_vec();
    let p = headers(&raw)
        .iter()
        .find(|p| p.p_type(LittleEndian) == 0x70000003)
        .unwrap();
    let start = p.p_offset(LittleEndian) as usize;
    let at = raw[start..].windows(4).position(|b| b == b"c2p0").unwrap() + start;
    raw[at] = b'f';
    let mut m = CM.to_vec();
    rehash(&mut m, 1, &raw);
    assert_eq!(check(&raw, &m, CONTRACT), Ok(()));
    assert_eq!(
        check_package(
            &PackageManifest::parse(&m).unwrap(),
            &[CONTRACT, &raw, ENTRY]
        ),
        Err(ProfileError::Attributes)
    );
}

#[test]
fn every_actual_checker_allocation_failure_propagates_and_drops_temporary_tables() {
    use packaging::native_profile::{check_package, Error as ProfileError};
    for (raw, m) in [(CONSUMER, CM), (P1, PM1), (P2, PM2)]
        .into_iter()
        .chain(STRIPPED)
    {
        let manifest = PackageManifest::parse(m).unwrap();
        let objects = if manifest.counts()[2] == 0 {
            vec![CONTRACT, raw]
        } else {
            vec![CONTRACT, raw, ENTRY]
        };
        let (result, count, live) =
            allocation_failure::run(0, || check_package(&manifest, &objects));
        assert_eq!(result, Ok(()));
        assert!(count > 0);
        assert_eq!(live, 0);
        println!(
            "complete checker allocation sweep: ELF={} bytes, {count} actual growth events",
            raw.len()
        );
        for failed_at in 1..=count {
            let (result, reached, live) =
                allocation_failure::run(failed_at, || check_package(&manifest, &objects));
            assert_eq!(
                result,
                Err(ProfileError::Contents(Error::Allocation)),
                "allocation {failed_at}/{count}"
            );
            assert_eq!(reached, failed_at);
            assert_eq!(
                live, 0,
                "allocation {failed_at}/{count} leaked a temporary table"
            );
            assert_eq!(check_package(&manifest, &objects), Ok(()));
        }
    }
}
