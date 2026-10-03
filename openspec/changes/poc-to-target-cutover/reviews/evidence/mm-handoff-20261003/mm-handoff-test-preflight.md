# MM handoff / import host-test preflight

## Baseline and execution gate

- Expected baseline short form `1d2d4685` matched current HEAD: `1d2d4685bdfa3e247ba9655633e3e24a280a23a6`.
- Tracked worktree status was clean at inspection.
- `target/mm-handoff-audit-owned-cargo` was absent at inspection.
- Disk at `target`: 460 GiB total, 390 GiB used, 38 GiB available (92%).
- No Cargo command was run.
- Kernel host test command family previously established as feasible: `cargo test -p sos-kernel --lib --features formal-c3,c4-memory-import <exact-test> -- --exact --test-threads=1`. The test-only `formal_test_machine` is compiled under `#[cfg(all(test, feature = "formal-c3"))]` (`boot_generation.rs:1299–1302`), and the test module is `#[cfg(test)]`; this is host-side fixture execution.
- System services host test family is source-supported by `#[cfg(test)]` module inclusion (`src/lib.rs`, `mm_registry.rs`, `mm_registry_anonymous.rs`); `c4-memory-import` is the consumer feature declared in its manifest. Shared parser tests are ordinary host unit tests, with two C4 policy cases gated by `c4-memory-import`.
- HS execution is a separate layer. Host architecture is `arm64`; HiveBase is an HS/RISC-V target and no HiveBase tests are proposed as host evidence. A host kernel/service fixture cannot establish execution of HS code, real aperture mapping, or guest behavior.

## Located declarations and features

### Kernel handoff and import window

`crates/sos-kernel/src/boot_memory_handoff.rs` is included as private module `boot_memory_handoff` in `src/lib.rs`; its `#[cfg(test)] mod tests` starts at line 1138. All five tests below are under `#[cfg(test)]` without an additional feature gate:

| Exact test | `fn` line | Focus |
|---|---:|---|
| `boot_memory_handoff::tests::unarmed_and_wrong_binding_are_rejected_without_mutation` | 1197 | Admission/binding denial without mutation. |
| `boot_memory_handoff::tests::actual_start_fact_sequence_is_bound_only_by_commit` | 1221 | Start fact association and commit boundary. |
| `boot_memory_handoff::tests::import_operation_is_authority_derived_and_commit_permanently_stales_object` | 1257 | Import operation identity and terminal staleness. |
| `boot_memory_handoff::tests::retain_is_denied_and_exact_release_advances_generation` | 1302 | Handoff retention denial and exact release lifecycle. |
| `boot_memory_handoff::tests::boot_router_never_sends_handoff_to_generic_objects` | 1334 | Dedicated routing. |

`crates/sos-kernel/src/boot_import_window.rs` is private module `boot_import_window`; `#[cfg(test)] mod tests` begins line 1834. One existing test, no additional feature gate:

| Exact test | `fn` line | Focus |
|---|---:|---|
| `boot_import_window::tests::sealed_window_is_ro_nx_late_bound_and_closed_before_recycle` | 1880 | Real host lifecycle fixture for sealed import-window permissions, late binding, and close/recycle. |

### MM import parser / registry validation

`crates/shared/src/boot_memory_import.rs` is `shared::boot_memory_import`; its existing host tests include:

| Exact test | `fn` line | Feature | Focus |
|---|---:|---|---|
| `boot_memory_import::tests::canonical_stream_is_exact_and_indexable` | 1647 | Always | Parses/indexes an actual fixture stream. |
| `boot_memory_import::tests::digest_reserved_order_and_semantics_fail_closed` | 1719 | Always | Rejects malformed wire semantics. |
| `boot_memory_import::tests::cross_record_drift_fails_even_with_a_recomputed_transfer_digest` | 1737 | Always | Actual cross-record validation despite recomputed digest. |
| `boot_memory_import::tests::selected_stream_rejects_the_other_memory_import_version` | 1823 | Always | Revision gate. |
| `boot_memory_import::tests::c4_policy_codec_is_exact` | 1848 | `c4-memory-import` | C4 policy codec. |
| `boot_memory_import::tests::c4_policy_and_root_tampering_fail_closed` | 1890 | `c4-memory-import` | C4 policy/root tampering. |

