# Tasks: poc-to-target-cutover

> 本文件是当前 **C4-ELEVEN-ROOT-PREPARATION** 窗口的执行清单。
> §1–4保留已完成C3窗口与C4设计门的证据；当前执行§5，十一根运行出口尚未达到。
> 开工先读 [plan §2](plan.md#2-任务状态和证据等级) 的当前快照、
> [phase 游标](milestones/closed-world-cutover.md#1521-当前-phase-游标2026-09-07) 与
> [M1 归属](../../../docs/roadmap/milestones/m1.md)。下列切片不是长期任务的 VERIFIED 标签。
> 每次只执行前置门已满足的一项；完成时同次回填 plan 当前状态、证据和下一步。
> 外部条件只阻塞依赖它的切片：例如 2.2 缺 signing key 时，2.3/2.4 的独立 host/ELF 工作仍可按既有前置推进，不能勾选 2.2 或伪造 QEMU 证据。

## 1. C3 栈与调用图证明（ABI-5 / BOOT-1 / LIFE-1）

2026-09-07：1.1–1.3 已完成。完整 bootstrap 门已改从 `_start` 计入入口父帧，
经回滚和 BindGeneration 栈切片后为 59,520/65,536 bytes；33 个 runtime ROOT 全部 ≤24,576 bytes。
正式 host/cross/ELF/debt/signed raw 门通过，kernel 843 项测试通过；未放宽栈预算。
D126 exact `2 << 32`、HS stvec 对齐和 runtime CSR 消费者已修复。
LaunchAuthority 已对齐 C3 六根；Frozen resident 清理已真实 QEMU 回滚到 typed Retired、ledger 保持 Unhealthy。机器 epoch 3 将共享启动窗口改为 10 秒，正式门通过，PM StartCommit 实测成功；publication 前后 snapshot 校验已修正并实测进入首次 ASID switch，随后 RFENCE ecall 被 HS 拒绝，尚未执行 PM VU，2.2 保持未完成。
2.1 已完成，2.3 代码/host/ELF 通过但 D90 运行故障证据未齐；2.4 已审计、尚未实施。
RFENCE 已真实进入首次 VU restore，非法 vHart 请求返回 -3。HS 初始化 scratch 已独立收束，原越界点实测 58,368/131,072 bytes。
用户已批准并落地普通 resident pool 的 G-stage RWX、4KiB VS-stage 强制用户 W^X/NX（design）。QEMU PM 已执行到首个 VU ecall；独立栈页取指与代码页写入分别触发 VS fault 12/15。Published permit 的运行期撤销校验已修正，844 项 kernel 测试和正式门通过；QEMU 已完成 MM StartCommit 并执行 MM bootstrap。MM Ready 前 endpoint Wait 的 handle/object namespace 混用已修复，RuntimeContract 已通过并发出 Ready 请求；Ready 收尾 scrub_backing 写控制页触发 VS store fault；已定位为 bootstrap-only 控制页与当前 MM 页表之间的可达性冲突，用户已批准并完成 design 中 gateway 共享映射，证据见下。Ready 后 Endpoint 身份校验已独立改为当前 table + Published route，并在 commit 重检；845 项 kernel 测试及正式门通过，新镜像复验 Ready 前路径通过。控制页 alias 已真实提交 MM Ready 并切回 PM；三组用户态取指/读/写拒绝为 VS fault 12/13/15，846 项 kernel 测试与完整正式门通过。PM 随后启动下一个根服务返回错误，继续定位；六根/CryptoReady 仍待验证。
HS canonical 完整栈门已闭合：决策 hart 的 `_start` 含保留父帧、panic 与 bootstrap trap 为 122,896/131,072 bytes；六项汇编变异/父帧测试通过。此门不代签 SMP secondary 栈。

- [x] 1.1 关闭 final ELF 的 exact local-jump/callee 分类缺口，重新取得 runtime roots、两个 StartCommit probe 和 bootstrap root 的保守 numeric call-depth；继续拒绝无证明的间接调用和递归。验证：现有 walker 正反 fixtures、真实 RV64 ELF，记录 hottest path；数值超限留给后续对应切片，不以分类完成宣称栈门全绿。
- [x] 1.2 在 1.1 的实测路径上逐项收束 bootstrap 大 frame，使从 `_start` 开始的完整 bootstrap 栈域不超过 D126 的 64KiB，并进入 enforced ROOT。每条超限链独立提交；验证：真实 ELF call-depth、原有 host 语义门，无新增内存权威或放宽阈值。
- [x] 1.3 在 1.1 的实测路径上收束 runtime 与两个 StartCommit probe，使所有 source-stack 路径满足 24KiB 预算、32KiB stack 保留 8KiB 余量；两个 probe 进入 enforced ROOT。验证：默认 formal 栈门没有 BLOCKED/UNKNOWN，生命周期/Reply/Wait 发布原子性回归保持通过。

- [x] 1.4 补 HS 完整 bootstrap/运行 trap 调用深度门：计入 `_start` 父帧和 `_enter_formal_boot_kernel` 保存、trap 恢复的同一 HS continuation；补齐 precompiled helper metadata 与 indirect/jump-table 证明，拒绝 UNKNOWN/missing-size。完整最深链须满足原 128KiB，不能以初始化帧收束或单点 SP 替代。

D124 启动期 PLIC pending closure 已补齐，模型测试与正式门通过；QEMU 已越过 block/RNG StartCommit，MM runtime Clock::Now 的 phase validator 已修复，QEMU 已完成两次 MemoryControl/回复；Wait sequence-only成功解码已修复，QEMU block已提交RootReady；ordinary provider Endpoint Wait已接入，847项kernel测试和正式门通过，QEMU已提交block/RNG RootReady并切出；PM恢复后的MM表数量误拒绝已修，QEMU已启动raw-store/entropy；raw-store verifier已原地reset，入口单帧降至47,328并实测通过首Clock/两次bulk获取；boot-session父子帧叠加已独立收束，入口帧7,392，正式门/QEMU前缀回归通过；DescribeNamespace无附件RPC已真实QEMU闭合，851项kernel测试及正式门通过；ordinary控制快照/Close已修并实测成功，852项kernel测试及正式门通过；当前到达带附件block Read的UnsupportedOperation边界，下一步接bulk I/O；完整raw调用图与mount运行仍待证明。runtime fn23 的 disabled-source completion 已作为独立切片修正并通过模型/正式门，真实 IRQ/ACK 证据仍待推进。

Bulk I/O 接线前提已补：ordinary Buffer 本地窗口查询复用既有 custody，lifecycle Reply 已拆出
prepare/abort/revalidate/commit，供页表修改前联合预检唤醒；正式门 kernel 852、34 runtime ROOT
与原 HS/SoS 预算通过，QEMU 前缀仍回归至单附件 Read 的 UnsupportedOperation 边界。
单 Borrow Buffer 的 PreparedInvokeStart 专用机制与 sealed policy 观察重验 facet 已完成，
完整正式门 kernel 855、34 runtime ROOT/原预算通过，QEMU 原前缀回归。
正式 Start/观察现已消费上述机制；bulk proof 原位化后 Start 23,920 bytes，kernel 857 和完整正式门通过。
QEMU IPC prepare 成功，provider Published mapping view 缺失导致 bulk prepare 返回 InvalidHandle(2) 并回滚。
MemoryControl op6 的 latent provider view 发布与幂等重验已独立补齐，kernel 857/完整正式门通过；
QEMU raw Read 已取得 Invocation handle 并进入 Wait，block 在尚未闭合的 Receive 路径退出。
bounded Receive 附件交付/失败清理与正式 bulk Reply 已接入。Block Buffer descriptor/policy
预算已对齐为1，kernel862与完整正式门通过；QEMU两次Read的IRQ/ACK、Reply、TakeResult/Close
成功。provisioned测试副本已通过anchor选择，随后ReservedPrefixRead触发AuditUnavailable；
启动期audit drain消费/暂存契约需要架构裁决。caller Cancel准备接缝与formal接线已完成；
kernel864、35 runtime ROOT及完整正式门通过，Cancel为21,888/24,576 bytes，QEMU两次Read前缀回归通过。
真实Cancel trap尚无运行证据；过期Invocation grant与超时后Cancel的清理契约作为独立债务记录于plan，2.2不勾选。

## 2. C3 启动、运行与失败闭包

2026-09-08：用户授权按推荐采用D131；目标改为七根，现有六根运行记录仍只是历史证据。
取舍见[临时决策记录](decision-review-2026-09-08.md)。2.6–2.8是2.2的启动审计前置；
持久化递归协议不混入当前收集实现，作为C5首次用户激活前硬门。

- [x] 2.1 独立关闭 Device StartCommit local tail：在首个 HS effect 前准备 exact WaitSource，或按已定契约保持同一 reconciliation owner。验证：WaitSource 容量耗尽时 HS 调用为零；lease-success 重入时 operation/Device/StartPermit 保持一致，不伪造 StartFailed 清理；对应 ELF 栈门保持通过。细节见 plan 的 Split P0。
- [x] 2.2 B3d：在适用的启动安全与栈门及D131收集前置通过、合法外部 signing key 可用后，走正式 build 链生成并回读认证 exact-seven signed raw image，再运行 stage-only harness。验证：PM-first、MM Ready、Audit CollectingReady、block/rng/raw-store/Entropy 真实运行与 CryptoReady；记录 raw image/ELF/profile 身份及 QEMU 输入，不把 happy-path 当故障恢复完成。
**2026-09-09 2.2完成核对**：§74确认v52/formal67真实七根ELF、signed raw回读认证与用户授权
测试key；§72无注入stage-only运行的PM-first、MM→Audit、全部Ready/mount/CryptoReady、
301条Drain及冻结输入身份通过，2.6–2.8前置已完成。此项只收口正常签名启动，不代签2.3–2.5。

- [x] 2.3 B3e：将 ordinary SYSTEM root terminal 的既有 host 语义接入同一 dispatcher，闭合 source Thread 栈预检、idle 栈上的不可失败 D90/publication/AS 尾段和 scratch 清理。验证：原 host 对抗门、真实 ELF 两个栈域证明与正式入口故障证据；不在此项扩张 PM 整代 teardown。代码、host 和 ELF 已通过；正式入口已有 Audit Exit/Fault（启动期及全Ready后）和首次Ready前的ReadyFailed，包含跨栈/D90/scratch、PM自然终止与整代回收证据（临时§56–57、§61–62）；§68–70及§73已补不同successor与RNG/Entropy/Block实际入口；§75逐项复核后完成本项。
- [x] 2.4 在 2.3 后闭合 PM whole-generation teardown：处理 MM/ordinary root 已启动后的 PM 丢失及 Unhealthy 收尾，按既有 ledger 事实有界推进。验证：所有 WaitSource/Endpoint/AS/device/completion closure，禁止用户 Thread 在 barrier 后再次 Running；不新增公开 phase 或 teardown cursor。
**2026-09-09 2.4完成核对**：§75逐项核对原资源闭包，并补v52七根全Ready后的PM真实
instruction fault；barrier后零用户restore，七个D130、829个HS scrub、35个final事件及
control退役、867轮推进结束均由独立verify通过。结合既有Unhealthy与published/unpublished
证据，本项完成；Audit内部source按D131留存至重启。下列带日期记录保留历史进度。
2026-09-08栈容量切片：按用户裁决，Thread/idle栈128KiB、runtime门112KiB、入口余量16KiB；
897项kernel及完整正式门通过，39条runtime ROOT包含PM退出81,952 bytes/fatal82,896 bytes。
v14正常QEMU两批RNG/Entropy、CryptoReady、RawStore Ready/301条Drain通过，resident878/1024。
本切片只闭合容量与运行回归，2.4及C3故障闭包仍未完成，具体取舍见临时记录§30–31。
2026-09-08 PM前置事务切片：已拆prepare/commit，保留unstarted child→真实PM D90→ledger顺序；
用户恢复准入绑定canonical PM termination。901项kernel与完整formal门通过，PM两路径80,624/81,568 bytes。
v15正常QEMU两批RNG/Entropy、CryptoReady、RawStore Ready/301条Drain，以及早期PM真实退出/current清除通过。
kernel continuation、MM专用闭包及整代资源回收仍未接通，2.4保持未完成；设计与证据见临时§32。
2026-09-08 Ready-MM切片：已联动control revoke、fault/lifecycle冻结、provider Closing、wait与ledger，
exact replay比较完整control事实，ordinary replay不能绕过MM selector。903项kernel和完整formal门通过；
按用户扩大栈方向采用256KiB/240KiB/16KiB，最深182,352 bytes；16MiB启动槽剩361,088 bytes。
v16正常启动和早期PM退出QEMU回归通过（正证据目录均带后缀2）。
未Ready MM、formal跨栈与整代typed回收仍未完成，详见临时§33。
2026-09-08 未 Ready MM 切片：独立 selector 绑定实际 Armed handoff / Prepared control，共用 D90
冻结并保留资源；PM/MM 两种退出顺序、replay 和错 authority 的 commit 零效果拒绝通过。
908 项 kernel（907 常规 + 1 signed raw）及 formal26 完整门通过，最深 185,184 / 245,760 bytes。
v17 正常启动与早期 PM 退出 QEMU 回归通过；formal MM trap / 跨栈 / 整代 typed 回收仍未完成，
2.4 保持未勾选，详见临时§34。
2026-09-08 PM 跨栈切片：ProcessExit / fatal / ReadyFailed 共用源栈预检，idle 栈执行首个 D90
副作用；ReadyFailed 保留旧 materializer 收尾。909 项 kernel 和 formal29 门通过，42 个 runtime
ROOT；PM source 最深76,736、idle32,016 bytes。v19 三类早期PM真实QEMU与正常七根/CryptoReady
回归通过（本次302条Drain）。原registration-zero门保留，Unhealthy PM、MM formal终止及整代
typed资源回收仍未完成，2.4不勾选；见临时§35。



2026-09-08 PM provider联合切片：补齐Closing与permit Terminal/DestroySource的after-freeze联合
Wait batch；实际PM端点/未启动MM client release、双源单次完成、PM冻结与独立Closing拒绝通过。
910项host及formal30完整门（另1项signed raw）通过；42 runtime ROOT，PM source最深120,832、
idle41,856 bytes，无需继续压单帧。v20三个PM终止QEMU及正常启动/两批RNG/CryptoReady/302条
Drain回归通过。证据见临时§36；整代推进与正式wake消费未完成，2.4不勾选。

**2026-09-08 kernel D90 首轮切片**：PM barrier 后从账本逐个选择尚无 TerminationFact 的
started ordinary root，MM 最后；每根独立预检/提交 D90 和 future wakes，既有 idle 栈每轮重置，
不增加持久游标。PM 自身也消费联合 Wait 的 future wakes，删除旧 registration-zero 门。
退出准入只要求无 current/active hart，保留 resident_harts 供后续 typed shootdown；原首次启动
Gate-1 不变。912+1 内核测试、formal33 全部门和 43 runtime ROOT 通过，新入口最深209,696 bytes，
沿用256/240/16KiB。最终 `audit-seven-v22/` 的早期 ReadyFailed 与七根 Ready 后 PM ProcessExit
均通过 QEMU；后者实测六次 D90、MM 第六、下一次返回 false，全程无用户恢复。临时§37记录
裁决、v21准入失败及修复、SHA与证据。IPC/bulk/fault/D130/completion回收仍未齐，2.4不勾选。

**2026-09-08 kernel IPC 回收切片**：全根 D90 后核对全部 ledger/lifecycle termination facts 与
零 Wait 注册，复用含 bulk 的 `reclaim_provider_ipc_step`，按 ordinary/MM/PM 顺序记录真实IPC receipt。
Frozen bulk view改为按两侧实际phase解析，不放宽Published/Frozen边界。913+1内核测试、formal34完整门
及43 ROOT通过，退出入口仍209,696 bytes/240KiB，resident878/1024页。最终 `audit-seven-v23/`
QEMU全Ready退出实测六次D90、一次bulk/Invocation terminal和五份IPC receipt；提前到最后Start后的
首次Yield退出也完成六次D90及五份receipt。详见临时§38；Device、剩余bulk ownership、fault、D130与
completion仍待收尾，2.4保持未完成。

**2026-09-08 ordinary ReadyFailed**：v47在Audit首次Ready前提交公开失败请求，真实D90唤醒
PM原StartPermit Wait；用户返回Terminal/u64::MAX，PM自然声明ProviderDead/PermitTerminal。
3根published、4根unpublished的final release/双方ack、829页scrub和MemoryControl退役通过，
835轮结束。证据见临时§62；镜像/期限/256KiB栈保持。MM Ready后真实零PC故障已在§63
定位到MmActive被formal fatal guard拒绝。后续§64已接入原MM D90：formal64完整门通过，
v48实测MM fatal/control撤销和successor恢复；随后ordinary的Unhealthy非终态请求停机，
§65 的v50/formal65后续已闭合该时序：Audit原Ready被拒绝15后自然ReadyFailed，PM原Wait
Terminal后自然Exit16/stage6；3published/4unpublished、829scrub、35final、retire1、834轮结束。
runner及独立verify通过，但其它MM状态/全Ready后/其它根时序未代签。

**2026-09-08 首次Ready前MM fatal**：§66接入原Armed/Prepared事务，最终current按实际proof
选择窄MM准入。v51/formal66完整门通过；MM首个用户entry零PC故障→原D90（无Active revoke）
→PM原Wait Terminal/自然Exit，49页transport+829页semantic scrub、2published/5unpublished、
35final、原registry退役和883轮结束均由runner/独立verify核对。同镜像Ready-MM故障回归
也通过（Active revoke、3published/4unpublished、829scrub、834轮）。§67同镜像补齐MM已完成
窗口校验、私有registry staging和六次启动调用后的pre-Ready故障，878页回收/35final/883轮
均由独立verify通过。host补齐内核staged import在scrub Retry后、MM/PM终止及window关闭后的
terminal retirement预检；实际candidate消费与完整final wave的组合仍待覆盖，整体项保持未完成。

**2026-09-08 全Ready后MM fatal**：§68同v51镜像实测六次Start及全部Ready后，MM原Clock处
零PC fault，原MM D90/control revoke各一次。block/RNG/raw-store/Entropy在Unhealthy之后
各自自然Exit并完成原D90，PM原Clock拒绝后自然Exit15/stage4；七根published、829页scrub、
35final事件、control退役和863轮结束通过独立verify。此证据不代签设备provider作为首因且有
进行中Invocation的故障。staged import的Retry不由当前同步production HS产出，先保留host
preflight边界，不新增测试专用production接口。2.3/2.4及C3整体保持未完成。

**2026-09-08 RNG持有Invocation时首因故障**：§69沿v51原FillBatch Start/Receive/Reply关联，
在未提交的Unavailable Reply处仅置RNG PC=0。原D90、raw-store/Audit自然终止、PM自然
Exit15/stage4、七根published、829页scrub、35final/control退役及865轮结束由独立verify通过。
不代签DMA执行中故障或Entropy用户态Close。本次MM未在PM barrier前恢复；源代码仍存在
Unhealthy下存活MM无法进入终态路由的缺口，下一独立切片修复，2.3/2.4保持未完成。

**2026-09-09 存活MM终态准入**：§70内部 MmTerminalOnly 已实现，沿原 Ready-MM 身份与
PM barrier 拒绝全部 ecall，原非法指令进入既有 MM D90；IRQ 恢复重验同一身份。formal67 的
929项kernel host、cross/ELF/debt/signed raw全部通过，最深链231,328字节。v52真实Entropy
原WaitMany入口PC0后，MM原Wait恢复、Clock返回15、原unimp/D90/control revoke各一次；
PM自然退出、829页scrub、35final/control退役及864轮结束由独立verify通过。2.3/2.4其它
时序与C3出口保持未完成。

**2026-09-08 全Ready后Audit退出/硬件故障**：共同launch起算与正文一致。v47仅保留8个启动观察断点，
terminal断点推迟到注入前安装；原30秒窗口内六次Start完成，MM及ordinary roles2–6实际Ready。
随后Audit公开退出、PM原Clock拒绝15后自然退出，七根published D130/final release/双方ack、
829页scrub与MemoryControl退役全部通过；同镜像全Ready后PC=0真实取指页故障也完成同一闭包，
两次各867轮结束。见临时§61；原v47镜像/期限与256KiB
栈均保持。ReadyFailed/MM fatal及ordinary successor其它时序仍需独立验证，整体项不代签。

**2026-09-08 post-MM StartFailed 原错误回复**：从原PM permit保留canonical root plan，
对照lifecycle/ledger StartFailed、retained rollback、首因及错误状态后，沿exact Unhealthy PM
回复并由PM自行退出。真实WaitSource耗尽的身份漂移反向测试、formal61完整门/929项kernel
host通过；v47公开Wait越过原启动期限后提交原Audit permit，真实失败回复8、PM自然退出，
829页scrub、七根final release/双方ack与MemoryControl退役，834轮结束；零PC回归835轮。
证据见临时§59，栈保持256KiB。去除启动期PM trap观察后仍跨过C3 300M tick启动预算，
起算/耗时下一步按§60核对；全Ready后Audit故障未到达注入点，2.3/2.4/2.7/2.8不勾选。

**2026-09-08 零PC取指故障修正**：通用trap身份检查保留CSR/frame精确匹配，移除额外
sepc非零门；不返回的Fault/D90不借用syscall continuation要求。formal60完整门/929项kernel
host通过；v46真实Audit PC=0产生取指页故障，完成D90、PM自然退出、829页scrub和七根
final release/双方ack，835轮结束；同内核self-exit回归通过。栈仍256KiB，见临时§57。
全Ready后Audit故障探测被post-MM StartFailed的生产fatal挡在注入前，已单独记录§58待处理；
2.3/2.4/2.7/2.8整体仍未完成。

**2026-09-08 Unhealthy PM 终态入口**：复用原ledger完整health与canonical PM证明，将
MMStartFailedPm收敛为PmTerminalOnly；非退出ecall在子分发前回复ProcessExiting，PM原错误
分支自行退出，MM失败仍保留原强绑定和status。formal59完整门/929项kernel host通过；v45
Audit真实self-exit后PM自然声明退出，829页scrub、七根final release/双方ack、MemoryControl
退役，835轮停止；同内核MM StartFailed回归880轮停止。栈保持256KiB。证据和裁决见临时§56；
其余ordinary/MM/全Ready后故障矩阵未代签，2.3/2.4/2.7/2.8整体不勾选。

**2026-09-08 MM StartFailed 最终收尾**：原 MM lease 消费点将完整 fault rollback fact
移交 ledger RolledBack slot；原 window 与 semantic 页在既有 idle gate 清零，全根
Completion/双方 ack 后退役原 registry。失败计划不授予 handoff/control 的最终关闭豁免。
formal58 完整门通过；v44 的真实 launch-expiry StartFailed 场景经49+829页HS scrub、
七根 final release/双方ack 后880轮停止，同内核 pre-Ready 回归884轮停止。Thread/idle 栈
保持256KiB，最深退出链231,328 bytes。证据与边界见临时§55；2.4整体保持未完成。

**2026-09-08 MM StartFailed transport 关闭**：原 window 与 whole-root detach 在同一失败
事务预检，消费同一次 VM closure 后进入 Closing，原逐页凭证继续用于 HS scrub/recycle。
正常 MM Start 只读预检；真实失败 fixture 已验证一次撤映射、错误 receipt 与可重试响应后
两页实际回收至 Closed。fault rollback 的 ledger 归属、idle 调度和该身份的 registry retirement
另行闭合，不以本切片代签整代失败收尾；证据见临时§54，2.4 保持未完成。
formal57-r2 完整门与最终 v43-r2 pre-Ready PM exit QEMU 回归通过，884 轮推进；
这条回归不代签 MM StartFailed 的 QEMU 收尾。

**2026-09-08 Ready MM control 退役**：D127 的 Revoking→Retired 接入原全根 final wave。
首个 effect 前核对原 ledger activation/termination 与 canonical profiles，全根 Completion/
双方 ack 后清原 profile 并置 Retired；普通关表仍保留 Revoking。guest 重初始化、同代 MM
replacement 与 workspace restart 保持独立。formal56 完整签名门及非空 profile 定向测试通过，
退出最深 231,328 bytes/256 KiB；实际 QEMU 证据见临时§53，2.4 保持未完成。
v42 三条 QEMU 均通过：正常全 Ready 在七根 Completion/双方 ack 后 control retire 返回一次，
868 轮 true/第 869 轮 false（含一份实际 Pending Bulk terminal）；Ready 后提前退出同样退役，
834 轮；pre-Ready 原 registry 事务 884 轮。输入、摘要与精确提交顺序见§53。

**2026-09-08 pre-Ready registry final wave**：在所有最终 effect 前，原 materializer 完整校验
registry/root receipts、MM termination、Armed handoff/Prepared control 和 Closed window，计划
仅在同 gate 借给 router；全根 Completion/双方 ack 后消费 optional staged import 并进入 Retired。
formal55 完整门、926 项 host 及 v41 真实 pre-Ready QEMU 通过：49 页 transport+829 页 semantic
HS scrub、2 份 published+5 份 unpublished Completion/双方 ack，原 registry 退役返回一次，
884 轮 true 后下一轮 false。最深退出调用链仍 231,328 bytes/256 KiB。其它 generation owner、
materializer-owned failed roots 和 staged candidate 的独立实测继续拆分，2.4 不勾选；见临时§52。
v41 同镜像 post-Ready 提前退出与正常全 Ready 均通过：分别 834/867 轮 true 后下一轮 false，
后者 7 次 detach、829 页 HS scrub、7 份 Completion/双方 ack。脚本、输入摘要和观察边界见§52。

**2026-09-08 混合 root final wave**：原短生命数组联合两种typed plan，完整root/ledger槽和
跨表引用数预检后先提交PM，再提交其余root。非零StartFailed必须匹配原termination和RolledBack
fact，最终完成观察要求全部root的Completion/双方ack。925项host、实际PM先关闭两个permit观察
再finalize child的fixture、formal54完整签名门通过；256KiB栈不变，最深231,328 bytes。
未Ready MM owner与materializer-owned失败root的混合收尾仍待闭合，2.4不勾选；详见临时§51。
v40真实MM Ready后提前退出通过：5份原typed rollback、2次detach、829页HS scrub，7次预检
先于2份published和5份unpublished Completion/双方ack，834轮true、下一轮false。此为root集合
闭合证据，不代签generation owner退役。
v40同镜像全Ready回归也通过7次detach、829页scrub及7份Completion/双方ack，867轮true、
第868轮false；两条最终QEMU证据和输入摘要见临时§51。

**2026-09-08 per-root final release 输入收敛**：去掉原unpublished plan/closure对全代rollback
receipt的耦合，原draft与ledger terminal root共用同一typed plan校验；Aborted permit的
Process/LaunchOperation/LaunchAuthority、唯一Frozen Thread和原fault/AS/scrub/table必须全等。
全代materializer预检保留，closure编码域改为v2。925项host和formal51完整签名门通过，最深
231,328 bytes，256KiB栈不变。混合代caller、精确非零status准入和未Ready MM owner收尾仍待
接通，2.4不勾选；详见临时§50。
v38同镜像全Ready QEMU通过7次detach、829页真实HS scrub与7份Completion/双方ack，
867轮true、第868轮false。此为原published路径的v2回归，不代签新adapter的runtime接线。

**2026-09-08 未启动 root resident scrub**：在原整代屏障后，核对ledger完整fault rollback及
lifecycle原StartFailed/detached身份，再复用原journal和HS request/receipt清零。925项host与
formal49完整签名门通过，最深231,328 bytes，栈仍256KiB。v36真实PM提前退出完成全部829页
semantic scrub（新增未启动五根的698页）、49页transport及两个published AS detach，883轮true；
最终prepare仍StalePermit且无Completion，2.4保持未完成。见临时§49。
v36同镜像全Ready回归通过7次detach、829页scrub及7份Completion/双方ack，867轮true、
第868轮false；本次Pending bulk为0。

**2026-09-08 未启动 root fault 回滚证明保留**：三条 ledger-owned cleanup 路径在首个副作用前
准备 typed fault plan，消费 lease 后把完整 fact 留在原 view journal。原 materializer-owned
PM/MM失败与整代回滚保持独立。925项host、扩展的真实PM清理fixture和formal47完整签名门通过，
栈仍256KiB，最深231,232 bytes。v35提前退出观察到五个child的真实typed rollback入口/返回，
后续仍完成49页transport、2次detach和131页semantic scrub；最终StalePermit、无Completion，
未启动root的scrub/final release与剩余owner仍待闭合，2.4保持未完成。详见临时§48。
v35同镜像全Ready回归通过7次detach、829页scrub和7份Completion/双方ack；867轮true，
第868轮false。退出断点按阶段安装，本次Pending bulk为0。

**2026-09-08 未 Ready MM 的 import transport 回收**：全代 D90/IPC/Device/layout 屏障后，
从 exact MM termination、StartFact、Armed handoff、Prepared control 绑定原 window journal，
整窗关闭一次，每轮最多 scrub/recycle 一页，Closed 后才进入 D130。保留 registry/control/handoff
owner。925 项 host 和 formal46 完整签名门通过，最深231,232 bytes，256KiB栈不变。v34真实
PM提前退出完成49页transport、2个AS detach和131页semantic scrub，185轮true后在最终prepare
返回StalePermit；transport切片通过，完整提前退出未通过。未启动root与剩余owner仍待处理，
2.4保持未完成；临时§47保留负证据、详细计数和摘要。
v34正常回归在七根Ready后再安装退出断点，通过7次detach、829页scrub及7份Completion/双方ack，
867轮true、第868轮false；此次无Pending bulk。两次提前安装全部退出断点的启动失败保留为负证据，
没有修改guest时钟或production deadline；详见临时§47。

**2026-09-08 已发布 root 最终回收**：整代 detach/scrub 后一次准备全部 lifecycle/ledger
最终计划，并核对跨表 Buffer/Device 总引用；同 gate 按 root index 完成 fault、root/ASID、实际
HandleTable、Thread/Process 回收，保存完整 Completion 后确认两侧 ack。PM 先关闭 child permit
观察，child 后回收 permit 槽。925 项 host 测试通过；formal45 全部门与 signed raw 通过，栈深
230,704 bytes，仍用256KiB。v33 QEMU 全Ready且有1个Pending bulk退出：7次最终prepare在首个
提交动作前完成，7份Completion/ledger记录/ack在一轮true提交；共868轮true、第869轮false，
exact完成观察通过且无用户恢复。完整证据和边界见临时§46；未启动/未Ready MM及整代owner
retirement仍待处理，2.4保持未完成。

**2026-09-08 D130 拆页/清零接线**：全代 D90/IPC/Device/runtime placement 屏障后，正式 idle
沿原 AddressSpace phase / resident journal 每轮 detach 一个 AS 或真实 HS scrub 一页。Ready MM
的最终 control 观察要求 Revoking 与 lifecycle exact TerminationFact，移除观察后保留 binding/profile。
924+1 kernel 测试与 formal44 全部门通过，退出调用深度 230,704 bytes，仍用 256KiB 栈。
root/ASID、fault domain、HandleTable 与 Completion 最终 release 尚待接线，2.4 不勾选；临时 §45
区分本阶段证据和后续 Completion-aware barrier 债务。
v32 QEMU 全 Ready 退出通过：原前置闭包后完成 7 个 AS detach、829 页真实 HS scrub/journal commit，
共 866 轮 true，第 867 轮 false；idle SP=0x5afa7000、current/sscratch=0，无用户恢复。输入与
runner/observer/trace 摘要已核验，证据在 `audit-seven-v32-generation-d130-detach-scrub4/`。

**2026-09-08 最终句柄引用预检修订**：Buffer/Device从use-time current_revocation检查改为
exact终态和引用数预检；按原HandleTable计划统计本次全部release，防止同对象多句柄下引用不足。
使用权限不恢复，Device仍需已消费driver receipt。924+1 kernel测试、formal42完整门和v30启动/
退出回归通过，仍用256KiB栈。正式D130尾部未接通，MemoryControl与Completion继续独立处理；
2.4不勾选，证据边界见临时评审§44。

**2026-09-08 runtime placement收尾**：全D90/IPC/Device barrier后，kernel沿原slot完成
BulkRevoked逐页HS scrub与projection release/ack；BulkReserved验证同代Frozen双方、exact
CallerOwned Buffer及空provider range后撤销observation，不提前清引用或owner页。923+1 kernel测试、
formal41完整门通过，栈仍256KiB，退出入口209,696 bytes。v29全Ready自然退出完成5个placement
release/ack，总计30轮true、第31轮false；借出期间退出专项按ReturnOnAnyTerminal先归还，再释放
4个placement，共31轮true。BulkRevoked尚无实际QEMU scrub覆盖，详见临时评审§43。
D130/HandleTable/completion尚未闭合，2.4保持未完成。

**2026-09-08 Device pin与最终receipt接线**：全D90/IPC后先terminal revoke原DmaWindow，
再quiesce/附件解绑，从原custodian pin journal完成backing unpin/release和resident DMA detach，
最后fn24及ObjectAuthority联合验证的driver receipt。terminal Buffer保留引用供后续HandleTable关闭。
920+1 kernel测试、formal40完整门与v28 QEMU通过；26轮true包含2份window撤销、2份pin回收、
2台Device释放和2份driver receipt，第27轮false，无用户恢复。栈保持256KiB，退出上界209,696 bytes。
D130/HandleTable/completion等整代闭包仍待处理，2.4不勾选；证据与裁决见临时评审§42。

**2026-09-08 Device attachment正式接线**：全设备静止后，从原slot选择附件，每轮DMA或MMIO
解绑一个。DMA静止receipt由已保存fn25 grant私有派生，失败保留同operation；MMIO复用Frozen
视图的逆序撤映射。formal39与v27 QEMU通过，18轮含4个真实附件终结；pin/Buffer与最终Device
reclaim仍保留。另修正G-stage先清slot再验leaf的错误，详见临时评审§41，2.4不勾选。

**2026-09-08 Device quiesce正式接线（接续下述机制切片）**：fn25返回独立可信静止事实，
kernel落入原Revoking slot后释放Stop journal；全D90、全IPC之后每轮静止一个Device。
QEMU backend执行有界VirtIO reset与隔离目标source的PLIC completion，保留全部attachment和pin。
fn24已接入真实backend，但最终Device reclaim、逐项解绑与pin释放尚未闭合，2.4仍未完成。
formal37完整门及v25 QEMU通过：14轮推进包含两次真实quiesce，细节与证据边界见临时评审§40。

**2026-09-08 Device quiesce机制切片**：HS原Revoking lease在保留DMA/MMIO attachment时记录
exact operation的硬件静止事实，计数归零后才最终释放；错误身份与失败保留资源，成功重试不重复
backend。3项authority/counter测试、formal35完整门及v24七根Ready后PM D90/IPC QEMU回归通过。
本切片仍未实现真实reset/PLIC与kernel解绑接线，formal fn24继续关闭，2.4不勾选。见临时§39。

- [x] 2.5 汇合前述证据，完成 C3 的 root failure、published/unpublished final release、raw-store 重挂载/unclean recovery 和恢复验收。验证：closed-world §15.2 C3 出口逐项有证据，formal gate 通过；不建立 normal workspace，不用 host/ELF 结果代签 QEMU。
**2026-09-09 2.5完成核对**：§76逐项核对closed-world C3出口并重跑原独立verifier；
另补同v52实际block首段/中点/末页Read与越界拒绝，4KiB copyback及原Close全部通过。
结合§72–75正常签名七根、CryptoReady、同盘RecoverOpen和root/final资源闭包，C3达到
phase exit；formal67仍适用，未修改生产代码。下一项3.1交接C4设计门，不等同长期VERIFIED。

**2026-09-09 2.5恢复子项**：§74保留首轮已挂载磁盘，再以同盘启动，真实Open→RecoverOpen
与全部Ready/CryptoReady通过；两轮301/304条Drain、ClockEpoch1/2和前后完整anchor/transaction
绑定由独立verifier核对。2.5整体尚需汇合root failure/final release及剩余适用边界，不再把
“已挂载后异常中断的重挂载”视为缺失；本证据不代签事务中途crash或POWER clean shutdown。

- [x] 2.6 D131最小Drain机制：在既有Invocation audit source上拆出单条prepare/revalidate/commit；不提前释放source，不增加公开ABI或第二队列。空/Active-only、Active洞、prepare/drop不消费、真实消费/slot复用后stale、成功释放容量均通过；kernel867、35 runtime ROOT及原预算/signed raw正式回归通过。机制证据不代签copyout、生产consumer或七根运行。
- [x] 2.7a 启动重试总量：raw-store/block/rng的Ready前MM请求与raw-store单页Read/Write/Flush最多4次attempt，保留原retryable分类、request identity和单次window；耗尽ReadyFailed，未知副作用不重试。次数进入ReadyContract v2，真实artifacts/profile重生；测试持续Pending、第四次成功、立即fatal及无第五次Invoke/末次yield，回归正式门和QEMU块读前缀。该切片只闭合attempt倍数，不代签整个mount/spool容量。
- [x] 2.7b 修复formal HS trap恢复丢失VU/VS身份：保存硬件trap前身份，SRET按RV规范恢复；保留VSXL=64与SoS SPP拒绝，验证VU/VS两种来源以及IRQ期间真实Read完成，不放宽栈预算。
- [x] 2.7c 固定D131单条InvocationTerminal记录codec：复用56-byte身份和16-byte时间，完整656-byte显式LE布局；严格encoder/decoder和独立字节fixture。11项codec与完整正式门通过，signed raw/QEMU两次Read前缀回归通过。仅机制，不启用v5 reserved HandleType，不代签Drain/Wait或spool容量。
- [x] 2.7d 接入Terminal source到canonical record的只读投影：在SealedCaller持有唯一身份编码投影，Receive/MM请求/audit复用；拒绝错误Process kind，完整保留终局字段，编码不消费source。20项Invocation测试、kernel870及完整正式门通过，signed raw/QEMU两次Read前缀回归通过；不提前启用AuditStream。
- [x] 2.7e 累计审计准入机制：InvocationArena默认未绑定即拒绝，用既有event sequence约束整代累计条数；成功create消耗，abort/Drain/Close不退款，绑定重入不重置，拒绝额度变更/换代/sequence溢出。Invocation24/kernel874与完整正式门通过；QEMU证实六根首次Invoke因未绑定返回AuditUnavailable。生产真实绑定与Unhealthy接线仍在2.7/2.8闭合。
- [x] 2.7f Audit等待源联合机制：累计准入安装同时预留唯一generation WaitSource；首Terminal在单条/bounded Receive联合batch发布可读，最后Drain在成功交付后exact清level且不增sequence。安装失败无半状态、真实waiter唤醒、多个终局只发布一边、prepare后source/最后性变化拒绝均通过；kernel878、35 runtime ROOT及签名镜像正式门通过，QEMU回归MM Ready/首次Invoke未绑定拒绝。此机制不提前启用v5 reserved33，typed用户copyout与七根真实安装继续在2.7/2.8。
- [x] 2.7g 补齐Entropy Ready前MM请求的4-attempt边界：复用已有helper、保留原request identity/错误分类；ReadyContract v2绑定次数、真实artifact/profile已重生。公共重试的无第五次请求/无末次yield测试、Entropy6项、shared236/kernel878及完整正式门通过，QEMU未绑定拒绝前缀回归；不声称实际Entropy重试trap已可达。Ready后的首次CryptoReady、Degraded和长期reseed共用loop的预算语义另按既有Entropy契约核对，不把全代累计记录额度当成服务有限退出证明。
2026-09-08生产接线checkpoint：Native6/InitialHandlePlan4/七根真实artifact与签名raw门通过，
37个runtime ROOT未扩预算，实际resident 878/1024页。QEMU已到Audit Ready和6次Drain成功，
Entropy因MM请求期限超过provider限制而四次拒绝；未到mount/CryptoReady或跨64记录。
2.7/2.8保持未完成，详细身份/trace及剩余故障门见plan当前快照。

Entropy接线checkpoint：MM请求采用1M ticks，source grant独立有限寿命进入ReadyContract v3，
共同启动窗口30秒/epoch4。Entropy→RNG的Start/Receive/Reply精确路由已接入；owner-side误用
Describe已删除，失败TakeResult不访问source页。kernel887及完整正式门通过；v7 QEMU已提交
Entropy Ready、创建FillBatch并在双目标WaitMany阻塞切换。v8补RNG provider分类后Receive/失败
Reply与Entropy TakeResult/Close成功。v9对齐source附件预算1、RNG ReadyContract v3后，两批
成功Reply(1/1、1/2)、两次TakeResult/Close及CryptoReady已有精简运行证据；同一冻结镜像
RawStore Ready、301条Drain通过。逐trap运行暴露终局授权期限债务。v10已补最后observer的结果放弃/附件释放与本地Close proof，
正常TakeResult/Close和RawStore Ready回归通过；provider死亡注入后PM的Unhealthy入口先停止，
Entropy Close返回仍未到达。kernel887、37 runtime ROOT和完整正式门通过，Close为18,096 bytes；
v11另修精确deadline当刻Cancel仲裁，kernel888/完整正式门通过；两批RNG/TakeResult/Close、
CryptoReady与RawStore Ready/301条Drain回归成功。v12已用source grant上界分离观察期限，
kernel889/完整正式门通过；真实SleepUntil跨operation deadline后同一Invocation TakeResult/Close
成功，两批/CryptoReady/mount保持通过。2.4整代收尾及故障闭包未齐，总任务保持未完成。
v12补充真实Drain拒绝证据：未映射/只读目标均返回InvalidUserBuffer，失败后的WaitOne仍为
READABLE/sequence1；恢复原地址后交付EventId(1,1)，随后CryptoReady/mount与301条Drain通过。
这是preflight失败/source保留证据，partial-store fault、Audit死亡和容量first-failure仍待闭合。
v13已接实际create容量事实与Root/AuditCapacity首因，联合提交未启动permit Terminal/wakes并
完成一次失败回复；kernel897/完整正式门通过。MM首次Ready结果改用既有同trap scratch，
24,208 bytes；正常两批/CryptoReady/mount及301条Drain回归通过。专项QEMU另实测
generation1/capacity2048/attempted2049及同次Start返回AuditUnavailable；此前完成2,046轮
Cancel/Close和2,046条Drain。partial-store fault、Audit死亡与PM整代收尾保持未完成。

**2026-09-09 Audit partial-store fault**：§71沿v52，在原copy写出32字节后仅清CPU SUM，
真实cause15经原uaccess fixup返回InvalidUserBuffer，外层CSR/current恢复且source commit为0。
Wait保持sequence1/READABLE；原Drain公开重试逐字交付同一656-byte EventId(1,1)，随后原
服务到RawStore Ready与299条Drain。runner/独立verify及29项Audit host通过。首次观察脚本
错误与r2提前断言均保留，干净结果为r3；不声称服务自身重试或CryptoReady观察。下一项
核对实际AuditCapacity首因后的PM barrier/D90/final release，旧v13止于原Start返回20，
尚未证明该完整组合，2.7/2.4保持未完成。

- [x] 2.7 固定AuditStream公开wire、BootWired spool上界与SYSTEM终止预留；实现exact handle/generation、copyout和Wait联合交付。验证：partial copy/stale/容量耗尽均保留source，terminal尾段不新增可失败步骤，Audit死亡不反锁D90。
**2026-09-09 2.7完成核对**：§72非空Terminal下的capacity+1/source保留补测与30项Audit
host通过；v52实际2,046轮压力后观察[1,2048,2049]、原Start返回20，Block/PM自然终止，
5published/2unpublished、829scrub、35final/control退役、852轮结束由独立verify通过。
结合§28/§71 copy失败、原stale测试、§61/§70 Audit死亡与terminal资源预留，2.7要求逐项闭合。
v52无注入正常运行另通过六次Start、全部Ready、mount/CryptoReady和301条Drain。
该时点剩余的消费者停顿场景已由下方§73补齐；持续Drain的累计压力与短暂copy失败
仍只保留各自证据边界。raw-store重挂载/unclean recovery与C3其它出口仍独立未完成。

- [x] 2.8 最小Audit root与七根generation接线：真实ELF/artifact、MM后Audit前置、PM initial permits、profile/bundle全等重生；QEMU跨越原64-slot上限并完成mount/CryptoReady，保留消费者停顿/退出与有界失败证据。

**2026-09-09 2.8完成核对**：§73同v52实测Audit 63次Yield、零Drain，其他根62轮调用后
Start返回20；独立短程复核命中实际64槽无Vacant分支，排除source漂移与累计容量错误。
完整运行中Block ReadyFailed20、PM Exit16/stage6均来自原错误路径，5published/2unpublished、
829scrub、35final/control退役和852轮结束通过独立verify。结合§72无注入mount/CryptoReady、
301条Drain与§61/§70 Audit退出证据，2.8闭合。未改生产代码与256KiB栈，2.2–2.5继续逐项核对。


## 3. 窗口交接

- [x] 3.1 C3 出口满足后，同次回填 plan §2 和 phase 游标；核对 D125/D128 已确认的 C4 无用户准备边界及 D92 requirement/provenance 设计门，再把已获准的下一窗口切片投影到本文件。若 C4 设计门未闭合，只记录 C3 出口，不自行补身份或终端旁路，也不归档 umbrella。

## 4. C4 普通包设计门

本窗口先固定PKG-1/D92三项设计门，允许无权威的共享格式、host/cross codec与canonical corpus。
不构建Package/Identity/Credential/assembler root、policy page或runtime state core，不新增用户身份。
设计取舍按用户授权记入临时§77。4.1是原ordinary schema门的内容子项，不能代签整个设计门。

- [x] 4.1 固定ordinary内容依赖表v1.0：PackageId/slot、RuntimeCode与Resource分型、版本区间、optional/pin及manifest/ELF共同约束。实现唯一shared parser/encoder，以独立golden bytes和边界/保留值/失败零写入corpus验证，host及no_std cross通过；不修改C3 root preimage，不实现solver或runtime。
- [x] 4.2 固定full Native-capable package manifest及完整PackageRevision preimage：ServiceRequirements保持InterfaceId键域，补齐对象/entry/export/interface/runtime语义和Native symbol projection/ELF note对应规则；canonical正反corpus证明同一self revision/provenance可由两个合法provider closure装配，结果的PackageInstance/AssemblyRevision/Action/LoadPlan/cache身份均区分。与4.1共同关闭原D92 ordinary schema/corpus门。
  - 2026-09-09进度：服务依赖表v1与shared codec已落地；完整manifest字段/身份草案见`package-manifest-design.md`、临时§78。interface contract v1结构/全文编码和摘要已完成（§79）；完整外层wire/self revision及对象/interface交叉校验已完成（§80）；Native ABI/imports note codec、PT_NOTE读取及manifest声明核对完成，真实LLVM carrier与剥离全部section headers验证通过（§81）。真实符号/重定位/provider对应与closure corpus尚未完成，4.2保持未勾。
  - 临时§82：直接从program headers读取dynamic/version/symbol，固定per-slot canonical symbol摘要；真实版本化consumer匹配两个显式provider的符号、全部section headers剥离后不变。该组没有完整notes/manifest/provenance，不是两个合法普通包闭包；ABI contract内容、relocation和完整identity corpus继续开放。
  - 临时§83：host NativeLoadRecipe检查LOAD页级W^X、RELRO、入口与真实64/RELATIVE/JUMP_SLOT；显式provider/base可生成重定位和BSS模板，失败不改输出。真实LLVM及剥离section样本通过。它不是NativeLoadPlan，不证明MM封页、完整ABI/profile/provenance或provider闭包；4.2仍未勾选。
  - 临时§84：Content ABI contract v1完整正文/符号wire与shared codec已落地；manifest原始对象核验要求全部export/content requirement都有同kind、同digest的self契约对象。host核对真实consumer符号子集和两个provider完整声明集合及定义范围。ABI实现/profile、联合notes/provenance、合法闭包与identity corpus仍开放。
  - 临时§85：联合self检查固定同一完整对象slice，逐Native对象核对manifest/notes、dynamic摘要、load recipe、import/export契约和Entry角色。真实consumer/两个provider已在链接前加入notes，各自产生完整manifest，13个工件独立重生一致。profile仍为未准入fixture声明且无signed provenance，不代签合法运行闭包；4.2保持开放。
  - 临时§86：复用SOSPROV1将detached provenance绑定到重新核对的ordinary self内容/manifest revision和调用方epoch/roster；真实LLVM构建观察已签名，两次构建13个self工件不变而attestation不同。完整profile/ABI/Startup准入、合法provider闭包和identity corpus仍开放，签名不代签这些门。
  - 临时§87：consumer替换为custom target编译的真实Rust Startup入口，保留三类重定位；两个provider在QEMU U-mode分别产生status 1/2的exact退出请求，错误Startup输入、意外返回及验证器反例通过。13个self工件独立重生一致，实际Rust/LLVM构建输入与签名同步。此为指令/入口证据，不代签ScriptOS StartCommit/D90、profile准入或完整装配身份，4.2仍开放。
  - 临时§88：复用既有RV64 target身份，固定Native LP64 ABI、EagerPic.NoTls loader、完整平台ABI requirement摘要和ClosureCache策略；增加唯一PT_RISCV_ATTRIBUTES的有界检查。真实六组full/stripped包通过支持gate，匹配note/manifest/hash却未知profile或不支持ISA仍拒绝。13个工件与签名重新独立构建，原11项QEMU复验通过；完整装配identity corpus、machine policy与发布恢复继续开放。
  - 临时§89：新增host显式依赖选择检查，联合全部self/profile/current provenance和Content/Service选择；rooted BFS保留环与共享，排除原始node序号及无关子图。真实双provider证明同一consumer self/provenance下依赖投影不同。该分量不替代缺失的ordinary state/namespace/realm/grants/resources/action canonical输入，完整实例/Assembly/Action/LoadPlan/cache corpus仍须闭合，4.2继续开放。
  - 临时§90：`assembly-identity-design.md`固定持久选择/可变head/运行代际分域、/bin当前lookup与旧Action pin、safe branch/head分离、policy字段来源和有环组复用条件，补足完整identity实现前的架构约束。尚无完整wire/policy codec和联合corpus，不以设计文档代签4.2。
  - 临时§91：实现完整interface operation集合的资源求交，保留必需reservation/cost/bulk和request选择，逐维收窄允许上限，缺项或任一资源维度不足则整组零写入失败；复用现有304-byte规则编码。完整capability/namespace/state/realm输入、来源授权和联合identity corpus仍待闭合，4.2保持开放。
  - 临时§92：StateSchema v1固定包自有布局/校验/初始化/兼容/迁移/并发六栏完整声明，shared codec及manifest所有StateSchema对象校验落地；诚实重hash的坏schema仍拒绝。Native metadata corpus验证state正文/scope/migration选择改变self并使旧签名失配；不代签实际数据校验、迁移、StateBinding或完整装配身份，4.2继续开放。
  - 临时§93：StateBinding静态输入校验完整owner域、实际schema、scope覆盖、读写模式及manifest所属迁移variant，拒绝候选重复写绑定；节点state投影排除输入序号和可变head。branch认证、迁移/lease事务及完整namespace/realm/capability和联合identity corpus仍待完成，4.2保持开放。
  - 临时§94：补D108要求的不可变Symlink对象，TargetText 1–4096 UTF-8 bytes纳入原始hash/self身份，全部对象检查拒绝NUL/非法编码，不跟随目标补依赖。Resource可显式导出link，Executable/RuntimeCode variant拒绝link；实际namespace/VFS解析及完整装配身份继续开放。
  - 临时§95：从同一checked依赖图派生`/app`完整self与`/deps`直接export描述，保留Object类型/相对路径，optional缺省、传递依赖与Service不进入文件视图；不复制provider/alias选择。其余namespace根、外部view环检查、完整DataGrant/realm/grants及联合identity corpus继续开放。
  - 临时§98：补齐namespace/DataGrant的未决语义前置，固定持久选择与live授权分域、七根单一来源、显示alias投影及完整静态view closure；revoke覆盖旧目录/文件/派生流并等待原事务与typed映射回收，持久撤销不被snapshot复活。完整typed名字/rights/wire和联合identity尚待实现，未新增VFS runtime或占位policy，4.2继续开放。
  - 临时§99：实现208-byte DataGrant选择分量，完整保留来源/owner/subject/目标部署、稳定对象、分型rights及有限lifetime；规范编码拒绝未知值和权限冲突，输入检查不认证来源。完整namespace/realm/initial CAP与联合identity尚未接线，4.2继续开放。
  - 临时§100：七根namespace静态组合接入同源Content/State、ActionView可见性、tmp额度、typed owner显示投影及data/mnt完整授权选择；外部view逐边核对完整child revision和source/owner/charge，拒绝cycle、缺失与非相邻shadow。完整/相关namespace投影保持alias-only与节点重编号规则；运行来源认证、Assembly外层wire、realm/initial CAP及联合identity仍待闭合，4.2保持开放。
  - 临时§101：实际Native代码成员从所选entry/executable的RuntimeCode位派生，按(node, executable)保留variant与共享边界；Resource/未选位/Service不加载，所选Service uses单独交给后续initial CAP/realm。代码投影保持节点重编号和全部slot/export边，不以raw指针/hash去重；完整realm/授权/Assembly/LoadPlan仍待联合接线，4.2保持开放。
  - 临时§102：真实双import及RuntimeCode环corpus补齐§101样本缺口，覆盖同variant多slot共享、同node多个variant、相同self不同node、full/stripped和六种重编号；闭包直接驱动逐成员host重定位验证。修正版本表把vn_next误当aux边界的限制，按真实offset链读取并拒绝record字节重叠。完整realm/initial CAP及NativeLoadPlan运行接线继续开放。
  - 临时§103：ordinary EntryContract v1结构codec固定槽位/用途/完整Endpoint接口身份和env键声明，Startup核对限于ID与环境模式。初始rights/source/provider/budget仍归Assembly；包内明确引用、完整self检查、Service use到slot覆盖及实际InitialHandleTable消费尚待接线，4.2保持开放。设计见`entry-contract-design.md`。
  - 临时§104：manifest升级v2，每个Entry显式引用同self Metadata描述，完整内容检查核对codec/ID；同ID冲突拒绝、未引用Metadata不扫描，Native profile/provenance沿用同一对象slice消费。全部ordinary生成器/golden/真实Native样本及签名同步迁移，旧schema不回退。完整Assembly授权/跨self冲突/运行消费继续开放。
  - 临时§105：从同一checked图的原始对象读取完整契约，拒绝跨self同ID不同描述；所选Native Service use恰覆盖ServiceClient槽，共享槽要求同provider节点/接口/variant，完整operation候选/limits/effective规则保留。packaging全量180项通过；source grants、其余初始槽、realm、完整identity及实际staging继续开放。设计见`native-service-bindings-design.md`。
  - 临时§106：ServiceClient显式选择provider接收槽，按所选ProvidedInterface.entry核对ServiceProvider用途和完整接口；不同接收槽保留、其它Entry不能代填。`initial-capability-source-design.md`固定持久来源/Launch参数分域，单列普通ProcessSelf与Namespace producer缺口；完整source授权、provider总体规则、identity与运行staging继续开放。
  - 临时§107：全部初始槽按契约恰覆盖，联合同图Native服务与同User部署namespace，拒绝用途/来源、对象type/interface、转交模式及service两侧rights错配；完整/相关namespace和全部来源选择保留。`GrantRef`只是不可变来源授权记录的稳定引用，真实source认证、provider总体规则、realm隔离/资源、ENV和完整identity仍待闭合。
  - 临时§108：同图全部client槽连接到唯一provider部署/entry/variant/接收槽，以provider显式候选合成一份最终规则；全operation共享逐origin累计quota，缺项、成本漂移或不满足的交集整组拒绝。重复RuntimeCode use、服务环与输入重编号保持；所有origin总资源、当前source授权、realm/ENV、完整identity及运行registry/staging仍待闭合。
  - 临时§109：逐Native部署显式核对EnvironmentPolicy与同图EntryContract，保留NoEnvironment或CallerView的canonical key子集及1..=256KiB容量；空key仍要求ENV，actual view/revision/values不进入持久Assembly。ENV内容codec/服务/MM seal、realm/总资源、来源认证及完整identity继续开放；LaunchAuthority.resource_budget只限制staged handles，不能代填资源总量。
  - 临时§110：持久ResourceLimits分开周期CPU/I/O与同时占用上限；Native组合恰覆盖workspace/user/instance层次，周期相等、逐维收窄并核对已知初始最小数量。子上限可重叠，成功不承诺物理容量；实际计量、跨owner联合扣账/回收、active policy切换、realm/来源认证及完整identity继续开放。设计见`resource-policy-design.md`。
  - 临时§111：workspace 行显式保留 VM/TrustedSandbox 隔离，原资源组合直接改为 NativeDeploymentBindings；复用既有部署域与同图 Native profile，不增库级 realm/重复 class。实际容器/trusted admission、跨workspace gateway/boundary policy、来源认证及完整identity继续开放；generation仍只属activation。设计见`native-realm-design.md`。
  - 临时§112：NativeAction按目标workspace/User/name排序唯一，只引用同一checked部署，不复制entry/subject/loader；多别名、无Action部署和空表可，越界/非法名/重名/乱序/容量失败。Named可见名不冻结当前表；完整wire/身份、旧Action pin及当前签发/启动授权继续开放。设计见`native-action-design.md`。
  - 临时§113：同一checked Native组合按workspace/deployment key锚定多根DependencyForest，保留完整包级边、跨根共享/环/重复root，原input node数字不进入bytes；单根projection/digest保持。它仍是完整Assembly的依赖分量，policy/Action联合编码、相关实例投影和完整identity继续开放。
  - 临时§114：SOSNSEL1联合当前checked Native的forest、realm/资源、code/完整namespace、ENV/grant、service use及provider/client三份policy和Action，统一引用重编号；222项packaging测试通过。当前选择preimage已落地，完整Assembly wire/相关实例有环投影/identity corpus及实际来源授权仍开放，不新增局部hash。
  - 临时§115：SOSNREL1从Native根沿实际client→provider关系BFS并重锚定包级forest，裁剪父域/namespace，保留自身与provider policy，省掉反向clients/Action/声明key；225项packaging测试证明无关变化稳定、共享final变化传播及双向环/重排。全局reconciliation/完整外层wire及身份链验收仍开放，不以单根相等代签共享对应。
  - 临时§116：两份checked Native组合按workspace/key及相关bytes生成候选，联合Native依赖和包级全局双射见证保留静态对应，共享拆分/合并只排除受影响根。228项packaging测试覆盖独立C保留、真正跨重编号、服务环、key/provider缺配、无关client/Action变化及冲突快照。运行对应/授权回收和完整wire/identity链仍开放。
  - 临时§117：各workspace独立Head与多workspace host检查窗口分开；WorkspacePolicy声明assembler来源，每个namespace ActionView必须同源，来源纳入全量/相关选择。230项packaging测试覆盖错配、图外来源更换及多域/重编号；一致性不认证当前来源，外层wire/external binding/gateway与Head授权仍开放。
  - 临时§118：实际跨workspace client槽恰配gateway GrantRef和完整边界规则，按目标完整接口求交后只作用于该route；来源、原始规则和结果入全量/相关投影。233项packaging测试覆盖两端TrustedSandbox仍需边界、错配/缺项/成本拒绝、重编号和无反向失配；完整external wire、目标导出认证及实际gateway/资源门仍开放。
  - 临时§119：唯一shared forest parser核对有界canonical roots/BFS/edge与全部字节，host check_forest按实际包重走self/profile/current provenance和exact revision检查。583项shared/packaging测试及RV64 no_std通过，覆盖隐藏自环、共享/拆分、真实包替换和服务环六种重编号；完整外层/target witness/identity链继续开放，不新增局部摘要。
  - 临时§120：code projection导入仅提取entry/variant，按checked graph重新派生闭包并逐byte核对，Service uses始终从当前图取得。截断/篡改/错误闭包拒绝，非零选型与真实多import/共享/环导入验证通过，packaging全量237项通过；完整Native/Assembly外层及联合身份继续开放。
  - 临时§121：按workspace自动派生全部跨域provider目标，两份完整checked组合联合核对exact声明、相关选择和多根共享；保留全部client聚合语义，不把裸related摘要当发布或聚合证据。241项packaging测试通过，覆盖final变与不变、缺失/改名、共享/拆分、重编号和无关窗口隔离。完整每workspace外层与获授权证据取得仍待接线，4.2保持开放。
  - 临时§122：完整namespace/state投影恢复typed选择，按外层部署域、实际包、完整外部view与联合状态重新检查，最终canonical字节必须一致；不从content hash或host view序号恢复对象。244项packaging测试通过，覆盖golden/截断/篡改/容量、view重排、非空状态/迁移/共享写者。初始CAP/realm/资源与完整外层导入继续接线，4.2保持开放。
  - 临时§123：完整SOSNSEL1窗口有界解码，恢复原始ENV/grant/policy/realm/资源/Action后复用实际包与原能力/部署检查；所有派生值重算、全文一致后才调用消费方。packaging248项、shared349项和RV64 shared no_std通过。完整每workspace发布wire/identity、授权证据与跨实例状态写者入口仍须闭合，4.2保持开放。
  - 临时§124：namespace保留checked typed状态，Native组合按完整BranchRef联合拒绝重复写者，覆盖独立StateBindings及同node不同entry，原state/namespace编码保持。56组正反矩阵及导入callback屏障通过，packaging全量249项。实际schema兼容、branch授权/lease和每workspace发布wire/identity仍待闭合，4.2保持开放。
  - 临时§125：SOSWSEL1按显式owner policy生成每workspace Native选择，包含空owner；全部local种子与远端forward闭包保留共享/环，local完整namespace/Action与remote相关见证分开。反向client完整核验证据另取，final仍由原联合求交生成。empty golden、Action隔离、环/重编号/共享及聚合变更覆盖，packaging全量250项通过。正式外层独立导入/hash及发布认证与完整身份链继续闭合，4.2保持开放。
  - 临时§126：SOSWSEL1独立有界解码恢复owner/local/remote metadata，检查前缀、namespace模式和引用范围，再按expected owner与完整checked证据全文核对；不从remote final或related namespace恢复聚合权威。空/非空截断、类型/引用/模式反例、跨域环及证据漂移覆盖，packaging全量250项通过。正式hash域、发布证据完整性/认证及完整身份链继续实现，4.2保持开放。
  - 临时§127：固定Native/headless v1的workspace内容、根相关选择及source-bound Action三类域分离BLAKE3摘要；Action只从checked域/User/name声明派生，related相等仍需声明键及跨根共享对应。完整32字节内容不充当内核u64身份或发布/启动授权。交互profile、LoadPlan/cache与发布证据链继续实现，4.2保持开放。
  - 临时§128：从同一checked Native装配/原始ELF派生SOSNLDP1，绑定source/related/namespace、完整ABI profile、段/RELRO与exact NEEDED和相对重定位，摘要作为计划cache key；实际bases独立输入，全闭包布局禁止distinct同raw成员重叠。独立cache正文导入、发布证据、MM安装/seal及交互profile仍需完成，4.2保持开放。
  - 临时§129：SOSNLDP1独立借用扫描复用原组件容量及AbiNote/profile检查，拒绝截断、越界计数/引用、错误类型与尾随；source/target等仍是未验证metadata，消费前与checked计划全文核对。没有parsed recipe、digest或materialize入口。持久cache、发布证据与运行admission继续实现，4.2保持开放。
  - 临时§136：按4.2原要求核对完整manifest、自身revision和双合法provider身份链；补齐真实full/stripped样本的SOSNSEL1重建→SOSWSEL1→Action→SOSNLDP1/cache联合导入，以及另一合法provider完整记录在当前图上的拒绝。related/Assembly/Action/plan/cache及全文均区分，当前静态字段/图关系矩阵已覆盖；4.2设计门关闭，runtime授权/发布/安装和交互目标保留后续实施，4.5仍开放。
- [x] 4.3 固定唯一MachineGenerationManifest的独立provenance roster/epoch输入及消费路径：复用typed验签结果，证明boot/provenance public key与key-id域隔离、epoch/expected revision/tamper拒绝及canonical machine digest绑定；不把attestation/private key写入policy或PackageRevision，不半接入C3。
  - 临时§96：实现独立ProvenanceTrustPolicy规范输入、cross-role key隔离及既有typed verifier消费，实际六组ordinary Native attestation通过正反corpus；`machine-provenance-design.md`固定唯一manifest/v4 digest及全部producer/target联合迁移约束。完整machine摘要、root发布验签与formal/raw接线仍待闭合，4.3保持开放。
  - 临时§97：同一manifest mandatory provenance输入和v4完整digest、machine epoch5、producer取固定epoch/公钥及发布逐root验签联合落地；独立完整preimage、446项shared/packaging测试与完整formal/signed raw门通过。新工件两轮QEMU完成七根Ready/CryptoReady及同盘Open → RecoverOpen，磁盘control绑定同一epoch/digest。BootBundle不承载detached签名，target认证相同policy/内容，不声称target重复验provenance；4.2、4.4和新root门仍开放。
- [x] 4.4 固定Package Store first-published-wins与reply-loss recovery：exact operation/candidate identity、durable object与revision publication线性点、原raw-store操作取号、冲突/未知结果/下代恢复及journal/receipt格式；正反与恢复corpus覆盖每个声明的持久点，不以host文件hard-link冒充服务持久协议。
  - 临时§130：核对原raw协议后固定exact revision缺席CAS为包发布线性点，完整内容/记录先durable并保留子对象claim；latest-only raw receipt不能代替上层journal。ObjectHash/raw ObjectId分域且存储映射须支持超过256KiB原始对象；取号与unknown fail-stop保持。设计见`package-publication-design.md`，定量映射/journal/receipt及恢复corpus继续完成，4.4不勾选。
  - 临时§131：原始对象存储映射v1共享codec落地，96-byte根/4KiB索引页/256KiB片段保持包身份，最多64KiB一读重算两种摘要与完整覆盖；真实Native、跨索引页及顺序/长度/hash反例通过。它只校验bytes，完整包记录/候选/journal/terminal格式及每个持久点恢复仍待完成，4.4不勾选。
  - 临时§132：完整package record v1包含manifest全文、全部Objects映射、原policy分量和证明集合映射，shared零分配codec与Native候选联合检查落地；原始self/profile、独立revision/当前policy、全部签名和存储映射共同核对。根记录不因证明集合超过256KiB增长，候选成功不代签publication；operation/journal、索引提交及持久恢复仍待完成，4.4不勾选。
  - 临时§133：256-byte publication journal固定单Head/交替Prepare与Terminal、完整caller/token/candidate绑定和原winner观察。shared codec/关系检查、host整链查询及候选根记录绑定落地，预算耗尽/缺页不返回missing，同字节Published与Existing可区分；M1保留全部历史/claims。实际raw写入/挂载恢复corpus仍待完成，4.4不勾选。
  - 临时§134：同一Native根/分片/日志通过原raw ObjectPut/RefCAS COW计划生成实际页镜像，464个Write/Flush中断组合全部mount→RecoverOpen→mount；原NotPublished历史、新tokenPublished、相同candidate Existing、Conflict receipt replay和闭包检查通过，坏payload与同ID改Ref sequence拒绝。这是host完整页前缀模型，未运行target Endpoint或实际设备；4.4待原要求的完整覆盖审计，不勾选。
  - 临时§135：补齐不同合法provenance/record同revision的Existing与Conflict恢复，606个原raw页级中断组合通过；新候选严格policy快照、已发布记录独立current trust检查共用完整Native/证明/存储验证。roster增补可用、撤销/epoch变化失败且历史不变。按原4.4要求完成证据矩阵，设计门关闭；target Endpoint授权、unknown fail-stop与容量不足实测保留给C4服务实施，4.2/4.5仍开放。
- [x] 4.5 联合核对4.1–4.4及PKG-1原设计门后，回填authority docs/design/plan并投影exact十一根无用户准备的下一实施窗口；普通包共享只读D130借用在首个真实consumer前闭合，C5用户激活/持久Audit门不提前混入。

**临时§137**：4.1–4.4与PKG-1原设计门已联合核对，当前authority与以下实施窗口完成投影。
[十一根实施设计](c4-implementation-design.md)固定四domain、root依赖、catalog来源、无用户
准备和资源/回收门；四个新root尚未实现，4.5完成不代表C4运行出口。

## 5. C4 十一根无用户准备（当前 apply 窗口）

每项沿同一[实施设计](c4-implementation-design.md)形成可验证闭环。允许分别构建工件；
5.6完整接线以前不运行部分十一根generation，不以占位Ready、假UserId或host存储替代服务。

- [ ] 5.1 固定四服务最小Entry/Ready、operation/rights/initial handles、bulk/queue/deadline预算和持久记录契约；闭合BootstrapPackageCatalog canonical wire、唯一machine来源的expected commitment/selector交付以及root工件→manifest→kernel无环构建。offline provisioning复用原raw对象/claims/索引，host与no_std共享有界codec并由真实Native/catalog构建和拒绝corpus消费；不新增opaque配置、环境变量或伪授权句柄。
  - 临时§138：catalog v1复用原dependency forest和1..64条action seed，shared无分配codec、真实Native图构建/导入与独立commitment检查已实现；不使用User或Assembly占位。raw provisioning/selector交付、四服务Entry/Ready与initial contracts继续完成，5.1不勾选。
  - 临时§139：完整host mount由原恢复corpus迁为构建/测试共用；离线Package域以原ObjectPutNew/RefCAS写原子新文件，catalog、完整record、全部证明/子对象claims及revision索引真实回读通过，实际文件RecoverOpen后重验。Close plan尚无，保留真实Open而不伪Closed；machine selector、四服务初始合同与持久记录继续5.1，不勾选。
  - 临时§140：shared可const构造的CatalogBinding固定store/raw ObjectId/长度/commitment；provisioner改为要求构建前完整预期输入，创建文件前拒绝每项不匹配，实际mount与RecoverOpen后用观察到的store和catalog全文重验。没有新增磁盘wire或root假配置；向四root交付machine输入及其业务合同继续5.1，不勾选。
  - 临时§141：Identity UserRecord v1严格wire及相邻修订检查已实现；复用原u64主体与56-byte Receive来源投影，创建来源/token不变，修订checked加一且Tombstoned终态。完整head/创建fact/journal、never-reuse/名字唯一性、membership/Credential记录与四root运行合同继续5.1，不以codec代替恢复或admission。
  - 临时§142：创建日志v1与唯一Head CAS固定Prepare预留、Created共同提交及Aborted烧号；原UserRecord绑定、相邻raw hash/sequence/store/ID检查与16个Head CAS中断快照通过，孤立Created不发布、ID 1放弃后创建ID 2。完整历史去重/名字/来源、membership/Credential以及四root合同继续5.1，不勾选。
  - 临时§143：shared无分配检查完整创建链，独立Head/store、genesis/预算、操作namespace/token唯一性、已创建名字/Managed主体、二次bootstrap和credential版本重复均核对；原raw恢复corpus已消费，未引用对象仍不发布。完整权限/外部引用、账户变更和四root接线继续5.1，不勾选。
  - 临时§144：Membership v1完整wire与初始创建绑定落地，原PrincipalRef、exact WorkspaceGeneration和三个接口rights字段不混成全局权限；完整bytes/原hash/direct User/epoch 1/Prepared/来源/token纳入HistoryEntry，原raw Head中断corpus实际消费。当前许可、成员变更、Credential与四root合同继续5.1，不勾选。
  - 临时§145：独立Credential security profile固定Argon2id exact参数、输入/退避/会话边界，256-byte秘密记录与同版本相邻/Identity创建关联检查落地，不导出Debug或普通secret比较。Credential Head/attempt journal、来源/secret adapter及四root合同继续5.1，KDF/可信输入/认证运行仍在C5，不勾选。
  - 临时§146：Credential enrollment单Head日志、初始版本/来源事件/完整历史检查落地，原双domain页镜像与64个Head CAS中断快照完成prepare/abort/reprepare/activate恢复，实际Identity Head之外的合法Created拒绝。当前resolver、secret raw/MM/栈、attempt/rotation及四root合同继续5.1/5.4，不勾选。
  - 临时§148：Identity只读恢复IPC与system-services resolver核心落地，DescribeRecovery/ResolveCreation复用完整实际Head检查，Credential原raw恢复corpus改为消费序列化响应。历史事件/可选membership及store/event绑定已验，host测试不代签当前Endpoint、MM或Ready；四root Entry/Ready/初始权限及预算继续5.1。
  - 临时§149：Identity五槽Entry/Ready与完整两项invocation policy、queue/CPU/deadline/bulk预算固定；核心执行64-event工件上限，合法65-event不截断/不报缺席。Invoke right不代表operation子集，raw/MM/Identity各provider的当前caller最小operation gate仍待5.2/5.4；root入口/工件和其余三root合同继续5.1，不勾选。
  - 临时§150：Identity公开服务入口先执行本代BootRoot/角色/operation检查，未鉴权查询收为内部函数；原恢复与raw中断corpus改走同一入口，不授权请求在坏历史/短output前拒绝。实际初始Endpoint/Receive来源与bulk、raw/MM gate及其余root仍待接线，5.1/5.4不勾选。
  - 临时§184：四个新 root 当前 Native ELF 均已核过 FileSiz=0。机械克隆切片已尽。CatalogBinding/expected_store 的 Native 观察路径、domain 4 格式与十一根整代仍待架构决策，5.1 不勾选。
  - 临时§195：c4-implementation-design 对账值（MM 客户表、StartAfter 扁表、46 objects 四类下标、十个 child permits/构造函数/intents、四 domain ID 及 index/role 配对）均已作为工件输入落地。没有剩余不需要新架构决策的接线。selector / domain 4 / 十一根整代仍待决策，5.1 不勾选。
  - 临时§196：StartupData v2 codec。revision 2，不保留 v1 decoder；header 128 字节；offset 120–127 为 kind u32 / offset u16 / length u16。Package 尾区 = CatalogBinding ‖ provenance-trust preimage；assembler 尾区 = CatalogBinding。generic parser 只验字节。C3 `encode_no_environment_startup_data` 写明确缺席。Package/assembler typed encoder 已落地，尚未改 root_elf/Native 消费。Ready 提前与 catalog journal 偏离未改。5.1 不勾选。
  - 临时§197：Package/assembler producer 接入 typed encoder。`build_package_root_artifact` 接受独立 CatalogBinding 与 provenance-key roster；`build_assembler_root_artifact` 接受 CatalogBinding。root_elf 不再为这两根编码缺席区，只写入调用方 bytes 并核 kind。重验对照独立输入；错 binding 改 image 不改 PackageRevision。C3/Identity/Credential/Entropy 仍 require_absent。Native 尚未读 selector。Ready 提前与 catalog journal 偏离未改。5.1 不勾选。
  - 临时§198：Package/assembler Native Entry 读 typed selector。`package_runtime::boot_selector` / `assembler_runtime::boot_selector` 先核 Entry/argv/NoEnvironment，再解析本 kind；缺席、错 kind、错 Entry 为 AbiRevisionMismatch。Identity/Credential Native 要求明确缺席。Describe 仍 catalog=None/Unavailable；Ready 提前与 catalog journal 偏离未改。5.1 不勾选。
  - 临时§199：catalog 发布事实改走独立 revision Ref。receipt 节点为 revision[32]+winner record ID[32]+Ref sequence u64，无 journal phase；verify/encode 不再把服务 journal 当发布条件，空 journal 不能否定离线 catalog。Describe 窗口 8192（两页 Ordinary），MAX_OBSERVATION 4736。Package ReadyContract v3/grant 3，assembler ReadyContract v2/grant 2；catalog bulk 2 页，Identity 仍 1 页。Native Describe 仍 catalog=None；Ready 仍提前。5.1 不勾选。
  - 临时§200：Native Package 在 Ready 前 bind catalog。`read_catalog` 写入与 RecoveredJournal 相同的 BSS caller-owned 目的地（MAX_BYTES），再对每个 forest revision 做独立 ReadRef；空 journal 加真实 Ref 成功，缺 Ref 为 Unpublished，raw 失败 fail-stop。绑定失败 ReadyFailed，成功后 Receive `Some`。assembler Ready 仍提前。不进入 domain 4 或十一根整代。5.1 不勾选。
  - 临时§216（review）：Startup ABI v2 同步 ordinary NativeAbiId/requirement、EntryContract 与真实 corpus；旧 revision 和 ordinary 携带 BootRoot provisioning 均拒绝。原 18 个失败 target 已修复；相关 host 963、kernel 939、ordinary 指令 harness 13 项通过。C3 历史快照保持，Native 七根缺席负例及联合 generation 仍待核对，5.1 不勾选。
  - 临时§274（2026-09-15）：Native PM/MM/Audit/block/rng/raw-store/Entropy 的 Entry 现在与 Identity/Credential 同门：本根 EntryContract、argv 0、NoEnvironment、明确缺席 BootRoot provisioning 四项任一不满足即 `AbiRevisionMismatch`，先于 Clock/Ready/import trap，走各自原有 Entry 失败出口，不解析该区域内容。PM host 负例三项（assembler kind=2/104 字节尾区、argv 1、EnvBlock）只排队 `boot_root_ready_failed(EntryContract, AbiRevisionMismatch)`，无 Clock/Ready 调用；三项在旧谓词上实测失败。PM host 7 项、block 1 项、entropy 6 项通过；`targets/scriptos-rv64.json` 上 c4-memory-import 全 bin 通过、无该 feature 七根通过（package/assembler 有既有 C4-only guard）。producer `c3_system_boot` 的 `require_absent_provisioning` 不变；launch window、machine epoch、Ready 摘要与 5.3 current-trust 未改，5.1 不勾选。
- [ ] 5.2 接入原raw四独占domain/put staging与新服务的MM/bulk来源；按实际anchor checked加一、exact replay、容量不足和unknown fail-stop处理。首个长作用域ordinary ReadBorrowed consumer上线前补D130剩余owner核验/RetainedShared、未发布ReleasedBorrow及最后owner scrub；真实consumer覆盖stale view、alias、取消与并发退出。若5.1只需既有有界IPC Buffer，不提前造sealed cache，但必须完成其原bulk/D90闭包；secret class不降级。
  - 临时§151：raw实际Receive接入角色/operation/domain联合授权，原绑定携带明确操作子集并纳入Ready policy revision 2；Identity三项读取与其它操作拒绝已有测试，正式ScriptOS raw ELF构建通过。当前C3仍为空绑定，四domain/staging、MM provider gate和整代接线继续，不勾选。
  - 临时§152：MM实际Receive在handler前检查当前caller与操作，和kernel旧C3分支共用一份shared合同表；Ready前核对import root绑定，摘要v5覆盖操作集合。拒绝不改变布局或request high-water；当前七根权限不变，Identity实际profile/固定页与十一根整代替换继续，不勾选。
  - 临时§161：采用统一受保护存储中转，计划沿原WriteTransferred/RW和exact SYSTEM block私有DMA联合门接线；当前先实现设备完成/reset后、ReplyCommit前整页payload擦除，保留live ring。Native构建与system-services 76项通过，Secret class/bulk/DMA门仍待实现，不勾选。
  - 临时§162：block原两页DMA区和stack classified工件、Ready v3及boot/MM/live Device窄Secret DMA门已接入；class封存在原binding/digest并贯穿pin和重验。raw classified中转和Secret bulk继续，完整十一根signed/QEMU尚未运行，不勾选。
  - 临时§163：block接口v2读写统一WriteTransferred/RW，descriptor、machine、kernel Start/Receive和provider重验已对齐，block/raw Ready为v4/v3。host 809、kernel 935、实际Native构建和block工件/调用栈门通过；raw Secret中转与十一根整代仍待完成，不勾选。
  - 临时§164：raw两物理页、原transfer/mutation scratch及stack已分类Secret，原Entry的六段producer与boot/MM→block窄门闭合；实际raw工件、host 810与kernel 937通过。服务完整调用图仍有编译器间接跳转待5.6核算，Credential→raw、四domain/staging与整代运行继续，不勾选。
  - 临时§165：Credential原双profile的boot/MM门已接入，raw一页Secret、Identity一页Ordinary，state/stack分类由完整producer与boot共用检查；两条provider路由、完整集合和预算重验，错class不退回generic。host 810、kernel 939和实际Credential完整工件通过。Ready v2与Entropy+Identity直接依赖不变；四domain/staging与十一根实际运行继续，不勾选。
  - 临时§185：`C4_MM_CLIENT_OPERATIONS` 十一根 MM 客户表作为工件输入落地。C3 前缀不变，四新 root 仅 `AcquireBulkBufferWindow`。不接入 MM Ready digest、PM child permits 或 C3 generation。四 domain/staging 与十一根整代继续，不勾选。
  - 临时§189：`PACKAGE/IDENTITY/CREDENTIAL/ASSEMBLER_RAW_STORE_DOMAIN` 四独占 domain ID `1/2/3/4` 作为工件输入落地。不造 `RawStoreBootDomainBinding` 表、不定 staging 容量、不接入 C3 Ready。assembler domain 4 持久格式与操作子集仍待决策。十一根整代继续，不勾选。
  - 临时§190：Package 离线 provisioner 与 Package/Identity/Credential durable corpus 改引用同一 domain 常量。不造 binding 表、不定 staging、不接入 C3 Ready。assembler domain 4 仍无真实写入路径。十一根整代继续，不勾选。
  - 临时§194：`C4_RAW_STORE_CLIENT_ROOT_INDICES` / `C4_RAW_STORE_CLIENT_ROLE_IDS` 与四 domain 配对作为工件输入落地。对账值 index `[7,8,9,10]`、role `[8,9,10,11]`、domain `[1,2,3,4]`。不是 role→domain 换算，不造 `RawStoreBootDomainBinding` 表、不定 staging、不接入 C3 Ready。assembler 操作子集仍待决策。十一根整代继续，不勾选。
- [ ] 5.3 实现Package root及原raw adapter：从实际claim/record/对象/证明重查current trust，执行已定first-published-wins与journal恢复，提供绑定catalog commitment及exact revisions的验证结果；original raw corpus与真实服务核心覆盖缺页、坏内容、撤销、reply-loss与容量边界，不以RAM published表或私有closure替代持久事实。
  - 临时§166：完整Native/ABI/profile/provenance/存储映射验证从host整体迁入no_std+alloc共用核心，原host调用和持久corpus改用同一实现；storage回调使用caller-owned scratch，避免Native窗口跨调用借用。真实Package Entry/Ready、D122 heap、raw/journal与catalog服务仍待接线，不勾选。
  - 临时§167：Package服务核心从原Head及immutable journal bytes完成有界恢复，整链核对caller/token唯一性和历史Published/Existing的原索引，保留历史NotPublished；恢复失败先撤销旧查询。原606个磁盘前缀改用该核心；实际raw IPC、完整验证/current trust、catalog、Entry/Ready及heap继续接线，不勾选。
  - 临时§168：Package Native journal读取路径调用原raw Session/ReadRef/ReadObjectRange，复用Identity的Snapshot与terminal收尾，只有归还成功才复制owner页；失败撤销旧history，迟到成功不恢复业务。完整Package Entry/initial合同、MM窗口/profile、完整包验证与D122 heap、catalog和十一根运行仍待接线，不勾选。
  - 临时§169：Package四槽consumer Entry/Ready、一页Ordinary MM窗口、journal recover与Ready/idle已接线；独立Native ELF的raw页FileSiz=0。catalog/D122 heap/producer、完整包验证与十一根运行继续5.3/5.6，不勾选。
  - 临时§170：Package离线producer由真实ELF生成plan/image/context/handles/provenance；四槽consumer、一页Ordinary raw、StartAfter raw-store。Ready bulk槽改为raw client（内核op6下游Endpoint），与§169误绑MM槽对齐。catalog/D122 heap/完整包验证与十一根运行继续，不勾选。
  - 临时§171：Package catalog 与 journal 发布事实核对核心落地。机器 CatalogBinding 对照独立 store/全文，forest 每个 node revision 必须已有 Published/Existing；Prepare/NotPublished/空库不能冒充已发布。不读包 record、不跑 current trust、不加 provider/heap。catalog IPC、machine 交付和十一根运行继续，不勾选。
  - 临时§172：Package catalog 只读 receipt wire。DescribeCatalog 一页 Ordinary Buffer，返回独立 CatalogBinding 已核对的 store/ObjectId/commitment/长度与每个 forest node 的 Published/Existing 终局；不传送 catalog 正文、record 或 current trust。四槽 Ready/producer 不变，无 provider Endpoint。assembler 消费、machine 交付、Native 读盘和十一根运行继续，不勾选。
  - 临时§173：Package 五槽 provider Entry/Ready。slot1 为 DescribeCatalog Endpoint，grant revision 2，Ready v2 绑定 assembler 角色与一项 invocation rule；离线 producer 同步五句柄。Native 仍 journal recover 后 idle，不 Receive、不读 catalog 对象。machine CatalogBinding 交付、assembler 消费、D122 heap 与十一根运行继续，不勾选。
  - 临时§174：Package Native Receive 应答 DescribeCatalog。CallerPolicy 只放行同代 assembler；授权先于 catalog 查询和 Buffer Describe。无独立 CatalogBinding 时 Unavailable，不把未读盘写成 Success。不读 catalog 对象、不交付 machine selector、不接 assembler Entry。十一根运行继续，不勾选。
  - 临时§175：Package catalog 对象分页读盘。沿用 journal 的一页 Ordinary owner 窗口做 transfer，按 CatalogBinding 的 ObjectId/长度分块 ReadObjectRange 写入 caller-owned 目的缓冲，完整拷贝后核 raw ObjectId。错 store/短缓冲在任何调用前拒绝；缺对象、错长度和坏哈希不是 absence。Native 仍无 machine CatalogBinding，Receive 继续 Unavailable。selector 交付、assembler Entry、D122 heap 与十一根运行继续，不勾选。
  - 临时§182：五槽 provider + DescribeCatalog Receive 之后重建真实 Native `scriptos-package` ELF。raw 页仍 FileSiz=0 / MemSiz=4KiB，mapping 3，bulk 绑 raw client 槽 3。不加入 C3 formal 七根门。selector 与十一根运行继续，不勾选。
  - 临时§217（review 待办）：Package Native 尚未使用 selector trust roster，当前 catalog binding + revision Ref 存在不能证明 winner record/claims/完整内容与 current trust。按原 package-native-core/raw 与 D122 前置门单独闭合，不能提前进入 5.6。
  - 临时§219：完整验证的 `no_std + alloc` 依赖触发原 D122 H1；先修复 mem 原型的 range-first/页游标/unified span，建立安全、计量及延迟/碎片基线。mem 27项、现有消费者47项及RV64 no_std检查通过。H2 page-local core、MM reserve/commit/decommit/release与正式 Package验证仍待接通；本项不勾选。
  - 临时§220：原mem core已替换为H2 class-exclusive page、三list、out-of-band bitmap/OwnerEpoch/generation/cookie、有界队列与独立large range；26项mem、50项原消费者和RV64 core构建通过。32KiB class profile按固定workload核对，控制区成本显式保留。H3/H4实际MM backing、Package完整验证、H5/H6并发与安全门仍未闭合；不以caller arena签发Native Ready，本项不勾选。
  - 临时§221：H3前置审计确认Native MM尚无匿名四类操作；已有MM-2/PAGER-2核心迁入正式SYSTEM服务crate，移除legacy出口，修复物化错误返回丢失线性token。14项MM核心、三crate1124项host回归及RV64 no_std check通过。actual caller/object/mapping registry、运行期commitment/backing与H3/H4仍待接通，不以该迁移勾选5.3。
  - 临时§222：匿名预留依赖的kernel view丢失guard已修复，双侧guard纳入投影/摘要/完整范围排斥；旧实现2项失败，修复后kernel944项通过。独立formal kernel ELF、汇编边界与调用图门通过（runtime231376、bootstrap60816 bytes）。H3实际MM请求/commitment/backing、整代资源与QEMU门仍未完成，本项不勾选。
  - 临时§223：动态view/device/bulk的双向占用排斥与全范围PTE空洞检查已接通，实际MemoryControl device路径消费同一生产fault owner。kernel948项、真实formal ELF与汇编/调用图门通过，栈预算不变。匿名Endpoint、commitment/backing和H4释放仍待接线，本项保持未勾选。
  - 临时§224：同一HiveBase FrameLedger增加workspace exact物理lease及不回绕epoch，release/quarantine完整预检、错误交还原token；18项原模块host测试通过。独立实际HS ELF暴露的初始化栈重叠已用原函数边界修复，最深123024 bytes，128KiB及汇编门通过。租约尚未接运行期gateway/资源journal和quota/Preserve receipt，H3/H4继续，本项不勾选。
  - 临时§225：原4MiB boot resident arena已消费machine-profile workspace lease，aperture发布及source关闭后均重验workspace一致；两个epoch独立，失败保留物理token，最终撤销/fence后才scrub/release。27项限定host源模块测试、实际HS ELF的128KiB/汇编门及8项证明器回归通过，最深122880 bytes。运行期匿名请求、quota/commitment/journal与H3/H4仍待完成，本项不勾选。
  - 临时§226：核对ordinary ResourceLimits与SYSTEM拨款来源，已形成待确认的运行期记账分工及联合提交方案（`runtime-memory-admission-design.md`）。独立修复resident读取上界加法溢出，原回归失败、27项限定host测试及实际HS 128KiB门通过，8项证明器回归通过。真实额度/journal/MM请求仍未接通，本项不勾选。
  - 临时§227：用户已批准H3记账分工；C4显式workspace/root页额度与四reserve接入同一BootServiceSet v7摘要，公共C4入口拒绝缺组件/错roster。旧HS/kernel consumer明确拒绝尚不能import的新组件。shared320、packaging111（7 ignored）、kernel948及HS policy1通过；实际HS/VS ELF与原栈/汇编门通过。真实machine测量/import、两层journal、匿名请求和Native heap继续H3/H4，无新待确认设计问题，本项不勾选。
  - 临时§228：C4 编译期 SOSMMI6 已沿 semantic/blueprint/materializer/sealed handoff 接到原 MM registry；machine/workspace/policy digest/root ceiling 绑定原摘要，创建对象前与 stage 前逐维校验初始实际用量，失败不发布。默认 C3 保持 SOSMMI5；kernel/MM 拒绝 Cargo feature 错配。shared323、SYSTEM services164、kernel950 的 C4 联合测试通过，默认回归及实际 RV64 MM/VS 门另存证据。HS guard、两层 runtime journal、匿名请求/heap/H4 仍开放，本项不勾选。
  - 临时§229：HS 父额度/Preserve journal 接入原 workspace owner 与真实 FrameLedger lease，按 object 的512页块复用extent；四类恢复 reserve 分别持有实际 backing。Frozen 前核对真实 boot semantic，并补 temporary transport 父账及原关闭事务退款；59项限定host测试、漏账反例、真实C3 HS的128KiB/汇编门及8项证明器回归通过（123024 bytes）。MM/kernel匿名revision、PTE/fault、Native heap/H4、C4整代资源门仍开放，本项不勾选。
  - 临时§230：C4 SystemMemory revision2/页范围descriptor与命名跨feature Ready事实固定；原MM layout registry接BootRoot匿名子账、完整身份/请求/终局，旧device/bulk计入同一virtual子额。默认/C4相关host全通过，C4十一服务target check与实际C3/C4 MM ELF通过。未开放匿名client操作；Active MemoryControl/HS联合提交、旧runtime父virtual账、PTE/fault、H4/Native heap及整代资源门继续，本项不勾选。
  - 临时§231：C4-only private function2复用原mailbox/workspace owner，将共享请求直接送入HS原父账；内核复用work_page并核对完整回复，Unknown/任何错误不代签Abort。shared/kernel默认327/948、C4 329/954及HS限定62项通过，实际C3/C4 HS原128KiB门和9项证明器回归通过，C4 kernel ELF构建通过。Active MemoryControl匿名路由/联合journal、PTE/fault、H4/Native heap与整代门继续，本项不勾选。
  - 临时§232–233：C4匿名descriptor修正Preserve越界并增加独立raw-word反例；原32个lifecycle槽接匿名占位、完整StartFact/class/guard/PTE排斥和退出保留，物理workspace身份仅从原HS backing固定。默认shared/kernel327/948、C4 332/963通过。独立修复既有C4 MM terminal按值复制plan，实际两代kernel通过原汇编/45-root栈门；runtime231376，bootstrap60832/61104 bytes，预算不变。Active MemoryControl匿名journal/revision路由、PTE/fault、H4/Native heap与整代门继续，本项不勾选。
  - 临时§234–235：原Active MemoryControl128项journal、C4 v4/op7、sealed import/highwater/target绑定与正式路由接通；Unknown不由后续NotSent退款，提交意图跨exit保留。C4 MM grant5/Ready7，固定C3独立。default shared/kernel/packaging328/948/113、C4 333/971/113与HS原模块41项通过。实际两代kernel新增遗漏的MM栈根后46-root门通过，runtime231376、bootstrap60832/61104；真实图超栈反例证明旧配置漏检。MM服务bridge、anonymous client、fault/resident/H4/Native heap与整代profile继续，5.3不勾选。
  - 临时§236–237：MM原journal接Native op7，原等待循环有界恢复最早pending；终态拒绝重放保持原错误，裸超时/容量错误不退款。跨调用者抢跑负例去掉guard失败、恢复后通过。独立修复原client表静态slice引入的8/16个relocation，实际两代MM通过原装载门和producer，Ready不变；Native栈19888/20288 bytes。default/C4 runtime12/12、service163/185、shared329/334、kernel948/971、packaging113/113通过；重建kernel仍通过46-root原预算门。anonymous grants、fault/resident/H4/Native heap和整代C4继续，5.3不勾选。
  - 临时§238：原op7在HS Prepare前占住原resident/VM实际元数据，失败回滚本次prefix；retained/resumed复用原leaf状态位，Unknown与可能提交后的exit不退款。9项反例新增，绕过准入的实际负例101/恢复0；kernel default/C4 948/980通过。真实两代ELF通过原46-root/汇编门，runtime231360、bootstrap60800/61088 bytes，静态arena不扩。resident headroom、HS物化/G-stage、fault/Pager、H4/heap继续，匿名grants不开放，5.3不勾选。
  - 临时§239：HS workspace/MM exact requester 原journal派生未物化resident上界，Prepared/Committed保留、Abort排除；实际Resident不增，初始Preserve不双算。6项新反例及跨root额度断言，双层运行时负例101/恢复通过；service default/C4 163/188、HS原模块44通过。实际两代HS栈123040/123024、Native MM栈19888/20288 bytes，原预算与arena不扩。HS物化/G-stage、fault/Pager、H4/heap继续，5.3不勾选。
  - 临时§240：原HS gateway v2接Committed Preserve单页物化，原extent resident位图驱动首次whole2MiB清零、G-stage RW/NX、HFENCE后计费与幂等GPA/lease观察；原Frozen trap逐叶核对完整tail。反例覆盖重试内容、邻页、假PTE/旧租约/越界和不双计费；Native op7仍拒绝Materialize。实际HS栈内联回归已修，原预算保持；kernel原ResidentPageId/VM消费、MM子resident、fault/Pager、H4/heap继续，5.3不勾选。
  - 临时§241：原Committed Preserve解析页级事实，原gateway完整关联回复消费同一预留ResidentPageId；满表仍可首次绑定，Live重试不改授权/attachment，终结页不复活。origin贯穿D130/bulk回收并进入摘要，旧scrub不能回收匿名页。实际formal fault尚未调用新方法；retained VM leaf、ServicePager/动态view、MM子Resident、H4/heap与整代继续，5.3不勾选。
  - 临时§242：原 Ready Entropy 经 CurrentExecution op5 一次性装载原 FaultDispatchAuthority，复用同一 CryptoReady DRBG 和私有 SystemSecret uaccess；错身份/重放/状态/共享页四类变异均实际失败。新增操作按准则硬切 ABI7，实际 Native corpus 与七根 offline profile 整体重建；47-root kernel 与 Entropy 完整栈门通过。尚无正式密钥 trap/QEMU 或十一根整代证据，ServicePager/VM/fault、H4/heap继续，5.3不勾选。
  - 临时§243：原 fault owner 增加首次 pager 激活的线性 prepare/commit；原初始 view 前缀继续 Wired，禁止动态撤销与 fault 派发，动态 view 使用后续槽位与新 epoch。完整 owner/首 Thread/current view/D130 门禁及 route-bound release 由三项回归和四类变异覆盖；当前无 production caller，exact MM Ready、fault typed IPC/reserve 与动态 mapping 联合提交仍待接通。5.3、H3/H4继续开放。
  - 临时§244：原 FaultWait 保留原始 PC 与未接收/已接收事实，capture 只返回 FaultId，轮转 pull 经线性接收提交后才允许 Reply；原 pending 额度直到终态归还，不分配普通 Invocation。MAC v2 固定捕获 PagerEpoch，D130 release v2 固定捕获/接收记录。正式 Ready MM/typed Endpoint/wire/FaultBlocked 与 VM/install 仍需组合，5.3、H3/H4不勾选。
  - 临时§245：原 MM Ready/Active control、live MM/target 完整 StartFact 与 canonical Published Endpoint 联合授权首次 pager 激活；提交重验能力、完整 route 与原 fault plan。允许 target pre-Ready，禁止 MM 自 pager；PagerEpoch 从本代 1 开始，fault ceiling 来自原 Thread 槽。真实三根启动和 MM D90 验证历史 Ready 不能授权；正式 typed receive、FaultBlocked、动态 mapping/VM 与 H4/heap 继续，5.3 不勾选。
  - 临时§247：匿名 Reserve 在 HS Prepare 前占原 Prepared view 槽、区间和 epoch；HS Committed 后正式 op7 联合 Ready MM 授权与 Reserved 发布，Preserve 新准入要求 published view。不确定与 Frozen 晚到 Commit 保留原账，Abort 不回退 view epoch；MM layout generation 与内核 view epoch 独立。typed fault/PTE/FaultBlocked/H4 继续，5.3 未闭合。
  - 临时§248：ABI8 typed FaultReceive/FaultReply、原 FaultWait/FaultBlocked/readiness 与正式 C4 HS→Resident→retained VM 安装接通；终态先冻结后消费，PM 进入整代 idle。C3 同样收 fault 但仅 Reject；MM 重试不延长期限、不退款。真实 fault 往返、H4/heap 与十一根门仍待验证，5.3 不勾选。另登记 NATIVE-STACK-1：raw-store 两模式及 assembler C4 的原 Native 64KiB 栈门超限，在上一版 ELF 复现，拆分处理，不提高预算。
  - 临时§249：HS 原 operation journal 增加 exact Release/Released，真实 aperture 完成分范围 scrub、最后resident撤leaf及空extent全量scrub/lease归还；跨extent先完整预检，未知回复保留原终态。private gateway v3，Native ABI8拒绝新私有动作。49/72项HS/owner测试、6项变异与实际HS/VS/MM资源门通过。kernel PTE/TLB/fault/attachment proof、MM结算/ACK、range分解与完整H4继续，不勾选5.3或打开匿名grants。
  - 临时§250：kernel 全代 D90 后在原 runtime-layout reclaim 中先恢复/关闭匿名原 operation；整范围 VS leaf、FaultWait、Resident/attachment proof 先于私有 HS Release，未知结果保留 ReleasePending，Released 后才回收 resident，Virtual 最后删除原 view/layout。原 MM Revoking 与 final-retire 门接通；未增加公开 Native 动作。live decommit、MM五账/有界ACK、真实VS/HS与all-hart执行、H4/heap/十一根继续，不勾选5.3。
  - 临时§251：HS 原extent改为页owner，private v4 新Decommit method支持任意exact range跨源；Prepare范围锁、Commit全范围清零返还、Abort解锁，旧Release与discard重放不擦recommit。57/81项host测试、6项行为变异及实际HS/VS/MM资源门通过；静态账本增加28KiB，未扩栈/容量。live kernel/MM范围关闭、五账/有界ACK、真实VS/HS与all-hart执行继续，H4/heap/5.3/十一根不勾选。
  - 临时§252：kernel fault改从原resident页槽选择当前owner，再重验唯一Committed Virtual/Preserve及projection，旧不可变range不再误选重承诺洞；closing/custody不提前退款，跨operation重占和损坏槽拒绝。1032/973项kernel测试、5项行为变异及实际kernel/HS原资源门通过，无新增持久账本。live事务、MM重试/五账、有界ACK和D90缺页证明继续，H4/heap/5.3/十一根不勾选。
  - 临时§253：Native ABI9 op7 接通 live exact-range Decommit；关闭前 pending 导致明确 Abort，关闭后未知结果保留原 CommitPending 和 resident custody，原 source 完成计数证明 D90 的洞。MM 按实际 mapped refund 一次结算、fault 内层推进原 journal 并重查 Virtual，满额未知回执按固定期限恢复。真实产物/回归证据见 review §253；匿名 grants 与整代 guard 仍关闭，whole-reservation Release、有界 ACK、heap/真实跨层执行继续，H4/5.3 不勾选。
  - 临时§254：Native ABI10/HS v5 接通终态 ACK 与空 Virtual Release。原有界 journal 回收保持操作与对象/映射高水位；live source 留到真正释放，未知 ACK/Release 保持原状态。MM 新匿名 request 放弃旧终态 replay，失败 Release 恢复 fault 路由且不复活旧 Reserve reply；D90 终态 ACK 完成前不得退休 MemoryControl。allocator empty/drain、Native heap 与真实跨层运行继续，H4/5.3/十一根不勾选。
  - 临时§255：原Heap接reserved/committed/pending隔离与exact empty回收；Native固定控制区客户端保持原request/Invocation身份，NativeHeap接Reserve/按需Commit/Decommit/Release。Unavailable不代签Abort，close前不交付结果。mem36、Native31/15、MM服务207/163、legacy22项及8项行为变异通过；真实RV64编译探针5872/65536、实际C4 MM20544/65536。Package真实consumer、匿名grant/正式路由与跨层运行继续，H3/H4/5.3/十一根不勾选。
  - 临时§256：真实Package用NativeHeap按CatalogBinding长度Reserve/Commit并保留到终止；C4只授Package op4..8，Ready v5/grant5、MM client revision3、机器range规则和kernel通用/匿名路由接通。Package43792/65536、MM20544/65536；LOAD净减27页，原bootstrap内联边界修复后C4/C3为61024/60800。213/163服务、1056/975 kernel、shared491、packaging331及4项mutation通过。其余新root endpoint闭包、完整wired准入和真实跨层运行继续，H3/H4/5.3/十一根不勾选。
  - 临时§246：修复正式 ordinary enqueue、direct receive 和 bounded prefix 对共享 WaitSource 的整位图覆盖；各自只更新 FIFO 位，完整聚合在原 wait preflight 前完成，保留原 sequence/event proof 和 D90 DestroySource。966/1007 kernel 测试及四类受控变异验证；fault bit/双 interest/typed wire 尚未公开，ABI7、5.3/H3/H4 保持原状态。
  - 临时§275（2026-09-15）：Native Package 在 bind catalog 之后、Ready 之前逐个读取 forest winner record：CatalogBinding 未携带 record 长度，由首个 ReadObjectRange 回复的 total 给出完整长度（0 < total ≤ `package_record::MAX_BYTES`，目的缓冲必须覆盖），逐页经原一页 owner 窗口拷入 caller-owned scratch，再按 raw ObjectId 校验收到的完整字节；随后用 `shared::package_record::PackageRecord` 解析，要求 `manifest.revision_digest() == node.revision` 且 `policy_component()` 等于 typed selector 独立重建的 provenance-trust preimage（epoch u64 LE、count u32 LE、reserved u32=0、roster）。缺对象/NotFound、短拷贝、哈希不符、解析失败与两处不匹配都在 Ready 之前 fail-stop，不当 absence、不当 Success。heap 按 `(CATALOG_MAX_BYTES + RECORD_MAX_BYTES).div_ceil(PAGE)` 预留 5 页并整段交给 `NativeHeap::new`，`VerifiedCatalog::publications()` 提供 forest 顺序的节点发布事实；成功后释放 record scratch、catalog 保留到 D90。attestation 验签、native_profile/ELF 与对象存储映射（完整 `check_native_record_current`）以及 boot-auth/ed25519 接入仍延后；launch window、machine epoch、Ready 摘要与 signed raw 未改。5.3 不勾选。
  - 临时§276（2026-09-15）：Native Package 的 current-trust 检查补齐 storage mapping：解析、revision 与 selector policy 三项通过后，用 `shared::package_object_storage::ObjectVerifier` 对被选中 record 自身的 manifest 对象（`manifest.object(index)` + `record.object_mapping(index)`）与 provenance blob（`provenance_mapping()`，长度必须等于 `attestation_count * 512`，期望哈希只来自 mapping 自身声明）逐个流式校验；期望长度/哈希与该层不一致由 `ObjectVerifier::new` 以 Identity 拒绝，不读任何字节。索引页请求仍是一页 4096 字节，fragment 请求最大 64KiB，因此每次请求由原一页 owner 窗口的 4KiB `ReadObjectRange` 拷贝循环装配进 caller-owned 64KiB scratch（首回复 total 必须等于该请求的 object_bytes，短拷贝/NotFound/total 不符走既有 Read 失败），再 `accept_read`；`finish()` 之后才算通过。缺 index/fragment、长度不符与哈希不符都是 source/storage 失败，不当 Unpublished、不当 Success。heap 改为独立取整的三项 `CATALOG_MAX_BYTES.div_ceil(PAGE) + RECORD_MAX_BYTES.div_ceil(PAGE) + MAX_READ_BYTES.div_ceil(PAGE)` = 7 页（旧字节求和公式会少算），整段交给 `NativeHeap::new`；检查成功后先释放 mapping scratch 再释放 record，catalog 保留到 D90。attestation 验签、native_profile/ELF 与 boot-auth 仍延后；launch window、machine epoch、Ready 摘要与 signed raw 未改，5.3 不勾选。
  - 临时§277（2026-09-15）：Native Package 的 provenance blob 不再只按 mapping 自身声明校验字节哈希：`ObjectVerifier` 流式走同一 mapping 的同时，对每个 fragment 窗口（索引页按 `ObjectVerifier` 的请求位置识别，永不当作 attestation）以 512 字节为单位解析 `shared::build_provenance::BuildProvenanceView::parse`（不启用 boot-auth），要求全部 slot 严格按完整 512 字节字典序递增、每个 payload 的 `package_revision_digest == node.revision`、`trust_policy_epoch == u64::from_le_bytes(selector preimage[0..8])`——期望 revision/epoch 分别来自已绑定 node 与 selector preimage，绝不取自 record；签名只要求 parse 通过所需的非零，不做 Ed25519 验证，native_profile/ELF 不变。不可解析（含全零 blob）、乱序/重复、revision 或 epoch 不符都在 Ready 之前 fail-stop：新增 `WinnerRecordError::Provenance(BuildProvenanceError)` 与 `AttestationOrder`，`Revision` 同时覆盖 record manifest 与 payload revision；happy path 改用真实 `consumer.provenance` fixture，不再以全零 blob 通过。解析复用既有 64KiB mapping scratch，未新增 heap 分配（heap 仍为 7 页），`check_mapping_with` 只增加一个窗口观察回调、普通对象传空实现；bind catalog、revision、policy 三步顺序与 dummy-mapping 负例（不读 mapping、不解析）不变。launch window、machine epoch、Ready 摘要、grants 与 signed raw 未改，5.3 不勾选。
  - 临时§278（2026-09-15）：Native Package 的 provenance 结构检查补上 selector 信任名册，结束"well-formed 即通过"：§277 的 `AttestationWalk` 除 `policy_preimage[0..8]` 的 epoch 外，把 `policy_preimage[16..]` 当作 `STARTUP_PROVENANCE_TRUST_KEY_BYTES`（64，取自 `shared::startup_abi`，生产里不写魔数）整行的独立 roster，要求每个已解析 slot 的 `view.signing_key_id()` 等于某行 `row[..32]`，否则在 Ready 之前以 `WinnerRecordError::Provenance(BuildProvenanceError::UnknownSigningKey)` fail-stop；`UnknownSigningKey` 本就可用（非 cfg），未改 boot-auth 可见性。比较只发生在原始 roster 行字节上：不对 public key 求哈希、不调用 `provenance_signing_key_id`、不启用 `shared/boot-auth`、不做 Ed25519。preimage 短于 16 字节、空 roster 或长度非 64 整倍在 mapping walk 之前按既有 `Read(Input)` 拒绝；`bind_published_catalog`、record 解析、`node.revision`、policy 快照、对象映射 walk 与 SOSPROV1 parse 仍全部先行，判定顺序为 parse → revision → epoch → 名册归属 → 512 字节字典序（字典序与该 slot 的 key 无关）。测试侧：`consumer.provenance` fixture（epoch 仍为 1）的 `signing_key_id()` 现由 `fixture_policy_preimage()` 写入 roster row 0，public key 半段仍是既有非零 dummy，happy path 增加"fixture key 在该 preimage 中"的断言；新增反例保留 fixture epoch、把 row 0 key_id 换成 `[0x11; 32]` 并用同一 preimage 编码 record 的快照，真实 fixture blob 在 parse/revision/epoch 全部通过、脚本被完整消费后得到 `UnknownSigningKey`；新增两行名册正例（fixture key 在第 2 行、第 1 行是字典序更小的非零 key）仍 Ok，证明扫描不是"只看首行"。dummy policy-drift/record-revision/NotFound/short-scratch 负例的调用序列与 mapping scratch 不变；Ed25519 验签与 native_profile/ELF 仍延后，heap 仍 7 页、launch window、machine epoch、Ready 摘要、grants 与 signed raw 未改，5.3 不勾选。
- [ ] 5.4 实现分离Identity/Credential roots和各自domain恢复，严格检查记录schema、引用与幂等性；空库不建默认用户/密码/membership，恢复记录不签发认证/admission。Credential控制面Ready与CryptoReady分开，秘密暂存和失败路径按原class/bulk/scrub验证；enrollment、KDF执行与可信登录留给C5。
  - 临时§153：Identity固定存储与Head逆向读取落地，ReadRef/对象失败保留且撤销旧观察，获取前执行64-event/local预算，原双domain磁盘corpus改走同一读取器。完整恢复后才可查询；Native raw IPC/MM source与Identity实际入口仍待接线，不勾选。
  - 临时§154：Identity Native raw适配器复用原Snapshot/RawStoreInvocation/Wait/TakeResult/Close，完整读取Session、Head及原对象后交给同一读取器；超时只取消回收原调用，迟到成功不能恢复业务。当前依赖入口核验MM owner窗口，尚未交付Identity ELF/Ready和十一根启动，不勾选。
  - 临时§155：独立Identity入口/ELF、MM精确owner窗口获取、授权Receive/本地编码/最后Describe后写回已实现；Pending同ID同deadline有界重试，内部不变量错误进入原root fail-stop。角色种子改为原shared层唯一十一项输入、当前七项同源投影，Ready v2绑定实际peer角色；真实producer/MM profile/完整generation与故障启动验证继续，5.4不勾选。
  - 临时§156：Identity独立producer由真实ELF生成原plan/image/context/handles与provenance，五句柄和一页Ordinary bulk取machine输入；实际ELF暴露的GNU retain/OSABI问题已通过移除多余#[used]修复。host与真实ELF工件测试通过，后者使用测试provenance，不代表整代信任或QEMU启动；5.4/5.6继续开放。
  - 临时§181：Identity Native raw 页改为 Package 同款 NOLOAD `. += 4K` + `lla`，FileSiz=0 / MemSiz=4KiB。真实 `scriptos-identity` ELF 通过 producer：raw mapping 3、Ordinary ZeroedPrivate、bulk 绑 raw client 槽 3。不加入 C3 formal 七根门。selector 与十一根运行继续，不勾选。
  - 临时§157：Credential固定64条恢复器读取本domain完整Head，绑定同次Identity Describe/Resolve观察，复用原enrollment checker；旧状态及失败部分写入清零，原双domain 64快照corpus改用同一恢复器。Native库/host通过不代表Credential服务已运行；Entry/Ready、实际secret MM/栈/IPC和十一根接线继续，5.4不勾选。
  - 临时§158：Credential五槽consumer Entry/Ready、双MM窗口与原raw/Identity调用、Native入口和classified ELF pair已实现；原terminal收尾由Identity/Credential共用，秘密页仅凭成功归还证明访问/擦除。真实ELF转换与typed故障脚本通过，完整root工件/provenance、Credential→raw精确Secret门及raw暂存链仍待整代接线；不勾选。
  - 临时§159：Credential完整离线producer由实际ELF生成原package/plan/image/context/handles/provenance，machine五槽consumer与双bulk精确绑定；通用合法但错误class/额外可写工件拒绝，真实ELF测试通过。仍未激活完整generation或Credential→raw Secret门，不勾选。
  - 临时§183：Package/Identity/assembler 合同变更之后重建真实 Native `scriptos-credential` ELF。96KiB Secret state + 两页 FileSiz=0（raw Secret、Identity Ordinary），mappings 2/3/4，bulk 绑 raw 槽 2 与 Identity 槽 4。不加入 C3 formal 七根门。selector 与十一根运行继续，不勾选。
  - 临时§160：补D125原SnapshotControlBuffer的逐mapping Ordinary门；Credential复用已归还的Identity普通页暂存公开descriptor，Snapshot返回后擦除再Start，Ready v2绑定该用途。raw/block/DMA实际中转仍含Ordinary秘密bytes，端到端分类与回收继续独立闭合，不放宽DMA门或声称5.4完成。
- [ ] 5.5 实现bootstrap assembler root：从同代已授权Package与Identity接口消费catalog验证及恢复信息，准备默认唯一normal workspace的声明/依赖输入；坏来源、旧代、错commitment/revision拒绝。自身持久输入复用domain 4，恢复不得产生用户Head、假UserId或LaunchAuthority；不新增平行registry。
  - 临时§176：assembler DescribeCatalog 客户端按 Credential→Identity 路径调用 Package provider，用调用方独立 CatalogBinding 重绑成功 body；Unavailable 不是 Success，窗口里即使有 receipt 也不解析。句柄由将来的 assembler Entry 传入，本切片不发明槽位、Ready、selector 交付或 Native bin。Identity 消费、domain 4 持久输入与十一根运行继续，不勾选。
  - 临时§177：assembler DescribeRecovery 客户端按同一 Credential→Identity 路径调用 Identity provider，用调用方独立 expected_store 重绑成功 header；空库是 Success（head=None, created_users=0），Unavailable 不是空库。只发 DescribeRecovery，不发 ResolveCreation，不创建用户。句柄仍由将来的 assembler Entry 传入；本切片不发明槽位、Ready、selector 或 Native bin。domain 4 持久输入与十一根运行继续，不勾选。
  - 临时§178：assembler 五槽 consumer Entry/Ready。ProcessSelf/Clock/Package/Identity/MM，grant revision 1，Ready v1 绑定角色 11/8/9、DescribeCatalog 与 DescribeRecovery 各一项、两页 Ordinary bulk（分别属 Package 与 Identity client）。Native 获取窗口后 Ready/idle，不调用尚未交付 expected 的接口，不发明 domain 4 格式或 raw 槽。离线 producer 与十一根运行继续，不勾选。
  - 临时§179：assembler 离线 producer 由 ELF 生成原 package/plan/image/context/handles/provenance。五槽 consumer、StartAfter Package+Identity、两页 Ordinary bulk 精确绑定；栈与窗口 Ordinary，允许普通 .data/.bss。不发明 domain 4 raw 槽，不加 assembler 到 C3 七根 generation。selector 交付与十一根运行继续，不勾选。
  - 临时§180：真实 Native `scriptos-assembler` ELF（assembler-linker.ld）通过离线 producer：catalog/identity 映射 2/3，两页 Ordinary ZeroedPrivate FileSiz=0/MemSiz=4KiB，GNU_STACK 无执行。不加入 C3 formal 七根门，不发明 selector/domain 4。十一根运行继续，不勾选。
  - 临时§201：domain 4 `BootstrapPreparationRecord` v1 有界 codec。magic SOSBPR01，128-byte header 后接原 SOSBCAT1，上限 154660；header CatalogBinding 必须与 catalog 正文重算的 raw ObjectId/commitment 一致；`normal_workspace_count=1`。Head 键 BLAKE3(`ScriptOS Bootstrap Preparation Head v1\0`)。record raw ObjectId 哈希全文，不与 catalog ObjectId 互换。无 journal、无 PreparationId。不接 assembler raw client、ObjectPut/RefCAS、Ready 或十一根整代。5.5 不勾选。
  - 临时§202：domain 4 Head 恢复核心（`assembler_preparation`）。回调读 Head 命名的完整对象到 caller-owned 目的地；空 Head 为 Ok(None) 且不读对象；孤立对象不是事实；source/缺对象/损坏不是空库；record raw ID 与 session store 必须匹配；过期 catalog（binding≠当前 selector）仍返回 record。不接 raw client 槽、ObjectPut/RefCAS、Ready 或十一根整代。5.5 不勾选。
  - 临时§203：assembler 六槽 consumer 增加独立 raw client（槽 4）与一页 Ordinary raw 窗口（profile key 3）。grant revision 3，ReadyContract v3。raw 操作子集为 DescribeSession/ReadObjectRange/ReadRef/DescribeCapacity/BeginObjectPut/WriteObjectChunk/CommitObjectPut/AbortObjectPut/CompareExchangeRef，不含 ReleaseObject。StartAfter 仍 Package+Identity，不增加第 13 边。Native 获取 catalog/Identity/raw 三窗后仍 Ready/idle。不接 Head 恢复、ObjectPut、ReadCatalogRange 或十一根整代。5.5 不勾选。
  - 临时§204：assembler 独立 raw client 接到 Head 观察和 `assembler_preparation::recover`。DescribeSession 取认证 session；ReadRef Head 的 NotFound 为 Ok(None)；完整 record 经一页 Ordinary 窗口分页拷入 caller-owned 目的地。source/缺对象/错 store 不是空库。不接 Native Entry、ObjectPut/RefCAS、156KiB BSS、Ready 或十一根整代。5.5 不勾选。
  - 临时§205：同一 Package catalog 接口增加有界 `ReadCatalogRange`（OperationId 2）。只复制本 provider 已绑定 catalog，descriptor 为 catalog_offset/requested_bytes/buffer_offset，成功 inline `[total, copied]`；未绑定是 Unavailable，offset 越界是 InvalidRequest。Package/assembler grant 4 / ReadyContract v4，assembler 操作子集含 Describe+Range。客户端经两页 Ordinary 窗口写入 caller-owned 目的地，不加 156KiB BSS。Native 仍三窗后 Ready/idle。不接 ObjectPut/RefCAS、Ready-after-prepare 或十一根整代。5.5 不勾选。
  - 临时§206：assembler 独立 raw client 持久 domain 4。ObjectPut Begin/WriteChunk/Commit 经一页 Ordinary 窗口写入 caller-owned record，再对 observed Head 做 exact RefCAS；缺席 Head 从 (0,0) CAS。Head 已指向相同 object id 时复用，不重复提交。写失败 Abort，CAS Conflict/未知写效果不是空库。operation id 从 session `anchor_generation+1` 取号，Commit 后再取 CAS 号。`raw_call` 对无 descriptor 的 Commit/Abort/DescribeCapacity 不再 Snapshot。不加 156KiB BSS，不接 Native Entry、Ready-after-prepare 或十一根整代。5.5 不勾选。
  - 临时§207：Native assembler Entry 在三窗之后调用 Identity DescribeRecovery、Head recover、ReadCatalogRange 与 persist；完整准备成功才 Ready。目的地是 256KiB 栈上的 caller-owned `MAX_BYTES`，Ready/idle 前释放，不加 156KiB BSS。grant 5 / ReadyContract v5。Identity Unavailable、catalog 未绑定、写失败/CAS Conflict 都是 ReadyFailed。不切十一根整代。5.5 不勾选。
  - 临时§217：Entry 现在在 recover 后调用 DescribeCatalog，核独立 binding，并把 action/node 数量及逐节点 exact revision 与 Range 全文对照；一致后才持久化，匹配旧 Head 也重新查询。独立返回栈帧在 Ready 前恢复 SP；真实 RV64 ELF/producer 已验证。Ready v5/grant 5 不变，5.5 不勾选。后续单独闭合恢复 Head 到 CAS 的 exact 绑定、WriteObjectChunk 未知效果后的 fail-stop 和重启恢复，不混入 receipt 修复。
  - 临时§218：恢复 Head 的 ID/sequence 或已验证缺席一直绑定到 persist；复用/写入前变化即 HeadChanged，CAS 不重选基线。未知 raw 效果不再触发 Abort，canonical Write 拒绝可 Abort 一次，其失败向上传递。149 项服务测试、3 项原 raw 持久测试及真实 RV64 producer 通过；36 个 ObjectPut/CAS 切点观察完成原 RecoveredOpen 后只接受旧/新完整 record。真实四 domain/staging/D90 与十一根运行继续，5.5 不勾选。
- [ ] 5.6 联合生成四新root真实工件与exact十一根profile：完整Entry/Ready/grants、46 objects/12 StartAfter edges、raw四domain/staging、catalog与machine信任输入一次对账；按真实ELF/最坏路径扩大resident、boot slots及Audit spool，kernel Thread/idle实际512KiB、Native root各64KiB，变化时连同实际分配和验证门核对，保留入口余量和原全调用图门，不反复压单帧。host/cross/ELF/debt与signed raw回读通过后才运行整代；所有路由由同一profile来源准入，无C3/C4 runtime兼容分支。
  - 临时§186：`C4_DIRECT_DEPENDENCY_MASKS` / `C4_FLATTENED_START_AFTER` 十一根 StartAfter 扁表作为工件输入落地，对账值 `[0,1,2,2,3,4,5,5,6,8,7,8]`。四新 root producer 改引用同一 mask 常量。不接入 C3 generation、PM child permits 或 MM Ready。四 domain/staging 与十一根整代继续，不勾选。
  - 临时§187：`C4_ROOT_IMAGE_OBJECT_INDICES` / `C4_TOTAL_OBJECT_COUNT` 十一根 object 布局作为工件输入落地，对账值 44 root objects、kernel 44/45、共 46、image indices `[3,7,11,15,19,23,27,31,35,39,43]`。C3 七根 assembler 仍用私有 30-object 布局。不接入 C3 generation、不预声明四 domain。selector 与十一根整代继续，不勾选。
  - 临时§191：同一四 object 规则补齐 `C4_ROOT_PLAN/CONTEXT/HANDLE_OBJECT_INDICES`。对账值 plan `[0,4,…,40]`、context `[1,5,…,41]`、handles `[2,6,…,42]`。C3 七根 assembler 仍用私有 30-object 布局。不接入 C3 generation、不预声明四 domain。selector 与十一根整代继续，不勾选。
  - 临时§188：`C4_PM_LAST_CHILD_PERMIT_SLOT=10` / `C4_PM_BOOT_CLOCK_SLOT=11` / `C4_PM_INITIAL_HANDLE_COUNT=12` 作为工件输入落地。live `pm_child_start_permit` 与 `PM_BOOT_CLOCK_SLOT=7` 不变。不改 qemu-virt-m1-c3 七根句柄表、不预声明四 domain。selector 与十一根整代继续，不勾选。
  - 临时§192：`c4_pm_child_start_permit` / `c4_pm_boot_clock_handle` 作为工件输入落地。七根前缀与 live 句柄相同；四新 root 下标返回槽 7–10；时钟槽 11。live `pm_child_start_permit` 对四新 root 仍返回 None。不改 qemu-virt-m1-c3 七根句柄表、不预声明四 domain。selector 与十一根整代继续，不勾选。
  - 临时§193：`C4_PM_INITIAL_HANDLE_INTENTS` / `c4_pm_initial_handle_policies` 作为工件输入落地。七根前缀与 live intents 相同；槽 7–10 为四新 root StartPermit；时钟槽 11。live `PM_INITIAL_HANDLE_INTENTS` 仍为 8 项。不接入 C3 generation、不预声明四 domain。selector 与十一根整代继续，不勾选。
  - 临时§195：对账工件输入已尽。不造半张 binding 表、不发布 C4 MM Ready digest（Ready domain 是否随 roster 升版未定）、不把 C3 assembler 改接到 C4 下标表。selector / domain 4 / 十一根整代仍待决策，5.6 不勾选。
  - 临时§208：完整 C4 `RawStoreBootDomainBinding` 表与四 slot staging 作为工件输入落地。对账值 role `[8,9,10,11]`、domain `[1,2,3,4]`、Package/Identity/Credential 三项读取、assembler 九项（无 ReleaseObject）、staging 4 slot / 256 页。live `C3_RAW_STORE_BOOT_DOMAIN_BINDINGS` 仍为空，`raw_store_ready_contract_digest` 仍哈希空表。不发布 C4 raw/MM Ready digest、不接入 C3 generation。5.6 不勾选。
  - 临时§209：C4 machine-policy digest v5 作为工件输入落地。`c4_canonical_machine_policy_digest(manifest, CatalogBinding)` 在 v4 字段顺序之后哈希 104-byte CatalogBinding；domain `SOS.boot-machine-policy.v5\0`。live `MachineGenerationManifest::policy_digest` 仍为 v4，C3 manifest 不含 catalog。不发明 machine-source CatalogBinding 常量、不发布 C4 raw/MM Ready digest、不切十一根。5.6 不勾选。
  - 临时§210：C4 MM Ready digest v6 与 raw Ready digest v5 作为工件输入落地。`c4_mm_ready_contract_digest` 哈希十一根 role 与 `C4_MM_CLIENT_OPERATIONS`；`c4_raw_store_ready_contract_digest` 哈希四 domain binding 与 256 页 staging。live `mm_ready_contract_digest` / `raw_store_ready_contract_digest` 仍为 v5/v4 与七根空表。不改 Native Receive，不接入 C3 generation，不切十一根。5.6 不勾选。
  - 临时§211：C4 PM grant revision 3 与十二槽 handle plan 编码作为工件输入落地。`C4_PM_GRANT_POLICY_REVISION=3`，`encode_initial_handle_plan` 对 `C4_PM_INITIAL_HANDLE_INTENTS` 得到 12 项、时钟槽 11、十 child permit。grant revision 进入 plan digest。live `PM_GRANT_POLICY_REVISION` 仍为 2、八槽。PM Ready 仍只哈希 v1 domain。不改 Native PM，不接入 C3 generation，不切十一根。5.6 不勾选。
  - 临时§212：独立 `build_c4_pm_root_artifact` 接到 grant revision 3 与十二槽表。Ready digest 仍为 v1，故同 ELF 的 PackageRevision 与 live C3 PM 相同；handle plan digest 不同。live `machine_boot_root_profile` 拒绝 C4 工件，`c4_pm_machine_boot_root_profile` 拒绝 live 八槽工件。不改 Native PM，不接入 C3 generation，不切十一根。5.6 不勾选。
  - 临时§213：独立 `build_c4_mm_root_artifact` 接到 Ready v6（`c4_mm_ready_contract_digest`）。handle 表与 grant revision 4 与 live MM 相同，故 handle plan digest 相同；PackageRevision 因 Ready digest 改变。live `machine_boot_root_profile` 拒绝 C4 工件，`c4_mm_machine_boot_root_profile` 拒绝 live v5 工件。不改 Native MM，不接入 C3 generation，不切十一根。5.6 不勾选。
  - 临时§214：独立 `build_c4_raw_store_root_artifact` 接到 Ready v5（`c4_raw_store_ready_contract_digest`，四 domain / 256 页 staging）。handle 表与 grant revision 2 与 live raw 相同，故 handle plan digest 相同；PackageRevision 因 Ready digest 改变。live `machine_boot_root_profile` 拒绝 C4 工件，`c4_raw_store_machine_boot_root_profile` 拒绝 live v4 工件。不改 Native Receive，不接入 C3 generation，不切十一根。5.6 不勾选。
  - 临时§215：`c4_root_profiles` 把十一根独立工件投影为 C4 construction-input profile。C4 PM grant 3 / 十二槽、MM Ready v6、raw Ready v5、46 对象序号与 12 StartAfter；独立 CatalogBinding 必须与 Package/assembler StartupData 一致。live `qemu_virt_m1_c3::manifest` 仍为七根 v4。live PM 与错 binding 被拒绝。不发 generated source，不签 BootBundle，不切十一根。5.6 不勾选。
  - 临时§217（review 待办）：独立 profile 尚未比较 Package selector trust preimage 与 manifest trust policy；真实四 domain/staging、Native PM/MM/raw 与完整调用深度/资源预算仍需联合闭合。单个 ELF 栈帧和 producer 测试不能放行十一根 generation。
  - 临时§257：七条ordinary服务关系的23项操作接入原IPC/bulk/Wait，补齐三新root ProcessSelf/Clock/MM；C4全11根17条client与7个provider对账，七处MM revision遗漏修正。原NoBulk prepare现支持有界descriptor且仍拒绝附件，修复Assembler Begin/RefCAS及§256 MM Commit/Decommit的真实入口阻断；2/4/13-word实际IPC快照往返、abort与隐藏附件拒绝通过。迟到Reply保留原终态清理。完整wired准入、NATIVE-STACK-1及真实十一根/跨层运行继续，5.6不勾选。
  - 临时§258：Assembler完整准备目的地改为NativeHeap，保留154660-byte旧Head恢复上限；三窗请求1..3后接Reserve/Commit，准备成功再dealloc/Decommit/Release才Ready。grant/Ready6、C4 MM op4..8绑定；实际Native深度32096/65536，LOAD35页、控制区29040bytes须进联合准入。Package共用无状态有界helper，未知不退款；RawStore栈与fault-key启动竞态分别继续，5.6不勾选。
  - 临时§259：首次heap Reserve在原fault key未就绪时改为无副作用WouldBlock；MM保留同一Prepared和本地配额，kernel无terminal journal/高水位消费，arm后原ID继续。合法性/D90/fault门保留；跨requester bulk不会被匿名等待阻断。无新增Ready事实或ABI词汇，真实时序与十一根准入继续，5.6不勾选。
  - 临时§260：RawStore四类plan移除4KiB按值页面，保留规范transaction头并复用原Block缓冲区；两Flush/owner提升边界不变。mount object merge改为预检后原journal就地复制，receipt/ref顺序复用临时页。实际C3/C4完整Native栈65344/65376≤65536，LOAD均227页，无新增常驻页；结合§258关闭已知NATIVE-STACK-1，完整wired/五账和真实十一根继续，5.6不勾选。
  - 临时§261：真实C4 RawStore启用四domain/四slot/Ready v5，原Secret scratch精确增加256页；producer绑定ELF尾部/容量/Ready，拒绝Audit模式绕过。操作表改无指针mask消除8项重定位，Ready preimage保持；阶段栈与Ready失败原地Drop修复实际ObjectPut分支，C3/C4完整深度57808/65168。C4 LOAD500页、单root plan565页须进入联合wired准入；§260零slot工件不再作为四slot证明。六项生产变异、完整host与实际ELF门通过，十一根/真实fatal回收继续，5.6不勾选。
  - 临时§262：Native PM按编译期roster同时选择十child/Clock11，kernel Clock分流回到原实际表与machine-facet授权；旧槽/旧代/错误owner拒绝。LaunchAuthority池补齐C4十一槽，原完整预留/超额拒绝/abort-recycle通过；旧七槽缺口发生在整代prepublication预留，尚未StartCommit。实际PM C3/C4深度11392、单root plan72页；kernel原完整栈门通过且整ELF常驻页未增。五项变异与host通过，实际十一根联合资源/信任/运行继续，5.6不勾选。
  - 临时§263：最终manifest在roots生成后统一重验十一份完整profile、Package/Assembler原StartupData与十一份provenance；Package epoch及整表roster必须等于manifest唯一policy。四项新增回归、七项编译成功变异与完整packaging338通过；十一根真实C4 ELF全部通过原形状/重定位/完整栈门。正式producer的fixture信任对账通过，实际完整plan合计1866页/68 mappings，当前1024页先在blueprint准入拒绝，另需MM transport。catalog与签名明确test-only、fixture memory不是物理准入；下一项联合预算与MM自身ELF反馈单独处理，默认整代/HS guard保持关闭，5.6不勾选。
  - 临时§264：C4 physical/MM registry/HS arena统一2048页，VM PTE索引独立4096；真实MM增长40页后plan合计1906，transport109，峰值2015/2048。C4 Thread/idle实际512KiB、call/token496KiB，bootstrap64KiB不变；消除VM初始化整表栈副本。HS父账绑定保留运输页调整，四类reserve仍真实claim。完整host、四项生产变异与全Native/kernel/HS实际栈门通过；页表池保守224/240。fixture信任输入不代签整代准入，真实catalog/memory policy、HS/kernel wired、boot slots/Audit与十一根运行继续，5.6不勾选。
  - 临时§265：对抗复核撤回全局resident ceiling限制；§238既有逐操作metadata预留已先于HS Prepare，补未知Decommit/disjoint Preserve回归。真实268-byte catalog完成原raw回读并与十一SYS工件用同一provenance policy验证，峰值仍2015/2048。当前46对象及slot prefix实际需28860352bytes，下一项统一generation将A/B各改32MiB、整盘96MiB并同步namespace/digest；Audit累计workload、含catalog的正式manifest/typed source/assembly、HS/kernel同源切换及guest门继续，不勾选。
  - 临时§266：原formatter按完整validated BootServiceSet生成实际root数及全部runtime-memory字段，共用handles/rules/DMA/bulk序列化。冻结七根source只改私有符号与文案，exact emitter对账；十一根生成源码实际编译执行并与原完整typed投影/摘要相等，三项变异及packaging340通过。下一项唯一catalog-bearing v5 manifest、46对象/签名raw/HS/SoS联合切换继续；现有bootstrap已独立完成machine摘要绑定，不增kernel catalog owner或handoff ABI，不勾选。
  - 临时§267：原assembler共用对象encoder/verifier，产生并完整回读十一根/十二边/46对象unsigned bundle，实际28856256bytes；每根四对象还须与独立validated profile摘要一致，最后一根签名不得漏验。QEMU原HS实测256MiB仅22个free extent，实际构造输入在第8个kernel resident extent失败；正式harness改512MiB（150 free），保留stage-only门。原HS quota/FrameLedger在保留全部启动租约与六个heap chunk承诺下完成候选floor准入；legacy reservations退出留C7，不混入本批。唯一v5 manifest、正式floor、签名raw及十一根guest继续，不勾选。
  - 临时§268：唯一manifest硬切v5/epoch6/必选catalog，十一根checked source与双roster同源；原HS journal接通，workspace4096/2048/2048、四floor各512。按正式64KiB Native栈重算初始1400/1099/1378页、import81页、导入峰值1459，六heap保守峰值1474/2048；kernel Thread/idle512KiB保持。32MiB双槽/96MiB原子盘含已验证31MiB normal，实际签名kernel回读与原QEMU入口pass。三项变异、完整host及所有实际Native/HS/kernel栈门通过；原RawStore脚本补精确256页staging反例。入口门不代签十一Ready/RecoverOpen/Audit累计与无用户准备，5.6–5.8保持开放。
- [ ] 5.7 同一signed input的stage-only QEMU正常验收：PM-first、十一根真实Ready、CryptoReady、原raw恢复（分别记录离线Open、首次runtime RecoverOpen与同盘重启）、Package catalog结果被assembler实际消费、空库仍无用户与唯一normal准备输入；记录实际镜像/ELF/profile身份、持久盘与消费者证据，不提前声明普通用户执行。
  - Interim §269: PM-first and PM/MM/Audit Ready are observed with exact Native text and saved-frame responses. Fixed the pre-key empty FaultReceive bootstrap cycle; actual guest now returns WouldBlock and MM survives. Block next fails at DmaWindow/OperationDenied. Runtime RecoverOpen, CryptoReady, eleven Ready, assembler preparation and same-disk reboot remain unverified; 5.7 stays unchecked.
  - Interim §270: the sealed-plan resident DMA repair passes host, real-ELF and signed-image checks. The guest now verifies PM/MM/Audit/Block/RNG Ready. PM's Entropy StartCommit next returns DeadlineExceeded; no RawStore/Entropy VU entry or runtime RecoverOpen is observed. The normal namespace stays pristine Open/session 1. Trace the exact StartCommit gate next; 5.7 remains unchecked.
  - Interim §271: preserve whole-root detach validation while removing repeated supervisor hashes and empty-PTE ledger scans. Host/ELF/signed-image gates pass. The guest verifies seven Ready roots and actual persisted RecoverOpen (session 2, unclean 1, anchor 20). Package next fails its launch-authority deadline after RawStore Ready. CryptoReady, eleven Ready, assembler preparation and same-disk restart remain unverified; 5.7 stays unchecked.
  - Interim §272: production semantic Initialize consumes the sealed Bound lease instead of hashing the full bundle per page. `from_bound_lease` binds digest+length; `new` is test-only; plan/image object digests remain. Host rustc harness 10/10 `boot_resident_gateway` tests. Rebuilt HS ELF 813120 bytes SHA256 `f12d9052cd7dcc2be4ec21d0ac7e746cc07225b279d39a62f4cabe7bf6c678cb`, `_start` 123136/131072, 9 stack/assembly tests pass. Launch window and C4 guest unchanged; 5.7 stays unchecked.
  - 临时§273：冻结的§271 live-scan已定位Package拒绝。共同seal在首次StartCommit前（推断212.448s）；到RawStore StartCommit已用25.05s/30s，RecoverOpen再占44.38s guest，Package `now` 281.881s 低于 ceiling 242.448s。Entropy Ready很快；§272 HS哈希在seal前。放宽窗口需epoch 6→7，候选取值90/120/180s，本切不改代码。5.7不勾选。
  - 临时§279（2026-09-15）：按用户裁决实施120s共同启动窗口（`120 * BOOT_MONOTONIC_TICKS_PER_SECOND` = 1_200_000_000 ticks@10MHz），`MACHINE_POLICY_EPOCH` 6→7，使十一根签名profile与machine-policy摘要同步。十一根checked profile source由官方`build-c3-profile-source`从当次十一根ELF重新生成后按生成结果安装（140402 bytes，11处`launch_timeout_ticks: 1200000000`，无残留300000000），非手改；`BOOT_MONOTONIC_TICKS_PER_SECOND`仍为10_000_000。窗口仍只在共同seal取样一次，StartCommit与逐根准入都不刷新，未新增超时机制或per-root刷新；C4首次runtime仍走`last_transaction_offset != 0`的完整RecoverOpen。签名raw由官方`build-c3-raw-image`用既有epoch6-boot测试私钥产出，100663296 bytes SHA256 `3dc4260cc77938dbe65c6fb91921b0783686bcc26a7288634a1fa2964770a142`；kernel ELF 2432056 bytes SHA256 `c52e75f49be12510d92c4fbc71f4e515212401b97418f4534dece5a91dea7af7`，原kernel签名镜像夹具`formal_signed_raw_image_passes_kernel_root_semantics`通过；stage-only QEMU通过原anchor（该harness按既有可写virtio挂载会就地修改镜像，故运行后同一路径SHA256为`e1d3f5e581cdd0ccc6c7d788b450ff9902e68827fd98c5729244ca8f3b9092f7`；签名镜像身份以构建输出为准，重建可逐字节复现`3dc4260c…`）。正式`verify-formal-abi.sh`本次在legacy `sos-kernel`(riscv64gc-unknown-none-elf)构建处以既有E0061中断（`memory_control.rs:1335`八参数 vs `proc.rs:926`七参数，脏基线既有故障，与本切无关，未改`proc.rs`），故上述profile/raw由同一官方CLI按脚本原参数完成；该文件 `rustfmt --check` 的三处告警在改动前就存在（把本切常量改动还原后逐字相同，本切新增行本身干净），未做整体格式化或批量重排。安装后的profile相较2026-09-13旧文件还更新了十一根ELF派生字段（`root_image_plan_digest`/`execution_context_digest`/`root_image_bytes_digest`/`package_revision_digest`）：新签名镜像内嵌今日root字节，不等于§271/§273那份输入。Ready摘要、grant、handle plan与memory policy未变；provenance epoch仍为1、roster与catalog binding未动。Package 7页heap未改尺寸（峰值2015/2048，+2 mapping页仍在2048内），只记录事实。boot-auth与ELF/native_profile current-trust继续推迟。5.7不勾选：stage-only QEMU通过不等于十一根Ready；若120s仍缺十一根Ready，180s是已授权的后续fallback，本切不预先放宽。
  - 临时§280（2026-09-15）：对epoch-7/120s签名输入跑只读硬件断点观察（`target/review-2026-09-15/c4-epoch7-120s-guest/`，观察器只下硬件断点，`debugger_wrote_guest_memory_or_registers=false`，运行在私有COPY上）。跑前逐字节核身份：signed raw 100663296 bytes `3dc4260c…`、kernel 2432056 bytes `c52e75f4…`、HS 813120 bytes `29a1094e…`、firmware 249856 bytes `e176b0bb…`、profile 140402 bytes `4bc62fff…`，另记十一根ELF与text SHA256（`artifact-identities.json`）。Ready摘要从**当前** `machines/qemu-virt-m1-profile.rs` 的 `static ROOTS`（root_role_id 1..11）按pm→assembler顺序读十一处 `ready_contract_digest`，并用同数组十一处`entry_contract`字节串绑定顺序，断言通过；未复用§268 `generation-evidence.json`。根身份用128字节前缀+整段text SHA256唯一匹配（不用重叠layout窗口），十一处text互不相同。deadline gate按当前kernel `llvm-nm`定位 `23recheck_authority_scopeB8_`=0x6e776、断点+0x5a=0x6e7d0，运行中实测该处4字节为 `6376e500`（`bgeu a0,a4`，即scope.deadline vs now），与本切预期一致，故gate**已**插桩（未走“无法定位”分支）。结果：first VU=pm；`ready_order`=`pm, mm, audit, block, rng, entropy`（六根），每根都有精确text身份、Ready handler 命中、同帧saved-frame Success `[0,0,0,0]` 且Ready请求摘要逐字节匹配；`raw-store` 已进VU（text 398030 bytes身份匹配）并完成约60次ecall，但**从未**发出BootRootReady请求，故不Ready；CryptoReady**未观察到**（无`a7==2 && a0==5` deposit），且`empty_fault_receive_would_block_before_entropy_ready=true`。120s窗口**未成为本次约束**：epoch 7，`ceiling`=1535681370 ticks（153.568s），六次gate样本的`now`最高594453990（59.445s），最后一次剩余**94.123s**，全程**无** `LaunchAuthority deadline rejected`；窗口未放宽到180s。终止来自entropy：observer 98.331s 处 `ProcessExitDeclare` args `[2,8,8,0,0,0,0,2]`，即op 2 `ProcessExitDeclare`、status `DeadlineExceeded`(8)、stage `EntropyFailureStage::Wait`(8)，之前有两次entropy Wait返回`[8,0,0,0]`（63.842s、80.691s）。持久盘：运行后copy的C4 normal namespace（lba 133120）与pristine**逐字节相同**，离线仍是 Open / session 1 / clean 0 / unclean 0 / anchor 19 / last_transaction offset 1540096 `RefCompareExchange`，即**首次runtime RecoverOpen未落盘**；整镜像仅1个4K页变化（offset 0x2000，138字节，含magic `SOSCMT1!`），故运行后镜像SHA256为 `e1d3f5e5…`——与§279 stage-only QEMU运行后同一路径的哈希相同，说明该写入是三次运行可复现的启动期提交记录，**不是**RecoverOpen证据。离线完整readback在 `src/main.rs:302: assembler preparation head ref` panic，说明assembler域准备Head不存在；Package/Identity/Credential/assembler四根**从未进入VU**，故Package catalog消费者证据与“唯一normal准备输入”均无法取得。pristine signed raw 运行后仍为 `3dc4260c…`。限制：QEMU guest单调时钟随host墙钟推进，观察器本次停顿约1.1万次（restore 4909 / trap 4909 / event 1333），停顿时间全部计入guest自身deadline，因此entropy那次短deadline的 `DeadlineExceeded` 无法仅凭本轮区分guest侧deadline压力与观察器开销；本轮不据此改kernel/服务、不放宽窗口。未改production kernel/services、未做boot-auth或ELF/`native_profile` current-trust、未碰5.8/5.9。**5.7不勾选**：十一根Ready中仅六根、无CryptoReady、无落盘RecoverOpen、无Package catalog消费、无assembler准备输入、无Identity/Credential空库读取证据。
  - 临时§281（2026-09-15）：对同一epoch-7/120s签名输入跑**轻量**只读硬件断点观察（`target/review-2026-09-15/c4-epoch7-120s-light/`，只下硬件断点、`debugger_wrote_guest_memory_or_registers=false`、跑在raw的私有COPY上、pristine仍为`3dc4260c…`，观察器正常退出gdb exit 0）。轻量=**不**在`formal_trap_entry`(0x25c)与`formal_restore_leaf`(0x460)下断点（§280的4909+4909次停顿正是entropy那次短deadline被放大的来源），也不在StartCommit代价阶段下断点；只在HS入口（一次）、`formal_handle_boot_root_ready`(0xe4776)、deadline gate `0x6e7d0`（+4为拒绝，运行中实测该4字节为`6376e500`）、`formal_handle_process_exit`(0xe2490)/`formal_handle_ordinary_process_exit`(0xee9ba)、boot fault-key install `0xbf47a` 与既有fatal符号处下断点，全程仅**24次**暂停。断点集在运行前由`selfcheck-light.py`用当前kernel的`llvm-nm`逐条核对符号（含五个fatal符号）、用live `machines/qemu-virt-m1-profile.rs`核对十一处digest/entry contract，并断言无armed offset落在trap/restore代码区间、无StartCommit代价阶段（41项检查全通过）；`identity_walk.resolve`的4KiB下探在自检里用真实ELF字节对十一根逐一验证（须先对齐到包含sepc的那一页，否则带页内偏移的sepc永远落不到页对齐的text起点）。Ready身份用两段证据：Ready handler处从保存trap frame读请求（a0=3、a7=2、a5/a6=0，a1–a4拼出32字节request digest，直接指名声称根），用户态返回PC(`sepc+4`)的一次性断点处（此时satp已切回用户表）用128字节前缀+整段text SHA256核身份并读`$a0..$a3`回复；原因是kernel跑在自己的虚拟基址（0x4b685000），handler上下文读不到用户text、用户上下文读不到kernel frame（两次失败尝试留在`attempt1/`、`attempt2/`，后者暴露GDB在自身断点回调内delete会Abort trap 6，改为disable）。结果`ready_order`=`pm, mm, audit, block, rng, entropy, raw-store`（**七根**，§280仅六根），各自命中Ready handler、精确text身份、profile digest与`[0,0,0,0]`回复，且每根satp的ASID为`0xb827+root_role_id`（pm=…b828、mm=…b829、audit=…b82a、block=…b82b、rng=…b82c、raw-store(role 6)=…b82d、entropy(role 7)=…b82e，均与role顺序一致）。CryptoReady**未观察到**：`install_boot_fault_reply_key`断点全程未命中。120s窗口**不是**本次约束：epoch 7未改、声明超时仍1_200_000_000 ticks，8次gate样本`ceiling`=150.935s、`now`最高89.308s（剩余61.627s），全程无`LaunchAuthority deadline rejected`，未放宽到180s。终止来自PM：90.507s `ProcessExitDeclare` args `[2,16,6,0,0,0,0,2]`，即status `KernelStatus::ProviderDead`(16)、stage `PmBootstrapFailureStage::PermitTerminal`(6)，发生在entropy(48.868s)与raw-store(88.440s)Ready之后，即等剩余四根permit时判peer死亡；这与§280那次entropy`DeadlineExceeded`/`EntropyFailureStage::Wait`不同，说明在仅24次停顿下真实终态是PM的permit终局，而非调试器税。持久盘：运行后COPY为`8dfde2df…`，与已跑的no-GDB控制（`target/review-2026-09-15/c4-epoch7-120s-control/`，180s墙钟后SIGTERM，本次**未重跑**）**逐字节相同**；相对pristine共4个4KiB脏页（offset 8192 +138B 启动提交`SOSCMT1`；ns+4096即anchor B +141B；ns+1544192 +1126B；ns+1548288 +469B），anchor A仍Open/gen 19/session 1/clean 0/unclean 0/tx 1540096，anchor B为`RecoveredOpen`/gen 20/session 2/unclean 1/tx 1548288（live anchor B），故runtime RecoverOpen已落盘；raw-store Ready(88.518s)时的盘中快照与终态哈希相同，说明该RecoverOpen在raw-store Ready时即已持久化，且此后未再改盘。未改production kernel/services、未动窗口/epoch/profile/签名raw、未commit。**5.7不勾选**：十一根仅七根Ready、无CryptoReady、package/identity/credential/assembler四根从未Ready，故无空库读取、无唯一normal准备输入、无assembler消费catalog证据；未声明普通用户执行。若package在current-trust上失败属5.3余项，不据此加boot-auth。
  - 临时§282（2026-09-15）：§281止于PM的permit终局、从未说明**失败根**做了什么，本切补上`ReadyFailed`。同一epoch-7/120s签名输入、同一轻量只读硬件断点观察（新目录`target/review-2026-09-15/c4-epoch7-120s-ready-failed/`，私有raw COPY、pristine仍`3dc4260c…`、`debugger_wrote_guest_memory_or_registers=false`、gdb exit 0、全程**28**次暂停；仍**不**在`formal_trap_entry`(0x25c)/`formal_restore_leaf`(0x460)与StartCommit代价阶段下断点，`trap_breakpoint_installed=false`/`restore_breakpoint_installed=false`；自检48项全通过）。新增三个handler `formal_handle_ready_failed`=0xe24e2（按`FormalCurrentRoute`分派的总入口）、`formal_handle_ordinary_ready_failed`=0xeea8e、`formal_handle_pm_ready_failed`=0xeede4；同一请求会先在总入口停、再由被路由的handler停，故按(frame,sepc,status,digest)去重（本次4次命中→2个请求，两次重入都记为`formal_handle_ordinary_ready_failed`）。线格式按实际源码读，不猜：a0=4、a7=2、a1.low32=status、a1.high32=mm_stage（`TrapCall::boot_root_ready_failed`恒传`mm_stage:None`，故本次两处a1.high32=0）、a2..a5=32字节failure_digest、a6=0；**stage不在任何寄存器里**，只在digest内，按各根`<root>_failure_digest(stage,status)=blake3(domain‖stage_le_u32‖status_le_u32)`反解。GDB自带CPython无`blake3`、host无`b3sum`（两处均已实测缺失），故观察器内置纯Python BLAKE3，并用**workspace同一`Cargo.lock`版本blake3 1.8.6**离线编译的独立oracle逐条校验：215条`i%251`向量（0..=200及64/1024/2048/8192等块/块组/树边界）、11个domain字节、38个stage判别值、16192项解码表校验和、690项declared-stage往返、589项未声明stage拒绝全部一致（`validate-blake3.json`失败0）。结果：`ready_order`仍为`pm, mm, audit, block, rng, entropy, raw-store`**七根**；随后**捕获到两次`BootRootReadyFailed`**——(1) **package** stage 4 `Memory`、status 14 `KernelStatus::ResourceExhausted`、digest `c1f88bf2…`、81.575s、satp`0x800080000004b82f`；(2) **identity** stage 4 `Memory`、status 6 `KernelStatus::AbiRevisionMismatch`、digest `1a00f7aa…`、81.621s、satp`0x800090000004b830`。两处digest都在本机独立重算逐字节相同，且对11根×stage 1..64×status 0..22全扫**各自唯一命中**。`Stage::Memory`=各根的`acquire_raw_window(owner)`，即MM `AcquireBulkBufferWindow`取窗口，**不是**Catalog，故本切未触及5.3 current-trust余项、也未加boot-auth；identity那次6经`kernel_call_failure_status`也可能是non-canonical回复（`UnknownKernelStatus`/`NonCanonicalSuccess`/`NonCanonicalFailure`均映射为6），本切不区分。随后81.659s PM在`formal_handle_process_exit`声明`[2,16,6,0,0,0,0,2]`=`ProviderDead`(16)+`PmBootstrapFailureStage::PermitTerminal`(6)，即两次根失败后PM判peer死亡，与§281同一终态但提前到81.659s。120s窗口再次**不是**约束：epoch 7未改、声明超时仍1_200_000_000 ticks、8次gate样本`ceiling`=141.732s、`now`最高80.552s（剩余61.180s），全程无`LaunchAuthority deadline rejected`，未放宽到180s；gate 4字节实测`6376e500`。CryptoReady仍未观察到（fault-key install命中0次）。持久盘：COPY为`8dfde2df…`，与§281那次及已跑的no-GDB控制**逐字节相同**（4个4KiB脏页；anchor A仍Open/gen 19/session 1，anchor B为`RecoveredOpen`/gen 20/session 2/unclean 1/tx 1548288），raw-store Ready(79.747s)时刻的盘中快照哈希即为终态哈希，说明两次额外ReadyFailed停顿未扰动落盘。修正§281一处**读数**（非结论）：`satp`低16位是根页表PPN的低半，ASID在59:44；本次七根+两根失败的ASID恰为1..9、PPN低16位恰为`0xb827+role_id`，两者都随role递增，故§281“ASID随role”的**结论**在正确字段上成立。未改production kernel/services、未动窗口/epoch/profile/签名raw、未重跑180s控制、未commit。**5.7不勾选**：Ready仍只有七根、无CryptoReady、package/identity/credential/assembler四根从未Ready，故无空库读取、无唯一normal准备输入、无assembler消费catalog证据；新事实只把“四根为何不Ready”从“PM看到终局permit”推进到“package与identity在MM取窗口处各自ReadyFailed”。
  - 临时§283（2026-09-15）：§282只证明package/identity在`Stage::Memory`（即各根`acquire_raw_window`→MM `AcquireBulkBufferWindow`）各自ReadyFailed，**说不出是MM哪一条分支**；本切不再改任何production代码，只在§282观察器上加**两个**观测点，把MM那次回复本身记下来。证据目录`target/review-2026-09-15/c4-epoch7-120s-mm-window/`，仍跑pristine `3dc4260c…`的私有COPY、三次运行后pristine逐字节不变、硬件断点only、`debugger_wrote_guest_memory_or_registers=false`、未在`formal_trap_entry`/`formal_restore_leaf`与StartCommit代价阶段下断点（`trap_breakpoint_installed=false`/`restore_breakpoint_installed=false`）、未改窗口/epoch/profile/签名raw、未重跑180s控制、未commit。新增点：(1) kernel `publish_bulk_buffer_window`=0xff9da（按**当前**kernel `llvm-nm`重新定位，未沿用§282读数），(2) MM Native `TrapCall::reply_commit`=`mm_text_base+0x130fe`（`mm_text_base`由本run在MM自己Ready回复处经整段text身份解出，MM Ready后才arm）。**刻意不arm** `formal_handle_ordinary_invoke_start`/`_close`：它们对全启动每个ordinary IPC都停，正是§280付出4909次trap停的税。自检60项全通过：kernel/MM符号逐条重定位、`commit_system_memory_reply`区间末端恰为下一个函数符号`park_initialization_pending`=0x104de、该区间反汇编**确有**1处`jalr→reply_commit`（callsite 0x102ac）、`reply_commit`反汇编里`mv s3,a3`后紧跟`ld a1,0x0(s3)`/`ld a2,0x8(s3)`（即a3是指向2字数组的指针）、callsite前有`addi a0,sp,0xc8`、MM可执行LOAD唯一且vaddr=0/filesz=122948=text_bytes、未arm per-IPC点、`MmSystemMemoryProviderStatus`与两个operation id均由live源码解析比对。**参数映射按反汇编读，不按Rust签名猜**：`reply_commit`返回`Result<TrapCall,KernelStatus>`是间接返回，a0是隐藏返回槽，故a1=reply句柄、a2=**provider status**、a3=指向`[u64;2]` inline words的指针（window回复即`[gva,length]`）、a4=descriptor、a5=attachment数；第1次运行曾按签名误读a1，得`0x0N000005`这种RawHandle形状，故本切把该映射做成自检断言。结果（第2、3次运行，两者数字一致）：`ready_order`仍为`pm, mm, audit, block, rng, entropy, raw-store`**七根**，两次`BootRootReadyFailed`digest逐字节仍为`c1f88bf2…`(package)/`1a00f7aa…`(identity)，PM仍在`formal_handle_process_exit`声明`[2,16,6,0,0,0,0,2]`（第3次：package 86.584s、identity 86.630s、PM 86.668s）。**MM回复事实**：raw-store Ready前共**7**次`Success`（2次无attachment的Reserve形`[reservation,gva]`＋5次带attachment的window形，length依次8192/8192/4096/4096/4096），raw-store Ready之后**恰好两次**`Failed(CapacityExceeded)`（provider status **5**，gva=length=0、attachment=0），每次都在其**前5–10ms**先有一次kernel `publish_bulk_buffer_window`（op 6）入口——即“kernel op先被调用、随后MM提交CapacityExceeded”。第3次运行把该op的**返回**也记下来了：3次成功的返回寄存器为`a1=0x4c0a5c78`（指针形）`a2=0xffffffffffff0001`，而两次失败的返回为**`a1=14`**（`a2=1,a3=1`，`a0=6672`恒定）；14正是`KernelStatus::ResourceExhausted`，而`publish_bulk_buffer_window`源码在`Err(status)`时构造`TrapResultWords{[status,0,0,0]}`，其inner路径里对本流程唯一返回`ResourceExhausted`的闸门是`objects.buffer_available()==0`（相邻闸门返回`HandleTableFull`=13），MM的`recoverable_memory_control_status`又把`ResourceExhausted|HandleTableFull`映射为`CapacityExceeded`，与观测到的5一致。即**本切把“MM哪条分支”钉到了kernel侧Buffer对象池无空槽**：`PRODUCTION_BUFFERS = PRODUCTION_PROCESS_SLOTS(14)×2 = 28`，`BufferAuthority::available()`数的是`BufferSlot::Vacant`（活占用，不是历史计数），而此时可观测到的window Buffer只有5个；**剩下23个槽被谁占着本切不判定**（不提出修复，本切不写production patch）。归属：MM是provider，回复时`satp`是MM自己的label 47145，故按启动顺序＋声明顺序归属——第1次回复归package，与package自身`Failed(Pending|CapacityExceeded)→ResourceExhausted`(14)一致；第2次归identity，但identity报的是`AbiRevisionMismatch`(6)，而`Failed(5)`按identity源码只会映射成14，故identity的6**不是**MM这次provider status，它出自identity自己的invocation路径（`NonCanonicalSuccess`那一族），本切不区分是哪一条。120s窗口再次**不是**约束：epoch 7未改、`ceiling`=141.869s、8次gate样本最后剩**56.433s**、无`LaunchAuthority deadline rejected`、gate 4字节实测`6376e500`，未放宽到180s；CryptoReady仍未观察到（fault-key install命中0次）。持久盘：终态`8dfde2df…`与§281/§282及已跑的no-GDB控制**逐字节相同**（anchor B=`RecoveredOpen`/gen 20/session 2/unclean 1/tx 1548288，anchor A仍`Open`/gen 19），raw-store Ready时刻的盘中快照哈希**即**终态哈希。限制：第1次运行**未复现**§282——raw-store自己先ReadyFailed（stage 8 `ReservedPrefixRead`、status 14、62.649s），该路径是`retry_bootstrap_request`重试耗尽（block读，**不是**MM窗口），无任何`Failed`回复，持久盘停在`e1d3f5e5…`（未落RecoverOpen）；第2、3次在**更多**断点下反而复现§282，故不把这次分叉归为guest内禀，只记事实并注明“观察器停顿会计入guest自身deadline”（§280已证）；另观察器每个目录只写一个`observations.json`，第2次的JSON被第3次覆盖，其数字已逐项写进本条目与decision-review §283，下一切应改为按run tag落盘。
  - 临时§284（2026-09-15）：§283把MM那次`CapacityExceeded`钉到kernel op返回的`a1=14`，随后按源码论证“本流程唯一返回14的闸门是`objects.buffer_available()==0`”——那是**过头论断**：该闸门之后，`now.ticks.checked_add(profile.buffer_deadline_window_ticks).ok_or(ResourceExhausted)`的溢出、`reserve_bulk_buffer`与`project_bulk_layout_reservation`同样可返回14。本切**不改任何production代码**，只在§283观察器上加**两个**硬件断点**实测**这两个占用闸门：kernel `publish_bulk_buffer_window`(0xff9da，size 0x1308)内的`+0x10054e`（`jalr HandleTable::available`(0x10054a)之后的`beqz a0`，即`HandleTableFull`=13那条）与`+0x10055c`（`jalr BufferArena<28,480>::available`(0x100558)之后的`li s0, 0xe`，其下一条`beqz a0`(0x10055e)即`ResourceExhausted`=14那条；两处偏移跑前由`selfcheck-buffer-avail.py`按**当前**kernel `llvm-objdump`重新定位，均在`publish_bulk_buffer_window`符号内，运行时`ra==pc`逐条为真，证明停的是`jalr`**之后**那条而不是`jalr`入口），并钉住其后的`lui/add/ld s6,-0x3f0(a0)/ld s7,0xb8(sp)/add/bltu`：观察器在第二个停点**读取**`[sp+0x1c10]`与`[sp+0xb8]`这两个源操作数，不额外下第三个断点；`BufferArena::available`数`BufferSlot::Vacant`、`memory_control.rs`中`HandleTableFull`守卫**紧邻**在`ResourceExhausted`守卫之上、`PRODUCTION_BUFFERS=PRODUCTION_PROCESS_SLOTS(14)*2=28`均由live源码解析比对（自检69项全通过，0失败）。证据目录`target/review-2026-09-15/c4-epoch7-120s-buffer-avail/`，跑pristine `3dc4260c…`的私有COPY（运行后pristine逐字节不变）、硬件断点only、`debugger_wrote_guest_memory_or_registers=false`、**未**在`formal_trap_entry`/`formal_restore_leaf`与StartCommit代价阶段下断点（`trap_breakpoint_installed=false`/`restore_breakpoint_installed=false`）、未改窗口/epoch/profile/签名raw、未重跑180s控制、未commit，全程**57**次暂停（gdb exit 0）。复现§282/§283：`ready_order`仍七根`pm(24.503s), mm, audit, block, rng, entropy, raw-store(89.971s)`；两次`BootRootReadyFailed`仍为package stage 4 `Memory`/status 14/digest `c1f88bf2…`(91.921s)与identity stage 4 `Memory`/status 6/digest `1a00f7aa…`(91.966s)；MM回复共9次——raw-store Ready前7次`Success`（2次无attachment的reserve形＋5次window形8192/8192/4096/4096/4096），之后**恰好两次**`Failed(CapacityExceeded)`（provider status 5、gva=length=0、无attachment），各在其对应publish入口后1–2ms；PM仍在`formal_handle_process_exit`声明`[2,16,6,0,0,0,0,2]`=`ProviderDead`(16)+`PermitTerminal`(6)，92.002s。**实测到的空洞数**（5次publish两处都停到，无未绑定/无`publish-0`）：publish-1 @42.334s `handle_available=23`/`buffer_available=25`（占用3/28）→op返回`a1=0x4c0a5c78`(1275930360，指针形，`a2=0xffffffffffff0001`)；publish-2 @42.388s 22/24（占用4）；publish-3 @42.549s 21/22（占用6）；**publish-4 @91.840s 20/`21`**与**publish-5 @91.872s 20/`21`**（占用7/28）→这两条op返回均为`a1=14`（`a0=6672`恒定）。即失败那两次`buffer_available`**不是0**（14那条`beqz`未被选中）、`handle_available`也不是0（13那条未被选中）、`add/bltu`操作数不溢出（`buffer_deadline_window_ticks`读得9223372036854775807=i64::MAX，与profile `MachineBulkBufferWindowProfile`同值；`now+window`不回绕）。按本切预设判读表，14只能出自**这两个闸门之后**的分支（`reserve_bulk_buffer`/`project_bulk_layout_reservation`或更后），故§283“唯一闸门”论断被**实测否证**：本切**不**声称pool-full、不提production修复（含“提高`PRODUCTION_BUFFERS`”——本切只报数：28槽中21空、7占用，与MM已发布的7个Buffer（2 reserve形+5 window形）自洽，两次失败之间无泄漏，21→21）。120s窗口仍**不是**约束：epoch 7未改、`ceiling`=142.691047s、8次gate样本`now`最高90.841s（剩51.850s）、全程无`LaunchAuthority deadline rejected`、未放宽到180s；CryptoReady仍未观察到（fault-key install命中0次）。持久盘：终态`8dfde2df…`与§281/§282/§283及已跑的no-GDB控制**逐字节相同**（anchor B=`RecoveredOpen`/gen 20/session 2/unclean 1/tx 1548288；4个4KiB脏页），raw-store Ready(90.045s)时刻的盘中快照哈希**即**终态哈希。残余：identity的6仍未解释（仍非MM该次provider status）；本切`beqz`是否选中系由所读`$a0`推得（该分支恰好只测`a0`，反汇编已钉），deadline不溢出来自**读取**的两个源操作数而非第三个断点；回复的请求者归属仍按启动顺序。180s未使用、5.3/5.8/5.9未动、未commit。**5.7不勾选**：Ready仍只有七根、无CryptoReady、package/identity/credential/assembler四根从未Ready，无空库读取、无唯一normal准备输入、无assembler消费catalog证据。
  - 临时§285（2026-09-15）：§284只把失败的两次bulk publish收窄到“两个占用闸门**之后**”（`reserve_bulk_buffer`/`project_bulk_layout_reservation`或更后），说不出是哪一次调用返回的14。本切**不改任何production代码**，只在§284观察器上加**四个**硬件断点，停在两个闸门之后那四次调用的 **Result检查指令**上（不是`jalr`入口）：`+0x10064a`（`jalr BulkBufferBinding::from_mm_authority`(0x10063c)后的`beq s1, s4`，tag 2=Err）、`+0x1006a0`（`jalr FaultDispatchAuthority::preflight_custody_latent_view_install`(0x100694)后同形）、`+0x1006ea`（`jalr BufferArena::reserve_bulk`(0x1006de)后的`beqz s1`，tag 0=Err，且0x100998会把status 18 `AlreadyCompleted`改道）、`+0x1007ac`（`jalr StartCommitAuthority::project_bulk_layout_reservation`(0x1007a2)后的`bne a0, a1=2`，tag 2=Err）。四处偏移跑前由`selfcheck-later-gate.py`按**当前**kernel `llvm-objdump`重新定位（kernel仍`c52e75f4…`），四处都在`publish_bulk_buffer_window`符号(0xff9da, size 0x1308)内，自检79项全通过0失败（含四个Result各自的“前一条是哪个`jalr`、中间两次`ld/lw`/`lhu/lw`”、四个offset与trap/restore/StartCommit/占用断点集互斥、`KernelStatus`表由live `kernel_abi.rs`解析比对、`reserve_bulk`/`project_bulk_layout_reservation`/`preflight_...`的`ResourceExhausted`分支在live源码里确在）；§284的两个占用断点**保留为对照**（仍读`jalr`之后的`$a0`）。证据目录`target/review-2026-09-15/c4-epoch7-120s-later-gate/`（新目录，未动§284及更早证据），跑pristine `3dc4260c…`的私有COPY且运行后pristine逐字节不变、硬件断点only、`debugger_wrote_guest_memory_or_registers=false`、未在`formal_trap_entry`/`formal_restore_leaf`与StartCommit代价阶段下断点（`trap_breakpoint_installed=false`/`restore_breakpoint_installed=false`）、未改窗口/epoch/profile/签名raw、未重跑180s控制、未commit；第3次运行gdb exit 0、**75**次暂停。**结果**（`observations-later-gate-third.json`）：5次publish，前3次四个site全命中且全为Ok（tag依次1/1/6/1，op返回`a1=1275930360`指针形）；**第4、5次（op返回均为`a1=14`）**：`from_mm_authority` tag=1(Ok)，**`preflight_view` tag=2(Err)、status=14=`ResourceExhausted`**，而`reserve_bulk`与`project_bulk`**从未到达**（`sites_not_reached`记下，不记作Ok）——即失败的两次是`FaultDispatchAuthority::preflight_custody_latent_view_install`返回14，代码在`+0x1006a0`即跳`common_err`(0xffb12)，根本没走到`reserve_bulk`，故“Buffer池无空槽”与本流程的14**无关**（§284已实测21空，本切更前一步）。该函数委托的`preflight_view_install`在live源码里恰有两条`ResourceExhausted`：`slot.next_epoch == u32::MAX`与无空`views`槽（`slot.views.iter().position(|item| item.is_none())`为None）；**本切不再往下声称是哪一条**（需另一次测量）。读数独立性：每次停点的`pc`就是armed地址、`ra`是那次`jalr`的返回地址（`armed_address_is_pc`全true），且寄存器值与该Result隐藏返回槽的4个字逐位相符（`tag_matches_slot`/`status_matches_slot_u32`均true），即status读在Result检查指令而非`jalr`入口。复现§282/§283/§284：`ready_order`七根`pm, mm, audit, block, rng, entropy, raw-store`；MM回复共10次（`Success`8次＝2次无attachment＋6次window形，随后**恰好两次**`Failed(CapacityExceeded)`，各在对应publish后4–6ms）；两次`BootRootReadyFailed`digest仍为package stage 4 `Memory`/status 14/`c1f88bf2…`(98.054s)与identity stage 4 `Memory`/status 6/`1a00f7aa…`(98.102s)；PM仍声明`[2,16,6,0,0,0,0,2]`=`ProviderDead`+`PermitTerminal`(98.144s)。占用对照读数：23/25、22/24、**20/23**、**19/22**、**19/22**（倒数两对与§284的20/21差一格，因本 run 的MM多提交了一次带attachment的window回复：6次对§284的5次；仍是活占用、且`buffer_available`离0更远，`add/bltu`不溢出）。120s仍**不是**约束（8次gate样本，最后剩47.276s，无`LaunchAuthority deadline rejected`）；CryptoReady仍未观察到（fault-key install命中0次）。持久盘：终态`8dfde2df…`与§281/§282/§283/§284及no-GDB控制**逐字节相同**（anchor B=`RecoveredOpen`/gen 20/session 2/unclean 1；4个4KiB脏页），raw-store Ready时刻快照哈希**即**终态哈希。**残余/限制**：本切第1、2次运行**未复现**——raw-store自己先ReadyFailed（stage 8 `ReservedPrefixRead`、status 14、digest `8041283b…`，75.791s/53.125s），持久盘停在`e1d3f5e5…`（未落RecoverOpen），与§283第1次同一分叉；两次证据按run tag保留（`observations-later-gate-first/second.json`，§283记录的“每目录只留一个observations.json”已改为按run tag落盘），观察器在三次运行间未改（仅在`LATER_GATE_OCCUPANCY=0`时可丢占用对照，本切三次都保留），分叉按事实记录、不归为guest内禀（§280：观察器停顿计入guest自身deadline）。identity的6仍未解释，180s未使用、5.3/5.8/5.9未动、未commit，**未**提production修复（含提高`PRODUCTION_BUFFERS`）。**5.7不勾选**：Ready仍只有七根、无CryptoReady、package/identity/credential/assembler四根从未Ready，无空库读取、无唯一normal准备输入、无assembler消费catalog证据。
  - 临时§286（2026-09-15）：§285把两次失败bulk publish钉到`FaultDispatchAuthority::preflight_custody_latent_view_install`返回14（`+0x1006a0`处tag=2/status=14，`reserve_bulk`/`project_bulk`为`not_reached`），但该函数只做形状检查就委托`preflight_view_install::<true>`，后者体内两条`ResourceExhausted`（`if slot.next_epoch == u32::MAX`、`let Some(index) = slot.views.iter().position(|item| item.is_none()) else`）**哪一条**未测。本切**不改任何production代码**，在§285观察器（四个Result检查点保留为对照）上加**两个**硬件断点，停在两条分支自己的指令上：`+0xa684e`（`lw s7, 0x508(s9)`＋`li a1, -1`之后的`beq s7, a1, 0xa68e0`，epoch穷尽分支；断点停在指令**执行前**，故`taken`由所读`s7==a1`推得、`s7`原文记录）与`+0xa6a08`（八个`0x80`步长`ld …, N(s9)`槽位扫描(0x0…0x380)全非空后才到的`li a1, 0xe`，其前`bne a1, a0, 0xa6a08`即跳向它的分支）。两处都在唯一的`<true>`单态符号`…preflight_view_installKb1_EB8_`（0xa6762，size 0x2b2）内，偏移跑前由`selfcheck-view-arm.py`按**当前**kernel `llvm-objdump`重新定位，自检**96**项全通过0失败（含：epoch分支前两条指令与分支目标`0xa68e0`的`li a1, 0xe`→共用Err块（`sd` tag 2/w`sw` status from a1）；views-full八条槽位`ld`逐条给出且逐条有`bne/beq`判别，唯一跳向armed地址的是`0xa6a08-8`的`bne`，其前8字节内无`jalr`，扫描起点`0xa68f4`即`0xa68f0`那条`jalr memcpy`的返回地址；live源码`preflight_view_install`体内恰2条`ResourceExhausted`、`validate_new_view`体内0条、`MAX_LAYOUT_MAPPINGS: usize = 8`与`views: [Option<KernelMappingView>; VIEWS]`；两armed偏移与trap/restore/StartCommit/其余断点集互斥）。**§284的两个占用断点本切丢弃**（`occupancy_control_breakpoints_kept=false`、`publish_availability_armed=[]`；其读数§284/§285已在本kernel上记过），其余同§285：未在`formal_trap_entry`/`formal_restore_leaf`与StartCommit代价阶段下断点、硬件断点only、`debugger_wrote_guest_memory_or_registers=false`、跑pristine `3dc4260c…`的私有COPY（运行后pristine逐字节不变）、未改窗口/epoch/profile/签名raw、未重跑180s控制、未commit；跑前`sha256-artifacts.json`核16项输入（kernel仍`c52e75f4…`、HS`29a1094e…`、firmware`e176b0bb…`、profile`4bc62fff…`、十一根Native ELF）全部匹配。证据目录`target/review-2026-09-15/c4-epoch7-120s-view-arm/`（新目录，未动§285及更早证据）。**结果**（`observations-view-arm-second.json`，gdb exit 0、**70**次暂停）：第1次运行**未复现**（raw-store自己先ReadyFailed stage 8 `ReservedPrefixRead`/14/digest `8041283b…`@51.522s，只有3次publish且全Ok，盘停在`e1d3f5e5…`；按run tag保留，与§283/§285第1次同一分叉），第2次复现：七根`pm, mm, audit, block, rng, entropy, raw-store`；package `Memory`/14/`c1f88bf2…`(91.880s)、identity `Memory`/6/`1a00f7aa…`(91.928s)、PM声明`[2,16,6,0,0,0,0,2]`(91.970s)；5次publish中第4、5次op返回`a1=14`，对照与§285一致（`from_mm_authority` tag=1 Ok、**`preflight_view` tag=2/status=14**、`reserve_bulk`/`project_bulk`记`not_reached`）；**两次失败都命中`views_full`**：epoch分支也停到但`s7=9`（`next_epoch=9`，**非**`u32::MAX`，分支**未**取），随后`views_full`停点读到八个槽位字**无一是空判别值2**（`vacant_slots_at_stop=[]`；epoch停点处也已`all_slots_occupied_at_stop=true`），其`ra=0x4b72b8f4`=`kernel base 0x4b685000 + 0xa68f4`（扫描内`memcpy`返回地址，**不是**`jalr`入口），epoch停点`ra=0x4b73f066`=`base+0xba066`（custody包装函数`jalr`的返回地址，证明停的是publish op那一次调用）——即**14出自`slot.views`无空槽那条**（`MAX_LAYOUT_MAPPINGS = 8`，`crates/sos-kernel/src/lifecycle.rs`），`next_epoch`耗尽**不是**原因。本切**不提**提高`MAX_LAYOUT_MAPPINGS`等任何production修复。120s仍**不是**约束（epoch 7、声明1_200_000_000 ticks@10MHz、ceiling 143.355814s、8次gate样本最后剩**52.642s**、无`LaunchAuthority deadline rejected`）；持久盘终态`8dfde2df…`与§281–§285及控制逐字节相同（anchor B=`RecoveredOpen`/gen 20/session 2/unclean 1、4个4KiB脏页），raw-store Ready(89.865s)快照哈希**即**终态哈希；MM回复本run共9次（7次`Success`＝2次无attachment＋5次window形8192/8192/4096/4096/4096，随后**恰好两次**`Failed(CapacityExceeded)`，91.793s/91.832s，各在对应publish后5–6ms）。**残余**：identity的6仍未解释；CryptoReady未观察（boot fault-key install停点**0**次，不声称）；180s未使用；5.3/5.8/5.9未动；未commit。**5.7不勾选**：Ready仍只有七根、无CryptoReady、package/identity/credential/assembler四根从未Ready，无空库读取、无唯一normal准备输入、无assembler消费catalog证据。
  - 临时§287（2026-09-15）：§286实测两次失败bulk publish出自`preflight_view_install::<true>`的**views-full**那条（`MAX_LAYOUT_MAPPINGS = 8`），但它只把`$s9`读成**一个数**，并据此写下“同一次run内该数组随publish 1→5被填满（1-2次空槽6,7、第3次空槽7、第4/5次无空槽）”。本切**收回该填满序列**：`$s9`**不是**一个数组，§286的views-full结论对失败槽仍然成立，但publish分组只能按`$s9`。本切**不改任何production代码**，在§286观察器（两arm断点、四个§285 Result检查点、publish入口/返回、Ready/ReadyFailed、fault-key install、deadline gate、fatal、MM `reply_commit`全部保留；§284两个占用断点仍**丢弃**`occupancy_control_breakpoints_kept=false`/`publish_availability_armed=[]`）上**不新增任何断点**，只在**既有的**两个arm停点上多读：`$s9`处八个view记录**逐个16个u64小端字**（每条记录一次`read_memory`读满0x80字节再切片，8次往返而非每条16次），加槽头u32（`$s9+0x408/0x40c/0x410/0x4f8/0x4fc/0x500/0x504/0x508/0x50c`，按一次0x108字节span读），加`$s9`相对publish-1的差与以0x510为单位的槽数，加`satp_ppn_low16`；全部是停在该次扫描内的`memory()`读，`trap_breakpoint_installed=false`/`restore_breakpoint_installed=false`/`debugger_wrote_guest_memory_or_registers=false`。armed偏移集与§286**逐位相同**（21个），`selfcheck-view-slots.py`按**当前**kernel重新定位两处arm（自检**101**项0失败，含本切5项：16字/记录且按0x80步长、原始字与字段判读并排保存、未超出§286断点集、占用断点仍弃、未装invoke-start/close）。**brief里的字段假设实测失败并照实记录**：假设的mapping=word1、epoch=word2低u32、base=word3、size=word4——实测每条occupied记录的word1与word3恒为`1`、word4是跟随word2的小整数，按该假设失败槽每个view的base会是`1`/size会是`4`；观察器把假设与16个原始字**并排**落盘，故无需重跑即可修正。原始字支持的读法：word0=`Option`判别值（1=Some/2=None，扫描自身就按此比较）、word5=`MappingId`、word6=`base`、word7=`size`；word2（4/5/6）**不命名**；槽头`+0x508`=`next_epoch`（由epoch arm的`lw s7, 0x508(s9)`钉住），`+0x500`等于该槽**初始区间id**记录数（6/6/8，且在槽`0x4b961180`加装一条runtime view后仍为6而occupied由6→7），形状同live声明的`initial_view_count`；`+0x408`在三槽上读作`3/4/5`，`+0x40c=1`、`+0x410=4`三槽相同。证据目录`target/review-2026-09-15/c4-epoch7-120s-view-slots/`（新目录，未动§286及更早证据），跑pristine `3dc4260c…`的私有COPY（两次运行后pristine均逐字节不变）、未改窗口/epoch/profile/签名raw、未重跑180s控制、未commit；跑前`sha256-artifacts.json`核16项输入（kernel仍`c52e75f4…`、HS`29a1094e…`、firmware`e176b0bb…`、profile`4bc62fff…`、十一根Native ELF）全部匹配。**结果**（`observations-view-slots-second.json`，gdb exit 0、**71**次暂停）：第1次运行**未复现**（raw-store自己先ReadyFailed status 8 `DeadlineExceeded`/digest `b8bf5a1e…`@88.797s，六根Ready、只有3次publish且全Ok、`views_full`未命中；按run tag保留，与§283/§285/§286第1次同一分叉），第2次复现：七根`pm, mm, audit, block, rng, entropy, raw-store`（raw-store Ready 93.679s，其快照93.754s）；package `Memory`/14/`c1f88bf2…`(95.812s)、identity `Memory`/6/`1a00f7aa…`(95.863s)、PM声明`[2,16,6,0,0,0,0,2]`(95.903s)；5次publish中第4、5次op返回`a1=14`，对照与§285一致（`from_mm_authority` tag=1、**`preflight_view` tag=2/status=14**、`reserve_bulk`/`project_bulk`记`not_reached`）；MM回复9次（7次`Success`＝2次无attachment＋5次window形8192/8192/4096/4096/4096，随后**恰好两次**`Failed(CapacityExceeded)`gva=length=0，95.714s/95.758s，各在其publish后19/20ms）。**三个`$s9`**（`view-slot-reading-second.json`，按`$s9`分组、绝不按tag顺序）：`0x4b961180`（publish-1/3）、`0x4b961690`（publish-2）、`0x4b961ba0`（publish-4/5），相邻差0x510与2×0x510，即**三个连续`AddressSpaceFaultSlot`**；每次停点`satp_ppn_low16=47145`（MM在执行publish op，`satp`分不出目标AS）。**失败槽`0x4b961ba0`八个view**（word0判别值/word5 mapping/word6 base/word7 size）：rec0 `0x1b`/`0xa2ea6000`/`0x62000`、rec1 `0x1c`/`0xa2f08000`/`0x1000`、rec2 `0x1d`/`0xa2f09000`/`0x65000`、rec3 `0x1e`/`0xa2f6e000`/`0x1000`、rec4 `0x1f`/`0xa2f6f000`/`0x1000`、rec5 `0x20`/`0xa2f70000`/`0x12a000`、rec6 `0x21`/`0xb219c000`/`0x1000`、rec7 `0x22`/`0x870d1000`/`0x10000`——**8/8全occupied**，其中**4条恰为4096字节**（`0x1000`，即本run MM window回复与profile两处`MachineBulkBufferWindowProfile`（`page_count: 1`）的尺寸），槽头`+0x500=8`、`+0x508`（`next_epoch`）`=9`、`+0x408=5`。**占用者的时限由id区间给出**：三槽记录id连续小值`0xf..0x14`/`0x15..0x1a`/`0x1b..0x22`，而**本run自己**成功publish（第3次）装进槽`0x4b961180` rec6的那条view为`0x100000002`（高位区间，base `0xb5fa9000`/size `0x1000`）；故失败槽那八条（含四条页大小）都装于本run publish-4到达**之前**（publish-1..3压根没扫过该base），其`+0x500=8`即整张表，live声明`is_boot_wired_view`＋“occupied initial prefix is never removed by runtime mutations”（`crates/sos-kernel/src/fault.rs`）解释了为何runtime安装在此必失败。epoch arm仍**不是**原因：两次失败停点`s7=9`（`next_epoch=9`≠`u32::MAX`，分支未取），随后`views_full`读到八个字非空；对照：同一publish的`views_full`与`epoch_exhausted`两次停点八条记录**逐字相同**（`records_identical=true`，两次失败各0条差异）；停点来源未变（epoch停点`ra=0x4b73f066=base+0xba066`＝custody包装`jalr`返回；`views_full`停点`ra=0x4b72b8f4=base+0xa68f4`＝扫描内`memcpy`返回），即views dump是`$s9`处`memory()`读而非`jalr`入口。**三个`$s9`只答到“三个不同AS”**：各base装载的view集不同，`satp`分不出，唯一可见的每槽判别值`+0x408=3/4/5`；profile里两处bulk window声明`owner_mapping_index: 3`与`4`，是该字的**候选**读法而非结论——本run没有任何观测把槽接到具名root。120s仍**不是**约束（epoch 7、声明1_200_000_000 ticks@10MHz、ceiling 144.963755s、8次gate样本最后剩**50.367s**、无`LaunchAuthority deadline rejected`）；`RecoverOpen`持久盘态哈希`8dfde2df…`与§281–§286及已跑no-GDB控制**逐字节相同**（anchor B=`RecoveredOpen`/gen 20/session 2/unclean 1、4个4KiB脏页），raw-store Ready(93.754s)快照哈希**即**终态哈希。**残余**：identity的6仍未解释；三槽所属root未定（`+0x408`与`owner_mapping_index 3/4`只是候选，本run无任何观测把槽接到具名root）；view记录里word2未命名、`+0x500`读法由初始区间id计数支撑而非符号；CryptoReady仍未观察且不声称（本run fault-key install停点**1**次、其`user_pc`**未解析到任何root**（`fault_key_install_identity_unresolved=true`、root/text_sha256均null）、reply **0**次，即有一次entry也无从声称）；180s未使用；5.3/5.8/5.9未动；未commit；**未**提任何production修复——两个上限**照引不改**：`MAX_LAYOUT_MAPPINGS: usize = 8`（`crates/sos-kernel/src/lifecycle.rs:1775`，即本切dump的那八个记录的数组界）与`MAX_ROOT_IMAGE_MAPPINGS: usize = 8`（`crates/shared/src/boot_root.rs:29`），尤其**不**提提高二者；也**不**声称pool-full（Buffer池读数属§284）。**5.7不勾选**：Ready仍只有七根、无CryptoReady、package/identity/credential/assembler四根从未Ready，无空库读取、无唯一normal准备输入、无assembler消费catalog证据。
  - 临时§288（2026-09-15）：§287把失败槽钉成`s9=0x4b961ba0`、8/8 boot mapping、`+0x408=5`，但未点名root。本切**不再跑QEMU**、**不改任何production代码**，用§287 run-2 的原始 word6/word7 对照当前签名输入的 Native ELF `PT_LOAD`（`llvm-readelf -l`，ELF 身份仍是 `artifact-identities.json` 的 `scriptos-raw-store` `b6d618d8…` / 398030 text）。失败槽 rec0–5 的 size 与 raw-store 六条 LOAD 页对齐 MemSiz **逐项相同**，且 rec0–5 的 base 在 guest 里首尾相接，差值等于这些页对齐尺寸：`0x62000`（LOAD0 `R E` 0x0612ce→98页）、`0x1000`（LOAD1 `R`）、`0x65000`（LOAD2 `.data/.bss` 0x064ad8→101页）、`0x1000`（`.scriptos.raw_store.read`）、`0x1000`（`.scriptos.raw_store.write`）、`0x12a000`（`.scriptos.raw_store.scratch`=scratch 起点到 staging 终点，含 `C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT=256` 页 payload）。rec6 `0x1000`、rec7 `0x10000` 是 plan 追加的 startup 与 64KiB stack（`c3_profile` `stack_bytes: 64*1024`）。对照：publish-1/3 槽 `+0x408=3` 的 rec0 size `0xc000` 等于 `scriptos-block` LOAD0 页对齐（0xb662→12页）；publish-2 槽 `+0x408=4` 的 rec0 size `0xa000` 等于 `scriptos-rng` LOAD0 页对齐（0x98d0→10页）。`C3_BLOCK_DRIVER_ROOT_INDEX=3`、`C3_RNG_DRIVER_ROOT_INDEX=4`、`C3_RAW_STORE_ROOT_INDEX=5` 与三槽 `+0x408` 一致。`preflight_view_install` 先 `validate_new_view` 再找空槽：失败返回的是 views-full 的 14 而不是 overlap 的 InvalidDescriptor，故这次 custody latent view **不是**那八条 boot 区间的别名，而是第 9 条新区间。raw-store `mapping_count=8`=`MAX_ROOT_IMAGE_MAPPINGS`=`MAX_LAYOUT_MAPPINGS`，boot-wired prefix 永不摘，所以 Package/Identity 对 raw-store provider AS 的 `AcquireBulkBufferWindow` 在当前常数下必失败。本切**不实施**修复，把取舍交给架构决策（见 decision-review §288）。5.7 仍 `[ ]`。
  - 临时§289（2026-09-15）：Identity `Memory`/6 用§287 run-2 已有 MM 回复 + Identity 源码钉，**不再跑 QEMU、不改 production**。`fail(Stage::Memory, kernel_call_failure_status(error))` 只来自 `acquire_raw_window`。canonical `Failed(CapacityExceeded)` 在 `identity_runtime.rs` 映射为 `Kernel(ResourceExhausted)=14`（与 Package 同形；Package 实测走了这条，digest `c1f88bf2…`）。`kernel_call_failure_status` 把 `NonCanonicalSuccess` 收成 `AbiRevisionMismatch=6`。guest：两次 MM `Failed(CapacityExceeded)` `gva=length=0` `attachment=0`（95.714s / 95.758s），观察器都标成 package（当时 `ready_failed_roots_so_far=[]`）；Package **不**对 CapacityExceeded 重试（只对 Pending），故第二次 Failed 是 Identity 自己的 acquire。随后 Package ReadyFailed 14 @95.825s，**夹在** Identity 的 MM Failed 与 Identity ReadyFailed 6 @95.875s 之间。因此 Identity **没有**走完 `close Ok` + `decode Failed(CapacityExceeded)`（那条必是 14）。剩下只在 `take_terminal` 之后、`decode` 之前能把已提交的 Failed 变成 6 的臂：`close.is_err()` 无条件返回 `NonCanonicalSuccess`（host 测试 `mm_pending_retries_same_request_and_deadline_but_close_failure_prevents_retry` 已钉；任意 Kernel close 错，含 StaleHandle，都会吞掉信封），或 `take_terminal`/`decode` 的 NonCanonical 形（wait 多 bit、take_result 形、信封 well-formed）。超时那条是 8 不是 6（close 成功时）。本切不声称是 close 还是 take_result。Identity 的 6 可能是 Package 14 之后的连带，不是第二份独立 views-full。`MAX_LAYOUT_MAPPINGS` 仍待拍板。5.7 仍 `[ ]`。
  - 临时§290（2026-09-15）：架构决策已实施到 host 源码，guest 未观察。C4 已要求 Package/Identity/Credential/assembler 对 raw-store provider AS 装 custody latent view；boot-wired 前缀永不摘；`MAX_LAYOUT_MAPPINGS` 源码标明是实现参数、不进 Native ABI。选 §288 方案 1：把 `MAX_LAYOUT_MAPPINGS` 8→16，**保持** `MAX_ROOT_IMAGE_MAPPINGS=8`。下限：raw-store 8 条 boot + C4 四客户窗口（Package 1、Identity 1、Credential 2、assembler 3）=15；16 留 1 格。不改 publish 协议、不改镜像、不改 profile/epoch/窗口/签名 raw。不把 kernel 表抬到 `MM_LAYOUT_REGIONS_PER_ROOT`（8+32=40）。本切不勾选 5.7。
  - 临时§291（2026-09-15）：host 已把 `MAX_LAYOUT_MAPPINGS` 8→16；独立复跑 `custody_latent_install_admits_boot_wired_prefix_and_exhausts_at_layout_ceiling` 通过。只重建 `sos-kernel-formal-c3`（`6bf2d158caa39207f416b9afce2f41658cd323b3be10b301443eb783a78e10c8`，2436352 B），签名 raw 仍 `3dc4260c…` / 100663296 B。guest 观察未完成。5.7 仍 `[ ]`。
  - 临时§292（2026-09-15）：§291 的 guest 观察被证伪为“看错了 kernel”。QEMU `-kernel`=`boot-formal-c3`（HS `29a1094e…`）；SoS kernel 来自 raw `SOSKERN1` object 45。现签名 raw 的 `kernel_revision_digest=ca02c4757c632e496f207a7d1f7391c08ea0d2ad37c93316875ef644bb7ef411`，新 ELF 的 `BLAKE3("ScriptOS KernelElfPageTemplate v1\\0"‖stack 0x10000‖page_table 0x40000‖ELF)=08f8e58b…`，Ready handler 窗口在 raw/guest RX 出现 0 次。layout16 first（observer abort，盘 `e1d3f5e5…`）、second（假 deadline，盘 `8dfde2df…`）、UART-only（无 GDB，盘 `8dfde2df…`）均跑的是**旧** bundled kernel；second 的 `ceiling_seconds=0.122` 来自读错指令，不是窗口到期。本切撤回“不重建签名 raw”：用现有 `build-c3-raw-image`、同一十一根 Native ELF、同一 signing key（`~/.local/share/scriptos/test-keys/qemu-virt-m1-epoch6-boot.der`）、不重生成 Native profile、不覆盖 `3dc4260c…`，把 `6bf2d158…` 打进新路径 raw，再轻量观察。**5.7 仍 `[ ]`**。
  - 临时§293（2026-09-15）：新签名 raw `target/review-2026-09-15/c4-epoch7-120s-layout16-raw/formal-c3.raw` sha `de464f53bb7ede43aaf92efd229ad9c4d1c09ca721394ae0efeb4d95f0230ec9`，plan digest `08f8e58b…`，冻结 `3dc4260c…` 未覆盖。guest 证据 `c4-epoch7-120s-layout16-guest/` tag **third**（first 过早停 ProcessExit、second 在首个 ReadyFailed 停，均保留）：Ready/gate 字节与 layout16 ELF 一致；七根 Ready（text 与 light 切片相同）；Package **不再** Memory/14；Package ReadyFailed Heap/15/`cd84b16c…`；raw-store 先 `ProcessExitDeclare [2,22,32]`（`fail_after_ready`：WrongState + `RuntimeState`），再 PM `[2,16,6]`，再 `generation-terminal-idle`。Identity/Credential/assembler 无 Ready/ReadyFailed。CryptoReady 0 reply。盘 `ad01b019…` 与 UART-only 无调试器对照逐字节相同（新 RecoverOpen，不是 `8dfde2df…`）。窗口剩 ~62s。未改 production、未 commit。**5.7 仍 `[ ]`**。
  - 临时§294（2026-09-15）：`c4-epoch7-120s-layout16-rawstore-serve/` tag **third** 钉死 `fail_after_ready` 不是 wait/receive。第一次请求：wait Ok、receive Ok（envelope 208 B）、`describe_runtime_buffer` **DeadlineExceeded=8**（容忍→Cancelled）、`raw_store_reply_commit` **StalePermit=17**（`error_tag_word=0x1100000000`，不容忍）→ `fail_after_ready` `ra=text_base+0x12370` → `[2,22,32]`。first 同 StalePermit（观察器 NameError）；second describe 冷路径 `OperationDenied`（未装 describe 臂）。七根 Ready 与 Package Heap/15/`cd84b16c…` 同 §293。盘 `ad01b019…`。未改 production、未 commit。envelope.deadline 对 now 未读。**5.7 仍 `[ ]`**。
  - 临时§295（2026-09-15）：`c4-epoch7-120s-layout16-envelope-deadline/` tag **third**（deadline/second 未送到 Receive Ok，保留）：信封 revision 2、op **DescribeSession=1**、deadline 698459720 / epoch 1，receive-path now 698423590 / epoch 1，**already_expired=false**（剩 36130 ticks = 3.613 ms）。describe 仍 DE、commit 仍 StalePermit、`[2,22,32]`、Package Heap/15/`cd84b16c…`、盘 `ad01b019…`。guest 时钟与 host 近实时。wait 0.1s 窗在 Ok 返回时已过 1.78s。不改 production、不加长调用窗。下一步是 reply_commit 在 invocation 已 DE 之后仍回 StalePermit 的 kernel 臂，不是再猜 envelope。**5.7 仍 `[ ]`**。
  - 临时§296（2026-09-15）：`c4-epoch7-120s-layout16-reply-stale/` 把四条 kernel 臂装进 guest，**未**钉到 17。ELF 臂：`0xea86a` preflight/s4、`0xea894` bulk/s8、`0xea9b6` `li a0,0x11`、`0xea9f6` revalidate/s0。11 次完整 tag：describe 0、commit 0、raw-store satp 0、status 17 0。见到的只有别的 root 的 preflight **s4=8**。冻结 `3dc4260c…` / 签名 `de464f53…` 未覆盖。不改 production。下一步只在 describe DE 之后装这四臂。**5.7 仍 `[ ]`**。
  - 临时§297（2026-09-15）：`c4-epoch7-120s-layout16-reply-after-describe/` 五次均非 deciding。`second`：describe DE @67.341s、raw-store satp、`kernel_base=0x47b3f000` 正确，user-SATP `memory()` kernel VA abort，臂未插入。其余四次 Identity Recovery/WrongState digest `0ff59993…`（独立复算 = Identity fail v1 ‖ stage 5 ‖ status 22）。WrongState 是 `recover()` 非 Kernel Source。UART-only 仍是 Package Heap/15。不改 production。下一步禁止 describe 停点读 kernel VA。**5.7 仍 `[ ]`**。
  - 临时§298（2026-09-15）：`c4-epoch7-120s-layout16-reply-arm-live/` tag **second** 钉死臂：**preflight** `0xea86a`，**s4=17 StalePermit**（pc `0x47c2986a`，bytes `9720ffff`=ELF，raw-store satp）。其余四臂 0 次。时序 describe DE 68.803 → 臂 68.810 → commit 17 68.811 → `[2,22,32]` → Package Heap/15 `cd84b16c…`。盘 `ad01b019…`，冻结 `3dc4260c…` 未覆盖。host 过期 reply 是 DE 不是 17。不改 production。下一步 preflight 内部哪条 return。**5.7 仍 `[ ]`**。
  - 临时§299（2026-09-15）：`c4-epoch7-120s-layout16-preflight-stale-line/` 钉死函数：`preflight_borrowed_request_attachment` @`0x9b046`（`capability.rs:2826`）。tag second：`0x9aff2` → **`0x9b046`** → epilogue s5=17 → `0xea86a` s4=17 → commit 17。`0x9b19a`/`0x9b066`/`0x9af64` 0 次。`bulk_buffer` 源码不会回 17。盘 `ad01b019…`。不改 production。**5.7 仍 `[ ]`**。
  - 临时§300（2026-09-15）：17 不是 grant 过期。Receive 已把 Borrow 从 Reserved 交付成 Occupied；C4 reply preflight 仍只查 Reserved → 空选 17。过期 reply 的契约是 `prepare_reply` 的 **DeadlineExceeded**（host ipc_core）。拟让 helper 在 delivery 后也认 Occupied Borrowed(scope)。**5.7 仍 `[ ]`**。
  - 临时§301（2026-09-15）：helper 已改：`preflight_borrowed_request_attachment` 匹配 Occupied `{object, Borrowed(scope)}`；Reserved 同 invocation 非 exact published Borrow 仍立即 17。host `borrowed_request_attachment_survives_delivery` 独立复跑 ok；delivery 前后同一 RawHandle；Owned Occupied / 空表 / 错 object / 双槽均为 StalePermit。未改 ipc_core / raw-store / 窗。冻结 `3dc4260c…` / `de464f53…` 未动。guest 未证（见 §302）。**5.7 仍 `[ ]`**。
  - 临时§302（2026-09-15）：Occupied kernel ELF `1b2d4691…` 打进新路径 raw `33dcaaf7…`，plan `4692e5f1…`。冻结 `3dc4260c…` / layout16 `de464f53…` 未覆盖。UART-only 私拷 `e3623e8f…`：C4 名字空间与死亡盘 `ad01b019…` 32505856 B 相同。UART 静默。§303 用 GDB 钉死第一次 reply。**5.7 仍 `[ ]`**。
  - 临时§303（2026-09-15）：`c4-epoch7-120s-occupied-borrow-serve/` tag **second**：第一次 `raw_store_reply_commit` 是 **DeadlineExceeded=8**（容忍），不是 17。receive Ok 208B，describe DE=8，serve 继续，无 `[2,22,32]`。Package Heap/**14** `42b2349a…` 见 §304。冻结/layout16/Occupied 签名 raw 未覆盖。**5.7 仍 `[ ]`**。
  - 临时§304（2026-09-15）：`c4-epoch7-120s-occupied-borrow-package-heap/` tag **second**：Heap/14 是 `allocate_zeroed_with` **arm 3**（`0x1030` / `s5==0`）。`fail(9,14,0)`。13× ReserveAnonymous id 2。信封当时没读。§305 推翻生产路径一直 Pending。不加长窗、不加 64。**5.7 仍 `[ ]`**。
  - 临时§305（2026-09-15）：`c4-epoch7-120s-occupied-borrow-mm-pending/` tag **second**：第一次 ReserveAnonymous Take 是 **`Reserved`**。MM Pending 五站 0 命中。Identity Recovery/WrongState `0ff59993…`。未授权 tag third：同一 Take 是 Failed(Pending)，MM 仍 0 命中（武装晚于第一次 progress），仍 Identity `0ff59993…`。§304 13× Pending 是 64 invoke 停点税。**5.7 仍 `[ ]`**。
  - 临时§306（2026-09-15）：`c4-epoch7-120s-occupied-borrow-light-death/` tag **first**：kernel-only BP。七根 Ready 后 raw-store **`[2,22,32]`**，Package Heap/**15** `cd84b16c…`。§303 Heap/14 / reply 8 是 serve 税。Occupied helper 未在生产路径改变死亡。**5.7 仍 `[ ]`**。
  - 临时§307（2026-09-15）：`c4-epoch7-120s-occupied-borrow-prod-commit/` tag **first**（second 同形）：`0x12320` **0 命中**。死亡仍 `[2,22,32]` + Heap/15。生产路径到不了 reply_commit。**5.7 仍 `[ ]`**。
  - 临时§308（2026-09-15）：`c4-epoch7-120s-occupied-borrow-describe-fail/` tag **second**：describe **OperationDenied=7** → `fail_after_ready` ra `0x69c2` → `[2,22,32]` + Heap/15。tag first 税成 Heap/14。Occupied helper 不在此路径。**5.7 仍 `[ ]`**。
  - 临时§309（2026-09-15）：源码唯一，无新 GDB。7 是 **grant BudgetExceeded**（describe 收费 1，Borrow 附件 ceiling 0）。bulk-window 走不到。**5.7 仍 `[ ]`**。
  - 临时§310（2026-09-16）：host encode+policy 0→1（raw-store/Package/Identity），block 同形测试绿。guest 仍旧 ELF。**5.7 仍 `[ ]`**。
  - 临时§311（2026-09-16）：新路径签名 raw `b8ec02cf…`， Occupied kernel 未改，profile 八处 budget 1。**5.7 仍 `[ ]`**。
  - 临时§312（2026-09-16）：GDB tag first，HS `protected-store` 失败，未进 kernel。盘上 policy digest `8f40bb91…` ≠ HS 编进的 `902458b9…`。**5.7 仍 `[ ]`**。
  - 临时§313（2026-09-16）：HS+kernel 按现 profile 重建，新 raw `86316410…`，digest `8f40bb91…`。**5.7 仍 `[ ]`**。
  - 临时§314（2026-09-16）：HS 进 kernel。describe **Ok**（三次）。Package 仍 Heap/14 `42b2349a…`。七根 Ready。**5.7 仍 `[ ]`**。
  - 临时§315（2026-09-16）：kernel-only 轻量 GDB tag first：仍 Heap/14 `42b2349a…`，无 `[2,22,32]`。**5.7 仍 `[ ]`**。
  - 临时§316（2026-09-16）：第一次 Take **Failed(Pending)**，`s5==0`。循环 BP 违例（63 次非零停）。64 不够由 kernel-only 独立证明。**5.7 仍 `[ ]`**。
  - 临时§317（2026-09-16）：MM 内联 `0x19de` Prepare **WouldBlock=10** → Failed(Pending)。**5.7 仍 `[ ]`**。
  - 临时§318（2026-09-16）：kernel 第一次 WouldBlock 是 Reserve preflight **`0xfa758`**（~909），不是 `observation()`。**5.7 仍 `[ ]`**。
  - 临时§319（2026-09-16）：生产者是 `fault.rs` **`0xba144`** `armed_key().is_none()`，先于 `0xfa758`。**5.7 仍 `[ ]`**。
  - 临时§320（2026-09-16）：Entropy **从未**进入 `0x9176a` / `0xba9e8`。**5.7 仍 `[ ]`**。
  - 临时§321（2026-09-16）：`0x3ca4` 两次 source start；`0x196a` 0。**5.7 仍 `[ ]`**。
  - 临时§322（2026-09-16）：两次 invoke **Ok/Pending**（tag 0）。**5.7 仍 `[ ]`**。
  - 临时§323（2026-09-16）：一次 reap + 一次 ingest（pair_start）。**5.7 仍 `[ ]`**。
  - 临时§324（2026-09-16）：RNG 两次 commit，第二次 **Unavailable**。**5.7 仍 `[ ]`**。
  - 临时§325（2026-09-16）：`0x1dc2` **0**，跳过 reset。下一步 execute 内层 describe `0x1d78`。**5.7 仍 `[ ]`**。
  - 临时§326（2026-09-16）：提交前 review 修复匿名测试的旧 8 槽类型、容量用例 mapping id 冲突和 proc 路由漏传 fault authority；QEMU harness 改用私有 raw 副本，同次日志快照先判失败。补齐 heap host 门、按原 rustfmt 门收尾，并由官方 producer 重建 checked profile。Host/真实 ELF/栈证据与未执行项见 decision-review §326；5.7 仍不勾选。
- [ ] 5.8 完成真实服务/外部harness故障矩阵：坏包/签名/catalog、跨domain/旧代caller及Buffer拒绝、部分内容与取消、first-winner/reply-loss、容量不足和每个实际持久点恢复；四新root死亡及PM丢失进入原D90/D130整代回收。Audit预算含失败/终止预留，无覆盖或full-drop；unknown写入不得继续业务。
  - 临时§218：domain 4 的定向 TrapCall unknown/reply-loss 与原 raw COW Write/Flush 前缀语料已覆盖；这不是 Native provider staging、实际设备或 QEMU 故障证据。完整四 root 死亡、D90/D130 回收与 Audit 预算仍待联合验收，5.8 不勾选。
- [ ] 5.9 按原C4出口联合复核成功/失败证据、authority docs和debt，移除本窗口临时接线及正式test route的替代executable source，投影C5首用户/激活窗口；C5持久Audit/self-accounting门保留，旧POC默认启动的一次整体删除仍在C7/M1，不把C4标成长期任务VERIFIED。

## 后续 backlog（不是当前 apply 待办）

| 窗口 | 任务与开窗条件 |
|---|---|
| Native heap consumer | MEM-HEAP-1 的 D122/M1 切片随 NATIVE-1 消费开窗；不属于 C3，无权以当前 caller-arena 原型代替 |
| C5 | VFS-1/2/3/4 minimal、ENV-1、STREAM-1、TERM-1、SHELL-1、POWER-1/2/3；连同 IDENTITY/ASM/NATIVE 首用户与首次普通执行，按已确认身份/终端依赖交付 |
| C6 | 适用 T0–T4/T6、D121 资源矩阵、旧断言覆盖映射、删除清单与回滚演练 |
| C7/M1 | FINAL-1 的 M1 删除切片与正式启动路径 M1 1–12 复验，不等待完整任务 VERIFIED 或 M1 外特性 |
| M1 后 | WASM-1、FOCUS-1、IDENTITY-2、AUDIT-1、DEV-2、NET-1 和各任务的后置部分；完整 T5、FINAL-1 全量门及 FINAL-2 |

P0-A 已完成；C1/C2 的 phase exit 和各任务已有 checkpoint 见 plan，不重新加入当前 pending tasks。
本文件的全部切片完成只代表窗口完成。umbrella 要等 plan §1 的完整目标与 FINAL-2 达成，
并在迁移入口、修复引用后才可归档；CLI all_done 不替代该门。
