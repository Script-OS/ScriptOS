# F1 SYSTEM/User 静态部署域独立复审

固定产品提交：`ce03025d2d79e74e4ecaf54bdf352190d771991a`。对照基线：`1240c466ae5a105e06ae247a8498deedd8dfc57e`。接受原 F1 2.1 的静态前置切片；本轮没有确认新的实现缺陷。F1 2.1、BP1 2.1a、F2 保持开放，不能用此收据证明实际启动、登录、shell 或运行中的 `/app`、`/deps`。

## 按原 task/spec 核对

依据原 [F1 tasks](../../c5-native-application-launch/tasks.md)、[实施计划](../../c5-native-application-launch/implementation-plan.md)、[BP1 tasks](../../c5-service-startup-blueprint/tasks.md)，以及 umbrella 的 Assembly identity、initial capability source、Native realm、Action 和 resource policy 设计，逐项核对如下。产品差异限于七份 packaging 源码、五份既有测试及一份新增测试；没有改 shared grant、kernel、MM、Native ABI、已签启动工件或债务阈值。

| 接点 | 固定提交的实现与结论 |
| --- | --- |
| 部署身份 | `Deployment(workspace, realm, key)` 显式区分 SYSTEM 与非零 User。`User(0)` 在原 initial checker 拒绝，decoder 同样拒绝；没有以 namespace 缺失或 User0 认证 SYSTEM。 |
| namespace 匹配 | SYSTEM 对应原 v1 `user=None`，User 必须对应同一非零 UserId。`check_initial_source` 和 projection reconstruction 仍核对 workspace、部署 key、实际依赖内容及完整字节。 |
| 原 namespace 合同 | Git 字节对照证明 namespace serializer、DataGrant recipient 及其余原 checker 完全不变；只扩展外层 deployment 的精确 User 匹配。None 不创建 NamespaceHandle、VFS 对象、lease 或授权。 |
| SYSTEM 数据选择 | 现有 DataGrant 接收者为 User，SYSTEM 因而拒绝这类 data/mount。新增用例分别验证 User 接受、SYSTEM `Error::Grant`；workspace storage owner 不替代执行 subject。原计划已记录当前限制，没有扩展 principal/wire。 |
| 资源父预算 | SYSTEM 直接受原 WorkspacePolicy 约束；User 仍受实际 UserLimits，再受 workspace 约束。User 行恰覆盖实际 User；原周期、最低需求、初始 handle、provider、assembler 和跨 workspace 检查保留。 |
| 声明与 Action | 部署 key 在 workspace 内唯一，不因 realm 不同重复。Action 按 `(workspace, realm, name)` 排序，同名两域可分别选择；其 input ordinal 仍不是持久 PackageInstanceId。 |
| 代际切换 | Window/Related/Workspace/Action/LoadPlan 同步采用 `SOSNSEL2`、`SOSNREL2`、`SOSWSEL2`、`SOSNACT2`、`SOSNLDP2`，四个摘要域同步 v2。SYSTEM 编码一字节 1；User 为 2 加八字节非零 UserId。 |
| 导入与重建 | Window 完整导入重跑实际包图、代码、namespace、initial capability、Native capability 和 deployment 检查，再逐字节重编码。结构 parse 不认证来源；合法 realm 改写可 parse，随后因错配而拒绝，不进入回调。Workspace remote witness 仍只能对照完整 checked composition。 |
| canonical 引用 | mixed fixture 同时反转 package 和 Native 宿主输入，先用 parsed forest 的 canonical ordinal 重建实际包图，再导入 state、namespace 与 selection。最终结果一致，没有用相同包 bytes 推断输入序号对应关系。 |
| 关联闭包 | 原 provider、state、external view 和依赖 owner 不变。SYSTEM related 不吸收无关 User 父行。窗口内组合序号、display alias 与相关 selection 的区别保持原规则。 |
| LoadPlan | 从同一 checked composition 和真实 signed ELF fixtures 派生，重新 parse/check 并做 host placement。测试实际物化 consumer member 0，不能扩称整个闭包全部物化或 guest 执行。最大 realm 字段为九字节，原 decoder 总容量公式只增加一字节。 |
| 早期服务边界 | fixture 原 EntryContract 要求 ProcessSelf 和 Namespace，选择 `NoEnvironment`。它不证明最早 NoNamespace loader、运行中的 namespace service、Start 或 MM Prepared 已交付；原 contract 没有新增必需槽。 |

