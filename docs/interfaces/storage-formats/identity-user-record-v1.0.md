# Identity UserRecord v1

依据[D117–D120](../../decisions/D117-identity-and-credentials.md)和
[身份服务 §2.25.2](../../architecture/system-services/identity-and-credentials.md#2252-用户记录与名字投影)，
此格式保存一个用户的不可变修订。只有Identity domain持有的完整提交与恢复事实才使记录成为
权威；解析成功不证明用户存在、账户已激活、调用者获授权或可签发admission。

## 原身份与创建来源

UserId沿用原ExecutionContext/ReceivedCallerIdentity和PrincipalRef::User的非零u64表示，
不拆出可复用slot，不引入另一套uid或持久句柄。它代表完整稳定身份；IdentityRevision只表示
该身份的记录修订，改名、禁用和tombstone均不改变UserId。分配器的持久高水位与never-reuse
恢复检查仍由后续Identity head/journal闭合，单条record无法证明一个编号从未用过。

CreatedByFact在record中保存原kernel Receive `origin`的56-byte `ReceivedCallerIdentity`投影和非零
32-byte creation operation token，二者在后续修订中不变。调用者可以是原User/Assembler，
或原BootRoot/BootServiceSet；current_sender、委派链、具体创建权、bootstrap permit、seat、CryptoReady与store-empty
条件必须由当时的服务操作校验。结构上合法的BootRoot不等于它有创建用户的权限。
此token是持久重试身份，不是kernel OperationId selector，也不是可用于认证的bearer。

UserCreatedFact是Identity创建事务的提交事实。它可以引用准备完成的UserRecord；record不会
反向引用该commit fact的ObjectId，从而避免内容哈希环。创建来源的历史进程槽、代际、issuer
等只保留原事实，不恢复旧handle，不作为当前Receive或当前授权使用。后续变更操作者属于
对应变更journal，不能覆盖原创建来源。[创建日志 v1](identity-creation-journal-v1.0.md)已定义
Prepare/Created/Aborted与唯一Head提交；完整业务恢复仍待5.1/5.4接线。

## 布局

全部整数little-endian，无隐式padding，未知版本/状态和非零reserved拒绝。最大456 bytes，
等于136-byte header、64-byte LoginName和256-byte DisplayName，可放入原raw单对象。

| offset | bytes | 含义 |
| --- | --- | --- |
| 0 | 8 | ASCII `SOSUSR01` |
| 8 | 2 | wire revision = 1 |
| 10 | 2 | header bytes = 136 |
| 12 | 4 | exact total bytes |
| 16 | 8 | 非零UserId |
| 24 | 8 | 非零IdentityRevision |
| 32 | 56 | 原ReceivedCallerIdentity canonical bytes，含其原reserved规则 |
| 88 | 32 | 非零creation operation token |
| 120 | 1 | State：1 Draft、2 Active、3 Disabled、4 Tombstoned |
| 121 | 7 | reserved = 0 |
| 128 | 2 | LoginName UTF-8 byte length |
| 130 | 2 | DisplayName UTF-8 byte length，0表示None |
| 132 | 4 | reserved = 0 |
| 136 | 变长 | LoginName完整UTF-8，紧随可选DisplayName完整UTF-8，无终止零或尾部填充 |

LoginName为1..64 bytes、非`.`/`..`、不含v1固定control/分隔码点或斜杠/反斜杠；名字按
完整UTF-8字节精确比较，不做case folding或隐式Unicode归一化。不同拼写不会自动合并账户。
机器域中的唯一性由完整Identity索引检查，不能通过单条record检查代替。DisplayName仅为
展示文字：None编码为零长度，Some必须1..256 bytes且不含v1 control，可含空格；
Some空串拒绝，避免同一语义出现两种编码。DisplayName不参与查找、对象owner或权限判断。

v1的control固定为U+0000..001F、U+007F..009F；额外login分隔码点固定为U+0020、00A0、
1680、2000..200A、2028、2029、202F、205F、3000。实现直接检查这些码点，不随编译器
Unicode property table升级改变旧record的合法性。这是wire的精确规则，不额外做显示相似性合并。

## 修订检查与恢复边界

`check_successor`只检查已经独立确定相邻关系的两个record：UserId与原创建来源不变，
IdentityRevision必须checked加一，不能跳号、回退或回绕。Draft可保持Draft或转Active；
Active可保持Active、转Disabled或Tombstoned；Disabled可保持Disabled、转Active或Tombstoned。
同状态修订支持受控名字/展示变更。Tombstoned为终态，没有下一修订；原ID与数据owner保留。
相同record的重试不是新修订，必须由原operation journal作exact replay判断。

这些规则不建立历史链、不决定哪个revision已提交，也不检查创建/变更权限。单独读到Active
不能宣布可登录；单独未查到UserRecord不能宣布store-empty。后续恢复必须核对原raw domain、
claims、head与创建commit/journal，检查完整引用、名字唯一性、高水位及Prepared事务，而不是
从扫描到的对象中挑最大revision。Credential/membership各自的记录和引用合同继续5.1。

C4 headless机器保持无用户；本格式不产生默认root用户、密码、credential或membership。
SYSTEM BootRoot身份不转成UserId。C5仍须完成trusted local enrollment与原store-empty CAS，
已有账户的恢复也不重新签发旧认证会话。
