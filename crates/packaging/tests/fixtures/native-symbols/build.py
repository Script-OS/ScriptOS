#!/usr/bin/env python3
"""Rebuild the dynamic ELF symbol/version corpus into a chosen scratch directory."""
from pathlib import Path
import argparse
import shutil
import subprocess

CLANG = shutil.which("clang")
LLD = shutil.which("ld.lld")
OBJCOPY = shutil.which("llvm-objcopy")
TARGET = "riscv64-unknown-elf"
LDFLAGS = ["-z", "now", "--hash-style=sysv", "--no-dynamic-linker", "--build-id=none", "-z", "max-page-size=4096"]


def run(args, cwd):
    subprocess.run([str(arg) for arg in args], cwd=cwd, check=True)


def assemble(source, output, cwd):
    run([CLANG, "--target=" + TARGET, "-march=rv64imac", "-mabi=lp64", "-c", source, "-o", output], cwd)


def link_provider(object_file, output, cwd, versioned):
    args = [LLD, "-shared", "-soname", "libanswer.so", *LDFLAGS]
    if versioned:
        args.append("--version-script=" + str(cwd / "answer.map"))
    run([*args, object_file, "-o", output], cwd)


def link_consumer(object_file, output, cwd, provider_name):
    run([LLD, "-pie", "-e", "_start", *LDFLAGS, "-L", cwd, "-l:" + provider_name, object_file, "-o", output], cwd)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--scratch", type=Path, required=True)
    args = parser.parse_args()
    scratch = args.scratch.resolve()
    if not all((CLANG, LLD, OBJCOPY)):
        raise SystemExit("clang, ld.lld and llvm-objcopy must be available in PATH")
    scratch.mkdir(parents=True, exist_ok=False)
    (scratch / "provider1.S").write_text(".text\n.globl answer\n.type answer,@function\nanswer:\n  li a0,1\n  ret\n.symver answer,answer@SOS_TEST_1\n.size answer,.-answer\n")
    (scratch / "provider2.S").write_text(".text\n.globl answer\n.type answer,@function\nanswer:\n  li a0,2\n  ret\n.symver answer,answer@SOS_TEST_1\n.size answer,.-answer\n")
    (scratch / "provider-unversioned.S").write_text(".text\n.globl answer\n.type answer,@function\nanswer:\n  li a0,3\n  ret\n.size answer,.-answer\n")
    (scratch / "answer.map").write_text("SOS_TEST_1 { global: answer; local: *; };\n")
    (scratch / "consumer-versioned.S").write_text(".text\n.globl _start\n.type _start,@function\n_start:\n  call answer@plt\n  ret\n.symver answer,answer@SOS_TEST_1\n.size _start,.-_start\n")
    (scratch / "consumer-unversioned.S").write_text(".text\n.globl _start\n.type _start,@function\n_start:\n  call answer@plt\n  ret\n.size _start,.-_start\n")
    for stem in ("provider1", "provider2", "provider-unversioned", "consumer-versioned", "consumer-unversioned"):
        assemble(scratch / (stem + ".S"), scratch / (stem + ".o"), scratch)
    link_provider(scratch / "provider1.o", scratch / "libanswer-provider1.so", scratch, True)
    link_provider(scratch / "provider2.o", scratch / "libanswer-provider2.so", scratch, True)
    link_provider(scratch / "provider-unversioned.o", scratch / "libanswer-unversioned.so", scratch, False)
    shutil.copy2(scratch / "libanswer-provider1.so", scratch / "libanswer.so")
    link_consumer(scratch / "consumer-versioned.o", scratch / "consumer-versioned", scratch, "libanswer.so")
    shutil.copy2(scratch / "libanswer-unversioned.so", scratch / "libanswer.so")
    link_consumer(scratch / "consumer-unversioned.o", scratch / "consumer-unversioned", scratch, "libanswer.so")
    for name in ("provider1.so", "provider2.so", "consumer-versioned", "consumer-unversioned"):
        source = scratch / ({"provider1.so": "libanswer-provider1.so", "provider2.so": "libanswer-provider2.so"}.get(name, name))
        if source != scratch / name:
            shutil.copy2(source, scratch / name)
    for name, source_name in (("provider1.so.no-sections", "libanswer-provider1.so"), ("provider2.so.no-sections", "libanswer-provider2.so"), ("consumer-versioned.no-sections", "consumer-versioned")):
        run([OBJCOPY, "--strip-sections", scratch / source_name, scratch / name], scratch)


if __name__ == "__main__":
    main()
