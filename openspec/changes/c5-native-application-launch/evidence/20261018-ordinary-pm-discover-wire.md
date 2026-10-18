# Native22：PM 单槽 Discover wire 与 consumer

`ORDINARY-PM-DISCOVER-WIRE-01`，基底`33fb137cd829400401bf8d9f36398a59ffa46d45`。
这片把已交付Core/Runtime接到真实CurrentExecution subop6、SDK与PM server，同片硬切
Native22并重建原positive corpus。完整wire合同见[Native22](../../../../docs/interfaces/kernel-abi/native-abi-v22.0.md)，
实现约束见[design](../design.md)，后继顺序见[handoff](../handoff-20261017.md)。

## 权威、效果和重试

请求只含物理cursor和attempt deadline，不含调用方PM/PID/workspace声明。actual
Active/current PM五元组与sealed coordinator先于Clock；原Runtime双向核Root membership
和subject、完整workspace、Term retained MM/MC lease或unACK completion的原closure/
tombstone，才进入原Core重投影/cache/capacity/grant。当前普通目标只接受System subject，
User/F1/F2未交付。generic lifecycle Unsupported，terminal-only prefilter拒Discover。
不增加ProcessSelf operation/control object/owner表，不扩known mask0x3、容量或预算。

SDK区分outer拒绝与携checked next的inner empty/target/HandleTableFull。规范target必须
是Process raw和非零epoch；Some(next)严格为exact cursor的checked+1，None仅原end。
未知tag/宽度/payload、回退/同槽/跳号、MAX/OOB不能变成前进观察。生产原14槽编译期
满足u32表示，编码不在grant后引入可失败窗口。

PM无unresolved ordinary Pending时，在原请求边界至多尝试一槽；仅保存cursor/exact call，
target复用原32项长期cache。unknown先于容量重试，除Yield外阻Receive/Acquire/Close/
Progress/ACK和新Clock越过；canonical deadline/epoch只重开同cursor attempt，不抹去
旧unknown。target先按exact raw/epoch保留再前移，同raw异epoch或无空位保持unresolved；
fresh满cache在Clock/grant前背压，inner-full可前移、outer-full不前移，原EndpointWait保持。

只有新Discover exact调用的canonical Kernel(ProcessExiting)可请求原PM ProcessExitDeclare。
即使此前unknown，也不推断grant absent，不ACK/Close/recycle；可能已issue的观察仍在
原Kernel PM表至原PM D90。泛拒绝、noncanonical failure和旧ordinary Pending不适用。
Clock失败继续原PM策略。测试分别证明exit请求与真实nonActive effect前拒绝，不合并
声称已经执行完整PM D90/整代物理尾。

## 公开输入与独立golden

审计map713项，原producer711项；差集恰两份sort-verifier Python源。21项primary scope
包括14个Rust文件；总source变化93项、620项不变，包含67项原Native输出及其4份README、
Shared独立golden和公开machine catalog。没有读/hash opaque Source、raw disk、私钥或
私有handoff；仅原producer/compiled Rust parser消费，agent只核其metadata。

原4个Native producer全部RC0，14 self-pair和3完整公开source records共17对逐字相同；
原83份输出映射67变化16不变。旧96份公开fixture保留精确Git前像。复用既有独立测试
provenance key，agent不读/hash；没有生成新key。Native/Startup/Requirement framing及
各独立revision保持，原正向资料由producer重建，不修改ELF/manifest头冒充新输出。

Shared两份原生成器的build()先以runpy非main调用复现旧21 golden，再各用原CLI运行两次
22生成并逐字比对；保留18/19/20拒绝，
新增21拒绝。旧machine catalog经原Rust producer与旧fixtures独立复现，再由同一原逻辑
生成新268B catalog（6b9025dfd64a110b92259efd1a2adf8d5fb7671114364bbeddca8f593222c850）；
只更新4组公开identity数组，容量、roles、Entry/action、domain与trusted public keys保持。
Topology和SYSTEM RootPackage的完整digest前像另由独立脚本核对，只有原ABI21→22字段
及其嵌套digest变化。production parser/boot policy/root package前缀逐字保持。

原sort checker的73个repo fingerprint只更新package_manifest整个cfg(test)模块pin；
production前缀32460B逐字保持，另外72行、3个sysroot期望、公式/计数/预算均不改。
原checker的12项完整测试及最终Native13实际checker均通过；没有将fingerprint漂移等同
于sort语义变化，也没有通过放宽checker消除失败。

