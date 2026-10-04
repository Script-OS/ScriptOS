# lorefs rollback publication evidence

## Audited contract

`d18dda62` replaced history scanning and the in-memory per-branch tip cache with an exact `fs_root` carried by each store branch tip. `Repo::fs_root(name)` is a branch-name lookup that does not switch branches; `Repo::checkout(revision)` reads an exact revision independently of the current branch. The retained `StoreIpc` adapter follows the same shape: `CMD_FS_ROOT` takes a branch tag and `CMD_CHECKOUT` takes a revision hash. This makes it possible to fetch and validate the candidate tree before issuing `BRANCH_SWITCH`.

`FsBackend::rollback` now obtains the exact root, checks out and parses it, validates the tree namespace, and only then asks the store to switch. The local current branch, tree and tip are assigned after a successful switch. There is no fallible local read after that switch. `bootstrap` now asks the adapter for its current branch, reads and validates that branch root, then publishes the local view. This also fixes host reconstruction when the same `Repo` is currently on a non-default branch.

## Regression results

`cargo test -p lore-store` with an isolated `/tmp/lore-store-target.*` target directory passed: disk 5, E1 6, FS 14; doc tests passed. The target directory was removed after the run.

The FS regressions exercise a known target root checkout error, an externally created branch with a malformed namespace, an absent branch, successful switches in both directions, and a write plus backend reconstruction after failures. They compare current branch, store current branch, exact root and entries; they verify the old view remains writable and the two branches do not acquire each other's entries. A separate reconstruction test verifies bootstrap and subsequent writes stay on a non-default branch.

## Adapter and unknown-result boundary

The host failure injection wraps the real `Repo<StoreBackend>` path and forces the root checkout read to fail before `branch_switch`. It is evidence for the pre-switch read and local publication ordering. It does not execute guest IPC.

`FsStore::current_branch` is required and fallible. The retained store owner now answers `CMD_CURRENT_BRANCH` with a length-delimited UTF-8 name inside the 32-byte IPC payload (maximum 23 bytes), and `service-vfs::StoreIpc` implements the trait by validating this reply. This lets bootstrap query the branch that the store will use for the next commit. The `service-vfs` and `service-store` RV64 bin targets pass `cargo check --locked --offline` for `riscv64gc-unknown-none-elf`; a guest IPC scenario was not run. The store remains the single current-branch owner, and the query/commit pair is not an atomic cross-client transaction.

The branch-switch transport may return an error after the store has applied the switch but before the caller can establish the reply outcome. This change makes no zero-effect claim for such an error and does not attempt a compensating switch. The failure regressions stop before branch switching. Resolution of an unknown IPC result belongs to the adapter/its protocol owner and remains outside this host-local rollback fix.
