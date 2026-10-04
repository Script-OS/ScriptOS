# 设计边界

exact DTB byte window 继续是硬件事实，rounded mapping window 是授予粒度。不能只比较其他 MMIO 节点；必须与同份 inventory 的其他 ownership 域及实际保留账本规则对账，禁止 RAM 同时作为 free frame 与 driver MMIO 页。

处理重叠 reserved 来源时，不把正常同一 RAM 内保留关系误当两个独立错误 owner；但任何 driver 页覆盖该 RAM/firmware 保留事实都不能通过。checked 向上取整、不同 node、disabled status 和相邻边界保持明确。禁止事后静默删 RAM、猜测 MMIO aperture 或从固定 region 例外推导授权。纯观察只处理 value records，未执行真实 MMIO、PTE/CSR、guest grant 或访问。

实现位于 `PlatformInventory::validate`：对 enabled UART/virtio 的每个 exact MMIO range 计算 checked 4KiB rounded window，再与 enabled RAM、ReservedRam、FirmwareReservation 及其他节点的 MMIO range 比较；任何相交均返回既有 `MmioIsolationConflict`。同一节点内的 range 仍属于同一 owner，disabled range 不参与。memreserve 与 reserved-memory 在 RAM 内重合属于正常事实，但设备页触及任一保留事实仍拒绝。检查在 inventory 返回前完成，因此 device adoption 和 FrameLedger 均只接收通过准入的同一份事实；无需更改 ledger 算法或发布路径。

测试保持 parser host-pure，另以原 FrameLedger source 验证 RAM-only 账本的既定行为。它不执行 `frames::init`、真实设备 adoption、MMIO、PTE/CSR 或 guest grant。
