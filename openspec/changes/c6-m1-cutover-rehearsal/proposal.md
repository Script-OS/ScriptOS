# C6 M1 完整闭包验收与切换排练

## Why

C5各切片证据不能自动组合成同一个可启动输入。切换前必须证明同一signed generation满足D111十二项、资源矩阵和故障恢复，并把每条旧断言与替代验证对齐。

## What Changes

建立外部可复现M1验收入口，锁定输入链、T0–T4/T6和D121矩阵，生成准确删除清单与Git回滚排练。只在完整test generation运行，不增加production测试分支。

状态为 **PROPOSED / 后续窗口**，不授予当前生产 apply。前置和裁决见 [M1 分解](../poc-to-target-cutover/m1-e2e-plan.md)。新语义先经正文/ADR确认；OpenSpec不复制第二份规格权威。

## Impact

C6、FINAL-1前置和M1证据；boot外部harness、证据清单、操作手册。新发现缺陷回到owner change，不能借验收change重写架构。

## Implementation

架构按[D139](../../../docs/decisions/D139-m1-runtime-composition.md)与所属正文定稿；[实施方案](implementation-plan.md)包含3个有前置与验收的切片。当前交付设计，不执行生产apply；不复制第二份capability spec权威。
