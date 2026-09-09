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
It parses canonical StartupData, requires entry contract 77, one `native-content`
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
  cargo +stable run -p packaging --example build-native-content-corpus --quiet -- \
  target/native-content-rebuild /absolute/path/to/test-provenance-key.der
```

Tested tools: LLVM clang/ld.lld/llvm-objcopy 22.1.8, host Rust stable 1.88,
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
The v2 migration leaves the section-stripped consumer and all provider ELF bytes unchanged;
the unstripped consumer has different non-loadable bytes, with identical disassembly.
The complete new ELF is hashed and signed as built, without patching it back to the old self.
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
with status 1/2, established gp, tp=0 and aligned sp. Four malformed-input cases
fault before an ecall; two simulated exit returns fault only after their exact
request. Three harness self-negatives require an explicit failure marker; timeout
never counts as expected rejection. All 11 checks passed.

This harness has a test M-mode trap observer and broad RAM PMP access. It does not
install ScriptOS page tables, enforce VS W^X/RO seals, inject StartCommit or execute
D90. It demonstrates real linked instructions and startup/exit requests, not kernel
acceptance, MM installation or ordinary C4/C5 admission. Frozen C3 artifacts and
all kernel stack budgets remain unchanged.

| file | bytes | SHA256 |
| --- | ---: | --- |
| answer.contract | 535 | `566f4200607385c97ac90e0c364d3db0cccfb0924af0d378eb7727cb5ce2966a` |
| consumer-no-sections.elf | 9891 | `ebce66cd9432a88ac7ea4a2d90daba8388acc4f43d30b7d3525c030013f05e8a` |
| consumer-no-sections.manifest | 1656 | `9a27ddd2e220a122280cf003675eaf71b63e1c97b155f3d8f4c98295101b08ea` |
| consumer.elf | 19224 | `8e1a7ebac6b1bad92006f8810a575687416d5eb37f20e6d1d2d431dcb18dd7ed` |
| consumer.entry-contract | 192 | `b857599e8816b49c0b44eb3e321bbc65bb53586c34d55a4b7c04809f609c8b61` |
| consumer.manifest | 1656 | `d9647a0af7f38dfecf6c8958ed818fead4431b4396adbd1358427c6efbc43d5c` |
| provider1-no-sections.elf | 1356 | `92293a180fcef38c8eb9b0ee946b6c8dabbadb4cf884972063e9ca895e792b45` |
| provider1-no-sections.manifest | 1128 | `dbec00df86fd90595dbb3dcb9f2de18f8d8338566bf0457368e8decacce5d3c9` |
| provider1.elf | 2808 | `c5b96188d0e1cac4389aedb80474ad5aff05e1ddda4899930545a486dd3208f1` |
| provider1.manifest | 1128 | `49b82a9de5be8cb8286c042ae57db4a03879e040b06699be14fadefacc6cb28d` |
| provider2-no-sections.elf | 1356 | `a2dea0b0614a232b61e2dcd6ce09b6edca6271e92237e9ac412dcc651e615b68` |
| provider2-no-sections.manifest | 1128 | `50a4884acd43c820e8c2cad48072a87a12b655063ca050527139b7adc5d9037f` |
| provider2.elf | 2808 | `865ce5e2d464915143b1f11646764f1cd20c2401f2ac1a5486701a5f2d2cbc0f` |
| provider2.manifest | 1128 | `719fe5d9d8a97e2007bede6b0844e8df1812f9eaedfb7793b4032e154c76e72a` |
