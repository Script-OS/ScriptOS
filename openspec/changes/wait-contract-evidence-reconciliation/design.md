## Context

架构正文拥有状态机与返回语义；ABI 拥有定量编码；源码和测试只证明当前实现。WAIT-1 开头、结尾仍混用早期机制切片的现在时，与同文当前 exact freeze 和受限 formal 接线条款冲突。此项须同时区分目标、历史与当前事实。

## Goals / Non-Goals

避免因过期“未完成”描述重复建立 authority，或因局部代码/测试存在就宣称通用路径完成。消除重新 poll 与 exact winning-result 的返回时点冲突。不执行代码修复、不切换 phase、不重新定义 ReadySet wire、不扩大到 AtomicWait/SMP/普通 StartCommit，也不重新评估 kernel 栈预算。

## Decisions

1. 当前事实仅按受限路径描述：PM permit/MM Endpoint wait 在首个 WaitCore mutation 前重验原 current execution、HandleTable snapshot、capability/object/source/revocation；formal D90 已有完整 ThreadKey/registration shape freeze；C4 对其 BootRoot 退出有实际证据。源码字符串顺序测试只证明结构，不作为运行竞争测试；host WaitCore freeze 测试不作为全部 ordinary Thread/多 hart 退出证据。
2. timer/idle/VU 的受限正式接线不再统一列为“完全未接入”；仍明确保留普通多项 WaitMany、通用 Process/Thread source、AtomicWait、运行期抢占、多 hart wake 和普通用户闭包的剩余门。当前任务只同步核实过的陈述，不做全仓完成状态替换。
3. 按既有 exact terminal-result 与 whole-batch authority，恢复路径交付已在线性化点保存的成功或失败结果；sequence、level、index 来自同一次 winning observation。调用方随后 typed operation 重查当前状态，或以返回 sequence 再 wait。不得用晚到 readiness 改写 winner，也不能重新 poll 并混合旧 sequence 与新 level。实施文档前再次核对相邻条款；若需不同语义须先另行裁决。
4. 跨上下文 user VA 规则保持：wake 写 kernel-owned frame/result；需要当前用户 copyout 的操作在当前 MappingRecord 下验证。这与是否重新 poll source 是不同问题，不能删掉 memory fault-safe 边界。

## Risks / Trade-offs

文本冲突不是已证明 Rust 返回错误。本轮只运行 WaitCore host 模块，没有执行 PM/MM 字符串结构测试、全正式门或新 QEMU。C4 bounded-root 验收引用其原输入和日期，不代签 C5。普通 wait 序号边界的两个实现缺陷仍未修复，不能在同步证据时把它们隐去。
