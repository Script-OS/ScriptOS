## 1. 限定修正（PROPOSED；未实施）

- [ ] 1.1 复核原状态布局和清零覆盖范围，保全当前 write-before-clear 源码证据。
- [ ] 1.2 先清残留再保存 GO 参数，保证 flags 初始化与 exact DMA 地址均正确；不新增地址副本。
- [ ] 1.3 增加 simulated-first、virtio-first、同渠道no-op及保留参数回归，拒绝零/不适用地址。
- [ ] 1.4 执行 retained legacy 分支实际首次切换验证并区分 host/model 与 guest 证据，清理专属缓存。
- [ ] 1.5 完成 OpenSpec strict 与回填；若删除该服务，改由 exact removal 证据关闭，不代签 NET-1 或 M1。
