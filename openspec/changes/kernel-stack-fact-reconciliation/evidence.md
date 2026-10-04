# Kernel stack fact reconciliation evidence

## Budget authority and artifact facts

- Existing approved decision: `openspec/changes/poc-to-target-cutover/plan.md` §2.1 records the 2026-09-08 ruling and 2026-09-13 update; temporary §264 records the C4 resident/runtime budget update. This change adds no threshold decision.
- Runtime source: `crates/sos-kernel/src/formal_runtime.rs` lines 78–85 select 256 KiB for non-`c4-memory-import`, 512 KiB for C4, and derive the live-token ceiling by reserving 16 KiB.
- Formal gate: `crates/boot/verify-formal-abi.sh` lines 754–766 requires runtime stack/live-token anchors `524288:507904`, reserve `16384`, and checks phase ceilings and their sum.
- Retained ELF evidence: `openspec/changes/poc-to-target-cutover/reviews/evidence/native-20261003/stack-budget-facts.json` records a read-only extraction from the retained normal C4 ELF: `0x80000/0x7c000/0x4000` = 524288/507904/16384. Its source HEAD, ELF SHA, and reviewed source SHAs are recorded there. No build, signing, or QEMU was run for this document change.
- C4 formal acceptance: `openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md` records the prior official gate RC=0 and a deepest runtime path of 425232/507904 bytes. That is existing acceptance evidence, not a new gate run.

## Document changes

- Native load recipe: GNU_STACK now states only its zero-size, non-executable geometry and points stack capacity to the generation's kernel runtime policy. It no longer associates ELF GNU_STACK with a kernel stack budget or Native VU stack capacity.
- Scheduling §2.21.2: the current formal paragraph and dispatcher/call-depth limits now state C4 512/496/16 KiB and C3 256/240/16 KiB. The dated 2026-09-08 checkpoint remains in place and is explicitly identified as historical.
- plan §2: the current budget sentence was updated to distinguish C3 256/240/16 KiB from C4 512/496/16 KiB, while retaining D126 bootstrap 64 KiB and HS 128 KiB as independent budgets. The pre-edit sentence was “Thread/idle 256KiB、runtime 240KiB+entry 16KiB、bootstrap 64KiB、HS 128KiB保持；容量按实际需求增加。” The change is limited to this sentence; other parallel plan edits are outside this change. Older entries around §264 and later dated checkpoints retain their historical context.

## Verification

- Before editing, the Native recipe and scheduling document were clean in `git status`; the plan already had parallel edits, so only the specific §2 budget sentence was changed and the other hunks were excluded.
- `git diff --check -- docs/architecture/kernel/process-thread-and-scheduling.md docs/interfaces/storage-formats/native-load-recipe-v1.0.md openspec/changes/kernel-stack-fact-reconciliation` completed without diagnostics.
- Source, gate, capacity, and ELF files were read only. No tests or builds were run.
