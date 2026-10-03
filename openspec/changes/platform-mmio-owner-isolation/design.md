# 设计边界

exact DTB byte window 继续是硬件事实，rounded mapping window 是授予粒度。不能只比较其他 MMIO 节点；必须与同份 inventory 的其他 ownership 域及实际保留账本规则对账，禁止 RAM 同时作为 free frame 与 driver MMIO 页。

处理重叠 reserved 来源时，不把正常同一 RAM 内保留关系误当两个独立错误 owner；但任何 driver 页覆盖该 RAM/firmware 保留事实都不能通过。checked 向上取整、不同 node、disabled status 和相邻边界保持明确。禁止事后静默删 RAM、猜测 MMIO aperture 或从固定 region 例外推导授权。纯观察只处理 value records，未执行真实 MMIO、PTE/CSR、guest grant 或访问。

实现前按当前周边代码再次复核；本审计只交付设计和 tasks，不改 OS 实现，也不开放 C5 apply。
