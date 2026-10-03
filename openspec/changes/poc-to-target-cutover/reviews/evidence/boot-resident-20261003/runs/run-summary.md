# Boot resident host test execution

HEAD stayed at `2905e7d0ccf6cfc042fdf8ad04ce417e8e52c6b0`; tracked status was clean before and after. Source SHA-256 values in `pre-run.json` and `post-run.json` matched for `boot_materializer.rs`, `boot_resident_gateway.rs`, `crates/sos-kernel/Cargo.toml`, and `Cargo.lock`.

Toolchain: `rustc 1.98.1 (48a229cea 2026-09-01) (Homebrew)`, `cargo 1.98.1 (797e8a9bc 2026-08-05) (Homebrew)`. Initial disk observation: 49 GiB available. The dedicated target was initially absent. Commands ran serially with `RUST_MIN_STACK=67108864`, `CARGO_TARGET_DIR=/Users/lordcasser/workspace/projects/ScriptOS/target/boot-resident-audit-owned-cargo`, and one test thread.

- Command 1: gateway `tests` filter; RC 0; 15 passed, 0 failed, 0 ignored, 1077 filtered. All 15 fully qualified names and raw output are in `parsed-results.json` and `01.stdout`/`01.stderr`.
- Command 2: actual materializer test module is `resident_budget_tests` (not `tests`); RC 0; 2 passed, 0 failed, 0 ignored, 1090 filtered. Both qualified names and raw output are in `parsed-results.json` and `02.stdout`/`02.stderr`.
- Total: 17 passed across 2 commands. Compile stderr included warnings; raw warnings remain unmodified in the `.stderr` files (kernel test build reported 119 warnings).

The dedicated Cargo target is intentionally retained for the following isolated observation experiment. At 2026-10-03T01:11:08Z, `du -sk` reported 772484 KiB; `df -h target` reported 48 GiB available. Do not remove this target until root confirms the follow-on experiment is complete.

These are host tests. They are protocol/fixture and capacity-helper evidence only; they do not establish HS/RISC-V execution, real resident PTE publication, or end-to-end materialization/rollback correctness.
