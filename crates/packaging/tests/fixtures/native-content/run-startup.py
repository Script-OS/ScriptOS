#!/usr/bin/env python3
"""Run the native-content startup boundary in a tiny M-mode QEMU harness.

This is deliberately only an instruction/startup-data boundary check.  It does
not implement ELF loading, relocation, ScriptOS admission, VS/MM, or any
production hook.
"""
from pathlib import Path
import argparse
import os
import subprocess
import tempfile
import time
import shutil
import selectors

BASE = 0x81000000
PROVIDER1 = 0x82000000
STARTUP = 0x83000000
STACK = 0x84000000
PMP_TOP = 0x88000000
TIMEOUT = 8.0


def u32(data, off):
    return int.from_bytes(data[off:off + 4], "little")


def startup_variant(canonical, kind):
    data = bytearray(canonical)
    if kind == "canonical":
        return bytes(data)
    if kind == "bad-startup-reserved":
        data[26:28] = (1).to_bytes(2, "little")
    elif kind == "bad-argv":
        records = u32(data, 28)
        payload = u32(data, records)
        if payload >= len(data):
            raise ValueError("canonical StartupData has no argv payload")
        data[payload] = ord("!") if data[payload] != ord("!") else ord("?")
    elif kind == "bad-entry-contract":
        data[40] ^= 0x80
    elif kind == "old-startup-revision":
        data[8:10] = (1).to_bytes(2, "little")
    elif kind == "boot-provisioning":
        # Canonical assembler selector bytes are still forbidden at an ordinary entry.
        offset = len(data)
        binding = bytes([1]) * 32 + bytes([2]) * 32 + (146).to_bytes(8, "little") + bytes([3]) * 32
        data.extend(binding)
        data[16:20] = len(data).to_bytes(4, "little")
        data[120:124] = (2).to_bytes(4, "little")
        data[124:126] = offset.to_bytes(2, "little")
        data[126:128] = len(binding).to_bytes(2, "little")
    else:
        raise ValueError(f"unknown startup variant: {kind}")
    return bytes(data)


