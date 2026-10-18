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
    if request.get("scope") != "M1 SYSTEM root Ready command/reply observation only":
        raise ValueError("restart parent is outside the strict SYSTEM9 scope")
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
    parser.add_argument("--ordinary-source-cancel", action="store_true", help="observe the separate ordinary Source cancellation public-wire gate")
    parser.add_argument("--restart-from", type=Path, help="prior strict PASS output whose stopped run.raw is the next seed")
    parser.add_argument("--restart-receipt-sha256", help="mandatory SHA256 of the prior receipt for --restart-from")
    args = parser.parse_args()
    artifacts=args.artifacts.resolve(strict=True); output=args.output.resolve()
    if any(c in str(output) for c in "\n\r"):
        parser.error("--output path cannot contain a newline")
    if args.timeout<=0: parser.error("--timeout must be positive")
    if bool(args.restart_from) != bool(args.restart_receipt_sha256):
        parser.error("--restart-from and --restart-receipt-sha256 must be supplied together")
    if args.ordinary_source_cancel and args.restart_from:
        parser.error("ordinary scope cannot consume a SYSTEM9 restart PASS")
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
    if args.ordinary_source_cancel:
        uaccess_copy,uaccess_success=ordinary_uaccess_success(kernel,rows)
        syms.update(mm_capability=symbol(rows,"formal_handle_mm_capability_basic"),
                    ordinary_capability=symbol(rows,"formal_handle_ordinary_capability"),
                    uaccess_copy=uaccess_copy,uaccess_success=uaccess_success)
    observer = ORDINARY_OBSERVER if args.ordinary_source_cancel else OBSERVER
    marker = ORDINARY_MARKER if args.ordinary_source_cancel else "M1_SYSTEM_POST_COMMIT_PASS"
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
    (output/"observer.py").write_text(observer)
    run_raw=output/"run.raw"
    run_raw_before=copy_run_disk(seed,run_raw,parent_inputs[str(seed)] if parent_inputs is not None else baseline["raw"])
    config={"digests":{int(k):v for k,v in roots.items()},"symbols":syms,"scope":{"roles":list(SYSTEM_ROLES),"producer_root_count":declared_count}}
    if args.ordinary_source_cancel:
        config["scope"]["ordinary_source_cancel"] = True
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
    run_receipt={"scope":ORDINARY_SCOPE if args.ordinary_source_cancel else "M1 SYSTEM root Ready command/reply observation only","tool_versions":tools,"producer_artifacts":str(artifacts),"source_sha256":completed["source_sha256"],"system_root_count_from_include":declared_count,"expected_roots":root_rows,"producer_receipts":system_facts,"qemu_argv":qcmd,"gdb_argv":gcmd,"timeout_seconds":args.timeout,"inputs_before_sha256":sha(json.dumps(watched,sort_keys=True).encode()),"startup_image":"restart" if previous else "producer","restart_from":str(previous) if previous else None,"restart_receipt_sha256":args.restart_receipt_sha256,"run_raw_before":run_raw_before}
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
            reducer = validate_ordinary_events if args.ordinary_source_cancel else validate_events
            reducer(events,{int(k):v for k,v in roots.items()})
        except Exception as error: verdict_error=str(error); rc=1
        if marker not in (output/"gdb.log").read_text(): rc=1; verdict_error=verdict_error or "GDB finish marker missing"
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
    label = "M1 ordinary Source cancellation observer " if args.ordinary_source_cancel else "M1 SYSTEM Ready observer "
    print(label+final["result"]+": "+str(output))
    return rc

if __name__=="__main__":
    try: raise SystemExit(main())
    except (OSError,ValueError,subprocess.CalledProcessError,KeyError,IndexError) as error:
        print("M1 SYSTEM Ready observer failed: "+str(error),file=sys.stderr)
        raise SystemExit(2)
