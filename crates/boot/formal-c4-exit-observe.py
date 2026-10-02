"""Read-only observer of independent C4 root self-exit fixture closure.

Reuse the normal exact Ready reply observations, then inspect the original
kernel's final canonical wave and both completion acknowledgements at idle WFI.
Only explicitly selected payload-free lifecycle/audit facts are read.
"""

from pathlib import Path

exec(compile(Path(__file__).with_name("formal-c4-observe.py").read_text(),
             str(Path(__file__).with_name("formal-c4-observe.py")), "exec"))

ready_frames = {}
first_exit = None
terminal_result = None
_original_note = note


def note(event):
    if event.get("type") == "post_commit":
        ready_frames[event["frame"]] = event["role"]
    _original_note(event)


def some(value):
    text = str(value)
    if "::Some(" not in text:
        raise ValueError("required retained Option fact is absent: " + str(value.type))
    return value["Some"]["__0"]


def same(left, right, label):
    if str(left) != str(right):
        raise ValueError("exact retained fact mismatch: " + label)


def audit_snapshot():
    arena = storage()["runtime"]["invocations"]
    stream = arena["audit_stream"]
    text = str(stream)
    if "::Active{" not in text and "::Active {" not in text:
        raise ValueError("Audit stream is not active at root exit")
    active = stream["Active"]
    binding = active["binding"]
    admission = some(arena["audit_admission"])
    capacity = int(binding["record_capacity"])
    if int(binding["generation"]["__0"]) != config["generation"] or int(admission["__1"]) != capacity:
        raise ValueError("Audit admission identity/capacity drift")
    same(active["source"], admission["__2"], "Audit wait source")
    next_sequence = int(arena["next_audit_event_sequence"])
    if not 0 < next_sequence <= capacity + 1:
        raise ValueError("Audit sequence escaped its admitted capacity")
    slots = []
    for index in range(arena["audit_slots"].type.range()[1] + 1):
        value = arena["audit_slots"][index]
        text = str(value)
        if text.endswith("::Vacant"):
            continue
        # All four variants contain public, payload-free provenance facts. Do not
        # project Invocation request/result payload words or any service Secret page.
        slots.append({"slot": index, "fact": text})
    return {"capacity": capacity, "next_sequence": next_sequence,
            "stream_binding": str(binding), "source": str(active["source"]),
            "retained_slots": slots}


def process_exit():
    global first_exit
    frame = integer(kernel_base + config["symbols"]["storage"] + config["symbols"]["context_offset"])
    if integer(frame + 17 * 8) != 2 or integer(frame + 10 * 8) != 2:
        raise ValueError("exit dispatcher does not own ProcessExitDeclare")
    if any(integer(frame + register * 8) for register in range(13, 17)):
        raise ValueError("noncanonical ProcessExitDeclare request")
    if first_exit is None:
        role = ready_frames.get(frame)
        if role != config["exit_role"] or role not in verifier.successful_roles:
            raise ValueError("first exit is not the exact successfully Ready fixture root")
        if pending is not None or integer(frame + 11 * 8) != 16:
            raise ValueError("unexpected fixture status or pending Ready reply")
        snapshot = ledger_snapshot()
        if not snapshot["healthy"] or snapshot["generation"] != config["generation"]:
            raise ValueError("fixture did not begin from the healthy generation")
        first_exit = {"type": "first_exit", "role": role, "frame": frame,
                      "status": integer(frame + 11 * 8), "ledger": snapshot,
                      "audit": audit_snapshot()}
        note(first_exit)
        # No later Ready can count toward this fault experiment. The original
        # kernel terminal path, not the normal Ready verifier, owns the remainder.
        for breakpoint in gdb.breakpoints():
            if isinstance(breakpoint, CheckedBreakpoint) and breakpoint.callback in (ready_request, restore, crypto_request):
                breakpoint.enabled = False
    return False


