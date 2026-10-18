# 普通 PM 回收观察 Runtime 联合

`ORDINARY-PM-RECLAIM-OBSERVATION-RUNTIME-01`，基底 `df74bf834c2263ac815ee18bce1649915a62b1c6`。
接已提交 Core 原事实读取，只补后续主动推进所需的同 gate 权限与物理来源联合。

## 单一入口与原 owner

改动限原 creator、ordinary PM Runtime 与 formal-current 测试三份 Rust。入口唯一 target
凭据为 canonical nonborrow Coord Process raw；不要求客户端再给 StartPermit。先核 actual
Active/current/sealed PM 五元组与原 coordinator role，再读 Core 原 slot/tombstone；核
实际 Root membership↔普通 System 和完整 workspace。返回既有 phase/epoch/Option真实
ExitOperationId 三个小字段，borrow 不逃 gate，无完整 CompletionRecord 拷贝或持久 owner。

Prepared 从原 ProcessSlot.permit 派生原 PermitSlot，并显式核该 permit.process 等于输入
Process；bare StartFailed 扫原 Aborted metadata 的唯一未 finalized exact target。两者复用
原 retained-owner/seal 校验，并从原 AS object→唯一 lease/key→原 MC retained slot 核
control_epoch、MM process/epoch。原 ProcessSlot 与 Prepared/Aborted PermitSlot 的独立 epoch
交叉校验保留。Live/Term 复用原 execution/termination physical preflight，不依赖已 Close
或复用的 StartPermit。Term 沿原 Term/lease/context/seal 可交叉字段，Detach 后核原 reclaim
witness/AS epoch；不宣称任意自洽 Term 变造都能检出。ACK 历史 Completion 用 Core 完整
closure，原 AS/MC/Permit 已退休时不重建它们。

无 Term 时 exit 为 None，不由 PID/epoch/零值猜 exit，也不为读操作 mint Term。bare
StartFailed 是原 typed FailurePending 的同 gate 机制中间态，生产 StartCommit 在同 gate
立即 typed commit 成 Term，不宣称生产跨 trap 可停在这里。没有 wire、SDK、PM server、
active step、空 opcode、ACK/Close 或容量变化，ABI22/profile/authority6 保持。

## 三项新增实际执行

原 formal-current 测试前缀保持，仅追加三项 source-caller-host 用例；default/formal 两门
不包含它们。

- 原真实 current PM 与 Acquire-before-Start，逐阶段 Prepared→Live→实际 child D90→
  ExitPending→原 inactive D130→Reclaiming→原 backings/finalizer→Completion。保同 raw、
  原 epoch/真实 exit；StartPermit 已 typed Close 仍可读 Live/Term，物理 lease 退休后仍读
  Completion。fixture exact ACK 后原 child LA 正常 typed Close 释放 child1 预算，随后原
  replacement 复用 Process slot/next generation，旧 raw 仍读历史，typed Coord Close 后 stale。
  原 MC control_epoch/unstarted epoch、单 Permit.process 字段、Term context/workspace 与
  child current 时的旧 PM execution 负控均拒绝且恢复原字段；读操作不 ACK、不改表。
- 原 owned StartCommit deadline 失败产生真实 bare StartFailed，无伪 exit；核 control/epoch
  零效果负控，再原 typed failure commit 得真实 ExitPending/Term。
- 人工 Root Coord 仅作入口负控；真实非 Foundation RNG Root 的 context 撕成 System 外观，
  Core 接受而 Runtime 原 ledger membership 拒绝，恢复后推进原 Foundation loss，实际
  Unhealthy 在 INVALID raw 之前拒绝。

这些是 Host 原 Runtime/current/Publication/VM 内链，HS transport/SATP、Core StartCommit、
ACK 和 backing release 仍沿原 Host fixture/seam；IPC 为空、无 Device。不是 Native PM
trap-return、实际 Assembler 消费/DeathJournal、生产 HS 或 Guest。不将旧 Core/raw-generation
覆盖拼成新三项逐一测试所有五元组字段。replacement 故意保留 Prepared，并非清空整个 Runtime。
原 `ORDINARY-PREPARED-LA-CLOSE-01` 的真实 unknown custody/完整 PM→Assembler 终态链继续开放。

## 失败历史与准备诊断

早期未编译 helper 缺 input Process↔selected Permit.process 的显式 join，首次 candidate
前补齐。原计划双真实 Prepared selector 替换测试在正式 child_ceiling=1 下不可准备；v4
实际 filtered 诊断为 2PASS/1FAIL，主链在 derive 第二 LA 处 ResourceExhausted。v5 改为
合法单字段负控并原样恢复；它不能独立证明两份合法 owner 替换攻击已被实际复现。未扩
World、profile 或容量；最初计划与失败收据保持，未用新说明覆盖历史。

