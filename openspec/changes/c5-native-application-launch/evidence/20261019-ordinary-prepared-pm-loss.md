# Fresh ordinary Prepared 的 PM-loss 组合有限验收

基底 `ebca9ab9ae867f62530e21c11435b797f879fa6d`。归既有 ORDINARY-AS-MOVE-PUBLISH-01 / 2.1y.3 / PM死亡 / F2，不新增任务ID。本片修复真实current PM取得fresh ordinary Prepared Permit后无法进入原Boot barrier的前置；ordinary owned staging仍未启用，Namespace/provider来源仍待交付。

## 1. 原事务的最小组合

产品仅 `boot_start.rs`、`lifecycle.rs`、`lifecycle_ordinary_start_ipc.rs`、`lifecycle_ordinary_wait.rs`，测试仅原两个cfg(test)文件追加。714源的其余708项逐字同基底，原215832B/188485B测试前缀与8961B红例append逐字保留。最终 candidate-v3 的whole patch为70052B / `8253e13563801fe0bb963e3cecfb40b576aacfa358cdcc6bcbecb28dcea48890`；4个产品与首轮green一致，后续修正仅在cfg测试驱动。没有ABI、wire、mint、Root/profile、checker或预算修改。

Life从真实PM publication-owned table全量取owned Permit，保原uncovered staging/SourceReserved硬拒绝，只收ordinary Assembler Prepared、coordinator=None、unpinned、pending0/quiescent的fresh集合。短期proof保exact PM/source snapshot及原Permit→WaitSource/snapshot token，不复制整表或增加owner/registry/cursor。逐项沿原Fresh AbortPlan和retained MC/AS/LA/parent/seal lineage认证历史custody，不重新授权已过期/撤销LA。原Boot默认gate没有该proof仍拒ordinary Prepared，ordinary不会混入BootPrepared列表。

全部ordinary、MC、原Boot rollback、PM freeze、ledger、Endpoint和whole Wait前置在首effect前通过并重核。保原provider Closing为首effect，继而以原failure commit生成ordinary StartFailed/Kernel/ProviderDead，再进原Boot child清理与PM Term/whole Wait/ledger；Consumed/Live和Aborted保原事实。原token保至joint Wait提交，PM frozen waiter与survivor winner/wakes由原batch及caller发布一次。source table、request/Reply custody、observations、backing与draft debit不在该逻辑abort时释放。

原Wait事件容量32保持：当前批准机器的保守界为全局16 ledger +1 provider +13 ordinary unique Process=30；真实parent outstanding draft2又给更窄界。不能用child ceiling1推出ordinary Prepared1。新33event负控仅是generic Wait batch超界拒绝，不表示生产outer曾生成33事件。

## 2. 实际执行及分层

| 实际方法/fixture | 本次覆盖及边界 |
| --- | --- |
| 原8961B counterexample方法，2个genuine Runtime worlds | 原control Permit留Assembler，及真实park/typed Move/Receive/Acquire后PM持有Prepared；同正式prepare由历史OperationDenied转Ok，后者实际提交PM Term/Unhealthy及child StartFailed。原red完整保留，不把当时不可达尾追记为执行。 |
| `canonical_pm_loss_preserves_reserved_and_received_custody_after_la_invalidation`，7个genuine Runtime worlds | Received的valid/epoch/revoke/expiry，Reserved未Receive的valid/epoch/revoke；每个先错current tuple拒绝及bounded snapshots不变，再canonical PM D90、原8Root D90、零registration及实际IPC futurewake/ProviderDead，exact原Invocation/Term保持。Reserved refs减2（continuation+未交付队列），Received减1。 |
| `canonical_pm_loss_rejects_mc_wait_and_late_provider_failure_without_partial_abort`，3个genuine Runtime worlds | captured MC epoch、Wait sequence、provider Closing分别使whole prepare拒绝；PM/child仍无Term且Prepared，未初始化失败计划不读。不是MC owner/AS generation/seal全部字段联合注入。 |
| `pm_loss_fresh_subset_rejects_late_child_and_source_drift_before_any_effect`，17个Core/Noop World | 两fresh child；target/ASowner/Threadowner/pending/Wait ABA或binding/sequence/source drift/pin/coordinator/错holder/未覆盖Reserved负控；8类另测constructor拒绝；LA epoch/parent closing及已Aborted/真实ConsumedLive正控，仅fresh subset abort，source/debit保持。非authenticated machine PM，不代签Runtime MC认证。 |
| `pm_loss_joint_wait_freezes_holder_and_preserves_survivor_winner_and_exact_terminal_retry`，Core/Noop World | 两child、PM holder ProcessExiting、survivor真实winner/wake、MAXTERM exact retry无第二wake；33event generic拒绝零effect。 |

