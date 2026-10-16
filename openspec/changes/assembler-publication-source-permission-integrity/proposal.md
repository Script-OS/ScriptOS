# Assembler publication Source 权限完整性

## Why

C5 2.1y.3a 的新 publication coverage selector 为未被 code roster 覆盖的 publication 选择首个非空、最多 1 MiB 的对象，却一律预期 `Read=1`。首个合格对象为 NativeElf 时，原 Package producer 按完整验证后的 kind 返回 `Read|Execute=5`；原 Assembler 严格比较回复后返回 `Err(Body)`，合法输入无法继续 preparation。

独立冻结输入已复现这一跨服务错配，见 [evidence](evidence.md)。这是尚未提交的新路径缺陷；不声称既有生产 Guest 已发生故障。

## What Changes

在原私有 selector 保留 Package producer 已固定的权限上限：NativeElf 为 5，其余为 1。保持 exact binding 比较、同一 AcquireSource 请求与既有 custody；publication-only Source 的用途仍由独立 checked LoadPlan 决定，不因权限上限而成为代码映射。

新增 Native-first 回归及相关消费者检查。本项属于唯一 `C5-FIRST-USER-ACTIVATION`，承接 [原 2.1y.3a](../c5-native-application-launch/tasks.md)，不独立开启 runtime 窗口。

## Capabilities

`skip_specs: true`；修正既有 [Package Catalog v3](../../../docs/interfaces/service-protocols/package-catalog-v3.0.md) 的权限消费，不新增 wire、授权或规格副本。

## Impact

涉及 system-services 的 Assembler selector 与回归，复查 Package producer、Entry/MM 角色判定。完整 Source transfer、death/ACK、原 Native ELF 预算及 Guest/ordinary Start 仍由原任务分别验收。
