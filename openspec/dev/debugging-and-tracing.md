# 调试与追踪

> 状态：**手册入口（正文待建）**。现有权威内容：
> - 诊断行原子性（record 级锁、决策 hart 独占、panic owner 选举）→ [`architecture/kernel/process-thread-and-scheduling.md`](../../docs/architecture/kernel/process-thread-and-scheduling.md) §2.9（R4/R7/D59）
> - 结构化错误与审计（不吞错误、必要记录不静默丢弃）→ [`architecture/kernel/ipc.md`](../../docs/architecture/kernel/ipc.md) §2.16.12
> - 失败可观察性（低置信度/空结果/部分结果必须结构化）→ [`implementation-guidelines.md`](implementation-guidelines.md) §7

