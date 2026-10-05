# 正式启动 profile 与修复后根工件同步

## Why

2026-10-04 初次审计源码重跑官方 `crates/boot/verify-formal-abi.sh`，十一根 Native ELF 全部构建完成后，在 generated profile 与 `machines/qemu-virt-m1-profile.rs` 的逐字节比较门返回 RC=1。最初审计时，仓库 profile 为历史 C4 基链的 `c620fc87…`，生成候选 `a25872c1…` 涉及角色 6/7/9/10/11。随后合入的 Native trap Rust 安全边界变更影响全部根；以当前源码和同一生成参数重跑两次，候选均为 `ec5bbfc4…`，十一种角色各有四个工件摘要变化。

该轮使正式链停在 formal boot/kernel 构建及签名之前。旧镜像的启动成功与单项修复的 host/生产构建通过，不能替代修复后当前机器代的启动验收。详细输入、完整输出和差异见 [当前启动链复验](../poc-to-target-cutover/reviews/20261004-current-boot-revalidation.md)。

## What Changes

按 D125 已有生成与审阅流程，整代同步 checked profile；随后完成同一输入的正式 ABI/ELF/预算/debt、签名 raw 回读、新盘及同盘重启验收。保留 profile 精确比较和原 artifact verifier，不以手改散列、旧根混搭或自动接受未审阅候选消除失败。

ABI11 profile 已格式修复后按 D125 原 producer 重生成并同步：两次 140799 字节候选及当前已核验源逐字节相同，SHA-256 均为 `7b803fb1efa21ca959a67707e5a01241dc5687ddf470db6778e765caa9f668c6`。格式修复前的 `782420f3…` 是中间 checkpoint，不能代表当前已核验源。最终 ROOTS 对 ABI10 旧投影共 55 个字段变化；格式修复前后另有 role 6、9、10、11 各三项派生摘要变化，完整身份和审阅见[ABI11 重投影证据](evidence/20261006-abi11-reprojection.md)。最终官方完整复验已通过 profile 精确比较、宿主测试、交叉构建、ELF、调用图、栈预算和格式门，随后被原 architecture-debt 门以 `pid_message_ipc=808/800`、`raw_hpa_gpa=624/610` 拒绝（RC=1）。任务 1.3、2.1、2.2 仍开放；未生成签名原始镜像、未完成 kernel 根语义回读或虚拟机验收。

## Capabilities

`skip_specs: true`；落实 [D125 的原子构建闭包](../../../docs/decisions/D125-machine-generation-manifest.md)，不增加 capability、构建入口或运行时机制。

## Impact

产品改动限于现有 `machines/qemu-virt-m1-profile.rs` 的完整生成输出、正式格式门所需的五文件机械排版，以及现有 task/证据记录的同步。使用既有仓库外测试签名密钥。architecture-debt 真实余债和后续实现缺陷分别处理，不通过本项抬高基线。

本项不交付登录、shell、普通应用或 `/app`、`/deps`；这些仍沿既有 C5/M1 task 实施。不得用这次 profile 修复勾选它们。
