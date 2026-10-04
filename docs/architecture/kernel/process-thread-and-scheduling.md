# 调度、Thread 与统一等待/单调时间（原 §2.9、§2.21）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.9 调度机制与多 hart 演进（D56–D64/D121）

**三层调度关系**（职责分离，互不替代）：① HS 层 guest 轮转（`run_rotation`，调度对象 = guest）；② HS 层前台输入路由（`ws switch`，调度对象 = 控制台输入归属，不改执行权）；③ VS 层进程调度（内核 `next_running`，调度对象 = VU 进程）。**共同不变量：切换只发生在 trap 边界**——这是诊断行原子性与验证锚点的根基。

**机制面稳定不变量**（多 hart 演进不可破坏）：
1. 轮转只在 trap 边界发生（每 hart 自己的 trap 边界）；
2. ctx 保存/恢复机器 hart 中立（`GuestContext` 为完整执行快照——guest 在 hart 间迁移 = 移交 ctx 指针，切换代码零改动）；
3. 默认策略恒为 RR（固定次序轮转）；测试不能选择另一套 production 调度策略；
4. BootGeneration 只接受 DTB enabled hart 全部 online；同一外部 harness 使用
   `-smp 1/2/4`，不能再把 `-smp 1` 逐字日志当正式资源覆盖（D121 取代 D63）。

**形态演进**（参考 scx/sched_ext 的机制/策略分离、DSQ、central scheduling；rCore-N SMP 与 K210 多核报告的启动协议、per-hart 锚定与单所有权教训）：
- **现状（单 hart）**：单个 `run_rotation` 固定次序扫描 ws 表 + 单 mtimecmp = min(全体 deadline)。
- **S2 central scheduling**：决策 hart（hart 0）独占全部共享状态（guest 表/分配器/调度决策/调度诊断行），执行 hart 只跑自己的 guest 集、在 trap 边界经**请求槽 + IPI** 请示（RPC）；每 hart 编程自己的 mtimecmp（覆盖自己 guest 集的 min deadline）。
- **S3 分层 DSQ（Deferred，演进触发条件见 `docs/roadmap/deferred/index.md` §6）**：per-hart 本地队列（免锁）+ 全局队列（锁/原子）+ 空闲 hart 工作窃取（scx DSQ 模型）。
- **单 normal workspace、多 vCPU**（D121）——DTB enabled 的全部 hart 都必须成为
  该 workspace 的可调度 CPU。D58 的 guest:hart 1:1/guest 单 vCPU 只保留为 POC
  历史；SoS kernel 必须提供 per-hart current/timer/stack、IPI、remote wake 和跨 hart
  TLB shootdown。多 workspace 公平、每进程多 Thread、工作窃取和亲和策略仍可后置。

**guest 状态机**（S1 起，D61）：`Ready / Running(hart) / Dead / Done` 四分；**单所有权不变量**：每个 guest 恰在 {某 hart 的 Running, Ready 集, Dead/Done} 之一（预防 K210 报告记载的「正在某核执行 + 仍在就绪队列 → 被另一核抢跑」bug 类）；切换时执行 hart 先放回 Ready 集再取下一个（对应 K210 `run_current_thread_later`）。

**策略面**：调度决策点 = `pick_next`（S1 抽象；**hart 中立契约**：输入 = 本 hart 视角的队列快照（值语义），不引用全局轮转迭代状态——S1 写出的策略代码多 hart 下零改动）。策略 = RR（默认）/ 前台优先（S4，D62：前台 guest 优先获得时间片、后台让路）/ EDF 相对截止期（设计方向，scx_lavd 思路，利用既有 per-guest deadline + VSTIP 机制）。

**多 hart 规则 R1–R11**（自 2026-08-17 起对所有相关任务生效）：
- R1 状态三分法：新状态只允许 (a) boot 后不可变 / (b) per-hart / (c) hart0 独占（其它 hart 经 trap/IPI 请求）；禁止新增「全局可变 + 单 hart 论证」第四形态。
- R2 pick_next hart 中立（见上）。
- R3 跨 hart 唤醒只经 `kick_hart(hart)` 边界（单 hart 下 no-op；多 hart = SBI IPI）；禁止直接写其它 hart 的状态。
- R4 调度/分配器诊断行由决策 hart 独占打印（central 形态 = hart 0）。
- R5 每 hart 定时器循环：mtimecmp 重编程以「该 hart 的 guest 集」为单位（现集合 = 全集，未来 = 分区）。
- R6 per-hart 执行环境自足：HOST_FRAME/CURRENT_GUEST/轮转 static/HS 栈全部 per-hart；boot 契约显式化。formal bootstrap ABI v1.1 的 `a0` 是 execution-record-derived nonzero decision **virtual** hart，只在完整 D126 复核后导入单位 schedulable domain；旧 `GuestContext` 启动时 `a0=0` 只是 legacy fixture 初值，绝不是可信 hart 来源。未来多 vCPU 入口按新 bootstrap ABI route descriptor 分流（唯一全局初始化 owner + per-vHart 初始化），停靠协议兼作 `.bss` 安全屏障（其它 vHart 在 owner 完成初始化前不碰任何全局——K210 教训）。
- R7 控制台行原子性（D59）：record 级串行化，见下。
- R8 输入路径串行化：`uart_poke_rx` + getchar 序列只允许前台 guest 的宿主 hart 执行；后台 hart 只查 FOREGROUND 标志返回 NoData，不碰 UART 寄存器。
- R9 分配器永归决策 hart：REGIONS/PT_POOL/ws 表所有权不随形态演进转移（分配器上锁无限期推迟）。
- R10 多对象状态变更单线程化：create/destroy/switch/RPC 等一律经决策 hart 的 dispatch 路径串行执行，执行 hart 只做单对象无嵌套操作（按构造消除 WAIT_LOCK 类死锁）。
- R11 共享设备初始化一次性（hart 0），per-hart 资源各自初始化。

**AddressSpace 切换顺序**：调度所有权和 translation residency 必须在同一个 trap mutation
gate 中推进。一个 hart 的 active ASID 是单值真值，不能用两个可分离的
`activate/deactivate` 调用拼接切换。唯一顺序是 `选定 Live Thread/AddressSpace ->
预检 old/target exact generation 与 mutation gate -> 对 target 完成 exact-hart translation +
I-cache closure -> 不可失败地写 satp -> 一次提交 hart active 归属 old→target（旧
resident 保留）-> 发布新 current -> sret`。切到 kernel/idle domain 是同一条边的
`target=None`，不是只换栈后继续在旧用户 `satp` 下 WFI。同 AddressSpace 的 Thread 切换
不重写 `satp`，也不清 active/resident。ProcessExitDeclare 可以先冻结当前 Process，但 trap
返回前必须走切出边；Frozen
AddressSpace 只开放 deactivation。D90 即使已收齐其它 receipt，只要 `active_harts != 0`
仍不能释放任何页表/ASID。完整页表 mutation/ACK 顺序见
[`address-space-and-memory.md` §2.10.3](address-space-and-memory.md)。

**控制台输出模型（D59，用户方案确认）**：锁的是一条 **record** 而非字符——per-hart 格式化缓冲 → `spin_lock_irqsave`（RISC-V AMO `.aq/.rl`；锁前关本 hart 中断防「持锁被同锁的 interrupt printk 抢占」自死锁）→ 整条 record 持锁输出 → unlock/restore。panic 路径：**panic owner hart 选举**（首个 panic 的 hart 独占输出）+ emergency 无锁 raw UART（liveness 优先于排版）。guest 侧输出经 HS 转发为字符粒度、不承诺 record 级——跨 guest 交错由**归一化锚点**（W2_FLAT 先例）容忍。演进三阶段：Phase 1 = 持锁整条输出（S2 起点，QEMU 模拟串口下持锁成本可忽略）；Phase 2 = 先格式化后持锁（per-hart buffer）；Phase 3 = record ring buffer + console owner（Deferred，触发条件见 `docs/roadmap/deferred/index.md` §6）。

**空闲模型（D60；目标交互语义由 D105/D106 收束）**：建 **UART RX 中断路由**（M 态固件 → HS → 唤醒前台宿主 hart + input-pending 标志）作为 WFI 空闲的硬件机制前提。D60 的 guest getchar 轮询只保留 POC 零回归价值；正式用户输入必须由 SYSTEM Terminal Provider 经 typed ByteSource/TerminalEvents 和 `WorkspaceFocusOperation` 提供，见 `docs/architecture/workspace/sessions-and-switching.md` §2.22。硬件中断可以唤醒可信 input adapter，但不能自行决定 workspace/session 路由。依赖固件升级（D57）。

**安全网**（吸收 scx watchdog/starvation）：per-guest 饥饿计数（连续 N 个轮转点未被选中 → 结构化诊断 + 强制调度一次，不静默不整机 halt）；`pick_next` 返回非法句柄/死 guest → 结构化错误 + 回退 RR（对应 scx「非法返回值即卸载」的静态等价物）；两者必须有可断言锚点（负向测试）。

## 2.21 Thread、统一等待/唤醒与单调时间（D100–D102）

ScriptOS 已经在 IPC、pager、process completion、shutdown 和 CAP 中使用了“等待、deadline、取消、唤醒”，但如果每个子系统各自维护一个 Blocked 标志，最终一定会出现检查以后才睡眠、对象已经复用却收到旧 wake、一个线程被重复入队、timeout 被误当成业务回滚等问题。本节把这些机制收束成一个内核 wait core，同时把 Process、Thread 和用户态 task 的边界固定下来。

### 2.21.1 Process、Thread、Task 不是同一个东西

| 层次 | 权威状态 | 谁调度 | 共享与隔离 |
|---|---|---|---|
| Process | ProcessId、AddressSpace、身份、handle/CAP table、资源 attachment、D90 lifecycle | 不直接调度 | 是安全、资源和故障边界 |
| Thread | ThreadId、寄存器、PC、stack/TLS binding、wait/fault、调度预算和 ISA/execution-class tag | SoS kernel | 同 Process Thread 共享地址空间、身份和 handle/CAP table |
| task/future/fiber | 语言状态机、用户栈/continuation、runtime cancellation | process 内 runtime | 不产生新的内核身份、CAP 或地址空间 |

