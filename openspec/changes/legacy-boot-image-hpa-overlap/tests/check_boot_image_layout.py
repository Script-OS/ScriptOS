#!/usr/bin/env python3
"""Check boot image placement from a kernel ELF and the flat service images."""

from __future__ import annotations

import argparse
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path


SLOT_SIZE = 0x20_0000
KERNEL_BIAS = 0x0200_0000
SERVICE_B_BIAS = 0x0040_0000
KERNEL_A_BASE = 0x8500_0000
KERNEL_B_BASE = 0x8700_0000
STACK_SIZE = 0x2_0000
RUNNER = Path(__file__).resolve().parents[4] / "crates/boot/run.sh"


@dataclass(frozen=True)
class Span:
    name: str
    start: int
    end: int

    def overlaps(self, other: "Span") -> bool:
        return self.start < other.end and other.start < self.end

    def __str__(self) -> str:
        return f"{self.name} [{self.start:#010x}, {self.end:#010x})"


def run_tool(tool: str, *args: str) -> str:
    try:
        result = subprocess.run([tool, *args], check=True, text=True, capture_output=True)
    except FileNotFoundError as exc:
        raise ValueError(f"required tool not found: {tool}") from exc
    except subprocess.CalledProcessError as exc:
        detail = exc.stderr.strip() or exc.stdout.strip()
        raise ValueError(f"{tool} failed for {args[-1]}: {detail}") from exc
    return result.stdout


def read_load_spans(readelf: str, elf: Path) -> list[Span]:
    output = run_tool(readelf, "-lW", str(elf))
    spans: list[Span] = []
    for line in output.splitlines():
        fields = line.split()
        if not fields or fields[0] != "LOAD" or len(fields) < 6:
            continue
        # readelf -lW: Type Offset VirtAddr PhysAddr FileSiz MemSiz ...
        paddr, memsz = int(fields[3], 16), int(fields[5], 16)
        if memsz:
            spans.append(Span(f"PT_LOAD#{len(spans)}", paddr, paddr + memsz))
    if not spans:
        raise ValueError(f"no non-empty PT_LOAD segments found in {elf}")
    return spans


def read_symbols(nm: str, elf: Path) -> dict[str, int]:
    output = run_tool(nm, "-n", str(elf))
    symbols: dict[str, int] = {}
    for line in output.splitlines():
        fields = line.split()
        if len(fields) >= 3 and fields[-1] in {"_bss_start", "_bss_end", "_stack_top"}:
            symbols[fields[-1]] = int(fields[0], 16)
    missing = {"_bss_start", "_bss_end", "_stack_top"} - symbols.keys()
    if missing:
        raise ValueError(f"{elf} is missing required symbols: {', '.join(sorted(missing))}")
    return symbols


def runner_service_hpas(runner: Path) -> dict[str, list[int]]:
    result: dict[str, list[int]] = {"MM": [], "IP": []}
    for line in runner.read_text().splitlines():
        match = re.search(r"-device loader,file=\S*/service-(mm|ipc-reg),addr=(0x[0-9a-fA-F]+)", line)
        if match:
            result["MM" if match[1] == "mm" else "IP"].append(int(match[2], 16))
    expected = {
        "MM": [0x8F60_0000, 0x8FA0_0000],
        "IP": [0x8F80_0000, 0x8FC0_0000],
    }
    if result != expected:
        raise ValueError(f"runner service HPA placement {result} differs from reserved A/B slots {expected}")
    return result


