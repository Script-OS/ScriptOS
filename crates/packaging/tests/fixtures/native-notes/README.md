# Native note carrier

These are real LLVM 23.1.1 RV64 ET_DYN link outputs for the header/PT_NOTE stage.
The KernelABIRevision is 11 and StartupDataRevision is 2.
They contain a single `ret`, deliberately opaque profile markers, and empty
imports/service requirements. They are not SDK applications, valid startup
implementations, promoted packages, or provider-closure evidence.

Rebuild in a fresh scratch directory with LLVM clang, ld.lld and llvm-objcopy on PATH:

```sh
python3 crates/packaging/tests/fixtures/native-notes/build.py target/native-notes-fixture
```

The 2026-10-05 rebuild used clang and llvm-objcopy from
`/opt/homebrew/opt/llvm/bin` and `ld.lld` from `/opt/homebrew/bin`; all are LLVM
23.1.1. No QEMU or guest execution was run for this rebuild.

`carrier.elf` is the linker output. `carrier-no-sections.elf` is the result of
`llvm-objcopy --strip-sections` before any object hash/signature. No custom OSABI
header patch is applied. Both retain the two standard PT_NOTE records; only the
first file retains section headers. Raw ObjectHash necessarily differs.

| File | Bytes | SHA256 |
| --- | ---: | --- |
| carrier.elf | 2680 | `a7692185c1078d0752aa4963042c851bbdcfd1474096133ebe7ea33fcd6af7df` |
| carrier-no-sections.elf | 1249 | `03e194ad7d9844514149e7b7a043bbbb0daa715b9b3414e3906c910baab415d8` |

The generator independently writes the descriptor layout. Its two fixed empty
digest vectors are checked by the host reader against the shared BLAKE3 codec.
See `docs/interfaces/storage-formats/native-notes-v1.0.md` for the wire contract.
