# F1 2.1：Assembly 持久来源前置

> 2.1p/2.1j 已交付无权威记录与完整 operation 恢复核心。当前 2.1h 沿同一 assembler 接通机器所选 Native/headless Assembly 的持久发布；验收仍见 tasks。每个 workspace 的既有 assembler 是唯一 owner，BootstrapPreparationHead 保留原职责。ordinary target/grant、Namespace、MM Prepared 与 launch 属于后续接点。

## 不变量

Assembly 固定同一份 Actions、PackageInstances、Content/Service/State/Capability 和 namespace 选择。Native-only/headless 记录引用原完整 `SOSWSEL2`，其 `InteractiveProfile=None` 语义保持；boot source 的原 112-byte ActionReference 仍引用该 source；普通目标以[144-byte TargetReference](../../../docs/interfaces/storage-formats/native-target-reference-v1.0.md)固定完整外层 record ID 与原 Action。外层不另存 Entry、variant、实例序号或 LoadPlan。完整来源、所选 Action 和 load-plan 都由原 checked deployment 重建，不能用名称查询新 Head 修补旧引用。

RawObjectId 是原存储内容身份；`assembly_content_digest` 是原完整 source 的内容摘要；kernel `AssemblyRevision` / `PackageInstanceId` 是 assembler 在本代关联的本地 u64 名字。三者不可互换，不截断摘要生成运行名字。记录不能从磁盘恢复 capability、current trust、admission 或 LaunchAuthority。

## 有限记录与恢复

唯一 Shared codec 保存原 store/workspace、完整 source ObjectId/长度及按 PackageRevision 严格排序的 exact published winner ObjectId/Ref sequence。至多原 forest 的 64 个不同 revision；同包重复节点保留在 source forest，winner 表不重复存储同一 publication。source 独立保存，以保持原 256 KiB source 和 RawStore Object 上限。外层只是 bounded Native/headless 包装，不将静态投影视为批准事实。

恢复入口接收原认证 session 的 StoreId/anchor 和独立本地 workspace、实际 AssemblyHead ObjectId/sequence；先核 scope 和 Ref sequence，再读取 exact record/source 的完整 bytes，分别复算原 RawObjectId、长度及 scope。空 Head 必须是实际已验证缺席；读失败、损坏、错域或短读不能降为缺席。generic reader 不提供 raw 权限，其 Native adapter 仍须遵守原终态、Close、owner-window 和外层 deadline 合同。

普通 target 的纯检查入口只核 exact record/source、独立 store/workspace 和原完整 checked deployment；不认证 committed eligibility、Package publication 或 current trust。实际 owner 必须核原批准 commit/selection 历史；合法 retained record、Prepare 或 Aborted candidate 不能变成获批准的 ordinary 目标。

publication 表由 source forest 的完整 revision 集和原 Package 实际观察独立检查：不能少 provider、增无关 revision、偷换同 revision 的 winner 或 Ref sequence；catalog 与 source canonical node order 无需相同。ActionReference 必须指向该 source；这一步只核来源对应，实际声明存在、realm、deployment、Entry/resources 仍由原 checker/LoadPlan 同一 consumer 完成。

## 后续原 owner 接点

1. **完整闭包先取得再公开。** 本地 source、record、operation journal 由本地 assembler domain 的原 ObjectPut claim 与 business Ref 保留。原 Package M1 合同持续保留已发布 winner、完整 content/index/fragment/provenance 和全部历史 claims；实际 Package 服务仍须逐项重验原索引与全部映射，不能从一个 winner Ref 推断递归 pin。当前窗口不产生“已保留”位、Retain opcode 或新 registry。未来 Package 回收窗口必须先补 owner 的持有/释放协议；不能沿用本窗口的永久 published-closure 前提执行 GC。
2. **一个 AssemblyHead 线性点。** candidate 全部闭包与当前检查完成后，原 assembler 操作 journal 固定 operation、exact base ID/sequence 与 candidate；原 RawStore ObjectPut/RefCAS 发布 Head。PreparationHead 保留原职责。未知 raw 效果本代 fail-stop，下代依据原 journal、实际 Head 和完整闭包恢复同 operation；不能换号猜重试或用最新 raw receipt代替多步 journal。旧 Action、运行实例和历史选择的引用退出前不释放旧闭包。
3. **真实同目标消费。** 实际 assembler 从批准的已提交 Assembly 恢复 source，核完整 record ID 与内嵌原 112-byte Action 后走原 checked deployment/LoadPlan；BP1 node/BP2 selection 必须绑定同一批准 Assembly。SYSTEM 的 machine-scoped grant 与 User admission 分别认证，静态 realm 不授予启动权。publish/recovery 与真正 launch consumer 接线分别验收，2.1p 不能代签它们。
4. **首 ordinary Namespace。** 原 EntryContract 要求 ProcessSelf 与 Namespace；NoEnvironment 不豁免。assembler 的最小有效只读 NamespaceHandle、来源、生命周期以及 Prepared staged 一致性须在首 SYSTEM consumer 前闭合，再交接完整 E2 VFS/data/safe。不得用空 handle、单独类型标签或删除必需槽放行；不增加第二个 SYSTEM VFS owner。

