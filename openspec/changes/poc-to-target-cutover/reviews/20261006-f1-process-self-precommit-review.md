# F1 普通 ProcessSelf：原 task/spec 与启动接点审阅

2026-10-06。固定审计输入为 `0dff401fa68cc0e6ddda9673c0fa545320ebfbbf`。当前实现方的 ABI 12/ProcessSelf 工作区修改仅供提交前反馈，未冻结、未由本轮执行测试、未作修复通过结论。Root 未修改产品源码、债务基线或签名私钥。

## 结论

普通 ProcessSelf 的缺失归原 F1：[initial-capability-source-design](../initial-capability-source-design.md)、[c5 2.1/4.1](../../c5-native-application-launch/tasks.md)。StartPrepare 返回的 ProcessHandle 为零 rights/零 budget 观察引用；现有 BootRoot producer 不能给普通进程借权。新 producer 必须沿同一 Prepared target、StartPermit、不可见 staging、Commit/Abort/D90，不新增持久 self owner。

固定输入确认一项独立 P2：原 StartPrepare/StartStageHandles 静默忽略 descriptor 的委托上下文，违反只有 InvokeStart 可使用 DELEGATED 的规范。审计时已立 [start-descriptor-own-call-integrity](../../start-descriptor-own-call-integrity/proposal.md)，四项实施任务均未勾选。1 项 host 观察确认错误输入仍可完成原 Prepare/Stage/Commit；这不证明真实 VU 可达或越权。

## 逐项核对

| 原 task/spec 接点 | 固定实现事实与审阅判断 |
|---|---|
| F1 2.1 / 普通 self 来源 | `install_kernel_handle` 对 Process/Permit 安装零权观察；不能 Restrict/Delegate 增权。普通 producer 在固定基线缺失，原 F1 开放。 |
| BootRoot producer / 原 source design | materializer 调 `prepare_boot_process_self_handle`，exact BootRoot draft、非零已知 rights 与 lifecycle revocation；不能直接复用作普通来源。 |
| Native v11.1 继承 v9.1 §1 保留值规则 / §4.3 StartPermit 操作表 | 固定 ABI 11 的 StartPermit 仅 op1 StageHandles/op2 Commit。新增 op3 要提升受影响 revision；已向实现方反馈，当前原 task 4.1/WIP 转 ABI 12，尚待实际 fixtures/profile/ELF 同源验收。 |
| Prepared target / 原 authority scope | 新 self 必须指向 permit 的目标 Process，并保持 lifecycle epoch、subject/workspace、assembly/package、authority generation/revocation；calling process 与 target process 不能混写。WIP 已反馈，未验收。 |
| 初始 grant / source design | 窄 SnapshotControlBuffer 域、非零预算、depth=0、有限同 epoch deadline；观察 rights=0 的合法性按原静态合同，不能借 BootContext 权。真实 EntryContract/approved Assembly policy 仍由原 assembler 门检查。 |
| staging / coordinator / quota | 首个成功 staging 才 pin exact coordinator/permit；self 无 caller source，需与 Move/Delegate 累积到同一目标表及 authority staged 账。重复 slot、越界、授权/时钟/预算失败必须保持原状态。WIP 尚未固定。 |
| Commit / InitialGrantDigest | 自引用的 current revocation 由原 lifecycle 提供，外部对象仍走各自 owner；所有失败在 publication 前处理，同一 infallible publish 完成。新增 source discriminant、digest 次序和实现方测试断言已反馈，未执行 WIP。 |
| Close / Abort / coordinator D90 | 原 preflight/abort 恢复 Move exact raw/generation、归还 Delegate、清 pin 和 staged budget，draft/final lifetime 归 D90。新 self 不应 retain/release 外部 Process；发布后原 D90 的 self observation 分支已有此区分，新路径仍待验收。 |
| ProcessSelf Snapshot / 真实 runtime | `buffer::snapshot_control_buffer` 校验 exact caller/Live fact、rights、deadline、lifecycle revocation 与当前映射。旧 `proc` composite 明确接 User/System；当前 formal ordinary-root helper 则须 Active BootRoot receipt，formal selector 无普通 StartPermit 转发，不能由 host router 命名为 formal 就视作普通 guest 已接线。 |
| InvocationDescriptor OwnCall / v9.1:508–516 | 共享 parser 保留 DELEGATED parent；InvokeStart 消费，Reply/MM result 拒绝。两个原启动 consumer 不检查 parent，已由固定输入 host 观察确认，独立立项。 |
| F1/BP1/F2/B1 / M1 出口 | immutable Assembly/exact target、认证 machine grants/User admission、Namespace/VFS、MM Prepared、正式 assembler/runtime、签名整代及 guest 仍按原任务验收。本轮不关闭登录、shell 或 `/app`、`/deps`。 |