内核唯一可调度对象是 Thread。Process 的 `Live` 只表示它仍可拥有线程和资源，不能再被实现成一个同时代表地址空间、线程、IPC recv buffer 和调度状态的 `ProcessContext`。用户 runtime 可以在一个或多个 Thread 上调度任意数量的 task，但内核不理解 task id，也不能让 task 绕过 Process identity 获得独立 capability。

原始设计提出“线程携带指令集 tag”，正式模型保留这个方向：每个 Thread 在创建时固定 `ExecutionClass/IsaTag`，当前 Native RISC-V Thread 只能由匹配的 SoS CPU scheduler 执行，WASM task 仍由其 runtime 的 host Thread 承载。未来异构执行可以增加新的 execution class 和 provider，不能因此把 Thread 状态序列化后交给任意设备运行，或让 ISA tag 自行授予设备/远程执行权限。

### 2.21.2 Thread 创建、调度与完成

Thread 状态机是：

```text
Created
  -> Ready
  -> Running(hart) <-> Ready
  -> Waiting(WaitId) -> Ready
  -> ThreadExited

Ready | Running | Waiting
  -> FrozenForProcessExit       # 只由 D90 freeze commit
```

**当前实现切片（CORE-1 legacy 回归 + formal production gate，更新至 2026-08-28）**：
目标状态机没有缩小。旧回归 artifact 先完成了一条可运行的纵向切换；formal artifact 随后建立了
不携带旧 IPC/场景字段的正式 publication storage。两者是互斥 boot products，不是一个内核里的双轨状态。

- legacy Process 表与 Thread 表已经分开。Process 当前只保存 `Vacant/Live/Retired`、Sv39
  `satp`、generation、initial Thread/live-thread count，以及尚未迁走的 PID IPC
  queue/watcher；寄存器、PC 和调度状态不在 Process 中。
- legacy Thread 当前保存 `TrapFrame`、Process 归属、generation、
  `ExecutionClass::NativeRv64Integer`、WaitResult/FaultWait reserve 和
  `Created/Ready/Running/WaitingLegacyIpc/ThreadExited/FrozenForProcessExit`。
  调度器只扫描 Ready Thread。现阶段每个 Process 仍只创建一个 initial Thread，
  这是保持旧服务可运行的迁移切片，不是“一进程永远只有一线程”的系统契约。
- 每个 Thread 当前有独立的 16KiB kernel stack。`TrapFrame` 只有
  `regs[32] + sepc`；当前 Thread frame、当前 Process `satp`、当前 kernel stack
  分别通过 `CURRENT_CTX`、`CURRENT_ADDRESS_SPACE_SATP`、
  `CURRENT_KERNEL_STACK_TOP` 发布。AddressSpace 因而不能再伪装成 Thread frame
  字段。
- VU trap 入口先保存 `t1` 和完整整数 frame，再清 `sscratch` 进入 kernel
  domain。kernel domain 的 trap/错误重入直接 panic，不再用 `sepc` 高低地址猜
  from-U/from-S。返回统一清 `SPP/SIE/VS/FS/SUM/MXR`、置 `SPIE`；FPU/vector
  在出现 per-Thread save/restore 前保持 Off。定量布局见 `docs/interfaces/kernel-abi/native-abi-v9.1.md`
  §2.1。
- 旧 IPC 仍把 queue 放在 Process 中，但 recv 空队列只把当前 Thread 置为
  `WaitingLegacyIpc`，wake 只把 exact initial Thread 放回 Ready。它仍会从等待
  Thread 的 `a0` 取旧用户 buffer，并经目标页表翻译跨上下文写消息，这一段只到
  WAIT-1/IPC-1 为止，不能扩展成正式接口。
- Thread 从 Created 发布 Ready 前已经按 exact slot/generation 绑定同一 owner 的 production
  WaitEntry；退出 freeze 在 handle 和地址空间 teardown 前执行
  `freeze_thread -> detach -> unbind`。当前 production build profile 已按完整 typed arena 核算为
  101 个 WaitSource（16 Endpoint + 64 Invocation + 16 root permit + 4 Device + 1 generation Audit）与 512 个 registration；
  这些只是 admission 上限，不是 ABI。旧 PID queue 和不可变 control Buffer 仍不是合法 WaitSource，
  也不能借这些容量铸造占位 source。
- 当前退出在单 hart、kernel `SIE=0` 的临界段内执行
  `FrozenForProcessExit -> revoke queue/root -> ThreadExited/finalize -> Process
  Vacant | Retired`，已经避免“先销毁地址空间、Thread 仍被调度”的所有权倒置；
  未耗尽 generation 的槽仍会立即复用，且没有 D90
  fact/receipt/tombstone/completion，所以只属于 CORE-1 机械顺序证明，不能替代
  LIFE-1。
- Process/Thread generation 已经禁止 wrapping：generation 达到最大值的槽在退出时
  进入 `Retired`，本次 kernel lifetime 不再复用，不能从最大值回到 1 制造 ABA。
- 当前表和 current projections 仍使用单 hart `UnsafeCell` 纪律，因此不满足 D121 的
  M1 资源门。让第二个 hart 调度 Thread 以前必须建立 per-hart current projection、
  ready-queue 锁/原子状态迁移、remote wake 与 TLB/IPI 收口；不能直接把当前单 hart
  写序列解释成 SMP 安全。基本 `-smp 1/2/4` online/schedulable 集合属于 D121 资源
  验收；多 Thread/多 workspace/focus 的完整并发矩阵仍属于 T5。

formal artifact 不复用上述 legacy `Process` 结构。它的 Process 只有
`Vacant/Reserved/Live/Retired`、generation、Sv39 `satp`、唯一 HandleTable、initial Thread 和
live-thread count；Thread 只有 generation、Process owner、Native execution class、
`regs[32]+sepc` frame 与 `Vacant/Reserved/Ready/Running/Waiting/Frozen/Exited/Retired`。没有 PID、
message queue、watcher、legacy ABI class、WaitResult/FaultWait 占位字段或场景名。当前 C4 formal
profile 为每个 Thread 和 kernel idle domain 分配独立 512KiB kernel stack，runtime IPC live-token 上限为
496KiB，另留 16KiB non-IPC reserve；未启用 `c4-memory-import` 的 C3 profile 仍为 256/240/16KiB。
legacy 迁移路径的 16KiB 不构成第二种 ABI。这里的 kernel runtime stack 也不是 D126 的 64KiB kernel bootstrap input stack：前者由 formal
publication owner 为每个 Thread 和 kernel idle domain 分配，承担每次 trap/调度调用链；后者只由
HiveBase 在进入 kernel ELF 时提供一次，不能替代任何 runtime stack 证明。最终 ELF 必须同时保留两组
独立 anchor，并用 release `.stack_sizes` 与 exact call target 检查 runtime 路径，不能因为 64KiB
bootstrap mapping 存在就替代 Thread/idle stack 的容量证明。

2026-09-08 按用户裁决把 runtime stack 从 32KiB 提高到 256KiB；这是当时的预算 checkpoint。当前 C4
正式 ELF anchors 与源码 profile 为 512KiB stack、496KiB IPC live-token、16KiB reserve。容量是 M1 资源预算，不是 ABI，
不再为维持旧24KiB门而反复拆单帧或增加scratch；优先保留直接、可复核的调用链。扩大容量仍须
核对最终ELF完整深度、kernel image/backing和签名bundle，不放宽未知调用边、递归或终止原子性。
已有scratch保留其当前事务语义，后续仅在独立简化切片中删除确实多余的搬运。

formal trap 的共同入口必须是窄 classifier，而不是把 PM、MM、ordinary、Wait 与 Device 的全部
prepared token 放进同一个 Rust frame。入口只取得唯一 storage、核验 current route 与硬件、分类 trap
cause、解码 ABI words，然后立即进入 `#[inline(never)] -> !` 的 route/operation handler；handler 之间
不共享大型 result union，也不按值传递 TrapFrame 或 move-only aggregate。每个 handler 及其实际可达
callee chain 都要在 release ELF 中有独立栈证据。单个函数的 `.stack_sizes` 只能证明该 frame，不能被
写成整条调用深度已经安全；任何共同 dispatcher 自身超过当前 C4 的 512KiB stack ceiling 都是所有 formal trap 的 P0 阻塞；
C3 profile 的对应 ceiling 为 256KiB。

这里的“实际可达”不能再按“反汇编中恰好带符号的 `jal`”解释。release artifact 门必须同时读取
`.stack_sizes`、完整直接调用边、递归边与所有无符号直接/间接跳转。可达的无符号 `jal`、`c.j`、
`jalr`、`c.jr`、`c.jalr` 在没有 artifact-specific 证明前一律是 `UNKNOWN`，门必须失败；只有能绑定
exact callsite 与唯一 callee 的间接调用才能登记为 `ICALL`。本地 jump table 也不能因为“看起来不是
函数调用”而静默忽略：要么从最终 ELF 证明每个 target 都落在同一函数范围并登记为 local jump，要么
继续保持红灯。直接自递归默认拒绝；只有递归深度由独立、受认证的输入上限推出时，才能登记
`RECURSION_BOUND`，并把 `frame_size * max_active_frames` 纳入深度。多函数递归环没有这种快捷许可。

当前 C4 的 496KiB 是 512KiB Thread/idle stack 的 runtime token/call-depth ceiling，另外保留 16KiB 给
trap/uaccess与未计入handler根的入口开销。64KiB 则只约束从
`formal_bootstrap_root_active` 开始的完整 bootstrap 栈域。两个门必须分别从真实 root 计算，不能用单函数
frame、fan-out classifier 或手工相加代签。任何已知超限、递归或 `UNKNOWN` root 都要让默认验证命令在
签名/QEMU等外部门以前非零退出；“其它已纳入 root 的路径通过”不能被写成 formal stack gate 全绿。
C3 profile 对应的 runtime token/call-depth ceiling 为 240KiB，stack ceiling 为 256KiB。

