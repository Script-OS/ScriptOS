# B1 Package 空 backing 回收

父提交：`bbe7be3d70d3ee36f07d7fd497b0dc67396603c4`。本片只细化原 `2.3-resource-startup` 的 Package heap 生命周期，关闭 `2.3-package-empty-backing`；启动峰值、最大批准输入、MM Installed/物理联合验收、ordinary app 余量和 guest 继续原总项，完整 2.2/2.3/2.5 与 M1 不关闭。

## 修改

原 Package GlobalAlloc 和两块 Entry scratch 的 dealloc 仅释放 payload，空 allocator 页继续占用 MM backing。沿原 `mem::Heap` 的 free/committed 位图选一个连续空段，仍经过原 `prepare_decommit` 全段校验与隔离。live、remote-pending、未 Commit 页不进入候选；没有新 heap、队列、resident owner、预算或 arena 上限。

NativeHeap 将这个精确段接到原 DecommitAnonymous 请求流，复用现有 begin/abort/poll。bootstrap_heap 在 dealloc 后逐段维护，每段必须等原 finish_pending 的 exact completed success；总段数受既有 MAX_PAGES 限制。未知结果保留同一 request 和 quarantine，拒绝保留 confirmed backing 并停止。Package 的 GlobalAlloc 和显式 scratch 共用这条路径；失败沿原 ReadyFailed/Unavailable 终止，不继续 Ready 或复用未知页。catalog 所在 live 页保留，reservation 不 Release。

原 source encoder 的 per-root 显式启动下界数值未放宽；仅纠正旧的“scratch 不 Decommit”说明。workspace 仍保守汇总分项需求，没有把后续退款折扣提前用于接受。

## 实际控制

所有 Cargo 串行、offline/locked、固定 nightly-2026-07-20、jobs2、incremental0。host 原测试使用实际 NativeHeap/frontend、真实 Package verifier 与原图片 producer/readers；MM executor 是脚本 transport，不能解释成实际 Installed 或物理退款。

最终 host-v4：mem 15 passed、runtime-native 35 passed、system-services 272 passed，0 failed。覆盖同页另一 live slot、完整大 scratch 回收后重新 Commit、remote pending、unknown/rejected backing、exact retry、原 panic scope 和既有恢复/签名/Native 内容控制。

当前268B机器 Catalog、原两 winner/完整两-key policy、实际31MiB Normal image→RecoverOpen→remount→原 Ref/Object reader→完整 winner verifier，仍53次 Native allocations；全部原 object/record/Ref 身份、业务验证和 requested/allocated 峰值保持。另保留原146B Catalog、非空历史与33 allocations 的独立控制。

| 当前两 winner 阶段 | confirmed backing（4KiB MM页） | 历史峰 |
| --- | ---: | ---: |
| 三块显式 allocation 同时存活 | 80 | 80 |
| winner 全部验证完成、scratch 尚 live | 80 | 240 |
| 两 scratch drop、catalog live | 16 | 240 |
| catalog 最后 drop | 0 | 240 |

单因素 red：只将 mem empty selector 改为 `0u64`，同一最终 current-machine gate RC101；53 allocations 和同一 image/policy/records/Refs 下，后三阶段分别回到240/240/240。完整控制源码保留，随后精确恢复；最终 host-v4 与实际 Native 编译读取相同626输入。

## 当前实际工件与资源边界

原完整 M1 driver 新执行20 calls，全部 RC0，134.686s，626输入 before/after 全等；实际九/四 roots、两个 kernel、完整 Manifest/source/signed image 和 HiveBase ELF 均保留。它仍是 offline producer，没有 runtime admission。

