# C5 typed VFS、持久数据与 Workspace Environment

## Why

M1需要真实data/safe、cwd/symlink和env。当前namespace选择只产生静态描述，旧POC VFS/ramfs或shell字符串表不能承担持久和授权语义。

## What Changes

复用后端算法，建立typed Namespace/Directory/File、durable data/safe revisions、capability-scoped路径解析和容量视图；实现Environment的base/session/process三层revision与canonical EnvBlock。

状态为 **PROPOSED / 后续窗口**，不授予当前生产 apply。前置和裁决见 [M1 分解](../poc-to-target-cutover/m1-e2e-plan.md)。新语义先经正文/ADR确认；OpenSpec不复制第二份规格权威。

## Impact

VFS-1/2/3/4 minimal、ENV-1、STORE/ASM；fs/lore-store后端、正式服务、shared/runtime-native。snapshot协调另归H，不扩成通用事务系统。

## Implementation

架构按[D139](../../../docs/decisions/D139-m1-runtime-composition.md)与所属正文定稿；[实施方案](implementation-plan.md)包含4个有前置与验收的切片。当前交付设计，不执行生产apply；不复制第二份capability spec权威。
