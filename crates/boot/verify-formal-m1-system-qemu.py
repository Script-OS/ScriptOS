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
import struct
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


def ordinary_uaccess_success(kernel, rows):
    """Bind the read-only hook to the delivered ELF's exact uaccess success path."""
    copy = symbol(rows, "__scriptos_uaccess_copy", True)
    load = symbol(rows, "__scriptos_uaccess_load_byte", True)
    fault = symbol(rows, "__scriptos_uaccess_fault_resume", True)
    end = symbol(rows, "_uaccess_fault_trap", True)
    success = fault - 8  # RV64 norvc: li a0,0; j shared epilogue.
    if not copy < load < success < fault < end:
        raise ValueError("delivered uaccess symbol order differs")
    blob = Path(kernel).read_bytes()
    if blob[:6] != b"\x7fELF\x02\x01":
        raise ValueError("delivered uaccess ELF is not little-endian ELF64")
    phoff, phentsize, phnum = (
        struct.unpack_from("<Q", blob, 32)[0],
        struct.unpack_from("<H", blob, 54)[0],
        struct.unpack_from("<H", blob, 56)[0],
    )
    def instruction(address, size):
        hits = []
        for index in range(phnum):
            off = phoff + index * phentsize
            if off + 56 > len(blob):
                raise ValueError("truncated delivered ELF program header")
            kind, flags, file_off, va, _, file_size, _, _ = struct.unpack_from("<IIQQQQQQ", blob, off)
            if kind == 1 and flags & 1 and va <= address and address + size <= va + file_size:
                start = file_off + address - va
                hits.append(blob[start:start + size])
        if len(hits) != 1 or len(hits[0]) != size:
            raise ValueError("uaccess hook is outside unique executable ELF load")
        return hits[0]
    # Exact original user-byte load/store and success marker/SUM clear, before a0 is zeroed.
    if instruction(copy, 4) != bytes.fromhex("130101fe") or instruction(end - 4, 4) != bytes.fromhex("67800000"):
        raise ValueError("delivered uaccess function boundary opcode differs")
    if instruction(load, 12) != bytes.fromhex("03c305007310001423006500"):
        raise ValueError("delivered uaccess load/store opcode differs")
    if instruction(success - 12, 20) != bytes.fromhex("73100014b702040073b00210130500006f00c002"):
        raise ValueError("delivered uaccess success opcode differs")
    return copy, success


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
        if set(event) - {"wall"} != exact_keys[event["type"]]:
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


# This gate observes actual public native calls. It does not attest mapped AS,
# Prepared, NORMAL VU, Source contents or a physical refund ledger. Native19 additionally
# requires the real action6 success before cancellation; that call is still public wire evidence.
ORDINARY_SCOPE = "M1 ordinary source cancellation public Guest wire observation only"
ORDINARY_MARKER = "M1_ORDINARY_SOURCE_CANCEL_PASS"


def handle_kind(value):
    return value >> 48 if type(value) is int and 0 < value < 1 << 64 and (value >> 24) & 0xffffff else None


def ordinary_words(data):
    return [int.from_bytes(data[i:i+8], "little") for i in range(0, len(data), 8)]


def ordinary_entry_order(events, frames):
    """Check entry/restore causality before reducing a copy in entry order."""
    ledger = {}; last_return = {}; frontier = 0; cleaned = False

    def register(record, role, proof=None, rank=None):
        if not isinstance(record, dict) or set(record) != {"sequence", "frame", "sepc_before", "sepc_after", "request", "reply"}:
            raise ValueError("capture call public field set has residue")
        seq = record["sequence"]
        if type(seq) is not int or seq <= 0:
            raise ValueError("capture sequence is not positive")
        if type(record["frame"]) is not int or record["frame"] != frames[role]:
            raise ValueError("capture is from wrong actual Ready frame")
        before, after = record["sepc_before"], record["sepc_after"]
        if type(before) is not int or not 0 < before < (1 << 64)-4 or before % 2 or type(after) is not int or after != before+4:
            raise ValueError("capture did not restore original PC + 4")
        for key, count in (("request", 8), ("reply", 4)):
            words = record[key]
            if not isinstance(words, list) or len(words) != count or not all(type(x) is int and 0 <= x < 1 << 64 for x in words):
                raise ValueError("capture request/reply is not canonical")
        if record["request"][7] != 0:
            raise ValueError("capture request has residue")
        entry = (role, proof, rank)
        if seq in ledger:
            if proof is None or ledger[seq][1] is None or ledger[seq] != entry:
                raise ValueError("capture sequence is rebound/replayed")
        else:
            ledger[seq] = entry

    for rank, event in enumerate(events, 1):
        if not isinstance(event, dict) or set(event) != {"type", "role", "call", "snapshot", "header_snapshot"} or event["type"] != "ordinary_call" or type(event["role"]) is not int or event["role"] not in (2, 11):
            raise ValueError("ordinary event kind/field/role residue")
        if cleaned:
            raise ValueError("call after child LA cleanup in restore order")
        role = event["role"]
        register(event["call"], role, rank=rank)
        for key, owner in (("snapshot", role), ("header_snapshot", 11)):
            proof = event[key]
            if proof is None:
                continue
            if not isinstance(proof, dict) or set(proof) != {"call", "bytes_hex"}:
                raise ValueError("snapshot proof has residue")
            register(proof["call"], owner, proof=proof)
            if proof["call"]["sequence"] >= event["call"]["sequence"]:
                raise ValueError("snapshot does not precede consumer")
        req = event["call"]["request"]
        cleaned = role == 11 and handle_kind(req[0]) == 17 and req[1] == 0xffffff00

    # A same-role next entry needs its previous consumer's real restore.  Because
    # entries are globally ordered, that restore frontier also constrains every
    # later entry, including other roles.  Snapshots restore before their next
    # same-role entry and have no independently emitted return rank.
    for seq in sorted(ledger):
        role, proof, rank = ledger[seq]
        frontier = max(frontier, last_return.get(role, 0))
        if rank is not None:
            if rank <= frontier:
                raise ValueError("entry/restore capture causality differs")
            last_return[role] = rank
    return sorted(events, key=lambda event: event["call"]["sequence"])


def validate_ordinary_events(events, expected):
    """Strict bounded public-wire reducer; synthetic fixtures are never Guest evidence."""
    prefix = 1 + 2 * len(SYSTEM_ROLES)
    validate_events(events[:prefix] + [{"type": "post_nine_restore"}, {"type": "finish"}], expected)
    if len(events) <= prefix + 2 or events[-2:] != [{"type": "ordinary_post_cleanup_restore"}, {"type": "ordinary_finish"}]:
        raise ValueError("ordinary cleanup restore/finish absent or trace residue")
    frames = {event["role"]: event["frame"] for event in events[:prefix] if event["type"] == "ready_request"}
    ordinary = ordinary_entry_order(events[prefix:-2], frames)
    snapshots = {}; snapshot_sequences = {}; call_sequences = set()
    last_sequence = 0; requests = set(); invocation_handles = set()
    header = None; header_handle = None; header_bytes = None; launch = None; phase = 0
    phase_order = {0: 0, 1: 1, 2: 2, 3: 3, 4: 4, 5: 5, 8: 6, 6: 7, 7: 8}
    chunk_header_index = {2: 6, 3: 7, 4: 8, 5: 9, 8: 10}
    offsets = {p: 0 for p in chunk_header_index}
    moved = set(); source_closes = set(); key = None; address_space = None; validate_binding = None
    validated = False; building = False; cancelled = False; queried_closed = False; acknowledged = False; cleaned = False
    physical_closed = False; initial_stack = False; pending_refusal = None

    def uints(words, count):
        return isinstance(words, list) and len(words) == count and all(type(x) is int and 0 <= x < 1 << 64 for x in words)

    def call(record, role):
        nonlocal last_sequence
        if set(record) != {"sequence", "frame", "sepc_before", "sepc_after", "request", "reply"}:
            raise ValueError("call public field set has residue")
        if type(record["sequence"]) is not int or record["sequence"] <= last_sequence:
            raise ValueError("call is replayed or out of capture order")
        last_sequence = record["sequence"]
        if last_sequence in snapshot_sequences:
            raise ValueError("consumer reuses a Snapshot capture sequence")
        call_sequences.add(last_sequence)
        if record["frame"] != frames[role] or type(record["frame"]) is not int:
            raise ValueError("call is from wrong actual Ready frame")
        before, after = record["sepc_before"], record["sepc_after"]
        if type(before) is not int or not 0 < before < (1 << 64)-4 or before % 2 or type(after) is not int or after != before + 4:
            raise ValueError("call did not restore original PC + 4")
        req, reply = record["request"], record["reply"]
        if not uints(req, 8) or req[7] != 0 or not uints(reply, 4):
            raise ValueError("call request/reply is not canonical")
        return req, reply

    def snapshot(value, role, consumer_sequence):
        # The capture sequence is global, but a shared Header snapshot may be reused.
        if not isinstance(value, dict) or set(value) != {"call", "bytes_hex"} or not isinstance(value["bytes_hex"], str) or not re.fullmatch(r"(?:[0-9a-f]{2})+", value["bytes_hex"]):
            raise ValueError("snapshot proof has residue")
        record = value["call"]
        seq = record.get("sequence")
        # Snapshot can precede already emitted unrelated calls; its identity is still immutable.
        if type(seq) is not int or not 0 < seq < consumer_sequence:
            raise ValueError("snapshot does not precede consumer")
        data = bytes.fromhex(value["bytes_hex"])
        req, reply = record.get("request"), record.get("reply")
        if set(record) != {"sequence", "frame", "sepc_before", "sepc_after", "request", "reply"} or record.get("frame") != frames[role] or type(record.get("frame")) is not int:
            raise ValueError("snapshot is from wrong caller frame")
        before, after = record["sepc_before"], record["sepc_after"]
        if type(before) is not int or not 0 < before < (1<<64)-4 or before % 2 or type(after) is not int or after != before+4:
            raise ValueError("snapshot PC relation differs")
        if not uints(req, 8) or req[7] != 0 or handle_kind(req[0]) != 4 or req[1] != 1 | (2 << 40) or req[2] == 0 or not 0 < req[3] <= 0xffffffff or req[4] == 0 or req[5] != len(data) or not 0 < len(data) <= 480 or req[6] != 0:
            raise ValueError("snapshot request shape differs")
        if not uints(reply, 4) or reply[0] != 0 or handle_kind(reply[1]) != 6 or reply[2:] != [len(data), 0]:
            raise ValueError("snapshot success/byte count differs")
        identity = (role, reply[1])
        if identity in snapshots and snapshots[identity] != value:
            raise ValueError("immutable snapshot handle has rebound proof")
        if seq in call_sequences or seq in snapshot_sequences and snapshot_sequences[seq] != value:
            raise ValueError("Snapshot capture sequence is rebound/replayed")
        snapshots[identity] = value
        snapshot_sequences[seq] = value
        return reply[1], data

    for event in ordinary:
        if not isinstance(event, dict) or set(event) != {"type", "role", "call", "snapshot", "header_snapshot"} or event["type"] != "ordinary_call" or type(event["role"]) is not int or event["role"] not in (2, 11):
            raise ValueError("ordinary event kind/field/role residue")
        if cleaned:
            raise ValueError("call after child LA cleanup")
        role = event["role"]
        req, reply = call(event["call"], role)
        target, control, ticks, epoch, inline0, inline1, descriptor, _ = req
        operation = control & 0xffffffff
        kind = handle_kind(target)
        is_start = role == 11 and kind == 1 and target & 0xffffff == 4 and operation == 14
        if pending_refusal is not None and not (is_start or role == 2 and kind == 20 and operation == 9):
            raise ValueError("ordinary Start refusal lacks same-body retry")
        if operation == 0xffffff00 and kind in (21, 17):
            if req[1:] != [0xffffff00, 0, 0, 0, 0, 0, 0] or reply != [0, 0, 0, 0] or event["snapshot"] is not None or event["header_snapshot"] is not None:
                raise ValueError("Close wire is not canonical empty success")
            if kind == 21:
                if role != 2 or not building or not cancelled or not queried_closed or acknowledged or target in source_closes:
                    raise ValueError("early/replayed/foreign Source Close")
                source_closes.add(target)
            else:
                if role != 11 or header is None or target != header[1] or not acknowledged:
                    raise ValueError("child LA cleanup is absent, early or foreign")
                cleaned = True
            continue
        if event["snapshot"] is None or not 0 < epoch <= 0xffffffff or ticks == 0:
            raise ValueError("consumer lacks bounded descriptor snapshot")
        snap_handle, data = snapshot(event["snapshot"], role, event["call"]["sequence"])
        if snap_handle != descriptor:
            raise ValueError("descriptor differs from immutable snapshot")
        if is_start:
            if building or acknowledged or control >> 56 or ((control >> 32) & 0xff) != 1 or ((control >> 40) & 0xff) != 2 or inline0 == 0 or inline0 in requests or inline1 == 0:
                raise ValueError("Begin Start shape/replay/sequence differs")
            if launch is not None and launch != inline1:
                raise ValueError("assembler launch selector changed")
            if len(data) not in (96, 136):
                raise ValueError("Start descriptor length differs")
            u = lambda offset, length: int.from_bytes(data[offset:offset+length], "little")
            p, offset, length = ordinary_words(data[32:56])
            count = 1 if p in (1, 7) else 2
            if (u(0,4), u(4,2), u(6,2), u(8,2), u(10,2), u(12,4), u(16,4), u(20,4), u(24,8)) != (24,32,0,3,count,32,56,56+40*count,0) or ((control >> 48) & 0xff) != count:
                raise ValueError("Start descriptor fixed fields differ")
            if p not in phase_order or p == 0:
                raise ValueError("unknown ordinary phase")
            current_rank, next_rank = phase_order[phase], phase_order[p]
            if next_rank < current_rank or next_rank > current_rank + 1:
                raise ValueError("missing/replayed/out-of-order ordinary phase")
            if next_rank == current_rank and p not in offsets and p != 6:
                raise ValueError("Header/Finalize phase cannot repeat")
            if next_rank == current_rank + 1 and phase in offsets and offsets[phase] != header[chunk_header_index[phase]]:
                raise ValueError("ordinary chunk phase is incomplete")
            attachments = []
            for i in range(count):
                at = 56 + 40*i
                attachments.append((u(at,8),u(at+8,8),u(at+16,8),u(at+24,8),u(at+32,4),u(at+36,1),u(at+37,1),u(at+38,2)))
            h = attachments[0]
            if handle_kind(h[0]) != 6 or h[1:] != (1,ticks,0,epoch,0,0,0):
                raise ValueError("Header attachment is not exact READ Borrow")
            if event["header_snapshot"] is None:
                raise ValueError("public ordinary Header snapshot absent")
            hh, hb = snapshot(event["header_snapshot"], 11, event["call"]["sequence"])
            hw = ordinary_words(hb[:88])
            if (h[0] != hh or len(hb) != 264 or len(hw) != 11 or hw[0] != 2
                    or handle_kind(hw[1]) != 17 or not all(hw[i] > 0 for i in range(2,10))
                    or hw[4] > 0xffffffff or not 128 <= hw[10] <= 65_536 or len(hb[232:264]) != 32):
                raise ValueError("public ordinary Header shape differs")
            if epoch != hw[4] or ticks > hw[5] or \
                event["snapshot"]["call"]["request"][2:4] != [ticks, epoch] or \
                event["header_snapshot"]["call"]["request"][3] != hw[4] or \
                not 0 < event["header_snapshot"]["call"]["request"][2] <= hw[5]:
                raise ValueError("Start or Header Snapshot deadline exceeds Header")
            if header is not None and (header != hw or header_handle != hh or header_bytes != hb):
                raise ValueError("ordinary Header/child LA/digest changed")
            if p == 1 and (offset != 0 or length != 264) or p == 7 and (offset != 0 or length != 0):
                raise ValueError("Header/Finalize bounds differ")
            if p in offsets:
                b = attachments[1]
                limit = hw[chunk_header_index[p]]
                if (handle_kind(b[0]) != 6 or b[1:] != (1,ticks,1,epoch,0,0,0)
                        or offset != offsets[p] or length == 0 or offset > (1 << 64) - 1 - length
                        or offset + length > limit):
                    raise ValueError("chunk Borrow or contiguous bounds differ")
            if p == 6:
                s = attachments[1]
                if handle_kind(s[0]) != 21 or s[1:] != (0,0,0,0,1,0,0) or offset != len(moved) or length != 0 or s[0] in moved:
                    raise ValueError("Source exact Move/index differs")
            semantic = (target, control, inline0, inline1, data[:56], hh, hb,
                        tuple((a[0], a[1], a[3], a[5], a[6], a[7]) for a in attachments))
            if pending_refusal is not None and semantic != pending_refusal:
                raise ValueError("ordinary Start refusal retry body changed")
            if reply == [10, 0, 0, 0]:
                pending_refusal = semantic
                continue
            if reply[0] != 0 or handle_kind(reply[1]) != 3 or reply[2:] != [0, 0] or reply[1] in invocation_handles:
                raise ValueError("Start lacks fresh actual Invocation success")
            pending_refusal = None
            launch = inline1; requests.add(inline0); invocation_handles.add(reply[1])
            phase = p; header, header_handle, header_bytes = hw, hh, hb
            if p in offsets:
                offsets[p] += length
            if p == 6:
                moved.add(attachments[1][0])
        elif role == 2 and kind == 20 and operation == 9:
            if reply[0] != 0 or event["header_snapshot"] is not None or control != 9 or inline0 != 0 or inline1 != 0 or len(data) != 64 or header is None:
                raise ValueError("MM ordinary control shape differs")
            w = ordinary_words(data); action = w[0]
            if event["snapshot"]["call"]["request"][2:4] != [ticks, epoch]:
                raise ValueError("MM Snapshot deadline differs from consumer")
            if pending_refusal is not None and (action not in (1,3) or building):
                raise ValueError("ordinary Start refusal permits only Reserved observation")
            if w[7] != 0 or action not in (1,2,3,4,5,6) or reply[1] == 0 or reply[2] not in range(1,7):
                raise ValueError("MM action/result shape differs")
            if key is not None and (reply[1] != key or action != 1 and w[1 if action == 6 else 2] != key):
                raise ValueError("MM creator key changed")
            if action in (1,2):
                if handle_kind(w[1]) != 2 or w[3:7] != [launch,header[1],header[2],header[3]]:
                    raise ValueError("MM selector differs from actual assembler Header")
            elif action != 6 and (w[1] != 0 or w[3:7] != [0,0,0,0]):
                raise ValueError("held MM key selector has residue")
            if action == 1:
                if building or acknowledged or w[2] != 0 or reply[2:] != [1,0] \
                    or validated and validate_binding != (target, tuple(w[2:7])):
                    raise ValueError("Validate does not establish Reserved key")
                if not validated:
                    key = reply[1]; validate_binding = (target, tuple(w[2:7])); validated = True
            elif action == 2:
                if not validated or building or phase != 7 or not moved or reply[2] != 2 or reply[3] >> 32 == 0:
                    raise ValueError("Begin lacks complete inputs or actual Building AS")
                address_space = reply[3]; building = True
            elif action == 6:
                # Public action6 success is bounded wire evidence, not a PTE/physical ledger read.
                if not building or initial_stack or cancelled or physical_closed or w[3:] != [1,1,1,0,0] \
                    or w[2] % 4096 or w[2] < 8192 or w[2] + 8192 > 1 << 38 \
                    or reply[2:] != [2,address_space]:
                    raise ValueError("initial Stack lacks exact retained key/AS, MM window and dual guards")
                initial_stack = True
            elif action == 3 and not building:
                if not validated or reply[2:] != [1,0]:
                    raise ValueError("pre-Building Query lacks original Reserved key")
            else:
                if not building or reply[3] != address_space:
                    raise ValueError("terminal observation lacks original Building AS")
                # PhysicalClosed is terminal even when first observed by Query before Cancel.
                if physical_closed and reply[2] != 5:
                    raise ValueError("PhysicalClosed observation regressed")
                if reply[2] == 5:
                    physical_closed = True
                if action == 4:
                    if acknowledged or reply[2] not in (2,3,4,5):
                        raise ValueError("Cancel lacks actual ordinary observation")
                    cancelled = True
                    if reply[2] == 5:
                        queried_closed = True
                elif action == 3:
                    # ACK retains this original key's terminal observation until a
                    # successor retires it. Only the same PhysicalClosed can replay.
                    if reply[2] not in (2,3,4,5) or acknowledged and reply[2] != 5:
                        raise ValueError("Query is not a held live observation")
                    if cancelled and reply[2] == 5:
                        queried_closed = True
                else:
                    if acknowledged or not cancelled or not queried_closed or len(source_closes) != len(moved) or reply[2] != 5:
                        raise ValueError("ACK lacks PhysicalClosed and actual Source Close")
                    acknowledged = True
        else:
            raise ValueError("unknown ordinary consumer/call residue")
    if pending_refusal is not None or not all((validated, building, initial_stack, cancelled, queried_closed, acknowledged, cleaned)) or phase != 7 or not moved:
        raise ValueError("ordinary proof incomplete")


