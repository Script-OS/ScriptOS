# C5 durable Audit delivery

## Why

用户已授权在审计修复后贯通登录、shell 和普通应用。D131 及 boot-audit-design 明确要求首次用户激活前持久化启动审计，但 Audit→raw-store→block 的普通 OwnCall 会继续产生记录，原累计 2048 条易失 spool 也不能支持持续用户执行。当前没有获准的 self-accounting 协议。C4 的完整序号对账只证明有界收集，不能越过这个门。

## What Changes

提请采用 design.md 中的“已闭合前缀 checkpoint + 有界待交付后缀”：所有跨服务调用继续产生原 OwnCall/capsule；把本次持久化产生的调用记录保存在下一批，避免要求最后一次写入无限自证。Audit 仍是唯一交付与持久化 owner。C5 单独固定 stream 的 typed checkpoint/额度归还协议、独占 raw domain、恢复编码和用户激活屏障。

这是架构裁决草案。当前不改 D131/ABI、machine generation 或生产代码，不开 C5 apply；C4 出口及该裁决满足后才固定正式规格和执行清单。

## Impact

预计涉及 AuditStream 原 binding、Audit root、raw caller roster、boot/interactive admission、persisted checkpoint codec 和故障验收。不增加日志服务、普通调用维护权限、capsule 豁免、OwnCall 隐式父链或旧协议兼容。Terminal/env/VFS/ordinary Native 与 /app、/deps 是之后独立闭环。