## 最终完整执行

最终source-candidate-v7包含全部93项完整binary patch。17个Host配置均用当前713 map，
stable/offline/locked、incremental0、jobs2、test debug0、32MiB线程栈、2 test threads，
不加filter；fresh按实际artifact记录，不把缓存执行写成重新编译。

| 完整配置 | PASS | 原ignored |
| --- | ---: | ---: |
| packaging default / all features（各完整package） | 437 / 437 | 27 / 27 |
| package-core | 12 | 0 |
| PM default / C4 / C4 official | 26 / 26 / 26 | 0 |
| PM M1 / M1 official | 21 / 21 | 0 |
| services default / C4 / C4 official | 332 / 433 / 456 | 0 |
| Kernel default / formal | 1183 / 1564 | 4 / 5 |
| Shared default / all features（各完整package） | 446 / 691 | 0 |
| SDK default / C4（各完整package） | 21 / 77 | 0 |

合计6209PASS/63原ignored/0fail/0filtered。14个Rust文件的测试声明审计441→452，仅增11、
无删除，原测试声明的属性/cfg/signature保持；11个旧body因调用与测试输入调整变化，
不声称全部旧AST相等。
PM完整执行Counter保旧custody名单；Kernel default/formal各只增generic拒绝1项，原ignored
完整原因及should-panic保持。独立完整报告为`final-host-rosters-v6-luna.json`；其当时
“SourceCaller-v6 in-flight”是过时元数据，v6实际编译失败、最终whole-v7另行验收，不能从
该17配置报告推出SourceCaller已通过。

最终SourceCaller-v7显式绑定全新v13 Manifest/Source/sequence1，RC0、501.93580575s，
1580PASS/5原ignored/0filtered（harness480.19s）。实际test ELF71227296B/
`28ea46a840531bd3fb6fec4da14f0540755584d6894a6ff0e855dba82ac3d5ea`，fresh=false。
713公开源、22份producer公开输入和opaque metadata前后稳定。完整1585项Counter等于
custody-v3旧1583项逐name/result/multiplicity保持，再增真实wire pair与generic拒绝两项；
5 ignored的完整原因、原3 should-panic保持。

真实SYSTEM9沿原current、VM/publication、Core Move、StartFact、scratch D90/WaitCore
交接后，wire Discover返回Acquire原exact raw/epoch。另一个原真实Runtime场景在D130、
五页Release/ACK、closure及AS/MC合法退休后首次wire发现unACK completion，ACK后排除。
测试callback只返回owned观察并保backings guard至测试末尾，不早drop/绕borrow checker。
Host仅替代rdtime观察；PM协议mock、真实Kernel内链分别验证，不能拼称Native PM
trap-return、硬件transport或Guest执行。

## 全新linked成本与静态覆盖边界

最终v13原producer20calls全执行、完整13根Native Stack/SP通过，RC0、235.716643334s，
source711与audit713稳定。保留实际公开inputs/outputs、16个ELF及21份compiler/producer
receipt；SYSTEM Cargo部分basename被后续NORMAL覆盖，SYSTEM值以保留inputs和原
receipt/post-ELF binding核，不声称当前cache path仍逐字相等。

两侧PM ELF64896B/`8880a05a2a287052de9490c7e8c083981ee23ab83ace0cae0a0815a50f372254`，
较Native21 64192B增704B。serve frame2128→2336B（+208），main624/outline96保持；
SDK emitted builder128B/decoder64B。原完整入口depth11728B保持，effective SP65264B、
算术余量53536B；13根projection保持。retain helper局部frame0不代表整体零成本，未测
Option/cache实际layout，不以局部frame推断layout或runtime peak。

两Kernel原完整53门均通过，逐名逐值保持：bootstrap SYSTEM65456/NORMAL65296B，runtime
max248400B、restore0、BSS各30904320B。但原51个runtime ROOT**不覆盖**新直接Discover及
旧formal_handle_pm_capability（Acquire/typed Close），原53门不能证明这两分支完整closure。
这是静态覆盖债，未发现栈越界或运行失败；单独登记`M1-PM-STATIC-ROOT-COVERAGE-01`，
保持未勾选，不将旧Acquire缺口写成本Wire引入的产品回归。

