# Formal 调度、计时与 idle 审计（2026-10-03）

源码基线 `b988f96ff0f27ccdd16380100b55623c77000d56`，承接 [WaitCore](20261003-wait-core.md)、[VM switch](20261003-vm-mapping.md)和 [D90 completion](20261003-d90-completion.md)，按 CORE-1/WAIT-1、Thread/time §2.21.2/2.21.7/2.21.8 与当前 C4/C5 task 边界逐项核对。**没有确认新的调度实现缺陷**。确认当前调度正文没有交代 plan §389 已选定并接入的 readiness-preemption 例外，已 [独立立项](../../scheduler-readiness-preemption-contract/proposal.md)，PROPOSED、未实施；正文中的当前预算副本补入 [既有 stack 同步项](../../kernel-stack-fact-reconciliation/proposal.md)，不重复立项。

| ID | task/spec 不变量 | 实现证据与边界 |
|---|---|---|
| S01 | 正式与 legacy 的证据不能互代 | `formal_runtime.rs` 为正式 fixed-slot publication；`proc.rs` 的 PID/message queue 调度是另一 artifact。当前任务仍只开 C5 设计门；本轮不借 legacy preempt/QEMU 回归证明 ordinary Thread 或全部 DTB hart 已验收。 |
| S02 | Ready/Running 只有一个 scheduler 真值 | `FormalPublicationState.threads[]` 的 Ready 为唯一有界集合，current tuple 引用其实际 frame/stack/satp。lifecycle 内部 Ready 表达 schedulable，Running 只属 publication；未见第二 ready queue/cursor。本轮直接操作的是该正式 publication 的 host fixture。 |
| S03 | current/target 必须 exact generation、frame、stack、AS | `formal_runtime.rs:1091/:1376/:3767` 与 production joint preflight 核 target Live/Ready、无 WaitId、initial selector、Native class、frame/stack 和 AS；Yield commit 前重验。实际 frame/stack、target drift 和 current-relative fixtures 通过，host satp 是 fixture scalar，不是 CSR 写入。 |
| S04 | 普通 Yield 不因低槽优先而饿死其它 Ready | `:1138` 从 current 后一槽回绕，排除 current；无其它 Ready 才 self-yield，`:1500/:1507` 沿 Running→Ready→Running 发布原 tuple。实际多槽/回绕、self-yield 和 drift 负例通过，不代签 CPU quantum 或时长公平。 |
| S05 | D90 保留原 current 锚点并排除完整退出集合 | `:2003` 从 anchor 后扫描 future-wake/既有 Ready 的联合候选，并排除退出 Process；`:2104/:2241` 预检 complete exiting set 与 prepared successor。current-relative/wrap、future-wake、完整 freeze/sibling 和无候选 idle fixtures 通过，未执行新的普通 PM/guest D90。 |
| S06 | wake 整批验证后才能消费结果与发布 Ready | `:1545/:1645` 检查 duplicate WaitId/Thread、exact owner/generation/Waiting state/WaitId、Live Process/frame/AS。`:2489/:2565` 第一遍重验全部，第二遍固定 consume/write frame/Ready。whole-batch、第二项 drift、Registering 被拒绝 tests 通过；不会先消费第一项再可恢复地失败。 |
| S07 | wake 返回 winning observation，不能晚到 repoll 改写 | 结果来自原 WaitCore prepared result/terminal preview，同次 status/key/sequence/index/level 写入 saved frame，WaitId 被消费一次。相关 fixture 通过；正文 repoll 冲突与 Terminal sequence/ACK 两个机制缺陷仍归既有 wait 提案，均未修复。 |
| S08 | 调度选择必须区分已选定的事件抢占例外 | `:1306` 只选本次 future batch 最低的非 current waking slot，批外已有 Ready 不参与，empty/self-only 返回 None。实际测试覆盖非空切换、空批留 current、较低已有 Ready 不截获。plan §389 明确记录用户选择；§2.21.2 的统一 RR 当前描述缺此例外，确认文档合同冲突，另立限定同步项。 |
| S09 | 就绪抢占不等于 timer/CPU quota 抢占 | `:6425` 在事件首个 effect 前准备 exact Yield/lifecycle/VM token，`:6388` 等 wakes 提交后才切换；InvokeStart、external、provider Reply/Receive 的源码接点已核。active SIE 不含 STIE，timer 当前用于 idle；没有运行期量子或 ordinary CPU metering 验收，不把事件抢占概括为通用调度完成。 |
| S10 | 首个 mutation 前固定 reply、target 与 AS 计划 | 普通 Yield、active wait、readiness tail 共用同源 publication 与生命周期切换。commit 尾段写 saved reply/推进一次 sepc、旧状态、prepared AS switch、新 current；host joint-target/drift tests 加源码结构断言通过。字符串断言不能执行 RV64 handler 或证明实际 satp/TLB 顺序。 |
| S11 | pending Device claim 的中断 mask 不得重复 claim | `:4710` active 无 pending 为 SEIE、有 pending 为0；idle 加 STIE。实际 helper 检查四种 mask 和 idle reentry/progress 谓词通过；没有新 interrupt、PLIC、CSR 或 WFI 证据，既有 device authority/claim 回收仍沿原合同。 |
| S12 | 真正 idle 是无 Running 的 kernel-owned context | `:2637/:2787`、`:5082` 核 current 空 tuple、idle satp/栈/sscratch/SIE/SSTATUS 与健康 generation，区别 fatal/terminal idle。host 无 successor、最低 woken target 和同 deadline batch 恢复通过；Unhealthy PM barrier 的 C4 修复保留原出口证据，本轮未重跑 guest。 |
| S13 | timer 编程前后处理已经到期的竞态 | `:5082` 先取 now/expire，再取最近 deadline、SBI TIME 编程后再次取 now/expire；无 deadline 可等 external，pending 且只有 STIE 无未来进展则 fail-stop。next_deadline/expire_due 的实际机制 tests 通过，handler 接线只静态核；没有实际测试 SBI TIME 返回或编程竞态。 |
| S14 | deadline equality、Registering 与 Waiting 分开 | WaitCore 到期用 now≥deadline；Registering 结果直接回调用方，只有原 Waiting 加 WakeBatch，zero-spec sleep 不读 Buffer。selected 4 个 WaitCore tests通过，MM admission helper 另核已有 deadline 次序；Start operation 的等号债务仍归原 [request deadline 项](../../request-deadline-boundary-integrity/proposal.md)，不混入此轮。 |
| S15 | ClockEpoch 来自受认证 durable attempt，不能原地换代 | `production_runtime.rs:11440` 从原 ledger 取 epoch，再读一次 rdtime；boot ledger checked-u32 限 attempt。实际超 u32 attempt 的认证 bundle/InventoryBound fixture 被拒绝。WaitCore epoch-transition test 是机制负例，不授权现有 generation 原地改 epoch；没有新 HiveBase WRITE/FLUSH 或 timer-reset 验收。 |
| S16 | ClockNow 无 operation deadline，鉴权与返回用同一 snapshot | `lifecycle.rs:25043` 先核 canonical zero deadline/words/descriptor、Clock right/grant/revocation，再请求原 owner/lifecycle 的 snapshot；两项实际测试覆盖单次读取、错 right/形状、relocated PM exact table。production 普通根仍重查 current/root handle 后以同一 now 派发；host 传入的 ticks 不证明机器 counter 连续性。 |
| S17 | 当前 runtime budget 必须区分 C3/C4 与 guest/host | `formal_runtime.rs:78` 非 C4=256KiB，C4=512KiB，reserve=16KiB，C4 token ceiling=496KiB；正文当前 formal/dispatcher 段仍无条件256/240KiB，同因补入既有同步项。本轮 `RUST_MIN_STACK=67108864` 只是 host test 环境，不是 guest 栈预算，也不证明完整 release call-depth。 |
| S18 | 运行与结构断言按实际命令分别记数 | 28 条 exact 命令使用 `formal-c3,c4-memory-import`，每条实际选择/通过1项，无零选/失败/ignored。21项host状态fixture、2项纯helper、5项源码/汇编字符串断言；后三类不能统写为28项状态机或guest测试。17个 inventory 声明仅为初始盘点。没有新增测试或观察补丁。 |

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/scheduler-time-20261003/README.md)保全全部 argv/env/UTC/RC、原 stdout/stderr、源码 SHA、物理声明与分类、既有选择历史及工作树任务快照。五份核对源码、Cargo manifest 与 Cargo.lock 本轮未改；独占 Cargo target 实测772160KiB后已按确切路径清理，原日志保留。

CPU按认证timebase计量、persistent quota、donation/fairness、普通多Thread与所有 enabled hart 的调度/remote wake仍是长期目标和原C5普通runtime门。本轮没有替它们立虚假的完成结论；新增提案只同步既有规则，原任务勾选、权威正文、启动工件和C5 apply不变。并行M1设计文档保留并排除提交。

## 文档合同跟踪（2026-10-04）

[scheduler-readiness-preemption-contract](../../scheduler-readiness-preemption-contract/proposal.md) 已完成限定正文同步：§2.21.2 区分普通 Yield、D90 successor、idle 与受限事件 batch；§2.21.8/WAIT-1 区分事件就绪抢占和仍未接入的周期 timer/CPU quota；fault §2.24.7.1 同步 active external route。见该 change 的 [证据记录](../../scheduler-readiness-preemption-contract/evidence.md)。这只关闭文档合同冲突；不增加 guest CSR/PLIC、运行中 timer、CPU metering 或 SMP 证据，原 C5 apply 与任务状态保持不变。