NAMESPACE_MAINLINE_SCOPE = "M1 native Namespace content read public NativeTrapFrame and wire observation"
NAMESPACE_MAINLINE_MARKER = "M1_NATIVE_NAMESPACE_MAINLINE_PASS"


def uint_words(value, count):
    return isinstance(value, list) and len(value) == count and all(type(x) is int and 0 <= x < 1 << 64 for x in value)


def validate_namespace_completion_record(data, expected_process):
    """Decode the public v1 completion bytes needed for this healthy Published D90 case."""
    if data is None or len(data)!=1280 or data[:8]!=b"SOSCOMP1" or int.from_bytes(data[8:12],"little")!=1 or int.from_bytes(data[12:16],"little")!=1280:
        raise ValueError("Process ReadCompletion did not return one canonical public record")
    u16=lambda at:int.from_bytes(data[at:at+2],"little")
    u32=lambda at:int.from_bytes(data[at:at+4],"little")
    u64=lambda at:int.from_bytes(data[at:at+8],"little")
    def identity(at):
        if u16(at)!=4 or u16(at+2)!=0 or u32(at+8)==0 or u64(at+12)==0:
            raise ValueError("completion record contains an invalid public Process identity")
        return (u32(at+4),u32(at+8),u64(at+12))
    def object_identity(at, expected_kind=None):
        kind=u16(at)
        if u16(at+2)!=0 or u32(at+8)==0 or (expected_kind is not None and kind!=expected_kind):
            raise ValueError("completion record contains an invalid public object identity")
        return (kind,u32(at+4),u32(at+8))
    identities={at:identity(at) for at in (16,36,664,696,828)}
    process=(expected_process[0],expected_process[1],u64(28))
    if any(value!=process for value in identities.values()):
        raise ValueError("termination/finalized/handle/AS closure identities differ from the received process")
    if u32(56)!=1 or u32(60)!=1 or u64(64)!=1 or u64(72)==0:
        raise ValueError("D90 does not record ProcessSelf ExitDeclared status 1 and a lifecycle epoch")
    if u32(80)!=1 or u32(92)!=1:
        raise ValueError("normal D90 must retain its address-space and launch context")
    term_space=(u32(84),u32(88))
    if term_space[1]==0 or u32(96)!=2 or u64(100)==0 or u64(108)==0 or u64(116)==0 or u32(124)==0 or u64(128)==0:
        raise ValueError("D90 context is not the canonical nonzero SYSTEM launch identity")
    if u64(100)!=u64(128) or object_identity(136,4)!=(4,expected_process[0],expected_process[1]):
        raise ValueError("SYSTEM context identity does not name the received process/package")
    attachments=u32(148)
    present=0
    for index in range(32):
        at=152+index*16
        flag=u32(at)
        if flag not in (0,1): raise ValueError("completion attachment presence flag is invalid")
        if flag:
            present+=1
            object_identity(at+4)
        elif any(data[at+4:at+16]):
            raise ValueError("absent completion attachment has nonzero residue")
    if present!=attachments:
        raise ValueError("completion attachment count differs from its public slots")
    if u32(684)==0 or u64(688)==0 or u32(780)==0 or data[716:748]==data[748:780]:
        raise ValueError("finalized process lacks real thread/handle closure evidence")
    if u32(784)!=1 or u32(788) not in (1,2) or (u32(788)==1 and u32(792)==0) or (u32(788)==2 and u32(792)!=0):
        raise ValueError("address-space closure is not the normal Published completion class")
    if (u32(856),u32(860))!=term_space or u32(864)==0 or u32(872)==0 or u64(876)==0 or u64(884)==0:
        raise ValueError("published address-space closure identity or root mapping is incomplete")
    digest_ranges=((796,828),(892,924),(924,956),(956,988),(988,1020),(1020,1052),(1052,1084),(1188,1220))
    if any(not any(data[start:end]) for start,end in digest_ranges):
        raise ValueError("published address-space closure has an empty required digest")
    leaves,unique,scrub,retained,remaining_attachments,remaining_owners=(u32(at) for at in (1084,1088,1092,1096,1100,1104))
    if not leaves or not unique or unique>leaves or not scrub or retained or remaining_attachments or remaining_owners:
        raise ValueError("published address-space closure retains resources or lacks scrub evidence")
    if u32(1112)==0 or u32(1116)!=0:
        raise ValueError("Published historical owner or pending closure is incomplete")
    if not any(data[1120:1152]) or not any(data[1188:1220]):
        raise ValueError("Published thread-set or release closure digest is empty")
    if u32(1152)>0 and not any(data[1156:1188]):
        raise ValueError("Published current-view count has no matching closure digest")
    if u32(1220)!=0 or any(data[1224:1244]):
        raise ValueError("non-provider Namespace consumer must have canonical absent IPC closure")
    if u32(1244)!=0 or any(data[1248:1272]) or any(data[1272:1280]):
        raise ValueError("device closure or reserved record tail differs from the no-device profile")
    return u64(28)