Process/Thread reservations 和 current `{Thread, frame, satp, kernel-stack-top}`
投影与表共处一块不移动的 formal publication storage。formal bootstrap 已在该 storage/runtime
对 trap 可见前把 D126 execution record 的 nonzero decision vHart 导入为 ABI v1 单位
VM domain；这个 ceiling 仍不是 Running Thread 的 current-hart projection。formal publication 另提供一份
更强的原子观察：只有 exact Native Thread 已为 `Running`、owner Process 为 `Live`、frame/satp/kernel-stack
四项 current projection 完全一致时，才把同一 storage 中不可变的 decision vHart 与
`{Process,Thread,satp}` 合成 `CurrentHartExecutionProjection`。普通 `CurrentExecutionProjection`、单独的
vHart ceiling、trap payload 或“当前只有一个 CPU”的实现假设都不能代替它；legacy/no-scheduler
publication 对这个强接口固定返回 `None`。

该 storage 与机制库的 `ProductionRuntimeAuthority` 组成 formal artifact 唯一静态
`FormalRuntimeStorage`。不可复制的 publication token 仅保存两个窄指针：exact publication storage 与
同一 owner 的 WaitCore；它不持有 whole-owner 指针，也没有第二张 HandleTable。所有大型数组、VM/
resident state 和 kernel stacks 都逐字段写入最终 `MaybeUninit`，禁止在 bootstrap stack 上形成 aggregate
临时。初始化只能 `Empty -> Writing -> Ready` 一次，重入失败；不存在 reset、runtime selector 或 legacy
state import。当前 `formal-c3` 在 authenticated vsatp/root fact 建立后执行这一步并安装上述
single-vHart domain；唯一production aggregate随后已完成raw generation、PM/MM StartCommit、首个
Ready→Running、formal trap、MM timed-wait idle/resume以及MM第一次Ready后恢复PM。该事实只证明PM/MM的
首条闭世界执行链，不表示普通post-MM root已经能被选择、运行或处理Endpoint/Device interrupt；这些能力仍须
在同一个publication/scheduler owner上扩展，不能回退到legacy scheduler或另建formal-only队列。

formal production 接线分为两个不可混淆的验收门。第一门是 **PM Active, execution
closed**：唯一 boot coordinator 真实完成 raw generation、resident materialization、Frozen 和 PM
StartCommit；ledger 已为 `Active`，PM Process 为 `Live`、initial Thread 为 `Ready`，但 current
projection 仍为空、VM active-hart mask 仍为零、硬件仍运行在 bootstrap root，随后确定性停机。
这只证明 production caller 可达，不得描述为 PM 已执行。

该 coordinator 只能通过 formal runtime 的一个尾调用 facade 进入唯一
`ProductionRuntimeAuthority` composite。Formal entry 必须先复制完整 SBH1 control page，并让 bootstrap
placement 与 BootServiceSet policy 来自同一个 machine manifest；它不得获得 runtime owner、ledger 或
`Deadline`。PM StartCommit 的当前时间由 aggregate 从 exact generation `ClockEpoch + rdtime` 内部构造。
StartCommit 返回错误但 ledger 仍为 `RootsMaterialized` 不是可重试的时钟事件，而是 fail-stop 的内部
不变量破坏；只有已经写入 `PmStartFailed + Unhealthy` 的失败才进入 typed D90 normalization。

第二门才是 **First VU execution**。唯一 runtime gate 先联合复核 ledger `Active`、exact PM
`StartFact`、PM role、formal Process `Live`、initial Thread `Ready/Native`、frame/256 KiB stack 与空
current tuple，并证明PM AddressSpace root仍持有D126 receipt封存的exact supervisor L2 branch。这个
branch只包含`U=0` kernel image/private、bootstrap stack与page-table subtree；D123 source/control等
private aperture不在其中，普通user/MM/D130入口也不能修改它。缺少该branch时必须在任何Running或
硬件CSR mutation前拒绝，不能假设legacy kernel恒等区存在。

通过上述门后，再由`StartCommitAuthority::switch_address_space(None, Some(PM AS), vHart, ...)`
提交硬件 `satp`、VM ASID/active/resident-hart 账本、scheduler `Running` 和 current
`{Thread, frame, satp, kernel-stack-top}`。不得在 formal entry 中单独 `csrw satp`再补账。
这个复合事务可使用一个短生命、crate-private prepared token 锁定全部 effect-free preflight，
但不增加长期 scheduler 实体。Lifecycle 内部 Thread slot 仍保持表达 schedulable 的 `Ready`；
真正 `Running` 只属于 formal scheduler publication，不得复制第二套调度状态机。

Native trap transition 必须从 legacy `entry.S` 中抽取为两个互斥 artifact 共用的汇编机制：
legacy 与 formal 各自保留 `_start`，但共用寄存器 save/restore、`sret`与 idle trampoline。
current projection 通过 artifact-private hook 或指向权威字段的链接别名取得，不能再复制一组
formal `CURRENT_*`。Formal trap dispatcher 独立调用 `ProductionRuntimeAuthority` 与正式 ABI
mechanism，不得引用 `proc.rs`、legacy `trap.rs`、PID/scenario 或旧 syscall。在 timer/idle 门完成前
保持所有 `sie` cause 关闭；同步 VU ecall 可以通过已安装的 formal `stvec` 进入。

ordinary SYSTEM root 的 terminal transaction 还要跨越两个明确的栈域。源 Thread 栈只允许完成全部
只读预检、current/hardware/cause 最终核验，并把 D90、formal publication、AddressSpace switch、
expected wake 与 bounded wake staging 逐项写入同一 kernel-private scratch；scratch 在所有字段就绪前
只是 `Writing`，不会提交 lifecycle、ledger、Endpoint、WaitCore、VM 或 scheduler effect。全部验证通过后
才发布为 `Armed`，汇编入口在 `sie=0/SIE=0` 下先把 `sp` 切到既有 256KiB kernel idle stack，再把它推进为
`Consuming`并开始第一次 D90 mutation。后半必须原位消费 scratch 中的 token，固定按
`D90/fault freeze -> Endpoint Closing -> Wait/ledger -> Frozen assertion -> future wake ->
AddressSpace/hardware -> successor Running 或 resumable idle`提交；不能把 aggregate 重新搬回栈，也不能
在切栈后 lookup、preflight、返回 `Result` 或重新选择 successor。

这个 scratch 只有 `Empty -> Writing -> Armed -> Consuming -> Empty`，属于 single-vHart、interrupt-masked
事务的短生命搬运槽，不是 authority、journal、恢复相位或第二把锁。`Writing/Armed/Consuming` 中发生任何
意外 trap、重复 arm 或 identity 漂移都 fail-stop；成功尾段只有在所有 token 已消费、successor/idle
publication 已写入以后才能回到 `Empty`，随后才允许 `formal_restore_leaf` 或 resumable idle 重新开放
trap。未来启用多 vHart 时必须把同一规则提升为 per-vHart scratch 或同一 runtime gate，不能共享这个
M1 单槽。

legacy 纵向路径已经通过完整 QEMU VERIFY 的 preempt/yield、IPC wait/wake、fault/exit 和
双 workspace 测试生成回归；formal storage/publication 另有 host 对抗测试和 RISC-V/ELF 验证，不能借用
legacy QEMU 日志声称 formal trap 已运行。系统仍尚未通过“两 Thread 同进程”“最后 Thread 1→0”与
多 hart 竞争。因此实现状态是 `IMPLEMENTED`，不是目标状态机已经 `VERIFIED`。

单所有权不变量与 guest 调度一致：一个 Thread 任一时刻恰好位于某 hart 的 Running、一个 ready queue、一个 WaitId、ThreadExited 或 FrozenForProcessExit 之一。preempt/yield 必须先把旧 Thread 从 Running 原子移回 Ready，再选择下一项；wake 只能把 exact Waiting Thread 放回 ready queue 一次。跨 hart wake 只更新目标调度队列并经内核 IPI/kick 边界提示目标 hart，不能直接改写另一个 hart 正在运行的寄存器帧。

M1 single-vHart formal实现不新增第二个ready-queue实体：`FormalPublicationState.threads[]`中的
`ThreadState::Ready`就是唯一bounded Ready集合。由当前Thread发起的调度点按“严格从当前slot后一项开始、
到末尾后回绕”的稳定顺序扫描其它Ready Thread；存在其它Ready时不得重新选择当前Thread，不存在时才允许
当前Thread在同一提交门内`Running -> Ready -> Running`并取得成功回复。这个规则使连续Yield形成有界
round-robin，不需要持久cursor，也不会因PM通常位于低slot而饿死child。idle没有current slot，恢复时从最低
合法Ready slot开始；第一次恢复后仍回到上述current-relative顺序。未来若profile证明O(ThreadCount)扫描或
公平性不足，只能在同一publication owner内替换成有界队列，不能让WaitCore、PM或另一个表复制Ready真值。

当前Running Thread随Process D90一同冻结时仍复用同一顺序，而不是退化成idle-origin扫描：scheduler把该
Thread的原slot只作为本次短事务的只读锚点，排除退出Process的全部Thread后，从锚点后一项开始回绕选择
首个Ready候选；不得重新选择已经冻结的Thread，也不得因为PM通常位于低slot而优先选择PM。没有合法候选时
进入可恢复idle，后续IPC、timer或device wake仍从最低合法Ready slot恢复。这个锚点不持久化为第二个cursor。

