# F1 2.1：Assembly 持久来源前置

> 实施窗口：原 task 2.1p。每个 workspace 的既有 assembler 是唯一 owner；不改变 BootstrapPreparationHead。当前窗口先交付无权威记录、恢复核心和 exact source/publication 对应检查。AssemblyHead 发布、闭包取得、operation 恢复和 ordinary launch 尚未交付。

## 不变量

Assembly 固定同一份 Actions、PackageInstances、Content/Service/State/Capability 和 namespace 选择。Native-only/headless 记录引用原完整 `SOSWSEL2`，其 `InteractiveProfile=None` 语义保持；原 112-byte ActionReference 仍引用该 source，而不是外层 record。外层不另存 Entry、variant、实例序号或 LoadPlan。完整来源、所选 Action 和 load-plan 都由原 checked deployment 重建，不能用名称查询新 Head 修补旧引用。

RawObjectId 是原存储内容身份；`assembly_content_digest` 是原完整 source 的内容摘要；kernel `AssemblyRevision` / `PackageInstanceId` 是 assembler 在本代关联的本地 u64 名字。三者不可互换，不截断摘要生成运行名字。记录不能从磁盘恢复 capability、current trust、admission 或 LaunchAuthority。

## 有限记录与恢复

唯一 Shared codec 保存原 store/workspace、完整 source ObjectId/长度及按 PackageRevision 严格排序的 exact published winner ObjectId/Ref sequence。至多原 forest 的 64 个不同 revision；同包重复节点保留在 source forest，winner 表不重复存储同一 publication。source 独立保存，以保持原 256 KiB source 和 RawStore Object 上限。外层只是 bounded Native/headless 包装，不将静态投影视为批准事实。

恢复入口接收原认证 session 的 StoreId/anchor 和独立本地 workspace、实际 AssemblyHead ObjectId/sequence；先核 scope 和 Ref sequence，再读取 exact record/source 的完整 bytes，分别复算原 RawObjectId、长度及 scope。空 Head 必须是实际已验证缺席；读失败、损坏、错域或短读不能降为缺席。generic reader 不提供 raw 权限，其 Native adapter 仍须遵守原终态、Close、owner-window 和外层 deadline 合同。

publication 表由 source forest 的完整 revision 集和原 Package 实际观察独立检查：不能少 provider、增无关 revision、偷换同 revision 的 winner 或 Ref sequence；catalog 与 source canonical node order 无需相同。ActionReference 必须指向该 source；这一步只核来源对应，实际声明存在、realm、deployment、Entry/resources 仍由原 checker/LoadPlan 同一 consumer 完成。

## 后续原 owner 接点

1. **完整闭包先取得再公开。** 本地 source、record、operation journal 由本地 assembler domain 的原 ObjectPut claim 与 business Ref 保留。原 Package M1 合同持续保留已发布 winner、完整 content/index/fragment/provenance 和全部历史 claims；实际 Package 服务仍须逐项重验原索引与全部映射，不能从一个 winner Ref 推断递归 pin。当前窗口不产生“已保留”位、Retain opcode 或新 registry。未来 Package 回收窗口必须先补 owner 的持有/释放协议；不能沿用本窗口的永久 published-closure 前提执行 GC。
2. **一个 AssemblyHead 线性点。** candidate 全部闭包与当前检查完成后，原 assembler 操作 journal 固定 operation、exact base ID/sequence 与 candidate；原 RawStore ObjectPut/RefCAS 发布 Head。PreparationHead 保留原职责。未知 raw 效果本代 fail-stop，下代依据原 journal、实际 Head 和完整闭包恢复同 operation；不能换号猜重试或用最新 raw receipt代替多步 journal。旧 Action、运行实例和历史选择的引用退出前不释放旧闭包。
3. **真实同目标消费。** 实际 assembler 从批准的已提交 Assembly 恢复 source，核原 112-byte 引用后走原 checked deployment/LoadPlan；BP1 node/BP2 selection 必须绑定同一批准 Assembly。SYSTEM 的 machine-scoped grant 与 User admission 分别认证，静态 realm 不授予启动权。publish/recovery 与真正 launch consumer 接线分别验收，2.1p 不能代签它们。
4. **首 ordinary Namespace。** 原 EntryContract 要求 ProcessSelf 与 Namespace；NoEnvironment 不豁免。assembler 的最小有效只读 NamespaceHandle、来源、生命周期以及 Prepared staged 一致性须在首 SYSTEM consumer 前闭合，再交接完整 E2 VFS/data/safe。不得用空 handle、单独类型标签或删除必需槽放行；不增加第二个 SYSTEM VFS owner。

## 本窗口验收

canonical 编解码与无修改输出的失败门；错误 scope/Ref、错 record/source ObjectId、短读、尾随及超限；完整 publication coverage、同 revision 换 winner/sequence、合法输入重排与重复 revision 节点；SYSTEM/User 原引用的 source 对应。恢复只返回 bytes/身份事实，不签 Head durable publication、参与者完整批准、grant、NamespaceHandle、MM Prepared、guest 或 M1。
