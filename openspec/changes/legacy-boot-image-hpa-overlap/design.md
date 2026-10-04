# 设计边界

正式 release kernel ELF 的三个 `PT_LOAD` 从 `0x85000000` 起，最高段延伸到 `0x855e5030`。`_bss_start=0x850af000`，`_bss_end=_stack_top=0x855e5030`；entry 在运行时清除此 BSS。B 的 flat kernel 装入 `0x87000000`，对应 BSS/stack 最高到 `0x875e5030`。kernel 专用保留区分别为 A `[0x85000000,0x85600000)`、B `[0x87000000,0x87600000)`；MM 池从 `0x85600000` 起，无需搬移。linker 对 `_bss_end <= 0x85600000` 做构建期断言，VS 的进程映射最低 GPA 随之提升到 `0x85600000`，避免把 kernel BSS 映成 U=1。

固定镜像采用以下半开区间；每个服务镜像占一个 2 MiB 槽，实际 flat 文件大小由检查脚本读取：

| guest | MM GPA | IPC GPA | MM HPA | IPC HPA |
| --- | --- | --- | --- | --- |
| A | `0x8F600000` | `0x8F800000` | `0x8F600000` | `0x8F800000` |
| B | `0x8F600000` | `0x8F800000` | `0x8FA00000` | `0x8FC00000` |

这四帧构成 `[0x8F600000,0x8FE00000)`。HiveBase 的 legacy region allocator 和 FrameLedger 都将其标记为固定占用；动态 first-fit 空闲段为 `[0x8E200000,0x8F600000)` 20 MiB，起点不变。A G-stage 将两个服务 GPA 恒等映射，B G-stage 映到独立 HPA。kernel 的 Sv39 根将这两个 GPA 作为 U=0 可读写执行的固定叶；`process_create` 和 `map_block` 仅额外准入这两个 2 MiB 服务 GPA。kernel、其余固定服务、cache 和 ramdisk 原布局保持。

`check_boot_image_layout.py` 读取真实 ELF 的所有非空 `PT_LOAD` 的 `p_paddr + p_memsz`、BSS/stack 符号、MM/IP flat 文件长度，并读取 runner 的 A/B loader HPA；检查 A/B kernel footprint 不撞 MM 池、其他固定镜像或服务 HPA。B 的 kernel 偏移是 `0x02000000`，而 B 服务 HPA 对共用 GPA 的偏移是 `0x00400000`。检查脚本应在正式镜像构建后执行，不能用 flat kernel 文件大小替代 ELF `MemSiz`。

## 验收边界

隔离 `CARGO_TARGET_DIR` 构建正式 boot/kernel/services/apps 和 fatimg，实际 `readelf`/`nm` 及布局脚本通过；保留 QEMU guest 验证 MM/IP 服务进入循环，G/J/W1/J4 和 H 的 virtio 网络依赖链继续。NORMAL 的 B workspace 也已启动两个服务，但后续 virtio-blk/FAT 读盘失败；VERIFY 在 `net_test.rs:171` 写入 32 字节 `Message.payload` 之外时 panic。二者均是独立缺陷；本项只按已到达的链路提供证据，不替其他 change 签完整 H、B 数据面或主线全场景通过。
