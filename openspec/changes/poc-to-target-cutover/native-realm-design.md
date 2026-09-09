# Native 部署域与 workspace 隔离

> 2026-09-09，4.2，临时 §111。按用户授权采用推荐方案。
> 本文补持久隔离选择；不签发 WorkspaceAdmission，不创建执行容器或 gateway。

## realm 由哪些已有事实组成

`Deployment(workspace,user,key)` 已经固定普通部署域，user 必须非零。workspace、User
仍须在激活时由各自权威认证，部署键不创建额外身份或额度。realm 不需要另一个自证
权限的整数，也不需要为每个 RuntimeCode 成员建立独立 policy。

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

## 本轮实现

原 `native_resource_bindings::NativeResourceBindings` 直接改为
`native_deployment_bindings::NativeDeploymentBindings`，`WorkspaceLimits` 改为
`WorkspacePolicy`；新增隔离字段，其余资源检查原样保留，没有兼容别名或额外 wrapper。
结果仍借用原 checked capabilities，保留全部 workspace/user/instance 规则。
完整 wire/identity、来源认证和运行 admission 继续由外层联合完成；不把 host `Ok` 当成
已认证 realm、VM/轻量运行证明或 gateway 授权。
