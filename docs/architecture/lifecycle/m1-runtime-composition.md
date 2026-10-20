# M1 运行组成与组件交接

> Target invariant，2026-10-03，依据用户对D132–D138的确认与继续完成工程设计的授权收敛，决策索引见[D139](../../decisions/D139-m1-runtime-composition.md)。
> 本文固定跨组件的启动、所有权和交接选择；各组件原有权限、持久化、D90与线级规格继续适用。以下接口名是语义操作，不预占opcode或新handle tag。字节布局与实测资源数值由对应OpenSpec首个规格切片产出，不能用估算值冒充工件证据。

## 1. 实例与持有者

M1运行一个SYSTEM control VM和一个机器预配置的normal VM，每个VM各有一个SoS kernel、本地PM/MM/Audit。HiveBase统一持有物理帧、G-stage、VM执行与设备授予；本地kernel对象和账本不跨实例共享。

每个VM仅一个assembler实例，从自举到运行持续持有本workspace的AssemblyHead和launch权。SYSTEM assembler不写normal的运行AssemblyHead；它提供只读的机器批准初始输入，normal assembler在自己的域导入/恢复。M1不引入第二个bootstrap/runtime assembler，也不实现BootRoleLease热交接。

| 对象/功能 | M1持有者 | 关键限制 |
|---|---|---|
| VM/frame/G-stage/最终reset | HiveBase | 不解析用户包图、文件树、密码或默认DAG |
| 本地Process/Endpoint/Handle/Wait | 对应kernel，生命周期由本地PM协调 | 跨VM重建局部引用，不复制裸handle |
| 本地内存/映射/匿名pager | 对应MM | ready后唯一owner，不回退kernel物化器 |
| 本地审计 | 对应Audit | 独立source/窗口；normal sink可经本机通道访问SYSTEM raw |
| 物理block/rng/UART | SYSTEM内各设备driver | normal没有设备/MMIO整盘权 |
| raw-store、Package、Identity、Credential、Terminal | SYSTEM普通服务或下述固定自举seed | service scope由真实grants限定，不因SYSTEM身份取得任意权限 |
| normal VFS、Environment | normal内以SYSTEM身份运行的服务 | 只管理本workspace授权数据；SYSTEM身份不等于位于SYSTEM VM |
| Assembly/启动选择/快照与分支目录 | 各本地assembler | 单writer；不代替VFS/Env数据提交或Identity授权 |
| 默认蓝图推进 | 各workspace选择的loader | 调用assembler启动服务，不自己mint进程权或回收资源 |
| 默认登录控制循环 | SYSTEM Terminal中的独立逻辑模块 | 复用已有可信输入/呈现进程，不新增login daemon；不承载KDF/身份策略 |

raw caller roster固定九个逻辑domain：SYSTEM Package、Identity、Credential、assembler、Audit，以及normal assembler、Audit、VFS、Environment。domain号由machine profile生成，不把表顺序当ABI；正常用户不直接持有raw domain。暂不增加SYSTEM VFS/config daemon，也不把normal私有数据合并进SYSTEM assembler域。

## 2. 三个启动阶段与第一个assembler

基础OS完成点只含PM、MM、Audit；尚无上层服务执行。随后固定workspace就绪步骤提供加载器必需的存储/包输入，最后启动所选loader。loader再执行可改造的上层蓝图。这些阶段独立报状态，不把上层Ready反向算成基础OSReady。

| 阶段 | SYSTEM VM | normal VM | 完成条件 |
|---|---|---|---|
| 基础OS | PM → MM → Audit | PM → MM → Audit | 本地生命周期/内存接管/审计收集可用 |
| 固定workspace就绪步骤 | block与rng；raw与Entropy；Package；本地assembler；最后loader | 装配本机服务引用；本地assembler；最后loader | seed依赖成立，loader已收上下文/只读配置/能力并可报状态 |
| 默认可改上层图 | Identity → Credential；UART → Terminal；启动预配置normal容器并等其支持服务 | VFS、Environment；各自NoEnvironment自举 | 所选必需服务及交互前置满足，随后允许登录尝试 |
| 每次用户激活 | Terminal组织认证、admission与seat交接 | assembler准备用户投影并启动shell | ControllerReady之后才attach输入 |

