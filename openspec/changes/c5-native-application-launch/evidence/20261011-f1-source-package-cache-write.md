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


## 2026-10-12：Source factory、Package producer 与 assembler consumer 候选

本接续仍在原 2.1y.3a。ABI16/Source 引用、MM 原 Source operation 的公开 factory、
Package v3 acquisition 和 actual assembler consumer 已有同源有限 Host/Native 证据；
ordinary MM 的完整 load-plan/Source admission、目标 AS 创建与取消、实际 death/业务 ACK
和完整 M1 继续开放。本节记录候选进度，不新增完成项。

Package 在同次 current-trust/full-winner checker 内移交选中 allocation，以原 NativeHeap
唯一 MM stream、query Reply/end 和 key-2 ReadBorrowed window 逐页生产 Source。
unknown 或 InvocationClose 失败在 actual callback 返回 allocating checker 前进入原
fatal/D90；所持 bytes/query/operation 保持，fatal 本身不提供退款事实。MM 原 journal
增加一个恢复 cursor，轮询已知 Building/Sealed 及未知、Closing/Sealing/ACK pending，
沿原 Closed 观察退款一次再 ACK；不新增死亡、物理 owner 或费用 journal。

assembler 同一次 NativeLoadPlan checker 产出原 projection 和完整 code-member
ContentBinding，留在原 CollectedAssembly。原 RuntimeAssemblyOwner 在首个 acquisition
前预留 LaunchOperation 与全部 Source 槽；实际 narrow 返回的同一 child LA/end 贯穿
后续各次 acquisition。每个 success Source 保存在原 operation，不能替换、复制或
按 syntactic handle 代签完整身份。实际 Entry 在 post-Ready 错误时进入原 fatal；当前
取得 code Sources 后仍 idle，尚未把 Source custody 或完整 plan 转交 ordinary MM。

| 当前有限门 | 原 receipt bytes / SHA256 |
| --- | --- |
| Package Host v5：8 组 unfiltered lib，4403/0/31；3 组 RV64 check，11 stages RC0/stable | 351827 / `f5bedaed2fc50a0cb71a055d6a55d9ebd8b1620ed725a7dda8f1ae8d820b0e44` |
| consumer Host v2：8 组 unfiltered lib，4409/0/31；含 actual assembler 的4组 RV64 check，12 stages RC0/stable | 371934 / `88023be8810a6d300de02ad61d4adf52581e8945722dbf40c618bbed739ff9ff` |
| Native94 original20-call producer：RC0、185.997868秒、666源 stable；17实际保留 compiler artifacts，188 inputs/139 outputs，13原预算 Stack/SP通过 | 2228 / `37d9de520723c382f9cb55a4be6dd8757878ce6cd881fab2aa911e22945f1d19` |
| Native94 两侧原kernel53与restore-frame16负例、HS stack和原13对抗测试 PASS | 12700 / `27be431e1ce1ee696eb041e933e74d85fb55191b6b37a85c3b0c18ae287e414b` |

Host 原件分别在 `target/evidence/package-source-producer-candidate-host-v5` 与
`assembler-source-consumer-candidate-host-v2`；Native94 原件在
`target/evidence/native94-assembler-source-producer-v1`、`native94-assembler-source-static-v1`
及 `/tmp/scriptos-native94-artifacts-20261012`。Native94 request 的 scope prose 误写 Host v5；
其实际 host_receipt、666 source map 和产物绑定是 consumer Host v2。保留已执行的
request 原件，不能改 prose 后宣称是原输入。

原 sort proof 的递归公式、各输入界和预算不变。Native93 重核并更新 protected pins；
Native94 所用 whole proof 及50 closure pins不变，原 checker/projection 没有新增排序或
递归。两侧 bootstrap65344/65536、ordinary max236800/507904、restore prefix0；
HS boot_start123552、trap0。synthetic Source codec/handle/deadline/owner fixture 只验证
有限控制流，不能代签实际 capability、Source payload 或 physical business ACK。

独立审查接纳以上有限范围：

- v286 Package v5/Native93 与 consumer 源码报告：171162 /
  `4ebc1eaf3bfe6c0d01fdb0d93d70dab4958c0c2cb5627e64a9f2cc2fa0c5a094`。
- v287 consumer Host v2/shared deadline/Native94 报告：188083 /
  `06870271312b8d96437b51177930f83df346a6306447f10c31c8f9761fc8589f`。
- v287 Native94 kernel/HS static 报告：14892 /
  `b43ffc152b96c2bfd3533e8e95f024c8a7917efea2d8eb9d03863a2f5cb57430`。

报告在原 `target/evidence/root-f1-boot-issuer-joint-review-v286/`、`v287/`，以独占保存和
全文双读固定。actual Guest 验证另行记录：原 SYSTEM9 smoke v1 的300秒观察窗口
超时，source inputs stable，前8个 root 各请求/SuccessReady共17events；没有第9回复
或 Source acquisition 验收。receipt17604 /
`1a5e2d1711acd0f8142cf674eb4f875aaacfceabedfd41007cb14c29023f9b86`，原完整目录
`/tmp/scriptos-native94-system-ready-guest-v1-20261012` 保留。历史同类 assembler writer
Guest 的808/1147秒表明应使用足够的外部观察窗口；不会改 kernel deadline、Clock、
栈预算或已执行 harness。

review v288 报告80952 bytes /
`2eafe54b7f4e46012228c5ef197fa6fe28feb06b3470c171321b5f3cad2f7969`确认旧 observer
v1 的 stop point 缺口：Invocation Close 发生在 Reply decode、expected length/permission
核验和原 LaunchOperation retain 之前，56-byte TakeResult 不能证明后三步成功。原 v1/v2
只执行 synthetic reducer 门，保留原件。新的 v3 在同一 assembler 的下一次 Source Start
或完整循环后的 idle Clock 处观察实际接续，并从原请求保存的 public trap frame 读取
返回，以覆盖 InvokeStart 先恢复 Package 的调度次序；21 synthetic reducer 正反门通过。
v3 harness46669 bytes /
`efd023fc49978d1d8388e5c113743454b3fc6bbf9c07e80714c1c1b4e81a2cd6`已开始独立的
1800秒外部观察，实际于666.187924秒结束FAIL/RC1（非超时），666源 inputs stable。
23events包含9canonical SuccessReady/post-nine restore及首个actual AcquireSource Start
成功，随后实际MM/Package/assembler之一在checked retention前ProcessExit；没有factory
事件。receipt18797 /
`cdd6b2046c6f5a6cd1f74ceeff90507d381091b01047a9365b46537f76a91341`，原目录
`/tmp/scriptos-native94-source-acquisition-guest-v3-20261012`完整保留。v3没有捕获退出
role/status/reason，不能推定失败原因；新v4增加failure-only public frame退出记录，
success reducer与21 synthetic负门保持，actual结果待收取。只读 public frame，不读取 Source payload、
私有 layout 或 raw disk 内容；descriptor revision/index/Action、全部 code Sources、
ordinary MM 与 death/ACK 仍不在首个 Source 观察范围。原九 Ready smoke或Native93
不能代签该门。

本轮仅清理已结束的自有 Package Host v1/v2/v3 编译 cache，删1417479568 logical bytes；
保留12实际 test executables、全部日志/失败 request/receipt/harness/config，protected
inputs stable。cleanup receipt411 /
`50ec6b304ff9c1dfacce05055468c813572b33c31c0b51332149036b59905904`。reviewer要求的
Host20/Native92、Package v4/v5、consumer Host v2及Native94原编译产物继续保留；
实际磁盘剩余约15GiB，不清理其他 agent 的文件。

当前 ABI16 文档同步项2.2b已获 v289 独立内容/范围 PASS；报告126995 bytes /
`bd138460489ee90b2cd706365810238e72abda26bc6136530aa15497c17436f5`。
限定 current-doc strict 的 stdout/stderr、前后全文 pins 和 receipt 保存在
`target/evidence/abi16-current-document-sync-v1/`，receipt4166 bytes /
`be725efcd4ccdab27b2606c2bee74071530bbe722bb5ed17edd46ffd03d5a9cd`，RC0/inputs stable；仅关闭该文档子项，
原 Source Guest、3a、ordinary MM 与 M1保持开放。

