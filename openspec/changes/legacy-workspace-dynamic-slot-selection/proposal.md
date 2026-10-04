# 动态 workspace 分配跳过保留槽

## Why

workspace 逐项审计 W17 确认 P2：纯净 NORMAL 模式只注册 ws 0，把 ws 1 留给显式 switch 的延迟 B 装配。ws_create 却从 0 开始 first-fit，找到空闲 ws 1 后直接返回 NoSpace，而不是继续选择动态范围 2..7。B 不存在或已销毁时，动态创建因此被错误阻塞。

同源隔离观察返回 err=9，allocator 仍有 29360128 bytes 空闲；注册 B 的控制组成功返回 id 2。观察执行原 workspace/allocator 源码，lifecycle 与页表依赖为 host 模型，没有执行 guest。见[逐项审计](../poc-to-target-cutover/reviews/20261003-workspace-focus-membership.md)及[实施证据](evidence/results.md)。

## What Changes

动态创建只从既有动态槽范围选择可用、未退役的 id；保留槽 0/1 的状态不参与动态容量判定。同步错误的“0/1 恒已注册”局部注释。保持既有资源耗尽与 generation 退役规则。实现和验证结果见[实施证据](evidence/results.md)。

## Capabilities

`skip_specs: true`。使用已有 W1 动态范围及当前 slot generation 规则，不新增公共规格。

## Impact

拟修改 crates/hivebase/src/workspace.rs 的局部候选范围及定向回归。无额外保留表、manager、兼容接口；不实现 WorkspaceCreatePermit、membership 或正式多 workspace focus，不改变 M1 门。
