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
原staging/StartCommit，不新增持久self对象名或通过BootRoot借权。此项尚未实现。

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
