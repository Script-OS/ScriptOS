"""GDB-only, read-only observer for the exact formal C4 kernel.

Addresses come from the delivered ELFs; Rust types come from a separate, non-booted
debug artifact after its layouts have been compared with the delivered build.
Only hardware breakpoints and inferior memory reads are used. The request entry
is never a success observation: replies and ledger facts are read at restore.
"""

import json
import os
import shutil
import sys
from pathlib import Path

import gdb


config = json.loads(Path(os.environ["SCRIPTOS_C4_OBSERVER_CONFIG"]).read_text())
sys.path.insert(0, str(Path(__file__).parent))
import importlib.util

spec = importlib.util.spec_from_file_location("c4_verdict", Path(__file__).with_name("formal-c4-verdict.py"))
verdict_module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(verdict_module)
verifier = verdict_module.Verifier(config["generation"], config["digests"])
events = Path(config["events"]).open("x")
observation = Path(config["observation"]).open("x")
kernel_base = None
pending = None
pending_crypto = None
crypto_committed = False
complete = False
observed_after_ready = False
restore_breakpoint = None


def emit(event):
    events.write(json.dumps(event, separators=(",", ":")) + "\n")
    events.flush()
    verifier.apply(event)


def note(event):
    observation.write(json.dumps(event, separators=(",", ":")) + "\n")
    observation.flush()


def fail(reason):
    event = {"type": "failure", "reason": str(reason)}
    events.write(json.dumps(event, separators=(",", ":")) + "\n")
    events.flush()
    note(event)
    gdb.write("C4_OBSERVER_FAILED " + str(reason) + "\n")
    return True


def integer(address, size=8):
    return int.from_bytes(bytes(gdb.selected_inferior().read_memory(address, size)), "little")


def storage():
    address = kernel_base + config["symbols"]["storage"]
    return gdb.Value(address).cast(gdb.lookup_type("sos_kernel::formal_runtime::FormalRuntimeStorage").pointer()).dereference()


def ledger_snapshot():
    ledger = storage()["runtime"]["boot_generation"]
    generation = ledger["generation"]
    if not str(generation).startswith("core::option::Option<sos_kernel::lifecycle::BootGenerationId>::Some("):
        raise ValueError("ledger has no generation")
    return {
        "type": "snapshot",
        "generation": int(generation["Some"]["__0"]["__0"]),
        "phase": str(ledger["phase"]).rsplit("::", 1)[-1],
        "started_mask": int(ledger["started_mask"]),
        "ready_mask": int(ledger["ready_mask"]),
        "healthy": str(ledger["unhealthy"]).endswith("::None"),
        "digests": [bytes(int(ledger["ready_contract_digests"][i][j]) for j in range(32)).hex() for i in range(11)],
    }


class CheckedBreakpoint(gdb.Breakpoint):
    def __init__(self, address, callback):
        super().__init__("*" + hex(address), type=gdb.BP_HARDWARE_BREAKPOINT, internal=True)
        self.silent = True
        self.callback = callback

    def stop(self):
        try:
            return self.callback()
        except Exception as error:
            return fail(type(error).__name__ + ": " + str(error))


def ready_request():
    global pending
    if pending is not None:
        raise ValueError("a second Ready request precedes the first restore")
    frame = integer(kernel_base + config["symbols"]["storage"] + config["symbols"]["context_offset"])
    # Public NativeTrapFrame repr(C) and ABI v10: a7=CurrentExecution, a0=Ready,
    # a1..a4 carry the digest, with canonical zero a5/a6.
    if integer(frame + 17 * 8) != 2 or integer(frame + 10 * 8) != 3:
        raise ValueError("Ready dispatcher does not own a canonical Ready trap frame")
    if integer(frame + 15 * 8) != 0 or integer(frame + 16 * 8) != 0:
        raise ValueError("noncanonical Ready reserved register")
    digest = bytes(gdb.selected_inferior().read_memory(frame + 11 * 8, 32)).hex()
    role = config["digests"].index(digest) + 1
    snapshot = ledger_snapshot()
    emit({"type": "request", "role": role, "generation": snapshot["generation"]})
    pending = (role, snapshot["generation"], frame, integer(frame + 0x100))
    restore_breakpoint.enabled = True
    return False


def crypto_request():
    global pending_crypto
    if pending_crypto is not None or crypto_committed or pending is not None:
        raise ValueError("overlapping or repeated fault-key deposit")
    frame = integer(kernel_base + config["symbols"]["storage"] + config["symbols"]["context_offset"])
    if integer(frame + 17 * 8) != 2 or integer(frame + 10 * 8) != 5:
        raise ValueError("fault-key dispatcher has a different CurrentExecution request")
    if any(integer(frame + register * 8) for register in range(12, 17)):
        raise ValueError("noncanonical fault-key request")
    generation = ledger_snapshot()["generation"]
    if generation != config["generation"]:
        raise ValueError("fault-key deposit belongs to another generation")
    pending_crypto = (frame, integer(frame + 0x100), generation)
    restore_breakpoint.enabled = True
    note({"type": "crypto_request", "generation": generation})
    return False


