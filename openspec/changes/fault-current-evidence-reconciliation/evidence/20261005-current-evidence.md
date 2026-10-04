# Fault current wiring evidence (2026-10-05)

This note distinguishes the 2026-09-13 checkpoint from the current constrained consumer wiring and the remaining PAGER-1 gates. It records existing evidence; it does not claim a new guest or hardware run.

## Historical §246 checkpoint

The dated [plan §2 evidence entry](../../poc-to-target-cutover/plan.md) identifies temporary §246 as 2026-09-13. Its scope was ordinary enqueue/direct receive/bounded receive preserving other readiness bits on the shared WaitSource. At that time fault readiness was not published, the MM dual interest and typed fault receive were not connected, and ABI revision was 7. The paragraph in Memory Service now labels those statements as that checkpoint rather than current status.

## ABI and current consumer wiring

- [Native ABI v10.0](../../../../docs/interfaces/kernel-abi/native-abi-v10.0.md) fixes `KernelABIRevision=10` and explicitly inherits v9.1 §6.1/§6.2, including the BootInstallFaultReplyKey and FaultReceive/FaultReply contracts. [Native ABI v9.1](../../../../docs/interfaces/kernel-abi/native-abi-v9.1.md) defines the boot-key and fault IPC wire details.
- The formal SoS handler in [`formal_runtime.rs`](../../../../crates/sos-kernel/src/formal_runtime.rs) consumes faults through the existing `fault.rs` authority, including trap capture, FaultReceive delivery, typed reply, anonymous install and terminal handling. Its supported route is the current constrained boot-root set described in the [FaultDispatch audit](../../poc-to-target-cutover/reviews/20261003-fault-dispatch.md), not a general ordinary-process admission claim.
- The [SYSTEM MM consumer](../../../../crates/system-services/src/bin/memory-manager.rs) waits on both ordinary request and fault readiness, then performs FaultReceive and FaultReply using typed request/reply codecs. `fault.rs` remains the unique FaultWait and view authority; the formal handler does not create a second dispatcher.

## Existing verification and limits

The 2026-10-03 [FaultDispatch audit](../../poc-to-target-cutover/reviews/20261003-fault-dispatch.md) records 47 unique existing host tests across state-machine, codec, VM and publication fixtures. It explicitly did not execute a real RISC-V trap, uaccess copy fault, RFENCE, or formal HS transport. It also leaves ordinary-process StartCommit, pager replacement, deep concurrency, full PAGER-1 fault matrices, and PAGER-2 backing types to their original gates.

The [C4 post-repair exit record](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md) preserves the signed generation, QEMU consumer, restart and failure-resource closure for that phase. This general C4 exit remains independent evidence; it does not mean the FaultDispatch audit re-ran fault-specific hardware gates or that C5/login/shell/application execution is complete.

## Scope check

This change edits only the §2.19.6 current-evidence paragraph, the explanatory comments at the top of `crates/sos-kernel/src/fault.rs`, and this OpenSpec change. No executable Rust, ABI/wire, authorization, state-machine order, budget, phase cursor, or other task state changed.
