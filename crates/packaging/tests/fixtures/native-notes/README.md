# Native note carrier

Current fixture production: Native ABI 24, 2026-10-18. The original four producer commands were retained: two paired content builds, the closure build, and the independent notes build. The paired outputs cover fourteen self artifacts and three complete source records and must match byte for byte. Producer key use is confined to the original producers; this run records key metadata only.

The 83 public artifacts were installed from the original producer outputs with no header patch. Prior installed artifacts and all four prior READMEs are archived under `target/evidence/m1-20261018/ordinary-completion-delivery-design-v1/fixture-production-v1/fixture-before`. See the [Native24 completion custody evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-completion-custody.md). This corpus production alone does not certify machine resource budgets or full M1.

## Current Native24 fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| `carrier-no-sections.elf` | 1249 | `17819e53d24612c4167998bc5a51d903f494fe7626a37c963538a4bf64a5c08c` |
| `carrier.elf` | 2680 | `7684e5fcdc945c6d5bfa7c7e626875dc04dae291f5180823aca94db86e61f66f` |


Historical fixture production: Native ABI 23, 2026-10-18. The original content producer ran twice; fourteen self artifacts and all three complete source records matched byte for byte. The original closure producer and independent note generator also returned RC0. Real Homebrew LLVM 23.1.3 tools rebuilt the public corpus from source. Original producers alone consumed the existing external test provenance key, distinct from boot signing; no agent read or hashed private key bytes.

The 83 installed public artifacts match retained original outputs under `target/evidence/m1-20261018/ordinary-pm-progress-wire-design-v1/fixture-production-v3`. The previous public fixture files are archived there in `fixture-before`, with exact identities in `fixture-before.json`. See the [Native23 wire evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-active-reclaim-wire.md). No ELF or manifest header was patched. No Guest ran; public corpus production does not certify machine resource budgets or full M1.

## Historical Native23 fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| `carrier-no-sections.elf` | 1249 | `975509ba5079dea6529cdbcbeed201883fbd722dcdfaa9bb8cd7ab71b27a22c7` |
| `carrier.elf` | 2680 | `19d89e9e1a67f291fa4e3b01fb61fa8799af532bddffdf3112dc2f3bf18be21f` |


Historical fixture production: Native ABI 22, 2026-10-18. The original content producer ran twice; fourteen self artifacts and all three complete source records matched byte for byte. The original closure producer and independent note generator also returned RC0. Actual Homebrew LLVM 23.1.3 clang, ld.lld and llvm-objcopy rebuilt notes, manifests and detached provenance from source; no ELF or manifest header was patched. Original producers consumed an existing external test provenance key, distinct from boot signing; no agent read or hashed its private bytes.

The 83 Native22 fixture artifacts match retained original outputs under `target/evidence/m1-20261018/ordinary-pm-discover-wire-v1/fixture-production-v1`. All 96 prior public fixture files, including the original Native21 READMEs and generator, are retained in `fixture-before`. See the [Native22 implementation evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-discover-wire.md). No Guest ran; these fixtures do not certify thirteen-root machine resources or full M1.

Historical fixture production: Native ABI 21, 2026-10-18. The original content producer ran twice; fourteen self artifacts and all three complete source records matched byte for byte. The original closure producer and independent note generator also returned RC0. This rebuild used real Homebrew LLVM 23.1.3 clang, ld.lld and llvm-objcopy. Three obsolete Native20 integrated-assembler records were removed. ELF notes, manifests and detached provenance were regenerated from source; no ELF header was patched. The fresh external test provenance key was consumed only by the original producers and is absent from the public outputs.

The 83 Native21 fixture artifacts match their retained producer outputs under `target/evidence/m1-20261018/ordinary-pm-target-capability-v1/fixture-production-v3`. The prior 86 public artifacts are preserved under `fixture-before`. See the [Native21 implementation evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-target-capability.md) for production, paired equality, installation, machine catalog, failures and validation boundaries. No Guest ran. These fixtures do not certify thirteen-root production artifacts or full machine resource budgets.

