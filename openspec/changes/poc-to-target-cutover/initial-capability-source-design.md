# Ordinary初始CAP：装配来源与本次启动对象

> 2026-09-09，4.2，临时§106。推荐裁决按用户授权记录。
> 本文固定来源分工；provider接收槽选择已接入host检查，其余来源producer与联合授权仍待实现。

## 现有事务边界

普通启动已有`start_stage_handles` → `prepare_initial_handles_at` → preflight/publish路径，
按显式目标槽累积最多8项一批的Move/Delegate。StartPermit固定唯一coordinator，Prepared
目标不可见，失败回滚Move的原slot/generation，提交前重查grant。继续复用这套事务。
现有通用StartCommit允许空初始表；普通应用是否满足EntryContract必须由完整装配/启动
联合门证明，不能因内核通用机制允许空表就略过契约。

`GrantCeiling`只包含rights、absolute deadline、interface-scoped operation budget、
delegation depth和revocation stamp。`security`已明确它不是带subject/resource/grantor/
provenance的完整Grant。装配不能只序列化一份Ceiling就声称来源授权已进入identity。

## 来源只分清必要的几类

| 槽用途 | 持久装配固定 | 本次启动必须取得的真实来源 |
| --- | --- | --- |
| ProcessSelf | target_slot及窄self-control规则 | 目标自身exact lifecycle draft的引用与生命周期撤销域 |
| Namespace | 同一完整namespace选择及其授权规则 | assembler/VFS构造该namespace的typed对象，不继承调用者root |
| ServiceProvider | 当前entry的接收槽、所选ProvidedInterface、完整provider规则 | 有权启动事务创建/绑定的Endpoint与接收权 |
| ServiceClient | 所选provider节点/entry/variant/接收槽及唯一来源授权和client规则 | 同一Endpoint的受限client引用，核对当前provider generation与来源授权 |
| stdio/cwd及EntrySpecific | 允许来源、类型/完整接口、转交方式和收窄上限 | 明确来源grant，或本次调用者显式提供且有权转交的source handle |

ProcessSelf不能用父进程self代替。当前StartPrepare返回的ProcessHandle由
`install_kernel_handle`安装，它只有观察引用、rights/budget为零；不能对它Restrict/Delegate
凭空增加SnapshotControlBuffer权。现有`prepare_boot_process_self_handle`只接受BootRoot
草稿，不作为普通创建入口。普通self producer须由同一lifecycle draft/permit绑定并进入
原staging/StartCommit，不新增持久self对象名或通过BootRoot借权。

2026-10-06 的 [F1 bounded common 切片](../c5-native-application-launch/evidence/20261006-f1-process-self.md)
已由 Native ABI 12 的 StartStageProcessSelf 沿 exact ordinary Prepared Process/permit 生成不可见
self grant，和 Move/Delegate 共用 Commit/Abort/Close/D90。User/System、实际 descriptor 路由、
Snapshot 及 Live self 的 D130 final closure 已有宿主证据。该 kernel/wire 来源仍须由普通
assembler 从已批准 Assembly 的槽规则调用；持久来源认证、Namespace、普通 MM Prepared
和正式普通启动 consumer 尚未接线，不能把 common mechanism 当作完整 4.2/F1 交付。

Namespace必须从已提交的七根输入取得，不能由env字符串、裸路径或另一个进程的Namespace
handle自动推出。当前packaging只有静态描述，缺少实际VFS对象producer；这是独立运行接线
项，不能用host的namespace摘要伪造一个Namespace capability。

provider/client权分开：Receive/WaitReceive不蕴含Invoke/Send。client选择provider接收槽
只是明确同一个Endpoint的创建位置，不是从receive-only handle委托调用权。完整激活须
核对provider publication与client授权；provider自身的规则不能由第一个consumer的候选
policy决定。同Endpoint多个client的逐origin规则与总体资源都要联合验证，不能按客户端
各自的局部成功重复铸造provider或额度。

## 持久选择和Launch参数不能混写

持久来源引用须保留既有CapabilityPolicy中的grantor域、来源grant稳定名字、subject/
target部署、typed对象选择、完整rights及允许的有限lifetime/delegation/charge规则。
DataGrant用于其原有File/Directory对象域，不把任意Endpoint或Process包装成DataGrant。
这些名字只供当前权威解析，不能从非零整数、包签名或相同内容自动推导有效grant。

对于由调用者提供的stdio/cwd/EntrySpecific，Assembly固定允许的目标槽、来源条件和
Move/Delegate上限；实际source RawHandle只属于该LaunchOperation。不能为了得到持久
AssemblyHash把本次caller handle编码进去，也不能反过来以“不是持久输入”为由略过当前
来源授权。启动事实和InitialGrantDigest记录本次实际授予结果，旧Action仍pin原policy。
Optional槽允许明确缺席，Required槽不能缺席；所有未声明槽拒绝，无父表隐式复制。