def validate_native_namespace_mainline_events(events, expected, fixture_pins):
    """Validate a bounded public trace against this run's original-producer fixtures.

    TakeResult has no CallId, so this scope accepts only the frozen one-frame,
    one-outstanding-cursor sequence and joins events by order and local handles.
    """
    prefix = 1 + 2 * len(SYSTEM_ROLES)
    validate_events(events[:prefix] + [{"type": "post_nine_restore"}, {"type": "finish"}], expected)
    if len(events) < prefix + 4 or events[prefix] != {"type": "post_nine_restore"}:
        raise ValueError("Namespace trace does not begin after the exact nine-Ready prefix")
    if (len(events) < 3 or not isinstance(events[-3],dict) or events[-3].get("type") != "namespace_post_ack_restore"
            or events[-2:] != [{"type": "namespace_mainline_complete"},
                              {"type": "namespace_mainline_finish"}]):
        raise ValueError("Namespace mainline completion/finish absent")
    sequence = 0
    ready_frames={event["role"]:event["frame"] for event in events[:prefix] if event["type"]=="ready_request"}
    frames = set()
    receives, takes, controls, completion_reads, completion_acks, waits, reply_commits = [], [], [], [], [], [], []
    namespace_reads = 0
    namespace_exits = []
    binding_calls = []
    grant_calls = []
    starts, namespace_closes, invocation_closes, reply_closes, buffer_closes, snapshots = [], [], [], [], [], []
    public_calls=[]
    post_ack_restores=[]
    for event in events[prefix + 1:-2]:
        if isinstance(event,dict) and event.get("type")=="namespace_post_ack_restore":
            if (set(event)!={"type","frame","sepc"} or type(event["frame"]) is not int
                    or type(event["sepc"]) is not int or event["frame"]<=0 or event["frame"]%8
                    or event["sepc"]<=0 or event["sepc"]%2):
                raise ValueError("post-ACK restore is not a canonical public frame observation")
            post_ack_restores.append(event)
            continue
        if isinstance(event, dict) and event.get("type") == "namespace_exit":
            if (set(event) != {"type", "frame", "sepc", "status", "requested_reason"}
                    or type(event["frame"]) is not int or event["frame"] <= 0
                    or type(event["sepc"]) is not int or event["sepc"]<=0 or event["sepc"]%2
                    or type(event["status"]) is not int or type(event["requested_reason"]) is not int):
                raise ValueError("ProcessExitDeclare observation has residue")
            namespace_exits.append(event)
            continue
        if isinstance(event,dict) and event.get("type")=="namespace_wait":
            if (set(event)!={"type","sequence","frame","sepc_before","sepc_after","request","reply"}
                    or type(event["sequence"]) is not int or event["sequence"]<=sequence
                    or type(event["frame"]) is not int or event["frame"]<=0 or event["frame"]%8
                    or type(event["sepc_before"]) is not int or event["sepc_before"]<=0 or event["sepc_before"]%2
                    or type(event["sepc_after"]) is not int or event["sepc_after"]!=event["sepc_before"]+4
                    or not uint_words(event["request"],8) or not uint_words(event["reply"],4)):
                raise ValueError("WaitControl observation has noncanonical public frame fields")
            sequence=event["sequence"]
            waits.append(event)
            frames.add(event["frame"])
            continue
        if not isinstance(event, dict) or event.get("type") != "namespace_public_call" or set(event) != {
                "type", "sequence", "frame", "sepc_before", "sepc_after", "request", "reply",
                "user_bytes_hex", "result_bytes_hex"}:
            raise ValueError("Namespace trace has unknown event or field residue")
        if type(event["sequence"]) is not int or event["sequence"] <= sequence:
            raise ValueError("Namespace calls are replayed or out of capture order")
        sequence = event["sequence"]
        frame = event["frame"]
        if type(frame) is not int or frame <= 0 or frame % 8:
            raise ValueError("Namespace call has invalid public NativeTrapFrame address")
        frames.add(frame)
        before, after = event["sepc_before"], event["sepc_after"]
        if type(before) is not int or before <= 0 or before % 2 or type(after) is not int or after != before + 4:
            raise ValueError("Namespace call did not restore the same frame at PC+4")
        req, reply = event["request"], event["reply"]
        if not uint_words(req, 8) or not uint_words(reply, 4):
            raise ValueError("Namespace call registers are not canonical public words")
        public_calls.append(event)
        for key in ("user_bytes_hex", "result_bytes_hex"):
            value = event[key]
            if value is not None and (not isinstance(value, str) or len(value) % 2 or
                                      not re.fullmatch(r"(?:[0-9a-f]{2})*", value)):
                raise ValueError("Namespace copied bytes are malformed")
        kind, operation = (req[0] >> 48) & 0xffff, req[1] & 0xffffffff
        if kind == 1 and operation == 0:
            receives.append(event)
        if kind == 3 and operation == 2:
            takes.append(event)
        if kind == 2 and operation == 1:
            reply_commits.append(event)
        if kind == 6 and operation == 2:
            controls.append(event)
        if kind == 4 and operation == 5:
            completion_reads.append(event)
        if kind == 4 and operation == 6:
            completion_acks.append(event)
        if kind == 13 and operation == 1:
            namespace_reads += 1
        if kind == 13 and operation == 3:
            binding_calls.append(event)
        if kind == 13 and operation == 2:
            grant_calls.append(event)
        if kind == 13 and operation == 1:
            starts.append(event)
        if operation == 0xffffff00:
            if kind == 13: namespace_closes.append(event)
            if kind == 3: invocation_closes.append(event)
            if kind == 2: reply_closes.append(event)
            if kind == 6: buffer_closes.append(event)
        if kind == 4 and operation == 1:
            snapshots.append(event)
    def decoded(value):
        if value is None:
            return None
        return bytes.fromhex(value)
    if not isinstance(fixture_pins,dict) or set(fixture_pins)!={b"/app/program/app",b"/deps/answer/lib/answer.so"}:
        raise ValueError("Namespace expected fixtures must name exactly the selected app and dependency")
    expected_files={b"/app/program/app":fixture_pins[b"/app/program/app"]["bytes"],
                    b"/deps/answer/lib/answer.so":fixture_pins[b"/deps/answer/lib/answer.so"]["bytes"]}
    for path, pin in fixture_pins.items():
        if (path not in expected_files or not isinstance(pin, dict) or set(pin)!={"path","bytes","sha256"}
                or not isinstance(pin["bytes"],bytes) or sha(pin["bytes"])!=pin["sha256"]
                or not isinstance(pin["path"],str) or not re.fullmatch(r"[0-9a-f]{64}",pin["sha256"])):
            raise ValueError("Namespace expected content is not pinned to this producer's public fixture receipt")
    path_candidates=[event for event in public_calls if ((event["request"][0]>>48)&0xffff)==4
                     and (event["request"][1]&0xffffffff)==1
                     and decoded(event["user_bytes_hex"]) in expected_files]
    if len(path_candidates)!=2 or len({event["frame"] for event in path_candidates})!=1:
        raise ValueError("one dynamic caller frame did not Snapshot the two exact public paths")
    child_frame=path_candidates[0]["frame"]
    if len(namespace_exits)!=1 or namespace_exits[0]["frame"]!=child_frame:
        raise ValueError("exactly one normal ProcessExitDeclare must belong to the unique dynamic frame")
    all_namespace_starts=starts
    if len(all_namespace_starts)!=2 or any(event["frame"]!=child_frame for event in all_namespace_starts):
        raise ValueError("Namespace mainline must contain exactly two total Starts on one unique dynamic frame")
    starts=list(all_namespace_starts)
    if len(takes)!=2 or any(event["frame"]!=child_frame for event in takes):
        raise ValueError("exactly two TakeResult calls must belong to the unique dynamic frame")
    takes=list(takes)
    if len(waits)!=2 or any(event["frame"]!=child_frame for event in waits):
        raise ValueError("exactly two WaitControl calls must belong to the unique dynamic frame")
    # The resident loader can read its configuration through the same Namespace provider
    # before the application starts. Bind this proof to the application's two actual Starts.
    first_start, last_take = starts[0]["sequence"], takes[-1]["sequence"]
    reply_closes=[event for event in reply_closes if event["frame"]==ready_frames[11]]
    namespace_closes=[event for event in namespace_closes if event["frame"]==child_frame]
    invocation_closes=[event for event in invocation_closes if event["frame"]==child_frame]
    provider_buffer_closes=[event for event in buffer_closes
                            if event["frame"]==ready_frames[11] and event["sequence"]>first_start]
    buffer_closes=[event for event in buffer_closes if event["frame"]==child_frame]
    namespace_reads=sum(1 for event in public_calls if event["frame"]==child_frame and
                        (event["request"][0]>>48)&0xffff==13 and (event["request"][1]&0xffffffff)==1)
    grant_calls=[event for event in grant_calls if event["frame"]==child_frame]
    completion_reads=[event for event in completion_reads if event["frame"]==ready_frames[1]]
    completion_acks=[event for event in completion_acks if event["frame"]==ready_frames[1]]
    binding_calls=[event for event in binding_calls
                   if first_start < event["sequence"] < last_take]
    receives=[event for event in receives if first_start < event["sequence"] < last_take
              and (lambda data: data is not None and len(data)>=192 and
                   int.from_bytes(data[12:16],"little")==1 and
                   int.from_bytes(data[16:20],"little")==1)(decoded(event["result_bytes_hex"]))]
    if (len(takes)!=2 or len(receives)!=2 or len(controls)<2 or namespace_reads!=2 or len(frames)<2
            or len(completion_reads)!=1 or len(completion_acks)!=1 or len(namespace_exits)!=1):
        raise ValueError("Namespace trace lacks two reads/results, content copies, or completion read/ACK")
    received = []
    for event in receives:
        data = decoded(event["result_bytes_hex"])
        if data is None or len(data) < 224 or len(data) > 4096:
            raise ValueError("Endpoint Receive did not return a bounded public envelope")
        if event["reply"][0]!=0 or event["reply"][2]!=len(data):
            raise ValueError("Endpoint Receive result byte count differs from its exact envelope")
        if (event["request"][0]>>48)!=1 or (event["request"][0]&0xffffff)!=7 or ((event["request"][0]>>24)&0xffffff)==0:
            raise ValueError("Namespace provider Receive did not use its actual slot-7 Endpoint")
        reply_raw=event["reply"][1]
        if (reply_raw>>48)!=2 or ((reply_raw>>24)&0xffffff)==0:
            raise ValueError("Namespace provider Receive did not return its local Reply capability")
        u16 = lambda at: int.from_bytes(data[at:at+2], "little")
        u32 = lambda at: int.from_bytes(data[at:at+4], "little")
        u64 = lambda at: int.from_bytes(data[at:at+8], "little")
        inline_n, desc_n, attach_n = data[20], data[21], data[22]
        if (u32(0),u16(4),u32(8),u32(12),u32(16),inline_n,desc_n,attach_n,data[23]) != (3,192,len(data),1,1,2,1,2,0):
            raise ValueError("ReceivedInvocationEnvelope is not canonical Namespace Read")
        if u32(44)==0 or u32(28)==0 or u32(48)==0 or u64(56)==0:
            raise ValueError("received Namespace generation/deadline/selector is zero")
        if u32(24)!=0 or u32(52)!=0 or data[6:8]!=b"\x01\x00":
            raise ValueError("received Namespace flags or reserved fields differ")
        total=192 + inline_n*8 + desc_n*8 + attach_n*8
        if total != len(data) or u64(192)!=0 or u64(200)!=64 or u64(208)==0:
            raise ValueError("received Namespace scalar/descriptor framing differs")
        path_length=u64(208); requested=u64(200)
        path_buffer=u64(216); namespace=u64(224)
        if not 0<path_length<=480 or not 1<=requested<=480 or (path_buffer>>48)&0xffff != 6 or (namespace>>48)&0xffff != 13:
            raise ValueError("received Namespace Read handles or bounds differ")
        origin=data[80:136]; sender=data[136:192]
        if (origin != sender or int.from_bytes(origin[4:8],"little")==0 or origin[8:12]!=b"\x02\x00\x00\x00"
                or int.from_bytes(origin[12:16],"little")==0
                or any(int.from_bytes(origin[at:at+8],"little")==0 for at in (16,32,40,48))
                or origin[16:24]!=origin[48:56] or origin[24:32]!=origin[40:48]):
            raise ValueError("Namespace Read is delegated or not from an authenticated SYSTEM Process")
        received.append({"event":event,"bytes":data,"slot":u32(40),"generation":u32(44),"path_length":path_length,
                         "requested":requested,"path_buffer":path_buffer,"namespace":namespace,"reply_raw":reply_raw,
                         "origin_slot":int.from_bytes(origin[0:4],"little"),
                         "origin_generation":int.from_bytes(origin[4:8],"little"),"origin":origin})
    if len(received)!=2 or len({(r["origin_slot"],r["origin_generation"]) for r in received})!=1:
        raise ValueError("the two Namespace reads do not share one authenticated caller process")
    if any(item["event"]["frame"]!=ready_frames[11] for item in received):
        raise ValueError("Namespace provider Receive did not run on the actual Assembler Native frame")
    reply_raws={item["reply_raw"] for item in received}
    reply_commits=[event for event in reply_commits
                   if event["frame"]==ready_frames[11] and event["request"][0] in reply_raws]
    if len(reply_commits)!=2:
        raise ValueError("provider did not commit exactly the two received Replies on the Assembler frame")
    if len({(r["slot"],r["generation"]) for r in received})!=2:
        raise ValueError("Namespace provider received a replayed call identity")
    if len(binding_calls)!=2:
        raise ValueError("provider did not DescribeBinding both real call identities")
    if any(event["frame"]!=ready_frames[11] for event in binding_calls):
        raise ValueError("DescribeBinding did not run on the same actual Assembler Native frame")
    for item, event in zip(received,binding_calls):
        req, reply = event["request"], event["reply"]
        if ((req[4],req[5]) != (item["slot"],item["generation"]) or reply[0]!=0 or not all(reply[1:4])
                or reply[2]!=int.from_bytes(item["origin"][16:24],"little")
                or reply[3]!=int.from_bytes(item["origin"][40:48],"little")):
            raise ValueError("DescribeBinding does not match the exact received call and actual metadata")
    child_snapshots=[event for event in snapshots if event["frame"]==child_frame]
    provider_snapshots=[event for event in snapshots
                        if event["frame"]==ready_frames[11] and event["sequence"]>first_start]
    for index,(item,start,wait,commit,take) in enumerate(zip(received,starts,waits,reply_commits,takes)):
        req=wait["request"]
        if (req[7]!=1 or req[0]!=4 or req[3]>>48!=3 or req[4]!=1 or req[6]!=0
                or req[3]!=start["reply"][1] or req[1]!=int.from_bytes(item["bytes"][32:40],"little")
                or req[2]!=int.from_bytes(item["bytes"][28:32],"little") or wait["reply"][0]!=0
                or wait["reply"][1]!=0 or wait["reply"][2]==0 or wait["reply"][3]!=(1<<32)):
            raise ValueError("actual InvocationTerminal WaitControl does not bind its local invocation and Receive E")
        if not (events.index(start)<events.index(item["event"])<events.index(wait)<events.index(take)):
            raise ValueError("single-outstanding Namespace Start/Receive/Reply/Wait/TakeResult order differs")
        commit_req=commit["request"]
        if (commit_req[0]!=item["reply_raw"] or commit_req[0]>>48!=2 or commit_req[1]!=(1|(2<<40)|(1<<48))
                or commit_req[2]!=0 or commit_req[3]!=0 or commit_req[4:6]!=[64,0]
                or commit_req[6]>>48!=6 or commit["reply"][0]!=0):
            raise ValueError("provider Reply is not a successful canonical Reply::Commit")
        if start["request"][1]!=(1|(1<<32)|(2<<40)|(2<<48)) or start["request"][2]!=int.from_bytes(item["bytes"][32:40],"little") or start["request"][3]!=int.from_bytes(item["bytes"][28:32],"little"):
            raise ValueError("Namespace Start mode or deadline differs from the received attempt")
        provider_cursor_snapshots=[event for event in provider_snapshots
            if events.index(item["event"])<events.index(event)<events.index(commit)]
        if sorted(len(decoded(event["user_bytes_hex"]) or b"") for event in provider_cursor_snapshots)!=[64,72]:
            raise ValueError("one active Namespace Read cursor did not snapshot exactly its 64-byte body and 72-byte move descriptor")
        body_snapshot=next(event for event in provider_cursor_snapshots
            if len(decoded(event["user_bytes_hex"]) or b"")==64)
        descriptor_snapshot=next(event for event in provider_cursor_snapshots
            if len(decoded(event["user_bytes_hex"]) or b"")==72)
        if not (events.index(body_snapshot)<events.index(wait)
                and events.index(descriptor_snapshot)<events.index(wait)):
            raise ValueError("client WaitControl preceded a provider response snapshot")
        descriptor=decoded(descriptor_snapshot["user_bytes_hex"])
        du16=lambda at:int.from_bytes(descriptor[at:at+2],"little")
        du32=lambda at:int.from_bytes(descriptor[at:at+4],"little")
        du64=lambda at:int.from_bytes(descriptor[at:at+8],"little")
        if ((du32(0),du16(4),du16(6),du16(8),du16(10),du32(12),du32(16),du32(20),du64(24))
                !=(25,32,0,0,1,0,32,72,0)
                or du64(32)!=body_snapshot["reply"][1] or du64(40)!=1
                or du64(48)!=int.from_bytes(item["bytes"][32:40],"little")
                or du64(56)!=0 or du32(64)!=int.from_bytes(item["bytes"][28:32],"little")
                or descriptor[68:72]!=b"\x01\x00\x00\x00"
                or descriptor_snapshot["reply"][1]!=commit_req[6]):
            raise ValueError("Reply did not Move its exact same-E immutable response Snapshot")
        close_event=next((event for event in provider_buffer_closes
            if event["request"][0]==descriptor_snapshot["reply"][1]),None)
        if close_event is None or not (events.index(commit)<events.index(close_event)):
            raise ValueError("provider did not close the descriptor after Reply consumed its observation")
        if index+1<len(received) and events.index(close_event)>events.index(received[index+1]["event"]):
            raise ValueError("provider started a second Receive before closing the prior descriptor")
    if (len(starts)!=2 or len(child_snapshots)!=4 or len(provider_snapshots)!=4
            or sorted(len(decoded(event["user_bytes_hex"]) or b"") for event in provider_snapshots)!=[64,64,72,72]
            or len(namespace_closes)!=1 or len(invocation_closes)!=2 or reply_closes or len(provider_buffer_closes)!=2):
        raise ValueError("client did not use two bounded reads with path/descriptor snapshots and close their Invocations/Namespace")
    if any(event["reply"][0]!=0 for event in namespace_closes+invocation_closes+provider_buffer_closes+buffer_closes):
        raise ValueError("known Close returned a non-success public status")
    namespace_raws={event["request"][0] for event in starts}
    if len(namespace_raws)!=1 or namespace_closes[0]["request"][0] not in namespace_raws:
        raise ValueError("Namespace Close does not target the same local capability used for both reads")
    if any(event["request"][0] not in namespace_raws or event["request"][1]!=2
           or event["request"][2:4]!=[0,0] or event["reply"][3]!=0 for event in grant_calls):
        raise ValueError("DescribeGrant was not the canonical marker-zero intrinsic on the actual Namespace")
    if any(event["request"][0]!=item["namespace"] or event["request"][1]!=(3|(2<<40))
           or event["request"][2:4]!=[0,0] for item,event in zip(received,binding_calls)):
        raise ValueError("DescribeBinding was not the canonical marker-zero intrinsic on the actual Namespace")
    invocation_raws={event["request"][0] for event in takes}
    started_invocations={event["reply"][1] for event in starts}
    if (started_invocations!=invocation_raws or
            {event["request"][0] for event in invocation_closes}!=invocation_raws):
        raise ValueError("Invocation Close does not consume the exact local TakeResult handles")
    if {event["request"][0] for event in reply_commits}!={item["reply_raw"] for item in received}:
        raise ValueError("provider Reply Commit is not bound to its Receive-returned local Reply")
    if not grant_calls:
        raise ValueError("consumer did not DescribeGrant the actual Namespace")
    grant_deadlines=set()
    for event in grant_calls:
        reply=event["reply"]
        if reply[0]!=0 or reply[1]==0 or reply[2]==0 or reply[3]!=0:
            raise ValueError("DescribeGrant did not return canonical actual deadline words")
        grant_deadlines.add((reply[1],reply[2]))
    if len(grant_calls)!=2 or len(grant_deadlines)!=1 or any((int.from_bytes(r["bytes"][32:40],"little"),int.from_bytes(r["bytes"][28:32],"little")) not in grant_deadlines for r in received):
        raise ValueError("Namespace Read refreshed or changed the actual DescribeGrant deadline")
    expected_identity=(received[0]["origin_slot"],received[0]["origin_generation"])
    completion_exit=validate_namespace_completion_record(decoded(completion_reads[0]["result_bytes_hex"]),expected_identity)
    completion_data=decoded(completion_reads[0]["result_bytes_hex"])
    origin=received[0]["origin"]
    if (completion_data[100:108]!=origin[24:32] or completion_data[108:116]!=origin[16:24]
            or completion_data[116:124]!=origin[32:40] or completion_data[124:128]!=origin[12:16]
            or completion_data[128:136]!=origin[40:48] or received[1]["origin"]!=origin):
        raise ValueError("Completion System context differs from the two authenticated Read origins")
    if namespace_exits[0]["status"]!=1 or namespace_exits[0]["requested_reason"]!=0:
        raise ValueError("ProcessExitDeclare frame differs from the selected native answer's public status 1")
    if completion_reads[0]["request"][4]!=completion_exit or completion_acks[0]["request"][4]!=completion_exit:
        raise ValueError("ReadCompletion/ACK do not name the exact public D90 exit identity")
    if completion_acks[0]["reply"] != [0,0,0,0]:
        raise ValueError("Process Completion ACK did not return canonical Success")
    if completion_reads[0]["frame"]!=ready_frames[1] or completion_acks[0]["frame"]!=ready_frames[1]:
        raise ValueError("PM Completion read/ACK did not use its actual PM Native frame")
    if len(post_ack_restores)!=1 or post_ack_restores[0]["frame"]!=ready_frames[1]:
        raise ValueError("completion ACK lacks a later real PM restore observation")
    # The next real restore callback is distinct even when the program reuses one ecall PC.
    # Observer ACK state is set only after emitting that call's own return and returning False.
    paths=[]
    for event in public_calls:
        req=event["request"]
        if ((req[0]>>48)&0xffff)==4 and (req[1]&0xffffffff)==1 and event["user_bytes_hex"]:
            try: value=bytes.fromhex(event["user_bytes_hex"]).decode("utf-8")
            except UnicodeDecodeError: continue
            if value.startswith("/"): paths.append((event["frame"],value.encode("utf-8")))
    observed_paths=[]
    for item in received:
        matches=[]
        for event in controls:
            req=event["request"]
            raw=req[0]
            data=decoded(event["result_bytes_hex"])
            if event["frame"]==item["event"]["frame"] and raw==item["path_buffer"] and data is not None and len(data)==item["path_length"] and event["reply"][1]==item["path_length"]:
                if event["reply"][0]!=0:
                    raise ValueError("provider path Buffer ReadControl returned an error")
                matches.append(data)
        if len(matches)!=1: raise ValueError("provider did not read the exact received path Buffer once")
        path=matches[0]
        if path not in expected_files or b"\0" in path:
            raise ValueError("Namespace provider path is outside the two public consumer files")
        observed_paths.append(path)
    if observed_paths!=list(expected_files):
        raise ValueError("Namespace requests are not the two ordered consumer/dependency paths")
    if [path for _,path in paths if path in expected_files] != observed_paths:
        raise ValueError("consumer did not Snapshot the same two exact public paths")
    descriptor_snapshot_events=[]
    for snapshot in child_snapshots:
        value=decoded(snapshot["user_bytes_hex"])
        if value is not None and len(value)==120:
            descriptor_snapshot_events.append((snapshot,value))
    path_snapshot_events=[]
    for snapshot in child_snapshots:
        value=decoded(snapshot["user_bytes_hex"])
        if value in expected_files:
            path_snapshot_events.append((snapshot,value))
    if len(descriptor_snapshot_events)!=2 or len(path_snapshot_events)!=2:
        raise ValueError("consumer did not Snapshot both exact paths and both 120-byte Read descriptors")
    child_frames={event["frame"] for event in child_snapshots+starts+takes+namespace_exits}
    if len(child_frames)!=1 or namespace_exits[0]["frame"] not in child_frames:
        raise ValueError("both reads and normal ProcessExitDeclare did not use one dynamic Native frame")
    for index,item in enumerate(received):
        path_event,path=path_snapshot_events[index]
        descriptor_event,descriptor=descriptor_snapshot_events[index]
        start=starts[index]
        h16=lambda at:int.from_bytes(descriptor[at:at+2],"little")
        h32=lambda at:int.from_bytes(descriptor[at:at+4],"little")
        h64=lambda at:int.from_bytes(descriptor[at:at+8],"little")
        if (h32(0),h16(4),h16(6),h16(8),h16(10),h32(12),h32(16),h32(20),h64(24)) != (25,32,0,1,2,32,40,120,0):
            raise ValueError("client Read descriptor header is not the frozen canonical ABI shape")
        if (path_event["frame"]!=start["frame"] or descriptor_event["frame"]!=start["frame"]
                or h64(32)!=len(path) or h64(40)!=path_event["reply"][1] or h64(80)!=start["request"][0]):
            raise ValueError("Read descriptor does not bind the exact path Snapshot and local Namespace")
        for at,rights in ((40,1),(80,0)):
            if h64(at+8)!=rights or h64(at+16)!=int.from_bytes(item["bytes"][32:40],"little"):
                raise ValueError("Read descriptor Borrow rights/deadline differ from received attempt")
            if h64(at+24)!=0 or int.from_bytes(descriptor[at+32:at+36],"little")!=int.from_bytes(item["bytes"][28:32],"little") or descriptor[at+36:at+40]!=b"\x00\x00\x00\x00":
                raise ValueError("Read descriptor operation/depth/reserved fields differ")
        if start["request"][4:6]!=[0,64] or start["request"][6]!=descriptor_event["reply"][1] or start["reply"][0]!=0 or (start["reply"][1]>>48)&0xffff!=3:
            raise ValueError("Namespace Start did not use the exact descriptor and bounded 64-byte Read")
    result_buffers=set()
    for index,event in enumerate(takes):
        call_frame=event["frame"]
        data=decoded(event["result_bytes_hex"])
        if (event["request"][1]!=(2|(3<<32)|(2<<40)) or event["reply"]!=[0,56,0,0]
                or event["request"][4]==0 or event["request"][5]<56):
            raise ValueError("TakeResult request/return is not the canonical public Receive ABI")
        if data is None or len(data)!=56 or int.from_bytes(data[0:4],"little")!=1 or int.from_bytes(data[4:6],"little")!=48 or int.from_bytes(data[8:12],"little")!=56 or int.from_bytes(data[12:16],"little")!=0 or int.from_bytes(data[16:20],"little")!=0 or int.from_bytes(data[20:24],"little")!=0 or data[24:26]!=b"\x01\x01":
            raise ValueError("TakeResult did not return one canonical successful Buffer result")
        if int.from_bytes(data[32:40],"little")!=64 or int.from_bytes(data[40:48],"little")!=0:
            raise ValueError("Namespace result count/eof differs from the requested ELF prefix")
        local_buffer=int.from_bytes(data[48:56],"little")
        result_buffers.add(local_buffer)
        if (local_buffer>>48)&0xffff != 6:
            raise ValueError("TakeResult attachment is not a client-local Buffer")
        client_reads=[read for read in controls if read["frame"]==call_frame and read["request"][0]==local_buffer]
        if len(client_reads)!=1 or client_reads[0]["reply"][0]!=0 or client_reads[0]["reply"][1]!=64:
            raise ValueError("client-local TakeResult Buffer is not read exactly once in the same frame")
        content=decoded(client_reads[0]["result_bytes_hex"])
        fixture=expected_files[observed_paths[index]]
        body_events=[snapshot for snapshot in provider_snapshots
            if len(decoded(snapshot["user_bytes_hex"]) or b"")==64]
        if content is None or len(content)!=64 or content!=fixture[:64] or decoded(body_events[index]["user_bytes_hex"])!=content:
            raise ValueError("Namespace ReadControl bytes differ from the exact public ELF64 prefix")
    expected_buffer_closes={event["reply"][1] for event in child_snapshots} | result_buffers
    if (len(expected_buffer_closes)!=6 or
            {event["request"][0] for event in buffer_closes}!=expected_buffer_closes):
        raise ValueError("client did not close both path and both result Buffer capabilities")
    exit_index=next(i for i,event in enumerate(events) if isinstance(event,dict) and event.get("type")=="namespace_exit")
    if any(events.index(event)>exit_index for event in namespace_closes+invocation_closes+buffer_closes):
        raise ValueError("a Namespace-related capability remained open at ProcessExitDeclare")
    if (events.index(namespace_closes[0])>exit_index
            or any(events.index(event)>exit_index for event in reply_closes)
            or max(events.index(event) for event in buffer_closes)>=events.index(namespace_closes[0])
            or max(events.index(event) for event in invocation_closes)>=events.index(namespace_closes[0])):
        raise ValueError("known Buffer/Reply/Namespace closes did not precede the normal exit")
    if not (events.index(namespace_closes[0])<exit_index<events.index(completion_reads[0])<events.index(completion_acks[0])<events.index(post_ack_restores[0])):
        raise ValueError("PM did not observe and ACK this normal D90 after all client closes")


