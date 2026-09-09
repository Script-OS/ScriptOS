# 启动文件系统与启动交接（原 §2.13 主干）

> 2026-09-09：C3七根出口与C4设计门已完成，当前按[十一根实施窗口](../../../openspec/changes/poc-to-target-cutover/c4-implementation-design.md)接线。
> C4默认唯一normal workspace只准备声明/依赖输入；已有用户记录不等于本代认证，
> 不使用占位UserId生成用户Assembly、admission或StartCommit。新root运行出口尚未达到。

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

**当前 formal kernel entry gate（2026-08-28）**：`formal-c3` 独立验证 source/control、machine state 和
kernel placement，原地提交 bootstrap page tables，切换到 authenticated vsatp 并发布不可重写的 root fact；
随后原地初始化该 artifact 唯一的 lean Process/Thread publication storage 与 production runtime owner。
这块 storage 没有 legacy PID/queue/watcher/ABI selector，初始化也不会合成 BootGeneration、PM、Endpoint、
Ready/Running Thread 或中断路由。当前 entry 随即 fail closed。下一实现门必须从这同一个 Empty ledger/
owner 开始 raw generation transaction，不能复制 host composite、回接 legacy `proc.rs` 或用第二个静态 owner
充当过渡。

启动文件系统采用分阶段交接：

1. persistent raw slot 中的 signed bundle 全局恰好包含一份 load-ready
   `KernelBootstrapPlan + KernelImageBytes`，以及 BootServiceSet、PM、block driver、persistent
   store client、bootstrap Package Store/assembler 和该 generation 声明的
   Identity/Credential/Entropy roots 所需对象。HiveBase 从 D121 typed boot-workspace backing
   物化 kernel、G-stage root、独占 stack/guard 与 VS bootstrap page-table arena，以
   [`KernelBootstrapAbiRevision=1`](../../interfaces/kernel-abi/kernel-bootstrap-abi-v1.1.md) 的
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
   owner，不能先 Ready 后补账。MM 自身在首次 Ready 前报告初始化失败时，kernel 只在 ledger 的
   非终态诊断槽记录 exact MM、结构化stage/status、failure digest、BootMonotonic 与有界重试摘要；generation
   保持 `StartedNotReady/MMInitializationPending`，其余 root 的 permit 保持 pending，Armed handoff、
   temporary import window 与 materializer owner 均不改变。Candidate 封存前，MM 清理不完整前缀并在
   同一 Process/StartFact 下按有界 CPU/时间预算与退避重建；Candidate 封存后，MM 保留同一 Candidate
   与ready-contract digest等值重试，不得根据普通Ready错误重读可能已经Closing的window。预算耗尽只
   进入无执行消耗的 pending 等待。相同报告可幂等合并，不同报告只替换 latest diagnostics，均不得
   发布 Ready/Terminal。
   MM 真正退出/fault，或 HiveBase 依据机器策略明确取消本代时，才由 HiveBase 授权 generation-scoped
   teardown；kernel 复用正常 D90、IPC、AddressSpace/PTE、resident、Device 与 handoff closure，
   materializer只交付其 journal。资源在 exact terminal receipt 前不得复用，且不在同一
   BootGeneration 替换 MM；不保留 `MmReadyFailure*` 专用整代状态机；
5. PM 在 MM Ready 后先按D131启动独立Audit root；其Collecting Ready证明有界易失spool和
   kernel-local AuditStream消费可用。随后才按DAG启动block/rng及其余bootstrap roots。block服务建立唯一受控的数据面并向exact
   raw-store root发布normal namespace geometry。raw-store按
   [`raw-store-v1.1`](../../interfaces/storage-formats/raw-store-v1.1.md)选择anchor、验证metadata闭包，提交
   durable `Open/RecoveredOpen` 后才发布Ready；未知或空介质不得由NORMAL启动路径自动format；
6. SYSTEM Package Store 恢复对象索引、引用账本与 sealed cache；Identity/Credential Service 恢复各自 SYSTEM-reserved store并发布 ready epoch；Entropy Service 恢复时不得重放旧 DRBG state，只有 approved source 通过 health policy 后才发布 CryptoReady；
7. 所有 BootServiceSet required roots、persistent control stores 与 trusted local presentation
   闭包 Ready 后，PM 重查 exact generation 的 Ready facts 并发布 generation-bound
   `InteractiveGateReady`。这是机器启动状态机的成功出口，不是新的 BootGeneration phase，
   也不是用户 admission 或 capability，
   不是“用户已经登录”或“shell 已经运行”；密码错误、用户取消和 workspace admission 拒绝都
   只能结束一次用户激活尝试，不能把健康的 BootGeneration 改成 unhealthy；
