# Ordinary MM 阶段规则与启动容量 review

## Finding

P2：持久联合候选的 `C4_MM_SYSTEM_MEMORY_INVOCATION_RULES` 增至22条，
但 `MAX_INVOCATION_POLICY_RULES_PER_SET` 仍为16。实际机器表的全部规则各自
规范、顺序正确，完整集合仍被原 canonical verifier 拒绝。真实
`c4_mm_initial_handle_policies` 选择该表，其 Endpoint profile 的
`is_well_formed()` 返回 false，阻断这份候选的启动输入验收。
这属于当前未交付候选的功能集成问题，不是已观察的 Guest 回归。

## Evidence

原始输入与执行保存在 `target/evidence/os-review-phase-dispatch-20261014/`。
测试直接 include 冻结的实际 `machines/qemu-virt-m1-c3.rs`，调用冻结 shared 的
原 encode/decode、canonical set checker 与机器 handle profile 构造函数：

- 首次按完整表应合法的断言执行失败，RC101，原日志保留。
- 诊断对照 RC0：22条逐条往返、全部相邻顺序及七phase子集通过；前16条通过，
  完整22条拒绝。确认是集合容量上限，不是 phase 编码或排序错误。
- 实际 initial handle Endpoint profile 对照 RC0，明确观察到22条表被选择、
  `MachineEndpointPolicyProfile::is_well_formed()` 为 false。

这些诊断测试断言缺陷存在，通过不代表修复。实际 kernel install、Native 和 Guest
不在本次执行范围。

## Impact and open work

原 `BootGenerationPolicyRegistry` 的 pooled 容量在
`boot_generation_ledger.rs` 中由 `sets * MAX_INVOCATION_POLICY_RULES_PER_SET`
计算。仅将单集合上限从16改32会使 pooled256连带增至512；扩大范围还会影响常驻
存储和初始化预算。[IPC 架构](../../../../docs/architecture/kernel/ipc.md) 定义当前
16 sets、256 pooled rules 为 kernel build profile，要求容量变更联合核验 BSS、
BootGeneration preflight 和资源预算。

应沿原3a闭合实际22条输入与单集合上限，核对全 roster 总量及原 pooled 容量，
避免无意翻倍或绕过 canonical 校验。是否扩大总池由实际需要决定，不能将
InterfaceContract 的逻辑 operation 数与 Endpoint phase 条目数混同。修复后重验
真实机器 profile、kernel 安装容量和同源 Native 预算；本项已同步 coding，保持开放。

## Capacity repair verification

`target/evidence/os-review-phase-capacity-fix-20261014/` 冻结733份输入，候选将
单set上限设为22，并保持原16sets/256 pooled。原完整22条应合法测试、实际MM
profile、真实 kernel `install_profile_set` 的22槽安装/幂等通过；21槽不足时拒绝且
状态不变。另在真实16sets/256池装入11组22条（242条）后，下一组拒绝，计数及
原11个seal重放均保持。11个现有root工厂返回的 Endpoint 超集共7组47条：MM22、
block4、rng1、raw10、identity2、package6、entropy2；这只证明当前输入容量。

shared 快照 SHA-256：
`84d4d4ab5859d93e5f1b89c32e3f0d80a1a29af5b436987d823d0e304057c4f2`；
ledger 快照 SHA-256：
`0c9d55d9bff78989a8c099d4704c8a55a3559c53d0839d87ae5f1da22f679a0f`。
新上限的有限Host修复验收通过，Native BSS/stack、整代输入及Guest仍未验收。

## Cross-service finding: Entropy Fill

同一冻结候选的全Endpoint检查出现新的 **P2功能阻断**。新增
`bulk_shape_is_well_formed` 将所有 budget0 Buffer Borrow 计为control，但既有
Entropy Fill 本来就是 budget0、READ|WRITE Borrow，终结方式为
`RestoreOnProviderReplyElseRevoke`。它因此失去应有的bulk计数，实际
`ENTROPY_RANDOM_ENDPOINT_POLICY` 被拒绝，真实 kernel `install_profile_set`
返回 `InvalidSet`（计数仍0/0）。原 HEAD codec 接受完全相同的 Fill canonical
bytes，排除了旧输入本就无效的解释。这是 ordinary 控制附件变更扩散到旧服务，
并非22条容量本身引起。

原全Endpoint期望通过的测试实际5 passed/1 failed（RC101），随后14项诊断通过
包含“确认Entropy被拒绝”的断言，不能当作所有服务恢复。更早default-feature
kernel E0405和review harness参数编译错误也保留；切c4后通过不证明default恢复。

coding 已收到发现，并在本轮冻结之后分离 ordinary phase 的附件形状与原phase0
计数。最新修复未混入本次证据。仍须验证旧Entropy Fill和全部现有服务、ordinary
Header/Chunk/SourceMove同时接受各自合法形状，并重验真实kernel安装与启动输入；
不能用修改旧Fill的业务参数来掩盖错误分类。

## Entropy and phase repair verification

`target/evidence/os-review-entropy-fix-20261014/result.json` 冻结734份输入且全程
不变。shared invocation policy SHA-256：
`5c6423d508d5113061907ebf06a16a00d89e260b0a77bda72c49b297a0f09ac5`。
修复保留旧 phase0 bulk 计数，并按 ordinary 精确 phase 校验附件形状。实际机器
7个 Endpoint、47条规则全部合法；原 Entropy Fill 的 phase0、READ|WRITE Borrow、
budget0、RestoreOnProviderReplyElseRevoke 语义不变，canonical 往返通过。

真实 default-feature kernel 库同时安装 Entropy2 与 MM22（2sets/24rules），
重复安装两组 seal 均保持。完整22条 MM 规则、七phase独立dispatch key、byte12
往返及七phase×256标签的形状矩阵通过。实际 feature tree 无 c4-memory-import，
先前 ObjectAccess E0405 编译问题已消失。

首轮5 passed/1 failed（RC101）源于 reviewer 旧预期：将 Header 的 phase1
改成 Chunk 的 phase2 而不改变附件形状，现在应拒绝。只修测试预期，冻结产品
未变；矩阵单跑1 passed，最终完整 harness 6 passed/0 failed。三份日志全保留，
最终日志 SHA-256：
`8a4aefd94e58f414bbfef5319cd4c042a95cdaea2ec6af465baf61fea327489f`。
未重复未变的256池容量测试。有限 Host 修复验收通过；Native BSS/stack、整代
启动输入、实际 IPC/Guest 与完整 ordinary 生命周期仍按原3a验收。

## Generated profile expansion: missing ordinary_phase

**P2：实际 profile emitter 遗漏新增字段。** `c3_profile::emit_rule` 未输出
`InvocationPolicyRule::ordinary_phase`。独立直接调用实际
`emit_boot_service_set_profile_source`，输入实际机器 manifest profile，成功生成
29条rule literal；输出中该字段为0个。随后用同冻结shared rlib实际编译，RC1，
29个E0063均为missing ordinary_phase。此复现不依赖旧MM fixture，故不能仅归为
golden未更新。须序列化每条规则实际phase，保留七phase非零值；全部补0虽可能
编译，却不能维持分派身份。修复后须编译生成源码并核原精确比较。

`target/evidence/os-review-packaging-triage-20261014/result.json` 保留738文件
冻结、原产物、rustc命令/失败和hash。emitter源SHA-256：
`2a53c5a1f8966cbfeacc3ea35f0f0d20ad77ea1426f63f9397008aed26f84d77`；
编译失败日志SHA-256：
`cdf1e8c5b99a1bf841f2787ac1c61a19f4c61a28720881cc969723214a1406fc`。
已同步coding，沿原3a规则/启动输入集成开放，不声称Native或Guest回归已执行。

同轮只读分诊coding的165 pass/33 fail/22 ignored原packaging日志：27项在旧
C3/C4 MM fixture准备处失败，未进入测试本体；2项为窗口/规则数量旧预期；
另外4项分别为emitter、source-selection固定身份、fixture签名者roster一致性、
固定package摘要。SYSTEM窗口断言在live已改，但无新全套通过结论。须恢复新
合同下原覆盖，不能放宽MM门来跑绿，也不能称27项为27个独立产品回归。最新
source fixture已更早因AbiRequirement失败，旧日志的后续摘要差异不代表当前
fixture可运行。详细原测试名单和逐项分类保存在result.json，未重复全套。

## Emitter repair verification

`target/evidence/os-review-emitter-fix-20261014/result.json` 固定739份输入，
实际emitter逐条输出rule.ordinary_phase。原机器profile的29条规则经生成源码、
rustc编译、实际执行及canonical重编码，8816字节与生成前输入全等。

另在原checked profile的MM根替换为实际C4 MM22 Endpoint，先通过原profile
构造校验，再生成43条总规则；生成Rust编译及执行均RC0，13072 canonical
bytes全等，phase1..7完整保留。该构造用于隔离序列化，不是新boot artifact的
实际批准或整代启动验收，也不只是给缺失字段全部补0。

emitter SHA-256：
`3a47f8b42276c76958ab227d35d90ca4dd458c8c8a6a5012674a11ecf6caa481`。
12项日志/源码/预期字节/实际runner哈希已独立核对，旧29个E0063日志不变。
字段遗漏在此有限Host范围验收通过；原packaging夹具迁移、完整producer、
Native预算与Guest仍开放，未重复Entropy或256池测试。

## Native18 fixture migration: full packaging lib recheck

新741输入冻结后的完整 `cargo +stable test --offline --locked -p packaging --lib`
首跑RC101：166 passed/32 failed/22 ignored/0 filtered；旧为165/33/22。
证据实际路径为 `target/evidence/os-review-packaging-triage-20261014/recheck-v2/`，
日志SHA-256：`c4a1dfb442c23c0fccd0a87865d751cabb645c4c4960023e540c383c4f25677d`。
冻结输入稳定，结束时4份非packaging候选文件漂移已记录。

只有assembler第三bulk窗口测试从失败转为通过。其修改同时核exact profile、
client slot、ReadBorrowed和RootImage mapping，并负测缺窗口、错mapping/mode，
没有仅改2→3计数掩盖合同。其余27项仍在旧MM fixture的InvalidPolicy提前失败，
不能认为其原generation/profile/producer测试意图已覆盖。

余5项分别为C4规则旧13行及operation=index+1假设、generated exact-byte oracle、
固定SourceSelection identity、raw fixture signer roster和package identity。
C4须按实际phase形状验证22行，而不是仅改长度。生成源码两边均含29个
ordinary_phase，唯一差异是字段与operation的换行/缩进；只替换该格式29处后
全文字节一致，详见generated-oracle-diff-facts.json。这不是emitter漏字段复发。

完整失败名与diff保留，已同步coding恢复相应覆盖及合法fixture identity闭包。
本次没有重跑独立emitter harness、Native或Guest，也没有放宽产品校验来迁就
旧fixture；原测试筛选范围与功能门保持。

## Packaging full lib recheck v3 and catalog scope

`target/evidence/os-review-packaging-triage-20261014/recheck-v3/result.json` 固定742
输入，一次原完整lib运行RC101：178 passed/20 failed/22 ignored/0 filtered。
日志SHA-256：`17c1cdf28ed798e21d9a41868d2b3e1db04b40522d1ff41f8ada30fef2c435ce`。
上轮32项失败中26项转绿；旧MM InvalidPolicy的27项前置阻断全部解除，23项通过，
另4项已进入原检查后因签名身份绑定或MM exact旧expected失败，没有删/ignore测试。

C4规则测试保留前13行，另逐项核7个op14 phase及op15/16的附件类型、transfer、
budget和terminal disposition，不是仅改13→22。原Shared reader实读两代catalog：
均268字节，consumer/consumer-alias两个Action，2 roots指node0，2 nodes及
node0 slot9→node1/export0/executable0边保持，只有package revision变化；未砍
Action或依赖图来通过producer。reader首次准备因多个shared rlib停止，随后选择
同次构建原库编译/执行RC0，原准备失败与reader工件保留。

剩余20项包括新增14项M1 fixture在建立合法输入时UnknownSigningKey，另C3
generation 3项身份/错误顺序、MM exact事实1项、generated oracle1项、package
identity1项。新的public builder roster未同步到这些fixtures，尚未到其目标业务
mutation检查，不当作14种业务回归或验收。MM exact实际(6,0x1ff)仍对旧(5,0xff)；
generated两边均29个phase，仍仅换行缩进差异。应恢复合法fixture闭包和exact
合同断言，而非放宽checker或去掉oracle。coding已获分类。

冻结运行稳定；结束9份candidate文件漂移含正在修复的packaging输入。以上结果
只属于该快照，不把旧失败称为实时源码状态。原producer全套、Native/Guest门
继续开放，未重跑独立emitter harness或Native。

## SYSTEM/NORMAL operation and window contract verification

`target/evidence/os-review-mm-normal-contract-20261014/result.json` 固定743输入，
4项原定向Host测试全部通过，无改expected或测试逻辑。Shared system_boot
SHA-256：`e7528b8944849cdc1c7120bc5605afc5336f7f4f7b596ed7805b8684a1e869e3`；
memory_service：`616812cf983144cbc3835510da05ac13cdf8f5d0b6b25cc725528402e53a1b1d`。

SYSTEM assembler operations为4–8及14–16，NORMAL仍4–8，memory client slot4。
历史C4 assembler仍4–8、Package4–13，不能混同M1 SYSTEM新增ordinary词表。
原测试核NORMAL Ready区别于SYSTEM/C3/C4，并覆盖role/ops/slot/workspace-kind
变化；原producer重新核SYSTEM/NORMAL profiles。SYSTEM-only两页ordinary窗口
使virtual/preserve/resident各+2；同ELF用于NORMAL或SYSTEM缺窗口均拒绝。

曾怀疑C4循环!fits_vocabulary(13)误断言每行含>13操作；实读方法并跑原测试后
撤回：其参数仅接受词表4和16，退休13一律false，空集亦然。未发现产品或测试
缺陷，不另立问题。结束Shared两文件只增加解释comments，实现未变，其他tests/
kernel漂移记录保留；本轮不代签完整packaging、Native或Guest。

## Packaging coverage restored in default and joint C4 configurations

`target/evidence/os-review-packaging-triage-20261014/recheck-v4/result.json` 固定743
输入，全程稳定且结束candidate drift=0。stable默认及nightly-2026-07-20配
`shared/c4-memory-import,scriptos-system-services/c4-memory-import`的原完整lib
各执行一次，均198 passed/0 failed/22 ignored/0 filtered、RC0。

默认日志SHA-256：`97ef6c28d4decc833ebe085dcd6d8917514645cc954213d03986d1fbde7b37f8`；
joint日志：`c30740635191d599d188c67b75201243acbfaad6bc920a56a79cf15ec9c074a1`。
旧20项全部转绿，220个测试名称和22个ignored名称集合完全不变，无删测或新ignore。
默认结果未外推joint，后者用同一冻结输入独立运行。先前178/20/22及更早失败保持。

恢复手段核为cfg(test)构造前选定测试manifest签名者、同步合法fixture identity
闭包；原typed manifest与原checker、负向及错误顺序断言保留。MM exact断言改为
当前6/0x1ff，C3对照3/0x3f仍在；Native18 package identity golden更新但plan与
artifact精确相等及负向控制保留。checked machine source在原完整测试中与emitter
输出逐字相等，没有通过放宽matcher或跳过断言取得绿灯。

本项闭合先前fixture迁移导致的packaging lib覆盖缺口。未执行22项明确ignored的
Native/环境测试，没有完整machine producer、Native代码/预算或Guest验收结论。
独立catalog/NORMAL/emitter已验证路径未重复跑；两个自有build清理，源与双日志保留。

## Third assembler MM window full-source approval mismatch and finite repair

`target/evidence/os-review-b-approval-source-20261014/result.json` 保留14份
B源/公开输入。B encoder 478a0502…的generic bulk arm明确排除MM interface，
B prepared SYSTEM assembler却有key3/mapping5/client4/2page ReadBorrowed。
这是必然的静态拒绝冲突，不单靠generic错误认定它是首个/唯一拒绝点。CLI
approval由实际root artifacts/kernel digests与epoch8/resident4096重建，并未
采用旧tracked manifest。B assemble argv sequence9；原nine_ready sequence1
后续接入须沿原owner传正确代号，这不是本次ApprovalMismatch原因。

live新增只针对SYSTEM Assembler第三窗口的typed arm，旧generic MM排除保持。
`target/evidence/os-review-assembler-third-approval-20261014/recheck-v2/result.json`
冻结1960源/88项B实际Native输入，capture/frozen/live/native-end均零漂移。原
定向environment ignored测试被显式执行，32MiB Host栈、stable/offline/locked，
default及joint C4各1pass/0fail/0ignore，220filtered；同代SYSTEM9/NORMAL4
ELF经原artifact builders→原leaf helper，三窗口正控/六种漂移拒绝，以及NORMAL
双窗口正控/第三窗口拒绝通过。canonical struct Eq和role分支提供deadline、
非Assembler与SYSTEM旧两窗口静态控制，这些未另执行；不造大harness。

初始coding check仅编译，actual.log为0tests/221filtered；actual-executed及
独立首次执行RC101，在NORMAL旧generated profile fixture比较assert失败。
原SYSTEM正/六负控是panic前执行前缀，不签整个测试通过。随后primary改用
实际NORMAL artifact builder，去掉if-let可静默跳过，按新freeze复验成功；未
改产品比较器或期望。原失败和source diff保留，自有1195298088B cache清理。

这是actual-ELF/profile helper有限门；placeholder kernel shape与test signer不
代表完整source批准、新producer/Native当前或Guest。新packaging全库另报告
143/55/23（新增Native环境测试单跑记录明确），覆盖恢复沿原3a保持开放，不能
用此定向绿灯替代原全库断言或删除/ignore原失败。

## Resident16 fixture migration and production manifest caller regression

`target/evidence/os-review-packaging-resident16-fixture-triage-20261014/result.json`
独立分类143/55/23失败：55项均在generated policy equality处panic，但不能
称它们都未执行业务断言；例如46对象检查在publication前已执行一部分断言。
保留原失败日志b9b4e341…、原51源及当前51源；原220测试全部保留、8项明确
改名historical，没有原测试新增ignore。新增2项分别是actual ELF环境测试
（额外ignored）及production mismatch测试，迁移后总数222。

原assembly/raw-image/manifest构造校验正文保持，SYSTEM Assembler第三窗口
是另行登记的真实生产批准改动。default historical首轮198/1/23，原55失败中
54项恢复；剩余consumer_catalog_drift仍调用生产manifest，live已改为历史
helper但未由该首轮证明修复。C4首轮留存快照尚无最终test result。另发现P2：
原memory整体Eq拆成workspace/四reserve及roots.len后，遗漏11根role/order/
virtual/preserve/resident逐项Eq；ROOT_MEMORY_LIMITS未改变，须恢复原范围。
不据测试身份保留宣称每个原断言均保持，也不把历史夹具当当前生产成功。

`target/evidence/os-review-resident16-manifest-callers-20261014/result.json`
发现P1（候选接纳前）：非cfg(test)公共manifest使用tracked C4 resident3584
对比当前独立policy4096，equality gate必然panic。冻结1960源、原stable/
offline/locked、32MiB Host栈执行nonignored原integration
`actual_native_attestations_consume_the_checked_policy_epoch_and_roster`，
编译成功、执行RC101，0pass/1fail/1filtered，panic在machine:2633；尚未进入
测试自身policy/roster断言。这是packaging --lib之外的原覆盖，未声称后续
provenance验证结果。日志SHA93ee7260…，源冻结/live零漂移。

当前build guide仍支持的build-c3-*实为C4十一根，raw-image CLI/publisher及
formal HS/kernel进入同一公共manifest；静态路径证实它们在先前builder成功
后会受此gate阻断，未另外执行完整CLI/Native/Guest。旧exact-seven helper
也有同入口，但已无当前生产caller且旧十一根比较本来不相容，不冒称新破坏
了可用七根工具。新M1 producer及其生成manifest消费者走独立new_m1路径，
不由这个失败判定其source或Guest结果。C3物理4MiB/1024未被判定失效。

新lib测试catch_unwind生产manifest并期待exact panic，不能证明当前公共
入口继续可用。保持原equality强度，先闭合当前支持范围及其实际生成输入，
再验原公共入口；若正式退役历史路径，须同步产品入口/文档/spec/test归属，
不能仅搬动夹具或放宽校验。review已通知coding并沿原3a登记，两配置全库、
public integration及完整producer/Native/HS/stack/Guest仍各自验收。
父agent核2043个留存hash全匹配，回执位于
`target/evidence/os-review-resume-20261014/resident16-fixture-manifest-parent-check.json`；
只清理此次自有871393915B Host cache，保留失败、源与命令回执。

## Policy separation repair and actual C kernel semantic rejection

