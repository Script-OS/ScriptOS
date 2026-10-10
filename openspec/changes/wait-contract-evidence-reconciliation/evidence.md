# Wait 契约与证据同步记录

## 核实范围

- 权威正文：[调度、Thread 与统一等待 §2.21.2–2.21.4](../../../docs/architecture/kernel/process-thread-and-scheduling.md)
- IPC future-readiness 与 whole-batch publication：[IPC §2.16](../../../docs/architecture/kernel/ipc.md)
- Native ABI wait wire：[Native ABI v9.1 §5 wait_control](../../../docs/interfaces/kernel-abi/native-abi-v9.1.md)；当前 v10.0 明确继承该 wait 线级条款。
- 历史逐项审计：[WaitCore / Invocation / D90 review](../poc-to-target-cutover/reviews/20261003-wait-core.md)，源码和测试名索引：[wait evidence inventory](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/wait-20261003/wait-evidence-inventory.md)。审计输入为 `6d8a5a0b3a86361657c042026039acc4a05a670c`。
- 有界 BootRoot 运行期退出证据：[C4 post-repair acceptance](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。该验收证明其列出的 C4 fixture，不代签普通 WaitMany、Waiting 状态下的通用 D90、SMP 或普通用户闭包。

## 事实与语义

- formal C3 已接入 PM permit 与 MM Endpoint `WaitOne`、timer/idle 恢复、MM Ready 唤醒 PM，以及受限 ordinary Invocation/Device `WaitOne`、post-MM child permit wait、current-relative Ready 选择和 resumable idle。PM/MM prepared wait 在首个 WaitCore mutation 前重验 current execution、HandleTable snapshot、capability/object/source identity 与 revocation。
- 这些受限接线不证明普通 WaitMany、通用 Process/Thread source 与 completion、Waiting 状态下的通用 D90 联合终结、AtomicWait、运行期抢占、多 hart wake 或普通用户执行闭包已完成。D90 的 bounded BootRoot 真实验收、formal exact ThreadKey/registration-shape freeze 证明和通用 D90 仍是不同证据边界。
- WaitCore terminal transition 只允许一个 winner；wake batch 只包含此前确实处于 Waiting 的 WaitId。IPC 在首个不可逆 effect 前联合预演 future readiness 和 exact `WaitResult`，scheduler 对整批 publication facts 预检后精确消费结果、写入 saved frame 并发布 Ready。
- Native ABI 成功结果中的 sequence 与 readiness level 来自同一次 source snapshot。该值是可变化观察，不授予 operation authority。恢复时必须交付保存的 winner；后续 typed operation 重查当前 authority/state，或调用方带返回 sequence 再 wait。需要用户 copyout 的操作仍在当前 MappingRecord 下执行有界、fault-safe copyout。

## 执行边界

本 change 只修改调度权威文档、proposal/tasks/evidence 和历史 review 追踪；design 仅用于核对。没有运行 Rust、QEMU 或 OpenSpec 所载历史审计测试；本轮验证只覆盖 OpenSpec strict、Markdown 本地链接、`git diff --check` 和文件范围。没有改动 Rust、Native ABI、旧栈预算、README 或 phase。
