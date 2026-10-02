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
drained_audit_sequences = set()
block_terminal = None
secondary_failures = []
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


def require_variant(value, marker, label):
    # GDB permits indexing inactive Rust union variants. Check only the public
    # tag before projecting fields; never format a request or Buffer payload.
    if marker not in value.format_string(max_depth=1):
        raise ValueError("unexpected active variant: " + label)
    return value


def block_pending_snapshot():
    runtime = storage()["runtime"]
    block = some(runtime["boot_generation"]["roots"][3])["process"]
    raw = some(runtime["boot_generation"]["roots"][5])["process"]
    operation = 1 if config["block_operation"] == "read" else 3
    matches = []
    for index in range(runtime["invocations"]["slots"].type.range()[1] + 1):
        # Select variants without formatting the Invocation or Buffer: their
        # other fields can contain private request/control bytes.
        value = runtime["invocations"]["slots"][index]
        if "::Live(" not in value.format_string(max_depth=1):
            continue
        live = value["Live"]["__0"]
        if str(live["provider"]) == str(block) and int(live["request"]["operation"]["__0"]) == operation:
            note({"type": "block_operation_candidate", "slot": index, "generation": int(live["generation"]),
                  "state_discriminant": int(live["state"]["Terminal"]["__0"]["transport"]), "expects_reply": bool(live["expects_reply"])})
            # GDB 17.2 formats the 0xffffffff Pending niche as Terminal. Use
            # the delivered instruction comparison and independently checked
            # DWARF value; read only this public discriminant, never result words.
            if int(live["state"]["Terminal"]["__0"]["transport"]) != config["invocation_pending_discriminant"]:
                continue
            if not bool(live["expects_reply"]):
                raise ValueError("Pending block fixture operation does not expect ReplyCommit")
            matches.append((index, live))
    if len(matches) != 1:
        raise ValueError("block fixture does not have one exact Pending operation")
    index, live = matches[0]
    fact = {"operation": operation, "invocation_slot": index, "invocation_generation": int(live["generation"]),
            "provider": str(block), "context": str(live["context"]), "deadline": str(live["deadline"]),
            "event_sequence": int(runtime["invocations"]["audit_slots"][int(live["audit_slot"])]["Dispatched"]["__0"]["draft"]["event"]["sequence"])}
    bulk = []
    buffers = runtime["objects"]["buffers"]["slots"]
    for buffer_index in range(buffers.type.range()[1] + 1):
        value = buffers[buffer_index]
        if "::Live{" not in value.format_string(max_depth=1):
            continue
        buffer = value["Live"]
        if "::Bulk{" not in buffer["contents"].format_string(max_depth=1):
            continue
        contents = buffer["contents"]["Bulk"]
        if "::Published(" not in contents["custody"].format_string(max_depth=1):
            continue
        custody = contents["custody"]["Published"]["__0"]
        invocation = custody["invocation"]
        if int(invocation["slot"]) != index or int(invocation["generation"]) != int(live["generation"]):
            continue
        binding = contents["binding"]
        same(binding["owner"], raw, "outstanding Buffer raw owner")
        same(binding["provider"], block, "outstanding Buffer block provider")
        if not str(binding["mode"]).endswith("::WriteTransferred") or not str(custody["disposition"]).endswith("::ReturnOnAnyTerminal"):
            raise ValueError("outstanding Buffer custody/disposition drift")
        if int(binding["owner_mapping"]["binding"]["security_class"]) != 1 or int(binding["provider_mapping"]["binding"]["security_class"]) != 1:
            raise ValueError("raw/block SystemSecret Buffer security class drift")
        bulk.append({"slot": buffer_index, "generation": int(buffer["generation"]), "binding": str(binding),
                     "custody": str(custody), "security_class": "SystemSecret", "reservation_slot": int(binding["provider_reservation"]["__0"]) & 0xffffffff,
                     "owner_space_slot": int(binding["owner_space"]["slot"]), "provider_space_slot": int(binding["provider_space"]["slot"])})
    if len(bulk) != (1 if operation == 1 else 0):
        raise ValueError("Read must have one exact bulk journal; Flush must have none")
    fact["bulk"] = bulk
    return fact


