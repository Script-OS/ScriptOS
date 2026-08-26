# 2026-08-27 待复核：C3 连续实施期间的代裁决

> 状态：**临时、待用户复核、非权威**。本文件只汇总 2026-08-26 夜间连续实施中由实现者
> 按既有已确认原则直接收口的细节，不能覆盖 `docs/decisions/`、`docs/architecture/`、
> `docs/interfaces/` 或 `docs/roadmap/plan.md`。复核后应把接受项保持在对应权威文档并删除本文件；
> 被否决项连同实现一起原子修正。这里不保存原始草稿或历史材料。

## 1. EntryContract v1

已按用户确认的寄存器契约实施：

- `sp` 是已 seal、16-byte aligned 的初始用户栈指针；`tp` 是 TLS thread pointer，无 TLS 时为 0；
- `a0` 是只读 StartupData 的起始 VA，`a1` 是其 exact canonical byte length；
- `a2[31:0]` 是 Startup ABI revision 1，`a2[63:32]` 必须为 0；
- `a3..a7`、`ra` 和其余 GPR 初始为 0；`_start` 必须以 PC-relative 方式自行建立 `gp`，系统不注入链接器全局指针；
- StartupData 必须在首次 VU entry 前完整 resident、RO+NX、不可变并被 InitialLayoutSeal 绑定；
  EnvBlock 是由 StartupData 引用的另一块 RO+NX mapping，只有 `NoEnvironment` EntryContract 可以没有它；
- 以后启用任何保留寄存器或 StartupData 保留字段都必须提升 Startup ABI revision；不保留旧 entry 分支。

## 2. 不增加 InitialHandleVector

不创建第二份“初始 raw handle 数组”。每个新 Process 的 HandleTable 都是 fresh table，所有未使用槽的
`next_generation` 初始为 1；启动 staging 失败回滚不得推进目标槽 generation。因此静态 EntryContract
直接固定 `(target_slot, expected HandleType/interface)`，首次 StartCommit 成功发布后 libOS 可机械形成
`RawHandle(slot, 1, type)`。raw 数值只在当前 Process 的 table 内解释，猜中数值不会获得 object reference；
后续 close/reuse 仍使用正常的动态 generation。

这项裁决避免把同一张 HandleTable 又投影成一份需要同步、摘要和回收的 authority-like object。实现必须以
测试锁定 fresh slot generation、失败 staging 不推进 generation、错 slot/type 拒绝和 StartCommit 后才可见。

## 3. RootImagePlan 直接升级，不复用 v1 保留位

当前 root plan v1 允许 `startup_mapping=None`，与 EntryContract v1 冲突。C3 尚未形成 production
generation，因此直接把 root plan 提升到 revision 2，不做 v1 decoder、迁移分支或兼容 producer。
128-byte header 原 16-byte reserved tail 在 v2 中明确编码：

| offset | bytes | field |
|---:|---:|---|
| 112 | 4 | `startup_mapping_index`，必须指向 exact RO+NX sealed mapping |
| 116 | 4 | `env_mapping_index`；`NoEnvironment` root 必须为 `NO_MAPPING_INDEX` |
| 120 | 4 | `startup_data_offset`，位于 startup mapping 内 |
| 124 | 4 | `startup_data_bytes`，非零且完整落在 mapping 内 |

StartupData 不增加新的 mapping kind：它是 signed root image object 中的 sealed read-only page template，
由 header 的 dedicated index 区分；权限和用途不能从泛化的 `SealedImage` kind 猜测。root artifact builder
把 canonical NoEnvironment StartupData 页追加到 root image object，并把它放在独立随机 placement group；
stack 仍是另一个带双 guard 的独立 group。这样不增加对象种类，同时将 StartupData 内容纳入 signed
root image digest、machine root profile 和 materialization page facts。

## 4. StartupData v1 最小 canonical wire

共享 crate 提供 authority-free decoder；producer 只能产生 decoder 可回读的唯一编码。v1 使用固定
128-byte header、8-byte `(offset,length)` argv record、4KiB 对齐 mapping，整数均 little-endian。
当前 ABI ceiling 是 64KiB、最多 256 个 argv、单项最多 4096 bytes；argv/action display 是 UTF-8、
不带 NUL、只作应用输入或显示。header 包含 nonzero 128-bit EntryContractId、exact total length、argv
table/payload range、可选 action-display range，以及 EnvBlock VA/length/revision、EnvRevision 和 ViewDigest。
`NoEnvironment` 与 `EnvironmentPresent` flag 恰好有一个；前者要求全部 env 字段为零，后者要求它们全部
well-formed。任何 padding、reserved 字段和 payload 未使用间隙必须为零。

C3 headless roots 使用 `NoEnvironment`、零 argv；不同 service root 仍必须由 machine profile 提供其
exact EntryContractId。EntryContractId 不是 capability，实际 handle 权限只来自已批准 InitialHandlePlan
和 Process-local HandleTable。

## 5. InitialLayoutSeal v3 与首次线程发布

InitialLayoutSeal 新增 exact `startup_abi_revision`，并把 startup mapping、offset、bytes 以及可选 env
mapping 的身份纳入新 digest domain `ScriptOS InitialLayoutSeal v3\0`。受信 producer/semantic
verifier 必须在 seal 前解析 signed canonical bytes；StartPrepare 从 sealed layout 复制这些事实，
StartCommit 不再解析普通用户内存，只重查：

- startup range 完整位于同一代 RO+NX mapping，全部初始 PTE resident，mapping 已 seal；
- StartupData 的 exact revision/range 所在 mapping 仍是同一代 RO+NX、完整 resident、内容已 seal；
- 可选 EnvBlock mapping 是另一块同代 RO+NX、完整 resident、内容已 seal 的 mapping；其
  VA/length/EnvRevision/ViewDigest 与 StartupData 引用的一致性已由 seal 前 semantic gate 固定；
- entry、stack、TLS 和全 AddressSpace W^X/guard 不变量仍同时成立。

通过只读 preflight 后，唯一不可失败 publication 把 `entry/sp/tp/a0/a1/a2` 写入 fresh TrapFrame；frame
其余寄存器保持零。不得先 Ready，再补 StartupData 寄存器。

## 6. C3 machine root policy 的 provenance 与最小形状

machine policy 在 trusted SourcePresented/formal bootstrap admission 后即可使用，不要求先形成
BoundGeneration receipt；否则会产生“先 policy 验证 roots、又先 Bind 才能取得 policy”的循环。
BindGeneration 仍必须把同一 machine-policy digest、bundle/source identity 和 semantic receipt 合并为
唯一 generation identity。

MachineGenerationManifest 固定 canonical root 顺序/role/direct dependency、四类 root object digest、
package/context/ABI/loader/grant revision、每个 root 的 exact EntryContractId、有限 deadline profile、
唯一 PM/MM 角色和每条 initial handle 的 policy profile。为避免复制完整 handle intent，policy 以
exact `InitialHandlePlan object digest + entry index`
批准对应 endpoint/machine-facet profile；verifier 仍从 canonical plan bytes 重验完整 intent。bundle digest、
attempt、source epoch、BootGenerationId 和 materialization receipt 不编译进 profile；formal kernel image digest
也不进入自身 policy。

`BootRootPolicy::allows_image_plan` 必须同时接收已通过共享 decoder 的 StartupData header；只批准
plan revision 而不批准 EntryContractId 不构成完整 machine policy。EntryContractId 同时投影进
BootRootBlueprint，并把 root input digest 域推进到 `ScriptOS BootRootInput v3\0`；虽然后者已经由
RootImageBytesDigest 间接绑定 bytes，显式编码避免释放 source 后丢失启动 profile 的可审计身份。

## 7. Native target 的单一性

ScriptOS RV64 Native 用户根和 formal SoS kernel 使用同一个 OS/ISA/codegen target spec，只由不同 linker
script、entry crate 和 artifact admission policy区分。不会为 root 再造一个语义相同的 Rust target，
也不会让 `unknown-none` 冒充 ScriptOS ABI。现有 target 文件后续改名为中性的 `scriptos-rv64.json` 时，
必须在同一提交原子更新 formal/root build scripts和门；改名本身不建立兼容 alias。

## 8. MappingRecord 的 content seal 命名

StartupData/EnvBlock 证明现有 `MappingRecord.code_sealed` 的名字已经错误：该 bit 约束的是
`SealedPackage` 内容不可写，不只约束 executable code。实现直接改名为 `content_sealed`，不保留
字段 alias；MappingSet canonical 字节和值不变，只有模型名称修正。execute 仍额外要求
`content_sealed=true`，RO StartupData/EnvBlock 同样必须为 true。

## 9. 实施与复核门

夜间实施顺序：EntryContract/shared wire → root plan v2/producer → lifecycle seal/publication → real root custom-target
artifact → manifest-backed BootRootPolicy → signed bundle/raw image/QEMU generation。每个阶段独立提交、先跑 scoped
tests，再跑 formal ABI/debt gates；构建后及时 `cargo clean` 或删除明确的临时 target 目录。若后续代码事实
证明上述裁决与既有 trust owner 冲突，先在本文件记录偏差和回滚点，再修正权威文档，不能靠兼容分支绕过。

## 10. Native Rust target 与 ABI probe 的边界

按第7项把 `targets/scriptos-kernel-rv64.json` 直接改名为中性的 `targets/scriptos-rv64.json`；
SoS kernel与Native VU共享OS/ISA/codegen target，只由linker、entry和offline admission分型，不保留
旧文件名alias。新增无权威`runtime-native`作为Native EntryContract桥：不拥有launch/handle/mapping
权威，不造CRT stack、env shadow或InitialHandleVector。

为先证明Rust custom target可用而不伪造SYSTEM实现，加入普通test PackageRevision
`scriptos-native-contract-probe`。formal gate要求它是zero-based、relocation-free、无INTERP/W+X的
RV64 ET_DYN。它明确不得进入C3 machine root roster，
不得一份空壳复制十次冒充PM/MM/driver/store等服务。十个root的object/package digest只有在对应真实
service artifact形成后才能写入manifest-backed BootRootPolicy。原先给probe手填digest后跑generic builder的
证据已由§43—§44的真实PM package producer取代。

## 11. BootServiceSet profile 先独立闭合，不填占位 root

直接定稿：在十个C3 SYSTEM service artifact尚未形成时，不把普通Native ABI probe重复包装成PM/MM/
driver/store服务，也不为`machines/qemu-virt-m1-c3.rs`伪造root object/package digest。先落地独立的
无权威`BootServiceSetPolicyProfile`及formal SoS exact adapter；它完整验证canonical root/DAG、唯一
PM/MM、四类object digest、EntryContract/ABI/SYSTEM context和每条initial handle的deadline/
publication policy。

为避免manifest与signed plan保存两份可能漂移的完整intent，机器profile只以exact
`InitialHandlePlanDigest + record index`保存机器侧附加策略；verifier仍从认证bytes解析完整intent，
并拒绝publication shape错配。独立profile digest现在可测，但在真实root artifacts出现前不并入当前
machine-policy digest；否则同一D125 manifest会同时声称存在并不存在的root事实。最终并入必须与
machine manifest、formal kernel、bundle producer和raw image一起原子完成，不保留无root/有root双轨。

## 12. Native trap client 只有 typed canonical 入口

在真实SYSTEM service开始实现前，`runtime-native`必须成为唯一Native ABI客户端编码层。它接受
`shared::kernel_abi`已经定义的typed request，重新经共享decoder回读后才形成`a0..a7`，并把返回的
KernelStatus与未知状态值分开；未知值表示ABI漂移/边界破坏，不能压成普通provider错误。

不公开“任意a7 + 任意寄存器”的raw syscall helper。应用即使能自行发`ecall`也不会因此获得authority，
但官方runtime若提供绕过typed schema的捷径，会让每个SYSTEM service形成一份不受formal gate约束的
ABI解释。新增调用必须先在shared decoder与权威接口文档中取得schema，再增加runtime wrapper。

## 13. BootRoot Ready 与 StartPermit 依赖等待

直接定稿：PM 不持有新的 `BootGenerationControl`/`DependencyEvent` handle，也不许通过
`StartCommit -> DependencyNotReady -> Yield` 轮询 DAG。PM 已经独占持有每个未启动 root 的 exact
move-only `StartPermit`，所以“该 permit 何时可提交”就是该 typed object 的内在 readiness facet：

- `CommitEligible`：该 root 的 exact direct `StartAfter` mask 已全部进入 typed Ready mask；
- `Terminal`：该 permit 已经 Commit/Abort，或整个 generation 已经 Unhealthy，不再可提交。

这两个 interest 复用唯一 `wait_many`/`WaitSource`/`ReadinessSeq`/deadline/terminal-CAS，不定义
专用 wait syscall。`StartPermit` 保持 rights=0：等待是对该线性观察本身的操作，不是可分割、
可委托的新权利；该 handle 原本就不允许 Restrict/Duplicate/Delegate/Borrow。`WaitSourceId`
只是内核机制身份，不进 initial table、StartupData、receipt 或审计 ABI。

BootGeneration ledger 是 dependency predicate 的唯一所有者；WaitCore 只拥有登记与唤醒机制。在 PM
首次可调度之前，kernel-private 联合门为所有 non-PM permit 一次性预留并绑定 source；
任一容量失败必须撤销本次全部 source，不能发布半张 PM table。root Ready、MM handoff
Ready、StartCommit terminal 与 generation unhealthy 都必须先 preflight 全部受影响 source，再在
同一 ledger/wait mutation gate 中不可失败地同时更新 mask与 readiness；先改 mask 后唤醒或反过来
都会制造丢失唤醒窗口。

普通 BootRoot 声明 Ready 仍只允许传入 256-bit `ready_contract_digest`；root/generation/
Process/StartCommit sequence 必须从当前 Live Process 的 kernel-owned `StartFact` 派生。该 wire
操作会作为未激活 Native ABI 的下一次 exact revision 更新一次引入，不回写 v2
保留位、不保留 v2 decoder/target/compatibility route。SYSTEM MM 必须被普通 Ready 硬拒绝，
它只能由 registry import + materializer retirement + handoff consume 的联合线性化点同时发布 Ready
和下游 permit readiness。

## 14. StartPermit wait facet 的联合提交细化

直接定稿并已形成机制实现：`BootGenerationLedger`只保存每个non-PM root对应的kernel-private
`WaitSourceId`，不新增长期authority对象。source在`RootsMaterialized`之后、PM首次StartCommit
preflight之前由同一个Endpoint/WaitCore gate装配。所需source数精确等于
`root_count - 1`；它必须与Endpoint、Invocation等同一WaitCore中的容量一起静态核算，不能另建
boot专用source池。任一create/publish失败会销毁本轮已创建的完整前缀；ledger在最后一次不可失败
赋值之前不暴露任何source，因此不存在半装配状态。无direct dependency的root以
`CommitEligible` level开始，其余root以0开始。

依赖变化采用level + sequence语义。Ready bit进入ledger时，只对“此前不满足、加入本bit后恰好满足”
且尚未启动的下游permit发布`CommitEligible`；StartCommit成功把该exact permit改为`Terminal`；
StartCommit后置检查失败、Ready失败、root丢失或PM丢失把所有尚未启动的permit统一改为`Terminal`。
WaitCore的sequence变化本身允许spurious/edge wake，因此PM收到任何成功wait结果后必须重读level，
并把返回的observed sequence用于下一次登记；不能把一次wake等同于StartCommit授权。

