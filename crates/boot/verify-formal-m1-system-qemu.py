#!/usr/bin/env python3
"""Observe nine M1 SYSTEM Ready success replies and one later restore using read-only GDB.

Use one completed build-m1-machine.py output and its actual compiler/include receipts.
This bounded gate does not attest ledger snapshots, maximum workload, physical refunds,
NORMAL execution, CryptoReady, login, or complete M1. Hardware breakpoints affect timing.
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import socket
import stat
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# The SYSTEM producer's nine rows are read from both compiled local and final Manifest inputs; this
# sequence only names the corresponding producer artifact receipts, never digests.
SYSTEM_NAMES = ("pm", "mm", "audit", "block", "rng", "raw-store", "entropy", "package", "assembler")
SYSTEM_ROLES = (1, 2, 3, 4, 5, 6, 7, 8, 11)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def fact(path):
    path = Path(path)
    data = path.read_bytes()
    return {"path": str(path.resolve()), "bytes": len(data), "sha256": sha(data), "mode": stat.S_IMODE(path.stat().st_mode)}


def files():
    """Mirror build-m1-machine.py's scoped source-input inventory."""
    paths = [ROOT / name for name in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml") if (ROOT / name).is_file()]
    for directory in (".cargo", "machines", "targets", "crates"):
        for path in (ROOT / directory).rglob("*"):
            rel = path.relative_to(ROOT)
            if "target" in rel.parts or not path.is_file():
                continue
            if directory != "crates" or path.suffix in (".rs", ".S", ".ld", ".toml") or "src" in rel.parts or "fixtures" in rel.parts or path.resolve() == (ROOT / "crates/boot/build-m1-machine.py").resolve():
                if path.is_symlink():
                    raise ValueError("source symlink is not an immutable producer input: " + str(path))
                paths.append(path)
    return {str(path.relative_to(ROOT)): {"bytes": path.stat().st_size,
            "sha256": sha(path.read_bytes())} for path in sorted(set(paths))}


def nm_symbols(nm, path):
    raw = subprocess.check_output([nm, "--defined-only", "--demangle", str(path)])
    rows = []
    for line in raw.decode().splitlines():
        m = re.fullmatch(r"([0-9a-fA-F]+) ([A-Za-z]) (.+)", line)
        if m:
            rows.append((m.group(3), int(m.group(1), 16)))
    return rows


def symbol(rows, name, exact=False):
    found = [address for label, address in rows if label == name or (not exact and label.endswith("::" + name))]
    if len(found) != 1:
        raise ValueError(f"expected unique delivered ELF symbol {name}, found {len(found)}")
    return found[0]


def dep_has(dep_path, source_path):
    raw = Path(dep_path).read_bytes()
    p = str(Path(source_path).resolve())
    escaped = p.replace("\\", "\\\\").replace(" ", "\\ ").replace("#", "\\#").encode()
    if escaped not in raw:
        raise ValueError("actual dep-info omits retained include " + p)


def bind_receipt(artifacts, label, retained, dep_name, include_paths=()):
    receipt_path = artifacts / "logs" / f"{label}-receipt.json"
    receipt = json.loads(receipt_path.read_text())
    if receipt.get("returncode") != 0:
        raise ValueError(f"{label} receipt is not successful")
    if receipt.get("includes_before") != receipt.get("includes_after"):
        raise ValueError(f"{label} include changed during producer call")
    artifact = receipt.get("artifact")
    if not artifact or artifact.get("bytes") != retained.stat().st_size or artifact.get("sha256") != sha(retained.read_bytes()):
        raise ValueError(f"{label} receipt artifact differs from retained ELF")
    dep = artifacts / "logs" / dep_name
    dep_fact = {"bytes": dep.stat().st_size, "sha256": sha(dep.read_bytes())}
    if receipt.get("dep_info") != dep_fact:
        raise ValueError(f"{label} dep-info differs from its receipt")
    for include in include_paths:
        key = str(Path(include).resolve())
        expected = receipt.get("includes_before", {}).get(key)
        if expected is None or expected != receipt["includes_after"].get(key):
            raise ValueError(f"{label} lacks stable actual include fact for {key}")
        now = {"bytes": Path(include).stat().st_size, "sha256": sha(Path(include).read_bytes())}
        if now != expected:
            raise ValueError(f"{label} include differs from recorded build input: {key}")
        dep_has(dep, include)
    return {"receipt": fact(receipt_path), "artifact": fact(retained), "dep_info": fact(dep),
            "includes": receipt["includes_before"]}


def system_rows(machine_manifest):
    text = Path(machine_manifest).read_text()
    try:
        body = text.split("static ROOTS:", 1)[1].split("static MEMORY_ROOTS:", 1)[0]
    except IndexError as error:
        raise ValueError("producer machine manifest has no SYSTEM ROOTS section") from error
    decl = re.search(r"\[[^]]+;\s*(\d+)\s*\]\s*=\s*\[(.*?)\];", body, re.S)
    if not decl:
        raise ValueError("unsupported generated SYSTEM ROOTS declaration")
    declared = int(decl.group(1))
    entries = re.findall(r"root_role_id:\s*(\d+),.*?ready_contract_digest:\s*\[([^]]+)\]", decl.group(2), re.S)
    if len(entries) != declared:
        raise ValueError("generated SYSTEM root count does not match its entries")
    rows = []
    for role_text, digest_text in entries:
        digest = bytes(int(x.strip(), 16) for x in digest_text.split(",") if x.strip())
        if len(digest) != 32 or not any(digest):
            raise ValueError("generated SYSTEM Ready digest is zero or not 32 bytes")
        rows.append((int(role_text), digest.hex()))
    if [role for role, _ in rows] != list(SYSTEM_ROLES):
        raise ValueError("generated SYSTEM roles differ from required scope 1..8,11")
    if len({digest for _, digest in rows}) != len(rows):
        raise ValueError("generated SYSTEM Ready digests are not unique")
    return rows, declared


def validate_events(events, expected):
    """Pure strict reducer: exact events and fields, fail closed on any residue."""
    if not isinstance(events, list) or not isinstance(expected, dict) or set(expected) != set(SYSTEM_ROLES) or any(type(role) is not int for role in expected):
        raise ValueError("expected role set is not exact")
    if any(not isinstance(value, str) or not re.fullmatch(r"[0-9a-f]{64}", value) or value == "0"*64 for value in expected.values()) or len(set(expected.values())) != len(expected):
        raise ValueError("expected digests must be unique, nonzero 32-byte values")
    wanted = ["kernel_placement"] + [item for _ in SYSTEM_ROLES for item in ("ready_request", "ready_reply")] + ["post_nine_restore", "finish"]
    if len(events) != len(wanted):
        raise ValueError("missing, duplicate, or extra event")
    if [e.get("type") if isinstance(e, dict) else None for e in events] != wanted:
        raise ValueError("event order or event kind has residue")
    exact_keys = {
        "kernel_placement": {"type", "base"},
        "ready_request": {"type", "role", "digest", "canonical", "frame", "sepc_before"},
        "ready_reply": {"type", "role", "status", "canonical", "frame", "sepc_before", "sepc_after"},
        "post_nine_restore": {"type"}, "finish": {"type"},
    }
    for event in events:
        if set(event) != exact_keys[event["type"]]:
            raise ValueError("event has unknown/missing fields")
    base=events[0]["base"]
    if type(base) is not int or not (0 < base < (1<<64)) or base % 4096:
        raise ValueError("invalid or noncanonical kernel placement")
    seen=set()
    frames=set()
    for i in range(1, 1+2*len(SYSTEM_ROLES), 2):
        req, reply=events[i:i+2]
        role=req["role"]
        if type(role) is not int or role not in expected or role in seen:
            raise ValueError("duplicate or unknown SYSTEM role")
        if i==1 and role!=1:
            raise ValueError("PM must issue the first SYSTEM Ready")
        if type(req["canonical"]) is not bool or req["canonical"] is not True:
            raise ValueError("Ready command is not canonical")
        if type(reply["canonical"]) is not bool or reply["canonical"] is not True:
            raise ValueError("Ready reply is not canonical")
        digest=req["digest"]
        if not isinstance(digest,str) or not re.fullmatch(r"[0-9a-f]{64}",digest) or digest!=expected[role]:
            raise ValueError("Ready digest differs from producer SYSTEM root")
        frame=req["frame"]
        if type(frame) is not int or not (0 < frame < (1<<64)) or frame % 8 or frame in frames:
            raise ValueError("Ready frame is invalid or reused across roots")
        if type(reply["frame"]) is not int or reply["frame"] != frame:
            raise ValueError("Ready reply is from a different saved caller frame")
        frames.add(frame)
        before=req["sepc_before"]
        if type(before) is not int or not (0 < before < (1<<64)-4) or before % 2:
            raise ValueError("invalid public Native frame ecall PC")
        if reply["role"]!=role or type(reply["role"]) is not int:
            raise ValueError("reply does not belong to the exact request role")
        if type(reply["status"]) is not int or reply["status"]!=0:
            raise ValueError("Ready did not return canonical Success")
        if type(reply["sepc_before"]) is not int or reply["sepc_before"]!=before:
            raise ValueError("reply observation is not from the original frame/PC")
        if type(reply["sepc_after"]) is not int or reply["sepc_after"]!=before+4:
            raise ValueError("original Ready ecall did not advance exactly once")
        seen.add(role)
    if seen!=set(expected):
        raise ValueError("SYSTEM role set is incomplete")


OBSERVER = r'''import gdb, json, os
from pathlib import Path
out=Path(os.environ["SCRIPTOS_M1_OBSERVER_OUTPUT"])
cfg=json.loads((out/"observer-config.json").read_text())
cfg["digests"]={int(role):value for role,value in cfg["digests"].items()}
events=(out/"events.jsonl").open("x")
base=None
pending=None
restore_bp=None
seen=set()
all_replies=False
complete=False

def emit(e):
    events.write(json.dumps(e,separators=(",",":"))+"\n"); events.flush(); gdb.write(json.dumps(e)+"\n")
def fail(reason):
    emit({"type":"failure","reason":str(reason)})
    gdb.write("M1_SYSTEM_OBSERVER_FAILED "+str(reason)+"\n")
    return True
def word(address):
    return int.from_bytes(bytes(gdb.selected_inferior().read_memory(address,8)),"little")
class BP(gdb.Breakpoint):
    def __init__(self,address,callback):
        super().__init__("*"+hex(address),type=gdb.BP_HARDWARE_BREAKPOINT,internal=True)
        self.silent=True; self.callback=callback
    def stop(self):
        try: return self.callback()
        except Exception as error: return fail(type(error).__name__+": "+str(error))
def current_frame():
    # The field offset is the delivered ELF's Rust-derived absolute anchor. Its
    # value locates the published pointer to the public NativeTrapFrame, never a guessed
    # private type offset or an externally compiled debug layout.
    address=word(base+cfg["symbols"]["storage"]+cfg["symbols"]["current_context_offset"])
    if address==0 or address%8: raise ValueError("no aligned published current frame")
    return address
def ready():
    global pending
    if pending is not None or all_replies: raise ValueError("overlapping/replayed Ready")
    frame=current_frame()
    # Public KernelCall::CurrentExecution=2, CurrentExecutionOperation::BootRootReady=3.
    if word(frame+17*8)!=2 or word(frame+10*8)!=3: raise ValueError("noncanonical Ready command")
    if any(word(frame+r*8) for r in (15,16)): raise ValueError("nonzero Ready reserved argument")
    digest=bytes(gdb.selected_inferior().read_memory(frame+11*8,32)).hex()
    expected=cfg["digests"]
    hits=[role for role,value in expected.items() if value==digest]
    if len(hits)!=1: raise ValueError("unknown or duplicated Ready digest")
    role=int(hits[0])
    if not seen and role!=1: raise ValueError("PM must issue the first SYSTEM Ready")
    if role in seen: raise ValueError("replayed Ready role")
    sepc=word(frame+0x100)
    if sepc%2: raise ValueError("unaligned Native instruction PC")
    pending=(role,frame,sepc)
    emit({"type":"ready_request","role":role,"digest":digest,"canonical":True,"frame":frame,"sepc_before":sepc})
    restore_bp.enabled=True
    return False
def restored():
    global pending,all_replies,complete
    if pending is None:
        if all_replies and not complete:
            complete=True
            emit({"type":"post_nine_restore"})
            return True
        return False
    role,frame,sepc=pending
    after=word(frame+0x100)
    status=word(frame+10*8)
    if after!=sepc+4: raise ValueError("Ready did not advance original ecall exactly once")
    if status!=0 or any(word(frame+r*8) for r in (11,12,13)):
        raise ValueError("Ready reply is failed or has payload residue")
    emit({"type":"ready_reply","role":role,"status":status,"canonical":True,"frame":frame,"sepc_before":sepc,"sepc_after":after})
    seen.add(role); pending=None
    if seen=={int(role) for role in cfg["digests"]}:
        all_replies=True
        # Leave the hardware breakpoint armed; only a later real restore is the
        # completion observation required by this narrow gate.
    else:
        restore_bp.enabled=False
    return False
def reject_path(label): return lambda: fail("entered "+label)
def entry():
    global base,restore_bp
    # HiveBase BootKernelTrapFrame repr(C) has sepc at 0x100 under its source
    # offset_of! assertions. The driver checks ELF entry against _start; this hook is dynamic placement.
    base=word(int(gdb.parse_and_eval("$a0"))+0x100)
    if base==0 or base%4096: raise ValueError("invalid delivered kernel placement")
    emit({"type":"kernel_placement","base":base})
    BP(base+cfg["symbols"]["ready"],ready)
    restore_bp=BP(base+cfg["symbols"]["restore"],restored); restore_bp.enabled=False
    for name in ("ready_failed","fail","fail_bootstrap","stop"):
        BP(base+cfg["symbols"][name],reject_path(name))
    return False
class Finish(gdb.Command):
    def __init__(self): super().__init__("scriptos-m1-system-finish",gdb.COMMAND_USER)
    def invoke(self,arg,from_tty):
        if not complete or pending is not None or seen!={int(role) for role in cfg["digests"]}:
            fail("ended before all nine replies and the additional restore"); return
        emit({"type":"finish"}); gdb.write("M1_SYSTEM_POST_COMMIT_PASS\n")
Finish()
BP(cfg["symbols"]["boot_entry"],entry)
'''


def validate_restart_snapshot(previous, expected):
    """Recheck the complete parent set against its already validated identity."""
    paths = sorted(Path(previous).iterdir())
    if (set(str(path) for path in paths) != set(expected)
            or any(path.is_symlink() or not path.is_file() for path in paths)):
        raise ValueError("restart parent membership changed after validation")
    captured = {str(path): fact(path) for path in paths}
    if captured != expected:
        raise ValueError("restart parent changed after validation")
    return captured


def validate_restart(previous, receipt_sha256, current):
    """Bind an actual prior PASS and its stopped disk to this exact producer."""
    previous = Path(previous).resolve(strict=True)
    names = {"observer.py", "inputs-before.json", "inputs-after.json", "request.json",
             "receipt.json", "observe.gdb", "run.raw", "verify-formal-m1-system-qemu.py",
             "events.jsonl", "observer-config.json", "qemu.log", "gdb.log"}
    paths = {path.name: path for path in previous.iterdir()}
    if set(paths) != names or any(path.is_symlink() or not path.is_file() for path in paths.values()):
        raise ValueError("restart parent must be one complete regular-file observer output")
    parent_inputs = {str(path): fact(path) for path in sorted(paths.values())}
    receipt_bytes = paths["receipt.json"].read_bytes()
    if (not re.fullmatch(r"[0-9a-f]{64}", receipt_sha256) or sha(receipt_bytes) != receipt_sha256
            or parent_inputs[str(paths["receipt.json"])]["sha256"] != receipt_sha256):
        raise ValueError("restart receipt differs from its mandatory SHA256")
    receipt = json.loads(receipt_bytes)
    request = json.loads(paths["request.json"].read_text())
    request_fields = {"scope", "tool_versions", "producer_artifacts", "source_sha256",
                      "system_root_count_from_include", "expected_roots", "producer_receipts",
                      "qemu_argv", "gdb_argv", "timeout_seconds", "inputs_before_sha256",
                      "startup_image", "restart_from", "restart_receipt_sha256", "run_raw_before"}
    final_fields = {"qemu_pid", "gdb_returncode", "timed_out", "qemu_exited_before_cleanup",
                    "qemu_returncode", "elapsed_seconds", "inputs_stable", "verdict_error",
                    "events", "run_raw_after", "result"}
    if set(request) != request_fields or set(receipt) != request_fields | final_fields:
        raise ValueError("restart parent request/receipt field set is not exact")
    if any(receipt.get(key) != value for key, value in request.items()):
        raise ValueError("restart request and receipt differ")
    pass_fields = {"result", "gdb_returncode", "timed_out", "inputs_stable",
                   "qemu_exited_before_cleanup", "verdict_error"}
    if (not pass_fields.issubset(receipt) or receipt.get("result") != "PASS"
            or type(receipt.get("gdb_returncode")) is not int or receipt["gdb_returncode"] != 0
            or receipt.get("timed_out") is not False or receipt.get("inputs_stable") is not True
            or receipt.get("qemu_exited_before_cleanup") is not None or receipt.get("verdict_error") is not None):
        raise ValueError("restart parent is not a completed stable strict PASS")
    before = json.loads(paths["inputs-before.json"].read_text())
    after = json.loads(paths["inputs-after.json"].read_text())
    if before != after or receipt.get("inputs_before_sha256") != sha(json.dumps(before, sort_keys=True).encode()):
        raise ValueError("restart parent input capture is not exact")
    if any(before.get(key) != value for key, value in current.items()):
        raise ValueError("restart parent differs from current producer/source/firmware/tools")
    if (receipt.get("producer_artifacts") != current["producer_artifacts"]
            or receipt.get("source_sha256") != current["artifacts_source_sha256"]):
        raise ValueError("restart parent receipt has a different producer")
    events = [json.loads(line) for line in paths["events.jsonl"].read_text().splitlines() if line]
    if events != receipt.get("events"):
        raise ValueError("restart parent event file differs from receipt")
    config = json.loads(paths["observer-config.json"].read_text())
    validate_events(events, {int(role): digest for role, digest in config["digests"].items()})
    config_roots = [[int(role), digest] for role, digest in config["digests"].items()]
    if receipt.get("expected_roots") != config_roots or config_roots != current["expected_roots"]:
        raise ValueError("restart parent roots differ between config and receipt")
    if "M1_SYSTEM_POST_COMMIT_PASS" not in paths["gdb.log"].read_text():
        raise ValueError("restart parent lacks its original GDB finish marker")
    frozen_names = {"verifier": "verify-formal-m1-system-qemu.py", "observer": "observer.py",
                    "config": "observer-config.json", "gdb_commands": "observe.gdb"}
    frozen = before.get("frozen_code", {})
    if set(frozen) != set(frozen_names):
        raise ValueError("restart parent frozen code set is incomplete")
    for key, name in frozen_names.items():
        if frozen[key] != fact(paths[name]):
            raise ValueError("restart parent frozen code changed: " + name)
    if (paths["verify-formal-m1-system-qemu.py"].read_bytes() != Path(__file__).read_bytes()
            or paths["observer.py"].read_bytes() != OBSERVER.encode()):
        raise ValueError("restart parent verifier/observer differs from current strict gate")
    seed = paths["run.raw"]
    if receipt.get("run_raw_after") != fact(seed) or receipt["run_raw_after"] != parent_inputs[str(seed)]:
        raise ValueError("restart disk differs from the stopped parent disk fact")
    validate_restart_snapshot(previous, parent_inputs)
    return seed, parent_inputs


def copy_run_disk(seed, run_raw, expected):
    """Copy only the already validated seed; a later read cannot replace its identity."""
    if fact(seed) != expected:
        raise ValueError("disk seed changed after validation")
    shutil.copyfile(seed, run_raw)
    copied = fact(run_raw)
    if any(copied[key] != expected[key] for key in ("bytes", "sha256", "mode")) or fact(seed) != expected:
        raise ValueError("raw run copy or its validated seed changed")
    return copied


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--artifacts", type=Path, required=True, help="one completed build-m1-machine output directory")
    parser.add_argument("--output", type=Path, required=True, help="new external per-run evidence directory")
    parser.add_argument("--firmware", type=Path, required=True)
    parser.add_argument("--qemu", required=True)
    parser.add_argument("--gdb", required=True)
    parser.add_argument("--nm", required=True)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--restart-from", type=Path, help="prior strict PASS output whose stopped run.raw is the next seed")
    parser.add_argument("--restart-receipt-sha256", help="mandatory SHA256 of the prior receipt for --restart-from")
    args = parser.parse_args()
    artifacts=args.artifacts.resolve(strict=True); output=args.output.resolve()
    if any(c in str(output) for c in "\n\r"):
        parser.error("--output path cannot contain a newline")
    if args.timeout<=0: parser.error("--timeout must be positive")
    if bool(args.restart_from) != bool(args.restart_receipt_sha256):
        parser.error("--restart-from and --restart-receipt-sha256 must be supplied together")
    previous = args.restart_from.resolve(strict=True) if args.restart_from else None
    if previous and (ROOT == previous or ROOT in previous.parents or artifacts == previous
                     or artifacts in previous.parents or previous in artifacts.parents
                     or output == previous or output in previous.parents or previous in output.parents):
        parser.error("restart parent must be external and disjoint from output and artifacts")
    if output.exists() or ROOT==output or ROOT in output.parents or artifacts==output or artifacts in output.parents or output in artifacts.parents:
        parser.error("--output must be new, external to the checkout, and disjoint from --artifacts")
    completed=json.loads((artifacts/"completed.json").read_text())
    if completed.get("runtime_admission") is not False or completed.get("source_inputs_unchanged") is not True:
        raise ValueError("artifact producer did not finish its exact offline source-bound build")
    if "system-kernel" not in completed.get("calls",[]) or "hivebase-m1" not in completed.get("calls",[]):
        raise ValueError("artifact directory is missing current SYSTEM kernel/HS producer calls")
    source_before=files()
    if completed.get("source_inputs")!=source_before:
        raise ValueError("completed.source_inputs differs from current scoped product source")
    producer=ROOT/"crates/boot/build-m1-machine.py"
    identity=json.loads((artifacts/"inputs/identities/builder.json").read_text())
    producer_binary=artifacts/"build-m1-machine"
    if identity.get("runner_sha256")!=sha(producer.read_bytes()) or identity.get("producer_sha256")!=sha(producer_binary.read_bytes()):
        raise ValueError("artifact directory was not produced by the current build-m1-machine source/binary")
    source_blob=artifacts/"assembled/source.bin"
    if completed.get("source_sha256")!=sha(source_blob.read_bytes()):
        raise ValueError("completed.source_sha256 does not bind assembled source")
    raw=artifacts/"assembled/machine.raw"
    if fact(raw)["sha256"]!=completed.get("raw_image",{}).get("sha256") or fact(raw)["bytes"]!=completed["raw_image"].get("bytes"):
        raise ValueError("raw image differs from completed receipt")
    if Path(completed["raw_image"]["path"]).resolve()!=raw.resolve():
        raise ValueError("completed raw image path differs from unique producer output")
    assemble_receipt=json.loads((artifacts/"logs/assemble-source-receipt.json").read_text())
    if assemble_receipt.get("returncode")!=0:
        raise ValueError("assemble-source receipt is not successful")
    # Bind current service ELFs to post-ELF producer facts and each actual receipt.
    post=json.loads((artifacts/"logs/post-elf-actual-build-bindings.json").read_text())
    for name, expected_fact in post.items():
        path=Path(name)
        if artifacts not in path.resolve().parents:
            raise ValueError("post-ELF input is outside this producer output: "+name)
        actual=fact(path)
        if expected_fact != {"bytes":actual["bytes"],"sha256":actual["sha256"]}:
            raise ValueError("post-ELF actual input changed: "+name)
    root_rows, declared_count=system_rows(artifacts/"assembled/machine-manifest.rs")
    system_facts={}
    for name in SYSTEM_NAMES:
        retained=artifacts/f"inputs/system/{name}.elf"
        if not retained.is_file(): raise ValueError("missing SYSTEM ELF: "+str(retained))
        fact_now=fact(retained)
        if post.get(fact_now["path"])!={"bytes":fact_now["bytes"],"sha256":fact_now["sha256"]}:
            raise ValueError("SYSTEM ELF absent/different in post-ELF bindings: "+str(retained))
        system_facts[name]=bind_receipt(artifacts,"system-"+name,retained,f"system-{name}.d",())
    kernel=artifacts/"inputs/system-kernel.elf"
    kernel_fact=fact(kernel)
    if post.get(kernel_fact["path"])!={"bytes":kernel_fact["bytes"],"sha256":kernel_fact["sha256"]}:
        raise ValueError("SYSTEM kernel is absent/different in post-ELF actual-build bindings")
    kernel_include=artifacts/"prepared/system-kernel.rs"
    kernel_rows,kernel_root_count=system_rows(kernel_include)
    if kernel_root_count!=declared_count or kernel_rows!=root_rows:
        raise ValueError("SYSTEM Ready roles/digests differ between compiled kernel include and HiveBase manifest include")
    system_facts["host-producer"]=bind_receipt(artifacts,"host-producer",producer_binary,"host-producer.d",())
    system_facts["system-kernel"]=bind_receipt(artifacts,"system-kernel",kernel,"system-kernel.d",(kernel_include,))
    boot=artifacts/"assembled/boot-formal-m1.elf"
    manifest_include=artifacts/"assembled/machine-manifest.rs"
    system_facts["hivebase-m1"]=bind_receipt(artifacts,"hivebase-m1",boot,"hivebase-m1.d",(manifest_include,))
    manifest_hash=sha(manifest_include.read_bytes())
    if manifest_hash not in {v["sha256"] for v in json.loads((artifacts/"logs/hivebase-m1-receipt.json").read_text())["includes_before"].values()}:
        raise ValueError("SYSTEM manifest include is not bound by actual HiveBase receipt")
    firmware=args.firmware.resolve(strict=True)
    kernel_header=kernel.read_bytes()[:64]; boot_header=boot.read_bytes()[:64]
    if kernel_header[:6]!=b"\x7fELF\x02\x01" or int.from_bytes(kernel_header[18:20],"little")!=243 or int.from_bytes(kernel_header[24:32],"little")!=0:
        raise ValueError("retained SYSTEM kernel must be zero-based little-endian RV64 ELF64")
    if boot_header[:6]!=b"\x7fELF\x02\x01" or int.from_bytes(boot_header[18:20],"little")!=243:
        raise ValueError("retained HiveBase boot ELF must be little-endian RV64 ELF64")
    rows=nm_symbols(args.nm,kernel)
    boot_rows=nm_symbols(args.nm,boot)
    boot_entry=symbol(boot_rows,"_enter_formal_boot_kernel",True)
    elf_entry=int.from_bytes(boot_header[24:32],"little")
    start_symbol=symbol(boot_rows,"_start",True)
    if elf_entry!=start_symbol:
        raise ValueError("HiveBase ELF entry differs from its actual _start symbol")
    syms={"boot_entry":boot_entry,
          "ready":symbol(rows,"formal_handle_boot_root_ready"),
          "ready_failed":symbol(rows,"formal_handle_ready_failed"),
          "fail":symbol(rows,"fail"),"fail_bootstrap":symbol(rows,"fail_bootstrap"),
          "stop":symbol(rows,"formal_runtime_stop"),
          "restore":symbol(rows,"formal_restore_leaf",True),
          "storage":symbol(rows,"FORMAL_RUNTIME_STORAGE",True),
          "current_context_offset":symbol(rows,"FORMAL_CURRENT_CONTEXT_OFFSET_ANCHOR",True)}
    roots={str(role):digest for role,digest in root_rows}
    bound_paths={str(Path(name).resolve()) for name in post}
    bound_paths.update(str(p.resolve()) for p in [artifacts/"completed.json", artifacts/"inputs/identities/builder.json", artifacts/"logs/post-elf-actual-build-bindings.json", artifacts/"logs/assemble-source-receipt.json", kernel_include])
    bound_paths.update(str((artifacts/"logs"/f"{label}-receipt.json").resolve()) for label in ["host-producer","system-kernel","hivebase-m1",*("system-"+name for name in SYSTEM_NAMES)])
    bound_paths.update(str((artifacts/"logs"/f"{label}.d").resolve()) for label in ["host-producer","system-kernel","hivebase-m1",*("system-"+name for name in SYSTEM_NAMES)])
    bound_before={name:fact(Path(name)) for name in sorted(bound_paths)}
    tool_paths={name:Path(shutil.which(command) or command).resolve(strict=True)
                for name,command in (("qemu",args.qemu),("gdb",args.gdb),("nm",args.nm))}
    baseline={"artifacts_source_sha256":sha(source_blob.read_bytes()),"raw":fact(raw),"boot":fact(boot),"kernel":fact(kernel),"firmware":fact(firmware),"manifest":fact(manifest_include),"system_elves":{name:fact(artifacts/f"inputs/system/{name}.elf") for name in SYSTEM_NAMES},"current_scoped_sources":source_before,"bound_producer_inputs":bound_before,"tools":{name:fact(path) for name,path in tool_paths.items()},"producer_artifacts":str(artifacts),"expected_roots":[[role,digest] for role,digest in root_rows]}
    seed=raw; parent_inputs=None
    if previous:
        seed,parent_inputs=validate_restart(previous,args.restart_receipt_sha256,baseline)
    output.mkdir(parents=True,exist_ok=False)
    # Freeze the verifier and observer code and retain the exact signed image bytes.
    shutil.copyfile(Path(__file__).resolve(),output/"verify-formal-m1-system-qemu.py")
    (output/"observer.py").write_text(OBSERVER)
    run_raw=output/"run.raw"
    run_raw_before=copy_run_disk(seed,run_raw,parent_inputs[str(seed)] if parent_inputs is not None else baseline["raw"])
    config={"digests":{int(k):v for k,v in roots.items()},"symbols":syms,"scope":{"roles":list(SYSTEM_ROLES),"producer_root_count":declared_count}}
    (output/"observer-config.json").write_text(json.dumps(config,indent=2)+"\n")
    source_fact=artifacts/"assembled/source.bin"
    qemu=args.qemu; gdb=args.gdb
    with socket.socket() as lease:
        lease.bind(("127.0.0.1",0)); port=lease.getsockname()[1]
    qcmd=[qemu,"-M","virt","-cpu","rv64","-m","512M","-smp","1","-nographic","-bios",str(firmware),"-kernel",str(boot),"-global","virtio-mmio.force-legacy=false","-drive",f"if=none,file={run_raw},format=raw,id=m1raw","-device","virtio-blk-device,drive=m1raw,bus=virtio-mmio-bus.0","-device","virtio-rng-device,bus=virtio-mmio-bus.1","-S","-gdb",f"tcp:127.0.0.1:{port}"]
    gdb_script=output/"observe.gdb"
    gdb_script.write_text("\n".join(["set pagination off","set confirm off","set architecture riscv:rv64","set tcp auto-retry on","set tcp connect-timeout 5","file "+json.dumps(str(kernel)),"target remote 127.0.0.1:"+str(port),"source "+str(output/"observer.py"),"continue","python\nif not complete: gdb.execute('quit 1')\nend","scriptos-m1-system-finish","quit",""]))
    gcmd=[gdb,"-q","-batch","-x",str(gdb_script)]
    frozen_paths={"verifier":output/"verify-formal-m1-system-qemu.py", "observer":output/"observer.py",
                  "config":output/"observer-config.json", "gdb_commands":gdb_script}
    watched={**baseline,"frozen_code":{name:fact(path) for name,path in frozen_paths.items()}}
    if parent_inputs is not None:
        watched["restart_parent"]=validate_restart_snapshot(previous,parent_inputs)
    (output/"inputs-before.json").write_text(json.dumps(watched,indent=2)+"\n")
    tools={name:subprocess.check_output([command,"--version"],text=True).splitlines()[0] for name,command in (("qemu",qemu),("gdb",gdb),("nm",args.nm))}
    run_receipt={"scope":"M1 SYSTEM root Ready command/reply observation only","tool_versions":tools,"producer_artifacts":str(artifacts),"source_sha256":completed["source_sha256"],"system_root_count_from_include":declared_count,"expected_roots":root_rows,"producer_receipts":system_facts,"qemu_argv":qcmd,"gdb_argv":gcmd,"timeout_seconds":args.timeout,"inputs_before_sha256":sha(json.dumps(watched,sort_keys=True).encode()),"startup_image":"restart" if previous else "producer","restart_from":str(previous) if previous else None,"restart_receipt_sha256":args.restart_receipt_sha256,"run_raw_before":run_raw_before}
    (output/"request.json").write_text(json.dumps(run_receipt,indent=2)+"\n")
    (output/"qemu.log").open("x").close(); (output/"gdb.log").open("x").close()
    rc=1; gdb_rc=None; timed_out=False; qemu_early=None; qemu_rc=None; qemu_pid=None; started=time.monotonic()
    with (output/"qemu.log").open("a") as qlog,(output/"gdb.log").open("a") as glog:
        proc=subprocess.Popen(qcmd,stdout=qlog,stderr=subprocess.STDOUT,stdin=subprocess.DEVNULL)
        qemu_pid=proc.pid
        try:
            try:
                result=subprocess.run(gcmd,stdout=glog,stderr=subprocess.STDOUT,stdin=subprocess.DEVNULL,timeout=args.timeout,env=dict(os.environ,SCRIPTOS_M1_OBSERVER_OUTPUT=str(output)))
                gdb_rc=result.returncode; rc=gdb_rc
            except subprocess.TimeoutExpired:
                timed_out=True; rc=124
        finally:
            qemu_early=proc.poll()
            if qemu_early is None:
                proc.terminate()
                try: proc.wait(timeout=5)
                except subprocess.TimeoutExpired: proc.kill(); proc.wait()
            qemu_rc=proc.returncode
    events=[]
    event_path=output/"events.jsonl"
    if event_path.exists():
        events=[json.loads(line) for line in event_path.read_text().splitlines() if line]
    verdict_error=None
    if rc==0 and not timed_out and qemu_early is None:
        try: validate_events(events,{int(k):v for k,v in roots.items()})
        except Exception as error: verdict_error=str(error); rc=1
        if "M1_SYSTEM_POST_COMMIT_PASS" not in (output/"gdb.log").read_text(): rc=1; verdict_error=verdict_error or "GDB finish marker missing"
    after_sources=files()
    after={"artifacts_source_sha256":sha(source_fact.read_bytes()),"raw":fact(raw),"boot":fact(boot),"kernel":fact(kernel),"firmware":fact(firmware),"manifest":fact(manifest_include),"system_elves":{name:fact(artifacts/f"inputs/system/{name}.elf") for name in SYSTEM_NAMES},"current_scoped_sources":after_sources,"bound_producer_inputs":{name:fact(Path(name)) for name in sorted(bound_paths)},"frozen_code":{name:fact(path) for name,path in frozen_paths.items()},"tools":{name:fact(path) for name,path in tool_paths.items()}}
    after["producer_artifacts"]=str(artifacts)
    after["expected_roots"]=[[role,digest] for role,digest in root_rows]
    if parent_inputs is not None:
        after["restart_parent"]=validate_restart_snapshot(previous,parent_inputs)
    stable=(watched==after)
    if qemu_early is not None: rc=1; verdict_error=verdict_error or "QEMU exited before observer cleanup"
    if not stable: rc=1; verdict_error=verdict_error or "source/artifact inputs changed during observer run"
    (output/"inputs-after.json").write_text(json.dumps(after,indent=2)+"\n")
    final={**run_receipt,"qemu_pid":qemu_pid,"gdb_returncode":gdb_rc,"timed_out":timed_out,"qemu_exited_before_cleanup":qemu_early,"qemu_returncode":qemu_rc,"elapsed_seconds":time.monotonic()-started,"inputs_stable":stable,"verdict_error":verdict_error,"events":events,"run_raw_after":fact(run_raw),"result":"PASS" if rc==0 and stable and not timed_out and qemu_early is None else "FAIL"}
    (output/"receipt.json").write_text(json.dumps(final,indent=2)+"\n")
    print("M1 SYSTEM Ready observer "+final["result"]+": "+str(output))
    return rc

if __name__=="__main__":
    try: raise SystemExit(main())
    except (OSError,ValueError,subprocess.CalledProcessError,KeyError,IndexError) as error:
        print("M1 SYSTEM Ready observer failed: "+str(error),file=sys.stderr)
        raise SystemExit(2)
