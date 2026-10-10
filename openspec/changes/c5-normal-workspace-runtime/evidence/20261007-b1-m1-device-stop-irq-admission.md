# B1 2.5.5 Device Stop 与 IRQ 准入

父提交：`c20afdbc90de0449eb4782391b8f7f1a8b78ae30`。本片继续原 `2.5.5-device-retry`，不关闭该任务或 M1。

## 更改前的源码反例

独立 review 已确认：设备 A 的 Begin/Quiesce/Release 返回原允许的 pending 时，唯一 `DeviceGenerationOwner` 保留 exact Stop request/stage。此时原 Device authority 可以没有已发布 pending claim，独立 live 设备 B 仍可产生已认证 physical ingress。`formal_has_pending_device_interrupt` 只观察 Device authority；restore/idle 因而开启 SEIE。原 external trap 随后调用 `read_interrupt_claim`，Stop journal 在任何 HS read 前返回 ProviderDead，formal native 尾门停机。

这是 CSR/IRQ 准入与原 journal 拒绝合同的接线冲突。原 whole-generation sole transport journal 合同要求不同操作及另一 claim 被拒绝；不得覆盖 Stop、增加并行 owner 或全局吞 ProviderDead。只屏蔽 SEIE 也不完整：无 Ready/无有限 Wait deadline 时，原 idle 会停机。pending 必须仍通过原有 bounded resource progress 和 idle 栈重置获得重试，先给独立 Ready 与已到期 Wait 原调度机会。

证据等级为源码层反例，没有联合 native/QEMU reproduction。独立 reviewer 原报告 SHA：`685429743a60f2ecf9de65faba3b9ef918dd51c3d08c9148f4aa36964c6c9bf6`；machine status SHA：`acd9a3f3ec023760e93031e1c5223eb7ae16003c5bd370f3f864f1a3d437a553`。报告保存在 reviewer 自有 `target/os-review-20261006`；本片不改动或清理该目录。

## 所需控制

由原 Device/Wait/transport owner 实际产生 exact Stop pending，联合使用 native 同一 CSR projection，证明合法 B claim 尚未发布时 SEIE 关闭，原 foreign read 仍拒绝且没有 HS effect；同操作完成并由原 journal 消费后，B claim 可以读取、发布及完成。检查本地 pending publication 继续屏蔽重入。检查 pending 后无 Ready/有限 deadline 的原 idle 接线保留重试并重置栈，不以新增 timeout 关闭原操作。

完整 RV64 ingress/trap/idle/survivor、实际 production aggregate 与 guest 验收继续开放。

## 合同后文同步

独立 reviewer 在 `2e968ef9` 发现原 Device 文档后文仍声称“只从 Device pending 导出 SEIE”，与本片前文及代码的原 Slot/journal/reconciliation 联合投影冲突。先记录此 P2，再同步同一段 ingress 和 pending retry 规则；此为文档纠错，不改 Rust 或扩大验收。独立 review 已复跑 fixed red/green/final 的五个 exact：4 pass、1 expected RC101，前后 5482 个冻结文件身份不变；receipt SHA `95b0611cdce921f3847a4cfed502c244570eebced60fe84929a6986a82577edd`。它没有代签完整 idle/native 运行。

## 后来低 index 根失败的恢复选择

第二个源码层 P1：`progress_generation_device_reclaim` 每轮按 ledger Term 升序重新取 Device selected/release，没有先消费原 Stop journal 的 identity。若较高 index 的 A 已 Stop pending，较低 index 的 B 后来产生合法 D90/IPC terminal，B 的新 Begin 可先触发本地 terminal/revoke effects，随后原 sole journal 因 foreign request 正确返回 ProviderDead。Release pending 也可能被另一 B 的 quiesce 分支抢先。

恢复应从原 retained Stop request 与 Device Revoking/原 Term 推导当前选择，先恢复 A；request、driver/exit 或 stage 漂移仍拒绝。没有第二个恢复 cursor。此项同样只有源码证据，独立报告 SHA：`36c83c95733ef1a1b035f20b834ac11d65e95064d121302d284af88377230338`；两项汇总 status SHA：`380d0553298d0edf6a637b14665dd256d61ac693133fca8a202d7dd1daa3c988`。

## 本片实现与有限控制

