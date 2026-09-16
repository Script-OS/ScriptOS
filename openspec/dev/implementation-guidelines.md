# ScriptOS 实现与验证约束

> 迁移说明（2026-08-21 docs 重组）：本文件自原 `docs/IMPLEMENTATION-GUIDELINES.md` 迁入，正文未改写。

> 状态：**开发者权威指南**。`docs/architecture/` 的对应正文决定系统职责、安全不变量和状态机，
> `docs/interfaces/kernel-abi/native-abi-v10.0.md` 决定线级 ABI，`openspec/changes/poc-to-target-cutover/plan.md` 决定依赖、里程碑与证据；本文件规定人类或
> AI 在实现这些决策时必须遵守的工程边界。冲突时不得自行折中，应停止实现并同步
> 修正文档。

## 1. 文档先行与事实分层

每项实现开始前必须明确：

1. 对应架构章节/ADR；
2. 唯一 authority、输入、输出、状态和线性化点；
3. 当前代码事实与目标架构的差距；
4. 允许改动的模块和明确不改的边界；
5. 正常、对抗、失败、重试和恢复路径；
6. 要删除的旧对象、分支、协议和测试假设；
7. 可复现的验收证据。

文档必须显式区分 `Target invariant`、`Current implementation evidence` 和
`Migration debt`。已经存在的 struct、测试数量、QEMU 日志或旧服务行为只能证明
当前事实，不能反向定义目标 ABI。实现细节只有成为跨模块契约且经过 ADR/规格固定后
才能写入权威语义。

遵循“如非必要，勿增实体”：优先扩展既有对象的明确状态/rights，而不是为了每个
阶段增加一个公共 handle、service 或 manager。只有现有实体无法表达独立的所有权、
生命周期、授权或 wire schema 时才能新增，并在架构文档说明为什么不能复用。

## 2. 一次 runtime cutover

P1/M1 使用“增量构建、一次 runtime cutover”：

- formal ABI、kernel mechanism、服务、SDK 和测试可以分模块提交；
- 新闭包只能通过 host/cross tests 或独立 test BootGeneration/AssemblyRevision 运行；
- production 不得同时接受旧 0–12 与 formal 0/1/2；
- 不得建立 legacy↔new IPC/identity/handle/loader bridge；
- 不得用旧 PM/loader 创建一个 new-ABI 服务来冒充 closed-world 启动；
- cutover 同时切换 boot、trap ABI、最小 root/service closure 和 user closure，并删除
  旧 Message/PID/fixed mapping/FAT executable/QEMU loader authority；
- 失败时回退整个 Git 变更继续修复 test generation，不在 runtime 增加 compatibility
  switch。

Git branch/worktree/commit 保存旧 POC 和可运行锚点，不在 release binary 保存双世界。

## 3. VERIFY 与测试不得进入生产决策面

测试通过外部 harness 和独立 test BootGeneration/AssemblyRevision 装配公开对象：

- probe 是普通 test PackageRevision/Action，不嵌入 production kernel image；
- deterministic entropy provider/seed 只能由 test assembly 显式绑定；
- fault injection 必须经 test generation 才持有的 typed handle 或平台 harness 完成；
- NORMAL 与 test generation 使用相同 kernel/service 状态机、权限校验和提交点；
- 生产 kernel、PM、assembler、MM、store、VFS、terminal、driver 中禁止
  `mode == A/V/D/N/VERIFY`、硬编码测试 PID、场景步骤、成功日志触发或 test-only
  授权旁路；
- 外部 timeout/terminate 可以在 POWER 完成前结束 QEMU，但不能因此保留 guest direct
  SRST 或特殊 exit syscall；
- fixture 可以使用确定数据，production object/handle/generation 安全不能依赖随机
  fixture 难猜。

测试 build 若确需额外诊断代码，必须使用独立 target/artifact，不能让同一 release
binary 根据 runtime flag 进入另一条安全语义。

## 4. capability 与 wire 实现纪律

- 裸 PID、路径、VA/GPA/HPA、package name、role name、environment string 和 payload
  identity 都不是 capability；
- target RawHandle type/revision 决定 operation schema，禁止 generic permit/opcode
  接受多种不相干 payload；
- StartPermit、PublicationPermit、FinalizePermit、FaultReply 等生命周期和消费语义
  不同的对象必须使用不同 type/schema，不能让独立 arena 生成相同 raw type/slot/
  generation；
- 所有 Move/Delegate/DelegateExact/escrow/reservation 先完整 preflight，再进入无失败 publish；
- Commit 内不得进行未预留分配、provider IPC、字符串解析或策略求值；
- 重复提交、取消、回复、退出和回收必须命中原结果或明确 stale，不能执行第二次；
- 当前 HandleTable entry 才是运行期授权真值。启动/退出 snapshot 和 digest 只用于
  审计、恢复和回收，不得复活已关闭/撤销的能力。