def restore():
    global pending, pending_crypto, crypto_committed, complete, observed_after_ready
    if pending_crypto is not None:
        frame, sepc, generation = pending_crypto
        if integer(frame + 0x100) != sepc + 4 or any(integer(frame + register * 8) for register in range(10, 14)):
            raise ValueError("fault-key deposit did not commit a canonical Success reply")
        # The original ledger authenticates the exact Ready Entropy root. Its sealed
        # implementation generates this purpose-specific key only from CryptoReady.
        # Observe the empty committed reply; never read or log the secret payload.
        crypto_committed = True
        pending_crypto = None
        note({"type": "crypto_committed", "generation": generation})
        gdb.write("C4_CRYPTO_COMMITTED generation=" + str(generation) + "\n")
        if not complete:
            restore_breakpoint.enabled = False
        return False
    if complete and pending is None:
        emit(ledger_snapshot())
        observed_after_ready = True
        note({"type": "subsequent_restore"})
        return True
    if pending is None:
        return False
    role, generation, frame, sepc = pending
    # MM's first Ready may switch to PM. Read the original caller frame, not the
    # new current frame; its reply was committed before that address-space switch.
    if integer(frame + 0x100) != sepc + 4:
        raise ValueError("Ready did not advance its original ecall exactly once")
    status = integer(frame + 10 * 8)
    if any(integer(frame + register * 8) for register in (11, 12, 13)):
        raise ValueError("Ready reply has noncanonical payload registers")
    emit({"type": "reply", "role": role, "generation": generation, "status": status})
    snapshot = ledger_snapshot()
    emit(snapshot)
    note({"type": "post_commit", "role": role, "generation": generation, "frame": frame, "sepc": sepc + 4, "ready_mask": snapshot["ready_mask"]})
    if role in (6, 11):
        # QEMU is stopped and the original service has completed its durable Flush
        # chain before Ready. Copies preserve exact intermediate store evidence.
        target = Path(config["snapshots"][str(role)])
        if target.exists():
            raise ValueError("snapshot already exists")
        shutil.copyfile(config["run_image"], target)
        note({"type": "store_snapshot", "role": role, "path": str(target)})
    pending = None
    gdb.write("C4_COMMITTED role=" + str(role) + " generation=" + str(generation) + " mask=" + hex(snapshot["ready_mask"]) + "\n")
    if verifier.successful_roles == set(range(1, 12)):
        complete = True
        if config.get("exit_role") is not None:
            # An all-Ready fault fixture still has to declare exit and finish D90/D130.
            restore_breakpoint.enabled = False
            return False
        # The driver resumes through the next actual restore, rather than sleeping
        # for an arbitrary duration. Fatal/exit breakpoints stay enabled throughout.
        return True
    restore_breakpoint.enabled = False
    return False


def boot_entry():
    global kernel_base, restore_breakpoint
    # HiveBase BootKernelTrapFrame repr(C): sepc at 0x100. The exact delivered
    # zero-based kernel ELF has entry 0, independently checked by the driver.
    kernel_base = integer(int(gdb.parse_and_eval("$a0")) + 0x100)
    if kernel_base == 0 or kernel_base % 4096:
        raise ValueError("invalid kernel placement")
    note({"type": "kernel_placement", "base": kernel_base})
    CheckedBreakpoint(kernel_base + config["symbols"]["ready"], ready_request)
    restore_breakpoint = CheckedBreakpoint(kernel_base + config["symbols"]["restore"], restore)
    # Arm only for a pending observed request. Stopping at every ordinary IPC
    # restore would perturb the very deadline/custody behavior being measured.
    restore_breakpoint.enabled = False
    CheckedBreakpoint(kernel_base + config["symbols"]["crypto"], crypto_request)
    for name, address in config["failure_symbols"].items():
        CheckedBreakpoint(kernel_base + address, lambda name=name: fail("entered " + name))
    if config.get("exit_role") is not None:
        install_exit_breakpoints(kernel_base)
    return False


class Finish(gdb.Command):
    def __init__(self):
        super().__init__("scriptos-c4-finish", gdb.COMMAND_USER)

    def invoke(self, argument, from_tty):
        try:
            if not complete or pending is not None or pending_crypto is not None or not observed_after_ready:
                raise ValueError("observation ended before eleven committed Ready replies")
            if not crypto_committed:
                raise ValueError("no committed CryptoReady fault-key deposit")
            emit(ledger_snapshot())
            emit({"type": "finish"})
            note(verifier.result())
            gdb.write("C4_POST_COMMIT_PASS\n")
        except Exception as error:
            fail(error)


# Compare field offsets in the external DWARF against the delivered build's
# compiler diagnostic. The debug ELF is a type oracle only, never an address oracle.
for name, expected in config["layouts"].items():
    current = gdb.lookup_type(name)
    fields = {field.name: [field.bitpos // 8, field.type.sizeof] for field in current.fields() if field.name is not None}
    if current.sizeof != expected["size"] or fields != expected["fields"]:
        raise ValueError("debug type does not match delivered layout: " + name)

Finish()
CheckedBreakpoint(config["boot_entry"], boot_entry)
