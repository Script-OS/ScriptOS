# B1 M1 local ordinary 消费接线

开始基线 `befa82aec44a5f912ff1ab52217ebb76d00b60bc`，已 exact push/remote 核验。原2.3.1 secret-bulk片已独立验收；以下固定反例记录当时原2.3的实际消费者缺口，2.3.2在该输入阶段保持开放。后续五个修复子项及[最终有限覆盖对账](20261007-b1-m1-local-consumer-coverage.md)共同验收当前 boot-root local source/role 迁移。

## 固定反例

Shared 与实际 MM Entry/registry 已有完整 M1 local client 表，SYSTEM Assembler在本地index8、NORMAL在index3，实际role均11，MM endpoint均slot4，允许bulk4与anonymous5..8。原 kernel `formal_ordinary_root_allows_memory_operation` 仍只消费 C3/C4 的序号表：NORMAL3被解释为Block，只允许device1/DMA3；SYSTEM8被解释为Identity，只允许bulk4。SYSTEM Assembler的原 NativeHeap 路径会实际排队ReserveAnonymous5，NORMAL的bulk请求已经不满足旧operation门；这是静态 conditional 路径反例，尚非guest执行结果。

原 `c4_services::client/allows` 把 Assembler 放在旧index10，SYSTEM8→Package7缺少实际路由；SYSTEM8→Raw5还会被按Identity的只读subset解释，不能承接已批准的九项preparation operations。Raw5与Package7在当前local表里的索引相同，不据此笼统宣称所有consumer都坏。Block/Identity/Assembler当前MM endpoint均slot4，没有本片的slot数值冲突。

独立 review 又固定了更早的 Clock 反例：原 `assembler.rs` 112–116 首先调用 `ASSEMBLER_CLOCK_SLOT=1`；原 `formal_ordinary_root_handles` 按 SYSTEM8/旧Identity 或 NORMAL3/旧Block 返回 Clock slot2，原 native Clock dispatcher 在进入MM前就拒绝该target。这是源码条件反例，尚非guest。原2.3.2拆出2.3.2.1先修复Clock/ProcessSelf selector与DescribeBootContext/Snapshot/driver rebind的源身份门；MM/IPC所有后续gate仍留总项开放，不先应用仅改部分router的scratch patch。

独立 review 固定Git295的14源码、31精确范围与旧mask实际host用例收据：`target/os-review-20261006/b1-seed-terminal-contract-review/fixed-295-mm-consumer-review/root-fixed-mm-consumer-review.json`，71165B / SHA256 `6902f278906a27223cdc17638616674bf86a726c39ede66e2dca289af80b93cf`。该用例1passed证明旧合同仍在消费，不能算M1期望通过。前一片只改两个bulk dependency predicates及cfg(test)，没有更改这些MM/ordinary代码；后续控制以本片固定Git重新保存精确来源。

## 同源数据与最小边界

原 `FormalKernelBootInput::M1Local.system` 与 handoff 的 `M1LocalSourceIdentity.is_system()` 对照；原 `validate_source_lease` 核 authenticated receipt 与 lease 的 local identity全等。`BootGenerationLedger.begin_in_place` 精确保存该lease，inventory-bound再次对账；source释放不清其provenance，只有原clear-prepublication清除。因此原ledger可只读投影已有identity作为唯一M1 selector，无需policy/semantic/blueprint再保存第二份bool或另增roster owner。

选取后的MM client必须同时消费 `m1_mm_client_contract(system)` 同一row的实际role、endpoint和operations，并绑定原活跃blueprint的caller/provider角色与生命周期事实。Start admission与后续Receive/Wait/Take/Cancel/Close/Buffer及commit/revalidation共用同一源身份，不只改一个operation table。原interface/queue、invocation origin、grant、bulk custody、budget、MM/D90资源合同仍归原owner。

必须区分合法single-kernel retained receipt的`m1_local_source=None`与缺失整个source lease、Empty phase或stale代：后三者拒绝，不能用`and_then`/`unwrap_or`降格到旧序号表。M1 identity还须与当前blueprint、lease及原inventory绑定的bundle/attempt/slot/epoch保持精确一致；missing/foreign/source漂移列入拒绝控制。

SYSTEM Assembler8→Package7/Raw5仅消费同一已批准的preparation接口与operation子集；原九项Raw集合排除ReleaseObject。NORMAL本地没有Package/Raw provider，不能从本地序号3误认Block或承接不存在的本地provider。跨VM transport、普通app loader/LaunchAuthority/PM/Identity仍属于已记录的后续change，不混入本片。

## 最终有限验收

Clock/ProcessSelf、MM、C4、Device、Entropy 五个修复子项分别保留固定旧代码因果对照和最终控制；同source identity/role/接口绑定、missing/foreign/stale拒绝及后续gate的有限源码覆盖、独立审核与计数修正见[最终对账](20261007-b1-m1-local-consumer-coverage.md)。完整9/4 semantic source正例与本片runtime local路由分别列示；不能由pure helper或compiled全库测试冒称双kernel/guest/运行资源闭合。原2.2/2.3/2.5保持开放。
