# Ordinary装配身份：持久选择、可变head与运行代际

> 2026-09-09，tasks 4.2设计输入。承接package-manifest-design与临时§89。
> 临时§136已完成Native/headless静态wire、policy组合与联合identity corpus，关闭tasks 4.2设计门。
> 新裁决按用户授权记入临时§90，不构造C4运行时或普通用户admission。
> 原 4.2 组合限于 User；F1 静态前置已扩为显式 SYSTEM/User，并硬切选择/Action/LoadPlan v2。
> 获批准的持久 exact target、来源认证和实际 consumer 仍留在
> [F1 2.1](../c5-native-application-launch/tasks.md) 与 BP1 2.1a，不由静态摘要代签。

## 三个时刻不能混成一个hash

Package Store验证包自身，assembler提交部署选择，activation把这些选择绑定到本代真实对象。
同一个包可以跨装配复用，同一个装配可以在重启后重新激活；这些复用均不复活旧capability。

| 输入 | PackageRevision | 持久装配/相关实例投影 | activation/launch事实 |
| --- | --- | --- | --- |
| 完整manifest、原始对象、声明式requirements | 是 | 引用exact revision | 核对ready/sealed来源 |
| exact Content/Service选择及entry/runtime variant | 否 | 是 | 消费已提交选择 |
| 稳定部署域、namespace binding、state branch、initial grant/resource规则 | 否 | 是，实例只取相关部分 | 重查当前授权并绑定实际对象 |
| 持久safe/data当前head、用户名显示alias | 否 | 不作为代码实例身份；独立revision/视图 | 依各自事务取一致视图 |
| WorkspaceGeneration、ProcessId、Endpoint epoch、handle/lease、ASLR base | 否 | 否 | 是，必须exact且不可从磁盘整数恢复授权 |
| attestation、当前trust epoch/roster及验证结果 | 否 | 不以构建观察改变选择身份 | 每次准入/激活按当前policy重查 |

持久装配必须保留其稳定workspace/subject部署域。这里的UserId、WorkspaceId是各自权威
持久记录中的名字，不是凭一个nonzero整数自证身份。输入验证与激活需认证该关联；clone到
另一个workspace必须重新绑定部署域和授权，不能复制membership、lease或旧运行代际。
BootRoot身份继续只走immutable BootServiceSet；ordinary 的 SYSTEM 枚举只声明选择，不授权限。

当前 Deployment 显式选择 SYSTEM 或 User；User ordinary realm 必须带非零UserId，
来源仍是WorkspaceAdmission/assembler链。
M1普通SYSTEM由本地assembler的machine-scoped grant与固定服务策略认证，既不消费User
admission，也不借BootRoot身份；共同静态字段已由 F1 前置切片交付，获批准的持久目标与
实际launch consumer仍须在F1闭合。State和
namespace静态描述中的user=None只表示没有User私有绑定，不能单独证明可执行的SYSTEM subject，
也不允许拿@workspace存储owner或HiveBase WorkspaceResourceIdentity替代执行身份。
运行期资源槽/generation只在activation绑定到账本，不能成为持久realm选择。隔离属性与
授权资源规则由[资源策略](resource-policy-design.md)及[Native 部署域](native-realm-design.md)
固定持久输入（临时§110–111）；当前来源认证、实际运行门和完整identity仍须联合完成。
不新增自证权限的realm整数，generation只在activation消费，不进入持久选择。

内核`lifecycle::PackageInstanceId`与`AssemblyRevision`仍是本地u64名字；完整持久摘要不能
截断成它们。assembler维护已提交图、相关投影和本代局部名字之间的关联，kernel按现有
LaunchAuthority/StartPermit/StartCommit验证消费，不增加一套从文件直接铸造ID的接口。

## Namespace固定什么，允许什么变化

NamespaceRevision固定的是解析根及binding关系，并不冻结所有provider的内容状态。
这一点已经用于lore branch head、mutable ramfs和窄DataGrant，`/bin`也遵守同一分层：

- `/app`固定本实例的exact self，`/deps`固定直接Content export和consumer-local alias。
- `/bin` binding固定当前workspace assembler的ActionView及可见性规则。一次新的action
  lookup在线性化点读取当前AssemblyHead，返回pin该版本的ActionHandle。namespace不把
  当前整张action表或自己的SourceAssemblyRevision再嵌回实例hash。
- `/data`、`/mnt`固定获授权的对象/分支、ResolutionRoot及访问边界；目录变化仍由provider
  在一次resolution中固定head/sequence并检查grant epoch。不能把整个用户树作为默认输入。
- `/safe`固定StateBinding，`/tmp`固定activation-private临时视图的规则；实际tmp对象和
  当前branch内容不进入长期实例身份。

`/app`和显式Resource exports中的不可变symlink现有manifest Symlink对象表达（临时§94）。
包校验完整TargetText原始bytes，不跟随链接补依赖或扩大export集合；namespace构造必须
保留entry类型。实际解析仍遵守D108，同一包内dangling或循环link不是静态mount cycle。

因此仅新增另一条action alias不会重建所有进程。旧进程可以做一次新lookup获得新Action，
但它手里的旧ActionHandle不会更新；其已映射的`/app`、`/deps`、代码和初始CAP也不会更新。
固定NamespaceRevision不是“所有将来lookup都回到启动时的AssemblyHead”。诊断旧action表
使用显式旧装配inspect，不把历史查询偷偷混进普通`/bin`路径。

用户名rename生成新的显示投影/NamespaceRevision，不改变稳定owner或已有object handle。
已有进程保留其固定namespace；新activation可选择新显示投影。这种显示变化不要求复制代码
实例或终止旧进程。binding目标、ResolutionRoot或访问规则改变则是实际部署变化，必须进入
相关实例投影。命名空间静态mount cycle仍拒绝，与合法ServiceBindings环不是同一种图。
完整Assembly仍需固定所选择的namespace/显示视图；若要让新action采用新显示视图，由
assembler提交相应新版本。相关实例相等性只剔除纯显示部分，不让同一已签发Action的
NamespaceRevision随Identity rename漂移，也不允许parser自行猜哪些路径只是显示名。

### 已实现的不可变内容挂载描述

`DependencyBindings::content_mounts(node)`只从已通过全部self/profile/current provenance与
显式Content/Service选择检查的图派生`/app`、`/deps`描述。不接受第二份provider、export或
alias输入，不新增mount registry；它也不是可独立导入的NamespaceRevision或运行期capability。

`/app`包含该consumer完整self Objects。每条有provider的直接ContentBinding以manifest的
consumer-local alias生成`/deps/<alias>`，保留所选export的完整显式对象集与包内相对路径。
optional Resource=None不生成alias挂载；虚拟`/deps`根仍由完整原生namespace固定存在。
不递归展开provider的ContentBindings，也不把ServiceBindings或symlink目标加进文件树。

每项描述包含挂载路径、exact PackageRevision及有序的`(manifest object index, Object)`集合。
Object保留path/kind/length/hash，Symlink仍是entry类型，不复制目标。mount按路径bytes排序，
对象按原manifest顺序，输入node ordinal不进入描述。挂载目标只指向sealed包对象集合，不
指回NamespaceRevision；这部分不会形成静态mount cycle，不能据此代签外部view组合的环检查。

RuntimeCode export也暴露其全部显式成员供read，包括没有被选中执行的variant。read不授予
load/execute；ContentBinding中exact executable及NativeLoadPlan仍独立约束载入。因此同一
export内只改变执行variant可以保持内容视图相同，但完整实例依赖/执行投影必须不同。

沿既有64-slot/256-object边界，一次至多65项mount、16,640项对象描述，借用已验证manifest
字符串，不复制原始内容或构造宿主目录。此输出只服务后续namespace构造/检视，不新增摘要
或cache key。全部七根仍须由完整namespace输入构成：ActionView可见性、StateBindings、tmp
规则、DataGrant/volume-share的稳定对象与解析根及授权约束不能由这两根默认推出。

本轮复核保留D108的两种解析来源：进程NamespaceHandle固定其完整namespace root；直接
委托的窄DirectoryHandle固定synthetic single-binding root。复用底层包/数据内容不合并这两种
authority，不把窄handle自动提升为进程root。DataGrant对已发布handle/流/映射的revoke
边界、七根的完整来源、显示投影与静态view闭包规则现由[namespace授权设计](namespace-authority-design.md)
固定（临时§98）。静态组合和环检查见下文§100，不混入本内容派生函数；运行认证和
完整Assembly外层wire仍须联合实现。

