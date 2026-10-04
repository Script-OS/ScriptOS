# 正式启动 profile 与修复后根工件同步

## Why

当前源码重跑官方 `crates/boot/verify-formal-abi.sh`，十一根 Native ELF 全部构建完成后，在 generated profile 与 `machines/qemu-virt-m1-profile.rs` 的逐字节比较门返回 RC=1。仓库 profile 仍为历史 C4 基链的 `c620fc87…`；沿本轮原生成命令两次生成均为 `a25872c1…`，角色 6/7/9/10/11 的工件绑定发生变化。

这使当前正式链停在 formal boot/kernel 构建及签名之前。旧镜像的启动成功与单项修复的 host/生产构建通过，不能替代修复后当前机器代的启动验收。详细输入、完整输出和差异见 [当前启动链复验](../poc-to-target-cutover/reviews/20261004-current-boot-revalidation.md)。

## What Changes

按 D125 已有生成与审阅流程，整代同步 checked profile；随后完成同一输入的正式 ABI/ELF/预算/debt、签名 raw 回读、新盘及同盘重启验收。保留 profile 精确比较和原 artifact verifier，不以手改散列、旧根混搭或自动接受未审阅候选消除失败。

本项为 PROPOSED，未实施；本轮候选仅保存在审计证据中，产品 profile 未改。

## Capabilities

`skip_specs: true`；落实 [D125 的原子构建闭包](../../../docs/decisions/D125-machine-generation-manifest.md)，不增加 capability、构建入口或运行时机制。

## Impact

产品改动限于现有 `machines/qemu-virt-m1-profile.rs` 的完整生成输出，以及现有 task/证据记录的同步。使用既有仓库外测试签名密钥。现有实现修复分别保留其原 change，后续发现另行立项。

本项不交付登录、shell、普通应用或 `/app`、`/deps`；这些仍沿既有 C5/M1 task 实施。不得用这次 profile 修复勾选它们。