Related 与 Action 本片是 checked encoder/digest，并没有独立 parser；旧格式拒绝的运行证据来自 Window、Workspace 与 LoadPlan 的实际 parse/check consumer。Namespace v1 本身有版本，原 OptionUser 含义保持，不能把它说成未版本化格式或新 SYSTEM authority。

## 独立执行与证据

Root 从固定 Git commit 提取 Cargo、crates、machines、targets 共 644 份文件，逐项核对 Git blob、长度、SHA-256 和 mode；没有源码覆盖层。运行前后全部相等。构建使用独占 `/tmp/scriptos-root-f1-static-realm-review-20261006-ce03025d2d79`、固定 stable Cargo/rustc、`CARGO_INCREMENTAL=0` 和 offline 设置。

一条 `cargo test -p packaging --locked --offline` 命令显式选择以下六个 integration target，带 `-- --nocapture`。实际 argv、工具版本、stdout/stderr 和每组摘要均归档。

| target | passed | ignored |
| --- | ---: | ---: |
| dependency_bindings | 15 | 0 |
| dependency_resources_services | 75 | 0 |
| namespace_bindings | 11 | 0 |
| namespace_state_bindings | 1 | 0 |
| native_code_closure_corpus | 7 | 1 |
| native_deployment_realms | 2 | 0 |
| 本轮合计 | 111 | 1 |

六组均 RC=0、failed=0、filtered=0。新增两项是组合测试，不将内部断言拆报为额外独立通过。它们覆盖共同 workspace/key/package/provider/limits 的两域选择、同 workspace mixed、预算父行和 floor、User0、跨 realm 同 key、DataGrant、provider 改换、namespace/realm 错配、旧 tag、截断与尾随。F1/BP1/umbrella 三项 OpenSpec strict 与 diff check 均 RC=0。

实施方的[收据](../../c5-native-application-launch/evidence/20261006-f1-static-deployment-realms.md)另记录完整 packaging 34 组、374 次 passed、12 ignored；这些是转引结果，不与 Root 111 项相加。原失败编译、canonical ordinal、golden prefix 和 rustdoc E0514 日志保留。640 项测试快照与 Root 644 项 Git 冻结范围不同；完整测试后只同步三行旧 User-only doc comment，实际差异及测试/最终 SHA 单独保全，不能声称所有最终 bytes 均参加了实施方那次完整测试。

Root 的[证据清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f1-static-realm-20261006-manifest.json)和[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f1-static-realm-20261006.tar.gz)保存执行、644 项源指纹、23 个审阅接点、原 owner 字节对照、fixture 实际 EntryContract 字节检查、实施证据逐成员复核及 cleanup。归档逐成员回读通过后，仅删除本轮独占 frozen checkout/Cargo target，未动共享或其他 agent 目录。报告本身在 Git 中，不在 archive 内；其文字修订不会改变 archive。

## 未关闭的原任务

F1 2.1/BP1 2.1a 仍缺获批准不可变 Assembly 的持久 exact target、machine scoped grant/User admission 来源、SourceFactory/Head、BP1 node/BP2 选择记录及真实 launch 的同目标消费。F2 的普通 MM Prepared、loader 和 guest 路径也未交付。B1 2.2/2.3/2.5 的真实九/四根双 kernel 工件、完整 manifest/private handoff 和失败消费沿原 change 继续。当前结果只接受共同静态表达与检查，整体 OS 审计和启动后使用闭环继续。