每个跨authority操作在任何业务mutation之前同时preflight两套合法结果：non-PM StartCommit预检
“成功时本permit Terminal”和“后置失败时全体未启动permit Terminal”；PM StartCommit预检失败时的
全体Terminal；Ready/MM handoff预检本次新满足的全部下游source。随后ledger mask/fact和WaitCore
readiness在同一exclusive gate中不可失败地提交。返回值使用`must_use`联合结果携带`WakeBatch`；
materializer的终端错误同样携带wake，调用者必须在释放scheduler gate前逐项交付，不能以返回Err为由
丢弃唤醒。PM自身失败发生在PM尚不可调度之前，因而该路径的wake batch必须机械地为空。

非联合的`preflight_root_start`、`commit_root_started`、raw Ready receipt等入口只保留在`cfg(test)`；
production materializer只能调用带WaitCore的组合入口。SYSTEM MM的Ready仍在registry import、
materializer retirement、handoff consume之后提交ledger bit和下游readiness；普通Ready路径不会因此获得
MM例外。Active/Unhealthy generation在M1直到reboot都是terminal，所以source保留到generation lifetime
结束；未来若支持同一kernel lifetime内切换generation，必须先终结并detach所有wait、逐source
`destroy_source`推进generation，再允许ledger slot复用，不能清空数组冒充回收。

边界披露：当前真实production formal runtime仍保持`WaitCore<SOURCES=0, REGISTRATIONS=0>`，也没有
可启动的D114 ledger static。此切片闭合了ledger/materializer/WaitCore机制和host集成证据，但不会为了
宣称ABI已运行而提前扩容或把test ledger接入旧runtime。C3必须按最终MachineGeneration root/endpoint/
invocation数量一次核算source与registration容量，安装唯一production ledger和StartPermit/lifecycle/
外部object联合router，随后才能把ABI v3 `BootRootReady`从`UnsupportedOperation`切到真实提交。

## 15. 单 handle wait 使用 ABI v3 inline fast path

直接定稿：C3 PM 必须非轮询等待它已持有的 exact child `StartPermit`，但不为
一个 32-byte `WaitSpec` 增加 `BootHandleSourceKind`、boot-only Buffer authority 或静态 descriptor
对象。Native ABI v3 尚未激活，因此直接使用 `wait_control` 中保留的 operation
4 定义 `WaitOne`：`a3=target RawHandle`、`a4.low32=interests`、`a5=expected sequence`、
`a4.high32/a6/spec_count=0`。成功结果固定 `user_key=0`、`spec_index=0`，并按第18节返回
与 readiness sequence 同快照的 observed readiness level。

这是 `WaitMany` 的 canonical 单项 fast path，不是另一套状态机或专用 StartPermit syscall。
shared decoder、runtime wrapper 和 kernel dispatcher 只负责将 inline 输入投影为一条
`WaitSpec`，随后必须复用同一 `WaitObjectAccess`/`WaitCore` 的两次 poll、容量预留、
deadline、freeze 和 terminal-CAS。测试必须证明 WaitOne 与等价的单项 WaitMany
在 ready、registration、wake 和拒绝路径上一致。多路等待仍使用 BufferHandle；后续普通
descriptor Buffer 的创建/转移语义仍归 MM/IPC 数据面，不由 boot PM 特例反推。

## 16. BootMonotonic Clock v1 的最小可调用面

直接定稿：PM 和其他 SYSTEM root 不能用固定 ticks/epoch、旧 time syscall 或 VU
`rdtime` 构造 blocking deadline。现有 `BootMonotonicClock` initial-handle intent 产生普通
`HandleType::Clock` 的 root-bound view，因此不新增 TimeAuthority handle。Clock v1 固定
exact interface id/revision/operation-set，只提供 right bit0 `ReadNow` 和 operation 1 `Now`；
canonical call 使用 Blocking mode、zero deadline、无 inline/attachment/descriptor，返回 exact
`(ticks, ClockEpoch)`。

zero deadline 是为了打破“先有 deadline 才能读 now”的循环，不是 ambient 绕过：调用
仍要求 grant 具备至少一个 operation budget 单位，并必须在返回前重查 handle/grant/revocation、exact owner
Process/LifecycleEpoch、active machine-facet binding 与机器 profile 批准的 operation-set。返回值必须
是与鉴权同一份 kernel-owned snapshot；不允许 check 后再读一次造成 epoch/tick TOCTOU。
当前 formal runtime 的固定 epoch + `rdtime` 仍只是文档已承认的迁移支架；C3 必须把
HiveBase BootMonotonic producer、active facet authority 和 production object router 联合接入后，才能宣称
Clock v1 在真实 SYSTEM root 可用。

实现补盲并直接定稿：exact Clock 契约必须在三个边界重复闭合，而不是只在最终 dispatcher
检查。authority-free InitialHandlePlan decoder 拒绝未知 interface/revision/right；semantic verifier
拒绝非 Clock v1 operation-set；machine-facet mint 再对两者做不可绕过的最终复核。调用路由从
current Live StartFact 取得调用者 LifecycleEpoch，不能只凭 Process ObjectRef；Prepared facet、跨
Process、旧 LifecycleEpoch 与 ClockEpoch 漂移均结构化失败。runtime typed result 拒绝 zero/超 u32
ClockEpoch、dirty a3，并只提供 checked-add 相对 ticks，overflow 不产生 deadline。

实现状态：shared/runtime/kernel host tests 已覆盖上述正负路径。production external-object authority
刻意保留 `WrongHandleType` seam，没有把 `production_now()` 的 `rdtime + fixed epoch` 冒充 Clock
provider；该 seam 只允许在 C3 用包含 `BootMachineFacetAuthority` 的唯一 composite router 原子替换，
不增加兼容 fallback。

## 17. StartPermit wire 的唯一来源与 request-side fail-closed 边界

直接定稿：LaunchAuthority/StartPermit 的 StartPrepare、StartStageHandles、StartCommit operation
number 是 Native ABI v3 事实，唯一放在 `shared::kernel_abi`；kernel lifecycle 只私有导入，不再公开
第二组实现常量，也不保留 alias 给后向兼容。官方 runtime 关闭 generic CapInvoke/WaitControl/
CurrentExecution constructor，新增 ABI operation 必须先有 shared schema 和 typed wrapper；当前 PM
所需的提交面只暴露 `start_commit(StartPermit, finite deadline)`、typed `StartCommitResult` 与
`close_start_permit`。返回的 lifecycle epoch/commit sequence 只是观察值，不能作为 receipt、handle、
StartFact 或后续授权输入；两者任一为0或 dirty a3 都视为 ABI 边界破坏。

对抗检查发现旧 formal route 忽略了权威 ABI 中 control attachment count 与 descriptor count 必须
一致的规则，也没有验证 StartPrepare/Stage/Commit 的 mode/request deadline。最终契约为两层重复
校验：shared decoder 先按 `(target HandleType, OperationId)` 要求 Blocking、zero inline、有限非零
ClockEpoch deadline、正确 descriptor presence，以及 Prepare=1、Stage=exact 1..8、Commit=0 的 control
attachment count；lifecycle route 在任何 descriptor read、handle escrow、draft allocation 或 terminal
abort 前再次验证，并用本次 kernel-owned `now` 检查 request deadline 的 exact epoch 与未过期。
Stage 读取 descriptor 后还必须比较 header attachment count 与 control 声明。

request deadline 只约束本次调用尝试，不是 launch authority ceiling。malformed、zero epoch、wrong
epoch 或 already-expired request 必须无副作用拒绝，不能让一个本来有效的 Prepared launch 进入
StartFailed；只有 exact permit 已定位且其 LaunchAuthority revocation/deadline、seal、mapping/pager/
generation 等内在事实失效，才按既定契约 terminal abort。手写 VU `ecall` 无法绕过这条边界，SDK
类型化只是减少误用而不是安全根。

## 18. Wait 成功结果必须返回 observed readiness level

直接定稿：旧成功结果只返回 `user_key + readiness_sequence + spec_index`，无法回答“刚才满足的是
哪个 interest”。PM 等待 `CommitEligible|Terminal` 后若只拿到 sequence，只能猜测执行带副作用的
`StartCommit`，或者再次 wait 并引入新的阻塞/竞态；因此这不是 SDK 便利性缺口，而是执行状态机缺少
必要观察输入。Native ABI v3 尚未激活，不保留旧结果布局，也不增加 revision。

canonical 成功结果固定为 `a1=user_key`、`a2=observed readiness sequence`、
`a3.low32=selected spec index`、`a3.high32=observed readiness level`。initial poll、注册后的第二次
poll 和 publish wake 都必须从同一 `SourceSlot` 快照取得 level 与 sequence；immediate 与 blocked
delivery 必须调用 shared 的同一 pack 函数，错误结果的 level 为0。sequence-only/spurious wake 允许
成功返回 level=0，调用者只更新 expected sequence 后重试，不能把它提升为 ready。

observed level 只是瞬时观察，不是 capability、receipt 或后续操作授权；typed operation 仍必须重新
校验 handle、grant、revocation 和对象状态。官方 StartPermit wrapper 拒绝未知 readiness bit、dirty
user key 和非零 spec index；若同一快照同时含 `Terminal` 与 `CommitEligible`，PM 必须让 Terminal
优先，禁止因为旧的 CommitEligible 位仍在而尝试提交。

## 19. BootServiceSet permit 禁止落入普通 lifecycle-only 路由

直接定稿：对抗审计确认，外部 ABI 虽然有意让普通与 boot launch 复用 StartPermit operation，内部
不能因此复用最终线性化。普通 `StartStageHandles` 会向已由 signed InitialHandlePlan 完整 staging
的 boot target 追加授权；普通 `StartCommit` 只发布 lifecycle/Thread，跳过 BootGeneration DAG、
readiness 与 producer auxiliary；普通 pre-commit `Close` 只中止一个 Process，遗漏整代 unhealthy、
其余 permit Terminal wake 和 producer rollback。三者都是安全/状态机绕过，不是尚未接线的功能缺口。

进一步审计还发现旧 fixture 允许 `BootRoot` scoped LaunchAuthority 经公开 StartPrepare 逐个产生
boot issuer，这同样绕过全 root capacity/source/rollback transaction。最终规则是在 lifecycle
authority 内按不可伪造 `IssuerClass/PermitIssuer` 重复分流：公开 StartPrepare 只接受
Assembler；Prepared `BootServiceSet` permit 对 generic Stage/Commit/Close 一律无副作用
`OperationDenied`；只有
crate-private boot preflight/commit 能被后续唯一 composite router 调用。该 router 必须持有
lifecycle、BootGeneration ledger、wait 与 endpoint/machine/handoff producer 的同一 mutation gate，
先完成所有 fallible preflight，再不可失败联合提交。router 未完成时保持拒绝，不增加 bridge、fallback
或 issuer 可由调用方选择的 wire 字段。Consumed boot permit 的重复 commit 只是返回既有事实，
post-commit Close 只释放 observation，不重演 generation mutation。

## 20. materializer 退休后由 ledger receipt 续接启动身份

直接定稿：MM Ready 的原子事务要求 `BootRootMaterializer` 永久退役并原地清空 object/mapping/
resident/layout/initial-handle/lifecycle-draft shadow journal；但现有 PM/MM StartCommit composite 又从
materializer 的 move-only `BootRootLaunchDraft` 取得身份。如果后续 root 照抄该路径，要么启动不可达，
要么被迫让 materializer 在 MM 接管后继续存活，后者会破坏“MM 是唯一 registry owner”的安全不变量。

不新增常驻 BootControl authority/HandleType。resident closure 已经把每个 root 的 exact Process、
Thread、AddressSpace、LaunchAuthority、StartPermit、context、prepared LifecycleEpoch、layout seal 与
InitialHandleTable snapshot 固定进 BootGeneration ledger receipt；ledger 由此派生短生命 root-start
plan，lifecycle 再对自己的实时 slot/issuer/role/permit plan/table snapshot 全量复核。plan 只是 admission
witness，不创建对象，也不拥有 lifecycle 或内存。

producer 同样不能依赖 materializer journal 做长期 lookup。Endpoint publication permit、unpublished
Endpoint 和 Prepared machine facet 本来就在各自 authority 中；下一切片从 lifecycle 已密封的 exact
BootStaged table 枚举对象，与这些 authority 做唯一匹配后形成联合 auxiliary plan。materializer journal
只负责 source-live 构造与逆序 rollback，MM handoff 后可以彻底销毁。PM/MM 已先切换到 ledger-driven
lifecycle preflight；其余 root 在 self-describing producer composite 与 production router 完成以前继续
fail closed，不加临时桥。

## 21. post-MM StartCommit 使用 BootStaged table 自描述 producer 集合

直接定稿并形成机制实现：不为 materializer 退休后的 root 增加第二张 producer 索引。PM 发起
StartCommit 时只提供它持有的 exact StartPermit；ledger 由 resident receipt 反查 root，lifecycle
在同一 gate 快照 target 的完整 BootStaged object sequence。provider Endpoint 必须与
PublicationPermitArena 中绑定该 Process/context 的全部 Prepared permit 集合全等；Clock/
HiveBaseGateway 必须与 machine-facet authority 中绑定该 generation/role/Process/lifecycle 的全部
Prepared view 集合全等。多一个、少一个、错 generation 或 post-MM root 出现 handoff 都不能发布。

成功顺序固定为 producer publication/activation、ledger started + permit Terminal readiness、Process
Live、initial Thread Ready。ledger admission 后的 lifecycle/producer 拒绝走对称 terminal 路径：先
撤 publication permit，再由 typed router 逆序释放 BootStaged objects，解除 PM pin、形成 D90
StartFailed，最后 generation Unhealthy 并交付全部 wake。composite 自身无字段、无 handle、无长期
authority。新增三-root closed loop 已证明 MM import 后 materializer 确实 Retired/查询失败，第三 root
仍能从 ledger + authority-owned producer set 启动 Endpoint/Clock；重复 permit 不会重演提交。

尚未宣称 production 可达：formal trap 仍缺真实 ledger/Endpoint/facet statics 与最终容量核算；另外
BootServiceSet Close 和 PM D90 child-closure 必须改为同一 generation-aware cleanup composite，不能
落回普通 source-table abort。它们列为下一 P0 切片。

## 22. BootServiceSet Close 与 PM-loss 必须保持两个原子事务

直接定稿并完成单-root 机制：PM 对未启动 root 调 `Close(StartPermit)` 时仍只提供 exact permit。
ledger 从 resident receipt 反查 root，不要求 StartAfter 已 Ready；lifecycle typed abort token保存
完整 BootStaged object sequence，Endpoint publication-permit 与 machine-facet Prepared set必须与
该 table 全等。联合提交撤 permit/producer reference、解除 PM pin、形成 D90 StartFailed，最后才把
整代置 Unhealthy并把所有未启动 permit发布 Terminal。三-root closed loop 已证明 MM handoff 后
materializer Retired仍可完成该路径，Endpoint/facet不会遗留。