def validate_ordinary_completion_consume_events(events, expected, fixture_pins, blake3_digest,
                                                previous_head=None):
    """Validate the old Namespace prefix and the exact public completion-consume wire."""
    namespace_types={"kernel_placement","ready_request","ready_reply","post_nine_restore",
        "namespace_public_call","namespace_wait","namespace_exit","namespace_post_ack_restore",
        "namespace_mainline_complete","finish"}
    old=[event for event in events if isinstance(event,dict) and event.get("type") in namespace_types]
    if old and old[-1].get("type")=="finish": old.pop()
    if not old or old[-1].get("type")!="namespace_mainline_complete":
        raise ValueError("completion trace lacks the original Namespace post-ACK prefix")
    old.append({"type":"namespace_mainline_finish"})
    validate_native_namespace_mainline_events(old,expected,fixture_pins)
    if not callable(blake3_digest): raise ValueError("completion verifier lacks pinned BLAKE3 tool")
    calls=[event for event in events if isinstance(event,dict) and event.get("type")=="completion_public_call"]
    waits=[event for event in events if isinstance(event,dict) and event.get("type")=="completion_wait"]
    if not calls: raise ValueError("completion trace contains no post-ACK public calls")
    timeline=sorted(calls+waits,key=lambda event:events.index(event))
    if any(type(event.get("sequence")) is not int or event["sequence"]!=index+1
           for index,event in enumerate(timeline)):
        raise ValueError("completion public calls and waits are not one exact increasing captured sequence")
    allowed_types={"kernel_placement","ready_request","ready_reply","post_nine_restore",
        "namespace_public_call","namespace_wait","namespace_exit","namespace_post_ack_restore",
        "namespace_mainline_complete","completion_public_call","completion_wait",
        "ordinary_completion_consume_complete","namespace_mainline_finish",
        "ordinary_completion_consume_finish"}
    if any(not isinstance(event,dict) or event.get("type") not in allowed_types for event in events):
        raise ValueError("completion evidence contains an unknown event")
    ready_frames={event["role"]:event["frame"] for event in events
        if isinstance(event,dict) and event.get("type")=="ready_request"}
    if ([event.get("type") for event in events[-3:]] != [
            "ordinary_completion_consume_complete", "namespace_mainline_finish",
            "ordinary_completion_consume_finish"]):
        raise ValueError("completion evidence has missing, repeated, or noncanonical terminal events")
    complete_event=events[-3]
    if (set(complete_event)!={"type","frame","sepc"} or type(complete_event["frame"]) is not int
            or type(complete_event["sepc"]) is not int or complete_event["sepc"]<=0 or complete_event["sepc"]%2):
        raise ValueError("completion terminal event is not the exact restored PM frame")
    for event in events:
        if event.get("type") in ("namespace_mainline_complete","namespace_mainline_finish",
                                  "ordinary_completion_consume_finish") and set(event)!={"type"}:
            raise ValueError("completion marker event has extra or missing fields")
    for event in calls:
        if set(event)!={"type","sequence","frame","sepc_before","sepc_after","request","reply","user_bytes_hex","result_bytes_hex"}:
            raise ValueError("completion public call has unexpected fields")
        if type(event["sequence"]) is not int or event["sequence"]<=0 or type(event["frame"]) is not int or event["frame"]<=0 or event["frame"]%8:
            raise ValueError("completion call lacks canonical sequence/frame identity")
        if event["sepc_after"]!=event["sepc_before"]+4:
            raise ValueError("completion call did not restore its exact public frame")
        if not uint_words(event["request"],8) or not uint_words(event["reply"],4):
            raise ValueError("completion call registers are not canonical public words")
    for event in waits:
        if set(event)!={"type","sequence","frame","sepc_before","sepc_after","request","reply"}:
            raise ValueError("completion Wait has unexpected fields")
        if (type(event["frame"]) is not int or event["frame"]!=ready_frames.get(11)
                or type(event["sepc_before"]) is not int or event["sepc_after"]!=event["sepc_before"]+4
                or not uint_words(event["request"],8) or not uint_words(event["reply"],4)):
            raise ValueError("completion Wait is not a canonical restored Assembler call")
    def rawhex(event,key):
        value=event.get(key)
        if value is None: return None
        if not isinstance(value,str) or len(value)%2 or not re.fullmatch(r"(?:[0-9a-f]{2})*",value):
            raise ValueError("completion copied ABI bytes are malformed")
        return bytes.fromhex(value)
    def handle_parts(value): return ((value>>48)&0xffff,(value>>24)&0xffffff,value&0xffffff)
    def successful_result(event):
        data=rawhex(event,"result_bytes_hex")
        return (data is not None and len(data)>=48 and int.from_bytes(data[0:4],"little")==1
            and int.from_bytes(data[4:6],"little")==48 and int.from_bytes(data[8:12],"little")==len(data)
            and int.from_bytes(data[12:16],"little")==0 and int.from_bytes(data[16:20],"little")==0
            and int.from_bytes(data[20:24],"little")==0 and int.from_bytes(data[24:26],"little")==0
            and int.from_bytes(data[25:26],"little")==0)
    # Bind each Assembler Start to its actual local Invocation, TakeResult and Close.
    asm=[event for event in calls if event["frame"]==0] # replaced below from observed role frame
    ready_frames={event["role"]:event["frame"] for event in events if isinstance(event,dict) and event.get("type")=="ready_request"}
    assembler_frame=ready_frames.get(11)
    pm_frame=ready_frames.get(1)
    if not assembler_frame or not pm_frame: raise ValueError("completion trace lacks exact SYSTEM Assembler/PM frames")
    asm=[event for event in calls if event["frame"]==assembler_frame]
    pm=[event for event in calls if event["frame"]==pm_frame]
    starts=[]
    for event in asm:
        req=event["request"]
        if req[0]>>48==1 and req[0]&0xffffff==6 and req[1]&0xffffffff in (2,3):
            starts.append(event)
    if any(event["request"][2]<=0 or event["request"][3]<=0 for event in starts):
        raise ValueError("Fetch/Confirm Start did not carry its independent finite deadline")
    fetch_starts=[event for event in starts if event["request"][1]&0xffffffff==2]
    confirm_starts=[event for event in starts if event["request"][1]&0xffffffff==3]
    if len(fetch_starts)<4 or len(confirm_starts)!=1:
        raise ValueError("expected zero-effect prefix, three Ready chunks, Confirm, and successor Empty Fetch")
    invs={event["reply"][1]:event for event in starts if event["reply"][0]==0 and event["reply"][1]}
    if len(invs)!=len(starts): raise ValueError("PM completion Start did not return unique local Invocation handles")
    def invocation_triplet(start):
        if start["reply"][0]!=0 or start["reply"][2:]!=[0,0]:
            raise ValueError("completion Start lacks its canonical successful Invocation result")
        inv=start["reply"][1]
        take=[event for event in asm if event["request"][0]==inv and event["request"][0]>>48==3 and event["request"][1]&0xffffffff==2]
        close=[event for event in asm if event["request"][0]==inv and event["request"][0]>>48==3 and event["request"][1]&0xffffffff==0xffffff00]
        if (len(take)!=1 or len(close)!=1 or take[0]["reply"][0]!=0
                or close[0]["reply"]!=[0,0,0,0]
                or not (calls.index(start)<calls.index(take[0])<calls.index(close[0]))):
            raise ValueError("completion Invocation lacks its ordered TakeResult and typed Close")
        inv_waits=[event for event in waits if event["frame"]==start["frame"] and event["request"][3]==inv]
        if len(inv_waits)!=1 or not (events.index(start)<events.index(inv_waits[0])<events.index(take[0])):
            raise ValueError("completion Invocation lacks its exact original Wait before TakeResult")
        wait_reply=inv_waits[0]["reply"]
        if (wait_reply[0]!=0 or wait_reply[1]!=0 or wait_reply[3]&0xffffffff!=0
                or wait_reply[3]>>32&~1!=0):
            raise ValueError("completion Invocation Wait is not a canonical successful SDK observation")
        return take[0],close[0]
    def parse_result(take):
        data=rawhex(take,"result_bytes_hex")
        if (data is None or len(data)<48 or int.from_bytes(data[0:4],"little")!=1
                or int.from_bytes(data[4:6],"little")!=48 or int.from_bytes(data[8:12],"little")!=len(data)
                or int.from_bytes(data[12:16],"little")!=0 or int.from_bytes(data[20:24],"little")!=0
                or data[26:32]!=bytes(6)):
            raise ValueError("TakeResult is not a canonical InvocationResultEnvelope")
        return data
    def valid_outcome(value):
        return value==0 or ((value&0xffffffff)==1 and 0<(value>>32)<=0xffffff)
    records=[]
    for start_event in fetch_starts:
        req=start_event["request"]
        if (req[1]>>32&0xff!=1 or req[1]>>40&0xff!=2 or req[1]>>48&0xff!=0
                or start_event["reply"][0]!=0):
            raise ValueError("Fetch Completion request shape or Start result differs")
        take,close=invocation_triplet(start_event); data=parse_result(take)
        status=int.from_bytes(data[16:20],"little"); count=data[24]; delivered=data[25]
        seen=int.from_bytes(data[32:40],"little"); seen_outcome=int.from_bytes(data[40:48],"little")
        if status==0 and count==1 and delivered==1 and len(data)==56:
            if seen==0 or not valid_outcome(seen_outcome):
                raise ValueError("Ready Fetch has an invalid sequence or ACK outcome word")
            buffer=int.from_bytes(data[48:56],"little")
            reads=[event for event in asm if event["request"][0]==buffer and event["request"][0]>>48==6 and event["request"][1]&0xffffffff==2]
            if len(reads)!=1 or reads[0]["reply"][0]!=0:
                raise ValueError("Ready Fetch Buffer was not read exactly once")
            chunk=rawhex(reads[0],"result_bytes_hex")
            if chunk is None or len(chunk)!=reads[0]["request"][5] or len(chunk) not in (480,320):
                raise ValueError("Ready Fetch Buffer copy differs from its exact bounded length")
            buffer_closes=[event for event in asm if event["request"][0]==buffer and event["request"][0]>>48==6 and event["request"][1]&0xffffffff==0xffffff00]
            if (len(buffer_closes)!=1 or buffer_closes[0]["reply"]!=[0,0,0,0]
                    or not (calls.index(reads[0])<calls.index(buffer_closes[0])<calls.index(close))):
                raise ValueError("Ready Fetch Buffer was not closed between Read and Invocation Close")
            records.append({"start":start_event,"take":take,"close":close,"sequence":seen,
                "outcome":seen_outcome,"chunk":chunk,"read":reads[0],"status":"ready"})
        elif status==0 and count==0 and delivered==0 and len(data)==48 and seen==0 and seen_outcome==0:
            records.append({"start":start_event,"take":take,"close":close,"status":"empty"})
        elif status==10 and count==0 and delivered==0 and len(data)==48 and seen==0 and seen_outcome==0:
            records.append({"start":start_event,"take":take,"close":close,"status":"would_block"})
        else:
            raise ValueError("Fetch produced an unexpected or malformed Empty/WouldBlock/Ready result")
    confirm_index=events.index(confirm_starts[0])
    before_confirm=[record for record in records if events.index(record["start"])<confirm_index]
    after_confirm=[record for record in records if events.index(record["start"])>confirm_index]
    ready_records=[record for record in before_confirm if record["status"]=="ready"]
    prefix_records=[record for record in before_confirm if record["status"]!="ready"]
    if (len(ready_records)!=3 or len(after_confirm)!=1 or after_confirm[0]["status"]!="empty"
            or any(record["status"] not in ("empty","would_block") for record in prefix_records)):
        raise ValueError("Fetch attempts are not zero-effect prefix, three Ready chunks, Confirm, then Empty")
    if any(record["status"]=="ready" for record in prefix_records):
        raise ValueError("Fetch zero-effect prefix contains a Ready result")
    sequence=ready_records[0]["sequence"]; outcome=ready_records[0]["outcome"]
    if sequence==0 or not valid_outcome(outcome): raise ValueError("first Ready Fetch sequence/outcome is invalid")
    body_parts=[]; chunks=[]
    for index,(offset,size,record) in enumerate(zip((0,480,960),(480,480,320),ready_records)):
        req=record["start"]["request"]
        expected_request=(0,0) if index==0 else (sequence,offset)
        if (req[4],req[5])!=expected_request or req[2]<=0 or req[3]<=0 or record["sequence"]!=sequence or record["outcome"]!=outcome or len(record["chunk"])!=size:
            raise ValueError("Ready Fetch did not preserve oldest sequence, exact continuation offset, and full outcome")
        body_parts.append(record["chunk"]); chunks.append(record)
    body=b"".join(body_parts)
    if len(body)!=1280: raise ValueError("three completion chunks do not reconstruct the exact 1280-byte record")
    original_reads=[event for event in events if isinstance(event,dict) and event.get("type")=="namespace_public_call"
        and event.get("frame")==pm_frame and event.get("request",[0,0])[0]>>48==4
        and event.get("request",[0,0])[1]&0xffffffff==5]
    if len(original_reads)!=1 or rawhex(original_reads[0],"result_bytes_hex")!=body:
        raise ValueError("fetched completion body differs from the exact original PM ReadCompletion bytes")
    empty_record=after_confirm[0]; er=empty_record["start"]["request"]
    if (er[4],er[5])!=(0,0) or er[2]<=0 or er[3]<=0: raise ValueError("successor Empty Fetch is not sequence/offset zero")
    empty_start=empty_record["start"]; empty_take=empty_record["take"]; empty_close=empty_record["close"]
    # Confirm descriptor is a public successful Snapshot of the exact BLAKE3(body).
    snapshot_events=[event for event in asm if event["request"][0]>>48==4 and event["request"][1]&0xffffffff==1]
    confirm_req=confirm_starts[0]["request"]
    if (confirm_req[4]!=sequence or confirm_req[5]!=outcome or confirm_req[2]<=0 or confirm_req[3]<=0 or confirm_req[1]>>32&0xff!=1
            or confirm_req[1]>>40&0xff!=2 or confirm_req[1]>>48&0xff!=0):
        raise ValueError("Confirm Start changed the fetched sequence/outcome or canonical inline shape")
    descriptor=confirm_req[6]
    confirms=[event for event in snapshot_events if event["reply"][1]==descriptor]
    if len(confirms)!=1: raise ValueError("Confirm did not consume one locally observed immutable descriptor")
    digest_descriptor=rawhex(confirms[0],"user_bytes_hex")
    if digest_descriptor is None or len(digest_descriptor)!=64 or int.from_bytes(digest_descriptor[0:4],"little")!=25 or int.from_bytes(digest_descriptor[4:6],"little")!=32 or int.from_bytes(digest_descriptor[6:8],"little")!=0 or int.from_bytes(digest_descriptor[8:10],"little")!=4 or int.from_bytes(digest_descriptor[10:12],"little")!=0 or int.from_bytes(digest_descriptor[12:16],"little")!=32 or int.from_bytes(digest_descriptor[16:20],"little")!=0 or int.from_bytes(digest_descriptor[20:24],"little")!=64:
        raise ValueError("Confirm descriptor is not the canonical immutable four-word digest")
    expected_digest=blake3_digest(body)
    actual_digest=digest_descriptor[32:64].hex()
    if actual_digest!=expected_digest: raise ValueError("Confirm digest differs from the complete fetched body BLAKE3")
    confirm_take,confirm_close=invocation_triplet(confirm_starts[0])
    descriptor_close=[event for event in asm if event["request"][0]==descriptor and event["request"][0]>>48==6 and event["request"][1]&0xffffffff==0xffffff00]
    if (len(descriptor_close)!=1 or descriptor_close[0]["reply"]!=[0,0,0,0]
            or not (calls.index(confirm_starts[0])<calls.index(descriptor_close[0])<calls.index(confirm_take))):
        raise ValueError("Confirm descriptor was not closed after Start and before TakeResult")
    confirm_result=rawhex(confirm_take,"result_bytes_hex")
    if confirm_result is None or len(confirm_result)<48 or int.from_bytes(confirm_result[12:16],"little")!=0 or int.from_bytes(confirm_result[16:20],"little")!=0 or int.from_bytes(confirm_result[32:40],"little")!=sequence or int.from_bytes(confirm_result[40:48],"little")!=outcome:
        raise ValueError("Confirm TakeResult did not confirm the original sequence and full outcome")
    # Scope the completion writer to the interval after its final Ready Fetch and before
    # Confirm. Earlier Assembler RawStore calls can belong to Blueprint publication.
    completion_write_begin=events.index(ready_records[-1]["take"])
    raw_starts=[event for event in asm if completion_write_begin<events.index(event)<confirm_index
        and event["request"][0]>>48==1 and event["request"][0]&0xffffff==3
        and 1<=event["request"][1]&0xffffffff<=10]
    def raw_snapshot(start):
        handle=start["request"][6]
        if not handle: return None
        matches=[event for event in snapshot_events if event["reply"][1]==handle]
        if len(matches)!=1: raise ValueError("RawStore request descriptor lacks its exact public Snapshot")
        return matches[0]
    def raw_descriptor(start):
        snapshot=raw_snapshot(start)
        if snapshot is None: return None
        data=rawhex(snapshot,"user_bytes_hex")
        if data is None or events.index(snapshot)>=events.index(start):
            raise ValueError("RawStore request descriptor lacks its preceding exact Snapshot bytes")
        return data
    successful_raw=[]; refused_in_row=0
    for index,start in enumerate(raw_starts):
        if start["reply"][0]==0 and start["reply"][1] and start["reply"][2:]==[0,0]:
            successful_raw.append(start); refused_in_row=0; continue
        # A canonical kernel WouldBlock creates no Invocation. The retained client closes
        # the old descriptor and retries the same request at most four times.
        if start["reply"]!=[10,0,0,0] or index+1==len(raw_starts):
            raise ValueError("RawStore Start did not return unique successful local Invocations")
        refused_in_row+=1
        if refused_in_row>=4:
            raise ValueError("RawStore Start exceeded its effect-free retry bound")
        retry=raw_starts[index+1]
        a=start["request"]; b=retry["request"]
        if (a[0:2],a[4:6],a[7],raw_descriptor(start))!=(b[0:2],b[4:6],b[7],raw_descriptor(retry)):
            raise ValueError("RawStore WouldBlock retry changed its original request")
        if a[6]:
            between=[event for event in asm if events.index(start)<events.index(event)<events.index(retry)]
            closes=[event for event in between if event["request"][0]==a[6]
                and event["request"][1]&0xffffffff==0xffffff00]
            if (len(closes)!=1 or closes[0]["reply"]!=[0,0,0,0]
                    or events.index(raw_snapshot(retry))<=events.index(closes[0])):
                raise ValueError("RawStore WouldBlock retained or reused its refused descriptor")
    raw_invocations={event["reply"][1]:event for event in successful_raw}
    if len(raw_invocations)!=len(successful_raw):
        raise ValueError("RawStore Start did not return unique successful local Invocations")
    raw_takes=[]
    for inv,start in raw_invocations.items():
        take,_close=invocation_triplet(start)
        raw_takes.append((start,take))
    def raw_success(take):
        data=rawhex(take,"result_bytes_hex")
        return data is not None and len(data)>=48 and int.from_bytes(data[12:16],"little")==0 and int.from_bytes(data[16:20],"little")==0 and int.from_bytes(data[20:24],"little")==0
    put=[(start,take) for start,take in raw_takes if start["request"][1]&0xffffffff==7 and raw_success(take)]
    cas=[(start,take,raw_descriptor(start)) for start,take in raw_takes if start["request"][1]&0xffffffff==9 and raw_success(take)]
    if len(put)!=1 or len(cas)<2: raise ValueError("RawStore ObjectPutCommit and both durable Ref CAS operations must succeed")
    decoded_cas=[]
    for start,take,data in cas:
        if (data is None or len(data)!=136 or int.from_bytes(data[0:4],"little")!=25
                or int.from_bytes(data[4:6],"little")!=32 or int.from_bytes(data[6:8],"little")!=0
                or int.from_bytes(data[8:10],"little")!=13 or int.from_bytes(data[10:12],"little")!=0
                or int.from_bytes(data[12:16],"little")!=32 or int.from_bytes(data[16:20],"little")!=0
                or int.from_bytes(data[20:24],"little")!=136 or any(data[24:32])):
            continue
        words=[int.from_bytes(data[32+i*8:40+i*8],"little") for i in range(13)]
        key=b"".join(w.to_bytes(8,"little") for w in words[:4]).hex()
        desired=b"".join(w.to_bytes(8,"little") for w in words[9:13]).hex()
        decoded_cas.append((start,take,key,desired,words))
    head_key="2142a24c2be9e9e8bb83587a6512cd270f8527d3d1e9c6be572b027d6f019f25"
    head=[item for item in decoded_cas if item[2]==head_key]
    retention=[item for item in decoded_cas if item[2]!=head_key]
    if len(head)!=1 or len(retention)!=1 or head[0][3]!=retention[0][3]:
        raise ValueError("RawStore CAS descriptors do not publish one object to retention and fixed Head")
    begins=[(start,take,raw_descriptor(start)) for start,take in raw_takes
            if start["request"][1]&0xffffffff==5 and raw_success(take)]
    if len(begins)!=1 or begins[0][2] is None or len(begins[0][2])!=64:
        raise ValueError("durable completion lacks one successful ObjectPut Begin descriptor")
    begin_descriptor=begins[0][2]
    if (int.from_bytes(begin_descriptor[0:4],"little")!=25
            or int.from_bytes(begin_descriptor[4:6],"little")!=32
            or int.from_bytes(begin_descriptor[6:8],"little")!=0
            or int.from_bytes(begin_descriptor[8:10],"little")!=4
            or int.from_bytes(begin_descriptor[10:12],"little")!=0
            or int.from_bytes(begin_descriptor[12:16],"little")!=32
            or int.from_bytes(begin_descriptor[16:20],"little")!=0
            or int.from_bytes(begin_descriptor[20:24],"little")!=64
            or any(begin_descriptor[24:32])):
        raise ValueError("ObjectPut Begin descriptor is not canonical")
    committed_id=begin_descriptor[32:64].hex()
    retention_key=blake3_digest(b"ScriptOS Completion History Retention v1\0"+bytes.fromhex(committed_id))
    if retention[0][2]!=retention_key or head[0][3]!=committed_id:
        raise ValueError("retention/Head CAS keys or desired ObjectId differ from committed public ObjectPut")
    prior_id,prior_sequence=(bytes(32),0) if previous_head is None else (bytes.fromhex(previous_head[0]),previous_head[1])
    if (len(prior_id)!=32 or type(prior_sequence) is not int or prior_sequence<0
            or (previous_head is not None and prior_sequence==0)):
        raise ValueError("prior completion Head pair is not canonical")
    prior_words=[int.from_bytes(prior_id[i:i+8],"little") for i in range(0,32,8)]+[prior_sequence]
    if retention[0][4][4:9]!=[0,0,0,0,0] or head[0][4][4:9]!=prior_words:
        raise ValueError("completion CAS expected pairs differ from absent retention or prior Head")
    if not (calls.index(put[0][0])<calls.index(put[0][1])<calls.index(retention[0][0])<calls.index(retention[0][1])<calls.index(head[0][0])<calls.index(head[0][1])<calls.index(confirm_starts[0])):
        raise ValueError("Confirm preceded successful ObjectPutCommit, retention CAS, or Head CAS")
    begin_start,begin_take,_=begins[0]
    put_start,put_take=put[0]
    begin_operation=begin_start["request"][4]
    if (not begin_operation or begin_start["request"][5]!=1392 or begin_start["request"][2]<=0 or begin_start["request"][3]<=0
            or begin_start["request"][1]>>40&0xff!=2 or begin_start["request"][1]>>48&0xff!=0
            or put_start["request"][4]!=begin_operation or put_start["request"][5]!=0
            or put_start["request"][1]>>40&0xff!=1 or put_start["request"][1]>>48&0xff!=0):
        raise ValueError("ObjectPut Begin and Commit did not retain their shared operation id")
    commit_anchor=int.from_bytes(rawhex(put_take,"result_bytes_hex")[32:40],"little")
    retention_anchor=int.from_bytes(rawhex(retention[0][1],"result_bytes_hex")[32:40],"little")
    if (retention[0][0]["request"][4]!=commit_anchor+1
            or head[0][0]["request"][4]!=retention_anchor+1):
        raise ValueError("retention and Head CAS did not derive fresh operation ids from their actual anchors")
    retention_result=rawhex(retention[0][1],"result_bytes_hex")
    head_result=rawhex(head[0][1],"result_bytes_hex")
    if (retention_result is None or head_result is None or len(retention_result)<48 or len(head_result)<48
            or int.from_bytes(retention_result[32:40],"little")!=int.from_bytes(retention_result[40:48],"little")
            or int.from_bytes(head_result[32:40],"little")!=int.from_bytes(head_result[40:48],"little")
            or int.from_bytes(retention_result[32:40],"little")<=commit_anchor
            or int.from_bytes(head_result[32:40],"little")<=int.from_bytes(retention_result[32:40],"little")):
        raise ValueError("Ref CAS replies do not carry the exact increasing anchor/ref-sequence pairs")
    write_ops=[(start,take) for start,take in raw_takes if start["request"][1]&0xffffffff==6 and raw_success(take)]
    if len(write_ops)!=1:
        raise ValueError("durable completion requires one exact full-frame ObjectPut Write")
    write_start,write_take=write_ops[0]
    write_descriptor=raw_descriptor(write_start)
    if (write_start["request"][4]!=begin_operation or write_start["request"][5]!=0
            or write_start["request"][1]>>32&0xff!=1 or write_start["request"][1]>>40&0xff!=2
            or write_start["request"][1]>>48&0xff!=1 or write_descriptor is None
            or len(write_descriptor)!=88 or int.from_bytes(write_descriptor[0:4],"little")!=25
            or int.from_bytes(write_descriptor[4:6],"little")!=32
            or int.from_bytes(write_descriptor[6:8],"little")!=0
            or int.from_bytes(write_descriptor[8:10],"little")!=2
            or int.from_bytes(write_descriptor[10:12],"little")!=1
            or int.from_bytes(write_descriptor[12:16],"little")!=32
            or int.from_bytes(write_descriptor[16:20],"little")!=48
            or int.from_bytes(write_descriptor[20:24],"little")!=88
            or int.from_bytes(write_descriptor[32:40],"little")!=1392
            or int.from_bytes(write_descriptor[40:48],"little")!=0
            or handle_parts(int.from_bytes(write_descriptor[48:56],"little"))[0]!=6
            or handle_parts(int.from_bytes(write_descriptor[48:56],"little"))[1]==0
            or int.from_bytes(write_descriptor[56:64],"little")!=3
            or int.from_bytes(write_descriptor[64:72],"little")!=write_start["request"][2]
            or int.from_bytes(write_descriptor[72:80],"little")!=1
            or int.from_bytes(write_descriptor[80:84],"little")!=write_start["request"][3]
            or write_descriptor[84:88]!=bytes(4)
            or rawhex(write_take,"result_bytes_hex") is None
            or len(rawhex(write_take,"result_bytes_hex"))!=48
            or int.from_bytes(rawhex(write_take,"result_bytes_hex")[32:40],"little")!=1392
            or int.from_bytes(rawhex(write_take,"result_bytes_hex")[40:48],"little")!=1392):
        raise ValueError("ObjectPut Write does not transfer the exact 1392-byte frame with its shared operation id")
    if begins[0][0]["request"][5]!=1392:
        raise ValueError("ObjectPut Begin total length is not the canonical history frame size")
    for start,take in raw_takes:
        descriptor_handle=start["request"][6]
        if not descriptor_handle: continue
        closes=[event for event in asm if event["request"][0]==descriptor_handle and event["request"][0]>>48==6 and event["request"][1]&0xffffffff==0xffffff00]
        if len(closes)!=1 or closes[0]["reply"]!=[0,0,0,0] or not (calls.index(start)<calls.index(closes[0])<calls.index(take)):
            raise ValueError("RawStore immutable request descriptor was not closed before TakeResult")
    # The provider receives the exact Confirm; it closes the original PM coordinator before
    # its reply, then Assembler consumes the reply and polls the next empty row.
    receives=[event for event in pm if event["request"][0]>>48==1 and event["request"][0]&0xffffff==10 and event["request"][1]&0xffffffff==0]
    received_completion=[]
    for event in receives:
        data=rawhex(event,"result_bytes_hex")
        if data is None or len(data)<208 or int.from_bytes(data[0:4],"little")!=3:
            continue
        operation=int.from_bytes(data[16:20],"little")
        if operation in (2,3): received_completion.append((event,data,operation))
    confirm_receives=[item for item in received_completion if item[2]==3]
    fetch_receives=[item for item in received_completion if item[2]==2]
    if len(confirm_receives)!=1 or len(fetch_receives)!=len(fetch_starts):
        raise ValueError("PM Receive did not return exactly the captured Fetch attempts and one Confirm")
    pm_reply_commits=[event for event in pm if event["request"][0]>>48==2 and event["request"][1]&0xffffffff==1]
    def matching_reply(receive):
        matches=[event for event in pm_reply_commits if event["request"][0]==receive["reply"][1]]
        if len(matches)!=1 or matches[0]["reply"][0]!=0:
            raise ValueError("PM Receive did not get exactly one successful same-Reply Commit")
        return matches[0]
    for (start_event,record),(receive,fetch_envelope,operation) in zip(zip(fetch_starts,records),fetch_receives):
        request=(start_event["request"][4],start_event["request"][5])
        received_request=(int.from_bytes(fetch_envelope[192:200],"little"),int.from_bytes(fetch_envelope[200:208],"little"))
        if (len(fetch_envelope)<208 or fetch_envelope[20:24]!=bytes((2,0,0,0)) or received_request!=request
                or int.from_bytes(fetch_envelope[28:32],"little")!=start_event["request"][3]
                or int.from_bytes(fetch_envelope[32:40],"little")!=start_event["request"][2]):
            raise ValueError("PM Fetch Receive differs from its exact client request pair")
        commit=matching_reply(receive)
        result_pair=(commit["request"][4],commit["request"][5])
        attachments=commit["request"][1]>>48&0xff
        if record["status"]=="ready":
            if (commit["request"][2]!=0 or attachments!=1
                    or result_pair!=(record["sequence"],record["outcome"])
                    or record["take"]["reply"][1]!=56):
                raise ValueError("PM Fetch Reply does not publish the exact Ready sequence/outcome and one Buffer")
        else:
            expected_status=10 if record["status"]=="would_block" else 0
            if (commit["request"][2]!=expected_status or attachments!=0 or result_pair!=(0,0)):
                raise ValueError("PM Empty/WouldBlock prefix Reply has a side effect or wrong status")
    envelope_event,envelope,_=confirm_receives[0]
    if (len(envelope)<240 or int.from_bytes(envelope[192:200],"little")!=sequence or int.from_bytes(envelope[200:208],"little")!=outcome
            or int.from_bytes(envelope[28:32],"little")!=confirm_starts[0]["request"][3]
            or int.from_bytes(envelope[32:40],"little")!=confirm_starts[0]["request"][2]):
        raise ValueError("PM Confirm Receive changed sequence or full outcome")
    if len(envelope)!=240 or envelope[20:24]!=bytes((2,4,0,0)):
        raise ValueError("PM Confirm Receive descriptor/inline framing is not canonical")
    descriptor_offset=208
    pm_digest=b"".join(envelope[descriptor_offset+i*8:descriptor_offset+(i+1)*8] for i in range(4)).hex()
    if pm_digest!=expected_digest: raise ValueError("PM received Confirm digest differs from full body")
    origin=envelope[80:136]; sender=envelope[136:192]
    if (len(origin)!=56 or sender!=origin or origin[8:10]!=bytes((1,1))
            or origin[10:12]!=bytes(2) or int.from_bytes(origin[24:32],"little")!=11
            or int.from_bytes(origin[16:24],"little")==0
            or int.from_bytes(origin[48:56],"little")!=int.from_bytes(origin[16:24],"little")):
        raise ValueError("PM Confirm origin is not the exact SYSTEM Assembler BootRoot caller identity")
    boot_generation=int.from_bytes(origin[16:24],"little")
    store_id=bytes([0x69])*32
    history=bytearray(1392)
    history[0:8]=b"SOSCMPH1"
    history[8:12]=(1).to_bytes(4,"little")
    history[12:16]=(112).to_bytes(4,"little")
    history[16:48]=store_id
    history[48:80]=prior_id
    history[80:88]=prior_sequence.to_bytes(8,"little")
    history[88:96]=boot_generation.to_bytes(8,"little")
    history[96:104]=sequence.to_bytes(8,"little")
    history[104:112]=outcome.to_bytes(8,"little")
    history[112:]=body
    expected_object=blake3_digest(b"ScriptOS RawStore Object v1\0"+bytes(history))
    if (not re.fullmatch(r"[0-9a-f]{64}",expected_object)
            or begin_descriptor[32:64].hex()!=expected_object
            or retention[0][3]!=expected_object or head[0][3]!=expected_object):
        raise ValueError("RawStore ObjectId and both CAS desired IDs do not hash the exact public CompletionHistory frame")
    if not (calls.index(begin_start)<calls.index(write_start)<calls.index(put_start)
            <calls.index(put_take)<calls.index(retention[0][0])<calls.index(head[0][0])):
        raise ValueError("ObjectPut frame stream and Ref publication are not in durable order")
    if (put_start["request"][4]!=begin_operation or write_start["request"][4]!=begin_operation
            or int.from_bytes(rawhex(put_take,"result_bytes_hex")[32:40],"little")<=0):
        raise ValueError("Begin, Write, and Commit do not share one valid original ObjectPut operation id")
    if (complete_event["frame"]!=pm_frame or complete_event["sepc"]==0
            or complete_event["sepc"]%2):
        raise ValueError("completion did not finish at the restored PM frame after the empty successor")
    if not (events.index(empty_take)<events.index(empty_close)<events.index(complete_event)):
        raise ValueError("completion finished before the successor Empty Fetch was taken and closed")
    pm_coord_closes=[event for event in pm if event["request"][0]>>48==4 and event["request"][1]&0xffffffff==0xffffff00]
    if (len(pm_coord_closes)!=1 or pm_coord_closes[0]["reply"]!=[0,0,0,0]
            or pm_coord_closes[0]["request"][0]!=original_reads[0]["request"][0]
            or not calls.index(envelope_event)<calls.index(pm_coord_closes[0])):
        raise ValueError("PM did not close the exact ReadCompletion Process coordinator before Confirm reply")
    confirm_reply=matching_reply(envelope_event)
    if (confirm_reply["request"][1]>>32&0xff!=0 or confirm_reply["request"][1]>>48&0xff!=0
            or confirm_reply["request"][2]!=0 or confirm_reply["request"][4:6]!=[sequence,outcome]):
        raise ValueError("PM Confirm reply is not the original successful scalar result")
    if calls.index(pm_coord_closes[0])>=calls.index(confirm_reply):
        raise ValueError("PM Confirm Reply preceded its original typed Coordinator Close")
    pm_snapshots=[event for event in pm if event["request"][0]>>48==4 and event["request"][1]&0xffffffff==1]
    pm_buffers=[rawhex(event,"user_bytes_hex") for event in pm_snapshots]
    if sorted(len(value) for value in pm_buffers if value is not None)!=sorted([72,72,72,480,480,320]):
        raise ValueError("PM Fetch replies did not Snapshot three exact bodies and three Move descriptors")
    if len(pm_reply_commits)!=len(fetch_starts)+1 or any(event["reply"][0]!=0 for event in pm_reply_commits):
        raise ValueError("PM did not successfully Reply to every captured Fetch and Confirm")
    pm_buffer_closes=[event for event in pm if event["request"][0]>>48==6 and event["request"][1]&0xffffffff==0xffffff00]
    if len(pm_buffer_closes)!=3 or any(event["reply"]!=[0,0,0,0] for event in pm_buffer_closes):
        raise ValueError("PM must close exactly the three local Move descriptors")
    paired_fetches=list(zip(zip(fetch_starts,records),fetch_receives))
    empty_receives=[(receive,data) for ((start_event,record),(receive,data,_)) in paired_fetches
        if record["status"]!="ready"]
    final_empty_receive=next(receive for ((start_event,record),(receive,data,_)) in paired_fetches
        if record is empty_record)
    ready_move_descriptors=[]; moved_buffers=[]
    for ((start_event,record),(receive,fetch_envelope,_)) in paired_fetches:
        commit=matching_reply(receive)
        if record["status"]!="ready":
            if any(calls.index(receive)<calls.index(event)<calls.index(commit) for event in pm_snapshots):
                raise ValueError("Empty/WouldBlock Fetch unexpectedly Snapshotted a response")
            continue
        size=len(record["chunk"])
        local=[event for event in pm_snapshots if calls.index(receive)<calls.index(event)<calls.index(commit)]
        if len(local)!=2 or sorted(len(rawhex(event,"user_bytes_hex") or b"") for event in local)!=sorted((size,72)):
            raise ValueError("PM did not Snapshot exactly one bounded body and one Move descriptor before Ready Reply")
        descriptor_event=next(event for event in local if len(rawhex(event,"user_bytes_hex") or b"")==72)
        body_event=next(event for event in local if len(rawhex(event,"user_bytes_hex") or b"")==size)
        move=rawhex(descriptor_event,"user_bytes_hex")
        if (int.from_bytes(move[0:4],"little")!=25 or int.from_bytes(move[4:6],"little")!=32
                or move[6:8]!=bytes(2) or move[24:32]!=bytes(8)
                or int.from_bytes(move[8:10],"little")!=0 or int.from_bytes(move[10:12],"little")!=1
                or int.from_bytes(move[12:16],"little")!=0 or int.from_bytes(move[16:20],"little")!=32
                or int.from_bytes(move[20:24],"little")!=72 or int.from_bytes(move[32:40],"little")!=body_event["reply"][1]
                or int.from_bytes(move[40:48],"little")!=1
                or int.from_bytes(move[48:56],"little")!=start_event["request"][2]
                or int.from_bytes(move[56:64],"little")!=0
                or int.from_bytes(move[64:68],"little")!=start_event["request"][3]
                or move[68:72]!=bytes((1,0,0,0))):
            raise ValueError("PM Fetch Move descriptor does not name its exact readonly body Snapshot")
        if (commit["request"][6]!=descriptor_event["reply"][1] or commit["request"][1]>>48&0xff!=1
                or commit["request"][4:6]!=[record["sequence"],record["outcome"]]):
            raise ValueError("PM Fetch Reply did not Move the exact body via its immutable descriptor")
        closes=[event for event in pm_buffer_closes if event["request"][0]==descriptor_event["reply"][1]]
        if len(closes)!=1 or calls.index(closes[0])<=calls.index(commit):
            raise ValueError("PM did not close the consumed Move descriptor after its Reply")
        if any(event["request"][0]==body_event["reply"][1] for event in pm_buffer_closes):
            raise ValueError("PM closed the data Buffer after transferring ownership through Reply")
        ready_move_descriptors.append(descriptor_event["reply"][1]); moved_buffers.append(body_event["reply"][1])
    for receive,_ in empty_receives:
        commit=matching_reply(receive)
        if (commit["request"][6]!=0 or commit["request"][1]>>48&0xff!=0):
            raise ValueError("Empty/WouldBlock Reply unexpectedly transferred an attachment")
    if confirm_reply["request"][6]!=0 or confirm_reply["request"][1]>>48&0xff!=0:
        raise ValueError("Confirm Reply unexpectedly transferred an attachment")
    if {event["request"][0] for event in pm_buffer_closes}!=set(ready_move_descriptors):
        raise ValueError("PM Close calls do not correspond exactly to the consumed Move descriptors")
    if not (calls.index(confirm_take)<calls.index(confirm_close)<calls.index(empty_start)
            <calls.index(empty_take)<calls.index(empty_close)):
        raise ValueError("Confirm reply custody did not close before the successor Empty Fetch lifecycle")
    empty_reply=matching_reply(final_empty_receive)
    # The Reply effect can wake the client before the provider-side Reply
    # return is observed, so the final Empty client may TakeResult first.
    # matching_reply above still requires the successful, complete Reply.
    if not any(event.get("type")=="ordinary_completion_consume_complete" for event in events if isinstance(event,dict)):
        raise ValueError("completion observer stopped before the post-Empty PM restore")
    return head[0][3],int.from_bytes(head_result[40:48],"little")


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
    e=dict(e); e["wall"]=__import__("time").monotonic(); events.write(json.dumps(e,separators=(",",":"))+"\n"); events.flush(); gdb.write(json.dumps(e)+"\n")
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


