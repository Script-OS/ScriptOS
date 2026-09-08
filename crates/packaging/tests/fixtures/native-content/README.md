# Native self-content corpus

This corpus combines real LLVM-linked ELF notes, dynamic symbols/relocations,
complete content ABI declarations and canonical package manifests. It validates
self-content consistency only. The explicit 55/66/77/88/99/aa profile and entry
identifiers are fixture declarations, not admitted SDK contracts. There is no
full admission, AssemblyRevision or MM seal. Detached signed
build observations are now available in the adjacent `native-provenance` corpus;
they do not promote these fixture profiles.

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
lib/answer.so or program/app (NativeElf). Runtime-only provider notes have no
entry contract. The consumer note declares only Entry role and its exact import
requirement. The contract is the same full byte sequence in all packages.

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
while the 13 self files below remain unchanged with the stated toolchain.

The stripped variants remove all section headers. Each has its own manifest
because raw ELF bytes/hash/PackageRevision change; ABI notes and requirements do
not change. All 13 files were independently rebuilt and compared byte for byte.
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
| consumer-no-sections.elf | 9891 | `e41ecf94001f965f4e0f8e4df3e8bc471a0d65094dcd225837e27ad4ac5648cc` |
| consumer-no-sections.manifest | 1352 | `7f0feb6e3f954c6e8dada893a9212eb53e30e9eb49ccfea4c1ce019061d8cfaa` |
| consumer.elf | 19224 | `c2c0c2b3c271f7d20b749151624ac7152173ed5f58bdc125069147d5f3ec075e` |
| consumer.manifest | 1352 | `84090a77be2a05e03fb94024098e8c36891b8fa802a62833dafbd5f4ff90d1c8` |
| provider1-no-sections.elf | 1356 | `8b2ceecdebd4e940ac4aa2dc1689c303d8c2abb427d8be56ad14f77783650dda` |
| provider1-no-sections.manifest | 1128 | `0d68424fce4dc15145d9b4f804c84e3c0b2554c54241b6d7667512a68ade5e57` |
| provider1.elf | 2808 | `f9cbbbed24ecbfde616c36b8a594f674f36db109500bb2a9b961b6868b8a640e` |
| provider1.manifest | 1128 | `d831d6db31b7750a0e56d44a0f87644fa107c38ac3632aabc3d0fd8e7c3c965e` |
| provider2-no-sections.elf | 1356 | `92f09c4098f9ae201a5574506006f181e655b6f11ac5af1cef777f7b2c37a07e` |
| provider2-no-sections.manifest | 1128 | `88d6481bcbb59dccf058ece2c46c3e373985f85a2c4e274fd837eb8ed91fd39c` |
| provider2.elf | 2808 | `fb1d7dbacd243d24da3a64d56ebe7c87d2b5b1fec17694a5221952b54fe014f3` |
| provider2.manifest | 1128 | `eb010abf9194adf7f9c36d8a01ff7cf9d2e817ea7cc01bf319f46dc5fff6b653` |
