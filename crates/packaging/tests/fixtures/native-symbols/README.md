# Native symbol/version ELF corpus

This fixture records dynamic ELF facts only. It is not a ScriptOS note, manifest,
signed object, provider admission result, or valid ordinary package.

Use a fresh scratch directory; the generator writes its seven outputs there and
does not overwrite the checked-in fixtures. The reproducible command is:

```text
PATH=/opt/homebrew/opt/llvm/bin:/opt/homebrew/bin:$PATH \
python3 build.py --scratch /tmp/scriptos-native-symbols-build
```

The generator uses Homebrew LLVM clang 22.1.8 with `--target=riscv64-unknown-elf`,
`-march=rv64imac -mabi=lp64`, and LLVM 22.1.8 `ld.lld`/`llvm-objcopy`. Every
link uses `-z now --hash-style=sysv --no-dynamic-linker --build-id=none
-z max-page-size=4096`. Symbol-count consumers must read `DT_HASH.nchain`.

`provider1.so` and `provider2.so` have the same SONAME `libanswer.so` and the
non-default versioned export `answer@SOS_TEST_1`; their implementations return 1
and 2 respectively. `consumer-versioned` links the versioned provider and has
`answer@SOS_TEST_1` undefined, a `libanswer.so` `DT_VERNEED` entry, and a
`R_RISCV_JUMP_SLOT`. `consumer-unversioned` links a scratch-only provider with
an unversioned `answer`; it intentionally has no `DT_VERNEED`, making it the
negative comparison. The three `.no-sections` files are positive samples made
with `llvm-objcopy --strip-sections`.

All seven ELF inputs are `ET_DYN` RV64IMAC/lp64 images with no `PT_INTERP`, no
build-id, and 4 KiB load alignment. They contain no ScriptOS notes or manifests.

| file | bytes | SHA-256 |
|---|---:|---|
| `provider1.so` | 2152 | `df82f36cb61ef3bb764f0f1ada515383aec6ec5131968374049c296721121814` |
| `provider2.so` | 2152 | `16442fbfd4515fafed6a1a76a4e685a752df5f7e6f0a3b666e1619345bc7d1b0` |
| `consumer-versioned` | 2560 | `2e266d7b2e72818e5ea3f309efeac717df04658935e4b0e3e857aec647992ff1` |
| `consumer-unversioned` | 2304 | `fbd9068de6d3534b0e10a215bd00d2beef04188ce8af972c9882d9960f3ba102` |
| `provider1.so.no-sections` | 948 | `a4d7b79b612d47d1589ce8a06f637f2e34ba08ecbf808f943fdf91390627b565` |
| `provider2.so.no-sections` | 948 | `04dd7707d708900389130c1b27c5e0806d4b6915b24c2fc2776bb6165f67a6ac` |
| `consumer-versioned.no-sections` | 1108 | `04a4d7c076802d14c2c4c0d1800b9e8c1725cd49bc1a3c35382dec9d61bcb520` |
