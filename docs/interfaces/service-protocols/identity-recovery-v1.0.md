# Identity recovery interface v1

本接口供C4控制面查询Identity已恢复的创建历史。只提供`DescribeRecovery`和
`ResolveCreation`，不创建用户、激活membership、认证凭据或签发admission。
语义沿[Identity/Credential](../../architecture/system-services/identity-and-credentials.md)，
持久事实沿[唯一创建Head](../storage-formats/identity-creation-journal-v1.0.md)。
shared持有wire和内容关联检查，system-services持有只读resolver核心；target Entry/Ready、
initial grants与bulk adapter仍在OpenSpec 5.1/5.4/5.6接线，尚无本接口的运行证据。

## 调用与来源

InterfaceId为`[0x534f534944454e54, 1]`，InterfaceRevision为1，OperationSetId为
`0x534f534944450001`。两项都使用直接Start，要求reply，拒绝delegation与
`origin != current_sender`；接口编号没有内核业务权限含义。

| OperationId | 操作 | inline words | descriptor words | attachment |
| --- | --- | --- | --- | --- |
| 1 | DescribeRecovery | 0 | buffer_offset | 一个Buffer |
| 2 | ResolveCreation | 0 | buffer_offset、event的四个LE u64 | 一个Buffer |

event是原176-byte creation journal的非零raw ObjectId，不接受UserId、store/domain、
caller、物理地址或任意raw对象类型。其32 bytes顺序保持原摘要，按连续8 bytes转LE u64。
未知operation、revision、额外inline/descriptor/attachment、无效Buffer和offset加窗口
长度溢出都拒绝；所有unused words/handles保持原Receive ABI的零/INVALID约束。

机器合同只向同代Credential与bootstrap assembler授予本接口所需Endpoint invoke：
Credential需要两项，assembler只需要DescribeRecovery。Receive adapter在任何业务查询前
检查当前InitialHandleTable/Endpoint绑定、BootRoot/BootServiceSet、BootGeneration、
issuer revision、SYSTEM WorkspaceId/Generation和operation授权。不能仅凭解码成功或
payload中的历史created_by放行普通User或其它root。provider接收/等待权与client invoke
权分开，沿原机器profile一次生成；这里不新增role→permission的内核业务表。

Identity只从自身domain 2的实际Head及完整claimed journal/UserRecord/membership恢复。
Credential仅从domain 3读取自己的记录，通过本接口取得其中identity_event对应原bytes。
双方的独立store预期来自本代受信raw绑定及实际session核验，不从响应自报值取得expected。
Identity先完成独立恢复并Ready；Credential随后查询，不让Identity回调Credential形成
启动环。空库Ready不能建默认用户，也不能把控制面Ready当CryptoReady。

## Buffer与回复

Describe需要104-byte窗口，Resolve固定预留880-byte最大窗口，实际返回长度可更短。
attachment使用原Handle `Borrow`、RW rights、同call absolute deadline，depth/reserved/
operation_budget_ceiling为0；bulk授权另由原MM/profile绑定`WriteTransferred`、Ordinary
class与一次operation。Identity返回的是受访问控制的身份metadata，不包含秘密verifier。
本接口最大结果能放入一页既有IPC Buffer，不引入长作用域ReadBorrowed cache。

adapter必须在查询前验证完整request范围、Buffer view/class、当前来源及deadline；将
output切到已验证offset，再调用核心。Reply/cancel/超时/双方死亡必须完成原bulk terminal
与D90清理，不能靠复制函数返回成功代替custody证明。失败回复无有效body；使用成功body前
必须核对transport和delivery成功、provider status、实际返回长度与Buffer终结状态。

所有回复无attachment，inline固定`[written_bytes, 0]`。状态编号如下：

| status | 含义 | written_bytes |
| --- | --- | --- |
| 0 Success | 完整查询响应 | Describe恰104；Resolve为417..880，body进一步严格解析 |
| 1 InvalidRequest | 请求不合法 | 0 |
| 2 NotAuthorized | 当前调用无权 | 0 |
| 3 NotFound | 完整实际Head历史没有该event，只用于Resolve | 0 |
| 4 ResourceExhausted | 当前有界资源不足 | 0 |
| 5 Unavailable | 服务无法完成查询 | 0 |

kernel先行决定的cancel、deadline、queue full等沿原transport status。读失败、坏引用、
缺失历史或预算耗尽绝不能变成NotFound；发现恢复历史不完整时核心返回History错误，
启动adapter须拒绝Ready，运行adapter停止使用该恢复状态。调用者也不能将NotFound解释为
Identity Aborted、凭据可重分配或删除许可；恢复所必需的事件缺失意味着恢复失败。

## 响应body

所有整数LE。固定104-byte header后，Resolve依次附原creation journal、UserRecord和
可选membership全文；Describe没有尾部。没有新持久对象或第二个Head。

| offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 8 | `SOSIRO01` |
| 8 | 2 | wire revision 1 |
| 10 | 2 | header bytes 104 |
| 12 | 4 | exact total bytes，无尾随 |
| 16 | 32 | Identity store ID，非零 |
| 48 | 32 | 本次观察的实际Head raw ID；全零仅表示已验证Head缺席 |
| 80 | 8 | Head journal sequence；0当且仅当Head缺席，不是raw Ref sequence |
| 88 | 8 | 完整创建历史中Created数量，不是当前已认证或Active用户数 |
| 96 | 4 | UserRecord bytes；Describe为0，Resolve为原record完整长度 |
| 100 | 4 | membership bytes；0或144，Describe为0 |
| 104 | 176 | 仅Resolve：原creation journal |
| 280 | variable | 仅Resolve：原UserRecord及可选原membership |

Resolve最大104+176+456+144=880 bytes。复用原HistoryEntry解析和hash/语义关联，核对
requested event、独立expected store、原UserRecord与membership。事件sequence不得超过
本次Head sequence；二者sequence相等当且仅当event raw ID等于Head。Created事件需要
非零Created计数，计数不能超过sequence/2。Describe的空Head只对应sequence/count 0。

提供方核心先以独立store/Head验证完整历史和预算，再从该历史精确查event；不能扫描孤立
claimed对象作为fallback。查询期间由adapter固定这份不可变历史，防止拼接不同Head视图。
创建链保留原历史，因此较早的Prepare/Created/Aborted都可查，返回较早事件时仍附本次
观察Head，不把请求强制改成“只查最新事件”。

这些bytes不是可离线转交的来源证明。消费者必须经本代已授权provider的本次Invocation
取得结果；复制head/hash不会获得权限，也不证明事件仍属于当前服务的Head。跨次响应
不能拼成账户当前状态；未来账户修改/撤销仍需扩同一Identity提交链及对应协议。

## 验收与剩余接线

原双domain页镜像corpus已调用system-services resolver，再由Credential消费序列化响应：
四次Credential Head CAS的64个中断快照和实际RecoverOpen保持原结论；合法但孤立的
Identity Created返回NotFound，Credential恢复拒绝。另有wire及核心正反测试覆盖空库、
原最新/历史事件、membership、独立store/event绑定、缺前缀/尾部与输出原子性。
host测试没有实际Endpoint或MM；机器queue/CPU/deadline定量预算、初始槽及Entry/Ready
digest仍随四root合同联合固定，不能由本codec常量或测试Buffer句柄代签5.1完成。
