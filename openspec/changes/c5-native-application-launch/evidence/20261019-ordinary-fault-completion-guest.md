# 单个普通 Fault 退出对象：实际 Guest Completion 与 PM ACK

2026-10-19，main `2e820cc5193f634e6b64486196fb7c60e02f3199`。本片只补 handoff 第7项的一个实际 Fault cohort 执行证据，不改产品、测试、fixture、ABI或预算，不关闭父项。

## 执行来源

复用 `m1-pm-receive-endpoint-00bafb03-20261019-v1` 保存产物，真实 producer build base 仍是 `00bafb03`；当前714份输入逐项精等该批完整门的输入，没有把旧 producer/Host/strict SYSTEM9 重标为本片 fresh 执行。此前完整矩阵与成本见 [PM Receive 域修复](20261019-ordinary-pm-receive-endpoint-domain.md)。本片没有新增 Cargo 构建。

证据根：`target/evidence/m1-20261019/ordinary-fault-reclaim-observation-v1/`。独立review先核冻结的 `diagnostic-index-v13.json`（4259B，SHA256 `5a3d3734a47893e14669ffbc875ff9a6901e80d7d842e5ed0e22c1ad9340e18c`），随后只启动一次原 verifier 全链。公开输出目录：`/Users/lordcasser/workspace/scriptos-artifacts/m1-fault-reclaim-2e820cc5-diagnostic-20261019-v1`。

v13精确复用原v8，仅将 LA Close 与首次 PM ReadCompletion 两个提前停点改为 continued 事件，再补一份完整公开 Completion 的受限拷贝观察。原1024 selected calls/600秒、producer provenance、opaque内部校验与磁盘拷贝、QEMU/清理保持。agent不读取外部Source/raw/key或私有Rust/journal布局。没有继承v12的VU StartupData探针。

原执行仍为 **FAIL/GDB1/QEMU0、非timeout**：此overlay保持 `complete=False`，最终在 actual ACK 回复处以 diagnostic stop 结束，不能套用原SYSTEM9 PASS reducer。实际外层耗时246.973344s；公开事件882，363 calls/363 reply pairs，每对role/frame/sepc精等且PC+4，没有未完成的selected call。前后原输入字典及714源均稳定；actual observer逐字等原脚本加冻结overlay。

## 同一 target/exit 的尾链

PM Acquire342返回原provider-local Process raw `1125899940397059`（local slot3/gen2）、缓存lifecycle epoch10；同Permit344 StartCommit返回Started。后续全部以此原handle和exit1调用，没有从公开ObjectRef伪造handle。

| 实际调用 | 公开结果与边界 |
|---|---|
| 345 Observe | ExitPending，pending AddressSpace\|Backing，exit1/sequence0。 |
| 347 Progress(exit1,expected0) | Reclaiming，pending仍12，sequence1。 |
| 353 Observe | 同target/exit，sequence1。 |
| 355 Progress(exit1,expected1) | Reclaiming，pending仍12，sequence2。 |
| 357 Observe | Completed，pending0/blockerNone，exit1/sequence71。 |
| 360 ReadCompletion | Native `[0,1280,9,1]`，完整record绑定下述ObjectRef9/1、exit1、epoch10。 |
| 363 AckCompletion | 同target/exactexit1，Native `[0,0,0,0]`，正式分类 **Acknowledged**。 |

sequence2→71之间由原kernel idle resource driver继续推进；本探针没有逐步捕获中间69单位或HS transaction stream，不能称每一步都由active PM Progress发起。旧PM Reply348在继续后也恢复并形成规范pair。

Read的输出地址来自 `request[5]=2858151936`，`request[4]=exit1`不是地址。三个实际uaccess success在同PM frame1210132264上分别匹配zero-magic8B、offset8的body1272B、final-magic8B，source/user/count/direction及advanced success寄存器逐值相符。总新增公开读取 **1288B=8+1272+8**，最终只拼后两段为完整1280B。先前只读inventory中的1296口算错误不作为权威；v13冻结方案已明确更正。只有最终Native Success后才签完整copyout。

## 完整公开历史记录

离线decoder逐项对照原Shared Reader/decode/validate及稀疏HandleType集合，并再核SDK的Native回显/exit/cached epoch绑定。结果保存在 `diagnostic-disposition-v13-v1.json`（21145B，SHA256 `788b41d91b4c31847f20b30869c626d07a7ea21db2264f494e2755b1ebe5be89`）；完整1280B hex、所有字段、三段copy与原receipt/log pins均保留。

- 所有子record的Process/exit一致：**Process ObjectRef9/1、exit1**；与PM local3/2是不同域。
- termination为Fault/Kernel/status2，lifecycle epoch10；System subject/package1、assembly revision1、workspace1/gen1。terminated AS9/1，无附件。
- Published AS closure为AS9/1、epoch10，Reclaimed→next generation2、previous generation1；11leaf/11unique/11scrub/0retained，remaining attachment/owner均0。
- finalized释放1个thread、关闭0个handle；handle closure count0，前后快照精等。Published historic owner为 **Thread9/1**，pending0；current_view_count9是原全局current-view快照，不能解释成该退出对象仍有9个current view。
- AS closure、layout seal、page set、disposition、VM leaf、resident detach、scrubbed及Published thread/current-view/release的完整digest均保留；IPC/Device closure均absent。

Shared codec只验证表示和身份一致性，不强制所有物理关系。本片另测得term epoch=AS closure epoch、terminated AS=closure AS、unique=scrub+retained、两个closed-handle count相等；这些实测关系与剩余责任0单列，没有冒称是codec自身检查。

原生产源码中，`production_runtime_ordinary_reclaim.rs` 复用同一D130 cursor、原initial Output/Private owner及Release→page closure→ACK；`commit_published_d90_final_release` 要求same ASOwned lease、exact cleanup exit及initial backings complete，消费原typed Published closure，再记录closure并退役原MC lease。公开Completion由这一真实链产生；观察到的Completion和ACK可与该批实际binary/source联合解释这个单Fault对象的终局。单凭DTO格式或非零digest不能代替逐个HS调用观测，也不能扩签其他资源cohort。

PM原client在full decode后先把完整bytes拷入RAM bank，再发布row/checked sequence，才转到后继Ack。实际363调用与冻结PM binary/source支持这条RAM接受顺序；本probe没有读取私有journal，不签Assembler持久consume、typedClose、行回收或PM死亡后的恢复。

## 保持开放

v12是另一轮独立的固定StartupData头诊断：实际VU entry观察到规范128B、argc0/无payload，随后same-frame scause2；其审计位于 `ordinary-dynamic-terminal-v1/diagnostic-disposition-v12-v1.json`（6799B，SHA256 `5d878869958f9892540a75c5c84422e5cd7f92ae4da3927eb089991176a3f97e`）。它不能与v13拼成同次exact ELF/entry/Process身份联合，也不单独证明具体consumer失败谓词。通用NoEnvironment不禁止argv，不能据此硬编码fixture参数或改consumer绕过。

本片不覆盖生产IPC provider/owner-client/bulk、active Device/HS/PLIC/DMA、满journal/完整Unhealthy尾、Assembler持久consume/typedClose、业务Ready或成功业务退出。argv输入合同、exact selected ELF/entry身份、handoff父7/8、DYNAMIC、F2/M1继续开放。下一片沿既有argv合同欠项独立设计并实现，不把业务Ready当故障回收测试的前提。
