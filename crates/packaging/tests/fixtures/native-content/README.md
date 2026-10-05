# Native self-content corpus

This corpus combines real LLVM-linked ELF notes, dynamic symbols/relocations,
complete content ABI declarations and canonical package manifests. It validates
self-content consistency and the supported ordinary Native profile through
`packaging::native_profile::check_package`: existing RV64 target identity, Native
LP64 ABI, EagerPic.NoTls loader, full platform ABI requirement digest and
ClosureCache policy. Application EntryContract 77 now has a complete referenced Metadata descriptor
(`consumer.entry-contract`): Required ProcessSelf slot 0 and Namespace slot 1, NoEnvironment. These are structural declarations; this fixture does not receive real kernel CAP grants. There is no full admission, AssemblyRevision or MM seal. Detached signed
build observations in `native-provenance` do not grant execution authority.

The consumer has one exact versioned direct import, `answer@SOS_TEST_1` from
`libanswer.so`, and three real relocations: R_RISCV_64, RELATIVE and JUMP_SLOT.
It includes writable data and BSS, with its GOT.PLT in a separate RELRO page.
The two providers return 1 and 2. They have the same logical PackageId/export/
ABI contract and versions 1.0.0 and 1.0.1, within the consumer's [1.0.0,2.0.0)
requirement. Neither provider selection is written into the consumer's self data.
The consumer now uses the real `runtime-native::scriptos_native_entry!` bridge.
It parses canonical StartupData v2, requires absent boot provisioning, entry contract 77, one `native-content`
argument and NoEnvironment, calls the versioned provider, and declares process
exit with its result. Unexpected exit return enters the existing illegal-instruction
failure path. `consumer.S` retains only data/BSS relocation coverage.

Every manifest lists Objects in this order: contracts/answer (AbiContract), then
lib/answer.so or program/app (NativeElf); the consumer appends z/entry.contract (Metadata).
Manifest v2 explicitly references that third object from Entry. Runtime-only provider notes have no
entry contract. The consumer note declares only Entry role and its exact import
requirement. The contract is the same full byte sequence in all packages.
The profile gate additionally reads the unique PT_RISCV_ATTRIBUTES, including
sectionless variants; unknown ISA/version, incompatible stack alignment and
extra feature requirements are rejected. Supported declarations and attributes
are not proofs of arbitrary machine-code behavior. The normative support set is
`docs/interfaces/storage-formats/native-semantic-profile-v1.0.md`.

Regenerate explicitly into a NEW directory whose parent already exists:

```sh
PATH=/Users/lordcasser/.cargo/bin:/opt/homebrew/opt/llvm/bin:/opt/homebrew/bin:$PATH \
CARGO_TARGET_DIR=/tmp/scriptos-f1-fixture-target CARGO_INCREMENTAL=0 \
  /opt/homebrew/bin/cargo run -p packaging --example build-native-content-corpus --quiet -- \
  target/native-content-rebuild /absolute/path/to/test-provenance-key.der
```

The 2026-10-05 rebuild used LLVM clang/ld.lld/llvm-objcopy 23.1.1, host Cargo
1.98.1, and consumer Rust nightly-2026-07-20 (1.99.0-nightly 9f36de775) with
rust-src. clang and llvm-objcopy are from `/opt/homebrew/opt/llvm/bin`; `ld.lld`
is `/opt/homebrew/bin/ld.lld`.
The consumer staticlib uses the existing `targets/scriptos-rv64.json` and
build-std core/compiler_builtins. External lld links it with notes and the versioned
provider; the C3 root linker layout is not reused for this ordinary dynamic ELF.
The builder uses PATH LLVM tools, rv64imac/lp64 assembly, PIE/shared, eager binding,
SysV hash and 4KiB LOAD alignment. The image-relative gp symbol is 0x800; the
shared entry macro establishes it PC-relatively, as confirmed in disassembly. It creates a fresh directory and never overwrites committed fixtures.
Notes are assembled before final linking, without ELF header patching. It derives
the consumer symbol digest from an initial linked ELF, then checks that the final
noted ELF still has those exact dynamic requirements.
The key must be an explicitly supplied Ed25519 PKCS#8 DER test key. It is separate
from boot signing; no private key is written into the output directory. Rebuilding
with another key or output directory changes detached observations/signatures,
while the 14 self files below reproduce with the stated toolchain.

