# Ordinary terminal bulk execution：有限 VM 前置

Base `ff0561d6898668b92a4248ac6edf6773e64015bb`。本片对应
`ORDINARY-TERMINAL-BULK-EXECUTION-01`，接原 Runtime reclaim observation。
仅改原 Lifecycle bulk execution/terminal mapping、原 formal-runtime 联合测试与原
ordinary child 测试 helper；正文只局部同步 startup-and-exit 的 D90 Frozen/quiescent
条款。其余五份权威、ABI22、机器 profile、所有容量及原 checker 预算/roots/fixtures保持。

## 原约束与实现

原普通 Current 只接受双方 Live；Frozen 只在双方实际 inactive 的 Quiescent 分支准入。
健康 coordinator 保持 current 时，终结另一侧 Frozen target 因此需要独立的 terminal-only
执行来源。原全局 inactive driver 门保持，不清 PM current/active/resident，不搬全局
扫描到 trap，不给普通 publication/Reply/Cancel/Expire 放宽 Frozen。

在原私有 BulkAddressSpaceExecutionKind 增加 Terminal，短字段绑定 current AS/hart、
selected target Process generation/真实 exit/epoch/AS incarnation。构造先核实际非 Copy
FormalFirstVuExecution 五元组及原 current projection，再借用原 ExitPending/Reclaiming
Term，核 exact Frozen target/active0；Live/裸 StartFailed/历史 Completion 不构造新权限。
不接收 client hart mask/bool，不复制 Term/Completion，不增持久 owner/table/phase/cursor。
仅原 Term/AS 可交叉事实校验，不泛称能检测任意自洽字段变造。

新 prepare/revalidate 成对要求同 gate 原 execution 引用；不能只拿短 projection 跳过
frame/stack 核验。两处同时核 target/exit/epoch/AS、实际 current 与 VM active：current
是参与者时仅 Live peer 的 exact 单 hart、另一侧仅 exact selected Frozen target且active0；
current 是第三方时两参与 AS 均 inactive，沿原 Quiescent 的 Live/Frozen 组合。
普通 is_current_space 不接受 Terminal；原 Published-only terminal 与 publication 入口
在 view lookup/lease/PTE 之前拒绝它。

沿原 phase-exact Published/Frozen view resolver、mapping/resident-set digest、RP/VM
逐页 reservation、dual-AS lease、逆序 abort及原 shootdown提交；无新 receipt mint入口。
本地 effect 前保证仅为同 gate prepare/revalidate/rollback，不消除后继外部 HS/HiveBase
Unknown。原外层 wake 预准入与 PTE/RP/custody/BorrowScope/Invocation/lease/wake
提交合同保持，本片没有新增 actual PM step或 survivor-wakes caller。

## 同一 Runtime 的测试与边界

原 genuine_dynamic_runtime 仍只有一个原 FormalRuntimeStorage/Publication/Lifecycle/
VM/Fault/RP/Objects；child 经原 retained creator/MC-AS lease/私有初始化/StartCommit发布。
原 child helper默认五个单页 mapping保持，新参数只把原 PrivateImage 选为两页，逐页核
原 RP/GPA/初始化/映射。正式 child1/页池/profile 不改；新增 builder/re-export和六个
Life helper仅 C4 cfg(test)，不是另建 World/执行 token。

新增三个原模块测试，完整 default/formal/Source caller 均保旧 roster。第一个实际遍历
两 share modes × owner/provider target × 三 current布局，共12组合：current Live peer、
第三方current且other Live inactive、双方Frozen且第三方current。每组同一实际实例原
publication→两页 bulk PTE/RP/custody→原typed D90→新 terminal prepare/revalidate→
abort/exact retry→原终态 commit/lease release；验证 owner权限/resident恢复、provider
PTE/RP attachment撤除、Buffer回 CallerOwned、原 current 五元组和 active集合不变。

有限输入 seam是原 MM binding typed constructor与 PreparedCallerInvocation的Host
publication输入；没有真实 MM profile请求、IPC Pending/provider handle/FIFO/BorrowScope
或 wake consumer。owner-target用真实动态 child D90；provider-target用同实例原 inactive
non-Foundation Root typed D90，仅验 generic Lifecycle VM方向，不授 ordinary PM targeting
Root权限。原 derive provider 的 BootWired guard保持；这些组合不验普通 ServicePager
动态 provider 的 bulk准入/完整 consumer。

第二个测试实际执行：Live/wrong Process/exit、supplied或actual frame/stack、Term epoch/
AS incarnation、原 Fault Frozen view、resident-set digest撕裂，原 Current仍拒 Frozen，
新 projection传旧 Published-only terminal/publication且 view计数0；实际 VM pool压力与
current多hart/第三方参与AS active负控。恢复原identity并核失败前后PTE，末尾核current/table/
Term/custody保持；原prepared失败逆序abort、原lease释放后 exact retry成功。
额外 hart只在负控 Host fixture注入 active集合，不改变正式M1单hart profile。

