## Context

Building mapping validation 已对 Stack kind 的权限、Private share、population 和双 guard 做检查，也对 DownwardStack 反向要求 Stack kind；但 FullyMapped Anonymous 仍是合法通用数据 record。StartPrepare 只检查 descriptor selector 的成员与 generation；最终 `validate_layout_snapshot` 将任意 RW+NX selector 当作初始栈，导致后者绕过前一类 Stack 专属约束。

BootWired seal 已拒绝未完整 population 的 initial mapping；普通 seal 尚不知道 descriptor 最终选择的 stack，因此不能把 generic mapping shape gate 当成 initial thread plan 已经正确的证明。共享 final gate 是当前普通和 boot 启动解释的同一机制 owner。

## Goals / Non-Goals

发布 Live 前证明 selector 属于 exact Stack，并符合该 pager 的初始 population 与永久双 guard；保留普通数据/TLS、代码映射和现有资源/计费身份。此项不实现 User producer、stack-growth pager、SMP、装配或 D90，不新增栈状态表或新的初始化窗口。

## Decisions

1. 共享 initial execution validation 在权限/SP/PTE 之前核对所选 record 的 `binding.kind == Stack`，不得通过“RW+NX 正好可当栈”或 descriptor 自报角色放行。
2. 所选 Stack 的双 guard 均至少一页且原规则要求对齐、永不映射；ServicePager 对应 DownwardStack，BootWired 对应 FullyMapped。普通 fully committed 栈用既有 DownwardStack、committed_size=size 表达，不保留模糊 fallback。合法 Stack 的 exact ownership/security/charge 与 seal 不另行重推导。
3. 初始 SP 仍位于合法 InitialCommittedRange，16字节对齐；guard/uncommitted、MappingRecord/PTE 双向一致性、StartupData、TLS、W^X 与同代重验继续使用原机制。Prepare 若增加早期诊断，不能替代 final gate 自查或引入另一套规则。
4. 定位到有效 Prepared permit 后的真实 layout 失效沿原 terminal abort：恢复 Move exact source、release Delegate、unpin、归还 staged budget与 launch reservation，保留 StartFailed/D90。首个 publication effect 后不增加可失败校验；Consumed replay不重新造启动。

## Risks / Trade-offs

两项观察断言当前被接受的错误布局，不能直接合入作正确性回归。第一项仅改 descriptor selector，第二项通过受控 test sealer 重算 digest；二者都使用真实 host VM/布局机制及 NoopPublication/FakeObjects，不证明完整 production scheduler/VU 或普通用户可达。修复回归应覆盖拒绝与 rollback 的真实状态，以及合法普通部分/全部 commitment 和 BootWired 栈，不扩成无关布局重构。

## 实施核对（2026-10-04）

共享 `validate_layout_snapshot` 在初始 SP 检查前核对所选 record 的 Stack kind、RW+NX、双 guard 与 pager/population 配对。仍由原 `initial_mapped_range` 和全树 PTE 校验判断 commitment、未映射区及 guard 页；不增加第二份栈权威。两项原错误布局现在沿普通 StartCommit 的 terminal abort 路径被拒绝；受控 FakePublication 确认 launch reservation 撤下，HandleTable 确认 Move、Delegate、pin 和 staged budget 回滚。合法普通部分/全部 commitment 与 BootWired FullyMapped 路径保持通过。执行层级和 guest 限制见 [evidence](evidence.md)。