Historical fixture production: Native ABI 20, 2026-10-17. The original content corpus producer ran twice in fresh `target/native20-fixtures-v2/content-a` and `content-b` directories. All fourteen self artifacts and all three complete source records (`source-content.record`, `source-revision.record`, and `rust-source-inputs.record`) matched byte for byte. The original closure producer and independent note-carrier generator also returned RC0. ELF, manifests and detached Ed25519 provenance were rebuilt from source without header patching or checker changes. The explicitly labeled Rust LLVM integrated assembler adapter is not clang; actual tool identities and commands remain in the records. External test provenance keys were consumed only by the original producers and are not included in the fixtures.

The 86 existing fixture artifacts were installed and verified against the producer outputs. Both disposable content `rust-build` trees were recorded and removed with retained outputs unchanged. Prior Native19 files remain archived under `target/evidence/m1-20261017/native20-hardcut/fixture-before`. Production, paired-equality, and installation receipts are `fixture-result.json`, `fixture-paired-content.json`, and `fixture-install-receipt.json` under `target/evidence/m1-20261017/native20-hardcut/fixture-v2`; cleanup is recorded there in `fixture-cargo-cleanup.json`. The earlier Native20 v1 producer outputs are retained, while v2 includes the final independent Shared wire goldens and SDK Reply-close source. No Guest ran. The new machine catalog, thirteen-root Native resource gates, and Guest behavior require separate validation.

Historical fixture production: ABI19, 2026-10-15, rebuilt with the original independent note-carrier generator and explicitly labeled Rust LLVM integrated assembler adapter (not clang), with no header patch or Guest execution. Prior Native18 files are archived in `target/evidence/m1-20261014/native18-fixtures-before-native19`. The earlier ABI17 corpus production and its paired equality for 14 self artifacts and two source records are retained in the [rebuild record](../native-provenance/rebuild-20261012-abi17.md).

These are real Rust LLVM integrated-assembler / rust-lld RV64 ET_DYN link outputs for the header/PT_NOTE stage.
The current KernelABIRevision is 23 and StartupDataRevision is 2. The independent literal in `build.py` was updated and both carriers were rebuilt by real LLVM tools. The deliberately opaque Requirement marker at byte offset 128 remains 32 bytes of `0x99`; it is not a canonical platform Requirement. The empty imports and service vector digests remain unchanged.
The historical 2026-10-14 service-requirements correction uses the canonical empty 24-byte `SOSSREQ1` table digest `ebbd52a281be4671003699a3b61e04637ea14c49e15d45aee21cca63868e61cd`, independently derived by the existing Shared encoder/parser and Native service digest function. The earlier producer accidentally used the unrelated 505-byte platform Requirement v4 digest. That correction rebuilt both carriers with the original LLVM producer; only that 32-byte note field changes. No guest was run.

They contain a single `ret`, deliberately opaque profile markers, and empty
imports/service requirements. They are not SDK applications, valid startup
implementations, promoted packages, or provider-closure evidence.

Rebuild in a fresh scratch directory with LLVM clang, ld.lld and llvm-objcopy on PATH:

```sh
python3 crates/packaging/tests/fixtures/native-notes/build.py target/native-notes-fixture
```

The historical 2026-10-07 ABI 13 rebuild used clang and llvm-objcopy from
`/opt/homebrew/opt/llvm/bin` and `ld.lld` from `/opt/homebrew/bin`; all are LLVM
23.1.1. No QEMU or guest execution was run for this rebuild.

`carrier.elf` is the linker output. `carrier-no-sections.elf` is the result of
`llvm-objcopy --strip-sections` before any object hash/signature. No custom OSABI
header patch is applied. Both retain the two standard PT_NOTE records; only the
first file retains section headers. Raw ObjectHash necessarily differs.

## Historical Native22 fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| carrier-no-sections.elf | 1249 | `579967b6179fd32a74eba2cea017a91c05af569f49caff8e925dfd0dae18b839` |
| carrier.elf | 2680 | `0c92a3ad0f21b70946c84f0f1925ed9e0c0efc9e15eb2480003547e93dae6947` |
