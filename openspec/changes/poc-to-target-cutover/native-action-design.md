# Native Action 声明绑定已选择的部署

> 2026-09-09，4.2，临时 §112。按用户授权采用推荐方案。
> 当前实现持久声明的组合检查，不签发 ActionHandle、不执行 lookup 或 launch。
> D139 后本文的 `NativeAction`、`(workspace,User,name)` 与非零 User 检查只描述既有
> User-only host 组合。M1 普通 SYSTEM 服务（含 normal VM 内的 VFS/Environment）
> 由 [F1 2.1](../c5-native-application-launch/tasks.md) 与 BP1 共用的新持久 exact Action
> 合同覆盖；不能把旧 User digest、`user=0` 或 BootRoot 身份充当 SYSTEM 启动权。

## 一个声明只保存一次选型

`NativeAction` 保存 `name` 和当前组合内的 `instance` 引用。目标是原
`NativeDeploymentBindings` 中已经检查的 Native 部署，它已固定 workspace/User、
entry/executable、代码闭包、namespace、初始 CAP、ENV 和资源规则。Action 不再接收
另一份 entry/profile/subject 字段，也不能在执行失败后自行选择其它 variant。
需要另一个入口，就先显式装配那个入口对应的部署，再让 Action 引用它。

声明名就是这条 Action 的命令别名，不额外制造稳定 Action ID。多个名称可引用同一个
目标，一个部署也可以没有 Action；provider 能否被服务引用与是否公开为命令是两件事。
增加别名不创建 Process、Endpoint 或第二份资源 quota。M1 这里处理 Native 启动轨，
不把它定义为长期 Action 目标的封闭全集；D71 的直接 RPC 仍按原后置窗口设计。

## 名称域来自目标 subject

名称键取目标部署的 `(workspace,User,name)`。所以不同 User 或 workspace 可以各有
同名命令，同一域内一个名称只能有一个目标。目标的 User 在原 initial 检查中已经要求
非零，Action 不提供 `user=None`、SYSTEM 或 payload 自选 User 的入口。

`/bin` 的普通进程视图按 namespace 已绑定的 workspace/User 选择这个名称域，再叠加
既有 ActionView 的 AllAuthorized/Named 过滤及当前授权。它不根据当前有哪些目标存活
来挑一个 User，也不能把“不在本域”解释成搜索其它 User 的同名命令。
`Named` 里的名称不要求此刻都存在：namespace 固定可见性上限，新 lookup 沿同一个
assembler binding 读取当前 AssemblyHead。要求它永远恰覆盖某一版 Action 表会把动态
查找错误地冻结在启动版本；没有对应且获准的 Action 时沿 NotVisible 语义处理。

外层还必须把 `ActionView.assembler_deployment` 与该 workspace 的真实 assembler
binding、所解析的 Action 表及当前 head 联合核对；名字格式合法不证明它持有该表的
权威。当前 checker 没有执行此来源认证，也没有把任意字符串变成可见或可执行目录。
临时§117已补静态一致性：每个Namespace ActionView来源必须等于所属WorkspacePolicy
的assembler_deployment；该来源可在本Native检查窗口之外。联合窗口不改变各workspace
独立Head的边界，名字相等也不代替上述认证，详见[assembly身份设计](assembly-identity-design.md)。

这里区分名称域和授权：表里存在目标、具有相同 UserId 或能读 `/bin` 都不签发启动权。
ActionHandle 的真正签发/转交、调用者资格与 target LaunchAuthority 仍要消费当前
WorkspaceAdmission/来源 grant；StartCommit 的身份只来自 exact authority scope。
跨 User/跨 workspace 的控制不能仅凭一个名称或整数走这条普通查找路径，也不能把
声明理解为 setuid。实际授权协议尚待运行接线，不以这个 checker 的成功代签。

名称复用现有 ActionView 的单组件声明名规则：1..=64 UTF-8 bytes，拒绝空名、`.`、`..`、
斜杠、反斜杠和 ASCII 控制字符；大小写、UTF-8 原始 bytes 不自动折叠或归一化。
表必须按上述三元键严格排序，不替调用者排序，也不按输入 instance 序号排序。
目标引用越界、同域重名、乱序或非法名字使整组失败。

当前 host 组合最多 256 项 Action。这是装配检查窗口的显式容量，不是运行系统总数或
每个 User 的永久额度；也不与 namespace 的 64 项 Named 过滤上限混用。空 Action 表
合法，空 Native 组合只能配空 Action 表。声明引用只在本组合有效，持久 wire 后续须
映射为 canonical 部署引用，不能把输入序号当成 PackageInstanceId。

## 新 lookup 与已签发 Action

完整 Assembly 必须承诺全部 Action 名称/目标。Action 引用原部署，不能复制一份可能
漂移的 Content/Service/entry 选择。相关实例身份只承诺其部署与依赖选择，不把整张
Action 表纳入；新增不相关别名不能迫使现有实例重建。

新 lookup 在线性化点读取当前 AssemblyHead，随后签发的 ActionHandle 固定该版本和
完整目标。更新表不会改写旧 handle，也不会让旧 Action 在 launch 时重查新名称。
实际 argv、EnvView、caller source handles、deadline、运行 generation 和当前已用资源
都是本次 Launch 的输入/事实，不作为这份声明的持久字段。

## 本轮实现边界

直接在 `NativeDeploymentBindings::check` 增加必填 Action slice，现有调用明确传空表；
结果保留检查过的声明与原 capabilities，不新增外层 wrapper、查找缓存、digest 或
ActionHandle producer。所有静态检查完成后才返回结果，失败不修改原 capabilities。
完整 canonical wire/identity、旧 Action pin 的运行证明、当前来源授权、gateway 和
真实 StartCommit 继续推进，4.2 保持开放。