上述普通 Yield、D90 successor 与 idle 规则之外，formal 当前另有一条受限的事件就绪抢占边：在
InvokeStart、外部中断、provider Reply 的终结唤醒，以及 provider Receive 完成用户拷贝并 Delivered
恢复时，只从本次已整体预检的 future-wake batch 中选择最低槽号、且不是 current 的 waking Thread。
批外已经 Ready 的 Thread 不参与；空 batch 或只有 current 的 wake 保持原 current restore。它不改变普通
Yield 的候选集，也不改变 D90 successor 或 idle 的选择。事件边在首个相关提交 effect 前固定 target、
exact source/target generation、frame、AddressSpace、vHart 与 lifecycle/VM switch token；随后 exact
提交整批 wake，再沿 Running→Ready、prepared AddressSpace switch、target Ready→Running 的不可失败尾段
恢复目标。已选 target 的权威校验失败时 fail-stop，不回退到 current。Ready 仍只有
`FormalPublicationState.threads[]` 一个真值；WaitCore winner、原 trap frame 和 current tuple 均不重选或
重建。external trap 保留自己的异步边界：不推进 `sepc`、不写 syscall `a0..a3` reply，也不把 current
改成 Waiting；terminal-only D90 route 不走这条抢占边。

每次选择都先只读固定source与target的exact Process/Thread generation、state、frame、kernel stack、
AddressSpace/satp、vHart以及lifecycle AddressSpace-switch token；全部可失败验证在推进syscall frame、改变
Thread state或写硬件satp以前完成。提交尾段先把调用方reply写入其kernel-owned frame并只推进一次`sepc`，
再把旧Running变为Ready或Waiting，完成prepared AddressSpace/hardware切换，最后把已选Ready变为Running并
一次发布current五元组。相同AddressSpace的线程切换可以省略硬件root变化，但不能省略publication身份转换；
不同AddressSpace必须经同一lifecycle/VM composite，禁止scheduler直接写satp后补账。

WakeBatch不是ready queue。scheduler必须先对整批WaitId做零副作用预检：每项唯一、generation全等、Thread
确为`Waiting(Some(id))`且WaitCore已有exact terminal result；随后才逐项消费result、写入各自已推进过的saved
frame并发布`Waiting -> Ready`一次。`Registering`竞态仍由`commit_wait`直接返回，不能出现在WakeBatch中。
批中任一identity漂移都必须在第一项消费前拒绝；开始消费后的尾段只能不可失败或fail-stop，不能留下“结果已从
WaitCore删除但Thread仍Waiting”的半状态。选择下一Thread发生在整批交付之后，WaitSource只决定谁获得Ready
资格，不能指定CPU目标，也不能被PM用来私有调度某个root。

LaunchOperation 在 Prepared 阶段建立初始 Thread 的 PC、stack/TLS mapping attachment 和 execution class；StartCommit 才允许它从 Created 进入 Ready。后续 Thread 默认只能由所属 Process 持有的 process-local ThreadCreate right 创建：调用方先经 MM 建立并 commit stack/TLS，内核再校验 entry 位于当前 executable MappingRecord、stack/TLS 属于同一 live lifecycle epoch、权限满足 W^X/guard 要求，并原子安装 thread attachment。外部 ProcessHandle controller 可以请求 stop/freeze，却不能指定一个 PC 向别人的地址空间注入线程。

BootServiceSet root 也不绕过这条 Thread 发布边界：每个 root 只有在自己的 StartCommit
后才可调度。SYSTEM MM 的 initial Thread 可以在完整 `BootWired` 闭包上运行，但其服务状态
仍是 `StartedNotReady`；只有 `BootMemoryHandoff` 联合提交导入 boot memory registry、永久
退役 materializer 并发布 Ready 后，依赖 MM 的 root 才可由 PM 提交。handoff 不改写任何
Thread PC/SP 或 InitialLayoutSeal，不能借“接管内存”重新定位正在运行的 root。

Thread 数量、kernel stack、FaultWait、wait registration 和调度预算同时受 Process/workspace quota 限制。创建失败不会留下 Ready Thread 或只安装了一半的 stack attachment；create 与 D90 freeze 共用 lifecycle gate，freeze 先提交时返回 `ProcessExiting`，create 先提交时新 Thread 必须进入 D90 snapshot。

`thread_exit(status)` 只终止当前 Thread并发布不可伪造的 `ThreadCompletionRecord`。初始 Thread 返回不自动杀死仍在工作的 sibling；最后一个 live Thread 退出时，内核以 live-thread count 的唯一 `1 -> 0` 转换创建一次 ProcessExitOperation，进入 D90。并发的两个最后退出候选不能发布两个进程退出事实。任一 Thread 显式 `process_exit_declare(status)` 则按 D90 冻结全部 Thread；之后其他 Thread 没有继续跑 destructor/cleanup 的机会。

ThreadId/ThreadHandle 必须 generational。具有 Wait right 的 ThreadHandle 可以观察 completion，completion record 在所有合法观察者释放 handle 或 Process 最终回收前保留；join 不是读取可复用 slot 的瞬时状态，也不因第一个 waiter 读取就让其他授权观察者看到 NotFound。未处理的 MemoryViolation、非法指令和其他同步硬件异常默认终止整个 Process，因为 sibling 与 faulting Thread 共享可能已经损坏的地址空间；语言 panic 可以在 runtime 内 catch 或转换为 thread_exit，但不能伪装内核 fault。

### 2.21.3 一个 wait core，既有 typed handle 直接成为 source

初期不建立持久 `WaitSet`、kernel mutex、semaphore、condvar 或一套新的公共 WaitHandle。每种已经存在的 typed object 只要需要等待，就在内核内部提供统一的 `WaitSource` 契约：stable generational `WaitKey`、当前 readiness predicate、单调 `ReadinessSeq`、有界 waiter registration 和 revoke/death 终态。

用户 ABI 的抽象是：

```text
wait_many(
  specs: bounded WaitSpec[],
  deadline: AbsoluteMonotonicDeadline
) -> ReadySet | DeadlineExceeded | Cancelled | SourceError

WaitSpec =
  HandleReady(TypedHandle, InterestMask, ObservedSeq)
  | AtomicValue(LocalAddress, Width, ExpectedValue)
```

Endpoint receive readiness、Invocation completion、Process/Thread completion、stream credit 和 typed resource readiness 都通过它们原有 handle 暴露，不再包一层通用文件描述符或公共 WaitHandle。空 specs 加 deadline 就是 sleep-until。一个 Thread 同时至多有一个 active WaitId；spec 数、registration 内存和 source fan-out 都有固定上限并计入调用 Process，避免用巨型 wait array 或反复 attach/detach 消耗内核 reserve。

`WaitSet` 后续只有在真实网络/GUI/runtime 基准证明反复注册或 bounded wait-many 分片成为主要成本时才重新讨论。即使届时增加持久 multiplexer，也必须复用本节的 WaitSource、sequence、revoke 和 terminal CAS，不能再定义第二套唤醒语义。

`ReadinessSeq=u64::MAX`由通用WaitCore保留为source generation的唯一Terminal snapshot。普通provider publish
只能产生`1..u64::MAX-1`并在耗尽前隔离source；revoke/death直接把source推进到
`(u64::MAX, typed Terminal level)`，不使用当前值的`N+1`。同Terminal level的重试只返回原snapshot且不重复
wake，不同level拒绝；Terminal以后不能再发布普通readiness。对象authority必须先以Terminal终结并detach全部
registration，完成它自己的外部资源关闭与D90记录后，才销毁WaitSource并推进generation。`ProviderDead`
错误销毁只用于没有typed Terminal level的source，不能让同一对象同时维护两种终结顺序。

单 source 是 SYSTEM service 和普通 runtime 的高频路径，因此 Native ABI v5.1 在同一
`wait_control` 中提供 `WaitOne`：target、interest 和 observed sequence 直接使用已保留的
`a3..a5`，不要求调用方先制造一个只容纳 32 bytes 的 Buffer。它只是单项
`WaitSpec` 的 canonical inline 编码；进入内核后必须与 `WaitMany` 走同一个
`WaitCore` prepare/commit 路径，并有 fast/slow 等价测试。2–16 项仍使用不可变
`BufferHandle`，空集合仍表示 sleep-until；不增加 WaitSet、BufferFactory 或 boot-only
descriptor object。

成功结果必须同时返回同一 source snapshot 的 `ReadinessSeq` 与当前 32-bit readiness level；
`a3` 低 32 位保存 spec index，高 32 位保存 level。sequence 变化即使当前 level 不匹配也允许
spurious success，所以 zero level 合法，调用方更新 expected sequence 后继续等待。非零 level
同样只是竞态观察：它告诉调用方应该尝试哪一个 typed operation，但 object authority 仍在操作
入口重查 exact state。若只返回 sequence/index，一个含多个 interest bit 的 WaitSpec 无法知道哪个
predicate 成立，只能以副作用调用猜状态或再次阻塞；因此 level 不是便利性附加字段，而是统一 wait
抽象闭合可用性的必要输出。WaitCore 只复制 object authority 提供的 bounded level，不解释各 bit。

#### WAIT-1 当前实现切片：先固定 lost-wake 和 terminal 边界

`sos-kernel::wait::WaitCore` 已经实现一个固定容量的机制内核，并已接入 production
Thread bind/freeze/unbind 生命周期。formal C3 的PM permit阻塞、MM Endpoint timed WaitOne、idle/timer恢复和
MM Ready唤醒PM已经接入production trap/scheduler；ordinary Invocation/Device WaitOne、post-MM child permit
wait、current-relative Ready-thread选择与无候选时的resumable idle也已经接入受限formal C3路径。
PM/MM prepared wait在首个WaitCore mutation以前会最终重验原current execution、HandleTable snapshot、
capability/revocation、WaitSource与generation。受限正式接线仍不能外推为普通WaitMany、通用
Process/Thread source、Waiting状态下的通用D90联合终结、AtomicWait、运行期抢占、多 hart wake或普通用户
执行闭包已完成；也不能仅凭单个formal handler frame宣称256KiB Thread stack安全。
WaitCore内部只保存
generational `WaitSourceId`、每 Thread 一个 `WaitEntry` 和有界 registration pool；
`prepare_wait` 先做全量校验、第一次 poll 与 registration 容量预检，再把 entry 置为
`Registering`，`commit_wait` 二次 poll 后才允许进入 `Waiting`。任何 source ready、
deadline、cancel、revoke、provider death 或 freeze 都只能赢得一次
`Registering|Waiting -> Terminal` 转换。source 销毁也必须先完成这个转换和 detach，
再推进 source generation。

