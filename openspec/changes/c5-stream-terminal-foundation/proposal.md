# C5 typed 标准流与可信终端底座

## Why

D103–D107/D128已规定ByteChannel和trusted seat，但正式stream/terminal wire与服务闭环尚缺。登录必须有受控UART采集和不会泄漏secret的trusted presentation。

## What Changes

实现ByteSource/ByteSink/ByteChannel、单TerminalSession与可信输入模式、UART typed binding、ControllerReady及互斥seat attach；先交付登录底座，普通shell由独立change接入。

状态为 **PROPOSED / 后续窗口**，不授予当前生产 apply。前置和裁决见 [M1 分解](../poc-to-target-cutover/m1-e2e-plan.md)。新语义先经正文/ADR确认；OpenSpec不复制第二份规格权威。

## Impact

STREAM-1、TERM-1、DEV-1、WAIT-1；shared/runtime-native/kernel机制、Terminal/UART artifacts、machine policy。多session、ControllerHandoff与FOCUS-1后置。

## Implementation

架构按[D139](../../../docs/decisions/D139-m1-runtime-composition.md)与所属正文定稿；[实施方案](implementation-plan.md)包含4个有前置与验收的切片。当前交付设计，不执行生产apply；不复制第二份capability spec权威。
