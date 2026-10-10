## Target invariant

沿既有 DegradedNoEntropy 本地内存可用性、D130 fault authority 与原 transaction 契约设计。删除一个 preflight 检查不能兑现目标，也不能改变 secure FaultReply 的认证。

## Current implementation evidence

2026-10-10 reviewer v180 的公开源码复核指出以下独立检查。行号用于定位本次窗口，实施前仍需完整核对调用者及终态：

| 路径 | 当前检查与效果 |
| --- | --- |
| `fault.rs:9060` | anonymous Reserve 最前 preflight 的 armed key 门，拒绝保持无effects。 |
| `production_runtime.rs:4336` → `boot_runtime.rs:2938` → `fault.rs:9483` | HS Reserve Committed 后的 view publication 再次要求 armed key。 |
| `fault.rs:9492` → `fault.rs:8880` | BootWired publication 的 boot pager activation 也要求 key。commit（8988）把 AddressSpace route 切到 ServicePager 并使 thread dispatchable。 |
| `fault.rs:8681`、`fault.rs:10439` | 普通 ServicePager 初始 publication、后续 thread binding 的 key 门。 |
| `fault.rs:9598`、`fault.rs:9636` | prepared view token/current set digest 使用 owner、mode、epoch、hash 与空slot检查，本身不直接使用 key bytes。 |
| `fault.rs:9355`、`fault.rs:9133`、`fault.rs:9376` | anonymous Abort 和 live/frozen cleanup 没有直接 key 门，但依赖原 exact retained view、fault集合和HS终态。 |
| `fault.rs:10858`、`fault.rs:10977`、`fault.rs:11126` | FaultReply 创建、认证与回复真正使用 secret MAC key；必须保留原授权与认证语义。 |

## Migration debt

1.1/1.2 仍开放：尚未完成全部 D130、普通 Start、publication/dispatch 与清理不变量审计，尚无完整 keyless 本地内存设计或 degraded Guest 验收。这里记录影响范围，不能据“某 token 不直接使用 key”推定其发布后可安全处理 fault。

Pending Yield 与消费侧测试修复分别提交；本 change 不能顺手修改这些路径或以可进展 Entropy 的成功启动代签永久无熵情形。