`os-review-resident16-manifest-callers-20261014/recheck-v2/result.json` 独立冻结
1960源，以原stable/offline/locked/32MiB Host栈执行原machine_provenance
整目标，2pass/0fail/0ignore、RC0。两方法及期望与原RC101冻结逐字相同。
恢复public manifest整体equality和原正控，historical helper/private explicit-
manifest writer/expect-panic测试全部撤回；whole memory Eq包含11根role及
全部三维limit。仅后续observer Python漂移单列，相关Rust输入无漂移。

`os-review-resident16-policy-separation-20261014/result.json` 冻结581源，核旧
C4为4096/3584/3584，M1专用4096/3584/4096显式用于CLI machine-input、两侧
root/prepare/kernel emitter/topology/final manifest及actual ELF第三窗测试。
原五个迁移文件与v4逐字恢复，原220测试名字/ignore均恢复；新增actual ELF
ignored及M1配额隔离正控各一项。coding的default/C4 lib各199/0/23，只作为
各自Host日志；旧M1环境helpers仍继承legacy quota，不代签实际C部署。
物理16MiB/4096 slots、C3 4MiB/1024、独立VM leaf4096/table240、四reserve512
与各root1024保持；没有放宽原semantic+transport联合比较器。

C原producer generation10已完成source组装RC0（source10912000B，digest32B，
manifest258249B），13roots、两kernel及HS等20calls均RC0。原自动Native栈门
因PATH缺rg失败，无completed.json；另一次原Native13栈门RC0不能改写自动
失败或补签完整producer/Guest。C686源与下述Host冻结的投影零差异，39项
C公开绑定一致；后续live Rust变化分开记录，不据此称新kernel已过Native。

`os-review-source-caller-c-20261014/result.json` 以C实际opaque source、manifest/
原digest及独立generation10输入，在1958源/89 C输入冻结上执行原9项caller
Host，原32MiB不变。初次错误filter是0tests/1381filtered，保留且不计PASS；
核准原production_runtime::source_factory::tests::caller后真正RC101，0pass/
9fail/1372filtered。全部在nine_ready的verify_boot_root_plans返回
BulkBufferWindowPolicyDenied{root_index:8}，未到各auth/七phase测试体。

SYSTEM实际第三窗key3/mapping5/client4/2page/ReadBorrowed绑定MM；原kernel
ordinary bulk helper仍排除MM，且root matcher无相应Assembler专用分支。
生产prepare_verified_boot_generation_source_into调用同一门，因此是启动功能
阻断。独立同源诊断的NORMAL root3也失败，原因不同：两个peer窗key1→
mapping3/slot2/2page、key2→mapping4/slot3/1page，均WriteTransferred，其原
intent为M1SystemEndpointClient、source_root_index=u32::MAX；旧helper仅收
EndpointClient。其余notMM/Invoke/depth0/shape成立，本地MM slot4实际存在。
按两侧typed profile补齐，不能通用放开MM/peer类型或删除窗口以通过。

`os-review-resident16-actual-transport-20261014/result.json` 保留两侧原语义
拒绝；未伪造已认证blueprint。原RootImagePlanView逐13计划/image校验后的
辅助初始Wired需求为SYSTEM R9/O58/P2921/B9，原codec82464words/659712B，
原budget Ok(162)，合计3083页；NORMAL R4/O22/P1610/B2，44844words/358752B，
Ok(88)，合计1698页。13plan/image摘要与B prepared全等，不造B complete source。
这只说明这些已读取初始需求的原budget门未超额，不能替代前面的语义准入、
真实物化、运行期heap/liveness峰值或Guest。

A历史3925是包含两个动态arena准入floor的policy口径；原minimum helper仍
与A冻结逐字相同：Package2MiB和SYSTEM Some Source的Assembler64×32KiB各512页，
实际由MM按需commit。A MM943与C/B963差20，3925-512-512+20=2921。
不得把policy floor与初始import页数混算，不能据2921抹去A原拒绝或断言16MiB
覆盖全部运行期峰值。父核7211个留存hash全匹配，见
`target/evidence/os-review-resume-20261014/c-policy-caller-observer-parent-check.json`。

## 2026-10-15：两侧真实准入修复及 D bootstrap 预算失败

`target/evidence/os-review-resident16-actual-transport-20261014/recheck-v2/result.json`
冻结1960源及9项实际C/B公开输入，capture/frozen/producer/end均无漂移。只在
自有冻结boot_runtime.rs附加诊断体，未改候选产品；诊断体与上轮相同。原
M1BootSourceView parse→authenticate→verify_boot_root_plans→实际blueprint→
admission→resident budget两侧均通过，单目标1pass/0fail/1372filtered、RC0。
原generic/image/special-root六谓词、六项budget/codec/arena/VM源保持；新增
typed门仍核side/key/slot/count/mode/deadline/budget、distinct alias及原image，
保留通用MM排除、NORMAL peer类型/操作子集和local MM，不作通用放宽。

真实blueprint计数确认上轮辅助口径：SYSTEM R9/O58/P2921/B9，codec82464
words=659712B，传输162页，P+T3083；NORMAL R4/O22/P1610/B2，44844words=
358752B，传输88页，P+T1698，均通过原4096联合比较器。它只闭合实际初始
需求的语义及准入，不证明实际物化、运行期heap峰值或continuous MM。原
两侧RC101与A动态floor历史保留。独立原九caller也以C实际generation10
输入9pass，1958源/89输入冻结、32MiB及方法/期望不变，Host seam范围见
progress review；父核4042留存hash匹配，回执c-kernel-two-side-repair-parent-check。

D generation11的原20calls和自动Native13 RC0并产生completed。独立原Shared
reader使用D库首次compile/run RC0，13/13计划和image、两generated approval
模块及13 Native ELF与C逐字相同；D boot_generation与修复Host冻结相同。
两kernel确有变化，不能沿用C kernel结论。D自动门只含13 Native根，不含
完整kernel/HS静态栈；completed不能被解释为全部生产资源门通过。

原额外门`target/evidence/m1-20261014/d-original-kernel-hs-static/`输入稳定：
SYSTEM _start最坏66256>65536、超720；NORMAL 66112>65536、超576，均RC1。
各侧51 runtime根均通过（最大238512≤507904）；HS原栈与13负例RC0。这些
通过不能抵消bootstrap失败。原3a新增P1保持65536预算，沿原import-window/
materializer回收路径减小栈占用；未启动Guest。D冻结后的live两文件修复
另列，不混入D；新冻结Native预算和实际Guest通过前，不关闭完整启动门。

D交付独立结果为`target/evidence/os-review-native18-d-producer-20261014/result.json`
（SHA256 eeae10b86d506d4ae407414b6e2c88568308ee355b04e5dd1cb6715146dd35ab）。
366交付文件、247001779B before/end稳定；686冻结源、实际17编译call的dep及
include链、39项post-ELF绑定和193个Native proof输入均绑定。三处共享Cargo
executable cache被后续NORMAL覆盖，SYSTEM保留ELF仍匹配各自原回执，未将
可变缓存当保留产物损坏。父核1101个留存/冻结输入hash全匹配并直接解两侧
原报告，回执为`target/evidence/os-review-resume-20261014/d-native-producer-kernel-parent-check.json`。

栈热点与修法的有限静态复核见
`target/evidence/os-review-d-bootstrap-stack-20261015/result.json`：11个相关owner
分别保存D/current-repair整文件，共22份，正式capture/end零漂移；D均匹配
completed.source_inputs及原ELF。共同峰值含abort_building<236>的42048B frame，
其中两个整窗局部数组；历史v4<209> frame为37296B，27槽增加4752B。C/D此
frame相同，不能归因typed窗口修复本身；整条最坏路径还含其他帧/分支变化，
不能把4752B当成最终整链净增长或预签实际回收字节。

current-repair复用原materializer prepared_page_unmaps和window.retirements，
小witness只保留phase/count，未加第二scratch或新表。已逐路径静态核短slice
在效果前拒绝、PublishedRollback槽互斥、全prefix预检后commit、失败逆序清
token及原scrub/retire顺序；未发现新增确定功能/工程缺陷。旧doc已在正式
freeze内修正。父核53留存artifact匹配，见d-bootstrap-static-repair-parent-check。
这未执行Host/Native/Guest，P1仍须新实际ELF原65536预算门，E正在原producer
交付中；不重跑已通过且未改变的九caller。

## 2026-10-15：E 原栈预算通过，有限关闭 D 栈 P1

`target/evidence/os-review-native18-e-producer-20261015/result.json`
（SHA256 8575f5c1b9db72f57dac13fc14f9e5e775f6b60e33bb4afeff3cbce50443ffd0）
独立只读核E请求/assembly/自动proof的generation12、实际PID运行至原completed，
686源及366交付文件/247001791B before/end零漂移；D→E仅上述两个修复文件。
17实际编译call的dep/include、39项post-ELF绑定与原20calls全部RC0。E自己
自动Native13含15执行、193输入/139输出，均RC0且保留hash匹配，没有继承D
结论。13 Native ELF和两generated approval模块与D逐字相同；模块中的13组
plan/image digest相同，E自己的原canonical reader验证actual Source/Native
revision。此处未另跑standalone reader作E/D整plan/image逐字比较。

两E kernel确已改变。E原wrapper逐字等D、原slice精确，预算/递归/检查未改；
自身原静态门SYSTEM bootstrap65344/65536（余192）、NORMAL65200/65536（余336），
每侧51 runtime根通过并继续完成原汇编检查；HS _start123552/131072、13负例
均RC0。只关闭D两侧bootstrap超额这个有限P1，D失败不改写，余量不解释为
运行期heap或普通AS容量。父核1105留存/冻结hash并直接解E原报告，见
`target/evidence/os-review-resume-20261014/e-native-producer-kernel-parent-check.json`。

受影响Host回归已有coding原child的completed command/RC证据，本轮不重复：
focused2pass/0fail、formal-m1 1368pass/0fail/5ignore、default1148pass/0fail/4ignore。
stable/offline/32MiB，原命令未带--locked；原Host没有全量compile-time前后
源码冻结。现1958源审计冻结无漂移且E686投影匹配，D/E/current Cargo.lock
同hash，只作为当前/代际事实，不追认为原立即测试前后快照。详见
`target/evidence/os-review-bootstrap-scratch-host-20261015/result.json`，父核1968
留存hash回执e-scratch-host-evidence-parent-check。新focused方法实际核短
scratch、晚prefix/pending-token失败零效果、成功/重复abort及错scrub；原sealed
方法和五个rollback audit方法与D逐字不变。未直接动态强造occupied scratch，
互斥依据原guard/canonical-prefix静态证明和既有rollback回归，不冒签该负例。

E actual caller Host由coding另跑，实际Guest此时尚无可核回执。原observer
两Python与已审32方法一致；其LA后只强制额外real restore，未强制该restore
就是Clock。后续按实际trace表述，SourceMove/receiver Close仍为distinct计数，
不据这些有限Host/Native门签continuous MM、实际mapping/私有Source同一性、
heap/OOM/D90、F1/F2或M1。

其后E原九caller已通过并实际启动ordinary/strict SYSTEM9两Guest，但两者
均在HS protected-store阶段报原启动FAILED，events为0、未到kernel/Ready。
这是新的实际前置阻断，3a新增P1并保留失败输入与终态；不能用上述预算门
通过替代Guest，详见progress review新增节。

后续四个exact E只读诊断将拒绝正向绑定到PLIC threshold7/临时priority1/
原claim0的QEMU兼容条件；不是由未命中断点或源diff推断。原bootstrap owner
现保存/临时清/恢复threshold，原前置/IRQ/pending/回读和失败quarantine保持。
Mock默认扩散经v2仅test修正有限关闭；原Host架构编译RC101保留，七原字节
切片carrier8 PASS仅签helper，范围见progress。F generation13原20calls/
Native13通过，kernel首轮目录准备失败后同输入attempt2通过原两kernel/HS
门；真实F Guest仍待验，完整ordinary启动门保持开放。


F最终资源审计cb917357…035bc经父1221个文件hash复核；原runtime LIMIT507904、
51根/max238512保持，旧派生262144只更正审计元数据并保留原报告。当前coding
已启动两F Guest并报告进入kernel，仍属进行中，最终回执/九根Ready与ordinary
取消链由独立审计另验；不以进度关闭启动P1或完整运行联合门。见c5 progress。


F原九caller最终9pass/RC0、686源稳定，父744hash复核；原方法/断言和两侧typed
修复不变。其public Source parser覆盖两侧结构，实际nineReady blueprint只选
SYSTEM9，不能扩称NORMAL4物化。F actual Guest初始7/9与8/9仅PARTIAL，父787
冻结hash未覆盖运行raw终态；各自完整公共wire/最终回执待验，详见progress。


F strict SYSTEM9随后原终态PASS/外层RC0，21events及canonical roles[1,2,3,4,5,6,7,8,11]
完整Ready、后续restore/finish通过；686源/67producer输入稳定，独立22d23f84…902fa8
报告经父814冻结hash与九对原event字段复核。有限关闭PLIC前置启动P1，保留E
失败；ordinary取消链仍按自身原回执待验，不代签NORMAL/F1/F2/M1。见c5 progress。


F ordinary随后原终态FAIL：九根canonical Ready后observer MemoryError，20events、
零ordinary_call，GDB1/非timeout，67producer及686源稳定，独立b82fa203…7b4c0报告
经父845冻结hash保全。原reducer因RC1未运行，verdict_error空不代表通过。新P2
登记Snapshot入口raw读用户VA与生产uaccess/SUM路径不等价的观察缺口，实际失败
CSR/PTE未留，不直接判MM回归；原strict PASS保持。按原完整ordinary门修正后
另验，细节/有限模型及官方QEMU来源见progress。F2独立7项namespace/69源MM增量
只作静态review，父692/82hash，未执行新门、不代签实际mapped路径。


Snapshot修正已独立acee0960…f017d核查：默认literal与两个reducer保持，原uaccess
成功后的kernel副本绑定原Snapshot回复，两版35 Host原RC0；父36文件/AST复核。
库预检RC2及v1仅placement后opcode校验RC1均保留，v2后移同一校验时机，actual
新Guest待验，P2不关闭。F2 owner-1另冻687源/父693hash，定位中间Prepared token
取消与预留HS ID被其他owner越过两条接线前缺口，3a已列原机制联合门；快照
新owner无caller、不称已部署回归，新增state的Native资源门不继承F。见progress。


I e4ca generation16 已由自身原20calls/Native13及四原静态门分别复核：父139生产文件、
39资源成员/733输入，53根完整，bootstrap65344/65200、runtime最大241728、HS123552
及13负例均在原预算内，BSS增量0。两runtime根各增736，不能声称所有frame不变。
自身strict原RC0/247.105秒/21events已通过；ordinary原RC1/409.111秒非timeout、
27events/7调用后entered stop，Header/Catalog已观测、MC终态ConsumedNoCreator，
无action6/完整取消链。新MM-CONSUMER-ROUTE-01/P2登记Ready-MM缺DescribeLocalWindow
及旧helper拒MM的必要入口缺口；未采该Describe回执，保持因果边界。各自原工具、
78watch/687源/停止盘已父核，完整十caller另验；原3a/F1/F2/M1保持开放，见progress。


I自身完整十caller随后原exec-aed46247…RC0/724.328秒，10pass/0fail/0ignored，
687源及366artifact/5tool/4authority稳定，旧九方法体保留；父原工具及7metadata加
driver核符（i-caller-route-parent-check.json ee218aec…01b0ba）。新方法实际词法序
第4，原HS/Source fixture与SYSTEM9范围保持；该门未覆盖Ready-MM RV64 Describe trap，
不抵消ordinary失败。MM路由静态17文件/687引用已另核，修后Guest继续开放。


J generation17自身原20calls/实际15次Native proof执行（compile+projection+13门）及四
原资源门已分别父核，424自有文件匹配；687源3617前后稳定，不继承I结果。完整
53根/原预算保持，bootstrap65344/65200、runtime最大241728、HS123552/131072及13
负例通过。实际六I/J ELF section核两kernel BSS不增，HS2985776→2996016，增加
10240字节；新增每槽状态并非零成本。仅接纳实际静态资源，不签运行期压力、
private初始化/PTE/Source/取消闭包或完整M1，实际Guest各自原门另验，见c5 progress。

K generation18仅原20calls/Native13通过（原exec-f44539ad…RC0/286755ms），源b8完整
687项，父核124 metadata/17实际产物与Native193输入/139输出。K资源与Guest明确
未执行，转L处理Yield自身WouldBlock；不能继承J四门或推断K的kernel/HS资源通过。
ORDINARY-YIELD-PROGRESS-01/P2按原有限恢复合同立项，L保持原64poll与deadline，
不增加容量、owner或状态字段；连续Yield拒绝期间不读Clock。原J RecordStart实际
阻断仍开放，L自身资源/Guest各按原实际执行另验，详见c5 progress。

L generation19随后已完成自身原20calls/Native13与四原静态门；687源同1c3e，父
生产124 metadata/17工件/Native193输入139输出及资源38 metadata/733输入已核。
原资源exec-21e1f300…RC0/21523ms，53根完整，bootstrap65344/65200、runtime最大
241728、HS123552/131072及HS13negative通过。父独立读六J/L实际ELF，三份BSS
均与J同（两kernel30662656、HS2996016），原预算保持。阶段审计的过时“未启动”
文字已另存correction，原报告/执行保留；不称资源活体观察或签运行期压力。
observer两Python更正不在687编译源内，独立41方法前后pin通过与Guest验收分开，
详见c5 progress；Record阻断、完整mapped/取消和M1仍开放。

L actual strict随后原RC0/234.842秒/21events通过，ordinary原RC1/330.184秒/57events
失败保留。Record seq37拒绝后seq45同request36/Launch1成功且后继phase4/5推进，
第三阶段不进展和client Yield WB覆盖缺口仅有限关闭，内核具体背压原因未知，
Guest未记录Yield返回值。新SourceMove seq105[6,0,0]返回UnsupportedOperation5；
NoBulk live direct-output早门拒>1附件，而原专用typed后门已允许Header Borrow+
Source Move，另立ORDINARY-SOURCE-MOVE-01。旧Host helper SourceMove走legacy
invoke_start未覆盖真实入口；新修法要验live NoBulk及原资源门，不扩预算/政策。
六个跨frame完成序倒转与全局entry ID唯一/各frame内部递增并存，另立observer
ORDER P2，不改原L FAIL。两组各78watch、687L1c3e和generation19停止盘已父核；
完整mapped/Source私有同一性/退款/取消和M1继续开放，详见c5 progress。

M generation20自身源687同eb5，NoBulk仅移除双附件过早拒绝，未加容量/owner；
独立真实direct-output三项与原完整kernel1387/1150、RV64 lib check通过。原20calls/
Native13和四静态资源门有限核符；SYS/NORMAL首轮缺目录FAIL保留，v2原门重跑绿，
HS/13negative采用本M原v1实际绿。两Kernel各53根预算保持，bootstrap65344/65200、
runtime max241728、restore0，HS123552/131072；三BSS等L。局部frame并非零变化：
两Kernel的invocation_grant_digest::<32>各+32B至2208，仍在原预算。M observer原48
方法/旧41 AST与capture/default保持，只有限关闭完成序误判；不改L失败。M自身
ordinary已新FAIL，完整caller10仍运行，实际SourceMove/Building/action6/后续Cancel
按原Guest另审；无完整loader、运行期峰值、NORMAL实际caller或M1验收。

M自身Guest终态已父核50证据/各78watch/687eb5/gen20停止盘：strict21events原PASS，
ordinary67events47calls原FAIL。两次SourceMove后，Finalize与同key1/AS的Building/
action6成功，有限关闭旧NoBulk双附件早门P2；不代签底层Source同一性或private
Init/PTE。其后合法held Cancel133/135/138全OperationDenied7并entered stop，另立
ORDINARY-BUILDING-CANCEL-01，定位原mapped creator收尾；实际首拒绝内部指令尚
未知，无PhysicalClosed/非空SourceClose/ACK/LAcleanup，完整取消和M1保持开放。

M完整caller10随后原exec-aaca8473…RC0/772484ms，10pass，687eb5与366工件/5tool/
4authority稳定；十原方法/期望保留，NoBulk helper实际被执行。父核20文件，实际
ELF只有中途→终态pin而非原pre-exec pair；Host Source/HS夹具边界保持，不抵消
M Guest取消失败，也不代签资源压力或完整loader，详见c5 progress。

后续静态另立ORDINARY-FINALIZE-CLEANUP-01：正式Native有限cancel probe的Closing/
Settled与assembler仅接受Building不兼容；已知Reply/Invocation Close后pending为空，
错误分支提前返而跳过已实现清理。与Cancel7首拒分开，不将Closing伪装成功，也
不据缺失的actual Take/Close捕获断言此次stop源于该分支，详见c5 progress。

N8843只改5源/3个生产接点：global RP reverse scan以原typed owned walk跳过Device
后仍遍历后续Resident，target strict/后续原闭包保持；无新数组/pool/owner。原
old-call反证child101复现7（expected-control outer0），新kernel focused3过；已知
Finalize红mode15 ErrInput，绿原0..14+15..17完成原held/LA清理。完整Host1390/
1151/449与两RV64 check通过，六份687同8843；原历史编译器/测试ELF pin缺口与
借M profile边界明确，不补签。无N Native/资源/Guest成本结论，两新P2保持开放。

