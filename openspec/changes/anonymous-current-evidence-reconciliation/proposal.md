# 匿名内存当前授权与证据同步

## Why

[Memory Service 的 empty page purge 段](../../../docs/architecture/system-services/memory-service.md) 在无日期的当前结论中仍称 anonymous client grants 和 HS 十一根 guard 关闭。这是临时 §253 的历史边界；当前 C4 roster 已限定授权 Package 与 assembler，正式 op7/HS gateway 已接线，C4 出口也已有独立验收。把这些事实写成仍未开放会误导后续 H4/C5 工作。

现有受限 C4 支持集不能替代普通进程、完整 allocator empty/drain、H4 或 all-hart 回收的验收。状态同步必须保留这些边界。

## What Changes

仅同步 Memory Service「empty page purge 与跨层回收」段末的当前证据结语：为旧 grants/guard 限制标明历史 checkpoint，引用现有受限 C4 授权、正式消费者与出口记录，分开本轮 host 复验和仍缺少的完整运行证据。带日期的 §253–256 历史记录保持。

本 change 仅同步文档事实；不改变匿名内存事务、授权、wire、资源预算或唯一 ActiveBatch。

## Capabilities

`skip_specs: true`；同步既有事实，不复制规范，不新增 runtime 机制。142 项 host tests 不能代签真实 VS→HS、all-hart、普通进程或完整 H4。

## Impact

拟修改范围仅为 Memory Service 当前证据段。D127 的带日期实施记录、Native ABI10、HS gateway v5、C4 出口状态和 C5 apply 状态不凭本项改变。Fault、Wait、VM 与其它既有债务由原 change 持有。

证据见[匿名内存 operation journal 逐项审计](../poc-to-target-cutover/reviews/20261003-anonymous-operation.md)及[本项证据分层记录](evidence/20261005-current-evidence.md)。
