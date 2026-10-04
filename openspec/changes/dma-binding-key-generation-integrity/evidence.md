# Device DMA binding key 修复证据（2026-10-04）

## 所有权与错误边界

- `DeviceRecord.dma_binding_floor` 随 exact Device generation 存续。`prepare_dma` 先复用全等 Prepared attachment；Live 全等由 composite 的 pin-use/attachment 路径直接返回；同 key 其它字段拒绝后，才比较新 key 与 floor 并预留 attachment。零 key 在 Device 本地也被拒绝。新 key 成功预留后推进 floor，纯本地或可信 HS terminal abort 只释放 attachment，不撤销已准入 key；`u64::MAX` 后无更高 key。正式 Device 撤销、reclaim 和最后引用释放后，下一 generation 的新记录独立从零开始。
- `map_device_dma` 原有 Device 错误分支撤销本次 fresh pin-use，且在 HS `prepare` 之前返回。Native fixture 的第二个已发布 pin 用同 key 55 与低 key 54 请求时，均获 `StalePermit`，transport `calls` 不增加，pin-use 再次预检仍为 fresh，原 Live attachment 保持。原 fixture 的 key 55 Prepared/回复丢失恢复、Live exact replay、direction/custody/no-IOMMU 路径继续通过。

## 执行记录

从工作区根目录用独占 target 运行：

```sh
RUST_MIN_STACK=33554432 cargo test -p sos-kernel --lib \
  --target-dir /tmp/scriptos-dma-key-target --quiet
RUSTC=/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/rustc \
RUSTFLAGS='-C link-arg=-Tcrates/sos-kernel/formal-linker.ld -C panic=abort' \
/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/cargo build \
  -p sos-kernel --bin sos-kernel-formal-c3 --features formal-c3,c4-memory-import \
  --release --target riscv64gc-unknown-none-elf \
  --target-dir /tmp/scriptos-dma-key-rv-target --quiet
```

Host 1005/1005 PASS，含原 22 项 Device unit、Native generation composite 和新代内 key 回归。第一次未设置 `RUST_MIN_STACK` 的全量运行在既有 boot-generation 用例发生宿主测试线程栈溢出；按仓库大对象测试需求提高线程栈后全量通过。RV64 构建 RC0，ELF64 RISC-V，SHA-256 `57d07b1a7e90b7a0f606ab95ca50aaa555243d74a9b9578f27ac07d446747e1b`。未运行签名/QEMU 或普通用户 DMA；现行 guest 启动仍受独立 [boot HPA 重叠](../legacy-boot-image-hpa-overlap/proposal.md) 阻断。这些 host/cross 证据不代签 DEV-1 全平台、C5 apply 或硬件 effect。独占 Cargo target 在证据记录后清理。