Wait core 同样不能把“调用者是内核代码”当成 Thread 身份证明。Thread table 发布
exact slot/generation 时必须先 `bind_thread(ThreadKey)`；之后 prepare 只接受这一个
绑定。finalization 的 `unbind_thread` 会拒绝仍处于 `Registering/Waiting` 的 Thread，
所以 D90 必须先用 `ProcessFrozen` 赢得 terminal 并 detach。Terminal result 在正常
返回路径由 `take_result` 消费，在 Process 已冻结时则允许由内核随 Thread 一起丢弃；
slot 绑定到新 generation 后，旧 ThreadKey/WaitId 只能得到 `StaleHandle`。这条规则
使 Thread slot ABA 和 WaitId 自身的 generation 成为两层独立校验，而不是依赖调用
顺序碰巧正确。

跨多个source的prepared wait-event事务必须真正是两阶段提交，而不是“preflight过，所以commit里调用
`Result::expect`就算不可失败”。preflight要保存每个source的before/after、按输入顺序决定的唯一winner、
exact WaitId/owner/generation/result和最终WakeBatch；commit先统一断言全部before，随后只机械写after、
terminalize并detach保存的WaitId，不能重新定位source、遍历业务规则或调用普通publish/destroy入口。
formal scheduler消费未来wake时同样只允许对保存preview做不可失败exact consume，不能在第一个event mutation
以后重新`preflight_take_result`。

Terminal exact replay还有一条单独规则：它是`ObserveTerminalSnapshot`，不是幂等publish的别名。观察要求
source已经处于指定generation、terminal sequence和level，且没有active registration；不满足就说明前一次
联合事务没有完整线性化，必须fail closed。相反，Fresh Active失败才有权把Live source推进为Terminal。
当event preview需要先模拟Process freeze时，B3e专用入口必须借用同一
`PreparedWaitFreezeBatch`来证明排除集合；通用raw ThreadKey接口继续允许“同slot但不同generation不被排除”，
两者不能互相偷换。

`PreparedWaitFreezeBatch`必须绑定每个pending Wait的完整canonical registration shape，而不只是总数：每个
`spec_index`只能出现一次，且对应的`WaitSourceId`必须与WaitEntry保存的spec全等。final revalidation必须拒绝
missing、extra、duplicate、同数量置换和source ABA。publication与freeze proof还要对完整ThreadKey集合双向
全等；没有pending Wait的Thread同样属于D90集合。正式路径只接受WaitCore等待态，legacy IPC wait不能折叠为
同一`Waiting`证据。lifecycle publication完成冻结后，formal terminal publication只做exact assert与token阶段
推进，不再第二次写`Frozen/None`；否则后者会掩盖前一authority的缺失或撕裂。

这里需要注意当前代码中的“terminal CAS”是语义，不是假装已经解决了 SMP：host
首切片在同一个可变 gate 内串行化全部状态变化；多 hart 接入时必须给这同一个状态机
增加锁或原子 transition，并继续保证 source state、registration detach 和 ready-queue
publish 的线性化顺序，不能另写一个绕过二次检查的 wake fast path。只有状态原来确实是
`Waiting` 的 WaitId 才进入 `WakeBatch`；`Registering` 时 ready 的 Thread 仍然 Running，
由 `commit_wait` 直接取得 terminal result。D90 freeze 获胜时则只 detach，不允许把
Thread 放回用户态 Ready。

当前 result 保存在 kernel-owned entry，wake path 从不保存或写入用户 VA；空 specs
已经表达 sleep-until，ClockEpoch、registration exhaustion、重复 source、stale source
generation 都有结构化结果。formal `prepare_wait_control` 也已经把 ABI target 接到这条
路径上：先用当前 Process 的 BufferHandle Read grant 读取 `count * 32` 的有界前缀，
按显式 little-endian 解码每条 `WaitSpec`；再对每个 target 重查 local handle 的
type/generation、grant deadline/revocation，由 exact object interface 解释 Wait right
和 interest mask。这个解析阶段只允许查询既有 facet，所有条目通过前不得创建 source、
挂 registration 或发布其他 effect；不同 handle 即使最终落到同一 WaitSource，也由
core 在 mutation 前按重复 source 拒绝。

deadline 不再要求每个子系统保存自己的 timer。WaitCore 直接扫描同一组 bounded
per-Thread entry：`next_deadline` 只比较 Registering/Waiting 的绝对 deadline，并在
发现混合 ClockEpoch 时返回 `ClockEpochMismatch`；调用方先以当前 epoch 执行
`expire_due`，让旧 epoch wait 进入 terminal，再查询最近期限。到期的 Registering
Thread 仍在 kernel 调用路径，只保存 DeadlineExceeded/ClockEpochMismatch 供
`commit_wait` 观察；只有此前真正 Waiting 的 WaitId 才进入 WakeBatch。初期 Thread
上限固定，确定性 O(ThreadCount) 扫描比新增 timer wheel 更少状态；真实 profile 证明
扫描成本成为瓶颈后才可在同一 API 后替换数据结构。formal C3 已将最近期限接入受限
production timer/idle 路径；普通 scheduler 的通用 timer routing、运行期抢占和多 hart
timer/wake 仍未闭合。

formal C3 的首次 timer/idle 接线必须由 SYSTEM MM 的 pre-Ready Endpoint `WaitOne`
驱动，并保持与上述通用语义完全相同。实现顺序固定为：先开放 MM 当前执行身份下的
`BootMemoryHandoff::ImportWindowDescribe`、Clock、`ProcessSelf::SnapshotControlBuffer`
与 typed `Close(Buffer)` 同步路由；随后才允许 Endpoint wait 进入 `Registering -> Waiting`。
这个 wait 不能依赖 `deadline = now + 1` 在 trap 开销中“碰巧已经到期”，不能改成 dispatcher
直接观察空队列后伪造 `DeadlineExceeded`，也不能为了启动方便增加 boot-only poll operation。

真正进入 `Waiting` 时，同一个 scheduler/VM gate 必须先保存已推进一次 `sepc`、尚未写入
结果的 MM frame，再提交 `MM Running -> Waiting`、`MM AddressSpace -> kernel/idle domain`
和 current tuple 清空。只有这些事实已经一致，kernel-owned idle context 才可从 WaitCore 的
`next_deadline` 编程 machine timer；编程前后都要以同一 ClockEpoch 再执行 `expire_due`，封住
deadline 已经过期或在 timer arm 窗口到期的竞态。timer terminal CAS 返回的 WakeBatch 必须
恰好包含此前 Waiting 的 MM WaitId；scheduler 取得 kernel-owned result、把它写入已经推进过的
saved frame，消费 WaitId，将 MM `Waiting -> Ready -> Running`，再以一条预检后的
`kernel/idle -> MM AddressSpace` 边恢复。超时、Endpoint readiness、provider death 和 D90 仍竞争
同一个 terminal CAS，任何一方获胜后都不得二次写 frame、二次入队或重新执行 ecall。
exact WaitId 直接保存在既有 formal Thread publication 中：`Waiting` 必须携带 `Some(WaitId)`，
`Ready/Running/Frozen` 必须为 `None`。WaitCore仍是deadline、registration和result的唯一owner，Thread
只保存把scheduler状态与该kernel-owned wait关联起来所必需的generational identity；不得再增加全局
pending-resume slot、复制frame或建立第二张formal scheduler表。PM等待child StartPermit与MM本次
Endpoint wait遵守同一规则，因而后续MM Ready唤醒PM无需从slot号或当前phase反推WaitId。

MM第一次Ready已经使用这条通用关系闭合精确恢复：scheduler先从当前MM execution和PM receipt形成
MM到PM的AddressSpace切换计划，再要求PM publication中的`Waiting(Some(wait))`与WaitCore中canonical
block-driver StartPermit source的唯一registration全等。handoff/MemoryControl/ledger Ready提交产生的
`WakeBatch`必须恰为`[wait]`；结果只消费一次。MM frame获得BootRootReady的Success并推进本次ecall，PM frame
只获得早先WaitOne的结果，不二次推进旧ecall。publication与VM尾段固定为MM Running→Ready、PM
Waiting→Ready、切换AddressSpace、PM Ready→Running；任一身份或WakeBatch漂移都fail-stop，不能在不可逆
Ready提交后返回普通可恢复错误。该专用trap证明只解决第一次MM→PM恢复，不构成通用ready-thread选择器；
post-MM root运行仍必须通过正式scheduler语义闭合，不能继续增加按root硬编码的切换分支。

因此启动期存在两种不可混同的permit/endpoint wait边。第一种是一次性的pre-Ready特例：
PM在MM已StartCommit但尚未Ready时等待canonical block-driver StartPermit，唯一可运行目标是MM，
因而可以由受信BootGeneration事实同时证明等待对象与调度目标。这条边只允许该exact
closed-world形状，不是通用PM wait API。第二种是MM Ready之后的通用active wait：PM等待任一
已授权普通child StartPermit，或已Ready MM等待自身provider Endpoint时，waited permit/source/endpoint
只决定调用方是否进入Waiting，不能指定谁下一个运行。调度目标必须独立由上述
current-relative Ready扫描产生，再由lifecycle反查该target的exact StartFact并预检AddressSpace
切换；不得从permit所属root、Endpoint provider或WaitSource slot反推target。

active wait必须在WaitCore可能发布`Registering`以前，一次固定current Process/Thread/frame/stack/
satp/vHart、wait capability/source、independent Ready target、target StartFact与VM switch token。
formal PM/MM/sleep 的 prepared wait 把上述 current 五元组、HandleTable snapshot、resolved
capability/object/revocation 与 exact WaitSource 保存在短生命 token 中，production preflight 只
direct-output、commit 只 in-place；首个 WaitCore mutation 以前必须原位重验，此后 `prepare_wait_control`
不得再返回普通错误。zero-spec sleep 没有 WaitSource，仍须重验 trap 身份。若source在首次
观察时已ready，或在preflight后由`commit_wait`赢得ready race，结果必须是Immediate：只向当前
frame写canonical result并推进一次`sepc`，Thread仍Running，current五元组、VM active-hart与硬件
`satp`全部不变；不得因“没有其它Ready target”而拒绝一个已可Immediate完成的wait。只有
`commit_wait -> Waiting`才进入不可失败尾段：保存并推进source frame，发布Running→
Waiting(Some(exact WaitId))，提交prepared VM/硬件切换，最后发布selected target Ready→Running与
current五元组。当PM(0)在启动block(2)与rng(3)后等raw permit时，Ready集合是`{MM(1),
block(2), rng(3)}`，必须先选MM；MM随后等endpoint时才从`{block(2), rng(3)}`中选block。
这个顺序是统一扫描算法的结果，不是两条新的root-specific switch。

