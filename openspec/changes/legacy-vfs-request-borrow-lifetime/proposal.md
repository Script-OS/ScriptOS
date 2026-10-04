# 保留 VFS 请求的消息借用寿命

## Why

`service-vfs` 的主循环把静态 `RECV` 内的 `Message` 以 `&Message` 传入 `handle_fs`。处理期间的 cap/store/blk 回复等待允许收到 PM 的 shutdown，并直接调用不返回的 `shutdown_flow`；后者进入 `wait_exit_approval`，再次通过 `recv_msg_mut` 从同一个 `UnsafeCell<Message>` 取得 `&mut Message`。外层 `handle_fs` 调用尚未结束，共享引用所指的 `Message` 内也没有 UnsafeCell 字段，重新取得独占引用违反原引用边界。

这是单线程嵌套调用问题；`unsafe impl Sync` 的单 hart 注释、volatile 访问和最终 process_exit 都不能结束仍在执行的函数调用中的共享引用。结论来自原源码调用链与 [Rust 引用规则](https://doc.rust-lang.org/reference/behavior-considered-undefined.html#undefinedalias)、[UnsafeCell 规则](https://doc.rust-lang.org/std/cell/struct.UnsafeCell.html#aliasing-rules)，没有执行无效引用或观察 guest UB。完整证据见[逐项报告](../poc-to-target-cutover/reviews/20261004-vfs-private-ipc.md)。

已提交的 `filesystem-instance-state-ownership` 删除库 global 并让 RamFs 由服务持有；它明确排除 bin 的私有 IPC 状态。本问题不回填成该项修复失败，也不并入它的源码/任务。

## What Changes

只修正保留 VFS 的接收缓冲与请求处理之间的 Rust 借用边界。优先让原 `Message` 的受控按值快照成为当前请求，静态 IPC 缓冲的借用在进入可嵌套回复等待之前结束；处理函数不得跨回调持有可以被回调重新借用的消息引用。原消息已有 `Clone + Copy`，不引入消息池、borrow registry、状态服务或第二套 IPC 协议。

保持原 cap 拦截、sender/recver、payload 解析、回复关联及 shutdown 后拒绝晚到 FS 请求的行为。按实际 ecall/volatile 纪律取得完整消息，不以改变 unsafe 注释、复制裸指针或假造更短 lifetime 代替所有权修正。

本项已在保留 VFS consumer 实施；RV64 ELF 构建及 guest 限制见[证据](evidence.md)。本项不建立正式 VFS、durable shutdown、`/app`/`/deps` 或 legacy↔formal 桥；C6 J3/C7 K1 的旧 Message/PID runtime 退役仍按原计划。

## Capabilities

`skip_specs: true`；仅修正现有 Rust consumer 的对象寿命，不改变原 wire、opcode、ABI 或授权语义。

## Impact

限定 `crates/sos-services/src/bin/service_vfs.rs` 的消息快照、主循环和必要的原接收/处理调用点。若核对发现别的 provider 有相同问题，独立记录，不能扩大为全部服务重构。private FAT/lore 后端状态、未完成 I/O 的关闭策略及正式 Native trap 的 unsafe 契约继续由各自范围持有。
