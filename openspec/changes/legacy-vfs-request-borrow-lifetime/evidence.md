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

RC0，生成 ELF64 RISC-V、入口 `0x40000000`；ELF SHA-256 为 `d41f4ec0dff7723225a7f4896451ce15e8bf01f5311517cb0018f6f4023a06aa`。当时的实际 guest 验证受独立 [boot image/HPA 重叠](../legacy-boot-image-hpa-overlap/proposal.md) 阻塞。专属 Cargo target 在记录后清理。

## 布局修复后的 guest 收口（2026-10-05）

`service_vfs.rs` 自本 change 的 `02a313f7` 提交后没有再修改。[完整 VERIFY 归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/legacy-boot-image-hpa-overlap/evidence/20261005-verify-guest.zip)中的 release `service-vfs` 为 160760 字节、SHA-256 `6131310317bf053f90e6a0251e46164327c30d5db36e7390ccdcf6609515849e`。原 `run.sh` 返回 0；guest 日志先有实际 VFS lorefs/tmpfs/FAT 读写及 cap 拒绝，随后依次记录 PM 发送 `CMD_SHUTDOWN`、VFS 收到关闭请求、向 PM 发送 exit_request、收到 exit grant、内核 `process_exit`，并完成 F2/SRST。归档内原始日志和 runner 输出可逐项核对。

[完整 NORMAL 归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/legacy-normal-harness-process-ownership/evidence/20261005-normal-guest.zip)第二轮也由原 runner 返回 0：A、B 的 VFS 均启动，真实 shell 命令经 VFS 路由，双 workspace 最终 SRST；它与 VERIFY 使用相同 SHA-256 的 `service-vfs`。上述运行补足普通 guest 服务路径和退出批准的证据，但没有将 PM shutdown 精确插入某次 VFS cap/store/blk 嵌套等待，也没有证明批准等待期间拒绝晚到 FS 请求。后两项仍以源码所有权推理为准，不能由正常退出日志代签其运行时交错或正式 durable shutdown。
