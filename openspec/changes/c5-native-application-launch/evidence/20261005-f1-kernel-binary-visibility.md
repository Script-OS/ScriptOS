# F1 独立 kernel binary 的身份谓词可见性修复

## 复现与归属

固定产品输入为 `bc5c2f035c5c898486d3db595d186e5e6fdc18b0`。按原
`crates/boot/verify-formal-abi.sh` 从专属空 Cargo target 重跑，host 测试和前置
cross check 通过；随后构建普通 `sos-kernel` binary 时返回 **101**：
`proc.rs:656` 调用库中的 `ExecutionSubject::matches_issuer`，但该方法是
`pub(crate)`，编译器报 E0624。binary 与同包 library 是不同 Rust crate；原
F1 的 library/formal-c3 构建证据未覆盖这个消费者。

本修复属于原 F1 common identity 切片，不把该编译失败归为 machine profile 漂移。
完整正式链在此处尚未进入十一根 profile 生成、签名或 guest。

## 最小修改与验证

只将原 exact identity 谓词公开，并注明它既不认证传入事实，也不授予 launch
authority。谓词 body、调用点、生命周期 gate、wire 和 ABI revision 均未改变。
`proc` 与 library 继续使用同一 subject/issuer/package 判断，不复制第二套规则。

使用原正式脚本的 stable cargo/rustc 和相同参数重建实际消费者：

```sh
env CARGO_TARGET_DIR=/tmp/scriptos-abi11-profile-target CARGO_INCREMENTAL=0 \
  RUSTC=/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/rustc \
  RUSTFLAGS='-C link-arg=-Tcrates/sos-kernel/linker.ld -C panic=abort' \
  /Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/cargo \
  build -p sos-kernel --release --target riscv64gc-unknown-none-elf
```

实际 **RC=0**，E0624 消失。随后原正式脚本复跑也通过此 binary 门和十一根实际构建，
在未同步的 checked profile 比较门返回 **1**；完整日志一并归档。生成 ELF 为 1,426,048 bytes，SHA-256
`cca6bb7bf84567b77b0318c3f83c7baf718ef7309b3db8d9dd63e0e2521f7f5a`。
原失败轮的 host tests 属于修复前输入；本次不把它们重新计作修复后的测试执行。
另保留一次误用 Homebrew `cargo +stable` 的工具调用失败（101，未运行编译器），
随后改用同一 rustup toolchain 的绝对路径。

## 证据与剩余门

[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261005-f1-kernel-binary-visibility.tar.gz)包含完整失败/成功日志、命令/RC
收据、原输入 hashes、最小 diff、修后源码及实际 ELF：1,167,853 bytes，SHA-256
`69d30d8752b104e0653d7bb42fed8ea51e18dd065a8576060169c7d026c40d8b`。
失败轮用一个仅复制待比较候选并 `exec /usr/bin/cmp` 的临时 shim 保留原判定结果；
该轮未到达 cmp，shim 也一并归档。不含 signing key。

专属 Cargo target 由继续进行的原
[`formal-profile-artifact-reconciliation`](../../formal-profile-artifact-reconciliation/tasks.md)
复用并在该构建轮完成后清理。本修复只关闭独立 binary 编译门；完整正式 gate、
当前整代 profile/签名 raw/guest，以及 exact ordinary target、machine grant、
普通 MM Prepared 与完整 F1/B1 仍按原任务验收。
