# BP2 initial Selection locator: limited wire evidence (2026-10-20)

Branch: `codex/bp2-initial-selection-20261020`, after journal-v2 commit `f6783552`.

The assembler `StartupData kind=2` provisioning prefix now consists of the original
104-byte CatalogBinding, 272-byte Native source selector, and a separate 32-byte initial
Blueprint Selection Raw ObjectId. The following provenance trust preimage retains its
existing format. All-zero locator means absent; a nonzero locator is typed on decode. The
MM kind keeps its original 376-byte prefix. An old 376-byte assembler prefix fails the
canonical length gate. The signed BootRoot image authenticates the bytes, but the locator
alone grants no RawStore claim, committed selection, management authority or launch.

Verification:

- `cargo test -p shared startup_abi::tests --lib`: 9 passed.
- Targeted `boot_root` encoder/decoder test: 1 passed.
- `cargo test -p scriptos-system-services --features package-verification --lib assembler_runtime::tests`: 4 passed, including delivery of the independent locator.
- `cargo test -p packaging --lib`: 201 passed, 3 failed, 23 ignored after updating the manual assembler payload fixture. All three failures are identical on clean `main` at `06e1a08e` (separate temporary worktree): `approved_pm_start_endpoint_is_local_to_each_workspace_and_only_its_assembler`, `m1_pm_start_contract_is_local_single_move_and_keeps_original_prefixes`, and `package_identity_is_written_into_the_derived_root_plan`. They are existing baseline debts outside this wire slice. The temporary worktree and its Cargo target were removed.

This slice does not supply a nonzero locator in the production machine, preseed Selection
and configuration objects, validate their full closure, publish the Selection journal
operation, or hand a read-only config view to a loader. BP2 task 2.2 remains open.

Next producer dependency: `bootstrap_provision::prepare_image` authors Package winner
records and Refs but does not return the exact `NodePublication` Ref sequences needed to
compute the canonical Assembly ObjectId before the signed BootRoot is built. Reuse that
authoring result or read back a staged mounted store; do not guess a sequence constant.
The existing Assembly writer also reads every historical journal candidate as an Assembly
record, so a committed Selection would currently fail on the next Assembly write. That
history walk needs a kind-aware candidate/closure check in the same owner before a
Selection writer is enabled.
