#!/usr/bin/env python3
"""Prove the decision hart's 128 KiB HS stack on the canonical ELF.

Assembly has no LLVM stack metadata. Its exact, relocation-normalized instruction
contract is checked before assigning zero frames or composing the saved HS stack
with the trap handler. Rust, core and compiler_builtins must carry metadata.
"""
import argparse
from pathlib import Path
import re
import subprocess

ASSEMBLY = (
    "_start", "_enter_formal_boot_kernel", "_boot_kernel_trap_entry",
    "_formal_boot_kernel_fail", "_restore_formal_boot_kernel", "_formal_bootstrap_trap",
)


def hs_hash_recursion_bound(bundle_source, m1_source):
    """Bound SerialJoin's active frames for every admitted Hasher.update input.

    The pinned BLAKE3 update chooses a power-of-two subtree no larger than its
    input, then alignment may only shrink it. Portable recursion halves that
    subtree to one 1024-byte chunk. Count its root and leaf frames conservatively;
    do not depend on the M1 digest prefix further reducing the actual subtree.
    """
    declarations = (
        "pub const MAX_BOOT_BUNDLE_BYTES: usize = 64 * 1024 * 1024;",
        "pub const M1_BOOT_SOURCE_HEADER_BLOCK_BYTES: usize = 4096;",
        "pub const MAX_M1_BOOT_SOURCE_BYTES: u64 =\n"
        "    (MAX_BOOT_BUNDLE_BYTES as u64) * 2 + (M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64 * 2 - 1);",
    )
    if declarations[0] not in bundle_source.splitlines() or any(
            declaration not in m1_source for declaration in declarations[1:]):
        raise ValueError("HS hash proof no longer matches its closed input domain")
    maximum_update_bytes = 2 * (64 * 1024 * 1024) + (4096 * 2 - 1)
    return (maximum_update_bytes // 1024).bit_length()


def read_symbols(text):
    symbols = {}
    for line in text.splitlines():
        fields = line.split()
        if len(fields) >= 8 and fields[0][:-1].isdigit() and fields[0].endswith(":"):
            record = (int(fields[1], 16), int(fields[2]), fields[3])
            name = fields[-1]
            if name.startswith(("$x", "$d", ".L")) or fields[3] == "FILE":
                continue  # ELF mapping symbols may repeat at instruction/data boundaries.
            if name in symbols and symbols[name] != record and not (
                    name not in ASSEMBLY and record[2] == symbols[name][2] == "FUNC"):
                raise ValueError(f"ambiguous ELF symbol: {name}")
            symbols[name] = record
    return symbols


def read_instructions(text):
    result = {}
    for line in text.splitlines():
        match = re.match(r"\s*([0-9a-fA-F]+):\s+(\S+)\s*(.*?)\s*$", line)
        if match:
            pc, op, args = match.groups()
            args = re.split(r"[<#]", args)[0]
            result[int(pc, 16)] = (op, re.sub(r"\s+", "", args))
    return result


def assembly_contract(symbols, instructions):
    """Resolve instruction operands, never objdump's decorative symbol comments."""
    addresses = {}
    for name in (*ASSEMBLY, "_stack_top", "__global_pointer$", "_bss_start", "_bss_end",
                 "rust_main", "boot_kernel_trap_handle", "formal_bootstrap_trap"):
        addresses[symbols[name][0]] = name

    def target(address, name):
        if address in addresses:
            return addresses[address]
        start, size, _ = symbols[name]
        if start <= address < start + size:
            return f"{name}+{address - start}"
        raise ValueError(f"unaccounted assembly target {address:#x} in {name}")

    lines = []
    for name in ASSEMBLY:
        start, size, kind = symbols[name]
        if kind != "FUNC" or size <= 0:
            raise ValueError(f"missing assembly function extent: {name}")
        body = [(pc, *instruction) for pc, instruction in sorted(instructions.items())
                if start <= pc < start + size]
        if not body or body[0][0] != start:
            raise ValueError(f"missing assembly instructions: {name}")
        lines.append(f"[{name}]")
        i = 0
        while i < len(body):
            pc, op, args = body[i]
            operands = args.split(",")
            if op == "auipc":
                reg, upper = operands
                upper = int(upper)
                if upper >= 524288:
                    upper -= 1048576
                if i + 1 == len(body) or body[i + 1][0] != pc + 4:
                    raise ValueError(f"unpaired assembly AUIPC: {name}")
                _, next_op, next_args = body[i + 1]
                add = re.fullmatch(rf"{reg},{reg},(-?\d+)", next_args)
                call = re.fullmatch(rf"(ra|zero),(-?\d+)\({reg}\)", next_args)
                if next_op == "addi" and add:
                    lines.append(f"address {reg},{target(pc + upper * 4096 + int(add[1]), name)}")
                elif next_op == "jalr" and call:
                    address = (pc + upper * 4096 + int(call[2])) & ~1
                    lines.append(f"jal {call[1]},{target(address, name)}")
                else:
                    raise ValueError(f"unexpected assembly AUIPC pair: {name}")
                i += 2
                continue
            if op in ("jal", "c.j", "beq", "bne", "blt", "bge", "bltu", "bgeu", "c.beqz", "c.bnez"):
                operands[-1] = target(int(operands[-1], 16), name)
                args = ",".join(operands)
            if op == "c.j":
                # Linker relaxation may compress an unconditional jump. Both encodings write
                # x0, preserve sp/ra and must still resolve to the exact audited target.
                op, args = "jal", f"zero,{args}"
            lines.append(f"{op} {args}".rstrip())
            i += 1
    return "\n".join(lines) + "\n"


def run(args):
    script_dir = Path(__file__).resolve().parent
    output = Path(args.output)
    output.mkdir(parents=True, exist_ok=True)

    def capture(command):
        return subprocess.check_output(command, text=True)

    symbol_text = capture([args.readelf, "-sW", args.elf])
    symbols = read_symbols(symbol_text)
    sizes = capture([args.readelf, "--stack-sizes", args.elf])
    disassembly = capture([args.objdump, "-d", "--no-show-raw-insn", "--no-print-imm-hex",
                           "-M", "no-aliases", args.elf])
    capacity = symbols["_stack_top"][0] - symbols["_stack_bottom"][0]
    if capacity != 131072:
        raise ValueError("formal decision-hart HS stack must remain 128 KiB")
    contract = assembly_contract(symbols, read_instructions(disassembly))
    (output / "assembly.actual").write_text(contract)
    if contract != (script_dir / "formal-hs-stack-assembly.txt").read_text():
        raise ValueError(f"HS assembly stack contract changed; inspect {output / 'assembly.actual'}")
    entry = contract.split("[_enter_formal_boot_kernel]\n", 1)[1].split("\n[", 1)[0]
    if "address t1,_stack_top\nsd t1,344(a0)" not in entry:
        raise ValueError("formal guest trap continuation must use the full HS stack")
    functions = []
    for line in symbol_text.splitlines():
        fields = line.split()
        if len(fields) >= 8 and fields[3] == "FUNC":
            functions.append(f"FUNC\t{fields[-1]}\t{fields[1]}\t{int(fields[2])}")
    (output / "functions.in").write_text("\n".join(functions) + "\n")
    (output / "boot.objdump").write_text(disassembly)
    (output / "stack-sizes.txt").write_text(sizes)
    edges = capture(["awk", "-f", str(script_dir / "formal-call-graph.awk"),
                     str(output / "functions.in"), str(output / "boot.objdump")])
    graph = functions[:]
    for line in sizes.splitlines():
        fields = line.split(maxsplit=1)
        if len(fields) == 2 and fields[0].isdigit():
            graph.extend(f"SIZE\t{name.strip()}\t{fields[0]}" for name in fields[1].split(","))
    graph.extend(f"SIZE\t{name}\t0" for name in ASSEMBLY)
    # HS also hashes the whole immutable two-bundle parent; SoS sees only a local bundle.
    source = (script_dir.parent / "shared/src/boot_bundle.rs").read_text()
    m1_source = (script_dir.parent / "shared/src/m1_boot_source.rs").read_text()
    hash_bound = hs_hash_recursion_bound(source, m1_source)
    for pattern, declaration, bound in (
        (r"6blake321compress_subtree_wide.*10SerialJoin", "pub const MAX_BOOT_BUNDLE_BYTES: usize = 64 * 1024 * 1024;", hash_bound),
        (r"6shared11boot_bundle10visit_root$", "pub const MAX_BOOT_ROOTS: usize = 16;", 16),
    ):
        matches = [name for name in symbols if re.search(pattern, name)]
        if len(matches) != 1 or declaration not in source.splitlines():
            raise ValueError("HS recursion proof no longer matches its closed input domain")
        graph.append(f"RECURSION_BOUND\t{matches[0]}\t{bound}")
    graph.append(edges)
    # Formal entry never returns to its boot caller. The instruction contract above proves
    # the record saves _stack_top, so later traps have an independent full-stack root.

    def depth(name, extra=()):
        path = output / f"{name}.in"
        path.write_text("\n".join(graph + list(extra) + [f"LIMIT\t{capacity}", f"ROOT\t{name}"]) + "\n")
        result = subprocess.run(["awk", "-v", "print_path=1", "-f",
                                 str(script_dir / "formal-call-depth.awk"), str(path)],
                                capture_output=True, text=True)
        (output / f"{name}.out").write_text(result.stdout + result.stderr)
        print(result.stdout, end="")
        if result.returncode:
            raise ValueError(f"HS call depth rejected {name}: {result.stderr}")
        return int(result.stdout.splitlines()[0].split()[-1])

    # A bootstrap exception can arrive at the deepest pre-entry frame. Reserve
    # its entire diagnostic chain on top of the maximum, conservatively even for
    # post-entry paths whose HS faults instead take the zero-frame fail-stop.
    trap = depth("_formal_bootstrap_trap")
    depth("_start", [f"SIZE\t_start\t{trap}"])
    depth("_boot_kernel_trap_entry")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("elf")
    parser.add_argument("output")
    parser.add_argument("--readelf", required=True)
    parser.add_argument("--objdump", required=True)
    try:
        run(parser.parse_args())
    except (ValueError, KeyError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"formal HS stack proof failed: {error}\n")