第三个测试独立执行同一真实 Runtime 两页 child 的 D90→原inactive D130→六页 backing
回收→CompletionPendingAck：private window只在所有actual pages关闭后ACK/finish。
它没有 bulk/IPC Pending；不能与第一个独立实例拼成完整 IPC→D130→backing退出闭环。
HS/SATP/backing为原Host seam，不代签真实硬件/生产 transport/Guest。

## 历史失败和最终同源门

v1仅一个 filtered诊断通过，覆盖有限，未执行负控/物理尾。v2编译并运行三项，2P/1F：
负控在第二个 CallerOwned window准备时触原 Fault overlap拒绝，所有后续负控尚未运行。
原 derive只核静态window边界；helper改为让每个候选先通过原 Fault preflight，没有放宽
生产guard。v3三个filtered诊断通过，含12组合/负控/独立物理尾，仍只是准备证据。
格式化后的v4 full default test crate编译 E0433（0 executable/0 harness），原 no_std
配置未链接 std；这是编译失败，不是某测试case失败。v4完整producer虽通过，不能代签
新源码。v5只将六个新helper收紧为all(test,c4-memory-import)，无新std依赖；使用全新
producer-v2 output/target及完整门，不覆盖旧失败/旧产物。

producer-v2的candidate_source/patch与实际audit713/source711/completed正确绑定本片v5，
但另一个不参与wrapper build/assert的audit_candidate字段仍为上片Runtime-v5 JSON。
保原request/receipt，以immutable producer-v2-binding-correction-v1.json明确该错误、
当前candidate及21原receipts/17 compiler→saved output/17 dep-info对；其余继承字段只作
历史provenance，不能当本片新增case。此纯metadata更正不重跑producer，也不称原field正确。

成本报告首版author曾把可覆盖Cargo路径当saved system ELF，随后覆盖自己的v5报告字段，
又无逐字备份尝试按先前打印恢复；原v5报告不能称immutable原件。incident收据保留这条
限制；未修改producer原receipt/ELF/.d/cache或产品，Root独立重核63个frozen public pins
全部相同。最终采用另建的v5-v2成本报告，按原compiler记录与actual saved copies对应，
不要求mutable cache路径保留每个system阶段；不把报告错误当新产品缺陷或重跑门。

最终candidate-v5完整default1190PASS/4原ignored、formal1574PASS/5原ignored、
SourceCaller1593PASS/5原ignored，均0fail/0filtered。Source全程539.121090s，
实际保存Mach-O 71734144B/3fc9a9f84be4fc92b8537768096aa68828a46b66b5d9875dc25c7a3afb31a9a4，Cargo fresh=false且实际编译。
全新原producer-v2 237.379313s/20calls/Native13通过；两当前Kernel各原完整55门通过。
完整Source调用绑定该新producer的manifest/source/sequence1，不继承v4输入或filtered诊断。

713公共source中3源变、710不变，original producer另有711 map（排除两项checked sort
工具）。candidate与final JSON/patch逐字一致，实际 saved Host Mach-O/receipt/log可复核。
原319项三源测试的declaration/attrs/body保留；全门逐名/result/ignored完整reason/
3 should-panic标记/多重度只增三新项。只有原 producer与 compiled Rust parser消费外部
opaque Source/raw/keys/private handoff；agent不读/hash payload，仅对其stat稳定性核对。

全55门的完整输出与已提交Runtime-v5逐字相同：53runtime ROOT、bootstrap、restore
（不是55runtime roots）；runtime最大248400B，capability98240/Discover19552，bootstrap
SYSTEM65456/NORMAL65296、restore0。原507904+16384预算、5boundary/递归/失败门保留。
Native13/39selected输出及PM64896B/8880a05a…/depth11728≤65264保持。

实际SYSTEM ELF3195192B/5a926fdd86857ba322068e7d8c9ecf78c406aaeeed966461a462741712937276，
比上片Runtime-v5+5024B；NORMAL3179632B/af988fac938e96dc5ae246e5103706549666a1063265f07914a70b49989b6297，
+5032B。两Kernel .text各+2096B，rodata/data逐字同，BSS size30904320保持（NOBITS不记文件SHA）。
Boot总size991248/.text size511800保持，text和rodata SHA变化、data逐字同、BSS size保持。

共同validate_terminal_bulk_execution已在两Kernel实际发射，FUNC text size804B、
单函数frame224B（不是closure depth）；bulk_terminal_views text294B、permits_frozen text146B
也已发射，两Kernel .stack_sizes各+40B。既有完整CALL图的14个原runtime ROOT可达validator，
成本在现有53根覆盖内；这是read-only可达性，不增加root或预签未来entry。新prepare_for_reclaim/revalidate_reclaim/terminal_projection/target_identity
独立名称未见仅限已保存完整符号inventory，不排除inline/改名。旧production路径已产生
实际text变化，不记整片零成本；未来actual PMcaller成本未测，不外推Rust布局/runtime
峰值/Guest。完整实际绑定与原预算逐项结果见独立linked-cost报告。

