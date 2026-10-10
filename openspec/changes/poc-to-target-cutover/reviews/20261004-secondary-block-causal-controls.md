# A/B 块读因果对照与修复收据（2026-10-04）

接续[上一轮12项实测](20261004-secondary-workspace-block-live.md)，本轮沿[原B块读项目](../../legacy-secondary-workspace-block-regression/proposal.md) task1.1/1.2补三组隔离对照。原始未插桩二进制重现了B扇区2144读取失败；补回device ready仍失败；保持错误返回的观察又显示A请求在poll结束之后才完成，随后原错误路径把A地址加成B地址。三者收窄了因果，尚不足以签署原B首次启动故障的完整根因或最小生产修复。

| ID | Task/spec接点 | 对照与审计结论 |
|---|---|---|
| CB01 | 1.1 源与工件 | 从上一轮已提交证据恢复8a3beea的626份构建输入、55个可执行工件和固件；只重编两种隔离service-blk。其余54工件在首次构建检查及最终还原时匹配原SHA，未复制主工作树或并行修复。构建/运行命令、输出、差异源和二进制均保全。 |
| CB02 | 1.1 真正终态 | 三个interactive runner均出现guest错误后由专属harness TERM自有进程组，实际返回143；不存在自然NORMAL通过、exit或双SRST验收。两个RV64构建RC0，不重做上一轮五条构建或固件签名。 |
| CB03 | 1.1 ready对照控制 | ready-restored只在原诊断版本的PFN0/setup_queue之后写device STATUS=7，poll上限、偏移和重试逻辑未改。A/B启动、B cmp identical和HELLO、回A cmp identical均成功。额外MMIO写与诊断状态会影响时序。 |
| CB04 | 1.1 ready对照失败 | 第二次切到B再cmp时block2144失败。DMA=0x87810000、QueuePFN=0x87810、device STATUS=7、avail.idx=1、used.idx=0、status-byte=0xff、code=1（poll耗尽）。B先前已尝试offset，故没有第二次地址重试。 |
| CB05 | 1.2 排除单因 | 补device ready不能单独闭合故障；地址与PFN在该快照中相符也不证明设备已完成请求。上一轮status0问题仍成立，但不能把status恢复写当成完整修复提交。 |
| CB06 | 1.1 迟到完成 | late-observed保留STATUS=7，并在reap原错误之后、reset/新enqueue/notify之前观察同一已发布请求，错误返回保持不变。切回A的block2144先以DMA=0x85810000/PFN=0x85810提交，初始used.idx=0/status=0xff；等待后同一位置变成used.idx=1/status=0。中间没有该driver的新请求发布；这是真实迟到完成观察，不是成功重试。 |
| CB07 | 1.2 错误偏移因果 | 初次reap的Err仍经原result?返回，transfer于是对A也执行+0x02000000；第二次DMA/PFN成为0x87810000/0x87810，原A本地队列未完成，仍返回IoError。故poll耗尽不是B地址识别证据；这个同次链路已观测，不能再用“首次错误就猜B”保持地址权威。 |
| CB08 | 1.1 原二进制控制 | original-control还原原driver、原service源及原service-blk工件SHA ae107eab…，没有新Cargo构建、诊断读/状态写/等待。A→B cmp identical/HELLO→A cmp identical→B再次cmp时重现block2144 InvalidArg (virtio I/O)与Store。复现了原收据的扇区及外部错误；触发点是往返后，不是原收据中的首次B启动填充，因此不冒充相同运行条件。 |
| CB09 | 观察边界 | late的第一次初始耗时是13670 raw time ticks；观察后完成仍不改变原Err。第二次初始耗时13640 ticks、最后观察间隔1039600 ticks；上限为1000000 ticks或50000000循环迭代。诊断注释把ticks换算为100ms，但本轮未独立确认运行DTB timebase，报告只使用原始ticks。加读、等待和随后reset/重试时序均被扰动；无设备内部完成时间或主机调度归因。 |
| CB10 | 1.2 修改范围 | 原固定offset猜测、每笔PFN0全设备reset及A/B共享单物理设备已归[LB17/C6 J3→C7 K1](20261004-secondary-workspace-block-live.md)。本轮补充poll结束时请求未取消且可迟到的事实；仍须owner明确实际DMA地址来源、未完成请求回收及设备切换责任，再决定现有consumer闭环或原退役替代。未另立legacy升级项目，不新增retry/wrapper/owner，也不以放大poll签收。 |
| CB11 | 1.1–1.4 任务状态 | 1.1的独立失败、源/工件和queue观察已补足一部分；原首次B启动全过程与完整跨workspace完成归属未闭合。1.2的最小修复裁定、1.3的修复及生命周期验收仍未完成。1.4本轮的两条strict、归档读回与专属清理已记录，但不改原四项勾选。 |
| CB12 | assembler 1.1/1.2 | 静态复核[82821d3d、原4/4收据](../../legacy-assembler-inactive-consumer-reconciliation/evidence.md)：原表和prepared descriptor在撤出前保留需求；同revision failed不自动重试、无关active跳过；显式图更新中仅对依赖已可用的inactive调用原re_attach，缺依赖保持inactive。没有增加长期图/owner。 |
| CB13 | assembler 1.3/1.4 | 原收据18项runner包含8新项，修复前替换源有6预期失败；原10/15/17三组共享10项，不能称42独立用例。RV64/隔离整构建与原F1/H/F2日志属于实施收据，本轮未重跑。新增组合只由host fixture覆盖；原runner因H指标行头交织返回1，不能记为完整VERIFY通过或ordinary app-deps验收。 |
| CB14 | net DMA 1.2/1.3 | 静态复核[a84ad953、原5/5收据](../../legacy-net-dma-state-retention/evidence.md)：initialize_state先清8个u32，再原位保存GO HPA低/高word；virtio初始化/首次切换验证零、对齐、加法和RX QueuePFN范围。TX descriptor位于更低偏移，RX PFN上界同时覆盖TX；保留已有no-op分支。 |
| CB15 | net DMA 1.4/1.5 | 原29 net/28 sos/2 helper及RV64、反向首次切换guest为实施证据，本轮未重跑。GO=0x86000000、RX PFN=0x86001、descriptor0=0x86002000，两渠道各8帧且host echo8帧；标准runner因隔离反转顺序的channel2断言返回1，原5/5限定目标完成，不代签整脚本或NET-1/M1。 |
| CB16 | stack docs 2.1/2.2 | 静态复核[150fe892、原2/2收据](../../kernel-stack-fact-reconciliation/evidence.md)：GNU_STACK只约束ELF geometry并链接runtime policy；调度正文与plan §2现时预算为C4 512/496/16KiB、C3 256/240/16KiB，保留带日期旧checkpoint及独立bootstrap64KiB/HS128KiB。数值与cfg、gate及原ABS anchors相符；纯文档修正，本轮无重建/签名/guest。 |
| CB17 | wait取消控制 | Luna只执行冻结函数的三项宿主对照，macOS /bin/sh Bash3.2中，ps确认T状态的自有child仍在jobs -pr和jobs -p；三个helper均识别并回收目标，独立控制child保持存活至显式清理。该疑点未成立，不立项。两次早期harness采集错误和未确认T状态尝试如实保留并排除；无PID复用模拟、完整脚本或QEMU复验。 |
| CB18 | C5/M1 正式闭环 | 旧B cmp/HELLO、F1/H/F2与文字同步不等于真实登录、typed Action/StartCommit、ordinary Native、正式/app/deps或D124 modern-only通过。本轮只有审计、对照和导航；产品源码、架构正文、原任务和C5 apply不变。 |

三轮原日志、注入事件/UTC/实际终态、两组差异源码与二进制、私有runner与helper、两次构建、三项修复的提交字节及宿主取消对照见[证据manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/secondary-block-causal-controls-20261004/manifest.json)。原源、55工件和相同磁盘通过上一轮已提交归档的SHA引用，避免重复保留三份64MiB镜像。归档验证器只读字节及记录，不重跑测试、构建或guest。

这是已有B回归项目的证据补充。当前确认的错误偏移与reset假设属于已有退役债务；剩余机制选择应在原项目明确，不能把诊断等待移入产品来当作修复。并行package-catalog、uaccess及M1正文改动不纳入这三项实施收据的复核。