v3 完整 SourceCaller 仅编译失败 E0502，未执行测试；v4 仅给新 closure 加 move 修复原
capture，未改 fixture 签名。v5 只改新测试及 cfg(test) getter/seam，生产 helper bodies
自 v2 保持。v5 filtered 准备诊断 3PASS/1592filtered，79.292s，**不是验收**。producer-v2
试复用旧 target 被原 exclusive mkdir 拒绝，未运行20calls；最终用新独立 target，不弱化 guard。
另 v5 诊断 wrapper 的两个相同路径集合因枚举顺序断言在 Cargo 前停止，修成 set 精等后
重跑；未触产品。formatter 仅新范围，旧范围保持。

## 最终全量验收与静态成本

最终同一 candidate-v5 的713 source（3变710同）、producer711 与 authority6 冻结。
完整 default：test result: ok. 1190 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out; finished in 1.57s；
完整 formal：test result: ok. 1571 passed; 0 failed; 5 ignored; 0 measured; 0 filtered out; finished in 9.91s。
完整 SourceCaller：test result: ok. 1590 passed; 0 failed; 5 ignored; 0 measured; 0 filtered out; finished in 515.43s；elapsed 539.815910s。
完整旧名单/result/multiplicity、ignored 全 reason 与三个 should-panic 保持；sourcecaller
仅比 Core 增同三项 OK。全门均 --lib/无 filter，stable/offline/locked、两 test threads、
RUST_MIN_STACK=33554432、jobs2、CARGO_INCREMENTAL=0、test debug0，不拿 filtered 诊断代签。

保存的实际 Host executable 为 Mach-O arm64，71374112B/`3fb3768e886fe3bbda9a2960dfe784bd2b22479823f9db1d81325bbb723be0b2`，
Cargo fresh=false（此字段 false 表示本次重新编译，不是缓存 fresh 命中）。
当前 source713/producer711/22公开 producer 输入与 opaque stat metadata 前后稳定。
agent 不读/hash Source/raw/private key/private handoff；opaque payload 只由原 producer/
compiled Rust parser 消费。

producer-v5 原 request 的 candidate_source/candidate_patch 与 audit_source_receipt 描述误留
v3，原 request/receipt/completed 保留不重写；独立 binding-correction sidecar 钉住错字段和
实际 candidate5 JSON/patch，核两份内容图 audit713/source711、当前源与 completed 精等5，
21份原收据、16份实际公开ELF、15份Native/Kernel compiler receipt副本逐项匹配。该描述
指针不参与实际 subprocess build/runtime 输入选择；不声称原 request 直接指向5，也不
拿旧3的linked值代替最终5。原错字段不触发产品修补或无运行影响的重跑。

最终全新原 machine producer-v5 235.549490s，20calls/完整 Native13 SP 通过。
当前输出 `m1-native22-pm-reclaim-observation-runtime-df74bf83-20261018-v5`，实际公开 ELF：

| 产物 | bytes | SHA256 |
| --- | ---: | --- |
| inputs/system-kernel.elf | 3190168 | fd024d4babff21d161e616da289712b6ec7c952854d5a4215f61ba788802717c |
| inputs/normal-kernel.elf | 3174600 | 5e67f32f1414fd7ca02f6fa0d820d85f23ab15432ad20461cfdf64d3c9853427 |
| assembled/boot-formal-m1.elf | 991248 | 5526894cba7680f115d672f569fd653cc02c0b0ed2b3d106bbb68422a88ba00b |

两新 Kernel 原完整 checker block 与 fixtures 各55门通过，逐 name/value/multiplicity
同 Core；capability98240B、Discover closure19552B、runtime max248400B、bootstrap
65456/65296B、restore0，BSS 各30904320B。原53runtime roots/5boundary/递归与失败门、
507904B runtime+16384B prefix 预算保持；无空 root 或预签未来 callee。actual prefix1008B、
Runtime Discover1584B、thin wrapper112B、shared bound_completion448B/frame0 保持。
Native13/39输出与 PM 两侧64896B/8880a05a…/depth11728≤65264 保持。Kernel 文件各比
Core 增48B，.text/.rodata/.data bytes+SHA 同 Core，.bss 大小同；Boot 总size同而 .text -88B、
.rodata 同size异hash、.data 逐字同、BSS同。旧 producer-v3 三份 system.d 缓存路径曾被
normal覆盖，保存的 actual ELF/compiler receipts 与 dep-info 副本可核，不能称全部旧缓存
依赖路径不变。具体当前 final 绑定见独立 linked-cost 报告。

