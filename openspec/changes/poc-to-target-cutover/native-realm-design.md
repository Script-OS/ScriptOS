# Native 部署域与 workspace 隔离

> 2026-09-09，4.2，临时 §111。按用户授权采用推荐方案。
> 本文补持久隔离选择；不签发 WorkspaceAdmission，不创建执行容器或 gateway。
> F1 2.1 的静态前置将 Deployment 扩为显式 SYSTEM/User realm，共用原检查与重建路径。
> 已批准的持久 exact target、机器 scoped grant / User admission 来源和实际启动仍由
> [F1 2.1](../c5-native-application-launch/tasks.md) 与 BP1 联合闭合，静态枚举不授权限。

## realm 由哪些已有事实组成

`Deployment(workspace,realm,key)` 固定普通静态部署域，realm 为 SYSTEM 或带非零 UserId
的 User。SYSTEM 可以处于 normal workspace；它与 User 的 workspace 来源、machine grant
或 admission 仍须在激活时认证。SYSTEM 实例直接受 workspace 资源父行约束，User 仍沿
workspace→User→instance 收窄；部署键不创建身份或额度，也不为每个 RuntimeCode 成员
建立独立 policy。namespace 的 user=None 只匹配 SYSTEM 的无 User 私有绑定选择，不自证权限。

进程边界沿用对象模型：每个 Process 独立地址空间，全部 sibling Thread 和实际载入的
RuntimeCode 共享该 Process 的身份、CAP、safe 与故障域。一个库没有自己的普通执行
subject；同一个包另有独立 service 部署，也不会把该 provider 的 grants/state 注入宿主。
要隔离组件就选择独立 provider 进程，经明确的 Service binding 调用。

同一 PackageInstance 被多次 launch 时仍由 PM 建立各自 Process/AddressSpace，实例级
资源 ceiling 共同约束它们。是否复用已有 provider 实例要看完整相关投影和原认证关联，
不能根据相同 self bytes 合并，也不能只改声明键就铸造一份新身份或资源。

## workspace 唯一的隔离属性

`WorkspacePolicy` 在原 workspace 资源行上加入必填的 `WorkspaceIsolation`：

| 选择 | 语义 |
| --- | --- |
| `VirtualMachine` | HiveBase 为 workspace 提供虚拟机隔离边界 |
| `TrustedSandbox` | trusted/internal 场景使用轻量沙盒边界，不冒充独立 guest |

每个 workspace 恰有一行，所以其中的所有 user/instance 只能引用同一个隔离选择。
父子资源仍按原层次收窄，隔离模式不参与数值取 min。同一个静态组合可以包含不同
workspace 的不同模式，它们的资源和 subject 域仍然分开。

架构默认选择 VM；静态检查要求调用方显式填值，不实现 `Default` 或失败时降级。
`TrustedSandbox` 这个名字不是可信证明。HiveBase 必须核对实际隔离机制、当前受支持
的执行路径和 trusted admission，普通包或一个 bool 不能批准轻量模式。

模式改变进入完整 Assembly/相关实例选择。已有 Process、AddressSpace 或 gateway
不会随新表行原地改变隔离性质；激活必须与 HiveBase 的当前 workspace generation
及实际容器相符。需要切换隔离实现时，必须通过受授权的执行容器重建及旧 D90 回收，
不能只替换 policy 后保留旧映射。当前静态检查不实现这个转换事务。

## Native 格式和 target 不重复声明

所选 entry/executable 与每个 RuntimeCode 成员已经来自同一 `DependencyBindings`。
完整 self/profile 检查固定 Native 格式、RV64 target、ISA、LP64 ABI、kernel/trap/startup
要求和 loader 策略；`NativeCodeClosure` 保留 exact revision/object/variant。realm 不再
接收另一份可能漂移的 format/class/loader 字段，也不能用隔离属性覆盖包的 target。

现有 ordinary Native 支持 gate 对应 `NativeRv64Integer`。运行激活仍须把这些实际
要求与当前机器/kernel 和 `LaunchAuthorityScope.execution_class` 联合核对；host
支持检查不是当前机器准入证明。长期 WASM、其它 kernel 或外来 guest 依各自窗口设计，
不能经这个 Native 组合用未知 target 或不支持 profile 静默回退。

## Service 边穿过什么边界

独立 Service provider 保留自己的部署域、初始 CAP 和资源 policy；客户端的 RuntimeCode
只共用宿主已选择的客户端槽。同 workspace 内也不因此共享地址空间或自动扩大权限。

