# Identity recovery interface v1

本接口供C4控制面查询Identity已恢复的创建历史。只提供`DescribeRecovery`和
`ResolveCreation`，不创建用户、激活membership、认证凭据或签发admission。
语义沿[Identity/Credential](../../architecture/system-services/identity-and-credentials.md)，
持久事实沿[唯一创建Head](../storage-formats/identity-creation-journal-v1.0.md)。
shared持有wire和内容关联检查，system-services持有只读resolver核心。assembler
DescribeRecovery 客户端已用独立 expected_store 重绑成功 header，不调用
ResolveCreation。assembler 六槽 consumer Entry 已固定 Identity client 槽，
Native 从 StartupData v2 assembler selector 取得独立 expected_store，获取三个 Ordinary
窗口（catalog 两页、Identity/raw 各一页），先调用本接口，再恢复 Head、重新核对当前
Package receipt/catalog 并持久化准备输入，成功后才 Ready。assembler 离线 producer
已用真实 Native ELF 绑定该 client 槽与 Identity
owner 页。domain 4 raw 是独立 client 槽，不借用本接口。Identity Native raw
页与 Package 相同：linker NOLOAD FileSiz=0 / MemSiz=4KiB。
machine selector 已交付；正式 Identity Entry、MM/raw 窗口、Ready/Receive 及 C4 十一根无用户
出口已有独立证据。原 C4 guest 只覆盖空库控制面与重启/故障回收，不代签非空创建历史或 C5 登录。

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

临时§150将这部分业务检查接入system-services公开查询入口：CallerPolicy只保存自身
ProcessSelf的本代BootContext及唯一machine projection选定的Credential/assembler角色。
零角色、两种caller角色相同或与provider自身角色相同都拒绝构造。每次查询先检查原
Receive envelope形状、直接来源、BootRoot/BootServiceSet、本代BootGeneration/issuer
及SYSTEM workspace，再按角色限制operation；Credential可调用两项，assembler只可
DescribeRecovery，其它主体拒绝。未鉴权的历史查询函数已收为内部函数。

这里复用原BootServiceSet强制所有root共享同一SYSTEM WorkspaceId/Generation且role
唯一的约束。Process/Endpoint存活、exact initial Endpoint、package instance和当前
workspace generation由原StartCommit/Receive保证，不从historical created_by猜，也不
新增由caller自报的expected epoch。篡改一个非零EndpointEpoch/ProcessSlot后仍结构合法
的host合成envelope不能作为运行调用：该Rust检查器没有重新认证任意bytes的能力。
runtime须从实际初始provider handle的本次Receive取得envelope，并核验deadline与bulk；
CallerPolicy自身也不能跨provider重启复用。其role输入不能从来访请求反推。

不合法policy属于服务初始化错误；不授权请求返回NotAuthorized且不查业务、不写output。
结构损坏保持Protocol错误；已授权caller的合法请求才可能得到History错误或NotFound。
runtime仍须沿原Reply/terminal路径返回无body状态，完成已接收Buffer的原custody收尾。

Identity只从自身domain 2的实际Head及完整claimed journal/UserRecord/membership恢复。
Credential仅从domain 3读取自己的记录，通过本接口取得其中identity_event对应原bytes。
双方的独立store预期来自本代受信raw绑定及实际session核验，不从响应自报值取得expected。
Identity先完成独立恢复并Ready；Credential随后查询，不让Identity回调Credential形成
启动环。空库Ready不能建默认用户，也不能把控制面Ready当CryptoReady。

## Buffer与回复

Describe需要104-byte窗口，Resolve固定预留880-byte最大窗口，实际返回长度可更短。
attachment使用原Handle `Borrow`、RW rights、同call absolute deadline，depth/reserved/
operation_budget_ceiling为1（一次DescribeLocalWindow消费）；bulk授权另由原MM/profile绑定`WriteTransferred`、Ordinary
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

## C4 Entry/Ready与初始预算

EntryContractId为16 bytes `SOS.IDN.BOOT.v1!`，grant policy revision 1；复用原Native
入口和NoEnvironment启动数据，不新增初始表解析器。初始generation为原固定fresh值，
槽位如下；来源root/Endpoint/resource key由唯一machine projection绑定。

| slot | 类型/用途 | rights | 必要operation |
| --- | --- | --- | --- |
| 0 | ProcessSelf | SnapshotControlBuffer、DescribeBootContext | 同左 |
| 1 | Identity provider Endpoint | Receive、WaitReceive | 本接口两项 |
| 2 | BootMonotonic Clock | ReadNow | Now |
| 3 | raw client Endpoint | Invoke | DescribeSession、ReadObjectRange、ReadRef |
| 4 | MM client Endpoint | Invoke | AcquireBulkBufferWindow |

