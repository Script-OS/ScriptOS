# StartPermit 终态观察寿命逐项复审（2026-10-05）

`3320ef0a002b17249e7c372775e03c32365f9784` 修正了 target finalization 提前回收 permit、使 holder 尚存的 exact observation 无法 Close 的问题。本轮按原四项 task、design、typed Close 与 D90 合同核对 20 个检查点，没有确认新的实现缺陷。在原 change 声明的生命周期、BootRoot host 组合及目标 ELF 静态范围接受实现；原 task checkbox 保留，不新建重叠项目。

[完整证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/startpermit-recheck-20261005/manifest.json)保留同源 Git 输入、命令、原始输出、统计修正、实际 ELF、调用图、栈门与打包产物。此次复审没有执行普通 PM、真实 trap、硬件 scrub/RFENCE、DeathJournal 或用户登录、shell、`/app`、`/deps`。

## 输入与独立执行

测试基线为 `9b0cbb9c5e6deaa7698c43786460a0a7324dc0fc`。554 个 tracked text 路径从该提交冻结，正式构建另加入同提交 target JSON，共 555 个 repository 输入；`lifecycle.rs` 与 3320ef0a 修复 blob 相同。原盘点有 38 条记录、35 份独立的原 change、源码及合同快照（三条重复记录与原值相同，另存对账），区分修复自身五路径 diff 与整合基线。并行工作树的 `boot_generation.rs`、machine profile 和 M1 文档改动没有进入测试副本。

正式构建沿用 `nightly-2026-07-20`、`scriptos-rv64.json`、`formal-c3,c4-memory-import`、原 linker 和 verifier codegen。此前冻结的 51-root recipe 保留其原采集提交标识；其 14 个源码输入已逐字核对，与本轮基线相同。此次实际构建和执行重新记录，未将历史 recipe 的来源改写成本轮结果。

| 独立执行 | 结果 |
|---|---|
| 默认 kernel lifecycle libtest | 155/155，RC0。 |
| C4 完整 kernel libtest | 1,116/1,116，RC0；含 BootRoot canonical final release、Move/escrow、D90 和原错误优先级回归。 |
| Host 合计 | 1,271 次执行、1,116 个唯一测试；两个 host 编译均 RC0。 |
| 正式 C4 kernel release ELF | 构建 RC0；2,452,312 字节，保存实际二进制与编译输出。 |
| 实际 ELF 入口、形状及原调用图/栈门 | 通过；bootstrap `_start` 63,200/65,536 字节，51/51 S1 roots 通过，最大 `formal_progress_generation_exit_rust` 425,232/507,904 字节。六个原 checker fixtures 按预期结果通过，其中 cycles/unknown 的 RC1 是预期拒绝。 |
| 原 `build-kernel-artifact` | RC0；同一 ELF 打包得到 plan 448 字节、image 26,763,264 字节，stack 65,536、page tables 262,144 字节。 |

本轮 audit runner 的尾部计数断言曾返回 RC1：旧正则漏掉三个带 `- should panic` 的成功记录，原 metadata 的 C4 名单因此只收录 1,113 项。libtest 的 1,116 passed/0 failed 和产品命令 RC0 均保留。修正统计直接读取原日志，没有重新执行测试或覆盖原收据；`reconciled-tests.json` 保存完整名单。独立归档校验器首次按错误的 ZIP/map schema 返回 RC1，适配实际 tar/list 后 RC0，两次原输出及适配后的 helper 版本保留在 validation。两次临时诊断脚本错误及最初错误的多行输出假设也记录在 `audit-helper-errors.json`，其原 stderr 仅存工具转录，不声称拥有独立字节收据。

## 20 项 task/spec 核对

