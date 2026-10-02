"""Read-only observations in the original assembler before its scratch release.

Addresses come from the exact delivered assembler ELF and its first original
StartCommit restore. Observe only the public Identity header and preparation;
never read Credential, Entropy, invocation payloads or other service pages.
"""

from pathlib import Path
import hashlib

exec(compile(Path(__file__).with_name("formal-c4-observe.py").read_text(),
             str(Path(__file__).with_name("formal-c4-observe.py")), "exec"))

consumer = config["consumer"]
assembler_base = None
prepare_call = None
consumer_result = None
_normal_restore = restore


def observe_prepare_call():
    global prepare_call
    if prepare_call is not None or int(gdb.parse_and_eval("$ra")) != assembler_base + consumer["prepare_return"]:
        raise ValueError("assembler preparation was not the unique original callsite")
    pages = int(gdb.parse_and_eval("$a3"))
    prepare_call = {"result": int(gdb.parse_and_eval("$a0")),
                    "destination": int(gdb.parse_and_eval("$a4")),
                    "identity_page": integer(pages + 8)}
    if not all(prepare_call.values()) or prepare_call["identity_page"] % 4096:
        raise ValueError("invalid original assembler buffer/scratch pointers")
    CheckedBreakpoint(assembler_base + consumer["prepare_return"], observe_prepare_return)
    return False


def observe_prepare_return():
    global consumer_result
    if prepare_call is None or consumer_result is not None or integer(prepare_call["result"]) != 0:
        raise ValueError("original preparation did not return its machine-code Ok branch")
    # These pointers belong to the current original assembler address space. The
    # return hook precedes deallocation/decommit, and Identity custody has returned.
    identity = bytes(gdb.selected_inferior().read_memory(prepare_call["identity_page"], 104))
    if identity[:8] != b"SOSIRO01" or identity[8:12] != b"\x01\x00\x68\x00" or int.from_bytes(identity[12:16], "little") != 104:
        raise ValueError("noncanonical delivered DescribeRecovery header")
    if identity[16:48].hex() != consumer["store_id"] or any(identity[48:104]):
        raise ValueError("DescribeRecovery did not report exact verified empty history")
    prefix = bytes(gdb.selected_inferior().read_memory(prepare_call["destination"], 128))
    length = int.from_bytes(prefix[12:16], "little")
    if prefix[:8] != b"SOSBPR01" or prefix[8:12] != b"\x01\x00\x80\x00" or not 128 < length <= 154660:
        raise ValueError("noncanonical preparation length/header")
    if prefix[16:120].hex() != consumer["catalog_binding"] or int.from_bytes(prefix[120:124], "little") != 1 or any(prefix[124:128]):
        raise ValueError("preparation does not bind the independently signed catalog/normal workspace")
    preparation = bytes(gdb.selected_inferior().read_memory(prepare_call["destination"], length))
    catalog = preparation[128:]
    if catalog != bytes.fromhex(consumer["catalog_bytes"]) or catalog[:8] != b"SOSBCAT1" or int.from_bytes(catalog[20:24], "little") != len(catalog):
        raise ValueError("preparation does not contain the exact bounded catalog")
    if int.from_bytes(prefix[80:88], "little") != len(catalog):
        raise ValueError("catalog binding length differs from consumer bytes")
    actions = int.from_bytes(catalog[12:14], "little")
    forest = 32 + 72 * actions
    root_count = int.from_bytes(catalog[forest:forest + 2], "little")
    node_offset = forest + 2 + 2 * root_count
    nodes = int.from_bytes(catalog[node_offset:node_offset + 2], "little")
    if actions != consumer["actions"] or nodes != consumer["nodes"]:
        raise ValueError("consumer action/node counts drifted from the signed selector")
    Path(consumer["identity_bytes"]).write_bytes(identity)
    Path(consumer["preparation_bytes"]).write_bytes(preparation)
    consumer_result = {"schema": "scriptos.formal-c4-consumer.v1", "generation": config["generation"],
                       "assembler_base": assembler_base, "prepare_return": assembler_base + consumer["prepare_return"],
                       "result_ok": True, "store_id": identity[16:48].hex(), "identity_head": None,
                       "identity_sequence": 0, "created_users": 0, "preparation_length": length,
                       "normal_workspace_count": 1, "action_count": actions, "node_count": nodes,
                       "preparation_sha256": hashlib.sha256(preparation).hexdigest(), "ready_committed": False}
    note({"type": "consumer_preparation", **consumer_result})
    return False


def restore():
    global assembler_base
    # The two predecessor Ready commits make assembler startable. Observe the
    # first exact assembler restore, rather than stopping on every ordinary IPC.
    publication = storage()["publication"]
    if assembler_base is None and {8, 9}.issubset(verifier.successful_roles) and pending is None:
        root = storage()["runtime"]["boot_generation"]["roots"][10]["Some"]["__0"]
        slot = int(root["thread"]["slot"])
        thread = publication["threads"][slot]
        if int(publication["current_thread"]) == slot:
            if int(thread["generation"]) != int(root["thread"]["generation"]) or int(thread["process"]) != int(root["process"]["slot"]):
                raise ValueError("assembler first restore belongs to a different materialized identity")
            frame = int(thread["frame"].address)
            assembler_base = integer(frame + 0x100) - consumer["entry"]
            if assembler_base == 0 or assembler_base % 4096:
                raise ValueError("invalid exact assembler image placement")
            note({"type": "assembler_first_restore", "frame": frame, "base": assembler_base})
            CheckedBreakpoint(assembler_base + consumer["prepare_entry"], observe_prepare_call)
    role = pending[0] if pending is not None else None
    stop = _normal_restore()
    if role == 11:
        if consumer_result is None:
            raise ValueError("assembler Ready committed without direct preparation observation")
        consumer_result["ready_committed"] = True
        Path(consumer["result"]).write_text(json.dumps(consumer_result, indent=2) + "\n")
    if assembler_base is None and {8, 9}.issubset(verifier.successful_roles):
        restore_breakpoint.enabled = True
    elif pending is None and not complete:
        restore_breakpoint.enabled = False
    return stop