跨 workspace 调用无论两端是 VM 还是轻量沙盒，都必须走可信 gateway；不能只因
user ID 相同或共用物理 kernel 就走 local handoff。gateway 重新封装目标侧 handle/
CallContext，保留真实 origin/delegation/audit provenance，执行边界 policy 和有限
资源检查。slot/PID/VA/ReplyHandle 原值不越界，具体约束沿
[IPC §2.16.11](../../../docs/architecture/kernel/ipc.md#21611-跨-workspace跨机器与重放防护)。
当前组合只保留原图的 exact client/provider 关联及双方 workspace 选择；gateway 来源、
边界授权、异步 transport/channel 和联合资源事务仍须在完整装配与实际激活门闭合。
不从这份静态图创建 gateway ID、隐式出口或已授权的跨域通道。

### 显式 gateway 来源与逐 route 策略（临时§118）

继续按用户授权采用推荐方案。跨workspace边不能只靠两端workspace整数就被视为完整
静态选择。`NativeDeploymentBindings::check`要求显式`boundaries`输入，恰覆盖同一
checked组合中实际client槽→provider槽的所有跨workspace边。同域边不得填入，漏项、
多项、重复、乱序和不对应实际client槽均拒绝；空服务图配空表仍合法。输入按原client
`SlotRef(instance,target_slot)`排序，源名字或用户相同不改变是否跨workspace的判断。

每条`BoundaryPolicy`只增加client引用、gateway `GrantRef`、完整operation candidates
和原始`OperationResourceLimits`。provider目标、两端workspace及完整接口均来自已检查
关系，不另收第二份可能漂移的provider选择。gateway字段引用既有来源域中的不可变授权
记录；当前ServiceClient的GrantRef仍选择provider调用权/服务导出来源。二者分别承诺
不同权限，不能用provider的调用权默认获得跨域权，也不能凭gateway权访问任意provider。
结构相同的GrantRef不要求值相异，是否同一权威记录可授予两种用途由实际授权链证明。

来源workspace/grant非零、deployment满足原稳定键规则，只是名字格式检查。gateway
来源可以在当前Native检查窗口之外，不按同名Native、VM或TrustedSandbox值推断TCB。
实际激活须认证该来源确实授予此origin/目标域/接口/操作的边界访问，并与provider调用
grant同时有效；不能导入一个`trusted=true`或用保存的整数恢复gateway/channel对象。

边界候选先按目标provider的完整InterfaceContract执行原`resolve_resources`，再与
已经完成所有client合成的共享provider effective求交。结果单独保留在该client route，
不回写provider规则；一个出口收窄不应迫使另一个local client使用该出口的限制。
candidate、原始limits、最终effective全部入选择，即使两份输入求交后相同也不丢原约束。
全部operation必须覆盖，reservation、operation units和bulk语义不能缩小以凑预算。
这仍是所调用服务的规则交集，不包含gateway额外buffer/channel开销；实际跨域总资源
和异步transport账本须在运行门独立检查，不能把一次服务reservation代算所有开销。

SOSNSEL2/SOSNREL2在每个client槽原PolicyGroup之后编码route：同workspace为`0:u8`；
跨workspace为`1:u8`、gateway GrantRef及边界PolicyGroup。SlotRef只用于host关联，
投影按已有canonical Native/client槽遍历写入，不重复写原input ordinal。related只含
被遍历Native自己的出边；provider的反向clients不会把其它出口来源/规则带进投影。
更换A的gateway来源或边界规则影响A及依赖A的根，不应因A调用P就改变独立的P。

远端仍固定当前checked图选择的exact包/entry/variant/接收槽及相关静态选择，激活时
不得根据目标新Head改选同名provider。目标不可用应失败，重绑定需显式装配变化。
本节只闭合host输入里的来源和规则缺项；每workspace的持久external binding、完整
身份codec及目标侧导出认证仍需联合实现。它们不得递归嵌入双方AssemblyHash，也不把
host联合窗口变成跨Head原子提交。服务环继续使用有限图引用，不用runtime对象解环。

运行时沿IPC §2.16.11重新封装目标handle/CallContext并保持origin/delegation/audit；
不转发原slot/PID/VA/ReplyHandle，deadline只能缩短，reply关联当前authenticated
channel及目标generation。当前检查成功不证明这些transport、重放保护或回收路径已实现。

临时§121补上完整检查证据之间的external target核对。目标从已检查跨域边自动取得，
按exact workspace/声明键及完整正向选择匹配，并联合证明多目标共享关系。provider
final仍由原全部client求交得出；仅有省略反向client的相关bytes不足以重新验证聚合。
因此外层还需目标的获授权发布证据，不能把这次host对应当作来源认证或当前可用性。
选择与证据的边界见[assembly身份设计](assembly-identity-design.md)。

## 本轮实现

原 `native_resource_bindings::NativeResourceBindings` 直接改为
`native_deployment_bindings::NativeDeploymentBindings`，`WorkspaceLimits` 改为
`WorkspacePolicy`；新增隔离字段，其余资源检查原样保留，没有兼容别名或额外 wrapper。
结果仍借用原 checked capabilities，保留全部 workspace/user/instance 规则。
完整 wire/identity、来源认证和运行 admission 继续由外层联合完成；不把 host `Ok` 当成
已认证 realm、VM/轻量运行证明或 gateway 授权。
