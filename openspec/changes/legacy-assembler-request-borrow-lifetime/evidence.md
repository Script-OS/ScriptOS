# Assembler 请求借用寿命修复证据（2026-10-04）

## 消费路径核对

- `shared::Message` 是 `#[repr(C)]`、`Copy` 的 40 字节值，包含 sender、recver 和完整 32 字节 payload。`cascade_service_loop` 每次 `ipc_recv` 成功后，在局部块内复制整个值并结束静态 RECV 的 `&mut Message` 借用；withdraw 分支和 PM+CMD_LAUNCH 判别均读取这份局部值。
- 唯一 `handle_launch` caller 传入该局部值的共享借用。handler 继续固定 sender、which、HPA、size，并按原顺序选择 revision、map、send checkout、调用 `recv_reply`、核长度、unmap、process_create 和 launch_reply。嵌套 `recv_reply` 从 RECV 新取 `&mut Message` 时，handler 的请求引用只指向调用方局部值。其它 GO、exit approval 及顺序 `recv_reply` 接点不把指向 RECV 的普通引用带入嵌套接收。
- 原 PM sender/command gate、三种 which、Unknown/Map/Send 错误回复和正常 checkout 路径保持原代码分支。上述为实际源的所有权与调用链核对；没有执行旧的无效借用，也没有 guest 时序证明。

## 构建记录

从工作区根目录执行：

```sh
RUSTC=/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/rustc \
RUSTFLAGS='-C link-arg=-Tcrates/sos-services/linker.ld -C panic=abort' \
/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/cargo build \
  -p sos-services --bin service-assembler --release \
  --target riscv64gc-unknown-none-elf --target-dir /tmp/scriptos-assembler-target --quiet
```

RC0。生成 ELF64 RISC-V，入口 `0x40000000`；该 ELF SHA-256 为 `e7f90feb8be03ac6adfed69f90f009bbcc75438ec07c530478862c916279bd75`。首次未指定服务 linker script 的尝试在 `_stack_top`/BSS 符号处链接失败；沿仓库已有 `crates/sos-services/linker.ld` 重跑后通过，未修改链接契约。

完整 retained guest launch 尚受独立 [boot image/HPA 重叠](../legacy-boot-image-hpa-overlap/proposal.md) 阻塞，不能据此构建声称 hello/crash/echo 或退出批准已在 guest 验收。正式 ActionHandle/StartCommit 与多 member 路径也不属于本 change。专属 Cargo target 在证据记录后清理。