| 项 | 原 task 与检查点 | 独立结论 |
|---|---|---|
| SP01 | 1.1；启动权和观察权 | 在原 bounded `PermitSlot::Consumed/Aborted` 中增加 `observation_open`、`target_finalized`。启动已终结与 observation 尚可 Close 分开表达，没有另建 registry 或历史表。 |
| SP02 | 1.1；唯一 observation 来源 | ordinary Commit 始终保留原线性观察；Boot Commit/Abort 在覆盖 Prepared 前检查 Ordinary/Reserved/Published，Unissued 不虚构 holder。Boot reserved observation 的归还仍通过原 Prepared composite。 |
| SP03 | 1.1；Close 先发生 | exact raw 机械摘除后，共用释放点仅将 observation 关闭；target 尚未 finalization 时保留 terminal slot，不提早归还 draft budget 或 launch reservation。 |
| SP04 | 1.1；finalization 先发生 | `recycle_permits_of` 先归还目标资源/预算，将尚存 observation 的 terminal slot 标为 finalized；后续 exact Close 才回收该 permit generation。 |
| SP05 | 1.1；单次预算与 reservation | 只有匹配完整 Process ref 且 `target_finalized:false` 的 terminal permit 进入归还。Consumed 沿原 publication ownership 释放 launch slots，Aborted 不重复释放 abort 已撤下的 token；observation 释放点不归还预算。 |
| SP06 | 1.1；authority 跨代 | 原 `restore_authority_draft` 重查完整 LaunchAuthority generation，旧 authority 已撤销或复用时跳过；观察晚关不会把旧预算转给新 authority。 |
| SP07 | 1.2；普通 typed Close | 路由先按原 HandleTable resolve exact raw，再做 lifecycle Close/Prepared abort，机械摘除后提交 observation release。错误 raw 不借 terminal 状态成功；重复 Close 保持原 table generation 错误。 |
| SP08 | 1.2；BootRoot Close | ledger root 与 coordinator 同代条件保留，exact PM raw resolve 在新增 terminal 状态预检前；commit 摘除 observation 后调用共用释放点。原重复 Close 的 `StaleHandle` 优先级回归通过。 |
| SP09 | 1.2；holder PublishedD90 | 每个原 typed final-handle plan 先经完整预检，再机械 close；StartPermit 随后进入共用 observation release。无需重新定位已复用的 target Process，也不新增跨进程扫描。 |
| SP10 | 1.2；其它 typed completion | 原 close-all 分支先在 HANDLES 上限内 snapshot terminal permits，close-all 后逐项释放；unpublished 分支仍要求 table quiescent。三个 completion commit 均在 Process slot 回收前处理 target permits。 |
| SP11 | 1.2；coordinator freeze/final preflight | Prepared 联合 abort 的 owner 条件保持；Consumed/Aborted 仅在 observation 仍 open 时被接受，closed terminal 返回 stale。原 HandleTable snapshot 同时覆盖 Occupied、Escrowed、Reserved、BootStaged 并拒绝重复对象。 |
| SP12 | 1.2；启动权与重放 | target finalization 后的旧 StartCommit 明确返回 `StalePermit`，不会返回旧 fact 作为新启动成功；finalization 前原 Consumed replay 仍返回同一 fact，无第二次 publication。terminal unpin 仅允许原观察 Move/Close。 |
| SP13 | 1.2–1.3；Process completion/ACK | completion tombstone、ACK 和观察释放独立。新 fixture 覆盖 completion 前 Close、completion 后 ACK 前 Close，以及 ACK 后 Process slot 再占用再 Close；原 completion 不变，新 Process 不受旧 observation 影响。 |
| SP14 | 1.3；真实 typed fixture 边界 | retained-observation fixture 实际组合 typed freeze、D130 detach、六个 scrub receipts 和 PublishedD90 completion。publication 是 Noop，scrub receipts 为 trusted；holder 收口使用一个私有已 finalized Aborted child 状态，不能代签硬件或完整普通 PM 退出。 |
| SP15 | 1.3；Aborted 两种顺序 | authority revocation 触发 StartFailed/Aborted，Close 与 target release 两种顺序均通过，预算只归还一次。该项直接调用私有 `recycle_permits_of`，不是完整 ordinary PM finalization。 |
| SP16 | 1.3；MAX generation | 私有 terminal Aborted MAX 状态在两种顺序下都进入 Retired；旧对象预检被拒绝，不回绕复用。原一般 generation 回收逻辑保持。 |
| SP17 | 1.3；容量与零效果拒绝 | 单 permit arena 中，target finalized 而 observation 尚存时下一 StartPrepare 返回 ResourceExhausted，table 不变；explicit AddressSpace raw 已预先安装，未把 fixture 自身安装误算为生产请求 effect。exact Close 后原请求取得下一代 permit。 |
| SP18 | 1.3；Move/reservation/escrow 与 BootRoot 组合 | 没有改原 Move、reservation、escrow authority，也没有通用 stale 成功旁路。完整 C4 回归包含原 coordinator、BootRoot canonical final release 和 PM 首先关闭 child observations 的组合；本轮没有另加生产或测试 patch。 |
| SP19 | 1.4；目标栈与资源 | 实际 ELF 重新取 symbols、stack sizes、PC edges，使用原边界、固定 assembly frames、递归 bounds 和 51 roots。bootstrap 剩余 2,336 字节，S1 最大值剩余 82,672 字节；均在现有合同内，不能外推后续改动也有余量。 |
| SP20 | 1.4；治理与验收范围 | 原 change 与 umbrella 两项 OpenSpec strict、owned links、archive 哈希读回及自有 Cargo 缓存清理完成。没有执行全 formal/十一根 profile 签名和 guest；普通 PM 接线及用户启动仍由后续 C5 原项目验收。 |

原 task 对账：1.1 的 ownership、两种顺序、预算/容量/退休闭环核清；1.2 的三个 observation 释放入口及 coordinator preflight 对齐；1.3 的新增四个 tests 和原组合回归通过，typed/private 状态层次如上区分；1.4 的限定 host、实际 target ELF/stack/package 和文档门完成。接受范围与原 task 1.4 的后续 ordinary PM/真实 trap/完整用户启动边界一致。

## 工件与后续

实际 kernel ELF SHA-256 为 `4da442ea7c2d3f8d078de8ceed886aff3616de7a8e7d69e6c0d12994a175fb8e`。原日志、漏数 metadata、修正名单及 audit runner RC1 同时保全；没有把统计脚本失败记作产品失败，也没有将修正解释为一次新回归。

本轮仅更新审计报告、证据和本轮导航说明，未改生产代码、原 task 勾选或并行架构正文。归档读回后清理自有 Cargo target、冻结 source/reading 副本和已归档 ELF/plan/image 复制件。下一步继续按原 task/spec 复审 Native trap Rust safety boundary 与 formal profile 工件一致性，再核实际启动、登录、shell 和 `/app`、`/deps` 链路。
