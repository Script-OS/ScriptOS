# 保留 assembler launch 请求的消息借用寿命

## Why

`service_assembler.rs` 的 `cascade_service_loop:374/406` 把静态 RECV 以 `&Message` 传给 `handle_launch:539`。成功发送 store checkout 后，625行调用 `recv_reply`；该 helper 在1360行再次从同一 RECV 形成 `&mut Message`。外层请求函数尚未返回，Message 本身没有 UnsafeCell 字段，这条独立重借用不满足共享参数的引用边界。

540–544行注释已经指出缓冲会被 checkout 回包覆盖，并提前复制 sender/参数。这解决原回复对象被覆盖的语义问题，却没有结束函数参数在调用期间的保护。结论来自物理源码及 [Rust 引用规则](https://doc.rust-lang.org/reference/behavior-considered-undefined.html#undefinedalias)、[UnsafeCell 规则](https://doc.rust-lang.org/std/cell/struct.UnsafeCell.html#aliasing-rules)；未执行旧无效借用，也没有观测 guest UB。见[逐项审计](../poc-to-target-cutover/reviews/20261004-retained-private-ipc.md)。

现有 `legacy-vfs-request-borrow-lifetime` 明确限定 VFS，触发点是等待期间的 shutdown。assembler 的普通 launch 回复等待本身就取得原槽，故独立立项，不改 VFS 原任务，不扩为全服务重构。

## What Changes

复用原 Copy Message，在进入 launch 处理前，从同一次接收形成 owned 请求并结束对静态接收槽的借用；handler 可借用该局部值或消费已固定的字段，不能跨嵌套接收保留指向 RECV 的引用。沿现有读取纪律保留 sender、recver 与32-byte payload，不能用复制裸指针、改注释或伪造 lifetime 代替所有权修正。

保持 PM sender/command gate、which/revision 选择、map→checkout→长度校验→unmap→process_create→launch_reply 顺序及所有原拒绝分支。无需消息池、borrow registry、新 owner、第二套协议或 legacy/formal 兼容接口。

本项已在原 consumer 实施；实际 RV64 service-assembler ELF 构建和源码消费核对见[证据](evidence.md)。本项不补正式 ActionHandle/StartCommit、登录或 `/app`/`/deps`，也不宣称修复回包关联、未知 I/O、全部全局状态或 D90。旧 Message/PID/flat loader 仍按 C6/C7 原计划退役。

## Capabilities

`skip_specs: true`；修正现有 Rust consumer 的对象寿命，不改变 wire、opcode、ABI、包选择或授权语义，规格权威仍在 architecture/interfaces。

## Impact

限定 `crates/sos-services/src/bin/service_assembler.rs` 的主接收分发、launch 参数及必要原 helper。原 task J/D48 只解释 retained 行为；普通应用、多 member 依赖和 exact `/app`/`/deps` 按 C5 F3–F5 验收。其他服务、VFS 和原 C5/C6/C7 任务不属于本项实现范围。
