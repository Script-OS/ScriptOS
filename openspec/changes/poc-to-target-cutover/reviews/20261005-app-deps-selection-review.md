# /app、/deps 精确选择与导入核对

固定输入：`b807ba5e3aa01fbba80fb8a84826e9096629bfbc`。本轮没有确认新的 host checker 缺陷。独立复验为 1 个现有、2 个临时 integration test，共 3 个通过的 test functions；未运行完整 packaging suite。证据见[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/app-deps-selection-20261005.tar.gz)和[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/app-deps-selection-20261005-manifest.json)。

## 按 task/spec 核对

| task/spec 项 | 已有实现及本轮核对 | 完成边界 |
| --- | --- | --- |
| [Namespace 合同](../../../../docs/architecture/storage/namespace-layout.md)：每个实例有自己的 `/app`，`/deps` 仅暴露直接声明的 export | `DependencyBindings::content_mounts` 从已核验的 self manifest、ContentBinding、provider/export 派生路径、PackageRevision 和精确 object 集；不加入 service、传递依赖或缺失的 optional export。可读 export 成员不因 executable 选型缩小。 | 已有 host 内容描述；没有 VFS mount 或运行时 NamespaceHandle 发布。 |
| Namespace 的持久输入不能自报可信内容 | `NamespaceProjection::parse` 只框定字段；`check` 从外层 node/deployment 和实际 checked graph 重建 namespace，再逐字比较完整 projection。state、data/mnt 的选择还有原 checker 的核对。 | 本轮针对内容派生区做独立篡改复验；不证明当前 DataGrant、provider publication 或 admission。 |
| [F4](../../c5-native-application-launch/implementation-plan.md)：同 self 的不同依赖选择必须保持精确版本，不退回 latest | 原始 consumer、owner、state 和 `/deps` alias 不变，从已签名 provider1 换到 provider2：`/app` 完全相同，`/deps` revision/object 描述、namespace 与 code projection 都改变。旧、新 graph 交叉导入对方 namespace/code 均拒绝。 | 已有 host 选择绑定；Promote、AssemblyHead CAS、版本 pin 与恢复的运行 consumer 仍须交付。 |
| [F1/F5](../../c5-native-application-launch/tasks.md)：exact target 与实际普通 Native load | `NativeDeploymentBindings` 将 checked deployment、workspace/User/limits/Action 选择加入内容摘要；`NativeLoadPlan` 从确切 code closure 构造 provider ordinal 和 relocation。实际入口映射与源码检索所见调用方为 host checker/corpus，正式 assembler/MM/loader 尚未接入这条普通启动链。 | F1 task 2.1、F5 task 3.1 保持开放；原 loader/MM Prepared、SYSTEM/User 授权及整组 placement 门继续适用。 |
| [E2/E3](../../c5-workspace-vfs-environment/implementation-plan.md)：实际 namespace/VFS 与用户环境 | 当前 host 描述明确区分只读 package 内容、state、data/mnt 与 tmp；它不创建 sealed object mappings、File/Directory 接口或 EnvView。 | 这是原实施任务的未交付范围，本轮没有将其记为新故障。 |

## 独立复验

固定完整 638 个 Cargo/crates/machines Git 输入，只在副本 `namespace_state_bindings.rs` 追加两项测试。全部产品库字节与 Git mode 在执行前后核对；使用独占 target，执行 `cargo test -p packaging --locked --offline --test namespace_state_bindings -- --nocapture`。

- 从有真实 package/object/provenance 检查的 fixture 得到 633-byte namespace，内容派生区为 `[48,431)`，含 `/app`、一个 `/deps` mount 和 5 个 objects。依次对其中每个字节做一次低位翻转：383 份不同输入均拒绝；20 份在 parser 拒绝，363 份结构解析成功后由重建 checker 拒绝。这个计数是单点篡改语料，不是 383 个 test functions，也不声称穷举所有错误输入。
- 633 个严格截断 prefix 均被 parser 拒绝，原完整 projection 导入成功。
- 相同 self 和 alias 的两个真实 provider 选择，分别接受自己的 namespace/code；交叉 namespace 2 次、code 2 次均拒绝。该测试没有执行 provider 指令，也没有发布 namespace。
- 原有非空 User/Workspace state 的测试同时通过；本次没有重跑已审计的完整 Native relocation/closure suite。

最初准备副本时，`git archive` 输出带 group-write 的 mode，Root 的 Git mode 断言停止于测试前，0 tests 执行。仅将副本权限恢复为 Git tree mode 后继续；638 个 blob 均与固定 Git 输入一致。此工具准备错误不是 OS 回归，原 mode 记录保留。

完整不变源码沿[上一轮固定源归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-elf-bundle-reconciliation-20261005.tar.gz)保全；本归档保存本轮直接审查源码、相对旧归档唯一变更的 `m1_boot_source.rs`、全部输入清单、临时测试、命令与原始输出。归档复读完成后清理本轮专属源码与 Cargo target，保留可复验输入和记录。

本轮没有 guest/QEMU、登录、shell、真实 `/app`/`/deps` lookup、普通应用执行或权限/资源回收验收。后续按原 F1–F5 与 E2/E3 闭合真实 consumer；host projection 通过不改变这些 task 的状态。