## 本窗口验收

canonical 编解码与无修改输出的失败门；错误 scope/Ref、错 record/source ObjectId、短读、尾随及超限；完整 publication coverage、同 revision 换 winner/sequence、合法输入重排与重复 revision 节点；SYSTEM/User 原引用的 source 对应。恢复只返回 bytes/身份事实，不签 Head durable publication、参与者完整批准、grant、NamespaceHandle、MM Prepared、guest 或 M1。

## 2.1j：原 business operation 的完整历史

只为实际改变 Assembly 选择的操作保存一条 Prepare 和一条 Committed/Aborted；复用原 RawStore Object/Ref，每 workspace 仍一个 assembler writer。`Assembly Operation Head` 固定该业务链，实际 `AssemblyHead` 仍唯一公开选择线性点。journal 不替代 Head、不成为通用事务服务。完整链及原对象/claims 按 M1 保留；最新 raw receipt 只有本 domain 最后一个 raw mutation，不能重建这一多步业务决定。

Prepare 固定非零 operation token、exact base ObjectId/Ref sequence 和 candidate record/长度；缺席 base 只能是实际认证缺席。genesis 从两个空 Head 开始，拒绝旧 Head 无 journal 的隐式导入。本格式只记录 candidate 不同于 base 的实际选择改变，不在 codec 中产生无变化操作的批准结果。token 是该 workspace 的业务标识，不是 raw operation ID、kernel AssemblyRevision 或调用权；外层 owner 必须独立认证 activation/query/cancel。

完整历史恢复逐条核原 ObjectId、store/workspace、长度、sequence、previous、交替 phase 和相邻原参数；跨更早 Prepare 的 token 复用也拒绝。下一 Prepare 的 base 必须等于前 Committed 的 exact candidate/终局 sequence，或前 Aborted 的原 base。当前两个 Head 均来自同一认证 session，所有 Ref sequence 受原 anchor 约束。私有 scratch 的实际长度是独立预算；记录不足、读失败、短读或损坏不降为空历史。

当前 Prepare 与实际 Head 的关系只允许两种事实：exact base 未改则仍 pending；实际 candidate 且 Head sequence 晚于 Prepare 的 journal Head 则已 commit、尚须补原终态。不能由 unchanged base 推断 abort。当前 Committed 必须逐字匹配 candidate/原终局 sequence，Aborted 必须匹配 exact base；其它漂移停在恢复失败。历史终态保持当时结果，不同今日 Head 重算。

2.1j 不执行 write/CAS，不决定 cancellation。实际 adapter 后续须逐个取得/核 source、record、journal 的原 domain claim/business Ref 和原 Package 完整永久 published-closure，再将 Prepare durable；Head CAS 未知效果本代 fail-stop，下代读取完整原 journal、实际 Head 与完整闭包，继续同一 business operation。当前 generic core 的合成测试不能签这些实际接点。

## 2.1h：原机器选择的同 owner writer

2026-10-11 原最小`m1-boot,package-verification` lib-test因`history_limit`无条件导入受`c4-memory-import`门控的runtime heap而E0432，原失败保留。仅在ScriptOS target继续取runtime heap公开几何，host tests复用其已重导出的原mem常量；不增加常量副本、产品依赖feature或资源预算。当前Source646重新验收完整services391/0/0、最小配置七项7/0/0；Native64及实际首次/同盘恢复见[有限验收](evidence/20261011-f1-native-assembly-writer.md)，旧Native62/source绑定只作历史证据。

原 Package consumer 核完整 publication、current trust、graph、独立 composition、Namespace 与 source Action 后，仅转移私有 source/record。candidate 不提供公开构造或启动权。原 final Clock 成功、全部 graph/Package 临时值 drop、最后 MM outer clear 成功后，才进入同一 assembler 的 domain-4 writer；PreparationHead 的原流程保持。

本地 source、record、journal 分别以原 ObjectPut 取得 internal claim，再以 `BLAKE3("ScriptOS Assembly Retention v1\0" || kind || full ObjectId)` 建立永久 business Ref，kind 为 source `1`、record `2`、journal `3`。已存在 Ref 只允许同 ObjectId，并从原 claim 完整读取、逐字核 candidate；历史 Ref/claim 缺失或损坏只报失败，不隐式修复。每条历史记录须有 journal 自身 Ref，candidate record Ref 早于其 journal 自身 Ref，source Ref 早于 record Ref，所有 Package publication sequence 早于 record Ref；RawRef 不能代签递归闭包。

