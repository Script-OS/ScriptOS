# 内存保护

> 状态：**专题导航页**。本页不复制系统语义；权威内容分散于：
> - 两级硬件翻译与所有权（禁止影子页表、G 阶段 U=1、帧池）→ [`kernel/address-space-and-memory.md`](../kernel/address-space-and-memory.md) §2.10
> - 4KiB VS 页、W^X、per-AddressSpace 随机布局 → [`system-services/memory-service.md`](../system-services/memory-service.md) §2.19；决策 D93/D95/D115
> - Native runtime heap 的 page-local sharding、metadata、防递归慢路径与 purge → [`system-services/memory-service.md`](../system-services/memory-service.md) §2.19.4；决策 D122
> - 共享内存（typed BufferHandle、禁止裸地址 capability、默认禁止跨信任域 SharedMutable）→ [`kernel/ipc.md`](../kernel/ipc.md) §2.16.9
> - 实现纪律（W+NX 写窗口、seal/RELRO、stack guard）→ [`openspec/dev/implementation-guidelines.md`](../../../openspec/dev/implementation-guidelines.md) §5
