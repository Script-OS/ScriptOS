#!/usr/bin/env python3
"""Observe exact C4 Ready commits using isolated QEMU and read-only GDB.

This gate proves eleven post-commit replies and ledger identities, plus a later
restore with no observed fatal/termination path, and the sealed Entropy root's
committed CryptoReady fault-key deposit. Store snapshots need an independent full
mount/Head inspection. This gate does not prove failure coverage or C5 activation.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import socket
import subprocess
import sys
from pathlib import Path


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def run(command):
    return subprocess.check_output(command, text=True)


def symbols(nm, path):
    result = []
    for line in run([nm, "--defined-only", "--demangle", str(path)]).splitlines():
        match = re.fullmatch(r"([0-9a-fA-F]+) ([A-Za-z]) (.+)", line)
        if match:
            result.append((match[3], int(match[1], 16)))
    return result


def symbol(rows, name, exact=False):
    matches = [address for label, address in rows if label == name or (not exact and label.endswith("::" + name))]
    if len(matches) != 1:
        raise ValueError(f"expected one exact ELF symbol for {name}, found {len(matches)}")
    return matches[0]


def layout(report, name):
    pattern = r"^print-type-size type: `" + re.escape(name) + r"`: (\d+) bytes, alignment: \d+ bytes\n((?:print-type-size (?!type:).*(?:\n|$))*)"
    matches = re.findall(pattern, report, re.M)
    if len(matches) != 1:
        raise ValueError(f"expected one compiler layout for {name}, found {len(matches)}")
    size, lines = matches[0]
    offset, fields = 0, {}
    for line in lines.splitlines():
        field = re.fullmatch(r"print-type-size     field `\.([^`]+)`: (\d+) bytes(?:, alignment: \d+ bytes)?", line)
        padding = re.fullmatch(r"print-type-size     (?:end )?padding: (\d+) bytes", line)
        if field:
            if field[1] in fields:
                raise ValueError("duplicate layout field")
            fields[field[1]] = [offset, int(field[2])]
            offset += int(field[2])
        elif padding:
            offset += int(padding[1])
        else:
            raise ValueError("unsupported compiler structure layout: " + line)
    if offset != int(size):
        raise ValueError("compiler layout does not cover complete structure: " + name)
    return {"size": int(size), "fields": fields}


def main():
    root = Path(__file__).resolve().parents[2]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--raw-image", type=Path, required=True)
    parser.add_argument("--debug-elf", type=Path, required=True, help="non-booted debug type artifact from the same source/toolchain/target")
    parser.add_argument("--layout-log", type=Path, required=True, help="-Zprint-type-sizes from the delivered kernel build")
    parser.add_argument("--output", type=Path, required=True, help="new per-run evidence directory (must not exist)")
    parser.add_argument("--build-target-dir", type=Path, default=root / "target")
    parser.add_argument("--profile", type=Path, default=root / "machines/qemu-virt-m1-profile.rs")
    fault = parser.add_mutually_exclusive_group()
    fault.add_argument("--exit-role", type=int, choices=(1, 4, 8, 9, 10, 11), help="independent self-exit fixture: prove final D90/D130 instead of healthy Ready completion")
    parser.add_argument("--block-operation", choices=("read", "flush"), help="role 4 fixture: require exact Pending operation and original provider-death terminal")
    fault.add_argument("--ready-failed-role", type=int, choices=(6,), help="persistent corruption: require exact raw-store ReadyFailed InvalidDescriptor and final D90/D130")
    parser.add_argument("--observe-preparation", action="store_true", help="observe original assembler DescribeRecovery/preparation before scratch release")
    parser.add_argument("--observe-audit-terminals", action="store_true", help="account for original consumed and retained payload-free audit event sequences through a fault teardown")
    parser.add_argument("--diagnose-resumable-idle", action="store_true", help="record the first post-D90 resumable idle as a non-passing diagnostic")
    parser.add_argument("--generation", type=int, default=1)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--qemu", default=os.environ.get("QEMU_SYSTEM_RISCV64", "qemu-system-riscv64"))
    parser.add_argument("--gdb", default=os.environ.get("SCRIPTOS_GDB", "gdb"))
    parser.add_argument("--nm", default=os.environ.get("SCRIPTOS_LLVM_NM", "/opt/homebrew/opt/llvm/bin/llvm-nm"))
    args = parser.parse_args()
    fault_role = args.exit_role or args.ready_failed_role
    if (args.exit_role == 4) != bool(args.block_operation):
        parser.error("role 4 requires --block-operation; other roles cannot use it")
    if args.block_operation and not args.observe_audit_terminals:
        parser.error("block reply-loss requires terminal Audit accounting")
    if args.observe_preparation and fault_role:
        parser.error("consumer observation is a healthy-generation gate")
    if args.diagnose_resumable_idle and not fault_role:
        parser.error("resumable-idle diagnosis requires a fault fixture")
    if args.observe_audit_terminals and not fault_role:
        parser.error("terminal audit accounting requires a fault fixture")
    if args.timeout <= 0 or not 0 < args.generation < (1 << 64):
        parser.error("timeout and generation must be positive, generation must fit u64")
    args.output = args.output.resolve()
    args.output.mkdir(parents=True, exist_ok=False)
    firmware = root / "crates/boot/target/fw/rustsbi-prototyper.bin"
    boot = args.build_target_dir / "riscv64gc-unknown-none-elf/release/boot-formal-c3"
    kernel = args.build_target_dir / "scriptos-rv64/release/sos-kernel-formal-c3"
    paths = {"signed_raw": args.raw_image, "boot": boot, "kernel": kernel, "firmware": firmware, "profile": args.profile, "debug_types": args.debug_elf, "layout_log": args.layout_log}
    for path in paths.values():
        if not path.is_file() or path.stat().st_size == 0:
            raise ValueError("missing or empty input: " + str(path))
    # Freeze the exact observer and verdict code used by this run, even if another
    # agent edits the workspace while QEMU is still running.
    for name in ("formal-c4-observe.py", "formal-c4-verdict.py", "verify-formal-c4-qemu.py", *(("formal-c4-exit-observe.py",) if fault_role else ()), *(("formal-c4-consumer-observe.py",) if args.observe_preparation else ())):
        frozen = args.output / name
        shutil.copyfile(root / "crates/boot" / name, frozen)
        paths[name] = frozen
    # ELF64 little endian, RV64 and zero entry are mandatory for the placement observation.
    header = kernel.read_bytes()[:64]
    if header[:6] != b"\x7fELF\x02\x01" or int.from_bytes(header[18:20], "little") != 243 or int.from_bytes(header[24:32], "little") != 0:
        raise ValueError("kernel must be little-endian RV64 ELF64 with zero-based entry")
    profile = args.profile.read_text()
    section = profile.split("static ROOTS:", 1)[1].split("static ROOT_MEMORY", 1)[0]
    roots = re.findall(r"root_role_id: (\d+),.*?ready_contract_digest: \[([^]]+)\]", section, re.S)
    if [int(role) for role, _ in roots] != list(range(1, 12)):
        raise ValueError("profile does not contain exact role-ordered eleven roots")
    expected = [bytes(int(value.strip(), 16) for value in values.split(",") if value.strip()).hex() for _, values in roots]
    rows = symbols(args.nm, kernel)
    report = args.layout_log.read_text()
    types = ("formal_runtime::FormalRuntimeStorage", "production_runtime::ProductionRuntimeAuthority<formal_runtime::FormalProcessPublication>", "boot_generation_ledger::BootGenerationLedger")
    layouts = {"sos_kernel::" + name.replace("<formal_runtime::", "<sos_kernel::formal_runtime::"): layout(report, name) for name in types}
    failure_names = ("formal_runtime_stop",) + (() if args.ready_failed_role or args.block_operation else ("formal_handle_ready_failed",)) + (() if fault_role else ("formal_handle_process_exit",))
    # All names must be present and unique. Missing evidence hooks never silently pass.
    config = {
        "generation": args.generation, "digests": expected, "layouts": layouts,
        "events": str(args.output / "events.jsonl"), "observation": str(args.output / "observation.jsonl"),
        "run_image": str(args.output / "run.raw"),
        "snapshots": {"6": str(args.output / "after-raw-ready.raw"), "11": str(args.output / "after-assembler-ready.raw")},
        "boot_entry": symbol(symbols(args.nm, boot), "_enter_formal_boot_kernel", True),
        "symbols": {"storage": symbol(rows, "FORMAL_RUNTIME_STORAGE", True), "context_offset": symbol(rows, "FORMAL_CURRENT_CONTEXT_OFFSET_ANCHOR", True), "ready": symbol(rows, "formal_handle_boot_root_ready"), "restore": symbol(rows, "formal_restore_leaf", True), "crypto": symbol(rows, "formal_handle_boot_fault_key_install")},
        "failure_symbols": {name: symbol(rows, name) for name in failure_names},
    }
    if args.observe_preparation:
        assembler = args.build_target_dir / "scriptos-rv64/release/scriptos-assembler"
        policy = root / "machines/qemu-virt-m1-c3.rs"
        catalog = root / "machines/qemu-virt-m1-catalog.bin"
        paths.update(assembler=assembler, machine_policy=policy, checked_catalog=catalog)
        assembler_header = assembler.read_bytes()[:64]
        entry = int.from_bytes(assembler_header[24:32], "little")
        if assembler_header[:6] != b"\x7fELF\x02\x01" or entry != 0:
            raise ValueError("assembler must have its checked zero-based RV64 Entry")
        objdump = os.environ.get("SCRIPTOS_LLVM_OBJDUMP", "/opt/homebrew/opt/llvm/bin/llvm-objdump")
        assembly = run([objdump, "-d", "--no-show-raw-insn", "--demangle", str(assembler)])
        (args.output / "assembler-disassembly.txt").write_text(assembly)
        instructions = [(int(match[1], 16), match[2]) for match in re.finditer(r"^\s*([0-9a-fA-F]+):\s+(\S.*)$", assembly, re.M)]
        calls = [index for index, (_, instruction) in enumerate(instructions) if re.match(r"jalr\s+", instruction) and instruction.endswith("<scriptos_assembler::native::prepare_inputs>")]
        if len(calls) != 1:
            raise ValueError("expected one original preparation callsite")
        call_index = calls[0]
        return_address, load = instructions[call_index + 1]
        branch = instructions[call_index + 2][1]
        if return_address - instructions[call_index][0] != 4 or not re.match(r"ld\s+a0,", load) or not re.match(r"beqz\s+a0,", branch):
            raise ValueError("preparation Ok discriminant/call-return instruction contract changed")
        selector = policy.read_text().split("pub const fn bootstrap_catalog_binding()", 1)[1].split("Ok(binding)", 1)[0]
        matched = re.search(r"CatalogBinding::new\(\s*\[(0x[0-9a-f]+); 32\],\s*\[([^]]+)\],\s*(\d+),\s*\[([^]]+)\],", selector)
        if matched is None:
            raise ValueError("unsupported checked machine catalog selector")
        store_id = bytes([int(matched[1], 16)] * 32)
        object_id = bytes(int(word.strip(), 16) for word in matched[2].split(",") if word.strip())
        commitment = bytes(int(word.strip(), 16) for word in matched[4].split(",") if word.strip())
        catalog_bytes = catalog.read_bytes()
        if len(object_id) != 32 or len(commitment) != 32 or int(matched[3]) != len(catalog_bytes):
            raise ValueError("checked selector/catalog shape changed")
        binding = store_id + object_id + len(catalog_bytes).to_bytes(8, "little") + commitment
        actions = int.from_bytes(catalog_bytes[12:14], "little")
        forest = 32 + 72 * actions
        roots = int.from_bytes(catalog_bytes[forest:forest + 2], "little")
        node_offset = forest + 2 + 2 * roots
        config["consumer"] = {"entry": entry, "prepare_entry": symbol(symbols(args.nm, assembler), "prepare_inputs"),
                              "prepare_return": return_address, "store_id": store_id.hex(), "catalog_binding": binding.hex(),
                              "actions": actions, "nodes": int.from_bytes(catalog_bytes[node_offset:node_offset + 2], "little"),
                              "catalog_bytes": catalog_bytes.hex(),
                              "identity_bytes": str(args.output / "consumer-identity.bin"),
                              "preparation_bytes": str(args.output / "consumer-preparation.bin"),
                              "result": str(args.output / "consumer.json")}
    if fault_role:
        # Derive the terminal WFI from the exact delivered instruction stream.
        # Do not assume its offset remains unchanged across kernel/profile builds.
        objdump = os.environ.get("SCRIPTOS_LLVM_OBJDUMP", "/opt/homebrew/opt/llvm/bin/llvm-objdump")
        idle = symbol(rows, "formal_kernel_idle_entry", True)
        idle_end = symbol(rows, "formal_kernel_idle_entry_end", True)
        assembly = run([objdump, "-d", "--no-show-raw-insn", "--start-address=" + str(idle), "--stop-address=" + str(idle_end), str(kernel)])
        (args.output / "idle-disassembly.txt").write_text(assembly)
        wfi = re.findall(r"^\s*([0-9a-fA-F]+):\s+wfi\s*$", assembly, re.M)
        if len(wfi) != 1 or "bnez" not in assembly or "formal_progress_generation_exit_rust" not in assembly:
            raise ValueError("terminal idle instruction contract was not found")
        config.update(exit_role=fault_role, fault_kind="ready_failed" if args.ready_failed_role else "exit", terminal_result=str(args.output / "terminal.json"))
        config["exit_status"] = 22 if args.block_operation else 16
        if args.block_operation:
            config["block_operation"] = args.block_operation
            config["symbols"]["provider_dead_terminal"] = symbol(rows, "commit_provider_dead_terminal")
            type_name = "sos_kernel::ipc_core::PreparedProviderDeadAttempt<32>"
            config["layouts"][type_name] = layout(report, "ipc_core::PreparedProviderDeadAttempt<32>")
            death_assembly = run([objdump, "-d", "--no-show-raw-insn", "--demangle", str(kernel)])
            start = death_assembly.find(f"{config['symbols']['provider_dead_terminal']:016x} <")
            body = death_assembly[start:].split("\n\n", 1)[0] if start >= 0 else ""
            if not re.search(r"add\s+a3, a3, a2", body):
                raise ValueError("original provider-death prepared-plan a2 contract changed")
            (args.output / "provider-death-disassembly.txt").write_text(body + "\n")
            pending = symbol(rows, "next_pending_provider_invocation")
            start = death_assembly.find(f"{pending:016x} <")
            body = death_assembly[start:].split("\n\n", 1)[0] if start >= 0 else ""
            if not re.search(r"li\s+t0, -0x1", body) or not re.search(r"lw\s+a1, [^\n]+\n[^\n]+bne\s+a1, t0,", body):
                raise ValueError("original Pending niche comparison changed")
            (args.output / "pending-invocation-disassembly.txt").write_text(body + "\n")
            dwarfdump = os.environ.get("SCRIPTOS_LLVM_DWARFDUMP", "/opt/homebrew/opt/llvm/bin/llvm-dwarfdump")
            dwarf = run([dwarfdump, "--name=InvocationState", "--show-children", str(args.debug_elf)])
            (args.output / "invocation-state-dwarf.txt").write_text(dwarf)
            values = re.findall(r'DW_AT_discr_value\s+\((0x[0-9a-f]+)\).*?DW_AT_name\s+\("Pending"\)', dwarf, re.S)
            if not values or {int(value, 16) for value in values} != {0xffffffff}:
                raise ValueError("Pending DWARF niche does not match original -1 instruction comparison")
            config["invocation_pending_discriminant"] = int(values[0], 16)
            for name in ("invocation::LiveInvocation", "invocation::InvocationResult", "buffer::BulkBufferBinding", "buffer::BulkCustodyOperation"):
                config["layouts"]["sos_kernel::" + name] = layout(report, name)
        if args.diagnose_resumable_idle:
            config["diagnostic_result"] = str(args.output / "resumable-idle.json")
            config["symbols"]["resumable_idle"] = symbol(rows, "formal_resumable_idle_entry", True)
        config["symbols"].update(process_exit=symbol(rows, "formal_handle_process_exit"), ready_failed=symbol(rows, "formal_handle_ready_failed"), idle_wfi=int(wfi[0], 16))
        if args.observe_audit_terminals:
            consume = symbol(rows, "commit_terminal_audit_drain")
            audit_assembly = run([objdump, "-d", "--no-show-raw-insn", "--demangle", str(kernel)])
            start = audit_assembly.find(f"{consume:016x} <")
            if start < 0:
                raise ValueError("original audit consume function was not disassembled")
            body = audit_assembly[start:].split("\n\n", 1)[0]
            audit_instructions = [(int(match[1], 16), match[2]) for match in re.finditer(r"^\s*([0-9a-fA-F]+):\s+(\S.*)$", body, re.M)]
            writes = [index for index, (_, instruction) in enumerate(audit_instructions)
                      if re.match(r"sd\s+a1,", instruction) and index and re.match(r"li\s+a1, (?:0x)?2$", audit_instructions[index - 1][1])]
            if len(writes) != 1 or not re.search(r"mv\s+s0, a2", body):
                raise ValueError("original audit Vacant commit/retained-plan register contract changed")
            after_write = audit_instructions[writes[0] + 1][0]
            (args.output / "audit-consume-disassembly.txt").write_text(body + "\n")
            type_name = "sos_kernel::invocation::PreparedTerminalAuditDrain"
            config["layouts"][type_name] = layout(report, "invocation::PreparedTerminalAuditDrain")
            config["symbols"]["audit_consumed"] = after_write
            config["observe_audit_terminals"] = True
    (args.output / "observer-config.json").write_text(json.dumps(config, indent=2) + "\n")
    (args.output / "expected.json").write_text(json.dumps({"generation": args.generation, "digests": expected}, indent=2) + "\n")
    image = args.output / "run.raw"
    shutil.copyfile(args.raw_image, image)
    with socket.socket() as port_lease:
        port_lease.bind(("127.0.0.1", 0))
        port = port_lease.getsockname()[1]
    # QEMU's listening socket is the actual lease. A conflicting bind causes startup
    # failure, not a fallback connection to somebody else's target.
    qemu_command = [args.qemu, "-M", "virt", "-cpu", "rv64", "-m", "512M", "-smp", "1", "-nographic", "-bios", str(firmware), "-kernel", str(boot.resolve()), "-global", "virtio-mmio.force-legacy=false", "-drive", f"if=none,file={image},format=raw,id=c4raw", "-device", "virtio-blk-device,drive=c4raw,bus=virtio-mmio-bus.0", "-device", "virtio-rng-device,bus=virtio-mmio-bus.1", "-S", "-gdb", f"tcp:127.0.0.1:{port}"]
    gdb_script = args.output / "observe.gdb"
    observer_path = str(args.output / ("formal-c4-exit-observe.py" if fault_role else ("formal-c4-consumer-observe.py" if args.observe_preparation else "formal-c4-observe.py")))
    if "\n" in observer_path or "\r" in observer_path:
        raise ValueError("GDB source path contains a newline")
    gdb_script.write_text("\n".join([
        "set pagination off", "set confirm off", "set architecture riscv:rv64",
        "set tcp auto-retry on", "set tcp connect-timeout 5",
        "file " + json.dumps(str(args.debug_elf.resolve())), "set language rust", "set print elements 0", "set print max-depth unlimited",
        "target remote 127.0.0.1:" + str(port),
        # GDB's source command treats quotes as filename bytes, unlike file.
        "source " + observer_path,
        "python\nif 'verifier' not in globals(): raise gdb.GdbError('observer was not loaded')\nend",
        *(("continue", "scriptos-c4-exit-finish") if fault_role else ("continue", "python\nif not complete: gdb.execute('quit 1')\nend", "continue", "scriptos-c4-finish")), "quit", "",
    ]))
    gdb_command = [args.gdb, "-q", "-batch", "-x", str(gdb_script)]
    metadata = {"commands": {"qemu": qemu_command, "gdb": gdb_command}, "inputs": {name: {"path": str(path.resolve()), "sha256": digest(path)} for name, path in paths.items()}, "generation": args.generation, "timeout_seconds": args.timeout,
                "tool_versions": {name: run([command, "--version"]).splitlines()[0] for name, command in (("qemu", args.qemu), ("gdb", args.gdb), ("nm", args.nm))}}
    (args.output / "inputs.json").write_text(json.dumps(metadata, indent=2) + "\n")
    environment = dict(os.environ, SCRIPTOS_C4_OBSERVER_CONFIG=str(args.output / "observer-config.json"))
    rc = 1
    qemu_exited_before_cleanup = None
    with (args.output / "qemu.log").open("x") as qemu_log, (args.output / "gdb.log").open("x") as gdb_log:
        qemu = subprocess.Popen(qemu_command, stdout=qemu_log, stderr=subprocess.STDOUT)
        metadata["qemu_pid"] = qemu.pid
        (args.output / "inputs.json").write_text(json.dumps(metadata, indent=2) + "\n")
        try:
            try:
                result = subprocess.run(gdb_command, env=environment, stdout=gdb_log, stderr=subprocess.STDOUT, timeout=args.timeout)
                rc = result.returncode
            except subprocess.TimeoutExpired:
                rc = 124
        finally:
            qemu_exited_before_cleanup = qemu.poll()
            qemu.terminate()
            try:
                qemu.wait(timeout=5)
            except subprocess.TimeoutExpired:
                qemu.kill()
                qemu.wait()
    if qemu_exited_before_cleanup is not None:
        rc = 1
    metadata["qemu_exited_before_cleanup"] = qemu_exited_before_cleanup
    if rc == 0 and args.observe_preparation:
        consumer_result = json.loads((args.output / "consumer.json").read_text())
        if not consumer_result.get("result_ok") or not consumer_result.get("ready_committed"):
            rc = 1
    if rc == 0 and fault_role:
        terminal = json.loads((args.output / "terminal.json").read_text())
        if terminal.get("pass") is not True or terminal.get("expected_exit_role") != fault_role or terminal.get("fault_kind", "exit") != config["fault_kind"] or len(terminal.get("roots", [])) != 11:
            rc = 1
    if rc == 0 and not fault_role:
        result = subprocess.run([sys.executable, str(args.output / "formal-c4-verdict.py"), str(args.output / "expected.json"), str(args.output / "events.jsonl")], capture_output=True, text=True)
        (args.output / "verdict.log").write_text(result.stdout + result.stderr)
        rc = result.returncode
    metadata["rc"] = rc
    metadata["result_raw_sha256"] = digest(image)
    (args.output / "result.json").write_text(json.dumps(metadata, indent=2) + "\n")
    print("formal C4 post-commit " + ("PASS" if rc == 0 else "FAIL") + ": " + str(args.output))
    return rc


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, ValueError, subprocess.CalledProcessError, IndexError) as error:
        print("formal C4 observer failed: " + str(error), file=sys.stderr)
        raise SystemExit(2)
