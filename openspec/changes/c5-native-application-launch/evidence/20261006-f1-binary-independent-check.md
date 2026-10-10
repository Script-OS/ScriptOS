# F1 普通内核 ELF 独立复验

本复验只检查任务 2.3 的可见性修复。固定输入为基线 `bc5c2f035c5c898486d3db595d186e5e6fdc18b0` 加上已记录的 `matches_issuer` 可见性与文档修复，唯一接受的源码提交为 `bc06a948175f99f9753379d18254d226219f4dfc`。它早于格式整理提交 `0216e4b1`；并行文档提交及 ABI 11 formal-profile 工作均不在本复验范围。记录的五项输入哈希与 `bc06a948` 一致。在限定的 `crates`、`Cargo.toml`、`Cargo.lock` 和 `.cargo` 输入范围内，相对 `bc5c2f0` 的唯一变化是本次 lifecycle predicate 的可见性和文档修复。

`proc::active_runtime_caller` 从独立 Rust crate 调用 library predicate。将这个纯 predicate 改为 `pub` 解决 E0624，不复制判断逻辑，也不验证调用者提供的事实或授予权限。其函数体在基线、审阅工作树和先前证据包中逐字相同。

固定提交上的一次离线、锁定普通内核构建返回 **RC=0**：

```sh
env CARGO_TARGET_DIR="$PWD/target/f1-binary-check-20261006/cargo" \
  CARGO_INCREMENTAL=0 \
  RUSTC=/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/rustc \
  RUSTFLAGS='-C link-arg=-Tcrates/sos-kernel/linker.ld -C panic=abort' \
  /Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/cargo \
  build -p sos-kernel --release --target riscv64gc-unknown-none-elf --locked --offline
```

产物是 1,426,048 字节的 RISC-V ELF64 可执行文件，入口 `0x85000000`，含五个 program header。SHA-256 为 `cca6bb7bf84567b77b0318c3f83c7baf718ef7309b3db8d9dd63e0e2521f7f5a`，与同一 `bc06a948` 输入下[先前的修复证据包](20261005-f1-kernel-binary-visibility.md) ELF 完全一致。

[本次独立复验证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261006-f1-binary-independent-check.tar.gz)含七个文件，大小 58,369 字节，SHA-256 为 `2c7745dd60cf28a4a7b9bacdb4ada190d2a9ca3d3c7ecc0976ab088667aa986b`。包内保存命令与环境、构建日志、返回码、耗时、五项输入哈希、ELF 元数据及归档/源码比对结果。另一个先前归档中收据列出的十项内容均已核对；重复 ELF 未放入本包，因为先前归档已保留相同字节。首次读取 ELF 元数据时使用了机器上不存在的 `/usr/bin/llvm-readelf`；随后用已安装的 `/opt/homebrew/bin/riscv64-unknown-elf-readelf` 读取并保存 ELF header，没有重建。

本复验严格停留在 `bc06a948`。它早于 `0216e4b1` 的机械格式整理，因此这里的 1,426,048 字节 ELF 和摘要不代表后续格式整理后的最终 ELF（1,426,040 字节，SHA-256 前缀 `bad3`）。不得用这份历史 ELF 替代后续最终构建证据。

此结果只证明固定输入下普通 `sos-kernel` ELF 构建成功；不代替最终 formal gate、签名原始镜像、kernel 语义回读、guest 启动或完整 F1 验收。另见[review agent 的固定输入独立复核](../../poc-to-target-cutover/reviews/20261006-f1-kernel-binary-visibility-review.md)；后续 profile 和 architecture-debt 结果见[ABI 11 投影复验记录](../../formal-profile-artifact-reconciliation/evidence/20261006-abi11-reprojection.md)。