`Waiting -> Frozen` 不是可以只改 Thread 枚举值的局部状态转换。D90 必须在同一个联合预检中固定
Thread 上的 exact `WaitId`、WaitCore registration/result 与退出 operation，再由唯一 terminal CAS
终结或消费该 wait，最后才允许发布 `Frozen,None`。若 wait identity、source、generation 或 terminal
结果漂移，整个 freeze 必须零修改拒绝；禁止把字段直接清成 `None`，否则会在 WaitCore 留下失去
scheduler owner 的 registration/result。当前 formal `freeze_process_threads` 对正在 Waiting 的 Thread
尚未接入这条联合边界，因此只能由当前闭世界“D90 target 不是 Waiting”保护，不能作为通用 D90 已完成
的证据。

formal 的 PM-fatal `formal_kernel_idle_entry` 是 D90 成功后的不可恢复终态：它关闭中断并永久
停靠，不能改造成 scheduler idle。可恢复 idle 可以复用同一块 Rust-derived kernel-owned idle
stack，但必须有独立 entry/trap 契约，并且只在 current 已清空、AddressSpace 已切到 kernel
idle root 后编程 timer 或执行 WFI。这样 SBI TIME 的 HS 往返不会覆盖仍需 postcondition 的外层
VU trap CSR，也不会把 idle-domain 的 `sepc/scause/stval` 写进 MM 的 saved frame。
具体接线只新增独立的 `formal_resumable_idle_entry`；timer trap仍由唯一
`stvec=formal_trap_entry`接收，并在最早的`sscratch==0 + SPP=1 + current tuple全零`门处分流到
idle wake Rust入口。普通VU、uaccess marker与fatal terminal idle的分支保持互斥；不得安装第二个
VS stvec、第二份trap frame或把S-mode idle寄存器保存进MM的NativeTrapFrame。

RISC-V 虚拟化的位号必须按所属层解释：HiveBase 在 HS 侧接收物理 `sie.STIE`/STIP，并以
`hvip.VSTIP` bit 6 注入，同时用 `hideleg` bit 6 委派；SoS 处在 VS 侧，看到的是
`sie.STIE`、`sip.STIP` 与 interrupt cause 5，也就是 bit 5。不得把 legacy 路径对 bit 6 的
检查复制进新的 VS idle gate。HS 必须先通过 `set_timer(MAX)` 应答 STIP，再以 read-modify-write
置入 `hvip.VSTIP`；普通 SBI TIME ecall 只推进它自己的同步调用 PC，timer interrupt 不推进 PC。

formal raw-slot 路径不为这条 timer 链新建第二份 HS guest context。唯一 HS 保存/恢复 owner 继续是
`KernelBootstrapExecutionRecord` 内嵌的 `BootKernelTrapFrame`，唯一入口继续是
`_boot_kernel_trap_entry`；它已经绑定 decision hart、workspace、exact `hgatp` 和完整 VS register
image。SBI TIME 与物理 STIP 只能作为该现有 handler 的两个新分支加入：TIME 分支核对 exact EID/FID，
以 read-modify-write 清除旧 `hvip.VSTIP`、编程新 deadline，并返回 canonical `(error,value)`；STIP
分支先把 machine timer 置为 `MAX`，再以 read-modify-write 注入 bit 6，随后恢复同一个 VS idle
context。`formal_trap.rs` 的 bootstrap-fatal vector只覆盖正式 kernel entry 以前的失败，不能承载运行期
timer；legacy `GuestContext`、`CURRENT_GUESTS`、rotation dispatcher和它们的timer deadline同样不得被
formal generation引用。这样TIME返回和STIP恢复都保留唯一record ownership，也不会为单workspace
closed world制造第二套可调度guest状态。
正式entry还必须在首次进入VS及每次从record trap恢复时保持`HS sie.STIE`与对应
`sstatus.SIE/SPIE`交付契约；bootstrap阶段先以`stimecmp=MAX`消除早到中断。只增加handler分支却没有
打开该交付链，不得视为timer机制已接通。

这条首次接线可以只处理“当前无其它可运行 Thread、由 idle 等待最近 deadline”的闭世界事实；
它不等于已经完成运行中 VU 的时间片抢占、多 hart timer routing 或通用 ready queue。但它必须
使用正式 idle context 和 machine timer，不能在 trap handler 的当前 Thread kernel stack 上 WFI，
也不能复用 fatal halt loop。后续抢占扩展只能在同一 WaitCore、scheduler current publication 与
ASID switch 事务上增加来源，不能再定义第二套 formal-only deadline 状态机。

bind/cancel/unbind 已接入 production Thread create 与 exit freeze。D90 的 bounded BootRoot
退出和相关的十一根回收链已有 C4 Native/QEMU 验收；formal publication/WaitCore 也已有
exact ThreadKey 集合与 canonical registration shape 的 freeze 证明。两者都不代表普通
`Waiting` Thread 的通用 D90 联合终结已接通：当前 formal `freeze_process_threads` 对
`Waiting` 仍受限于闭世界“D90 target 不是 Waiting”的前提。C4 bounded BootRoot 退出证据
不能替代普通 Process/Thread completion 与 wait/D90 并发路径的通用验收。

WAIT-1 的 formal production 接线已覆盖受限 C3 路径：PM permit `WaitOne`、MM Endpoint timed
`WaitOne`、timer/idle 恢复、MM Ready 唤醒 PM，以及 ordinary Invocation/Device `WaitOne`、
post-MM child permit wait、current-relative Ready 选择和 resumable idle。PM/MM prepared wait
在首次 WaitCore mutation 前会重验原 current execution、HandleTable snapshot、capability、
object/source generation 与 revocation。formal scheduler 对 future wake batch 先整体校验，
再消费已固定的 terminal result 并写入 saved frame。这里的接线和受限验收不等于普通
`WaitMany`、通用 Process/Thread source 与 completion、Waiting 状态下的通用 D90、AtomicWait、
周期 timer/CPU quota 抢占、多 hart wake 或普通用户执行闭包已经完成；事件就绪抢占仅限 §2.21.2
所列 formal batch 尾部，不能外推为通用运行期抢占。源码顺序断言和 host WaitCore 测试
也不能单独证明这些运行路径。

WaitCore 将 result 保存在 kernel-owned entry，wake path 不保存或写入用户 VA。恢复时按
WaitId 精确消费 winning terminal result；对成功 readiness，sequence、level、spec index 与
user key 来自同一次 winning source observation。该观察可在 typed operation 前立即变化，
所以调用方必须由后续 typed operation 重查当前 authority/state，或带新 sequence 再 wait。
需要用户 copyout 的操作仍在恢复时按当前 MappingRecord 做有界、fault-safe copyout；映射
失效时返回结构化 fault/error，不得使用旧翻译。

### 2.21.4 防止丢失唤醒和重复唤醒

一次 `wait_many` 至少按下列顺序执行：

1. 校验全部 handle type/right/generation、AtomicValue mapping 和 deadline epoch；对重复 WaitKey 归一化或拒绝，不能重复扣 registration budget；
2. 读取 readiness predicate/ReadinessSeq；已经 ready 时立即返回，不先睡眠；
3. 预留当前 Thread 的 WaitId 和全部 registration 槽，再把 waiter 挂到 source；任何中途失败原子拆除已经挂上的项；
4. registration 完成后重新读取 predicate/sequence。检查和登记之间发生过变化时直接消费该变化，不进入 Waiting；
5. 与 D90 lifecycle gate 一起把 Thread 从 Running 提交为 `Waiting(WaitId)`；
6. source ready、deadline、handle revoke、provider death、显式 wait cancel 以同一个 `Pending -> Terminal(cause)` 线性化转换竞争；单 hart 可以由统一 gate 实现，SMP 可以使用锁或 compare-and-swap，但只能有一个胜者把此前确实 Waiting 的 Thread 入 Ready 一次，其余路径只做 detach/观测，不能再次 enqueue；
7. Thread 恢复 syscall 时按 exact WaitId 消费在线性化点保存的 winning `WaitResult`；成功结果中的 `spec_index`、`user_key`、sequence 和 level 来自同一次 winning observation，失败结果返回同一 terminal winner 的 status/cause。不得在恢复时重新 poll 并用较晚 readiness 改写 winner，或混合旧 sequence 与新 level。调用方再由对应 typed operation 重查当前 authority/state，或携带返回 sequence 重试 wait。

ready 是可重新检查的状态，不默认预留资源。例如两个 Thread 同时等待同一个 receive endpoint，都可能被告知 endpoint ready，其中一个先取走消息后，另一个 receive 得到 `WouldBlock` 并重新 wait；内核不能为了避免正常竞争把 readiness 偷偷升级成消息所有权。真正需要一次性所有权的对象应由它自己的 operation 返回 reservation/handle。

内核 wake path 只写 Thread 自己的 kernel wait-result slot，不再像当前 POC 一样切到另一个进程的页表或直接把消息写进对方保存的用户 VA。因为等待期间同 Process 的另一个 Thread 可能 unmap/CoW/回收那个 buffer；跨上下文写会把一个普通用户竞态升级成内核任意写或 panic。小结果可以从寄存器返回，大结果在 Thread 恢复 syscall 时按当时 MappingRecord copyout；copyout 不再合法时返回结构化 fault/error，不能使用旧翻译。

