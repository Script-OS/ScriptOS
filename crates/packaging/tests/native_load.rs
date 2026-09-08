use object::read::elf::{FileHeader, ProgramHeader};
use object::{elf, LittleEndian};
use packaging::native_load::{Error, NativeLoadRecipe};

const ELF: &[u8] = include_bytes!("fixtures/native-relocations/consumer-relocs.elf");
const STRIPPED: &[u8] =
    include_bytes!("fixtures/native-relocations/consumer-relocs.no-sections.elf");
const P1: &[u8] = include_bytes!("fixtures/native-symbols/provider1.so");
const P2: &[u8] = include_bytes!("fixtures/native-symbols/provider2.so");
const PS: &[u8] = include_bytes!("fixtures/native-symbols/provider1.so.no-sections");

fn r64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn p64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}
fn p32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn headers(b: &[u8]) -> &[elf::ProgramHeader64<LittleEndian>] {
    elf::FileHeader64::<LittleEndian>::parse(b)
        .unwrap()
        .program_headers(LittleEndian, b)
        .unwrap()
}
fn ph(b: &[u8], kind: u32, ordinal: usize) -> usize {
    64 + 56
        * headers(b)
            .iter()
            .enumerate()
            .filter(|(_, p)| p.p_type(LittleEndian) == kind)
            .nth(ordinal)
            .unwrap()
            .0
}
fn tag(b: &[u8], kind: u32) -> usize {
    let p = ph(b, elf::PT_DYNAMIC, 0);
    let start = r64(b, p + 8) as usize;
    (start..start + r64(b, p + 32) as usize)
        .step_by(16)
        .find(|&i| r64(b, i) == kind as u64)
        .unwrap()
}
fn tagged(b: &[u8], kind: u32) -> usize {
    let address = r64(b, tag(b, kind) + 8);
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

#[test]
fn real_relocations_bss_and_final_permissions_survive_section_removal() {
    for raw in [ELF, STRIPPED] {
        let recipe = NativeLoadRecipe::parse(raw).unwrap();
        assert_eq!(recipe.image_bytes(), 0x4000);
        assert_eq!(recipe.entry(), Some(0x1310));
        assert_eq!(recipe.relro_pages(), (0x2000, 0x3000));
        assert_eq!(
            (0..5)
                .map(|i| recipe.final_page_flags(i * 4096))
                .collect::<Vec<_>>(),
            vec![Some(4), Some(5), Some(4), Some(6), None]
        );
        assert_eq!(recipe.final_page_flags(1), None);
        assert_eq!(
            recipe
                .relocations()
                .iter()
                .map(|r| r.kind)
                .collect::<Vec<_>>(),
            vec![
                elf::R_RISCV_JUMP_SLOT,
                elf::R_RISCV_64,
                elf::R_RISCV_RELATIVE
            ]
        );
        for (provider_raw, provider_base) in [(P1, 0x80000), (P2, 0xa0000), (PS, 0xc0000)] {
            let provider = NativeLoadRecipe::parse(provider_raw).unwrap();
            assert_eq!(provider.entry(), None);
            let answer = provider.symbols().exports()[0].value + provider_base;
            for base in [0x10000, 0x40000] {
                let mut out = vec![0xa5; 0x4010];
                assert_eq!(
                    recipe.materialize(base, &[(&provider, provider_base)], &mut out),
                    Ok(0x4000)
                );
                assert_eq!(r64(&out, 0x24b0), answer);
                assert_eq!(r64(&out, 0x34b8), answer);
                assert_eq!(r64(&out, 0x34c8), base + 0x34c0);
                assert_eq!(r64(&out, 0x34c0), 0x1122334455667788);
                assert_eq!(r64(&out, 0x34d0), 0x8877665544332211);
                assert!(out[0x34d8..0x4000].iter().all(|&b| b == 0));
                assert!(out[0x310..0x1310].iter().all(|&b| b == 0));
                assert_eq!(&out[0x1310..0x1350], &raw[0x310..0x350]);
                assert_eq!(&out[0x4000..], &[0xa5; 16]);
            }
        }
    }
}

#[test]
fn materialization_failures_never_touch_destination() {
    let recipe = NativeLoadRecipe::parse(ELF).unwrap();
    let provider = NativeLoadRecipe::parse(P1).unwrap();
    for (base, provider_base, expected) in [
        (1, 0x80000, Error::Address),
        (0x10000, 0x10000, Error::Overlap),
        (0x10000, 0x13000, Error::Overlap),
        (0x10000, u64::MAX - 0xfff, Error::Address),
    ] {
        let mut out = vec![0xa5; 0x4000];
        assert_eq!(
            recipe.materialize(base, &[(&provider, provider_base)], &mut out),
            Err(expected)
        );
        assert!(out.iter().all(|&b| b == 0xa5));
    }
    let mut out = vec![0xa5; 0x4000];
    assert_eq!(
        recipe.materialize(0x10000, &[], &mut out),
        Err(Error::Binding)
    );
    assert_eq!(
        recipe.materialize(0x10000, &[(&provider, 0x80000)], &mut out[..0x3fff]),
        Err(Error::OutputTooSmall)
    );
    assert_eq!(
        recipe.materialize(0x10000, &[(&recipe, 0x80000)], &mut out),
        Err(Error::Binding)
    );
    // Symbol-only compatibility succeeds, but the actual export is outside RX.
    let mut invalid = P1.to_vec();
    let sym = tagged(&invalid, elf::DT_SYMTAB) + 24;
    p64(&mut invalid, sym + 8, 0);
    let bad_provider = NativeLoadRecipe::parse(&invalid).unwrap();
    assert_eq!(
        recipe.materialize(0x10000, &[(&bad_provider, 0x80000)], &mut out),
        Err(Error::Symbol)
    );
    assert!(out.iter().all(|&b| b == 0xa5));
}

#[test]
fn segment_permissions_geometry_entry_and_relro_fail_closed() {
    let load = ph(ELF, elf::PT_LOAD, 1);
    let data = ph(ELF, elf::PT_LOAD, 3);
    let relro = ph(ELF, elf::PT_GNU_RELRO, 0);
    let stack = ph(ELF, elf::PT_GNU_STACK, 0);
    for (at, value) in [
        (load + 4, 7),
        (stack + 4, 7),
        (stack, elf::PT_NULL),
        (relro, elf::PT_NULL),
        (stack, elf::PT_TLS),
    ] {
        let mut b = ELF.to_vec();
        p32(&mut b, at, value);
        assert!(NativeLoadRecipe::parse(&b).is_err(), "field {at}");
    }
    for (at, value) in [
        (load + 40, 1),
        (load + 48, 1),
        (load + 48, 8192),
        (load + 16, u64::MAX),
        (24, 0x34b8),
        (24, 0x1311),
        (24, 0x1350),
        (relro + 40, 0xcaf),
        (relro + 40, 0x1cb0),
        (relro + 16, 0x2358),
        (data + 16, 0x24b8),
    ] {
        let mut b = ELF.to_vec();
        p64(&mut b, at, value);
        assert!(
            NativeLoadRecipe::parse(&b).is_err(),
            "field {at}, {value:x}"
        );
    }
}

#[test]
fn relocation_tables_symbols_addends_and_targets_fail_closed() {
    let rela = tagged(ELF, elf::DT_RELA);
    let plt = tagged(ELF, elf::DT_JMPREL);
    for (at, value) in [
        (rela, 0x1310),
        (rela, 0x34c9),
        (rela, 0x34e8),
        (rela, u64::MAX - 7),
        (rela + 8, (1 << 32) | 3),
        (rela + 16, u64::MAX),
        (rela + 16, 0x5000),
        (rela + 24, 0x34c8),
        (rela + 32, (999 << 32) | 2),
        (rela + 40, 1),
        (plt, 0x24a0),
        (plt, 0x34b8),
        (plt + 8, (1 << 32) | 2),
        (plt + 16, 1),
    ] {
        let mut b = ELF.to_vec();
        p64(&mut b, at, value);
        assert!(
            NativeLoadRecipe::parse(&b).is_err(),
            "reloc {at}, {value:x}"
        );
    }
    for (kind, value) in [
        (elf::DT_RELAENT, 8),
        (elf::DT_RELASZ, 47),
        (elf::DT_RELASZ, 24 * 4097),
        (elf::DT_PLTREL, elf::DT_REL as u64),
        (elf::DT_RELACOUNT, 3),
        (elf::DT_PLTGOT, 0x34b8),
        (elf::DT_RELA, u64::MAX),
    ] {
        let mut b = ELF.to_vec();
        let at = tag(&b, kind);
        p64(&mut b, at + 8, value);
        assert!(NativeLoadRecipe::parse(&b).is_err(), "tag {kind}");
    }
    for kind in [elf::DT_TEXTREL, elf::DT_INIT, elf::DT_REL] {
        let mut b = ELF.to_vec();
        let at = tag(&b, elf::DT_DEBUG);
        p64(&mut b, at, kind as u64);
        assert_eq!(NativeLoadRecipe::parse(&b).err(), Some(Error::Unsupported));
    }
}

#[test]
fn every_required_file_backed_prefix_is_rejected() {
    for raw in [ELF, P1] {
        let end = headers(raw)
            .iter()
            .filter(|p| p.p_type(LittleEndian) == elf::PT_LOAD)
            .map(|p| p.p_offset(LittleEndian) + p.p_filesz(LittleEndian))
            .max()
            .unwrap() as usize;
        for len in 0..end {
            assert!(
                NativeLoadRecipe::parse(&raw[..len]).is_err(),
                "prefix {len}"
            );
        }
    }
}

#[test]
fn relative_can_initialize_bss_and_represent_a_one_past_pointer() {
    let mut raw = ELF.to_vec();
    let rela = tagged(&raw, elf::DT_RELA);
    p64(&mut raw, rela, 0x34d8);
    p64(&mut raw, rela + 16, 0x34e8);
    let recipe = NativeLoadRecipe::parse(&raw).unwrap();
    let provider = NativeLoadRecipe::parse(P1).unwrap();
    let mut out = vec![0xa5; 0x4000];
    recipe
        .materialize(0x10000, &[(&provider, 0x80000)], &mut out)
        .unwrap();
    assert_eq!(r64(&out, 0x34d8), 0x134e8);
    assert_eq!(r64(&out, 0x34e0), 0);
}