Source Guest v4 增加 failure-only public ProcessExit frame 诊断后，实际于
676.359907秒FAIL/RC1（非超时），666源inputs stable。receipt19027 bytes /
`d365d60b554bb4de8957c75c7d3e9c720778db5c0d10b6018b3ddfa2406eb355`，原目录
`/tmp/scriptos-native94-source-acquisition-guest-v4-20261012`保留。24events包含原
9canonical Ready/post-nine restore及首次AcquireSource Start RC0；actual role8 Package
报告ProcessExitDeclare status7=OperationDenied、reason8=Receive，尚无factory事件。
这些是调用方报告的退出参数，未单独证明哪一kernel/provider admission失败。fresh v5
在failure时补最后32次Package CapInvoke的public request/result words，仍不读payload或
私有layout；成功reducer不变且原21 synthetic负门通过。

v5 实际于727.472104秒FAIL/RC1，非超时且666源inputs stable；receipt32738 bytes /
`b3874719e75366a0959f67548078c6bea95451d15311f8fab7277d025b3b0b28`，events8726 bytes /
`0ceb16809d58acb8deee20d513919f6bef24767847084aed678f9552ef547e6d`，原目录
`/tmp/scriptos-native94-source-acquisition-guest-v5-20261012`保留。25events仍含9Ready及
AcquireSource Start RC0。failure-only Package环形记录共79调用中的末32次；其前31次RC0，
随后真实MM Endpoint slot4/gen1收到op9 Start、inline2、attachment1、inline=[101,20728]，
返回[7,0,0,0]。紧邻的真实Snapshot192与Snapshot72 descriptor均成功，后一返回句柄
正是该Begin的descriptor；随后仍由Package以status7/stage8退出。不读取descriptor bytes，
不宣称记录之外的47调用均成功，也不从public status独自推断kernel内部拒绝分支。

v291独立静态审查确认Snapshot READ ceiling为budget0/depth0，原Begin wire、NoBulk gate
及Source validator却要求1，已先登记原3a。报告30546 bytes /
`1d883d2ad86b87d4f0dc173a6f5b769ce1b93da3ec8b885802bf07b77eabbaea`，终态补充17301 bytes /
`61ced576ea43f09bda52bf6788ca5ddfaf8660e6a6b6ebb4548c21b72d73521f`。
修复候选统一Begin READ/Borrow与shared/kernel/machine NoBulk budget0/depth0，Source
validator用units0；Write仍保持真实bulk预算/units1，MemoryControl本身的授权不变。
Host首轮的Package fake旧预算断言及新增IPC test错误方法名失败记录保留；fresh Host v2
已用实际snapshot_control_buffer mint/grant通过prepare-abort、commit-Receive-reply和
nonzero/bulk-entry拒绝。原8组未过滤Host共4411 passed、0 failed、31既有ignored，4组RV64
kernel/Package/MM/assembler check均RC0，146.157516秒、inputs stable；receipt365582 bytes /
`0902ea9ee5d6706343a4a26f2c2e413f5b93986e495db217eff0bb0e57af0805`，在
`target/evidence/source-begin-control-budget-host-v2/`保留。默认与formal kernel均包含真实
Snapshot新回归，原wide-parent回归继续验证expiry/revocation。仅为Host机制验收。
sort证明仅更新该codec的完整source pin，原53个保护输入、
13个历史graph的sort边界与递归公式复核；v1/v2观察器比较/计数错误保留，v3 receipt18598 bytes /
`a7ea31e97b373c08795d1ae09da2c4663718504075f7274697c3379ea7cbd86a`通过有限源码审计。
v292独立报告37367 bytes /
`00781488e5a65cb756b362bc8d6cec4726fafb8b79008b9ddf522804b7951ef4`接纳有限Host机制，
复核sort证明的53 entries/50 unique paths；原helper除该codec指纹外可逐字节重构Native94。
同源Native95原20calls producer已PASS，181.071182秒、inputs stable，receipt2215 bytes /
`aba02b8e7e0a38c1f07fc10411c7720fc3ddb789ea3aeaa2a674c753c83c0ba8`；source commitment
`2e9f6bef893b7f29d4aa19d675e5eff52e7de07bbd9fade94e92a7d370771dd7`。
原两侧kernel53/bootstrap/zero-restore及16B负门、HS13静态门均PASS，receipt12645 bytes /
`28c6d863341b5a448576787ca68e82404e2aec6a0c8a3010e471c39b279e20c1`；仅为linked/static验收。
实际Guest v1在`/tmp/scriptos-native95-source-acquisition-guest-v1-20261012`于733.703534秒
FAIL/RC1，非超时且同666源inputs stable；沿用Native94v5完全相同的48257-byte verifier，
21合成负门PASS。receipt19174 bytes /
`5f3f044b7c3315fb4d4dad025fe3cbb20c700ab07a95c052de44461ffd8dad1a`，events3400 bytes /
`e749d155725540509cf8144996731e0919cb38c1080531b2e775ad67a82d3d0b`。25events包含9canonical
Ready/post-nine restore、实际AcquireSource Start RC0，随后真实MM MemoryControl op8
SourceFactory调用返回status17=StalePermit；未返回Source identity/Seal/保留终态。
该公开结果证明进入了新的拒绝点，尚未单独证明内部拒绝条件，也不签完整Source获取。
fresh v2沿同一Native95产物、原成功reducer与1800秒预算，仅在实际SourceFactory trap在途
启用从交付ELF的nm/objdump导出的146个原gate入口/条件分支PC，失败时记录最多256个PC/RA
控制流观察；不读参数、私有状态或payload。新verifier56287 bytes /
`63d6241a5196352988c6a675cea0f222e03915e15ff11275ca6f563f6477fe84`，原21合成负门PASS；
实际output为`/tmp/scriptos-native95-source-acquisition-guest-v2-20261012`，再次冻结666源。
Source Begin预算子项、ordinary MM、3a与M1保持开放。

仅清理已结束的自有Source Begin Host v1 cargo-cache，删除662479628 logical bytes；6份
实际test executables经完整hash核对保留，原request/receipt/harness/config及全部日志不动。
cleanup receipt3131 bytes /
`3d9d4845d5917df2e114fc37886d10d995be9b152b430bf6ca5b33a76a23d825`；Native95、Host v2
及已承诺的其他历史产物继续保留，其他agent/未知缓存未删除。

v293独立报告36031 bytes /
`5a2bce0eb0b9077678b0a592fe9dd1c1903ae3bb8064eb967bbb26f03d8279cb`接纳Native95有限
producer/static结果并确认运行期Source caller误用boot整表publication校验；已在原3a
单独登记unchecked修复项。fresh Guest v2于747.657319秒FAIL/RC1，非超时且666源稳定；
receipt26405 bytes /
`73d21fdbfc695f8894c436f0c705fbedf38450b4932c1e1ed1878936679e3009`，events7729 bytes /
`099c3c6f07e9ddd96ff45e8d8948f18911edd284f0425a2190b317977e936767`，26events仍有9Ready、
AcquireSource Start0和首次SourceFactory op8 status17。失败记录53个PC/RA点经过MC preflight、
进入Source认证后返回，未经过后续provenance/policy的实际函数入口；仅定位认证阶段。
v2生成器误用下一个nm地址作为函数末尾，被局部`.Lpcrel`符号截断，漏掉认证后半段及
bootpublication调用位置。原已执行harness/receipt不改，不能声称已观察具体拒绝分支；
后续诊断应按实际ELF函数st_size生成完整范围。

该有限定位结束后三个实际进程11162/11177/11178均已退出，才解冻并实施caller候选。
原BootGenerationLedger的pure validation复用current started-root/materialization receipt、
Package root/entry、generation与Ready；Source composite调用同一门，原真实Reply/Invocation/
route/audit/keeper/grant/Borrow/ContentBinding检查保持，boot/首次Ready整表publication门不改。
Host新回归沿既有真实boot lifecycle/typed initial table/StartCommit，验证真实mint Buffer的
运行期表增长及Close后slot generation变化不改变current caller身份；source/Ready批准输入
仍明确是fixture，不能代签实际Guest或完整op8联接点。wrong root/entry/generation/epoch/Ready
拒绝与既有真实Snapshot IPC Start新增caller Invocation/StartFact不变分别覆盖。
Host v1八组均PASS，共4413 passed/0 failed/31 ignored；随后的RV64 kernel check因提取门后
残留旧`blueprint`局部引用而E0425，RC101，141.217013秒、inputs stable。receipt307929 bytes /
`1cf17296f89ca4e396c2e0f8dfcc51db0688bc4e1e57a8b2bac13772f132172b`保留；用已核exact
Package root index修正该引用后，fresh Host v2重新执行原八组与四RV64门，未签Native/Guest。