同时修正普通 D90 的边界：它只处理 source-backed `Escrowed/Reserved` child launch，枚举到
Prepared BootServiceSet permit立即 `OperationDenied`，不得拿 PM table冒充不存在的 boot staging
source。PM 自身退出不能逐个调用单-root Close，因为第一项会错误地把某 child StartFailed记录为
整代首因。下一原子切片实现 generation-wide PM-loss batch：一次预检全部未启动 child producer/
lifecycle cleanup、PM wait freeze和退出转换；一次提交后以 PM TerminationFact/`PmLost`作为唯一
首因并 terminalize全体 permit。formal trap 在 batch和真实 boot statics接入前继续 fail closed。

## 23. post-materializer root plan 必须绑定 LaunchAuthority 与 LaunchOperation

PM-loss 设计审计发现一个现有身份缺口：root materialization receipt 已保存 exact
LaunchAuthority，但 ledger 派生的 `BootRootStartPlan` 没带出它，lifecycle 因而只检查 permit 槽里
“存在某个同 role authority”；receipt 也只把实际 LaunchOperation藏在不可逆 materialization digest
里，post-materializer gate无法逐字段重查。直接修正为 receipt显式绑定
`(LaunchAuthority ObjectRef, LaunchOperationId)`，二者都进入 root-set digest；root-start plan继续
携带二者，lifecycle要求 permit slot中的 authority/operation全等，StartFact也必须返回同一
LaunchOperation。LaunchOperationId仍按各 root独立 LaunchAuthority 作为去重域，数值相同不构成
跨 root复用；不可省略 authority后把它误当全局 id。无旧 receipt兼容或 fallback。

## 24. PM 退出是全代 transaction，generic D90 不接收 BootRoot

直接定稿并完成 host 机制。PM 退出不能循环调用单-root Close：第一项 child StartFailed 会抢先
成为 generation first-failure，使真正导致整代失效的 PM death 被错误降级成后续事件。唯一合法
路径是无持久状态的 generation-wide composite。ledger 从 resident receipt 派生 exact started PM
和 canonical unstarted non-PM roots；每个 Prepared root 都必须先得到 lifecycle BootStaged abort/
StartFailed plan，并证明 target table 中的 provider Endpoint、Clock/HiveBaseGateway 与 Endpoint
publication-permit、machine-facet authority 的 Prepared set分别全等。已经 Aborted 的 root只有 exact
StartFailed TerminationFact 与 receipt identity全等时才跳过物理 cleanup。

PM 自身 preflight 必须重查 Live StartFact、consumed StartPermit、LaunchAuthority、
LaunchOperation、Process/Thread/AddressSpace/context/layout/lifecycle identity；PM table 中本次 Pending
child 必须逐一为同 generation 的 `Published(owner=PM) + CoordinatorPinned` observation。额外 boot
Prepared permit、任何 ordinary Prepared permit、重复/缺失 observation、未覆盖 staging或 WaitCore
freeze失败都在 mutation 前整体拒绝。commit 后不再允许普通错误：逐 child撤 publication permit、
逆序释放 BootStaged producers、提交 D90 StartFailed；然后冻结 PM waits/Thread并发布 PM
TerminationFact；最后 ledger提交。Active generation 写入 `(pm_root, PmLost)`并向所有 unstarted
permit发布 Terminal；already-Unhealthy generation保留原 `(root, reason)`，只另存 PM termination
audit fact。

对抗补盲同时关闭了无 child 时的旁路：generic lifecycle D90 对任何 BootServiceSet issuer或
BootRoot subject都无副作用 `OperationDenied`。Native ABI仍共用 `ProcessExitDeclare` operation；
生产 router必须先从 sealed caller选择 generation-aware composite，而不是让 VU选择内部 route。
真实 boot statics/formal trap尚未接线，所以现阶段 BootRoot exit保持 fail closed，不新增临时
BootControl handle、兼容 fallback或调用方自报 generation/root set。host closed loop已覆盖 Active
PM-loss 的 child cleanup/Endpoint+facet撤销/Terminal wake/PmLost，以及先发生 root Close 后 PM退出
不覆盖原 first-failure。

## 25. 已启动 non-PM BootRoot 退出也必须是 generation transaction

直接定稿并完成 host机制。§24为关闭旁路让 generic lifecycle D90拒绝所有 BootRoot；这个拒绝不能
变成“root永远不能退出”。外部仍使用同一 ProcessExitDeclare，kernel router从 sealed caller选择
路径。ledger只凭 exact Process反查 resident root，要求已经 StartCommit、不是 PM、当前 root尚无
termination fact；Active时同时预检未启动 permit Terminal publication，already-Unhealthy时不重复
readiness。lifecycle再重查 consumed StartPermit、LaunchAuthority/LaunchOperation、StartFact、
Process/Thread/AddressSpace/context/layout/lifecycle identity，并预检 ordinary coordinator child
closure和全部 WaitCore binding。若 non-PM root异常持有 Prepared BootServiceSet child，整体拒绝；
它没有资格代替 PM-loss清理。

commit固定为 ordinary child terminal abort -> root wait/Thread/AddressSpace freeze + TerminationFact ->
ledger。Active首次死亡写 `RootLost`并 terminalize所有未启动 permit；后续 root在已 Unhealthy代中
退出只追加审计事实。为此 ledger从“一个 root_termination_fact加一个pm_termination_fact”收敛成
canonical per-root TerminationFact数组；`unhealthy(root, reason)`仍只保存不可变首因，两者职责不再
混淆。PM-loss同时把其批量 StartFailed child和PM自身事实写入对应root slot。相同
ExitOperation/cause/actor/status重试必须返回同一 lifecycle+ledger fact且无重复wake，任一字段不同
返回AlreadyCompleted。

root的Endpoint publication、machine facet、mapping和其它live attachment在freeze时只进入D90
snapshot，不由generation-health事务释放；仍需IPC/MM/device等typed reclaim receipt才能finalize。
三-root closed loop已覆盖service fault成为RootLost、随后MM退出不覆盖首因、exact retry，以及generic
D90继续fail closed。production boot statics/formal router尚未接线，不增加fallback或新handle。

## 26. ReadyFailed 必须按 PM、SYSTEM MM 与普通服务分成三个联合事务

直接定稿：`Ready` 不是进程生命周期状态，而是 BootGeneration 对一个已经 `Live` 的 root 所发布接口
契约的观察事实；初始化失败因此必须先走 D90，把 Process/Thread 冻结并形成可信
`TerminationFact(cause=InitializationFailed)`，再由同一 generation gate 记录 `RootReadyFailed` 并
terminalize 尚未启动的 permits。ledger 中现有的 raw `BootRootReadyFailureReceipt` 只表达终点事实，
不能被公开、序列化或由调用方构造，也不能在没有 D90 的情况下单独把 generation 改成 Unhealthy。

三类 root 的资源闭包不同，禁止伪装成一个通用 helper：

1. 普通 post-MM service 的 Ready 失败复用 generation-aware non-PM root D90，但首因是
   `RootReadyFailed` 而不是 `RootLost`；同一 gate 必须绑定 exact Live `StartFact`、failure digest、
   `ExitOperationId` 与 D90 fact。已 Ready 的 root 不得改报失败，相同失败重试返回同一事实，字段漂移
   返回 `AlreadyCompleted`。
2. PM 的 Ready 失败必须像 PM-loss 一样原子 sweep 全部尚未启动 root 的 BootStaged producer、child
   StartPermit 与 D90 StartFailed；整代首因记为 PM 的 `RootReadyFailed`，不能误记 `PmLost`，也不能
   先循环 Close child 让某个 StartFailed 抢占首因。
3. SYSTEM MM 的 Ready 只存在于 registry import、materializer retirement 与
   `BootMemoryHandoff` consume 的联合提交点。该点之前失败必须回滚或关闭 handoff/import/materializer
   所有权，再按 MM 的 `RootReadyFailed` 进入 D90；普通 Ready/D90 helper 不具备这组 authority，必须
   硬拒绝 MM。该限制也覆盖 `Fault/Killed/ExitDeclared`：MM Ready bit 尚未发布时，普通 RootLost
   事务同样不得冻结 MM 后遗留 Armed handoff；MM Ready 已联合提交后才可进入普通 started-root loss。

在三个 typed composite 分别闭合以前，production ReadyFailed 保持不可达；不把 test constructor
转正，不增加 caller-reported root index、generation、Process 或 start sequence。当前
`record_root_ready_failed_with_wait` 只能保留为 ledger 机械原语，不能作为生产入口或完成证据。

已完成的普通 service 机制不改变上述 production 边界：ABI decoder/runtime wrapper 和 host 联合
事务已经闭合，但 formal trap 在真实 BootGeneration statics/router 接线前仍无副作用返回
`UnsupportedOperation`。raw ledger helper 已收缩为 `cfg(test)`；PM/MM 仍没有 ordinary helper 的
fallback。

## 27. StartCommit 已原子绑定 WaitCore，不新增第二个等待登记阶段

对抗审计定稿：production `ProcessPublicationAccess::preflight_commit` 已在任何 mutation 前验证 exact
Thread 的 WaitCore 槽可绑定；不可失败发布顺序为 `Process Live -> WaitCore bind -> Thread Ready ->
ready queue enqueue`，全程位于同一 lifecycle/scheduler gate。线程在可调度以前已经拥有唯一 exact
slot/generation wait entry，因此 Live D90 可以无条件要求该 binding；不存在合法的“先 Live、稍后注册
wait”窗口。

不引入 `PreparedStartWaitBinding`、第二张 thread/wait 表或持久 wait-registration authority。
production publication 本身就是这段短事务的唯一 owner。host `NoopPublication` fixture 没有生产
WaitCore，退出测试需要显式 bind 只说明 fixture 的边界，不能据此改变系统状态机，也不能把手工 bind
写成运行时步骤。后续 production boot router 必须继续复用同一个 `ProductionProcessPublication`，
不得为 BootRoot 建立另一条 Thread Ready 路径。

## 28. ReadyFailed 使用独立 current_execution operation，不复用退出 reason

直接定稿并形成 ABI/host 机制：Native ABI v3 尚未激活，因此在同一 revision 中固定
`BootRootReadyFailed=4`，wire 为 `a1=status:u32`、`a2..a5=failure_digest[32]`、`a6=0`。
status 高 32、zero digest 或 dirty reserved word 必须在 shared decoder 无副作用拒绝。它不复用
`ProcessExitDeclare.requested_reason`：后者只是普通应用退出说明，既没有 failure digest，也不能选择
BootGeneration 的 ReadyFailed 状态机。独立 operation 仍不是新 capability，身份只来自 current
execution 的 exact Live StartFact。

普通 service 的 kernel composite 固定 actor=`ProcessSelf`、cause=`InitializationFailed`；先完成
D90 freeze，再提交 ledger `RootReadyFailed`/Terminal。generic RootLost API 显式拒绝
InitializationFailed，防止调用者借一个通用 cause 参数绕过 typed receipt。ready-failure 审计由单一
Option 改成 canonical per-root 数组，使 already-Unhealthy 后其它 started root 的独立审计有明确位置，
同时保持首个 `(root,reason)` 不可变。完全相同的 exit/status/digest 重试返回缓存事实，任一字段漂移
拒绝。PM/MM 仍按 §26 的不同 closure 后续实现。

## 29. PM ReadyFailed 是 pre-MM 逻辑提交加可恢复物理清理，不是 PM-loss 别名

直接定稿：PM 若能报告 ReadyFailed，它就尚未 Ready；依赖顺序决定 SYSTEM MM 此时不能已经
StartCommit。因此 materializer仍持有resident registry、sealed layouts和rollback journal，MM table中
还有唯一Prepared `BootMemoryHandoff`。只复用post-MM PM-loss会出现两个严重错误：要么拒绝handoff而
使PM失败永远不可执行，要么只把handoff置Vacant却遗留materializer/page owner。两者都不能接受。

采用两个职责分离的线性边界：

1. `PmStarted` 下由materializer-only入口完成逻辑失败事务。它联合预检PM D90、所有未启动child的
   BootStaged/Endpoint permit/machine facet、以及MM exact Prepared handoff；提交child StartFailed和
   handoff归还后，再提交PM `InitializationFailed`与ledger `RootReadyFailed`/Terminal。首因只能是PM
   root的ReadyFailed，generic PM-loss禁止接受InitializationFailed。
2. materializer随后进入`PmReadyFailurePending`，成为唯一物理cleanup owner。PM已发布attachments、
   全部AddressSpace/resident/backing、authority和process finalization仍须typed D90 reclaim与可重试
   scrub/recycle；这部分不能伪装成逻辑提交已完成。失败保留pending journal，禁止MM start/import、普通
   rollback、ledger首因回退或materializer drop，最终全部闭合后才Retired。

不新增第二个ledger phase：`Unhealthy`保存不可变因果事实，materializer pending保存物理清理进度。
source lease此前已经exact consume，所以不得误用prepublication InventoryFailed回滚清空generation。
外部ABI仍只有`BootRootReadyFailed=4`；未来production router按sealed PM身份选择专用composite。当前
host机制已覆盖child producer/handoff归还、PM D90、RootReadyFailed、Terminal和exact retry，但完整
physical cleanup尚未闭合，故production PM分支继续fail closed。

## 30. SYSTEM MM 首次 ReadyFailed 终止旧代启动，但保留 PM 作为有界恢复协调者

直接定稿：MM StartCommit要求PM已经Ready；MM首次Ready前，handoff仍为Armed且materializer仍是
registry唯一owner。因此MM ReadyFailed不能走普通root D90，也不能按post-Ready pager恢复假装registry
已经属于MM。它使当前BootGeneration停止继续启动，但不应在MM syscall同一临界区顺手杀掉已Ready PM。

专用逻辑事务联合：exact Live MM StartFact；`ProcessSelf + InitializationFailed`；MM D90；Armed
handoff；materializer generation/registry；ledger transition；全部未启动permit Terminal。提交结果为
MM `RootReadyFailed`首因、handoff不可使用且不可重铸的失败持有态、materializer
`MmReadyFailurePending`唯一cleanup owner。PM继续依靠既有wired resident页运行，但只允许旧代清理、
new-generation或受控重启；不得继续DAG、移交失败handoff、重新消费旧permit或把generation改回Active。

M1不支持同一BootGeneration内替换首次启动失败的MM。旧代最终在PM进入终止后由materializer journal
闭合D90、resident/backing scrub和Retired，再建立新代；当前交付可选择workspace/system reboot。未来
同代替换若需要，必须引入新Process/StartPermit/PagerEpoch的版本化协议，不能偷用旧root identity。
已经Ready后的MM死亡仍按memory-service §2.19.10 checkpoint/oplog/PagerEpoch恢复，因为那时
materializer已经Retired；两个状态机禁止合并。

gateway prepare失败必须保证private staging不存在或已自行完整撤销，ABI不接收MM自签rollback
receipt。gateway commit后到MM Ready是不可失败联合提交，因此不存在“registry已转移、仍合法声明
ReadyFailed”的中间态。

