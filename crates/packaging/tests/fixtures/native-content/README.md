# Native self-content corpus

This corpus combines real LLVM-linked ELF notes, dynamic symbols/relocations,
complete content ABI declarations and canonical package manifests. It validates
self-content consistency only. The explicit 55/66/77/88/99/aa profile and entry
identifiers are fixture declarations, not admitted SDK contracts. There is no
full admission, AssemblyRevision, startup execution or MM seal. Detached signed
build observations are now available in the adjacent `native-provenance` corpus;
they do not promote these fixture profiles.

The consumer has one exact versioned direct import, `answer@SOS_TEST_1` from
`libanswer.so`, and three real relocations: R_RISCV_64, RELATIVE and JUMP_SLOT.
It includes writable data and BSS, with its GOT.PLT in a separate RELRO page.
The two providers return 1 and 2. They have the same logical PackageId/export/
ABI contract and versions 1.0.0 and 1.0.1, within the consumer's [1.0.0,2.0.0)
requirement. Neither provider selection is written into the consumer's self data.
The consumer entry is a linkage test stub, not a working ScriptOS startup routine.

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

Tested tools: LLVM clang/ld.lld/llvm-objcopy 22.1.8, Rust stable 1.88. The example
uses PATH tools, rv64imac/lp64, PIE/shared, eager binding, SysV hash and 4KiB LOAD
alignment. It creates a fresh directory and never overwrites committed fixtures.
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
No fixture build or test runs QEMU or modifies frozen C3 artifacts.

| file | bytes | SHA256 |
| --- | ---: | --- |
| answer.contract | 535 | `566f4200607385c97ac90e0c364d3db0cccfb0924af0d378eb7727cb5ce2966a` |
| consumer-no-sections.elf | 1884 | `d30540702c8233b55347264475c7571a5a18ca268a32cee0533ab29fcee1ce59` |
| consumer-no-sections.manifest | 1352 | `6caffee1a10e2e1f0429b37270d892ec8029e40627b02e3ceec4dbe92f6f0022` |
| consumer.elf | 3888 | `90838f5499bc370dba5b1c3f34c970be972c5e0a6b8f560217cae1da77f44fe2` |
| consumer.manifest | 1352 | `5ee8b0f11ba52ce37d24a07c3f09fdab999f65a3ea8b3f65219df401ae09c104` |
| provider1-no-sections.elf | 1356 | `8b2ceecdebd4e940ac4aa2dc1689c303d8c2abb427d8be56ad14f77783650dda` |
| provider1-no-sections.manifest | 1128 | `0d68424fce4dc15145d9b4f804c84e3c0b2554c54241b6d7667512a68ade5e57` |
| provider1.elf | 2808 | `f9cbbbed24ecbfde616c36b8a594f674f36db109500bb2a9b961b6868b8a640e` |
| provider1.manifest | 1128 | `d831d6db31b7750a0e56d44a0f87644fa107c38ac3632aabc3d0fd8e7c3c965e` |
| provider2-no-sections.elf | 1356 | `92f09c4098f9ae201a5574506006f181e655b6f11ac5af1cef777f7b2c37a07e` |
| provider2-no-sections.manifest | 1128 | `88d6481bcbb59dccf058ece2c46c3e373985f85a2c4e274fd837eb8ed91fd39c` |
| provider2.elf | 2808 | `fb1d7dbacd243d24da3a64d56ebe7c87d2b5b1fec17694a5221952b54fe014f3` |
| provider2.manifest | 1128 | `eb010abf9194adf7f9c36d8a01ff7cf9d2e817ea7cc01bf319f46dc5fff6b653` |
