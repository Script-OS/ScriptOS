# BP1 持久 Action 目标缺口

固定实现 `f2a1a40ba8a7628975aa8a4eb96ffaa33c6ed27c`。确认一项 **P2 规格缺口**：默认 DAG 的 `PackageRevision + Entry ordinal` 不能唯一固定实际 checked deployment；普通 SYSTEM 与用户 Action 的共同持久表示也尚未交付。它应在原 BP1/F1 内拆开闭合，不能直接将字段换成现有 User-only digest。本报告独立于[编码与 ceiling 审计](20261005-bp1-loader-codec-review.md)，不修改其冻结输入，也不否定结构解析的通过结果。

## 逐项核对

| 原 task/spec | 固定实现与周边消费者 | 结论 |
|---|---|---|
| BP1/BP2 要求 exact PackageRevision/Action；BP3 按选定图发起普通 launch。 | [DAG v1](../../../../docs/interfaces/storage-formats/service-blueprint-dag-v1.0.md)把 `action_entry` 定义为 PackageManifest Entry ordinal；[Node](../../../../crates/shared/src/service_blueprint.rs) 54–63 行只有图内 ID、Entry、PackageRevision、必需目标与 ceiling。 | 这些字段没有固定 Action 的实际部署来源。Entry 是包内入口；graph ID 是图内引用，都不能充当持久部署 ID。 |
| [Native Action 设计](../native-action-design.md) 8–15、52–63 行要求 Action 引用已检查的部署，不重复 entry/profile/subject；新 lookup 读当前 Head，旧 Action 固定原版本和完整目标。 | [NativeDeploymentBindings](../../../../crates/packaging/src/native_deployment_bindings.rs) 355–405 行用 Assembly content、workspace/User/name、部署 key、相关 selection 和 namespace 生成 Action binding；`instance:u16` 仅为本组合引用。 | PackageRevision 不含实际 provider、namespace、初始 CAP/ENV 等选型；裸 Entry 无法替代 source-bound Action。现有 binding digest 是静态内容检查结果，也不是 ActionHandle 或启动许可。 |
| [Assembly 身份设计](../assembly-identity-design.md)把 exact Content/Service、entry/variant 归入持久选型；启动不得重新解析同名最新 provider。 | 既有[provider 对照测试](../../../../crates/packaging/tests/dependency_bindings.rs) 145–613 行保留同一签名 consumer manifest、原 ELF、Entry=0、workspace=7、User=11、Action name=`run`，只改变 provider。 | 对照要求相关 selection、Assembly、Action binding、LoadPlan 及持久投影全部改变；回换 provider 可重建原值。Entry 相同仍可得到不同实际目标，持久引用必须保留这个差异。 |
| [F1/F2](../../c5-native-application-launch/design.md)及[D139 运行组成](../../../../docs/architecture/lifecycle/m1-runtime-composition.md)要求普通 SYSTEM 服务不依赖 User，SYSTEM/normal 的 loader 和 normal VFS/Environment 都走共同普通启动。 | 旧 Action 名称域为 `(workspace, User, name)`；[InitialCapabilityBindings](../../../../crates/packaging/src/initial_capability_bindings.rs) 114 行拒绝 `user==0`。图 header 的 SYSTEM/normal 是 workspace kind，并未表达执行 subject。 | 不能直接复用这个 User-only digest、伪造 UserId 或把 normal VM 内的 SYSTEM 服务当 User 启动。旧 checker 的范围不是 D139 的架构禁令；共同持久表示须与 F1 的 subject/grant/issuer 消费者一起完成。 |
| BP1 `check_admission` 提供独立受信来源的只读 callback。 | callback 可拒绝未知 revision/provider/grant，但当前规格未固定它如何从选定配置和不可变 Assembly 找到唯一完整部署。 | callback 成功不补出缺失的持久来源合同。后续 consumer 必须核 exact 来源和目标，不能从可变 Head 或同名最新 provider 临时猜选型。 |

## 原 BP1/F1 的最小修复边界

实施方已在独立提交 `5d718f6effae4a826c4c1230db858353dbe1fe73` 将问题登记为原 [BP1 task 2.1a](../../c5-service-startup-blueprint/tasks.md)和 [F1 task 2.1](../../c5-native-application-launch/tasks.md)，同步两份实施计划、DAG 警示与 umbrella 状态，未改产品源码。原 BP1 的开放项先闭合目标合同，F1交付普通 SYSTEM/User 的共同持久 Assembly/Action 表示，BP2/BP3再消费它。复用既有本地 assembler、不可变 Assembly、已检查 deployment 和当前 launch owner，不增稳定 Action ID、另一张部署表或另一条启动机制。

持久配置必须能认证它依赖的 immutable Assembly 来源，并在该来源内引用完整 checked deployment；可以由受信上下文承载来源，不要求 node 复制选型。具体 canonical reference 和 wire 字节由共同规格切片确定，不能把输入序号或当前 `action_entry` 重命名就宣称闭合。所选 loader 与各服务节点都要固定 exact 目标，所需对象引用按原 owner durable 合同进入 next-start/last-usable。

完整目标固定 workspace/subject、entry/executable、代码闭包、Content/Service 选型、namespace、初始 CAP/ENV 和资源规则。声明内容不铸造权限：普通 SYSTEM 仍消费本地 assembler 的初始 scoped grant/机器批准 service policy；User 仍消费真实 admission。运行 generation、instance epoch、handle、lease 和当前占用留给 activation/launch，不从磁盘恢复。

验收须覆盖以下共同消费者：

- 同一 PackageRevision/Entry、不同 provider 或 variant 产生不同完整目标；同名新 Head 不改变已经固定的目标。
- 不完整或错误 Assembly 来源、错 canonical deployment reference，在首个 launch 副作用前拒绝；不得通过当前 Head 重解补齐。
- SYSTEM VM 与 normal VM 内的普通 SYSTEM 服务，以及真实 User 部署，共用该表示和原启动路径；错 subject/grant/scope 拒绝，不能用零 User 或显示字段制造身份。
- 新格式的 canonical 正反语料、容量和版本明确；不为兼容当前未被 guest 消费的中间 codec 引入双格式、重复 owner 或隐式回退。

## 证据与实施状态

16 份权威文档和相关实现按固定 f2a1a40b 的 Git blob/mode/bytes/SHA 冻结，6 份开放项文档另固定于 5d718f6e。定向 provider 测试使用 f2a 的完整 638 项 Cargo/源码/机器输入，执行 `cargo test -p packaging --locked --offline --test dependency_bindings actual_provider_choices_bind_imported_assembly_action_and_load_cache -- --exact --nocapture`，退出0：1 passed、0 failed、14 filtered。FULL/STRIPPED 是同一 test 的 fixture，不能计为两个测试。源码、mode 和 Cargo.lock 前后相同。

首次冻结遗漏机器输入，635 项与补入 c3 后的 636 项两次编译均退出101，实际执行0 test；补齐该提交整个三文件机器目录后，同一 exact 命令通过。前两次原日志完整保留，属于审计输入编排错误，不记为 OS 缺陷。该定向结果不计入编码审计的 4+3 测试，也不代替真正 loader/Package/Assembly consumer。执行结果与输入范围见[校验清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/bp1-persistent-action-target-20261005-manifest.json)及[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/bp1-persistent-action-target-20261005.tar.gz)。

本报告不更改产品实现，不提前分配 wire/tag；Action 修复、F1、BP2/BP3 和 guest 验收保持开放。当前 host 结果不能证明启动后登录、shell 或 `/app`、`/deps` 已在 guest 成功运行。
