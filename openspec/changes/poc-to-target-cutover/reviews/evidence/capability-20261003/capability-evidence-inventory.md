# Capability / IPC 只读证据索引

审计对象固定为 HEAD `d12b3a52d53afb1f59f99b198c56a77f148952c5`。本索引按架构条款主题列出可定位的实现声明与测试声明；行号相对下列 HEAD 文件。函数及测试声明索引只证明源码中有对应入口/用例，不能证明运行时行为、完整路径覆盖或测试已执行。架构文档是设计 authority；源码不能反向成为架构 authority。本索引不作缺陷判定，也不据此宣称全仓某行为不存在。

## HEAD 与输入文件 SHA-256

| 对象 | SHA-256 |
|---|---|
| HEAD commit | `d12b3a52d53afb1f59f99b198c56a77f148952c5` |
| `docs/architecture/system-model/capability-model.md` | `e09391ff1a89d2ec3d09e9f59155b4b16fd1e338529494834499b033cc136b4b` |
| `docs/architecture/kernel/ipc.md` | `abb1678b234a00084252f6ae346f1259bfd51f9bb7725c321eda7be052509f99` |
| `crates/security/src/lib.rs` | `d2b856c5092bb009ff64996356ed233d62d799a2ec4eff58f4d603f28a9e6c38` |
| `crates/sos-kernel/src/capability.rs` | `e396ea60de149df903606b0f26c53e685a6120cc63d96a0e656b363efc962e2e` |
| `crates/sos-kernel/src/ipc_core.rs` | `a4d2057f7aa7c751961220362c607c6cdab37ea0b17298fe9b8592f15d4c3b94` |

## 主题映射（12 项）

| 架构条款 / 主题 | 实际实现声明（文件:行） | 测试声明（文件:行） |
|---|---|---|
| Capability ceiling：restrict / delegate / delegate_exact / permits；rights、deadline、depth、budget 与 revocation | `GrantCeiling` impl：`crates/security/src/lib.rs:119-184`（`restrict` 130、`delegate` 152、`delegate_exact` 167、`permits` 184） | `crates/security/src/lib.rs:251` restrict 不扩权；`292` exact delegate；`327` depth；`352` use gate |
| AUTH-1：per-Process HandleTable resolve、restrict、duplicate、close；generation 与 slot retired | `crates/sos-kernel/src/capability.rs:777` resolve、`:880` close、`:926` restrict、`:949` duplicate、`:1130` take_slot；final close planning `:498-581` | `crates/sos-kernel/src/capability.rs:3730` close/generation；`:3826` restrict/duplicate；`:4401` generation exhaustion retires slot |
| IPC transfer modes 与保护边界入口 | 转换准备：`crates/sos-kernel/src/capability.rs:2300` cross-table `prepare_request_attachments`、`:2336` same-table；IPC API：`crates/sos-kernel/src/ipc_core.rs:1067` invoke start、`:1756` send | `crates/sos-kernel/src/ipc_core.rs:9050` same-process；`:9158` prepare/abort move；`:12162` Send 拒绝 borrow |
| cross/same Process transfer：prepare、publish、delivery、abort | Cross-table：`capability.rs:2300` prepare、`:2497` publish preflight、`:2526` commit、`:2664` abort、`:2788` deliver；same-table：`:2336` prepare、`:2505` publish preflight、`:2535` commit、`:2673` abort。IPC receive 入口：`ipc_core.rs:3040` | `ipc_core.rs:9050` 单表到 receive 才发布；`:9158` prepare 不可见且 abort 恢复 move |
| Delegate / DelegateExact 源 grant 收窄 | `capability.rs:1491` reservation preparation；`:1588-1592` 分别调用 `delegate` / `delegate_exact`；same-process 路径 `:2390-2394` | `capability.rs:4059` depth 与 borrow scope；`crates/security/src/lib.rs:292,327` exact/depth |
| Borrow duplicate scope 与 terminal 生命周期 | `capability.rs:949` duplicate 注释及方法（明确 borrowed source 的副本保留相同 `BorrowScope`）；`:978` release_borrows；`:3255` borrow_scope_for；`:3025-3032` request terminal release | `capability.rs:4059` 测试 Delegate 与原 Borrow 在 scope cleanup 时的行为，没有创建 Borrow duplicate；`:4130` 测试 Borrow 交付后的身份绑定与可解析性，也没有创建 duplicate；`ipc_core.rs:10418` 为 receive/reply 生命周期场景，`:11351` 为 provider death 清理场景。duplicate 规则由方法声明可索引，所列测试声明本身不覆盖“duplicate 后同 scope 一并清理”。 |
| Initial grants prepare / abort / preflight / publish | `capability.rs:1446` prepare、`:1709` abort、`:2130` preflight、`:2171` publish；相关 IPC/launch 接入应结合架构条款核读 | `capability.rs:5018` commit；`:5070` prepare failure；`:5177` abort；`:5224` commit 前复查 revocation/deadline |
| Initial grant commit 的 revocation 与 deadline gate | `capability.rs:2130` preflight 与 `:2171` publish；具体调用序列的事实应继续核对调用点，单看声明不足以断言 | `capability.rs:5224` `initial_handle_commit_rechecks_revocation_and_deadline_before_publish` |
| IPC prepare / publish / delivery / abort 主路径 | `ipc_core.rs:1143` prepare invoke start、`:1422` abort invoke start、`:3040` receive、`:4091` reply；attachment 事务实现见 `capability.rs:2300-2800`（cross-table 与 same-table publish 分别见 `:2497-2555`） | `ipc_core.rs:9365` receive sink failure 与 revision publish；`:9158` invoke prepare/abort；`:11427` result move/exact delegate delivery |
| close 与 invocation terminal gate | `capability.rs:880` HandleTable close；`ipc_core.rs:5412` close_invocation_handle；final close table plan `capability.rs:498-581` | `capability.rs:4389` close 不依赖 object liveness；`ipc_core.rs:11708` last observer 关闭 result |
| `ObjectAccess` 的对象权限路由 | `capability.rs:68` trait；`:90` `preflight_generic_ipc_transfer` 默认 gate；IPC 内对象适配实现 `ipc_core.rs:6020`、`:6124`、`:6192` `current_revocation` | `capability.rs:4418` formal meta dispatch hooks；`ipc_core.rs:10418` descriptor attachment IPC 场景 |
| AUTH-1 文件条款到实现边界 | `docs/architecture/kernel/ipc.md:75-89` AUTH-1 切片及表职责；`:135-170` slot/close lifecycle；`:196` transfer 输入约束。对应 handle 与 transfer 实现见上列 `capability.rs`；IPC 操作入口见 `ipc_core.rs:1067,1756,3040,4091,5412` | 上述测试声明作为源码中的定位线索，不替代 AUTH-1 文档、运行证据或完整性证明 |

## 范围说明

架构来源为 `docs/architecture/system-model/capability-model.md` 的 capability / InitialHandle lifecycle 条款，以及 `docs/architecture/kernel/ipc.md` 的 AUTH-1（§当前实现切片）、handle close、transfer 与 Borrow/Delegate 条款。这里只建立可复核的主题到物理声明行映射；没有执行 Cargo、测试、构建或改动源码、文档、OpenSpec、Git 状态。
