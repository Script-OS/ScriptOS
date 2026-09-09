# Identity WorkspaceMembershipRevision v1

依据[身份与成员关系](../../architecture/system-services/identity-and-credentials.md#2255-workspace-成员关系独立于-workspace-snapshot)。
本记录属于Identity独占raw domain 2，不进入workspace snapshot，也不持有HiveBase资源账本。
shared严格codec检查完整bytes；创建链同时检查初始membership的精确引用。解析成功不代表
当前授权、workspace存在或成员关系已生效。Group只保留schema形状，M1不激活group-derived授权。

## Canonical wire

固定144 bytes，整数little-endian，所有保留字节为零，拒绝截断、尾随及未知tag/rights。
PrincipalRef复用shared已有的`assembly_data_grant::PrincipalRef`，不复制第二套主体类型。

| offset | bytes | 内容 |
| --- | --- | --- |
| 0 | 8 | ASCII `SOSWMR01` |
| 8 | 2 | wire revision 1 |
| 10 | 2 | exact bytes 144 |
| 12 | 1 | Prepared=1、Active=2、Suspended=3、Revoked=4 |
| 13 | 1 | PrincipalRef tag：User=1、Group=2 |
| 14 | 1 | admission rights |
| 15 | 1 | membership-control rights |
| 16 | 1 | workspace-management rights |
| 17 | 7 | MBZ |
| 24 | 8 | 非零WorkspaceId |
| 32 | 4 | 非零WorkspaceGeneration，复用原ABI u32宽度 |
| 36 | 4 | MBZ |
| 40 | 8 | 非零UserId或GroupId，按tag解释 |
| 48 | 8 | 非零MembershipEpoch |
| 56 | 56 | 原ReceivedCallerIdentity canonical origin，完整复用原tag/代际/MBZ检查 |
| 112 | 32 | 非零持久operation token |

GrantedByFact以内联origin与operation保存，不能拿落盘投影冒充当前Receive来源。target
WorkspaceGeneration独立于origin所在workspace，不要求二者相等；从A管理B不产生继承权。
记录不反向引用将来提交它的UserCreatedFact或WorkspaceCreatedFact，避免内容哈希环。
encode完整预检后才写入，错误不改变output，成功保留144 bytes之外的尾部。

## 按接口分开的权限

三个字段各自解释，不合成全局权限bitset，也不与kernel operation/handle rights互转。

| 字段 | v1 bit | 语义 |
| --- | --- | --- |
| admission | 0 / Enter | 可以请求Identity评估进入这个exact workspace；仍需当前账户、会话和epoch |
| membership-control | 0 / Inspect | 读取这个workspace的成员关系信息 |
| membership-control | 1 / Manage | 请求管理这个workspace的成员关系；不绕过授权范围/委托上限 |
| workspace-management | 0 / Manage | 请求管理这个workspace的生命周期；仍经原permit和HiveBase机械核验 |

已知掩码依次为1、3、1，至少一个字段非零；各字段可单独授予，不隐式包含Enter或其它管理权。
workspace管理不授予任意创建新workspace、读取用户data/safe或直接释放资源的权利。
Suspended/Revoked保留原权限描述便于历史核验，但状态本身关闭派生；不能以非零rights重新授权。
本格式不定义UserManage等机器级管理grant，也不预建未使用的通用权限注册表。

## 初始创建绑定与恢复

[创建日志](identity-creation-journal-v1.0.md)的非零initial_membership必须提供完整原记录。
`HistoryEntry::parse`先限长解析，再核对原raw ObjectId，要求subject为同一新UserId、
MembershipEpoch=1、State=Prepared、GrantedBy origin和operation与原UserRecord创建来源/token
完全一致。零引用只能配None；非零引用缺bytes、零引用附带bytes或Group均不能通过创建绑定。

Prepare/Created/Aborted引用同一份Prepared bytes。Created纳入唯一Head后，初始成员关系才
与用户一起生效；不再为它写Active记录或另做一次membership CAS。单独看Prepared记录不能
判断有效，孤立Created对象、未提交Prepare或Aborted也不能产生admission。原raw对象及claims
必须全部恢复核验，检查器不从某个摘要或扫描到的对象自行选择当前成员关系。

当前授权路径还必须用独立许可核对exact目标WorkspaceGeneration、完整rights、候选digest
和当前可用性；不能从记录自报的target/rights构造expected。初始normal workspace只来自
machine已允许的目标，C4不因此建用户或成员；可信首用户入口仍在C5。

本轮只实现记录格式及用户创建时的初始绑定。普通成员变更、epoch递增/撤销恢复，以及用户
创建新workspace时依赖HiveBase WorkspaceCreatedFact的事务继续原设计，不能由当前codec
或创建链代替，也不能在账户/成员变更接入前跳过未知日志事件。
