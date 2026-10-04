## Context

WaitCore 是 source sequence、readiness、registration 与单赢家 WaitResult 的唯一机制 owner；对象 authority 持有 typed operation 状态及关闭资源。Terminal 已用 MAX 编码，不需要新增 Terminal 布尔真值或 provider 私有 sequence。

修复前 `publish_readiness_exact` 已拒绝提交 MAX，但 generic publish 和 batch 不一致；batch 的初次预演和 prepared-freeze 后重验又分别计算普通 next sequence。`consume_readiness_exact` 只比较当前 sequence/level，没有区分普通 level 与 Terminal。合法 Terminal 发布后 ACK 就能复现第二处，不依赖第一处。

## Goals / Non-Goals

让所有 ordinary publication 在进入保留值以前零副作用失败，普通 ACK 不能改变已经存在的 Terminal；合法 Terminal 的 exact retry、单次 wake、detach、destroy/generation 顺序保持既有契约。此项不实现普通 WaitMany/SMP、用户启动、持久 Audit、源耗尽后的服务恢复策略或新的公共错误码。

## Decisions

1. 普通发布仍允许 `MAX-2 -> MAX-1`；当 next sequence 为 MAX 或不可表示时，在任何 source/wait/registration 变更前返回既有耗尽错误。generic preflight、直接发布、普通 batch 与 freeze 后 batch 重验须使用一致的边界。若提取一个纯 next-sequence helper，须仅为消除这些分支的规则重复，不引入新 authority。
2. exact 外部普通发布保留既有 MAX 拒绝语义；typed Device claim/ACK 和 AuditStream Drain 仍先通过自己的状态检查。所有调用者核对后，ordinary exact consumption 必须在 MAX 时零副作用拒绝，而不是清 level 或把 Terminal 转回 Live。采用现有 `KernelStatus`，实施前核对其既有调用约定，不为内部边界升版 ABI。
3. ordinary 耗尽拒绝不能制造 WakeBatch、改变 WaitResult 或 detach；对象的合法 typed Terminal 路径随后仍可推进至 `(MAX, TerminalLevel)`。禁止把 ordinary readiness 恰好等于某个 Terminal bit 当作 Terminal 证明。
4. 已合法终态的同 level retry 只观察原 snapshot，不重复 wake；不同 level 继续拒绝，external resource close 与 D90 记录完成后才可销毁 source/generation。本项不改 terminal commit 的联合事务顺序。

## Risks / Trade-offs

host 复现的普通 MAX 边界通过 tests 模块直接播种 source slot，并不代表正常 provider 已执行约 2^64 次事件。ACK 复现直接调用 kernel-internal helper；真实 Device ACK 要求 Armed 与 exact pending claim，当前未证明这条外层路径能 ACK Terminal。回归应验证机制边界，不能据此新增 guest 授权旁路或扩大 C4/C5 验收结论。

审计补丁中的两个测试断言错误现状，**不能直接合入当成正确性回归**。本次已改为期望拒绝及完整前后快照相等，覆盖合法最后一个普通事件、普通 batch、freeze 后重验、exact 外部发布、Terminal retry/destroy 与单赢家 wake；没有复制完整 scheduler 状态机。结果见 [验证记录](evidence/results.md)。
