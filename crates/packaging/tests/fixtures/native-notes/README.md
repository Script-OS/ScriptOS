# Native note carrier

Current fixture production: ABI15, 2026-10-11. Original producer executions returned RC0; no guest was run. The paired equality covers the content corpus's 14 self artifacts and two source records. See [rebuild record](../native-provenance/rebuild-20261011.md).

These are real LLVM 23.1.1 RV64 ET_DYN link outputs for the header/PT_NOTE stage.
The KernelABIRevision is 15 and StartupDataRevision is 2. This carrier was rebuilt on 2026-10-11 with the independent literal in `build.py`.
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
| carrier-no-sections.elf | 1249 | `bff7305740addd79979da1c4263ba9e4826eb5265b7f32aa41f5991d7bb3e3db` |
| carrier.elf | 2680 | `99e95d9c6917e1ea1b49b8dd99d316745790ec6e21bc5b5338dfda79d32e5429` |
