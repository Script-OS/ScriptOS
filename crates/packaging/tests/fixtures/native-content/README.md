# Native self-content corpus

Current fixture production: Native ABI 23, 2026-10-18. The original content producer ran twice; fourteen self artifacts and all three complete source records matched byte for byte. The original closure producer and independent note generator also returned RC0. Real Homebrew LLVM 23.1.3 tools rebuilt the public corpus from source. Original producers alone consumed the existing external test provenance key, distinct from boot signing; no agent read or hashed private key bytes.

The 83 installed public artifacts match retained original outputs under `target/evidence/m1-20261018/ordinary-pm-progress-wire-design-v1/fixture-production-v3`. The previous public fixture files are archived there in `fixture-before`, with exact identities in `fixture-before.json`. See the [Native23 wire evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-active-reclaim-wire.md). No ELF or manifest header was patched. No Guest ran; public corpus production does not certify machine resource budgets or full M1.

## Current Native23 fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| `answer.contract` | 535 | `566f4200607385c97ac90e0c364d3db0cccfb0924af0d378eb7727cb5ce2966a` |
| `consumer-no-sections.elf` | 11251 | `b8a367df99308b044141247478f7374d7f776970c35f171d1cdc1a1fe45e01c3` |
| `consumer-no-sections.manifest` | 1656 | `b6b0b5bde24db2b1dfa10490ae40103c4b8067290401d0d5dc1346972e488d0f` |
| `consumer.elf` | 22160 | `8c79b5e41f173bed68cd8ac424de945f778809fc8e8921ee7cdef1fb866f680a` |
| `consumer.entry-contract` | 192 | `3dda3e98c826d3944be6cf73e121b25e46561ccc13b2193cbe1fc84e8d4c6058` |
| `consumer.manifest` | 1656 | `627da97d1f73935c4ef13b0732ca9f5292379a58e4f6a3f6a63f1061f1cb0f95` |
| `provider1-no-sections.elf` | 1356 | `f3852efae079053a1fd07dbca3442c656ca4dd9a0314b16e4c1472fc05c6fe42` |
| `provider1-no-sections.manifest` | 1128 | `49821549814cc86b6b0a4744ea670c1fbd53b484d0d0a046da570c36eba4a122` |
| `provider1.elf` | 2872 | `40e2c1717c6eb6e0b8768dd1264992b2e915f53e4b5c14b01b2ae19de2037456` |
| `provider1.manifest` | 1128 | `d5f79d2103cb85355f1374f5f75d0b984bf3676ad840f3fb550bdfa44cbdcbcf` |
| `provider2-no-sections.elf` | 1356 | `42973bda5c6d2e059717b9517b8e2d2641501e06172844ba5de7607faabf46e4` |
| `provider2-no-sections.manifest` | 1128 | `0f93dd26162e9422c6d688405ea4ecac14b819790cf17b9bde76ac8c3ab378b0` |
| `provider2.elf` | 2872 | `939b1a622a27e427a652a8def0aadbd02f2a01d4684de9d5b7e1901b6e75ee4e` |
| `provider2.manifest` | 1128 | `daa429e3b26a142c7d1c25de186b276de4b95b3d40b9feaaf534aa760587effa` |


Historical fixture production: Native ABI 22, 2026-10-18. The original content producer ran twice; fourteen self artifacts and all three complete source records matched byte for byte. The original closure producer and independent note generator also returned RC0. Actual Homebrew LLVM 23.1.3 clang, ld.lld and llvm-objcopy rebuilt notes, manifests and detached provenance from source; no ELF or manifest header was patched. Original producers consumed an existing external test provenance key, distinct from boot signing; no agent read or hashed its private bytes.

The 83 Native22 fixture artifacts match retained original outputs under `target/evidence/m1-20261018/ordinary-pm-discover-wire-v1/fixture-production-v1`. All 96 prior public fixture files, including the original Native21 READMEs and generator, are retained in `fixture-before`. See the [Native22 implementation evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-discover-wire.md). No Guest ran; these fixtures do not certify thirteen-root machine resources or full M1.

Historical fixture production: Native ABI 21, 2026-10-18. The original content producer ran twice; fourteen self artifacts and all three complete source records matched byte for byte. The original closure producer and independent note generator also returned RC0. This rebuild used real Homebrew LLVM 23.1.3 clang, ld.lld and llvm-objcopy. Three obsolete Native20 integrated-assembler records were removed. ELF notes, manifests and detached provenance were regenerated from source; no ELF header was patched. The fresh external test provenance key was consumed only by the original producers and is absent from the public outputs.

The 83 Native21 fixture artifacts match their retained producer outputs under `target/evidence/m1-20261018/ordinary-pm-target-capability-v1/fixture-production-v3`. The prior 86 public artifacts are preserved under `fixture-before`. See the [Native21 implementation evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-target-capability.md) for production, paired equality, installation, machine catalog, failures and validation boundaries. No Guest ran. These fixtures do not certify thirteen-root production artifacts or full machine resource budgets.

