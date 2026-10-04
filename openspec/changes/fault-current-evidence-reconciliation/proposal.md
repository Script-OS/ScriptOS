# Fault 当前接线与证据同步

## Why

[Memory Service §2.19.6](../../../docs/architecture/system-services/memory-service.md) 的无日期“当前实现证据”仍称 fault 位未进入公开 ABI、MM 双 interest 和 typed fault wire 尚未开通、Kernel ABI 仍为 7。该段与本章后续的 ABI10 FaultReceive/FaultReply、当前 v10.0 规格及正式 MM/SoS 消费者冲突。`fault.rs` 模块顶部也仍把整个模块描述为“不接 production trap”的 C2-D host 切片。

这些历史限制会误导后续 PAGER-1/C5 切片。当前受限正式 boot-root 路径已接线，但该事实不能代替普通进程、pager replacement、并发与完整 PAGER-1 的验收。

## What Changes

立项限定文档和注释同步：把临时 §246 的旧切片限制标为有日期的历史 checkpoint；为当前受限接线引用现有 ABI10、正式 handler/服务消费者和已有验收入口；同步 `fault.rs` 顶部接线说明。保留当前真正未完成的目标和证据层级。

本 change 仅同步文档事实与 Rust 顶部注释，不改变 wire、权限、安装/终止顺序、预算或唯一 ActiveBatch。

## Capabilities

`skip_specs: true`；仅同步既有事实，不复制架构需求、不增加 runtime 机制。不把 host fixture、源码接线或旧 C4 一般成功链升级为本轮真实 fault/硬件验收。

## Impact

拟修改 `docs/architecture/system-services/memory-service.md` §2.19.6 的临时 §246 当前证据段，以及 `crates/sos-kernel/src/fault.rs` 顶部 C2-D/production 接线注释。带日期的实施计划历史保持；PAGER-1 全量状态、C5 设计门与 apply 状态不凭此同步改变。其它 Native、Wait、VM 已立项问题由原 change 持有。

证据见[FaultDispatch 逐项审计](../poc-to-target-cutover/reviews/20261003-fault-dispatch.md)及[本 change 证据记录](evidence/20261005-current-evidence.md)。
