# C5 服务启动蓝图 — 当前文档窗口任务

> 设计交接已完成；实施状态逐项记录于第 2 节，切片边界见[implementation-plan.md](implementation-plan.md)。BP1 的 host codec 证据不代表 BP2–BP5 或生产 guest 验收。

## 1. D139 document handoff

- [x] 1.1 读取D139与M1运行组成正文，将Foundation/WorkspaceSeed/普通服务图、assembler配置owner、loader职责、Terminal登录控制、显式恢复和故障策略转写入design.md；保留C4为历史迁移事实。
- [x] 1.2 编写BP1–BP5实施交接计划，逐切片记录依赖、现有/计划文件、交付、失败/验收和消费者；明确BP1/BP2 codec可先行、BP3需F2、BP4先SYSTEM后normal。
- [x] 1.3 同步proposal的范围、影响、D139权威引用与未完成状态；将后续runtime步骤留在implementation-plan，不伪称wire、预算或实现完成。

- [x] 1.4 读取zinit固定commit的限定源码并记录平台耦合/合同差异；按用户后续澄清改为设计参考，移除BP1/BP3强制移植前置，同步D139与正文；仅低成本独立代码可选复用，未声称移植或节省实现量已验证。

## 2. Implementation window

- [x] 2.1 BP1：固定[格式无关loader入口合同](../../../docs/interfaces/service-protocols/workspace-loader-v1.0.md)与[默认DAG v1线级格式](../../../docs/interfaces/storage-formats/service-blueprint-dag-v1.0.md)，交付无权威共享codec、canonical正反语料和逐节点父ceiling/授权检查入口；子ceiling可重叠，真实需求/预留由原owner核对。host证据见[BP1收据](evidence/20261005-bp1-loader-dag-codec.md)。本勾选只覆盖结构与资源检查，不代表启动目标身份、真实loader、普通launch或guest Ready。
- [ ] 2.1a BP1/F1：定义普通 SYSTEM 与 User 服务共用的持久 exact Action 目标引用，绑定选定 Assembly 来源、已检查 deployment/variant/依赖选择、PackageRevision 与目标身份；据此修订 DAG node codec 并在首个 launch 前由原 owner 独立核对。当前 PackageManifest Entry ordinal 不是 Action，host NativeAction 的输入 instance ordinal 也不是持久 PackageInstanceId；F1 静态前置已将普通部署、Action 与 load-plan 硬切为 SYSTEM/User v2；这些 host 摘要仍不是获批准的持久 exact target，不可把自报字段当作 SYSTEM launch 权。
- [x] 2.1b 原 2.1a 的无权威 host 引用/codec 切片：共用 F1 的 [112-byte Native Action Reference](../../../docs/interfaces/storage-formats/native-action-reference-v1.0.md)，默认图硬切 [DAG v2](../../../docs/interfaces/storage-formats/service-blueprint-dag-v2.0.md)，原完整 checked owner source/ObjectId/realm/name 经原 LoadPlan 重建。SYSTEM/User、输入重排、同包不同 provider、非 canonical 和实际超限来源的 host 验证见[证据](../c5-native-application-launch/evidence/20261006-f1-pinned-action-reference.md)。不完成独立来源授权、闭包保留、BP2 记录、整图真实准入或 runtime；2.1a 保持开放。
- [ ] 2.2 BP2：本地assembler持久配置/next-start/last-usable与同盘选择、受限RO view及管理授权。

原 2.2 的无权威 [配置/选择 v1 字节合同](../../../docs/interfaces/storage-formats/blueprint-selection-v1.0.md)先行：immutable opaque config 绑定本地 workspace、revision、原 exact ordinary SYSTEM loader reference 与声明 raw 依赖；parser/encoder 拒绝合法 User loader reference，普通 User DAG target 的 admission 合同保留。同 owner 的选择记录分别保存 next-start/可选 last-usable，并绑定 StoreId/workspace。声明列表不是完整闭包批准或递归 retain；实际 Head/CAS、durable claims、管理 grant、RO view、必需目标事实和运行 consumer 未切换，2.2 保持开放。最终源码/测试/保全见[局部证据](evidence/20261006-bp2-selection-codec.md)。

- [ ] 2.3 BP3：真实普通loader进程、图推进、Ready/失败/退出观察、停止与死亡子树清理。
- [ ] 2.4 BP4：SYSTEM和normal实际默认服务图及Terminal交互门consumer。
- [ ] 2.5 BP5：显式next-boot恢复与停机host provisioning。

BP1只固定无权威入口和默认配置格式；实际数值资源预算、grants、服务工件与guest运行仍由后续切片从真实生产链取得。不得把本轮host codec当作BP2–BP5或M1完成。
