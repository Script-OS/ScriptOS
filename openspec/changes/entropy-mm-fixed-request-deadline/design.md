## 不变量

一次 `call_mm_until_terminal(request)` 只取得一个 `AbsoluteDeadline`，其 ClockEpoch 与 ticks 在所有 attempt 中相同。request id 仍为调用者原先构造的 id；bootstrap source window 使用 request 1。

只把 deadline 的取得移出 closure。`retry_root_request` 的四次上限、只在前面三次未完成后 Yield、`Pending/Cancelled/DeadlineExceeded/ClockEpochMismatch` 分类与 SourceWindow 耗尽路径保持。Clock checked-add 溢出在 Invoke 前走原 Clock 失败路径。旧 epoch 不换成新 epoch 重试，只能在原有限次数内被拒绝。

`call_mm_once`、`take_invocation_result` 与 cancel/reap/close 未修改。reap 为关闭已拥有的 Invocation 使用既有单独 deadline，不是新 MM logical request 的延长；本项不改其协议。

## 验证边界

完整前后源码只有一个函数改变，prefix/suffix 与下游 cleanup 相等。Host 使用已接受、未包含 Entropy bin 的原库测试工件，执行第四次成功、耗尽无第五次/末次 Yield、fatal 立即返回三个控制；它们不冒充 Native caller 的 Host 执行。

当前 Entropy 源码以原 producer argv、feature、linker 和预算生成新的 RV64 linked ELF；再执行原完整 Entry/ABI/ELF/stack gate，只替换输出与实际 ELF 路径。没有新增仅供测试的生产抽象。完整 compiler payload 在证据区按 SHA/size/mode 保留后清理专属 target。

## 其它债务

`rng-reply-loss-sequence-gap` 持有首批回复未观察后的序列契约。`degraded-no-entropy-local-memory-contract` 持有 key 未 arm 时的本地内存契约。本项不证明 Guest 因果或这些债务已解决。
