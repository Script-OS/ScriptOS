# C5 durable Audit delivery

## Why

用户已授权在审计修复后贯通登录、shell 和普通应用。D131 及 boot-audit-design 明确要求首次用户激活前持久化启动审计，但 Audit→raw-store→block 的普通 OwnCall 会继续产生记录，原累计 2048 条易失 spool 也不能支持持续用户执行。D136/D139已固定self-accounting语义，持续交付与容量循环仍需真实consumer闭环。C4 的完整序号对账只证明有界收集，不能越过这个门。

## What Changes

采用 design.md 中已确认的“已闭合前缀 checkpoint + 有界待交付后缀”：所有跨服务调用继续产生原 OwnCall/capsule；把本次持久化产生的调用记录保存在下一批，避免要求最后一次写入无限自证。Audit 仍是唯一交付与持久化 owner。C5 单独固定 stream 的 typed checkpoint/额度归还协议、独占 raw domain、恢复编码和用户激活屏障。

2026-10-03 用户已按 [D136](../../../docs/decisions/D136-bounded-asynchronous-audit.md) 确认普通业务可先成功、审计异步落盘，断电可丢失有界成功业务审计；容量压力先暂停新业务。按实验性 OS 的范围完成有界缓存、批量落盘与背压的最小闭环。批次/额度与异常收束沿D139及A1–A5实施切片交付，不追求零损失、精确丢失统计或复杂恢复系统。

保证边界已同步D136与IPC正文。A1 local window/typed wire已复审；2026-10-09 A2完成SYSTEM Audit v2首批持久提交/完整回读和两个原盘重启。NORMAL B3、同stream持续交付、A3真实预算/压力、A4 checkpoint consumer及A5 TerminationFact仍未完成，不以首批成功代签完整M1。

## Impact

预计涉及 AuditStream 原 binding、Audit root、raw caller roster、boot/interactive admission、persisted checkpoint codec 和故障验收。不增加日志服务、普通调用维护权限、capsule 豁免、OwnCall 隐式父链或旧协议兼容。Terminal/env/VFS/ordinary Native 与 /app、/deps 是之后独立闭环。

## Implementation

架构按[D139](../../../docs/decisions/D139-m1-runtime-composition.md)与所属正文定稿；[实施方案](implementation-plan.md)包含A1–A5的前置与验收。当前状态以[tasks](tasks.md)为准：A1已独立复审，A2 SYSTEM有限运行合同已完成，NORMAL B3及A3–A5保持开放；不复制第二份capability spec权威。
