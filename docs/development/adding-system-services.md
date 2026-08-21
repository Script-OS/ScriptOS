# 新增系统服务

> 状态：**索引槽位（内容待建）**。相关约束：
> - 服务职责边界表（谁持有什么权威/不持有什么）→ [`architecture/foundations/authority-and-trust.md`](../architecture/foundations/authority-and-trust.md) §2.11.1
> - 普通 provider 发布 endpoint 的流程 → [`architecture/kernel/ipc.md`](../architecture/kernel/ipc.md) §2.16.3
> - root 服务必须进入 BootServiceSet 的约束 → [`architecture/system-services/process-manager.md`](../architecture/system-services/process-manager.md) §2.15.1
> - 持久状态纪律（CAS/journal/幂等 operation id、单一提交权威）→ [`implementation-guidelines.md`](implementation-guidelines.md) §6

