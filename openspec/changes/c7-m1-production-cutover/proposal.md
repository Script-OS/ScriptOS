# C7 M1 单一正式 runtime 原子切换

## Why

只有test generation可用还没有完成M1。D112要求正式默认启动与formal三trap、服务闭包和用户闭包一起切换，删除旧0–12/PID/flat loader/VERIFY旁路。

## What Changes

以C6已验证输入和删除清单原子启用formal production runtime，切换默认构建/运行/恢复入口并删除M1旧路径，然后从正式入口复验D111全部十二项。

状态为 **PROPOSED / 后续窗口**，不授予当前生产 apply。前置和裁决见 [M1 分解](../poc-to-target-cutover/m1-e2e-plan.md)。新语义先经正文/ADR确认；OpenSpec不复制第二份规格权威。

## Impact

FINAL-1 M1切片；boot、HiveBase/kernel、旧services/apps/tooling、README/操作手册与harness。M1达成不归档长期umbrella，不把WASM/FOCUS/全量FINAL-2拖进本项。

## Implementation

架构按[D139](../../../docs/decisions/D139-m1-runtime-composition.md)与所属正文定稿；[实施方案](implementation-plan.md)包含3个有前置与验收的切片。当前交付设计，不执行生产apply；不复制第二份capability spec权威。