def provider_dead_terminal():
    global block_terminal
    if first_exit is None:
        return False
    fact = first_exit["block_pending"]
    plan = gdb.Value(int(gdb.parse_and_eval("$a2"))).cast(gdb.lookup_type("sos_kernel::ipc_core::PreparedProviderDeadAttempt<32>").pointer()).dereference()
    invocation = plan["invocation"]
    if int(invocation["slot"]) != fact["invocation_slot"] or int(invocation["generation"]) != fact["invocation_generation"]:
        return False
    if block_terminal is not None or not bool(plan["preterminal_committed"]):
        raise ValueError("duplicate block terminal or unclosed original preterminal")
    runtime = storage()["runtime"]
    bulk_closure = []
    for buffer in fact["bulk"]:
        slot = runtime["objects"]["buffers"]["slots"][buffer["slot"]]
        current = require_variant(slot, "::Live{", "preterminal Buffer")["Live"]
        require_variant(current["contents"], "::Bulk{", "preterminal Buffer contents")
        if int(current["generation"]) != buffer["generation"] or "::CallerOwned{" not in str(current["contents"]["Bulk"]["custody"]):
            raise ValueError("provider-death did not return exact Buffer before terminal")
        projection = runtime["lifecycle"]["runtime_mappings"][buffer["reservation_slot"]]
        if "::BulkReserved(" not in str(projection):
            raise ValueError("provider-death did not close published runtime projection")
        for field in ("owner_space_slot", "provider_space_slot"):
            if "::Frozen{" not in str(runtime["lifecycle"]["address_spaces"][buffer[field]]):
                raise ValueError("outstanding bulk terminal preceded dual D90 freeze")
        bulk_closure.append({"slot": buffer["slot"], "generation": buffer["generation"],
                             "custody": "CallerOwned", "runtime_projection": "BulkReserved",
                             "owner_frozen": True, "provider_frozen": True})
    breakpoint = None
    def returned():
        global block_terminal
        slot = storage()["runtime"]["invocations"]["slots"][fact["invocation_slot"]]
        live = require_variant(slot, "::Live(", "terminal Invocation")["Live"]["__0"]
        result = live["state"]["Terminal"]["__0"]
        if int(live["generation"]) != fact["invocation_generation"] or not str(result["transport"]).endswith("::ProviderDead"):
            raise ValueError("exact outstanding operation did not become ProviderDead")
        block_terminal = {"operation": fact["operation"], "invocation_slot": fact["invocation_slot"],
                          "invocation_generation": fact["invocation_generation"], "transport": str(result["transport"]),
                          "provider_status": int(result["provider_status"]), "preterminal_committed": True,
                          "bulk_returned_before_terminal": len(fact["bulk"]),
                          "bulk_preterminal_closure": bulk_closure}
        note({"type": "block_provider_dead_terminal", **block_terminal})
        breakpoint.enabled = False
        return False
    breakpoint = CheckedBreakpoint(int(gdb.parse_and_eval("$ra")), returned)
    return False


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


def audit_consumed():
    pointer = int(gdb.parse_and_eval("$s0"))
    plan_type = gdb.lookup_type("sos_kernel::invocation::PreparedTerminalAuditDrain")
    plan = gdb.Value(pointer).cast(plan_type.pointer()).dereference()
    slot = int(plan["slot"])
    arena = storage()["runtime"]["invocations"]
    if slot < 0 or slot > arena["audit_slots"].type.range()[1] or not str(arena["audit_slots"][slot]).endswith("::Vacant"):
        raise ValueError("audit consumption did not leave its exact capsule Vacant")
    sequence = int(plan["record"]["event"]["sequence"])
    if sequence in drained_audit_sequences or not 0 < sequence < int(arena["next_audit_event_sequence"]):
        raise ValueError("duplicate or unissued audit sequence consumed")
    drained_audit_sequences.add(sequence)
    note({"type": "audit_consumed", "sequence": sequence, "slot": slot})
    return False