custody-v10实际1P/0F/0I/1626filtered、233.850568667s；wholeReject-v1实际1P/0F/0I/1626filtered、92.730101667s。两次Compiler/Running分别fresh=false/true，同实际saved exe72526576B / `64654b7a8cc28717775d663500f8fa830f68fc19921614eca770f6c95f2cefc7`及.d13334B / `14e7bd7096fae76e930d71700a4fcc49ecbe6c1bb5f36fba7234eff13c7519c2`，执行714精等candidate-v3。原exact green、mechanism17和joint Wait actual结果及旧candidate均独立保留；最终完整未过滤roster再次执行这五个方法。

### 有限Host物理后继

Received/valid world在真实PM+8Root D90和IPC prefix后，只由kernel continuation驱动原ordinary dynamic AS reclaim与原adjacent backing cleanup两个叶子。原2Output和3private pairs共10 typed Release/ACK；有限Host backend首次Release已应用而回复Uncertain，保原请求并回WouldBlock，下一轮重放exact同Page，10 ACK均一次。最终真实AS closure/MC lease retirement/Completion成立；原closing parent的最后draft退款导致原slot为Vacant(nextgen)，重复finalize/late owned Close不再退款，Term与Completion不变。

原v20规范保持冻结：Permit/Acquire observation的typed Close释放各自slot/reference，request/continuation引用依原IPC终态释放；LA/parent draft由目标D90 finalize/实际物理闭合一次结算，未Close observation不阻止该退款。本次parent已Vacant后才Close原Permit并验证lateClose，正好区分两项责任。

这不是完整 `progress_generation_resources` 顺序、Root Device/整代物理闭环、外部HS或Guest PM-loss。仅观察到parent vacant(nextgen)，未实际占用新的parent/PM/Process incarnation。旧合法Runtime/Core换代/ACK/Reply late Close测试在完整roster中保留，作为各自机制证据，不能拼成这个world实际换代。

### 原旧控制的边界

完整旧roster保 `native_pm_completion_ack_retries_across_slot_reuse_and_replacement` 的真实MC control_epoch/tuple与Completion ACK换代；`canonical_reserved_cleanup_epoch_and_revoke_close_after_ack_and_reuse` 的原Reserved/ACK/Process换代；Reply slot ABA/late Close；Core genuine MC owner/control generation与AS/seal lineage负事实；原Boot noordinary、ReadyFailed/因果/replay及typed staging拒绝。它们各自通过，不升级成新ordinary whole-PM组合。当前producer不能交付的SourceReserved与ordinary+PMReadyFailed组合未新增fixture；原helper硬拒绝、caller不变量与原分层负控保持。

## 3. 最终同源门

所有门针对同一candidate-v3/source714。原11Host profiles共5355P/38原I，77实际测试exe；fresh完整SourceCaller为1622P/5原I、0F/0filtered。每个baseline Counter的原status、完整ignored reason、shouldpanic和执行次数精等，仅Kernel formal增两个机制方法、SourceCaller增上述五个方法；忽略项不计执行。原Cargo build-finished/Running、每个实际exe及.d保存，SourceCaller.d含六个改动源码。

| Host profile | Passed | 原ignored | 实际exe |
| --- | ---: | ---: | ---: |
| pm-m1 | 27 | 0 | 1 |
| pm-c4 | 32 | 0 | 1 |
| pm-m1-c4 | 27 | 0 | 1 |
| services-m1 | 467 | 1 | 3 |
| services-c4 | 467 | 1 | 1 |
| services-default | 337 | 0 | 1 |
| shared | 697 | 0 | 28 |
| sdk | 80 | 0 | 2 |
| packaging | 438 | 27 | 37 |
| kernel-default | 1196 | 4 | 1 |
| kernel-formal | 1587 | 5 | 1 |
| source-caller | 1622 | 5 | 1 |

Fresh原producer完整20calls、Native13原15executions通过；两Kernel各原54runtime+1bootstrap+1restore及原负控通过，16个public ELF逐节成本均保留。两Kernel runtime最大均248400≤507904，bootstrap SYSTEM64192/NORMAL64032≤65536、restore0，原预算保持。13个Native ELF逐字同A184；两Kernel.text各+3716B，文件SYSTEM+6008/NORMAL+6000B，rodata同尺寸但内容不同，data逐字同、BSS尺寸保持。Boot文件同尺寸，text−8B/rodata−16B，data逐字同、BSS尺寸保持。NOBITS只核尺寸。Static linked proof只证明原布局/调用深度预算，不签runtime/HS峰值。strict SYSTEM9仅签原九Ready observer，不代签ordinary PM-loss/业务Ready/完整M1。公开输入pins见本地final execution manifest及原receipt。

