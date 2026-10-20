# C5 基础层之后的服务启动蓝图 — 设计

## Status

**PROPOSED / 架构范围已由 D139 收敛，工程接口与实现待交付。** 本文展开已选定组成；不授予生产 apply，也不表示任何 wire、预算或 runtime 已完成。

## Context

权威：[M1 运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)、[PM/BootServiceSet](../../../docs/architecture/system-services/process-manager.md)、[D128](../../../docs/decisions/D128-interactive-activation.md)。C4十一根是历史已签部署；目标代必须按D139 Foundation、WorkspaceSeed和普通服务图重新分类，不能把C4 roster延续为基础OS闭包。

交接切片和输入路径见[实施计划](implementation-plan.md)。本设计只固定D3的跨组件关系；各服务的权限、持久化、D90与线级规格仍由对应owner change负责。

## Implementation Source

用户明确以架构契合和降低整体复杂度为准。根据[zinit源码评估](zinit-reuse.md)，当前仅将其作为服务模型与依赖推进的设计参考；不要求BP1先做移植验证，BP3也不绑定上游核心。局部代码可在独立、少量适配且有净收益时复用；需要大规模改造则维持仅参考，按D139实现最小loader。没有源码引入或运行证据。

## Selected Composition

1. M1运行一个SYSTEM control VM和一个预配置normal VM。每个SoS kernel拥有本地PM/MM/Audit；HiveBase持有VM、物理帧、G-stage、设备授予和最终reset。
2. 每VM只有一个assembler，从自举到运行持续拥有本workspace的AssemblyHead和launch权。SYSTEM assembler只提供normal所需的只读、机器批准初始输入；normal assembler导入并持有自己的运行Head。没有第二个bootstrap/runtime assembler，也没有BootRoleLease热交接。
3. Foundation仅为PM、MM、Audit。SYSTEM WorkspaceSeed为block、rng、raw、Entropy、Package、assembler；normal WorkspaceSeed仅为normal assembler。WorkspaceSeed复用签名boot bundle、预封permit和一次性materializer，在MM接管前准备、之后按固定步骤执行；MM Ready后不重新开放物化器。seed退出按自身依赖范围处理，不能自动等同基础OS整代失败。
4. WorkspaceSeed就绪后，由对应assembler普通launch所选loader；loader再组织上层服务。loader、Identity、Credential、UART、Terminal、normal VFS/Environment均是普通服务，不因登录前需要就成为Foundation。OSReady在PM/MM/Audit Ready时成立；loader最小交接是workspace就绪完成；上层目标Ready是另一个事实。
5. 默认loader是独立、常驻的普通服务。它负责有界推进所选DAG，观察owner报告的Ready/失败/退出，协调受影响依赖停止和关机准备；实际服务launch经assembler/PM，业务状态与资源回收归各原owner。失败停止受影响依赖、保留诊断、显式恢复；无自动重启循环、自动回退或在线替换loader。

## Configuration and Ownership

每个assembler管理自己workspace的启动选择、配置对象与last-usable引用；SYSTEM assembler不写normal运行AssemblyHead或替normal维护本地Head。配置以不可变对象保存，启动选择精确绑定loader PackageRevision/Action、config revision和必要包闭包。修改仅影响下一次启动，本次loader继续读取原配置版本。

Raw/Package先于loader就绪。assembler向loader提供绑定当前选择、受限只读的配置view；读取不依赖完整VFS、用户目录或Environment，也不授予raw枚举/写权限。默认loader解释DAG格式；其他loader可解释自己的格式，OS只固定启动、能力和生命周期接口。

有权限的管理调用通过对应assembler持有的明确管理grant发布配置。host provisioning可在首次启动前预置初始配置与选择，因此首次启动不依赖先注册用户。在线编辑consumer及其授权仍由D2/D3交付；初始grant绑定真实首次`UserCreatedFact`与当前有效会话，不从配置文本、普通用户数据权或normal membership推导。loader报告必需目标全部达到后，assembler才持久记录匹配的last-usable loader/config/必要工件引用；默认交互目标不等待实际用户登录。新记录未持久成功前保留上一可用引用，但不自动用它替换本次失败图，也不恢复旧权限或用户数据。

坏配置停止该图并留下可查询诊断。恢复必须由授权主体显式选择下一次输入并重新验证；M1登录图不可用时使用受信host离线provisioning工具修改同一启动选择，不提供guest免认证恢复shell。工具仅在VM已停止时修改；原盘内容无法验证则拒绝。

## BP2 持久选择的原 owner 接点

当前 `NativeAssemblyRecord` 是内容寻址的不可变对象，配置 v2 的 loader target 又包含该
Assembly record 的完整 ObjectId。因此不能把 selection 指针写回 Assembly record：两者会形成
内容寻址环，也会把管理配置编辑误作 Package/Assembly 来源批准。原 `AssemblyHead` 继续只表示
已提交 Assembly；配置选择不从它的存在推导。

