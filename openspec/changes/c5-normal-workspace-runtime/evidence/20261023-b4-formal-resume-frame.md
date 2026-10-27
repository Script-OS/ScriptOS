# B4 formal resume frame 检查点（2026-10-23）

原 formal trap 汇编在 Rust handler 返回成功后，总是从进入 handler 时的 `s11` 恢复原 frame，且 `hgatp` 只在首次 SYSTEM entry 写入。这使后续 B4 owner 即使选出了 NORMAL 的 execution-record frame，也无法通过原 trap 返回边界恢复它。

本片将 handler 的成功返回值定义为待恢复的 frame 地址。当前 TIME/STIP、外部中断、RFENCE 和 private/device 调用都返回已完成原 provenance 检查的同一停止 frame；零值拒绝。汇编从该地址恢复 `hgatp`、pending 和完整 VS/GPR 状态，首次进入复用同一恢复路径。没有新增调度 owner、队列、VM 授权或 guest ABI。

验收：以已有 generation40 完整 Manifest 编译正式 `boot-formal-m1`，RV64 `cargo check` 与 release ELF build 均成功；`verify-formal-hs-stack.py` 对该 ELF 的实际反汇编和更新后的原指令合同通过，`_start` 最大栈路径 123568/131072 字节。首次尝试缺少 Homebrew `rust-lld`，使用已安装的 `ld.lld` 重试成功；这不是源码错误。

此证据只覆盖返回边界。原 B4 4.1.3 还需从原 composite owner 发布 NORMAL、提交本地 G-stage/VMID、继承唯一 HS continuation、决定 resume 目标并按设备 route 处理物理 IRQ。B3 的真实双 kernel RPC、NORMAL Ready 和完整 M1 均未由本片验收。