These parse real serialized word fixtures through `BootMemoryImportStreamView`; they are not source-string assertions.

`crates/system-services/src/mm_registry.rs` declares `#[cfg(test)] mod tests` at line 1797. Its actual stage path invokes `BootMemoryImportStreamView::parse` and `MmBootRegistry::stage` (for example lines 1866–1908); relevant exact tests:

| Exact test | `fn` line | Feature | Focus |
|---|---:|---|---|
| `mm_registry::tests::candidate_owns_records_and_activation_is_monotonic` | 1866 | Always | Parses/stages an import stream, checks projected root/object/page/layout records, then transitions Candidate→Active. |
| `mm_registry::tests::capacity_failure_is_effect_free_and_final_registry_is_not_a_stream_shadow` | 1913 | Always, with C4-gated size assertions | Stage capacity failure leaves registry vacant; compares final owned-state sizing. |
| `mm_registry::tests::c4_stage_rejects_child_or_workspace_exhaustion_without_publishing_records` | 2402 | `c4-memory-import` | C4 import-stage capacity validation without record publication. |

The anonymous allocator is nested as `mm_registry::anonymous`; its test module is `#[cfg(test)]` in `mm_registry_anonymous.rs`, sourced from `mm_registry_anonymous_tests.rs`. It consumes staged/imported identity rather than merely checking a source string:

| Exact test | `fn` line | Feature | Focus |
|---|---:|---|---|
| `mm_registry::anonymous::tests::reservation_uses_imported_identity_and_original_layout_with_guard_charge` | 267 | `c4-memory-import` | Reservation binds imported identity and original layout/guard charge. |
| `mm_registry::anonymous::tests::root_ceilings_include_boot_actuals_guards_and_prepared_preserve_but_not_parent_authority` | 516 | `c4-memory-import` | Runtime root ceiling includes imported boot actuals and prepared preserve. |

### Production-shaped kernel MM Ready

`crates/sos-kernel/src/boot_generation.rs` has a `#[cfg(test)] mod tests` at line 2840–2841. Its production-state tests run against host-owned ledgers, lifecycle, resident authority, and test gateway fixtures; they are not textual source tests. Candidate exact tests:

| Exact test | `fn` line | Focus |
|---|---:|---|
| `boot_generation::tests::production_resident_commit_and_freeze_reach_roots_materialized` | 17319 | Production-shaped resident set commit/freeze transition with an actual materializer fixture. |
| `boot_generation::tests::production_mm_ready_activates_root_pinned_memory_control` | 18628 | MM Ready activates the root-pinned memory-control authority. |
| `boot_generation::tests::production_mm_ready_wakes_exact_pm_wait_once` | 19024 | Production-shaped MM Ready wake/receipt path. |

The module also contains `boot_generation::tests::pager_ready_rejects_historical_mm_ready_after_real_d90` at line 18224; it is a boundary check, not necessary in the minimum pass unless root wants the post-D90 guard included.

## Smallest meaningful candidate set

Recommend 12 exact tests across host crates:

1. Kernel handoff: `boot_memory_handoff::tests::actual_start_fact_sequence_is_bound_only_by_commit`
2. Kernel handoff: `boot_memory_handoff::tests::import_operation_is_authority_derived_and_commit_permanently_stales_object`
3. Kernel handoff: `boot_memory_handoff::tests::retain_is_denied_and_exact_release_advances_generation`
4. Kernel import window: `boot_import_window::tests::sealed_window_is_ro_nx_late_bound_and_closed_before_recycle`
5. Shared actual wire parse: `boot_memory_import::tests::canonical_stream_is_exact_and_indexable`
6. Shared actual import validation: `boot_memory_import::tests::cross_record_drift_fails_even_with_a_recomputed_transfer_digest`
7. MM registry stage/publication: `mm_registry::tests::candidate_owns_records_and_activation_is_monotonic`
8. C4 registry capacity: `mm_registry::tests::c4_stage_rejects_child_or_workspace_exhaustion_without_publishing_records`
9. C4 imported-identity consumer: `mm_registry::anonymous::tests::reservation_uses_imported_identity_and_original_layout_with_guard_charge`
10. Production-shaped materialization receipt/freeze: `boot_generation::tests::production_resident_commit_and_freeze_reach_roots_materialized`
11. Production-shaped MM Ready authority activation: `boot_generation::tests::production_mm_ready_activates_root_pinned_memory_control`
12. Production-shaped MM Ready wait publication: `boot_generation::tests::production_mm_ready_wakes_exact_pm_wait_once`