DataGrant的无权威选择现由[208-byte分量](../../../docs/interfaces/storage-formats/assembly-data-grant-v1.0.md)
明确编码（临时§99）：来源部署/grant、owner/subject/目标部署、稳定对象与File/Directory
分型、逐类rights、委托深度和有限lifetime全部保留，不编码live epoch或deadline。
完整namespace由下文组合检查绑定位置/解析来源并核对外部view closure；完整装配仍须联合realm、
initial CAP、资源和相关投影，不能把这个选择encoder的Ok当成来源授权或完整identity。

上述namespace静态组合现按[完整输入设计](namespace-input-design.md)实现（临时§100）。
host先核对Content/State的exact self与部署域，完整投影保留显示alias，相关投影只剔除
这份显式显示选择；外部view按完整有界描述逐边重算revision并检查cycle/shadow。自身
声明键仅作组合关联，实际grant target/source及ActionView来源键仍在各自binding中；
不因换声明名铸造独立realm。完整Assembly/Action/LoadPlan identity仍须与其它policy联合。

临时§122补完整namespace与state选择的导入。namespace只恢复选择字段，包内容仍从
checked图重建；外部view按稳定来源及完整revision重定位。state按实际manifest、owner、
schema、迁移选择和联合写者约束重验，最后两层canonical字节均须一致。Native入口
显式核对外层Deployment域，细项见[namespace输入设计](namespace-input-design.md)。
这仍不是完整Assembly parser或来源授权，后续初始CAP/realm/资源及外层需一起接线。

## StateBinding绑定branch，不绑定每次写入后的head

每条StateBinding完整保留：声明scope、exact owner域、logical PackageId、目标SafeBranch、
该版本schema对象/摘要，以及选择的迁移entry与迁移策略。scope=User时必须包含稳定UserId，
scope=Workspace时不能暗藏另一个用户；全部与manifest声明及授权相符，不能用裸路径替代。

普通safe写入只提交该branch的新head，不重新生成AssemblyRevision、PackageInstance或Action。
新包版本的迁移从旧head建立CoW branch，迁移成功后以既有原子提交要求同时选择新Assembly
和新safe head。装配选择固定目标branch/schema；用于迁移的source head和prepared结果属于
迁移事务证据，不能成为每次正常读取都重算的代码身份。

snapshot分别记录assembly、data和safe heads。rollback检出这些持久事实并干净重激活，即使
选回相同装配bytes也必须使用新运行代际、重新取得write lease，不复用旧handles。重启provider
或迁移涉及单写branch时，必须等待旧lease的reclaim receipt；内容hash相同不豁免单写约束。

StateSchema现由[state-schema v1.0](../../../docs/interfaces/storage-formats/state-schema-v1.0.md)
固定完整声明格式；manifest对全部该kind对象执行正文解析和原始hash检查。它是包自有
格式的声明，不是通用数据库模型或迁移实现证明。完整identity corpus仍须补上述实际
StateBinding和迁移/lease事务证据，不能用任意32 bytes或仅ObjectKind=StateSchema代签。

### 已实现的StateBinding静态输入

`packaging::state_bindings`完整检查每个节点manifest的State表，User/Workspace各至多一条，
不可缺省，也不接受未声明scope。所有原始对象先通过manifest长度/hash与正文检查，再从
实际StateSchema取得摘要；binding必须选中这个摘要。Native/profile/provenance及来源授权
仍由外层准入路径联合检查，静态输入成功不产生branch handle或lease。

按临时§93，branch采用完整owner域内的非零u64持久名字：
`(WorkspaceId, Option<UserId>, logical PackageId, branch)`。User scope必须恰为本部署用户，
Workspace scope恰为None；只读也不放宽私有owner检查。branch名字由未来branch owner分配，
域内永不复用，不能以路径、raw-store ObjectId或内容hash冒充；本模块不证明实际分配及认证。
部署输入user为Option：User state要求Some(nonzero)，仅Workspace state或无State可为None；
Some(0)始终拒绝。这个分量不替realm规定workspace-only部署必须有用户subject。

访问模式明确为ReadOnly或ReadWrite，同一候选集合内同一完整branch至多一个写绑定，
允许显式只读视图。实际branch当前schema、访问授权、迁移与旧lease回收仍须事务核对。
临时§124将这个约束接入NativeCapabilityBindings：全部namespace完成单项来源关联后，
按完整BranchRef比较全部Native的可写状态选择。即使namespace由不同StateBindings
分别检查，或同一包node部署不同entry，也不能得到两个写绑定。Workspace scope的user
为None，不因部署用户不同而分开；User scope则按实际user区分。PackageRevision、
schema_digest和migration variant不属于branch冲突键，变化不能掩盖重复写者。
一读一写或全只读满足本条静态约束，但不证明schema兼容、branch当前可用或已取得lease。
可选migration executable只能取该scope声明的migration entry所含Entry-role variant；
None与Some(0)不同，选择入口不是每次启动强制迁移，也不证明迁移实现符合声明。

节点投影使用u16条数及每条96 bytes，按User/Workspace排序：scope、access、migration-present、
保留零各u8，workspace/user各u64，PackageId 32 bytes，branch u64，schema摘要32 bytes，
manifest导出的migration entry与所选executable各u16；整数为LE，Workspace user及未选迁移
索引为零。最多194 bytes，不含输入node序号、可变head或live lease。它只是完整实例preimage
的state分量，没有独立导入器、摘要域或持久Assembly格式；无State时部署域还须由realm分量保留。

## policy按对象和作用分域

完整输入至少包含以下选择，不能把它们都压成一个未经解释的policy digest：

| 分量 | 必须保留的事实 | 不应写入的事实 |
| --- | --- | --- |
| 执行realm | 稳定部署域、隔离/共享边界、执行格式与目标限制 | 当前Process/AddressSpace/Endpoint数值 |
| entry/runtime选择 | exact entry及executable，loader支持组合，RuntimeCode绑定 | 失败后临时fallback顺序 |
| initial grants | 每个typed目标、完整rights/operation集合、grantor范围、期限与delegation约束 | 环境字符串、裸路径、当前RawHandle |
| environment | NoEnvironment或显式CallerView模式、可见key上限、EnvBlock最大bytes | 本次view/revision、values、expiration、mapping与WorkspaceGeneration |
| provider IPC policy | 完整interface结构与逐operation effective规则、预算及bulk disposition | 一个任意digest、缺失operation的默认值 |
| 资源约束 | CPU、resident、I/O等各自的量纲/周期/额度及计费域，进程/线程/handle等必要上限 | 设备物理capacity或当前已用量代替授权额度 |
| namespace/state | 上述稳定binding和访问/迁移规则 | 当前文件内容、branch head、write lease |

复用`shared::invocation_policy`完整规则与304-byte canonical编码，复用InterfaceContract对
结构的约束。但规则的canonical排序、结构兼容、资源求交、来源授权是四项不同检查：单条
`allows_request_policy`通过不代表完整集合或授权成立。每个操作都要有明确资源上限；缺项
不能静默禁用或默认放行。实际来源grant在激活/签发时还必须有效且足够，存储描述不持有权力。

后续求交实现不能对所有数值统一取min。request范围取交集、rights/transfer取集合交集，
deadline和允许额度可以收窄；provider完成一次操作所需的reservation不能被压低来“满足”
上限，需求超上限应失败。operation units的定义、bulk disposition和接口协议也不能被预算
调整重解释。普通policy需明确这些字段来源再编码，不能直接复用C3物理资源profile。

期限规则还要区分模板中的允许时长与本次grant的AbsoluteDeadline。旧ClockEpoch/tick不是
可回放的持久授权；激活时需在当前来源授权约束内取得deadline，不能因重启就自动续期。
来源grant/revocation事实不随workspace snapshot回滚，不能用保存的initial grant描述复活它。

RuntimeCode进入同一地址空间后使用宿主的身份、CAP、safe和故障域；不能因库包另有服务
部署就把该服务的grants/state注入宿主。完整投影需区分进程内加载成员与独立Service provider
的相关policy。§89的全包依赖投影是检查分量，不足以据此分配运行实例或载入全部依赖为ELF。

