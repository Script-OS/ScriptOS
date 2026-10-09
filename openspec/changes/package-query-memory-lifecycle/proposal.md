# Package query 的可失败内存生命周期

F1 2.1.2 在 Package Ready 后提供完整验证的 record/content/provenance range。该路径需要临时 record、mapping scratch 和完整 Native objects。立项时 Package GlobalAlloc 遇到任何驱动 heap 错误会进入 fail_heap，Ready 后声明进程退出。现已交付的窄 quiescent refusal、固定 MM query end/epoch 与取消清理分支见 [tasks](tasks.md) 和 [design](design.md)；Vec::try_reserve 的 host Capacity 分支仍不能证明真实 Native 容量不足可返回 ResourceExhausted，更不能证明 provider 随后仍可服务。

原 NativeHeap 对已完成的 Failed Commit/Decommit 已有 abort_backing_change 回退点；已知容量拒绝与 pending/unknown custody 应分别处理。立项时同一内存生命周期的另一个接点是 AnonymousMemory 每次 Clock 都按固定 attempt_ticks 起新 deadline，当时 Raw query 外层 end 不会自动约束 query 引发的 MM backing 调用；固定 query end 的实施由 1.2a–1.2c 记录。

本 change 沿原 Package allocator、NativeHeap/AnonymousMemory 与唯一 MM stream，闭合 Ready 后 query 的可恢复容量拒绝、同 query 的内存 deadline 与终局收束。没有明确 quiescent 回退证据的错误仍走原失效路径。它不新建 allocator 框架、cache、service、authority 或第二个 request journal，也不把当前 SYSTEM bootstrap 调用变成普通用户启动授权。

F1 2.1.2 的内容身份/范围读取可以单独按其明确的 fatal-memory 边界验收，但本 change 保持开放，不能由 query 字节/read-count 门或 host allocator 通过替代。后续完整普通应用阶段需要实际 Native 拒绝与恢复证据。