def terminal_audit_accounting():
    arena = storage()["runtime"]["invocations"]
    admission = some(arena["audit_admission"])
    capacity = int(admission["__1"])
    if int(admission["__0"]["__0"]) != config["generation"] or capacity != first_exit["audit"]["capacity"]:
        raise ValueError("terminal audit admission lost its exact generation/capacity")
    next_sequence = int(arena["next_audit_event_sequence"])
    if not 0 < next_sequence <= capacity + 1:
        raise ValueError("terminal audit exceeded its original cumulative capacity")
    retained = set()
    for index in range(arena["audit_slots"].type.range()[1] + 1):
        value = arena["audit_slots"][index]
        text = str(value)
        if text.endswith("::Vacant"):
            continue
        if "::Terminal(" not in text:
            raise ValueError("nonterminal audit capsule remained after final root closure")
        record = value["Terminal"]["__0"]
        sequence = int(record["event"]["sequence"])
        if sequence in retained or sequence in drained_audit_sequences:
            raise ValueError("audit sequence was duplicated or consumed and retained")
        retained.add(sequence)
    if drained_audit_sequences | retained != set(range(1, next_sequence)):
        raise ValueError("issued audit sequence missing from consumed/retained terminal conservation")
    return {"capacity": capacity, "next_sequence": next_sequence,
            "drained_sequences": sorted(drained_audit_sequences), "retained_terminal_sequences": sorted(retained),
            "all_issued_sequences_accounted": True, "stream_observation": str(arena["audit_stream"]),
            "termination_slots": 11}


def process_exit():
    global first_exit
    frame = integer(kernel_base + config["symbols"]["storage"] + config["symbols"]["context_offset"])
    if integer(frame + 17 * 8) != 2 or integer(frame + 10 * 8) != 2:
        raise ValueError("exit dispatcher does not own ProcessExitDeclare")
    if any(integer(frame + register * 8) for register in range(13, 17)):
        raise ValueError("noncanonical ProcessExitDeclare request")
    if first_exit is None:
        if config.get("fault_kind") == "ready_failed":
            raise ValueError("ProcessExitDeclare preceded the expected corruption failure")
        role = ready_frames.get(frame)
        if role != config["exit_role"] or role not in verifier.successful_roles:
            raise ValueError("first exit is not the exact successfully Ready fixture root")
        if pending is not None or integer(frame + 11 * 8) != config.get("exit_status", 16):
            raise ValueError("unexpected fixture status or pending Ready reply")
        snapshot = ledger_snapshot()
        if not snapshot["healthy"] or snapshot["generation"] != config["generation"]:
            raise ValueError("fixture did not begin from the healthy generation")
        if role == 11 and snapshot["ready_mask"] != 0x7ff:
            raise ValueError("assembler loss did not occur after every canonical Ready")
        first_exit = {"type": "first_exit", "role": role, "frame": frame,
                      "status": integer(frame + 11 * 8), "ledger": snapshot,
                      "audit": audit_snapshot()}
        if config.get("block_operation"):
            note({"type": "block_exit_request", "status": integer(frame + 11 * 8), "stage": integer(frame + 12 * 8),
                  "ledger": snapshot})
            first_exit["block_pending"] = block_pending_snapshot()
        if role == 11:
            runtime = storage()["runtime"]
            pm = some(runtime["boot_generation"]["roots"][0])
            thread = storage()["publication"]["threads"][int(pm["thread"]["slot"])]
            wait = some(thread["wait"])
            entry = runtime["waits"]["waits"][int(wait["thread"]["slot"])]
            if not str(thread["state"]).endswith("::Waiting") or int(entry["spec_count"]) != 0:
                raise ValueError("late assembler fixture did not find PM in source-free SleepUntil")
            if any(int(pm["thread"][field]) != int(entry["owner"][field]) for field in ("slot", "generation")):
                raise ValueError("sleeping PM WaitCore owner drift")
            first_exit["sleeping_pm"] = {"thread": str(pm["thread"]), "process": str(pm["process"]),
                                         "wait": str(wait), "deadline": str(entry["deadline"]), "spec_count": 0}
        note(first_exit)
        if config.get("diagnostic_result"):
            CheckedBreakpoint(kernel_base + config["symbols"]["resumable_idle"], resumable_idle_diagnostic)
        # No later Ready can count toward this fault experiment. The original
        # kernel terminal path, not the normal Ready verifier, owns the remainder.
        for breakpoint in gdb.breakpoints():
            if isinstance(breakpoint, CheckedBreakpoint) and breakpoint.callback in (ready_request, restore, crypto_request):
                breakpoint.enabled = False
    return False