已实现底层`BootMemoryHandoff`的`Armed -> Failed`线性对象语义：失败事实绑定exact generation、role、
StartFact、InitialHandleTable snapshot、registry digest和failure digest；普通验证/import/revocation均立即
失效，slot在D90的`close_all -> typed release`前不可重铸，release后才推进object generation。该动作
不转移registry ownership。

SYSTEM MM专用跨lifecycle/handoff/materializer/ledger逻辑事务也已实现：预检exact Live MM、完整registry、
Armed failure plan、PM Ready、MM started-not-Ready、terminal readiness以及空child-launch closure；不可失败
提交依次freeze MM、提交Failed handoff、记录MM `RootReadyFailed`/Unhealthy并令materializer进入
`MmReadyFailurePending`。PM保持Live，其他未启动root的lifecycle表仍Prepared但permit readiness已Terminal，
防止继续DAG同时保存精确物理回滚依据。exact retry成功，digest/status/exit漂移拒绝。尚未闭合的是带
IpcCore provider-death receipt、live attachment、AS/resident/backing scrub的物理cleanup；production
ReadyFailed router因此继续fail closed。

## 31. IPC provider-death receipt 必须由完整机制铸造，不能由 PM 写一个布尔位

直接定稿：D90 的 IPC 完成事实不再使用 `ReclaimDomain::Ipc`。枚举值只能表达调用者希望记录
哪个域，不能证明 EndpointArena、InvocationArena、ReplyArena、WaitCore 与 request attachment
已经在同一 gate 收口；让 PM 写这个值等于允许 coordinator 代签安全事实。

唯一合法 producer 是 `IpcAuthority::provider_died(exact provider Process)`。它必须先只读枚举并
预检全部非 Dead Endpoint、Pending Invocation、相关 WaitSource、audit、charge/parent accounting；
任一失败零 mutation。通过后才执行不可失败 commit：销毁 receive source、推进 EndpointEpoch、drain
FIFO、以 ProviderDead terminal invocation、释放 request reservation/BorrowScope 和每条 queue ref。
最后返回 opaque `IpcReclaimReceipt`，其中只固定 exact provider ObjectRef/generation。wakes、首次
invalidated endpoint 数和 drained invocation 数是本次工作量，不是 receipt identity；丢失返回值后
重试允许这些计数为零，但必须重新证明后置条件并得到相同 provider identity。

lifecycle 新入口只接受该 opaque receipt，并重查 exact Process、ExitOperation 与 freeze 时固定的
`requires_ipc`；普通 HandleTable/AddressSpace reclaim API 不再有 IPC 分支。这样 boot
ReadyFailed cleanup、普通进程退出和 provider fault 最终共用同一条真实 IPC death 证明，而不会为
BootRoot 再造 Endpoint-only shortcut。下一切片把这个 receipt 接入 materializer pending cleanup；在
完整 AS/resident/backing teardown 前仍不 finalize Process，也不接 production ReadyFailed router。

## 32. Boot provider obligation 在 StartCommit 固定；MM ReadyFailed 物理恢复先单独闭合 IPC

直接定稿：Boot root 的初始 provider 责任必须与 endpoint publication 属于同一个 StartCommit
组合门。lifecycle接收的不是“表里含Endpoint”这种近似条件，而是已经全量预检、即将在辅助提交中
发布的`EndpointProvider`计划是否非空；client Endpoint不产生provider责任。该事实在Process Live后、
首Thread Ready前写入同一个process slot。StartCommit之后若再动态发布provider，发布路径仍必须调用
`require_ipc_reclaim`，不能依赖boot materializer的旧journal替它补账。

SYSTEM MM首次ReadyFailed后的物理恢复采用单调子阶段，不制造一个横跨所有authority的巨型mutation：

1. `MmReadyFailurePending`下重查Failed handoff携带的StartFact/registry、ledger和lifecycle中全等的
   `ProcessSelf + InitializationFailed` TerminationFact与exact ExitOperation；漂移时零新IPC mutation。
2. lifecycle推进`ExitPending -> Reclaiming`，随后唯一合法入口是完整
   `IpcAuthority::provider_died(exact MM Process)`。它关闭所有provider Endpoint、terminalize Pending
   Invocation、释放request scope和queue refs，并返回必须消费的WakeBatch与opaque receipt。
3. freeze snapshot若记录`requires_ipc`，materializer必须把receipt交回lifecycle；若MM从未提供IPC，
   同一authority仍验证“零provider surface”后推进，但不得伪造一个待满足的obligation。完成后只进入
   `MmReadyFailureIpcReclaimed`。
4. 该中间态仍由materializer独占完整registry/rollback journal。initial HandleTable、AddressSpace/
   PTE/ASID、resident backing、Failed handoff和Process finalization均未完成；下一子阶段分别取得各自
   typed receipt。若IPC authority已经提交而后续步骤失败，保留journal与Reclaiming状态；exact retry
   允许工作量计数为零，但必须重新证明后置条件并返回相同provider identity。

本切片不接production ReadyFailed router。直到全部D90、scrub/recycle、handoff release和materializer
Retired闭合，router仍fail closed。

## 33. PM 结束协调后先闭合整代 provider，再使用 dense journal 做全代回滚

直接定稿：MM首次Ready失败时保留PM，是为了让它观测失败、完成必要持久化/重启决策并发起受控退出，
不是为了让materializer在PM仍执行时拆除其wired页。也不接受“先只回收MM页”的实现：当前materializer
与root-set receipt以canonical dense数组和总数为事实，按root把页/对象打洞会引入第二套稀疏状态、改变
digest解释并扩大崩溃恢复面。

采用以下唯一顺序：

1. MM provider-death完成并交付全部wakes后，PM通过现有generation-aware termination composite退出。
   ledger已经Unhealthy时不改写MM `RootReadyFailed`首因；该事务只记录PM exact TerminationFact，并把所有
   未启动root的BootStaged producer逆序归还、提交StartFailed。PM可因`ExitDeclared`、`Fault`或授权
   `Killed`终止，materializer不把某个原因伪装成新的初始化失败。
2. materializer接受后续物理阶段前，必须证明started mask严格等于PM+MM、Ready mask严格等于PM，且
   canonical root集合中每个Process的ledger TerminationFact与lifecycle TerminationFact全等。任何遗漏、
   多启动root、exit/cause/actor/status/context漂移均失败关闭。
3. 通过后对PM复用完整`IpcAuthority::provider_died`，按freeze snapshot消费opaque receipt并推进到
   `MmReadyFailureAllIpcReclaimed`。exact retry允许首次invalidated计数从1变0，但provider identity不变。
4. 只有`MmReadyFailureAllIpcReclaimed`可进入全代layout/mapping/resident回滚。此时PM/MM均已freeze且
   provider面关闭，unstarted root从未发布执行面；materializer可继续使用原dense journal进行一次全量
   prepare、反向detach、scrub/recycle，而无需新建per-root owner或索引。

此阶段仍未表示HandleTable、AddressSpace、Failed handoff或LaunchAuthority已释放；这些完成事实留给
后续typed receipt/finalize子阶段。

## 34. 已终止 BootRoot 的 AddressSpace 不退回 Building，只进入 TerminalRollback

直接定稿：逻辑D90和整代provider closure已经提交后，把sealed layout“解封”回普通`Building`会重新
开放map/protect/reseal/start等构造能力，并让已终止Process拥有第二条布局历史。采用同一AddressSpace
生命周期中的teardown-only `TerminalRollback`，而不是新建回收authority或复制一份layout。

materializer只从`MmReadyFailureAllIpcReclaimed`进入该门：先对全部canonical root effect-free预检
exact Process/ExitOperation、BootGeneration/role、InitialLayoutSeal digest、PTE一致性和空device mapping
ledger；全部token就绪后才整批不可失败提交，并记录`MmReadyFailureLayoutsRollback`。任一root失败时
整个批次零状态变更。提交后仅existing canonical initial mapping removal和最终D90 reclaim可访问该
AddressSpace；普通map/protect/reseal/start/activate和SYSTEM MM pager路径全部拒绝。

完全相同的调用只读验证后置条件，不重复建reservation。后续PTE detach、shootdown或scrub失败时保留
`TerminalRollback`和dense materializer journal向前重试，绝不恢复`Frozen`/`DraftBound`或执行能力。
最终AddressSpace receipt仍必须等全部mapping、reservation、PTE、resident/device attachment为空后
才可签发；本阶段不能冒充完整materializer rollback或Process finalize。

## 35. 失败 generation 复用同一稠密页回滚核心，但 MemoryReclaimed 不是回执

直接定稿：不复制MM失败专用的mapping/page算法。现有published rollback driver按入口选择独立进度：
普通prepublication使用`PagesPublished/PublishedRollbackPrepared/PublishedRollbackDetached`；首次MM
Ready失败使用`MmReadyFailureLayoutsRollback/MmReadyFailureRollbackPrepared/
MmReadyFailureRollbackDetached`。两者共享exact MappingRecord removal、per-leaf unmap、resident release、
reverse scrub/recycle和actual count/digest累积。

失败generation的prepare阶段只有全部mapping、PTE和resident release token都就绪才开始detach；任何失败
逆序归还完整prefix并回到`MmReadyFailureLayoutsRollback`。一旦detach开始，PTE/attachment不回滚；gateway
scrub失败保留reverse journal，重试只处理未清页。对抗fixture在第3次scrub失败后续跑，21个页最终各回收
一次，完成态重试不再调用gateway。

清完memory object/mapping/page shadow后只进入`MmReadyFailureMemoryReclaimed`。分型返回值
`MemoryReclaimed`不含digest、不可转换为ledger rollback receipt，也不授权source释放；它明确防止调用方
把“页已清理”误报成“整代已Retired”。root draft、TerminationFact、initial HandleTable、空
`TerminalRollback` AddressSpace/ASID、Failed handoff、Process/Thread和LaunchAuthority继续保留，必须由
后续typed D90子阶段全部闭合后，materializer才能产生最终cleanup receipt。

## 36. 失败 generation 的 root finalize 是可恢复逆序 suffix，不接受通用 reclaim 代签

直接定稿：`MmReadyFailureMemoryReclaimed`之后，materializer进入
`MmReadyFailureRootsFinalizing`，按canonical root index逆序逐个完成D90。这样不新增稀疏root owner或
bitmap；`terminal_finalized_root_count`只描述连续completed suffix。每次重试先从ledger保留的resident
root identity取得Process/AddressSpace/context/lifecycle epoch，再与lifecycle TerminationFact、
CompletionRecord和`AddressSpacePhase::Reclaimed`全等核对已完成suffix，调用方不能自报进度。

每个未完成root在首次mutation前必须一次通过：exact termination/ExitOperation、固定IPC/device receipt、
无unpublished HandleTable staging、空`TerminalRollback` mapping/reservation/PTE/resident/device ledger、
ASID/TLB reclaim preflight、WaitCore全Thread unbind preflight，以及该root的exact BootServiceSet
LaunchAuthority仍为revocation 0、drafts remaining 0、staged 0。提交无普通错误：先commit wait unbind，
随后关闭initial HandleTable并回收AddressSpace/页表根/ASID、Thread和production Process publication，
回收StartPermit budget，最后撤销同一个LaunchAuthority。WaitCore与object router在实现中分成两个函数仅
因为二者同属`IpcAuthority`、需要结束Rust可变借用；二者之间禁止可失败调用、调度或回调，架构上仍是
同一线性化commit。authority也必须在prepare时固定，不能先Completed Process再尝试一个可失败的事后关闭。

这个路径不使用`record_reclaim_receipt(HandleTable|AddressSpace)`：completion bits只在same-gate commit中
紧邻真实资源关闭写入。MM初始表还必须恰好含一个Failed handoff observation；关闭它时只有
`BootMemoryHandoffAuthority` release hook可铸造`BootMemoryHandoffFailureReleaseReceipt`，绑定object与
原failure fact。materializer核对generation/role/StartFact、initial table snapshot、registry和failure
digest后保留该receipt。它不是capability，不转移registry/source/buffer lifetime，也不允许VU或普通IPC
构造；任何非MM表产生receipt、MM表缺失/重复handoff都属于事务错误。

单root预检失败时，此前suffix不回滚，当前root零修改；authority恢复后从exact边界续跑。测试已故意
移除MM WaitCore binding：service root先完成，MM预检失败且handoff仍Failed；恢复binding后只处理MM与PM，
最终三个Process均Completed、AddressSpace均Reclaimed、handoff进入Vacant。全部root完成只进入
`MmReadyFailureRootsFinalized`，仍不代表materializer Retired，也不能产生source rollback receipt。
下一提交点必须全代核对actual释放计数、最终digest、已清shadow journal与failure-release receipt，再铸造
failed-generation cleanup receipt并Retired；production ReadyFailed router在该点闭合前继续fail closed。

## 37. 失败 generation 最终退休复用 Retired，但使用独立 cleanup receipt

直接定稿：不再新增`CleanupAudited`长期phase。`MmReadyFailureRootsFinalized`已经表示全部live resource
authority闭合，最后一步只做无副作用的整代事实审计；成功后复用materializer既有`Retired`终态。为了不把
“已消费resident source的失败代”误装成prepublication abort，新增独立opaque
`BootFailedGenerationCleanupReceipt`，且不提供到`BootMaterializerRollbackReceipt`或
`BootGenerationRollbackReceipt`的转换。

最终审计的前置条件固定为：ledger仍是exact MM root的`RootReadyFailed/Unhealthy`，started mask恰为
PM+MM、Ready mask恰为PM；mapping/page/object live journal与move-only producer token均为空；actual
object、mapping、resident page、root launch、AddressSpace释放计数分别精确匹配blueprint；handoff
authority已经消费Failed observation并推进到该object generation的下一代`Vacant`，但尚未mint successor
（generation耗尽时允许authority `Retired`）。partial root suffix、handoff successor或任一计数漂移均在
shadow scrub前失败关闭。

审计按canonical root index重证ledger resident receipt、materializer object-set/security scope/context、
placement digest、InitialLayoutSeal digest、InitialHandleTable snapshot和完整initial object历史，再与
lifecycle TerminationFact、CompletionRecord和exact Reclaimed AddressSpace全等核对。这里发现并纠正了两个
易混淆语义：`prepared_initial_handle_count`在BootStaged后是历史基数，不是仍持有producer token的数量；
producer token数组应为空，但历史基数必须等于blueprint slot count。ledger resident receipt的
`final_layout_digest`表示InitialLayoutSeal digest，不是placement digest；最终摘要必须分别绑定两者。

cleanup digest采用独立domain，绑定generation、bundle/source lease provenance、root mask、unhealthy
masks/cause、object registry、每root materialization/object/context/layout/table/completion、Failed
handoff fact、actual释放计数和此前rollback digest。全部验证成功后才不可失败擦除root/layout/object/page/
initial-handle shadow，保存receipt，并把`Retired`作为最后状态写入；exact retry返回同一receipt，不重放
resource close。receipt只交给恢复协调者作历史审计，不能恢复旧registry、授权source rollback或延长boot
buffer lifetime；ledger继续保留原`Unhealthy`首因。

