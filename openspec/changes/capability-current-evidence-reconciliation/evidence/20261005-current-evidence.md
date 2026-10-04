# Capability 当前证据同步实施记录（2026-10-05）

本次只修订 [IPC 权威正文](../../../../docs/architecture/kernel/ipc.md)的三处无日期当前状态：AUTH-1 object/release、generic meta dispatcher，以及 §2.16.3 composite IPC。依据为[授权链审计](../../poc-to-target-cutover/reviews/20261003-capability-authority.md)和[IPC 生命周期审计](../../poc-to-target-cutover/reviews/20261003-ipc-lifecycle.md)。

- `ObjectAuthority` 当前路由 Buffer/Device，`IpcObjectRouter` 路由 IPC objects；Live `install_live` 与 D90 `close_all` 在同一 object gate 内转移、释放 exact 引用。旧 create 的空表限制保留为旧路径描述；File/VFS、完整 D70 与普通用户仍未据此验收。
- generic meta helper 的非 meta `UnsupportedOperation` 继续成立。受限 BootRoot formal StartCommit、Native VU trap 和 typed IPC 是另一条已经接通的当前路径；没有把 generic helper 的 host test 当作 guest 证据。
- 当前 Active BootGeneration 的政策路由、Endpoint/Invocation/Reply composite 和 D90 消费 exact `IpcReclaimReceipt` 已在受限正式链存在。完整 delegation、audit/resource charge、SMP 与 C5/M1 仍按原任务验收。

检查：`openspec validate capability-current-evidence-reconciliation --strict --no-interactive` 通过；所改 Markdown 相对链接可解析；提交范围仅上述正文、此 change 的 proposal/tasks/evidence，没有 Rust、ABI、预算、phase 或长期任务状态改动。
