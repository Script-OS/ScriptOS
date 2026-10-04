# 当前 phase、roster 与构建入口证据同步

## Why

审计 M1 Native heap 前置门时发现，[`m1.md`](../../../docs/roadmap/milestones/m1.md) 的无日期当前段（当前输入行65）仍称系统只有六根、完整 C3 尚未通过；[`umbrella proposal`](../poc-to-target-cutover/proposal.md) 行18仍将 C3/C4 写为六根/十根。这与当前唯一 phase 游标中 C3 七根、C4 十一根已达出口的事实矛盾。

宿主产物补充审计 AP23/24 又确认，[构建指南](../../dev/build-and-toolchain.md) 行70的当前 selector 只列 PM/MM/block，原 parser 实际还有 rng/raw-store；行90–103的无日期当前构建说明仍写六根、kernel object 24/25、旧 profile 与完整签名/QEMU 未执行。原当前 CLI 构造十一根，kernel indices 为44/45，C4 出口已保全同链签名与 QEMU 证据。沿本 change 扩展这一当前投影，不另建状态 authority。D125 的六根段有明确历史日期，保留历史，不全局替换。

## What Changes

assembler preparation 补充审计还确认，[BootstrapPreparationRecord](../../../docs/interfaces/storage-formats/bootstrap-preparation-record-v1.0.md)“当前实现与验收”末段仍否认同盘重启、同链故障矩阵与 C4 exit，和原出口报告的两次实际消费者、五份原 mount 对照及故障闭包直接冲突。本项目追加这一处无日期状态投影；只引用既有 C4 出口，不改格式、恢复/持久化合同或用户激活要求。补充依据见[逐项审计](../poc-to-target-cutover/reviews/20261004-assembler-prepare.md)。

仅同步上述当前 phase/roster 投影与构建指南的当前工具入口、selector 和证据摘要，引用原 phase 游标、plan §2 与 C4 出口。当前计数/API 从原 CLI、shared 常量及唯一 machine source 导出；保留带日期历史 checkpoint，不修改阶段的目标、依赖或验收要求。

本 change 只同步无日期当前状态投影，不改阶段目标或验收门。按当前 phase 游标，C5 为 DESIGN HANDOFF READY / APPLY NOT EXECUTED，尚无登录、shell 或普通 `/app`/`/deps` 运行闭包。

## Capabilities

`skip_specs: true`；既有状态同步，不新增阶段、root、协议或能力。

## Impact

拟修改仅限 M1 当前一句、umbrella proposal 的阶段摘要、`openspec/dev/build-and-toolchain.md` 行70与90–103的当前说明，以及 BootstrapPreparationRecord 当前验收末段。指南中的角色分离、发布不确定性、无跨文件事务和 runtime authority 边界必须保留；旧环境“key 未配置”只能作为有日期的历史观察，不能否定已保全的出口。preparation 不包含 User/AssemblyRevision，不授 Ready 或普通启动权；原 C4 同链出口与本轮 host 复验分别引用，不声称重跑签名/QEMU。长期 task VERIFIED、C7 删除门、普通用户和 C5 durable Audit 决策不受本项改变；Native heap README 由[独立同步项](../native-heap-consumer-evidence-reconciliation/proposal.md)持有。

证据见[Native heap 审计的前置状态核对](../poc-to-target-cutover/reviews/20261003-native-heap.md)、[当前 phase 游标](../poc-to-target-cutover/milestones/closed-world-cutover.md) §15.2.1 与[原 C4 出口](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。构建工具和 preparation 的逐项输入见[本 change 证据记录](evidence/20261005-current-evidence.md)；本轮没有重新执行启动验收。

工具与无日期指南投影的补充依据见[宿主产物逐项审计](../poc-to-target-cutover/reviews/20261004-artifact-publication.md)。该审计的 host 测试和 CLI 观察不新增 C3/C4 出口，也不代签任何 guest 或 C5 成功。
