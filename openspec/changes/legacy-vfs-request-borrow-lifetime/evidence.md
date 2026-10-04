# 保留 VFS 请求借用修复证据（2026-10-04）

## 消费路径核对

- `shared::Message` 是 `#[repr(C)]`、`Copy` 的 40 字节值。GO、主 FS 循环、退出批准等待分别从 RECV 接收；普通 provider 回包进入独立 REPLY。主循环在一次成功 `ipc_recv` 后，对 sender、recver 和32字节 payload 沿既有字段级 volatile 纪律形成 owned `Message`，然后结束 RECV 的独占借用。`handle_fs` 借用的是该局部值。
- `handle_fs` 经 `pm_cap_query`、`wait_store_reply`、`wait_blk_reply` 进入 PM shutdown 时，外层请求引用不再指向 RECV；`shutdown_flow`/`wait_exit_approval` 可以取得 RECV 接收批准和晚到消息。四个 shutdown caller（主循环及三种嵌套等待）、cap 拒绝、sender/命令回复目标均沿原代码。普通回包仍在 REPLY；无 shutdown 时 `reply` 从尚未再次接收的 RECV 读原 sender。退出批准等待仍对晚到 FS 回 `ERR_STORE`、对 mounts 回元数据。
- 上述是实际源码所有权与调用链核对；没有执行原无效借用，也没有把编译通过当成 guest teardown 证明。原文件系统实例状态修复和 backend/I/O 收尾均未改。

## 构建记录

从工作区根目录执行：

```sh
RUSTC=/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/rustc \
RUSTFLAGS='-C link-arg=-Tcrates/sos-services/linker.ld -C panic=abort' \
/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/cargo build \
  -p sos-services --bin service-vfs --release \
  --target riscv64gc-unknown-none-elf --target-dir /tmp/scriptos-vfs-borrow-target --quiet
```

RC0，生成 ELF64 RISC-V、入口 `0x40000000`；ELF SHA-256 为 `d41f4ec0dff7723225a7f4896451ce15e8bf01f5311517cb0018f6f4023a06aa`。实际 guest FS 请求等待中的 PM shutdown 尚受独立 [boot image/HPA 重叠](../legacy-boot-image-hpa-overlap/proposal.md) 阻塞，故未宣称真实退出批准或 late FS 时序验收。专属 Cargo target 在记录后清理。
