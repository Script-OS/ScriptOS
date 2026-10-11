# F1 ordinary source：Package 实际字节与私有 cache 写入

接续原 `2.1y.3a.1` 的 HS backend 和 kernel resident 占位。本片交付原 Package
完整 checker 的实际选中 allocation、原 query 内 Drop 顺序，以及原 HS journal/cache
resident 槽的真实字节写入。不产生 public Source handle、Package keeper、AS borrow
或 actual current-MM request。`.3a`、F1/F2/E2/M1 继续开放；公开 Native major 仍为15。

## 实际 producer 和原 owner

原 `read_package_range_with` 在同一次 authenticated RawStore 读取中校验完整 mapping、
全部对象 hash、provenance/current trust 和 Native profile。通过 final Ref/deadline 后，
它以 move-only `VerifiedPackageObject` 移交实际选中 Vec、完整 publication、trust epoch、
对象 index/kind/hash；不增加一次 Raw read 或完整字节复制。这里的 ObjectHash 仍是
原 domain、长度与完整 bytes 的 BLAKE3，不是 RawObjectId 或新的 page write digest。

真实 provider 保持该 allocation 到 `receive_with` 的 late BufferDescribe、copy 和 Reply
terminal 之后。`finish_query_custody` 先 Drop allocation，再清原 NativeHeap query binding；
否则实际 allocator 会离开 quiescent query，可能发起 implicit Decommit。旧 query=None
历史校验不产生这个 private content token。它仍是 producer input，不是 physical cache
keeper、sealed approval 或可持久化 public handle。

私有上下层联合切换到 [WorkspaceMemoryGateway v7.0](../../../../docs/interfaces/kernel-abi/workspace-memory-gateway-v7.0.md)：
magic SOSWMG07、body176、canonical304；新增 Write=9 与 length/digest。Write 固定原
完整 CacheResident operation、page_index、GPA 和 exact lease，不进入匿名 Native op7。
Boot private handoff 在原 stopped-workspace/InventoryFrozen gate 内取得 control 与
disjoint scratch snapshot，沿原 FrameLedger、owner tag、resident bit 和实际 RW leaf
预检后复制 prefix、清零页 tail、fence，擦除 scratch 后发布原 authenticated echo。
它不增加 frame、resident/Preserve/virtual charge 或另一个 operation journal。

原 resident 槽在 effect 前保存 Writing(length,digest)，完整匹配回执后才保存 Written。
unknown 保持同一 backing/intent，只能重试同 body；换 bytes/length、Sealed/Released/
ACK 后和槽复用后的迟到 receipt 均拒绝。原 whole Seal 仍只认证机械权限变化。
下一真实 source factory 必须核全部所需页 Written、尾长和同一完整 checked ObjectHash，
沿真实 Package keeper、typed result 与 AS borrow 管理关闭，不能凭 private Vec 或
HS Sealed 补铸 source capability。

## Host：实际原代码与失败历史

所有 runner/receipt 只执行一次，失败后使用新版本；最终 source map 为656份。
最终四组为 shared codec367、原 HS journal/FrameLedger68、kernel1308、services401，
共2144 passed / 0 failed / 4 ignored。

| runner | 实际结果 |
| --- | --- |
| package-producer-host-v1 | default309/0/0、formal+c4 400/0/0；随后独立审查发现真实 provider query clear 早于 retained Vec Drop |
| package-cache-write-host-v1 | RC101：两个旧 codec fixture 缺新字段，action match 未覆盖 Write |
| v2 | RC101：剩余旧 exhaustive fixture 未覆盖 Write |
| v3 | shared367通过；HS Cargo Host 无条件引入 SBI RISC-V register dependencies，AArch64 不支持 a0–a7 |
| v4 | 改用原 HS journal harness；shared367、HS67、kernel1308通过；services400通过/1 oracle失败，test 在初始 heap reserve 完成前绑定 query |
| v5 | oracle 先沿原 Entry 语义完成 reserve；2144/0/4，随后 rustfmt 使14源文件与此历史快照漂移 |
| v6 | 同最终格式化源码，2144/0/4、RC0、全部 source/tool/config pre/post stable；Native81只绑定此版 |

HS harness 直接编译原 `frame_ledger.rs`、`workspace_memory.rs` 和 production copy/zero
core；测试 wrong GPA/lease、unmaterialized、digest 漂移、同 body 重放与 post-Seal/
Release/ACK 无效果。它不执行实际 BootPrivateApertureMap unit test或 Guest handoff。

Package 新测试使用原完整 checker fixture，验证 Raw page/output 改变后实际 owned Vec
仍是同一次 checked 完整 bytes。另一个测试使用真正 NativeHeap/GlobalAlloc 和生产
`finish_query_custody`：query clear callback 必须看到 selected allocation 已 Drop
（live2→1），committed/decommit 数不变。该 oracle 能发现 clear-before-Drop；它不代签
实际 late Buffer/Reply 整链。kernel 测试沿真实 arena/codec/adapter 验证 unknown intent、
不同 body 拒绝及跨 Release/ACK/generation 的旧 receipt 零污染。

原 receipts 在 `target/evidence/ordinary-source-package-cache-write-host-v*/receipt.json`：