N generation21随后自身原20calls/Native13及四原静态资源门通过，6878843、原
733输入（728 unique path）稳定；原SYS/NORMAL/HS预算不变，两Kernel53根与三BSS
对M相同。直接六ELF解frame，两个640/1200实例由旧strict换新filtered，同名
frame不变，HS无变；不是零运行成本或M对L+32历史消失。只签N自身静态预算，
两实际Guest及完整mapped取消/3a/M1另验，详见c5 progress。

N实际strict21通过，ordinary71events50calls原FAIL但同key Cancel133已PhysicalClosed、
两MM Source Close/ACK/terminalQuery141/LA144清理齐；父59证据/6878843/gen21停止
盘核符。仅有限关闭两个产品P2，原verdict是ACK后合法终态Query被observer拒绝，
另立ORDINARY-OBSERVER-TERMINAL-QUERY-01，不改原N FAIL。公有本地Source handle
不做跨namespace物理相等推断，完整loader/物理退款/3a/M1保持开放。

N2 fresh普通门随后原RC0/335.619秒、71events50calls、GDB0/QEMU0，完整同key
action6/PhysicalClosed/2MM SourceClose/ACK/ACK后terminalQuery/LAcleanup通过。
6878843/78watch/driver ef3b+tests a54/gen21新停止盘匹配，父41证据；原N FAIL不改。
新53 Host及隔离旧checker红反证支持仅Query guard有限修复，关闭新observer P2。
无新producer/strict重跑或运行峰值/Source私有物理账/完整loader验收，详见c5 progress。

后续primary实际已688项、3改1新增且核验中hash变化，不是冻结N687；本轮静态
预算与N2运行结论不自动覆盖full-loader新代码，后者另审，详见c5 progress。

N2另给批准assembler key3/8192B third-window后完整phase/Building/action6的必要
后继正证，有限关闭BULK-PROVIDER-01；48唯一实际Snapshot的kernel-output uaccess
copy精确绑定覆盖各descriptor/Header尺寸，有限关闭原userVA观察缺口。旧F/G/H
失败/timeout因果未知保留，不签wrong-profile实际拒绝效果、Source物理账或全loader。

primary688/d2fc完整checked geometry原services451、MM RV64、sort11通过，独立冻结
688文件全符；全部Source先Begin、完整projection/窗口及一次closure+Stack placement
有限静态符合，16含Stack匹配kernel ceiling。原exec-79113f7e…RC0；不继承N Native/
Guest，16边界/真实ZeroedPrivate及新Native成本未验。新增ORDINARY-LAYOUT-CAPACITY-01：
Begin前明确Capacity在actual Finalize被统一误报InvalidRequest，应保原CapacityExceeded；
未将cap本身或未完成loader重复立项。coding已确认正修，暂开放；父原分支报告
ff4c5f0f…，详见c5 progress。后继689 cache/owner WIP独立，不用本片结果代签。

ORDINARY-LAYOUT-CAPACITY-01随后有限关闭：actual bin只加Capacity→CapacityExceeded
两行，父核其余全部字节（含generic/Cancel）等原688，实际MM RV64原exec-9d182745…
RC0及正确toolhome sort11通过；首次1.88环境sort失败保留，无OOM/超窗Guest或新
Native预算结论。Source15/新Output3 focused原门通过，内部Output共用原SealedObjects
容量/cache但不产生Source身份，原代/replay/unknown/ACK/retire机制有限可接受。
新阶段无完整源/ELF历史pair，不追填后690观察；Live/D130、private Init、实际namespace/
MM wire/full loader/M1保持开放，详见c5 progress。

新690/cb190原完整Host formal1394/default1151及两RV64/sort11通过，旧roster/ignore/
should-panic保持，仅formal新增4个Output；双向六冲突实测，合法并存/满额仍缺测试。
新Kernel两侧原资源53门通过，首runner缺rg失败保留；派生comparison却因第二role
循环沿用normal输入，误报SYS65344→65200，新增ORDINARY-RESOURCE-COMPARE-ROLE-01
待新版纠正。实际SYS仍65344（余192）、NORMAL65200，原门不改，不签新whole producer/
MM/HS/Guest；nm方法symbol差不代表Rust类型layout已测，详见c5 progress。

资源comparison-v2经106分侧记录/路径与30pins独立核符，有限关闭ROLE-01；实际SYS/
NORMAL bootstrap仍65344/65200，runtime max241760(+32)、restore0、BSS各30662656。
原rg失败和v1错表保留，不是新MM/HS/Guest门。3b9后继4项Output正控也验合法两类
并存与共享满额/预约rollback；只改testfile且不在Native deps，不称新Native执行。
新增ORDINARY-PREPARE-RETRY-01：page scratch预留失败前已存Some layout，导致后继
合法新ID Finalize由Capacity变InvalidRequest、Query仍Checked。同ID旧Stale及当前
assembler主动Cancel不算回归；待local预留后commit窄修复有限验收，无实际OOM/泄漏
声称，详见c5 progress。

分页prepare重试P2随后有限关闭：4c3f只移local4KiB预留到metadata提交前，原9b409
失败链/同ID旧Stale/当前helper主动Cancel边界保留，未OOM注入。e879原services451及
native_load/corpus13pass/1旧ignore、MM RV64通过，4c3f只重验原ordinary17/MMcheck/
sort11，不冒称最终全suite或独立core unit/doctest。实际9页/2RELRO/6输出窗hash与
whole oracle、invalid未写/unknown原metadata均核符，纯零/gap专夹具仍缺。新page
生产单4KiB缓冲/一次placement/按页二分reloc，无wholeimage分配；Native/MM预算与
actual Seal/PTE/Prepared/Guest仍未验，后继691 kernel owner joint另版，详见c5 progress。

后继691/71527已独立复核自身Host/source pair：formal1397/0/5、default1151/0/4、
Kernel/MM RV64、closure corpus7/native_load6与sort11通过。原lease只留canonical16个
Output ID/scope，cache owner仍保唯一请求；共享namespace的unknown Prepare屏障及
Source NoOwner保留/恢复核符。同lease单调closing拒新Output/Stack，原Close/双HS ACK/
retire后才放行AS终态；Source不按此closing拒绝。三个组合fixture新增覆盖不等于
实际creating dispatch/Guest；旧Stack取消后prepare断言有意改WrongState并保前像。

691自身两Kernel原53门各RC0，原outer b24e090a…/33598ms，710输入前后稳定；
N21 profiles/HS仍显式借用，无新producer/Native13/MM/HS预算或Guest。bootstrap
65344/65200不变，每侧runtime max241792（对cb190+32、对N+64），BSS30670848
（各+8192），原预算未放宽。generation-exit的总深度增加不等于自身frame增长，
restore-prefix栈0不等于完整反汇编字节相等；未发射creating方法成本仍未验。
当前未安装Output的关闭顺序不代签未来Live/D130，实际创建、Init/PTE/wire/Prepared/
Move/Start及完整M1继续开放；未发现新确定P2，原失败保留，详见c5 progress。

D130后继WIP1另冻692/e9e77，10增改+682复用，无删除；只审原槽promotion/typed proof/
unattached回退与原cache Close分段。slot/gen/GPA保持、generic install/DMA/Bulk/scrub
拒Output；close(false)保原Release终态但不ACK，完整ACK先核原request全部CacheClosed。
target/promotion均无调用点，readonly PTE/attached detach/D130计数核平仍未交付；原
先Close再detach的WB接点按WIP记录，不重复立P2。旧creator测试全文prefix保留，只
增未promotion单页proof。实际Source15与proof1原轮通过，但无原全源/tool/ELF历史pair，
不追绑本692；无新资源/Guest通过声明，联合体成本最终另测，详见c5 progress。

WIP2另冻692/6df254（对WIP1七增量/685复用），类型化Released proof接原D130
cursor/count/digest，两侧预检后连续提交RP CacheClosed与原进度，仍无生产attached
caller/PTE取消闭环。新两页promotion仅unattached，后两轮focused5通过不等于typed
D130已执行，且原source/tool/testELF pair未录。新增engineering项REQUEST-HASH-01：
同代每个Output RP槽先重建/hash同一4096B请求再比较op/object，无关Source也受影响；
改为廉价比较和scan局部一次完整digest，无新常驻状态。未证runtime/deadline问题，
不定P2；待最终差分与旧Source/generic回归。原generic D130/Stack复用的新planner须
完整Kernel回归，不以Output focused替代，详见c5 progress。

Oct16 WIP3/e355（692/12增量）已写typed canonical view安装及原cursor取消顺序。
首自身完整formal1399/1/5因旧Origin sizeof约束失败，新增ORIGIN-LAYOUT-01工程项；
未据此推定Native超预算，必须保Boot投影并核新有界布局/实际BSS与原栈门，不能仅删
assert。后继v2是Stack WrongState/WouldBlock断言失败，另留原件；v3六命令全RC0却
源码前后漂移，outer正确RC1，不能签同源完整PASS。HASH-01 cache七scan已局部一次，
promotion已index优先，仅typed install同模式仍open，Source-only eager一次成本保留。
真实Host fixture已执行两页PTE/D130子链，但自动runtime/Guest/全loader仍未验，详见c5 progress。

Oct16另冻最终692/8fff4（5增量/687复用），自身v4六门RC0：formal1400/default1151、
两RV64、原corpus13+1旧ignore/sort11。HASH-01改为scan局部lazy一次，typed install/
promotion先页号/ID，Source-only不添helper hash，full4096域不变。Origin明确分feature
上限，默认保旧Boot guard、c4 Host<=64，两实际方法ok；两Kernel自有原53门各过，
各BSS30769152（对691+98304），最深路径243856（+2064），bootstrap65344/65200
及原栈预算不变。增加2064是完整路径，自身入口frame仍32；不称精确类型64B或零成本。
父核692/711 pair、逐role318原记录/40pins与7+58manifest；两工程项有限关闭，前三失败
保留。反向Stack gate在纯namespace预检后拒绝，原pending WouldBlock与全部旧expect
不变。R/!W/!X两页fixture不代签自动runtime死亡/expiry、多Output交错或整幅image/
Init/Prepared Move/Start/Guest；未来creating未发射callee成本另验，详见c5 progress。

整幅image WIP1另冻693/4ae619（7增量/686复用），原AS/RP/VM保跨调用准备，尚无新
whole-image方法执行。新增OUTPUT-SET-01工程项：retained layout后同lease空slot仍可
birth Output，取消遍历全outputs要求各有retained record，新slot Vacant使旧prefix
撤回提前WrongState。父/独立静态反例已交coding，待原AS集合准入边界及真实fixture
闭合，不添第二owner或扩大配额。旧focused6不是新全组/取消/资源验收，详见c5 progress。

后继693/3bd476（5增量/688复用）在原AS Output record存在时拒fresh birth，保exact
replay/namespace pending和旧Stack-only合同；真实容量3占2夹具拒空slot2且原名称/HS/
owner/table无变化，三页prefix LA到期仍可机械撤回，四页完整commit/D130/双ACK亦过。
OUTPUT-SET-01有限关闭。旧195186B测试全文保留，新增四方法实际ok；首eae2新VM
负例精确错误码失败保留，final仅Corrupt→原topology先返回的LeafAttached，无生产放宽。
自身六门formal1404/default1151等通过，693/712 pair稳定，两自有Kernel原53门各过；
BSS各30769152对8fff4无增，最深路径244432/+576，原栈预算不变。父424原role记录/
40comparison pins/8+68manifest核符；未发射creating成本、晚页真实VM容量失败、自动
runtime/MM死亡与actual wire/Init/Prepared Move/Start/Guest仍开放，详见c5 progress。

PrivateImage WIP1另冻695/a9ae（11增量/684复用）：原16槽改typed initial_backings，
单MemoryControl保一个4KiB初始化intent，Private原Preserve/Output原Cache各自保请求。
新Gateway/RP回执实现及私有cleanup/mixed layout尚未齐，未编译/实际执行，不继承3bd
资源或签OwnedInitialized。旧空槽断言被Output投影削弱，新增EMPTY-ASSERT-01工程项
要求直接查统一槽None；未定运行P2。真实第4页跨表、原alloc_root耗尽table池的
ResourceExhausted/零PTE/池满取消退款夹具已落盘，尚无运行回执，详见c5 progress。

该WIP1三路与父核已收束，仅静态typed迁移/单intent/测试源合同，不签695编译或
Private回执链。EMPTY-ASSERT-01后继单文件仅一处改回initial_backings[2].is_none，
恢复原空槽语义，有限源码关闭；无新helper/专项测试或执行声明。父核695 refs及
8+12manifest，晚页容量夹具仍待真实回执，Private清理/混合layout与新成本继续开放。

Private WIP2另冻696/f8fd（9增量/687复用），typed Gateway/RP回执链与unpublished
Private清理已落静态：ACK前仍Reserved，确切ACK后才bind OwnedInitialized；Closing后
原Preserve/Virtual双终局ACK才退款/清slot。混合已安装Private仍未交付。新OVERLAP-01
工程项追原a9ae两Ready窗口可重叠准入，新factory复用原validator在名提交前拒绝，
fixture源码核原名字/state/HS无效果。原compile2实际仅two_output三测通过（含真实
晚页table耗尽），无完整source-after/tool/ELF pair，不追绑f8fd或当Private2执行。
新完整Host/资源与实际creating/Init/混合layout/Guest仍待自身回执，详见c5 progress。

最终另冻696/f0c2（4增量/692复用f8fd），生产实质仅原chunk常量RV64引用修复，
另含测试fixture修正与新增PTE权限漂移精确拒绝。自身原六门通过：formal1408/0/5、
default1151/0/4、两RV64、corpus与sort；第七whole HiveBase Host因sbi-rt架构编译
RC101保留，独立原HS两模块74/0/0不替代整crate/Guest。两个Private已apply后丢回复
夹具实际执行，内嵌重叠准入精确拒绝/无效果/合法后继，OVERLAP-01有限关闭。
自身715输入稳定，两Kernel各原53资源门通过；BSS每角色30,896,128B（对693+124KiB），
最坏运行图244,784B（+352），Begin自身frame18,512B（+15,360）。SYSTEM/NORMAL
bootstrap65,392/65,232B，原65,536预算余144/304B；原运行图507,904预算余263,120B。
不据nm推字段布局，不把restore零帧通过写成normalized逐字相同。未发射的Private
创建/组合seal及实际MM/HS/Native/Guest预算和M1仍开放，原失败与有限边界见c5 progress。

后继mixed中间片另冻696/d507（1delta/695复用f0c2）、81fc（4/692）、71dc（5/691），
尚不继承f0c2执行/资源。Private Released证明转同gen/identity的closing tombstone，
原ACK尾才退款；seal candidate已纠正只含原seal合同，Entry/SP/TLS仍归Start。
发现新P2 ORDINARY-PRIVATE-D130-STACK-ROUTE-01：runtime把所有Anonymous Detached
都截入Private；原mapped singleton Stack同origin，纯Stack无Private slot使StalePermit，
原Stack Release分支不可达。静态合法路径，非Guest失败声明；已立项交coding修复，
需要实际分支回归。新creator测试仅34B签名调整，无新installed-Private/joint夹具；
首PTE联合门、混合回收接线和后继自身预算仍开放，详见c5 progress。

后继696/d04另冻4delta/692复用71dc，自身Host六门RC0：formal1411/0/5、default
1152/0/4、两RV64、corpus和sort；原Stack同生产Private selector返回None与完整旧
Release/ACK、两个installed-Private真HostVM/RP/D130方法实际通过，STACK-ROUTE-01
有限关闭。HS仍有限transport模型，不签完整Runtime/IPC/混合consumer或Guest。
本轮715 inputs稳定，两角色各原53门通过；BSS30,896,128B对f0c2不增，bootstrap
SYSTEM65,360/NORMAL65,200B（各-32），原预算余176/336B；最坏运行图244,928B
（+144）、原预算余262,976B，Begin自身18,512B不变。新prospective负例首FAIL及
精确状态更正、早期WIP编译失败保留；不改原validator、不借上轮HS74/Native13。
纯seal候选已有自身泛型测试，实际混合首PTE前联合consumer与未来成本仍开放。

统一layout另冻696/727（8delta/688复用d04）、696/e079（6/690）；727未编译WIP，
e079自身六门formal1413/default1152等通过，生产seal必在firstPTE前核全records/views/
RP/VM及原pure seal，零seal wrapper仅test。两新五窗口mixed API方法实际覆盖成功
seal与LA过期prefix abort，未知仍旧独立fixtures，不签mixed unknown/实际wire。
自身两角色53门/715 inputs稳定，BSS30,904,320B（d04+8192），bootstrap65360/65200
余176/336，max244688（-240）余263216，Begin19280（+768）、cancel3120不变。
actual mixedcaller未发射，不借此签未来成本。MM旧15image+Stack尚未加入StartupData，
14image+Startup+Stack上限仍待原consumer落实，未扩16槽。新工程项
ORDINARY-MIXED-PRIVATE-CAPACITY-01追最后Private页VM耗尽后的RP补偿实测；原晚页
Output负例不代签该新分支，无实际FAIL/P2声明。原编译FAIL和精确错误码变化保留。

2026-10-16后继fa87补足Private晚页真实VM容量失败：4页prefix保留，末页slot3
ZeroedPrivate需新L0，原alloc_root占满table池；两次精确ResourceExhausted后同RP
install回Idle，同identity/backing/epoch、0PTE及prefix不变。压力roots留至取消与
原Release/ACK、creator ACK后才释放，池与handles恢复。root自身696/528a pair
稳定、原test源同fa87，实际1/0/0、1418filtered，工程项
ORDINARY-MIXED-PRIVATE-CAPACITY-01有限关闭；非Stack末页专项或实际HS/Guest。
MM后继已将原16槽落实为最多14个合并image窗口+独立StartupData+Stack，原4096
页上限不变；原projection/member/RELRO及一次place保留。root自身696/bc8 pair
稳定，两项focused MM各1/0/0、451filtered，覆盖容量与完整布局元数据。实际bin
仍未消费新metadata/统一创建入口；完整wire、Move/StartReady和新caller自身原
资源门继续开放，不沿用e079资源结果签新成本。详细回执与边界见c5 progress。

后继825a共享单页intent/单HS Provision仍在制，静态核仍共用原4096B body、原
custody/RP及Close，无第二buffer/写cursor；unknown保首次内容，消费Write/精确
retire后才清。新增测试原FakeHS fail-before-apply不代签已apply丢回复；执行后
复核失败及新caller成本另待自身回执，本片不签编译/执行或Guest。

后继d035自身Host前8门通过：formal1416/default1152、两RV64、corpus13+1ignore、
MM452及Startup shared6/Packaging5；新Prepare/Commit/Materialize postgate拒绝后
同请求重放和原Close实际通过，Write仍before-apply。首新fixture步骤错误FAIL及
v2 sort11的1FAIL/2ERROR保留，v2 outer仍RC1。重审不放宽排序类型/递归/计数，root
独立sort11通过并另保67项工具/源码pairs；产品696不含sort scripts，不能替代。
自身d035/715资源v2两角色各原53通过，BSS30904320、bootstrap65360/65200、max
244688、Begin19280/cancel3120对e079均不变，原余量176/336及263216保持。未发射
actual MM/creating/AS Move/Start/Guest成本不代签；无新增确定P2，详见c5 progress。


### 2026-10-17 rootless D90 测试容量与有限验收

