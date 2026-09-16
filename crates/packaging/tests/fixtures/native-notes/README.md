# Native note carrier

These are real LLVM 22.1.8 RV64 ET_DYN link outputs for the header/PT_NOTE stage.
The KernelABIRevision is 10 and StartupDataRevision is 2.
They contain a single `ret`, deliberately opaque profile markers, and empty
imports/service requirements. They are not SDK applications, valid startup
implementations, promoted packages, or provider-closure evidence.

Rebuild in a scratch directory with LLVM clang, ld.lld and llvm-objcopy on PATH:

```sh
python3 crates/packaging/tests/fixtures/native-notes/build.py target/native-notes-fixture
```

`carrier.elf` is the linker output. `carrier-no-sections.elf` is the result of
`llvm-objcopy --strip-sections` before any object hash/signature. No custom OSABI
header patch is applied. Both retain the two standard PT_NOTE records; only the
first file retains section headers. Raw ObjectHash necessarily differs.

| File | Bytes | SHA256 |
| --- | ---: | --- |
| carrier.elf | 2600 | 30c4efea2611da9d55b1f51c0985d8017ba879b6a44d11d574b7de801a920870 |
| carrier-no-sections.elf | 1249 | ed21683528d63c9dada8da762e8b46ef999ecdbcf1e66ef1ff6dc3d8e97dfcc5 |

The generator independently writes the descriptor layout. Its two fixed empty
digest vectors are checked by the host reader against the shared BLAKE3 codec.
See `docs/interfaces/storage-formats/native-notes-v1.0.md` for the wire contract.
