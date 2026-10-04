# Anonymous memory current evidence (2026-10-05)

This note separates the historical checkpoint, current constrained wiring, prior C4 exit evidence, and the newer host audit. It does not change implementation authority or acceptance scope.

## Historical checkpoint

The dated §253 entry in [Memory Service](../../../../docs/architecture/system-services/memory-service.md) records the 2026-09-13 state: live exact-range Decommit had been connected, while anonymous grants and the eleven-root guard remained closed at that checkpoint. The dated §256 entry later records Package's Native heap connection and a Package anonymous-operation roster. These dated entries remain historical records; neither is rewritten as a current implementation claim.

## Current constrained authorization and consumers

- [`C4_MM_CLIENT_OPERATIONS`](../../../../crates/shared/src/system_boot.rs) copies the live C3 prefix, assigns the four new roots bulk operations, then grants Reserve/Commit/Decommit/Release anonymous operations only to Package and assembler. Its source comment calls this construction input; it does not authorize ordinary processes.
- The [anonymous operation audit](../../poc-to-target-cutover/reviews/20261003-anonymous-operation.md) confirms that Native ABI10 op7 validates the exact Active MemoryControl/grant/ledger and restricts the current target to this generation's BootRoot. Its formal consumer is the kernel runtime dispatch in [`production_runtime.rs`](../../../../crates/sos-kernel/src/production_runtime.rs), which revalidates Active MemoryControl and materializes the exact committed Preserve range before returning success.
- The same audit records the HS v5 private gateway's stopped-workspace/Frozen-owner boundary and identifies the formal handoff/materialization paths. The gateway remains private; its host harness uses a test data-plane and does not execute the production aperture, CSR/fence, or cross-process transport.

## Existing C4 exit evidence

The original [C4 post-repair acceptance record](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md) reports the C4 phase exit, final signed input, eleven-root successful Ready, and the normal consumer. It explicitly keeps C5/M1, ordinary user activation, shell, and `/app`/`/deps` work open. That record is prior C4 acceptance evidence; this documentation sync does not rerun or broaden it.

## Current host audit and remaining gates

The 2026-10-03 anonymous operation audit checks MM, kernel, and HS journal behavior and the shared codec. Its host fixtures exercise the original authorities, but do not execute Native CSR/copy, a real HS aperture or cross-process transport, actual all-hart invalidation, or complete H4. The audit explicitly leaves complete allocator empty/drain, ordinary-process admission, sealed/file/CoW/shared backing, pager replacement, and deep concurrency to MM-2, PAGER-2, and MEM-HEAP-1. Therefore the current sentence reports the constrained wiring and prior C4 exit while preserving these independent acceptance gates.

## Scope check

This change edits only this evidence note, its proposal/task status, and the current empty-page-purge conclusion in Memory Service. It does not change runtime code, ABI/wire, grants, budget, completion state in other work, or C5 apply state.
