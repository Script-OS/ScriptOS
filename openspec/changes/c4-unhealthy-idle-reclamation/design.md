## Context

原普通根 D90 成功后可进入 resumable idle。PM 关闭 child permit observations 后仅作长 SleepUntil；RootLost 的未发布 permit readiness 没有可唤醒的 PM registration。原 prepare_next_generation_root_d90 则只选 PM 已终止后的剩余根。

## Decisions

1. 只在 generation 已 Unhealthy、精确 PM materialization/start identity 仍 Live、lifecycle execution inactive 且 publication/hardware 都处于原 idle tuple 时建立 PM barrier；健康 idle 继续原等待。不得伪造 CurrentExecution 或把任意 Process 当作 PM。
2. 复用 prepare_production_pm_termination_for_process 及原完整 PM/未发布 child D90 composite。PM 的 Kernel/Killed/ProcessExiting 与原 first cause 分开；first failure 不改为 PmLost，不重做已退出根。
3. 先无副作用 preflight PM freeze、全部 WaitCore future wakes 与 scheduler publication，再原子提交并消费 exact wake projection。没有新 claim、资源 receipt 或后置补救。任何 mismatched tuple/epoch/receipt 在 mutation 前拒绝。
4. 原 terminal idle 依次完成 PM barrier、剩余 root D90、IPC/device/runtime reclaim、D130、final wave 和双 acknowledgement。无需恢复用户执行。使用已有 scratch/栈域，完整调用图和峰值必须重新实测，不扩大栈或 machine budget 隐藏成本。
5. 不改变 Active generation 的普通睡眠、startup permit、deadline 或成功启动语义。诊断与故障源仅在外部观察器和独立检出中。

## Validation

保存原失败轮；host 验证健康/错代/非 PM/未 inactive 拒绝无 mutation，以及 exact Unhealthy + Waiting PM 的 barrier 与 first cause 保留。实际 Native 门、双次 profile 复现、signed raw 和新盘/重启需重验。独立 assembler all-Ready 退出必须在原观察预算完成十一根 exact D90/D130、剩余 owner/attachment=0、双方 completion ack 和 callback false/WFI；其它四根、PM 与持久损坏回归分别保存输入。

## Reviewed transaction boundary

原 boot_start PM prepare 同时准备 unpublished child cleanup、lifecycle PM freeze、provider closing 与 after-freeze Wait event batch。原 commit 在 child mutation 前重验 provider/Wait proofs；lifecycle 随后消费原 Wait freeze，在 declare_exit_core 中提交 scheduler thread freeze。inactive 新入口先读取 exact StartFact，并在同一关闭中断的原 idle gate 内预检全部 publication threads、比较原 PreparedWaitFreezeBatch 的 exact WaitId、预检 future wakes。publication witness 只读重验，真正 freeze 仍只由原 lifecycle composite 消费，不重复提交或添加第二 owner。

host release 测试使用正式 verify-formal-abi.sh 已规定的 RUST_MIN_STACK=67108864；1091 项通过，含两项 canonical PM selector 漂移反例和两项 inactive entry 拒绝测试。Waiting PM 正例与 all-Ready first cause 保留由真实 Native/QEMU 验证，不用 fake receipt 构建新 runtime owner。最初 host 运行的默认栈溢出、错误 feature/host bin 检查和测试编译错误均保存于 target/c4-audit-20261003/unhealthy-idle-repair，不能省略失败轮。

正式 ABI 门在独立 target/c4-normal-idle-cargo 完整运行 RC=0；正常 root/profile 已由官方构建片段两次生成并逐字节等于 checked profile。新 kernel 的调用图与原 HS/VS 栈门均按原预算通过，Root ELF 和来源指纹未继承故障缓存。证据：target/c4-audit-20261003/unhealthy-idle-normal-build-02。此前复用故障 Cargo target 跨检出产生陈旧 PM ELF/profile（正式门 RC=1）的轮次保存于 unhealthy-idle-normal-build；没有采纳该 profile。QEMU/Waiting PM 正例仍待验，不将本次门成功记为 C4 exit。

## 2026-10-03 Exit evidence

[联合出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)已闭合设计中各层级的验证。真实 Waiting PM、最终正常/重启、逐根故障、outstanding Read/Flush、双冻结/Buffer retirement 和完整 Audit 对账通过；先前 pending/失败描述保留当时阶段。外部 observer 对 Rust enum 投影先检查实际 public tag，并显式保存原 preterminal/retired metadata；Block CLI 在缺完整 Audit 对账时于任何运行 effect 前拒绝。Native ABI/source/预算不因工具加固改变。
