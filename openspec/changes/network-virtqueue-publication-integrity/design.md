# 设计边界

[VirtIO 1.2 §2.7.10/§2.7.13](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)分别规定 notification suppression 与 descriptor/entry→idx→notification。当前 features 写0，因此不能以未实现的 event-index 消去 RX notification。初次 refill 的 kick 不能替代后续回收的通知；可使用现有窄 helper，避免在纯算法和服务层各保存一份独立发布状态。

实现前核对 init/setup_queue/refill、TX enqueue/reap/send 和 RX reap/recv/poll 全链。发布屏障在 idx 之前，device-written idx 的新值确认后再建立 payload 读取顺序；MMIO 通知还必须覆盖目标 CPU 的 memory→I/O 集合，volatile 或普通原子 fence 不自动代签。具体 RV64 实现由 target lowering 和完整调用点收敛，不把仅 host 顺序当硬件证据。

本轮没有编译 RV64 lowering、运行 QEMU 或观测真实乱序/第129包停顿。源码顺序与 host 缺通知观察确认机械缺口；修复验收必须分开源码、目标指令、严格 mock 及实际连续收发。RX completion 合法性和 TX unknown custody 由独立项目负责，不在本项重写全部驱动。

本轮仅立项，不实施上述修正。