def asm_source(entry, startup_len, provider, startup_revision, expect_illegal,
               allow_ecall, return_after_exit, probe):
    entry_setup = (f"la t0, self_{probe}" if probe else f"li t0, {entry}")
    return f""".section .text
.option norelax
.globl _start
.type _start,@function
_start:
  # pmp0 supplies the lower TOR bound; pmp1 permits the 0x80000000..0x88000000 RAM.
  li t0, 0x20000000
  csrw pmpaddr0, t0
  li t0, 0x22000000
  csrw pmpaddr1, t0
  li t0, 0x0f00
  csrw pmpcfg0, t0
  la t0, trap_entry
  csrw mtvec, t0
  {entry_setup}
  csrw mepc, t0
  li sp, {STACK}
  li tp, 0
  li a0, {STARTUP}
  li a1, {startup_len}
  li a2, {startup_revision}
  li a3, 0
  li a4, 0
  li a5, 0
  li a6, 0
  li a7, 0
  csrr t0, mstatus
  li t1, -6145                 # ~(3 << 11), MPP=U
  and t0, t0, t1
  csrw mstatus, t0
  la t0, stage
  csrw mscratch, t0
  li ra, 0
  li gp, 0
  li s0, 0
  li s1, 0
  li s2, 0
  li s3, 0
  li s4, 0
  li s5, 0
  li s6, 0
  li s7, 0
  li s8, 0
  li s9, 0
  li s10, 0
  li s11, 0
  li t0, 0
  li t1, 0
  li t2, 0
  li t3, 0
  li t4, 0
  li t5, 0
  li t6, 0
  mret

.balign 4
trap_entry:
  csrrw t0, mscratch, t0
  sd t1, 8(t0)
  csrr t1, mscratch
  sd t1, 16(t0)
  csrw mscratch, t0
  csrr t0, mstatus
  srli t0, t0, 11
  andi t0, t0, 3
  bnez t0, fail               # every observed boundary must originate in U mode
  csrr t0, mcause
  li t1, 8                     # ecall from U
  beq t0, t1, trap_ecall
  li t1, 2                     # illegal instruction
  beq t0, t1, trap_illegal
  j fail

trap_ecall:
  li t1, 2                     # ProcessExitDeclare
  bne a7, t1, fail
  li t1, 2                     # ProcessExitDeclare request kind
  bne a0, t1, fail
  li t1, {provider}
  bne a1, t1, fail
  or t1, a2, a3
  or t1, t1, a4
  or t1, t1, a5
  or t1, t1, a6
  bnez t1, fail
  li t0, {1 if allow_ecall else 0}
  beqz t0, fail
  li t0, {BASE + 0x800}
  bne gp, t0, fail
  bnez tp, fail
  andi t0, sp, 15
  bnez t0, fail
  la t0, stage
  ld t1, 0(t0)
  bnez t1, fail
  li t1, 1
  sd t1, 0(t0)
  li t0, {1 if return_after_exit else 0}
  bnez t0, exit_return
  j pass

exit_return:
  li a0, 0
  li a1, 0
  li a2, 0
  li a3, 0
  csrr t0, mepc
  addi t0, t0, 4
  csrw mepc, t0
  la t0, stage
  ld t1, 8(t0)
  ld t0, 16(t0)
  mret

trap_illegal:
  la t0, stage
  ld t1, 0(t0)
  li t0, {1 if expect_illegal else 0}
  beqz t0, fail
  li t0, {1 if return_after_exit else 0}
  bnez t0, illegal_after_return
  bnez t1, fail
  j pass

illegal_after_return:
  li t0, 1
  beq t1, t0, pass
  j fail

pass:
  la a0, pass_text
  jal ra, puts
  j halt

fail:
  la a0, fail_text
  jal ra, puts
  j halt

puts:
  lbu t1, 0(a0)
  beqz t1, puts_done
  li t0, 0x10000000
puts_wait:
  lbu t2, 5(t0)
  andi t2, t2, 0x20
  beqz t2, puts_wait
  sb t1, 0(t0)
  addi a0, a0, 1
  j puts
puts_done:
  ret

halt:
  wfi
  j halt

self_bad_ecall:
  li a7, 2
  li a0, 7
  li a1, 99
  li a2, 0
  li a3, 0
  li a4, 0
  li a5, 0
  li a6, 0
  ecall

self_correct_ecall:
  li gp, {BASE + 0x800}
  li a7, 2
  li a0, 2
  li a1, {provider}
  li a2, 0
  li a3, 0
  li a4, 0
  li a5, 0
  li a6, 0
  ecall

self_illegal:
  .word 0

.section .rodata
pass_text: .asciz "SOS-HARNESS:PASS\\n"
fail_text: .asciz "SOS-HARNESS:FAIL\\n"
.section .data
.balign 8
stage: .dword 0
       .dword 0, 0           # preserve t1/t0 when simulating a returned call
"""