Historical fixture production: Native ABI 20, 2026-10-17. The original content corpus producer ran twice in fresh `target/native20-fixtures-v2/content-a` and `content-b` directories. All fourteen self artifacts and all three complete source records (`source-content.record`, `source-revision.record`, and `rust-source-inputs.record`) matched byte for byte. The original closure producer and independent note-carrier generator also returned RC0. ELF, manifests and detached Ed25519 provenance were rebuilt from source without header patching or checker changes. The explicitly labeled Rust LLVM integrated assembler adapter is not clang; actual tool identities and commands remain in the records. External test provenance keys were consumed only by the original producers and are not included in the fixtures.

The 86 existing fixture artifacts were installed and verified against the producer outputs. Both disposable content `rust-build` trees were recorded and removed with retained outputs unchanged. Prior Native19 files remain archived under `target/evidence/m1-20261017/native20-hardcut/fixture-before`. Production, paired-equality, and installation receipts are `fixture-result.json`, `fixture-paired-content.json`, and `fixture-install-receipt.json` under `target/evidence/m1-20261017/native20-hardcut/fixture-v2`; cleanup is recorded there in `fixture-cargo-cleanup.json`. The earlier Native20 v1 producer outputs are retained, while v2 includes the final independent Shared wire goldens and SDK Reply-close source. No Guest ran. The new machine catalog, thirteen-root Native resource gates, and Guest behavior require separate validation.

Historical fixture production: Native ABI 19, 2026-10-15. The original content corpus producer ran twice in fresh `target/native19-fixtures/content-a` and `content-b` directories; all fourteen retained self artifacts and complete source-content/source-revision/rust-source-inputs records matched byte for byte. The original closure producer and independent note-carrier generator also completed. ELF, manifests and Ed25519 provenance were regenerated from source, without header patching or checker changes. The existing, explicitly labeled Rust LLVM integrated assembler adapter is not clang; its identity and actual commands are retained. No Guest ran. Prior Native18 fixtures were archived with SHA256 identities at `target/evidence/m1-20261014/native18-fixtures-before-native19`. See `target/evidence/m1-20261014/native19-paired-content.json` for the actual paired result.

The earlier records below describe their historical generations.


Historical fixture production: ABI17, 2026-10-12. Original producer executions returned RC0; no guest was run. The paired equality covers the content corpus's 14 self artifacts and two source records. See [rebuild record](../native-provenance/rebuild-20261012-abi17.md).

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
not change. All 14 committed self files were independently rebuilt twice and compared byte for byte; `source-content.record` and `source-revision.record` also match exactly. The historical ABI17 commands, exits, tool versions, public key and no-guest scope are in [the ABI17 rebuild record](../native-provenance/rebuild-20261012-abi17.md); `../native-provenance/rebuild-20261007.md` records the historical ABI13 rebuild.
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

## Historical Native22 fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| answer.contract | 535 | `566f4200607385c97ac90e0c364d3db0cccfb0924af0d378eb7727cb5ce2966a` |
| consumer-no-sections.elf | 11251 | `fddb1daf81fd5e2b4c043a7f9b8abb30e6dd64b8355e0726aa7cba198c9b74b7` |
| consumer-no-sections.manifest | 1656 | `687f7d14c96f63f66e86565d4d9a1deace64fa94341a615b7fb5aa18d5f7ee20` |
| consumer.elf | 22160 | `e7849cb4f2ee1196646e22591fdb1c494c5cee8de2373bfc3089c6e6999a86a5` |
| consumer.entry-contract | 192 | `e9c4eb271d410bf5527f0ca6717592b2ae335b9656b8f7bd10276e8aa4722353` |
| consumer.manifest | 1656 | `faf6c6a5243abbfd7fea64c58ee3dc790cf84f9139d9b4f6fd96864f9998bb89` |
| provider1-no-sections.elf | 1356 | `d4b97b911eb19cd7bfbc54179dea9e6360a08988e743cc12f36bccb99b98dc74` |
| provider1-no-sections.manifest | 1128 | `5bc3f3b430ebdd511fd63397d272c99e1f8ac68af65894cf59ec75e37218218d` |
| provider1.elf | 2872 | `dab2ae6579235291d750f50e9ca41aa41f0aefd8e6616c60de5a026c7223e06a` |
| provider1.manifest | 1128 | `8ac26081074a7b2632f9e2cfe430d988ce3f1f70279272bfaf8104cf20ab5c3b` |
| provider2-no-sections.elf | 1356 | `b6f07d0f236e3a6075e5f015cd6ed29ee013d80900ed83bc71ccf26a64975474` |
| provider2-no-sections.manifest | 1128 | `8e458499e64d3cb87c60a927e8fdd965c99aa69acf031ca7a9eb01ded999d0ee` |
| provider2.elf | 2872 | `0160ce575f794ec2e8f7f686a5649c15acc897c17fe46cde0c81995ce69a0207` |
| provider2.manifest | 1128 | `4bf3cc769d4288ce04276b1d60d316226a9a3baff42c85c2dc970470ec795906` |