本片仅提交第一项 IRQ 准入及相应重试进度修复；第二项原 Stop 恢复选择继续待修。原 Slot 从 Device pending、Live transport journal 非 Idle、gateway reconciliation/quarantine 推导 interrupts blocked；production 同时读取原 objects 与 Slot，active restore 和 idle 共用该投影。没有缓存 mask 或新事务权威。原 foreign read 仍为 ProviderDead。

Active idle 的本次 resource WouldBlock 保存在局部布尔值中；先执行 canonical Ready scan 与 expire_due，再从原 idle entry 重置栈并重试。pending 不进入 WFI/deadline 门；其余错误仍停机。已完成 effect 仍使用原 Ok(true) 栈重置路径。Unhealthy terminal idle 的 WouldBlock 合同没有由本片扩大。

原 Life StartFact、两个真实 minted Device 与 WaitSource、generic generation transport owner 的有限 host 控制覆盖 Begin unknown、Quiesce/Release ResetPending。设备 B 与 A 使用同一 fixture driver，physical/lease 不同；B claim 是已认证 ingress 的 scripted transport 输入，不是实际 PLIC ingress。每个 pending 分支本地 pending 为 false、Wait 无有限 deadline，native 同一纯 CSR 投影关闭 SEIE；foreign ReadInterruptClaim 无 HS read effect，exact request 重试消费 journal 后 B claim 才经原 publication/ACK 完成。本控制没有执行完整 idle loop、独立 survivor process、原 production aggregate 或机器 CSR。

保全的 counterfactual 只让新的 production seam 返回原 Device-pending-only 投影：实际测试 RC101，Begin 分支得到 SEIE=512 而要求 0；green 三阶段全部通过。两个 665-local compiler manifests 只有 device_gateway.rs 不同，差异为该投影函数体；这不是旧提交的 native 执行。开发 v1 的不存在 delivery.claim 字段编译失败仅作诊断。最终格式化后 M1 full suite：1193/0/4；现有 source-order gate 覆盖 Ready scan→Wait expiry→pending reset→deadline 顺序，它是接线检查，不是 native 循环执行证明。

最终 full host：54,143,304 B，SHA `5c9484c100f51800f7b97de67769b0a98bcf68436ad4d6568db970702d7ecb1c`。原 JSON target SoS rlib fresh=false：23,176,648 B，SHA `ff70dc6f6e07c3ddb18e6fa210cea5c3806e438e6210d50627f0131877ac739a`。最终 22-primary manifest SHA `5a2f11525c0388e02b1d47a26981a3fc024eac179d17153d31874ba4b54a5703`；665-local compiler manifest SHA `16010d0eff818d75cc7dba5e4c19605f42071aa19943b2b881aaffc8c3bdcc6f`。三份本片 Rust 修改与 full host/native snapshot 字节一致；本证据和任务文字在构建后补写。没有修改或重新编译 HS。

保全 metadata union 343 份 raw depfile/fingerprint、1036 份引用内容，manifest SHA `a2864bceb0b924d57e478228f454e834ca87d02c49bdf1563541825a97344c40`。SoS 18 个 stack-size sections，SHA `c517dcb9fab58defba193e2ef2d767a2f368e038016653a0944dc636fe433ba1`；均为 compiler 数据，不是完整 process read trace、ELF 栈界或 guest 验收。

清理仅限 owned `/tmp/scriptos-b1-m1-stop-irq-target-20261007`，537,074,327 logical bytes；清理前 actual artifacts、metadata 和依赖内容均保全。冻结 source/dependency/binary 内容去重 2855 个 hardlink，避免重复 268,472,289 logical bytes；没有修改 live source 或 reviewer 文件。

[冻结归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-m1-device-stop-irq-admission.tar.xz)：35,521,436 B，SHA `332272aba98501012688b7d7f1c3b532fcbfc90e968748a96ff8df4d155c4228`。4773 个 payload 文件、2967 个 content hardlink；manifest SHA `ec2af22aadfcc436d969aa13075d846d66e576a9af9471e8ffd2df62dd956b3a`。顺序回读每个 regular member 并核 bytes/SHA/mode，每个 hardlink 只引用此前已验证的相同内容。保全四个 binding 对应实际 artifact，完整 source/logs、metadata、review source reports、runner 与对照说明；其他开发 log 的缺失二进制不作验收证据。解包后按相对路径和 binding SHA 重放 host exact test；绝对 compiler source 路径须对应原 workspace。
