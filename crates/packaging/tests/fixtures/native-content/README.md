# Native self-content corpus

Current fixture production: ABI15, 2026-10-11. Original producer executions returned RC0; no guest was run. The paired equality covers the content corpus's 14 self artifacts and two source records. See [rebuild record](../native-provenance/rebuild-20261011.md).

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

The historical 2026-10-07 ABI 13 / Requirement v4 rebuild used LLVM clang/ld.lld/llvm-objcopy 23.1.1, host Cargo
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
while the 14 self files in the current identity table reproduce with the stated toolchain.

The stripped variants remove all section headers. Each has its own manifest
because raw ELF bytes/hash/PackageRevision change; ABI notes and requirements do
not change. All 14 committed self files were independently rebuilt twice and compared byte for byte; `source-content.record` and `source-revision.record` also match exactly. The current ABI15 commands, exits, tool versions, public key and no-guest scope are in [the current rebuild record](../native-provenance/rebuild-20261011.md); `../native-provenance/rebuild-20261007.md` records the historical ABI13 rebuild.
The 2026-10-07 rebuild declared `SOS.RV64.ABI.v2`, kernel ABI 13 and Startup ABI 2
with the shared Requirement v4 digest, notes and entry descriptors. Old StartupData v1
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
the earlier instruction-harness run; QEMU was not rerun during the 2026-10-07
ABI 13 fixture rebuild.

## Current fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| answer.contract | 535 | `566f4200607385c97ac90e0c364d3db0cccfb0924af0d378eb7727cb5ce2966a` |
| consumer-no-sections.elf | 10531 | `dcfdb16732a145709b9509b3040161341e8abe7ea1aa19e93d532d41855ff66f` |
| consumer-no-sections.manifest | 1656 | `6d01e519a50df52d30f4f0ca102582aa4414852682b3d7c587a4270702e186d8` |
| consumer.elf | 20840 | `a9b0bdcc4462b14b8f694dc60feee168a26708ed0e5e4551a477f884e58739dd` |
| consumer.entry-contract | 192 | `41fa6d387b17356d90d0e51a09f038c2f64a6ff80f8e71f40e59bc7d11329263` |
| consumer.manifest | 1656 | `5412a1539e6542f1a1280bd01c67c1650382e4a9729ff61e09827dd957bcd0cf` |
| provider1-no-sections.elf | 1356 | `1e8e0acec1be8ea9a30ee3ef5d32ea493c2193e286b47350e25f284d12875689` |
| provider1-no-sections.manifest | 1128 | `6fd2901b3553f524bd200a49b84346941421ceb826a3b3fe77e5cf1af0e4071a` |
| provider1.elf | 2872 | `dd5574641e03a2dac9f9a49ed2004c818d2dbf8a0b44ce361a328d196cc50b32` |
| provider1.manifest | 1128 | `ce59f582e0e79bf70a0921bfb8b2f203395933639145e15d8abc22504d42de28` |
| provider2-no-sections.elf | 1356 | `a7d3083a261bb27c3877ae89a7118599fe7fccd8a17582acad644f023f3d6589` |
| provider2-no-sections.manifest | 1128 | `1d04f9c9cd38ec65ce14e29afd1dc40c0015c814493d5623c3123cc4afbade2c` |
| provider2.elf | 2872 | `be4ee32150dc273a44cd18faed344e55ed2f1ba2974b1c894f79893d5f108df3` |
| provider2.manifest | 1128 | `bdf1be8264fa3270029b9a77c7c45741dea67f7a5ecc7d34e9c5fb41ec96980b` |
