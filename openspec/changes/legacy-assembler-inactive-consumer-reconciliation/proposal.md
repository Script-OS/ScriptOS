# 显式图更新中恢复仍被需要的 inactive 消费者

## Why

旧装配器已完成 revision 替换时的消费者失效修复（37c7571b）。但 `reconcile` 先执行条目移除，`remove_entry` 将下游标记为 inactive 并清掉存活绑定；后续替换闭包只能看到余下的旧绑定，同 revision 的 inactive 条目便被当作未动条目跳过。

当前源码宿主观察确认三种合法更新都有同一缺口：将 provider 移到新 entry、将其键交给另一个 revision 已改变的 entry，以及移除后在后一次显式更新中重新加入原 provider。新图按 provider→consumer 顺序排列、键不重复且包内容可读，增量结果仍只提供 A；同图冷装配提供 A/B/C。B/C 的状态是 inactive 而不是 failed，不能用 L-Raise 的不自动重试规则解释。见[逐项报告](../poc-to-target-cutover/reviews/20261004-assembler-inactive-consumers.md)。

## What Changes

在显式图更新中识别仍被新图需要、且依赖可由新图满足的 inactive 消费者，纳入受影响子图处理。覆盖同一更新中的移除与 provider 交接，以及多次更新中的 provider 返回；保持消费者先撤、provider 后回收和无关活跃条目真实跳过。failed revision 不自动重试的既有规则继续保留。

## Capabilities

`skip_specs: true`。补齐已有 D40 的受影响子图和冷启动收敛约束；复用固定四条目表、原 descriptor 和 inactive/failed 状态，不增持久图、owner、后台重试或调度服务。

## Impact

限定保留 VERIFY/F1 核心的 `reconcile` 接点及定向回归。原传递撤出、revision 替换失效和键准入项目保持其已完成范围；本项实施结果见[证据](evidence.md)。本项不修改正式 typed AssemblyRevision 契约，也不由宿主结果代签普通登录、shell、`/app`、`/deps` 或真实 guest 启动。
