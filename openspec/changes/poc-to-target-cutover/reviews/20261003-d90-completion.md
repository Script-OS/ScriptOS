# D90 completion 与终态观察审计（2026-10-03）

源码基线 `17a5a4a02e9209c02ebb65ec742b8e45f49bd985`，承接 [MM 请求身份](20261003-mm-request-identity.md)，按 startup/exit §2.17、D130-K 与 Native ABI 的 typed Close/协调者退出条款逐项核对。确认 **[P2] target finalization 提前回收 StartPermit，使仍持有的终态观察不能关闭**，已 [独立立项](../../start-permit-terminal-observation-lifetime/proposal.md)，PROPOSED、未实施。

| ID | task/spec 不变量 | 实现证据与边界 |
|---|---|---|
| D01 | 原 Process generation/ExitOperationId 唯一事务 | `lifecycle.rs:18852` begin_reclaim、`:19944` termination 与 completion replay 沿原 pair；不同 exit 不可开启第二次清理。静态核对，不把私有合成 completion 夹具当真实 finalization。 |
| D02 | typed freeze 一次冻结线程、fault owner 和 wait | 既有 `d90_typed_exit_freeze_closes_published_and_pager_dead_domains_and_replays_exactly` 与 missing-wait/split 负例均通过；前者到 ExitPending 为止，不产生 completion。新观察继续走后续 typed 回收。 |
| D03 | coordinator 的 child launch 纳入有界闭包 | `:17090` 起 snapshot 枚举 visible/reserved/escrowed StartPermit，预检 Prepared child abort；Consumed/Aborted 跳过 abort，但先要求原 permit 可定位。目标先 finalization 后的旧观察会在这里 stale，此后续 owner freeze 的影响为静态因果，未组合实跑。 |
| D04 | 必要 IPC/device receipt 齐全才能 finalize | `:18886`、`:18927` 校验 typed receipt 的 exact owner/exit；`:19294` 起 final preflight 校验 required closure。新观察目标没有 IPC/device 资源，不覆盖这些参与者。 |
| D05 | D130 detach/scrub 与 address-space closure | 新观察调用实际 prepare/commit D130，再逐页提交 6 个 fixture scrub receipts，最后走 typed published final release；无直接 private completion/tombstone seed。receipt/backing 为可信 host fixture，没有执行物理 HiveBase 清零或 remote hart fence。 |
| D06 | finalization 同门关闭资源并铸造 completion | `:19336` 起 prepare published final release 固定 AS/handle/wait/fault plans；`:19796` 原 commit 重验后提交，产生 exact completion。观察核对 kind=PublishedD90，并以原 pair 提交 ACK。publication 为 Noop host 实现。 |
| D07 | **[P2] 观察寿命不能等同 target 资源寿命** | `:19137/:19217/:19283` 的 completion commit 都调用 `recycle_permits_of`；`:20199–20230` 对 Consumed/Aborted 直接推进 permit generation，没有核对 caller 仍持有的观察。新观察保留原 source raw，实际 completion 后仍可 table resolve。 |
| D08 | **typed Close 应能释放已终态观察** | `:14046` close_permit 先 locate 原 permit；`:25269` route 只有 lifecycle 成功后才机械摘表。观察中 ACK 前后两次都返回 StalePermit，source snapshot 不变。通用 Close 又按 capability typed-terminal 规则拒绝，不能作为收口旁路。 |
| D09 | holder D90 的 terminal handle 清理 | `:19447` final-handle plan 调用 `:19524` terminal observation preflight；新观察对 retained permit 的该 preflight 也得到 StalePermit。实际 holder final release 未组合执行，不能宣称已复现整个 PM 退出卡住。 |
| D10 | CompletionPendingAck 阻止 Process 槽复用 | `:20074` allocator 跳过未确认 tombstone；9 项复验中相关 ACK/reservation fixtures通过。它们使用合成 completion/private state 设定，只证明这段 admission/ACK 状态机。 |
| D11 | exact ACK 在下一代占槽后只读重放 | `:19988` exact generation/exit 校验、`:20058` tombstone lookup 与 `:20097` allocator 保留前份 completion；相关 fixtures 通过，含 MAX generation Retired。它不能代替实际 PM DeathJournal handoff。 |
| D12 | BootRoot ledger 先存 exact completion 后 ACK | `production_runtime.rs:4370` published final release 先核 ledger root closure；`:5814` whole-generation wave 在 ledger 保存后确认。已有 C4 证据保持原范围，本轮没有重跑十一根 QEMU。 |
| D13 | 普通 PM 先 journal 再 Native ACK | 限定搜索 `crates/sos-kernel/src` 与 `crates/system-services/src` 返回 114 行/5 文件；未出现 system-services 命中。ordinary producer/PM DeathJournal/ACK 接线属于现有 C5 Native launch tasks 1.2/1.6 和 shell 1.5，不为已知支持缺口重复立项，不据此宣称全仓不存在实现。 |
| D14 | 实际测试数与范围 | 01–09 各 exact 选中并通过 1 项，共 9 项既有 host tests；10 新观察编译失败、未启动测试；11 修正仅测试类型/引用后选中 1 项观察，通过的是错误现状断言。它不是第 10 项正确性验收。18 个声明的只读 inventory 不计为执行结果。 |

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/d90-completion-20261003/README.md)保全 11 条实际命令、原 stdout/stderr、两版 cfg(test) 补丁、声明与源码 SHA。观察复用已保护工作树：HEAD 是 `277731d4...`，与本轮基线之间仅审计提交；旧 bulk 测试改动保留，11 只选本轮观察。原编译失败的两处错误是测试 enum 名与可变引用，均保留；不改生产状态机来使观察通过。

本轮只提交审计、提案、证据及限定索引，未修改主工作树 Rust/manifest/lock、权威正文或 task 勾选。并行 M1 文档与提案保留并排除提交。本轮两个 owned Cargo target 按确切路径清理，结果见证据；已受 pinned 保护的复用工作树保留。C4 phase exit、C5 apply 与登录/shell/普通应用可用性均不由这组 host 证据改变。