磁盘一度降至约4GiB，随后仅清理已结束的自有Native91–93 RV64 Cargo中间物，保留原路径
Native executables/.d、全部最终artifact/log/SP/stack-proof/compiler-layout/Host debug/producer
和request/receipt；Native94/95及当前Host缓存不动。Native91删1462499394 logical bytes，
22 executable/dep保留，receipt393 /
`b70622489a1fb9f9e86f778270afad1c4af715e475592483a2f82c1c412b7c62`；Native92/93删2925454266
logical bytes，44 executable/dep保留，receipt395 /
`bd8bdc9d073afbea52ac46e52faaa53f8c7badac0206926190731857b5989d97`。所有protected全文pins
稳定，其他agent或未知缓存未删除。generic ProvidedInterface的NoBulk Buffer可表达性仅作
独立后续审计记录，不归因本次status17或混入此caller修复。Source caller、Source Begin预算
子项、ordinary MM、3a与M1保持开放。

### 2026-10-12：Source caller 候选的 Host v2 与 fresh Native96

修正残留局部引用后，Host v2 从同一 666 项完整源映射重新执行八组 unfiltered lib 与四组
RV64 check，全部 RC0，151.072357 秒、inputs stable。测试总计 4413 passed / 0 failed /
31 ignored；formal 中两项 caller identity 回归与 default/formal 的真实 Snapshot IPC Start
回归通过。request 120015 bytes /
`1b752c871346b9bc026a3a454ba26114293232fd711910fe56992e824a14b5c7`，receipt 367963 bytes /
`77aa131134a9b921205a1778f5db6bd86ede27c51cade62591a7aa09566b12be`。

独立 review v294 原件 19532 bytes /
`0cec0fad501cfd9fed47eaa8711855850411f45fc732c684c540a1df0e317a16`，复核前述纯身份门的
有限范围，并指出原 Native95 v2 三个函数的 next-symbol 区间截断；它只接纳实际认证阶段
失败定位，不声称已经观察到具体拒绝分支。原已执行观察器、请求与失败原件不修改。
fresh Native96 使用 Host v2 的 exact source map、原 20-call producer、预算/签名/工具链与
compiler-layout 诊断包装；后续失败观察按本轮交付 ELF 的实际 symbol st_size 导出完整
函数范围，绑定 exact kernel hash，仅记录 Source 失败时的 PC/RA。原成功 reducer、21 项
合成拒绝与 1800 秒实际 Guest 预算保持。此处 Host 结果不代签完整认证联接点、真实 Source
保留、ordinary MM、death/ACK、3a 或 M1；对应子项仍开放。

Native96 原 producer 完成 RC0、190.310980 秒、source stable；20 calls、17 个实际 ELF，
source commitment 为 `ffb693c6798222e96dfaeb413ccf9bb44cc1c24f2f45ea71e858ef8e09486e83`。
producer request 116356 bytes /
`9b2b670397ae14c561cca293583785fdb51eb902265daccddf285b4c8f8766bb`，receipt 2279 bytes /
`8e1ea881689dfc245f0fd3bdea5f9a586a39a93e2ebb990b444abe0deb9661a2`；完整实际 compiler
layouts 保留于本轮 `target-layout-calls/59286`。两侧原 53 kernel/bootstrapping/zero-frame
restore-prefix、16B 负例与 HS 原门/13 项对抗测试 PASS，inputs stable；static receipt
12836 bytes / `79300a266a92f48b738df2ec7feed3a5a31114523df4b209e2650668514fa6f7`。

新观察器生成 v1 因 demangled 泛型方法的 `::<...>` 未匹配而在启动前失败；原请求、符号表、
已导出的 auth 与失败记录保留，未执行 Guest。fresh v2 从 actual st_size 导出完整七函数，
auth 为 3678 bytes / `[0x8b0da,0x8bf38)`，全部末指令与函数结束相接；220 个诊断点只在
实际 Source factory syscall 执行期间启用，只有公开返回失败才输出 PC/RA，绑定 exact
kernel bytes/hash。两段原成功 reducer 字节相同，21 个合成拒绝通过；verify 60236 bytes /
`7642d7c718e95c1a346fa841ac397ab77579a9c1519915684bba2ad7da60ca5c`，derivation 9327 bytes /
`3512040ce185300468129156fd57687492f3185a1c119e8bcf28da01ed1929de`。实际 Guest 使用本轮
原签名 producer seed 的新 raw copy、1800 秒预算，在独立目录
`/tmp/scriptos-native96-source-acquisition-guest-v1-20261012` 运行；结果未定，不提前验收。

独立 review v295 原件 51649 bytes /
`bc628c317f8d253e8054cbfb5aa67ce024674ed11947ce55329064586af6b380`，有限接纳 corrected
caller 身份门、Host v2 和当前 Native96 静态结果：全部 666 源映射与实际 producer/current
相同；188 inputs / 139 outputs 全 pins 核对；原 13 Native SP 限额与最大值不变；完整
compiler layout 7145 blocks / 7143 unique 在保留重复块和顺序、仅规范化 source line
坐标后全部 fields/size/alignment 相等。53 protected inputs / 50 unique paths 不变。
这不接纳仍在运行的 Guest 或未交付的 ordinary MM。

随后其他进程使可用磁盘降至约 2.65GiB；只清理已结束的自有 Native94/95 RV64 Cargo
中间物，删 2926830033 logical bytes，保留 44 个原路径 executable/dep、全部最终
artifacts/logs/SP/compiler-layout/native-stack-proof/Host debug/producer 与原请求/receipt。
删除前记录 compiler-artifact pins，所有 protected 全文 pins 稳定；receipt 395 bytes /
`3e094721ba5976c16865a250053ea5cbcf9ae07be46eb63653acc8ed27e90acc`。Native96 与当前
Guest、其他 agent 或未知缓存未动，可用空间回到约 5.32GiB。

### 2026-10-12：Native96 实际推进至 Seal Start，guard-only MM shape 拒绝

同一 Guest 非超时 FAIL，839.947735 秒、inputs stable、RC1；receipt 37965 bytes /
`1b3208a117a13804a34cadbca9f36ce1d709194d1fcbb678f0f90a0fe27a670c`，events 12341 bytes /
`1b97fb36ae0180c483b51099b94affaa086369ac705a3199e08ca07f2afc8619`。实际 9 Ready 和
post-nine、AcquireSource Start0，随后 13 个公开 MM Source control op8 reply 都 RC0，
SourceIdentity 始终 4294967296 / Building1。当前 observer 不读取 action/body/payload；
Begin、六页 Write 和期间恢复 Query 的分类只能沿同源原 producer/registry 顺序关联，
不能把公开 op8 本身当成独立 action 观察。已推进到实际 Package Seal IPC Start：MM
endpoint slot4/gen1，control `0x2010000000b`（op11、inline2、attachments0），原 request
`[108,146]` 与 32B immutable descriptor Buffer，返回 InvalidDescriptor11。实际 Package 在 ProcessExit handler 入口的退出请求
words `[2,11,8,0,0,0,0,2]`；未发生 Seal、Source result Move、TakeResult/Close 或
assembler retain；此退出请求不代签 kernel D90 接受或死亡结算。driver/QEMU/GDB
61567/61585/61586 均已退出后才解冻产品。

静态核验发现原 `validate_formal_ordinary_invoke_start_request` 的 MM zero-word/
no-attachment 分支强制 descriptor INVALID；SDK 的原 outer Own guard 则必需一个32B
canonical immutable header。原 IPC 已允许 guard-only header，并核实际 Reply/current
caller、clock/deadline、parent Pending 及commit前重验；外层 frame 门应允许这个 Buffer
selector进入原完整解析，不能凭零 attachment count 判定没有 guard。此缺口先在原3a
登记，再作最小修复；不引入新 scope/grant/journal，不放宽 Block/RNG plain门。完整 Source
与 caller/Borrow/Move子项仍须后续同源实际联合验收，当前不开勾。