同一genuine World的测试WaitCore由2对齐32线程，实际child slot>=2，原IPC prepared/
outcome/wake同步，不取模身份或改变生产容量。独立逆向恢复原测试文件及600输入核对
通过；仅该测试源码变化。完整formal-m1为1532pass/0fail/5原ignored/0filtered，8个新
composite场景全部实际执行，原16项transfer测试保留。真实provider/wake与原IPC receipt、
D130/backing Release/ACK、published finalizer及MC retirement链仅作Host机制有限接纳。
原32MiB测试线程栈不是Native预算；本片不签rootless composite的实际Runtime调用、
终端栈/硬件切换、Native栈/BSS/13根资源或Guest成本。原在制产品的这些门继续开放。
失败历史和程序/日志/源码pins见[独立复核](20261014-ordinary-progress-review.md#2026-10-17-rootless-d90-组合执行测试独立复核)。


### 2026-10-17 Runtime 物理 owner 的容量与成本边界

本片MC只读checker沿原唯一AS-owned lease及private creator四字段联结原Active/Revoking
事实，无新增owner表、BootGeneration字段、identity编码或常驻容量。新增test-only
负fact副本仅用于拒绝，真实两种异control由原mint/bind/activate构造、暂移原journal并
还原，未以新registry或伪造成功receipt代替原owner。原24项测试保留并新增1项，原资源/
表快照不变断言执行；独立四文件diff逆向恢复原base通过。

最终600公开输入同源：formal1533/default1166均0fail/0filtered，原ignored5/4；固定
nightly的生产RV64 lib check RC0。32MiB Host测试栈不是Native预算；check仅metadata，
尚无caller的Runtime wrapper未证明发射到最终ELF，更未证明调度/current实际调用成本。
World只执行MC+Life，不含原ledger Ready组合。旧SYSTEM/NORMAL栈/BSS或Guest结论
不得继承到后续调用路径；实际Native资源、13根产物/Guest及M1继续开放。覆盖缺口、
隔离join修复、失败历史及精确pins见[独立复核](20261014-ordinary-progress-review.md#2026-10-17-runtime-物理-owner-与-lineage-联结独立复核)。


### 2026-10-17 动态 System 接线的实际布局与资源边界

新增生产逻辑复用原ASOwned/Life/MC/ledger身份、WaitCore/publication和唯一operation-local
terminal scratch。Dynamic没有DAG row、第二owner表或全局scratch；MU variant由原字段
producer直接写入，部分prepare Err不读payload、不arm、不假消费。新增raw allocation
guard仅为cfg(test)夹具的Box/raw别名修复，其init标记不进入生产状态；最终完整Storage
按原resident/boot Drop回收，v15无Drop误断言4FAIL保留。

同一v4的600输入/8变592同：formal1539/default1166均0fail/0filtered、原ignored5/4，
另C4/RV64 lib check及release代码生成RC0。独立核真实ASM/LLVM和.stack_sizes ULEB128，
Dynamic handler224B、rootless producer608B、Life字段producer8912B、finish416B、切栈后
tail352B；handler仅120/56B局部alloca，tag直接写global scratch，没有大Plan临时。
handler、rootless producer、finish与tail无memcpy/memset调用；Life字段producer仍10个
memcpy，不作全链零copy结论。

compiler实际Dynamic类型18704B、原MM/新enum均20336B、scratch25584B/align16、
FormalRuntimeStorage30896128B/align4096。只签本次lib类型与单函数frame，不把frame求和
或Storage大小充当最终linked BSS/全图预算；旧N或a1df的SYSTEM/NORMAL53门不能继承。
Host不执行硬件切栈/CSR，32MiB测试栈不是Native预算。第6/7及第8项实际机器资源、
producer/Guest与M1仍开放；问题、修复、完整pins与边界见[独立复核](20261014-ordinary-progress-review.md#2026-10-17-动态-system-调度与终端接线独立复核)。


### 2026-10-17 PM 后 inactive 动态冻结的局部成本

handoff第6项复用原Live槽、AS-owned lease、PM termination、rootless D90与idle循环；
全表验证后选择，不建owner表或global scratch，不改生产容量。原Life exact WaitId/
WaitCore/publication联合freeze保留，未回收child继续由原MC terminal+ACK门阻退役。

独立核v3六源12hunk可精确逆向恢复efc0；600同源、594未变，新增3测试且旧roster/
ignored不改。formal1542/default1168均0fail/0filtered、原ignored5/4，另C4/RV64 check
和release代码生成RC0；32MiB Host测试栈不计作Native预算。

actual ASM/LLVM与2589项stack records已独立核：inactive24496B/两次196B copy、
selector384B/一次copy、caller32B；Life8912B/10 memcpy、rootless624B、tail336B、
finish448B、handler224B，后四无memcpy/memset。v4的future3728B临时复制已沿原into
producer消除；不复制20336B enum或16项AbortPlan。实际Dynamic18704B、MM/enum20336B、
scratch25584B/align16、storage30896128B/align4096不变。各frame只是该次lib单函数成本，
不求和代称完整图或linked机器预算，也不继承前片608/352/416B的旧frame结论。

第6项仅有限接纳；第7项动态IPC/Device与物理回收尾、第8项完整13根producer、
SYSTEM/NORMAL53门、硬件/Guest及M1仍开放。精确pins、失败历史与测试边界见
[独立复核](20261014-ordinary-progress-review.md#2026-10-17-pm-d90-后-inactive-动态冻结独立复核)。


### 2026-10-17 动态回收候选的实际成本与物理尾边界

第7项有限接续复用原bound exit、Root eligibility、AS-owned lease与captured MC/MM
退出事实；IPC/Device/dynamic AS共用完整只读验证，不新增owner表、游标/global scratch、
ABI或容量。删除普通child内核提前completion ACK，保PendingAck与原allocator背压。
真实PM DeathJournal/typed ACK仍开放，不因World手工ACK签槽复用交付。

七源23hunk可精确逆向恢复db7b，600同源/593未变；新增6测试、原roster/ignored保留。
formal1548/default1170、0fail/0filtered、原ignored5/4，C4/RV64 check及release代码生成
通过。Runtime实际typed IPC/Device receipt→D130，与另一World五页Release/ACK→closure/
MC退役/PendingAck不在同一namespace，不能拼为完整生产物理尾。

独立核actual ASM/LLVM及2593 stack records的13个exact symbols。共同selector5360B/
14 memcpy、IPC14512B/14、Device2896B/5、dynamic AS方法2592B/4；48B/2只是其迭代
closure。inactive24496B/caller32B，原Life8912B/10 memcpy、rootless624B、tail336B、
finish448B、handler224B，后四无memcpy/memset。Dynamic18704、MM/enum20336、
scratch25584/align16、Storage30896128/align4096不变，不据此声称全链零copy或完整预算。

原32MiB Host测试栈不是Native资源门；受控Device grants不签真实HS/硬件。第7同Runtime
physical尾/PM交付、第8完整机器53门/Guest及F1/F2/M1仍开放。完整pins、已修过滤/
owner/ACK问题与失败历史见[独立复核](20261014-ordinary-progress-review.md#2026-10-17-动态进程回收与-completion-ack-独立复核)。


### 2026-10-17 同 Runtime 物理释放尾的成本边界

仅两个test源扩展，600公开输入/598同、patch可逆；生产实现/容量/ABI/transport不变。
原Runtime的两个Output、PrivateImage/ZeroedPrivate/Stack沿原typed owner与原D130
五页cursor释放，实际dynamic driver记录closure/退役MC后仍PendingAck。无新增产品
owner表、回收游标或scratch；三场景共用原builder的FnOnce，不捕获跨D90字段mut引用。

本轮实际ASM17361275B / 0f02bb64cc50b8304b4dca8a733a19a9d4eaf382d50c288b78e1aef8e8022287，
与7a实际ASM逐字节相同。实际LLVM58047150B /
282d475fc815e2104128f28afca8e0a1cbc97aae6f1441cc275bdb8246d1ef7d，仅6条metadata行不同。
重新解码2593 stack records/13 exact symbols并核5类compiler布局，report5878B /
87b749d5f9b072091401a517ff5340360dea2f73afa54f8da39e5de3105dcce5。

共同selector5360B/14 memcpy，IPC14512B/14，Device2896B/5，dynamic AS方法2592B/4；
其iterator closure仅48B/2。inactive24496B/2，caller32B；Life8912B/10、rootless624B、
tail336B、finish448B、handler224B，后四无memcpy/memset。Dynamic18704、MM/enum20336、
scratch25584/align16、Storage30896128/align4096与前片相同。这些是本轮actual lib局部
值，不能相加声称完整路径预算、linked BSS或硬件切栈验收。

formal1548/default1170、0fail/0filtered、原ignored5/4及另三项lib门通过；32MiB Host栈
不是Native预算。有限HS adapters绕过Boot固定生产transport、受控Device输入不签真实
Stop；PM journal/typed ACK与第8完整SYSTEM/NORMAL53门/Guest/F1/F2/M1仍开放。
完整执行链、五request/实际工件pins见[独立复核](20261014-ordinary-progress-review.md#2026-10-17-同-runtime-物理释放尾独立复核)。


### 2026-10-18 PM Endpoint Wait 的有限成本接续

本片四源/600输入/596同，只有PM空Receive生产调用与formal PM Wait分流改变；
production_runtime与ipc_core只增执行测试。不新增ABI/权限/容量/owner表/全局回收cursor。
PM保存本地Endpoint sequence，原真实WaitCore决定Immediate或Waiting，不复制PM/VM状态机。

独立核本轮实际Kernel ASM17361589B /
b9d2aa857d28b87c9a7d7da28c44a18c5964cf907fecabc7431c2641449300f7，
LLVM58048416B / eb4ec06fc1b50e0e009ec9694ad6c58354681b0d5ae200137009b3a981367586。
枚举2593 stack records、ULEB核17 exact symbols及calls；新增审查的formal_handle_wait
160B/0memcpy，active_endpoint_wait3104B/16，endpoint_wait_commit2304B/10，
resumable_wait_deschedule112B/0。原五类实际布局Dynamic18704、MM/enum20336、
scratch25584/align16、Storage30896128/align4096保持。本片生产变更不能继承7b ASM逐字
相同结论；当前report7229B / 3cf8d03b425f4df0f28d0550f9997b2d01adf187e53799e0a9e75e896e99e1af。

实际PM ELF64320B / 1d8e63d8b1d9d58507b2f41d158a2d8396690061f24231c560a074d2b6f5e1cd，
PM ASM45614B / b248090274251c150f81981425f1f5aa9644f8a2bfbb550644c11ebd75edfbdc；
binary-crate六个exact symbols独立核：serve1504B/66calls/1memcpy、pm_main624B/52/0、
entry272B/3/1、fail-after112B、fail-before144B、unwind0。实际ELF type3/RV64，
.text33286B、.bss400B，各section/load segment与report一致；
report10714B / 40bdd3a4cf4f9c449f43121efaae989060431be6ed90e128524981ce4c483edd。
linked .stack_sizes569B不同于binary-crate六记录，不能冒充linked全函数/callgraph预算。

九门同600最终输入通过；PM M1 server在mock trap执行，route fixture与真实IPC两交错
是分层机制证据，没有同一实际PM-current Runtime→VM→idle reclaim或Guest整链执行。
32MiB Host栈不代Native预算，单帧不能求和签完整SYSTEM/NORMAL53门。其余Ready负载
下bounded ProgressReclaim、completion交付、生产transport与第8/M1仍开放。
完整pins/失败和7b test库存98→99勘误见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-pm-空-receive-与-endpoint-wait-独立复核)。


### 2026-10-18 PM target capability 的布局与局部 emitted 成本

本片仅为Native21 per-target授予/重放/typed Close前置，完整结论见[逐task/spec复核](20261014-ordinary-progress-review.md#2026-10-18-pm-target-capability-与-native21-独立复核)与[实现证据](20261018-ordinary-pm-target-capability.md)。原D130/IPC/Device容量与生产栈限没有扩张；Host32MiB测试栈不作为生产预算。

final-v5原692公开输入、99变含3删除的Source SHA为`36f59c1fa7fe26707f123899314adc19e5387d3782ed0dc6757ef32f07d373e1`。codegen-v4虽RC0但Cargo fresh没有type-size stdout，分析器拒绝；只touch lib.rs mtime、不改bytes后，codegen-v5用原固定nightly/custom target/release flags实际重跑compiler。新request/日志/保留ASM与LLVM已独立join冻结源，不继承旧N profile结论。

- ASM 17396418B，SHA256 `56d68c066b280e756ba4c9746c20c369ee6c05910a8c23b0338b61f32f9a4c93`；LLVM 58181372B，SHA256 `a217a87f089836cae43bdea4209f87629e952cd886c749a228da8d0cc1038d5c`。
- 2598条实际stack records，独立ULEB解码20个exact symbols并核每项call/memcpy/memset，与report一致；report8241B，SHA256 `e530468f7e8d6781faf677cb115e80f426aa664611daed3afd23b3d283d2a0b4`。原idle-wait片17项均保留且frame/call/copy值不变，不用迭代器closure冒充主方法。
- 7类report布局与实际compiler stdout一致；另直接核Option witness24B。没有全linked机器调用图或BSS验收。

| 实际方法/布局 | 原值 → 本片值 | 可得结论 |
| --- | --- | --- |
| acquire_ordinary_target_process | 新方法：frame224B / calls8 / memcpy-memset0 | 原表issue与permit witness的局部成本 |
| close_process_reclaim_coordinator | 新方法：112B / 3 / 0 | 不访问target arena的本地摘槽成本 |
| formal_handle_pm_capability | 1728→1776B；47→60calls；copy仍5 | dispatch helper无独立define，其alias scopes及Acquire/Close在该真实caller内，不能记零成本 |
| PermitSlot | 344→368B，align8 | 原每permit槽增加24B；没有第二owner registry |
| OrdinaryTargetProcess及Option | 各24B，align8 | witness字段成本已实际测量 |
| FormalRuntimeStorage | 30896128B / align4096，数值相同 | aggregate padding吸收局部增长，不推出linked BSS、image/backing不变 |
| FormalTerminalScratch | 25584B / align16，数值相同 | 不增加第二terminal scratch |
| PreparedGenerationD90 / PreparedBootMmD90 | 各20336B / align8，数值相同 | 原prepared承载形状未增 |
| PreparedOrdinaryDynamicD90 | 18704B / align8，数值相同 | 原动态D90 payload形状未增 |

最终18命令17RC0，单C4既有test cfg编译失败另列，不称全绿。Kernel1555/1174，Shared439/684，SDK20/76，services332/456，PM18/18/11，packaging各437/27原ignored，均无filtered；no-test C4/RV64 Kernel和SDK检查通过。141个最终保留工件与实际日志/request/source pins已独立核，公开corpus83产物及17对等记录和源码清单也已核；这些是有限Host/fixture证据。

`ORDINARY-SYSTEM-SERVICES-C4-TEST-CFG-01`保持独立开放。原packaging的真实PM ELF测试仍需原环境，不能将27个原ignored抹成已执行。完整Native21 13根原producer、SYSTEM/NORMAL53门、bootstrap/runtime全调用图/余量、实际image/backing及Guest仍属第8项；不得把单帧相加或aggregate布局数当成这些验收。D130-K普通PM journal/read/exact ACK、有界主动reclaim及第7/M1 parent仍开放。仅实现agent清理其owned Cargo树，回执毛移除2068520960B非净值；未删除无关缓存。


### 2026-10-18 单 C4 测试 cfg 的有限影响

本片唯一变化位于原cfg(test)测试include，未改变生产布局、容量、ABI或feature依赖；完整三组lib验证332/433/456且无过滤。无需借用本片重新签署Kernel/emitted/Guest预算或第7/8项物理回收结论。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-单-c4-测试配置独立复核)。


### 2026-10-18 completion 观察格式的容量边界

本片固定1280B只指历史wire长度，不能代称Rust对象布局、栈帧或复制成本。两新codec/单向投影没有正式production caller，原容量、Native21与回收状态机未改；本轮只完成Host与RV64 lib检查，没有新emitted、linked stack/BSS、机器53门或Guest成本签收。实际PM读/journal接线后须按新caller重新验证预算。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-完整-completion-观察格式独立复核)。


### 2026-10-18 测试签名材料 WIP 与原资源门首拒

唯一机器hunk为公开测试key/id及说明，710输入仅1变；未修改容量、算法或预算。原20calls RC0与17份retained actual（23736824B）绑定只证明本次实际编译/签名产物，packaging完整lib203/23原ignored不构成资源预算证明。原13根Stack/SP门仅PM实际通过_start11728；MM在sort source pin核对时即拒绝，另外11根未执行，不能推导MM超栈或13根全部通过。v2整体RC1、无completed，source-caller未跑。

后继独立审计原sort闭包的5个漂移文件及新增completion模块，保原输入界、descent、unknown拒绝和全部stack/BSS/机器预算。当前testkey与完整输入均保持WIP；真实PM read/journal/progress接线后的成本、完整第7/8、机器53门及Guest/M1仍须自身验收。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-当前-native21-测试签名材料与原-sort-gate-独立复核)。


### 2026-10-18 当前输入原十三根 Stack/SP 联合复核

原v2因sort source pin首拒的RC1保留；独立闭包审计仅两py变化，原sort数量、descent、未知递归/indirect拒绝和预算保持。fresh v3原producer RC0并生成自身completed；13SP的compile/projection/13根共15执行全RC0。Root核185公开输入与139原输出、13行canonical plan/实际ELF/graph LIMIT/最低SP；三份opaque Source/selection未读。SYSTEM Package127728/130800（余3072B）、两MM112272/130800（余18528B）、SYSTEM Assembler117792/131072（余13280B）；其余根均在各自原有效限内。17actual23737144B与原receipt逐一相等，不能用同名Cargo后继产物代替SYSTEM文件。

显式当前manifest/Source目录/seq1的完整source-caller-host为1565pass/5原ignored/0filtered，原formal1560名单保留、原feature另10 caller通过；actual libtest70353872B及完整roster已绑定。它使用原Noop publication，不证明actual PM-current。此片允许关闭测试签名与sort两个输入前置，只签当前静态门；没有新runtime peak、BSS/复制成本或完整53资源门验收。真实PM长期custody、read/journal/progress接线后仍须按自身caller验预算，生产transport/Device、Guest、第7/8及M1继续开放。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-原-sort-闭包与当前输入联合验收独立复核)。

### 2026-10-18 PM endpoint 修复的局部成本与原资源门

退休journal独立五源修复未扩容量/ABI/权限。提取原Wait/StartPrepare joint曾使实际lib局部直接失败链15632→31632B（+16000）；仅加joint inline(always)后恢复原Life6800B、2599 stack records与7布局，dispatcher2448+destroy13200=15648B，仍较原多16B。v1完整证据和最终比较v3均保留；局部测量不代签全图。

final-v2 fresh v7的SYSTEM/NORMAL实际Kernel各执行原完整53门，原body/fixture/51runtime根/预算未改。测得bootstrap65456/65296（原限65536，余80/240）、runtime最大248400/507904、restore0、BSS30904320；30checker inputs与LLVM resolved target、实际Kernel/Boot ELF已绑定。源码712/5改，default1174/4ignored、formal1555/5ignored、whole1567/5ignored均0过滤，完整旧roster保持。188 proof输入的复读范围是117公开actual+68已清理cache原记录+3opaque metadata；不是185公开actual均复读。仅签本修复当前静态成本，实际PM-current/长期custody/progress/read/journal/ACK新caller仍须自身预算与Guest验收。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-pm-endpoint-退休-journal-独立复核)。

### 2026-10-18 PM-current Foundation 的同源成本复核

bcd后四源/713冻结，Host clock observer只替rdtime且保原leaf顺序，没有扩大表、Wait/Audit/LA或生产容量。实际RV64 lib的2599 stack records、25所列方法与7layouts独立解析；PM caller1776/60/5、dispatcher2448/45/4、Acquire224/8/0、Close112/3/0及所列其余指标逐值等于bcd。ASM/LLVM字节有变化，不能用指标相等宣称整份产物相同。

fresh v8原13根Stack/SP与两侧实际Kernel原53项通过；bootstrap65456/65296（原65536限，余80/240）、runtime最大248400/507904、restore0、BSS30904320，原checker body/fixture/预算与30checker输入保持。default1174/4ignored、formal1555/5ignored、whole1568/5ignored均0过滤、原roster保留，仅新增1case。185公开proof输入在cache清理前已完整复读，3opaque仅metadata，139输出匹配；后清缓存不是输入漂移。只签当前Foundation静态成本及有限Host current，不签后继Discover/server/progress/journal/ACK或Guest成本。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-真实-pm-current-授权联合前置独立复核)。

### 2026-10-18 Discover Core 的实际成本与静态边界

713冻结仅四源变化，无容量/ABI/结构字段扩张。实际RV64 lib原25方法仅dynamic AS局部frame2592→2560/calls29→27、generation_resource_terminations5360→5328/calls35→32，copies4/14保持，其他23指标及7layouts精等Foundation，stack_sizes2599→2598。三个新Core方法无生产caller、未发射，不作零成本记录；真实Runtime B/operation接线仍须按自身调用链测量。

共享validator变化后重编当前SYSTEM/NORMAL Kernel，沿用已核v8原Native roots/local profiles/Boot，原argv/env只换owned CARGO_TARGET_DIR。实际两Kernel经完整原580–2456块、30checker/3resolved工具和各53门复核；全部名字/值等Foundation，bootstrap65456/65296（原65536限，余80/240）、runtime max248400/507904、restore0，BSS从actual ELF另算30904320与log一致。不是fresh producer/SP/Source或Guest证明，没有新completed。完整default1182/4ignored、formal1563/5ignored均0过滤，原名单仅各+8；单C4 Host/RV64与release codegen同713源通过。

本片仅关闭ORDINARY-PM-DISCOVER-CORE-01，World真实finalizer正向仍属NoopPublication/Host Objects/scrub seam。实际PM授权与Root/阶段owner join、长期custody/progress/journal→ACK及生产Device/物理transport成本、完整第7/8与M1开放。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-discover-core-独立有限复核)。

### 2026-10-18 Discover Runtime 的实际成本与有限边界

522f7993后三源/713冻结，仅原completion_ref可见性、单Runtime方法和SYSTEM9测试；无ABI/owner/phase表、持久cursor、容量或布局字段扩张。短mut只复制必要504B Term，不复制1144B completion或整Runtime；该源码判断不等于未来机器调用链成本。

