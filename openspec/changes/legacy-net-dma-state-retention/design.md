# 设计边界

完整核对 STATE_VIRTIO_READY/STATE_SIM_READY/STATE_ACTIVE/STATE_DMA_HPA 的布局、state_write64 两次u32写、rust_main clear 和 handle_switch。优先交换清零与启动参数保存的顺序；不通过缩小 clear 范围保留未知旧 owner 残留，也不在 switch 时重新读上一条 IPC payload。

源码的写入与clear范围已经精确相交。审计中的归零观察只是 source-derived reduced sequence，未执行 service_net binary 或真实 switch/device；其字段明确区分于13条 unchanged-net-rlib 观察。验收需补实际同源状态初始化回归和 retained legacy guest 的 simulated-first→virtio，用 descriptor address/QueuePFN 对照可信 GO 地址。

M1网络后置且C7需要删除旧Message/fixedPID等兼容面；若该服务在替代实施前整体删除，本项必须由可审计删除/替代证据关闭，不留下仍可构建调用的坏分支。

修正使用原固定状态区：清零 8 个 u32 word 后再写 DMA HPA 的低/高 word，状态 flags 与地址不互相覆盖。不新增第二份地址副本。virtio 构造前校验 DMA HPA 非零、页对齐、DMA 区间不溢出且 RX QueuePFN 可由 u32 表示；错误 switch 回复 `ERR_DEVICE`，不准备队列。

验证层级需区分：同源初始化/地址 helper 由 host 回归覆盖；service-net RISC-V release 构建覆盖目标架构编译；guest 必须经 descriptor 地址或 QueuePFN 与 GO HPA 对照才能证明真实设备路径。标准 H guest 是 virtio-first→simulated，`demo net` 是 simulated-first 后直接 shutdown；两者都不覆盖目标反向切换。布局修复后，在隔离副本临时反转 H 两轮并读取真实设备 QueuePFN，保留产品 PM/runner 原有顺序。
