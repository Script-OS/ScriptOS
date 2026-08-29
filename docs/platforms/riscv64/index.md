# riscv64 平台约束

> 状态：**手册入口（正文待建）**。已确认平台事实分散于：
> - 硬件两级翻译（satp/hgatp/CSR/异常号/G 阶段 U=1）→ [`architecture/kernel/address-space-and-memory.md`](../../architecture/kernel/address-space-and-memory.md) §2.10
> - 多 hart 规则 R1–R11 与 trap 边界不变量 → [`architecture/kernel/process-thread-and-scheduling.md`](../../architecture/kernel/process-thread-and-scheduling.md) §2.9
> - RV64 trap frame 与 domain 切换 → [`interfaces/kernel-abi/native-abi-v4.1.md`](../../interfaces/kernel-abi/native-abi-v4.1.md) §2
> - medeleg/mideleg 归属（QEMU 实测）→ [`decisions/index.md`](../../decisions/index.md) D28/D30
> - QEMU `virt` 的 DTB 资源全集、容量权威与 M1 资源矩阵 →
>   [`../qemu/index.md`](../qemu/index.md) / D121