### 已实现的完整operation集资源求交

`shared::interface_policy::resolve_resources`接收已解析InterfaceContract、完整候选
InvocationPolicyRuleProfile集合，以及每个dispatch key对应的OperationResourceLimits。
后者固定单次reservation四维上限、call时长、per-origin outstanding/四维budget和调用
delegation ceiling；它是部署输入，不是设备容量或当前资源用量。两个输入集合必须与
contract逐operation完整对应，候选规则严格canonical，limits按同一key排列，不能只按
OperationId配对而丢掉mode/call-kind。

候选保留选定request/attachment结构、operation units、必需reservation及bulk disposition；
helper先核对request结构符合完整接口，再对允许时长、outstanding、四维累计预算和调用
delegation ceiling取min。原reservation必须同时满足部署单次上限和收窄后的累计预算。
缺项、错序/重复、结构不匹配、零时长/零outstanding或资源不足都拒绝，不减少reservation。
CPU/tick等数值直接沿既有规则量纲，不产生AbsoluteDeadline，也不做跨ClockEpoch换算。

函数先预检整组再写调用方output，失败零写入、成功保留尾部；使用现有16-operation上限，
无堆分配和新registry。结果直接复用既有304-byte规则编码，不新造一层独立policy wire。
原始provider计划和realm上限仍属于完整部署输入，不能只保留当前求交结果就声称所有policy
来源已经进入装配身份。

这是资源求交分量，尚不覆盖initial capability/source授权求交、reply/业务语义验证、provider/
workspace跨operation总额度、当前machine registry容量及运行期安装许可。完整Assembly
仍须通过这些门，不能直接把函数的Ok当作PolicySetSeal或普通用户执行许可。

### 已实现的ServiceClient装配输入

[Native服务绑定检查](native-service-bindings-design.md)从同一checked依赖图读取root
EntryContract与provider完整InterfaceContract，按所选代码闭包逐项关联Service use和初始
客户端槽。跨包相同EntryContractId的不同描述在入图时拒绝，包括未选Entry。节点重编号
不改变检查结论，相同self的独立节点仍保留各自引用关系。

每个ServiceClient槽保存唯一provider节点/接口/variant、exact PackageRevision、完整
declaration及逐operation候选、limits和effective规则。多个use可以显式共享同槽，但
不能把不同节点或variant合并，也没有跨use权限union。后续完整身份必须编码全部相关
输入与共享关系；当前结果没有局部digest或cache入口。

客户端现在还必须显式选择provider接收槽（临时§106），由所选ProvidedInterface.entry的
原始EntryContract核对ServiceProvider用途和完整接口。输出保留该target_slot，不按接口
猜来源或扫描其它Entry；不同接收槽不能合并成同一Endpoint。它不从receive-only grant
产生调用权。其余来源分工和已核对的运行缺口见[初始CAP来源设计](initial-capability-source-design.md)。

Core、ServiceProvider、EntrySpecific槽的来源授权及实际rights/lifetime/delegation/charge
仍未由此满足。一个客户端槽还须选择唯一且当前有效的来源grant；policy结构和资源通过
不代表grant可用。完整realm、资源总额、ENV、initial table staging及运行安装继续联合接线。

### 初始槽与namespace联合输入

临时§107将[全部初始来源选择](initial-capability-source-design.md)接入同一checked图。
每个契约槽恰有一个启用或Optional禁用选择，用途限定来源种类；ServiceProvider须属于
本entry，client使用已解析的provider接收槽。NamedGrant保留来源域/稳定grant名字和完整
typed对象，Caller只表示该目标槽的本次显式转交参数，持久选择不含RawHandle。

普通Deployment明确workspace、User和部署键；namespace必须同域，重新比较该图派生的
/app与/deps，避免相同self掩盖不同content选择。结果保留全部来源、上限、服务检查结果和
namespace完整/相关投影，不生成局部hash。此处的Deployment不是已认证realm，GrantLimits
也不是完整Grant；当前来源认证、provider总体规则、隔离/资源和ENV仍须联合纳入完整身份。

临时§108进一步用NativeCapabilityBindings在同一图内构造这些初始输入，将每个client槽
连接到唯一的provider部署/entry/variant/接收槽，并以provider显式规则为起点合成全部client
限制。结果同时保留provider候选、limits、唯一最终effective和client槽引用；同槽不重复
生成policy域，不同槽不因bytes相同合并。全部operation共用逐origin累计上限，不能用它
代替所有origin的provider/workspace总资源门。详见[来源设计§108](initial-capability-source-design.md)。
当前仍无完整Assembly wire/hash、来源授权、realm/总资源或ENV联合验收。

临时§109将每项Native输入的持久EnvironmentPolicy与原初始选择放入同一检查结果，按
该项实际EntryContract核对模式、canonical key子集和1..=256KiB容量。没有默认env来源，
不保存启动时view/generation/revision或values，不新增授权摘要。更换key/容量规则保留为
装配输入变化，不改包self、代码闭包、namespace或provider policy；后续完整身份必须包含
这份差异。空key子集仍是CallerView，实际EnvBlock内容、服务认证和MM seal继续由ENV-1
运行门实现，不能把静态选择的Ok当成可启动的env映射。

### 当前 checked Native 选择的静态投影（SOSNSEL2）

F1 前置切片将所有外层选择、Action 与 LoadPlan 以及四个摘要 domain 硬切 v2。
realm 统一为 SYSTEM `1:u8` 或 User `2:u8 + 非零UserId:u64le`，SYSTEM 没有零占位。
部署键在每个 workspace 唯一，realm 不允许同键重名；Action 排序为 workspace、
SYSTEM、按 UserId 排序的 User、名称。User 父行只覆盖真实 User；SYSTEM 直接受 workspace
父预算约束。namespace 分量保留 v1 OptionUser，须与外层 realm 一致；None 不授 SYSTEM
权限，所有七根选择仍由原 checker 重建，不创建运行 VFS、NamespaceHandle 或 lease。
NoEnvironment 独立，实际 EntryContract 是否需要 Namespace grant 没有改变。
原 DataGrant recipient 仍只匹配 User；因此当前 SYSTEM 不能选择非空 data/mount grant，
不能凭 Workspace storage owner 或虚构 User 绕过。SYSTEM 数据 view 若有需要仍须由原
namespace/F1/E 的授权 owner 定义；本片没有扩展 DataGrant principal 或格式。

`NativeDeploymentBindings::selection_projection()` 当前输出 `SOSNSEL2` 选择投影，作为
checked Native 选择的静态 preimage。它不是完整 Assembly wire、全局 hash、decoder、授权
凭证或 launch/runtime 身份；不能直接把整张表 hash 成某个相关实例的身份。相关实例投影仍
须按真实依赖和 policy 引用裁剪，不能递归吸收无关 workspace、provider 或 action。

除 8-byte magic `SOSNSEL2` 外，字段按下列顺序编码。本投影外层各列表数量为
little-endian `u32`；所有 blob/string 先写 little-endian `u64` 字节长度，再写完整 bytes；
整数均为 little-endian。嵌入的 forest、code、namespace 和既有 304-byte rule 保留各自
既有格式，不因本投影重编码；其中 forest 内部 root/node count 仍为 `u16`。森林引用统一
为 canonical `u16`，不写原始 package node 或 input index。