wire struct 必须有单一生成源、固定 endian/size/alignment/reserved-bit 规则以及
host/cross layout tests。Rust/C/assembly 不能各自手写一份“相同”常量。

ABI 可以为可预见的类别扩展预留数值区间、must-be-zero 字段和 revision 入口，但“预留”在
当前 revision 中始终表示 **无语义且必须拒绝/为零**。不得为了看起来可扩展而提前创建空
HandleType、占位 capability、无 owner descriptor 或 generic extension map；未来启用任一预留位
必须先固定新 revision、唯一 schema/owner、映射与 digest 规则，并补齐 unknown/reserved
fail-closed 测试。同一 revision 内不能把旧保留值重新解释成新行为，也不为旧 revision 增加
兼容协商或 fallback。

## 5. 内存、装载与地址随机化

- 所有用户映射由 SYSTEM MM 的 per-AddressSpace VirtualLayoutRegistry 分配和登记；
- `layout-core` 只放 canonical/alignment/guard/overlap、域分离 RNG 与有界 placement
  算法，不得包含 AddressSpace/MappingRecord/MemoryObject、entropy authority、charge、
  PTE、seal 或服务策略，也不得从服务 crate 向 kernel 反向依赖/兼容重导出；
- placement API 必须显式接收真实 alignment；同一 placement group 以最大 alignment
  整组放置，再 checked-add member relative offset，禁止按 4KiB 对齐后冒充满足 ELF；
- signed image 只给 `InitialSpTopOffset`；最终 SP padding 由 layout authority 从同一域分离
  stream 选择并写入 seal。entropy unavailable/retired 不得隐式变成 DegradedNoEntropy；
- BootGeneration 只可为当前 BootServiceSet 的 unpublished `BootWired` roots 调用该算法；
  MM Ready typed handoff 后 genesis sealer 必须永久关闭，普通 launch 不得走这条路径；
- SoS kernel 本身不是 `BootRootMaterializer` 的一个 root。HiveBase 只从 raw bundle 全局唯一的
  load-ready kernel pair，以 D121 typed boot workspace和bootstrap ABI v1.1建立kernel/G-stage/stack/
  VS page tables；kernel pair digest进入terminal operation，backing不进入`BootMemoryHandoff`；
- `BootRootMaterializer` 是唯一启动期对象/layout owner；M1 必须逐 RootImageMapping
  一对一铸造 MemoryObject，不得跨 root/package digest 去重，不得用测试 MappingRecord、
  synthetic resident page 或非零计数冒充 capacity reservation；
- boot capacity 必须通过真实槽状态锁定：lifecycle `PreparedMappingSlot`、resident
  `Reserved` slot、VM `PreparedLeafReservation`。禁止用多个独立 range preflight 拼接全代
  capacity；禁止 commit 时重新 prepare、lookup 或依赖 `expect` 证明 reservation 仍存在；
- 全代 prepared token 只能原地保存在 `BootRootMaterializer` 的 fixed-capacity journal，token
  不得 `Clone/Copy`。journal 不是 authority；提交/回滚必须线性 take exact token，不能按
  GVA/ResidentPageId 重新推导；
- MM handoff 后不得继续读取 materializer journal 来启动其余 root。启动 identity 只从
  BootGeneration resident receipt 派生并由 lifecycle slot 真值重查；receipt/plan 必须携带并核对
  exact LaunchAuthority 与其局部去重域内的 LaunchOperation，不能只相信 StartPermit 槽中碰巧保存
  的某个 authority/operation。producer set 只从 exact
  BootStaged table 与 Endpoint/publication-permit/machine-facet authorities 集合全等派生。不得新增
  长期 BootControl 表、让 PM 自报 root index，或把 materializer 延寿为第二 registry owner；
- BootServiceSet `Close(StartPermit)` 必须以 ledger-derived root identity 和同一 producer exact-set
  执行 BootStaged cleanup、D90 StartFailed、generation Unhealthy、Terminal wake；普通 D90/Close
  只认识 source-backed staging，必须显式拒绝 boot permit。PM 自身 D90 使用整代 PM-loss batch，
  不得逐 child 调 Close 让错误首因抢先于 PM TerminationFact；
