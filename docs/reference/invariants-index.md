# 不变量索引

> 状态：只列不变量所在权威章节，不复制语义（单一权威原则）。

| 不变量簇 | 权威位置 |
|---|---|
| 调度（trap 边界轮转、pick_next hart 中立、R1–R11、诊断行原子） | `architecture/kernel/process-thread-and-scheduling.md` §2.9 |
| 设备映射/交互输入正式不变量 | `architecture/system-model/capability-model.md` §2.4 |
| IPC 明确禁止项清单 | `architecture/kernel/ipc.md` §2.16.13 |
| pager 对抗性不变量 | `architecture/system-services/memory-service.md` §2.19.11 |
| Native runtime heap 分层、安全与 purge 不变量 | `architecture/system-services/memory-service.md` §2.19.4 / D122 |
| wait 对抗性与失败矩阵 | `architecture/kernel/process-thread-and-scheduling.md` §2.21.9 |
| terminal/focus 对抗性矩阵 | `architecture/workspace/sessions-and-switching.md` §2.22.11 |
| 熵对抗性矩阵 | `architecture/kernel/time-and-entropy.md` §2.23.7 |
| ABI 对抗性矩阵 | `architecture/kernel/faults-and-interrupts.md` §2.24.12 |
| identity/credential/workspace membership 对抗性矩阵 | `architecture/system-services/identity-and-credentials.md` §2.25.9 |
| symlink 对抗性矩阵 | `architecture/system-services/filesystem-and-namespace.md` §2.13.5 |
| 实现纪律不变量（wire/capability/内存/持久） | `openspec/dev/implementation-guidelines.md` §4–6 |