D90 freeze 与 wait terminal 竞争时，freeze 一旦提交就不再让该 Thread 返回用户态；它负责撤下所有 registration 并把引用纳入 exit attachment。source 在对象 revoke/reuse 前必须完成 waiter detach，generation 不匹配的 late wake 被丢弃并审计为 stale mechanism event，不能命中新创建的 Thread。

### 2.21.5 Invocation、timeout 和 cancellation 的关系

caller-side 异步 Invoke 返回 generational `InvocationHandle`，其 completion/error/revocation 是普通 WaitSource；阻塞式 Invoke 是 start+wait+take-result 的同语义包装，合格的同内核调用仍可按 D85 direct handoff。provider-side 一次性 ReplyHandle 与 caller-side InvocationHandle 不是同一个 handle。Invocation object绑定exact CallId、Endpoint epoch与request operation deadline；caller InvocationHandle的Wait/Cancel/TakeResult grant另绑定Start时Endpoint grant deadline，DelegatedCall再取已核验Reply grant的同ClockEpoch交集。operation deadline唯一决定Reply/expiry/Cancel terminal竞争，观察grant只决定这些caller操作还能否发起。

timeout/cancel 结束的是等待或调用 continuation，不自动回滚 provider 已提交的业务 effect：

- reply/cancel/deadline 谁先在线性化点获胜，决定 caller 看到的 invocation terminal result；
- reply 已提交后到来的 cancel 返回 AlreadyCompleted；cancel 先提交后旧 ReplyHandle 失效；
- provider 是否已经修改文件、safe state 或设备队列，只能由该 OperationId 的幂等/事务契约回答，不能从“caller 没等到 reply”反推；
- 只取消 `wait_many` 不等于取消 Invocation。调用者必须显式消费 InvocationHandle 的 Cancel right，否则 operation 可以继续并在稍后完成；
- Process D90 会撤销/转移它拥有的 InvocationHandle 和 ReplyHandle attachment，不能留下指向已销毁 Thread 的 continuation。

Endpoint/Reply source handle之后Close或Restrict不追溯收窄已经mint的Invocation grant；其
generation、revocation与固定rights/budget/depth仍照常检查。grant deadline沿用inclusive边界，
但operation在`now >= operation deadline`时仍由deadline terminal获胜。Invocation Close没有
deadline且不使用grant。Send没有caller observation handle，其审计digest以operation deadline
编码确定的无额外观察授权值。

#### IPC-1 当前实现切片：Invocation 对象先贯通唯一 wait core

当前 `sos-kernel::invocation` 已经把这一语义落为 fixed-capacity、typed generational
对象，而不是继续复用 PID `Message`。每个 live Invocation 固定保存：

```text
CallId = invocation object slot + generation
CallerProcess ObjectRef
ProviderProcess ObjectRef
Endpoint ObjectRef + nonzero EndpointEpoch
finite BootMonotonic Deadline + ClockEpoch
RevocationStamp
ImmutableRequest { ExpectedInterfaceRevision, OperationId, InlineCount, InlineWords }
WaitSourceId
Pending continuation reference + handle/queue/Reply references
Pending | Terminal(transport status, provider status, inline words)
```

创建原语接收 `now`，在分配对象槽或 WaitSource 前拒绝已到期 deadline 和跨
ClockEpoch；因此未来 Endpoint dispatch 不能先发布调用、再等 timer sweep 修补一个
本来就不应开始的 operation。初始两个引用分别属于即将交给 caller 的
InvocationHandle 和 kernel-owned Pending continuation。关闭最后一个用户 handle
只减少前者，不会把 Close 偷换成 Cancel；provider 仍可完成 operation。terminal
transition 释放 continuation 引用，无观察者时立即销毁 WaitSource 并推进对象
generation；仍有 duplicate handle 时 immutable inline terminal record 保留到最后一个
引用释放。

底层 `reply` 只能由当前 composite ReplyHandle 消费路径调用，不是接受用户自报字段
的 ABI。它除 exact Invocation generation 外，还逐字匹配当前
provider Process ObjectRef、Endpoint ObjectRef 和 EndpointEpoch；任一不符均在 effect
前返回 `OperationDenied`。Reply、显式 Cancel、deadline/ClockEpoch 和 provider death
使用同一 `Pending -> Terminal` 提交点，先到者发布 Invocation Terminal readiness，
后到者只得到 `AlreadyCompleted`，不能覆盖既有结果。Reply 到达时若当前时刻已经达到
deadline，deadline terminal 获胜，provider status 不再发布。

`InvocationAuthority` 同时持有 Invocation arena 和 WaitCore，是当前单 hart 的联合
authority gate。terminal readiness 发布、registration detach、Waiting Thread 唤醒、
continuation release 与零引用 source 销毁都在这个 gate 内完成；SMP 只能给同一边界
加锁/原子化，不能拆出独立 reply fast path。Invocation 的 wait facet 只接受带
`Invocation.Wait` right 的 grant，且 interest mask 当前只能是 `Terminal`。因此
猜中 raw handle、CallId、provider PID 或 WaitSource 数值都不构成调用/回复/等待权限。

这一切仍不是完整 IPC。terminal status/inline 是可重复读取的 immutable
fact；result handles 则已先为 caller 预留 slots，并把 ReplyHandle 一次消费、
Invocation terminal 与 Move/Delegate/DelegateExact publish 收束在同一 composite gate，只能由
object-level one-shot `TakeResult` 取得。trusted provider 目前仍只由 exact Process
ObjectRef 表达，caller/provider HandleTable 也仍由 host composite 调用者传入，
还没有从完整 ExecutionContext 与 production Process registry 自动导出。完整
CallContext 已固化 root sealed origin、逐跳 current sender、继承 charge owner、content-addressed
caller table snapshot、exact invocation grant、delegation chain digest 与共享 audit trace；
每个 root/DelegatedCall hop 的固定成本 audit capsule 已随 Invocation 原子预留、提交终态，
并按独立 AuditEventId 有界排空。固定维度 BudgetSet、parent sibling reservation 与
per-origin/provider-policy ledger 也已闭合，但尚未接入 scheduler/MM/device 的实际消费。
AUDIT-1 持久 drain/SYSTEM reserve、跨子系统 resource charging、reclaim reserve、D90 snapshot、
production object routing/trap 和 direct handoff 仍未实现。
host Blocking 融合已等于 Start/wait/TakeResult。当前切片已证明
InvokeStart/Send/Receive/Reply/TakeResult 的对象生命周期、回复防伪、
单向事件入队背压、双向 attachment 所有权与 WAIT terminal 可以共用一条机制，但不构成
production ABI cutover。

这一区分也适用于 page fault 和 shutdown：FaultWait 使用同一个内核 wait core 和预留槽，但它是 PagerBinding 内部机制，没有可交给应用的 WaitSpec；shutdown deadline 到期会触发上层 forced state transition，不是简单唤醒一个仍可继续工作的线程。

### 2.21.6 AtomicWait 的稳定身份

Native runtime 需要 futex 类的低成本同步，但用户 VA 只在当前 MappingRecord 中有意义，不能作为跨进程 capability 或全局 wait key。`AtomicValue(LocalAddress, Width, ExpectedValue)` 进入内核后解析为：

```text
AtomicWaitKey =
  MemoryObjectId + ObjectGeneration + ByteOffset + SyncEpoch

WaitRegistration additionally binds
  ProcessId + ThreadId + MappingId + MappingEpoch
```

内核只允许自然对齐、受支持宽度、当前可读且带 `AtomicWait` 权的 mapping。普通同进程 anonymous MemoryObject 可以承载线程同步；跨进程使用必须来自双方获授权的 shared MemoryObject/SharedRegion，不能因为知道相同 VA 数字就互相 wake。waker 也从自己的 mapping 解析到同一个 object/offset 后才能 `atomic_wake_one`/`atomic_wake_n`。

wait 时先以原子方式读取值：不等于 ExpectedValue 就返回 `ValueChanged`；相等才按 §2.21.4 登记并再次检查 sequence/value。wake 只是性能提示，允许 spurious wake，用户库必须循环读取条件。unmap、permission revoke、object destruction、mapping epoch 变化会取消该 registration；PrivateCow 后的 waker 解析到新 MemoryObject，不再错误唤醒旧共享对象的 waiter。需要跨进程长期同步的区域必须明确使用 non-CoW shared contract。

初期不实现 PI-futex 或让内核解释 mutex owner。AtomicWait 没有可信 owner，恶意/死亡线程也可能永远不 wake，所以 pager、PM、shutdown、reclaim reserve 等 SYSTEM 关键闭包不得依赖普通共享内存锁获得 liveness；跨服务关键链使用 typed IPC、deadline 和 D85 的有界 budget/priority donation。用户库可以在 Process 内构造 mutex/condvar/semaphore，但其业务正确性仍由库负责。

### 2.21.7 BootMonotonic、workspace 时间视图与 deadline

内核安全时间不是 wall clock，而是 machine generation 内的：

```text
MonotonicInstant {
  ClockEpoch,
  Ticks
}
```

HiveBase 维护 `BootMonotonic` 权威并向 SoS kernel 提供 timer deadline/now 机制。ClockEpoch 在无法证明连续性的 machine reboot、timer source reset 或恢复边界推进；不同 epoch 的 instant 禁止直接比较。所有 kernel wait、IPC deadline、runtime CAP expiry、shutdown、reclaim 和 restart backoff 使用绝对 monotonic deadline，relative duration 只在 libOS/runtime 读取 now 后转换一次，避免层层转发累积漂移。

M1 不为 ClockEpoch 再维护一份掉电后可能分叉的计数器，而是固定
`ClockEpoch = checked_u32(durable boot_attempt)`。`boot_attempt` 必须已经由 HiveBase 的
boot-control WRITE+FLUSH 事务提交，并经 exact InventoryBound 进入 SoS ledger；禁止由 SoS、VU、
slot header 或内存变量提供，也禁止截断、取模或 hash 到32位。`u32::MAX` 是最后一个可启动的
attempt，下一次启动在认证 source 和铸造 handoff 之前以 counter exhaustion 失败。ticks 来自
HiveBase 通过 `hcounteren.TM` 明确授予当前 VS kernel 的 machine counter view；这不等于向普通 VU
开放 raw `rdtime`。一次 boot attempt 内 epoch 不变；若 timer reset、resume 或平台异常使连续性无法
证明，必须终止当前 generation 并以新的 durable attempt 重启，不能在已有 handle、wait 和 deadline
仍存活时原地换 epoch。

