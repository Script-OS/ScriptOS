## Context

Memory Service 的当前结语沿用旧 live Decommit checkpoint 的 grants/guard 限制。当前 `C4_MM_CLIENT_OPERATIONS` 明确只给 Package 与 assembler 匿名四类操作；kernel 从原 Active MemoryControl 重验 descriptor 和 boot-root target，HS 从 stopped workspace/Frozen owner 接受同一私有 gateway。既有 C4 出口记录和本轮 host 测试属于不同证据层级。

## Goals / Non-Goals

消除无日期现在时与当前受限接线之间的冲突。不得扩大到普通进程授权、宣告 H4/PAGER-2 全量完成、修改 operation journal/ACK/退款顺序、抬高预算、重开 C4 或推进 C5 apply。

## Decisions

1. 在 Memory Service 当前证据结语中给旧 grants/十一根 guard 关闭的限制标明历史 checkpoint；保留 dated implementation records，不全仓替换历史状态。
2. 当前状态只引用现有 C4 roster、正式消费者和原 C4 出口复核；明确 Package/assembler 是受限 root consumer，不由代码的存在推导普通应用可达。
3. 区分本轮 kernel/MM/HS journal 与共享 codec host 复验、既有 C4 验收和未执行的真实 all-hart/完整 H4 门。普通用户和其它 backing 形态继续沿原任务推进。

## Risks / Trade-offs

同段的 all-hart、allocator drain 等目标仍有效，不能因修正 grants 状态一并删除。HS host harness 直接引用原 journal 与 FrameLedger，但使用测试 data-plane；它不执行正式 aperture、CSR/fence 或跨进程 transport。