- 外部 `ProcessExitDeclare` 可以共用 ABI，但 generic lifecycle D90 必须拒绝所有 BootServiceSet issuer
  或 BootRoot subject，即使其表中暂时没有 Prepared child。generation-aware PM-loss 必须在任何
  mutation 前同时固定 canonical unstarted-root set、每个 Pending child 的 exact producer set、PM
  table pinned permit closure、PM consumed start identity、provider Closing 与 WaitCore freeze/event batch。
  同一 gate 内先提交 PM provider Closing metadata（保留内核引用/FIFO），再 child cleanup/StartFailed
  -> PM D90 -> 联合 permit Terminal/provider DestroySource -> ledger PmLost。这样 child table 归还 PM
  客户端引用后不会被旧 Closing snapshot 覆写；WaitSource 仍在 PM 冻结后才销毁。已 Unhealthy generation 的原 first-failure
  不得被后到的 PM death 覆盖；
- 已启动 non-PM BootRoot D90同样必须由 ledger-derived plan进入 lifecycle，不能解除 generic
  BootRoot拒绝。它只允许 source-backed ordinary child closure，随后 root freeze和 ledger
  RootLost/Terminal；BootServiceSet child仍只能由 PM-loss处理。ledger以 canonical root index保存每个
  exact TerminationFact，first-failure与后续审计不得复用一个可覆盖字段。D90 health commit不释放
  root live attachments，Endpoint/device/mapping仍需各自 typed reclaim receipt；
- fresh resident backing 必须先进入 `Materializing`。只有 trusted content gateway 的 typed
  receipt 可以证明 zero/copy/tail-zero/digest/write-window revoke，并把页推进为
  `OwnedInitialized` 或 `VerifiedImmutable`；普通调用点不得选择 `ResidentPageSource`，不得用
  bool、非零 digest 或测试构造器冒充内容证明；
- 初始映射发布顺序固定为 resident attachment、leaf owner/ledger、PTE `V` 最后；全部页完成
  后 MappingRecord 才 Prepared→Live。prepare failure 必须保持无 V、无 attachment、无 Live
  record；live rollback 必须先全量准备 exact unmap/release token，再清 PTE/shootdown、释放
  resident、scrub/recycle；
- SYSTEM MM 的 sealed initial table 必须独占 exact `BootMemoryHandoff` permit。import
  preflight 失败时 MM 仍 not Ready、materializer 仍是唯一 owner；commit 必须同时转移
  registry/namespace high-water/resident accounting、消费 permit、退役 materializer 并最后发布
  Ready。禁止 kernel fallback registry、事后补账、双 dispatcher 或让 PM 代理 handoff；
- 不建立全机数值 VA 唯一表，不把固定 VA 变成 ABI；
- Native executable 必须是可重定位 PIE/PIC，依赖调用由 exact relocation/binding
  修正，不依赖写死的相对距离；
- loader 的写窗口必须 W+NX、有界且只存在于 Draft；完成后 seal、RELRO、RX/RO、
  `fence.i`，StartCommit 拒绝任何 W+X；
- stack 由 SYSTEM MM 按 Thread reservation/guard/growth 管理，不能由应用选择地址或
  与其他 Thread 共享活动栈；
- entropy 不足必须记录 DegradedNoEntropy。固定 test seed 只能来自 test
  BootGeneration，不能形成 production mode；
- AddressSpace/Mapping/Stack/Pager/Process/Thread 都使用 exact generation，D90 回收
  和清零完成前不得复用。

## 6. 服务与持久状态

- Package Store、Workspace Environment Service、VFS、assembler 等各自只拥有自己的
  持久权威，不能因为都使用 raw store 就合并数据库语义；
- 用户可写 staging/data/env 值与 SYSTEM 服务实现/索引/不可变对象池分离；
- 持久更新使用 expected revision/CAS、journal/effect receipt 和幂等 operation id；
- snapshot/clone/rollback 必须固定 data、safe、assembly、env 等实际参与的 exact
  revisions，不能只回滚文件 bytes 后静默保留不匹配控制面；
- 新服务不得通过 well-known PID、全局路径或环境变量发现 authority；BootServiceSet、
  assembler 和 InitialHandleTable 显式装配 exact endpoint/handle。

## 7. 完成与 review

一个任务只有在以下条件同时满足后才能推进状态：

- 目标状态机有至少一个真实 consumer；
- 正常、非法输入、stale generation、资源耗尽、取消/死亡竞争有结构化测试；
- 对应旧路径已经删除或仍明确列在 Deletes/debt scan；
- `cargo fmt --check`、目标测试、cross build、`git diff --check` 等适用门通过；
- QEMU/持久恢复证据只通过公开接口观察，不依赖日志字符串触发隐藏行为；
- ARCHITECTURE、ABI、PLAN 与模块内 README/注释一致；
- review 特别检查新增实体、隐式 authority、commit 后可失败工作、生命周期半状态和
  production test branch。

实现者发现现有文档无法支持一个安全且可完成的实现时，应先提出架构分歧并修正文档，
不能以“代码已经这样写了”作为继续扩张错误边界的理由。
