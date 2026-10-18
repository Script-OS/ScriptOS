#!/usr/bin/env python3
"""Independent LLVM-linked note carrier; NOT a promoted Native application.

Usage: build.py OUTPUT_DIRECTORY
Needs clang, ld.lld and llvm-objcopy in PATH. Hash constants are the canonical
empty imports/service vectors, independently recomputed by the Rust tests.
No header patching, SDK, system service, signing key, or target execution.
"""
import pathlib
import shutil
import struct
import subprocess
import sys


def main():
    output = pathlib.Path(sys.argv[1]).resolve()
    output.mkdir(parents=True, exist_ok=True)
    tools = {name: shutil.which(name) for name in ("clang", "ld.lld", "llvm-objcopy")}
    if not all(tools.values()):
        raise SystemExit("clang, ld.lld and llvm-objcopy must be available in PATH")
    imports = (
        b"SOSNIMP1" + struct.pack("<HHIIHH", 1, 24, 48, 0, 4, 0)
        + b"SOSCREQ1" + struct.pack("<HHIIHH", 1, 24, 24, 0, 160, 0)
    )
    abi = bytearray(256)
    abi[:8] = b"SOSNABI1"
    struct.pack_into("<HHBBH", abi, 8, 1, 256, 3, 1, 0)
    abi[16:48] = b"\x55" * 32
    abi[56:72] = b"\x66" * 16
    struct.pack_into("<IHH", abi, 72, 24, 1, 2)
    abi[80:96] = b"\x77" * 16
    abi[96:128] = b"\x88" * 32
    abi[128:160] = b"\x99" * 32
    abi[160:192] = b"\xaa" * 32
    abi[192:224] = bytes.fromhex("e55812ebbbc1019d40bbbe0b2f13b331dca47b45c2a04c684bd5749fb0887684")
    abi[224:256] = bytes.fromhex("ebbd52a281be4671003699a3b61e04637ea14c49e15d45aee21cca63868e61cd")
    (output / "abi.bin").write_bytes(abi)
    (output / "imports.bin").write_bytes(imports)
    (output / "carrier.S").write_text('''
.section .text,"ax",@progbits
.globl _start
.type _start,@function
_start:
  ret
.size _start, .-_start
.section .note.scriptos.abi,"a",@note
.balign 4
.long 9, 256, 1
.asciz "ScriptOS"
.balign 4
.incbin "abi.bin"
.section .note.scriptos.imports,"a",@note
.balign 4
.long 9, 48, 2
.asciz "ScriptOS"
.balign 4
.incbin "imports.bin"
.section .note.GNU-stack,"",@progbits
''')
    subprocess.run([
        tools["clang"], "--target=riscv64-unknown-elf", "-march=rv64imac_zicsr_zifencei",
        "-mabi=lp64", "-c", "carrier.S", "-o", "carrier.o",
    ], cwd=output, check=True)
    subprocess.run([
        tools["ld.lld"], "-m", "elf64lriscv", "-pie", "--no-dynamic-linker",
        "--build-id=none", "-z", "now", "-z", "noexecstack", "-z", "max-page-size=4096",
        "-e", "_start", "carrier.o", "-o", "carrier.elf",
    ], cwd=output, check=True)
    subprocess.run([
        tools["llvm-objcopy"], "--strip-sections", "carrier.elf", "carrier-no-sections.elf",
    ], cwd=output, check=True)
    for name in ("carrier.elf", "carrier-no-sections.elf"):
        raw = (output / name).read_bytes()
        assert raw[:9] == b"\x7fELF\x02\x01\x01\x00\x00"
        assert struct.unpack_from("<HH", raw, 16) == (3, 243)
        assert struct.unpack_from("<I", raw, 48)[0] == 1


if __name__ == "__main__":
    main()