## 固定证据与执行层级

源库存按固定 Git blob 核对：ordinary/BootRoot 生命周期库存 12 个源；descriptor/context 库存 6 个源，共五处生产 reader consumer。Atlas 的旧结构索引未返回新增符号，因此对关键事实采用固定 Git 源逐行回查，空结果未作为缺失证明。

独立观察在 `/tmp/scriptos-root-start-descriptor-context-audit-20261006-0dff401fa68c` 冻结 Cargo/锁文件、crates、machines、targets 共 644 个 Git 输入；构建前后逐一验 SHA/长度及文件 mode。唯一 overlay 是复制原 `formal_route_launch_transaction_end_to_end` 的 cfg(test) 函数：两个 descriptor 的 flags 改成 DELEGATED、context 指向从未安装的 `Reply(slot=63,generation=1)`；产品函数及原测试保持不变。输入、diff、完整 stdout/stderr、版本和命令均保全。

执行 `cargo test -p sos-kernel --lib --locked --offline lifecycle::tests::audit_start_routes_accept_unresolved_delegated_context -- --exact --nocapture`，RC=0，1 passed、0 failed、0 ignored、1037 filtered out。此通过表示预期的错误现状观察成功，不能当修复通过或全套测试。host 使用 NoopPublication/FormalObjects 和 64 MiB 测试线程 stack，未运行 RV64/QEMU/真实 VU。测试仍验证原 Prepare、Stage、Commit 和 Live 状态断言；Reply raw 只有 canonical 编码，没有实际本地 grant。

打包证据、校验与专属临时树清理信息见 [manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f1-process-self-precommit-20261006-manifest.json)及[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f1-process-self-precommit-20261006.tar.gz)。当前 ABI 12 WIP 不是归档执行输入。原实现方仍在执行，Root 的提交只包含本报告、独立 OpenSpec 与证据，不改其暂存或工作区。

## 实施回填（2026-10-06，主实现方）

[OwnCall 修复证据](../../start-descriptor-own-call-integrity/evidence/20261006-start-own-call.md)将上述现状观察反转为提前拒绝，并补真实本地 Reply installed/stale 与已有 mixed staging 的不变性。默认/C4 全量 kernel lib 分别 1046/1144 passed，实际 RISC-V kernel binary 和 ELF 读回 RC0。原固定输入的错误成功观察仍作为审计证据保留，不计作修复验收；本段不代替独立复核。原 F1 4.1 的 ABI12/ProcessSelf 及其批准来源、普通 consumer/guest 边界保持独立。

## 独立修复复核（2026-10-06，Root）

固定 `8d59bedf` 的[逐项复核](20261006-start-own-call-fixed-review.md)确认原两个 OwnCall consumer 的 P2 已修复；独立5项启动路由和1项IPC委托控制通过，同源输入与实际kernel ELF已读回。仅关闭该输入缺陷，原0dff观察及本报告其余历史结论不改写；完整正式门、ordinary guest与foreign Process D90仍按各自项目验收。