| 区段 | 编码内容 |
| --- | --- |
| forest | dependency forest blob；保留根序列、共享和环的 checked 投影，内部格式沿用既有 `u16` root/node count |
| workspace | count；每行 `workspace:u64`、`isolation:u8`（VM=1，TrustedSandbox=2）、`assembler_deployment` blob、11 个资源 `u64`：`period_ns`、`cpu_time_ns`、`io_bytes`、`virtual_pages`、`preserve_pages`、`resident_pages`、`io_queue_entries`、`processes`、`threads`、`handle_entries`、`inbound_invocations` |
| user | count；每行 `workspace:u64`、`user:u64`、同样 11 个资源 `u64` |
| Native | count；实例按 `(workspace,key)` 的 declaration order 编码。每行依次为 deployment `workspace:u64`、realm（SYSTEM `1:u8`；User `2:u8 + UserId:u64`）、`key` blob、本实例 11 个资源 `u64`、root package 的 forest ordinal `u16`、完整 `code_projection` blob、code member count 与每个 member 的 forest ordinal `u16`、完整 namespace projection blob、ENV、choices、ServiceUse、client slots |
| ENV | `NoEnvironment=0`；`CallerView=1` 后跟 `maximum_block_bytes:u32`、key count 和逐 key blob |
| choices | count；每项 `target_slot:u32`、grant present `u8`；启用 grant 按 Source tag 编码：Self=1、Namespace=2、ServiceClient=3（GrantRef）、ServiceProvider=4（`provided_interface:u16`）、Caller=5（mode `u8`）、NamedGrant=6（GrantRef、object `u64`、native `kind:u16`、interface presence `u8`，存在时完整 ServiceRequirement：两个 `u64` interface words、revision `u32`、digest 32 bytes，再跟 mode `u8`）；GrantRef 固定为 `workspace:u64`、deployment blob、`grant:u64`；随后所有 grant limits：rights、operation budget、max lease 各 `u64`，delegation depth `u8` |
| ServiceUse | count；每项 member `u16`、interface id 两个 `u64`、target slot `u32` |
| client slots | count；每项 declaration target slot `u32`、provider package forest ordinal `u16`、provided interface `u16`、executable `u16`、provider target slot `u32`，再写 PolicyGroup 和 route |
| route | 同workspace为 `0:u8`；跨workspace为 `1:u8`，随后 gateway GrantRef（workspace `u64`、deployment blob、grant `u64`）及边界 PolicyGroup；owner/目标来自所在client槽，不写原输入SlotRef |
| PolicyGroup | operation count；每项按 operation 顺序写 candidate 的既有 304-byte canonical rule、原始 OperationResourceLimits（operation `u32`、mode `u8`、call kind `u8`、maximum call `u64`、maximum reservation 四个 `u64`，顺序为 `cpu_ticks`、`resident_pages`、`io_bytes`、`io_queue_entries`、outstanding `u32`、per-origin budget 四个 `u64`，顺序相同、maximum delegation depth `u8`）、effective 的既有 304-byte canonical rule |
| provider | count；按 canonical Native index、target slot 排序；每项 slot(instance canonical `u16`, target slot `u32`)、provided interface `u16`、PolicyGroup、client count 与排序后的 canonical SlotRef（instance `u16`、target slot `u32`） |
| Action | count；actions 已按目标 `(workspace,realm,name)` canonical 排序，每项 name blob 与 canonical instance `u16` |

Forest lookup、canonical instance map 和 code member lookup 只依赖已经通过 checked graph
和部署绑定的不变量；查找失败属于实现不变量破坏，不是运行时 fallback。投影保留完整
namespace（包括 state 选择），但不复制 related namespace、contract 正文、raw package
node、entry/executable 的重复身份字段、provenance roster、runtime generation 或实际
ENV。它记录静态选择及其原始 candidate/limit/effective 三份 policy 输入，不因此成为来源
授权、HiveBase admission、隔离审批、PolicySet 安装或 Process/AddressSpace 身份。

### 完整选择窗口导入（临时§123）

`NativeSelectionProjection::parse` 解码上述 SOSNSEL2。它先按既有各表容量检查
count/blob 长度，再恢复部署、ENV、grant source、原始 candidate/limit、边界和 Action。
304-byte candidate 使用 shared 的原编码逆向解码，保留完整 attachment 和四维预算；
未知枚举、非零保留字节、非规范 unused slot、截断和尾随均拒绝。parse 成功只说明
有界结构可读，尚不保证跨表引用、排序、资源或 policy 求交有效。

外层从 forest 获取真实包，按 canonical node 顺序调用 `DependencyBindings::check_forest`；
从每项的 deployment/namespace bytes 重建原 namespace。完整外部 view 正文及来源授权
仍由外层取得。临时§124使 NamespaceBindings 保留已检查的 typed 状态选择和派生迁移
entry，编码时复用原 state encoder；原始包node序号不进入字节。Native 联合检查直接
比较各namespace的写者，不要求它们来自同一个StateBindings实例，也不增加证明对象。

`with_checked` 核对同一 forest 与完整 namespace 字节，从实际 checked graph 重建 code
closure，再调用原 NativeCapabilityBindings 和 NativeDeploymentBindings。输入中的 code
成员映射、provider package/interface/executable、最终 policy 和反向 client 表只作全文
核对；实际值从依赖选择和原始 candidate/limit 重新计算。最终 selection_projection 必须
与整份输入逐 byte 相同，随后才调用消费方；不会先返回部分 checked 结果。

空窗口仍是原 40-byte 编码，使用原 checked graph 上的空 Native 组合，不新增空包图。
此入口接通 host 多 workspace 选择窗口，不改变编码，也没有提前定义每 workspace 的
Assembly 发布 wire/hash。发布证据取得、当前可用性、运行状态事务与完整身份链仍在
4.2 后续闭合；跨Native重复写者已由§124检查，回调结果仍不承担运行准入或来源授权。

### 单workspace的Native选择preimage（临时§125）

`workspace_selection_projection(owner)`把完整host窗口转换为指定workspace的选择内容，
magic为`SOSWSEL2`。owner显式使用原WorkspacePolicy：非零workspace、隔离类型、
assembler来源及11维资源上限。若窗口中已有该域，owner必须与checked行完全一致；
没有该域则表示显式构造空Native装配，仍检查owner本身的名字和资源规则。没有隐式
默认workspace、假Native或空包图；所有权和初始Head发布仍由创建/提交事务认证。

先将owner的全部Native按声明键排列为种子，再按client target slot顺序多源BFS展开
实际Service provider。先放全体种子，再处理任一远端，回边只引用已有Native；相关
节点仍通过原多根forest保留完整包级选择、RuntimeCode共享与环。不同workspace的
持久选择各自独立，不把完整SOSNSEL2窗口复制为同一个跨域Assembly。

本格式复用前文数字宽度、blob及字段encoder，顺序如下：

| 字段 | 编码及约束 |
| --- | --- |
| magic / owner | `SOSWSEL2`；owner workspace `u64`、isolation `u8`、assembler blob、11个资源 `u64` |
| local count / forest | owner种子数 `u32`；原DependencyForest blob，其roots按全部local种子及随后远端Native的BFS序排列 |
| remote workspace rows | count及原workspace行；只保留闭包所需远端域，按workspace排序；owner已在头部，不重复 |
| User rows | count及原User行；只保留已收录 User realm 使用的 `(workspace,user)`，SYSTEM 无 User 行，按原键排序；没有Native时为空 |
| Native rows | count及SOSNSEL2原Native字段，所有声明保留workspace/realm/key；local使用full namespace，remote使用related namespace；每个client在target slot后显式写provider Native ordinal `u16`，其余沿原字段顺序 |
| provider rows | count及所选provider的canonical slot/interface、原candidate/limit/final；不写反向client count或表 |
| Actions | 只编码owner域的Action count、name blob及canonical Native target；顺序仍为 `(workspace,realm,name)` |

Native前local count项恰为owner全部声明，后续项是远端相关选择见证，不能据此取得
远端namespace、Action或policy管理权。远端显示alias和Action不进入本地版本；真正的
声明key、namespace binding、资源、原provider规则和最终规则仍保留。多根共享不能
由分别比较每个related digest代替，完整forest必须一致。

反向client是聚合证据，不另建本地可变client registry。local client的正向槽已完整
编码；其它域的原client输入仍从获授权的完整联合证据取得并重新核验。原client变化
但provider final不变，不应仅因这份证据变化生成另一owner选择；final或被选provider
自身原规则、完整相关选择变化仍必须改变结果。不能从裁剪后的SOSWSEL2重算aggregate。

`check_workspace_selection(owner, bytes)`复用同一完整checked窗口重新编码，全文一致
才成功。它不从blob创建组合，也不认证证据来源、是否覆盖所有已发布参与者或当前
可用性；这些仍沿§121接线。完整SOSNSEL2导入可用于重建检查窗口，但其发布权威也
须另验。Window/Related/Workspace 同步硬切 v2，共用字段encoder；旧 v1 magic 拒绝，没有兼容解析分支。