对抗测试现覆盖：service suffix已经完成而MM root尚未finalize时提前退休被拒绝；恢复authority后完整关闭
三root；final audit核对actual 9 objects、9 mappings、21 pages、3 root launches、3 AddressSpaces；首次
Retired与完全相同重试返回同一非零cleanup digest且不重复释放。下一实现项可以接production
current-execution ReadyFailed router，但只能调用这一条完整composite，不能增加兼容分支、半程成功响应或
新的ABI `HandleType`。

## 38. ReadyFailed ABI 不接旧 runtime；接线随唯一 BootGeneration owner 原子切换

直接定稿：Native ABI op=4的wire与PM/MM/ordinary root三类机制已经固定，但当前legacy
`proc.rs/trap.rs`只拥有旧runtime statics，没有exact BootGeneration ledger、materializer、handoff、
machine facets、完整IPC authority和恢复scheduler owner。此时把op=4接入production会新造一套并行
authority或把PM/MM降级成ordinary D90，违反D112 closed-world cutover。

所以当前production trap继续对Ready/ReadyFailed fail closed。未来唯一router必须由同一个test/new
BootGeneration runtime owner持有全部上述authority，从current Live StartFact反查root，按sealed身份
选择PM materializer closure、MM materializer closure或ordinary root transaction，并在返回调度器前
交付全部WakeBatch/记录cleanup owner。VU仍只提供status与nonzero digest，不能提供root index、generation、
exit id或cleanup选择。完成test generation与恢复owner后在C7整提交替换旧dispatcher；不建立临时
`proc.rs` bridge、双dispatcher、兼容operation或第二套静态表。

## 39. Boot-critical Device 在 StartCommit 激活，不生成“无设备却Ready”的driver

对抗审计发现C3固定包含block与virtio-rng driver，但旧InitialHandlePlan没有Device source，而通用
device设计的post-start activation依赖一个更早运行的resource service；C3 roster不存在这个root。
因此不先生成空壳driver ELF，也不把HiveBaseGateway或固定MMIO地址交给driver。

定稿为两层声明：`SOSIHPL2 Device`只保存symbolic resource key、Device v1 interface、exact
rights/budget并禁止delegation；D125 machine profile按exact plan digest/record index保存nonzero
platform-resource digest、DeviceClass、DmaIsolation、全等rights和activation policy revision。disk/VU
均不能声明PhysicalDeviceId、lease/MMIO/GPA/HPA/IRQ/DMA address。每个boot-critical driver root最多
一条Device，PM genesis和SYSTEM MM root禁止声明Device；多boot设备用不同root，普通post-boot driver
仍使用resource-service activation。D125 policy digest随schema直接升级到v2，不保留v1兼容域。

唯一发布点在source lease已关闭且D121 inventory Frozen之后的该driver BootServiceSet StartCommit。
同一owner联合machine semantic proof、exact BootStaged target、StartFact/lifecycle、Frozen inventory、
private HiveBase gateway、DeviceAuthority与D90 attachment gate；kernel-minted operation完成可恢复lease，
本地不可失败提交同时发布Device、fresh-table handle、device reclaim obligation、ledger与Process/Thread，
Thread Ready最后发生。当前代码只完成v2 decoder/profile/semantic preservation并让materializer在
capacity receipt前显式`BootDeviceAuthorityUnavailable`；这是当时的阶段门，已由§42的typed producer/
StartCommit全链接线取代，不再是当前实现。

## 40. Device 使用稳定ObjectRef晚绑定物理资源，禁止closure后改写sealed table

直接修正一个顺序矛盾：root materialization/source closure必须绑定完整
`InitialHandleTableSnapshot`，但boot reader关闭和D121 inventory Frozen之前又不能把启动盘/设备租给driver。
因此不能“closure后再往table塞Device”，也不能closure前伪造一个live Device。

定稿为既有DeviceAuthority新增内部`BootReserved`状态，而不是新增HandleType/placeholder capability。
source closure前，它从authenticated `SOSIHPL2` intent、D125 profile和exact root draft预留最终Device
slot/generation，铸造该object的revocation stamp，进入BootStaged table后反向绑定同一table snapshot；
此状态无PhysicalDeviceId、lease、binding，不能设备调用或retain。回滚由typed producer release且推进
object generation。

Frozen后，kernel-only gateway以四个digest words执行read-only `ResolveResource`；HiveBase只有在generation
resource-operation floor已提交时才扫描唯一resource digest，零/缺失/重复均拒绝，response回显digest并
携带physical id/revision/class/isolation/interface但不含lease/workspace/address。SoS exact-match后才使用
持久kernel-minted operation acquire lease，并在StartCommit不可失败半段把同一Device slot原地变为Live，
同时提交D90 obligation/ledger/Process/Thread。ObjectRef、grant和sealed table identity全程不变。若gateway
结果模糊，reservation与operation必须留待reconciliation，不能恢复Vacant；该操作/恢复owner是下一实现项。

## 41. Device reconciliation按exact operation恢复，不永久关闭整个gateway

直接定稿：boot与post-boot设备激活共享一个由本代持久resource-operation floor初始化的单调operation
allocator，不增加boot专用编号域。boot composite先read-only `ResolveResource`，并必须在第一次
PrepareLease之前把kernel-minted operation与exact `PhysicalDeviceResolution`一起绑定到
`BootReserved`；同值重入幂等，不同operation或resolution不能覆盖。attempt建立后恢复使用保存的
physical id/revision/class/isolation/interface，不重新解析后篡改旧operation语义。

回滚失败或grant读取不完整时，gateway与reservation都保留同一operation+resolution。此时不同operation零调用返回
`ProviderDead`，恢复owner只能用原operation重试幂等prepare/read/abort。完整grant继续原StartCommit；
exact abort成功按原错误退出；HiveBase仅在能证明同operation的abort已terminal且不存在live lease时返回
`StalePermit`，内核才清除旧attempt并允许铸造新operation。任何`ProviderDead`或无lease identity的歧义
结果都禁止清除reservation、释放Device slot或推进object generation。

operation只作为跨VS/HS的恢复关联键，不是capability，也不替代Device ObjectRef、grant/revocation或D90
义务。该恢复是driver StartCommit内部子事务，不新增长期BootGeneration phase；但scheduler必须保留其
owner并阻止依赖root继续启动。当前mechanism与host对抗测试已经完成，下一项是将其接入materializer、
object router、Frozen后driver StartCommit和失败清理；这项后续已在§42完成。

## 42. Boot Device producer与StartCommit全链接线

这次把§39—§41留下的“机制已经有了，但是唯一BootGeneration owner还没有接起来”补完。直接定稿如下：

1. materializer在source transaction仍然有效时，从exact `SOSIHPL2 Device` intent、D125 device profile、
   root launch draft和grant bounds构造`BootDeviceReservationSpec`。它只能向调用方交入的唯一
   DeviceAuthority预留最终slot/generation；reservation还必须保存boot attempt、physical slot generation、
   trust-policy epoch、source lease epoch和Device interface id，不能只靠bundle digest防跨启动ABA。不接受
   generic object、ambient gateway或调用方自报的物理设备。
2. 预留对象以最终`HandleType::Device` ObjectRef/revocation进入BootStaged table。全部root table提交后，
   materializer把actual nonzero `HandleTableSnapshotId`反向绑定到reservation；resident receipt再按实际
   producer object集合核对device count。原来的`BootDeviceAuthorityUnavailable`门和错误枚举直接删除，
   不做兼容：没有DeviceAuthority的调用方无法构造typed producer函数。
3. `BootObjectRouter`把DeviceAuthority作为必需字段。source rollback、prepared producer discard、staged
   table abort、`Close(StartPermit)`和PM child sweep都通过同一type-specific route释放Device；不允许把
   Device落回普通object arena，也不允许在不同authority里碰巧存在相同slot/generation时误释放。
4. post-MM driver StartCommit先完成lifecycle、Endpoint publication、machine facet、table集合和ledger所需的
   全部fallible preflight，之后才允许调用private Device gateway。`ResolveResource`只在尚无attempt时运行；
   kernel-minted operation与exact resolution必须先写入reservation，再执行第一个lease mutation。Device
   publication preflight还要把reservation的generation/root index/role、driver/lifecycle、workspace、
   AddressSpace和actual table snapshot与ledger admission plan全等核对，避免外部lease成功后才由assert发现错挂。
5. 完整grant把同一Device slot原地`BootReserved -> Live`。紧接着的本地publication half必须不可失败：先
   发布内核内部Process fact并设置`device_reclaim_required`，然后才允许Device清除boot provenance；再提交
   Endpoint/machine facet/root ledger，最后
   发布Process和Thread。为避免positional bool漂移，lifecycle改收typed
   `BootStartPublicationEffects { provides_ipc, requires_device_reclaim }`。
6. HS lease已经成功、Device已Live，但Process publication尚未完成，是正式可恢复状态，不是普通失败。
   Live record临时保留原reservation，拒绝retain、release和generic table teardown；相同StartPermit重试时
   gateway bridge识别同一Device已激活，不申请第二个lease，继续同一个不可失败publication half。
   `ProviderDead`返回`DeviceReconciliationRequired`且不terminalize root；`Close(StartPermit)`或PM child
   sweep命中pending publication也必须停止，不能释放外部live lease。重试时如果lifecycle、Endpoint或facet
   preflight已经漂移，同样只能保留owner并返回reconciliation required；不能因为本地条件后来失败，就把已经
   存在的物理lease送进普通StartFailed table cleanup。
7. 只有gateway已经证明attempt没有live lease的错误才允许清除operation并走terminal StartFailed；模糊
   read/abort一律保留operation、resolution、reservation和table owner。发布完成后boot provenance清空，
   Device才恢复普通driver-local语义，并由D90 exact revoke/reclaim receipt关闭。

这项闭合的是C3新BootGeneration mechanism的producer/start/rollback状态机，不是给legacy runtime增加一条
旁路。legacy `proc.rs/trap.rs`仍没有资格拼出这组authority，production入口继续等test generation和C7原子
切换。下一步review重点是三类故障注入：producer/table rollback是否推进Device generation；HS模糊结果是否
保持exact owner；本地Live但未publication的重试是否既不重复lease，也不允许提前cleanup。

## 43. 真实 C3 root 从 PM bootstrap coordinator 开始，不复制旧 service-pm

直接定稿下一条实现顺序：先形成第一个真实 ScriptOS Native SYSTEM root——PM bootstrap coordinator，
随后再实现 SYSTEM MM 的私有 registry import adapter。不能先把十份同样的“报 Ready 后自旋”ELF塞进
bundle，也不能把旧 `sos-services/service-pm` 的 PID、Message、场景分支和 QEMU-loader 假设带进新工件。

PM 在 C3 启动期只承担一项必要而且有界的职责：它从自己密封的 fresh InitialHandleTable 取得全部 non-PM
`RootStartPermit` 和一个 root-bound `BootMonotonicClock`，先以 exact
`PM BootCoordinator ReadyContract v1` 声明 bootstrap coordinator 已可用，然后按 canonical root order
机械等待每个 permit 的 `CommitEligible | Terminal` level，调用 typed StartCommit，并在成功后关闭该
permit observation。后一个 root 的 readiness仍由 kernel ledger根据 direct StartAfter DAG计算；PM不能
自报 dependency、root index、generation或 Ready，不能按服务名扫描，也不能改写装配顺序。这里的机械
BootServiceSet choreography不等于 workspace 启动编排：默认 normal workspace、环境激活、装配图选择与
普通 exec仍由 bootstrap assembler/assembler负责。

PM v1 不发布尚未实现的 lifecycle service Endpoint，也不取得 ambient HiveBase gateway。所有十个 root
完成真实协议以前，machine manifest仍不填 BootServiceSetPolicyProfile，signed bundle/raw image也不把
单个 PM artifact冒充完整 C3 generation。PM 的 EntryContract 固定 dense 初始槽：slot 0 为 ProcessSelf，
slot 1..9按 root index保存九个 child StartPermit，slot 10为Clock；fresh generation固定为1。这个布局同时
由 shared authority-free contract、PM工件和未来 D125 producer消费，不能在三处手写不同常量。

任一启动前错误使用 `BootRootReadyFailed` 报告分型 failure digest；PM已经 Ready 后若 permit terminal、
ABI边界破坏或 StartCommit/Close 失败，则使用普通 `ProcessExitDeclare`，由未来唯一 BootGeneration router
选择generation-wide PM-loss事务。PM不直接重启机器、不循环 Close 未启动root、不伪造cleanup receipt。
完成证据必须包含 host contract测试、ScriptOS custom target ET_DYN/无relocation/无INTERP/W+X检查，以及
canonical root artifact builder 对真实PM ELF的回读；在 production router接线前不运行它，也不增加旧
`trap.rs` bridge。

## 44. SYSTEM root PackageRevision 由包内容与构建契约唯一派生

PM ELF 能被 root loader 接受，不等于它已经是真实 PackageRevision。不允许正式 C3 工件继续
由命令行传入一个人工 nonzero digest，再把这个值当成包身份。对 closed-world SYSTEM root
直接定稿一条高层 producer：先校验并规范化原始 ScriptOS Native ELF，再从完整的
不可变包事实计算 PackageRevision digest，最后才把该 digest 写入 RootImagePlan。generic
root-artifact 转换器仍然只处理“已由 Package Store/受信 producer 选定的 exact revision”，
不因此获得包选择或授权能力。

SYSTEM root PackageRevision v1 使用 domain-separated BLAKE3，按 canonical order 绑定：原始
ELF 的 exact bytes/length；Native 构建契约 digest；EntryContractId；ReadyContract digest；
KernelABIRevision、TrapAbiClass、Startup ABI 和 root loader policy revision；以及按声明顺序排列的
strictly-increasing `DependencySlotId -> exact PackageRevision digest` 绑定。只哈希revision列表无法
区分两个不同`/deps` slot的绑定，不是v1有效输入。Native 构建契约又必须对实际用于生成该 ELF 的
compiler/toolchain identity、custom target spec bytes、cargo/build-std contract、codegen/link flags与 linker
script bytes做长度分隔的 canonical hash。构建脚本必须将同一份实际参数同时交给 compiler
和 producer，不接受无法回指构建输入的固定假 digest。

root role、root index、BootGeneration、RootImageBytes object ordinal、栈大小、启动 deadline 和初始 grants
不进入 PackageRevision；它们是部署、布局或机器策略事实，继续由 RootImagePlan、
ExecutionContext、D125 profile 与 root_input_digest 绑定。因此同一个不可变包可以在两个
策略允许的 root 部署中复用，但任何代码、对外契约、精确依赖或 Native 构建 ABI 漂移都会
产生新 PackageRevision。PM v1 为全静态链接工件，dependency revision list 为空；Rust crate
编译依赖已经进入同一 ELF bytes，不得伪造成运行期 `/deps` 绑定。

高层 producer 的输出为 exact `package_revision_digest + RootImagePlan + RootImageBytes`；不新增
可以被当作 capability 的 package receipt。未来 manifest/profile producer 从 plan 回读该 digest，Package
Store 从其持久 manifest/content 重算该 digest。formal gate 必须证明 PM 由此路径产生，且
plan 中的 digest 与 producer 返回值全等；只跑 generic builder 或用占位 digest 不再算真实
SYSTEM root 证据。单个 PM 工件仍不进入 machine manifest，直到十个 root 的 exact
package/image/context/handle policy 全部闭合后才原子并入 D125 generation。