本片实际RV64 release31.440s/fresh=false；ASM17415750B/6755dfb694bfc60b625d629406108ae33dc6163e2e4773f0d79c07ff3e9efedd、LLVM58274593B/c169ff04d1c6a979a125c7045dec59f681fb96fc81da7dd83a984ba7e1b145ed精等v4。全部2598原函数在17个panic Location仅line+59的对应重命名后body/frames/direct-call/tail清单精等Core，原25facts/7layouts不变。新Runtime和Core三方法未发射、无RV64 caller，必须记成本未测，不能记零成本；因已发射全体无实际成本变化，本片不重复linked53或producer，也不继承Core53为本片current验收。

default1182/4原ignored、formal1563/5原ignored与whole1578/5原ignored均0filter；完整Counter分别1186/1568等Core、1583等Foundation1573+Core8+Runtime2。Host三种为cached artifacts真实全量执行，单C4 Host/RV64亦fresh=true复用，release codegen实际重发射。保留v8原Native/Boot/profiles且逐一核deps；opaque仅metadata。测试通过只签有限Runtime授权/Host五页typed closure，不是实际PM server、硬件SATP、非空Device transport或其他Ready负载下主动progress。

原v2 AS断言失败、v4非Foundation RNG负控完整失败保留；v5只纠正测试并保合法RNG Active与Audit Foundation Unhealthy正负路径，旧case体/属性不变、header有修改。PM实际custody/operation/有界progress/full journal→typed ACK的新caller、生产Device/Boot backing及Guest/完整第7/8/M1须按自身成本和真实闭环验收。独立文档债M1-ROOT-HEALTH-DOCS-01保持开放，不在本片改变策略/正文。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-discover-runtime-授权联合独立有限复核)。

### 2026-10-18 M1 Root 健康文档修正的成本边界

本片独立M1-ROOT-HEALTH-DOCS-01只改两架构正文、证据和handoff；713公开输入逐份同Runtime map、两权威不变，没有Rust/ABI/profile/topology或容量变化。只签17hunk文义、反向恢复、Root4/42links/strict2；不运行Cargo/RV64/机器资源/Guest，不从上片绿色推导本片新成本。原PM §2.15.5完整DeathJournal/ACK/持久消费/满日志背压及健康升级逐字保留；单Assembler与Foundation/Seed故障分类修正不添加新表或恢复机制。

v1遗漏router理由经review退回，v2补Foundation loss与Seed exact ledger/依赖closure，保generic BootRoot D90拒绝。后续真实PM Acquire/custody、主动progress/journal→ACK及生产Device/Boot backing调用链仍须自身成本与闭环验收，完整第7/8和M1不因此关闭。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-m1-root-健康文档债务独立关闭)。

### 2026-10-18 PM target custody 的实际成本与容量边界

32f53f37后713源仅PM变，原HandleTable32与生产process容量未扩。32项Option只为本地cap观察，不增加owner/phase registry；本片未测Option布局，不能从两个u64或frame差写成512B。满cache与Receive满表均背压，现无target Close/槽回收consumer，不能声称满载可持续启动。

新v9 actual两role PM ELF64192B/f0a0094a…，较原保留v8 63536B增加656B；serve frame1504→2128(+624)，pm_main624保持，新outline96。两个role分别原graph最大depth11728保持，原SP有效限65264（mapped65536/top65520/pad256）；13-root原完整静态proof通过，185公开输入与139输出在清理前已逐份复读、3protected仅metadata。17原artifact normalPM/MM fresh=true、其余15false；三个system Cargo basename随后覆盖，以保留inputs/原receipt/postbinding绑定，不假称当前Cargo版本。producer711/audit713差两sort.py，均含2pyc。

原checker81777B整块、30inputs/3resolved工具、两当前Kernel/Boot实际ELF与两侧各53完整名/值已独立核对且精等Core。bootstrap65456/65296（65536限，余80/240）、runtime最大248400/507904、restore0；actual .bss两侧30904320。PM五组完整Host22/22/22/15/15，旧30name保留/13body合法改，current新v9 SourceCaller1578PASS/5原ignored/0filter，完整1583Counter等Runtime-v5，新actual libtest71160480B/d8d63b61… fresh=false。原失败未过滤或覆盖。

只签本片实际静态成本和有限client策略；局部帧不是动态峰值，Host mock不是实际PM ecall。Foundation loss后alive PM仍持Pending的整代收口归原AS-MOVE-PUBLISH/2.1y.3与handoff6/8继续验，不能由健康代progress覆盖。Native22/active bounded progress/full journal→exact ACK/Assembler durable consume、生产Device/Boot transport、完整第7/8与Guest/M1仍须自身成本与资源释放闭环验收。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-pm-target-custody-独立有限复核)。

### 2026-10-18 Native22 Discover 的实际成本与静态覆盖边界

ORDINARY-PM-DISCOVER-WIRE-01同片真实wire/SDK/PM consumer及Native22；不扩ProcessSelf2/known mask0x3、14 Process槽、32 PM cache、其它revision/预算。当前有限目标仅System。原positive由producer重建，sort仅cfg(test)整模块pin更新、73行其余72与原公式/递归/失败门保持。最终17完整Host6209PASS/63原ignored/0filter，whole-v7 1580PASS/5原ignored/0filter，完整旧roster保留；原失败分层保留。

fresh v13原20calls/13SP及公开185 inputs/139 outputs、16ELF/21receipt实际绑定。两PM各64896B/8880a05a2a287052de9490c7e8c083981ee23ab83ace0cae0a0815a50f372254，较Native21增704B；serve frame2128→2336(+208)，main624/outline96保持，SDK emitted builder128/decoder64。两侧原完整graph depth11728保持≤effective65264，13 projection保持；helper局部0不当整体零成本，未测Option/cache layout或runtime peak。满cache仅背压，尚无typed target Close/槽回收持续前进结论。

两Kernel原53门逐名逐值保持，bootstrap65456/65296、runtime最大248400、restore0、.bss30904320。原51runtime roots不覆盖既有PM Acquire/typed Close及新直接Discover，53门不代签两branch；新独立M1-PM-STATIC-ROOT-COVERAGE-01保持[ ]。当前Wire对新Discover另从final actual-linked完整图、原AWK正向19552及两类负控各侧RC1补完整closure，原所有非ROOT行/boundary/recursion/limit不动；actual stack reload/entry assembly retained0，dispatcher prefix1008，总20560，按原runtime507904+prefix16384分账，不搬预算。v9 sidecar正确解析51 roots含37mangled、2240可达，两actual routes仍不达，修正v8 BFS元数据不影响原正向AWK。静态覆盖债不混称运行失败或新Acquire回归。

只签本片静态成本、有限Host真实内链与PM协议；不代签Guest、硬件transport、健康active progress、完整journal→exact ACK/持久consume、原Unhealthy+Pending整代尾及M1。下一独立change先补两enforced roots与负控，再继续真实ExitOperationId/单目标progress。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-native22-pm-discover-wire-独立有限复核)。

### 2026-10-18 PM 静态根覆盖成本边界

M1-PM-STATIC-ROOT-COVERAGE-01仅最小改原checker roots和membership invariant；713产品输入/实际ELF/ABI/profile/容量均不变，无新Cargo构建。原51 runtime+bootstrap+restore共53项完整保持，新增两runtime后55项；新完整checker在保留v13 actual双Kernel/Boot重执行，两侧原name/value/multiplicity保持，capability98240B/Discover19552B。全部原graph行除增加两ROOT外按序精等，496KiB runtime/16KiB prefix、5boundary、recursion、完整fixtures与所有失败门不放宽。

实际共同dispatcher prefix1008B保原16KiB域，两分支完整路径分别99248B/20560B，runtime分别98240B/19552B落原507904域；原bootstrap65456/65296、runtime max248400、restore0/.bss30904320保持。绑定未变actual ELF/公开compiler receipt/dep-info与Wire v8 asm proof，不声称再次测量或fresh机器producer。24实际图控制4正向/20预期失败，平衡53负控隔离两个exact1条件，52/54隔离total，深层missing-size/UNKNOWN按原AWK失败；不记动态峰值或Guest结论。

只关闭这项静态覆盖债。健康PM active progress/真实ExitOperationId观察、full journal→exact ACK/持久consume/typed Close、Unhealthy+Pending整代收口和生产transport/Guest/完整第7/8/M1仍须自身成本及执行闭环。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-pm-静态根覆盖独立关闭)。

### 2026-10-18 ordinary observation Core 成本边界

ORDINARY-PM-RECLAIM-OBSERVATION-CORE-01 仅原Lifecycle短借用enum与原slot/tombstone校验，无持久owner/phase/cursor或整份Completion拷贝，无ABI22/profile/容量/ACK/Close变化。exact old generation tombstone 优先，ACK不擦历史，新完成覆盖后旧raw stale。原Discover共用的bound_completion已发射FUNC448B/local0，可达节点81→82；不能把整个改动称未发射或零成本。新reader/enum仅在保存FUNC/SIZE/PM符号inventory不见，未来生产caller成本未测。

当前新producer20calls/13Native与两新Kernel完整55门/旧fixtures全部通过；原55(name,value,multiplicity)保持，capability98240、Discover19552、runtime max248400、bootstrap65456/65296、restore0、BSS30904320。thin dispatcher112、Runtime Discover1584、actual prefix1008均实测原域；未新增预算，保持原507904 runtime/16384 prefix、53runtime roots/5boundary/递归与失败门。Kernel文件+296/+304/.text各-504/.rodata各+8，Boot.text+48而总size同；graph不是逐字同，prefix结构/frame同而部分jalr relocation不同。Boot.data逐字同/BSS同，rodata尺寸同hash变。Native13/39输出与PM64896B/8880a05a…、depth11728≤65264保持，不从这些静态值推动态峰值或Rust布局。

完整default1190/4原ignored、formal1571/5、SourceCaller1587/5/0filtered、506.979s；全旧roster/多重度/reason/3should-panic仅加7项。Host保存Mach-O arm64不作RV64/Guest；World用MM/BootRoot/Host scrub seam，不能代签current PM reader/生产HS/active progress。只关闭Core前置，其他Runtime阶段物理join、bulk/wakes/bounded step/lease Unknown/sequence、full journal→ACK/持久consume/typedClose、Unhealthy+Pending整代尾、生产transport/第7/8/Guest/M1继续开放。见[实施证据](20261018-ordinary-pm-reclaim-observation-core.md)。

### 2026-10-18 ordinary reclaim observation Runtime 成本边界

ORDINARY-PM-RECLAIM-OBSERVATION-RUNTIME-01 仅原creator/Runtime/formal-current三源，同gateactual current/sealed PM、canonical Coord target、实际Root双向/完整workspace与各阶段原physical owner联合；返回三既有小字段。Prepared/StartFailed原permit派生/epoch/seal，Live/Term旧physical preflight，ACK历史不重建已退休lease。无新持久owner/phase/cursor、整份Completion拷贝或ABI22/profile/容量/active step。bareStartFailed仅原typedFailurePending中间态，不伪exit/新增epoch owner。

最终candidate5完整default1190/4原ignored、formal1571/5、sourcecaller1590/5，均0fail/0filtered；完整旧名单/reason/多重度/3should-panic保持，仅sourcecaller加三项。当前fresh原producer20calls/Native13与两Kernel55门/fixtures通过，旧55逐项保持，capability98240、Discover19552、runtime max248400、bootstrap65456/65296、restore0、BSS30904320。保持53runtime roots/5boundary/原507904+16384预算、递归与失败门；未给未来step空占root。actual prefix1008、Discover1584/thin112/sharedbound448-frame0保持。Kernel文件各+48B而text/rodata/data bytes+SHA同Core、BSS大小同，Boot总size同/text-88B/rodata同size异hash/data逐字同/BSS同；Native13/39输出与PM64896B/8880a05a…/depth11728≤65264保持。

新observer/helper在已保存Kernel完整FUNC/SIZE/PM symbol-stack inventories不见生产发射符号，仅有界缺席，不排除inline/改名；未来生产caller成本未测，不叫零成本。无Rust struct布局/runtime峰值/Guest验收。Host current内链仍原HS/SATP/ACK seam、空IPC/无Device，不代签实际PM trap/Assem完整终态。正式child1不改，v4非法第二LA准备失败保留，v5单Permit.process负控不独立复现双真实owner替换。仅本Runtime联合前置关闭，active bulk/wakes/step/lease Unknown/sequence、full journal→ACK/持久consume/typedClose、原LA-Close任务、Unhealthy+Pending尾/生产transport/Device/第7/8/Guest/M1保持开放。见[实施证据](20261018-ordinary-pm-reclaim-observation-runtime.md)。

### 2026-10-18 terminal bulk execution 成本边界

ORDINARY-TERMINAL-BULK-EXECUTION-01 接ff0561d6，仅原Lifecycle bulk execution/terminal mapping、原formal-runtime联合测试及原child测试helper；短Terminal projection由同gate actual非Copy五元组+原exact Term构造，绑定Process generation/真实exit/epoch/AS，不增持久owner/phase/cursor或整份Term/Completion拷贝。current peer仅Live exact单hart、Frozen仅selected target且active0；第三方current保两参与AS inactive。prepare/revalidate同核原identity/phase/active及原execution引用。普通Current/is_current_space及Published-only terminal/publication不放Frozen，新mode在view lookup前拒旧入口；全局inactive driver/current位不改。原phase-exact views/digest/RP/VM逐页reservation/dual-AS lease/逆序abort/shootdown保留，无新receipt mint或survivor-wake caller。本地effect前仅prepare/revalidate/rollback，不消除外部HS Unknown。仅startup-and-exit D90原局部合同同步为新terminal-only例外，authority5精等，ABI22/profile/容量/checker预算/roots/fixtures不改。

全新原producer-v2 20calls/Native13与当前两Kernel完整55门/原fixtures通过，55 name/value/multiplicity精等已提交Runtime-v5（53runtime ROOT+bootstrap+restore，不叫55runtime roots），runtime max248400、capability98240/Discover19552、bootstrap65456/65296/restore0；原507904+16384预算/5boundary/递归/失败门保持。SYSTEM实际ELF3195192/5a926fdd…比Runtime-v5+5024B，NORMAL3179632/af988fac…+5032B；两Kernel .text各+2096B，rodata/data逐字同、BSS size30904320同（NOBITS无SHA）。Boot总size991248/text size511800保持而text/rodata SHA变化，data逐字同、BSS同；PM64896/8880a05a…逐字同。共同validate_terminal_bulk_execution在两Kernel已实际发射FUNC text804B/frame224B（非closure depth），bulk_terminal_views text294B与permits_frozen text146B也已发射，.stack_sizes各+40B，原完整CALL图14个原runtime ROOT可达共同validator且已由53根覆盖，不增root/预签未来caller；新prepare_for_reclaim/revalidate_reclaim/terminal_projection/target_identity独立名称未见只限inventory、不排除inline/改名，旧路径成本已变化，不能称整片零成本；不外推未来PMcaller/Rust布局/runtime峰值/Guest。

最终candidate-v5三源变710同/713公共source，producer711及22publicinputs/opaque stat稳定，仅原producer和compiled Rust parser消费opaque。完整default1190P4原ignored、formal1574P5原ignored、SourceCaller1593P5原ignored/0fail/0filtered（Source 539.121090s），旧全Counter/name/result/完整ignored reason/3shouldpanic/多重度保留，仅formal与Source各加三项。actual saved Mach-O与Cargo fresh=false/Compiling绑定。v1有限/v2第二window overlap导致负控前caseFAIL/v3filtered3P只作准备；v4 default testcrate E0433编译FAIL，0binary/0harness，不叫caseFAIL；v5仅收紧6helper C4 test cfg后跑新门。原v4 producer不代签v5。producer-v2 request audit_candidate陈旧字段不参与wrapper build/assert，原request/receipt保留，immutable binding correction核当前candidate/source/21receipts/17compiler saved output及17saved dep-info；candidate_source/patch与actual713/711正确，不称原错误字段正确或为metadata重跑。成本author首版曾仅覆写自己的v5报告再按打印恢复，无逐字备份不称原报告immutable；未写产品/producer receipts或saved ELF/.d，Root实核63public pins全同，以另建v5-v2/incident更正，不沿mutable cache路径冒认system saved输出。

同一次原genuine Runtime current/Publication/VM/Lifecycle+actual FaultDispatch views+双页RP/custody，12组合=2share×owner/provider target×currentpeer/第三方otherLiveinactive/双Frozen；各组合独立新allocation、原Buffer Cancel终态prepare/revalidate/abort/retry/commit，不是IpcAuthority ProviderDead winner/完整Pending消费。负控实际执行Process/exit/epoch/AS/view/digest、supplied与actual frame/stack、active集合/VM pool压力回滚及旧入口零view lookup。provider-target是同实例原nonFoundation Root typedD90，只验generic Life VM，不授普通PM Root权限；原provider BootWired准入guard保持，不代签ServicePager动态provider准入。第三项独立无bulk测试真实六页D90/inactiveD130/backing callback/全部page先闭合再window ACK/CompletionPendingAck，不能拼成同实例完整IPC→D130物理尾。有限Host MMbinding/Invocation publication、HS/SATP/backing seams明确，无真实MM profile请求/FIFO/BorrowScope/wakes consumer/生产transport/Guest。

只关闭terminal execution/VM前置。actual PM单target bounded step/原lease Unknown exact retry/真实sequence、survivor-wake caller、caller-owner死亡且provider Live/Pending bulk的独立typed终态责任、full journal先收→exact ACK/Assembler持久consume/typedClose、Unhealthy+Pending尾、生产HS-HiveBase/PLIC/DMA联合执行/Device、原第7/8/F1/F2/Guest/M1继续开放。见[实施证据](20261018-ordinary-terminal-bulk-execution.md)。

### 2026-10-18 terminal bulk 两处规范同步

ORDINARY-TERMINAL-BULK-CONTRACT-SYNC-01 接4b5b7d，仅修上片规范同步漏项：IPC三入口/第三AS全拒与ASMemory“有且仅有三种”原排他表述限域普通Current/原Quiescent，并链接已有startup D90 terminal-only例外。currentpeer仍Live/exact单hart、selectedFrozen active0，第三方两参与AS inactive；普通Current拒Frozen，原全局inactive driver/IPC provider-death step3、lease/PTE/RP/custody/wake提交序保持。没有新IPC coordinator/survivor-wake caller/SMP或运行失败主张。两段old/new/full before-after/prefix-suffix精确冻结，713公开输入/原authority6/ABI22/profile/容量/checker精等；本片docs-only，无新编译/producer/执行测试或缓存，原4b5b完整门仅既有同源记录，按links/2strict/diff/exact CAS/tree验。仅DocSync关闭，healthy/owner-client/progress-sequence/wakes/Device-HS/fulljournal先收→ACK/持久consume/typedClose/Unhealthy+Pending/第7/8/Guest/M1仍开放。见[同步证据](20261018-terminal-bulk-contract-sync.md)。

### 2026-10-18 active PM 单目标非 bulk provider IPC 阶段

ORDINARY-ACTIVE-PROVIDER-IPC-STEP-01 接9a2cdd9e，仅3Rust/713中710精保、authority8/ABI22/policy/profile/容量/checker冻结。复用sealed/current PM五元组、canonical Coord target handle、非Root System/workspace/原MC-AS-Term验证，再借原Observation只准ExitPending/Reclaiming+exactexit；全provider残留bulk先UnsupportedOperation（仅源码顺序核验，无actual Published分支执行），不回Quiescent。无bulk才复用原Life leaf一份ProviderDead/request reservation或BorrowScope，再同gate即时WaitCore/Formal Ready；PM current/VMactive不清，原final FIFO/opaque receipt与重试保持。新2methods仅SourceCaller，主method实际未Receive/已Receive两状态；Endpoint/sticky/Live handle/policy及SATP为Host输入，不签生产发布joint/新Native caller。拒绝断言只查Term/table/Pending/wait/IPCclosure/current等选定不变量，非全Runtime快照；FIFO单元素非排序矩阵。完整default1190P4I/formal1574P5I/freshSource1595P5I均0filter，旧名单/理由/3shouldpanic/多重度保持、Source仅+2；新原producer20calls/Native13、双55通过，17compiler→saved/17.d与63public绑定。13Native逐字同，双Kernel指定section字节同、SYSTEM file+8；Boot.text+88/selfmanifest+48如实保留，737physical/732raw与有损demangled字典722区分；新两入口未发射，未来caller成本未测。cost旧4b5标签由独立erratum排除并绑定actual9a2+candidate6，不覆原报告。诊断1命令拒绝/2–4编译FAIL无binary；5/6各1P1F保原raw+binary，5误用非joint Permit Close、6误把lower D130 prepare当Runtime IPC barrier；7filtered2P只准备，完整门另签。D130替代断言只签active旧physical gate WrongState，不能归因IPC receipt或拼active物理全闭环；原inactive receipt test独立保留。仅本非bulk provider阶段关闭，healthy/wire/真sequence/公平、生产Endpoint-sticky note、dynamic bulk admission note、owner-client、Device/HS/PLIC/DMA、active D130/backings/fulljournal先收→ACK/持久consume/typedClose/Unhealthy+Pending/第7/8/Guest/M1全部开放。见[实施证据](20261018-active-provider-ipc-step.md)。

