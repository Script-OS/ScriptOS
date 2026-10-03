# 设计边界

完整核对 STATE_VIRTIO_READY/STATE_SIM_READY/STATE_ACTIVE/STATE_DMA_HPA 的布局、state_write64 两次u32写、rust_main clear 和 handle_switch。优先交换清零与启动参数保存的顺序；不通过缩小 clear 范围保留未知旧 owner 残留，也不在 switch 时重新读上一条 IPC payload。

源码的写入与clear范围已经精确相交。审计中的归零观察只是 source-derived reduced sequence，未执行 service_net binary 或真实 switch/device；其字段明确区分于13条 unchanged-net-rlib 观察。验收需补实际同源状态初始化回归和 retained legacy guest 的 simulated-first→virtio，用 descriptor address/QueuePFN 对照可信 GO 地址。

M1网络后置且C7需要删除旧Message/fixedPID等兼容面；若该服务在替代实施前整体删除，本项必须由可审计删除/替代证据关闭，不留下仍可构建调用的坏分支。

本轮仅立项，不实施上述修正。
