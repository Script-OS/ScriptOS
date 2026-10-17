# Native note carrier

Current fixture production: Native ABI 20, 2026-10-17. The original content corpus producer ran twice in fresh `target/native20-fixtures-v2/content-a` and `content-b` directories. All fourteen self artifacts and all three complete source records (`source-content.record`, `source-revision.record`, and `rust-source-inputs.record`) matched byte for byte. The original closure producer and independent note-carrier generator also returned RC0. ELF, manifests and detached Ed25519 provenance were rebuilt from source without header patching or checker changes. The explicitly labeled Rust LLVM integrated assembler adapter is not clang; actual tool identities and commands remain in the records. External test provenance keys were consumed only by the original producers and are not included in the fixtures.

The 86 existing fixture artifacts were installed and verified against the producer outputs. Both disposable content `rust-build` trees were recorded and removed with retained outputs unchanged. Prior Native19 files remain archived under `target/evidence/m1-20261017/native20-hardcut/fixture-before`. Production, paired-equality, and installation receipts are `fixture-result.json`, `fixture-paired-content.json`, and `fixture-install-receipt.json` under `target/evidence/m1-20261017/native20-hardcut/fixture-v2`; cleanup is recorded there in `fixture-cargo-cleanup.json`. The earlier Native20 v1 producer outputs are retained, while v2 includes the final independent Shared wire goldens and SDK Reply-close source. No Guest ran. The new machine catalog, thirteen-root Native resource gates, and Guest behavior require separate validation.

Historical fixture production: ABI19, 2026-10-15, rebuilt with the original independent note-carrier generator and explicitly labeled Rust LLVM integrated assembler adapter (not clang), with no header patch or Guest execution. Prior Native18 files are archived in `target/evidence/m1-20261014/native18-fixtures-before-native19`. The earlier ABI17 corpus production and its paired equality for 14 self artifacts and two source records are retained in the [rebuild record](../native-provenance/rebuild-20261012-abi17.md).

These are real Rust LLVM integrated-assembler / rust-lld RV64 ET_DYN link outputs for the header/PT_NOTE stage.
The current KernelABIRevision is 20 and StartupDataRevision is 2. The carrier was rebuilt on 2026-10-17 with the independent literal in `build.py`. This Native20 note update changes only the KernelABIRevision major: the deliberately opaque Requirement marker at byte offset 128 remains 32 bytes of `0x99`; it is not a new canonical platform Requirement. The imports digest at offset 192 remains `e55812ebbbc1019d40bbbe0b2f13b331dca47b45c2a04c684bd5749fb0887684`, binding the actual empty imports vector.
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

## Current fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| carrier-no-sections.elf | 1251 | `6e6ef4f44e1a96701500fb74e111df3f1a8915bafa996b11368124385bd5d9a9` |
| carrier.elf | 2816 | `6d9bfe69687f389b104a3f7d31eabbeae4a7359e1105154d4a24ebe820af21d5` |
| integrated-assembler.record | 1573 | `effc8802de66bbe22d9d15bb570ce50afd0440362ffd5109757a578346e9413f` |