### 2026-10-18 Native23 active reclaim wire 有限关闭

ORDINARY-PM-ACTIVE-RECLAIM-WIRE-01 以11f827cd为基底完成有限审查。Native23的正式decoder/SDK/formal PM路由与实际PM client同时接线，仍核sealed/current PM、canonical Coord4和非Root System/workspace/原MC-AS-Term。Progress先核exact exit，再核expected sequence；旧expected与Completed只读。计数留在原ExitRecord/SlotTombstone，沿原IPC/Device closure、D130、Output/Private、typed page与finalizer提交点确认，不建第二owner/journal；unknown或sequence不变不能推出底层无效果。只对支持cohort每次确认至多一单位，原idle全局inactive门保持。

同一genuine Source Runtime的新Native route用例实际完成provider Pending Invocation/BorrowScope/FIFO/WaitCore与Ready wake，另一个无Device用例经active D130、原Output/Private Release/ACK、逐页闭合和MC retirement到CompletionPendingAck，保PM current与实际Ready survivor；HS lost response和旧expected replay按原identity保留。真实PM client全量测试与SDK→formal同Runtime测试是分层证据，不拼接为实际Native PM binary与Kernel动态联跑。

13个完整Host profiles及fresh Native23 Source全库均RC0/0filtered，旧名称、状态、多重度、ignored理由和3个should-panic保持；default1193P4I、formal1582P5I、Source1605P5I。原producer-v4完成20calls/21public receipts，17保存objects/17.d和Native13实物匹配。双Kernel各保旧55加一个共用outer dispatcher，总56根；bootstrap SYSTEM64224B/NORMAL64064B，runtime最深248432B。原64KiB bootstrap、507904B runtime和16KiB prefix预算及拒绝fixtures未放宽，outer16B/with_clock672B与双PM调用链实际发射。

本片真实SYSTEM bootstrap曾65584B超过65536B，完整失败谱系保留；只读preflight改借原ExitRecord的两行修复经最终双门复验。实际16组ELF成本核实：双Kernel .text各+15020B/.rodata+42B/.bss+4096B，双PM .text各+3002B/BSS不变，Boot .text-48B。737 physical/725 raw distinct/722 demangled是本次保存Boot实物重算；旧732摘要无法复现，不作为本片依据。raw records、显示名与有损字典不混用，不由缺名推零成本或函数删除。

冻结v2索引453392B/9a15445b53146294170742671835516ed5a48a297f0b0d557c464b5a96466e39的133当前blobs、131旧preimages、713输入、authority6与全部证据匹配；纯内存逆patch重建原tree7735e9948c78679d9962378539b39ce602eb004e，未扩产品范围。Source保存.d的13412B/fd9cebaf3248c02604d97a8ab2ff7a73d36a05258327ce0b26e20cef2cfc266a为最终索引后补绑定，不改原receipt。外部Source/raw/私钥/private handoff未读或hash，原producer/compiled Rust消费与agent stat分开。

只关闭本WIRE有限child。Device现为新wire静态真实责任门，未完成者Unsupported；原typed Device阳性仍是inactive driver+controlled HS grants，没有active Native23 Device阳性或硬件闭环。生产provider/sticky、owner/client、ordinary bulk、full Completion→PM DeathJournal先收→exact ACK→Assembler持久consume→typed Close、日志满Unhealthy和Unhealthy+Pending全代尾、父7/8/Guest/M1及FORMAL-DEFAULT-KERNEL-ABI-PIN-01继续开放。 见[实施与失败谱系](20261018-ordinary-pm-active-reclaim-wire.md)。

### 2026-10-18 默认 Kernel ABI metadata 有限关闭

FORMAL-DEFAULT-KERNEL-ABI-PIN-01 以dff4b4ab为基底完成独立有限复核。产品仅将verify-formal-abi.sh默认ELF metadata中的literal12换为现有awk读取Shared唯一decimal const、count==1后格式化16位hex并交原expect_absolute_symbol；其余七项metadata和脚本全部其他字节不变，Shared/main.rs/entry.S及预算不变。3文件冻结补丁在内存逆向后重建原tree815bee0344574226200add8fee56baa1770b692d，原2文件前像精等。

原fresh stable默认producer按原riscv64gc/default features/linker/panic参数RC0，保存ELF1493592B/42538a43aafb36c17f2510ff3b7523b0ed83346eb34a61982686bc7d6f5e5b55和.d10385B/ee8e132fa94ea8b059eea48cf3878d48a338d95d9e807fe461514eae6174b0de。reviewer直接解析该ELF64/RISC-V的符号表，八项唯一绝对符号为23/1/0/1/2/24/24/32，与实际nm及原完整八符号检查段一致。正向RC0；同nm仅改revision为22、12或缺失均RC1，Shared声明缺失/重复均RC1，六份wrapper与原段的控制差异逐字核实；ELF未patch，syntax RC0。

冻结索引146118B/16930afc6e77055e10575f8e066978185e63e8088d8115b509c4614df7e5de50绑定713当前输入、authority7、review4前像和51份公开证据，均核验匹配；两项strict与diffcheck既存日志RC0。只关闭本既有checker子项，不代签完整verify脚本、C3/C4资源、默认Kernel运行、Guest/M1；第7项healthy/provider、owner-client、bulk、active Device、full Completion→DeathJournal先收→exact ACK→Assembler持久consume→typed Close及Unhealthy尾仍开放。见[实施证据](20261018-default-kernel-abi-pin.md)。

### 2026-10-18 PM Completion custody 有限分片登记（实施未开始）

在既有未勾ORDINARY-DYNAMIC-COMPLETION-ACK-01下登记ORDINARY-PM-COMPLETION-CUSTODY-01；父项、Assembler持久consume/typedClose、provider/owner-client/bulk/active Device、Unhealthy整代尾与第7/8/Guest/M1继续开放。本片目标是同一原Coord4 Process入口Native24 full1280 read→PM原32targets row接受完整DeathJournal事实→原exact ACK；记录与cap在未来Assembler持久确认消费前不删除/覆盖/Close，不造kernel death log或第二owner表。

设计v1在实施前被审查发现通用current-user-range只允许480B，原1280方案不可用；v2改fixed typed completion permit复用private bounded proof，不抬generic480/Audit656。Read三word[1280,ObjectRef slot,gen]与完整DTO/exactexit/缓存原lifecycle epoch核等，local RawHandle不作ObjectRef。ACK明确区分Acknowledged与strict-newer bound Completion的HistoryReplaced只读stale分类；后者不证明旧exit或ACK成功，只能被已有完整旧journal、同cap/exit且ACK-pending的client接受，不吞普通StaleHandle。两原生产mint链与samegate当前五元组/local canonical grant/clock/publication证明保持，不另存context副本。

复用原单static输出窗并固定VA/storage address跨unknown，Host copy与decoder看到同一独占窗。32row正文40960B按同一local owner的MaybeUninit body bank原位保留，不by-value整数组拷贝；实际双PM64KiB/SP65264及原页/Native13/双Kernel56门与成本必须通过，不增预算。最后一row接受后即Full/noACK→原PM自身ExitDeclare；profile HTable先满与client满日志/PM退出机制分层，不拼为实际32日志满联跑。PM RAM held custody不是跨PM重启持久恢复，无同代PM热接管。

实施基底34d9a925。本地不可变设计design-v2.md13763B/e4e54efe11e37b88781c8301fe829e5f99bf1a3034f465ccaeba0c2b2f69c357及scope-v1.json155594B/0ff2e2187cdc86a7e7c8b9857480061d740a2a4906b160975d62b534f917538b位于target/evidence/m1-20261018/ordinary-completion-delivery-design-v1/。scope117原前像+3新路径，原D130/Native23/verify/AWK/预算冻结。完整旧Host/Source rosters、真实同Runtime共享client、原producer20call/Native13/dual56、fresh default24八符号段与实际成本是后续验收条件；本登记不签实现或资源通过。

### 2026-10-18 Native24 PM Completion custody 有限完成

仅关闭ORDINARY-PM-COMPLETION-CUSTODY-01。实际原Process Coord4上的full1280 Read→同一个PM32target row先接受完整事实/checked序号→后继turn exact ACK已接线；unknown Read保持原VA/storage及deadline后的独占窗口，最后行Full/noACK，原PM自身ExitDeclare/Unhealthy屏障分层执行。HistoryReplaced只接受actual bound strictly-newer Completion的只读分类，仅原完整旧journal+同cap/exit ACK-pending可消费，绝非ACK/absence/Close成功；记录和cap继续保留。无新grant来源/owner表/kernel journal，无heap/global body bank，原MaybeUninit local bank逐行原位保管。

最终714输入freeze b1a344324092ad7047c3dc5a0bb5e753f75a510fd489e37af6ea2747ce166e4b，117原路径+3新路径严格scope。原13完整Host profiles全RC0/0filtered；packaging两个完整36harness各437P27I采用修正已有离线source配置后的重跑，首次3失败保留。新增PM共享lib335P全通过。完整Source caller1609P/0F/5原I/0filtered，原1610行Counter/ignored理由/3shouldpanic/多重度全保留，新增4项。五PM profiles唯一获准旧名替换保留原32个Completed夹具与64 Observe/Progress，加32Read+31ACK=127call，最后Full不ACK/Close；不是所有旧名不变。旧Pending夹具方案被拒、timeout窗修复与Runtime夹具失败保留。

fresh原producer20calls/21公开stage/17实际compiled objects+.d，712source/714audit同源稳定，request658810f5及其仅描述性metadata correction92f6c08b分别保存。Native13原15执行全通过，双PM实际depth53824<=65264、映射65536不变。原双Kernel54runtime+bootstrap+restore各56门全通过：bootstrap64224/64064，outer109504，runtime最大248432；完整原ROOT/预算/fixtures不动。同批16对公开ELF相对Native23 A4逐section/符号/stack核实，Kernel每侧.text+9288/.rodata+8，PM每侧.text+18298/.rodata+8/.bss+880；新inner实际self1776但不增ROOT。默认Native24 fresh Kernel原准确8符号metadata与全部负控/syntax通过，不宣称完整verify脚本或runtime。public fixtures/goldens/catalog均沿原producer/独立序列化重建，sort仅获准精确pins和新module登记。

完整scope/当前714/117preimages+3new/root staged patch/registration差分、task-spec map、全部原日志/二进制/.d、失败谱系和两OpenSpec strict/diffcheck/链接审计由target/evidence/m1-20261018/ordinary-completion-delivery-design-v1/final-candidate-v1/index.json（564359B/454c3f3802c94ef06c6cc138d644161d7df965e24c9b80d29ef922d9b20fad8d）绑定。成本report882697B/1a73c9891c4810032ea4cd2e218e4766594ad820a2390e67a3b2d3616d4b058c；Source receipt f4d64e1e、roster ec6f4d56。原cost首轮拒绝源于上一独立ABI-pin commit，精确新旧verifier的原82503B linkedblock逐字节相同，保留失败而不改门。

Assembler持久consume/确认→typedClose/行回收、PM跨死亡持久恢复、active Device、provider/sticky publication、owner-client/bulk、完整Unhealthy+Pending尾仍未完成；DYNAMIC父项、第7/8、Guest/M1均保持未勾。PM client与genuine Runtime是分层证据，未动态联跑真实Native PM binary/Kernel，不声称实际profile32日志满。agent未读取/hash外部Source/raw/key/private handoff，Native13三项opaque仅stat；清理只限push后已结束owned cache，保存公开证据和人类备份。

实施细节与精确边界见[Native24 Completion custody](20261018-ordinary-pm-completion-custody.md)。

### 2026-10-18 Creating Output Prepare屏障：已有同源机制有限完成

只关闭既有ORDINARY-CREATING-OUTPUT-BARRIER-01；旧445c漏settle已在551修正，当前生产每次单步Provision后、传播结果前settle。本片只做同源证据映射/文档归档，无产品/测试/ABI/机器输入/预算变化，无新build、测试、producer或缓存；不把旧漏调用称当前仍缺或Guest失败。

当前714份输入逐项精等原C/final-host-matrix-v1/source-freeze.json（b1a34432），原formal1583P/0F/5原I/0filtered和完整Source1609P/0F/5原I/0filtered均实际完成；原request的基底/时间/命令/环境保持不变，不重标为fresh c316运行。现有四方法各在两原完整stdout恰一个OK，保存原binary/.d/roster与前后稳定回执。连续窗口方法实际注入首VirtualPrepare unknown，unknown期拒Output1，same-operation Prepare重放2次后Output0→Output1→Private materialize/init，原三backing cleanup/creatorcancel/终局ACK恢复pool/table/reservation；另批量fixture分别Virtual/CachePrepare unknown，四原admission拒绝、Release/两ACK unknown保owner；SourceNoOwner fixture保exact原tag穿pending/settle/retire并有3个identity负控。单步recheck/Prepare/Commit/materialize重放为第四独立方法。

两custody中的Prepare始终保留屏障；Unsent只在未进入Closing/PhysicallyClosed时阻挡，已关闭未发送项无需等Prepare。可结算时只清Prepare门并恢复原SourceNoOwner tag，Commit/materialize/Close/ACK仍留原owner，这是原代码静态性质。没有在unknown期直接尝试Private，也没有将unknownCommit/materialize和新birth专门联跑，不能把四fixture拼成此类证据。controlled HS transports不是实际FrameLedger/hardware，机制测试不经RV64 current-MM dispatcher。完整creating/MM wire、实际dispatcher/HS/Guest及父项继续开放。

文档基底c3167b5e；冻结候选target/evidence/m1-20261018/ordinary-creating-output-barrier-design-v1/final-candidate-v2/index.json（21275B/74994f42a1030bc75c2e1ded3c30a940194ef37209121d344781e1387528fd9e）绑定2份root文档、精确scope/714同源/只读代码合同、原执行map4da238f4、两strict/diff/link结果。首份文案漏写Unsent阶段例外，review发现后仅纠正design/evidence/append，原v1候选与未消费grant保留并撤销。上一CUSTODY grant已消费，本次只准新的v2 exact-once四账本CAS；其他checkbox与父项不变，不新增清理、不动原产物/opaque/两个原pyc。

具体实施/边界见[Creating Output Prepare有限机制验收](20261018-ordinary-creating-output-barrier.md)。

### 2026-10-18 F2 MM instance 标识域阻断登记

在既有 F2 / 2.1y.3a 下登记 ORDINARY-MM-RUNTIME-INSTANCE-DOMAIN-01，保持未勾。文档基底为 03ebb9de518257a7b27d030259cc94b6ccae7483。本次处理最早普通 SYSTEM launch 的实际交付阻断，不扩大到新的身份表、ABI、argv 或业务 Ready。

独立静态链已核：assembler_catalog::CollectedLaunch.instance 是选中 Action 的 graph-local u16 index；CheckedInputs.instance() 原样透传它。原 RuntimeAssemblyOwner::target 先按该 index 找 InstanceBinding，再取从 1 开始 checked 递增的独立 name；begin_launch 在域内核 selected.instance==binding.index，并把 runtime name 保存在 launch，ordinary_inputs 将其写入 Header.package_instance。complete_checked_layout_with 却把 graph index cast 成 u64 与 runtime name 数值比较；没有该相等合同。修复只删除这一项错误比较，保留完整 checked target/projection/startup/AS/stack 及 Kernel current-MM、原 retained creator 和 LA/MemoryControl 每 effect 的 runtime 名字认证。

当前 Native24 Guest diagnostic v3 观察到 376 events、160 call/reply pairs：真实 Begin(action2) 返回 Building，随后 Cancel(action4) 返回 PhysicalClosed，再 ACK/Query 与 LA Close；所有观察到的 Snapshot 均 canonical Success，未观察到首个 Window Snapshot。原 executor RC1/FAIL 是预定 diagnostic early stop，非启动 PASS、非 timeout；它缩小取消边界，不能单独解码私有 Rust Error 或证明该比较是 Guest 唯一原因。

新增原 fixture 回归 checked_layout_completion_keeps_runtime_instance_names_distinct_from_graph_indices 已在未修复比较时实测红：0 passed / 1 failed / 459 filtered，snapshot_count 0 而期望 1。最终 red-v2 receipt 为 120320B / fd8d698e31384c6b848e2df1f19a738209218000e0f92280ea8fbc979a7a2231，保存实际 libtest binary/.d、两实际源与日志；早期 red-v1 和去掉新增测试中冗余 unsafe 的谱系分别保留。fixture 运行原 Source 检查和 prepare/placement，Begin 是受控 Observation，首 Window Snapshot 预期用 ResourceExhausted 拒绝，只验证 client 边界和原 cancel_requested，不宣称 Kernel 或完整创建成功。

冻结设计为 target/evidence/m1-20261018/ordinary-runtime-instance-domain-v1/design-frozen-v1.md，2270B / 83656f3d7c6b60b7c77c8302da8c4c30858b0ea919f415c0277daea6fa796c5e。完成前按本项冻结的必要矩阵分别提交同 exact 红绿、受影响 Host、fresh 同源 Native/原预算与 Guest 有限推进证据；不重标旧结果，不删除旧测试或扩大预算。此登记不关闭任何现有 checkbox，完整 F2/typed business Ready、真实 ordinary identity/资源尾及 M1 保持开放。已确认的 startup argc=0 与 consumer 要求 argc=1 缺口另列，不混入本项原因或修复。

### 2026-10-18 MM instance 标识域修复独立有限验收

仅 ORDINARY-MM-RUNTIME-INSTANCE-DOMAIN-01 有限完成：3 源/2 root文档的冻结候选与 714 源/520 公开证据独立核等；原一条跨域比较删除、2850B cfg(test) 回归与两 sort hash/注释重绑，原算法/权限/预算保持。exact 红绿、受影响完整服务库460P、fresh原20calls/Native13、双Kernel原54+bootstrap+restore、实际 MM/ELF 成本及 strict SYSTEM9 通过。同源诊断保留真实 FAIL/GDB1/QEMU0：333 call/reply 全同frame/PC+4，9 Window Success + SealLayout Success 越原取消点，随后 Assembler Snapshot160→Assembly14/InvalidDescriptor11→stop；不签 LA StartPrepare、PM Start、ordinary身份/typed Ready 或 F2/M1。SDK StartPrepare 的 Start/Blocking 模式冲突与 argv 缺口均单独后继，本片不修它们。第7项的 active IPC/Device/生产transport、Assembler持久consume/typedClose、Unhealthy整代尾、DYNAMIC父项、第7/8、/app /deps实际运行与M1继续开放。详见[独立有限复核](20261014-ordinary-progress-review.md#2026-10-18-mm-instance-标识域修复独立有限验收)及[实施与证据](20261018-ordinary-mm-runtime-instance-domain.md)。

### 2026-10-18 F2 StartPrepare SDK mode 合同冲突登记

在 54e246804fd854b84a8e1e8eeef936112bccf604 的原 F2 / 2.1y.3a 下登记 ORDINARY-START-PREPARE-MODE-01，保持未勾。原 MM instance child 继续仅有限完成；本问题不混入 argv、typed Ready 或动态回收机制。

独立源码链确认：TrapCall::start_prepare 固定使用 InvokeMode::Start(1)，但其 cap_invoke 经 validate_round_trip 调用正式 shared decode_request；LA START_PREPARE op1 的正式合同要求 Blocking(0)、0 inline、1 attachment、finite deadline 和 descriptor Buffer。即便 typed LA/Buffer/deadline 合法，SDK 也会在 ecall 前本地 InvalidDescriptor。修复仅该 SDK 一值，不放宽 Shared/Kernel decoder 或改变 ABI、descriptor、权限、checker、预算。

原 Assembler consume_prepared_with 在160B descriptor Snapshot成功后调用此 helper，Error::Kernel 经 fail_ordinary 报 StageAssembly14。前片 Guest 在 Snapshot160 Success 后确见 mapped role11 ProcessExitDeclare(status11, reason14)→原 stop，尚无 LA StartPrepare hook；与静态冲突一致，但未直接观察私有内部 Error，不写 Guest 唯一因果或启动 PASS。

冻结设计为 ordinary-start-prepare-mode-v1/design-frozen-v1.md（1722B/a32ad4fb4ff9e850b450916bf1e37d9b673603cbf7ab675e7f58b7dece2e5480）。同 SDK 新增30行/1151B typed roundtrip 回归；删去该唯一测试块可精确恢复原整文件52ced6d6e9135a889bf6952738876a24d7c66a1f9f862bf26fbb7cab2640267a。实际红0P/1F/23filtered，在 constructor 的 InvalidDescriptor 失败；同 exact 绿1P/0F/23filtered。两实际源仅 Start→Blocking 三字节增长，binary/.d/request/receipt/log均保留，714输入只有该源差异。回归实际走 helper 与正式共享 decoder，验证完整 canonical请求；只签SDK envelope，不代签Kernel descriptor/owner/effect。原测试体/oracle/ignored保持。

必要矩阵为完整 SDK default+c4、受影响 services c4-memory-import + package-verification 原完整460、fresh原20-call producer/Native13、双Kernel原54runtime+bootstrap+restore及公开ELF实际成本、原strict SYSTEM9与现只读diagnostic-v3。trap.rs未列原sort固定fingerprint，不改证明；无关Shared/PM/packaging/完整SourceCaller不机械重跑，旧结果不换基底重标。完整受影响门和新Guest推进未审查前不关闭本child；所有失败和未知边界保留。

空 argv 与原consumer要求 argc=1 仍独立跟踪。精确 ordinary身份/实际VU/typed Ready、active caller/bulk/provider责任、Device/HS transport、Assembler持久consume/typedClose/行回收、Unhealthy整代尾、DYNAMIC completion父项、第7/8、/app /deps实际执行、F2/M1继续开放。此登记不授予本scope外实现。

### 2026-10-18 StartPrepare SDK mode 独立有限验收

仅ORDINARY-START-PREPARE-MODE-01有限完成：冻结index09bff48…的714源/3产品root文档/4账本/543公开pins核等；SDK只改Start→Blocking并新增1151B typed回归，完整原文件可逆、713其他源不变。actual红0P1F23filtered→绿1P0F23filtered，完整SDK24P/80P、services460P保全部旧名单/status/执行次数；fresh原20calls/Native13、双Kernel原54+bootstrap+restore、16ELF成本及strictSYSTEM9独立通过，原预算保持。诊断原FAIL保留：334pairs同frame/PC+4，实际LA StartPrepare mode0/op1/attachment1与前Snapshot160的Buffer/deadline精确联结，规范回复OperationDenied7→Assembly14退出。只签SDK规范请求到达Kernel，拒绝门/owner因果未知，独立后继定位；不签Kernel接纳/Start成功、PM/VU/typedReady。argv、动态IPC/Device生产全链、持久consume/typedClose、Unhealthy整代尾、DYNAMIC父项、第7/8、/app /deps与F2/M1开放。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-startprepare-sdk-mode-独立有限验收)和[实施证据](20261018-ordinary-start-prepare-mode.md)。