SYSTEM就绪步骤的顺序是固定启动依赖，不是把默认用户DAG塞进PM：block/rng不相互等待；raw依赖block，Entropy依赖rng；Package依赖raw；assembler依赖Package/raw；所选loader经assembler普通launch后最小交接。MM早期device布局沿D115允许明确DegradedNoEntropy，不因rng尚未运行形成环；后续新分配按已有熵合同处理。

### 2.1 有限自举seed，复用一次性物化

第一个assembler和存储服务不能依赖尚未启动的assembler/Package。解决方式是复用已认证boot bundle的load-ready输入和预封StartPermit，而不新增常驻启动服务：

- signed startup条目明确区分`Foundation`与`WorkspaceSeed`。只有PM/MM/Audit属于Foundation健康闭包；SYSTEM的block/rng/raw/Entropy/Package/assembler及normal的assembler是固定WorkspaceSeed。所选loader不是固定seed，它使用普通SYSTEM launch。
- BootRootMaterializer在MM接管前一次物化本代已批准的Foundation及WorkspaceSeed映射/初始句柄。所有页都进入同一MM handoff和回收账本；seed只准备、不执行。MM Ready后materializer照常永久退役，绝不重新为新包提供物化服务。
- PM先完成Foundation，再按固定workspace就绪步骤消费exact seed permits。seed的启动来源和权限固定；后续死亡不伪装Foundation root死亡，按其依赖范围停止workspace就绪/上层图并保留诊断。PM/MM/Audit死亡仍走本地根失败合同。
- 这一分类扩展替代旧“所有预物化条目都是基础root”的部署假设；线级profile/RootImagePlan wrapper必须同代硬切。普通caller不能请求seed路径，不能用包名/role字符串创建新seed。
- normal的kernel/基础/seed字节在启动设备移交SYSTEM block driver之前，沿同一受保护boot source取得并保留有界source lease；normal延后执行时不让HiveBase重新抢占已交付的磁盘设备。全部候选页、失败和未执行seed均有原owner回收责任。

默认normal容器是machine policy指定的既有workspace输入，不是用户运行时CreateWorkspace。HiveBase分配本次runtime generation，normal先以无用户状态启动；IdentityBootstrapPermit绑定这个真实generation，首次enrollment才提交UserCreatedFact和初始membership。容器存在不代表已有用户、admission或可运行shell。M1不因此开放D119通用创建或未来clone。

### 2.2 从C4迁移

PM/MM/Audit保留Foundation；block/rng/raw/Entropy/Package/assembler迁为WorkspaceSeed；Identity/Credential迁为默认上层服务。新增UART/Terminal、normal VFS/Environment与可替换loader均走普通服务启动。kernel不以旧RootRoleId决定新健康策略；raw/domain/设备授予绑定真实boot条目或assembler密封服务身份。旧C4 generation及其证据保持历史有效，新profile不维持两套兼容部署。

### 2.3 初始能力与启动必要性

下表是授权的最小范围，不是可由配置任意补填的handle清单。具体slot/rights/接口revision由B1/F1统一规格；DeviceHandle、MemoryControl、AuditStream、StartPermit和普通client Endpoint保持不同类型。

