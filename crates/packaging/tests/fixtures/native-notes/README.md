# Native note carrier

Current fixture production: ABI19, 2026-10-15, rebuilt with the original independent note-carrier generator and explicitly labeled Rust LLVM integrated assembler adapter (not clang), with no header patch or Guest execution. Prior Native18 files are archived in `target/evidence/m1-20261014/native18-fixtures-before-native19`. The earlier ABI17 corpus production and its paired equality for 14 self artifacts and two source records are retained in the [rebuild record](../native-provenance/rebuild-20261012-abi17.md).

These are real Rust LLVM integrated-assembler / rust-lld RV64 ET_DYN link outputs for the header/PT_NOTE stage.
The KernelABIRevision is 19 and StartupDataRevision is 2. This carrier was rebuilt on 2026-10-15 with the independent literal in `build.py`.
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
| carrier-no-sections.elf | 1251 | `d370206b872f7f4fbe338be2d0b25da062d866b95cebf17337015696a6a000c1` |
| carrier.elf | 2816 | `0c8e75405bdea54d40edc879f9b67cf4ee4ab15d228c9efd400c78d3cf748435` |