`ENDPOINT_RIGHT_INVOKE`本身不编码operation子集。上表列出最小业务调用权限；机器表
绑定完整接口policy，服务在Receive后、查业务数据前以当前caller核对允许的operation。
尤其assembler调用Identity ResolveCreation、Identity调用raw mutation或MM其它operation
必须被各provider拒绝。Identity核心已完成该检查；临时§151也已在raw实际Receive循环
接入caller/operation到domain的联合检查。原RawStoreBootDomainBinding增加非空、严格
升序且只含已知operation的集合，绑定角色和domain仍各自唯一。Ready中的domain policy
revision升为2，逐项绑定role、domain、operation数量及原u32编号；不改变raw磁盘或IPC格式。
历史C3绑定为空；Identity三项只读集合已在host测试中逐项验证，C4四domain绑定与
十一根同代接入。临时§152的C3切片已接MM实际Receive的operation gate：provider与kernel
adapter读取同一shared七根表，使用导入registry中的root index选择操作集合；不从
请求提供的角色或index选表，原Ready v5绑定完整操作表。当前C4十一根表/Ready v7已将
Identity的AcquireBulk权限与正式MM profile/页同代接入。
实际Receive须从原初始Endpoint取得envelope，不新增Native handle mask，也不把静态数组
当作实际来源验证。

Identity Endpoint queue为2，每origin最多1个outstanding。两项均为Own/Start、一次
operation、0 inline、恰1或5个descriptor word、一个Borrow RW Buffer，无委托；统一
`ReturnOnAnyTerminal`，失败body无效。最大call期限250,000,000,000 ticks，CPU预留500,000
ticks；resident新增预留0（bulk页已由MM预留），I/O bytes按104/880，queue预留1，
per-origin budget等于单call预留。完整两条原InvocationPolicyRuleProfile参与Ready摘要。

Receive等待窗口100,000,000,000 ticks，raw单次请求窗口100,000,000,000 ticks；
启动请求沿原最多4次
尝试，每次仍受Boot/Clock绝对期限约束。tick到时间的换算由machine Clock决定，不能把
这些整数当跨机器毫秒。raw读取使用profile key 1的一页Ordinary、WriteTransferred、RW
Buffer，单次bulk operation预算1，owner deadline window为u64::MAX/2；实际有限deadline
仍须checked计算。raw回复继续原ReturnOnAnyTerminal，不使用秘密class例外。

初始恢复容量为64个创建journal事件，每条最多176+456+144=776 bytes，原bytes最多
49,664 bytes；借用view/索引和调用暂存另行计入真实ELF/内存预算。事件包含Prepare和
terminal，不能用“64个活跃用户”替代计数。source读取前须按此上限截住获取，核心也将
外部local budget与64取较小值。第65条合法事件仍报Incomplete，不截断、不删除历史、
不把耗尽当缺席；扩大容量应更新同一artifact/Ready预算，不改变持久格式或复用UserId。

临时§153的RecoveredHistory已负责有界获取：接收实际ReadRef的Result，从捕获的Head
逆向读取journal及其UserRecord/可选membership，逐项检查请求ObjectId、原schema/hash与
store，最后按旧到新顺序执行完整history检查。读取前应用local budget与64的较小值；
Head序号已经超过预算时，只读该journal就拒绝，不继续读取其引用。缺失对象、短读、超长
或ReadRef失败都不能转换成空库。回溯成功且完整检查通过后才发布可查询的恢复状态。

原bytes保存在固定root-local存储中，不用堆或新增持久索引；49,664 bytes之外还需各条
有效长度、状态及临时借用view的实际预算。重试先撤销旧恢复状态，失败后不能查询旧Head，
也不返回NotFound。只读服务仍在查询前检查caller，输出沿原精确观察格式。
当前reader的source adapter必须读取同一受信raw session中本domain的完整claimed对象；
其它domain推进raw anchor不要求新增全局snapshot，捕获的Head及对象hash固定逻辑历史。
host磁盘corpus已消费该路径；正式Native raw IPC、MM窗口与Identity入口已有受限C4接线。

Ready仅在本代初始来源与raw session核验、完整Head历史恢复、固定有界缓冲区及provider
循环准备完成后发布。摘要域为`ScriptOS Identity Recovery ReadyContract v2\0`，绑定
Entry/grant、五handle/rights/interface、必要operation、完整canonical invocation rules、
queue/deadline/history/bulk和原响应/记录布局。runtime实际Head/count不写进静态摘要。
root角色、dependency indices、machine grant identity和raw domain映射由原整代profile
绑定，不能重复作为可变package identity输入。摘要匹配本身不证明上述Ready前动作完成。

## 验收与剩余接线

原双domain页镜像corpus已调用system-services resolver，再由Credential消费序列化响应：
四次Credential Head CAS的64个中断快照和实际RecoverOpen保持原结论；合法但孤立的
Identity Created返回NotFound，Credential恢复拒绝。另有wire及核心正反测试覆盖空库、
原最新/历史事件、membership、独立store/event绑定、缺前缀/尾部与输出原子性。
临时§149已固定上述Identity启动合同，并测试完整64-event边界及第65条拒绝。
临时§150的原恢复corpus也已改走当前caller检查入口，并覆盖不授权请求在坏历史/短output
之前拒绝。上述host测试不执行实际Endpoint或MM；正式root/producer、Receive、raw四domain
绑定、MM profile/固定页与C4无用户出口已有另层证据。原guest只验空库和故障闭包，不能由
host或该出口推出非空账户、首用户enrollment、当前账户变更、认证/admission或普通应用已完成。