- system：runtime/bootstrap/restore 原root count为54/1/1，actual returncode0。
- normal：runtime/bootstrap/restore 原root count为54/1/1，actual returncode0。

最终完整证据的唯一索引（均在同一本地evidence目录）：`candidate-v3/freeze.json` 为121456B / `f18c4a9a836fa5dacc842396d8ef0f12d4e3e1d1791681db6e188950242c7c91`；`final-execution-manifest-v1.json` 为372353B / `5317d63fddb9341782a21b5938f04a4e1946a169be22bd08c578e00e420fdde8`；fresh `source-caller-full-v1/receipt.json` 为190667B / `5a5075369f5408d2ceaca817269b71263177a8a307b06533d94ac004a41ce55b`。最终fullSC的实际saved exe为72526576B / `3d30e1e9bbe94b127972b390c7c26f794ce2cca167fd2f538ef6946bfc9df88d`，`.d` 为13306B / `95f9422fc498f974e35bcc273b5faf918075525e7e7de89e9f680ac6cc34c29a`，Compiler fresh=false，六个changed source均在actual `.d`；它消费本片fresh producer，不是前面custody-v10/reject-v1使用A184的同大小 `64654b7a…` 二进制。

所有gate的request/receipt/stdout/stderr、原snapshot/whole patch与actual saved binary/.d保留于 `target/evidence/m1-20261019/initial-capability-owned-staging-contract-v1/`；Native产物与原proof留在本片producer目录。185公开Native inputs在清理前由root与reviewer实际hash；所有作业结束且lsof空后仅清本片自有Host target/home及Native cache，68个Native cache inputs转历史，117个公开inputs与原3opaque继续保留并核稳定，具体删除字节/lsof/回执见本地cleanup收据。SourceCaller用本片fresh producer的manifest与22公开输入，两个opaque Source仅stat，由原Rust内部消费。原Native188输入中185公开实际hash、3opaque仅stat；私钥仅metadata，由原producer消费。没有agent读取/解析/哈希外部Source/raw/private handoff/私钥/Guest参数或私有layout dump。

### 失败与修正记录

保原red RC101/87.958825792s，以及所有中间compile/actual FAIL：错误default exact0row只编译；Noop World返回值stack overflow改为原位closure，未抬32MiB Host stack；MC result比较、局部mut/Endpoint/constgeneric编译错；Wait holder应ProcessExiting、无效空freeze及Replay误当Fresh三次驱动oracle；canonical current clear误用pager barrier；缺8Root D90导致IPC WrongState；Reserved ref应减2与parentchildren应0；只调dynamic leaf不调adjacent cleanup无法前进；首Uncertain合法WouldBlock不应unwrap。每版actual源码/日志/receipt/产物独立保留，最终修正没有绕过原门或放宽policy/预算。旧v2 runner的executed字段实际含passed语义，失败是否执行以实际terminal row/原始输出为准；v4起分开executed_once与passed_once，不能把原1FAILED记成0执行。

## 4. 新确认P2与后继顺序

**现有F2 / root teardown / 2.5.5 / 父7下登记，尚未修复：PM终态idle把合法资源pending当停机。** 原 `production_runtime_ordinary_reclaim.rs` Uncertain保操作并回WouldBlock；custody-v9有限Host真实叶子实际到此。`formal_runtime.rs:6037–6075` 的terminal caller最终把 `progress_generation_resources` 所有Err转stop，PM成功tail经 `formal_trap.S:288–307` 的kernel-only idle调用它；因此当前调用组合不能继续合法pending。Active/resumable idle在5216–5247已经分类WouldBlock并重试，不能宣称两个lane都坏。当前结论是公开源码加Host leaf组合，不是实际Guest复现。

本片Host驱动仅在已注入Uncertain的WouldBlock情况下显式重试，不代替该formal caller修复，也不把10ACK签成formal整代完成。下一有限change先冻结formal terminal pending的最小before/after与actual selector测试，保idle SP每轮重置、IRQ-off、无用户恢复和其它错误fail-stop；不得混入本片四产品。之后才接原owned-stage/commit/Close/death组合，真实Namespace/provider source及wire继续按原合同推进。

仅本fresh zero-staging PM-loss前置有限完成。owned staging、Required全槽/Namespace、159 ordinary provider/owner-client/bulk/Device、实际PM binary/hardware/外部HS/Guest、完整Unhealthy物理尾和持久journal/typedClose/行回收、第7/8、DYNAMIC、F2/M1保持开放，原142 checkbox逐字/顺序/状态保持。
