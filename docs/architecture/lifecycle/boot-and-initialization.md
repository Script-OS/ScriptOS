# 启动文件系统与启动交接（原 §2.13 主干）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.13 启动文件系统、运行时 namespace 与容量

### 2.13.1 启动交接

formal boot 工件先在构建期消费 D125 唯一 canonical `MachineGenerationManifest`。同一 manifest
生成 HiveBase 内嵌 typed `BootMachinePolicy` 与 raw image builder 使用的 protected layout；磁盘、
DTB、环境变量和测试 fixture 都不能提供或替换 trust roster/LBA/resource selector。启动期 DTB 与
device config只用于独立复核该 exact policy。M1 production 默认只建立一个 normal workspace；
SYSTEM boot workspace不计作第二个用户 workspace，旧 A/B workspace 仅是测试生成，不能进入下述
启动状态机或默认 root 集。SYSTEM workspace/vHart/VMID 由版本化 machine profile 固定派生，
raw-slot orchestrator 不接收可替换的 workspace identity；测试需要多个 workspace 时只能由独立
test generation 显式装配。

QEMU M1 在 machine-local `WorkspaceResourceIdentity` 空间保留 slot 0/generation 1 给 SYSTEM boot
workspace；该空间随 reboot 重建，slot 0 永不授予 normal workspace。assembler 后续创建的默认 normal
workspace 是另一项显式事务，而不是 boot slot、SYSTEM identity 或测试 A/B 拓扑的派生结果。

C3 使用显式 feature 构建独立 `boot-formal-c3`，其 machine source 与 host raw-image tooling 共享同一
typed 文件；默认 `boot` 不采用 test roster。artifact 隔离必须在最终 ELF 上验证 legacy scenario、
mode symbols/strings 缺失，不能以“formal call graph 当前没有调用旧函数”代替。production generation
必须使用另一份明确 provision 的 canonical source 与外部 private-key handle，不能静默复用 C3。
raw-image tooling只布置 protected control/slot bytes；它不包含 workspace topology。初始 C3 image
只有 slot A last-good，slot B 是尚未 provision 的更新槽，这与 normal workspace 的数量无关。

启动文件系统采用分阶段交接：

1. persistent raw slot 中的 signed bundle 全局恰好包含一份 load-ready
   `KernelBootstrapPlan + KernelImageBytes`，以及 BootServiceSet、PM、block driver、persistent
   store client、bootstrap Package Store/assembler 和该 generation 声明的
   Identity/Credential/Entropy roots 所需对象。HiveBase 从 D121 typed boot-workspace backing
   物化 kernel、G-stage root、独占 stack/guard 与 VS bootstrap page-table arena，以
   [`KernelBootstrapAbiRevision=1`](../../interfaces/kernel-abi/kernel-bootstrap-abi-v1.md) 的
   VS-Bare 状态在唯一 decision hart 首次进入 SoS；此时尚不存在可由 VU 观察的 bootfs，
   QEMU loader/machine image 中的 kernel 副本不属于启动权威；
2. SoS 从同一 read-only source aperture 独立复核 authenticated generation、kernel pair 与
   BootServiceSet，并把 kernel plan/image digest 纳入 blueprint/root-set/Frozen 绑定；随后
   kernel-private
   `BootRootMaterializer` 在 source lease 仍存活时占住全代真实 authority slots：每条 mapping
   的 Prepared lifecycle slot、每页 Resident slot、exact page-table path 和 VM leaf-ledger slot。
   reservation token 原地保存在唯一 materializer 的 fixed-capacity journal 中，不以 free-count
   回执代替；随后为每个 RootImageMapping 铸造一个 MemoryObject，令 resident page 依次经过
   `Reserved -> Materializing -> Live`，消费 typed zero/copy/verify/seal receipt，再 prepare
   resident attachment、PTE、InitialLayoutSeal 与全部 unpublished StartPermit；
3. 所有 root resident receipt 联合提交后，ledger 只进入 `SourceReleasePending`；HiveBase 按
   同时绑定 kernel plan/image receipt 与 SYSTEM root receipts 的 exact operation digest，持久幂等
   撤销 source lease/boot reader并返回 release receipt 后，才进入 `RootsMaterialized`。terminal
   preflight 必须确认 HiveBase 仍独占同一 live kernel execution record、G-stage root 与 typed
   workspace backing；kernel 永不进入 `BootRootMaterializer` 或 `BootMemoryHandoff`。失败回滚则
   必须改用 materializer cleanup digest 对应的 source rollback
   receipt，不能无回执清账；随后只先 StartCommit PM。boot 路径直接消费各 root 自身的
   `BootStaged` table，不构造普通 StartStageHandles 的伪 source table。PM composite 在首个 mutation
   前一次预检 lifecycle/layout/PTE/grants、non-PM permit set、provider Endpoint permits、machine
   facets 与 generation ledger；提交时先发布 table/endpoint/facet/ledger 和 Process Live，最后才把
   首 Thread 送入 Ready queue。任一 preflight 失败必须回收 PM BootStaged references并用 D90
   StartFailed fact 从 `RootsMaterialized` 直接进入 Unhealthy，不能留下虚假的 PM handoff receipt。
   PM 成功后先由 kernel-owned StartFact 派生的 typed Ready gate 发布 PM Ready，再按
   RootProcessSpec DAG 启动 SYSTEM MM。MM StartCommit 联合核对 exact Live PM、PM table 中唯一
   coordinator-pinned permit、Ready dependency mask、MM BootStaged table、handoff/endpoint/facet
   authority 和 ledger transition；提交时先 Armed handoff/登记 Started，最后才调度 MM，进入
   `StartedNotReady`。依赖尚未 Ready 只无副作用拒绝；依赖门之后的 authority 漂移执行完整
   terminal StartFailed cleanup。普通 Ready gate 必须拒绝 MM；