### 2026-10-18 F2 child LA intrinsic 与 generic grant 域冲突登记

以77d1c7a877608e25ec3cc2dad28ba4f08c808b4e为基底，在既有F2 / 2.1y.3a登记ORDINARY-LA-INTRINSIC-GRANT-DOMAIN-01，保持未勾。旧MM与SDK仅保持各自有限完成；本v2替代未授权的registration-proposal-v1，旧提案保留但不得应用。

确定静态合同冲突已独立确认：真实NarrowSystem child经install_kernel_handle以NONE/deadline0/0/budget0/depth0/stamp0/0的intrinsic观察handle安装，授权属于typed/meta层。call-preflight在完整typed creator与identity==lease之后，重复resolve并将该中性grant送入generic permits，强制与child对象非零撤销域比较。permits先比较stamp且无NONE/零budget豁免，必Revoked→OperationDenied7；deadline0亦非此generic域。生产仅删这四行335B，3ac768…→3df0aa…，不改neutral mint、generic Grant规则、其它Narrow父grant路径、权限/ABI或预算。AS-owned/nonclosing、原11words解析、actual local LA resolve/nonborrow/Occupied scope/issuer/workspace/deadline/epoch/parent revocation+charge、完整identity==lease/custody及outercurrent-MM/physical joint全保留。

冻结design3056B/70fbcd9b3f43d25b08ca46306b724c844ca679b4d27e2405fc48aee9aca84322与validation-addendum1486B/19a1a5bc2bad2e5abdf0006d01906285bfbfd3c9178697fa6a948e1b2a5f4ccf共同约束本片。复用原genuine derived child→MC seal→MM Reply pair Move的AS-owned接点，在原StartPrepare前补16行1131B prefix；另在既有真实TypedPermitAdmissionRevoked分支、旧early return之前补9行590B，确认原lease仍AS-owned/nonclosing并重进同prefix拒StaleHandle，原table snapshot不变。最终仅扩既有helper净25行1721B；旧方法/ignored/后继StartPrepare/StartCommit/reclaim oracle保持，不能说旧helper逐字不变。无新fixture/enum/callback，不手工铸造替代grant或恢复撤销状态。

初步red-v1源和失败独立保留。最终测试字节af39cb22c1e3b529d2cad01b6a45c373f1ef414b79918eadcb9849cae0f72397在red-v2与green-v1完全相同；同exact既有Started方法实际0P/1F→1P/0F、1587filtered，红合法prefix Err(OperationDenied)而期望Ok，错MM-as-assembler拒7、错launch拒StalePermit均先通过。actual binary/.d/log/request及两实际源独立核等，红绿714只有production四行删除这一源差异。red-v2 receipt996B/3f784cf5a5021b165fb4a8825d91e389e3b6a5680e8ded7f451bbe8c3cccf698；green receipt994B/3aa41d0d87a36f7eeb653301df0ae7d6938eb9caa638d5902fe4787c695c7ef3。Started exact不执行撤销分支，真实撤销负控须由完整formal旧方法实际执行后分别验收，不能拼称exact已覆盖。

旧同产物v4命中诊断保原FAIL/GDB1/QEMU0、820events/334pairs、source/输入稳定：仅seq334装7hooks→dispatch/rebind/call-preflight/creator/charge五入口命中→规范reply7→全部disable→Assembly14退出。所有PC联结实际ELF，未见custody或StartPrepare-core命中；入口不等于检查返回成功，未直接观察私有Error/charge返回，不签Guest唯一因果。新静态错误由真实红绿和后继fresh Guest分别建立证据。

最终必要矩阵为完整受影响Kernel formal-m1、fresh原20-call producer/Native13与双Kernel原54runtime+bootstrap+restore及16ELF成本、fresh原SourceCaller完整source-caller-host、同源原strict SYSTEM9与原v3只读ordinary诊断。完整roster/status/ignored reason/shouldpanic/执行多重度及旧失败须保持。layout叶仅c4 cfg，default=[]不编本leaf；曾提出的default补充gate已在执行前依cfg核对撤回，未执行/不声明通过，无关SDK/services/packaging也不机械重跑。SourceCaller/Guest只由原工具内部消费Source/raw，agent仅读公开源码/ELF/日志/metadata和opaque stat。

完整矩阵、新Guest及最终freeze独立审查前本child不勾。Kernel StartPrepare/PMStart、精确ordinary身份/VU/业务Ready、argv、active IPC caller/bulk/provider责任、Device/真实HS transport、Assembler持久consume/typedClose、Unhealthy整代尾、DYNAMIC completion父项、第7/8、/app /deps实际运行与F2/M1仍开放。此登记不授予reviewer产品/构建/Git权，不扩大其它实现。

### 2026-10-18 child LA intrinsic grant 域修复独立有限验收

