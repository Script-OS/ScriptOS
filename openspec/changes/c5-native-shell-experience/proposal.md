# C5 普通 Native shell 与核心命令端到端

## Why

M1第8/9项要求用户能真实操作系统，普通shell必须消费已有启动、文件、环境、终端和流协议。旧固定PID、W-block和顺序临时文件pipeline不满足这些要求。

## What Changes

交付普通Native ShellAction、最小coreutils和真实交互闭环：ControllerReady后attach，env/cwd/重定向/并发pipeline、CompletionRecord、Ctrl-C/退出与失败回trusted login。

状态为 **PROPOSED / 后续窗口**，不授予当前生产 apply。前置和裁决见 [M1 分解](../poc-to-target-cutover/m1-e2e-plan.md)。新语义先经正文/ADR确认；OpenSpec不复制第二份规格权威。

## Impact

SHELL-1、TERM/STREAM集成、apps/runtime-native及assembler consumer。shell不取得新的身份、provider选择或机器权限。

## Implementation

架构按[D139](../../../docs/decisions/D139-m1-runtime-composition.md)与所属正文定稿；[实施方案](implementation-plan.md)包含3个有前置与验收的切片。当前交付设计，不执行生产apply；不复制第二份capability spec权威。
