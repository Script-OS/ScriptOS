# A1 closed-prefix window and typed AuditStream checkpoint (2026-10-05)

## Scope and authority

Input Git baseline: `5c7da218` (the independent AnonymousMemory review commit). This is only
the A1 slice of `c5-durable-audit-delivery`; A2 durable batch/Head and recovery, A3 measured
pressure/reserve, and A4 startup/shutdown consumers remain open. The semantic authority is
D136/D139 and the current M1 implementation handoff. The actual wire contract is
[`audit-checkpoint-v1.0.md`](../../../../docs/interfaces/kernel-abi/audit-checkpoint-v1.0.md).

The existing AuditStream (tag 33, unique Audit root handle) now has InterfaceRevision 2 and
OperationSetId `0x534f_5341_5544_0002`. OperationId 2/3/4 are ReadProgress, SealPrefix, and
AcknowledgePrefix, all using the existing Drain right. The original Drain=1/Wait paths and
656-byte D90 record encoding remain. There is one typed shared decoder and runtime-native
constructor/result decoder; no receipt handle, kernel digest, second stream, or compatibility
decoder was added. The formal dispatcher resolves the exact current Audit root, generation,
unique handle, live grant, and boot publication before changing the window. The existing
verification root was renamed to `formal_handle_audit_stream` so the stack gate follows both
Drain and checkpoint branches.

The kernel retains one bounded closure fact per unacknowledged creation sequence:
Pending, TerminalUndelivered, Delivered, or Withdrawn-before-dispatch. A terminal is Delivered
only after Drain's complete copyout and exact consume. ReadProgress stops at the first open
creation-order hole; SealPrefix fixes one closed cut/count pair; exact Ack returns its window
positions only after Audit asserts its own durability. Duplicate seal/ack is idempotent, a
different in-flight cut is denied, and future/old/wrong-generation cuts cannot refund another
event. This is a local window mechanism, not a claim that the current C4 Audit consumer persists
or acknowledges checkpoints. The installed window is at most the current 2048-record spool;
A3 must derive and test its final budget. Until A2/A3, cumulative exhaustion still stops a
finite generation.

Changed files are `crates/sos-kernel/src/invocation.rs`, `formal_runtime.rs`,
`production_runtime.rs`, `crates/shared/src/kernel_abi.rs`, `crates/runtime-native/src/trap.rs`,
`crates/boot/verify-formal-abi.sh`, `machines/qemu-virt-m1-profile.rs`, the new wire document,
and navigation in `native-abi-v10.0.md` / `audit-record-v1.1.md`. All source SHA-256 values,
the exact producer argv, eleven current ELF sizes/hashes, original logs, and both generations
of independently replayed profile candidates are in the archive below.

## Verification and boundaries

| Execution | Exit/result |
|---|---|
| `RUST_MIN_STACK=33554432 CARGO_TARGET_DIR=target/a1-cargo cargo test --locked --offline -p sos-kernel --lib` | RC 0; 1021/1021, including existing D90/Wait/Drain and A1 interleaving |
| `RUST_MIN_STACK=33554432 CARGO_TARGET_DIR=target/a1-cargo cargo test --locked --offline -p shared -p runtime-native --lib` | RC 0; 219+16/235 |
| Focused typed canonical success/negative test after the final decoder adjustment | RC 0; 1/1; rejects `cut=0` with a nonzero closure count |
| `openspec validate c5-durable-audit-delivery --strict` | RC 0 |
| Official `verify-formal-abi.sh`, with an absolute `CARGO_TARGET_DIR` | RC 1 at the previously recorded, independent architecture-debt gate; exact profile, host/cross, ELF, call graph, and every stack root passed; `formal_handle_audit_stream` = 18,272 bytes |

The first ordinary kernel host run used the default test-thread stack and aborted in an
existing `boot_generation` test before reaching A1. The rerun above configured 32 MiB and
passed all 1021 tests. A relative `CARGO_TARGET_DIR` allowed the formal script to reach its
packaging integration test but made its relative Entropy ELF path unavailable from Cargo's
test working directory; the absolute-path rerun passed that test. The first absolute-path
run then found the old `formal_handle_audit_drain` symbol name in the stack verifier; changing
that one checked root to `formal_handle_audit_stream` made the complete stack gate pass. These
diagnostic RCs and the corrected runs are all retained in the archive.

The final profile producer was replayed twice on the same current eleven root ELFs and public
test provenance seed. Both 140,799-byte outputs are identical to the checked machine profile,
SHA-256 `fbec81e7dd5f829a621b0aca789c1d6bd45ba769a6e549b7a03925f6ab6a2110`.
Relative to the prior checked profile, only 48 existing digest fields changed: the four
root artifact/context digests for each of eleven roles, plus four occurrences of Audit's
initial-handle-plan digest. No handle count, right, role, dependency, Ready contract, address,
deadline, capacity, or budget field changed. The last typed decoder adjustment changed only
three artifact-derived digests in roles 1–7 and 9–11; role 8 and loaded image digests were
stable. The final official run passed exact source comparison and stopped at the same
`pid_message_ipc=808/800` and `raw_hpa_gpa=624/610` debt counts already recorded before A1;
neither baseline was raised. No signed raw, new QEMU run, persistent Head, or restart recovery
is claimed.

The [raw evidence archive](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261005-a1-closed-prefix.zip) is 1,118,775 bytes, SHA-256
`048dd8a301bdabf028c3c871401d74d0ad4c762ad4ad3f70dca8dda013e73406`; ZIP CRC
and every member's SHA-256 were checked after writing. It contains no boot signing key or
private provenance bytes. A2 must explicitly trigger checkpoint progress when a prefix closes
through Withdrawn alone, since no new Terminal Readable edge is produced for that case.