## 45. SYSTEM MM 的真实 handoff 是受信工件的先行 staging，不是 kernel trait 跨地址空间写内存

对现有 `BootMemoryImportGateway` 再做一次端到端审计后，直接定稿一个必须修正的表述：
kernel-private gateway 可以协调 kernel 内的 materializer/handoff/ledger，但它不能在不引入另一条
共享内存权威的情况下，直接把 Rust 内部 snapshot 写进另一个 VU Process 的私有 registry。
真实 SYSTEM MM adapter 因此采用“用户态先完成 staging，kernel 后发布所有权”，不再把 host
fixture 的同地址空间 trait 调用写成 production 事实。

### 45.1 authority 与 snapshot data 完全分开

`HandleType::BootMemoryHandoff` 仍是唯一的导入权威，仍使用 ABI tag 32；33–63 继续保留。
不增加 `BootImportReceiptHandle`、`BootRegistryHandle`、通用 `Buffer` source 或者可被 IPC 转发的
receipt。MM 从 handoff 读到的 canonical stream 只是本代已验证内存事实的不可变数据投影，
不能单独 authorize import、mapping、page release 或 source lifetime。一个没有 exact handoff object 的
Process 即使获得全部 stream bytes，也不能提交 MM Ready。

M1 只在现有 handoff interface 上增加两个只读 operation：

1. `SnapshotDescribe`：无 descriptor、无 deadline、无副作用，返回 exact schema revision、logical
   word count 和 fixed chunk width；
2. `SnapshotRead`：输入一个 chunk index，每次只返回三个 `u64` data word。最后一个 chunk
   的非逻辑尾部必须为零，越界 index 必须无副作用地拒绝。

这条路径故意不接受用户指针，不在引导期铸造通用 Buffer authority，也不给 MM 一个
ambient HiveBase gateway。24-byte chunk 在最坏 profile 下会带来数千次同步 trap，但这是单次、
有界、pager-critical root 启动前的冷路径，先选择小而可审计的 ABI。只有实测证明这成为
启动瓶颈后，才可以新 revision 增加一个 handoff-owned bounded import window；不得回退到
raw pointer 或普通 shared buffer。

### 45.2 canonical stream 本身就是 transfer identity

stream 使用显式 little-endian `u64` word schema，不序列化 Rust `repr`/enum discriminant/padding。
header 先给出 generation、source lease epoch、bundle digest、registry namespace high-water 与
root/object/page actual count；随后按 root index、object slot、
resident-page journal index 的 canonical order 放置全部事实。每类 record 有固定 revision 和固定 word
width，保留位必须为零；unknown revision/tag/reserved bit/count overflow/非递增 ordinal 全部拒绝。

`transfer_digest` 改为对这一 exact semantic stream 做 domain-separated BLAKE3-256；digest 自身不进入
自己的 hash 输入，其余 header/record word 全部
进入。kernel 和 MM 共用同一 authority-free encoder/verifier，不再保留“内部 struct hash 是一份身份、
对外 stream 又是另一份身份”的双解释。stream 必须覆盖现有 transfer digest 已覆盖的全部
root lifecycle/context/layout/table、MemoryObject/MappingRecord/AddressSpace 与每页 resident/content/
seal/accounting fact，不得用 count 或某个外部 digest 代替具体 record。

stream 可以包含 opaque `ResidentPageId(slot,generation)`、MappingId 和 AddressSpaceId 作为 MM 后续对账
locator，但永远不包含 GPA、HPA、PTE pointer、backing token、rollback token 或者 page-authority MAC。
resident source/content policy 是已验证历史事实，不是新的 page install/release capability。

snapshot 读取发生在 MM 声明 Ready 之前，所以 stream 不预言也不携带
`ready_contract_digest/import_operation_digest`。前者只由 exact MM package 在最终 current-execution
调用中给出，后者再由 handoff authority 从 transfer + Ready + exact StartFact 派生。否则会要求
mechanism 层提前硬编码某个 MM 包的服务契约，还会制造不必要的先后循环。

### 45.3 用户态 staging 在 Ready ecall 之前已经完整

SYSTEM MM v1 使用唯一 bootstrap Thread，不调用 heap、pager、VFS 或普通 IPC 来完成 import。
root image 为 maximum root/object/page profile 预留完整 `BootWired` `.bss` staging；容量不足、stream
校验失败、duplicate identity、range overflow 或者 registry high-water 不守恒，全部在 Ready 前进入
SYSTEM-MM-specific `BootRootReadyFailed`，不得调用普通 Ready。失败时这块 staging 只是失败
Process 的私有 bytes，materializer/handoff/ledger 仍是零修改的唯一 owner。

校验成功后，MM 已经把完整 registry 放入最终内存位置，但它还没有被 Ready 发布，也没有
依赖 root 能通过 StartAfter。MM 随后使用现有 `CurrentExecution::BootRootReady` 传入完整
ready-contract digest。production router 从当前 Live `StartFact` 识别 exact SYSTEM MM，在其 sealed
InitialHandleTable 中解析唯一 handoff object，并进入
`commit_boot_memory_handoff_and_mm_ready`。普通 Ready helper 仍必须拒绝 MM；这是同一 wire operation
根据 kernel-sealed root role 选择唯一 typed composite，不是给 MM 一条 raw receipt 旁路。

production `BootMemoryImportGateway::prepare_import` 不再声称“把 snapshot 写入 MM 内存”。它对
exact current MM/handoff/stream transfer digest、最终 Ready 契约、由 authority 派生的 import operation
与“MM 已完成 staging”的 typed
acknowledgement 作最后一次无副作预检，返回 move-only kernel commit plan。用户态 staging 的正确性
来自 exact trusted MM PackageRevision 与共用 verifier；kernel 不伪称能密码学证明另一地址空间里的
Rust container 状态。ScriptOS 对 MM 的威胁模型本来就是 trusted/fail-stop，而不是 Byzantine MM。

Ready composite 的不可失败半段不需要再写用户页：它通过 materializer retirement 撤销 kernel
引导策略副本，提交 handoff/ledger，并发布 Ready。这一 Ready 可见性就是 MM 中已经
完成的 registry 从“不可发现 staging”变成“本代唯一策略 owner”的系统级线性化点。
M1 只有一个 MM Thread；将来加入并行 worker 时，Ready wrapper 必须以 release 发布私有 registry，
worker 必须以 acquire 观察，不得把内存顺序性留给某个 CPU 的偶然行为。

### 45.4 状态、重试与失败语义

- `SnapshotDescribe/Read` 只在 exact handoff `Armed` 且调用者是其绑定 MM `StartFact` 时可用。
  读取无进度状态，同一 chunk 可等值重试；读与读之间不增加 bitmap/cursor authority。
- materializer 在 `MmStarted` 期间已禁止改写 registry＋Ready commit 必须再次重算同一
  stream/transfer identity。两次不等是 kernel invariant failure，不能让 MM 选择某个版本继续。
- `prepare_import`/Ready preflight 失败保持 materializer=`MmStarted`、handoff=`Armed`、MM not Ready；
  MM 可对同一 immutable stream 重试调用，但不能提交不同 digest。
- 一旦成功，materializer=`Retired`、handoff=`Committed`、ledger 保存 exact fact。此后 snapshot
  read/re-import/rollback 全部 fail closed；重试只能对 handoff/ledger committed fact 做等值观测。
- MM 在 Ready 前死亡使用已定稿的 SYSTEM-MM-specific ReadyFailed/D90/materializer cleanup。MM 在
  Ready 后死亡则 materializer 已不存在，只能按 PagerEpoch/checkpoint/oplog recovery 或使 generation
  unhealthy；不得从 kernel shadow registry 恢复。

这一定稿不做后向兼容。现有 host fixture gateway 保留为 composite 顺序与失败原子性证据，
但不再被当作真实 MM adapter；实现完成门必须同时包含 shared stream verifier、真实
ScriptOS Native MM ELF、canonical PackageRevision producer、kernel typed route 与完整 Ready/ReadyFailed 对抗测试。

## 46. SYSTEM MM staging 工件已形成；production boot owner 未接线前不提前宣称可启动

本轮直接完成了 §45 的前四个可独立验证交付物，并把“代码存在”和“机器上可达”继续分开记录。

1. shared `boot_memory_import` 已固定 revision 1：header 50 words、record header 3 words、root payload
   66 words、object payload 52 words、page payload 24 words；全部是显式 `u64` fields，不取 Rust struct
   layout。closed-world ceilings 为 16 roots、128 objects、1024 resident pages，对应 maximum logical
   stream 35,842 words；MM `.bss` 因而精确预留 286,736 bytes。
2. kernel materializer 已能从真实 root receipt/object registry/mapping/page journal逐 word重建 stream，
   每次 Describe/Read重查 exact MM `StartFact + handoff`，最终 Ready preflight再计算同一 transfer
   digest。host closed loop已实际走过“逐三 word读取 → MM-owned fixed storage → shared verifier →
   Ready composite”，不是手工伪造 stream fixture。
3. `runtime-native` 只暴露 typed Describe/Read wrapper；`scriptos-mm` 是单 bootstrap Thread、无 heap/
   pager/VFS/普通 IPC 的真实 Native ELF。当前正式构建结果是 RV64 zero-entry ET_DYN、无 relocation、
   无 interpreter/W+X LOAD，ELF约 51 KiB，RW mem size由上述 BootWired BSS主导。
4. system-root artifact producer 已增加 canonical `mm-v1`，Entry/Ready contract来自 shared vocabulary，
   不接受外部 digest；formal ABI gate同时构建、审计并物化 `scriptos-pm` 与 `scriptos-mm` package
   artifact。两者仍未写进 machine manifest；默认单 workspace，也不把 A/B workspace测试写进契约。

真实快照测试还裁掉了四个容易被“host形状测试”掩盖的错误假设，这些不是放宽安全性，而是恢复
底层类型本来的语义：

- `MappingId` 是完整 `u64`，stream verifier不得要求高 32 位为零；
- RootImage 第一页的 `source_offset=0` 合法，必须用 nonzero source length/digest 约束，不用 offset
  冒充存在位；
- `entropy_quality=0` 是当前 `DegradedNoEntropy` 的合法编码，非零 `layout_generation` 与 sealed
  placement digest才是必需事实；
- `OwnedInitialized + ZeroPrivate/CopyPrivate` 尚未 content-seal，`seal_epoch=0` 才 canonical；只有
  `VerifiedImmutable + CopySealed` 必须携带非零 seal epoch。不能为了字段整齐而伪造 seal 历史。

本切片尚未把这两个 provider operation接进 production trap，也尚未让 production
`CurrentExecution::BootRootReady` 持有 live BootGeneration/materializer/handoff statics。当前 runtime
仍对这些请求 fail closed；这是明确缺口，不是兼容旁路。下一原子切片必须先建立唯一 production
BootGeneration owner，把 `BootMemoryHandoff` cap route和 MM Ready/ReadyFailed special router一起接入
同一 lifecycle/ledger/wait mutation gate，再允许 PM/MM packages进入 test BootGeneration。不能只把
Describe/Read塞进generic `ObjectAuthority`，也不能只让 Ready成功而没有同代 materializer owner。

## 47. 正式 block 数据面先脱离 legacy runtime；Device wire 仍等待联合 authority

对 C3 的下一批 root 做依赖审计后，不能直接复用 `crates/virtio-blk`：它明确是冻结到 C7 删除的
Version=1 驱动，依赖固定 aperture 扫描、caller 提供 GPA 和旧 A/B workspace 数值修正。把它链接进
新的 block root 会绕过 D121/D124、DeviceHandle、MMIO attachment 和 DMA pin 四个已经定稿的边界。
也不能先给 `HandleType::Device` 增加一个收 raw GVA/GPA/pin 的临时 `CapInvoke` operation；现有
权威契约要求 Device、AddressSpace、HiveBase aperture 与 SYSTEM MM pin 在同一 production composite
内提交，单独存在的 wire 只会制造假可达面。

当前可独立闭合、且后续不会被推翻的最小切片是把纯 block service 数据面从冻结的
`sos-services` 移入 `scriptos-system-services`。不保留旧 crate re-export，也不复制第二份实现。
状态机不持有 DeviceHandle、MMIO、DMA address 或 Buffer capability；Endpoint/Buffer adapter完成
真实 attachment 校验后，只给它一个 adapter-local、generational `BufferTransferId` 关联键。该数值
不是授权，client payload中的同值必须被忽略，完成或取消时仍由 adapter向 live Invocation/Buffer
authority重新解析。

block request直接用封闭枚举表达`Read | Write | Flush`，不再用“零长度+空Buffer”伪装flush：

- Read要求`WriteTransferred` buffer custody，成功完成前caller不能观察目标window；
- Write要求`ReadBorrowed`，driver只读exact授权window；
- Flush没有Buffer或LBA，仍占用queue credit并绑定request/queue/lease epoch；
- device completion只能产生`Success | DeviceError`。`Cancelled`和`CompletionUnknown`只由本地
  reset/revoke transaction生成，不能由driver completion payload自报；
- reset推进queue epoch。pending Read变`Cancelled`，pending Write和Flush变
  `CompletionUnknown`；这些终态继续占据原slot，直到consumer显式领取，禁止自动重放或静默丢失；
- LBA、block count、乘法、Buffer offset/length和custody在占用credit前全部checked。这里的
  `capacity_blocks`是上层resource policy已经排除protected boot ranges后的logical namespace，不是
  raw device capacity的ambient grant。

这项只形成正式SYSTEM服务可复用的authority-free状态机，不宣称block driver artifact已经存在。
后续最终可达顺序仍是：production BootGeneration owner与MM route闭合；Device map/DMA/interrupt
typed composite接线；真实SYSTEM block root组合共享transport并发布Endpoint。依赖机制可以在到达
该切换点前独立落地，但不能提前开放trap。默认machine仍只有一个normal workspace，A/B只用于测试矩阵。

## 48. 解除C3“原子接线”和十root前置条件之间的依赖环

对正式kernel入口继续审计后，原计划中“BootGeneration owner、BootMemoryHandoff dispatch、MM
Ready/ReadyFailed route、test BootGeneration machine wiring下一切片一次完成”的字面顺序无法执行：
D125禁止在十个真实SYSTEM root artifacts齐全前生成C3 test generation，而block/rng root又依赖
Device联合权威和现代transport。若把“原子”解释为禁止先落任何依赖机制，就会形成owner等待root、
root等待Device/transport、Device route又等待owner的闭环。

这里固定区分两类边界：

- production可达性切换仍必须是一个整提交：同一唯一owner同时取得ledger/materializer/lifecycle/
  WaitCore/typed producers，开放BootMemoryHandoff CapInvoke和MM Ready/ReadyFailed special route，并由
  exact test BootGeneration证明。缺任一项就继续`UnsupportedOperation`，不保留runtime switch；
- 该提交的无权威或不可达依赖机制允许先独立落地并验证，例如root ELF、canonical producer、现代
  VirtIO协议核心、Device/MM/DMA composite和owner storage/layout。它们不能注册production trap、
  不能生成synthetic Live caller、不能把两root/占位root当D125 generation，也不能修改旧harness。

