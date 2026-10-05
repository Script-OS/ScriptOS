# 架构债务计数结果完整性

> 状态：已实施；修复后结果与真实剩余债务见[独立复验](evidence/final-count-result/README.md)。

## Why

P0-C 要求 default 禁止计数增加、`--expect-zero` 拒绝任何非零债务。扫描错误传播和观测范围两项已分别完成，但当前 checker 的计数阶段仍使用 `printf | wc -l | tr -d ' '`：`wc` 失败会被最后成功的 `tr` 掩盖，空计数进入条件比较后也没有拒绝路径。

冻结 `3fd95724` 的原脚本和原 baseline，以真实 rg 扫描唯一 `ProcessContext` fixture：正常计数时 current=1/limit=0，两种模式均 RC1；注入返回2且输出为空或0的 wc，两种模式共四次均 RC0，`--expect-zero` 仍打印 `architecture debt is zero`。这确认了独立 P2，完整输入与8次实际执行见[审计报告](../poc-to-target-cutover/reviews/20261005-architecture-debt-count-result.md)及[原始收据](evidence/original-count-result/README.md)。它不证明当前工作树真实 wc 故障，也不解释实际债务超限。

## What Changes

在既有 checker 内保证：计数操作成功且结果是可用于既有阈值比较的完整非负整数，才允许判断 REGRESSION/CLEARED/DEBT。计数失败或结果无效必须以可定位的类别、计数阶段诊断和非零退出拒绝，不能把空值或错误输出归零，不能打印整体通过/归零结语。正常无匹配、有匹配、default/expect-zero/details 与既有 rg/分类错误拒绝保持。

## Capabilities

`skip_specs: true`；落实既有 P0-C/C6/C7 门，无新运行时对象、capability、服务或替代扫描器。已有扫描错误项目的完成收据仍只证明原 rg 阶段，不回写为本次计数修复。

## Impact

实施范围为 `crates/boot/check-architecture-debt.sh`、必要的外部宿主对照与本 change 收据。不修改12类 pattern、扫描 scope、分类规则、baseline、profile、正式 ABI 或启动链。当前真实债务仍须如实拒绝，formal profile、新盘/重启、双 VM 签名 source、登录/shell/app-deps 沿原项目推进。
