# legacy boot 镜像装载区与 kernel PT_LOAD/BSS 重叠

## Why

`sos-kernel` release ELF 的可写 `PT_LOAD`/BSS 延伸到 `0x855e5030`，覆盖原先的 MM `0x85200000` 和 IPC registry `0x85400000` 装载地址。QEMU ELF loader 拒绝重叠；即使用 flat image 绕过 loader 检查，kernel entry 清 BSS 仍会覆盖服务指令。

## What Changes

将 A/B 的 MM 和 IPC registry 固定镜像迁到 allocator 尾端四个独立的 2 MiB HPA 槽；A/B 继续使用相同的两个 GPA，经各自 G-stage 映射到不同 HPA。同步更新 HiveBase 的保留记录、guest G-stage、kernel Sv39 和 process image 准入、runner loader 地址，并用真实 kernel ELF `PT_LOAD MemSiz`、BSS/stack 符号及服务 flat image 检查装载区间。linker 限定 kernel BSS 不越过前三个保留的 2 MiB 块。

状态：**已完成本项布局与 retained guest 收口**。同源原 VERIFY 及 NORMAL B 命令轮均已通过；早期 H 结果编码越界已由独立 change 修复。原扇区 2144 间歇故障的根因仍由独立块读取 change 追查，本项单次成功不代签它已消失。范围和日志见[证据](evidence.md)。

## Capabilities

`skip_specs: true`；修复现有 boot image placement，不增加运行时 capability、协议或服务。

## Impact

涉及 `crates/hivebase` 的固定镜像保留与 G-stage、`crates/sos-kernel` 的 VS 映射/准入与 linker、`crates/boot/run.sh` 装载参数，以及两个服务的地址说明。H 网络结果编码另行立项，不归本项修复。
