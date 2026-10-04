# C5 首用户、认证与 exact workspace admission

## Why

C4 Identity/Credential只恢复控制面。record codec和security profile不等于真实KDF、SecretBuffer、session或admission；M1不能靠固定UserId、空密码或注入handle启动应用。

## What Changes

复用既有journal，落地trusted enrollment、Argon2id验证、typed session和一次性admission；bootstrap assembler实现可重入activation attempt，验证撤销、失败及恢复。

状态为 **PROPOSED / 后续窗口**，不授予当前生产 apply。前置和裁决见 [M1 分解](../poc-to-target-cutover/m1-e2e-plan.md)。新语义先经正文/ADR确认；OpenSpec不复制第二份规格权威。

## Impact

IDENTITY-1、RNG-1、ASM-1、AUTH/LIFE；Identity/Credential运行服务、shared、typed对象/transfer、assembler与Terminal secret路径。多用户完整治理、账户恢复、group后置。

## Implementation

架构按[D139](../../../docs/decisions/D139-m1-runtime-composition.md)与所属正文定稿；[实施方案](implementation-plan.md)包含4个有前置与验收的切片。当前交付设计，不执行生产apply；不复制第二份capability spec权威。