def run_case(out_dir, entry, provider, startup, startup_revision, name, expect_illegal=False,
             allow_ecall=True, return_after_exit=False, expect_pass=True, probe=None):
    with tempfile.TemporaryDirectory(prefix="scriptos-startup-") as tmp:
        tmp = Path(tmp)
        source = tmp / "harness.S"
        elf = tmp / "harness.elf"
        startup_file = tmp / "startup.bin"
        source.write_text(asm_source(entry, len(startup), provider, startup_revision,
                                    expect_illegal, allow_ecall, return_after_exit, probe))
        startup_file.write_bytes(startup)
        clang = shutil.which("clang")
        ld = shutil.which("ld.lld")
        qemu = shutil.which("qemu-system-riscv64")
        if not clang or not ld or not qemu:
            raise SystemExit("clang, ld.lld, and qemu-system-riscv64 are required")
        subprocess.run([clang, "--target=riscv64-unknown-elf", "-march=rv64imac",
                        "-mabi=lp64", "-c", source, "-o", tmp / "harness.o"],
                       check=True)
        subprocess.run([ld, "-Ttext=0x80000000", "-e", "_start", tmp / "harness.o",
                        "-o", elf], check=True)
        provider_image = out_dir / ("provider1.image" if provider == 1 else "provider2.image")
        cmd = [qemu, "-bios", "none", "-machine", "virt", "-nographic",
               "-m", "128M", "-smp", "1", "-kernel", elf,
               "-device", f"loader,file={out_dir / 'consumer.image'},addr=0x{BASE:x},force-raw=on",
               "-device", f"loader,file={provider_image},addr=0x{PROVIDER1:x},force-raw=on",
               "-device", f"loader,file={startup_file},addr=0x{STARTUP:x},force-raw=on"]
        proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        output = b""
        deadline = time.monotonic() + TIMEOUT
        selector = selectors.DefaultSelector()
        selector.register(proc.stdout, selectors.EVENT_READ)
        try:
            while time.monotonic() < deadline:
                events = selector.select(max(0, deadline - time.monotonic()))
                if not events:
                    break
                chunk = os.read(proc.stdout.fileno(), 4096)
                if not chunk:
                    break
                output += chunk
                if b"SOS-HARNESS:PASS\n" in output or b"SOS-HARNESS:FAIL\n" in output:
                    break
        finally:
            selector.close()
            if proc.poll() is None:
                proc.kill()
            proc.wait(timeout=2)
            proc.stdout.close()
        passed = b"SOS-HARNESS:PASS\n" in output
        failed = b"SOS-HARNESS:FAIL\n" in output
        if passed == failed or passed != expect_pass:
            raise RuntimeError(f"{name} unexpected result; QEMU output: {output!r}")
        print(f"{'PASS' if passed else 'EXPECTED-FAIL'} {name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out_dir", type=Path)
    args = parser.parse_args()
    out_dir = args.out_dir.resolve()
    required = ["consumer.image", "provider1.image", "provider2.image", "startup.bin",
                "consumer.entry"]
    missing = [name for name in required if not (out_dir / name).is_file()]
    if missing:
        raise SystemExit(f"missing materialized input(s): {', '.join(missing)}")
    entry = int((out_dir / "consumer.entry").read_text().strip(), 16)
    canonical = (out_dir / "startup.bin").read_bytes()
    revision = int.from_bytes(canonical[8:10], "little")
    if revision != 2:
        raise SystemExit("expected rebuilt Startup ABI revision 2 input")
    cases = [
        ("provider1", 1, "canonical", revision, False, True, False, True),
        ("provider2", 2, "canonical", revision, False, True, False, True),
        ("bad-revision", 1, "canonical", 1, True, False, False, True),
        ("old-startup-revision", 1, "old-startup-revision", revision, True, False, False, True),
        ("boot-provisioning", 1, "boot-provisioning", revision, True, False, False, True),
        ("bad-startup-reserved", 1, "bad-startup-reserved", revision, True, False, False, True),
        ("bad-argv", 1, "bad-argv", revision, True, False, False, True),
        ("bad-entry-contract", 1, "bad-entry-contract", revision, True, False, False, True),
        ("provider1-return", 1, "canonical", revision, True, True, True, True),
        ("provider2-return", 2, "canonical", revision, True, True, True, True),
        ("self-bad-ecall", 1, "canonical", revision, False, True, False, False, "bad_ecall"),
        ("self-correct-ecall-bad-input", 1, "bad-startup-reserved", revision, False, False,
         False, False, "correct_ecall"),
        ("self-illegal-return-config", 1, "canonical", revision, True, True, True, False,
         "illegal"),
    ]
    for (name, provider, variant, startup_revision, expect_illegal, allow_ecall,
         return_after_exit, expect_pass, *probe) in cases:
        startup = canonical if variant == "canonical" else startup_variant(canonical, variant)
        run_case(out_dir, entry, provider, startup, startup_revision, name,
                 expect_illegal, allow_ecall, return_after_exit, expect_pass,
                 probe[0] if probe else None)


if __name__ == "__main__":
    main()