仅ORDINARY-LA-INTRINSIC-GRANT-DOMAIN-01有限完成：冻结index1c4703…的714源/4产品root文档/4账本/552公开pins全核，5opaque仅stat；生产只删误用generic grant的四行335B，原typed身份/撤销/charge/lease/custody/物理门、mint/ABI/预算保持。原helper扩25行1721B，actual同test红0P1F→绿1P0F1587filtered，完整formal1583P5原I及fresh SourceCaller1609P5原I均0过滤、完整旧名单/reason/shouldpanic/次数保持，真实revoke负控实际通过。fresh20calls/Native13/双Kernel原54+bootstrap+restore/16ELF成本和strictSYSTEM9独立通过。新v3保原FAIL：335pairs同frame/PC+4，LA334规范Success并返回Process/Permit本地raw，已越旧7拒绝；后继Snapshot72 Success再role11 StaleHandle3/Assembly14退出，具体未观测调用未知，不签普通启动PASS。PMStart/ordinary身份/VU/typedReady/argv、动态IPC/Device生产全链、持久consume/typedClose、Unhealthy整代、DYNAMIC父项、第7/8和F2/M1仍开放。见[独立复核](20261014-ordinary-progress-review.md#2026-10-18-child-la-intrinsic-grant-域修复独立有限验收)及[实施证据](20261018-ordinary-la-intrinsic-grant-domain.md)。

### 2026-10-18 F2 child PM caller Endpoint 域错误登记

在4abcdb78e10300b1e65af1c59f9fe1224e0ddb1b基底，既有F2 / 2.1y.3a登记未勾子项ORDINARY-PM-CALLER-ENDPOINT-DOMAIN-01。前片intrinsic有限完成保持；本片不扩大父项范围。

原v5 Guest的824events/339pairs已独立联结同frame/sepc/PC+4；LA334 Success，335关闭160B Buffer、336 Clock、337 Snapshot72均成功。338实际Endpoint Start target为type1/slot10/gen1，精等bin按SYSTEM root_count9构造的PM provider-local selector；结果为StaleHandle3。339关闭descriptor成功，随后role11以Stale3/Assembly14进入原stop。保留原FAIL/GDB1/QEMU0、非timeout、输入metadata exact及714源稳定。原seq2另观测同一Assembler slot10的LA为type17/gen108；不将RawHandle推为ObjectRef，不推断private内部返回点。

正文要求permit沿机器批准的本地PM Endpoint移交。现有assembler_pm_start_handle为Assembler slot6/gen1，与Kernel caller映射及真实pm_start_reserved调用一致；PM provider helper仅属PM自己的表。冻结设计3032B/ccf07b745e04b41adc6d7461a00ce731652890afbd7242f9ab03f31e357853d5。候选仅bin原接点用existing assembler_pm_start_handle替换root_count/provider/fallible分支，净减708B；不加helper/ABI/表/预算，不改Kernel授权、PM provider helper、72B Move、deadline、Invocation保留/Wait/TakeResult/Close及LA生命周期。

本片验收为fresh原20calls/Native13、双Kernel原54runtime+bootstrap+restore完整资源门、16ELF成本对比、同源原strict SYSTEM9和同v5诊断的actual caller-local EndpointStart红绿。该bin接点只在target_os=scriptos执行，Host默认main不覆盖；不新增source-text assert或替代fixture，不机械重跑无关Host。原预算保持，NOBITS只核尺寸，不能代签运行峰值。

新矩阵和最终冻结独立复核前本child不勾。后继失败另行记录；PM StartCommit、精确ordinary身份/VU/typed业务Ready/argv、动态IPC/Device生产回收、物理Release/ACK与D90闭环、Assembler持久consume/typedClose、Unhealthy整代尾、第7/8、DYNAMIC父项、F2/M1及/app /deps实际运行继续开放。

### 2026-10-18 PM caller Endpoint 域修复独立有限验收

仅ORDINARY-PM-CALLER-ENDPOINT-DOMAIN-01有限完成。冻结index180d5a…的714源、4产品/root文档、4登记after、755公开pins独立核等，13opaque仅stat。原binary接点14行换1行、净减708B，改用existing assembler_pm_start_handle；另外仅proof checker两行说明和唯一fingerprint校准，归一化后AST不变、整文件逆向还原旧pin。最终714相较4abc只有bin+checker两份不同，登记时1源差异保留为历史。首轮20构建后Native旧指纹FAIL和无completed事实保留；原12项sort测试及负控通过，第二轮用全新output/target完整20calls/Native13通过，无预算放宽。双Kernel各原54runtime+bootstrap+restore与16实际ELF成本独立核等；static深度原值保持，不签运行/HS峰值。该接点仅target_os=scriptos编译，无新增Host/SourceCaller门，旧结果不重标fresh。

原strict SYSTEM9通过21events/9canonical role-digest pairs、同frame/sepc/PC+4与restore/finish，原observer逐字、输入metadata exact、714稳定。same-v5新Guest830events/342pairs保原FAIL/GDB1/QEMU0、非timeout；121MM proof、9Window成功/50WouldBlock及Seal保持，LA334成功。338实际EndpointStart改为Assembler-local type1/slot6/gen1并成功返回Invocation，随后descriptorClose、同Invocation TakeResult48及Close成功，越过原slot10/gen1的StaleHandle。其后mapped role11以OperationDenied7/StageLaunchAuthority15进入原stop，辅助post-terminal frame读取错误照实保留。未捕TakeResult payload/PM Receive或Reply，不能推定具体provider拒绝、PM admission/Acquire/Commit、ordinary执行或typed Ready；selected PM calls=0也不证明PM从未运行。

完整第7项按原typed IPC/Device receipt→D130→实际Output/Private Release/页账/ACK→真实AS closure/MC retirement→PM完整journal先接收再exact ACK合同继续验收；本次只复核这些源码门保持，不拼称生产资源闭环。后继7/Stage15边界单独定位；argv、精确ordinary身份/VU/业务Ready、生产IPC owner/client/bulk/Device、HS/PLIC/DMA、Assembler持久consume/typedClose/行回收、完整Unhealthy尾、第7/8、DYNAMIC父项与F2/M1及/app /deps仍开放。

见[实施证据](20261018-ordinary-pm-caller-endpoint-domain.md)与[独立复核](20261014-ordinary-progress-review.md#2026-10-18-pm-caller-endpoint-域修复独立有限验收)。

### 2026-10-19 F2 child PM Receive Endpoint 对象域错误登记

在00bafb036bb007a9fa4cb7d663479c932198e71e基底，既有F2 / 2.1y.3a新增未勾子项ORDINARY-PM-RECEIVE-ENDPOINT-DOMAIN-01。前片caller-local selector有限完成保持，本项不关闭父项。

原v8公开诊断已独立核844events/347同frame/sepc/PC+4，原FAIL/GDB1/QEMU0、非timeout及714源/输入metadata稳定。PM339 Receive的规范200B/rev3信封写出actual Endpoint ObjectRef0/gen1/epoch1，但PM调用目标为provider-local slot10/gen1。合法直接Assembler身份、origin==sender、零inline/descriptor/delegation和唯一kind9附件均保持。340 Close该Permit handle成功，341同Reply以provider0/inline2回复；ASM346同Invocation读到规范48B/rev1/allstatuses0/inline[2,0]，347 Close后Exit7/Stage15。两公开头逐4/body/4 entry-success及最终Native Success联结，观察204/52B不混编码200/48B；辅助poststop frame读错误保留，未证明PM Acquire/Commit或ordinary运行。Permit handle Close不代签target owner/lease或物理回收。

确定合同冲突：kernel_abi明确Endpoint字段是ObjectRef，ipc_core由实际Endpoint对象编码；Shared decoder却与provider-local RawHandle槽/代比较，首门WrongEndpoint误拒合法信封并生成InvalidRequest2。Kernel C4为错误API把ObjectRef数字再包装成RawHandle自比较。最小修复删除无用endpoint参数、WrongEndpoint variant/比较及C4重解释；PM binary与Shared测试适配arity。保原Kernel exact Receive/route/current/table、allows/shape/revalidate及业务合同、直接批准Assembler身份、typed StartPermit检查；不建映射表/查询接口/兼容wrapper，不改ABI、mint、预算。

冻结design3968B/f4e9db…与addendum949B/fd3c7e…共同约束。只扩原genuine Move/Receive fixture：真实commit及PM table exact permit proof后，确认header等于resolved Endpoint ObjectRef且不同于local provider，再走PM decoder。实际旧API红0P1F1613filtered/WrongEndpoint，新API绿1P0F1613filtered；两实际fixture仅调用arity不同，原oracle保持。最初formal-m1 exact实际0test/1588filtered是runner selection error，原记录保留，不当OS红绿；该fixture仅source-caller-host编译。红绿使用原保留A2 Source，由原Rust内部消费，仅签机制接点；不能冒充当前fresh PM binary/Guest。当前714相较基底仅Shared、PMbin、Kernel C4和原fixture四源变化。

完整必要矩阵为Shared allfeatures lib、PM bin host、Kernel default/formal完整lib，fresh原20calls/Native13、双Kernel原54runtime+bootstrap+restore/16ELF成本、fresh SourceCaller完整原roster、同源strict SYSTEM9与same-v8原600s诊断。保持原名单/reason/shouldpanic/次数与失败历史；必要proofpin只按原checker真实拒绝复核，不隐式重试或抬预算。完整矩阵和最终冻结独立审查前本child不勾。F2/M1、argv/精确ordinary身份/VU/typed业务Ready、第7/8、DYNAMIC、生产IPC/Device/HS及物理Release/ACK、持久consume/typedClose/Unhealthy整代尾继续开放。

### 2026-10-19 PM Receive Endpoint 域修复独立有限验收

仅 ORDINARY-PM-RECEIVE-ENDPOINT-DOMAIN-01 有限完成。冻结 v2 index 37a81489… 的714源、6产品/root文档、4登记after、638公开pins独立核等，8 opaque仅stat。最终714相较00bafb03仅Shared process_service、PM binary、production_runtime_c4与原真实Move/Receive fixture四源不同，产品/测试17增17删，全部patch逆向恢复基底Git blob。只删除ObjectRef与provider-local RawHandle的跨域比较、无用参数/错误variant和C4伪造RawHandle的自比较；原Kernel exact Receive/route/epoch、allows/身份/table/revalidate、请求shape/直接批准Assembler身份/typed StartPermit不变，无映射表、新helper、ABI、grant、checker或预算调整。

同一真实Move/Receive commit/table proof后的原fixture先WrongEndpoint红、后同oracle绿；red-v1原formal-m1选中0测试是runner selection error，完整保留并不计OS红绿。red-v2/green使用上一片实际producer的原manifest/Source，fresh完整SourceCaller则消费本片新producer。Shared530、PM27、Kernel default1194P4I/formal1583P5I、fresh SourceCaller1609P5I全部0filtered，原formal与Source完整Counter/status/reasons/3shouldpanic/次数保持；actual binary/.d、fresh manifest/22公开inputs/2opaque stat/714稳定。fresh原20calls、Native13的15executions通过，13实际ROOT/LIMIT/depth与上片一致；双Kernel各原54runtime+bootstrap+restore全门、40公开pin及16ELF逐节成本独立核等。max248432≤507904，bootstrap64224/64064≤65536、restore0，预算未抬；同尺寸与同内容区分，NOBITS仅尺寸，不签运行/HS峰值。

原strict SYSTEM9独立通过21events/9canonical role-digest pairs、sameframe/sepc/PC4、post_nine_restore/finish、observer精等原版及输入metadata/714稳定。same-v8 Guest原诊断FAIL/GDB1/QEMU0、非timeout保持，实际observer与上一红态逐字相等；849events、351calls/350same-role/frame/sepc/PC4 pairs，唯一pending为PM Reply348，不能据此判失败。原MM121proof、9Window成功/50WouldBlock和SealLayout保持。339仍是合法Endpoint ObjectRef0/gen1/epoch1与PM-local10/gen1不同的canonical200B信封；同receivedPermit342AcquireTargetProcess成功、344StartCommit返回Started1，349同Assembler Invocation的canonical48B Result全statuses0/inline[0,0]，350Invocation Close、351LA Close成功。两header均按4/body/4成功与最终revision/NativeSuccess核实，观测204/52B不混作编码长度。

第7项实际新边界为：345同Process Observe是ExitPending、pending AddressSpace|Backing、exit1/seq0；347对同Process/exactexit1/expectedseq0的Progress返回Reclaiming、仍pending AddressSpace|Backing、seq1。只证明一次active D130前进，未观察backing Release/ACK/Completion。新frame的dynamic_terminal scause2尚无exact ordinary身份/实际ELF/StartupData联合，记录为后续诊断，不归因argv或擅改fixture。原first_LA_Close_after_MC_PhysicalClosed_diagnostic_only停点不代签动态child物理回收。完整typed IPC/Device receipt→D130→实际Output/Private Release/页账/ACK→真实AS closure/MC retirement→完整PM journal先收再exactACK合同仍逐项验收；生产IPC provider/owner-client/bulk/active Device/HS/PLIC/DMA、Assembler持久consume→typedClose/行回收、日志满/完整Unhealthy、argv输入合同、精确ordinary执行/typed业务Ready、第7/8、DYNAMIC父项、F2/M1及/app /deps继续开放。

见[实施证据](20261019-ordinary-pm-receive-endpoint-domain.md)与[独立复核](20261014-ordinary-progress-review.md#2026-10-19-pm-receive-endpoint-域修复独立有限验收)。

### 2026-10-19 F2 逐 launch argv 输入合同登记（未实现）

在0d0fc31ae95e7dbb25ff1173ccbe1791e1ad0d97基底，既有F2/2.1y.3a的argv输入欠项拆为ORDINARY-LAUNCH-ARGV-INPUT-01，保持未勾。当前v12只读证据为实际VU规范128B/argc0后Fault，不断言唯一consumer谓词；0d0fc31a另次已验单Fault Completion/PMACK不代签本项或生产IPC/Device。

合同权威为design.md的Oct19逐launch显式argv节，对应ignored argv-contract-draft-v4及formal-design-section-v1。调用方逐次显式给完整参数序列，不推导argv0；Runtime首acquisition前reserve/复制canonical Startup2 bytes，原LaunchOperation不可变保管。MM原inputs四Vec扩五Vec且全程唯一留存，layout仅metadata短借；exact accept_frame/append双层重放/unknown/Source custody保持，不在fallible prepare取空或clone第二64KiB。Header硬切rev2/264B，word10为startup_bytes并追加32B现有content digest，仅固定输入无授权；StartupChunk8沿原Endpoint/两页ReadBorrowed窗口byte0与request/end。Shared、sender、MM、Kernel production_runtime_source exact长度/phase/bound联合切换，current/LA/Reply/Invocation/bulk/owner门保持。

仅typed独立M1 System Assembler+sourceSome的一次bootstrap可从其已签Root自身argv显式转入该selected action；producer、Root ELF机械门、Assembler profile与Entry同步核实际ELF/profile/typedsource，旧ordinary bool不足。C4/Normal/sourceNone和其它Root原规则保持，Root startup含provision仍<=4096B；ordinary v2仍256/4096/65536，NoEnvironment不等于argc0。原一个StartupData OutputRO window按真实页数place/hash/Fill/Seal并尾部补零，唯一4KiB staging、原16槽/页/stack/owner预算不变；Kernel原sealed mapping/Start a0a1a2路径，不加payload copy/新操作/权限。

内容错误只保证在Begin/Window/映射前拒绝，保先前Validate/Reserved及原Cancel/Source费用闭合，不称全部Kernel零effect。必要验收含codec/不可变Runtime、Header/双层重放/unknown/真实Kernel bulk接点、跨页/padding/页账/Seal/a1、Root窄例外及完整旧Host rosters，fresh原20calls/Native13/双Kernel完整linked门/16ELF/strictSYSTEM9；实际未改consumer参数检查→versioned provider→ExitDeclared/ProcessSelf/预期status→完整Completion→exactPMACK。任何后继独立定位，不改consumer绕过、预松proofpin或抬预算。

完整矩阵/最终同源冻结独立核前本child不勾；不签required初始capability/Namespace完整交付、typed业务Ready、生产IPC provider/owner-client/bulk、activeDevice、持续Ready公平前进、满journal/Unhealthy、持久consume/typedClose/行回收、父7/8、DYNAMIC、F2/M1。无执行记录可从设计推导。

### 2026-10-19 逐 launch argv 输入有限验收

`ORDINARY-LAUNCH-ARGV-INPUT-01` 按0d0fc31a基底的已审v4产品交付：逐次显式参数由原RuntimeLaunch唯一固定，Header rev2/264B+StartupChunk8走原borrow/control/replay/SourceMove/Finalize；MM五Vec同owner，完整checker/真实EntryContract重查，一个StartupData RO window按实际页数密封、唯一4KiB staging。独立typed M1 SYSTEM/sourceSome bootstrap一次Root argv例外，NORMAL/C4/sourceNone保持argc0；Root4096B/ordinary65536B、原16mapping槽/页/stack/owner/Kernel16集合256总rule pool不变。阶段规则每集合23只修原表示容量。

完整同714的Shared697、Services M1/C4各465P1新I/default337、Packaging438P27原I、SDK80、Kernel1196P4I/formal1585P5I及SourceCaller1611P5I均0失败/0过滤，原roster/status/ignore reason/shouldpanic/次数全保，仅两已审Shared rename和明确新增fixture；Linux实际1/2/16页完整MM方法另PASS。原Python56+12、producer20/Native13、双Kernel各54runtime+bootstrap+restore原门、16publicELF成本和strictSYSTEM9均通过，原预算未抬。E0061、首次producer root8的min_startup argc0遗漏、原sort源码拒绝及重审、macOS Host高VA失败均保留，未绕过旧门。

同次v14原diagnostic仍FAIL/GDB1/QEMU0/nonTimeout，929events/381calls381同frame-PC4 pairs无pending；实际VU公有header150B/argc1/contract77/NoEnv，无prov/display，argv/env/prov payload零读取。同frame实际ExitDeclare(status1,reason0)，完整公有1280B Completion记录Process9/1 exit1/epoch10、ExitDeclared/ProcessSelf/status1，AS9/1 Reclaimed→gen2、11leaf/11scrub/0retained、无remainingattachment/owner，Read378后exactACK381 Acknowledged。仅固定header128B和原copy8+1272+8；PM私有journal未读，持久consume未签。原公有SATP反解ASID10/rootGPA1392082944与同DTO精等，关联实际frame执行AS和Process；producer/checker精确selection/public fixture及entry/exit位置另记受限来源链，不称直接Guest executable byte身份测量。

只关闭本argv engineering child。业务Ready、实际ProcessSelf/Namespace初始slot交付、父7/8、DYNAMIC/生产IPC/Device/满journal与Unhealthy整代、Assembler持久consume/typedClose/slot复用、F2/M1继续开放。见[逐launch argv实施证据](20261019-ordinary-launch-argv-input.md)。

## 2026-10-19 Prepared local AS标识域：剩余执行验收有限关闭

8560e927基底，仅两个cfg(test)外部文件补现有ORDINARY-PREPARED-HANDLE-IDENTITY-01验收。Services原consumer实际执行十case：local AS(3,8)与schema arena(901,17)不同仍经Read/Close/Snapshot/SDK StartPrepare/retain/descriptor Close，四identity漂移+reserved在Start前拒绝，三个canonical拒绝和retain后Close拒绝核清理。Kernel同一真实World/MC/creator/seal/原表核local slot≠actual arena与真实resolve，ABI/package/launch/assembly漂移和staleAS/staleLA保持table/custody/child与parent usage/freepages，原external-table拒绝及成功Move全保。两Host层分开，不称MM/Assembler或生产descriptor动态联跑。最终v2完整Services M1+C4+package及C4各466P1原I，原两bin各0；Kernel default1196P4原I、formal1585P5原I，全部0F0filtered、旧rosters/reasons/属性/多重性保持，仅Services增1方法。714同v2稳定，其他712逐字等前片v4；E0433局部std遗漏、未用到错filter与v1缺两类assert后v2重跑的原件保留。只关173有限child；174/unknown custody、required ProcessSelf/Namespace、生产provider/sticky/owner-client/bulk/Device、持久consume/typedClose、满journal/Unhealthy、父7/8/F2/DYNAMIC/M1仍开放。不改产品/ABI/fixture/consumer/预算，不新跑或冒称新Native/Guest。见[实施记录](20261019-ordinary-prepared-handle-identity.md)。

## 2026-10-19 Prepared LA Close：剩余执行验收有限关闭

70ebc687基底，仅两cfg(test)文件补ORDINARY-PREPARED-LA-CLOSE-01剩余验收。Services十五case实际执行原PM continuation与status gate：Start未知不假造Invocation/不重发，Wait/Take/Close未知保原phase与owner，ResultTaken后重入仅同Invocation Close；第二success是Host输入，不称真实Kernel已提交丢回复重放或bin自动重试。LA Close未知/规范拒绝保原LA/key，成功才ordinary_closed。Kernel原两个owned路径实际Prepared Close拒绝且table/child-parent usage不变，真实Consumed/replay或FailurePending→Term后同LA Close成功、Live/Term与旧物理tail保持；provider仍是MM actor的Host机制，与Services reply输入分层，非PM binary联跑。完整两Services各467P1原I、原两bin各0；Kernel default1196P4原I/formal1585P5原I，全0F0filtered，旧rosters/reasons/属性/次数保留，仅Services增1。714同v1，其他712等173 final；对argv/B2累计3test差异按cfg(test)+18原.d限域复用，未新Native/Guest。错误exact filter0row只编译、不签执行，corrected各1P，新runner有exact1row门。仅关174；未知StartPrepare、required ProcessSelf/Namespace、provider159/owner-client/bulk/Device、持久consume/typedClose/fulljournal/Unhealthy、父7/8/F2/DYNAMIC/M1继续开放。结束且lsof空后清316079501B自有cache，binary/.d/日志/receipt保留，不改产品/ABI/fixture/consumer/预算。见[实施记录](20261019-ordinary-prepared-la-close.md)。

## 2026-10-19 初始staging与PM custody的既有合同缺口

现有Assembler先initial staging再typed Move到PM不能直接组合：成功stage会pin原permit并绑定coordinator，typed Move与ordinary PM owned commit均限fresh/zero-staging；通用StartCommit的source/escrow支持不能代签actual PM lane。后继须在既有2.1/F2 initial-capability与第7 provider159范围定义真实typed source、coordinator/source table/escrow、终局回滚与同gate sticky，不预设一定搬pin、改Kernel或依赖完整Namespace；不松现有guard或伪造grant。这是静态交付缺口，不是已复现生产bug，不新增ID或完成勾选。见[接口组合记录](20261019-initial-staging-pm-custody-gap.md)。


## 2026-10-19：ORDINARY-PM-COMMIT-DEADLINE-01 有限验收

2026-10-19 有限执行验收：146b5d27基底，生产Commit原body共享，仅替Clock来源与同Shared常量限定名，原身份/形状/attempt/permit/source/缓存/Unhealthy/LA次序不变；新2个genuine current-PM方法经原typed Move和真实park/wake，核attempt零效果、wire↔实际StartFact/Term、独立LA过期typed terminal与Unhealthy缓存/拒fresh。parent四字段由原World实测+body顺序分层，不称同Runtime直接采样。完整11 Host profiles旧Counter/reasons/次数精等0F0filtered，fresh fullSourceCaller1613P5原I仅增2。新20calls/Native13、双Kernel各54+1+1门、16ELF成本与SYSTEM9九Ready均过；预算不改/BSS不增。保E0425编译FAIL、真实idle调度夹具FAIL及所有产物；旧B2 exact不代签fresh门。仅关175，不称PM binary+硬件trap/lost reply联合证明；183/184其余物理/PM/Guest门、staging/coordinator/source escrow、provider159/owner-client/bulk/Device、父7/8/F2/DYNAMIC/M1保持开放。Native已删68历史rlib/rmeta只保metadata，117保留公开input重hash、3opaque stat-only，不追称188全部由agent重hash。见[实施记录](20261019-ordinary-pm-commit-deadline.md)。


## 2026-10-19：ORDINARY-PERMIT-REVOKED-CLEANUP-01 有限验收

2026-10-19有限验收：9e063bd8基底，actual Reserved Cancel后首PM Progress以原AS-owned/closing=false被拒，保完整实际反例；原creator-only owner不适配DraftBound另作静态后继原因。复用exact StartFailed witness及原单调closing trigger，原idle pipeline先typed dynamic后generic cleanup，通用guard/预算不松。新2方法含epoch-only/revoke×ACK前/后晚Close四world，真实current/park/idle第二Output与typed detach/wake/原wire、十原request各Release+ACK/lost exact、同MC lease与D130/Completion custody、LA与Process同槽nextgen及parent四字段一次结算、caller Close/Receive末ref均过。十一Host原全Counter/0F0filtered保留，仅未编译17B回退经实际77exe/107.d与runtime/五childCargo域独立重绑定；不冒称fresh-v2或重建已删child临时源。最终fresh fullSourceCaller1615P5原I/0F0filtered、原1618+新2，source714稳定；新20calls/Native13、双Kernel各54+1+1门/16ELF成本/SYSTEM9九Ready均过，BSS与预算不增。185公开Native inputs经root及review实际核后才清约1.91GiB自有cache，68原cache现历史，117公开/3opaque stat与全部产物保留。仅关183有限Host联合尾；实际PM binary/hardware trap/外部HS/fullGuest、184 Reply尾、159 source/coordinator/escrow、provider/owner-client/bulk/Device/Unhealthy/persistent journal、父7/8/F2/DYNAMIC/M1仍开放。见[实施记录](20261019-ordinary-permit-revoked-cleanup.md)。


## 2026-10-19：ORDINARY-PM-REPLY-TERMINAL-01 有限Host执行

2026-10-19有限执行：cbaa2022基底，当前已有CloseExpiredReply/SDK/生产Close，不把旧活锁当缺API。四Kernel源仅原Reply body共享Clock/cfg、旧MM leaf cfg+11B与新test append；原MM/Package等body与Clock顺序、旧192795B test前缀和预算保持。两个genuine current Runtime方法含Started/实际StartFailed×D−1/D/D+1/HostforeignEpoch八world；D保transport DeadlineExceeded而Native AlreadyCompleted，D+1仍Available，原productionClose引用3→2且Invocation Pending/target/parent不变。canonical空Receive为WouldBlock；独立generic core Endpoint的真实Invoke/Receive得PM-local Reply同槽nextgen，oldRaw Stale不污染newbinding/context，不称第二canonicalStart。原官方PM全server测试保unknown exact/仅close阶段规范StaleHandle消费、清pending后再次canonicalReceive，输入仍WouldBlock。十一Host原5353P38I/全Counter和77exe核符；fresh fullSourceCaller1617P5原I/0F0filtered，原1620+新2，714稳定。fresh20calls/Native13、双Kernel各54+1+1原门/16ELF成本/strictSYSTEM9九Ready均过；13Native全同、两Kernel.text各+66B/Boot+20B、rodata/data/BSS大小及预算不增。保7编译错、emptyReceive错误oracle及generic错policyDigest的实际FAIL；临时origin上限无必要已在执行前恢复最小值，未放宽产品policy。185公开Native inputs经双方实际核后才清2052308112B自有cache，68已核cache现历史，117公开/3opaque stat和全部产品保留。本片只收有限Host三层执行；184整体第二canonicalStart/PM binary+HW/实际Guest、159 source/coordinator/escrow、provider/owner-client/bulk/Device/Unhealthy/persistent journal、父7/8/F2/DYNAMIC/M1继续开放。见[实施记录](20261019-ordinary-pm-reply-terminal.md)。


## 2026-10-19：PM initial coordinator合同与原PM-loss实际Host反例（未修复）

2026-10-19 source/coordinator合同有限冻结及原PM-loss反例登记：0f62c953基底，选原fresh Move→Receive→AcquireTarget→PM首stage；Assembler仍选槽/来源/ceilings，ProcessSelf沿exact target intrinsic，PM不另mint self或默认授权。原pin/source/escrow、LA与parent staged账和generation保留；Namespace真实producer/来源传播、provider合法producer与同gate sticky、新stage生产入口均未交付。原PM退出链在Life Boot门拒PM持有ordinary Prepared，post-Term/inactive idle Close不能替首次门前收口；本次单新test的独立matching genuine worlds中，真实MCtarget已Prepared但Permit留Asm的actualPM control预检Ok，真实typed Move→Receive→Acquire后同正式预检实际OperationDenied，三表/LA用量/phase/current/无Term及Prepared/pin/witness有界复核不变。实际RC101、0P1F1622filtered，失败计划不读/不commit；完整旧215832B prefix/713其它源码保持，临时append后已恢复714原base。22公开输入hash稳定、opaque2仅stat，无新Native/Guest或完整回归PASS。只冻结合同并登记未修复缺口，归原AS-MOVE-PUBLISH/2.1y.3与PM死亡/F2，不新增ID/checkbox；先审whole-preflight/Boot beforeafter/joint commit最小修复，Consumed/Live不rollback、ordinary不混BootPrepared列表。所有原勾选和required全槽/159、第7/8/F2/M1未完成状态保持。见[合同与实际反例](20261019-initial-capability-owned-staging-contract.md)。


## 2026-10-19：fresh ordinary Prepared PM-loss组合有限验收

2026-10-19 fresh ordinary Prepared PM-loss前置有限验收：ebca9ab9基底，六源candidate-v3仅四产品+两cfg追加；原两prefix/8961红例保持。Life短期proof核真实PM owned全集、fresh MC/AS custody及Permit→Wait token，Boot默认门仍拒无proof的ordinary，全部前置/Wait先核；providerClosing→ordinary真实StartFailed/Kernel/ProviderDead→原Boot child/PM Term/wholeWait/ledger，不Close observations、不退draft、不启staging，ConsumedLive不rollback。原2world red→green、7actual Runtime custody、3whole拒绝及17Core机制/jointWait通过；有限Host10Release/ACK含首Uncertain→exact retry、真实Completion/parent Vacant(nextgen)与lateClose无再退款，不称占用新incarnation或formal全资源/Guest。原11Host5355P38I/77exe及fresh SourceCaller1622P5I/0F0filtered精保旧Counter/reasons/shouldpanic/次数；fresh20/Native13/双Kernel原54+1+1门/16ELF成本/strictSYSTEM9九Ready通过，预算不抬。P2另记现有F2/rootteardown/2.5.5/父7：formal terminal caller将合法资源WouldBlock转stop，Active lane已有pending处理；源码+Host leaf确认、未修且无Guest复现。下一片先独立修该pending接点，再owned staging；Namespace/provider159、生产HS/Device/完整物理/持久journal、父7/8/F2/DYNAMIC/M1保持开放，原142勾选保持，不新增ID。见[实施与边界](20261019-ordinary-prepared-pm-loss.md)。


## 2026-10-19：formal terminal resource pending有限修复

2026-10-19 formal terminal resource pending有限修复：c7a1b5ab基底，仅formal_runtime与原cfg测试两源。private无状态classifier仅WouldBlock→继续原kernel-only activation，其他Result/错误保持；原共用资源body/顺序、Active lane、IRQ/current/SATP/asm与预算不变。原实际Host叶子首次Uncertain的WouldBlock送同一生产classifier，原同Page retry/10ACK/Completion/parent一次结算及lateClose保持，另核false idle与WrongState不归一化。旧v9失败于Host unwrap且c7已手动重试green，不称terminal匹配red→green。三个完整Kernel profiles4405P14原I/3exe/0F0filtered，精保c7全部Counter/reasons/shouldpanic/次数；fresh20calls/Native13/双Kernel原54+1+1及14项原fixture（8正向+6拒绝）/16ELF/strictSYSTEM9九Ready均过。本片只修源码分类接点及有限Host组合，实际terminal CSR/完整资源/RootDevice/HS/Guest仍开放；原P2历史不删。下一片按原合同先核PM owned staging的source-table及stage/commit/Close/death整组。Required Namespace/provider159、父7/8/F2/DYNAMIC/M1保持开放，142勾选不改、不新增ID。见[实施与边界](20261019-formal-terminal-resource-pending.md)。


## 2026-10-19：publication-owned staging机械前置

2026-10-19 publication-owned staging机械前置有限验收：9b8445db基底，7源复用原Self/Move/Delegate stage、pair publish和coordinator abort，真实Objects处理Close/Commit失效回滚；旧fresh retained selector仍固定None，Runtime PM pinned/Move/首Acquire/c7 Boot整组门未开放。3完整Kernel profiles4411P14原I/3exe/0F0filtered，旧Counter/reasons/shouldpanic/次数全保、仅formal/SC各3个固定Core新方法；default-v1按实际cfg有界复用，formal/SC最终实际全跑。fresh20calls/Native13、双Kernel原54+1+1及14fixture/16ELF、strictSYSTEM9九Ready均过。原formal编译/新测试oracle失败及provenance/非空cache拒绝完整保留，未改生产generic gate/checker；Core closure rollback之后单独unstaged D90，不称原子staged D90或实际PM/MC/Guest。下一片直接贯通真实PM Stage+Commit admission+source after/附件/MC/Wait/Boot联合death，再接provider和Guest，不另修非阻塞generic局部债务。父7/8/F2/DYNAMIC/M1与142勾选保持开放，不新增ID。见[实施边界](20261019-publication-owned-staging-mechanics.md)。


## 2026-10-19：actual PM staging与联合death

2026-10-19 actual PM staging与联合death有限验收：18b1e546基底12源接真实canonical PM StageSelf/Handles、Commit admission及ordinary+Boot整组staged死亡；首effect前重核原Acquire/owner/MC/AS/Wait/provider/ledger/source，原Slot投影恢复Move与unpin，真实Objects rollback后核source after，再PM freeze/Term/joint Wait，不新增附件表或真值owner。完整Kernel profiles4413P14原I/3exe/0F0filtered，旧Counter/reasons/shouldpanic/次数保持，仅SC新增2实际PM方法；default-v3/formal-v4按实际cfg/.d有界投影，SC在最终v5与freshNative-v4实际全跑。fresh20calls/Native13、dual原54+1+1/14fixtures/16ELF、strictSYSTEM9九Ready均过，失败谱系保留。仅签Host actual PM与ordinary child原物理尾，PM source/whole-generation物理、真实Native consumer/Namespace/provider/ordinary Guest未闭合。动态ordinary当前CapInvoke/Wait正式入口尚未开放，仍须沿原F2/2.1/第7healthy/owner-client接实际current/typed table/uaccess与terminal责任；下一步直接接原Assembler/MM/StartPrepare→Native PM Receive/Acquire/Stage/Commit及可用只读Namespace→首SYSTEM Guest退出/D90，不穿插非阻塞局部修复。父7/8/F2/DYNAMIC/M1与142勾选保持开放，无新ID。见[实施边界](20261019-actual-pm-staging-and-death.md)。
