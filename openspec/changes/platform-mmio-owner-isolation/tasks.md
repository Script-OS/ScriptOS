## 1. 原 owner 内修复（PROPOSED；未实施）

- [ ] 1.1 核对 D121 rounded-page 契约与 inventory/device/FrameLedger owner 边界。
- [ ] 1.2 统一检查设备页与 enabled RAM、reserved 和其他资源 owner 的相交，冲突拒绝授予。
- [ ] 1.3 回归 UART/virtio 在 RAM、仅 rounded 页重叠、reserved 页、其他 MMIO 同页和正常 disjoint 场景。
- [ ] 1.4 用真实纯 ledger 与 exact source projection 核对 allocation 不相交，并核 frozen device admission；清理缓存。
- [ ] 1.5 回填 strict 与实际验证边界；不把 host 观察升级为 guest/MMIO/QEMU 启动证明。
