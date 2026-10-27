# Credential security profile v1

本规格按临时§145的推荐决策固定M1密码验证参数；语义权威为
[Identity/Credential](../../architecture/system-services/identity-and-credentials.md)。
C4实现记录与恢复输入，C5才接可信采集、KDF、认证会话及admission。这里的定量选择不是
已有target运行证据，不把控制面Ready写成CryptoReady。

## 密码verifier与输入

采用[RFC 9106 §4](https://www.rfc-editor.org/rfc/rfc9106.html#section-4)的第二推荐配置：
Argon2id、version 0x13、memory 65536 KiB、passes 3、lanes 4、salt 16 bytes、tag 32 bytes。
本profile只接受这组exact参数，不自动降配，也不从磁盘参数任意申请更多内存。格式版本和
CredentialGeneration共同记录变化；新profile须显式升级，不能原地改同代verifier。
Argon2的可选secret K和associated data X均为空；不添加未设计设备密钥来源的pepper。
4 lanes是算法参数，允许在单worker顺序执行，不能改p=1来适配单核。

新salt必须来自当前CryptoReady的原RandomFill，完整16 bytes，不使用时钟或UserId派生。
不同新版本重抽salt，服务检查与该凭据前一版本不重复；格式层不把某个合法输出（含全零）
当作随机性证明或特殊哨兵。verifier比较使用constant-time原语；salt/verifier不进入Debug、
日志、错误或Identity查询结果，也不提供对外导出接口。

密码为完整UTF-8输入，最大1024 bytes；enroll/rotate至少15个Unicode scalar value。
不截断、trim、case-fold或自动归一化，不添加字符类别组合规则。exact UTF-8解释固定于本
profile，可信输入界面需保持同样的字节输入。长度检查在KDF前有界完成；新密码还需通过
由受信machine输入提供的常见/泄漏密码blocklist全文检查，不能联网发送密码或凭据摘要。
输入上限对verify同样适用；外部失败仍保持统一形态。长度与重试上界参考
[NIST SP 800-63B-4 §3.1.1/§3.2.2](https://pages.nist.gov/800-63-4/sp800-63b.html)，不据此宣称整机NIST符合性。

## 资源与秘密生命周期

M1同时最多一个KDF，不额外排队保存秘密；忙碌统一返回有界Busy，外层按真实origin计费。
64MiB工作区通过原MM分配且必须为SystemSecret，连同输入、派生tag、verifier记录缓冲区
保持NoDump/NoClone/ScrubOnRelease；不能放到内核栈、普通DataGrant或可dump日志对象。
包含secret的原raw hash校验也会产生临时算法状态；Credential运行栈/暂存页必须一并分类与
擦除，不能只标输入Buffer而忽略函数局部数据。
资源不足直接失败，不降为Ordinary或缩小m。KDF依赖与实现选型在C5接线时用RFC向量及
完整资源/取消/擦除路径验证，不能仅以本记录codec通过宣称密码验证已实现。

输入仅由原typed sensitive Buffer通过一次调用作用域交给Credential。所有成功、失败、
超时、取消和D90退出路径都归还并scrub；不得保留用户VA或明文副本。raw持久记录只进
Credential独占domain 3，含秘密的put/read暂存沿同一class检查。当前不承诺磁盘离线保密
或anti-rollback，设备根密钥与可信恢复介质保持独立设计门。

## 尝试窗口与会话边界

每个凭据版本持久保存连续失败计数，最大100。第n次失败后退避
`min(2^(n-1), 30)`秒；前五次为1/2/4/8/16秒，其后30秒。计数不因等待时间经过而清零，
100次后进入Locked，禁止同一版本再verify或自动解锁；必须经独立获授权的重新绑定/轮换。
成功认证才允许清除本版本失败窗口；普通状态查询或服务重启不得清除。

窗口使用原BootMonotonic：ClockEpoch、last_attempt_ticks与not_before_ticks。秒到ticks
必须用当前已验证的clock频率checked换算；溢出、时钟回退或无可用clock均关闭verify。
同epoch服务重启保留原期限；不同epoch恢复时，对尚未Locked且失败数非零的版本保留计数，
在当前时钟重新施加该计数对应的完整退避并持久记录，再接受下一次尝试。Locked仍保持禁用，
不为跨epoch恢复自动解锁；旧ticks不跨epoch比较，也不从wall clock猜剩余时间。

实际verify必须在执行KDF前持久预扣一次尝试及退避窗口；取消、崩溃或结果未知按已计费失败
恢复，不能免费重试。预扣写入同一Credential提交链的AttemptPending事实，最终record计数
由结果或崩溃恢复完成；不能把第100次尚在执行的尝试提前写成Locked再放宽解锁规则。
正确结果在返回session前持久清除该次失败状态；未知持久效果停机。
已知账户窗口之外，还必须有持久的服务级尝试门并计费给真实origin，未知用户走同成本的
受限dummy验证路径和统一失败形态；不能用不存在UserId建立可无限扩张的记录或泄露用户名。
这部分尝试journal/全局门及dummy材料须在C5 verify上线前实现，单CredentialRecord不证明它们。

M1会话为原authority-local generational handle，最大1800秒硬期限，不滑动续期；敏感控制
所需freshness上限300秒，assurance仅LocalPassword（单因素，无MFA声明）。所有使用还需
exact UserId/credential generation/authentication epoch、当前Endpoint/Machine/ClockEpoch与
目标许可。服务代际或clock代际变化使旧session失效；会话不上盘，不是可复制bearer token。
会话slot/operation/attachment与完整Entry/Ready的定量编码继续5.1，不能从这些时长推导句柄。


## C4恢复入口与秘密页

C4使用`SOS.CRD.BOOT.v1!`入口，只完成原enrollment Head恢复；其ReadyContract为
`ScriptOS Credential Recovery ReadyContract v2\0`。这不是verify、CryptoReady或登录许可。
当前没有Credential provider Endpoint，也不持有未使用的Entropy client；原十一根
StartAfter的Entropy/Identity边保持，C5上线enrollment/rotation时另行修订完整操作合同。

五个初始槽固定为ProcessSelf 0、Clock 1、raw EndpointClient 2、MM EndpointClient 3、
Identity EndpointClient 4，初始generation 1，grant revision 1。ProcessSelf只需
SnapshotControlBuffer/DescribeBootContext，Clock只需ReadNow，三个client只有Invoke。
raw允许DescribeSession/ReadObjectRange/ReadRef，Identity允许DescribeRecovery/ResolveCreation，
MM只需AcquireBulkBufferWindow。原Invoke right没有operation子集，实际provider caller gate
必须按同一machine输入收窄这些操作；Ready摘要不能代替入口授权。

原MM profile key 1绑定Credential的一个4KiB SystemSecret RW/NX raw读取页，key 2绑定
独立的4KiB Ordinary Identity响应页。两者均为WriteTransferred，operation budget 1，
owner deadline window为u64::MAX/2，实际调用沿各自Endpoint的ReturnOnAnyTerminal规则。
两个key各用request ID 1/2获取，只有明确Pending可在同一ID/首次deadline内重试，最多4次。
错地址、错长度、相同Buffer handle或未知publication都失败。业务call和cleanup grace各有
独立的100,000,000,000-tick上限（§422/§438仿真缩放），grace只回收同一调用，
不重新执行业务；Ready后的idle sleep仍为1,000,000 ticks。

Ordinary Identity页在无outstanding invocation时也用于公开descriptor暂存：先编码原raw或
Identity描述符并复制到该页，SnapshotControlBuffer同步生成独立不可变对象后，不论成功失败
都立即清零原页；只有成功才继续Endpoint Start。不得从SystemSecret栈直接Snapshot。
响应仍须等typed terminal/Take/Close完成后才能读；未知归还状态直接D90，不再复用该页。
Ready v2额外绑定control staging所用profile key 2及原480-byte snapshot上限，实际mapping
仍来自ELF。该复用不新增control mapping，也不把verifier复制到Ordinary页。

固定恢复存储保留最多64条原记录，放在独立96KiB/24页ZeroedPrivate SystemSecret区域，
调用栈也必须SystemSecret。linker只预留零文件字节，入口原地构造有效Rust状态；禁止
把含secret的可写初始化image、普通.data/.bss或GOT当秘密载体。状态/raw页、Identity页
和栈的实际mapping index由原ELF producer识别，不能写死在shared Ready合同中。

任何source窗口都在typed terminal结果、Snapshot Close与Invocation Close完成后才读；
在不含trap的有限读取/hash/copy后清零整个已归还页。恢复核心错误同时清零本地历史。
非规范结果、取消收尾或Close失败没有成功的窗口归还证明，停止访问并进入原root失败/D90；
不能为了清零而重新读取可能已transfer的页。正常路径的本地zeroize与进程死亡的分类回收
是不同证据，二者都必须验收。

当前独立Native ELF、原plan/image、ExecutionContext、initial-handle工件、provenance和
machine profile输入已实现；正式Credential Entry、双MM窗口及其专用Secret/Ordinary联合准入、
raw domain 3只读恢复和十一根C4无用户出口已有独立证据。原C4 guest只证明空库启动、重启与
故障回收；host合成非空历史不代签真实非空secret guest、完整D90分类回收或下游raw I/O秘密
路径。C5仍须完成可信采集、KDF、持久尝试门、轮换、会话和用户admission；不得从Ready推出
CryptoReady或登录许可。证据层级见[本次合同同步](../../../openspec/changes/credential-recovery-contract-reconciliation/evidence/20261005-current-contract.md)。

## C5 D3 持久 attempt 最小提交片

原 Credential domain3 Head key 保留；原 enrollment journal hardcut 为 `SOSCEJ02`、
revision2、固定320 bytes，唯一 operation sum 为 Enrollment 或 Attempt。phase1/2/3
仍为 Prepared/Activated/Aborted；4/5/6/7 分别为 AttemptPending/AttemptFailed/
AttemptSucceeded/WindowRebased。不存在对旧160-byte记录的兼容读取或迁移承诺。
Attempt 内联原32-byte operation、真实 Receive origin、当前 ClockEpoch/ticks/可信频率、
预扣窗口与全局门期限；target 明确区分 NoAccount 和 exact CredentialRecord/Identity
creation 引用。NoAccount 不持久化假 CredentialRecord 或 UserId0，不按未知用户名扩表。

服务门取本 profile 第一次失败的退避间隔1秒作为最小全局KDF间隔，适用于所有 origin、
已知及未知账户。每次准入先在原Head持久记录真实origin及门期限；成功不退还服务门。
它复用原journal，不另建origin registry或Head。每凭据版本的指数退避及100次上限仍独立
生效；秒到ticks只接受已经独立验证的当前clock频率参数。当前 Clock::Now 只返回ticks/
epoch，频率只读观察尚未接线时不得启用Verify，不能把QEMU频率硬编码为权威。

AttemptPending 持久写入 prospective failure n 与退避、引用原未改动的Active版本，再允许
执行一次KDF。AttemptFailed或崩溃恢复提交原版本计数n，n=100时才转Locked；正确比较必须
先提交 AttemptSucceeded 及清空失败窗口的原版本，再消费认证结果。未结算Pending禁止
另一操作穿插提交；重启或重试遇到Pending按已计费失败完成原operation，不能再跑一次
KDF。相同operation的origin与exact候选不一致即拒绝；已结算重放不重扣、不重置窗口。
重放得到的持久结算事实不签发或恢复跨服务/clock代际的runtime session。

跨ClockEpoch先提交 WindowRebased：保留失败数，并在当前clock重施对应完整退避与服务门；
Locked不重施为可验证状态。NoAccount也必须重施原服务门。回退、溢出或频率不可用均关闭
验证；未知Raw CAS效果使本地History失效，原Head恢复前不得继续。

本片沿用64条完整原History上限；容量不足显式CapacityExceeded并禁止新KDF，不能丢弃
前缀伪造完整恢复。checkpoint/retention为原owner后续债务，不另建第二索引或持久Head。
固定dummy盐/verifier必须由真实CryptoReady Entropy与同profile Argon2生成，并由原journal
持久化；该材料初始化、实际dummy比较、Verify wire和session不由本attempt提交片代签。


### 固定 dummy 材料初始化与恢复

同一320-byte journal增加 phase8 DummyInitialized；它内联原operation、完整固定Argon2
profile、salt16和verifier32，不存在dummy UserId或CredentialRecord，不新增raw对象类型/Head。
初始化操作在调用Entropy或Identity前检查原全部operation冲突；同一Head只允许一条该事实。
恢复从原已校验Head获得材料，缺失时NoAccount禁止进入KDF。

真实Native初始化先以Cryptographic RandomFill获得16-byte一次性内部Argon2输入，再独立
获得16-byte salt；执行原m65536/t3/p4 Argon2id生成32-byte tag。内部输入与工作区在返回前
清零，只有盐/tag被写入原Secret journal。该内部随机输入不是用户UTF-8输入，亦不持久化。
生成/写object后若Head尚未提交，恢复确认缺失后允许重新生成；Head CAS结果未知必须先
失效本地History并恢复原Head，若已提交则复用材料，禁止第二次初始化。

NoAccount真实消费先提交原AttemptPending，再使用持久dummy盐完成一次相同profile Argon2
及constant-time tag比较；不论比较值均只提交AttemptFailed并保持统一失败。已结算重放不
免费重跑KDF。此实现仍不发布Verify wire/session，实际可信clock频率与后续consumer授权
由原主链接线。初始化/NoAccount业务的MM stream、Secret输入/stack、Raw暂存及D90路径
继续沿原owner，不得另建MM client或从普通页导出材料。

### D3 Native Verify 与单 seat SessionReference

Credential interface revision2 在原 provider7 上增加 VerifyLogin operation2；它复用原 Input
与 Move/Consume Secret Buffer，display 必须缺省，verify 不施加新密码的15字符或blocklist
规则。收到的可撤销映射先复制到原固定 Secret scratch 并擦源；后续 KDF 只借本地 owner。

Native consumer 先由 Identity 的窄认证解析器取得当前 exact login/Created/Active，再从原
Credential Head 选 exact credential/version。当前 Clock 的 ticks/epoch/frequency 驱动持久
AttemptPending；真实64MiB Argon2 比较后先持久结算，匹配才重新查询 Identity、NORMAL
与 Clock。当前来源变化或已结算 Success 重放均不签发。NoAccount 复用同一原 journal
持久 dummy，执行相同 profile 与 constant-time 比较、统一 Rejected，并受同一持久服务门
约束；只有首次初始化需要当前 CryptoReady 熵，已有 verifier 不新增熵前置条件。

Session1 interface id 为 `[0x534f53534553534e,1]`，唯一 READ_USE right 为1。实际 provider
Endpoint Mint 绑定当前活 issuer generation 和本 kernel HandleTable；Credential 原 runtime
仅保留一个 session slot、完整 ReceivedOrigin 和 issuer retained reference。替换先 Revoke、
Close；local key checked 递增，不复用。成功 Reply 以 DelegateExact 交出 depth0 child，
issuer 的 source depth1 retained reference 用于撤销。1800秒硬期限由真实频率 checked
换算，Kernel 仍核对实际 provider grant 上界，超限拒绝，不延长权柄。

Kernel 保护的 immutable public facts 固定10个u64（80B）：UserId、CredentialId、
CredentialGeneration、NORMAL WorkspaceId、`normalGen32 | ClockEpoch32<<32`、issued ticks、
expires ticks、`seatProcessSlot32 | seatProcessGeneration32<<32`、LocalPassword常量1、reserved0。
当前最小 authentication epoch 明确等同 CredentialGeneration；不伪造额外 epoch。Machine/
issuer 代际由真实本地 reference binding 承担。public seat word 仅为元数据；消费者比较
实际 Kernel Receive 的 exact Process。同一 live Process 的 StartFact/context 不变，完整
origin 仍保留在 Credential slot。敏感操作300秒 freshness 必须由消费端当前可信频率检查，
不从此 public scalar 推出授权。Identity admission/目标许可继续由实际消费端闭合，本片不
扩展 rotate、disable 或新增 Kernel 对象。
