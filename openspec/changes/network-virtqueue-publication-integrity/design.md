# 设计边界

[VirtIO 1.2 §2.7.10/§2.7.13](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)分别规定 notification suppression 与 descriptor/entry→idx→notification。当前 features 写0，因此不能以未实现的 event-index 消去 RX notification。初次 refill 的 kick 不能替代后续回收的通知；可使用现有窄 helper，避免在纯算法和服务层各保存一份独立发布状态。

实现前核对 init/setup_queue/refill、TX enqueue/reap/send 和 RX reap/recv/poll 全链。发布屏障在 idx 之前，device-written idx 的新值确认后再建立 payload 读取顺序；MMIO 通知还必须覆盖目标 CPU 的 memory→I/O 集合，volatile 或普通原子 fence 不自动代签。具体 RV64 实现由 target lowering 和完整调用点收敛，不把仅 host 顺序当硬件证据。

实现使用四个局部屏障：`fence w,w` 位于 descriptor/entry 与 avail.idx 之间；`fence r,r` 位于新 used.idx 与 completion metadata/payload 之间；`fence w,r` 位于 avail.idx 与 used.flags 观察之间；`fence rw,o` 位于 DMA 发布及 flags 观察与 MMIO QueueNotify 之间。RX 初次 refill 在 DRIVER_OK 读回后通知，后续成功 recv 重填时按 used.flags bit 0 决定通知；无完成或重填失败不通知。QueuePFN 发布前先清队列环头。

RV64 release 反汇编和 host MMIO sentinel mock 已分别验证目标屏障指令及队列通知行为；由于独立的 boot image HPA overlap，当前没有主线 QEMU guest 连续收发证据，不宣称真实设备乱序或第129包已在 guest 验证。RX completion 合法性和 TX unknown custody 由独立项目负责，不在本项重写全部驱动。

RISC-V `FENCE` 的 memory→device output 分类依据 [RISC-V Unprivileged ISA §1.1.7](https://docs.riscv.org/reference/isa/unpriv/rv32.html)；split virtqueue 的 idx 前屏障和无 event-index 的 used.flags 通知规则依据 [VirtIO 1.2 §2.7.10/§2.7.13](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)。
