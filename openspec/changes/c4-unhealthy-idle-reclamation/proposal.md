# C4 Unhealthy idle reclamation

## Why

十一根全部 Ready 后 assembler 通过原 ProcessExitDeclare 退出。原 guest 在 300 秒预算内没有完成整代回收；后续只读观察证明其 D90 已提交、first cause 是 root 10 RootLost，但 PM 仍 Waiting 在 spec_count=0 的 SleepUntil，deadline=101114472090，PM TerminationFact 尚为空。所有 current tuple 已清零，kernel 进入 resumable idle，而原整代 D90 dispatcher 要求先取得 PM barrier。

早于最后一根 StartCommit 的死亡会唤醒 PM 的未发布 permit，不能覆盖这一状态。C4 tasks 5.8 的整代终止要求因此未满足。输入、RC=124 的失败轮和 RC=1 的明确非完成诊断都保留在 target/c4-audit-20261002/exit-assembler-qemu-01 与 target/c4-audit-20261003/exit-assembler-diagnostic-02/03。

## What Changes

在已验证的 kernel inactive/Unhealthy 调度边界推进现有 PM D90 barrier，再由原 kernel-only dispatcher 完成剩余根、IPC/device/runtime、D130 和 final wave。PM 终止使用原 Kernel/Killed 事实；根失效 first cause 保持不变。不得依赖 PM 的 SleepUntil、普通调用或 Audit 消费继续推进。

## Impact

仅本 C4 回收切片：formal_runtime、production_runtime 与既有 boot ledger/PM D90 接口和相关测试。复用原预留、WaitCore 和闭包，不增加公开 operation、owner、队列、运行期测试 mode 或时间窗口。C5、持久 Audit/self-accounting 与 ordinary owner gate 继续独立。
