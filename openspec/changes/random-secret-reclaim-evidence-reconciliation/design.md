## Context

规范要求与其尾部旧实施状态应分别理解。`lifecycle.rs` 的 `DetachedAwaitingScrub`、`next_resident_scrub_request`、`commit_resident_scrub` 和完整 detached closure preflight 已存在；`production_runtime.rs:5440` 的 generation owner 调用 `boot.scrub_resident_backing` 并消费 typed receipt。源码与本轮 host core tests不代替实际 backing 清零运行。

## Goals / Non-Goals

同步一个无日期的旧状态投影，不改变 SystemSecret 或 generic 回收要求。不改 Rust、ABI、预算、resident/page allocator、scrub 顺序与 receipt，没有 Entropy 私有旁路。

## Decisions

1. 当前 evidence 段区分 typed 机制、受限正式接线、原 C4 root 故障/整代回收证据，以及本轮未执行的 guest/物理 scrub。
2. 使用原生命周期与 C4 evidence owner 的引用，不另建一份回收状态 authority，不把函数存在性写成全面执行证明。
3. 当前受限根服务完成前置，不等于普通用户、全部 pager replacement、SMP 或真实硬件持久性门完成；失败 quarantine 与不可复用要求保留。

## Risks / Trade-offs

把“旧缺失已接线”扩写为“所有 secret 回收都已验证”会丢失证据边界。仅修正这一段，独立机制缺陷及其它旧状态由各自 change 处理。
