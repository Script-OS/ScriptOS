## Context

Target invariant：HandleTable observation 的释放和被观察 Process 的生命周期是两件事。D90 必须关闭退出者表内全部合法观察槽，关闭一个 foreign ProcessHandle 不代表终止其 target；反过来，target 退出、finalize 或复用不能阻止 holder 清理仍存在的旧本地观察槽。

Current implementation evidence：固定 d99 的 StartPrepare 通过 `install_kernel_handle` 安装 rights/deadline/budget/depth 均为零的 ProcessHandle 和 StartPermit。`prepare_final_close_plan` 包含每个可关闭的 Occupied/published Reserved 槽。published final-handle preflight 的 Process 分支却要求 object 等于退出者，其默认分支返回 UnsupportedOperation；实际 commit 尾段已经对全部 Process observation 跳过 external release。通用 Close 可关闭相同观察槽，production ObjectAuthority 的 Process release 为 no-op。

独立 host 观察没有改产品函数：实际 producer/child permit Close、父 Published fault views、Wait freeze、D130 六页 scrub、published final-release prepare 都沿原机制执行。失败保留 table snapshot、父 Reclaiming、child StartFailed、无 completion 和外部 retain/release；移除 foreign observation 后，以 self-only host 控制表完成同一 PublishedD90，actual closed count=1。NoopPublication、FakeObjects、fixture layout 与 host-issued scrub receipt 的边界必须保留。

Migration debt：当前 production final-release aggregate 仍组合 BootGeneration root ledger。普通 assembler/PM consumer 在 C5 建设中，本 host 复现不证明 guest 可达。这里修共享生命周期机制，不为普通 consumer 新造入口。

## Goals / Non-Goals

允许退出者表内合法 Process observations 进入原 final-close plan，并完整生成 exact HandleTableClosureFact；关闭后 target 生命周期和外部引用保持不变。保持失败检查先于首个 mutation，以及原 replay、snapshot/generation、StartPermit、IPC、Device、MemoryControl、Handoff 等 typed obligations。

不要求应用自行预先 Close 才能退出，不要求被观察 target 当前 Live，不将观察槽提升成生命周期引用。不放宽所有未知 HandleType，不绕过 BootGeneration aggregate，不改权限/身份、Assembly、Namespace、MM Prepared、DeathJournal/ACK 或原容量上限。

## Decisions

1. 原 preflight SHALL 将 Process table observation 的关闭视为本地槽操作，依据同一个 exact prepared plan/snapshot；不以 target 是否等于 holder 为接受条件。不因清理观察槽重查 target 的当前生命周期或向其发出终止动作。
2. 原 commit SHALL 只 vacate 对应本地槽、推进 local generation 并计入 actual closed count；保持 Process 不走 external retain/release 的既有所有权。不得提前回收 target lifecycle slot、预算、AddressSpace 或 permit，也不得将其状态替换成 holder 的状态。
3. StartPermit 继续由原 terminal observation authority 处理；Process 修正不改变 child Prepared abort 闭包或取消其检查。其他 typed final-release gates 保持原拒绝条件。存在任一不合法 plan 时，整个 finalization 仍零修改失败。
4. 回归覆盖实际 StartPrepare 产生的 foreign observer、self observer 和空表；至少覆盖 child StartFailed 与 Live，及 target finalize/复用后仍存在的本地观察槽。使用现有 bounded lifecycle/table fixtures，无全局引用表或新持久状态。完整 production/guest 验收另沿原 C5 任务。

## Risks / Trade-offs

仅给零权利观察句柄加特例会保留其他合法 Process observations 的同类关闭问题；但全局跳过 typed validation 又会破坏其它对象的释放合同。实现必须以 Process 类型的真实 lifecycle 所有权为依据，同时维持 exact 本地表验证，不能以 generic stale-object 旁路处理所有对象。

## Validation

将独立现状观察反转为无需预先 Close foreign observer也能完成原 PublishedD90；验证 exact closure count、quiescent post snapshot、completion replay、target 原状态和外部引用不变。补 Live/StartFailed/finalized/reused、self/foreign mixed、其它不支持对象与失配 snapshot 的失败原子性控制。保持 StartPermit 终态、child closure、BootRoot composite 回归，执行适用 host、实际 kernel binary/cross/栈/容量门；保全全部失败尝试和收据，清理专属 Cargo residue，不改变债务或预算基线。
