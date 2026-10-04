# C5 普通用户的包发布、装配与 Native 执行

## Why

C4的Package catalog、Native检查与装配准备尚未产生用户AssemblyHead、ActionHandle或真实普通StartCommit。M1既要single-member程序，也要真实多member依赖调用，不能用host选择结果代签执行。

## What Changes

从真实admission派生launch权限，接Package staging/Promote、AssemblyHead、namespace/env/stdio与MM load plan，逐步运行single-member和multi-member Native，验证更新、旧引用固定和失败回收。

状态为 **PROPOSED / 后续窗口**，不授予当前生产 apply。前置和裁决见 [M1 分解](../poc-to-target-cutover/m1-e2e-plan.md)。新语义先经正文/ADR确认；OpenSpec不复制第二份规格权威。

## Impact

PKG-1、ASM-1、NATIVE-1、LIFE-1、MEM-HEAP-1；packaging/package-native-core、system-services、runtime-native、kernel、apps及外部corpus。WASM、通用TLS、多Thread和sealed全局code cache后置。

## Implementation

架构按[D139](../../../docs/decisions/D139-m1-runtime-composition.md)与所属正文定稿；[实施方案](implementation-plan.md)包含5个有前置与验收的切片。当前交付设计，不执行生产apply；不复制第二份capability spec权威。
