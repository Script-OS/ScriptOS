# WASM 的正式 ABI 与执行状态（原 §2.18.5）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.18.5 WASM 的正式 ABI 与执行状态

WASM 正式应用 profile 面向 Component Model、WIT 和 `wasm32-wasip2`；`wasm32v1-none`/Core Wasm 用于 bring-up、低层模块和 VERIFY。engine 是 assembler 锁定的可替换 runtime binding，不进入应用身份：早期可以用 no_std Core engine 验证真实 Rust target 产物，正式 Component 路径必须提供对应 component/WIT runtime。手写 MVP fixture 只能证明基础解释机制，不能声明 WASI 或 Component 兼容。

一个 WASM 应用实例对应一个 ScriptOS ProcessId 和独立地址空间。runtime 作为 exact `/deps` RuntimeCode 进入该进程的 trust closure，每个实例拥有私有 Store、linear memory、table 和 host context；禁止默认把多个互不信任应用塞进共享 runtime 进程。只有 AssemblyRevision 显式声明 D88 同信任域 combined provider 时才允许合并故障域和 CAP。

WASM runtime 内部状态不写进 PM 的进程枚举：

```text
RuntimeBoot
  -> Instantiating
  -> Invokable
  -> Executing
Executing <-> HostCallWait
Executing -> Yielded -> Executing
Executing -> Returned | Trapped
```

WASM 实例化可能执行 module start function、调用 import、产生外部副作用并 trap，因此不能在一个“尚未启动、以后可以假装不存在”的 draft 中运行不可信组件代码。正确顺序是先对已经完整装配的 runtime 进程执行 StartCommit，再由 runtime 实例化 component/module。实例化失败产生 `InitializationFailed`/WasmTrap 并进入 D90，不回滚为“从未启动”。服务只有在实例化和自身初始化成功后才能提交 Ready。

WIT resource handle 只是 WASM 世界中的类型表示，不自动成为 capability。adapter 必须把它绑定到当前进程持有的 generational typed handle，并在每次 host call 中保留 D82–D89 的 origin、deadline、delegation、charge、cancellation 和 audit。目录、网络、时钟、随机源、设备、stdio 和 preopen 都不得作为 ambient authority 绕过 assembler 初始授权；WASI `random.get` 必须绑定 `docs/architecture/kernel/time-and-entropy.md` §2.23 的 RandomInterface，无 endpoint 或 DegradedNoEntropy 时返回结构化失败，禁止 runtime 自造 fallback PRNG。

CPU 公平性由微内核时间片抢占保证；runtime fuel/checkpoint 只负责 guest 指令预算、可取消执行和确定性测试，不能替代 kernel scheduling。`HostCallWait` 映射为真实 IPC/wait 阻塞，超时与取消由调用上下文处理，不能指望 fuel 唤醒阻塞 host call。

runtime 若把已验证 WASM 降为内部 SSA/checkpoint IR，checkpoint 与 block 边界必须显式描述
仍存活值，而不能假设寄存器已经清空。跨 block 的值通过 block parameter 或等价的
versioned IR 结构传递；嵌套调用前由 caller 保存其 live temporary/continuation，callee
不能暗中依赖调用者的临时寄存器布局。checkpoint 位于调用前还是调用后、保存哪些寄存器与
影子空间，属于 exact runtime/IR revision 的内部调用约定，必须接受 validator 和恢复测试；
它不进入 WIT、Startup ABI 或 Native ABI。无法表达 live-value transfer 的 IR 只能作为实验
fixture，不能成为正式 runtime binding。