Guard-only 候选仅修改原 MM 外层 frame：zero-word/no-attachment 操作允许 INVALID 或
Buffer selector，后者仍必须通过原 IPC canonical/context/Own policy/实际 Reply/current
caller/parent/deadline/final guard 门；Block/RNG 的 plain descriptor 规则不变。三项新增
回归分别覆盖 MM 可选 selector、Source Seal/Query/Cancel 的32B shared guard-only codec
和原真实 IPC 的无 context 空 header 零效果拒绝；既有 guard-only fixture 明确核32B并
复用原成功、cancel、expiry、wrong flags/caller/Reply alias等边界。没有新增生产 IPC
逻辑、grant域、scope实体或journal。

fresh Host v1复用原 caller Host v2 runner：执行 request中的历史scope文字仍提caller
repair，原件不改；本轮额外 guard-only 范围由独立 candidate/spec 注册与 exact 源映射
关联。八组 unfiltered lib为4418 passed / 0 failed / 31 ignored，四组 RV64 check均RC0；
146.944606秒、inputs stable。request119991 bytes /
`46e3ef0a7775e9c57a9886b68be6fbd35f7f22d525d4c9b1d71d95b50ab4d0d0`，receipt363200 bytes /
`c1111e374e9f089fb25f997286f5052fa6919d7f15f29ae692584037799b5ef7`。当前 Native97从
此exact666映射执行原producer与预算门；未签新Guest。

独立 review v296原件52418 bytes /
`84cf35fda48a243763728fe5a8ace5acfbe38bd01be00b49e728c896fe7bc30d`，有限接纳 Native96
七个实际函数 st_size与220个条件分支/ret点、原success reducer和实际非超时失败；确认
原MM guard-only scalar shape静态P1，但当时尚未复核新候选。SourceControl action仍不可
从当前op8观察独立分类；退出请求不代表D90接受或费用结算。

另按用户磁盘优先级清理已结束的自有caller Hostv1/v2中间物2179686035 logical bytes，
保留16个实际测试executable及dep在原路径，全部evidence/request/receipt/log/harness/config
不变，registry/git symlink目标未动；receipt430 bytes /
`9e71ea24794cc8a78ca2fd10dd314868ea6a1fe53f09a076a819fdfda65db327`。

v296单列的P2事实表漂移在原3a登记，独立更正design现状四行：CollectedAssembly完整
projection/bindings、原LaunchOperation/source槽、Source acquisition候选与目前实际Seal
Start拒绝、MM原32槽Source identity/phase和未交付的full input/Source read/check/ordinary
operation。没有新方案；文档scope只更新当前事实，ordinary MM与完整3a保持开放。

Native97 原 producer RC0、185.501886秒、source stable，20 calls/17实际ELF；source
commitment `89463b85c9443d3eca55633fc73c48838bbb9a4c9cc93c92c384086a00b183d6`。
request116527 bytes / `dc50732dbd6e2e987a65c6329ed04da7d34d7865dd0d4bc3b90c3236f105938d`，
receipt2207 bytes / `eb9ce106897f16f03b486a5eae6bedb55fa2a712f4f8c57330b63159a29d1b93`。
两侧原kernel53/bootstrap/restore0/frame16负例、HS原门与13项对抗测试PASS，inputs stable；
static receipt12619 bytes / `8b08d9a2d79037d3cb27cd3229ad3643ef58242874b452dd7ee3eae8195ce72b`。

独立review v297原件51118 bytes /
`c3b26f5954f9f9636cb89ee90a2bb653cc2833c78b45f1fbd9ab81248a1dc375`，有限接纳两文件
最小候选、4418/0/31及四RV64、Native97原13 SP/188inputs/139outputs/原53 protected、
双kernel/HS原预算门与当前完整st_size观察器。完整compiler layouts为7146 blocks/
7144 unique，原7145 blocks的field/discriminant/padding/alignment与顺序保持，仅source
line坐标改变；新增一个0B/align1 closure直接对应可选Buffer predicate，不增加存储状态。

本轮观察器verify60236 bytes /
`e41d75b5e7bab4c0d8333a00e3a0a485c6f9d60470b53933474d35e57a5a3989`，derivation9327 bytes /
`0aa7f879f33ffbae174c511c8828988e7c3fd486eb240e8c23f26cad7570e4b4`，按本轮交付ELF生成
七个完整st_size区间与220点，绑定exact kernel；原OBSERVER/success reducer不变，原21
合成拒绝同pin通过。实际Guest在新目录使用fresh producer/no restart/1800预算运行，
目前实际九Ready/postNine与AcquireSource Start0；Source终态与checked retain仍未验收。

P2现状表已获v297独立接纳，与已有一次strict OpenSpec/diffcheck RC0相符，只勾独立
事实校正子项；Source guard-only、完整Source、ordinaryMM与3a仍开放。后续MM完整checker
还需要同一选中完整composition的PackageInput/图、namespace/部署策略及精确Assembly/
source/target引用；当前sealed code Sources和unverified projection不足，不用其claims
代签独立完整plan检查。

### 2026-10-12：Native97 首个实际 Source 获取与 retain 接续 PASS

同一原签名 producer seed 的 fresh Guest 在911.335509秒内非超时PASS，gdbRC0、inputs
stable；58 actual events，九canonical Ready/post-nine、AcquireSource Start0。15个实际
Source factory op8 reply同一SourceIdentity4294967296：14次Building1，最后Sealed3并
唯一交付tag21 Source5910974527701010。随后原AcquireInvocation844424946909194的
TakeResult返回56B、Close0；同一actual assembler frame1228185384进入下一次Source
Start，原success reducer据此确认前一Source的Reply decode、expected length/permission
校验与原LaunchOperation retain已接续。此结果不独立读取Source payload或descriptor
revision/index/Action，也不代表所有Sources或ordinary MM已完成。

本轮receipt25595 bytes /
`05c107ce5722496165501698d3affb25f968fcf9b6a67c32c620613a9631f758`；request13845 bytes /
`1ee50100e7e05e44f136811ca9b97dad12df0672bd5752fb34b1a9cc4e3012f6`；events7803 bytes /
`8cd5d18fe0738c3643a00da618dfd5f4d4c639e8ddcc3ea5e65086c9122853dd`；inputs-before136313
bytes / `32a3339df5af9cb0d210c5672db9593ad1534dec1cde3dc193c57b0083cde4c6`，after136313
bytes / `067e85161e1a8ab253d644efe0aecbaf5a3bdfa313b3eeb61f6b4b0c24d7d776`，原before/after
schema由harness核current scoped inputs稳定。driver/QEMU/GDB97265/97284/97285全部结束。
原Native94/95/96失败、请求、观察器和预算不改；当前保持产品冻结等待独立终态复核。
这里只请求有限Source预算/caller/Write/Move/guard与首项retain联合接纳；source producer
完整业务、未知终态与实际death/ACK、ordinary MM、parent3a与M1仍开放。

### 2026-10-12：首 Source 有限交付关闭范围与提交

独立 reviewer 已终态复核首 Source 的58个实际 events：九 Ready 后实际 Seal/唯一 Move、
同一 Invocation 的 TakeResult/Close 与原 assembler retain 后下一请求。当前4418/0/31、
四RV64、Native97原13 SP及双kernel53/HS13预算门共同支持关闭 Borrow0、MM Own
guard-only descriptor、Write runtime bulk read admission 和首Source consumer保留观察。
运行期caller身份与exact Move修复的正向链已通过；其针对性失败路径仍待补充，相关
子项保持开放，不用通用IPC/ledger边界测试代签整个Source composite。

本次只交付已验证的Source/Native ABI16接续。完整producer/全部Sources、未知保留、
keeper死亡/physical业务ACK、ordinary MM真实request/Source读取/完整独立plan检查、
parent3a和完整M1均继续开放。提交仅纳入166个root拥有路径，reviewer的22个文档路径
保持原未暂存状态。磁盘当前约11GiB可用；未删除本轮Native97、Guest或任何执行证据。

