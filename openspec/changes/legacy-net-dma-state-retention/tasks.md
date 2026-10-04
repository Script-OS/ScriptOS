## 1. 限定修正

- [x] 1.1 复核固定状态 word 布局及 32B 清零覆盖；原 write-before-clear 源码证据由审计保全。
- [x] 1.2 先清 8 个 u32 状态 word，再保存 GO HPA 的低/高 word；不新增地址副本。
- [x] 1.3 为同源状态初始化与 DMA HPA 验证加 host regression；拒绝零/未对齐/QueuePFN 越界地址。目标二进制保留原 no-op 与渠道分支。
- [x] 1.4 retained guest 的 simulated-first→virtio 首次切换及 QueuePFN 对照已在布局修复后的隔离副本实测：GO HPA `0x86000000`、RX descriptor HPA `0x86001000`、设备实际/预期 QueuePFN 均为 `0x86001`、descriptor 0 的地址为 `0x86002000`；两轮各8帧byte-exact、host echo 8帧、H/F2收口。原标准runner对临时反转顺序的channel 2断言返回1，按[证据](evidence.md)区分目标guest成功与全脚本验收。
- [x] 1.5 OpenSpec strict 与证据回填完成；不代签 NET-1 或 M1。