BootServiceSet root 通过 machine policy 授予的 root-bound `Clock` view 读取这份
snapshot。Native ABI 的 `Clock::Now` 是无 deadline 的 typed local operation：先重查 exact
handle/grant/revocation/owner/facet activation，再返回与本次鉴权同一份
`(ticks, ClockEpoch)`。它不调用 VU provider，也不能用另一次读取的 ticks 为已完成的
grant 检查盖章。runtime 以返回值 checked-add 相对 timeout，之后所有阻塞操作只接受
绝对 deadline。

普通 VU 看到的是当前 workspace 的 monotonic view：它可以有固定 offset 和受 policy 限制的分辨率，但必须单调、可由内核无歧义转换到 BootMonotonic。该时间在 workspace 被后台化、停止调度或有界 freeze 时继续前进；恢复后已经过期的 timer/CAP/lease 立即按过期处理，不能通过主动冻结自己延长授权。跨 workspace Invoke 不信任 payload 中的绝对 ticks，kernel/gateway 把已经校验的剩余 deadline 重封进 CallContext，并且只能缩短。

高精度 raw `rdtime` 默认不直接开放给普通 VU，避免绕过 workspace time view 和分辨率策略；基线用 syscall/只读受控 time view，只有基准证明读取开销显著时才增加可校验的只读 fast page。wall clock、时区、日期和 NTP 校时属于用户态时间服务，可以跳变或不可用，不能直接决定内核 timeout、D99 clean shutdown、CAP 是否仍有效或资源是否可以复用。需要“某个现实日期到期”的长期授权，未来由持久授权服务重新求值；当前 runtime deadline 在 reboot/ClockEpoch 改变后失效，而不是猜测新旧 wall time 的对应关系。

初期不增加公共 Timer 对象。runtime 自己维护 timer heap，把最早 absolute deadline 交给 wait_many；周期 timer 也由 runtime 依据原始 phase 计算下一次绝对时间，避免每次 `now + period` 累积漂移。内核只从实际 Registering/Waiting Thread 的 bounded entry 导出最近期限；当前固定 Thread 上限下直接扫描，只有 profile 证明有必要时才在同一语义后替换为 queue/timer wheel。deadline 到期始终走统一 terminal CAS。

### 2.21.8 调度预算、唤醒和真正的 idle

ordinary持久资源策略采用workspace → user → instance的共同上限。CPU按所有可归因
Running区间的执行时间之和计量，持久单位为纳秒；同一workspace的父子规则使用相同
非零周期，不按平均速率比较不同burst。窗口随BootMonotonic推进，spawn、freeze、
前后台切换和新Assembly不重置它；未用周期额度不结转。换算须消费认证timebase，不能
硬编码counter频率。进程/线程/handle/内存/queue的同时占用不随窗口清零；具体字段及
静态/运行检查分工见[资源策略设计](../../../openspec/changes/poc-to-target-cutover/resource-policy-design.md)。
该持久选择检查不等于scheduler实际metering或跨scheduler/MM/device结算已经接通。

wake 只使 Thread 具备 Ready 资格，不凭空增加 CPU budget、提升 priority 或改变 workspace quota。IPC direct handoff 的 donation 仍服从 origin budget、priority ceiling、deadline 和调用深度；调用完成/取消后未用预算归还，不能被 provider 永久保留。AtomicWait 因为没有可信 owner，不进行隐式 priority inheritance。

SYSTEM root 使用与普通 Thread 相同的调度状态机。BootServiceSet 可以为 pager、PM、shutdown/reclaim control path 明确预留有界 recovery CPU budget、priority ceiling 和每周期上限，这解决的是“资源压力时仍能推进恢复”，不是授予 SYSTEM 无界自由执行。reserve 使用和耗尽必须计数/审计；reserve 仍无法推进时按相应 generation unhealthy/forced path 升级，不能无限抢占普通 workspace。

当前 formal 已接入 §2.21.2 所列事件尾部的受限 readiness preemption；它按本次 future-wake batch 切换，不是时间片或 quota 抢占。timer 当前用于 idle deadline 恢复，运行中 Thread 的周期 timer routing、CPU 计量与 quota 强制让出仍未闭合；CPU budget 的持久策略描述不证明 scheduler 已完成实际计量或跨 authority 结算。

当 ready queue 为空时，内核读取最近的合法 wait deadline，编程 timer，然后进入 WFI/平台 idle；IPC、timer、device interrupt 或跨 hart kick 重新产生 Ready Thread。`所有线程 Waiting` 是事件驱动系统的正常状态，不再等同于内核死锁并 halt。真正的死锁/饥饿由有界 watchdog、等待图诊断和服务 health contract 报告，但诊断不能凭“当前没有 Running”直接关机。没有任何未来 deadline 的系统也可以等待外部 interrupt；机器掉电只能走 D99 显式 operation 或 fatal policy。

idle 不能实现成 trap handler 内调用当前 `halt()->wfi`。trap 临界区仍关闭中断，且
CORE-1 把 kernel-domain trap 定义为确定性 panic；在这个域里睡眠既没有可恢复的
Thread ownership，也可能只积累 pending interrupt 而无法经过正确 trap return。
调度器必须先原子提交“没有 Running 用户 Thread + 当前 hart 进入 kernel-owned idle
context”，按 `next_deadline` 编程 timer，处理编程前后已经到期/已经产生 Ready 的竞态，
再从具有明确 trap-entry/return 语义的 idle domain 开中断并 WFI。wake 只把目标 Thread
入 Ready 并 kick idle hart；idle context 随后经普通 scheduler 选择并恢复 exact
Thread frame。错误终止的 `halt` 永远不参与这条路径，避免把 panic 停靠误报成系统
可唤醒 idle。

### 2.21.9 对抗性与失败矩阵

| 情况 | 必须发生的结果 |
|---|---|
| source 在检查后、registration 前 ready | 二次 predicate/sequence 检查发现变化，Thread 不睡眠 |
| 两个 source、timeout 与 cancel 同时到达 | 只有一个 terminal CAS 把 Thread 入队；恢复后精确交付该 winner 保存的结果，后续 typed operation 重查当前状态 |
| handle/Thread slot 已复用后收到旧 wake | generation/WaitId 不匹配，丢弃 stale wake，不能命中新对象 |
| 同 Process 另一个 Thread unmap wait output buffer | wake 不跨上下文写用户 VA；恢复 copyout 时重新校验 mapping |
| wait specs/注册资源耗尽 | 原子返回 ResourceExhausted，Thread 保持 Running；不得半挂 waiter |
| endpoint 被其他 waiter 先消费 | 当前 operation 返回 WouldBlock，调用者按新 sequence 重试 |
| AtomicWait mapping 被 unmap/CoW/revoke | registration 被取消或 spurious wake；旧 object key 不跟随到新对象 |
| Thread exit 与最后线程计数竞争 | 只有唯一 1→0 转换创建 ProcessExitOperation；ThreadId 不提前复用 |
| D90 与 wait/create 并发 | lifecycle gate 决定先后；freeze 后没有 Thread 返回用户态或新建成功 |
| workspace freeze 后恢复 | BootMonotonic 继续，过期 deadline 立即终止；不能延期 CAP/lease |
| wall clock 回拨/跳变 | 只影响用户态显示/策略重求值，不改变内核已有 deadline |
| SYSTEM recovery reserve 耗尽 | 结构化升级 unhealthy/forced，不无限执行、不静默饿死普通线程 |

### 2.21.10 当前 POC 的取代与迁移顺序

历史 `ProcessContext { regs, sepc, satp, state, queue }` 曾把 Process、唯一 Thread、IPC queue 和调度状态揉在一个固定槽里；`Running/Blocked/Exited` 同时承担线程调度和进程槽生命周期。CORE-1 已经拆掉这个结构，当前调度器只消费独立 Thread 的 Ready/Running/Waiting 状态；WAIT-1 也已有独立的 generational WaitId、registration、二次检查和 terminal 机制。不过 production IPC 还没有调用这个 core，仍直接经目标页表向等待 Thread 保存的 recv VA 写消息；全部 Waiting 仍被判为无可运行项并 halt，deadline 仍直接比较裸 `rdtime`，ThreadHandle、join、恢复时 copyout 与统一 lifecycle gate 也尚不存在。所以当前代码证明的是所有权拆分和 wait 机械状态转换，不构成 D100–D102 已经整体实现。

迁移顺序必须保持每一步可验证：

1. **已完成 storage/publication 切片**：legacy 拆出 Process/Thread/TrapFrame、initial Thread 和 per-Thread kernel stack；formal artifact 另行建立无 legacy 字段的唯一 publication storage，并实例化同一个 production runtime owner；
2. **已完成 wait/lifecycle 机制切片**：固定容量 wait core、registration 后二次检查、唯一 terminal transition、exact Thread bind/freeze/unbind、Endpoint/Invocation/Device/root-permit source 与恢复时 bounded copyout 已形成；formal trap 尚未开放；
3. 在 formal raw BootGeneration 闭包完成 PM-first publication 后，才做首个 Ready→Running、current projection 与 trap return；随后接入正式 bounded wait_many/AtomicWait/AtomicWake runtime route；
4. 引入 ClockEpoch、BootMonotonic/WorkspaceMonotonic 转换、absolute deadline queue 和 ready-empty WFI；
5. 最后扩展多 Thread/process、跨 hart wake、fault/D90 竞态、registration exhaustion 和时钟/freeze fault injection，再基于基准决定是否需要 WaitSet/time fast page。

Native ELF/WASM StartupBlock 可以在第 1 步固定初始 Thread layout，但 thread ABI、wait spec 字节布局、宽度/上限和 clock tick 单位仍应形成独立可测试规格，不能由当前 struct 偏移或 syscall 编号自然长成事实标准。
