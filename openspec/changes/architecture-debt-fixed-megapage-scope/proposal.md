# 固定用户大页债务与宿主测试数值的分类边界

## Why

固定 `9363f2e1` 的原债务门实际报告三项回归：PID/Message `808/800`、fixed_megapage `237/236`、raw HPA/GPA `624/610`。F1 的完整正式日志早已包含三项；先前实施与审计摘要漏记中间项，不能将它归因于后续 D90 修复。

`fixed_megapage` 的职责是观测“固定 2MiB 用户映射原语或布局”，原 pattern 却仅凭 `0x20_0000` 将两份宿主测试计入：`platform.rs:2768` 的 DTB 相邻 RAM union/reservation fixture，以及 `native_deployment_realms.rs:329` 的 checked NativeLoadPlan host placement。前者不安装用户映射；后者按真实 ELF segment alignment/overlap 检查所给 bases，不要求 2MiB 用户页。逐项依据及固定输入见[独立审计](../poc-to-target-cutover/reviews/20261006-debt-regression-delta-review.md)。确认等级 P2，实施验收待独立固定提交。

## What Changes

在原 checker 内落实这两类已确认 fixture 与固定用户映射的区别，保留真正的 MEGAPAGE、map_block/unmap_block、旧用户布局和 loader 消费。按原 P0-C“允许显式标记的历史 fixture”及 C7 内部物理 extent 保留边界修正观测，不跳过整个 tests、kernel、HiveBase 或 packaging 目录，不改产品测试里的数值来避开 pattern。

同一最终规则同时投影初始 `4315d58e` 与当前完整输入，验证真例和误分类反例以及扫描/计数错误拒绝。未修改规则时当前仍是 RC1；只从原命中去除这两条的审计投影为初始236、当前235，不是已执行的新 checker 收据。其余 PID/Message 和裸地址债务不由本项消除。

## Capabilities

`skip_specs: true`；对齐既有 P0-C/C6/C7 分类职责，不新增 runtime、ABI、解析服务、配置实体或另一份债务账本。

## Impact

限原 `crates/boot/check-architecture-debt.sh` 的相关观测、外部宿主验证和本项证据。baseline 禁止上调；若范围修正也减少初始命中，只能按同规则初始投影下调。原其它类别、expect-zero 与错误传播保留。独立于已完成的宿主 PID/否定说明分类、扫描错误传播、计数完整性、D90 及 profile 同步。正式启动、登录、shell、`/app`、`/deps` 继续沿原项目验收。