### 2026-10-12：v298终态复核与下一项Source Move缺例

独立v298报告50336 bytes /
`cf5dc89659f87ef48e82736526a92263e9599856b24da52cf8a5b976c450c7b3`全文pin复核，
确认四个有限子项关闭，caller/Move的已声明负向、producer/ordinary MM与M1开放。
Source/ABI16提交`9bdff0022ad29c377bb0b7bc34265a2c5a3be8f5`已推送origin/main，
166个root路径与22个外部文档的排除/全文不变证据保存在commit-push-receipt。

Native96旧编译中间物清理v1在写request或删除前因producer label缺少runtime词失败，
保留run/failure；fresh v2核原producer请求/成功receipt、final ELF/.d/完整compiler
metadata与保护日志后清理。v2 receipt392 bytes /
`a7f6d1d02e143cbbcec1411c7c586d8ef289c99ac0817c4ddb35df1a44c03d1e`。
Native97、实际Guest与全部历史执行证据不动。

下一项复用既有真实Source owner/IPC Move fixture，在原表/Invocation事务验证v298
列出的非零bounds、wrong escrow/reservation/op、lost result与terminal race。先注册再
改测试；本片禁止修改生产Move实现或用SourceProducerKey预约回归替代Reply result
Move。测试夹具中的内容与HS transport仍明确为合成，不能代签实际MM/Guest负向。

### 2026-10-12：Source exact Move有限失败路径回归

本片仅修改capability与ipc_core的原cfg(test)模块。相对已推送的`9bdff002`，
两个生产前缀分别为152035 bytes /
`bb63f652d569760408aa9f1e9a2b359d7e1429a60adbc2eee6d4c773fe88d05d`与267615 bytes /
`bc0d8bbb53b9d8c39721f003fef13abe0577a291a0f2b0d8a7f42f99ee1d155c`，逐字不变。
`target/evidence/source-move-negative-host-v4/production-prefix-proof.json`记录该有限范围；
不新增Native或Guest执行声明，原Native97产品与实际成功链保持同源。

实际Source/原IPC Start→Receive→Reply回归分别拒绝非零rights、deadline ticks、
clock_epoch、budget、depth；用另一实际Invocation核错operation，原tables与Source
observation不变。原prepared Move的abort恢复同一完整grant/slot generation；commit
后provider不可见、caller在Take前不可见，原Take只交付一次。lost result按原terminal
查询，重复Take拒绝；最后Invocation.Close可放弃未取结果。cancel-before-prepare与
cancel-after-prepare均沿原Reply/Invocation收尾，无第二Source引用或未清reservation。

私有表关联测试仍明确Invocation selector为夹具。它在实际Source与原Move reservation
上逐字段漂移escrow operation、reservation operation/source slot/generation/published/
mode及双方revocation stamp，核原preflight精确拒绝且零修改，恢复注入漂移后原abort
恢复预备前快照。本地Move引用排空后原cache keeper仍持引用；只释放夹具keeper后才
核原零引用关闭候选，以发现额外Move引用。该断言不证明physical Close、死亡或业务ACK。

执行失败均保留原request/receipt/logs与二进制，不覆盖或重跑原版本：Host v1的formal
夹具ObjectAuthority容量与既有fixture类型不符；v2两个新增断言误把本地Close当作
keeper引用关闭；v3只剩published reservation预期StalePermit，原门正确返回
AlreadyCompleted。对应receipt分别140942 bytes /
`f860ff505e51e442f0061c593fc8043a04253fa335f762e160c669e97e710c38`、170285 bytes /
`a03806ecc184dd52f623f92a1b4eb185f0a30e146785ce3e0cc21792d0cb60e2`、170286 bytes /
`6d1809f5222076f66f187588e995996bb4699f624e1c84fe0405e21d4158190a`。
仅修正上述测试边界；其余七类漂移仍精确断言StalePermit，未放宽生产门。

fresh Host v4 receipt为170283 bytes /
`02d608615eac61f36af231497db50dbd7ce25ec53f74d2a78072262d0ff7aeb8`，request117173 bytes /
`0b6e4d7a7952c9b185346ff020345610d706651c25e818af808bb4b21bbbd44e`。
原pinned cargo、offline/locked、原32MiB测试栈与单线程无过滤完整kernel suites：
default1140/0/4、formal1346/0/5，合计2486 passed/0 failed/9 ignored，75.282027秒、
RC0、666输入稳定。原记录位于`target/evidence/source-move-negative-host-v4/`。
Source caller composite、producer未知/keeper终态、ordinary MM和parent3a/M1仍开放。

原Native97实际正链与上述有限失败路径共同满足Source Move子项的已记录验收条件，
root据此关闭该有限子项，已将精确最终凭证交独立reviewer复核。首个真实Source引用
与keeper引用继续由原owner持有；父3a及其它子项的开放状态不变。旧Host v1–v3的
编译中间物清理receipt393 bytes /
`7888cb5ec57034e63624882a2939b61eb4a85456b6c3edd7cfdffbb8e4a9117b`，
回收1514949778 logical bytes，保留10个实际测试二进制/.d与全部原执行日志和凭证。

### 2026-10-12：Source caller result/phase有限Host回归候选

Move独立提交`7e1e5647b5d3cd7261ef108e64a9b47c2b7f3d2b`已push并核origin/main相等，
仅两个测试文件与两份C5文档，foreign22全文不变、index为空。caller parent继续开放。
本片在原Source module增加Host test编译可见性，dispatcher/inner仍RV64；新测试从
同一production-sized aggregate的实际Active MM、原namespace/Source reservation、
真实Sealed Source开始，要求同一result/phase方法先成功，再逐字段拒绝provider、
caller/keeper、operation、期限、fault-injected grant与保存的exact Move proof。

三root bundle、Source birth seam、content和HS transport仍是夹具。第三root只是实际
StartFact的keeper绑定输入，不能冒充Package7。该夹具的root2存在layout EndpointClient
intent；其存在不证明生产Package Source CallerPolicy，更不能代签完整M1 caller auth。
本片没有创建或接收真实MM Reply/Invocation，也没有业务费用journal或死亡/ACK结论。
prepared phase的operation selector明确为synthetic，实际表/Source owner仍走原事务。

v1在执行前准备误拷贝不存在的可选harness目录失败，未发布request、未执行cargo；
保留prepare-failure.json。fresh v2 default1140/0/4，formal仅有两个新测试import的
E0603，未执行；receipt141320 bytes /
`beea7df8064fdd893d299b79fc56dd69a5a21f5886a36ba3a5fe4c1a7288ba6e`。
仅把WorkspaceResourceIdentity/TransferMode改从原shared公开定义导入，没有扩大生产
visibility。fresh v3 default1140/0/4、formal1346/3/5，三个新增同方法成功基线均先返回
WrongHandleType；receipt170856 bytes /
`29be171de7ca01eb3864c078fc34957b072df764121804c8cb8266551502db34`。

原三root MM初始plan的slot2是BootMemoryHandoff、slot3是MemoryControl；生产Source
方法要求固定MemoryControl slot2。v4仅在原cfg(test) encoder/Ready helper增加Source
result专用初始输入选项，Control放2、handoff放3，由同一次原policy/materialization/
Start/Ready建立事实。通用fixture仍走原false布局，不重写live table、制造新grant、
改policy或放宽生产selector。该有限夹具也不代表完整M1 MM初始表或Package角色。
v4正在复验，未通过前不接纳本片。每一轮原request/日志/receipt保留，不覆盖失败版本。


v299独立报告46668 bytes /
`cc6a28994b9216ea3e77523a7d1d32b8a5bc279c2856844fdecc6e32a6dbefde`已全文pin，
接受Move有限关闭与Source result专用test初始plan输入变体，要求caller parent保持开放。
原v4所有同方法成功基线均已通过，default1140/0/4、formal1348/1/5；唯一断言把
GrantCeiling的inclusive期限2000误判过期。v4 receipt170856 bytes /
`99e7b76bec21b136cf850ecb7c1a3143a9f5a0d3e0b120626aa622daac690d84`保持原件。
按原security Deadline的`<=`语义，v5测试2000有效、2001过期，未改产品比较；另以
有效prepared exact proof核当前期限/clock拒绝，确保该晚门没有被早proof拒绝掩盖。

