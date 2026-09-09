# Identity创建日志 v1

依据[身份事务与首用户](../../architecture/system-services/identity-and-credentials.md#2257-首个用户与安全熵)。
本格式承载创建流程的预留、提交与放弃事实，和[UserRecord v1](identity-user-record-v1.0.md)共同
用于C4恢复输入。当前已实现严格codec、相邻链接/UserRecord绑定、完整创建链内部一致性检查
及原raw Head CAS中断corpus；初始membership完整wire与创建绑定已接入。来源/权限、凭据
验证与运行入口仍待接线，C4不因此创建用户。

## 一个Head与两个不同的事实

Identity独占原raw domain 2，只有一个Identity Journal Head Ref。其key为
BLAKE3(`ScriptOS Identity Journal Head v1\0`)，Ref仍按原store/domain/key寻址，value为
日志对象的原raw ObjectId。对象ID复用raw域，不另造Identity hash身份。原ObjectPut、claim、
RefCAS与两次Flush路径不变，raw-store不解释Identity业务。后续用户变更和membership事务
沿同一Identity提交链扩展，不能另设相互独立的可见Head；本v1仅定义创建，未知操作拒绝。

Head指向Prepare时只证明ID预留与本操作的固定输入。其UserRecord虽采用Active/revision 1
的最终编码，却还不是已提交用户。只有Head CAS纳入Created日志项时，该项才成为
UserCreatedFact，同时发布UserRecord与可选初始membership，并消费首用户bootstrap资格。
没有独立User索引CAS、membership激活CAS或permit消费CAS建立第二个可见点。
Created对象自身durable、含有合法非零凭据tuple、甚至获得claim，都不能代替Head提交。
初始membership也不能反向包含该Created对象的hash；其原授权来源/operation先固定，是否已
提交由同一Head可达事实决定，避免UserCreatedFact与membership互相引用形成内容哈希环。

M1单writer、最多一个未终结Prepare；完整历史及其UserRecord/membership闭包保留claim，
Aborted预留与未引用候选也不在本窗口回收。RAM的用户/名字/操作查询表只能是恢复缓存，
不能形成另一权威。后续GC另开窗口，不在容量不足时删除旧历史或把未扫描部分当不存在。

## 创建顺序

1. 先验证当前kernel Receive、操作权限和当前授权输入。Bootstrap还须trusted local seat、
   同代有效permit、CryptoReady、Identity无已提交用户/创建fact，以及Credential无冲突
   Prepared/Active；Managed须真实已认证UserManage权。磁盘caller投影和operation token不授权。
2. 在已完整恢复的Head上checked分配`reserved_user_id = previous high water + 1`；初值为0。
   构建原UserRecord和可选membership候选并ObjectPut/保留claim，随后以exact旧Head及原raw
   Ref sequence CAS到Prepare。此CAS才持久预留ID；此前候选里的数字不得向外签发为主体，
   也不得交给Credential建立凭据。首个预留值1是分配器起点，不是默认用户或固定登录身份。
3. 已有Prepare后，通过当前获授权Credential endpoint准备该UserId和同一creation操作的
   凭据。Identity不读取domain 3、salt或verifier，只接受经过来源检查的`CredentialId +
   CredentialGeneration`。此tuple固定一个不可变verifier版本，不能在同一generation重新
   绑定用户/创建操作/参数/salt/verifier；Credential自身持久协议必须验证这些关联。
4. 重新核对当前提交权限、exact候选、同一credential preparation，以及可选membership的
   exact User主体/WorkspaceGeneration/权利与permit绑定。全部原Identity对象及claims已
   durable后，写Created对象，再以exact Prepare Head/Ref sequence CAS纳入Created。
   这是唯一创建提交点。Credential随后观察同一UserCreatedFact激活已有准备版本。
5. 提交前放弃时，以同一Prepare输入写Aborted并CAS Head。已预留ID永久烧掉，不能回绕或
   复用。Credential根据这个Aborted事实撤销其Prepared；在其完成对应恢复前，新的首用户
   请求仍受“仅同一操作可复用Prepared”的空库条件限制。不能为了清理而修改Identity提交。
6. 提交后丢回复、取消或Credential暂未激活，返回/恢复同一个Created事实并补原finalization；
   不撤销Head、不重新开放bootstrap、不分配另一个用户。旧generation的运行handle均不恢复。

Identity恢复不等待Credential；它先重建Pending/Created/Aborted等持久事实并提供窄查询。
Credential再通过同代Identity来源确认自己的Prepared应激活、撤销或保持未终结，不反向
修改Identity。控制面Ready不代表新enrollment/admission已开放，也不产生双向启动等待。
恢复后的新请求仍须当前权限；过期permit只能按原候选重新授权或放弃，不能换workspace后
继续使用同一个Prepare。缺少实际凭据或membership合同的实现不得提前返回业务提交成功。

## Wire

固定176 bytes，全部整数little-endian，reserved为零，无尾部填充。phase取
1 Prepare、2 Created、3 Aborted；kind取1 Bootstrap、2 Managed，其余值拒绝。

| offset | bytes | 含义 |
| --- | --- | --- |
| 0 | 8 | ASCII `SOSICJ01` |
| 8 | 2 | revision = 1 |
| 10 | 2 | bytes = 176 |
| 12 | 1 | phase |
| 13 | 1 | creation kind |
| 14 | 2 | reserved = 0 |
| 16 | 8 | 非零journal sequence |
| 24 | 8 | 非零reserved UserId，同时是此创建时点的分配高水位 |
| 32 | 32 | previous日志原raw ObjectId；仅sequence 1为零 |
| 64 | 32 | 非零原store id |
| 96 | 32 | 非零原UserRecord raw ObjectId |
| 128 | 32 | 可选初始membership原raw ObjectId，零表示无初始membership |
| 160 | 8 | CredentialId，只有Created时非零 |
| 168 | 8 | CredentialGeneration，只有Created时非零 |

UserRecord必须是exact预留ID、IdentityRevision 1、State Active；Bootstrap的历史创建来源
为原BootRoot/BootServiceSet，Managed为原User/Assembler。原UserRecord已包含创建来源及
creation token，因此日志不再重复一份caller/token。Prepare与Terminal保持相同kind、预留
ID、UserRecord和membership引用；Created才填写非零凭据tuple，Prepare/Aborted两字段为零。

sequence是此日志的连续ordinal，不是raw Ref sequence、原anchor generation或child operation
ID。首项必须Bootstrap Prepare，sequence/reserved ID均为1。Prepare为奇数，Terminal为
偶数；Prepare必须留得出下一个terminal ordinal，因此MAX序号Prepare拒绝。每项链接必须
精确匹配前项的raw hash、store和checked加一sequence；下一Prepare的预留ID也必须在前一
Terminal高水位上checked加一，不能因Aborted而回收编号。数值耗尽时不接受新的预留。

membership非零时必须进一步读取完整原记录并验证引用/权限；摘要不代替完整schema。
临时§144的[Membership v1](identity-membership-v1.0.md)已经接入HistoryEntry：完整raw hash、
direct User、epoch 1、Prepared和原创建来源/token必须匹配；None仅与零引用成对。
同一Prepared bytes随Created Head共同生效，目标workspace与rights仍需独立许可核验。
Created中的Credential tuple也必须经独立当前Endpoint核对UserId、creation操作和准备状态。
字段/原始UserRecord/历史链检查均不执行当前许可与Credential来源核验。

## 完整恢复与重试约束

恢复从已验证store/domain的实际Head Ref开始，沿原raw ObjectId/claim读到genesis；不能扫描
对象后挑最大sequence，也不能把孤立Created或未被Head纳入的UserRecord当作账户。缺失、
坏bytes/claim/链接、预算不足或未明I/O都失败，不得输出store-empty或新授权。

完整历史还必须检查操作唯一性、名字唯一性、已提交用户及never-reuse高水位。Bootstrap
Prepare只允许在此前没有任何Created时出现；紧邻检查能拒绝Created后的Bootstrap，但仅看
最后一项Aborted不能证明更早没有成功创建。Managed的原创建User必须能关联到当时的已提交
主体与被接受操作，不能只因为其数字较小就当作真实用户。

临时§143的`check_history`已实现完整v1创建链内部检查。调用方先按自己的读预算取得实际
Head及全部原journal/UserRecord bytes，`HistoryEntry::parse`逐项核对其exact绑定，再按
oldest-to-newest顺序交给检查器。检查器独立比对expected store与Head raw ID，要求始于
sequence 1并逐项检查原hash链接/递增sequence和ID；尾部不匹配、缺genesis、带Head却无
记录、预算不足或以None掩盖非空输入均失败。它不自己读盘，不允许把读取失败传成Head None。

在每个Prepare处，检查同namespace/token未在此前Prepare使用、当前名字未被此前Created
占用、Bootstrap之前没有Created，以及Managed创建者确实出现在更早的Created中。只有
Aborted或Prepare提到的UserId不够。Aborted未发布的名字可以重用，预留ID依旧不能重用。
在每个Created处，还拒绝与其他已创建用户共用同一CredentialId/Generation。不同已创建
User拥有各自Managed token namespace；进程槽或workspace incarnation变化不产生新namespace。

检查器无分配，复用调用方持有的不可变记录；按显式max_records预算作二次遍历，没有新增
用户/名字/token持久索引。HistorySummary只报告latest与created_users。结果为零不签发
bootstrap权限：原store/domain/claims/current authority、历史创建授权及外部引用仍需各自
业务检查。v1没有账户变更事件，因此这些名字/主体检查只覆盖创建链，不能推广为完整账户
生命周期恢复。新增变更操作前必须一起更新恢复规则，不能跳过未知事件。

持久重试namespace为本Identity store内的`Bootstrap`或`Managed(UserId)`，再加原UserRecord
的32-byte creation token。它们只定位历史操作；调用者仍需当前权限。新代trusted bootstrap
入口只有经当前permit对同一候选重新授权后才能继续旧Pending，复用原UserRecord而不重写
历史origin。Managed重试不以临时process slot/workspace incarnation重新分配操作身份。
同一namespace/token不得换候选；Aborted后的新尝试须新token。找不到旧RAM状态、旧raw回执
已被覆盖或扫描预算用尽，都不能作为token未使用的证明。

Head不存在也只是一项raw观察；必须结合已知machine provisioning来源、正确store/domain、
完整恢复和Prepared凭据情况判断初始化条件。损坏/丢失store走显式recovery，不能静默新建
身份域。C4保持无用户，首用户及真实凭据交互、membership/admission在C5闭合。