# The legacy observer literal remains intact; this opt-in observer wraps its
# Ready capture and replaces only its terminal boundary.
ORDINARY_EXTENSION = r'''
role_frames={}
ordinary_pending={}
snapshot_proofs={}
capture_sequence=0
ordinary_cleanup=False
ordinary_started=False
capability_bps=[]
uaccess_entry_bp=None
uaccess_success_bp=None
snapshot_frame=None
runtime_uaccess_checked=False
old_ready=ready
old_restored=restored
old_entry=entry

def ready():
    result=old_ready()
    role,frame,sepc=pending
    role_frames[role]=frame
    return result

def public_call(frame):
    return [word(frame+r*8) for r in range(10,18)]

def observe_capability():
    global capture_sequence,ordinary_started,snapshot_frame,uaccess_entry_bp,uaccess_success_bp,runtime_uaccess_checked
    if not all_replies: return False
    if not runtime_uaccess_checked:
        proof=bytes.fromhex("73100014b702040073b00210130500006f00c002")
        if bytes(gdb.selected_inferior().read_memory(base+cfg["symbols"]["uaccess_success"]-12,len(proof)))!=proof:
            raise ValueError("runtime uaccess success opcode differs from delivered ELF")
        runtime_uaccess_checked=True
    frame=current_frame()
    roles=[role for role,address in role_frames.items() if address==frame]
    if len(roles)!=1 or roles[0] not in (2,11): return False
    role=roles[0]; req=public_call(frame)
    if req[7]!=0: raise ValueError("capability hook saw non-CapInvoke")
    kind=req[0]>>48; operation=req[1]&0xffffffff
    is_snapshot=kind==4 and operation==1
    consumer=(role==2 and kind==20 and operation==9) or (role==11 and kind==1 and req[0]&0xffffff==4 and operation==14)
    close=operation==0xffffff00 and ((role==2 and kind==21) or (role==11 and kind==17 and ordinary_started))
    if not (is_snapshot or consumer or close): return False
    if frame in ordinary_pending: raise ValueError("overlapping observed call in same frame")
    if is_snapshot and req[5] not in ((64,) if role==2 else (96,136,264)):
        return False
    capture_sequence+=1
    call={"sequence":capture_sequence,"frame":frame,"sepc_before":word(frame+0x100),"request":req}
    state={"role":role,"call":call,"snapshot":None,"header_snapshot":None,
           "is_snapshot":is_snapshot,"snapshot_bytes":None,"copy_start":None}
    if is_snapshot:
        if req[1]!=1|(2<<40) or req[4]==0 or req[5]>480 or req[6]!=0:
            raise ValueError("invalid bounded Snapshot request")
        if snapshot_frame is not None: raise ValueError("nested observed Snapshot")
        snapshot_frame=frame
        if uaccess_entry_bp is None:
            uaccess_entry_bp=BP(base+cfg["symbols"]["uaccess_copy"],observe_uaccess_entry)
            uaccess_success_bp=BP(base+cfg["symbols"]["uaccess_success"],observe_uaccess_success)
        else:
            uaccess_entry_bp.enabled=True; uaccess_success_bp.enabled=True
    if consumer:
        proof=snapshot_proofs.get((role,req[6]))
        if proof is None: raise ValueError("actual descriptor lacks same-frame Snapshot success")
        state["snapshot"]=proof
        if role==11:
            descriptor=bytes.fromhex(proof["bytes_hex"])
            if len(descriptor)<64: raise ValueError("truncated ordinary Start descriptor")
            header_handle=int.from_bytes(descriptor[56:64],"little")
            state["header_snapshot"]=snapshot_proofs.get((11,header_handle))
            if state["header_snapshot"] is None: raise ValueError("ordinary Header lacks actual Snapshot")
        ordinary_started=True
    ordinary_pending[frame]=state
    return False

def observe_uaccess_entry():
    if snapshot_frame is None: return False
    frame=current_frame()
    if frame!=snapshot_frame: raise ValueError("Snapshot uaccess changed current frame")
    state=ordinary_pending.get(frame)
    if state is None or not state["is_snapshot"]: raise ValueError("Snapshot uaccess lacks pending request")
    req=state["call"]["request"]
    user=int(gdb.parse_and_eval("$a1")); length=int(gdb.parse_and_eval("$a2"))
    direction=int(gdb.parse_and_eval("$a3")); output=int(gdb.parse_and_eval("$a0"))
    if (user,length,direction)!=(req[4],req[5],0) or output==0:
        raise ValueError("Snapshot uaccess entry differs from public request")
    if state["copy_start"] is not None: raise ValueError("duplicate Snapshot uaccess copy")
    state["copy_start"]=output
    return False

def observe_uaccess_success():
    if snapshot_frame is None: return False
    frame=current_frame()
    if frame!=snapshot_frame: raise ValueError("Snapshot copy success changed current frame")
    state=ordinary_pending.get(frame)
    if state is None or not state["is_snapshot"] or state["copy_start"] is None:
        raise ValueError("Snapshot copy success lacks matching entry")
    if state["snapshot_bytes"] is not None: raise ValueError("duplicate Snapshot copy success")
    req=state["call"]["request"]
    output_end=int(gdb.parse_and_eval("$a0"))
    user_end=int(gdb.parse_and_eval("$a1"))
    remaining=int(gdb.parse_and_eval("$a2"))
    direction=int(gdb.parse_and_eval("$a3"))
    if (output_end,user_end,remaining,direction)!=(state["copy_start"]+req[5],req[4]+req[5],0,0):
        raise ValueError("Snapshot copy success differs from matched entry")
    # This is the exact kernel output of the real fault-safe user copy, after SUM is cleared.
    state["snapshot_bytes"]=bytes(gdb.selected_inferior().read_memory(state["copy_start"],req[5])).hex()
    return False

def restored():
    global ordinary_cleanup,complete,snapshot_frame
    if pending is not None:
        result=old_restored()
        if all_replies and not capability_bps:
            # Arm before continuing from the ninth actual Ready reply restore.
            capability_bps.extend((BP(base+cfg["symbols"]["mm_capability"],observe_capability),
                                   BP(base+cfg["symbols"]["ordinary_capability"],observe_capability)))
        return result
    if not all_replies: return False
    frame=current_frame()
    state=ordinary_pending.pop(frame,None)
    if state is not None:
        call=state["call"]; call["sepc_after"]=word(frame+0x100)
        call["reply"]=[word(frame+r*8) for r in range(10,14)]
        if call["sepc_after"]!=call["sepc_before"]+4:
            raise ValueError("observed call did not restore original frame PC+4")
        if state["is_snapshot"]:
            if state["copy_start"] is None or state["snapshot_bytes"] is None or snapshot_frame!=frame:
                raise ValueError("Snapshot restored without exact successful uaccess copy")
            req,reply=call["request"],call["reply"]
            if reply[0]!=0 or reply[1]>>48!=6 or reply[2:]!=[req[5],0]:
                raise ValueError("Snapshot did not return immutable Buffer/exact byteCount")
            proof={"call":call,"bytes_hex":state["snapshot_bytes"]}
            identity=(state["role"],reply[1])
            # Handles may reuse a slot with a new generation, never the same raw handle.
            if identity in snapshot_proofs: raise ValueError("Snapshot handle replay")
            snapshot_proofs[identity]=proof
            snapshot_frame=None
            uaccess_entry_bp.enabled=False; uaccess_success_bp.enabled=False
        else:
            emit({"type":"ordinary_call","role":state["role"],"call":call,
                  "snapshot":state["snapshot"],"header_snapshot":state["header_snapshot"]})
            if state["role"]==11 and call["request"][0]>>48==17 and call["request"][1]==0xffffff00:
                ordinary_cleanup=True
        return False
    if ordinary_cleanup and not complete:
        if ordinary_pending: raise ValueError("cleanup left observed call pending")
        complete=True; emit({"type":"ordinary_post_cleanup_restore"}); return True
    return False

def entry():
    result=old_entry()
    return result

def ordinary_finish(self,arg,from_tty):
    if not complete or pending is not None or ordinary_pending or not ordinary_cleanup:
        fail("ended before ordinary cleanup and additional real restore"); return
    emit({"type":"ordinary_finish"})
    gdb.write("M1_ORDINARY_SOURCE_CANCEL_PASS\n")
Finish.invoke=ordinary_finish
'''
ORDINARY_OBSERVER = OBSERVER.replace('BP(cfg["symbols"]["boot_entry"],entry)\n',
                                    ORDINARY_EXTENSION + '\nBP(cfg["symbols"]["boot_entry"],entry)\n')

