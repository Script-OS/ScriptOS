# legacy boot image HPA overlap 证据

## 状态

**PROPOSED；未修复。** 本文件保留一个隔离 guest 验证发现，不表示主线 QEMU 启动已成功或已在主线 guest 复现。

## 源码布局事实

- `crates/sos-kernel/linker.ld` 将 kernel `BASE_ADDRESS` 设为 `0x85000000`，并在 `.bss` 中放置 `_bss_start`、输入 BSS sections、128 KiB stack 与 `_bss_end`。
- `crates/sos-kernel/src/entry.S` 的 `_start` 读取 `_bss_start`/`_bss_end` 并逐 8 字节写零，之后才调用 `rust_main`。
- `crates/boot/run.sh` 将 kernel ELF 装到 `0x85000000`；同一 A guest 同时把 `service-mm` 装到 `0x85200000`，把 `service-ipc-reg` 装到 `0x85400000`（run.sh 约第 628、631–632 行）。
- `crates/sos-kernel/src/mmu.rs` 的 `MM_HPA`、`IP_HPA` 分别为 `0x85200000`、`0x85400000`；`main.rs` 启动时由这两个常量调用 `process_create`。

以上主线源码关系可达。主线源码在独立 `/tmp/scriptos-boot-overlap-target` release 构建 `sos-kernel` 成功；`riscv64-elf-readelf -lW` 给出的可写 `PT_LOAD` 仍是 `[0x8509e000, 0x855e5030)`，`riscv64-elf-nm -S --size-sort` 显示 `PRODUCTION_RUNTIME_AUTHORITY` 独占 `0x470000` 字节 BSS。构建产物没有写入 runner 的 root `target`；主线 `crates/boot/run.sh` 因缺完整 boot ELF 在 preflight 退出，不能据此声称已观察主线 guest 故障。

## 隔离构建/guest 实验

在隔离源码副本中复制 `legacy-net-dma-state-retention` 的 `service_net.rs`/`net_state.rs`，临时反转 H 场景为 simulated-first→virtio，并用独立 `CARGO_TARGET_DIR` 构建完整 runner 镜像。该副本仅用于尝试该网络场景，不改主工作区源码或正式 runner。

1. `llvm-readelf -lW .../sos-kernel` 显示 kernel ELF 可写 `LOAD` 段 `VirtAddr/PhysAddr=0x8509e000`、`FileSiz=0x010f18`、`MemSiz=0x547030`，其半开区间终点为 `0x855e5030`。服务装载地址 `0x85200000` 和 `0x85400000` 落入该 `PT_LOAD MemSiz`。
2. 隔离副本标准 `./run.sh` 启动 QEMU 时输出 ROM region overlap：kernel segment `[0x8509e000, 0x855e5030)` 与 `service-mm` `[0x85200000, 0x85203040)` 重叠；QEMU 退出码为 1。
3. 为继续诊断，仅在隔离副本把 kernel ELF 改为 objcopy flat loader。QEMU 随后进入 kernel；`entry.S` BSS 清零覆盖已装载服务镜像，日志出现 `fatal: pid 2 (MM), scause=2, sepc=0x40000000` 和 `fatal: pid 3 (IP), scause=2, sepc=0x40000000`，PM 收到 pid 2 exit request，之后持续 timer tick 至 runner 60s 超时。`net_echo.py` 未连到 QEMU，service-net 和 H 场景均未运行。

## 结论与验收边界

QEMU、RISC-V 构建目标、固件、objcopy 与 runner 所需镜像在隔离实验中均可用；主线独立构建确认 kernel ELF 与固定服务 HPA 相交，平铺加载仅绕过 QEMU 静态装载检查，不能避免 entry 的 BSS 写入。故这项需先解决 image footprint 与 HPA 的不相交契约，之后重新运行完整 guest。实验副本的行为证据不替代主线 guest 验证；没有修改或修复任何正式源文件。