新操作 token 固定为 `BLAKE3("ScriptOS Machine Assembly Operation v1\0" || StoreId || WorkspaceIdLE || previous journal Head ObjectId || candidate record ObjectId)`，genesis 的 previous 为完整全零 ObjectId。它只是原 workspace 的业务标识，不能作为 Raw mutation ID 或调用权。source/record、Prepare journal 对象及各自 business Ref 取得后，才 CAS operation journal Head 公开 Prepare；exact AssemblyHead CAS 是选择线性点，随后保留并公开同 token/base/candidate 的原 Committed。bootstrap writer 不作 cancellation；不同 pending candidate 拒绝，unchanged base pending 沿同一原操作继续。已观察 candidate 的 pending 只补原 terminal，不重作 AssemblyHead CAS。NoChange 也须核完整历史、所有本地闭包和当前独立 machine candidate。

writer 复用原 sealed Raw/Clock/MM handles、owner window 和 invocation custody。所有请求共享一次计算的 absolute end，逐次核 epoch/ticks 与有限 request budget；嵌套调用不重置 end。raw unknown 效果立即返回，本代不读写未知窗口、不换 operation 猜重试。内层临时值 drop 后，MM clear 和 final Clock 都成功才可返回完成；即使磁盘已经 commit，这两个终态门失败也进入原 pre-Ready/D90 路径，下代从原 journal 恢复。

history 预算来自独立 Native arena。按原 32 KiB allocator page 分别取整实际 caller scratch、最大 256 KiB 私有 source、最大 4720-byte record、完整 `n * 224` journal 数组与 `n * 8` Ref sequence 数组；只取能容纳的最大偶数 `n`。原 64-page arena、最大 scratch 时上限为 6582 条记录；下一 pair 需要第 65 页，拒绝。首次新操作在任何 source/record/Prepare mutation 前实际 reserve 完整 `old + 2` 容量，pending reserve `old + 1`，NoChange reserve 原历史，确保同一上限下可恢复所发布终态。达到预算不丢历史、不扩 arena、不增加 checkpoint 或 GC。

有限验收包括原 typed Raw 状态模型的全部 durable mutation reply-loss、nonempty base/new selection、丢失 claim/Ref 和损坏 source 的零修复拒绝、满预算零新 mutation；原生产 invocation wrapper 的成功及终态失败门；原 allocator 同一 arena 的两次独立几何分配。最后一项仅证明分配几何，不证明磁盘恢复。实际 Native/linked Entry/静态预算与严格首次及同盘重启单独验收，不代签 ordinary authority 或完整 F1/M1。

## 2.1x：本代 runtime target owner

同一 assembler 在完整 Package/graph/Namespace/Action/LoadPlan checker callback 内取得原 correspondence 的 owned facts 与所有 owner-local Action 到 checked instance 的关联。它只从 checked declarations 构造，没有 bytes importer。原 borrowed/scoped correspondence 不为无关实例分配 owned 快照；两条路径复用同一 Native→package sharing→Native fixed point。复用许可在 prune 前交给原对象/lease owner，provider 被 veto 时 dependent 一起失去匹配；静态相等不授予复用权限。

本代 owner 保存独立 StoreId、实际 BootContext、批准 workspace generation、已提交完整 record/source、原 checked facts 和 private counters。candidate 在 persist 前预留 associations，原 writer 成功返回 exact record/Head sequence 后才提交名字，提交本身无分配。重复同 record 保留原名字和已取得 child；A→B→A 的 current cursor 指向此次实际 committed record。新 record 只按显式旧 full record association 选择 correspondence，不能从最新 Head 或 Vec 插入位置推测旧对象；新 record 有新 AssemblyRevision，可复用 PackageInstanceId，但不继承旧 record 的 exact child。重启不从持久 bytes 导入本代名字或 handles。

SourceSome 的唯一 NativeHeap 保留实际 runtime associations，empty committed runs 仍沿原每次一页 Decommit；live pages 不 Release。history 两数组预算改由清理后实际 retained committed pages 与原 arena 上限共同计算，继续按各数组整页取最大偶数并在 durable mutation 前预留完整 pair。旧仅 source/record/scratch 的 6582 上限只适用于相应 fixed pages；当前 retained checked facts 也占原 arena。完整 historical source framing 复用原 parser 同一字段、count/index/realm/policy/末端 wrapper guards 的无分配路径，返回 untrusted owner/原 borrowed forest，避免两数组占满余页后再分配声明表。公共 recovered metadata 仍保留原完整 parse。

生产 Entry 在原 Ready 成功后，从 owner current full record 和原 Action 查出名字，再沿原 Clock finite end、canonical80B ProcessSelf Snapshot、LA op2、temporary Buffer Close 取得 child，存入同一 association。Ready 后失败沿原 ProcessExitDeclare 交给 generation D90，不 mint 猜重试；未完成真实 ordinary Namespace/Prepared/Start 前继续保持原 idle consumer。本片实际动态观察 child canonical 返回、原 table/exact System scope/parent association 与 Close 成功后下一次原 assembler Clock；后者结合实际代码顺序证明 bind 成功后可达，不把它写成私有 owner 内存的直接读取。
