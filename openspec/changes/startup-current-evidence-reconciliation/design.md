## Context

formal trap→lifecycle route 与 ProductionProcessPublication 已有真实源码接线，C4 受限 root producer 又有独立 guest 验收。普通 User/assembler producer 仍待 trusted admission、MM layout 与 Native assembly；没有普通输入不能被误读为内核 publication 机制不存在。

## Goals / Non-Goals

让下一实施者能按证据区分已存在机制、C4 root 实际闭包和普通运行门；修正 entry revision 的当前冲突。此项不实现生产装配、D90、durable Audit 或登录，不改变 phase/长期 task 状态。

## Decisions

1. entry `a2` 继续来自 exact seal 的 Startup ABI revision，并与共享常量2全等；只同步正文数字，保留高位为零、SP16字节对齐、TLS和未声明 GPR 归零规则。
2. LIFE-1 无日期旧切片说明与 proc publication 输入注释只按可定位的当前源码和原 C4 证据更新；受限 BootRoot 启动/D90 已运行，ordinary User producer 与完整 generic 路径分别说明，不能整段替换成“production 已完成”。
3. 新说明引用唯一证据 owner，保留有日期历史记录、C5设计门及 ordinary shared ReadBorrowed 前置门。不能为消除现在时冲突而删除真正未完成事项。

## Risks / Trade-offs

本轮48项唯一既有host tests只覆盖所选机制；它们使用 NoopPublication/FakeObjects 等fixture，不构成实际 scheduler、first VU entry 或普通多member装配的执行证明。文档同步不重跑或代签原C4硬件验收，也不让剩余 gate 自动通过。