Candidate command feature sets (exact invocations remain subject to root selection): kernel tests with `formal-c3,c4-memory-import`; `shared` parser tests with `c4-memory-import`; `scriptos-system-services` registry tests with `c4-memory-import`. All commands should use `RUST_MIN_STACK=67108864`, `CARGO_TARGET_DIR=/Users/lordcasser/workspace/projects/ScriptOS/target/mm-handoff-audit-owned-cargo`, and `--test-threads=1`. No Cargo command has been run; the dedicated target remains absent.

## Evidence schema and input identity

For a later runner, the preflight identifies the following raw result schema as required by the request: per command retain exact argv and cwd, allowlisted build environment (`CARGO_TARGET_DIR`, `RUST_MIN_STACK` plus explicit Cargo feature arguments), UTC start/end, integer exit code, original stdout/stderr bytes and SHA-256; pre/post HEAD and SHA-256 for every source/manifest/Cargo.lock input; source test name and declaration line; actual test names/status/summary parsed from stdout; and target initial-absence/final ownership state. Keep stdout/stderr unmodified. This is a proposed evidence schema only; it is not a recorded test run.

SHA-256 at preflight (baseline source identity):

| Input | SHA-256 |
|---|---|
| `crates/sos-kernel/src/boot_memory_handoff.rs` | `117a9f1617e4701a3cb1e969cef265618e1d555af6c555b6f0924f6cb6ae51ba` |
| `crates/sos-kernel/src/boot_import_window.rs` | `50261f0905658025209973c9163771e82ef37382bf22a96007118ce35dacc20a` |
| `crates/sos-kernel/src/boot_generation.rs` | `93a869bba92c0b178baafe52b40104c497c91f3cf54d8e7dffeec39fdf5d780f` |
| `crates/sos-kernel/src/boot_runtime.rs` | `2956cbffb3774ffc2bbde01c106d5d15e9e9b6320492310d764082fd02a604f1` |
| `crates/sos-kernel/src/production_runtime.rs` | `c9d71ef72e8f04db9d10f4fc78f7658de84541728b7914dfefd7c8464c321226` |
| `crates/system-services/src/mm_registry.rs` | `a4eb0ac6849453da543c09aa17b5ae052bdcb53db9d2a5d664741ebbb4613344` |
| `crates/system-services/src/mm_registry_anonymous_tests.rs` | `e4114eeee8824568514ff332ec39fa67ce5c7fda695fdbc6cf7b615ebb9f61f0` |
| `crates/shared/src/boot_memory_import.rs` | `791f20f1bcdb2657633410ca7148fcc70cac152b7cc5fce3dce7eb8784a52f8a` |
| `crates/sos-kernel/Cargo.toml` | `e23ad3b0f6c46abd6f4ccfdfad3ecb7614088367477d43d46773030878157813` |
| `crates/system-services/Cargo.toml` | `ba8acfa3c769aea8c266533d67d5828b5a944fd54d9dd25bf8d539448b75d807` |
| `crates/shared/Cargo.toml` | `7fbbb73d8f9b555f9b33c559fce096dbb69bd7d52f9e7c61b7e9c96e575bab9d` |
| `Cargo.lock` | `68234d494905208f67b8c8f71956c02d8651cda2f8d115f70ba720108f734bfe` |

Other relevant immutable implementation/declaration input SHA, should kernel import/Ready coverage be expanded: `crates/sos-kernel/src/boot_materializer.rs` = `c034470556a15d14ce27f31f1c702b5a6846ca29667e882422040c8c1bb9e32c`; `crates/sos-kernel/src/boot_generation_ledger.rs` = `e5ee533089256e5d770497428dd3e2fb1f9f9908798c8e4455b2709908d88bdd`.