Move/Delegate继续走现有精确source表事务；Borrow与DelegateExact不是ordinary initial
staging模式，不能凭通用IPC支持就开放。允许时长在activation绑定到当前ClockEpoch和
source deadline，重试保留首次绝对deadline，重启/rollback必须重查来源，不能自动续期。
操作标量budget与CPU/resident/I/O多维资源分开，不能跨接口相加或把资源容量当授权。

## 后续实现边界

先完成同一Assembly输入内全部槽、source、realm及资源的联合检查和完整canonical投影，
再接实际producer、调用者参数授权与StartCommit。source解析结果只可来自当前认证链，
不引入任意`authorized=true`、外部自报grant digest或第二套InitialHandleVector。
普通kernel/VFS producer作为独立运行改动实现，保留D90中止、授权撤销、失败零发布和精确
回收证据。当前provider槽检查不关闭4.2，不声称这些运行路径已经存在。

## 全部初始槽的静态选择（临时§107）

`InitialCapabilityBindings`在同一DependencyBindings上内部生成NativeServiceBindings，
结合目标Deployment(workspace、显式realm、deployment key)、已检查的NamespaceBindings
和按target_slot排序的全部槽选择。User namespace 须绑定相同非零 UserId（即使没有
User-private state）；SYSTEM 匹配 user=None，并重新比较同图派生的/app、/deps。
静态选择不创建 NamespaceHandle、不证明 SYSTEM 权限或 User admission；机器 scoped grant
和 membership 仍须认证。真实 EntryContract 决定是否有 Namespace 槽，没有新增默认必需槽。
原 data/mount recipient 检查未变：User DataGrant 不能供 SYSTEM 使用，当前 SYSTEM 静态
namespace 无这类 grant 选择；实际 SYSTEM 数据授权如有需要仍由原 owner 明确合同。
“同图”在这里指当前图重算出的相关挂载相等，不要求同一checker对象或整幅图相等；
Service边、未选执行variant和无关子图不属于namespace内容，不能因此拒绝等价namespace。

每个EntryContract槽恰有一条选择；Optional可显式禁用，Required不能禁用。启用项保留
完整grant上限：rights、interface-scoped operation budget、有限max_lease_ticks和delegation
深度。这里的rights属于该槽的typed域，预算不与CPU等多维资源相加，时长不是absolute
deadline；对象专有的已知right集合和操作语义仍须由各自producer核对。零rights/budget
可以表达仅观察引用，不能用统一非零规则误拒；ProcessSelf明确只允许已有普通self-control
right且必须有非零operation budget、depth=0，不能带BootContext观察权。ServiceClient只允许
Invoke/Send且覆盖effective规则所需mode，标量budget不能小于任一operation_units；provider
必须有Receive，只允许Receive/WaitReceive，不能把两侧rights混合。这些仍不代替来源grant
和provider总体资源策略。CAP的delegation_depth限制跨表派生，operation policy的
maximum_delegation_depth限制RPC CallChain；它们是不同授权域，不能相互取min或直接比较。

Source按用途封闭匹配：ProcessSelf、Namespace各取目标自身；ServiceClient只接内部已解析
的客户端绑定和一个明确GrantRef；ServiceProvider显式选择同一entry的ProvidedInterface，
完整接口须相等。stdio/cwd/EntrySpecific可以选Caller(Move或Delegate)，或NamedGrant加
明确typed object。GrantRef保留source workspace、source deployment、非复用grant名字；
NamedGrant另保留该来源对象域内非复用object名字、HandleType和完整Endpoint接口三元组。
source/target名字仅供未来当前权威解析，不是对象槽/generation或有效授权证明。GrantRef
命名来源域中的不可变授权记录；改变授权内容需新名字，当前撤销/失效事实独立维护，
不能在旧名字下更新内容后让旧Action获得新的来源权限。

Caller是该target_slot对应的本次Launch参数，不接受持久RawHandle，也不隐式继承父表。
NamedGrant是长期可重新解析的来源选择，不能表达StartPermit这类一次性运行对象；
StartPermit只允许本次Caller Move。BootMemoryHandoff、MemoryControl、AuditStream不能
经普通转交选择进入此表。其它typed对象的当前可转移性、source有效性和能否收窄仍由
真实producer/HandleTable核对，结构检查不授予跨workspace访问。

静态结果同时保留namespace完整/相关投影、全部槽选择和已解析NativeServiceBindings，
不新增局部digest或wire；完整Assembly仍须加入来源授权、provider总体规则、realm隔离/
资源和ENV后统一编码。source grants/资源不因通过本表而视为已认证，4.2仍开放。

## 同一接收槽只合成一份provider规则（临时§108）

