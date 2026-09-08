# Native relocation fixture

This directory contains a real RV64 little-endian PIE used to exercise the
three relocation forms needed by the native loader preflight. It is a dynamic
ELF fact fixture only: it has no ScriptOS note, package manifest, signature, or
user-runtime contract.

`build.py` generates the fixture from an existing
[`native-symbols/provider1.so`](../native-symbols/provider1.so). The provider
exports `answer@SOS_TEST_1` from `libanswer.so`; the consumer binds that
version explicitly and calls it through the PLT. The generator requires a
fresh `--scratch` output directory (both outputs remain there) and refuses to reuse an existing directory, so a
failed or stale build cannot be mistaken for a new golden.

The tested toolchain is Apple Homebrew LLVM 22.1.8:

```text
/opt/homebrew/opt/llvm/bin/clang --version
/opt/homebrew/bin/ld.lld --version
```

The assembly is compiled for `riscv64-unknown-elf`, `rv64imac`, `lp64`. The
link uses `-pie -z now -z relro --hash-style=sysv --no-dynamic-linker
--build-id=none -z max-page-size=4096`. `consumer-relocs.no-sections.elf` is
the same linked image after `llvm-objcopy --strip-sections`; its program
headers and dynamic relocation payload remain available to a program-header
only reader.

## Relocation facts

The following is the exact output shape from `llvm-readelf -r` on
`consumer-relocs.elf`. Every RISC-V RELA record is 24 bytes (`DT_RELAENT=24`):

| target | offset | type | symbol | addend | placement |
| --- | ---: | --- | --- | ---: | --- |
| `.data` `.quad answer` | `0x34b8` | `R_RISCV_64` | `answer@SOS_TEST_1` | `0` | writable segment, outside `GNU_RELRO` |
| `.data` `.quad local_data` | `0x34c8` | `R_RISCV_RELATIVE` | symbol index 0 | `0x34c0` | writable segment, outside `GNU_RELRO` |
| `.got.plt` PLT entry | `0x24b0` | `R_RISCV_JUMP_SLOT` | `answer@SOS_TEST_1` | `0` | `GNU_RELRO` |

The dynamic table reports `.rela.dyn` at `0x2c8`, size `48` (two records),
`.rela.plt` at `0x2f8`, size `24` (one record), and `DT_RELACOUNT=1`.
The SysV `.hash` header is the exact little-endian pair
`nbucket=2, nchain=2`; the dynamic `DT_HASH` value is `0x28c`. This gives a
small but real hash table whose `nchain` is available to a loader that derives
the dynamic-symbol count from SysV hash metadata.

The image has no `PT_INTERP`. Its four load segments are:

```text
R   off=0x000000 vaddr=0x0000 filesz=0x310 memsz=0x310 align=0x1000
R E off=0x000310 vaddr=0x1310 filesz=0x040 memsz=0x040 align=0x1000
RW  off=0x000350 vaddr=0x2350 filesz=0x168 memsz=0xcb0 align=0x1000
RW  off=0x0004b8 vaddr=0x34b8 filesz=0x020 memsz=0x030 align=0x1000
```

`GNU_RELRO.p_filesz` covers `0x2350..0x24b8`; its full `p_memsz` range
is `0x2350..0x3000`, including zero-fill padding. The final protected page is
`0x2000..0x3000`, including the GOT/PLT target at `0x24b0`. The `.data` target records at `0x34b8` and `0x34c8` are
in the separate writable segment after that range. The final segment has a
16-byte `.bss` tail (`memsz-filesz=0x10`). `GNU_STACK` is `RW` and non-
executable; there is no TLS segment.

## Golden files

```text
consumer-relocs.elf             3192 bytes
consumer-relocs.no-sections.elf 1316 bytes
```

SHA-256:

```text
96da7affb2e6213918a618ae8c6d5361eddf7d573df3e23154744980b20d7d66  consumer-relocs.elf
e2f47480997f78e719be33a7522e7fe5cc23cb8d9f92912c89e6027e4ff6beee  consumer-relocs.no-sections.elf
```

The goldens are checked in as binary test inputs. Regeneration is explicit and
local; it does not run QEMU or modify any ScriptOS runtime code.