空owner编码长度为`149 + assembler名字字节数`：完整owner头、零local count、四个
零字节的空forest blob，以及workspace/user/Native/provider/Action五个零计数。空内容
仍随owner域、隔离、assembler及资源改变；不隐式继承另一workspace的配置或Head。
§126补独立导入，§127固定本格式的Native/headless内容摘要及source-bound Action；
已发布证据绑定、交互profile及LoadPlan/cache身份继续闭合，不以这一投影关闭4.2。

临时§126补`WorkspaceSelectionProjection::parse`，与完整窗口共用有界Reader、grant和
policy解码。先读owner/local count，再读原body；Native数必须等于forest roots数，前缀
恰为owner域，local count为零不能藏远端Native。owner不得重复出现在远端workspace表，
local namespace必须为full、remote必须为related，Action只引用local前缀。code成员、
ServiceUse成员、provider Native/包节点及provider槽所属实例先检查引用范围。未知tag、
容量溢出、截断或尾随拒绝，不因恢复metadata就认为跨表关联和canonical顺序已有效。

接口只读提供owner、forest和local/remote实例信息，全部仍是未验证声明。远端namespace
缺少完整显示输入，不能由它调用原full NamespaceProjection构造执行namespace；
workspace wrapper也不暴露完整窗口的with_checked入口。provider-native等派生引用与
final仅参与最终全文核对，不能从这些输入重新合成一个声称完整的聚合组。

`check(expected_owner, evidence)`要求外层expected owner全部字段一致，再调用完整
checked证据的check_workspace_selection逐byte重编码比较。它可接受另一份原client
输入不同但所选final/相关内容完全相同的证据；实际final或关联漂移仍拒绝。独立解析
已接通，内容摘要按下文§127派生；发布证据完整性/认证与完整身份链继续推进，不能
把parser成功或内容相等当成来源授权及当前可用性。

## 节点名、相等性与reconciliation

持久PackageInstances表使用显式、部署域内唯一的声明键，供Actions和各类bindings引用。
它是配置中的map key，不是新的权威对象，不是由runtime槽号、文件顺序或摘要截断生成。
完整wire必须固定键编码/排序；输入索引只作parser内部引用，不承担持久身份。

整幅Assembly按这些声明键和各表既定键排序，承诺全部选择。相关实例投影从指定节点沿
真正相关的依赖/policy引用遍历，使用§89的固定边顺序和back-reference；不能递归hash
provider instance。遍历时只重编号内部引用，不把整幅AssemblyHash、当前action目录或
独立可变head嵌入实例投影，所以无关子图变化不要求重建本实例。

声明键本身只属于装配表的引用结构，不自动成为独立执行realm。两个声明项如果需要独立
生命周期、单写状态或独立资源账本，必须在realm/state/resource输入中表达这一差别，不能
靠给相同配置换一个名字隐式获得第二份权限或额度。相同完整投影也不直接铸造两个实例：
assembler须在同一subject/workspace域核对现有认证关联并做reconciliation。

有环子图的整组复用需要验证节点/边对应和已有共享关系。不能只比较各节点digest，忽略
“两个consumer共用一个provider”与“各自独立provider”的差别；也不为方便去重把闭包做
bisimulation折叠。无法证明对应时显式重新建立受影响组，不能凭hash碰到相同self就复用
旧Endpoint、tmp或write lease。当前Native静态对应检查见临时§116；运行期对象关联和复用
事务仍未由host依赖模块代做。
声明键仍可对应且完整相关输入、拓扑未变的组必须复用；不能以“尚未实现对应证明”为由
在每次更新时全量重建，或用这种保守路径代签无关子图不受影响的验收。

### Native 组合的多根依赖投影（临时§113）

单独编码每个root会丢失跨root共享关系：两个consumer各自的rooted投影可以完全相同，
但它们可能共用一个provider节点，也可能各自指向一份相同self的独立节点。完整装配
必须保留这一区别，不能通过拼接每个root的局部digest恢复它。

`NativeCapabilityBindings`现在从同一checked图保留`DependencyForest`。先按
`(workspace,deployment key)`排列全部Native声明，再以这个顺序给出package roots；
原规则已要求workspace内声明键唯一，User仍是实际部署字段，不从排序键推导授权。
同一package node的多个entry部署可以重复作root，重复root保留引用，不复制图节点。

先按root顺序给所有不同root编号，再沿Content slot优先、Service InterfaceId随后
的固定边序做BFS；这样完整保留环、共享、相同self不同node和每条optional absence。
遍历全部包级Content/Service选择，包含当前Native variant没有执行的选择；实际加载
成员继续只由NativeCodeClosure决定，不能把forest全体节点当作待加载ELF或provider进程。

bytes为LE `root_count:u16`、逐root的canonical ordinal:u16，再接原dependency projection
的node_count及节点/边正文。至多64个root、64个可达node，最多149,892 bytes。空根表
编码为两个零u16；不引用任何输入节点。原单根projection及其digest v1字节保持不变，
两条路径共用正文encoder，forest不再生成局部hash或外部decoder。

原输入node编号只保留在只读的local→canonical查询中，不进入bytes；Native声明顺序
由`declaration_order()`给出，外层需用相应映射编码原provider/client、Action等引用。
原字节仍未包含部署键、User/隔离、CAP/ENV/资源及Action正文，所以它不是Assembly或
PackageInstance身份。外层必须联合所有持久字段后才形成完整身份。

只包含选中roots可达的闭包。未引用的输入包仍经过原self/profile/provenance检查，但
不因为在host候选集合中出现就成为已装配节点。独立待保留包或其它执行格式若要进入
完整Assembly，须由对应声明显式锚定，不能沿输入数组顺序补入或静默当作Native部署。

### 依赖森林导入先重建规范图，再重验实际包（临时§119）

完整target related witness采用一次有限闭图遍历，可以保留跨workspace服务环；图中只有
局部整数引用，不递归嵌套另一份SOSNREL2或AssemblyHash。未来每workspace外部引用须
绑定目标workspace/声明键和exact相关选择，并有获授权的完整preimage取得/核验路径。
只存若干摘要不能证明跨根共享，reconciliation仍须取得同一联合图的一一对应见证。
当前完整外层格式与摘要域尚未闭合，不以edge-local描述省掉远端实际依赖或policy。

先实现已有forest分量的唯一`shared::dependency_forest`结构parser，不增加新magic、
摘要或运行名字。其版本由包含它的格式选择，字节仍是上述root表及node/edge正文。
64 roots、64 nodes、每node每kind64边和149,892-byte上限保持；零根只允许零节点。
parser无堆分配，保留原bytes和有界offset表。重复root保留，字节相同的revision不合并。

规范性按原producer顺序核对：先给全部root编号，再按BFS node顺序遍历Content slot与
Service InterfaceId数值对。第一次引用新节点必须恰为下一个ordinal，旧节点可回指。
访问一个node正文之前，它必须已经由root或此前访问节点发现，隐藏节点不能靠自己的
自环变得可达。全部节点须被锚定闭包覆盖；截断、尾随bytes、越界引用、重复/倒序edge、
非法presence和非零reserved拒绝。Content absence后8bytes必须全零，Resource的
executable以65535表达，其余export/interface/variant受manifest全局容量约束。

结构parser不认证32-byte revision或provider语义。host `DependencyBindings::check_forest`
要求按forest node顺序提供实际包输入，从解析边重建原checked图；完整self/profile、当前
epoch/roster的provenance、requirements/export/interface/variant和符号检查全部复用原路径，
再逐node比较实际PackageRevision。合法但不同的provider包也不能代填记录中的revision。
来源可为同一不可变包的重复slice，仍保持不同node。空forest用于空组件，host非空包图
构造器不把它当成含包图；根声明的语义排序仍由外层Native/其它声明验证。

该入口只完成依赖分量导入，不能绕过其余namespace、realm、grant、boundary及当前授权
检查，也不直接恢复PackageInstanceId或完整Assembly。原单根dependency_projection及
dependency_digest字节/域保持，未新增内容相等即获得运行权限的入口。

临时§120将code blob接回同一checked graph：仅取既有root entry/首成员variant作为
选型参数，重新派生NativeCodeClosure并逐byte核对输入，成员/object/hash/edge均不从
不可信blob物化。实际Service uses仍从图取得，不能凭code相等恢复旧服务选择；具体
边界见[代码闭包导入](native-code-closure-design.md)。完整Native字段和Assembly导入继续闭合。
相关实例身份也不能使用全局forest：新增不相关部署可以改变全局编码，却不应重建
原实例。当前Native相关选择投影见下节，完整wire/identity及运行对应证明仍继续实现。

