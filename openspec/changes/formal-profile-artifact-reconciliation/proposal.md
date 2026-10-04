# 正式启动 profile 与修复后根工件同步

## Why

当前源码重跑官方 `crates/boot/verify-formal-abi.sh`，十一根 Native ELF 全部构建完成后，在 generated profile 与 `machines/qemu-virt-m1-profile.rs` 的逐字节比较门返回 RC=1。最初审计时，仓库 profile 为历史 C4 基链的 `c620fc87…`，生成候选 `a25872c1…` 涉及角色 6/7/9/10/11。随后合入的 Native trap Rust 安全边界变更影响全部根；以当前源码和同一生成参数重跑两次，候选均为 `ec5bbfc4…`，十一种角色各有四个工件摘要变化。

这使当前正式链停在 formal boot/kernel 构建及签名之前。旧镜像的启动成功与单项修复的 host/生产构建通过，不能替代修复后当前机器代的启动验收。详细输入、完整输出和差异见 [当前启动链复验](../poc-to-target-cutover/reviews/20261004-current-boot-revalidation.md)。

## What Changes

按 D125 已有生成与审阅流程，整代同步 checked profile；随后完成同一输入的正式 ABI/ELF/预算/debt、签名 raw 回读、新盘及同盘重启验收。保留 profile 精确比较和原 artifact verifier，不以手改散列、旧根混搭或自动接受未审阅候选消除失败。

本项正在实施。`deefa672` 的 Native 执行契约变更后，整代候选再次生成并同步为 `e7f01ae5…`；原逐字节比较通过。正式门继续被已独立记录的 architecture-debt 真余债 808/800、624/610 拒绝，尚未生成签名 raw 或完成 guest 验收。

## Capabilities

`skip_specs: true`；落实 [D125 的原子构建闭包](../../../docs/decisions/D125-machine-generation-manifest.md)，不增加 capability、构建入口或运行时机制。

## Impact

产品改动限于现有 `machines/qemu-virt-m1-profile.rs` 的完整生成输出、正式格式门所需的测试代码排版，以及现有 task/证据记录的同步。使用既有仓库外测试签名密钥。architecture-debt 真实余债和后续实现缺陷分别处理，不通过本项抬高基线。

本项不交付登录、shell、普通应用或 `/app`、`/deps`；这些仍沿既有 C5/M1 task 实施。不得用这次 profile 修复勾选它们。
