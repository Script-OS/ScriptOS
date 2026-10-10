# Process observation 的 D90 最终关闭（2026-10-06）

## 实现和所有权

原 published final-handle gate 将 `Process` 观察槽视为 lifecycle-owned 的本地观察。实现仅去掉与 holder 相等的条件并补注释；其余产品源码逐字节不变。原 exact plan/snapshot/slot generation/capability 验证、逐槽 vacate、actual closed count 和 Process 不走 external release 的 commit 尾段保留。关闭观察不释放 target 的 Process/Thread/AddressSpace、permit、预算或完成记录。ABI 12 不变，没有新增对象、引用账本或 wire operation。

核对三个合法来源：StartPrepare 向 creator table 安装零 rights/deadline/budget/depth 的 Process observer；普通 Prepared target 的 ProcessSelf 经原 self staging/Commit 发布；BootRoot self 由原 draft/整组 owner 和 generation 门产生。BootRoot producer 的 self-only 条件仍保留。HandleTable 枚举所有 Occupied/published Reserved，失败重核 exact 本地计划；通用 production Process release 为 no-op。production final-release aggregate 仍组合 BootGeneration root ledger，普通 assembler/PM consumer 另按 C5 建设。

## 实际机制回归

复用原 resident-backed host fixture 的完整链：实际 StartPrepare/Commit、fault views publish、Wait freeze、D130 detach、六页 host scrub receipt、published final-release prepare/validate/commit。共同 helper 核验实际 closed count、pre/post snapshot、quiescent、completion replay 和 external retain/release。

- 实际 child StartPrepare 的 foreign observer：child permit Close 到 StartFailed；另一组真实 Commit 到 Live 并 Close 消耗的 permit observation。两种 target 各覆盖 foreign-only 和 self+foreign，holder 正常完成，target 原状态不变。
- 原 self-only、空表、StartPermit 在 completion/ACK 两侧关闭和 terminal child observation 回归保留。
- target Completed：保留真实 StartPrepare 的旧 observer，不 ACK 旧 target，防止 holder 复用它的槽。target Reused：先 ACK，再真实 StartPrepare 复用同槽/new generation，保持新 target Prepared。两例再创建实际 resident-backed holder，经真实 Prepare/Commit 到 Live，将旧 observer 所在整张 exact creator table 移入其唯一 publication table，走 holder 的完整 D130/published D90；actual closed count=1、完成记录和回放、quiescent/snapshot 均核验。旧 completion、新 target Prepared、其 source table 和外部引用保持不变，只归还 holder 自身预算。

完成/复用的整表赋值由 NoopPublication host fixture 提供，未复制或新造 Process identity；它不证明生产表 Move、实际 VU/PM、HiveBase scrub 或 guest 可达。authority/layout、FakeObjects 和 host-issued scrub receipt 的边界保持明确。

## 拒绝控制

在真实 foreign observer 旁插入 unsupported File，整个 published D90 prepare 返回 UnsupportedOperation，表、Reclaiming、completion absence 和额度不变。移除的仅是故障注入项，随后正常 Process observation 仍沿完整原链关闭。

修改 prepared D90 的 snapshot 返回 StalePermit，恢复实际 snapshot 后原 validate/commit 成功。实际 self grant 在 close plan 后 Restrict，保留 Snapshot right，只收窄 deadline/budget；以当前 snapshot 验旧 capability plan 仍拒绝。完成 holder 后独立局部 generation 注入，以相同 actual target/grant issue/close/reissue，在同槽 generation+1 上验证旧 plan，返回 StalePermit且无状态/引用修改。后者是故障控制，不用来生成 D90 receipt。

原 unsupported kind、Prepared permit、MemoryControl、child abort、BootRoot composite 和全部 kernel 回归保留。

## 最终验证

645 个 tracked build-tree inputs 在原正式脚本前重新冻结并首尾相等；默认/C4 host 使用同一最终 lifecycle，profile 同步只改独立派生字段；lifecycle 为 1696293 字节，SHA-256 `3c513e38ed4fc92e5897ace790fefb52133305775b9b221b2c2529a3b1f56e43`。

| 命令 | 实际结果 |
|---|---|
| kernel lib，locked/offline，默认 | RC0；1048 passed，0 failed/ignored |
| kernel lib，locked/offline，formal-c3+c4-memory-import | RC0；1146 passed，0 failed/ignored |
| 两个完整 holder 矩阵 test | RC0；2 passed，0 failed/ignored |
| 原 verify-formal-abi.sh，同源 profile 后重跑 | RC1；14 组结果合计 3690 passed executions，10 ignored |
| strict、格式、引用与 diff | RC0 |

同源原脚本越过 exact profile 比较、cross、实际 ELF、调用图、栈和格式；最终原 architecture-debt 门拒绝 PID 808/800、fixed_megapage 237/236、raw HPA/GPA 624/610。三项 current/limit 与 F1 归档实际 `formal-final-round2.log` 相同，计数规则和基线未改。此前部分正文只列 PID/raw，本片记录完整三项。3690 是跨配置通过执行数，不代表唯一测试数；signed raw、kernel root 回读和 guest 未运行。

实际 15 份 ELF 均保存并独立 readelf：ordinary kernel 1433408 字节，SHA-256 `271c6dd6e8d9ec6828b207331a77d7bf9b9ba83c1cce937b0c3507eea90d3519`；formal kernel 2443896 字节，SHA-256 `e76355a7632485858082648440e39e4ce991231b812f2cd52d540598e148f721`。原 producer 的最终 profile 与 checked source逐字节相同。

## 中间尝试与清理

首个 foreign/mixed test 和其后 49 项 published 过滤回归通过。review 指出当时 completed/reused 只测裸表，尚无 holder 的完整 D90 receipt；因此中止首个原正式运行（RC130），保全日志并补原任务要求，然后重新冻结所有输入、运行完整门。首次完整门又在十一根 profile 比较 RC1；沿[原制品同步项目](../../formal-profile-artifact-reconciliation/evidence/20261006-abi12-artifact-refresh.md)独立提交 `9cb73b95` 的真实 producer 派生字段，再重新冻结并执行最后完整原门。中间状态不计最终正式通过。

早期误用 Homebrew rustfmt edition2024，递归触及两个相邻 anonymous 模块。错误命令、diff 和恢复记录保全；只撤销经归属核对的两个纯格式 diff。最终使用 stable edition2021、skip_children=true；相邻模块产品字节未修改。

[完整证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/process-observation-final-close-integrity/evidence/20261006-process-observation.tar.xz)为 11978528 字节，SHA-256 `bfde1723a2435fa631dc29bbe65eccb3fb2d9640e11bf0bb370defd7db590417`。905 个文件成员，904 个 manifest 项逐项读取验证 length/SHA；645 份最终 build-tree source 与 3 份变更文档副本和工作树相同。动态保全的 derived 快照另标注边界，完整门以原脚本日志和实际 ELF 为依据。

已清理本任务专属 Cargo target：4522 个文件、2572262696 逻辑字节，路径确认消失；共享 target 未动，清理后约 41 GiB 可用。早期误格式化后的本片未提交 lifecycle 草稿曾重建，已提交的 OwnCall guard 保留；最后所有验证使用同一冻结生命周期源码。

本项不关闭 LIFE-1 的普通启动、C5/C7、approved Assembly/Namespace/MM Prepared、登录、shell、`/app`、`/deps` 或 guest；原预算和架构债务基线不变。