def check_layout(elf: Path, mm: Path, ip: Path, runner: Path, readelf: str, nm: str) -> list[str]:
    loads = read_load_spans(readelf, elf)
    symbols = read_symbols(nm, elf)
    bss_start, bss_end, stack_top = (symbols[name] for name in ("_bss_start", "_bss_end", "_stack_top"))
    if not bss_start < bss_end:
        raise ValueError(f"invalid BSS range: [{bss_start:#x}, {bss_end:#x})")
    if stack_top != bss_end or stack_top < STACK_SIZE:
        raise ValueError(f"expected _stack_top == _bss_end and a {STACK_SIZE:#x}-byte stack; got top={stack_top:#x}, bss_end={bss_end:#x}")
    if stack_top - STACK_SIZE < bss_start:
        raise ValueError("kernel stack starts before BSS clear range")

    bss = Span("kernel BSS clear", bss_start, bss_end)
    stack = Span("kernel stack", stack_top - STACK_SIZE, stack_top)
    footprint = [*loads, bss, stack]
    if min(span.start for span in loads) != KERNEL_A_BASE:
        raise ValueError(f"kernel ELF lowest PT_LOAD address is {min(span.start for span in loads):#x}; expected A base {KERNEL_A_BASE:#x}")

    image_sizes = {"MM": mm.stat().st_size, "IP": ip.stat().st_size}
    if any(size <= 0 for size in image_sizes.values()):
        raise ValueError("flat service images must be non-empty")
    if any(size > SLOT_SIZE for size in image_sizes.values()):
        oversize = ", ".join(f"{name}={size:#x}" for name, size in image_sizes.items() if size > SLOT_SIZE)
        raise ValueError(f"service image exceeds its fixed 2 MiB slot: {oversize}")
    loader_hpas = runner_service_hpas(runner)

    service_ranges: list[Span] = []
    for workspace, index in (("A", 0), ("B", 1)):
        for service, slot_index in (("MM", 0), ("IP", 1)):
            size = image_sizes[service]
            gpa = 0x8F60_0000 + slot_index * SLOT_SIZE
            hpa = loader_hpas[service][index]
            if hpa != gpa + (SERVICE_B_BIAS if workspace == "B" else 0):
                raise ValueError(f"{workspace}/{service} loader HPA does not match its GPA translation")
            service_ranges.append(Span(f"{workspace}/{service} GPA", gpa, gpa + size))
            service_ranges.append(Span(f"{workspace}/{service} HPA", hpa, hpa + size))

    fixed = [
        Span("A kernel pool", 0x8560_0000, 0x8620_0000),
        Span("A other fixed images", 0x8620_0000, 0x8700_0000),
        Span("B kernel pool", 0x8760_0000, 0x8820_0000),
        Span("B other fixed images", 0x8820_0000, 0x8900_0000),
    ]

    messages: list[str] = []
    for workspace, delta, expected_base in (("A", 0, KERNEL_A_BASE), ("B", KERNEL_BIAS, KERNEL_B_BASE)):
        translated = [Span(f"{workspace}/{span.name}", span.start + delta, span.end + delta) for span in footprint]
        if min(span.start for span in translated) != expected_base:
            raise ValueError(f"{workspace} kernel footprint does not start at expected base {expected_base:#x}")
        for span in translated:
            for region in fixed:
                if span.overlaps(region):
                    raise ValueError(f"overlap: {span} intersects {region}")
            for service_span in service_ranges:
                # GPA values are not physical destinations. HPA spans express the
                # actual loader writes for each workspace.
                if "HPA" in service_span.name and span.overlaps(service_span):
                    raise ValueError(f"overlap: {span} intersects {service_span}")
        end = max(span.end for span in translated)
        messages.append(f"{workspace} kernel footprint: [{min(s.start for s in translated):#010x}, {end:#010x})")

    messages.append(f"A/MM HPA: [0x8f600000, {0x8F60_0000 + image_sizes['MM']:#010x}) ({image_sizes['MM']:#x} bytes)")
    messages.append(f"A/IP HPA: [0x8f800000, {0x8F80_0000 + image_sizes['IP']:#010x}) ({image_sizes['IP']:#x} bytes)")
    messages.append(f"B/MM HPA: [0x8fa00000, {0x8FA0_0000 + image_sizes['MM']:#010x}) ({image_sizes['MM']:#x} bytes)")
    messages.append(f"B/IP HPA: [0x8fc00000, {0x8FC0_0000 + image_sizes['IP']:#010x}) ({image_sizes['IP']:#x} bytes)")
    messages.append(f"BSS clear: [{bss.start:#010x}, {bss.end:#010x}); _stack_top={stack_top:#010x}")
    return messages


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kernel_elf", type=Path)
    parser.add_argument("mm_flat", type=Path)
    parser.add_argument("ip_flat", type=Path)
    parser.add_argument("--runner", type=Path, default=RUNNER)
    parser.add_argument("--readelf", default=shutil.which("riscv64-elf-readelf") or shutil.which("llvm-readelf") or "readelf")
    parser.add_argument("--nm", default=shutil.which("riscv64-elf-nm") or "nm")
    args = parser.parse_args()
    for path in (args.kernel_elf, args.mm_flat, args.ip_flat, args.runner):
        if not path.is_file():
            parser.error(f"input file does not exist: {path}")
    try:
        lines = check_layout(args.kernel_elf, args.mm_flat, args.ip_flat, args.runner, args.readelf, args.nm)
    except (OSError, ValueError) as exc:
        print(f"FAIL: {exc}", file=sys.stderr)
        return 1
    print("PASS: boot image layout is clear")
    for line in lines:
        print(f"  {line}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