| 进程 | 启动所需主要输入/能力 | 必要性与限制 |
|---|---|---|
| 每VM PM | 本地预封permits、生命周期/停止与Ready观察 | Foundation；不读包、DAG或normal对端进程表 |
| 每VM MM | 本地BootMemoryHandoff、MemoryControl、明确的HiveBase resource接口 | Foundation；Wired闭包不等待raw/Package；只有本地对象权 |
| 每VM Audit | 唯一本地AuditStream、clock、有界spool；sink就绪后受限raw client | Foundation先收集，持久化不构成raw启动前置；不能消费对端stream |
| block/rng seed | machine-approved exact DeviceHandle、MM device/DMA client | 为raw/Entropy提供物理输入，driver独占设备lease；用户配置不能增加MMIO范围 |
| raw seed | block、MM受限bulk、clock及机器caller-domain policy | 持久控制数据必须先可读；不理解文件/包语义，调用者domain由可信subject/grant核定 |
| Entropy seed | rng byte source、MM/clock与批准profile | 为enrollment/secure操作提供CryptoReady；MM早期显式降级，不反向等待Entropy |
| Package seed | 自己的raw domain、trust policy、MM sealed内容路径 | ordinary launch前必须能按exact revision验证/读取内容；无用户domain写权 |
| 各assembler seed | 本地LaunchAuthority/PM/MM、Package client、自域raw、只读初始输入；normal另含本机exports | 首个普通服务及持久Head的唯一owner；SYSTEM主体scope由machine policy密封，不能任意伪造User |
| 每workspace loader | 选定config RO view、scoped assembler launch/status/stop、clock | 不授raw任意写、MemoryControl、设备或认证管理；只能使用被授予scope内的节点 |
| Identity/Credential | 各自raw domain、typed互访；Credential另有Entropy与SecretBuffer/KDF预算 | ordinary SYSTEM服务，不依赖用户namespace/env；bootstrap permit绑定真实normal generation |
| UART/Terminal | UART有exact设备/MM grants；Terminal仅typed UART、seat/session、认证/admission、状态和scoped assembler client | Terminal不拿设备权、verifier或全机reset；login-control只组织typed流程 |
| normal VFS/Environment | 各自raw client/domain、MM/clock与scoped调用验证 | 普通SYSTEM服务，NoEnvironment自举；User子树/view在admission后取得 |

启动必须预检Foundation收集窗口能容纳达到持久sink的整段调用链及其维护预留；如果真实signed profile做不到，generation在副作用前拒绝。默认图新增节点也受声明的资源总量及现有grant ceiling约束，不能以“用户可编辑”绕过资源准入。

## 3. 启动配置、管理与显式恢复

每个workspace的配置持久owner是自己的assembler；SYSTEM配置由SYSTEM assembler管理，normal配置由normal assembler管理。复用assembler的raw domain和控制面元数据，不增加配置服务。每个启动选择保存exact loader PackageRevision/Action、不可变config object引用、所需包闭包和版本；当前实例固定已选版本，发布新版本只影响下次启动。

SYSTEM raw/Package在loader前就绪，因此assembler可以通过本次loader的Namespace只读view提供所选配置的payload slice。固定路径`/system/loader/configuration`只对Kernel密封的exact loader selector可见；每次Read最多480字节，assembler用自有RawStore client按范围读取已提交的不可变config ObjectId，并核对原对象长度，loader没有raw枚举或写权。view绑定本次payload的长度/digest和配置revision；默认实现解析DAG，其他loader自行解释同一有界字节入口。完整VFS/Env/User均不是配置读取前置。

接口流程固定为：

1. 有权限的管理调用提交新config及exact loader/action，assembler先检查调用者授权和对象边界，保存不可变对象/包引用。
2. assembler CAS下一次启动选择；回复丢失按原operation恢复，当前loader不追随Head变化。写配置成功不等于图可运行。
3. loader报告本代必需目标达成，assembler核对exact实例和已声明目标，持久记录`last-usable`的loader/config/引用集合。该记录与下一次选择分别表达不同事实，但复用同一owner的元数据提交，不另设全局Head。
4. 坏配置或服务故障保留诊断和last-usable，不自动切换。正常管理会话可以明确选择下次使用哪个版本。
5. 若登录图损坏，M1恢复入口是受信QEMU host上的离线provisioning工具：VM停止后挂载同盘，核对原raw记录和已保留工件，更新同一启动选择。它不重置凭据/用户数据，也不提供guest无认证恢复shell。原盘不可验证时拒绝修改。

机器策略明确授予初始owner启动配置管理操作，绑定真实首次UserCreatedFact和当前有效会话；这是一项单独管理grant，不是“normal owner天然拥有SYSTEM管理权”。普通用户数据/包权不推出该权利。后续新用户/权限委托不在M1扩展。

加载器OS接口只包含Start上下文（workspace/generation、配置RO入口、scoped assembler与状态/停止能力）、最小交接报告、状态观察和Stop。状态区分交接完成、图正在加载、目标可用、失败、停止；这些是服务状态，不增加kernel BootGenerationPhase。默认loader一次按拓扑推进有界节点，Ready由provider原接口返回，StartAfter只排序，Requires还控制失败传播；不自动重启或在线换loader。加载器启动的普通服务统一以该loader为BoundToLauncher生命周期父项，由assembler密封该关系；loader死亡后本地PM沿既有死亡/停止机制关闭其管理的服务，不依赖已死loader推进。固定seed不属于这个子树。跨VM容器仍由HiveBase持有，SYSTEM loader失效仅撤销其上层依赖与准入，不把normal裸ProcessHandle交SYSTEM PM。

