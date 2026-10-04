# 保留 shell 的完整命令补全

## Why

命令前端审计 CF25/CF26 确认 P3：`line_edit::COMMANDS` 的34项表漏列已在 BIN_APPS/Cargo 中注册的 `head`、`tail`、`grep`、`test`、`lore`、`netstat`，也漏列真实 builtin dispatch 支持的 `export`、`unset`、`printenv`。原安全 helper 对这九个完整命令名均返回零候选，shell 第一 token 的 Tab 直接使用此表，按现有实现会响铃而不补全。

`do_tab` 的候选数组只有32项。即使原表中的34项，空前缀也会截断末两项；补齐表到35个 bin 加8个内建后，仅修表仍不能列出全部候选。现有八项 line-edit 测试只检查 `c`/`cap` 前缀，没有核对注册集合和空前缀容量。

依据为 [apps ROADMAP §2.1](../../../crates/apps/ROADMAP.md) 已落地的命令表/二次 Tab 列候选要求、原表的 BIN_APPS+内建同步注释及[逐项审计](../poc-to-target-cutover/reviews/20261004-command-frontend.md)。本轮原51项 host 测试通过，不是这些缺失行为的修复后证据。

## What Changes

从既有 BIN_APPS 命令目录和内建分发的唯一名字来源形成完整补全集合，使 shell 候选容量覆盖该有限集合。增加注册集合、漏列名字、空前缀、唯一/多个候选的必要回归。保留现有纯前缀和 token 替换算法，不新建命令 registry、服务、堆分配或配置项。

本项已完成修复，并通过 host 回归与 shell 目标构建；验证记录见 `evidence/20261004-validation/results.json`。范围只限保留 POC shell 的命令补全，不迁移其执行链，不把静态 BIN_APPS 表扩充为正式 C5 PATH/Action lookup。

## Capabilities

`skip_specs: true`。恢复当前已声明的补全功能，不定义新 shell 语法、终端协议或正式 Namespace 查找规则。

## Impact

预计修改 `crates/apps/src/line_edit.rs`、内建名字所属的 `cmd` 模块、`src/bin/shell.rs` 的候选容量及原 host 回归。正式多 shell、trusted controller、Action launch 和并发 pipeline 仍归 [C5 shell 项目](../c5-native-shell-experience/proposal.md)，本项不改变其 handoff/apply 状态。
