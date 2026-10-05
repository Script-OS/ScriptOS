# C5 normal workspace 的真实执行容器与跨域服务

## Why

C4只启动SYSTEM control workspace。普通Native的ExecutionContext即使带WorkspaceId，也不能证明normal VM/G-stage隔离；现有Native realm只完成静态选择，MemoryGateway只处理内存资源。M1需要真实normal VM启动、SYSTEM服务访问和失败回收链。

## What Changes

D132已确认每个本机SoS实例各有本地PM/MM/Audit；以同一机器策略建立唯一normal workspace、复用受验证kernel/bootstrap机制，固定两侧可信gateway、对象转移、启动与回收协议。

状态为 **B1 shared 画像/source/slot/control/raw caller 值层 PARTIAL / production runtime 未完成**，见[部分证据](evidence/20261005-b1-slot-control-codec.md)。前置和裁决见 [M1 分解](../poc-to-target-cutover/m1-e2e-plan.md)。新语义已由正文/ADR确认；OpenSpec不复制第二份规格权威。

## Impact

BOOT-1、DEV-1、MM/PAGER、LIFE-1、ASM-1、IPC-1；HiveBase、kernel、system-services、shared、packaging与machines。跨域扩展仅服务一个SYSTEM VM和一个normal VM。

## Implementation

架构按[D139](../../../docs/decisions/D139-m1-runtime-composition.md)与所属正文定稿；[实施方案](implementation-plan.md)包含4个有前置与验收的切片。B1仅有shared画像合同，未执行生产切换；不复制第二份capability spec权威。
