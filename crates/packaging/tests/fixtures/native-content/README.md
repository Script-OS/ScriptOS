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
  /opt/homebrew/bin/cargo run -p packaging --example build-native-content-corpus --quiet -- \
  target/native-content-rebuild /absolute/path/to/test-provenance-key.der
```

Tested tools: LLVM clang/ld.lld/llvm-objcopy 22.1.8, host Rust 1.97.1,
consumer Rust nightly-2026-07-20 (1.99.0-nightly 9f36de775) with rust-src.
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
The 2026-09-13 rebuild declares `SOS.RV64.ABI.v2`, kernel ABI 10 and Startup ABI 2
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
all kernel stack budgets remain unchanged.

| file | bytes | SHA256 |
| --- | ---: | --- |
| answer.contract | 535 | `566f4200607385c97ac90e0c364d3db0cccfb0924af0d378eb7727cb5ce2966a` |
| consumer-no-sections.elf | 10275 | `e12e95fbc93529fcbe0fe2380ad0913d072ab265ebda5afd0cdf5e5b3a9cd2ea` |
| consumer-no-sections.manifest | 1656 | `6b9e16ef6c28d938c36e8f7cea9a820dac789bac8c2d7fcb7a9e2f8f7118be52` |
| consumer.elf | 19928 | `c6f096992edbf000f40b1798212aa0f3a25a32a060287853e3bc6ee361a13c6f` |
| consumer.entry-contract | 192 | `363e74b8bda410af718b25c5ddee09bd9707e1d0c8e81b1237fe102620797e05` |
| consumer.manifest | 1656 | `2236ce575a74c3221d0cf407c0c70454171fdffa79b005c16f79298334a70b5c` |
| provider1-no-sections.elf | 1356 | `babde56b21f469f5dab177e82b08590ce3dded4de0b7ed83a2184f4f5643721c` |
| provider1-no-sections.manifest | 1128 | `f53271f55663d176110c69d682c8e37d2fc2bedd82cc4f0fe7989dfcc21787c8` |
| provider1.elf | 2808 | `dfe6af6dd40736b80ebe117eec0c9907c855453f688d7f4a3c76509fe51ccc26` |
| provider1.manifest | 1128 | `6858666f030372f5e7d9a53fefb43dac2aadc4dc28090730d3a8a2eb0b73a60e` |
| provider2-no-sections.elf | 1356 | `e47818f376e0827df785489a82949b05605b716cb528e1429fbb7e74cdb11806` |
| provider2-no-sections.manifest | 1128 | `89754610d09ff287ba9a7648c463cf67365c022943a29ee2524a63dde0e97a0e` |
| provider2.elf | 2808 | `1726bc2d45f3aa9f3eb25494f29bbf3f4efa01a41a1bc035872810ce6adcb0ae` |
| provider2.manifest | 1128 | `07b63a0f5ba587394b7ca9c67fe2f113c313949a5565e7049a72f87aa0b478e4` |