因此下一实现批次先抽出现代VirtIO核心。`virtio-block-core`是唯一Version=2协议机制，只处理MMIO
身份/feature/config/split queue/reset/notify/interrupt closure；HiveBase仍持protected boot reader的
PhysicalDevice、reservation、LBA policy与source closure，未来VU driver则持DeviceHandle、SYSTEM MM
pin与Buffer adapter。core接受的queue device address只是已验证placement，不是DMA grant。冻结的
Version=1 `virtio-blk`不重导出、不调用新core，并在C7随旧runtime删除。

## 49. Device gateway operation id 只有一个代际命名空间

继续审计DEV-1时发现，原实现把`next_gateway_operation`放在
`DeviceActivationPermitArena`中，但MMIO map/unmap、DMA pin/bind/unpin和revoke也使用同一种
`DeviceGatewayOperationId`。如果每类局部arena各自从floor起号，就会在同一BootGeneration内产生重复
identity；如果production composite继续接受裸operation参数，又会把防重放边界退回调用约定。

定稿如下：

- 唯一counter属于`BootGenerationLedger`签发的`DeviceGatewayOperationAuthority`，不属于Device、
  permit、MM或adapter；
- 只能从exact `InventoryFrozenReceipt.resource_operation_floor`按inclusive语义初始化，每代最多签发
  一次。`SourceReleasePending`时签发、重复签发、zero floor和`u64`耗尽全部失败；
- authority不是Handle、不可复制、不进Native ABI。production不存在raw-floor构造器；测试构造器只在
  `cfg(test)`中；
- activation permit arena只保留slot/generation，seal时借用同一authority取号。boot reserved Device、
  post-start resource-service activation、MMIO map/unmap与DMA backing pin/unpin因此已经共享一个counter；
- 取号不是授权。事务要先完成本地无副作用preflight，再把operation固化进exact typed journal，随后
  才能触碰HiveBase；重试复用journal中的同号，不能再mint；
- 本节定稿时Device-domain DMA bind/unbind与revoke仍带裸operation接缝；后续§52已完成bind/unbind
  迁移，revoke仍待处理。production Device CapInvoke与private SBI接线继续关闭，不能把本次authority
  收口写成DEV-1完成。

## 50. MMIO operation journal必须早于跨层副作用

将MMIO的裸operation参数改成代际authority取号时，发现旧composite还有一个更严重的
恢复空洞：HiveBase commit结果不确定且abort失败时，它会把本地Prepared attachment与
operation一起删除。HS可能已有live aperture，但SoS失去了唯一reconciliation key。

已按下列规则收口：

- `map_device_mmio` 不再接收caller选择的operation。Device与AddressSpace的本地容量检查都成功后，
  从唯一`DeviceGatewayOperationAuthority` mint，先写入Prepared MMIO attachment，再调gateway；
- transport/commit/abort不确定或committed grant畸形时，只释放可重建的VS leaf reservation，
  保留`PreparedMmio(mapping_operation, aperture?)`。同一exact request重入会重建AS reservation并
  用原operation恢复，不另建attachment；
- generic `abort_attachment` 只能删除尚未绑定mapping operation的纯本地Prepared MMIO。
  operation可能已跨层后，只有受信gateway证明exact terminal abort才能调专用终结路径；
- `begin_driver_revoke` 原本也会无条件擦除Prepared attachment。现在它先检查同driver的
  MMIO/DMA journal；已有gateway operation时整个revoke begin零副作用拒绝，只清理尚未跨层
  的纯本地reservation。driver死亡不授权丢弃HS orphan的唯一恢复键；
- `unmap_device_mmio` 也不再接收裸operation。AddressSpace先产生无副作用的exact owner/perms
  detach preflight token，再把代际authority铸造的unmap operation写入Live attachment，然后
  不可失败地清PTE并进入`VsDetached`。unmap/release失败后，
  `LiveMmio(unmap_operation) + VsDetached` 共同保留，重试必须使用同号；
- 这一批提交时只收口MMIO；后续§51已闭合backing pin/unpin。Device-domain DMA bind/unbind与
  本节完成时Device revoke仍是DEV-1债务；该阶段性描述已由后续§53取代，production
  CapInvoke/private SBI继续关闭。

回归证据覆盖了“HS可能已commit、abort失败”后原operation恢复发布，以及unmap首次
失败后第二次仍发送exact同op。

## 51. DMA backing pin与Device-domain binding分开收口

继续审计DMA后发现，旧实现虽然已经保存`pin_operation`，但`pin_dma_buffer`仍由调用者传裸号，
并在gateway prepare失败、commit后abort失败以及malformed committed grant时统一撤销本地pin与
resident reservation。HS可能已经持有live backing，此时kernel会同时失去operation和exact page-set
owner；“quarantine后释放本地状态”不是安全回滚。

定稿并实现如下：

- backing pin在SYSTEM MM plan、pin slot与全部ResidentPage reservation完成后，才从唯一代际
  `DeviceGatewayOperationAuthority`取号；在第一次gateway调用前写入Prepared pin journal；
- operation尚未绑定时的本地失败可调用`abort_local_pin`。operation可能已越过gateway后，transport
  error、commit/abort不确定和malformed grant都保留Prepared pin与resident reservation；
- retry用同一plan与exact resolved page set命中旧Prepared记录，ResidentPage authority逐页重查
  object index/workspace/security scope/share/source/backing operation以及`dma_pin_prepared` owner，
  再重建move-only witness；不创建第二份reservation；
- 只有受信gateway返回exact `TerminalAborted`，专用终结路径才释放resident reservation并推进
  pin generation。quarantine只隔离HS orphan，不授予local abort；
- backing unpin不再接受caller operation。零device-use preflight后取号并固化进Revoking；unpin、
  resident detach和terminal release任一步失败，后续都从Revoking/BackingDetached恢复同号；
- backing pin/unpin只解决“这些resident pages是否被HS固定”。把live backing绑定到某个Device
  lease/IOMMU domain是另一组事务，需要独立mapping/unmap operation、共享grant与gateway composite。
  在本节完成点，`DmaDeviceBindingReceipt`等仍只是不可达host零件；后续§52已删除它并闭合新的
  bind/unbind机制；本节完成时Device revoke仍是下一批DEV-1缺口，该阶段性描述已由§53取代。

回归证据新增“不确定commit后同pin generation、同operation恢复发布”和“malformed grant保留journal，
只有exact terminal abort后才允许新generation”；完整kernel测试371项全绿。

## 52. Device-domain DMA binding必须是独立的三权威事务

backing pin只证明一组resident pages在物理层不可迁移/回收，不证明任何Device可以访问它。下一批
Device-domain binding按以下契约实现，不沿用caller构造的私有`DmaDeviceBindingReceipt`：

- shared gateway定义唯一`DmaDirection`、opaque `DmaDeviceAddress`、
  `DmaDeviceBindingGrant`与`DmaDeviceUnmapReceipt`。grant绑定exact
  `DmaDeviceBindingId + DeviceLeaseId/epoch + WorkspaceResourceIdentity + DmaBackingPinId +
  backing byte range + direction + mapping operation + device-visible address`；receipt再绑定
  exact unmap operation。device-visible address只在binding存续期内供SYSTEM driver写descriptor，
  不是HPA/GPA authority，不能持久化、转授或在另一binding中重放；
- HiveBase新增bounded binding ledger，状态只单向
  `Prepared -> Live -> Unmapped -> Released`，另有`Prepared -> Aborted`。它同时向exact live
  lease与live backing pin登记唯一use；同一backing pin在M1最多一个binding。backing unpin必须在
  Prepared/Live/Unmapped binding全部不存在后才可开始；
- 有IOMMU时backend为exact lease domain建立连续device-visible IOVA window；no-IOMMU时只允许
  SYSTEM driver私有bounce/ring，并要求backend能证明整个range属于该workspace、物理固定且形成
  设备可用的隔离连续window，不能满足就结构化拒绝，不能把任意resident GPA/HPA回显给driver；
- kernel map composite先live-resolve pin并预留单一pin-use，再预留Device attachment；全部本地
  preflight成功后从唯一代际operation authority取号并同时固化到Prepared attachment。随后才调用
  HiveBase。transport/commit/abort不确定或malformed grant时，Prepared attachment与pin-use共同保留；
  exact retry恢复同一二元journal，不铸造新号。只有exact terminal abort能同时清除两者；
- kernel unmap必须先有driver quiesce/reset的typed前置事实。它把unmap operation固化到Live
  attachment后调用HiveBase unmap；验证exact receipt并完成HS terminal release后，才在同一kernel
  mutation gate中不可失败地删除Device attachment与pin-use。release回复丢失时HS保留exact-idempotent
  tombstone，kernel仍以同op重试；
- mapping/unmap operation与backing pin/unpin operation是同一代际命名空间中的四个不同identity，
  不能互相复用。production private SBI、Device CapInvoke与DMA数据面在这份闭环及正式backend完成前
  继续关闭。

实现复核标记：本节机制已落到shared、HiveBase与kernel三层。旧caller可构造的
`DmaDeviceBindingReceipt`已删除；kernel map现在先持久化operation，commit effect后回复丢失会保留
attachment+pin-use并用同号恢复；unmap先持久化typed quiesce sequence和operation，HS release首次
失败时两份本地use仍保持Live，第二次调用复用同号后才同时删除。HiveBase backing pin新增exact
binding-use gate，`Unmapped`尚未`Released`仍禁止unpin；no-IOMMU普通TransferredBuffer在backend调用
前即被拒绝。PhysicalDevice lease同时计数Prepared/Live/Unmapped binding，硬件stopped fact和lease
reuse都要求计数归零，不能靠绕过binding ledger提前回收设备。当前没有借此开放production入口：
真实IOMMU/连续bounce backend、private SBI编码、
SYSTEM MM/Buffer/driver adapter、BootGeneration owner和Device revoke仍是后续审阅项。这里关于revoke的
阶段性描述已由§53取代。

## 53. Device revoke 以每个 physical lease 的独立 operation 收口

继续把§52接到driver death/D90时，现有host机制暴露出四个相互关联的错误：kernel另设
`next_revoke_sequence`，绕开本BootGeneration唯一operation authority；一次driver级sequence被复用于
多个physical lease；Device先进入`Revoking`后，DMA unmap仍要求`locate_live`而无法执行；HiveBase
只统计DMA binding，不统计MMIO aperture，且`release_stopped`立即清槽，回复丢失后同一调用无法证明
旧lease已经释放。它们不能分别用宽松判断修补，否则会产生多个恢复所有者。

定稿如下：

- revoke是**每个Device/physical lease一笔**cross-layer transaction。kernel先对exact Device、driver、
  D90 `ExitOperationId`和全部Prepared journal做无副作用检查，再从同一
  `DeviceGatewayOperationAuthority`取一个新号，并在第一次HiveBase调用前固化到该Device的
  `Revoking`记录。一个driver持有N个Device就有N个不同operation；driver级
  `DriverDeviceReclaimReceipt`只聚合全部per-device terminal事实，不发明第二个序号或权限；
- `Live -> Revoking(operation)`立即拒绝新MMIO/DMA/interrupt/queue建立，但已有Live attachment必须仍能
  走既有逆序事务完成unmap。所有Prepared attachment——包括尚未越过gateway的纯本地记录——都由原
  map composite持有，revoke不得顺手删除；发现它们时begin零副作用失败。这样DMA的paired pin-use不会
  被Device authority单边遗失；
- HiveBase `begin_revoke`只封闭新建资源，Revoking lease仍允许携带更高operation的MMIO/DMA unmap。
  hardware-stopped grant只有在该lease的MMIO aperture计数、DMA binding计数以及以后接入的interrupt/
  queue use全部为零，且受信平台backend已经完成quiesce/reset后才能产生；kernel本地attachment也必须
  为零才能消费；
- stopped grant不是lease release。HiveBase release必须进入exact-idempotent `Released` tombstone，绑定
  physical device、lease generation/epoch、resource revision和revoke operation；同一请求重放成功，
  错tuple拒绝，并返回语义不同的`PhysicalDeviceReleasedGrant`。只有更高代际operation开始时才可回收
  该tombstone；此时旧请求的stale结果只表示已有更高不可逆事实，不能复活旧lease；
- kernel只在HiveBase terminal release成功后把`PhysicalDeviceReleasedGrant`收束为本地
  `DeviceReleasedReceipt`，再把Device变成`Revoked`。较早的stopped grant不能代签。回复不确定
  时保持`Revoking(operation)`，用原号恢复；不得先给D90 receipt。全部属于driver的Device都处于
  `Revoked`、attachment为零后，Device authority才铸造opaque driver级receipt；lifecycle与Device
  authority仍在一个外层gate中消费它；
- 无法reset、事实畸形或operation不一致时隔离该physical lease/Device及其剩余attachment。不能把
  `ProviderDead`、空attachment布尔值或“driver已经退出”解释成释放成功。

本节不增加Native ABI，不为旧revoke sequence保留兼容解码；`revoke_sequence`字段、getter和本地counter
直接删除。production private SBI的stop/release编码仍需在正式backend具备platform reset、interrupt与
queue closure后一次开放；host composite先作为closed-world机制验证，不把半条revoke路径暴露给VU。

## 54. Device GPA aperture先进入machine policy，再保留真实4KiB G-stage owner

审计block driver最短生产路径时确认，当前不能直接生成一个“能Ready但没有Device operation”的root，
也不能把旧raw-address/pin字段临时塞进Native Device schema。`Device=19`已有对象与host composite，
但正式Device CapInvoke/private SBI尚未定义；越过这个边界会把测试可达误写成生产数据面。当前先完成
它所依赖的、仍不可从formal trap到达的G-stage机制。

代裁决和实现如下：

- Device GPA范围是D125 `MachineGenerationManifest`的一等machine fact，不再由HiveBase Device模块
  单独维护。exact start/end进入machine-policy digest，domain从v1直接推进v2，不保留兼容路径；
- 当前QEMU C3 visible range固定为`0x2000_0000..0x2020_0000`。它最多容纳32个16页mapping，
  ceiling只是实现预算，不是ABI。原host fixture的`0x4000_0000`与kernel placement第一窗口重叠，
  不能继续作为Device GPA；
- visible range必须4KiB对齐、不超过2MiB并位于一张L0 table。为了让table owner唯一且不引入共享
  L1 mutation，本切片进一步独占其所在1GiB Sv39x4 root branch；machine manifest在构造时拒绝任何
  kernel placement window共享该branch，boot-private branch也必须不同；
- raw kernel materializer从同一G-stage backing增加两张预留页：一张Device L1、一张Device L0。
  build阶段要求root slot、L1、L0全零；move-only target按child-first/root-last安装空拓扑，随后与
  boot-private aperture和kernel backing一起进入唯一composite handoff owner。任何一项未move、地址/
  workspace/profile不符或拓扑漂移都阻止execution record发布；
- receipt不再保存安装private branch之前的陈旧table digest。finalize在boot-private与Device拓扑都
  已安装后重算完整G-stage table digest，并额外绑定Device profile与实际L1/L0 HPA；receipt digest
  domain直接推进`ScriptOS HiveBaseKernelBootstrapReceipt v2\0`，不接受旧摘要；