def resumable_idle_diagnostic():
    runtime = storage()["runtime"]
    ledger = runtime["boot_generation"]
    publication = storage()["publication"]
    pm = some(ledger["roots"][0])
    slot = int(pm["thread"]["slot"])
    thread = publication["threads"][slot]
    wait = some(thread["wait"])
    entry = runtime["waits"]["waits"][int(wait["thread"]["slot"])]
    result = {"schema": "scriptos.formal-c4-resumable-idle-diagnostic.v1", "pass": False,
              "first_failure": str(ledger["unhealthy"]), "pm_process": str(pm["process"]),
              "pm_thread": str(pm["thread"]), "pm_state": str(thread["state"]),
              "pm_wait": str(wait), "pm_wait_owner": str(entry["owner"]),
              "pm_wait_state": str(entry["state"]), "pm_deadline": str(entry["deadline"]),
              "pm_spec_count": int(entry["spec_count"]),
              "termination_present": [not str(ledger["root_termination_facts"][i]).endswith("::None") for i in range(11)],
              "first_fault_termination": str(ledger["root_termination_facts"][config["exit_role"] - 1]),
              "current_thread": int(publication["current_thread"]), "current_context": int(publication["current_context"])}
    Path(config["diagnostic_result"]).write_text(json.dumps(result, indent=2) + "\n")
    note({"type": "resumable_idle_diagnostic", **result})
    return True


def ready_failed():
    global first_exit
    if first_exit is not None:
        raise ValueError("unexpected later ReadyFailed during generation closure")
    frame = integer(kernel_base + config["symbols"]["storage"] + config["symbols"]["context_offset"])
    if integer(frame + 17 * 8) != 2 or integer(frame + 10 * 8) != 4 or integer(frame + 11 * 8) != 11 or integer(frame + 16 * 8):
        raise ValueError("expected canonical ReadyFailed InvalidDescriptor")
    publication = storage()["publication"]
    ledger = storage()["runtime"]["boot_generation"]
    root = some(ledger["roots"][config["exit_role"] - 1])
    thread = root["thread"]
    slot = int(thread["slot"])
    current = publication["threads"][slot]
    if int(publication["current_thread"]) != slot or int(current["generation"]) != int(thread["generation"]) or int(current["process"]) != int(root["process"]["slot"]) or int(current["frame"].address) != frame:
        raise ValueError("ReadyFailed does not belong to the exact materialized raw-store root")
    snapshot = ledger_snapshot()
    if not snapshot["healthy"] or snapshot["generation"] != config["generation"] or config["exit_role"] in verifier.successful_roles:
        raise ValueError("corruption root did not fail before Ready in the healthy generation")
    first_exit = {"type": "first_ready_failed", "role": config["exit_role"], "frame": frame,
                  "status": 11, "failure_digest": bytes(gdb.selected_inferior().read_memory(frame + 12 * 8, 32)).hex(),
                  "ledger": snapshot, "audit": audit_snapshot()}
    note(first_exit)
    for breakpoint in gdb.breakpoints():
        if isinstance(breakpoint, CheckedBreakpoint) and breakpoint.callback in (ready_request, restore, crypto_request):
            breakpoint.enabled = False
    return False


def dependent_ready_failed():
    if first_exit is None:
        raise ValueError("dependent initialization failed before the intended block loss")
    snapshot = ledger_snapshot()
    if snapshot["healthy"] or snapshot["generation"] != config["generation"]:
        raise ValueError("dependent ReadyFailed is not in the same unhealthy generation")
    frame = integer(kernel_base + config["symbols"]["storage"] + config["symbols"]["context_offset"])
    if integer(frame + 17 * 8) != 2 or integer(frame + 10 * 8) != 4 or integer(frame + 16 * 8):
        raise ValueError("dependent ReadyFailed descriptor is noncanonical")
    runtime = storage()["runtime"]
    publication = storage()["publication"]
    root = some(runtime["boot_generation"]["roots"][5])
    current = publication["threads"][int(root["thread"]["slot"])]
    if int(publication["current_thread"]) != int(root["thread"]["slot"]) or int(current["generation"]) != int(root["thread"]["generation"]) or int(current["frame"].address) != frame:
        raise ValueError("dependent failure is not the exact raw-store caller")
    failure = {"role": 6, "status": integer(frame + 11 * 8), "frame": frame,
               "failure_digest": bytes(gdb.selected_inferior().read_memory(frame + 12 * 8, 32)).hex()}
    secondary_failures.append(failure)
    note({"type": "dependent_ready_failed", **failure})
    return False


