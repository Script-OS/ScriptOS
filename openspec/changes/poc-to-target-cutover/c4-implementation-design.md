# C4：十一根无用户准备的实施窗口

> 临时§137，按用户已授权的推荐方向推进。4.1–4.4已验收，本文件完成4.5联合投影。
> 本窗口只准备机器控制面与包/装配输入。C5的用户admission、交互与普通执行仍须真实完成。

## 原设计门与当前事实

PKG-1的三个原设计门分别由4.1/4.2的ordinary requirements、完整manifest与身份corpus，
4.3的唯一machine provenance输入，以及4.4的发布格式/恢复语义闭合。具体证据仍由
[装配身份设计](assembly-identity-design.md#42静态设计门验收临时136)、
[machine provenance设计](machine-provenance-design.md)和
[发布设计](package-publication-design.md#44设计门验收与后续实施)持有，不再重复编码。

当前可运行证据仍是C3七根。唯一machine source在`machines/qemu-virt-m1-c3.rs`及其
生成的exact-seven profile；`shared::system_boot`持有Entry/Ready/initial-slot契约，
`c3_system_boot`、`c3_generation`完成真实root工件与signed bundle对账。BootBundle已有
变长表和16-root上限，十一根无需新增bundle格式。四个新root、catalog、Identity/Credential
持久恢复和assembler服务尚未实现；旧`sos-services` POC不算这些服务的正式接线。

## 一次投影的root与权限边界

D131七根前缀保持，D125四根按原顺序接在后面。RootRoleId只在本generation中解释。

| index / role | root | direct StartAfter | 业务owner与必要来源 |
| --- | --- | --- | --- |
| 0 / 1 | PM | — | 原生命周期监督；十个child permits由整代账本产生，PM不解析角色表 |
| 1 / 2 | SYSTEM MM | PM | 原BootMemoryHandoff/MemoryControl及system-memory服务 |
| 2 / 3 | Audit | MM | 原AuditStream与有界收集，不获取raw domain |
| 3 / 4 | block | Audit | 原exact Device/DMA与MM来源 |
| 4 / 5 | virtio-rng | Audit | 原exact Device/DMA与MM来源 |
| 5 / 6 | raw-store | block | 原block/MM；四个新root分别解析到独占domain |
| 6 / 7 | Entropy | virtio-rng | 原approved source/MM；Ready与CryptoReady仍分开 |
| 7 / 8 | Package Store | raw-store | domain 1、MM、唯一manifest绑定的当前provenance policy；包记录/索引/journal和catalog验证 |
| 8 / 9 | Identity | raw-store | domain 2、MM；User/membership持久记录与恢复，空库保持无用户 |
| 9 / 10 | Credential | Entropy、Identity | domain 3、MM、Identity与Entropy；凭据控制面恢复，不反向修改Identity |
| 10 / 11 | bootstrap assembler | Package、Identity | domain 4、MM、Package与Identity；消费catalog验证结果并准备唯一normal workspace的输入 |

所有新服务仍由ProcessSelf取得本代BootGeneration/role/SYSTEM workspace；业务Receive
使用kernel-authenticated origin/current sender、issuer与实际InitialHandleTable。表中的
来源是contract最小职责，不授权generic全部operation；exact rights/operation集合、bulk
mode、queue/调用预算、deadline、Entry/Ready digest在5.1从真实业务契约一起固定。
raw domain按`Package→1 / Identity→2 / Credential→3 / assembler→4`绑定，不能用role
直接转domain，也不能由payload带入。每个domain串行mutation，从实际anchor checked加一
取号；未明效果停机，下代先恢复语义事实再取号。原raw mount/COW/两次Flush路径保持唯一。

按每root四object和最后kernel pair的既有规则，十一根对应44个root objects与kernel
objects 44/45，共46个objects；image indices为3/7/11/15/19/23/27/31/35/39/43。
按每root升序列依赖，flattened表为`[0,1,2,2,3,4,5,5,6,8,7,8]`，共12条。这些是本次
投影的对账值，生产值必须由唯一profile派生，不在kernel另建角色、路由或root数量权威。

## Catalog与无用户装配准备

`BootstrapPackageCatalog`只携带exact PackageRevision及action seed/所需选择输入，
不携带capability、UserId、已激活AssemblyRevision或kernel运行名字。正常workspace
默认数量仍为一，SYSTEM不计入；C4准备其描述和候选输入，不通过假UserId或临时
WorkspaceAdmission运行当前要求非零User的NativeDeploymentBindings/普通StartCommit。
已有用户的持久记录也不等于本代已认证用户。

Catalog及其包内容必须来自原持久raw namespace，普通应用不得塞进BootBundle形成第二
executable source。离线provisioning也必须产生原raw可完整mount的对象、claims与索引，
不能直接填写private closure或把host文件存在当包已发布。其expected commitment及定位
输入由唯一machine provisioning source固定，Package不能从磁盘自报值取得expected；
5.1同时闭合selector交付、catalog完整wire与原root工件→manifest→kernel的无环构建顺序。
不把尚未固定的字段藏进opaque blob或给运行服务留环境变量开关。

临时§138已实现[catalog v1](../../../docs/interfaces/storage-formats/bootstrap-package-catalog-v1.0.md)：
32-byte外层、1..64条name/entry/executable action seed及原完整dependency forest；root i
对应action i，显式选择只供评估，不加入User或激活状态。host从真实checked Native图构建，
导入时先比独立commitment再重查原图与每个entry/code closure。临时§139/140已接原raw
provisioning及构建前完整定位绑定；向root交付machine输入和四root合同继续5.1。

Package从实际存储重查完整包record、对象、proof和当前trust，再给同代获授权assembler
提供绑定catalog commitment、exact revision集合和原发布事实的验证结果。它不授予启动。
assembler验证原结果来源、代际和内容，准备已确认的声明/依赖输入；缺包、错digest、
错revision或旧结果都失败。C5取得真实User/workspace admission后才完成用户绑定、
Assembly/namespace/Action、LoadPlan与启动授权，不能继承C4的handle或把准备结果当用户Head。

Identity和Credential各自恢复自己的domain；禁止合并库或复制对方的authority。空库没有
默认用户、密码、membership或credential。现有记录的严格schema、幂等恢复与相互引用
检查属于C4；enrollment/认证/admission/KDF运行与可信终端在C5接入。Credential Ready
只表示控制面恢复完成，不能宣称CryptoReady；新salt/凭据仍受原CryptoReady条件约束。
涉及秘密的record/暂存必须按既有MemorySecurityClass及精确bulk policy检查与擦除，
不能为通过C4直接降为Ordinary或新增全局secret豁免。不承诺新增at-rest confidentiality。

临时§161进一步固定存储中转：raw在domain语义确定前就会读取物理页，因此其读写窗口、
payload暂存与调用栈，以及block原两页DriverPrivateBounce和调用栈统一规划为SystemSecret。
公开control仍为Ordinary。Secret DMA仍默认拒绝，只允许受同一签名machine联合门批准的
exact SYSTEM block私有区；原pin/receipt重验及D90 quiesce/scrub不绕过。raw到block读写
均使用已有WriteTransferred/RW独占合同，Write的interface/Ready和原READ attachment须
随C4整代一致更新。业务domain授权及普通响应边界不变，不新增Secret-read接口或通用降级
API。§161完成block每次设备完成/reset后的payload擦除；§162接入其classified ELF工件、
Ready v3及boot/MM/live Device的原Secret DMA绑定。§163将block接口修订为v2、读写均为
WriteTransferred/RW，block/raw Ready分别更新为v4/v3；原OperationId与业务含义保留。
§164已接入raw read/write、transfer/mutation scratch与stack的Secret分类及原raw→block窄bulk门，
Ready v4绑定新class。Credential→raw Secret门、四domain/staging及完整服务栈核算继续5.2/5.6；
十一根一次接线与实际signed/QEMU验收要求不变。

2026-10-02 实证修订（raw-store WriteObjectChunk 附件权利＝custody-matched RW）：assembler
的 raw 窗口按上述 §161/§163 密封为 WriteTransferred/RW，bulk custody 门要求请求附件权利与
密封 share mode 精确相等，因此 WriteObjectChunk 的附件必须请求 Read|Write，并在四处同步：
shared 客户端编码器、machine buffer rule、kernel c4 导入 shape 与 provider 侧
required_buffer_rights 镜像（bind_buffer_window 精确相等校验）。业务写仍只读输入 chunk，
独占 custody 期间 provider 持有原 RW 映射——这是 §161 裁定（decision-review :7565-7570，
block Write 同案）的 raw-store 补全；四处任一残留 Read 即在该边界拒绝（OperationDenied 或
Provider(InvalidRequest)），无 Read 子集豁免。
依据：decision-review §433–§435；host 测试：bulk_custody_rejects_requested_rights_that_disagree_with_sealed_share_mode、raw_store_buffer_windows_bind_exact_request_range_and_observation、c4_machine_policy_keeps_write_read_write_and_scalar_no_bulk_contract。

临时§141已实现[Identity UserRecord v1](../../../docs/interfaces/storage-formats/identity-user-record-v1.0.md)
的shared严格codec和相邻修订检查，原创建来源内联Receive投影与持久token，避免与创建commit
fact互相引用。它不证明完整history、名字唯一性、never-reuse或当前授权；head/创建fact/journal、
membership/Credential记录及服务恢复继续5.1/5.4。凭据KDF/参数另有独立安全规格门，不能用
opaque verifier字段绕过，亦不能以本轮UserRecord测试声称Credential恢复完成。

临时§142已定义[Identity创建日志](../../../docs/interfaces/storage-formats/identity-creation-journal-v1.0.md)：
单Head串行Prepare/Created/Aborted，预留ID永不复用，Created Head CAS是首用户与可选初始
membership的共同提交点。codec/原UserRecord绑定及16个原raw Head CAS中断快照已覆盖；
完整历史/operation与名字唯一性、membership记录、Credential准备来源及运行服务仍待5.1/5.4。

临时§143已补创建链的完整内部检查：独立Head/store、完整genesis覆盖、全历史token/名字冲突、
此前Created主体、二次bootstrap和重复credential版本拒绝，原16个raw中断快照消费同一检查器。
结果仍非完整服务恢复；历史/当前授权、membership/Credential来源和后续账户变更继续接线。

临时§144已实现[Membership v1](../../../docs/interfaces/storage-formats/identity-membership-v1.0.md)：
144-byte记录按接口拆分rights，复用原PrincipalRef/origin，创建链要求完整原bytes与同一User、
epoch 1、Prepared、来源/token匹配。原raw中断corpus已实际写入并恢复初始membership，
与Created共用Head；独立permit/workspace授权、成员变更及Credential合同继续5.1/5.4。

临时§145已固定[Credential安全profile](../../../docs/interfaces/service-protocols/credential-security-v1.0.md)
及[256-byte记录](../../../docs/interfaces/storage-formats/credential-record-v1.0.md)，实现同verifier
版本不可变性、合法窗口/状态及原Identity创建关联。KDF执行仍在C5，Credential Head/journal、
当前resolver来源、secret raw/MM和四root合同继续5.1/5.4，不把codec当作Ready。

临时§146已接[Credential enrollment日志](../../../docs/interfaces/storage-formats/credential-enrollment-journal-v1.0.md)
的单Head、初始版本与完整内部历史检查；原双domain恢复corpus证明64个Credential Head
中断快照及孤立Identity Created拒绝。当前resolver来源、secret raw/MM/栈、尝试/轮换与
四root合同继续接线，host双domain读取仅为测试resolver，不是Credential跨domain授权。

临时§148已实现[Identity只读恢复接口](../../../docs/interfaces/service-protocols/identity-recovery-v1.0.md)：
DescribeRecovery与ResolveCreation从原完整Head历史返回原事件及UserRecord/可选membership，
shared持有strict IPC/body，system-services持有查询核心，原双domain corpus中的Credential
改为消费该响应。实际Endpoint来源、MM bulk、Entry/Ready与initial/资源预算继续5.1/5.4；
不由核心函数或host合成Buffer句柄声称四root已运行。

临时§149已固定Identity五槽Entry/Ready、完整两项invocation rule与有界资源；恢复核心
执行64-event初始工件上限，容量不足拒绝完整恢复而不截断。细节归上述接口规格。原
Invoke right没有每handle的operation子集，最小调用集合须由raw/MM/Identity各自当前
Receive caller gate执行，不能只把数组放进Ready摘要后声称权限已收窄；接线继续5.2/5.4。

临时§150已在Identity公开核心入口执行本代BootRoot/角色/operation检查，原恢复corpus
也走该入口；assembler只可Describe，Credential可两项，不授权时不查历史/不写output。
原内核StartCommit/Receive继续保证真实来源、当前Endpoint/Process与唯一SYSTEM世代，
host构造的envelope不能替代这些边界。实际服务Receive/MM、raw/MM业务gate仍待接线。

临时§151将raw原角色/domain绑定扩为显式operation集合，实际Receive在解码payload、
访问Buffer和dispatch之前联合授权；Ready绑定完整集合，domain policy revision为2。
Identity三项读取已验证，其它操作包括DescribeCapacity拒绝；C3仍为空绑定，四domain
只随整代加入。MM现有限制由kernel C3专用adapter承担，MM registry本身核对来源与profile，
尚无独立operation限制；5.2/5.6须从同一machine投影接入provider并替换旧特化，不能另
写一份Identity role常量或把通用registry扩成内核业务角色表。

临时§152已将MM当前operation限制归并到shared的C3合同表，kernel原角色分支与MM
实际Receive都消费该表；registry先核对当前caller，再按导入root index查操作，拒绝
不改变reservation或request high-water。Ready前核对import root数量/顺序/角色，摘要
v5绑定全部集合。没有改变当前七根的允许操作，也没有新增MM import字段。十一根替换
同一表与实际profile、handle、bulk以及剩余kernel adapter来源检查仍属5.2/5.6。

临时§153把Identity Head逆向获取与固定原bytes存储接入服务核心。ReadRef结果和每次
完整claimed对象读取错误保留，达到预算前截住获取；只有完整前缀与原history语义检查
通过才允许查询，失败重试撤销旧观察。原Credential双domain磁盘corpus已使用该读取器，
不再预先构造Identity历史数组；实际Native IPC/MM source与root入口仍属5.4。

临时§154/§155已连接Native raw恢复与独立Identity入口/ELF、MM获取和provider循环。
临时§156补齐独立Identity producer，真实ELF经过原image模板、四个boot对象、provenance和
machine五句柄/一页Ordinary bulk转换。移除多余Rust retain后保持ELF OSABI/ABIversion=0/0；
真实ELF测试使用测试provenance，整代roster准入与启动证据仍待5.6–5.8。
为打破“工件需要peer角色、完整profile又需要工件”的构建环，原shared层RoleId字面量
迁为同层唯一QEMU M1十一项身份输入，当前七根表只从中取前缀；Identity和后续完整
machine投影共用这份不依赖ELF的输入。没有另建Identity角色表、StartupData角色权威或
runtime兼容分支；真实generation仍由完整profile准入。Identity Ready v2加入本服务及
Credential/assembler的编译期角色绑定。其producer和MM专用页profile已在§156形成独立
工件输入；十一根完整接线仍未完成，工件生成不等于已启动或已发布Ready。

临时§157为Credential接入固定64条Head读取器，原enrollment checker消费实际获取的
Credential bytes与同一次Identity恢复观察；失败和重载清零全部owned槽。原双domain
64个raw快照改用此恢复器。当前只是Native可构建核心，实际Entry/Ready、secret raw/MM
窗口、调用栈和D90回收仍需随Credential root接线验证，不把库测试当作服务运行证据。

临时§158接入Credential consumer Entry/Ready、MM/raw/Identity双窗口调用及Native ELF。
原ELF producer已将96KiB状态区、raw页和栈标为SystemSecret，Identity响应页保持Ordinary；
C4不预建未使用的provider/Entropy client。完整root工件已由§159实现，§164/165接入raw/I/O
暂存分类及Credential→raw精确Secret联合门。Credential的Identity响应窗口保持Ordinary，
两个profile沿原WriteTransferred/RW，直接依赖仍为Entropy+Identity；raw由Identity的祖先
依赖先启动。boot与producer共用完整class/geometry检查，MM绑定对应raw/Identity provider。
当前ELF与host证明不能代替实际secret回收和十一根启动验收，四domain/staging继续5.2/5.6。

临时§159已补Credential完整离线producer和machine五槽/双bulk输入，原package、四boot对象
及provenance闭合；真实ELF使用测试provenance验证。通用合法但错误Secret/Ordinary分类或
额外可写mapping在Credential门拒绝。完整generation、provider caller/Secret授权与秘密
中转仍待5.2/5.6，不以离线工件代替启动与回收证据。

临时§160落实原控制快照禁止SystemSecret的逐页门，Credential以已持有的Ordinary Identity
页暂存公开descriptor，Snapshot结束清零后才Start；Ready v2绑定该用途，无新增页面。
审计同时确认现有raw/block/DMA中转含Ordinary秘密bytes，必须按5.2继续闭合，不能只把
Credential终点标Secret或仅擦除普通中转就声称端到端成立。

## 复用与回收门

所有新root使用现有BootWired、MM handoff、InitialHandleTable与同一production gate。
新root终止和未发布清理必须进入原D90/D130整代闭包，不另建服务专用回收或ReadyFailed
捷径。原C3运行adapter对caller/provider、槽数和bulk的特化只允许由同一新profile完整
替换；kernel验证已签发的接口/handle关系，不解释包、用户或assembler业务。

普通Package不可变页若首次形成长作用域跨AddressSpace只读借用，必须在该consumer
上线前完成D130：published剩余owner逐个核对当前view/PTE/attachment/class后才允许
RetainedShared；unpublished rollback只释放自身ReleasedBorrow，不能擦掉外部owner；
最后owner消失必须scrub/recycle。stale/revoked view、alias、并发退出和取消都要过原
prepared事务与真实consumer测试。5.2是这条接线门，不能用已有BootRoot只读页或host
构造的非零摘要代签。若5.1的首次consumer仅使用既有有界IPC Buffer，不提前扩出sealed
code cache；其原bulk/D90闭包仍必须完整验收。M1 sealed cache与完整GC保持原后置边界。

C4仍是有界headless准备test generation。Audit沿D131保持收集和终止预留；新服务的
累计调用、mount/provisioning与失败重试必须计入实际spool预算，不能覆盖或按full drop。
C5前durable audit checkpoint/self-accounting门保持独立，不给Audit加第五个C4 domain。
新root/缓冲区会增加resident与boot slot需求，按真实ELF和最坏路径重新测量并增加所需
容量。C4 Thread/idle实际为512KiB、runtime 496KiB+entry 16KiB；若完整调用链需要更多
空间，优先扩大栈并同步核对实际分配、ELF anchors、验证门及image/backing容量，不为守住
256KiB反复拆单帧或增加scratch。完整调用图证明和入口余量仍须保留。bootstrap 64KiB、
HS 128KiB是独立栈域，按各自真实路径核算，不借用Thread/idle容量抵账。

Native根采用128KiB栈：完整Package验证的实际ELF调用图上界116096 bytes（临时§342）。
Package使用原D122/MM请求流提供2MiB有界heap，完整对象逐包保留到共用Native验证结束；
allocator控制区仍在wired image，容量不足必须ReadyFailed。只有Package启用alloc/完整验证
feature及LTO构建；原PIE、零运行时重定位和全调用图门仍须通过。排序表的递归证明绑定已
审计源码，不能给新类型或更大表继承旧上限。上述成本已随临时§343的十一根 checked profile 整代重生并对账；signed raw、HS/kernel 重编与运行期 heap 准入仍待。

## 执行顺序与验收

当前唯一ActiveBatch切换为`C4-ELEVEN-ROOT-PREPARATION`，tasks §5为当前apply窗口。
5.1先固定四服务的最小wire/持久恢复输入与catalog/provisioning；然后接原raw四domain、
MM/bulk与首个D130 consumer，再实现Package、Identity/Credential与assembler实际服务。
工件可分模块构建和验证，但只有全部四新root、domain/staging、catalog、profile、内核
准入/回收和资源预算一起闭合后，才生成并运行新十一根test generation。

5.7须以同一signed input证明PM-first、十一根Ready、CryptoReady、raw Open→RecoverOpen、
Package catalog结果被assembler实际消费、空库仍无用户及默认唯一normal输入。5.8覆盖
坏包/签名/catalog、跨domain/旧代caller与Buffer拒绝、部分内容/取消、first-published/reply
loss、容量不足、每个实际持久点、四新root死亡/PM丢失及完整D90。服务只消费公开接口，
故障由外部harness或独立test generation注入，不把成功日志变成生产状态开关。

C4达到出口后才投影C5；user staging、enrollment、LaunchAuthority/StartCommit、Terminal/
ENV/VFS/Stream/shell及durable Audit均保留真实验收。正式默认boot对旧POC的一次整体cutover
仍按C7/M1执行；C4不保留C3/C4运行期兼容模式，也不因本设计门完成而声明长期任务VERIFIED。


## 离线provisioning接线（临时§139）

构建器只创建新的normal-namespace文件，完整验证catalog/Native inputs/当前policy后，
用原256KiB片段/4KiB索引页编码原objects和全部排序证明，形成完整PackageRecord。每个
PackageRevision只有一份确定record；同revision不同输入record在离线构建阶段拒绝，不能
由输入遍历顺序偷偷选择winner。catalog forest允许重复节点，但不重复写同一raw对象。

Package domain 1的对象及claims通过原ObjectPutNew建立，revision索引通过原expected-absent
RefCAS建立；所有引用都指向先写完的完整record及其保留子对象。离线构建不是一次服务Promote，
不伪造caller/token或空journal：尚无服务operation历史。首次服务Promote照常观察原索引winner
并从新的Prepare开始，不抹去这份预置发布事实。其它三个业务domain保持空库。

所有写入在原AtomicNewFile的未发布文件内，按原COW write set→transaction→sync→inactive
anchor→sync顺序写入；随后从实际reader重复完整mount（含object merge、claims、receipts和
physical write set），不调用promote_after_durable代替回读。host文件最终发布仅证明artifact
完成，不是运行Endpoint的持久回执。任何错误丢弃该临时artifact，不重用失败owner继续写。

原Close事务wire已经定义，但尚无可消费的Close authoring plan。离线填充先真实Open，再写
objects/refs，最终保留Open；第一次runtime attachment必须执行原RecoverOpen，unclean计数
包含这次离线会话。禁止改anchor或构造synthetic closure伪Closed。5.7须明确记录离线Open与
实际runtime RecoverOpen各自证据来源，并再验同盘重启；POWER/C5的真实Close门不因此关闭。

Catalog采用原raw对象直接定位，不额外建立可漂移的CatalogHead Ref。临时§140引入原shared
catalog模块内的typed `CatalogBinding`，将store id、原raw ObjectId、长度与独立commitment
在provisioning前一起固定。provisioner要求该输入并在创建文件前完成四项核对，实际文件
mount/RecoverOpen回读按观察到的store id和全文重复核对；不再事后返回raw ID补绑。
该类型可const构造，但不是新的wire、capability或可信来源证明，也未增加manifest字段。
后续Package按原domain句柄读取，assembler经Package接口消费结果；服务须独立接收expected，
不得从该次读盘数据派生。5.1的root输入交付、构建顺序接线与四root contracts仍待完成。