NAMESPACE_EXTENSION = r'''
namespace_sequence=0
namespace_pending={}
namespace_wait_pending={}
namespace_complete=False
namespace_post_nine=False
namespace_exit_seen=False
namespace_ack_seen=False
namespace_post_ack_seen=False
namespace_loader_frame=None
namespace_loader_started=False
namespace_reporter_frame=None
namespace_reporter_started=False
namespace_child_frames=set()
namespace_provider_receive_pending={}
namespace_provider_cursor=None
namespace_calls=[]
ordinary_restored=restored
namespace_capability_bps=[]
namespace_uaccess_frame=None
namespace_copy_start=None
namespace_uaccess_entry=None
namespace_uaccess_success=None
namespace_recent_public_calls=[]
namespace_original_fail=fail
namespace_progress_armed=False
namespace_progress_writes=0
namespace_progress_sequence=0
namespace_progress_calls=[]
namespace_progress_bp=None
namespace_progress_hits=0
namespace_progress_stopped=False
completion_enabled=bool(cfg["scope"].get("ordinary_completion_consume",False))
completion_tracking=False
completion_sequence=0
completion_empty_invocation=None
completion_empty_close_seen=False
completion_final_restore=False
completion_probe_active=False
completion_probe_clients=[]
completion_probe_invocations={}
completion_probe_buffers=set()
completion_probe_reply=None
completion_probe_snapshot_handles=set()
completion_probe_confirm_pending=False
completion_process_raw=None
completion_confirm_seen=False

def namespace_write_public_progress():
    global namespace_progress_writes,namespace_progress_stopped
    if namespace_progress_writes>=256: return
    namespace_progress_writes+=1
    if namespace_progress_writes==256:
        namespace_progress_stopped=True
        namespace_progress_bp.enabled=False
    value={"scope":"Native Namespace public trap progress",
           "write_count":namespace_progress_writes,"write_limit":256,
           "limit_reached":namespace_progress_writes==256,
           "sample_stopped":namespace_progress_stopped,
           "stop_reason":("write-limit" if namespace_progress_writes==256 else
                          "trap-hit-limit" if namespace_progress_stopped else None),
           "extra_trap_hits":namespace_progress_hits,"extra_trap_hit_limit":1024,
           "last_call_sequence":namespace_progress_sequence,
           "public_calls":namespace_progress_calls}
    temporary=out/"namespace-public-progress.tmp.json"
    temporary.write_text(json.dumps(value,separators=(",",":"))+"\n")
    os.replace(temporary,out/"namespace-public-progress.json")

def namespace_arm_public_progress(frame,event):
    global namespace_progress_armed
    if (not all_replies or namespace_progress_armed
            or frame not in namespace_child_frames or frame!=current_frame()
            or not isinstance(event,dict) or event.get("type")!="namespace_exit"
            or event.get("frame")!=frame or type(event.get("status")) is not int
            or event.get("status")!=1 or type(event.get("requested_reason")) is not int
            or event.get("requested_reason")!=0):
        return False
    namespace_progress_armed=True
    namespace_progress_bp.enabled=True
    return True

def namespace_public_dispatch():
    global namespace_progress_sequence,namespace_progress_hits,namespace_progress_stopped
    if not namespace_progress_armed or namespace_progress_stopped: return False
    namespace_progress_hits+=1
    if namespace_progress_hits>=1024:
        namespace_progress_stopped=True
        namespace_progress_bp.enabled=False
        namespace_write_public_progress()
        return False
    # Only the architectural U-mode ECALL cause carries this public syscall wire.
    if int(gdb.parse_and_eval("$scause"))!=8: return False
    frame=current_frame(); req=public_call(frame)
    kind=(req[0]>>48)&0xffff
    if namespace_progress_writes>=256: return False
    if req[7]==0 and kind==8: return False
    if not (frame in (role_frames.get(1),role_frames.get(11))
            or frame in namespace_child_frames or (req[7]==0 and kind==13)):
        return False
    namespace_progress_sequence+=1
    namespace_progress_calls.append({"sequence":namespace_progress_sequence,
        "frame":frame,"request":req,"sepc_before":word(frame+0x100)})
    del namespace_progress_calls[:-64]
    namespace_write_public_progress()
    return False

def namespace_public_progress_restored(frame):
    if not namespace_progress_armed or namespace_progress_stopped: return
    for state in reversed(namespace_progress_calls):
        if state["frame"]==frame and "reply" not in state:
            state["reply"]=[word(frame+r*8) for r in range(10,14)]
            state["sepc_after"]=word(frame+0x100)
            namespace_write_public_progress()
            return

def fail(reason):
    # Only architectural registers and the public NativeTrapFrame wire are observed.
    # No descriptor payload, StartupData, argv/env/provision or Rust layout is read.
    context={"type":"namespace_failure_context","recent_public_calls":namespace_recent_public_calls}
    try:
        context["kernel_return_offset"]=int(gdb.parse_and_eval("$ra"))-base
        context["kernel_pc_offset"]=int(gdb.parse_and_eval("$pc"))-base
        context["kernel_argument0"]=int(gdb.parse_and_eval("$a0"))
        gdb.execute("info registers ra sp gp tp a0 a1 a2 a3 a4 a5 a6 a7 s0 s1 s2 s3 s4 s5 s6 s7 s8 s9 s10 s11 satp sstatus sscratch")
        frame=current_frame()
        context["current_public_call"]={"frame":frame,"request":public_call(frame),
                                        "sepc":word(frame+0x100),
                                        "native_ra":word(frame+8),"native_sp":word(frame+16)}
    except Exception as error:
        context["context_unavailable"]=type(error).__name__
    emit(context)
    return namespace_original_fail(reason)

def namespace_raw_kind(raw): return (raw>>48)&0xffff
def namespace_raw_slot(raw): return raw&0xffffff
def namespace_raw_generation(raw): return (raw>>24)&0xffffff

def namespace_provider_relevant(frame,req):
    if frame!=role_frames.get(11) or namespace_complete: return False
    kind=(req[0]>>48)&0xffff; op=req[1]&0xffffffff; slot=req[0]&0xffffff
    if kind==1 and op==0 and slot==7:
        return namespace_raw_generation(req[0])!=0
    cursor=namespace_provider_cursor
    if cursor is None: return False
    if kind==13 and op==3:
        return tuple(req[4:6])==cursor["call_identity"]
    if kind==6 and op==2:
        return req[0]==cursor["path_buffer"]
    if kind==2 and op==1:
        return req[0]==cursor["reply_raw"] and not cursor.get("reply_done",False)
    if kind==6 and op==0xffffff00:
        return cursor.get("reply_done",False) and req[0]==cursor.get("descriptor_buffer")
    if kind==4 and op==1:
        return req[5] in (64,72)
    return False

def namespace_call_domain(frame,req):
    role=next((role for role,address in role_frames.items() if address==frame),None)
    kind=(req[0]>>48)&0xffff; op=req[1]&0xffffffff; slot=req[0]&0xffffff
    if namespace_provider_relevant(frame,req): return "namespace"
    if completion_enabled and role==1 and kind==1 and slot==10 and op==0:
        return "completion_candidate_receive"
    if completion_enabled and role==11 and completion_probe_active:
        return "completion"
    if completion_enabled and role==1 and (completion_probe_reply is not None
            or completion_probe_confirm_pending and kind==4 and op==0xffffff00):
        return "completion"
    if completion_tracking and frame in (role_frames.get(1),role_frames.get(11)):
        return "completion"
    return "namespace"

def namespace_completion_remember_start(frame,req,reply,state=None):
    if frame!=role_frames.get(11): return
    kind=(req[0]>>48)&0xffff; slot=req[0]&0xffffff; op=req[1]&0xffffffff
    if kind!=1: return
    if slot==6 and op in (2,3):
        client=state.pop("completion_client",None) if state is not None else None
        if client is None:
            raise ValueError("PM completion Start restored without its entry-time client request")
        if (client["operation"],client["pair"],client["deadline"])!=(op,(req[4],req[5]),(req[2],req[3])):
            raise ValueError("PM completion Start changed its enrolled request before restore")
        if reply[0]!=0:
            if client in completion_probe_clients: completion_probe_clients.remove(client)
            return
        if not reply[1] or namespace_raw_kind(reply[1])!=3:
            raise ValueError("successful PM completion Start returned a non-Invocation handle")
        client["invocation"]=reply[1]
        meta={"family":"pm","operation":op,"pair":client["pair"],"deadline":client["deadline"]}
        completion_probe_invocations[reply[1]]=meta
        return
    elif slot==3 and 1<=op<=10:
        if reply[0]!=0 or not reply[1] or namespace_raw_kind(reply[1])!=3: return
        meta={"family":"raw","operation":op,"pair":None}
    else:
        return
    completion_probe_invocations[reply[1]]=meta

def namespace_completion_remember_snapshot(frame,domain,reply):
    if (frame==role_frames.get(11) and domain=="completion" and reply[0]==0
            and reply[1] and namespace_raw_kind(reply[1])==6):
        completion_probe_buffers.add(reply[1])

def namespace_completion_wait_relevant(frame,req):
    if (frame!=role_frames.get(11) or completion_empty_close_seen
            or req[3] not in completion_probe_invocations):
        return False
    if req[7]!=1: raise ValueError("formal completion Wait did not carry WaitControl")
    return True

def namespace_relevant(frame,req):
    kind=(req[0]>>48)&0xffff; op=req[1]&0xffffffff; slot=req[0]&0xffffff
    role=next((role for role,address in role_frames.items() if address==frame),None)
    if role==11:
        if completion_enabled and completion_empty_close_seen: return False
        if namespace_complete and namespace_provider_relevant(frame,req): return False
        if namespace_provider_relevant(frame,req): return True
        if completion_enabled:
            if kind==1 and ((slot==6 and op in (2,3)) or (slot==3 and 1<=op<=10)):
                return True
            if completion_probe_active and kind==3 and req[0] in completion_probe_invocations and op in (2,0xffffff00):
                return True
            if completion_probe_active and kind==4 and op==1: return True
            if completion_probe_active and kind==6 and op in (2,0xffffff00) and req[0] in completion_probe_buffers:
                return True
        return False
    if completion_enabled and role==1:
        if not completion_tracking and namespace_exit_seen and kind==4 and op in (5,6):
            return True
        # Receive is armed after SYSTEM Ready, but its copied envelope is retained only
        # when its public operation/pair matches an observed Assembler Fetch/Confirm Start.
        if kind==1 and slot==10 and op==0: return True
        if completion_probe_reply is not None and kind==2 and op==1 and req[0]==completion_probe_reply: return True
        if completion_probe_reply is not None and kind==4 and op==1: return True
        if kind==6 and op==0xffffff00 and req[0] in completion_probe_snapshot_handles: return True
        if completion_probe_confirm_pending and kind==4 and op==0xffffff00 and req[0]==completion_process_raw:
            return True
        return False
    if frame in namespace_child_frames:
        return ((kind==13 and op in (1,2,0xffffff00)) or
                (kind==3 and op in (2,0xffffff00)) or
                (kind==4 and op==1) or (kind==6 and op in (2,0xffffff00)))
    if frame==role_frames.get(1) and namespace_exit_seen:
        return kind==4 and op in (5,6)
    return False

def namespace_observe_capability():
    global namespace_sequence,namespace_uaccess_frame,namespace_uaccess_entry,namespace_uaccess_success,namespace_copy_start,runtime_uaccess_checked,namespace_provider_receive_pending,namespace_loader_frame,namespace_loader_started,namespace_reporter_frame,namespace_reporter_started,namespace_child_frames,completion_probe_active
    if not all_replies: return False
    if not runtime_uaccess_checked:
        proof=bytes.fromhex("73100014b702040073b00210130500006f00c002")
        if bytes(gdb.selected_inferior().read_memory(base+cfg["symbols"]["uaccess_success"]-12,len(proof)))!=proof:
            raise ValueError("runtime uaccess success opcode differs from delivered ELF")
        runtime_uaccess_checked=True
    frame=current_frame(); req=public_call(frame)
    active=namespace_pending.get(frame)
    if (frame==role_frames.get(1) and active is not None
            and int(gdb.parse_and_eval("$pc"))==base+cfg["symbols"]["mm_capability"]):
        if active["request"]!=req:
            raise ValueError("PM basic fallback changed the active public call")
        return False
    namespace_recent_public_calls.append({"frame":frame,"request":req,"sepc_before":word(frame+0x100)})
    del namespace_recent_public_calls[:-64]
    if req[7]!=0: return False
    kind=(req[0]>>48)&0xffff; op=req[1]&0xffffffff; slot=req[0]&0xffffff
    # The signed initial Blueprint starts a loader and its Ready reporter before the
    # content consumer. Their Namespace calls are outside the two-path app trace.
    if frame not in role_frames.values() and kind==13 and op in (1,2,8):
        if namespace_loader_frame is None:
            if op!=2: raise ValueError("initial loader did not DescribeGrant before Namespace Start")
            namespace_loader_frame=frame
        elif frame==namespace_loader_frame:
            if op==1: namespace_loader_started=True
        elif namespace_reporter_frame is None:
            if not namespace_loader_started or op!=2:
                raise ValueError("Ready reporter preceded the initial loader Start")
            namespace_reporter_frame=frame
        elif frame==namespace_reporter_frame:
            if op==8: namespace_reporter_started=True
        elif frame not in namespace_child_frames:
            if not namespace_reporter_started or op!=2:
                raise ValueError("dynamic Namespace caller preceded the Ready reporter Start")
            if namespace_child_frames: raise ValueError("more than one dynamic Namespace consumer frame")
            namespace_child_frames.add(frame)
    if not namespace_relevant(frame,req): return False
    if frame in namespace_pending: raise ValueError("overlapping Namespace call in one public frame")
    role=next((role for role,address in role_frames.items() if address==frame),None)
    candidate_receive=bool(completion_enabled and role==1 and kind==1 and slot==10 and op==0)
    completion_client=None
    if completion_enabled and role==11 and kind==1 and slot==6 and op in (2,3):
        completion_probe_active=True
        completion_client={"operation":op,"pair":(req[4],req[5]),
            "deadline":(req[2],req[3]),"invocation":None}
        completion_probe_clients.append(completion_client)
    domain=namespace_call_domain(frame,req)
    namespace_pending[frame]={"request":req,
       "frame":frame,"sepc_before":word(frame+0x100),"user_bytes_hex":None,
       "domain":domain}
    if completion_client is not None:
        namespace_pending[frame]["completion_client"]=completion_client
    provider_snapshot=(frame==role_frames.get(11) and namespace_provider_relevant(frame,req)
                       and kind==4 and op==1 and req[5] in (64,72))
    completion_snapshot=(completion_enabled and kind==4 and op==1 and not provider_snapshot and (
        frame==role_frames.get(11) and completion_probe_active
        or frame==role_frames.get(1) and completion_probe_reply is not None))
    snapshot=(frame in namespace_child_frames and kind==4 and op==1) or provider_snapshot or completion_snapshot
    copyout=(kind==1 and op==0 or kind==3 and op==2 or kind==6 and op==2 or kind==4 and op==5)
    if snapshot or copyout:
        if namespace_uaccess_frame is not None: raise ValueError("nested public Namespace copy")
        if snapshot:
            if ((frame in namespace_child_frames and not 0<req[5]<=480)
                    or (provider_snapshot and req[5] not in (64,72))
                    or (completion_snapshot and not 0<req[5]<=4096) or req[4]==0):
                raise ValueError("Snapshot exceeds bounded Namespace cursor request")
            capture={"direction":0,"user":req[4],"limit":req[5]}
        else:
            user,limit=(req[5],1280) if kind==4 else (req[4],req[5])
            if not user or not 0<limit<=4096: raise ValueError("Namespace output range exceeds public request")
            capture={"direction":1,"user":user,"limit":limit,
                     "bytes":bytearray(limit),"covered":bytearray(limit)}
        if candidate_receive: capture["candidate_pm_receive"]=True
        namespace_pending[frame]["capture"]=capture
        if candidate_receive:
            namespace_pending[frame]["candidate_receive_state"]={"step":0,"valid":True,
                "revision":None,"total":None,"operation":None,"middle":None,"final":None}
        namespace_uaccess_frame=frame; namespace_copy_start=None
        if namespace_uaccess_entry is None:
            namespace_uaccess_entry=BP(base+cfg["symbols"]["uaccess_copy"],namespace_uaccess_begin)
            namespace_uaccess_success=BP(base+cfg["symbols"]["uaccess_success"],namespace_uaccess_done)
        else:
            namespace_uaccess_entry.enabled=True; namespace_uaccess_success.enabled=True
    if (frame==role_frames.get(11) and namespace_provider_relevant(frame,req)
            and kind==1 and op==0 and slot==7):
        if namespace_provider_receive_pending or namespace_provider_cursor is not None:
            raise ValueError("overlapping provider Namespace Receive cursor")
        namespace_provider_receive_pending[frame]=True
    return False

def namespace_uaccess_begin():
    global namespace_copy_start
    frame=current_frame()
    if frame!=namespace_uaccess_frame: raise ValueError("Namespace uaccess changed public frame")
    state=namespace_pending.get(frame)
    if state is None or "capture" not in state: raise ValueError("Namespace uaccess lacks pending call")
    capture=state["capture"]
    user=int(gdb.parse_and_eval("$a1")); length=int(gdb.parse_and_eval("$a2"))
    direction=int(gdb.parse_and_eval("$a3")); kernel=int(gdb.parse_and_eval("$a0"))
    offset=user-capture["user"]
    candidate=state.get("candidate_receive_state") if capture.get("candidate_pm_receive") else None
    if candidate is not None:
        step=candidate["step"]
        expected=(offset==0 and length==4) if step in (0,2) else (offset==4)
        if not candidate["valid"] or not expected or step>2:
            candidate["valid"]=False
        elif step==0:
            candidate["step"]=1
        elif step==1:
            candidate["step"]=2
        else:
            candidate["step"]=3
    if (direction!=capture["direction"] or kernel==0 or namespace_copy_start is not None
            or length<=0 or offset<0 or offset+length>capture["limit"]):
        raise ValueError("Namespace uaccess arguments differ from public request")
    if direction==0 and (offset!=0 or length!=capture["limit"] or state["user_bytes_hex"] is not None):
        raise ValueError("Snapshot uaccess is not its single exact copy")
    namespace_copy_start=(kernel,user,length,direction)
    return False

def namespace_uaccess_done():
    global namespace_copy_start
    frame=current_frame(); state=namespace_pending.get(frame)
    if frame!=namespace_uaccess_frame or state is None or namespace_copy_start is None:
        raise ValueError("Namespace uaccess success lacks matching public request")
    kernel,user,length,direction=namespace_copy_start
    kernel_end=int(gdb.parse_and_eval("$a0")); user_end=int(gdb.parse_and_eval("$a1"))
    remaining=int(gdb.parse_and_eval("$a2")); observed_direction=int(gdb.parse_and_eval("$a3"))
    if (kernel_end,user_end,remaining,observed_direction)!=(kernel+length,user+length,0,direction):
        raise ValueError("Namespace uaccess success differs from public request")
    # SUM is clear here. Observe only the exact kernel-side public ABI copy buffer;
    # GDB supervisor reads of the U=1 output VA are not valid at this boundary.
    capture=state["capture"]
    if direction==0:
        data=bytes(gdb.selected_inferior().read_memory(kernel,length))
        state["user_bytes_hex"]=data.hex()
    elif capture.get("candidate_pm_receive"):
        candidate=state["candidate_receive_state"]
        step=candidate["step"]-1
        if not candidate["valid"]:
            pass
        elif step==0:
            marker=bytes(gdb.selected_inferior().read_memory(kernel,4))
            candidate["revision"]=marker
            if marker!=bytes(4): candidate["valid"]=False
        elif step==1:
            prefix=bytes(gdb.selected_inferior().read_memory(kernel,min(length,20)))
            if len(prefix)!=20:
                candidate["valid"]=False
            total=int.from_bytes(prefix[4:8],"little") if len(prefix)>=8 else 0
            operation=int.from_bytes(prefix[12:16],"little") if len(prefix)>=16 else 0
            if (total<208 or total>4096 or length!=total-4 or operation not in (1,2,3)):
                candidate["valid"]=False
            else:
                candidate["total"]=total; candidate["operation"]=operation
                candidate["middle"]=bytes(gdb.selected_inferior().read_memory(kernel,length)) if operation in (2,3) else None
        elif step==2:
            marker=bytes(gdb.selected_inferior().read_memory(kernel,4))
            candidate["final"]=marker
            if int.from_bytes(marker,"little")!=3:
                candidate["valid"]=False
            elif candidate["operation"] in (2,3) and candidate["middle"] is not None:
                state["candidate_receive_hex"]=(candidate["final"]+candidate["middle"]).hex()
    else:
        data=bytes(gdb.selected_inferior().read_memory(kernel,length))
        offset=user-capture["user"]
        capture["bytes"][offset:offset+length]=data
        capture["covered"][offset:offset+length]=b"\x01"*length
    namespace_copy_start=None
    return False

def namespace_restored():
    global namespace_sequence,namespace_post_nine,namespace_complete,namespace_uaccess_frame,complete,namespace_provider_cursor,namespace_ack_seen,namespace_post_ack_seen,namespace_copy_start,completion_tracking,completion_sequence,completion_empty_invocation,completion_empty_close_seen,completion_final_restore,completion_probe_reply,completion_probe_confirm_pending,completion_process_raw,completion_confirm_seen
    frame=current_frame()
    namespace_public_progress_restored(frame)
    for public_state in reversed(namespace_recent_public_calls):
        if public_state["frame"]==frame and "reply" not in public_state:
            public_state["reply"]=[word(frame+r*8) for r in range(10,14)]
            public_state["sepc_after"]=word(frame+0x100)
            break
    wait_state=namespace_wait_pending.pop(frame,None)
    if wait_state is not None:
        reply=[word(frame+r*8) for r in range(10,14)]
        sepc_after=word(frame+0x100)
        if sepc_after!=wait_state["sepc_before"]+4:
            raise ValueError("WaitControl did not restore its original public frame at PC+4")
        namespace_sequence+=1
        wait_type="completion_wait" if wait_state.get("completion") else "namespace_wait"
        if wait_state.get("completion"): completion_sequence+=1
        emit({"type":wait_type,"sequence":completion_sequence if wait_state.get("completion") else namespace_sequence,"frame":frame,
              "sepc_before":wait_state["sepc_before"],"sepc_after":sepc_after,
              "request":wait_state["request"],"reply":reply})
        return False
    state=namespace_pending.pop(frame,None)
    if state is None:
        if namespace_ack_seen and not namespace_post_ack_seen and frame==role_frames.get(1):
            namespace_post_ack_seen=True
            emit({"type":"namespace_post_ack_restore","frame":frame,"sepc":word(frame+0x100)})
            namespace_complete=True
            emit({"type":"namespace_mainline_complete"})
            if completion_enabled:
                completion_tracking=True
                return False
            complete=True
            return True
        if (completion_tracking and completion_empty_close_seen and frame==role_frames.get(1)):
            completion_final_restore=True
            complete=True
            emit({"type":"ordinary_completion_consume_complete","frame":frame,"sepc":word(frame+0x100)})
            return True
        return ordinary_restored()
    namespace_sequence+=1
    if not namespace_post_nine:
        emit({"type":"post_nine_restore"}); namespace_post_nine=True
    state["sepc_after"]=word(frame+0x100)
    state["reply"]=[word(frame+r*8) for r in range(10,14)]
    req=state["request"]; kind=(req[0]>>48)&0xffff; op=req[1]&0xffffffff
    data=None; capture=state.pop("capture",None)
    if capture is not None and capture.get("candidate_pm_receive"):
        # Classify PM Receive from its public envelope header in the uaccess
        # hook. Unrelated messages need no payload coverage; all other output
        # paths keep the exact full-copy check below.
        data=state.get("candidate_receive_hex")
    elif capture is not None and state["reply"][0]==0:
        if capture["direction"]==0:
            if state["user_bytes_hex"] is None: raise ValueError("Snapshot returned without exact uaccess bytes")
        else:
            n=state["reply"][2] if kind==1 else state["reply"][1]
            if n:
                if (not 0<n<=capture["limit"] or namespace_copy_start is not None
                        or not all(capture["covered"][:n])):
                    raise ValueError("Namespace output lacks exact successful public copies")
                data=bytes(capture["bytes"][:n]).hex()
    state["result_bytes_hex"]=data
    if state.get("domain")=="completion_candidate_receive":
        payload=bytes.fromhex(data) if data is not None else b""
        operation=int.from_bytes(payload[16:20],"little") if len(payload)>=20 else 0
        pair=(int.from_bytes(payload[192:200],"little"),int.from_bytes(payload[200:208],"little")) if len(payload)>=208 else None
        deadline=(int.from_bytes(payload[32:40],"little"),int.from_bytes(payload[28:32],"little")) if len(payload)>=40 else None
        match=next((entry for entry in completion_probe_clients
            if entry["operation"]==operation and entry["pair"]==pair and entry["deadline"]==deadline),None)
        if (match is None or operation not in (2,3) or state["reply"][0]!=0
                or state["reply"][2]!=len(payload)
                or not (lambda candidate: candidate is not None and candidate.get("valid")
                    and candidate.get("step")==3 and candidate.get("total")==len(payload)
                    and candidate.get("operation")==operation and candidate.get("middle") is not None)(state.get("candidate_receive_state"))):
            if namespace_uaccess_frame==frame:
                namespace_uaccess_frame=None; namespace_copy_start=None
                namespace_uaccess_entry.enabled=False; namespace_uaccess_success.enabled=False
            return False
        completion_probe_clients.remove(match)
        state["domain"]="completion"
        completion_probe_reply=state["reply"][1]
        if operation==3: completion_probe_confirm_pending=True
    if frame==role_frames.get(1) and kind==4 and op==5 and state["reply"][0]==0:
        completion_process_raw=req[0]
    completion_domain=state.get("domain")=="completion"
    if frame==role_frames.get(11) and completion_domain:
        namespace_completion_remember_start(frame,req,state["reply"],state)
        if kind==4 and op==1:
            namespace_completion_remember_snapshot(frame,"completion",state["reply"])
    if frame==role_frames.get(11) and kind==3 and op==2 and state["reply"][0]==0:
        meta=completion_probe_invocations.get(req[0])
        payload=bytes.fromhex(data) if data is not None else b""
        if meta is not None and meta.get("family")=="pm" and len(payload)>=48:
            count=payload[25]
            for index in range(count): completion_probe_buffers.add(int.from_bytes(payload[48+index*8:56+index*8],"little"))
            if meta["operation"]==3 and int.from_bytes(payload[12:16],"little")==0 and int.from_bytes(payload[16:20],"little")==0 and int.from_bytes(payload[32:40],"little")==meta["pair"][0] and int.from_bytes(payload[40:48],"little")==meta["pair"][1]:
                completion_confirm_seen=True
            if (meta["operation"]==2 and completion_confirm_seen and count==0
                    and int.from_bytes(payload[32:40],"little")==0 and int.from_bytes(payload[40:48],"little")==0):
                completion_empty_invocation=req[0]
    if frame==role_frames.get(1) and kind==4 and op==1 and state["reply"][0]==0:
        completion_probe_snapshot_handles.add(state["reply"][1])
    if frame==role_frames.get(1) and kind==6 and op==0xffffff00 and state["reply"][0]==0:
        completion_probe_snapshot_handles.discard(req[0])
    if frame==role_frames.get(1) and kind==2 and op==1 and state["reply"][0]==0 and req[0]==completion_probe_reply:
        completion_probe_reply=None
    if frame==role_frames.get(1) and kind==4 and op==0xffffff00 and req[0]==completion_process_raw and completion_probe_confirm_pending:
        completion_probe_confirm_pending=False
    state["sequence"]=namespace_sequence
    state.pop("domain",None)
    state.pop("candidate_receive_hex",None)
    state.pop("candidate_receive_copy_count",None)
    state.pop("candidate_receive_state",None)
    event_type="completion_public_call" if completion_domain else "namespace_public_call"
    if completion_domain: completion_sequence+=1
    state["sequence"]=completion_sequence if completion_domain else namespace_sequence
    emit({"type":event_type,**state})
    if namespace_uaccess_frame==frame:
        namespace_uaccess_frame=None; namespace_copy_start=None
        namespace_uaccess_entry.enabled=False; namespace_uaccess_success.enabled=False
    if frame in namespace_provider_receive_pending:
        namespace_provider_receive_pending.pop(frame,None)
        envelope=bytes.fromhex(data) if data is not None else b""
        if state["reply"]==[10,0,0,0] and not envelope:
            return False
        if (state["reply"][0]!=0 or len(envelope)<192 or state["reply"][1]==0
                or namespace_raw_kind(state["reply"][1])!=2 or namespace_raw_generation(state["reply"][1])==0):
            raise ValueError("slot-7 provider Receive did not return its exact local Reply and envelope")
        # The same provider endpoint also serves control operations with shorter envelopes.
        # The mainline content-read proof tracks only operation 1 and its path attachment.
        if int.from_bytes(envelope[16:20],"little")!=1:
            return False
        if len(envelope)<232:
            raise ValueError("Namespace Read envelope lacks its path attachment")
        path_buffer=int.from_bytes(envelope[216:224],"little")
        if namespace_raw_kind(path_buffer)!=6 or namespace_raw_generation(path_buffer)==0:
            raise ValueError("Namespace Receive did not return a local path Buffer attachment")
        namespace_provider_cursor={"reply_raw":state["reply"][1],"path_buffer":path_buffer,
            "call_identity":(int.from_bytes(envelope[40:44],"little"),int.from_bytes(envelope[44:48],"little"))}
    if frame==role_frames.get(1) and (state["request"][0]>>48)&0xffff==4 and (state["request"][1]&0xffffffff)==6 and state["reply"][0]==0:
        if not namespace_exit_seen:
            raise ValueError("PM ACK preceded the child ProcessExitDeclare")
        namespace_ack_seen=True
        return False
    if completion_domain and frame==role_frames.get(11):
        req=state["request"]; kind=(req[0]>>48)&0xffff; op=req[1]&0xffffffff
        if (completion_empty_invocation is not None and kind==3 and op==0xffffff00
                and req[0]==completion_empty_invocation and state["reply"][0]==0):
            completion_empty_close_seen=True
            completion_empty_invocation=None
    if frame==role_frames.get(11) and namespace_provider_cursor is not None:
        kind=(state["request"][0]>>48)&0xffff; op=state["request"][1]&0xffffffff
        if kind==4 and op==1 and state["request"][5]==72 and state["reply"][0]==0:
            namespace_provider_cursor["descriptor_buffer"]=state["reply"][1]
        if kind==2 and op==1 and state["reply"][0]==0:
            if state["request"][6]!=namespace_provider_cursor.get("descriptor_buffer"):
                raise ValueError("Reply did not consume the observed descriptor")
            namespace_provider_cursor["reply_done"]=True
        if kind==6 and op==0xffffff00 and state["reply"][0]==0:
            namespace_provider_cursor=None
    # The provider and client each have a single sequential read cursor. Let PM finish its
    # ordinary D90 completion observation and ACK before stopping the observer.
    return False

def namespace_finish(self,arg,from_tty):
    if (not namespace_complete or not namespace_post_ack_seen or namespace_pending or namespace_wait_pending
            or pending is not None or (completion_enabled and not completion_final_restore)):
        fail("ended before Namespace terminal completion and ACK"); return
    emit({"type":"namespace_mainline_finish"})
    if completion_enabled:
        emit({"type":"ordinary_completion_consume_finish"})
        gdb.write("M1_ORDINARY_COMPLETION_CONSUME_PASS\n")
    else:
        gdb.write("M1_NATIVE_NAMESPACE_MAINLINE_PASS\n")

namespace_old_entry=entry
def namespace_entry():
    global namespace_progress_bp
    result=namespace_old_entry()
    namespace_progress_bp=BP(base+cfg["symbols"]["public_dispatch"],namespace_public_dispatch)
    namespace_progress_bp.enabled=False
    BP(base+cfg["symbols"]["process_exit"],namespace_process_exit)
    BP(base+cfg["symbols"]["wait"],namespace_wait_observe)
    namespace_capability_bps.append(BP(base+cfg["symbols"]["pm_capability"],namespace_observe_capability))
    return result

def namespace_process_exit():
    global namespace_exit_seen
    if not all_replies: return False
    frame=current_frame()
    if frame in role_frames.values():
        role=next(role for role,value in role_frames.items() if value==frame)
        return fail("SYSTEM root exited before Namespace completion: role="+str(role))
    if frame not in namespace_child_frames: return False
    if (word(frame+17*8)!=2 or word(frame+10*8)!=2
            or word(frame+11*8)>>32 or word(frame+12*8)>>32
            or any(word(frame+r*8)!=0 for r in range(13,17))):
        raise ValueError("process-exit hook is not public ProcessExitDeclare")
    event={"type":"namespace_exit","frame":frame,"sepc":word(frame+0x100),"status":word(frame+11*8),
           "requested_reason":word(frame+12*8)}
    if namespace_exit_seen: raise ValueError("duplicate ProcessExitDeclare in mainline scope")
    namespace_exit_seen=True; emit(event)
    namespace_arm_public_progress(frame,event)
    return False

def namespace_wait_observe():
    if not all_replies: return False
    frame=current_frame()
    if completion_enabled and frame==role_frames.get(11):
        req=public_call(frame)
        if not namespace_completion_wait_relevant(frame,req):
            return False
        if frame in namespace_wait_pending or frame in namespace_pending:
            raise ValueError("overlapping completion WaitControl or CapInvoke")
        namespace_wait_pending[frame]={"request":req,"sepc_before":word(frame+0x100),"completion":True}
        return False
    if frame not in namespace_child_frames: return False
    req=public_call(frame)
    if req[7]!=1: raise ValueError("formal wait handler did not receive public WaitControl")
    if frame in namespace_wait_pending or frame in namespace_pending:
        raise ValueError("overlapping WaitControl or CapInvoke in unique client frame")
    namespace_wait_pending[frame]={"request":req,
                                   "sepc_before":word(frame+0x100)}
    return False

Finish.invoke=namespace_finish
restored=namespace_restored
observe_capability=namespace_observe_capability
entry=namespace_entry
'''