def terminal_idle():
    global terminal_result
    if first_exit is None or int(gdb.parse_and_eval("$a0")) != 0:
        raise ValueError("WFI reached without the original completed-root callback returning false")
    if int(gdb.parse_and_eval("$sscratch")) != 0 or int(gdb.parse_and_eval("$sie")) != 0 or int(gdb.parse_and_eval("$sstatus")) & 2:
        raise ValueError("terminal idle hardware gate is not inactive")
    runtime = storage()["runtime"]
    ledger = runtime["boot_generation"]
    failure = some(ledger["unhealthy"])
    failure_text = str(failure)
    expected_reason = "RootReadyFailed" if config.get("fault_kind") == "ready_failed" else ("PmLost" if config["exit_role"] == 1 else "RootLost")
    if "root_index: " + str(config["exit_role"] - 1) + "," not in failure_text or not failure_text.endswith("::" + expected_reason + "}"):
        raise ValueError("first unhealthy cause does not name the exact fault root/reason")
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
        if int(closure["remaining_attachment_count"]) or int(closure["remaining_owner_count"]) or "::Reclaimed{" not in str(closure["outcome"]):
            raise ValueError("D130 closure retained an owner/attachment or failed to reclaim")
        if int(closure["scrub_page_count"]) + int(closure["retained_page_count"]) != int(closure["unique_page_count"]):
            raise ValueError("D130 disposition does not cover every unique page")
        if index == config["exit_role"] - 1:
            cause = "InitializationFailed" if config.get("fault_kind") == "ready_failed" else "ExitDeclared"
            status = 11 if config.get("fault_kind") == "ready_failed" else config.get("exit_status", 16)
            if not str(termination["cause"]).endswith("::" + cause) or not str(termination["actor"]).endswith("::ProcessSelf") or int(termination["status"]) != status:
                raise ValueError("fault root's original termination fact was lost")
        if config["exit_role"] == 11 and index == 0:
            if not str(termination["cause"]).endswith("::Killed") or not str(termination["actor"]).endswith("::Kernel") or int(termination["status"]) != 15:
                raise ValueError("late assembler loss did not establish the original kernel PM barrier")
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
                       "expected_exit_role": config["exit_role"], "fault_kind": config.get("fault_kind", "exit"), "first_exit": first_exit,
                       "first_failure": str(ledger["unhealthy"]), "roots": roots,
                       "callback_returned_false": True, "terminal_wfi": True, "pass": True}
    if config.get("observe_audit_terminals"):
        terminal_result["audit_accounting"] = terminal_audit_accounting()
    if config.get("block_operation"):
        if block_terminal is None:
            raise ValueError("missing original outstanding block terminal")
        retired_buffers = []
        for buffer in first_exit["block_pending"]["bulk"]:
            slot = runtime["objects"]["buffers"]["slots"][buffer["slot"]]
            vacant = require_variant(slot, "::Vacant{", "retired Buffer")["Vacant"]
            if int(vacant["next_generation"]) <= buffer["generation"]:
                raise ValueError("old Buffer generation remained usable at final closure")
            retired_buffers.append({"slot": buffer["slot"], "generation": buffer["generation"],
                                    "state": "Vacant", "next_generation": int(vacant["next_generation"])})
        terminal_result["block_terminal"] = block_terminal
        terminal_result["retired_block_buffers"] = retired_buffers
        terminal_result["dependent_ready_failed"] = secondary_failures
        if terminal_result["audit_accounting"]["next_sequence"] != first_exit["audit"]["next_sequence"]:
            raise ValueError("new ordinary Invocation was admitted after block loss")
    Path(config["terminal_result"]).write_text(json.dumps(terminal_result, indent=2) + "\n")
    note({"type": "terminal_wave_complete", "role_count": len(roots)})
    return True


def install_exit_breakpoints(base):
    CheckedBreakpoint(base + config["symbols"]["process_exit"], process_exit)
    if config.get("fault_kind") == "ready_failed":
        CheckedBreakpoint(base + config["symbols"]["ready_failed"], ready_failed)
    CheckedBreakpoint(base + config["symbols"]["idle_wfi"], terminal_idle)
    if config.get("observe_audit_terminals"):
        CheckedBreakpoint(base + config["symbols"]["audit_consumed"], audit_consumed)
    if config.get("block_operation"):
        CheckedBreakpoint(base + config["symbols"]["provider_dead_terminal"], provider_dead_terminal)
        CheckedBreakpoint(base + config["symbols"]["ready_failed"], dependent_ready_failed)


class ExitFinish(gdb.Command):
    def __init__(self):
        super().__init__("scriptos-c4-exit-finish", gdb.COMMAND_USER)

    def invoke(self, argument, from_tty):
        if terminal_result is None:
            raise gdb.GdbError("no completed canonical terminal wave")
        gdb.write("C4_TERMINAL_WAVE_PASS\n")


ExitFinish()