4. SYSTEM MM 以 sealed initial table 中唯一 `BootMemoryHandoff` permit 导入 boot registry/
   namespace high-water/layout/resident accounting。该 import 使用 kernel-private、不可进入
   Native ABI 的 prepared receipt；kernel 先逐 root/object/page 重算 transfer digest，再完成
   handoff/ledger preflight，MM staging prepare 是最后一个可失败点。成功后严格按
   `MM registry commit -> materializer shadow journal 原地清除并 Retired -> handoff Committed ->
   ledger committed fact -> MM Ready` 不可失败提交；失败时保持 MM not Ready、materializer 仍为
   owner，不能先 Ready 后补账。MM 自身在首次 Ready 前报告初始化失败时，必须把 exact Live MM D90、
   Armed handoff的`Failed`持有态、ledger `RootReadyFailed`与全部未启动permit Terminal联合提交，并令
   materializer进入唯一cleanup-owner状态；已Ready PM只保留受控清理/新代/重启能力，不能继续旧代
   DAG。首次Ready前PM也是唯一boot coordinator，MM的普通child-launch closure必须为空；该事务只完成
   逻辑D90。后续第一子阶段用完整IPC authority清退exact MM provider surface并消费typed receipt，
   从`MmReadyFailurePending`推进到`MmReadyFailureIpcReclaimed`；它不得顺手关闭初始表或回收
   AddressSpace/resident backing。PM完成恢复决策后复用generation-aware PM termination冻结自身并
   终结全部未启动root；materializer必须证明started set仅为PM+MM、Ready set仅为PM，且整代每个root的
   ledger/lifecycle终止事实全等，再清退PM provider并进入`MmReadyFailureAllIpcReclaimed`。只有该状态
   可以启动dense全代mapping/resident rollback；禁止为MM单独打洞。materializer必须先全批预检每个
   root的exact终止身份、BootWired seal、PTE一致性和空device ledger，再将所有AddressSpace不可失败地
   推进到teardown-only `TerminalRollback`并记录`MmReadyFailureLayoutsRollback`。该状态不是普通
   `Building`：只能使用canonical initial mapping removal/D90回收入口，拒绝map、protect、reseal、start
   和重新调度；exact retry只验后置条件。随后复用同一dense page rollback核心，按
   `MmReadyFailureRollbackPrepared -> MmReadyFailureRollbackDetached ->
   MmReadyFailureMemoryReclaimed`推进；prepare失败全量撤销reservation，detach后scrub失败只向前续跑。
   `MemoryReclaimed`不铸造整代rollback receipt，root lifecycle/HandleTable/空AddressSpace/Failed handoff
   和authority仍由后续typed cleanup闭合。materializer随后进入
   `MmReadyFailureRootsFinalizing`，按root index逆序形成可恢复的completed suffix：每个root先联合预检
   ledger/lifecycle termination、WaitCore、空`TerminalRollback` AddressSpace、HandleTable staging与
   idle LaunchAuthority，再以无失败提交连续完成wait unbind、table close、AddressSpace/ASID/Thread/
   Process publication回收和authority revoke。HandleTable/AddressSpace completion bits不得由通用
   `ReclaimDomain`提前写入。MM table关闭Failed handoff时由handoff authority在同一release hook铸造
   专用failure-release receipt；它只作清理审计，不转移registry/source ownership。所有root完成后仅到
   `MmReadyFailureRootsFinalized`。最终无副作用审计还必须固定ledger的MM ReadyFailed首因与PM/MM masks、
   handoff下一代仍未重铸、actual释放计数、registry、逐root resident/object/context、placement与seal
   digest、InitialHandleTable和lifecycle completion；通过后才铸造不可转换为source rollback的
   `BootFailedGenerationCleanupReceipt`，不可失败擦除全部shadow并最后写入materializer `Retired`。exact
   retry只返回保存的同一历史receipt。M1不做
   同一BootGeneration内MM替换。正式 current-execution trap/adapter 随 C3 接线，但不得增加新的
   ABI `HandleType`；33–63 继续作为 boot/system 保留区；
5. PM 在 MM Ready 后继续按 DAG 启动其余 bootstrap roots；block 服务建立唯一受控的数据面，挂载并验证 persistent raw store；
6. SYSTEM Package Store 恢复对象索引、引用账本与 sealed cache；Identity/Credential Service 恢复各自 SYSTEM-reserved store并发布 ready epoch；Entropy Service 恢复时不得重放旧 DRBG state，只有 approved source 通过 health policy 后才发布 CryptoReady；
7. 对需登录的 normal workspace，Identity Service 验证认证会话与 membership并签发 WorkspaceAdmissionHandle；bootstrap assembler 读取目标 workspace 的 AssemblyHead/AssemblyRevision，构造最终 NamespaceRevision；
8. 对最终 root 执行原子 pivot；bootfs 从普通 namespace 隐藏并在不再被 bootstrap 引用时回收，`/tmp` 重新建立而不是继承 bootfs 内容。

不得把 bootfs、FAT `/disk` 或临时 RAM store 当作 NORMAL 环境的持久根。恢复环境必须明确展示失败原因，并且不能把不完整环境发布成当前 AssemblyRevision。
