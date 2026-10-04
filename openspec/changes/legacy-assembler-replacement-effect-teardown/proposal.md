# 保留装配器替换条目前撤销旧注册效应

## Why

旧F1 `reconcile`更新已有条目的包revision后直接`re_attach`；`load_pkg`把旧p键/注册标记清空，但此前未注销旧provider键。新包换p键时，旧注册遗留；新包依赖失败时，L-Raise只能注销新p键，旧键在条目随后被移除后仍存在。有效图/包描述符的宿主观察得到增量键集合与从零装配不同，见[逐项报告](../poc-to-target-cutover/reviews/20261004-legacy-assembler-reconciliation.md)。

这是限定旧VERIFY/F1增量核心的P2，不是当前固定F1脚本失败或正式C5普通启动故障；NORMAL分支不运行该reconciliation。本 change 已完成保留核心的旧效应撤销，范围和验证见[evidence](evidence.md)。

## What Changes

在原条目owner内按旧p键/注册记录先撤绑定和注册，再覆盖记录并建立新条目；成功、失败和最终移除均不得遗留旧键。撤销失败时停在旧revision和旧注册记录，不发布完成。保持相同revision不自动重试、原容量和未受影响条目的边界。

## Capabilities

`skip_specs: true`，修复原D40 effect撤销不变量，不新增registry、owner、服务或ABI。

## Impact

限定`service_assembler.rs`已有条目替换、失败回滚和原provider注册接口。传递撤出归独立项目；IPC借用沿原项目；不改realm、SYSTEM授权、formal AssemblyRevision、普通launch或运行期`/app`、`/deps`。本次不重建旧POC。
