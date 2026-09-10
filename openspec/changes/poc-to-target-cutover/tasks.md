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
- [ ] 5.2 接入原raw四独占domain/put staging与新服务的MM/bulk来源；按实际anchor checked加一、exact replay、容量不足和unknown fail-stop处理。首个长作用域ordinary ReadBorrowed consumer上线前补D130剩余owner核验/RetainedShared、未发布ReleasedBorrow及最后owner scrub；真实consumer覆盖stale view、alias、取消与并发退出。若5.1只需既有有界IPC Buffer，不提前造sealed cache，但必须完成其原bulk/D90闭包；secret class不降级。
  - 临时§151：raw实际Receive接入角色/operation/domain联合授权，原绑定携带明确操作子集并纳入Ready policy revision 2；Identity三项读取与其它操作拒绝已有测试，正式ScriptOS raw ELF构建通过。当前C3仍为空绑定，四domain/staging、MM provider gate和整代接线继续，不勾选。
  - 临时§152：MM实际Receive在handler前检查当前caller与操作，和kernel旧C3分支共用一份shared合同表；Ready前核对import root绑定，摘要v5覆盖操作集合。拒绝不改变布局或request high-water；当前七根权限不变，Identity实际profile/固定页与十一根整代替换继续，不勾选。
  - 临时§161：采用统一受保护存储中转，计划沿原WriteTransferred/RW和exact SYSTEM block私有DMA联合门接线；当前先实现设备完成/reset后、ReplyCommit前整页payload擦除，保留live ring。Native构建与system-services 76项通过，Secret class/bulk/DMA门仍待实现，不勾选。
  - 临时§162：block原两页DMA区和stack classified工件、Ready v3及boot/MM/live Device窄Secret DMA门已接入；class封存在原binding/digest并贯穿pin和重验。raw classified中转和Secret bulk继续，完整十一根signed/QEMU尚未运行，不勾选。
  - 临时§163：block接口v2读写统一WriteTransferred/RW，descriptor、machine、kernel Start/Receive和provider重验已对齐，block/raw Ready为v4/v3。host 809、kernel 935、实际Native构建和block工件/调用栈门通过；raw Secret中转与十一根整代仍待完成，不勾选。
  - 临时§164：raw两物理页、原transfer/mutation scratch及stack已分类Secret，原Entry的六段producer与boot/MM→block窄门闭合；实际raw工件、host 810与kernel 937通过。服务完整调用图仍有编译器间接跳转待5.6核算，Credential→raw、四domain/staging与整代运行继续，不勾选。
  - 临时§165：Credential原双profile的boot/MM门已接入，raw一页Secret、Identity一页Ordinary，state/stack分类由完整producer与boot共用检查；两条provider路由、完整集合和预算重验，错class不退回generic。host 810、kernel 939和实际Credential完整工件通过。Ready v2与Entropy+Identity直接依赖不变；四domain/staging与十一根实际运行继续，不勾选。
- [ ] 5.3 实现Package root及原raw adapter：从实际claim/record/对象/证明重查current trust，执行已定first-published-wins与journal恢复，提供绑定catalog commitment及exact revisions的验证结果；original raw corpus与真实服务核心覆盖缺页、坏内容、撤销、reply-loss与容量边界，不以RAM published表或私有closure替代持久事实。
  - 临时§166：完整Native/ABI/profile/provenance/存储映射验证从host整体迁入no_std+alloc共用核心，原host调用和持久corpus改用同一实现；storage回调使用caller-owned scratch，避免Native窗口跨调用借用。真实Package Entry/Ready、D122 heap、raw/journal与catalog服务仍待接线，不勾选。
  - 临时§167：Package服务核心从原Head及immutable journal bytes完成有界恢复，整链核对caller/token唯一性和历史Published/Existing的原索引，保留历史NotPublished；恢复失败先撤销旧查询。原606个磁盘前缀改用该核心；实际raw IPC、完整验证/current trust、catalog、Entry/Ready及heap继续接线，不勾选。
  - 临时§168：Package Native journal读取路径调用原raw Session/ReadRef/ReadObjectRange，复用Identity的Snapshot与terminal收尾，只有归还成功才复制owner页；失败撤销旧history，迟到成功不恢复业务。完整Package Entry/initial合同、MM窗口/profile、完整包验证与D122 heap、catalog和十一根运行仍待接线，不勾选。