本片对新Discover另做最终actual-linked完整图补证：仅移除原51 ROOT行、添加实际full
mangled Discover ROOT，其余SIZE/FUNC/CALL/UNKNOWN/ICALL/RECURSION_BOUND、5个BOUNDARY
及LIMIT507904每行逐字保持。原AWK两侧完整hottest path均19552B；删Runtime SIZE与追加
未知间接调用两类负控各侧均RC1。实际ELF/asm在current kernel stack reload后不保留先前
temporary16，entry无SP变更，dispatcher retained frame1008B；完整路径20560B，分别落在
原496KiB runtime域和16KiB prefix reserve内，不搬预算、不新加boundary漏callee。

`discover-linked-root-v8/receipt.json`保留正向及负控证明；其中BFS元数据未先解析37个
mangled roots，另以sidecar按原AWK normalize/resolve_root/name_matches精确补正51根，
不覆盖历史v8。`discover-linked-root-v8/reachability-sidecar-v9.json`两侧各唯一解析51根，
其中37根为mangled，依原boundary停止后各2240个可达符号；上述两条实际mangled route
均不可达。修正不影响原AWK正向完整closure；它也不代替后续自动enforced roots。
后继独立change先补旧PM capability和新Discover两root与覆盖负控，保原53门及全部预算。

## 失败层次与最终绑定

历史失败保留，不从中借最终结论：Shared-v1为--lib的旧21 golden失败；v2完整all features
的Topology/ordinary18旧21期望失败；Host-v3 services C4与machine-v10在旧machine catalog
前置失败；Host-v4 packaging在SYSTEM RootPackage旧digest失败。这些均由原producer/
独立前像修正，不放宽parser/预算。machine-v11/v12虽绿但源早于最终callback修复，只作
历史；最终machine-v13、Host-v6、wholeCaller-v7才绑定同一最终713源。

wholeCaller-v6在编译期3个borrow错误退出101，未产生harness；v7将callback结果变成
owned tuple且保backings guard，未改oracle。1条过滤诊断仅定位该pair（1584 filtered），
不作验收。补充proof-v7在SYSTEM正向/负控通过后因解析llvm-readelf resolved alias输出
格式失败；v8保原alias argv0，原binary pin不变。此前失败和部分日志均保留。

本地完整证据目录`target/evidence/m1-20261018/ordinary-pm-discover-wire-v1/`，最终producer
`target/evidence/m1-20261018/current-m1-native22-pm-discover-wire-producer-v13/`；实际output
`/Users/lordcasser/workspace/scriptos-artifacts/m1-native22-pm-discover-wire-33fb137c-20261018-v13`。

| 公开回执 | bytes | SHA256 |
| --- | ---: | --- |
| source-candidate-v7.json | 131738 | 090a6862524f66126f5a0213ff8eb5a179749ada276bf40be6e1fd502bf82f26 |
| source-candidate-v7.patch | 196242 | b175ac6a11fd593c7bc1b647c02df60ebb31bf79669c073dfb60ad66af84436d |
| v13 producer receipt | 4187 | a88b861d9cf541e0c77042176f08d5db308c9989c524709d6ee8ce79ae51fb9d |
| v13 completed | 118449 | 3e82216e9be7bc8e2fa075336ce82f152289b2ecc57f2a280b389ad4220e1dfd |
| resources-v7/receipt.json | 8758 | 4e11ed9b4d829d34cea5a0acd8725713cb45686cfa2a42b2f6f6d4e6f1a2cad1 |
| discover-linked-root-v8/receipt.json | 13181 | 9fc26236e2e5fc673044c883cfec1950efe526e14f7bc504f2d43450c6f71d06 |
| source-caller-full-lib-v7/receipt.json | 1205 | 8002fe1f580eb610c560ba1daf2474f3e42ed6c67632c573c30d841cccb87c69 |

最终source-final副本与candidate-v7逐字相同；登记任务CAS与最终review四账本CAS分别保留。
Root按最终index核源、文档、本地链接、两个OpenSpec strict与diff check，有限关闭本Wire
后单独commit/push，再清已结束自有Cargo缓存；公开输出、证据、opaque资料和key均保留。

## 后继开放项

健康代主动bounded ProgressReclaim须先从原Kernel事实取得真实ExitOperationId与阶段观察，
再接actual-current/target有界caller；不猜PID/epoch，不直接放松原全局inactive driver门。
完整DeathJournal先收→exact ACK、Assembler持久consume、typed target Close/槽回收各自
验收。原Unhealthy+ordinary Pending的有界整代收口归2.1y.3/ORDINARY-AS-MOVE-PUBLISH-01，
健康代progress不能代签。原第7/8、生产transport/Device、Guest/F1/F2/M1仍开放。
