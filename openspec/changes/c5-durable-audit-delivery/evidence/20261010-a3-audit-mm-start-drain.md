# A3 2.3d.9：无父 Invocation 的 Start 背压恢复

本片关闭 2.3d.9 的实际 Drain commit 与重新准入验收。复用已经实现的 Audit collecting callback、原 MM Acquire helper 和原 Raw driver；新增显式 Native 测试调用者。生产 Audit 未改，原 64 capsule、2048 record spool、99 条 batch、四次 Start / 三次拒绝后 Yield 与累计工作界保持。

## 实际恢复链

派生 producer 仅将 SYSTEM Audit 换成测试调用者；NORMAL Audit 和其它十二个 root 保持原构建入口。测试完成原 Audit 启动身份检查、Ready、Raw DescribeCapacity 和有限收集，再重复同 requester / request id1 / profile key1 的 MM Acquire。MM 缓存同一个已发布 Buffer 对象、GVA 和 length；结果附件向 caller 交付新的 raw handle。夹具保留第一个 alias、关闭后续 alias，避免 handle table 成为压力来源。Buffer identity 的结论绑定原 MM registry/reply 源码与 host 控制，不能从 caller raw handle 相等推得。

current40 实际观察到 355 条启动收集记录，随后 64 次成功 MM Start 预填；第 65 个逻辑请求命中原 capsule 槽耗尽分支。公共 Start 回复是 `[10,0,0,0]`，没有 Invocation 或 payload。原 callback 在未用尾部的 slot355..418 完成 64 次真实 Drain commit 与 656B 用户 copyout，接着得到 canonical 空 Drain，再执行一次 Yield；第二次 Start 在原用户 ecall+4 返回 canonical Invocation。

所选 Start 的 target/control/end/inline/descriptor 八字为：

```text
[281474993487876, 2203318222852, 101198619360, 1, 1, 1, 0, 0]
```

重试八字完全相同。target 是原 MM endpoint slot4/generation1，operation4，inline 是原 id1/profile1；descriptor 为零。最终用户回复是 `[0,844426037428229,0,0]`。所有 request/restore/user PC、同一 Audit frame/GP 和 live16 都与实际 Kernel/Audit ELF 绑定；Kernel WouldBlock 分支、Drain commit 和原未用 tail 地址另行核对。初始状态按真实 setup 和预填记录核验，没有假定启动空池。

## 验证和资源

| 门 | 实际结果 |
| --- | --- |
| Host68 完整 services lib suite | 355 passed / 0 failed / 0 ignored；RC0/session42511/chunka100cd |
| producer40 | 637 输入与 Source68 一致；原20调用/17工件，RC0/session70150/chunk09483d，183.97895312499895 s |
| Native13/kernel51/bootstrap/restore/HS | 原门通过，restore-prefix SIZE16负例仍RC1；RC0/session22795/chunka60a25 |
| current40 有限 VM | 137诊断事件、2 Start/1 Yield/64 Drain；RC0/session91299/chunk9aa34a，126.33414200000698 s，全部输入稳定 |
| 官方 record decoder/reencode | 实际 Host68 shared rlib，419条完整656B record，逐字节重编码一致；RC0/session67352/chunk0b0e48 |
| Root 独立读回 | 当前637源、冻结Source68、实际工件/帧/tail/库等1561固定物理输入两遍稳定；64条Audit3→MM2 operation4无父调用成功记录；RC0/session66230/chunkbac709 |

SYSTEM 测试 Audit 的实际栈12224/65264，Package128080/130800，Raw65472/131072；其余 Native root 和 Kernel/HS 均按原上限检查。加入显式 test bin 后，对 Audit 排序完整10-input name-binding closure重新实读；只更新 Cargo whole-file SHA literal。原依赖、feature、package身份、生产 Audit、record/key类型、入口及递归界均未变，原完整10项 guard通过（RC0/chunk73a38a）。

adoption-v3 沿用历史字段名 `producer37_calls` 和 scope 中的 producer37 文字；实际 `producer_outer`、mandatory proof、路径、Source68 与终局回执均指向 producer40。原外部回执保持封存，本文按实际绑定说明，不将历史标签当运行代际。

Native38 和 Native40 的 owned target 在保留实际依赖、工件及元数据后各清理约1.60GB；Native40为1600300530字节/2715文件（RC0/session7841/chunk204735）。原 FW、保留工件、源码和依赖在清理后稳定。

## 保留的有限结果

current37 的扩展观察只有 Audit Ready 标签，无目标样本；Root 在九 Ready 与额外 restore 后 SIGINT 结束，纯原21事件 reducer为PASS，但该扩展 run 的 strict_acceptance=false，finite仍OPEN。旧 outer说明残留“strict reducer retains FAIL”，以实际结构及21事件为准，原文件保留。

current38 使用尚未修正的 alias 比较夹具。Root 在源码对抗检查发现 caller raw alias 与 provider Buffer identity混淆后，SIGINT停止自己的GDB；实际7对Ready、15事件、目标0、非timeout、gate/GDB1、finite OPEN。未观察到天然stage5失败。1378固定物理输入已在Source66仍为当前时完整读回。Host67仅证明完整services suite，cfg-disabled夹具不作Native API验收；错误close方法名在Native编译前修正，Producer39为UNRUN。修正后的实际构建和运行是Native40/current40。

## 验收边界与归档

current40 在新的 Invocation 用户返回处结束，原严格九根 reducer因只有7对Ready而FAIL/driver1；有限恢复 wrapper为PASS/RC0。这不是 entered ready_failed，也不接受严格SYSTEM9/F1/M1。新 Invocation 的 Wait/Take/Close、后续 provider terminal、当前 Raw descriptor清理、sealed prefix遥测、持续压力、维护净额度和全局窗口预约仍须各自验收。Raw descriptor Close前置与停止边界继续由原实现、host控制和[前序证据](20261009-a3-audit-start-drain.md)证明；本次Native样本是无descriptor的MM路径。

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-durable-audit-delivery/evidence/20261010-a3-audit-mm-start-drain-manifest.json)固定559个新成员、3805个逻辑payload、3203个历史exact成员引用；两片分别41943040和20624676字节，均不超过原40MiB上限。新归档及三个引用归档逐成员核size/SHA/mode、exact member set、gzip CRC/EOF与零tar尾，原payload前后稳定（archive RC0/session81838/chunkd71231）。stopped raw只保存外部完整facts，未打入100MiB磁盘payload。源码、实际runners、host binaries、producer/proof inputs/outputs、419 records、Root读回及37/38的OPEN与控制记录均按manifest定位。

原2.3d总项、A2/A3整体、普通F1/Assembly/MMPrepared和完整M1继续开放。