- 新backend只映射exact profile内4KiB leaf，最多16页，R固定、W按grant、X永远关闭；host range不得
  与root/L1/L0 backing别名。它验证整张L1除唯一L0链接外全零，并要求整张L0每个valid PTE都能由
  aperture ledger解释。检测到未登记leaf时保留现场并拒绝，不做“修复性清零”；
- backend构造若发现target不一致，返回`(error, target, shootdown authority)`，不吞掉唯一owner；
  map prepare失败零PTE副作用，map abort必须释放已预留shootdown；unmap在清PTE前也必须先完成
  shootdown资源预留。unmap receipt可提前构造为本地intent，但只能在PTE清除和shootdown线性点后
  发布；
- shootdown contract固定为fallible `prepare`与infallible `commit/abort`。prepare必须在页表变化前
  预留本generation exact residency set的所有mailbox/ack或等价resume barrier；commit在release-visible
  PTE store之后保证目标hart完成`HFENCE.GVMA`或在完成前不能恢复workspace。旧best-effort remote
  fence、本地hart fence和commit阶段临时分配都不能适配该trait。

这次不开放Native ABI、不添加legacy adapter，也不宣称block root可运行。formal boot owner已经持有
真实table target与leaf算法，但具体多hart shootdown authority、private SBI Device operation、interrupt
以及SYSTEM MM/Buffer/driver adapter仍是下一依赖。只有这些闭合并由test BootGeneration覆盖后，才可
把block driver Device intent变成真实可用root。

## 55. G-stage shootdown先闭合唯一transport，residency仍由下一层单一owner派生

审计现有HiveBase多hart路径后确认，`mp.rs`已经有唯一`RFENCE_BUSY`、每hart不可覆盖slot、IPI kick和
remote ACK服务点；问题是旧`remote_fence`在调用时才争抢gate/slot，并在超时时返回错误，因此不能放在
Device PTE effect之后。`rpc.rs`是另一条旧单槽call路径，不能再发展成第二套shootdown系统。

本轮定稿并实现：

- 复用现有gate与slot，slot状态增加`Reserved`。private G-stage prepare先验证decision hart在线、
  exact host target全部enabled+online、16KiB hgatp root对齐、非零14-bit VMID、4KiB GPA range以及
  Device单次最多16页的上限，再取得全局gate、为所有remote target写入exact request facts和单调
  reservation sequence，最后仅发布`Reserved`。目标hart只服务`Requested`，因此prepare阶段不会
  提前执行fence；
- prepared token不实现`Copy/Clone`，Device backend也删除`Prepared: Copy`约束。map/unmap commit和
  abort都从本地slot move出唯一token；错误状态恢复原slot后fail-stop，不制造第二份commit authority；
- abort只允许在PTE effect之前，核对owner hart、gate、target、root、GPA/page count、VMID与sequence后
  清理。gate竞争失败是零副作用可恢复错误；取得gate后若发现sequence耗尽或非Idle slot，说明代际
  身份耗尽/旧effect歧义，直接fail-stop并保留现场，不能假装普通prepare失败；
- commit发生在Device leaf store与`fence rw,rw`之后。它把全部remote slot从`Reserved`发布为
  `Requested`，本地与远端对每个4KiB页执行VMID-scoped `HFENCE.GVMA`，等齐exact ACK才清slot和gate。
  RISC-V约定的operand形态固定为`rs1 = GPA >> 2`、`rs2 = VMID`；不把GPA原值误写入rs1。PTE effect后
  没有错误返回：token漂移或ACK缺失使HiveBase保留gate/slot并fail-stop，绝不恢复workspace；
- 旧VS-stage SBI RFENCE继续使用同一gate/slot，但不被适配成G-stage commit，也不参与target推导。
  这保证任一时刻仍只有一个remote-fence transport owner，没有legacy bridge或双mailbox。

边界必须保留清楚：`PreparedGStageShootdown`只证明transport资源已锁定，不证明caller给出的hart mask
属于某workspace。下一切片要让唯一workspace G-stage composite owner绑定
`WorkspaceResourceIdentity + root generation + hgatp root + VMID + immutable schedulable route +
active/resident sets`。prepare只能从它冻结的resident快照派生host target；pending期间禁止新activation；
成功commit后`resident = active`。首次在某hart安装hgatp前还要先做该VMID的本地全量closure并登记
`active+resident`，切出则先离开旧hgatp再只清active。该owner不能藏在调度器不可访问的Device leaf
adapter里，也不能由Device grant/普通IPC提供mask。完成它以前production MMIO继续关闭。

## 56. residency与Device table合为boot workspace的唯一G-stage composite owner

继续实现§55时发现，如果把residency对象单独藏进一个未来才构造的Device adapter，formal entry和调度器
无法登记第一次hgatp安装，结果仍会形成“Device自己认为无人驻留”的副本。定稿是不新增全局表，而是把
现有`DeviceGStageBackend`直接作为boot workspace G-stage composite的一部分：

- kernel materializer完成receipt后，handoff owner不再单独保存裸`DeviceGStageTableTarget`。它用opaque
  `KernelBootstrapReceipt`中的workspace、root generation、hgatp root、VMID、decision hart以及已adopt的
  machine inventory构造`BootWorkspaceGStageOwner`。构造失败归还/隔离原table target，不从GPA、Device
  grant、普通IPC或legacy `GuestContext`恢复身份；
- 当前M1默认只存在一个SYSTEM boot workspace，schedulable route只admit manifest指定、同时也是
  init且online的decision hart。A/B workspace只是旧测试形态，不是默认条件；第二workspace和多hart都不
  写死。owner仍保存集合而非单个布尔值，未来machine profile可以整体批准更大route，但不能由运行时
  请求临时扩大；
- owner初始处于`Unpublished`且`active=resident=0`，不是两个可能形成非法组合的布尔值。formal entry先把
  root状态推进`ActivationPrepared`并取得one-shot initial activation；若execution record preflight失败，
  exact abort退回`Unpublished`，不会遗留可重放token。随后
  再把kernel execution record不可逆推进Entered；此后commit已无可失败步骤：先执行
  `fence rw,rw + hfence.gvma x0, exact-vmid`，登记decision hart为active+resident并标记root published，
  assembly随后才写hgatp。原entry中的`hfence.gvma x0,x0`删除，避免用刷新所有VMID掩盖缺失身份；
- root未published、workspace/root不匹配、active不是resident子集、resident越出schedulable或已有pending
  时，Device prepare零副作用拒绝。合法prepare保存generation-local单调operation、active/resident快照
  和range，再从resident派生唯一host target交给§55 transport；target mask从未成为gateway参数；
- commit/abort都要求prepared token、pending snapshot、workspace/root generation/root/VMID完全一致。
  abort保留active/resident；commit等齐transport ACK后执行`resident=active`再清pending。任何post-effect
  漂移fail-stop；不能把caller重复请求解释成新mutation。

本轮只完成当前single-decision-hart formal owner及Device mutation所需状态机。若未来machine profile允许
多hart，同一owner还要暴露严格的scheduler transition：首次/被成功shootdown清出resident后的切入先在
目标hart做exact-VMID closure，再登记active+resident，最后发布hgatp；切出先离开旧hgatp再只清active；
pending期间两者都禁止。不得为此建立第二张residency表。boot-private source branch仍由同一个
`BootPrivateHandoffOwner`在decision hart串行关闭；在route扩展为多hart之前，也必须把该特殊closure接入
同一remote reservation，不能继续只做local fence。private Device CapInvoke/SBI尚未开放。

验证边界：formal host/cross/ELF/debt门已通过，且`hfence.gvma a0,a1 = 0x62b50073`、
`hfence.gvma x0,a1 = 0x62b00073`由本机RISC-V assembler/objdump独立复核。尝试补跑冻结的legacy QEMU
VERIFY时，QEMU在执行任何guest指令前拒绝当前HEAD：重新全量构建的`sos-kernel`第三个LOAD segment为
`0x85025000..0x8520f020`，与固定loader `service-mm@0x85200000`重叠；其中BSS主要是
`LIFE_AUTHORITY`约1.04MiB与per-thread kernel stacks 512KiB。该重叠不是本轮HiveBase改动产生，但说明
旧harness当前已不能作为运行证据，也就没有实际执行本轮共享RFENCE gate。不能把cross build写成QEMU
通过。C7前置门必须单开P0：要么在不建立双runtime/新兼容地址层的前提下恢复这份冻结harness，要么
先让test BootGeneration完整替代其判定；在二者之一完成前，“旧harness仍是可回退T3证据”不再成立。

## 57. private Device transport先只开放寄存器能完整表达的MMIO闭环

对照shared、HiveBase与SoS后确认，底层Device并不是“还没有协议”：lease、MMIO、DMA、revoke的
typed authority和host composite都已存在，缺口是formal raw-kernel trap只接受boot handoff extension，
shared六寄存器Device extension也只定义了lease/resolve `0..=6`。直接新造一张control page会把能在
寄存器内完整表达的MMIO也拖入第二套mailbox生命周期，同时掩盖现有G-stage owner实际已经具备
正式backend的事实。

代review的定稿和实现如下：

- 保留唯一`DEVICE_GATEWAY_EXTENSION`，function号append-only：原`0..=6`不变，`7..=11`依次为
  `PrepareMmio/CommitMmio/AbortMmio/UnmapMmio/ReleaseMmio`。不增Native syscall、HandleType、SBI
  personality或legacy alias；
- `PrepareMmio`的六个argument只是`lease, window_index, window_offset, length, writable,
  operation`。HS对u16/u32缩窄、bool和所有reserved word做canonical检查；原lease function也同步
  补上了忽略reserved word与interface revision截断的漏洞。request中永远没有workspace、root、VMID、
  hart mask、HPA或caller-selected GPA；
- prepare返回opaque `DeviceApertureId`且G-stage leaf仍无效；commit才返回绑定exact lease/
  epoch/workspace/operation的GPA span。unmap回执绑定mapping operation与严格更大的unmap operation，
  release必须回传该exact tuple。回复丢失时重试原operation，不取新号；
- formal `boot_kernel_trap_handle`只在`scause=10 + exact sepc + current hgatp + decision hart +
  record workspace/root`全部一致时接收Device extension。它把调用交给已安装的
  `BootPrivateHandoffOwner`；后者一次持有`MmioApertureAuthority<32>`和现有
  `BootWorkspaceGStageOwner`，因而aperture ledger、页表、VMID和residency没有第二个owner。Frozen
  inventory之前统一WrongState；冻结的legacy `GuestContext` router对`7..=11`永不可达；
- SoS增加基于同一`DeviceGatewayTransport`的typed MMIO adapter。它对prepare/commit/unmap/release的
  每一个identity和位域重建并逐字比对；HS已声称success却返回零/错型/错workspace/错operation/
  错page count、未知status或带非零保留字的回复时，不把它降级为普通descriptor error，而是记录exact
  orphan aperture（如果可解码）并关闭整个transport generation。没有“只关某个function”的半隔离状态；
- MMIO wire语义不需要control page。页集DMA才超出六寄存器的完整表达能力；后续必须单独
  定义kernel-only、VU-invisible、generation-bound的Device control object，不复用boot source mailbox，也不传页的
  HPA/GPA列表。

验证边界：SoS host 377 tests通过，新增wire用例覆盖exact四段往返、malformed/unknown commit隔离与
exact terminal-abort区分；
HiveBase使用已安装RISC-V target的cross check通过。旧QEMU harness仍受§56披露的LOAD重叠阻断，
本轮没有运行guest，不声称T3。Native `Device=19` CapInvoke还没有把live driver、typed Buffer
descriptor和该adapter收入同一production gate；DMA/interrupt/queue/reset/stop的wire也仍关闭。下一切片应先
定义Device CapInvoke的最小operation schema与kernel production owner，不在协议尚未闭合时暴露MMIO给VU。

## 58. Device Native v1先固定wire与唯一generation owner，不提前打开trap

继续沿`Device=19`追到formal `cap_invoke`、`ObjectAuthority`和MMIO composite后发现，直接增加一个
Device match arm仍会留下第二个owner：切片开始前lease gateway和MMIO register adapter分别拥有恢复/隔离状态，
而唯一gateway operation counter又只由BootGeneration ledger签发。若production各构造一个wrapper，MMIO
已经因畸形commit隔离时lease路径仍可能继续发请求；若用固定floor在proc static重建counter，则会复用
operation id。两种都违反已经定稿的generation fail-closed与唯一operation namespace。

代review定稿如下：

- Native Device v1只定义`MapMmio=1`与`UnmapMmio=2`；不加syscall、HandleType、SBI personality或旧
  operation alias。其它低位operation暂未定义，高位`0xffff_ff00..`仍是通用meta；
- Map使用exact 48-byte little-endian immutable Buffer descriptor：`interface_revision,
  descriptor_bytes, window_index, flags(Writable), reserved, mapping_key, window_offset, gva,
  length`。Buffer只读授权、deadline/revocation、exact长度、reserved/alignment/overflow在副作用前完成，
  随后一次复制为kernel typed request。AddressSpace/workspace/driver/lease、guest/host物理地址、aperture/operation均不由
  descriptor提供；GVA只是对绑定AddressSpace的布局需求，不是物理授权；
- `mapping_key`由driver选择但只作同一Device内的幂等关联，不是capability。Map成功返回
  `[mapping_key,gva,length]`；Prepared重试复用原gateway operation，Live exact重试返回原成功，key相同但
  descriptor漂移返回Stale。attachment/aperture/lease/operation不暴露；
- Unmap使用一个inline `mapping_key`、无descriptor/attachment和canonical zero deadline。它不再次消耗
  MapMmio budget，但仍重查exact Device target、live caller与绑定AddressSpace；terminal release保留bounded
  Released tombstone供丢回复重试，未知key不能伪装成功；
- 新`DeviceGenerationOwner`必须move持有ledger唯一operation authority与唯一gateway session；lease/MMIO/
  后续DMA/stop共享其generation quarantine。不得让`DeviceLeaseGateway`和MMIO adapter各持一个局部隔离态，
  也不得从raw floor重建owner；
- 本切片只允许wire、不可达owner storage、host mechanism和文档落地。production trap仍保持
  UnsupportedOperation，直到BootGeneration owner、live driver、初始Device/Buffer handle和这个owner在同一
  整提交切换；不借legacy runtime或synthetic caller证明可达。

实现结果：shared ABI已提供exact 48-byte little-endian typed descriptor；kernel把lease与MMIO transport
合并为同一个`DeviceGatewaySession`，`DeviceGenerationOwner` move持有该session和ledger签发的operation
authority。Native adapter在所有副作用前验证canonical shape、Device/Buffer exact handle、MapMmio与
Buffer.Read grant、revocation、有限BootMonotonic deadline、descriptor以及StartFact lifecycle epoch/
AddressSpace。Unmap只重验exact Device ownership，不让已到期/撤销的Map right阻塞teardown。每Device的
新mapping key严格单调，live/released exact重试均不再次调用gateway；旧key在bounded tombstone被复用后
仍返回Stale而不会ABA。SoS host 378 tests通过，其中新增端到端fixture证明map与unmap各只产生一次private
transport effect；production trap保持不可达，故没有扩大运行时攻击面，也没有伪称QEMU证据。