### 当前 Native 相关选择投影（临时§115，SOSNREL2）

`NativeDeploymentBindings::related_projection(instance)` 从一个已检查的 Native 实例出发。
先给根编号0，沿该实例 client target slot 递增顺序，对已解析的 provider 实例做 BFS。
同一 provider 再次出现只写回引用；自环、互相调用和共享节点均保留，不递归 hash。
输入序号只用于选择根，越界（包括空部署表）返回 Reference，不产生默认身份。

这里有两层图。Native 层只沿真正已检查的 client→provider 初始槽关系展开；包级层则以
这些 Native roots 的 BFS 顺序重新生成 dependency forest。包级层保留这些根的全部
resolved Content/Service choices，包括当前 executable 没有使用的选择；这承接
[包实例语义](../../../docs/architecture/storage/immutable-package-store.md)：相同self下
exact dependency binding 改变，仍是不同 PackageInstance。包节点可达不等于另一个
Native 进程可达，不因此吸收那个部署的 realm/grant/ENV。实际加载仍只取 code closure。

`NativeCapabilityBindings` 借用原只读 checked graph，相关 forest 从这同一图重建。
不导入第二份图、不解析自己刚编码的 bytes、不为每个可能根预存一份森林。借用期内
保持原包对象和选择有效，后续 activation 仍需按当前 trust/authority 重新核对。

SOSNREL2 与上节共享字段 encoder，长度和数字宽度相同；与 SOSNSEL2 的差别固定为：

- magic 为 `SOSNREL2`；forest 改为上述重新锚定的相关包图。
- workspace/User 表只保留可达 Native 部署引用的父域，SYSTEM 只引用 workspace，仍按原数值键排序。
- Native 表按根优先 BFS 排列；保留 workspace/realm 和全部自身资源，省略自身声明 key。
  namespace 使用既有 related projection，只剔除显式显示 alias，保留 state、grant、
  对象/解析根、ActionView 可见性及 tmp 等实际选择。
- 每个 client slot 在 `target_slot:u32` 后增加 provider 的 Native canonical ordinal `u16`，
  后续 provider package/interface/executable/slot 和完整 PolicyGroup 顺序不变。
- provider 表仅保留可达实例的所有接收槽，按 BFS ordinal/slot 排序；candidate、原始
  limits、最终 effective 全部保留，但省略整个反向 clients count/list。
- 省略整个 Action count/list。GrantRef、NamedGrant 中显式出现的来源 key 仍原样编码。

省略反向 clients 是有意的边界。B 改变自己的grant、ENV或不影响最终交集的client规则，
不应重建共用P的A；B若改变P的最终effective，P以及沿正向关系依赖P的A的投影都会改变。
P自身的candidate/limits变化仍是P的选择变化，即便最终交集相同也进入相关投影。
新增或删除一个不改变final的外部client，不改变既有A/P的相关输入。

GrantRef是来源域中的不可变授权记录名字，不能因为workspace/deployment文字恰好匹配
某个Native声明，就建立静态实例边。实际来源和当前有效性属于授权验证；本投影保留
引用值，但不复制外部authority的实现/进程配置。Source::ServiceClient的执行关系来自
另行检查的服务绑定；Source::ServiceProvider自身不代表已创建Endpoint。

省略外部client也不丢弃共享证明要求。可达子图内A→P和B→P由同一个ordinal保留；跨根
关系仍由完整Assembly及reconciliation核对。一组单根投影分别相等，不能证明两幅全局
图有相同共享关系，也不能直接复活旧endpoint/lease。本节只闭合当前Native静态相关
preimage，不签发PackageInstanceId；下一节检查全局静态对应，完整Assembly parser/hash
及运行复用仍待闭合。

### 两份 checked Native 组合的静态对应（临时§116）

`current.correspondence(previous)` 返回 `NativeInstanceMatch { previous, current }`，两字段
都只是各自原输入的Native索引。输出按current的 `(workspace,deployment key)` 顺序排列，
不按输入数组位置分配身份。pair只对传入的两份组合有意义，不得跨版本缓存成授权结果。
空组合、无对应键或无合格项返回空表。

先按相同workspace/key找唯一候选，再比较完整SOSNREL2 bytes。User、代码/依赖、
相关namespace、grant、ENV和资源/provider policy等任何相关差异都会排除该根。
声明key自身不进入SOSNREL2，但这里仍用它确定两版显式声明的默认对应；改名不自动
变成rename操作，更不能以另一声明bytes相同来搜索并接管它的运行对象。

单根相等只给出两组局部见证：根优先Native BFS的逐项对应，以及相关forest原包节点
到另一图包节点的对应。后者来自同一checked图的只读内部映射，不从bytes猜原始节点，
也不把host ordinal写入持久格式。完整相关编码已核对节点内容、边及引用位置，见证
负责把这些局部对应放在一起检查。

检查分为三个阶段：

1. 核对每个Native见证中的pair都符合同一workspace/key候选映射，且被依赖的Native
   也合格；反复剔除直到稳定。包级RuntimeCode/Resource节点不需要Native声明键。
2. 冻结此时合格集合，再比较任意两根的包节点见证。旧同一node不能对应两个新node，
   新同一node也不能来自两个旧node；冲突涉及的两根均排除。整个比较使用同一快照，
   不能先删A再漏掉A与C的冲突，导致结果取决于遍历顺序。
3. 再沿Native依赖剔除失去被依赖对应的consumer，直到稳定，返回剩余pair。

例如旧A/B共用一个Runtime包node，新A/B分别指向两个相同self的node，两个单根投影
可以分别相同。本检查仍识别共享拆分，排除A/B；反向合并也一样。独立C保持对应。
这里不求“任意保留一边”的最大子集，避免用输入顺序决定哪个声明继承旧共享关系；
实际发生变化的组需要重建，配置/拓扑未变的独立组必须保留。

只比较仍合格根的相关闭包。新增、删除或已因自身配置变化被排除的根，不参与后续
共享冲突；否则增加一个不改变provider final的外部client会无谓重建既有A/P。
Native依赖传播也不引入反向clients集合，仍保持§115的final变化边界。

这是给reconciliation使用的静态证据，不是复用许可或运行ID。调用方仍须把这些声明
对应到确实存在的本代对象，重查当前来源/trust/realm授权、grant与单写lease/D90回收，
并保持旧Action pin及资源使用事实。尤其不能因为返回pair就把新Assembly的namespace
或Action绑定写进旧进程。完整Assembly wire/identity链与实际activation事务继续验收。

### 多 workspace 组合与 assembler 来源（临时§117）

`NativeDeploymentBindings` 可以把多个 workspace/User 的 Native 声明放在同一个联合
host 检查窗口中；这只表示同一份 checked 输入同时核对跨域 provider 关系、资源边界和
相关选择，不表示它们属于一份持久 Assembly。SOSNSEL2/SOSNREL2 仍是开发中的选择
preimage，不能作为跨 workspace Assembly 或跨 Head 的持久协议。每个 workspace 独立
拥有自己的 AssemblyHead、AssemblyRevision、namespace/action view 和 snapshot；普通
namespace inspect 只能观察当前 workspace 的绑定，不能借联合输入泄漏远端 workspace
的完整 Assembly、Action 表或 provider 配置。

`WorkspaceGeneration`、当前 admission/trust 认证、CAS、`prevHead`、`OperationId` 和
activation 事实属于提交/激活事务，不进入不可变选择 identity。它们必须在每个目标
workspace 的 Head 提交与启动门重新核对；本节不引入跨 Head 原子事务。跨 workspace
service 若进入完整静态 Assembly，必须以明确的 external binding 描述目标域、来源与
gateway/boundary 约束；不能用原 Native ordinal、live endpoint/handle，或递归嵌入双方
AssemblyHash 解决引用和环。

