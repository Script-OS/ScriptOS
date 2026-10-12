# Native note carrier

Current fixture production: ABI17, 2026-10-12, including the independent service-digest correction below. The earlier ABI17 corpus production and its paired equality for 14 self artifacts and two source records are retained in the [rebuild record](../native-provenance/rebuild-20261012-abi17.md).

These are real LLVM 23.1.1 RV64 ET_DYN link outputs for the header/PT_NOTE stage.
The KernelABIRevision is 17 and StartupDataRevision is 2. This carrier was rebuilt on 2026-10-12 with the independent literal in `build.py`.
The service-requirements note now uses the canonical empty 24-byte `SOSSREQ1` table digest `ebbd52a281be4671003699a3b61e04637ea14c49e15d45aee21cca63868e61cd`, independently derived by the existing Shared encoder/parser and Native service digest function. The earlier producer accidentally used the unrelated 505-byte platform Requirement v4 digest. This correction rebuilds both carriers with the original LLVM producer; only that 32-byte note field changes. No guest was run.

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
| carrier-no-sections.elf | 1249 | `cf38b63a9d112a881ee7a5d416db37b769c52f7ca0b2d1c53c2f3ea079115c9a` |
| carrier.elf | 2680 | `90d2b6f7aa39d46969c758ca4c903c9e8abb7ef5b8dd05ba18d23e5305573973` |
