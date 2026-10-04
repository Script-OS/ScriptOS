# Validation evidence — 2026-10-04

This is a documentation-only reconciliation of current interface entry points. The current
facts were checked against `native-abi-v10.0.md`, `crates/shared/src/kernel_abi.rs`,
`crates/shared/src/native_profile.rs`, `crates/shared/src/machine_generation.rs`, and the
machine provenance design. Current host acceptance state was checked against
`poc-to-target-cutover/tasks.md`, `reviews/20261003-native-load-path.md`, and
`reviews/20261003-native-provenance.md` (33 unique host tests passed; six full/stripped
package groups passed the supported-profile gate and six signatures were verified).

Commands run:

- `openspec validate native-interface-state-reconciliation --strict` — passed.
- Local Markdown link-target check over the six reconciled interface docs and this change's
  tasks — passed; every relative target exists.
- `git diff --check` — passed.

No Cargo build or test was needed: no code, wire format, fixture, or boot artifact changed.
The actual MM install/seal path, ordinary StartCommit/initial handles, Namespace/VFS,
login/shell, and `/app`/`/deps` runtime remain outside the completed host C4 evidence.