NAMESPACE_OBSERVER = ORDINARY_OBSERVER.replace('BP(cfg["symbols"]["boot_entry"],entry)\n',
    NAMESPACE_EXTENSION + '\nBP(cfg["symbols"]["boot_entry"],entry)\n')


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


def validate_restart(previous, receipt_sha256, current, namespace_fixtures=None, blake3_digest=None,
                     _ancestors=frozenset()):
    """Bind a prior PASS and its entire stopped-disk ancestry to this producer."""
    previous = Path(previous).resolve(strict=True)
    if previous in _ancestors:
        raise ValueError("restart parent ancestry contains a cycle")
    ancestors = _ancestors | {previous}
    names = {"observer.py", "inputs-before.json", "inputs-after.json", "request.json",
             "receipt.json", "observe.gdb", "run.raw", "verify-formal-m1-system-qemu.py",
             "events.jsonl", "observer-config.json", "qemu.log", "gdb.log"}
    paths = {path.name: path for path in previous.iterdir()}
    if (set(paths) not in (names, names | {"namespace-public-progress.json"})
            or any(path.is_symlink() or not path.is_file() for path in paths.values())):
        raise ValueError("restart parent must be one complete regular-file observer output")
    parent_inputs = {str(path): fact(path) for path in sorted(paths.values())}
    receipt_bytes = paths["receipt.json"].read_bytes()
    if (not re.fullmatch(r"[0-9a-f]{64}", receipt_sha256) or sha(receipt_bytes) != receipt_sha256
            or parent_inputs[str(paths["receipt.json"])]["sha256"] != receipt_sha256):
        raise ValueError("restart receipt differs from its mandatory SHA256")
    receipt = json.loads(receipt_bytes)
    request = json.loads(paths["request.json"].read_text())
    completion = namespace_fixtures is not None
    if set(paths) != (names | {"namespace-public-progress.json"} if completion else names):
        raise ValueError("restart parent member set differs from requested scope")
    expected_scope = ("M1 SYSTEM9 Native Namespace and durable completion consumption" if completion
                      else "M1 SYSTEM root Ready command/reply observation only")
    if request.get("scope") != expected_scope:
        raise ValueError("restart parent is outside the requested strict scope")
    request_fields = {"scope", "tool_versions", "producer_artifacts", "source_sha256",
                      "system_root_count_from_include", "expected_roots", "producer_receipts",
                      "qemu_argv", "gdb_argv", "timeout_seconds", "inputs_before_sha256",
                      "startup_image", "restart_from", "restart_receipt_sha256", "run_raw_before"}
    parent_head=None
    if completion:
        request_fields.add("native_namespace_fixtures")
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
    startup = receipt.get("startup_image")
    if startup == "producer":
        if receipt.get("restart_from") is not None or receipt.get("restart_receipt_sha256") is not None or "restart_parent" in before:
            raise ValueError("producer-start parent has a restart ancestry")
        prior_seed = current["raw"]
    elif startup == "restart":
        ancestor_path = receipt.get("restart_from")
        ancestor_pin = receipt.get("restart_receipt_sha256")
        if (not isinstance(ancestor_path, str) or not ancestor_path
                or not isinstance(ancestor_pin, str)):
            raise ValueError("restart parent lacks an exact ancestor receipt")
        ancestor = Path(ancestor_path).resolve(strict=True)
        if str(ancestor) != ancestor_path:
            raise ValueError("restart parent ancestor path is not canonical")
        ancestor_seed, ancestor_inputs, ancestor_head = validate_restart(
            ancestor, ancestor_pin, current, namespace_fixtures, blake3_digest, ancestors)
        if before.get("restart_parent") != ancestor_inputs:
            raise ValueError("restart parent ancestry snapshot differs")
        prior_seed = ancestor_inputs[str(ancestor_seed)]
    else:
        raise ValueError("restart parent has an unknown startup image")
    expected_before = {**prior_seed, "path": str(paths["run.raw"].resolve())}
    if receipt.get("run_raw_before") != expected_before:
        raise ValueError("restart parent disk was not copied from its exact seed")
    events = [json.loads(line) for line in paths["events.jsonl"].read_text().splitlines() if line]
    if events != receipt.get("events"):
        raise ValueError("restart parent event file differs from receipt")
    config = json.loads(paths["observer-config.json"].read_text())
    roots = {int(role): digest for role, digest in config["digests"].items()}
    if completion:
        expected_fixtures = {pin["path"]: {"bytes": len(pin["bytes"]), "sha256": pin["sha256"]}
                             for pin in namespace_fixtures.values()}
        if (receipt.get("native_namespace_fixtures") != expected_fixtures
                or current.get("native_namespace_fixtures") != expected_fixtures
                or config.get("scope") != {"roles": list(SYSTEM_ROLES),
                    "producer_root_count": len(SYSTEM_ROLES),
                    "native_namespace_mainline": True,
                    "ordinary_completion_consume": True}):
            raise ValueError("restart parent completion scope or fixture pins differ")
        parent_head=validate_ordinary_completion_consume_events(
            events, roots, namespace_fixtures, blake3_digest,
            ancestor_head if startup == "restart" else None)
    else:
        validate_events(events, roots)
    config_roots = [[int(role), digest] for role, digest in config["digests"].items()]
    if receipt.get("expected_roots") != config_roots or config_roots != current["expected_roots"]:
        raise ValueError("restart parent roots differ between config and receipt")
    marker = ("M1_ORDINARY_COMPLETION_CONSUME_PASS" if completion
              else "M1_SYSTEM_POST_COMMIT_PASS")
    if marker not in paths["gdb.log"].read_text():
        raise ValueError("restart parent lacks its original GDB finish marker")
    frozen_names = {"verifier": "verify-formal-m1-system-qemu.py", "observer": "observer.py",
                    "config": "observer-config.json", "gdb_commands": "observe.gdb"}
    frozen = before.get("frozen_code", {})
    if set(frozen) != set(frozen_names):
        raise ValueError("restart parent frozen code set is incomplete")
    for key, name in frozen_names.items():
        if frozen[key] != fact(paths[name]):
            raise ValueError("restart parent frozen code changed: " + name)
    observer = NAMESPACE_OBSERVER if completion else OBSERVER
    if (paths["verify-formal-m1-system-qemu.py"].read_bytes() != Path(__file__).read_bytes()
            or paths["observer.py"].read_bytes() != observer.encode()):
        raise ValueError("restart parent verifier/observer differs from current strict gate")
    seed = paths["run.raw"]
    if receipt.get("run_raw_after") != fact(seed) or receipt["run_raw_after"] != parent_inputs[str(seed)]:
        raise ValueError("restart disk differs from the stopped parent disk fact")
    validate_restart_snapshot(previous, parent_inputs)
    return seed, parent_inputs, parent_head