独立LE parser81/0读回：新 SYSTEM 静态 V/P/R 为1909/1606/1891，NORMAL为667/588/659。Package 新 plan180/111/178，比旧制品多一个 SealedImage resident 页；所有原 root/workspace ceilings保持。当前SYSTEM剩157 resident页，不能容纳仍为240页的host confirmed峰：条件算术1891+240=2131，比2048多83页。没有据此伪称实际 guest 故障，也没有把 Ready 后16页偷换成启动峰值。MM import107是额外 transport，完整回收后回到semantic baseline，不能从1891再扣107。

原 Native full-stack gate 对新13 deployments/10 distinct ELF+limit 全部RC0；Package115568/131072B，其余关注值Raw65296/524288、两Assembler28736/262144不变。新原 HS closed graph+实际assembly合同：123552/131072B，128KiB上限未增。

Luna 对旧E23和新两kernel分别执行原静态子集：每侧实际50个S1 roots均通过，最大433024/507904B，D126 entry prefix、anchors、bootstrap64272/65536B通过。原普通 terminal memcpy guard 在两组两侧均失败，完整 boundary assembly suites及whole formal ABI未执行；保留失败，不将该静态子集解释为整个formal/runtime通过。该旧路径问题另归原审计任务，不混入本回收修复。

## 保全和交付

本轮 E 为 `/tmp/scriptos-b1-m1-startup-resource-evidence-20261008`。保留原 baseline、当前626源码、实际 Native inputs/ELFs/dep-info/receipts、两套原恢复输入与完整阶段统计、单因素 red、原 HS/Native/kernel 静态结果和独立 review。

初版新测试三处 `unwrap` 缺 DrivenHeapError Debug 导致编译RC101；改为报告原 error 字段。host-v2 的两项失败来自仍期待旧留存的断言，阶段已完整打印且峰仍240；最终断言明确保留240峰。stack helper-v2错误版本路径在首个ELF读取前失败，零LLVM gate，原草稿保留；仅v3为新完整Native结果。inventory-v2复用了旧说明中的call-depth/physical sharing错误，数值81/0保留，当前解释以v3为准。target retention-v1因receipt发布缩进错误只发布host receipt，但两份inventory/copies完成；v2逐项核实际selected copies和原inventories，仍要求实际归档成员回读后才清理。

证据包固定为同目录 `20261008-b1-package-empty-backing.tar.xz`，不含外部私钥或完整Cargo target。候选冻结、独立审阅、实际归档核验及本轮491+2470文件（1657547895B）的owned target清理记录在交付补充；他人的工作树、target和旧归档保留。

### 固定交付补充

外部候选 F 为958789B，SHA256 `26b90c1ab8463d27010c53ced6c42f2412a8aff5727c902ca08bc0cb14df1510`；1629文件/309855268逻辑B/203目录mode冻结。独立完整F读回0差异，Root候选38/0，only empty-backing PASS/STOP；新actual43/0、新Native10图/13 ELF、新HS原graph/assembly与旧kernel失败边界均绑定。本次独立候选审阅已STOP，不扩张为资源总项或guest验收。

STOP后仅加入候选F、review leaf及其descriptor绑定的外部独立readbacks、归档helper。归档1643 payload加manifest，共1644实际regular成员，逐成员stream读取bytes/SHA256/mode全等，无hardlink。archive为18371328B，SHA256 `fc64922dded48034f53a11d983a8907bfb763a848d67fbeb81b1f6d2fdfddcd1`；payload311533029逻辑B，manifest336647B/SHA256 `30303e764ae50c0453548a5f9b469762544b7dbd8b485274b0c4b04c730a06a0`。冻结1629文件均逐字保留，候选MD留在包内，本段是包外最终交付补充。

实际成员核验后，再逐项核两owned target实际2961文件/1657547895逻辑B和selected archive witnesses，然后仅删除本轮host491文件/212290744B与Native2470文件/1445257151B；二者现均不存在。其他工作树、target、旧证据保留。外部最终receipt为 `/tmp/scriptos-b1-m1-package-empty-backing-final-archive-20261008.json`。exact14路径独立提交及push的固定SHA由外部commit/push receipt绑定，避免证据文档自引用。
