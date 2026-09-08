#!/usr/bin/env python3
"""Build the three-relocation RV64 PIE corpus into a fresh scratch directory."""
from pathlib import Path
import argparse
import shutil
import subprocess

ROOT = Path(__file__).resolve().parent
CLANG = shutil.which("clang")
LLD = shutil.which("ld.lld")
OBJCOPY = shutil.which("llvm-objcopy")
PROVIDER = ROOT.parent / "native-symbols" / "provider1.so"


def run(args, cwd):
    subprocess.run([str(arg) for arg in args], cwd=cwd, check=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--scratch", type=Path, required=True)
    args = parser.parse_args()
    scratch = args.scratch.resolve()
    if scratch.exists():
        raise SystemExit(f"scratch already exists: {scratch}")
    if not all((CLANG, LLD, OBJCOPY)):
        raise SystemExit("clang, ld.lld and llvm-objcopy must be available in PATH")
    scratch.mkdir(parents=True)
    (scratch / "consumer.S").write_text(""".text
.globl _start
.type _start,@function
_start:
  call answer@plt
  ret
.size _start,.-_start
.symver answer,answer@SOS_TEST_1

.data
.p2align 3
.globl exported_answer_pointer
.type exported_answer_pointer,@object
exported_answer_pointer:
  .quad answer
.size exported_answer_pointer,.-exported_answer_pointer

.hidden local_data
.type local_data,@object
local_data:
  .quad 0x1122334455667788
.size local_data,8
.quad local_data

.globl writable_data
.type writable_data,@object
writable_data:
  .quad 0x8877665544332211
.size writable_data,8

.bss
.p2align 3
.globl zero_data
.type zero_data,@object
zero_data:
  .zero 16
.size zero_data,16
""")
    run([CLANG, "--target=riscv64-unknown-elf", "-march=rv64imac", "-mabi=lp64", "-c", scratch / "consumer.S", "-o", scratch / "consumer.o"], scratch)
    run([LLD, "-pie", "-e", "_start", "-z", "now", "-z", "relro", "--hash-style=sysv", "--no-dynamic-linker", "--build-id=none", "-z", "max-page-size=4096", "--no-as-needed", PROVIDER, scratch / "consumer.o", "-o", scratch / "consumer-relocs.elf"], scratch)
    run([OBJCOPY, "--strip-sections", scratch / "consumer-relocs.elf", scratch / "consumer-relocs.no-sections.elf"], scratch)


if __name__ == "__main__":
    main()