- v1：108980 bytes / `6d1e166e3a1951639ebd647819baf443202565e8e4ba77e4d4829378d5574047`。
- v2：108981 / `0fbe6a55d076a1690e3ab3fe617673d9e329bcf1cf655a21a2f26705216497e3`。
- v3：116648 / `23ec9f60dc27805b397c417cb0b8c3378f9e582d2c48531dbe6e314d73d572fa`。
- v4：196712 / `cdf20de41b5363600a72498c9bb56702c5306847b42392636f38ffbc130b2be8`。
- v5：196708 / `b899db9befedf07dd92ca549ac7eee39ca192f0ed3411cb29d060f75894829dd`。
- v6：196709 / `fcac2f073241db0169fd3b5dc39e9bafe77e67be113bce12b664bc5e24ea9505`。

独立 v254 的 producer/query Drop 审查为318245 /
`61f6c6f0203edb04d580e09f6f99d30d5935b65fead204b45c9708c1c0bdcefa`。
独立 v255 final Host v6 full-read 为1073426 /
`1503f12aea82666918161e2ecdb85080f43931fa37b36106c40dc2b0ee63bcb4`：
656源码匹配，116 unique compiler artifacts、4 actual compiler test exe及794 full-read
facts固定2144/0/4。root已实际全文读取并核 SHA。

## Native81 与原预算

同 Host v6 的656源沿原20-call signed producer生成实际 artifacts，RC0，182.888376375秒，
source/tool/config pre/post stable。17个 delivered compiler artifacts沿原链保留；
原13 Native RootImage/SP 证明通过；两侧当前kernel53
roots、bootstrap/zero-frame Restore及frame16拒绝门、原HS13对抗测试均通过。
SYSTEM bootstrap65200、NORMAL65344均≤65536，trap最大236784≤507904；
HS123568≤131072。没有提高任何预算，也未执行普通 source/MM/Guest 请求。

- producer-v1 receipt：2323 / `421fd2bfa1e2fe5a7393461e357644b6385f8b36f3866c391b52edf665f291b4`。
- static-v1 receipt：12970 / `c5c6f94d391e7bd4e76d9326065995eefa484efff9eb88e3ff3438080e009cf2`。
- 实际 `/tmp/scriptos-native81-artifacts-20261011/native-stack-proof/receipt.json`：
  164497 / `8a02d7850e3f0531c832b225f904264e3e8460c49759acbbaeb02d5fbd47da28`。
- Native80→81 原66选定完整 compiler blocks reader-v1：29192 /
  `64251eb22646b0c063fd8819071135158b6c390e16d3281933ceb5cc8c173e19`。

原实际 kernel compiler 仅追加 `-Zprint-type-sizes` 诊断，原 code flags 不变。66选定类型
的 size/alignment 全部保持，只有 `fault::ResidentPageSlot<16>` 的完整 block 增加 content
state；resident authority5820448、runtime aggregate11677696 bytes均保持。不是字段
offset、variant tag、public Source 或 runtime Guest 的 oracle。

独立 v255 主审计全文核验 Host、实际 Native producer/proof/static、原 compiler units
和完整 layouts，接受本片有限产品范围；1137 full-read事实固定。报告
`target/evidence/root-f1-boot-issuer-joint-review-v255/ordinary-source-package-cache-write-and-query-custody-review.json`
为1594441 / `89c7782f303853dcba13d4dd4d5696b54ebb5b50a45fb2b0785e7779d945ebc7`，
root已全文读取并独立核 SHA。SYSTEM audit 的 alias 被 NORMAL 覆盖，原 SYSTEM
bytes仍在匹配 deps unit；SYSTEM assembler/kernel 的历史 alias/unit已覆盖，原 SHA
由 delivered ELF及原 call/Cargo记录保持，不能虚称17个旧 alias全部仍存活。

## Owned cache 清理

Host cleanup-v1/v2/v3 保留原 actual test exe 后分别删除自有 cache
1061321188、557807353、557807527 logical bytes，总计2176936068。原 runner、receipt、
logs、harness、config与 shared registry 保留；没有删除其他 agent 的文件。

- cleanup-v1：8180 / `f374cf2cb940dfee7329a205b1e28fd195808fd9d0e6dfa2df4735b1d3ea66e6`。
- cleanup-v2：3710 / `5bea20174125b5ceef4c15195e3a38f332513316bd70ceb23fba516a424dea9e`。
- cleanup-v3：3710 / `7eb3b30b935ba7878d239e58eb42e4728d86e28c041246010cb58954d622e630`。

Native cleanup-v1 在独立 full-read 后删除结束的 owned Native81 Cargo target，
1652051493 logical bytes。只以 hardlink保留当前compiler命名binary/matching unit与
对应dep-info，共26成员/16630563 logical bytes；历史被覆盖值继续由原delivered ELF
保留。A81的delivered17、native-stack-plan、proof/layout/log/request/receipt/metadata
全部保持，payload137项只stat、前后稳定。实际free22304202752 bytes；删除量不等于
释放空间。cleanup receipt12852 /
`2eec6d44bbf231691bb40faf34aef5c08a029c9da75ca688ac459470a19b2c3e`。

执行证据保持原件，不重跑或改写。SOURCE/raw/private payload仍只stat；本片没有
新增 metadata archive。下一片继续原 producer/keeper、ObjectAccess Close、IPC Move/
TakeResult/undelivered cleanup、current MM与原Reply认证及Guest联合门。