def terminal_idle():
    global terminal_result
    if first_exit is None or int(gdb.parse_and_eval("$a0")) != 0:
        raise ValueError("WFI reached without the original completed-root callback returning false")
    if int(gdb.parse_and_eval("$sscratch")) != 0 or int(gdb.parse_and_eval("$sie")) != 0 or int(gdb.parse_and_eval("$sstatus")) & 2:
        raise ValueError("terminal idle hardware gate is not inactive")
    runtime = storage()["runtime"]
    ledger = runtime["boot_generation"]
    if str(ledger["unhealthy"]).endswith("::None"):
        raise ValueError("generation remained healthy after root death")
    roots = []
    for index in range(11):
        root = some(ledger["roots"][index])
        termination = some(ledger["root_termination_facts"][index])
        completion = some(ledger["root_completion_records"][index])
        closure = completion["address_space_closure"]
        process = root["process"]
        same(process, termination["process"], "materialized termination process")
        same(termination, completion["termination"], "completion termination")
        same(process, completion["process"], "completion process")
        same(termination["exit"], completion["exit"], "completion exit")
        same(process, closure["process"], "D130 process")
        same(termination["exit"], closure["exit"], "D130 exit")
        same(termination["lifecycle_epoch"], closure["lifecycle_epoch"], "D130 epoch")
        same(closure, some(ledger["root_address_space_closure_facts"][index]), "ledger D130 closure")
        tombstone = runtime["lifecycle"]["tombstones"][int(process["slot"])]
        same(completion, some(tombstone["completion"]), "lifecycle completion")
        if not bool(ledger["root_completion_acknowledged"][index]) or not bool(tombstone["acknowledged"]):
            raise ValueError("completion is missing one trusted-owner acknowledgement")
        if int(tombstone["generation"]) != int(process["generation"]):
            raise ValueError("lifecycle tombstone generation drift")
        kind = str(closure["kind"]).rsplit("::", 1)[-1]
        expected_kind = "PublishedD90" if int(ledger["started_mask"]) & (1 << index) else "UnpublishedRollback"
        if kind != expected_kind:
            raise ValueError("wrong published/unpublished D130 closure kind")
        if index == config["exit_role"] - 1:
            if not str(termination["cause"]).endswith("::ExitDeclared") or not str(termination["actor"]).endswith("::ProcessSelf") or int(termination["status"]) != 16:
                raise ValueError("fixture root's original declared exit fact was lost")
        digest = bytes(int(closure["closure_digest"][j]) for j in range(32)).hex()
        if digest == "0" * 64:
            raise ValueError("zero D130 closure digest")
        roots.append({"root_index": index, "role": int(root["role"]["__0"]),
                      "process": str(process), "termination": str(termination),
                      "completion": str(completion), "closure_digest": digest,
                      "ledger_acknowledged": True, "lifecycle_acknowledged": True})
    if [root["role"] for root in roots] != list(range(1, 12)):
        raise ValueError("terminal closure is not the exact canonical eleven-root set")
    terminal_result = {"schema": "scriptos.formal-c4-root-exit.v1", "generation": config["generation"],
                       "expected_exit_role": config["exit_role"], "first_exit": first_exit,
                       "first_failure": str(ledger["unhealthy"]), "roots": roots,
                       "callback_returned_false": True, "terminal_wfi": True, "pass": True}
    Path(config["terminal_result"]).write_text(json.dumps(terminal_result, indent=2) + "\n")
    note({"type": "terminal_wave_complete", "role_count": len(roots)})
    return True


def install_exit_breakpoints(base):
    CheckedBreakpoint(base + config["symbols"]["process_exit"], process_exit)
    CheckedBreakpoint(base + config["symbols"]["idle_wfi"], terminal_idle)


class ExitFinish(gdb.Command):
    def __init__(self):
        super().__init__("scriptos-c4-exit-finish", gdb.COMMAND_USER)

    def invoke(self, argument, from_tty):
        if terminal_result is None:
            raise gdb.GdbError("no completed canonical terminal wave")
        gdb.write("C4_TERMINAL_WAVE_PASS\n")


ExitFinish()
