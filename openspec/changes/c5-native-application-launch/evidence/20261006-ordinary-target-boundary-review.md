# F1 普通目标实现边界审阅

本文件是对产品提交 `bc06a948175f99f9753379d18254d226219f4dfc` 的只读审阅，用于界定 F1 任务 2.1 与 BP1 任务 2.1a 下一步静态实现范围。两项任务均未完成。本审阅不增加 wire、权限、运行时机制或验收结论。

## 当前依赖链

| 边界 | 现有约束 | 对 SYSTEM 支持的影响 |
|---|---|---|
| `initial_capability_bindings::Deployment` 与 `InitialCapabilityBindings::check` | workspace 稳定、User 非零、声明 key 存在；始终要求完整 namespace | 共同 checked composition 中的主体类型必须一致扩展。User=0 或未检查的 namespace 均不能代表 SYSTEM。 |
| `NamespaceBindings::check_initial_source` 与 `NamespaceProjection::check` | namespace 的 User 必须等于 `Some(deployment.user)` | User binding 缺失必须仍是 namespace 自身属性，不能据此认证 SYSTEM 身份。 |
| `NativeDeploymentBindings::check` | 每个实例都须在所属 workspace 内匹配一项 per-User 预算 | SYSTEM 资源父预算须来自获批 workspace/service policy，同时保留 User 预算规则。虚构 User 预算会掩盖缺失的 policy producer。 |
| `NativeAction` 及其 binding projection | Action 按 workspace/User/name 查找；`instance` 是临时 composition ordinal | 从同一 checked selection 和不可变 Assembly 导出精确目标；不得把局部 ordinal 写入持久引用。 |
| `NativeLoadPlan::check` 与 projection importer | plan 从 checked composition 派生 source、deployment、关联 selection、namespace 和实际代码 | Action 与 load-plan consumer 必须指向同一精确目标；仅有 package revision 和 Entry 不能固定 provider 选择。 |
| BP1 `service_blueprint::Node` | 保存 package revision 和 Entry ordinal | 只有共同 target producer 与 checker 存在后才修改 node；配置自报 digest 不能补足缺失的 provenance。 |

相关实现位于 `crates/packaging/src`、`crates/shared/src/service_blueprint.rs`，设计依据见[Assembly 身份设计](../../poc-to-target-cutover/assembly-identity-design.md)。[M1 运行组成](../../../../docs/architecture/lifecycle/m1-runtime-composition.md)要求普通 SYSTEM 服务先于 User namespace/environment 服务启动。单独设置 `NoEnvironment` 不会移除当前必须完成的 namespace join。F1/F2 必须明确表达这项 bootstrap 输入，同时保留 User 启动检查，也不能把占位 namespace 当作运行中的服务。

## 下一步静态范围与反例

下一步静态实现应留在现有 composition pipeline 内：明确 deployment subject，并将它用于 initial inputs、namespace matching、Action lookup、resource parent 和 plan reconstruction，随后从共同检查结果导出精确 target。不建立第二条 SYSTEM Assembly 或启动路径。持久 SYSTEM selection 不得嵌入自身派生出的 Assembly digest，也不得嵌入 kernel-local Assembly/PackageInstance 标识；assembler 在 activation 时沿用现有 authority chain 绑定这些运行期名称。

受 User-only 语义影响的 preimage 包括 `SOSNSEL1`、`SOSNREL1`、`SOSWSEL1`、`SOSNACT1`、`SOSNLDP1` 及其关联 digest domain。格式代际切换必须同时覆盖 producer 与 import/check consumer。namespace projection 已有 `u16` 版本 1 和 display flag，并非无版本格式；只有在含义不变时，原有 `Option<User>` 字节才可保留。BP1 DAG revision 应跟随共同 target contract 更新。BP2 目前没有已实现的 selection codec 需要保留。

静态验收至少要拒绝以下替换：

- 相同 package bytes 下，用 SYSTEM 替代 User；
- 改用另一个 workspace 或 deployment key；
- Entry 相同但 provider closure 不同；
- 重排 composition inputs；
- Action name 相同但 Assembly 已变化；
- machine grant/admission provenance 已过期。

静态测试覆盖 selection 和 reconstruction。Authenticated immutable publication、当前 machine-scoped SYSTEM grants、User admission，以及实际 same-target launch consumer，仍是独立的 F1 必需门。静态选择结果不构成启动授权。

现有 kernel SYSTEM identity slice 与普通 binary 修复都不能代签这些门。formal-profile reconciliation 和既有 architecture-debt 退役仍由各自 change 负责，不扩入本切片。
