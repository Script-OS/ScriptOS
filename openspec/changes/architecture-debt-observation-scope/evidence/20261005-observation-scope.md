# Architecture debt observation scope evidence (2026-10-05)

## Classification

The source census and audit are frozen in `openspec/changes/poc-to-target-cutover/reviews/evidence/architecture-debt-gate-20261005/bundle.zip`; the cited audit conclusion is G15/G16. The same original patterns and eligible-file scope were applied to both frozen inputs, then the checker’s narrow classifications were applied:

| Category | 4315d58e original hits | Excluded original lines | Projected original | Current frozen hits | Excluded current lines | Projected current | Baseline before → after |
|---|---:|---:|---:|---:|---:|---:|---:|
| `pid_message_ipc` | 812 | 12 | 800 | 847 | 39 | 808 | 819 → 800 |
| `raw_hpa_gpa` | 610 | 0 | 610 | 626 | 2 | 624 | 610 → 610 |

PID exclusions are token-level. On `crates/boot/run.sh` only `ECHO_PID`, `TAIL_PID`, `QEMU_PID`, `TIMER_PID`, `INJECT_PID`, and `RUN_SH_PID` tokens are erased before rechecking the original PID/Message token pattern on that same line. The 12 historical and 37 current excluded source lines are host child lifecycle/signal bookkeeping. Mixed lines retain a count if another original-pattern token remains. The other two current exclusions are exact negative contract sentences at `crates/system-services/src/bin/process-manager.rs` and `crates/system-services/src/lib.rs`; each is one line and neither implements a consumer.

The two raw exclusions are exact explanatory comment lines: `crates/hivebase/src/boot_block.rs` describes a coherent HPA-backed mapping without request-engine authority, and `crates/sos-kernel/src/boot_materializer.rs` says a GPA in `BootResidentPageFact` is a verified historical fact rather than backing authority. Neighboring code and all other matching lines remain observed. The two category baselines are not raised; PID is set to the projected original input (800), and raw stays at its prior 610. The current projection therefore remains over baseline by 8 and 14 lines respectively.

The complete excluded source-line text and its physical-line multiplicity for each frozen input are listed in [`exclusions.tsv`](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/architecture-debt-observation-scope/evidence/exclusions.tsv). The zip census retains the full historical/current eligible source trees and original-rule details output; replaying the checker with this rule subtracts only the listed source lines.

## Positive and negative shim

Fixture root: `/tmp/obs-scope-shim/repo`, with the checker and baseline copied from this worktree. It contains a host-only `ECHO_PID` line, a mixed `QEMU_PID` + `Message` line, a true `VFS_PID` line, both exact negative sentences alongside true `Message`/`sender_pid` use, both exact raw comments alongside true `IMAGE_HPA`/`GPA` code, and no other matching source.

| Invocation | RC | Result |
|---|---:|---|
| `sh crates/boot/check-architecture-debt.sh --details` in fixture root | 0 | PID=4 and raw=2; details retain the mixed line, `VFS_PID`, `Message`, `sender_pid`, `IMAGE_HPA`, and `GPA`; host-only and four exact explanation lines are absent. |
| `sh crates/boot/check-architecture-debt.sh --expect-zero --details` in fixture root | 1 | PID=4/raw=2 remain nonzero and fail. |
| `PATH=/tmp/obs-scope-shim/failbin:$PATH sh crates/boot/check-architecture-debt.sh --details` | 2 | Injected classification `awk` failure is reported as `architecture debt classification failed`; it cannot become a zero count. |
| `PATH=/tmp/obs-scope-shim/rgfail:$PATH sh crates/boot/check-architecture-debt.sh` | 2 | Injected `rg` status 2 is reported as scan failure at `legacy_syscall`; it cannot become a zero count. |

Exact stdout/stderr captures for these fixture invocations are under `evidence/captures/`. The injected `rg` failure writes no stdout. The injected `awk` failure retains the already printed `legacy_syscall` summary (112 bytes); the failing category's partial output is captured by command substitution and is not emitted as a category result or overall success. Both stderr captures preserve the injected diagnostic and checker error. The positive capture shows the exact four retained legacy lines and has no stderr.

## Checker runs

The frozen historical/current source trees were read from the audit bundle to temporary roots, with this checker and the new baseline copied over. Both ran with `sh crates/boot/check-architecture-debt.sh --details`: historical RC=0 (`pid_message_ipc=800/800`, `raw_hpa_gpa=610/610`); current frozen RC=1 (`808/800`, `624/610`). Their complete results were read from stdout/stderr; the category counts and final state are recorded here to avoid duplicating the audit bundle’s full census output.

The current shared worktree ran:

| Invocation | RC | PID result | Raw result |
|---|---:|---|---|
| `sh crates/boot/check-architecture-debt.sh` | 1 | 808/800 REGRESSION | 624/610 REGRESSION |
| `sh crates/boot/check-architecture-debt.sh --details` | 1 | 808/800 REGRESSION | 624/610 REGRESSION |
| `sh crates/boot/check-architecture-debt.sh --expect-zero` | 1 | 808/0 REGRESSION | 624/0 REGRESSION |

These are expected refusals: the classification removes only audited false observations; it does not claim the actual remaining debt passed. The observed stdout contains the tabled counts and stderr is `architecture debt regression detected` for all three invocations. No full default/details output is duplicated into this change.

## Verification

OpenSpec strict validation, local-link checks, and scoped diff review are recorded after completion below. No Rust build or Cargo artifacts were produced.

Final checks: `openspec validate architecture-debt-observation-scope --strict` — RC=0; relative Markdown links across the four change Markdown files resolve; `sh -n crates/boot/check-architecture-debt.sh` and scoped `git diff --check` — pass; audit bundle readback via `python3 openspec/changes/poc-to-target-cutover/reviews/evidence/architecture-debt-gate-20261005/verify.py` — `ok=true`, 724 members, 609 source inputs, 14 recorded shell executions. The scoped diff contains only the checker, PID baseline row, and this change’s proposal/tasks/evidence.