- [ ] 5.4 实现分离Identity/Credential roots和各自domain恢复，严格检查记录schema、引用与幂等性；空库不建默认用户/密码/membership，恢复记录不签发认证/admission。Credential控制面Ready与CryptoReady分开，秘密暂存和失败路径按原class/bulk/scrub验证；enrollment、KDF执行与可信登录留给C5。
  - 临时§153：Identity固定存储与Head逆向读取落地，ReadRef/对象失败保留且撤销旧观察，获取前执行64-event/local预算，原双domain磁盘corpus改走同一读取器。完整恢复后才可查询；Native raw IPC/MM source与Identity实际入口仍待接线，不勾选。
  - 临时§154：Identity Native raw适配器复用原Snapshot/RawStoreInvocation/Wait/TakeResult/Close，完整读取Session、Head及原对象后交给同一读取器；超时只取消回收原调用，迟到成功不能恢复业务。当前依赖入口核验MM owner窗口，尚未交付Identity ELF/Ready和十一根启动，不勾选。
  - 临时§155：独立Identity入口/ELF、MM精确owner窗口获取、授权Receive/本地编码/最后Describe后写回已实现；Pending同ID同deadline有界重试，内部不变量错误进入原root fail-stop。角色种子改为原shared层唯一十一项输入、当前七项同源投影，Ready v2绑定实际peer角色；真实producer/MM profile/完整generation与故障启动验证继续，5.4不勾选。
  - 临时§156：Identity独立producer由真实ELF生成原plan/image/context/handles与provenance，五句柄和一页Ordinary bulk取machine输入；实际ELF暴露的GNU retain/OSABI问题已通过移除多余#[used]修复。host与真实ELF工件测试通过，后者使用测试provenance，不代表整代信任或QEMU启动；5.4/5.6继续开放。
  - 临时§157：Credential固定64条恢复器读取本domain完整Head，绑定同次Identity Describe/Resolve观察，复用原enrollment checker；旧状态及失败部分写入清零，原双domain 64快照corpus改用同一恢复器。Native库/host通过不代表Credential服务已运行；Entry/Ready、实际secret MM/栈/IPC和十一根接线继续，5.4不勾选。
  - 临时§158：Credential五槽consumer Entry/Ready、双MM窗口与原raw/Identity调用、Native入口和classified ELF pair已实现；原terminal收尾由Identity/Credential共用，秘密页仅凭成功归还证明访问/擦除。真实ELF转换与typed故障脚本通过，完整root工件/provenance、Credential→raw精确Secret门及raw暂存链仍待整代接线；不勾选。
  - 临时§159：Credential完整离线producer由实际ELF生成原package/plan/image/context/handles/provenance，machine五槽consumer与双bulk精确绑定；通用合法但错误class/额外可写工件拒绝，真实ELF测试通过。仍未激活完整generation或Credential→raw Secret门，不勾选。
  - 临时§160：补D125原SnapshotControlBuffer的逐mapping Ordinary门；Credential复用已归还的Identity普通页暂存公开descriptor，Snapshot返回后擦除再Start，Ready v2绑定该用途。raw/block/DMA实际中转仍含Ordinary秘密bytes，端到端分类与回收继续独立闭合，不放宽DMA门或声称5.4完成。
- [ ] 5.5 实现bootstrap assembler root：从同代已授权Package与Identity接口消费catalog验证及恢复信息，准备默认唯一normal workspace的声明/依赖输入；坏来源、旧代、错commitment/revision拒绝。自身持久输入复用domain 4，恢复不得产生用户Head、假UserId或LaunchAuthority；不新增平行registry。
- [ ] 5.6 联合生成四新root真实工件与exact十一根profile：完整Entry/Ready/grants、46 objects/12 StartAfter edges、raw四domain/staging、catalog与machine信任输入一次对账；按真实ELF/最坏路径扩大resident、boot slots及Audit spool，Thread/idle栈以256KiB为当前基线、需要时连同实际分配和验证门扩大，保留入口余量和原全调用图门，不反复压单帧。host/cross/ELF/debt与signed raw回读通过后才运行整代；所有路由由同一profile来源准入，无C3/C4 runtime兼容分支。
- [ ] 5.7 同一signed input的stage-only QEMU正常验收：PM-first、十一根真实Ready、CryptoReady、原raw恢复（分别记录离线Open、首次runtime RecoverOpen与同盘重启）、Package catalog结果被assembler实际消费、空库仍无用户与唯一normal准备输入；记录实际镜像/ELF/profile身份、持久盘与消费者证据，不提前声明普通用户执行。
- [ ] 5.8 完成真实服务/外部harness故障矩阵：坏包/签名/catalog、跨domain/旧代caller及Buffer拒绝、部分内容与取消、first-winner/reply-loss、容量不足和每个实际持久点恢复；四新root死亡及PM丢失进入原D90/D130整代回收。Audit预算含失败/终止预留，无覆盖或full-drop；unknown写入不得继续业务。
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