`WorkspacePolicy` 另含必填的 `assembler_deployment` 字符串，格式遵循现有
`valid_key`。它是该 workspace 内稳定的 assembler 来源声明键，不是权限证明，也不要求
对应本 Native 图中的进程。`NativeDeploymentBindings::check` 必须要求每个实例的
Namespace ActionView `assembler_deployment` 与所属 WorkspacePolicy 完全一致；源名字
仍作为 external binding 保留，不能由声明自身证明 source authority。workspace 空表仍
按原语义合法。SOSNSEL2 与 SOSNREL2 在每行 workspace 的 isolation 后、11维资源前
编码该字符串 blob（u64字节长度及UTF-8 bytes）；
related 投影已保留 ActionView 的同一来源，该字段在这里补充父域声明。其余代码、资源
和 policy 语义不变，不增加兼容分支。

临时§118进一步要求每条实际跨workspace client边显式选择gateway GrantRef和完整边界
operation规则，local边不能填入。边界求交作用于该route，不反向收窄共享provider，也
不把其它client的出口带进相关投影。exact provider仍来自原checked图，不能在activation
读取远端新Head换成同名部署；当前来源授权、目标导出、每workspace完整external wire
和gateway运行门仍待联合闭合。具体输入、求交与资源边界见[部署域设计](native-realm-design.md)。

### 跨域目标的选择与完整检查证据（临时§121）

目标的`SOSNREL2`保留provider final，却有意省略不在正向闭包里的反向client。所以
拿到这段bytes、重算摘要，只能证明拿到的是所选内容，不能据此重新核验final的合成。
从裁剪后的图重建provider则会漏掉原client约束。这不通过取消跨workspace client的
求交来解决：同一接收槽仍只有一份由provider及全部参与client合成的规则，gateway
继续只收窄自己的route，不把原client的规则转移到另一种policy域。

外层因此分开选择和核验证据。持久选择承诺exact目标workspace/声明键及完整相关
选择；目标的已发布Assembly及其所需完整联合输入提供来源、聚合和当前可用性的证据。
证据必须覆盖原聚合参与者，不能用目标自己给的一份final替代。证据中的无关action、
反向client原始输入或当前Head无需再嵌入本地相关身份；final已在原相关投影内，也
不增加一个重复的aggregate摘要。每workspace仍独立提交，不递归引用双方AssemblyHash。

`NativeDeploymentBindings::check_external_targets(workspace,evidence)`先完成静态一致性这一步。
两端都是由原全量检查器构造的组合，原client/provider资源合成不得绕过。待核对的根
从指定workspace全部已检查boundary的实际provider派生，按声明顺序去重，调用者不能另给一个
漏掉部分跨域边的target数组。每个根仍按workspace/声明键匹配，再比较完整相关选择。

核对范围是这些根的正向Native闭包之并，包含回边和依赖到的其它域。复用原三阶段
对应证明，联合检查Native声明对应和包节点的一一关系。两个target单独bytes相等，
但从共享Runtime节点变为各自独立节点时，整次核对仍失败。不能先对整个证据窗口做
correspondence再过滤：窗口中不属于本次目标闭包的root不应参与共享冲突判定。它们
对provider final的真实影响仍由完整已检查组合保留，范围裁剪不改变final的计算。

任一目标缺失、改名、实际选择或共享关系不符，返回`ExternalTarget`，不返回部分成功
或按新Head选择同名替代。成功只返回每个不同目标的局部索引pair；previous指向evidence，
current指向待核对组合。workspace必须是本组合已有域；该域无跨域边时返回空表，
其它workspace的无关出口不进入本次目标集。没有外部target registry或运行对象。

该函数不能证明传入证据确实来自目标获授权的发布、输入没有遗漏已发布的参与者，
或目标现在可用。完整每workspace外层parser/identity、获授权证据取得及发布认证、
当前trust/Head核对仍须接线；不能把host相等性当成这几个门的成功。

## Action、LoadPlan和缓存单向消费装配

### Native无交互装配的内容摘要（临时§127）

当前`SOSWSEL2`固定为Native-only/headless v2内容preimage：Action只能引用已检查的
Native目标，`InteractiveProfile = None`，没有隐式shell、seat或会话策略。增加其它执行
类型或交互profile时必须换格式和摘要版本，不能在v2下给相同bytes补充新含义。
这固定完整Native静态选择的内容版本；目标M1所需的交互装配仍须实现，不能因此裁掉。

三个内容摘要复用仓库已有BLAKE3与长度前缀：
`BLAKE3(domain || byte_length:u64le || canonical_bytes)`。domain含末尾一个NUL，
结果保留完整32字节。它们不转换为内核非零u64身份，也不截断生成运行对象。

| API | domain（末尾`\0`表示NUL） | canonical bytes |
| --- | --- | --- |
| `assembly_content_digest(owner)` | `ScriptOS Ordinary Native Assembly Content v2\0` | 原`SOSWSEL2`全文 |
| `related_selection_digest(instance)` | `ScriptOS Ordinary Native Related Selection v2\0` | 原`SOSNREL2`全文 |
| `action_binding_digest(owner,realm,name)` | `ScriptOS Ordinary Native Action Binding v2\0` | 下述`SOSNACT2`全文 |

`action_binding_projection`按以下顺序编码：`SOSNACT2`八字节、source Assembly内容摘要
32字节、workspace u64、上述 realm tag/UserId、Action name blob、target deployment key blob、related
selection摘要32字节、target完整namespace blob。整数为little-endian，blob仍为u64
字节长度加原bytes。目标只从checked组合的实际`(workspace,realm,name)`声明查找，
不存在或realm/域不符返回ActionTarget；owner仍须通过原workspace policy检查。
entry、variant、grant/realm/ENV等由目标相关选择承诺，不允许调用者另给一套覆盖值。

Assembly只保存Action声明，不反向保存SOSNACT2。Action内容固定source，因此同域
另一Action更名也会改变它的binding digest；远端无关Action不进入本地source。显示
alias仍在完整namespace内，改名改变Assembly/Action，但不必改变related selection。
单根related摘要不承诺不同根之间的共享：共享Runtime改成两个相同内容的节点时，
各根摘要可能保持，但完整Assembly和Action source改变，原联合correspondence仍拒绝。
不能用digest相等替代声明键、跨根对应证明或复用授权。

这些API只在原checked NativeDeploymentBindings上派生，没有裸bytes摘要或parsed
workspace的身份入口。导入仍先按expected owner和完整checked证据逐byte核对，再
从同一证据派生内容摘要。证据的聚合参与者完整性、来源认证和当前可用性仍需外层
证明。内容摘要不承担WorkspaceAdmission、发布/CAS、LaunchAuthority、ActionHandle
或旧handle有效性；NativeLoadPlan/profile/cache绑定与交互profile继续闭合，4.2未完成。

Assembly包含action的声明键、目标节点、entry及选型，引用图中同一份binding/policy。
它不包含live ActionHandle，也不包含反向引用自身的NativeLoadPlan。提交后的action绑定
记录再固定SourceAssemblyRevision、相关实例、exact executable、namespace及initial grants；
由获授权assembler签发handle。旧handle pin原绑定，不能在launch时重新按alias搜索。

Native Action声明现按[Action输入设计](native-action-design.md)接入同一部署组合（临时§112）：
名称以目标workspace/realm分域，只引用已选择的部署，不重复entry/profile或subject。
完整wire/身份、lookup签发与旧handle的运行验证仍待闭合，不能把静态声明当执行授权。

Package Store使用已提交exact图与原始ELF生成NativeLoadPlan，固定成员、直接边、符号/
relocation、最终权限和placement约束；只有进程内RuntimeCode进入同一Native映射组，
Service provider是独立进程。MM每次生成实际随机base和ResolvedNativeLayout，实际地址
不是持久装配身份或可跨进程共享的模板输入。

实际进程内成员现按[Native代码闭包设计](native-code-closure-design.md)派生（临时§101）：
从所选entry/executable开始，只沿该variant的RuntimeCode位展开，成员按(node, executable)
保留一次，全部slot/export边和不同node的共享关系保留；Resource与Service不加载。
所选Service uses单独输出供宿主initial CAP/realm核对，不带入provider自己的state/grants。
code projection只承诺实际代码选择，不替代本节完整NativeLoadPlan或相关实例身份。

binding-sensitive缓存必须绑定完整相关输入、支持profile与SourceAssemblyRevision，不能
使用§89 dependency_digest单独命中。无关action变化可以保留现有实例，但新Assembly派生
的LoadPlan仍须绑定新source；可以重用经验证的底层纯代码页，不能偷换旧plan的source。

