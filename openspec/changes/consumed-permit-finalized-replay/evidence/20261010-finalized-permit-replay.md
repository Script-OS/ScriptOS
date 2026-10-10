# Finalized Consumed permit 的历史 Commit 观察

本 change 修复普通 StartCommit 的确定合同偏离：真实 typed D90 完成目标后，只要 holder 仍有 exact Consumed observation，就返回原 StartFact 的 epoch/sequence。ABI14 继承的 v13 合同已经规定这个结果。

## 最小修复

`start_commit_preflight` 删除 `Consumed { target_finalized: true } -> StalePermit` 的四行分支，统一进入原 `AlreadyCommitted(fact)`。`locate_permit` 的 generation 校验和 caller table 的唯一 exact Occupied observation 校验仍先执行。`commit_start` 对该 plan 直接返回 fact，执行路径不进入 Pending publication、slot/queue publication 或退款。

现有 `retained_permit_typed_completion_case` 扩展回归，复用 `finish_published_observation_holder` 的真实 typed D90 prepare/revalidate/commit/final release。四个原测试中的九个 retained-observation 分支，在完成后、ACK/可能的 slot reuse 前重试，核原完整 fact、实际 route 的 Started/epoch/sequence，以及 source snapshot、commit sequence、authority usage、对象 retain/release、Process/Thread generation 和 open/finalized permit 不变。原 Close/ACK/slot reuse 路径继续执行；exact Close 后，旧 ObjectRef 返回 StalePermit，旧 raw 返回 StaleHandle，duplicate Close 和一次 generation 回收继续按原测试核验。

该 fixture 的 publication 是 `NoopPublication`，没有独立生产 scheduler queue 计数；无再次发布的结论同时依赖已读回的 cached plan 纯 return 路径。它不代表普通 Native guest 启动验收。

## 实际 red → green 与原门

| 运行 | 实际回执 |
| --- | --- |
| Host64 targeted red | 编译成功；真实 typed D90 后重试断言报 StalePermit。Cargo 101 / runner 1，0 passed / 1 failed / 0 ignored；session 92245，chunk 92ae0a |
| Host65 完整 kernel formal-m1 | RC 0，1256 passed / 0 failed / 4 ignored、0 filtered；session 86417，chunk fb2333 |
| 原 producer37 | RC 0，193.64494625000225 s、20 calls / 17 artifacts；session 76959，chunk 3e67bb |
| Native13 / kernel51 / bootstrap / restore-prefix / HS | 原门通过；Frame16 restore-prefix 反例仍 RC1；gate RC0/session56336/chunk9030e8 |
| Root source/实际 binary/边界读回 | RC0/chunk3c9527，636当前源与两份636冻结源全读；Source64→65精确仅四行 production 分支删除 |
| 独占 Native target 清理 | RC0/session66184/chunk1f1060，删除1,600,255,756字节/2713文件，全部保留产物稳定 |

两个实际执行的 ARM Mach-O test binaries 各 58,138,296 字节，完整 SHA 与 Cargo artifact、运行路径、feature set、stdout/stderr 和 source generation 绑定。Source63→64 的 production prefix 不变，只加入回归；Source64→65 的唯一差异是上述四行删除。当前 Source65 与 producer37 的636输入一致，只有 lifecycle 源与上片 Source63 不同。全部实际 Native proof inputs 和 host dependencies 在清理 target 前保留；清理后再次全字节核其绑定。

独立只读 review v119 确认 red/green、source generations、实际 binaries、cached 路径与 Close 边界，未发现新的有限修复问题；其范围不代签 Native guest 或独立 queue 遥测。

## 前序项目与归档

前序 [terminal-observation-lifetime design](../../start-permit-terminal-observation-lifetime/design.md) 对观察保留与双事件回收的设计继续适用。本片对齐其当前“仅 Move/Close”表述：历史 fact 重放是当前 ABI 合同的一部分。原 `20261005-terminal-observation-fix.md` 及其中当时 StalePermit 的实际结果未改写。

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/consumed-permit-finalized-replay/evidence/20261010-finalized-permit-replay-manifest.json) 固定231个新成员、2216个逻辑payload及1973个历史exact成员引用。两片均不超过原40MiB上限；新归档及两份引用归档均核完整成员集合、payload size/SHA/mode、gzip CRC/EOF和零tar尾。stopped raw disk只记录外部完整facts，没有加入100MiB payload。候选、实际 runner、源码、测试binary、Cargo receipts、RV64/proof inputs/outputs和cleanup回执均可按manifest定位。

该 change 完成现有合同的修复与适用 host/RV64/static 验收。普通 Native Assembly/Prepared/Start、F1–F5、登录/shell、`/app`、`/deps` 和完整 M1 继续沿原开放项目处理。
