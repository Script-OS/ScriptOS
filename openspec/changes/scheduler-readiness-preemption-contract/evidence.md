# Scheduler readiness preemption contract evidence

## Contract sources

- Read-only historical choice: `openspec/changes/poc-to-target-cutover/plan.md` §389 records the 2026-09-30 selection. The captured audit input is [`existing-policy-choice.json`](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/scheduler-time-20261003/existing-policy-choice.json); the edited plan was not changed.
- The current formal selector is `FormalPublicationState::preflight_formal_readiness_preemption_target` in `crates/sos-kernel/src/formal_runtime.rs` (around line 1306): it scans the prepared future-wake batch by slot, skips current, and returns no target if the batch has no other waking Thread. It does not scan unrelated Ready records.
- `preflight_formal_next_ready_target` (around line 1136) scans after current and wraps for current-origin selection; with idle publication it starts at slot zero. `preflight_formal_next_ready_target_after_future_wake` and its future-wake selector include already Ready records and wakes when selecting an idle resume. D90 successor preparation uses the current slot anchor, excludes the exiting Process set, and considers the prepared wakes with remaining Ready records.
- `preflight_formal_readiness_preemption` prepares the publication and lifecycle/VM Yield tokens before the wake commit. `commit_formal_readiness_preemption` consumes the selected Ready target through the existing fail-stop Yield publication/address-space tail. The event hooks are InvokeStart, active external interrupt, provider Reply terminal wake, and provider Receive Delivered after copyout.

## Independent audit records

- [`20261003-scheduler-time.md`](../poc-to-target-cutover/reviews/20261003-scheduler-time.md) S04–S10 documents current-relative Yield, D90 candidate exclusion, whole-batch winner handling, the event-only preemption exception, source/target preflight, and the absence of timer/CPU quota evidence.
- [`20261003-device-irq-dma.md`](../poc-to-target-cutover/reviews/20261003-device-irq-dma.md) D17 plus [`irq-preemption.txt`](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/device-irq-dma-20261003/source-slices/irq-preemption.txt) records the active external route hook and terminal-only routes.
- The scheduler audit selected and passed `formal_readiness_preemption_switches_to_lowest_waking_slot_not_current`: one host fixture covered a nonempty batch, empty batch, and a lower-numbered Ready Thread outside the batch. This is prior audit evidence; this documentation change did not rerun tests or claim guest CSR, timer-quantum, CPU-accounting, or SMP validation.

## Scope checks

This change edits only the two scheduler/fault architecture documents and this change's proposal, tasks, and evidence, plus the scheduler audit's resolution note. It does not change source, ABI, stack values, Wait winner semantics, phase/README, boot artifacts, the read-only plan §389, or C5 apply state. Periodic timer routing for a Running Thread, runtime CPU metering/quota preemption, and SMP scheduling remain open.

## Validation

- `openspec validate scheduler-readiness-preemption-contract --strict --no-interactive`: valid.
- Scoped `git diff --check`: passed.
- Local Markdown link targets in both architecture documents, this proposal/tasks/evidence, and the scheduler audit resolution note: all resolve.
- No Rust, ABI, stack value, phase/README, startup artifact, or plan §389 diff; no tests rerun for this documentation-only synchronization.
