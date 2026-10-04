# legacy boot 镜像装载区与 kernel PT_LOAD/BSS 重叠

## Why

隔离 QEMU 试跑观察到 `sos-kernel` ELF 的可写 `PT_LOAD`/BSS 范围与 `run.sh` 为 `service-mm`、`service-ipc-reg` 指定的固定 HPA 相交。标准 QEMU loader 报 ROM region overlap 并退出；临时改为平铺 kernel 镜像后，kernel entry 清 BSS 又覆盖服务镜像，两个服务入口触发 illegal-instruction。主线源码的独立 release 构建现已确认相同的 ELF 范围；主线 `run.sh` 仍缺完整 boot 镜像，guest 现象只来自隔离实验，不能写成主线 guest 已复现。

## What Changes

拟建立 kernel image footprint 与静态装载 HPA 之间的单一、可验证的不相交契约。实现时需选择并协调 kernel 链接布局、BSS 初始化范围、guest 固定镜像 HPA 与 runner 装载参数；不得只通过绕开 QEMU overlap 检查掩盖运行时清零覆盖。

状态：**PROPOSED / 未修复**。具体源码事实和实验边界见 [证据](evidence.md)。

## Capabilities

`skip_specs: true`；这是现有 boot image placement 与 guest 装载边界的缺陷修复，不增加新的运行时 capability、协议或服务。

## Impact

拟涉及 `crates/sos-kernel/linker.ld`、`crates/sos-kernel/src/entry.S`、kernel 固定镜像 HPA 常量及 `crates/boot/run.sh` 装载参数。具体触碰范围和地址选择须在实现设计中由实际构建产物确认。本项不包括网络渠道、DMA 状态或 H 场景顺序；这些仍由各自 change 持有。