def copy_run_disk(seed, run_raw, expected):
    """Copy only the already validated seed; a later read cannot replace its identity."""
    if fact(seed) != expected:
        raise ValueError("disk seed changed after validation")
    shutil.copyfile(seed, run_raw)
    copied = fact(run_raw)
    if any(copied[key] != expected[key] for key in ("bytes", "sha256", "mode")) or fact(seed) != expected:
        raise ValueError("raw run copy or its validated seed changed")
    return copied


def native_namespace_fixture_pins(source_inputs):
    """Bind the exact public fixtures embedded by this run's original producer.

    build-m1-machine records these repo fixtures in completed.source_inputs, while
    post-ELF bindings contain only retained producer artifacts and generated includes.
    """
    selected={}
    for name,path in (("consumer.elf",b"/app/program/app"),
                      ("provider1.elf",b"/deps/answer/lib/answer.so")):
        relative="crates/packaging/tests/fixtures/native-content/"+name
        fixture=ROOT/relative
        actual=fact(fixture)
        recorded=source_inputs.get(relative)
        if recorded!={"bytes":actual["bytes"],"sha256":actual["sha256"]}:
            raise ValueError("current original producer source index does not bind the exact public Native fixture")
        data=fixture.read_bytes()
        if len(data)<64 or sha(data)!=actual["sha256"]:
            raise ValueError("Native fixture is truncated or changed while pinning")
        selected[path]={"path":str(fixture.resolve()),"bytes":data,"sha256":actual["sha256"]}
    return selected


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--artifacts", type=Path, required=True, help="one completed build-m1-machine output directory")
    parser.add_argument("--output", type=Path, required=True, help="new external per-run evidence directory")
    parser.add_argument("--firmware", type=Path, required=True)
    parser.add_argument("--qemu", required=True)
    parser.add_argument("--gdb", required=True)
    parser.add_argument("--nm", required=True)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--ordinary-source-cancel", action="store_true", help="observe the separate ordinary Source cancellation public-wire gate")
    parser.add_argument("--native-namespace-mainline", action="store_true", help="observe the first ordinary Native Namespace content-read mainline")
    parser.add_argument("--ordinary-completion-consume", action="store_true", help="continue the same SYSTEM9 run through durable completion consumption")
    parser.add_argument("--blake3", help="pinned b3sum executable required by --ordinary-completion-consume")
    parser.add_argument("--restart-from", type=Path, help="prior strict PASS output whose stopped run.raw is the next seed")
    parser.add_argument("--restart-receipt-sha256", help="mandatory SHA256 of the prior receipt for --restart-from")
    args = parser.parse_args()
    artifacts=args.artifacts.resolve(strict=True); output=args.output.resolve()
    if any(c in str(output) for c in "\n\r"):
        parser.error("--output path cannot contain a newline")
    if args.timeout<=0: parser.error("--timeout must be positive")
    if bool(args.restart_from) != bool(args.restart_receipt_sha256):
        parser.error("--restart-from and --restart-receipt-sha256 must be supplied together")
    if args.restart_from and (args.ordinary_source_cancel or
                              (args.native_namespace_mainline and not args.ordinary_completion_consume)):
        parser.error("restart requires SYSTEM9 or completion-consume scope")
    if args.ordinary_source_cancel and args.native_namespace_mainline:
        parser.error("ordinary source-cancel and Namespace mainline scopes are independent")
    if args.ordinary_completion_consume and not args.native_namespace_mainline:
        parser.error("--ordinary-completion-consume requires --native-namespace-mainline")
    if args.ordinary_completion_consume and not args.blake3:
        parser.error("--ordinary-completion-consume requires --blake3")
    if args.blake3 and not args.ordinary_completion_consume:
        parser.error("--blake3 is only valid with --ordinary-completion-consume")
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
    namespace_fixtures=(native_namespace_fixture_pins(completed["source_inputs"])
                        if args.native_namespace_mainline else None)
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
    if args.ordinary_source_cancel or args.native_namespace_mainline:
        uaccess_copy,uaccess_success=ordinary_uaccess_success(kernel,rows)
        syms.update(mm_capability=symbol(rows,"formal_handle_mm_capability_basic"),
                    ordinary_capability=symbol(rows,"formal_handle_ordinary_capability"),
                    uaccess_copy=uaccess_copy,uaccess_success=uaccess_success)
    if args.native_namespace_mainline:
        syms["public_dispatch"] = symbol(rows,"formal_dispatch_entry",True)
        syms["process_exit"] = symbol(rows,"formal_handle_process_exit")
        syms["wait"] = symbol(rows,"formal_handle_wait")
        syms["pm_capability"] = symbol(rows,"formal_handle_pm_capability")
    observer = (NAMESPACE_OBSERVER if args.native_namespace_mainline else
                ORDINARY_OBSERVER if args.ordinary_source_cancel else OBSERVER)
    marker = ("M1_ORDINARY_COMPLETION_CONSUME_PASS" if args.ordinary_completion_consume else
              NAMESPACE_MAINLINE_MARKER if args.native_namespace_mainline else
              ORDINARY_MARKER if args.ordinary_source_cancel else "M1_SYSTEM_POST_COMMIT_PASS")
    roots={str(role):digest for role,digest in root_rows}
    bound_paths={str(Path(name).resolve()) for name in post}
    bound_paths.update(str(p.resolve()) for p in [artifacts/"completed.json", artifacts/"inputs/identities/builder.json", artifacts/"logs/post-elf-actual-build-bindings.json", artifacts/"logs/assemble-source-receipt.json", kernel_include])
    bound_paths.update(str((artifacts/"logs"/f"{label}-receipt.json").resolve()) for label in ["host-producer","system-kernel","hivebase-m1",*("system-"+name for name in SYSTEM_NAMES)])
    bound_paths.update(str((artifacts/"logs"/f"{label}.d").resolve()) for label in ["host-producer","system-kernel","hivebase-m1",*("system-"+name for name in SYSTEM_NAMES)])
    bound_before={name:fact(Path(name)) for name in sorted(bound_paths)}
    tool_commands=(("qemu",args.qemu),("gdb",args.gdb),("nm",args.nm))
    if args.ordinary_completion_consume: tool_commands+=("blake3",args.blake3),
    tool_paths={name:Path(shutil.which(command) or command).resolve(strict=True)
                for name,command in tool_commands}
    def blake3_digest(data):
        value=subprocess.check_output([str(tool_paths["blake3"]),"--no-names"],input=data).decode().strip()
        if not re.fullmatch(r"[0-9a-f]{64}",value): raise ValueError("b3sum returned noncanonical digest")
        return value
    baseline={"artifacts_source_sha256":sha(source_blob.read_bytes()),"raw":fact(raw),"boot":fact(boot),"kernel":fact(kernel),"firmware":fact(firmware),"manifest":fact(manifest_include),"system_elves":{name:fact(artifacts/f"inputs/system/{name}.elf") for name in SYSTEM_NAMES},"current_scoped_sources":source_before,"bound_producer_inputs":bound_before,"tools":{name:fact(path) for name,path in tool_paths.items()},"producer_artifacts":str(artifacts),"expected_roots":[[role,digest] for role,digest in root_rows]}
    if namespace_fixtures is not None:
        baseline["native_namespace_fixtures"]={pin["path"]:{"bytes":len(pin["bytes"]),"sha256":pin["sha256"]}
                                                for pin in namespace_fixtures.values()}
    seed=raw; parent_inputs=None; previous_head=None
    if previous:
        seed,parent_inputs,previous_head=validate_restart(previous,args.restart_receipt_sha256,baseline,
            namespace_fixtures if args.ordinary_completion_consume else None,
            blake3_digest if args.ordinary_completion_consume else None)
    output.mkdir(parents=True,exist_ok=False)
    # Freeze the verifier and observer code and retain the exact signed image bytes.
    shutil.copyfile(Path(__file__).resolve(),output/"verify-formal-m1-system-qemu.py")
    (output/"observer.py").write_text(observer)
    run_raw=output/"run.raw"
    run_raw_before=copy_run_disk(seed,run_raw,parent_inputs[str(seed)] if parent_inputs is not None else baseline["raw"])
    config={"digests":{int(k):v for k,v in roots.items()},"symbols":syms,"scope":{"roles":list(SYSTEM_ROLES),"producer_root_count":declared_count}}
    if args.ordinary_source_cancel:
        config["scope"]["ordinary_source_cancel"] = True
    if args.native_namespace_mainline:
        config["scope"]["native_namespace_mainline"] = True
    if args.ordinary_completion_consume:
        config["scope"]["ordinary_completion_consume"] = True
    (output/"observer-config.json").write_text(json.dumps(config,indent=2)+"\n")
    source_fact=artifacts/"assembled/source.bin"
    qemu=args.qemu; gdb=args.gdb
    with socket.socket() as lease:
        lease.bind(("127.0.0.1",0)); port=lease.getsockname()[1]
    qcmd=[qemu,"-M","virt","-cpu","rv64","-m","1024M","-smp","1","-nographic","-bios",str(firmware),"-kernel",str(boot),"-global","virtio-mmio.force-legacy=false","-drive",f"if=none,file={run_raw},format=raw,id=m1raw","-device","virtio-blk-device,drive=m1raw,bus=virtio-mmio-bus.0","-device","virtio-rng-device,bus=virtio-mmio-bus.1","-S","-gdb",f"tcp:127.0.0.1:{port}"]
    gdb_script=output/"observe.gdb"
    gdb_script.write_text("\n".join(["set pagination off","set confirm off","set architecture riscv:rv64","set tcp auto-retry on","set tcp connect-timeout 5","file "+json.dumps(str(kernel)),"target remote 127.0.0.1:"+str(port),"source "+str(output/"observer.py"),"continue","python\nif not complete: gdb.execute('quit 1')\nend","scriptos-m1-system-finish","quit",""]))
    gcmd=[gdb,"-q","-batch","-x",str(gdb_script)]
    frozen_paths={"verifier":output/"verify-formal-m1-system-qemu.py", "observer":output/"observer.py",
                  "config":output/"observer-config.json", "gdb_commands":gdb_script}
    watched={**baseline,"frozen_code":{name:fact(path) for name,path in frozen_paths.items()}}
    if parent_inputs is not None:
        watched["restart_parent"]=validate_restart_snapshot(previous,parent_inputs)
    (output/"inputs-before.json").write_text(json.dumps(watched,indent=2)+"\n")
    tools={name:subprocess.check_output([command,"--version"],text=True).splitlines()[0] for name,command in tool_commands}
    if args.ordinary_completion_consume:
        tools["blake3_digest_mode"]="b3sum --no-names (stdin)"
    run_scope=("M1 SYSTEM9 Native Namespace and durable completion consumption" if args.ordinary_completion_consume else NAMESPACE_MAINLINE_SCOPE if args.native_namespace_mainline else ORDINARY_SCOPE if args.ordinary_source_cancel else "M1 SYSTEM root Ready command/reply observation only")
    run_receipt={"scope":run_scope,"tool_versions":tools,"producer_artifacts":str(artifacts),"source_sha256":completed["source_sha256"],"system_root_count_from_include":declared_count,"expected_roots":root_rows,"producer_receipts":system_facts,"qemu_argv":qcmd,"gdb_argv":gcmd,"timeout_seconds":args.timeout,"inputs_before_sha256":sha(json.dumps(watched,sort_keys=True).encode()),"startup_image":"restart" if previous else "producer","restart_from":str(previous) if previous else None,"restart_receipt_sha256":args.restart_receipt_sha256,"run_raw_before":run_raw_before}
    if namespace_fixtures is not None:
        run_receipt["native_namespace_fixtures"]={pin["path"]:{"bytes":len(pin["bytes"]),"sha256":pin["sha256"]}
                                                   for pin in namespace_fixtures.values()}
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
        try:
            if args.ordinary_completion_consume:
                validate_ordinary_completion_consume_events(events,{int(k):v for k,v in roots.items()},namespace_fixtures,blake3_digest,previous_head)
            elif args.native_namespace_mainline:
                validate_native_namespace_mainline_events(events,{int(k):v for k,v in roots.items()},namespace_fixtures)
            else:
                reducer = validate_ordinary_events if args.ordinary_source_cancel else validate_events
                reducer(events,{int(k):v for k,v in roots.items()})
        except Exception as error: verdict_error=str(error); rc=1
        if marker not in (output/"gdb.log").read_text(): rc=1; verdict_error=verdict_error or "GDB finish marker missing"
    after_sources=files()
    after={"artifacts_source_sha256":sha(source_fact.read_bytes()),"raw":fact(raw),"boot":fact(boot),"kernel":fact(kernel),"firmware":fact(firmware),"manifest":fact(manifest_include),"system_elves":{name:fact(artifacts/f"inputs/system/{name}.elf") for name in SYSTEM_NAMES},"current_scoped_sources":after_sources,"bound_producer_inputs":{name:fact(Path(name)) for name in sorted(bound_paths)},"frozen_code":{name:fact(path) for name,path in frozen_paths.items()},"tools":{name:fact(path) for name,path in tool_paths.items()}}
    if namespace_fixtures is not None:
        after["native_namespace_fixtures"]={pin["path"]:{"bytes":Path(pin["path"]).stat().st_size,
            "sha256":sha(Path(pin["path"]).read_bytes())} for pin in namespace_fixtures.values()}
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
    label = ("M1 Native Namespace completion consumer observer " if args.ordinary_completion_consume else
             "M1 Native Namespace mainline observer " if args.native_namespace_mainline else
             "M1 ordinary Source cancellation observer " if args.ordinary_source_cancel else "M1 SYSTEM Ready observer ")
    print(label+final["result"]+": "+str(output))
    return rc

if __name__=="__main__":
    try: raise SystemExit(main())
    except (OSError,ValueError,subprocess.CalledProcessError,KeyError,IndexError) as error:
        print("M1 SYSTEM Ready observer failed: "+str(error),file=sys.stderr)
        raise SystemExit(2)
