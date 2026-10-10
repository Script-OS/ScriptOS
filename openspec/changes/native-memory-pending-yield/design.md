## Target invariant

anonymous-memory client 只有一个串行请求流。Pending 不能推进 request ID，Close 不能证明 provider effect 回滚。明确 Pending 重试使用既有 Yield 给调度器一次选择其他 Ready 线程的机会；Yield 不保证指定 peer 运行或取得 CryptoReady。

## Current implementation evidence

原 Close 成功后直接 Clock。Native57 公开 ABI 诊断绑定同一请求、原 MM syscall words 与 120B descriptor：13 次 provider Pending Take；25 次原 key-unarmed 分支；12 次同 Reply capability 的 Pending ReplyCommit 返回，最后一次返回未观测。严格重启仍 FAIL。Entropy key-install handler 入口在该观测窗口没有事件；不能泛化为所有 op5 尝试或没有调度。

## Decisions

1. 用内部 ClosePending/Yield phase 表达路径，禁止把所有 `reply=None` 当成明确 Pending。
2. 必须先精确 Close 成功，再 Yield。Close 拒绝保留原 handle；Yield kernel 拒绝保留 Yield，不能跨到 Clock/Start；noncanonical syscall result 继续 Poisoned。
3. 每 poll 至多一个 TrapCall。Yield 成功后原 Clock 重新验证 outer deadline/epoch，再决定下一次同请求 Start；不重置 outer end/query guard 或 high-water。
4. Unavailable、transport error、malformed reply 和 TakeResult WouldBlock 不增加此 Yield。definitive reply 仍只执行原 Close。
5. 64 次业务 poll 到界时，Pending 的 ClosePending/Yield 不适用 definitive terminal Close allowance。诊断 last_phase 的 ClosePending 保持7，Yield为8。

## Migration debt

无熵降级模式的本地内存可用性与 fault key gate 冲突另立项；本 change 不修改 key gate。C5 同盘重启仍必须用新签名产物实际验证，不能用本状态机测试或旧盘头相等代签。
