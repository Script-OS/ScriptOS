## Context

正式 scheduler 的唯一 Ready 集合是 `FormalPublicationState.threads[]`，当前只有 single-vHart bounded SYSTEM-root 路径。三种原有选择与后来用户选定的事件就绪抢占共用 publication/lifecycle/VM authority，不能把它们写成两套调度器或一套无条件 RR。

## Goals / Non-Goals

消除当前规则的文档冲突，明确每种调度边的输入集合和提交顺序。此项不改变实现、不调整优先级/预算、不增加队列/cursor、不实现时间片、多 Thread/SMP 或普通用户启动，也不重新解释原 C4 运行证据。

## Decisions

1. 普通 Yield 从当前槽后扫描其它合法 Ready，回绕；没有其它 Ready 才 self-yield。Running Process 的 D90 successor 复用当前槽锚点，排除退出 Process 的完整 Thread 集合，并把本次 future wakes 作为 Ready 候选一同扫描。
2. 真正 idle 没有 current slot，从最低合法 Ready 候选恢复，集合可包含本次已终结或预演的 wakes。idle hardware domain/完整预检仍沿原入口，不用 fatal halt 代替。
3. 已选定的 readiness preemption 只在接入的 InvokeStart、外部中断、provider Reply/Receive 事件尾部使用：选本次已预检 future batch 中最低、非 current 的 waking slot。批外已有 Ready 不参与该次抢占，empty/self-only 不切换。不得把此规则写成每次 ClockNow/syscall 或 timer 到期都自动抢占。IRQ 正文的 active external 段使用同一规则：适用的 MmArmed/MmActive/Pm/Ordinary route 可以在该尾部切换，terminal-only 保持原恢复；异步中断不推进 sepc、不写 a0..a3 syscall reply、不让当前 Thread 进入 Waiting。
4. whole-batch 与 source/target generation、frame、AddressSpace、vHart 验证在首个 effect 前完成；随后固定 exact WaitResult、原 frame reply 和不可失败/fail-stop 的 VM/publication 尾段。文档不能为了简化策略描述而增加业务重选或第二个 Ready 真值。
5. 运行期计量、公平性、CPU quota、timer quantum 和多 hart 是独立未闭门。若未来调整事件选择策略，应先按对应普通 runtime 设计和证据改变合同，不能以此次事实同步静默改代码。

## Risks / Trade-offs

调度审计的 host fixture 验证 publication/WaitCore 的选择及状态转换，字符串断言只验证源码结构；Device/IRQ 追加核对读取同一源码，未重跑上述 scheduler tests。没有新 guest interrupt、CSR、WFI、计时精度或 SMP 证据。同步后必须继续保留这些边界。原 plan §389 是已有选择的记录，不是新 apply 开窗；C4 出口保留原证据范围。