## 精确证据与后继

证据目录 `target/evidence/m1-20261018/ordinary-terminal-bulk-execution-v1/`；完整原始
request/logs/actual binaries、失败历史和公开 receipts均保留，后继清理仅结束的自有缓存。

| 收据 | bytes | SHA256 |
| --- | ---: | --- |
| before-extended-v3.json | 122289 | 7167c6b12780995347e7b90da509a073eebd7f25ac2e5e44bf00f1c7ec25c810 |
| authority-contract-v2.json | 1191 | 3b6036466f813ee15942a9a114eda44d850950a517a2b591538a6a030d0211d2 |
| source-candidate-v5.json | 118210 | 97f9066f7f270a96bb9a8d2cb7adf1eb9a8e1eb6b8da60e40b766edf3ba94c19 |
| source-candidate-v5.patch | 89557 | 47f45c2a37c019bed87761f2abcd958f6edf7835d074f803f081b10762ba952d |
| execution-history-v1.json | 2180 | 5a4dbb0a28b280e344874d851f059fda37e75f837c1794a91c079b84adafed40 |
| kernel-formal-diagnostic-v3/receipt.json | 1089 | 597abd3c0fba01e8d4592a42042296e487ee17ae77eb52434c56fb6ab0de4f44 |
| kernel-default-v4/receipt.json | 527 | 4527eac81b86657f006c09c05f3f91200c4b9f9a3374fee6268325d22f569448 |
| kernel-default-v5/receipt.json | 1081 | 805dc11a4c43e29f2d30c62096475b43562bbda73d7f13e02181f3059d6dd697 |
| kernel-formal-v5/receipt.json | 1080 | 9ddb6c8c2cdb097f966fb70b4583072281c1b89ced3bda1cb43207ee0e7869ac |
| source-caller-full-lib-v5/receipt.json | 1217 | 16532ff3c5260df531463665ce734bcce20b9673c1a4a75af2609f40b5c1b3c1 |
| resources-v2/receipt.json | 8835 | 0fe8619ca8bc2ae4e7c0fdf64a23a5e2700b07b75b45a74d323679afa56275ad |
| test-preservation-v5.json | 4628 | b1617ab5813c54167e1c6dee538bf0524abe7ef7db7588c64b1aa5e02ff04550 |
| terminal-host-rosters-v5.json | 1188958 | b430ed957e4932d45f116e604b2c9d1c34c5d2bac5490519732cf1c9d5f141ce |
| terminal-source-caller-roster-v5.json | 1261464 | 707ddfcf8c703cb2ef9299069c0f22abe90a132f644d65cfb6253b96b0d0ffa6 |
| terminal-linked-cost-v5-v2.json | 394787 | da247c4ce75789bb62acc9b817b1c2a79fdaa1ed856085c4fadc8d81732d0b58 |
| producer-v2-binding-correction-v1.json | 38235 | a2f8fa15a30ff77632034484c763ae5fb2626b17a998116514caf706d33ba908 |
| mutation-incident-clarification-v1.json | 3780 | 468e526e464cf75d80e3d06d8f9bd23af2ca095123d2fce3f0f5036c6d35acb6 |
| public-binding-after-audit-clarification-v1.json | 16140 | ffab6a72345a0c13486bd534ed0afa95bb30149bb96c753a03de93dd54aa4303 |
| validator-root-coverage-v1.json | 2709 | 21ac3cebe8a8e918354a7c6d2382e389d721e26c8603dc71502dbc809085119e |

原producer-v2 receipt 237.379313s，4204B/2b17c050a2d1be4b60ca8597ff9cc1e598a9ae7c30c4dcc9c1d3f599b3195762；完整原request/receipt/产物路径见绑定更正收据。


Root冻结三源、D90局部正文和两份实施/handoff文档；独立review通过后仅本子项checkbox
关闭、追加原三份审查账本。链接/两OpenSpec strict/diff核验后单独commit/正常push。
原 registration中的owner/client死亡独立验收保持unchecked：不能把provider-death
selector或最终Own表Close当caller/owner已死而provider Live/Pending bulk的typed终态。

后继回原 `ORDINARY-LIVE-PM-RECLAIM-PROGRESS-01`：actual PM单target有界step、原lease
Unknown exact retry/真实progress sequence、survivor wake preflight/admit/publish与独立
owner/client终态责任。full DeathJournal先收→exact ACK、Assembler持久consume/typed
Close、Unhealthy+Pending整代尾、生产HS/HiveBase Stop/Quiesce/Release、PLIC drain/DMA
联合执行、原第7/8/F1/F2/Guest/M1均开放。见[handoff](../handoff-20261017.md)及
[前项Runtime](20261018-ordinary-pm-reclaim-observation-runtime.md)。