新 observer/unstarted helper 名称在已保存完整 Kernel FUNC/SIZE 与 PM symbol/stack
inventory 没有发射符号/生产 caller，仅是这些 inventory 的有界缺席，不排除 inline/同义
改名，也不记未来生产成本为零。当前静态门不是 Rust 布局/runtime peak 或 Guest。

## 冻结与后继

证据目录 `target/evidence/m1-20261018/ordinary-pm-reclaim-observation-runtime-v1/`：

| 收据 | bytes | SHA256 |
| --- | ---: | --- |
| before-extended-v2.json | 121433 | c07f3359b9fb45b0cb12fe4a1fdd10cc727073cb4ff12417873880468e9d47be |
| source-candidate-v5.json | 118278 | c95468bd1d951cccb9bb73042cdd5536dfd7a6bcfce2f48ddbdeeb2e8775b53a |
| source-candidate-v5.patch | 38787 | f6e31d982db2cb53cf46e0e1ab950349965917d6eae6ef2dfa076b32628ecd97 |
| review-adjustments-and-v4-execution-followup-v5.json | 2154 | ea26cfa397bb263b68c7e82124433b36b5358974dc9f37a7b235af8dda55386d |
| source-caller-diagnostic-v5/receipt.json | 1224 | aa2f6211c7f08fbb8a404c74f589dd92870637d01677d621eb3eb819716326b8 |
| kernel-default-v5/receipt.json | 1087 | d23fdf4dfa481e6fa9a3d73047f5dcd8274ba87012ab8b614b7376a5abd9849f |
| kernel-formal-v5/receipt.json | 1085 | 5bd303727fcfea44e2bcd7097a32c2b484ffaf8d78fd6f768bb42253e1b38c5f |
| source-caller-full-lib-v5/receipt.json | 1224 | 576c8e3d0b4ce1dd2550e044239e28f59477e62a833cf1cfcf8e0473427de059 |
| resources-v5/receipt.json | 8898 | 9d29e10eacfdbdaac0341e3952ff4074a5025ee2f7ff4e815d86b30343fad168 |
| runtime-test-inventory-v5-luna.json | 6088 | b910a949fd8574e7de9c82000aa411d8e79453c1ecd7d3026491b751e1e88904 |
| runtime-host-rosters-v5-luna-v2.json | 12461 | a83f63ebcfed14908a80b3ae830cff2f922ff67c8fa968cfaabe090a25b320ef |
| runtime-host-rosters-v5-luna-fresh-correction.json | 2526 | 396a38f64a3948db13f349e9783e41d7daa70eee899c2866299fdcf3ee436c72 |
| runtime-source-caller-roster-v5-luna.json | 16085 | d06b3df0271b2d923b96404df685cc9559d09fe3fd81bbf6b9e8a434c5367072 |
| runtime-linked-cost-v5-luna.json | 10270 | 3ab7a4156d088656876ef5ef290e2b169bcfaeede685f615c85788f7d470c4d8 |
| producer-v5-binding-correction-v1.json | 20176 | b7844eb700fdcf1e71f14cd210d93e18b56109fe59ab617905568dcf05af9d09 |
| public-sections-root-v5.json | 4311 | cecc9d583ca024f3c5529b8120f05846baf0b7d858e90b7c6385601c850ba6b6 |

原 producer request/receipt 与 completed、完整失败/诊断日志保存在各独立目录；source-final
与 candidate-v5 JSON/patch 逐字相同。Host roster 独立报告首版误解 fresh=false 的摘要表述
由保留原版的更正收据与v2修正，不改真实 Cargo 事件或执行结果。

Root 冻结三源和两文档；独立 review 通过后 review owner 仅关闭本 Runtime checkbox，
追加三份审查账本，保其他父项开放。链接/两个 OpenSpec strict/diff 核验后单独 commit/
正常 push；清理结束的自有 Cargo 缓存，保存公开工件、build metadata/dep-info、所有失败
收据与原 opaque 输入。

后继按原 target/phase 单目标有界推进，先解决 active bulk current-peer/frozen-target 的
VM/双AS quiescence 与 survivor wake preflight/admit/publish，保原 lease Unknown 重试与
原单 cursor/真实 progress sequence。full journal先收→exact ACK、Assembler 持久 consume/
typed target Close、Unhealthy+Pending整代尾、生产 transport/Device、第7/8/F1/F2/Guest/
M1继续开放。见[handoff](../handoff-20261017.md)与[Core](20261018-ordinary-pm-reclaim-observation-core.md)。