## 联合验收仍需完成

### NativeLoadPlan静态内容与实际地址（临时§128）

NativeLoadPlan由原checked NativeDeployment、明确owner policy及本域实例派生。它固定
source Assembly内容摘要、目标workspace/realm/deployment key、related摘要、完整namespace
和原代码闭包；RuntimeCode成员及其DT_NEEDED provider表只从同一图的实际note slot与
checked代码边取得，调用者不能另给ELF或provider数组。Service仍通过完整相关选择
承诺，不映射为本进程代码。计划按实例派生，同一装配中同目标的多个Action可共享计划；
Action消费时仍须核对同一source与exact目标。

每个成员保存原256-byte AbiNote（含target/features、Kernel/Trap/Startup ABI、loader
profile和derived policy）、原recipe的段几何/entry/RELRO和精确相对重定位。沿用
EagerPic.NoTls v1：复制file-backed bytes，BSS及间隙清零，每个重定位写入完整u64，
GOT.PLT槽全部eager解析，没有lazy resolver、TLS或constructor。最终页权限按原
segment flags与RELRO页范围唯一派生，继续由原final_page_flags提供；不新增另一份权限表。

相对重定位先固定`(write offset,target member,value)`，表示启动时写入
`bases[target member] + value`。local/RELATIVE指回当前成员，import只指向其NEEDED
ordinal的实际provider。复用原recipe的符号、version、type/size和definition范围检查，
不引入第二个resolver。三种已支持的64位绝对重定位不增加成员间距离约束。

placement只承诺每成员image范围及全部LOAD alignment；成员内部保持p_vaddr关系。
MM仍为每个成员选择进程内base。host plan 先以 `place(&bases)` 检查整个成员表的base数量、各自
alignment、加法及两两不重叠，返回借用同一 checked plan 和不可变 bases 的局部视图，
再在批次内沿原recipe物化指定成员；成员调用不再重验整个闭包。两个不同member即使raw
相同也不得重叠；同一member被多个边引用只使用一个base。host输出是未sealed模板，
没有MM mapping、entropy或StartCommit证明。

canonical格式`SOSNLDP2`：magic八字节，source摘要32字节，目标workspace u64、上述 realm tag/UserId，
key blob，related摘要32字节，完整namespace blob，code projection blob，member count
u32；随后按原代码BFS顺序写每成员AbiNote256、image_bytes u64、entry presence u8
（有则entry u64）、RELRO start/end各u64、segment count u32及各段五个u64
（address/file_offset/file_bytes/memory_bytes/alignment）和flags u32；provider count
u32及按NEEDED ordinal的member u16；relocation count u32及各条offset u64、kind u32、
dynsym u32、addend i64、target member u16、target-relative value u64。所有整数LE，
blob统一u64字节长度前缀。NoTls/eager、零填充及最终权限算法由现有loader profile固定。

内容摘要为`BLAKE3("ScriptOS Ordinary Native Load Plan v2\0" || length:u64le || bytes)`，
直接作为这类binding-sensitive计划内容的cache key，不重复建立另一个closure摘要。
实际bases和输出bytes不进入它。cache命中仍要求从同一checked装配重编码全文一致；
来源认证、当前admission、生成者信任与seal独立完成。计划内容不铸造装载权威。

临时§129接通`NativeLoadPlanProjection`的独立有界扫描。视图借用原bytes，只暴露未验证
source/target/related、完整namespace/code blob和member count，不从正文恢复recipe、
provider权威或另一套权限/重定位对象。没有parsed digest或materialize入口。

每个blob/count先限界：key复用64字节和原valid_key；namespace/code复用各自原上限；
members复用4096；segments复用ELF的256 program headers上限，providers复用64个
ImportsNote槽，relocations复用recipe的4096条。总bytes上限从同一组字段宽度及组件
上限求和/乘积推导，不新设运行配额。v2 的最大 User realm 为 tag 加 UserId 共9字节，
因此总 wire 上限比 v1 增加1字节；SYSTEM 为1字节，无零占位。扫描不分配列表，
也不按image extent逐页循环。
workspace 必须非零，realm 必须已知且 UserId 非零，namespace为full模式，code头的member count与外层一致且
非零；每个AbiNote复用原parse与native_profile检查。未知entry presence、越界provider/
relocation target、空segment表、截断及尾随拒绝；段几何、其余关联及派生值仍是声明。

`check(expected)`调用原checked计划的check_projection全文比较，不只比较摘要或header。
外层可用这些未验证名字取得候选source，但仍须认证该source、重建同一checked装配并
核对完整计划，不能直接按正文的provider或地址写入。这个导入只闭合静态codec；持久
cache、发布证据完整性/认证、当前admission和MM安装/seal仍未由它实现。

完整codec/corpus必须同时证明：两份实际合法provider选择使同一consumer self/provenance
得到不同实例、Assembly、Action绑定及LoadPlan/cache；相关realm/grant/资源/state变化能
进入身份，无关子图、safe正常写入和显示rename不造成代码实例过度失效；节点重编号、服务
环和共享关系保持确定；旧Action pin、当前trust/authority检查和单写回收不被内容相等绕过。

本文不代签4.2、ASM-1或NATIVE-1。C4设计/host corpus不产生用户进程启动证据，实际普通
用户Action/StartCommit仍在C5通过admission验收；既有验收项继续保留，不以本文取代。

## 4.2静态设计门验收（临时§136）

本节是当前结论，前文带切片编号的“继续闭合”保留实现过程。4.2要求完整Native-capable
manifest、PackageRevision原始preimage，以及同consumer self/provenance由两个合法
provider closure产生不同实例、Assembly、Action、LoadPlan/cache身份。这里的身份
指各自canonical持久选择；kernel的本地u64名字仍在后续activation关联，不能把完整
摘要截断成运行ID，也不能把未运行的ActionHandle签发算成已完成。

| 要求 | 当前证据 |
| --- | --- |
| 完整包自身与requirements分域 | [manifest v2](../../../docs/interfaces/storage-formats/package-manifest-v2.0.md)固定全部表和PackageRevision；共享codec及`native_package_contents`、`dependency_bindings`等corpus覆盖所有self对象、原notes/contract/profile、实际签名、错误版本/ABI/symbol/pin和显式variant选择。Service仍以InterfaceId定位，不混入Content slot。 |
| 两个真实合法provider的五类身份 | `actual_provider_choices_bind_imported_assembly_action_and_load_cache`同时运行full/stripped真实consumer/provider。每个分支只改变exact provider选择，consumer原manifest/ELF/provenance不变；related、owner Assembly、source-bound Action、LoadPlan/cache key及完整bytes均区分。 |
| 完整导入与错误闭包拒绝 | 同一测试重新parse SOSNSEL2并以原checked graph/namespace重建，再核对SOSWSEL2全文并重派生Action与SOSNLDP2。另一合法provider的window、workspace记录、plan分别在当前图上拒绝；错误window不能到达消费callback。 |
| policy字段与无关变化边界 | `selection_commits_each_resource_ceiling_period_and_action_target`、`selection_commits_grant_source_and_limits_without_changing_code`和environment/realm矩阵保留实际部署选择。`state_projection_ignores_node_ordinals_and_unrelated_nodes_but_keeps_choices`与namespace的display alias矩阵分别核对branch/访问变化和纯显示变化。正常safe head没有身份输入字段。 |
| 环、共享、重编号与相关裁剪 | dependency forest、真实Native closure、`runtime_shared_use_and_provider_self_cycle_survive_all_node_permutations`及`related_projection_follows_providers_without_absorbing_other_clients`等保留有向环、共享和相关影响；跨根correspondence仍独立验证，单根digest相同不代签复用。 |

这些证据完成4.2的schema/canonical corpus要求。Native/headless v1不要求运行交互profile；
完整M1交互目标继续保留，未来扩充时必须换格式/摘要版本。真实发布来源、全部聚合参与者
认证、当前授权/可用性、旧Action pin、单写lease回收、MM安装/seal和cache持久消费仍属于
后续服务/activation实施，不由静态导入恢复权限。

4.1–4.4设计门现均完成。下一步按4.5联合核对PKG-1原边界，投影exact十一根无用户准备的
实施窗口；当前尚未生成Package/Identity/Credential/assembler新root或发布用户admission。