The stripped variants remove all section headers. Each has its own manifest
because raw ELF bytes/hash/PackageRevision change; ABI notes and requirements do
not change. All 14 files were independently rebuilt twice and compared byte for byte.
The 2026-10-05 rebuild declares `SOS.RV64.ABI.v2`, kernel ABI 11 and Startup ABI 2
in the shared native requirement, notes and entry descriptors. Old StartupData v1
is rejected. Complete ELF files are rebuilt, hashed and signed without byte patching.
The tests use the same immutable object slices for every inspection layer, and
exercise coordinated note/manifest/hash forgeries as well as ordinary corruption.
The Cargo tests do not start QEMU. Explicitly run the separate instruction harness
after regeneration:

```sh
PATH=/opt/homebrew/opt/llvm/bin:/opt/homebrew/bin:$PATH \
  python3 -B crates/packaging/tests/fixtures/native-content/run-startup.py \
  target/native-content-rebuild
```

The builder materializes disposable images through `NativeLoadRecipe`, using
consumer base 0x81000000 and either provider at 0x82000000. The harness loads those
bytes as raw data, creates the documented entry registers (all unused GPRs zero),
and enters real U mode. On QEMU 11.0.3, both providers produce exact exit requests
with status 1/2, established gp, tp=0 and aligned sp. Six invalid-entry cases
fault before an ecall; two simulated exit returns fault only after their exact
request. Three harness self-negatives require an explicit failure marker; timeout
never counts as expected rejection. All 13 checks passed, including old entry-register/header revisions and canonical
BootRoot provisioning at an ordinary entry.

This harness has a test M-mode trap observer and broad RAM PMP access. It does not
install ScriptOS page tables, enforce VS W^X/RO seals, inject StartCommit or execute
D90. It demonstrates real linked instructions and startup/exit requests, not kernel
acceptance, MM installation or ordinary C4/C5 admission. Frozen C3 artifacts and
all kernel stack budgets remain unchanged. The QEMU 11.0.3 results above are from
the earlier instruction-harness run; QEMU was not rerun during the 2026-10-05
ABI 11 fixture rebuild.

| file | bytes | SHA256 |
| --- | ---: | --- |
| answer.contract | 535 | `566f4200607385c97ac90e0c364d3db0cccfb0924af0d378eb7727cb5ce2966a` |
| consumer-no-sections.elf | 10467 | `6b7334cc0708cef30e561406a6959a17b9154a76abe7a300f6a3846aedfbb25c` |
| consumer-no-sections.manifest | 1656 | `f67cdb385534e8b8ba64f4fd7e1b04d34d5674811404e708a1fd4016ee1cc38e` |
| consumer.elf | 20688 | `9bdc539b4e31301827a7ab2b52dd12a9e6ef3d61af47bd8034bf856d87138d2d` |
| consumer.entry-contract | 192 | `9f266313814a50414ccbd7f7e0b67f55bd20b188e2166a64815e4c8340063d5c` |
| consumer.manifest | 1656 | `0324919577ff91027aef3c125101f672bd83c6b89615f7c7a3f3111bbad8063a` |
| provider1-no-sections.elf | 1356 | `94c7edd8c39c4a18c11ff1cc9bc5a1650a92784aa5e12327707b95c5a285e627` |
| provider1-no-sections.manifest | 1128 | `a5a13cfa42810606f7b3dc602717c99b00baf7bfc9aff98ba35939d2f7cf7480` |
| provider1.elf | 2872 | `faa70a5e62f4be70ffa54e11b404cbbeac4d431e5b426e459189160103199fcd` |
| provider1.manifest | 1128 | `5b9c13ce60b0b36bb302a7197e72cc16c28dd3ebd1d02738384c565268a2ee5d` |
| provider2-no-sections.elf | 1356 | `60b20505fe9d30e07bf98a4bea58c73f10d5f87fbd85e763e9f46cb54d13d271` |
| provider2-no-sections.manifest | 1128 | `6f7ccc176fd1e68ca8da299ef495866eb2e7d104a9ce0fd1fdb656e5ab41b914` |
| provider2.elf | 2872 | `ce922ef4065267deef8ffa30e3db9e7246080f6e7b2196b5718445ba3c30da40` |
| provider2.manifest | 1128 | `974d12592df058cd339ee378263e803ae57dbbe067ffe0c90e2caf0713730f98` |