fresh v5 receipt170853 bytes /
`d57cd4d839e902819f25dd52310bbb8be8df06ed3e0c6c49d04e18efea332f8b`，request117723 bytes /
`123be4dc1f30bae594ba12f42a2625743ffe6a4cc36c8f44082cf212aa03fc7c`。
完整无过滤default1140/0/4、formal1349/0/5，合计2489 passed/0 failed/9 ignored，
70.938550秒、RC0、667输入稳定。六类control/keeper/operation/期限/epoch拒绝，三类
显式fault-injected grant，以及四类saved exact proof和两类prepared当前期限/clock
拒绝均通过；原table、Source创建/Sealed observation/业务pending、下一namespace创建
边界、Active MM和ledger health不变，HS calls不增，原abort恢复预备前完整state。
对三root夹具没有制造费用结算证据。故只关闭有限result/phase leaf，caller parent、
真实Reply/Invocation/Package7外层和ordinary MM/M1继续开放。

`native-product-view-proof.json`1078 bytes /
`c32b1f18fab8d53ef5e69d57c1da3384486d593baf082615167c9828e3633c64`记录三个原产品view：
boot_generation生产前缀不变；production_runtime/source仅Host可见性、RV64已true的
dispatcher属性及cfg(test)模块，扣除这些test编译差异后逐字等于7e1e5647。
不新增Native/Guest执行声明，保留原Native97实际正链。全部原执行记录保存在
`target/evidence/source-result-negative-host-v2/`至`v5/`，失败轮未覆盖或重跑。


### 2026-10-12：Source READ Observation 有限候选

在改产品前已登记原3a前置的有限子项。复用原Source入口与192B ContentBinding /
200B Observation codec：Blocking、inline2 `(local_va, 200)`、finite deadline、
无descriptor/attachment；exact当前Source代、READ grant的期限/clock/revocation与
page_count ceiling、Sealed且live refs均由原对象门核定。调用期限达到时失效，原grant
ceiling包含等号。复制失败丢弃整个输出，不消费引用或改变keeper/residency/journal/
charges。内核复用当前Running Thread/AS/SATP与原480B/两页bounded uaccess；成功
结果固定 `(200, 0, 0)`。assembler在同次Acquire成功后、原retain前读取完整Observation，
逐字段比较同次checked ContentBinding；失败沿原fatal收尾，不重试或解析partial bytes。

首版READ沿mutable table调用lifecycle的whole Process共享投影，二者重叠；unsafe
pointer不消除借用约束。最终候选在原Source小route按效果选择shared exact table READ，
Meta保持原mutable入口。只读table不再跨lifecycle投影持有排他借用，原Close没有增加
use-time grant门。Host v1与Native100属已替换候选，不能覆盖修正版的验收。独立v301
报告50664 bytes / `7206819578e5006a569c7e2e3c80e29e320703f41142b4de4d2f2f70d859def3`
确认该修复、最终Host v2与下面单pin重审；未据进行中的Guest关闭子项。

fresh Host v2的667输入稳定，159.885342秒、RC0。八个无过滤lib suites分别为
shared472/0/0、shared C4 479/0/0、runtime65/0/0、packaging195/0/22、services315/0/0、
services C4 413/0/0、kernel1140/0/4、kernel formal1350/0/5，共4429 passed / 0 failed /
31 ignored，四个RV64 checks均成功。计数为各feature配置的实际执行总数，不代表distinct
methods。包含真实原Source/原grant成功基线、call/grant等号边界、各owner phase、
fault-injected grant与stale代拒绝；原owner/table快照和HS calls不变。客户端合成输出
覆盖整个ContentBinding十字段漂移、zero seal、partial/unknown与结果residue拒绝；
这些mock不代签真实uaccess。receipt358615 bytes /
`f12ca708e429b74bd1a7fbfc005fc803ca6940e6f69f7d2ddee52e96f44304c1`，原请求与日志在
`target/evidence/source-observation-host-v2/`。

Native98因新wrapper不可执行而未执行rustc；Native99完成原20calls/17artifacts（16个target ELF与1个host tool）后，第21个
approved stack gate拒绝已变化的sealed_object source pin，未发生预算越界。完整重审
只新增flat validator/op/测试，逆去这些增量恢复原8493B Source全文；原两sort formulas、
53 pin entries对应50 unique paths及其余pins不变。只改该Source hash，不放宽预算或
recursion bound。重审receipt10606 bytes /
`502cf3c20b7758b8d6a4955d3de9b39f1e5934588aab864bcb7147364f692a06`，原实际Audit与
两侧assembler graphs仍得到原2/16/16 bound entries。Native100原预算虽过，仍因READ
借用问题被替换；各失败原件和产品候选均保留，未覆盖或重跑。

修正版Native101同源667输入稳定，193.124333秒、RC0，原20producer calls/17artifacts（16个target ELF与1个host tool）与
13 approved Native Stack/SP gates通过。receipt2262 bytes /
`b999cebf93929a643e234b6a6e3aff0764af833ba0f9e34cc0519efd9b9b0bdb`。
原两侧kernel53/bootstrap65344/65536、restore0、frame16 negative与HS13 gates通过，
static receipt12795 bytes /
`912e428157fd562b1c430482251180ca471d73e14bee6c2012f304b7f3155448`。
实际编译器7146完整layout blocks相对Native97仅闭包源码坐标变化；v1归一regex遗漏
end-column空格，保留其原差异报告。fresh v2仅修归一regex，全部fields/variants/padding/
alignment multiset一致，零新增/缺失；receipt349 bytes /
`6d93f21028c6fa805efbdc06112df665a19300c15b23661b4567ad307e474969`。不增加Source owner
容量，不从字段偏移或私有值制造authority。

实际Guest v1随任务中断停止，原session已不存在，无terminal receipt，17个public
trap events只到Package Ready；保留现场，不认定通过或产品失败。中断记录2236 bytes /
`2f0bdad58a44862aa40fe622e1f6a64c628a59dd5762424d4833f837bf7cba2b`。
新harness v3保持原strict nine-Ready/Source acquisition reducers及原21负例逐字不变，
额外21个Observation synthetic负例通过，并用不同的provider/caller本地Source
slot/generation作为合法fixture。public trap reducer只核READ typed shape/同Assembler
frame/200B canonical reply与continuation，不单独证明接收侧exact selector关联；
该关联须联合冻结实际assembler中同一Acquire返回变量的完整调用/retain路径。
MM factory与assembler的RawHandle属于不同表，不能要求二者数值相等。观察器不读取
TakeResult body、200B Observation输出、sealed payload或私有内存。fresh Guest v2沿
原Native101、fresh raw副本和原1800秒预算运行，尚未验收，有限子项保持unchecked。

Native101已结束的编译中间物清理receipt394 bytes /
`8ec6e58bbc8668d8752de7106299e36bd5d269cecdea08bb651b035c8687fc2e`，回收1463619636
logical bytes，保留22个final exe/.d、所有host debug helper、原16target ELF/host tool/SP/layout/日志、
请求回执和Guest现场。父Source caller/producer、all Sources、ordinary MM/AS、3a/M1
仍开放；Observation不代签full checker、LA、真实Reply/route/custody或死亡/费用ACK。

独立v302报告35798 bytes /
`5f90bc666a6c919c09f03a34d889a1c2cf6ac1845c8ebd4cda454ab6ca330860`已pin核读，
复算原Native/kernel/HS预算、完整layout multiset和v3 reducer/42 synthetic负例；
接纳上述有限Native候选，Guest真实终态仍待复核。产物计数按原17 Cargo artifact
receipts表述：15个SoS产品ELF、1个HS boot ELF与1个host tool，target ELF合计16。


