## 1. 原 owner 内修复（已实施并验证）

- [x] 1.1 核对 D121 rounded-page 契约与 inventory/device/FrameLedger owner 边界。
- [x] 1.2 统一检查设备页与 enabled RAM、reserved 和其他资源 owner 的相交，冲突拒绝授予。
- [x] 1.3 回归 UART/virtio 在 RAM、仅 rounded 页重叠、reserved 页、其他 MMIO 同页和正常 disjoint 场景。
- [x] 1.4 用原纯 ledger source 与 `frames::init` 的两段 RAM/五项 legacy reservations 值投影核对 allocation owner，并核 parser/device-consumer admission seam；清理缓存。
- [x] 1.5 回填 strict 与实际验证边界；不把 host 观察升级为 guest/MMIO/QEMU 启动证明。