### 3.1 默认loader的复用路线

2026-10-03用户明确：是否采用[zinit](https://github.com/threefoldtech/zinit)以整体架构契合和降低复杂度为准；不符合或需要大规模改造时仅参考。根据已核对的平台耦合，当前以服务状态/依赖推进等设计参考为主，默认loader仍按现有assembler/PM/Wait/stream接口实现最小闭环。整体移植及其验证不再是BP1/BP3前置；可独立分离、少量适配且能降低维护成本的局部代码仍可复用。

这里对应传统init职责，SoS首个VU仍是PM，loader仍为workspace就绪蓝图末项的普通服务。M1的typed Ready、整图预检、失败停止、next-boot选择及最后数据关闭保持，不为使用上游代码引入Linux/POSIX兼容层或改变OS合同。源码事实与实施边界见[zinit参考评估](../../../openspec/changes/c5-service-startup-blueprint/zinit-reuse.md)。

## 4. 本机调用边界

M1选有界异步本机通道，不引入网络协议或gateway daemon。HiveBase绑定双方kernel与共享的Wired传输资源；两侧kernel复用Endpoint/Invocation/Handle表管理局部代理与导出项。只有机器/装配批准的provider可建立对应导出，gateway不搜索服务、不选择包。

每个请求绑定machine epoch、两侧workspace/kernel generation、channel generation、请求序号、目标导出及接口revision。source kernel认证原caller/context/权限与预算，destination重验绑定并建立本地调用事实；可信来源不从payload读取，两侧Audit分别记录，不合成全机EventId。普通OwnCall与显式DelegatedCall规则不变，跨VM也不产生隐式父链。

M1只支持实际consumer需要的typed endpoint、stream、受限对象引用和Buffer转移，不开放任意kernel对象导出。远端引用在接收侧重新mint局部handle，并以原export/generation绑定撤销；PID、VA、RawHandle、ReplyHandle不直接穿过边界。

Buffer先使用有界copy，禁止共享可写guest内存。Move在发送侧escrow，接收侧发布前source不可用；未发布的确定失败可撤销，已发布或未知则不恢复source权。Borrow只在原调用寿命内有效；secret暂存页保持Sensitive/NoDump并在成功、取消、死亡后scrub。copy不把Move改成两边可访问。

取消/timeout/peer death落在原request记录上，不重发未知非幂等业务；有界in-flight表保留终局直到双方ack或通道退役。退役撤销对应export，未知转移资源由原owner隔离至D90/整实例停止，不能提前双重归还。队列数据槽与完成/取消/收尾预留分开，控制页Wired；fault与D90不得等待对端补它们自身的页。

## 5. 审计批次与有限额度

选择创建顺序的已闭合前缀，一次只持久一批。kernel在现有AuditStream binding中保留一个有界额度窗口：Pending、Terminal未交付、已交付、Dispatched前撤回。完整记录在Drain后归Audit；窗口只保存seal/退款所需最小状态，不再保留第二份记录或新增公开receipt对象。

语义操作为`ReadProgress`、`SealPrefix`、`AcknowledgePrefix`，继续使用唯一AuditStream权限。Seal拒绝越过Pending或未交付Terminal，返回本stream/代际、cut、交付条数和撤回条数，并记住唯一in-flight边界。kernel不为整个批次做密码学摘要，不声称观察磁盘。

Audit将记录与stream身份/cut/前批引用写入自己的raw域，并以原Head CAS和durable receipt确认发布；随后ack exact cut。kernel核in-flight绑定、单调性与唯一消费者，回收该窗口的累计额度，重复ack不重复退款。撤回项参与闭合/退款计数但不伪造Terminal。未知写效果按原raw合同停当前路径，下代mount恢复最后Head，不恢复旧RAM额度。

普通业务高水位先暂停；维护调用照常审计，有单独且有限的准入/内存/I/O预留。使用实际选定调用链检验批次可回收额度超过交付新增债务，超出支持能力则停止而非无限排队。每个本地stream独立核算，包括normal经SYSTEM raw的两侧记录。

首次激活屏障固定启动cut，等待其durable及sink可用；不能让发起checkpoint的同步调用等自己的Terminal持久才回复。触发先回复“已接受”，原调用终结后由Audit推进，后续状态观察属于cut之后。停止时同样先冻结新业务、终结已准入业务，再固定选定业务cut；最后维护后缀按D136/D138允许易失。

## 6. 默认登录、SecretBuffer与会话

默认登录节点由Terminal内的login-control模块承载，Terminal是可信交互门的发布者；它检查SYSTEM/normal支持服务、两侧审计启动checkpoint、Identity/Credential和当前seat。loader只观察节点Ready，PM不聚合业务门，assembler不采集秘密。

Terminal创建一次性SecretBuffer，采集后Move给Credential；跨服务不Borrow。Credential的KDF只在本地借用受保护映射，所有成功/失败/取消/D90路径scrub。Terminal/login-control、assembler、loader不保留已Move秘密，也不将其放图变量、argv/env/审计或scrollback。该选择消除原§2.25.3与§2.25.11的Borrow/Move冲突。

enrollment沿原Prepared credential→Identity UserCreatedFact/初始membership提交→Credential Active，成功回到正常登录。Verify产生有限会话，Identity对exact normal generation做admission；login-control把一次性admission经本机typed引用交本地assembler，assembler准备namespace/env/stdio和shell普通StartCommit。session先detached，ControllerReady匹配当前shell后Terminal清空旧输入并attach。

登录失败结束attempt；Start前失败释放准备，Start后失败走D90。shell exit/崩溃关闭本次session和env overlay，按BoundToLauncher关系停止子项，回可信登录；不自动重启shell、不关机。凭据/成员变更不随数据rollback，重启不恢复认证会话。

## 7. VFS、Environment与持久版本

normal VFS拥有data/safe/tmp的实际对象、File/Directory接口和名称解析；assembler拥有只读namespace/Action选择；Environment拥有base/session/view。VFS/Env以NoEnvironment启动并先恢复无用户控制状态，用户子树/EnvView只在admission之后选择。Package内容经SYSTEM Package受限读取，不直接把raw地址变成File授权。

M1存储采用不可变路径复制的有序B+树：目录`name bytes→FileId`、inode索引`FileId→metadata/FileRevision`及文件extent映射。分支Head选择树根，写只改对应叶及祖先；不做overlay父链读取、在线CDC、独立pack格式或自动compaction。名称比较沿既有raw bytes规则，不隐式Unicode折叠。

元数据节点使用4KiB payload，短内容上限256 bytes内联；较大内容用最大64KiB的immutable extent，4KiB为部分更新单元，复用旧extent未改范围。常数进入唯一格式/profile，在首个codec切片验证记录开销、上限和真实读路径；不能宣称4KiB修改只花4KiB磁盘。共享scope从workspace/User/Package既有边界派生，BranchId不写入共享节点使fork整树重写。

每个分支的VFS Head在一次raw CAS发布该次目录/inode/extent组合。M1持久write/rename/unlink成功返回以这次Head durable为准，避免再加一层后台脏写状态；大write允许分段成功，返回实际提交长度，unknown段不能伪报成功或无效果。读写句柄绑定branch/FileId和grant，rename不改已打开对象，unlink去名字而有效旧handle可继续访问，最后关闭后不再对外可达；不承诺物理回收。

Environment保留base CAS、session export和进程RO EnvBlock。cwd/身份/stdio独立，不由env推导；进程getenv不IPC，旧进程不追随新base。fork只固定持久base，未commit的export不进入fork。

## 8. fork、分支选择与rollback

assembler保存一个有界分支/快照目录，复用自身持久控制元数据；每项绑定assembly、VFS data/safe roots、env base及parent lineage。当前分支的选择仍由同一assembler持有，不建立第二个日常AssemblyHead writer。VFS和Env继续各自提交分支内容。

管理操作一次一笔：关闭目标新launch/mutation → 停止会写它的用户应用并完成已有写入 → 各owner提供持久版本 → assembler先保留完整引用，再CAS目录发布snapshot或fork。管理请求由服务持有原operation，发起命令随用户激活退出也不丢掉决定，重登后查询原结果。fork创建不自动切分支；默认初值与父本选定版本完全一致，后续双方独立。

分支选择与rollback都是停止旧激活后的干净选择：assembler先在原operation journal持久记录目标tuple和提交决定，各owner按该决定切换自己的选定根；全部核对一致后才允许新的admission/launch。决定前失败不改变当前选择；决定后重启只继续完成该选择或停在可诊断恢复状态，不能开放混合版本。此journal只协调一笔选择，不是通用事务服务，普通文件写不经过它。

保留旧引用直至该操作和有效reader均不再需要。M1物理回收后置，分支/快照目录及磁盘满时返回明确资源不足，不自动删历史来完成操作。不复制身份/凭据/membership、tmp或live handles，不支持clone别名、第二VM激活和merge。

## 9. 普通应用、shell与关机交接

公用普通launch先为loader/VFS/Env等SYSTEM服务交付，再用于真实User；两者走同一StartPrepare/StartCommit与MM装载机制，仅授权来源不同。SYSTEM来自boot授予本地assembler的scoped authority与固定服务策略；User必须来自Identity admission。loader不能把配置中的UserId当授权。

安装、激活、运行分三个提交：Package Promote成功不代表AssemblyHead已激活；Head成功不改旧Action/运行进程；Launch在StartCommit后才有运行进程。预提交失败回收准备，提交后失败走D90。旧revision保持到实际引用退出，不为M1做全局包GC。

safe升级沿原StateBinding完成：停止受影响writer、撤旧write lease，VFS在同授权scope准备独立candidate SafeBranch，共享旧不可变root；同schema直接继承，不兼容schema必须有exact已批准迁移Action，否则拒绝激活。迁移只给旧RO/新RW的受限能力，结果durable并保留后才随新AssemblyHead公开选择；候选branch预先存在不等于用户已可获得其写权。AssemblyHead CAS是装配及其safe选择的共同可见点，VFS不另写一个会与它竞争的“当前safe”全局指针。失败保留旧选择，提交后回复丢失查原operation。完整workspace rollback仍走§8多owner选择journal。

M1 shell语法固定为字面word、空白分隔、单/双引号、转义、`$NAME`展开、`|`及`<`/`>`/`>>`；不含glob、命令替换、作业控制或脚本语言。错误引用/空pipeline/不支持语法明确报错，不以VFS临时文件模拟pipe。最小builtin仅help、cd、export、exit；文件/包/管理命令以普通Action消费对应服务。

pipeline先准备所有channel及stdio，再启动各stage、关闭shell多余端点；部分启动失败停止已启动成员并关闭全部端点。末stage决定默认退出码，其他完成记录仍可查询；Ctrl-C经ForegroundEpoch通知shell按exact ProcessHandles停止，不增加进程组。交互输入始终一个消费者。

关机依赖按功能收尾：关闭全机新准入 → 停用户输入和普通应用 → VFS/Env/assembler提交必要数据 → normal Audit持久选定业务cut → normal支持服务和根收尾 → SYSTEM普通业务停止 → SYSTEM Audit选定业务cut持久 → raw Close/flush → 剩余根和transport退出 → HiveBase ResetCommit。Audit/root退出的最后维护记录按D138可失；原Closed仅证明此前数据关闭，最终异常不要求失效存储补写末尾见证。源/目的服务及transport必须活到其仍需的收据消费完成。

## 10. 实施边界

Current implementation evidence：2026-10-03 Atlas局部读取`audit_main`仍为易失spool，`native::assembler_main`仍为prepare_inputs后Ready/sleep；它们不证明本文已实现。现有C4画像仍把十一服务都当roots，normal、本机通道、默认loader及用户consumer需要新generation交付。

Migration debt：D114/D115中“仅root可一次物化”、PM旧root health与C4身份来源、Identity旧BootServiceSet部署、D128旧交互门发布者按本文明确替换；不改历史C3/C4证据。接口encoding、真实artifact预算与C6/C7输入SHA属于实施产物，不在本文伪造完成。

每个OpenSpec切片必须交付一个实际consumer，区分host codec、ELF、guest与同盘恢复。更强故障自愈、物理回收、远程workspace、多用户/多workspace创建、运行态快照仍后置。现有审计缺陷以原change单独修复，在首个受影响consumer前验收，不混入本轮文档或用新架构掩盖。
