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

## 2026-10-12 P3 源码注释 follow-up

独立 v325 在 Native104 原预算审查中确认 `verify-formal-abi.sh:994/:1027` 的当前 C4 注释仍写240KiB。该 finding 与 assembler 完整输入保留分开处理；collector 已独立提交 `ec3e9887`。原已完成文档阶段不改源码的事实保留。

本轮仅替换这两行注释：call-depth/live-token 是496KiB；对应 Thread/idle storage512KiB和non-IPC reserve16KiB。原 executable witness `524288:507904`、reserve16384、全部算式/拒绝路径和历史C3 256/240/16KiB未改。

修前/修后两条精确替换、行数保持、所有非注释行逐字一致。`sh -n`、原项目 OpenSpec strict、限定 diff-check 均RC0；没有重建、重签或运行 Host/Native/Guest，不新增运行验收声明。

原件在 `target/evidence/kernel-stack-comment-followup-registration-v1/` 与 `kernel-stack-comment-followup-gate-v1/`。后者 receipt1148B，SHA-256 `719a2b6003e1982a257894ceffe790b25968fc511e3c209520939f3b195ddbe8`。修后脚本139608B / `24643315ed6b1f447d875d0e6a11c778a6263f6fbbef9c18ad21efc494e0f5ba`。独立v327接受两条精确comment替换、非注释字节、历史正文完整保留与当前门值；报告 `root-f1-boot-issuer-joint-review-v327/collector-commit-scope-and-c4-comment-followup-review.json`，39107B / `c7691fdc2c02b247cf8d41ff941ea6496fdf29fdc0c67ce4b20f93c6e8605abc`。仅3.1勾选并单独提交；parent普通MM/F1/C5/M1仍开放。

doc-gate-v1 因误认为该shell脚本属于672 source map，在执行门前失败，原失败回执保留；有效doc-gate-v2为1839B / `64e3c5b39a54244cc3d959ee8ada30b5e71b7ee4a56ec6fef66e5d3bf06e7c56`。该脚本单独pinned，全部672其他source inputs及foreign22不变。按 `openspec/project.md` apply 规则同次回填plan§2最小证据指针；最终strict与限定diff重新核对。