`NativeCapabilityBindings`在同一DependencyBindings内构造全部InitialCapabilityBindings，
再连接client槽和实际provider初始槽。当前host窗口至多64个显式Native部署，沿用依赖
检查的有界规模，不规定系统总容量；RuntimeCode成员不因此变成独立部署。每项明确
root节点、entry、executable及原全部初始输入。同一(root, entry, executable)不能重复，
否则ServiceBinding无法唯一选择provider；需要独立拓扑时使用原图的不同节点。来源名字
按(workspace, deployment key)唯一，不能只换User就让同一GrantRef指向两个来源域。
空输入和空provider表允许表达本窗口没有普通部署，不作为普通启动已满足契约的证明。

每个启用ServiceProvider槽恰有一份明确provider候选规则和资源限制，按部署输入序号和
target_slot排序。即使尚无client引用也不能省略。每个client根据已选provider node、
ProvidedInterface.entry、executable和接收槽找到唯一部署，核对该槽选择同一完整接口；
缺失provider、借用其它entry/variant或另一个接收位置均拒绝。单个client槽被多个实际
RuntimeCode Service use共用时只连接一次，不按use数复制规则或资源。

先由provider自己的候选/限制产生完整规则，再逐个与client局部effective规则求交。
每个dispatch key都必须出现，operation_units、必需reservation和bulk terminal disposition
必须完全相等；inline/descriptor区间取交集，attachment数量/类型相同，transfer modes和
rights按位交，附件budget/派生深度及调用时长/RPC深度取min。无可用区间或transfer mode
则整组失败，不缩小实际成本来凑额度。client过窄会收窄整个共享端点；需要独立策略的
接收位置必须在原EntryContract/选择中明确，不能由checker隐式拆出新Endpoint。

按[IPC计费域](../../../docs/architecture/kernel/ipc.md)，每份provider规则集合的全部operation
必须共用同一个per-origin outstanding和四维累计quota。取全部operation的candidate/limit
及所有client选择的逐维最小值，并逐项检查reservation可容纳。这里的origin取sealed
CallContext，包含间接/委托调用来源；不能按静态client数乘额度或把它冒充全provider总量。
所有origin的合计资源仍交给未来workspace/provider资源准入门。

结果保留每项初始选择、provider候选/限制、唯一最终effective集合和显式client槽引用。
InitialCapabilityBindings内旧effective仍是client局部输入，不能单独安装成共享端点的
第二份policy。不同接收槽即使规则bytes相同也保留不同位置；输入序号只作内部引用，不是
持久身份、运行policy ID或对象名。此组合不生成wire/digest，不安装registry，不认证
GrantRef或创建Endpoint；完整realm/总资源、来源授权、ENV和Assembly身份继续联合推进。

临时§109为每个Native输入增加显式EnvironmentPolicy，输出按实例同时保留初始选择与
已检查环境规则。ENV只约束CallerView的可见key和最大EnvBlock bytes，或明确NoEnvironment，
不是另一条capability来源；actual EnvView及revision只在本次Launch固定。详见
[EntryContract环境分域](entry-contract-design.md)。ENV服务/内容codec和MM seal仍待实现。

## 2026-10-19 首 SYSTEM consumer 的后继接线（设计方向，未实现）

原Source的Required恰为ProcessSelf与Namespace，没有Clock；有直接content edge9/export0，所选RuntimeCode export含一个NativeElf成员。[实际安全事实与证据边界](../c5-native-application-launch/evidence/20261019-native-initial-source-facts.md)已单列。后继必须实现同一原图拓扑/Action/Required/alias/export选择的/app与/deps读取、真实Native完整初始handoff及normal exit/D90；重编consumer导致的PackageRevision/SourceDigest变化由原producer重建，不保留假身份。

运输设计方向是原Assembler一个共享provider Endpoint及真正per-view typed Namespace；每view不拥有永久publication/provider引用或独立WaitSource。最后真实view/Borrow引用释放时回收该对象与其transport引用，原共享provider寿命独立。拟通过原request BorrowScope携带与被调用对象精等的Namespace，provider仅从真实typed借用取原owner selector，不从payload整数推权。它要求新的封闭typed准入，现NoBulk只允许一个Borrow control Buffer，不得声称双Borrow或dynamic操作已经支持。

无Clock的期限描述只能观察合法持有者当前grant并核actual now/revocation，不能给Now、续期、凭空增权或泛放zero-deadline请求。共同finite end由原source/LA/permit与首次operation交集固定，覆盖PS、NS、Wait及真实response Buffer。当前NS rights0/lease1不足以签可用读取，实际source/机器批准/profile/SDK与producer必须同源更新。operation_budget_ceiling是单次接口cost上限，不是累计调用次数；不能因多次Snapshot/Read而自动增值。

完整合法content绝对路径最大canonical327B，拟复用480B immutable control Buffer。所有Required的真实来源、PM完整plan/Acquire/Stage/Commit和dynamic current/table/uaccess均未完成；精确wire、factory重放、Borrow/回复/撤销/最后release、原容量/stack及Guest验收先冻结，再实施。本文不新增runtime registry或task ID，不代签原F2/2.1/第7healthy caller或M1。