fresh Guest v2已沿同一driver69182/QEMU69212/GDB69213正常结束，713.903290秒、GDB0、
QEMU0、未timeout，输入前后整个metadata map逐字数据相等、667产品源保持原Host/Native
冻结值。原1800秒预算未改。实际receipt26190 bytes /
`6cc407210796c969e318d80b9e7d66f26d1f31bc699f84fdfcd8bb48099a93a3`，位于
`/tmp/scriptos-native101-source-observation-guest-v2-20261012/receipt.json`。
60个严格public events包含nine Ready、15个factory pairs（14 Building、一Sealed3），
原identity4294967296与provider-local Source5910974527701010、同Invocation
844424946909194的Take56/Close成功。READ用实际assembler frame1100554024及其
caller-local Source5910976759070726：op1/Blocking/inline2、descriptor0、local VA
2966665632、200B、deadline106210198130/epoch1；成功返回 `(0, 200, 0, 0)`，
原sepc2500258418只前进4。随后同frame实际进入`next_source_start`并finish；联合冻结
assembler源码的同次source变量、完整Observation decode/ContentBinding Eq与原retain
路径，证明首个Source已完成消费前比较并继续保留流程。两个本地Source RawHandle
不同是原Move的合法接收表slot/generation，不混同比较。

root独立acceptance helper v1错假设inputs-after少两个metadata keys，拒绝自身而未
改Guest；实际before/after整个map相等。fresh v2直接要求完全相等，并重验strict两个
原success reducers逐字相同、42 synthetic负例、同源667和foreign22以及原成功终态。
receipt1741 bytes /
`81b739eced54b91390ee543f25c2fd161428216317de74596d767beb6a6fbb9b`。只读metadata/
public trap/current source，不读ResultEnvelope/Observation输出或Source/private payload。
该正链仅首个实际Source，引用/keeper仍由原owner持有；all Sources、producer unknown/
keeper/physical ACK、caller完整失败链与ordinary MM/AS/3a/M1不由此关闭。

原Host失败边界、最终同源Native预算与上述actual Guest正链满足已登记的有限READ门，
root据此关闭该子项，最终Guest凭证已交独立reviewer继续复核。仅首个Source的有限
验收成立，父项和完整M1保持开放。


### 2026-10-12：Source caller canonical九root Host 注册

Source READ有限提交`9a7f633f28512bff4ae3787f4fd6e183fe461c9c`已push，origin/main精确
相等；15path、foreign22不变、index为空。下一项仍原caller父项：现存三root fixture
没有Package7/原Source route授权；九root旧ignored测试只重建artifact后做语义verify，
没有Runtime Start/Ready/Received Reply。本片先登记，再改有限Host机制测试。

复用原Native101的M1 manifest与opaque source，经原M1BootSourceView parse取得SYSTEM
local bundle；原topology roots带runtime-memory policy，传ManifestBootRootPolicy::new_m1。
原source lease必须绑定local identity/offset/length/digest，不能用outer container的长度/
hash套legacy PresentedBootPage。HS presentation/incarnation与resident exchange为明确
Host夹具，不声称真实Guest HS lease；运行期Package7 identity、M1 source/policy、
materialization、正式Start/Ready和收到的Reply/Invocation均沿原owner产生。
测试须同方法先成功，再核逐字段拒绝与post-Ready合法table变化，原state不变。
禁止fixture signer、手造运行期policy/grant/Reply、设置Ready mask或读私有handoff字段。
本片尚无产品改动/Host执行声明；真实caller dispatcher、全部Sources、ordinary MM/AS、
3a/M1保持开放。sealed payload读取缺口另留原ordinary MM，不混入本Host身份回归。

### 2026-10-12：Source caller canonical九root Host 验收

新增`source-caller-host`显式Host feature，消费原Native101生成manifest与opaque Source，
默认构建不要求外部manifest。原parser验证container与SYSTEM local bundle，原M1 policy、
topology和全容量aggregate materializer产生九个root；原PM permit、MM joint Ready及各root
Start/Ready达到`0x1ff`。实际Package7 client InvokeStart与当前MM Receive产生原Invocation/
Reply，之后同一`authenticate_source_invocation`返回exact keeper/live request。
post-Ready真实IPC增长了handle table；原`validate_boot_publication`返回StalePermit，
运行期Source auth仍成功，两个边界各保留原语义。

HS presentation/incarnation、resident exchange和Device resolution/lease/window是明确Host
夹具，Device响应按原manifest已批准profile关联。Source birth/content/cache transport复用
原有限sealed夹具，publication grant沿原formula且deadline取实际当前MMControl。
这些输入不证明真实HS lease、实际factory Begin/Write/Seal或物理ACK；不生成新的运行期
policy/Reply/Ready授权。故障grant仅在原object retain/close/issue后注入，恢复原grant再验证。

六项回归包括：合法post-Ready auth；十类identity/Reply/deadline/clock/operation漂移；
四类retained caller entry/root/generation/epoch漂移；六类当前Reply grant故障；原result
的wrong keeper、真实root8 Received Reply和原IPC取消后的terminal Invocation；五类当前
Source READ grant故障。每类先让同一原方法成功，再验证预期拒绝。Reply grant由auth门
检查，keeper和Source READ grant由原result门检查，不能把后者写成auth内部检查。
deadline/clock或terminal相同错误码只证明复合调用拒绝，不单独定位某个后续分支。
wrong-root Host IPC也不代签正式wire允许该操作。

注入后取before，拒绝后比较九张实际table、当前ledger health、原MMControl/namespace
pending与Source creation/observation/factory phase/business pending，以及原Reply binding、
Invocation pending/request/context/audit/refcount/result和fixture HS calls；拒绝均零效果。
该观察闭包限定于本复合方法，不替代全部业务/物理状态、death或fees ACK验证。

fresh v1 runner设置失败、v2/v3/v7编译失败、v4 local identity关联失败和v5 Device
reconciliation失败均保留原request/receipt/log。v6仅正向一项通过。v8为4通过/2失败：
一处错误地把lifecycle identity projection当作整表publication谓词，另一处fault后snapshot
抢先调用whole-generation health accessor；均为测试设置问题。v9全量default通过、formal
1351通过/5失败，负例先从已退休materializer查询MMControl得到None，尚未到auth。
v10改为原MM StartFact精确匹配当前life，再从实际MM table解析canonical MMControl，
由原active_fact取得当前事实；healthy retained fact可读时仍精确Eq。故意腐蚀caller后
不以whole-generation health accessor抢先失败，本片不代签外层dispatcher/control-use门。
上述失败原件与实际测试二进制均保留，没有覆盖receipt、放宽生产校验或重跑旧harness。

最终fresh v10 RC0，241.941061秒；默认1140/0/4，formal1356/0/5，总2496/0/9，
均无过滤，新增六项全部通过。使用原pinned toolchain、offline/locked、32MiB stack及
单线程执行。receipt `source-caller-nine-root-host-v10/receipt.json`为171360 bytes /
`a40fddc91b0d2af96b1694d641dd188ab7eff140f51981d8c9b6fe839f31a5de`。
实际执行的独占保留二进制default为48793256 bytes /
`5efd3143100ac2f3fa6499083a494fae02bcbbe5301684d5384611310aaa66ff`，
formal为68391256 bytes /
`0c2b1b819c5ebf8b0296a84afbd7c128366dc146675fc1326fd0fc391e74e1c3`；
两个test log分别112706 bytes / `1b89618a32b8e0925956e3706a28f991b60f95ea94e4fa17185fb6e1178e0369`
和137717 bytes / `16d37df87440d1c94758ad2a5bec9cd12adc0cfe0d03e92eff87fe50f6c16174`。

669文件before/after精确相等，原公开M1 inputs、十个ELF和tools不变；相对Native101的
667文件，四个既有test/feature相关文件变更、新增两个test文件，其余663精确不变。
production_runtime/source、lifecycle、capability、MemoryControl等生产门没有为本测试修改。
因此本片是新的Host冻结view，不声称其669文件等于旧Native101的667文件，也没有新的
Native/Guest验收。独立v305报告
`root-f1-boot-issuer-joint-review-v305/canonical-nine-root-source-caller-negative-regression-acceptance-review.json`
为41318 bytes / `f4c327c99fc4dffeb5201c2993af2c0c8215ffd2c9af2caf7c495ae3539ddbae`，
确认六项正负链与三处test-only设置修复，只接纳本有限Host leaf。

按用户要求清理已结束编译中间物：本轮`/private/tmp` Native101 Cargo清理178883614
logical bytes，Host cache清理569063605 bytes；保留原helper/native程序、所有`.d`、
原日志/证据和v10实际测试二进制，保护清单校验通过。cleanup receipt为597 bytes /
`7ba55d20f1eef76f37be9a8e386f6165c9b76b306adad8e61f983f249bb920a9`。
只关闭已登记的canonical九root有限Host子项；父caller、actual factory/custody/业务ACK、
ordinary MM full input/Source payload/独立checker/AS与整机M1继续开放。