8. bootstrap assembler 在自身内部运行可重入 `InteractiveActivationLoop`：trusted login client
   取得认证会话，Identity Service 对 exact normal WorkspaceGeneration 做 admission，assembler
   固定 AssemblyRevision/NamespaceRevision/InteractiveProfile，Terminal Provider 建立 detached
   TerminalSession，随后 assembler 才为 shell 提交普通 StartCommit。shell 报告
   `ControllerReady` 后，provider 才把 local seat 从 trusted presentation 原子切到该 session。
   完整事务与失败语义见
   [`identity-and-credentials.md` §2.25.11](../system-services/identity-and-credentials.md#22511-从-interactivegateready-到用户-shell)；
9. 对最终 root 执行原子 pivot；bootfs 从普通 namespace 隐藏并在不再被 bootstrap 引用时回收，`/tmp` 重新建立而不是继承 bootfs 内容。

不得把 bootfs、FAT `/disk` 或临时 RAM store 当作 NORMAL 环境的持久根。恢复环境必须明确展示失败原因，并且不能把不完整环境发布成当前 AssemblyRevision。

## C3 启动审计、C4 无用户准备与 C5 首次用户执行（D125/D128/D131）

C3的exact七根为`PM/MM/Audit/block/rng/raw-store/Entropy`。Audit只有启动收集职责，raw-store仍
零client domain/零put staging；C3是有界test generation，正常观察止于CryptoReady，故障实验分别
给出有限出口与预算。spool满载或Audit退出使generation Unhealthy；D90不能等待死亡消费者。
这段记录是易失的，断电或整代回收可能丢失。交付所有权和预留规则见[IPC审计](../kernel/ipc.md#启动审计收集d131)。

C4 的 exact 十一根是 headless preparation generation：在 C3 七根上加入 Package Store、Identity、
Credential、bootstrap assembler，以及 raw-store 四 domain/staging 和已验证的 catalog digest。
Package Store 验证包与 catalog，assembler 消费 receipt 并准备装配输入；这些准备不产生用户
LaunchAuthority，也不等于已激活的用户 AssemblyRevision。Identity/Credential 恢复控制面数据，
空库时保持无用户，不创建默认 UserId/password，不把 BootRoot 转成 User。

C4 出口只证明上述十一根、持久控制面恢复和 catalog/装配输入准备闭合。不要求 trusted local seat、
用户 admission、normal 用户环境激活或首个普通 Native 程序启动。

C5 使用包含 Terminal Provider 的新 exact generation；所有运行期身份、handle、permit 都重新
由本代合法路径建立，不能从 C4 搬运。空库时先经 trusted local seat 与 CryptoReady 完成
IdentityBootstrapPermit 的首用户及初始 membership 事务，随后回到正常认证。再按 D128 完成
exact workspace admission、assembly/namespace/env、普通 StartCommit 和 ControllerReady/seat attach。
已有用户只做本代恢复与 fresh authentication/admission。首次 Native 用户执行及其失败清理在这里
验收；机器准备成功不能提前宣布用户激活成功。

C5首次用户激活前还必须由本代Audit完成覆盖启动记录的durable checkpoint，并保持可用持久sink；
C4可以提前实施，但C5不能跳过。审计写入的self-accounting递归协议是独立设计/验收硬门，
不是普通IPC免审计开关。D131只提前最小AUDIT-1闭包，不要求M1完成全量审计查询/隐私策略。

## 每 workspace 的 kernel 选择（D77，长期目标，M1 后置）

不同 VM workspace 长期允许选择不同 kernel 版本或完整外来 guest OS。当前 machine raw-slot
中的唯一 SoS kernel pair 是现阶段可信 SYSTEM 启动输入，不是长期要求所有 workspace 共用同一
kernel 的限制。HiveBase 继续管理各 workspace 的物理资源、G-stage 和设备边界；完整外来 guest
自行处理 VS fault，SoS MM 不进入其进程页表。sandbox workspace 的隔离属性不因此变为独立 guest。

kernel 的选择、分发、验证、workspace generation 绑定及失败/回滚契约尚需独立设计；M1 不增加
第二套 kernel loader、可选 guest 分支或新包格式。用户态装配更新与 kernel 更新仍遵守 D77 的
不同生命周期，不能把“可选 kernel”解释成运行期原地热替换。