BP2 复用同一 assembler 的原 operation journal Ref 作为唯一元数据提交游标，不增加
selection Head、第二 writer 或独立配置服务。journal 记录硬切[带 operation kind 的 v2 格式](../../../docs/interfaces/storage-formats/native-assembly-operation-v2.0.md)：
Assembly 操作保持原 Prepare→AssemblyHead CAS→terminal 顺序；Selection 操作的 Prepare
先固定已验证的 selection ObjectId、原 AssemblyHead 基线和 exact operation token，
terminal 的原 journal Ref CAS 是 next-start/last-usable 一起生效的唯一提交点。
Selection 操作不改 AssemblyHead。恢复必须沿原完整 journal 历史找到最近已提交的
Selection terminal；只有 Prepare 时仍取前一已提交 selection，并以原 token/对象/基线
继续或查询，不从孤立对象、声明依赖或 `last-usable` 猜本次启动选择。旧 journal decoder 不
在新生产 profile 中并行保留。

首启由受信 host 在同一 RawStore domain 预置配置、selection 与可供完整核验的
Package/对象闭包；初始 selection ObjectId 必须经原机器批准的 boot source/selector 明确定位并在
同次 schema 硬切中传给 assembler，不能按路径、同名对象或最新 Ref 猜测。该定位值只
标识待验证字节和作用域，不能单独授权普通 launch。
assembler 先完成原 committed Assembly 与 source/current trust 验证，再逐一核 StoreId、
WorkspaceId、selection/config ObjectId、获批准的 loader Action、完整 checked closure，
并取得全部必要的持久 claims，最后才把初始 Selection 操作提交到上述 journal。缺失或不一致停止当前图，
不回退到 `last-usable`。运行中编辑仍走同一 journal，当前 loader 保留其已选定版本的
claims/view；只有原 owner 确认全部必需目标 Ready 后，才可提交更新 `last-usable` 的
Selection 操作。权限来自独立管理 grant 与当前会话，不来自记录字段。

## Default DAG and Login Boundary

默认DAG是格式相关loader的服务级策略，不是kernel、PM或BootServiceSet的新状态机。`Requires`表达Ready和失败传播，`StartAfter`只表达排序；exact revision、权限、provider、互斥资源与预算在产生启动副作用前验证。oneshot操作以原owner的operation/receipt为准，不能凭退出码宣称持久提交。图目标、loader交接、last-usable持久记录是三个分离的可观察结果。

WorkspaceSeed的执行顺序固定为block/rng、raw依赖block、Entropy依赖rng、Package依赖raw、assembler依赖Package/raw，最后由assembler普通launch loader；这些seed不因此变成Foundation或用户可改DAG节点。SYSTEM默认服务图随后按D139准备持久sink、Identity/Credential、设备/UART/Terminal及交互前置；normal服务图由normal assembler在自己的作用域启动VFS/Environment和所需支持服务。SYSTEM图先可交付，再通过B的本机通道接入normal；两侧Audit与局部引用不合并。具体节点清单按D139指定的B/C/D/E/A消费者验收，不把默认服务图当作基础闭包。

登录入口是服务级节点，内部仍执行D128 typed流程：真实认证、exact admission、装配/namespace/env准备、detached session、普通StartCommit、ControllerReady后Terminal attach。D128安全顺序不由DAG重排。Terminal内由C/D交付的逻辑模块承载登录控制；它只能在normal支持Ready且SYSTEM/normal两侧Audit均满足后发布真实交互门。不新增login daemon，loader不处理secret。失败结束当前attempt并沿原owner清理；shell退出建立新attempt，不等同重新运行整个启动图。

## Failure and Recovery

| 情形 | 已选行为 | owner边界 |
|---|---|---|
| Foundation PM/MM/Audit失效 | 依各自基础root合同停止/恢复 | 本地PM、kernel、HiveBase |
| seed或普通服务失败 | 标记该服务及依赖不可用，停止受影响依赖，留诊断并等待显式恢复 | loader编排；assembler/PM执行生命周期；各服务/D90回收 |
| 配置非法、越权或依赖图无效 | 不启动该图的副作用；不自动换用last-usable | loader报告，assembler保留当前/旧可用配置事实 |
| loader自身退出 | 依赖其编排的图进入失败/停止路径；无自动重启循环 | assembler密封BoundToLauncher=loader，本地PM停止其子树，固定seed不属子树；BP3实现观察接口 |
| 配置/last-usable持久提交结果未知 | 查询原operation；不换ID重发，不丢弃既有可用工件引用 | 对应assembler与原raw/Package owner |
| 显式恢复 | 使用受权选择，在下一次启动重新校验当前工件/权限；不回滚用户数据 | assembler或受信host provisioning |

loader不得修改Identity admission事实、代签Audit durability、直接释放他者资源或执行ResetCommit。停止图不机械逆转启动图；raw/block和通道需活到原owner消费完所需收据。

## Verification Boundary

每个BP切片要求明确输入版本、变更文件、输出接口/事实、提交与失败恢复、测试向量和下游消费者。Host codec通过不证明ELF、guest或持久重启；实际预算必须由真实工件核算。M1验收由D111和C6同链证据判定，不由OSReady或单图Ready代签。
