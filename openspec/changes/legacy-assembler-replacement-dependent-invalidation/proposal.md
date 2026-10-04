# 保留装配器替换 provider 时撤出失效消费者

## Why

已有旧效应撤销修复在覆盖条目前注销旧 provider 键，但 `reconcile` 的替换分支只清理和重装该条目。A→B→C 的有效旧图中，A 换掉 B 依赖的键或新包装配失败后，B/C 的包 revision 不变而被跳过；它们继续 active、保留 used 绑定并提供自身键。增量装配的活跃键与同图冷装配不同，违背 D40 的存活绑定、受影响子图和冷启动收敛约束。

这是独立 P2，见[当前源码逐项复审](../poc-to-target-cutover/reviews/20261004-assembler-replacement-consumers.md)。旧装配器的替换分支现已修复，验证范围见[实施证据](evidence.md)。原观察限定保留 VERIFY/F1 核心，不代表 NORMAL、正式 AssemblyRevision 或普通 `/app`、`/deps` 实际运行失败。

## What Changes

在旧 provider 效应失效前，由原条目表固定受影响消费者的依赖闭包；先停止失效消费者提供并撤其绑定，再撤旧 provider 效应。按新图处理受影响子图，缺失依赖的条目不得继续 active；无关条目仍可跳过。明确区分本次图更新与同 revision 的失败条目自动重试。

## Capabilities

`skip_specs: true`。补齐已有 D40 不变量，不建立第二张持久图、服务、owner 或 ABI。D71 的 typed consumer-specific bindings 仍是目标架构；本项不把平面键恢复为目标接口。

## Impact

限定 `service_assembler.rs::reconcile` 替换分支与原有限表的撤出/重装接点。原替换效应撤销和传递移除项目保持其已完成范围；跨 entry 重名键准入归独立项目。若 C7 直接删除旧消费者，可凭删除及正式替代路径证据关闭本债务，不能以 host fixture 代签普通启动。