### 2026-10-12：Source keeper Closing 引用等待修复注册

沿原 `.3a` 继续审查，先确认并拆分物理关闭等待问题，未增加payload reader或ordinary
MM operation。`production_runtime_source::dispatch`在Query/Closing调用原cache Close；
`objects_sealed::drive`把非Closing与仍有引用合为NotSent(WrongState)。原factory mapper
直接返回该状态，MM `progress_pending_source`不把WrongState视为瞬时结果，Receive会
进入fatal。keeper退出后consumer/IPC escrow仍持有Source是正常custody，不能据此释放
物理页或将MM失败。

本片先登记，再让原真实Source publication/typed table引用测试覆盖中间等待。修复只
拆开原Close门：非法phase仍WrongState；合法Closing且真实refs>0返回NotSent(WouldBlock)。
现有MM等待白名单不扩大，原Source/RP/HS/业务owner不增加。反复poll前后必须核原
Source/body/refs/keeper/custody、table与cache backing、HS calls不变，最后typed Close
才可进入原Release/Abort/ACK，unknown仍保持实际owner。MM journal另核不退款、不重建
identity、公平恢复以及WrongState仍向上返回。该Host/Native有限门不代签实际current-MM
Query/Guest keeper death或完整物理/业务ACK，父caller/.3a/M1保持开放。

权威约束来自 `native-abi-v16.0.md` 27–30、38–46：Closing 拒绝新使用、retain
和 transfer，已有引用按原 slot/generation 排空；keeper 死亡只消费 keeper 引用，
原 physical owner 必须等所有引用排空后才 Close/ACK。该文档为3584 bytes /
`5c018ed23db316fd695d739667e30b95028237d49596b3c94d362983bb365119`。
`package-catalog-v3.0.md` 38–46 要求存活 MM 有限轮转查询未结算 Building/Sealed，
只有 Closed 观察返还一次业务费用、原 ACK 成功才退休；为12011 bytes /
`0da3d6e9a6d4cc11b2fe7ac495a3a54d0d1e5d21b844f6ed642864c99e67257d`。
本片落实现有约束，不修改接口或引入第二引用、费用、death owner。

独立审查 v306 的 `source-query-closing-live-consumer-reference-fatal-review.json`
为31030 bytes / `3673d726279cdbc42a56e51962e6e3972eef8bd883fb9bd5802caa0ddffe68a1`，
确认 P1 的真实生产链并要求先登记该有限门。登记 receipt 为613 bytes /
`9a6717720040ab6efbef3e6ccade441b14c56310a1f29554c58e72b425fd53f9`，
产品源码当时未改。未修复 Host v1 在原实际 Source keeper 关闭且 refs1 的
Close 断言失败：返回原 WrongState 而非 WouldBlock，1 failed/1360 filtered；
receipt 为140995 bytes / `3c1dfe67a8b6180e47bc33a7622a6d3371bbef8c807ba2e33494803f674e0c4a`，
669 文件、原工具及 Native101 编译输入前后稳定。该红例不代表实际 Guest 复现。


### 2026-10-12：Source keeper Closing 引用等待有限验收候选

原 Source Close 只将合法 Closing/live refs 拆为 NotSent(WouldBlock)；非 Closing
仍是 WrongState，PhysicallyClosed 重放及 refs0 后的原 cache/virtual Close/ACK 不变。
生产 MM/dispatcher、接口、profile、预算和 sort proof 无修改。原实际 Source 测试在
Sealed 非法 Close 上核 WrongState 零效果，在实际 keeper Close/refs1 后三次 poll
核 Source/body/keeper/business custody、typed table、RP/cache backing 与 HS calls 不变。
最后实际 typed consumer Close 才使 refs0，原 unknown Release 和两个 HS ACK 继续运行。
原 MM business fixture 对 known Building/Sealed、Closing 的 WouldBlock 核原完整 Source
journal、allocation IDs 和 charges 不变，WrongState 仍上抛；已有两 Source 公平轮转、
Closed 单次退款、unknown ACK 禁更高 Begin 与 known ACK 不重放同时通过。注入的业务
response 不代签实际 keeper death、current-MM authority 或 HS/业务 ACK 联合。

修复后 Host v2 两组 kernel 全过，但新 MM test 漏局部 KernelStatus import，编译失败；
只补该 test-local import，未改原 harness 或失败 receipt。最终 fresh Host v3 为同669
文件，default1140/0/4、formal1356/0/5、services c4 413/0/0，总2909/0/9、零过滤；
包括六 canonical caller 回归。原工具、Native101 opaque Source stat、十 ELF 与三个
公开编译输入前后稳定。receipt 为201006 bytes /
`8a921be0ca7cebf7e86a70c7e29e033cefccab4c48f7747f9bdad7c5dd6cf104`，
耗时245.451827917秒。

fresh Native102 原 producer-v2 指向最终 Host v3，同669源，20calls/17实际programs、
13 Native Stack-SP 全过；原 ABI16/toolchain/profile/signatures/budgets/stack/sort gates
保持。receipt 为2317 bytes / `1881df004b02dc0c900e8d6089e78361ae9a968ad80d5d256072afc0ccb5cf44`，
192.923524167秒。两侧原 kernel53 与各自原 LIMIT、bootstrap65344/65344≤65536、
restore-prefix零帧和frame16负例、HS _start123552与13 adversarial tests全过。
static receipt 为12958 bytes / `5dd97b47a296c002a348444b9c71b0d5074611af184399da0333cb3c198f6a25`。
原 actual delivered kernel 完整 compiler layout 7146→7146、missing0/added0，仅归一
source坐标；receipt 为349 bytes / `6d93f21028c6fa805efbdc06112df665a19300c15b23661b4567ad307e474969`。
未执行的 Native102 producer-v1 是准备稿；没有失败后重跑旧执行记录。

本轮结束的 Host 中间缓存清理629179098 logical bytes，所有.d、final compiled tests
及v1/v2/v3实际exclusive执行程序、日志/receipt保留且保护清单稳定，receipt为413
bytes / `adcabe2e5d81d9abd93b29ee0650786f69ee7c7a79f62c7d2b9e38ab8e95650e`。
Native102 Cargo目录在root清理preflight前已不存在；该runner在写request/删除前失败，
不计为root成功清理，也不归因于其它任务。复查17 delivered实际programs、17原final
.d与原stack-plan实际程序/139输出均与compiler/proof原bytes/hash相等。原Cargo的68个
proof compiler inputs现缺失，记录已执行终态证明与当前缓存保留的边界，未重跑/改写
成功证明。保全观察receipt为540 bytes /
`0911a11dd8dc24b1f22ae31853d03ecce531d6e447bfa01e8fc651d04513c4ea`。
Source/raw只做stat，签名key与其它项目未触碰。候选等待独立最终审查，父实际Guest
keeper death/current-MM Query/consumer drain/physical/refund/business ACK、caller/all
Sources、ordinary MM full input/3a/M1继续开放。


独立最终 v307 `source-keeper-closing-live-reference-wait-fix-acceptance-review.json`
为55901 bytes / `be5a5b86a9a0e3634cee6fbfe667b737f76766139a05e1d74871f70352afb3ef`，
经exclusive create/fsync和完整same-FD双读回，结果为
`ACCEPTED_FINITE_SOURCE_CLOSING_LIVE_REFERENCE_WAIT_FIX`。它独立核验原产品唯一
四行split、actual Source中间态红例/三次等待/最后typed Close、MM fixture持账/严格
WrongState/fairness、最终三组完整Host与同669源Native102原预算/layout。历史mutable
Cargo executable不能代替旧红例实际retained执行程序；68个已缺Cargo中间input仅为
已记录的当前保留边界，不声称重建、root成功清理或当前全部原compiler输入仍在。
仅关闭 tasks66 的有限错误分类门；caller63、.3a58、unknown producer77、keeper
terminal78及普通MM/M1继续开放。后续Source payload reader先按原spec审查和登记，
不混入这五路径修复。最终严格文档gate与精确scope commit/push由独立receipt记录。
