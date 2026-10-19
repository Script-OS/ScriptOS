# Ordinary MM 拒绝、未知结果与收尾进展

## 当前验收边界（2026-10-15）

| 当前范围 | 原结果与独立核查 | 保留的边界 |
|---|---|---|
| F generation13 producer / Native13 / kernel-HS 资源门 | 原20calls与原预算通过；父1221文件hash匹配 | 静态资源门，不等于完整运行 |
| Native19 G generation14 fixture/catalog与producer | 原20calls RC0、687源稳定、原Native13与四静态门通过；父1325hash，原静态outer RC0已补齐 | 旧PARTIAL报告保留；只补原工具引用，实际Guest分别验 |
| Native19 H generation15 页表摘要批量输入 | 成功输入字节等价；完整Host1378/1149、原20calls/Native13及四静态门RC0；父1050hash | 无新增4KiB scratch、kernel栈/BSS不增；不签QEMU加速 |
| Native19 H strict SYSTEM9及九caller Host | 原strict RC0/258.637秒/21events；原九caller9pass/RC0，687复合源一致；父50新增文件 | 自身有限门通过；NORMAL仅结构，不代签另列ordinary失败 |
| I e4ca Ready/Receive修法与新Host门 | 两生产接点静态核符；原完整Host1383/1150及新精确方法1pass；687源前后稳定，父40文件 | 新方法用H generation15输入且先IPC Receive再校验；非I实际产物/Native收发效果/Guest |
| Native19 I generation16 producer/Native13/静态资源 | e4ca自身原20calls/15次Native proof执行（compile+projection+13门）及四静态门RC0；父139生产文件、39资源成员/733输入核符 | 两runtime根各增736字节、BSS不增且原预算通过；非实际运行压力或mapped取消 |
| Native19 I strict SYSTEM9 | 原RC0/247.105秒/21events、九canonical Ready及restore/finish；687源/78watch/gen16停止盘核符 | 只签自身严格启动，非ordinary/NORMAL/完整M1 |
| Native19 I 完整十caller Host | 原RC0/724.328秒，10pass/0fail/0ignored；687源及366artifact/5tool/4authority稳定，原九方法体保留 | 原HS/Source fixture seam；非RV64完整trap、Receive/Reply失败效果或NORMAL4实际caller |
| Native19 I actual ordinary | 原outer RC1/409.111秒、非timeout、27events/7普通调用后entered stop；687源/78watch/gen16停止盘核符 | Header/Catalog已观测；MC终态为ConsumedNoCreator，无action6/完整取消链，不以transport成功代签业务 |
| MM-CONSUMER-ROUTE-01 / P2 有限关闭 | J真实后继RecordChunk提交，结合同源assembler/MM控制流，证明前Catalog typed成功已跨过新Describe路径 | 只关闭确定路由拒绝；J整个ordinary仍FAIL，RecordStart背压与父链另验 |
| J final3617 Host / RV64 check | Shared319/406、kernel1384/1150、HS v3完整74及kernel RV64 check原RC0；最终687与九份冻结delta对应 | HS仅137原输入/原doubles；类型检查非链接/预算/Guest，不关闭MM路由和loader全链 |
| Native19 J generation17 producer/Native/原资源 | 原20calls、实际15次Native proof执行/13根及四原资源门RC0；父424自有文件核符 | HS BSS较I增10240字节、两kernel不增，原预算通过；非运行期峰值或完整private-init |
| Native19 J strict SYSTEM9 | 原RC0/263.882秒/21events；78watch/687 final3617/gen17停止盘核符，实际Ready序[1..5,7,6,8,11]符合原门 | 原规则仅PM first/unique role set/same-role pairs，非强制I序；ordinary/完整caller另验 |
| Native19 J ordinary / 完整caller | ordinary原RC1/524.825秒/非timeout，28events/8call，RecordChunk InvokeStart WouldBlock后stop；caller原10pass/RC0 | 完整取消/映射未通过；366/5/4与687源稳定，Host fixtures仍在，不能抵消Guest失败 |
| ORDINARY-RECORD-START-01 / P2 有限恢复 | J原第三阶段拒绝保留；L实际seq37拒绝后seq45同request36/Launch1启动成功，后继phase4/5已推进 | 仅闭合第三阶段不进展；内核具体背压原因未定位，L整轮仍FAIL，新SourceMove阻断另列 |
| Native19 K generation18 Start背压恢复 | b8完整687源；Host default19/services449、独立重跑Runtime72、RV64 check及原20calls/Native13通过 | 仅known-no-start普通请求恢复；K资源/Guest未执行，转L补Yield自身背压，不关闭J阻断 |
| ORDINARY-YIELD-PROGRESS-01 / P2 有限修复 | L仅ordinary canonical WB留Yield，Host一次/持续拒绝与原64poll、实际Record重试进展及自身Native/资源核符 | 只闭client覆盖缺口；Guest未捕获Yield返回值，不称真实WB分支已命中或J现场原因 |
| L1c3e Yield背压有限恢复 | 原完整Runtime72/services449、RV64 assembler check通过；父核687源前后同1c3e、10源引用与全部方法名单 | 一次拒绝后恢复及持续拒绝保留custody是Host夹具覆盖，非实际MM/调度进展；新generation19门另验 |
| Native19 L generation19 producer / Native / 原资源 | 原20calls、13 Native根与四原资源门RC0；父核124生产metadata/17工件/193输入139输出、38资源metadata/733输入及六J/L ELF | 原预算保持、三份BSS与J相同；静态门不证明实际Yield推进或ordinary取消成功 |
| Native19 L actual ordinary / 新两P2 | 原330.184秒非timeout FAIL/GDB0/QEMU0，57events；Record同request重试成功后，SourceMove seq105回UnsupportedOperation5 | reducer另有跨frame完成序误判；无Building/action6/完整取消，不把finish标记或修observer升级本轮PASS |
| ORDINARY-OBSERVER-ORDER-01 / P2 有限关闭 | M原全48方法RC0，旧41 AST与capture/default后缀保持；entry/return因果与7交错负例通过，父核20证据 | L原57events只过新顺序预检，完整校验仍拒SourceMove5，原FAIL不改；不关闭Snapshot/完整ordinary |
| M eb5 NoBulk 修复 / Host | 生产仅移除双附件过早拒绝，沿原typed shape/policy；独立真实direct-output3项通过，原formal1387/default1150及RV64 lib check通过 | count1/3负例受原policy约束，deadline案有Reply guard；不称一般多附件政策或实际fresh无guard全覆盖 |
| Native19 M generation20 producer / Native / 原资源 | 原20calls、15次Native proof执行/13根与四原资源门通过，父核22报告成员；687源同eb5 | 首轮SYS/NORMAL缺目录失败保留，v2原门重跑；两Kernel各一局部栈帧+32B，BSS及53根预算保持，不称零成本 |
| Native19 M actual Guest / SourceMove有限恢复 | strict原RC0/246.013秒/21events；ordinary原RC1/464.384秒/67events47calls，父核50证据；两SourceMove及后继Building/action6提供恢复正证 | 仅关闭NoBulk早门阻断；普通整轮仍FAIL，不认不同raw Source的底层同一性，不代签完整loader/私有初始化 |
| ORDINARY-BUILDING-CANCEL-01 / P2 有限恢复 | N global RP scan过滤无关Device且保target strict，原反证/Host/Native/预算及实际同key Cancel133→PhysicalClosed、两Source Close/ACK/LAcleanup正证 | 仅关闭M后取消不进展；M原7首次PC未捕获、N原checker FAIL保留，不签Source私有物理闭包 |
| ORDINARY-FINALIZE-CLEANUP-01 / P2 有限修复 | 合法Closing旧实现红，新三状态及原0..14绿；N实际known Finalize后原held Query/LAcleanup已到达 | 只签有限probe清理恢复，不将Closing伪装加载成功或认作M原stop已定位，完整loader仍开放 |
| Native19 M 完整十caller Host | 原exec-aaca8473…RC0/772484ms，10pass/0fail/0ignore；687源、366producer工件/5tool/4authority前后相同，旧十方法/期望保持，父核20文件 | 实际generation20 Source/manifest和NoBulk helper；Source birth/HS与Host validator夹具边界保持，ELF仅中途→终态pin，不追补运行前 |
| N 8843 mixed-root / known Finalize 修复候选 | 只有5编译文件变化、3处生产接点；全局Resident扫描沿原owned walker过滤Device，目标strict及后续闭包不变；Finalize旧码红/新码绿已核 | 未发现新增静态缺陷；不把Host相同7称M首个内部PC已捕获，两新P2待自身Native/资源/Guest，不扩为完整loader |
| N 完整Host / RV64 check | 原formal1390/default1151/services449及两项RV64 check均RC0；六份687清单同8843，父核32文件 | 原ignore/panic/旧方法名单保持；assembler明确借M同schema ABI19 profile，未存原编译器/测试ELF前后pin，不追补或冒称N producer |
| Native19 N generation21 producer / Native / 原资源 | 自身原20calls/17工件、15次Native proof执行/13根与四原资源门RC0，18checks全通过；733输入稳定 | 两Kernel各53根/三BSS对M保持，新旧遍历器640/1200两frame实例替换；同名frame无增长，不等于零运行成本，不继承M门 |
| Native19 N actual Guest / 新observer P2 | strict原PASS21；ordinary原FAIL71/50calls，GDB0/QEMU0/342.875秒，实际同key PhysicalClosed/SourceClose/ACK/terminalQuery/LAcleanup齐，父59证据 | 原checker在ACK后无条件拒Query；另立ORDINARY-OBSERVER-TERMINAL-QUERY-01，原FAIL不升级，full loader/私有身份与M1仍开放 |
| ORDINARY-OBSERVER-TERMINAL-QUERY-01 / P2 有限关闭 | 新checker完整53/独立53绿、隔离旧checker红、旧48 AST/capture/default保持；fresh N2原RC0/71events50calls实际通过，父41证据 | 只放行ACK后samekey/AS/phase5，原N71 FAIL不改；有限publicwire验收不签Source私有同一性/full loader |
| Native19 N2 fresh ordinary publicwire | 同N21产物/新私有raw，原RC0/335.619秒，71events50calls，action6/PhysicalClosed/2MMClose/ACK/terminalQuery/LAcleanup齐 | 6878843/78watch/新Python pin稳定，旧N/L/M失败保留；原N strict另有自身PASS，不冒称N2再跑strict |
| primary 后续代码边界 | N2后检查primary实际688项，对冻结N有3改1新增，核验期间hash仍变化；observer ef3b/a54一致 | 只记录新代码范围，不判合回失败、不将N687绿套给688现态；full-loader后续独立审查 |
| BULK-PROVIDER-01 / P2 有限接纳 | N同源三gate与原policy/Ready条件保持，N2 typed8192B key3窗口后完整七phase/Building/action6/清理实际通过 | 仅关闭批准assembler third-window不接纳；不签wrong-profile实际admission/failedReply零effect或私有Source/全loader |
| Snapshot 观察器 P2 有限修复 | N2实际48唯一Snapshot覆盖64/96/136/232B，sameframe/request/uaccess kernel-output copy/Buffer/byteCount/status0/PC+4及全部清理门通过 | F/G/H原失败超时、旧CSR/PTE与timeout根因未获证仍保留，不扩为完整loader或物理账 |
| ORDINARY-OBSERVER-RETRY-01 / P2 有限关闭 | 修wire/同语义retry、绑定Assembler原Header epoch/end；原两红拒绝、合法retry/MM fresh ACK接受，独立全41/旧36方法体保持 | 只关闭验收器缺口；capture仍不读bulk正文，旧Guest失败和Snapshot/Record/完整取消父门不变 |
| PLIC 启动 P1 / strict SYSTEM9 | 原strict PASS、外层RC0、21events/九canonical Ready；父814hash | 有限关闭启动阻断，保留E失败 |
| F 原九 caller Host | 9pass/RC0、原方法/断言保持；父744hash | 实际SYSTEM9 blueprint，NORMAL仅Source结构解析 |
| Native19 G 原九 caller Host | 原9pass/RC0、687源run前后等G；原方法与typed bulk保持 | 实际SYSTEM9 Host，NORMAL仅结构/digest；原Host ELF未run前pin |
| Native19 G strict SYSTEM9 | 原RC0、680.706秒、21events/九canonical Ready；与caller合计父56新增冻结文件、共享687源 | 只签本G启动，非ordinary/action6/mapped/Clock/NORMAL |
| F actual ordinary Source cancel | 原MemoryError FAIL保留；c462重试原RC124/1800秒超时，九Ready、零ordinary_call；父799hash | Snapshot取证P2开放，未定位post-nine停滞，完整取消链未验收 |
| Native19 G actual ordinary Source cancel | 原outer RC124/1800.238秒timeout、19events/九Ready、零ordinary_call；父22新增文件/78watch/687源核符 | action6及取消清理链未获证，Snapshot P2开放；不归因静态provider缺口 |
| Native19 H actual ordinary Source cancel | 原outer RC124/1800.237秒timeout、19events/九Ready、零ordinary_call；父22新增文件/78watch/687复合源核符 | action6及取消链未获证；保留独立strict/Host通过，不推断停滞因果 |
| F独立有界post-nine诊断 | 80B Snapshot copy及status0/PC+4、55 Source入口尝试、实际停止PC核符；父49文件/686源 | 主动240秒SIGINT、内层刻意FAIL，非ordinary验收或停滞根因 |
| F2 原HS两模块Host | FrameLedger20+WorkspaceMemory50原RC0、123输入稳定；父147hash | 原data-plane doubles保留，非实际Kernel→HS/VS scrub/Guest |
| 下一F2 mapped实现 | Native19/MC7静态一致；absence/死亡ACK修正有限接纳；新observer强制action6成功、原36 Host有限通过 | actual G ordinary/mapped取消按自身原运行验收 |

下面保留各轮冻结快照、原失败和修复历史；每节范围以该轮原输入/执行为准。
`2.1y.3a`、完整ordinary loader、F1/F2及M1均继续开放。

## 首轮 Scope（2026-10-14）

审查原3a持久联合候选，使用冻结的实际 `MmBootRegistry/MmOrdinaryOperation`
方法与原合法 import fixture。Host 模型注入 kernel 拒绝或 Close 未知后的状态，
未执行 Native dispatcher、实际 Move/Close trap 或 Guest。

`target/evidence/os-review-progress-20261014/` 保留输入、测试、日志及结果。
首次隔离 workspace 缺少真实 machines 输入而编译失败；补齐输入后执行
2 passed、0 failed/ignored、430 filtered，734份输入已登记。测试断言问题存在，
不是修复通过。冻结 registry SHA-256：
`040b85c2835b77301e613aac59dc7e88924318e70d5520a8934c941a03e5533c`；
handler SHA-256：
`5e0206e89e57667b014120e2e93f48ad58dc04f085e52f1ec307b60a6ba79504`。

## Findings

- **P-01 / P2：明确拒绝后的无 key 记录无法退休。** Header 先分配 MM operation，
  首次 Validate 确定失败后没有 kernel key，Cancel 只尝试 selector Query；无原记录
  不能产生 observation。后台又排除 key0。原方法模型连续32轮后，下一 Header
  返回 `CapacityExceeded`。必须区分确定未创建与 Validate 结果未知，沿原记录
  保留拒绝重放和合法后继退休，不能伪造 kernel NoCreator 或擦除未知结果。
- **P-02 / P2：旧 ACK 遮蔽新收到 Source 的待清理状态。** 已 ACK 的终态 operation
  收到后来 SourceMove，post-Receive 拒绝且 Close 未知时，实际引用仍须保留。
  模型观察 `sources.len()==1`，但状态仍为 NoCreator、后台 pending 为 None。
  后台选择及回复状态须反映这项新 custody 的清理，不能因旧业务 ACK 跳过重试。
- **P-03 / P2，静态链路：key0 Cancel 的 selector 恢复不匹配调用类型。** Validate
  可能已建立 key 但回复未知时，MM 用当前 Cancel Reply 发 control Query；原
  `production_runtime_source.rs` 的 selector Query 要求实际 `ORDINARY_QUERY`
  invocation，因而在 lookup 前拒绝。须交付合法的查询后取消协议，或在原精确
  调用合同中闭合 Cancel 恢复；本项尚无实际 kernel/dispatcher 联合测试。

## Current repair and acceptance

coding 已收到发现，并在测试完成后修改 registry、handler 和 creator owner。
原收据记录三个文件的 hash 漂移；以上结论限定于冻结快照，不将旧测试当作新修复
验收。修复开始加入明确拒绝、未知 Validate 和拒绝 Source 的清理状态，仍需稳定
候选回归，特别是连续失败 Header 直接换新 launch、不插其他 frame 的后继回收。

沿原3a验收：确定拒绝与未知结果分开；未决记录不退休；真实后继保持 forgotten-ID
barrier；ACK后拒绝 Move 的 Close 失败、恢复及重复终态；lost Validate 后直接
Cancel 的实际调用路径。优先修正既有 operation 的状态转移和选择条件，不另建
引用账或把槽数增大作为修复。

无消息情况下，原 Receive 等待有有限 deadline，超时会重新执行 progress，故本次
没有认定整个 provider 死锁。上述 key0/ACK 被选择条件排除的问题，即使超时重试也
不会自动消失。等待常量与生产预算未修改。

## Repair verification and P-04

`target/evidence/os-review-progress-fix-20261014/` 冻结734份输入，实际首跑
12 passed（8项原模块测试、4项独立控制）。两次 review 测试缺导入导致的编译失败
保留，未改产品方法。registry 快照 SHA-256：
`fa14773da0003bbe8943c13a82c76b809c76cf9dd7750f75de31bfef5d18b5f9`。

- P-01 有限修复通过：连续97次失败 Header、不插 Query/Cancel/chunk，已知拒绝
  可被合法后继退休，另一个未知 key0 operation 保留，槽数稳定为2；旧 Header
  被 forgotten-ID barrier 拒绝，没有伪造 kernel ACK。
- P-02 有限修复通过：两种 ACK 终态上各注入两条拒绝 Source，Close 先未知后
  成功；引用仍在时 pending/Closing 保留，成功后每条只关闭一次，原终态恢复，
  不重复 ACK。持有 Source 时后继不能退休该记录。
- P-03 的 provider 方法现在保留 Cancel 意图，由真实 Query selector 恢复原 key
  后再沿该 key Cancel；方法对照通过。实际 assembler consumer 的 Query→Cancel
  顺序在冻结候选仍未交付，完整调用链未验收。

同轮确认 **P-04 / P2：后继准入失败前已删除旧终态**。`ordinary_header` 先执行
`retire_ordinary_terminals`，随后才 `try_reserve_exact` 新输入。测试先保留已 ACK
的 NoCreator key21，再传入合法且 `package_bytes=usize::MAX` 的 Header；Vec
确定返回 CapacityOverflow，不实际申请巨量内存。结果为 `CapacityExceeded`，
request high-water 仍1，但旧 launch17 查询已 StaleRequest，新 launch18 也不存在，
槽数为0。这违反原 design 的“新请求的拒绝不清旧记录或提前复用generation”。

须先无副作用地选择可用/可退休槽并完成可失败准备，再与成功准入同时提交退休。
仅限制测试长度不能代替普通分配失败的零效果保证。coding 已收到反例并继续修改；
收据保留后续 drift，旧测试不能代签新提交顺序。父项仍开放。

## P-04 repair verification

`target/evidence/os-review-p04-fix-20261014/result.json` 保存新735文件快照，
registry SHA-256 为
`a7acb12cb3638382f8d640c52566b06077b51ddd496f57b3e94eb99dedb354c0`。
实际方法现先选择 Vacant/精确可退休槽，完成可失败的 operation 输入准备，再提交
退休、高水位与新记录。首跑2 passed、0 failed/ignored、434 filtered（1项原测试、
1项独立控制），未修改产品方法。

独立控制覆盖 creator_refused、ConsumedNoCreator ACK、PhysicalClosed ACK：
合法 Header 的确定 CapacityOverflow 拒绝后，全部槽状态/generation、高水位、
旧记录字段和输入存储指针/容量保持；旧 Header 重放仍返回原槽。同一个尚未准入
的新 request ID 换成可分配输入后成功，才退休旧记录并将复用槽 generation 加一。
另一个 unknown Validate 记录在失败和成功后继中均保留。P-04 的有限 Host 修复
验收通过；终态/拒绝观察为测试输入，不代表真实 IPC、Native 或 Guest。

原 P-04 反例和失败准备次序证据原样保留。新测试日志 SHA-256 为
`6e5746d0f9b9fd4cf9a5d2735996161d3ff2291c16a53e041726f81e071a333d`。
完成时其他三个文件漂移已登记，目标 registry 未漂移；未重复 P-01/P-02 测试，
真实 consumer 与父3a继续开放。

## P-05: phase/control call-chain mismatch

当前未交付候选存在 **P2 静态集成阻断**：`handle_ordinary` 对所有 Begin phase
先调用 `Action::Validate`，再进入 phase 分派；原 kernel
`authenticate_ordinary_creator_invocation` 仅允许 Validate 对应 Header 或
SourceMove，Begin 对应 Finalize。因而四种 Chunk 和 Finalize 都在该前置 Validate
被拒，分别不能到达 append/check_inputs 和真正 Begin。此前七phase codec/policy
通过只证明帧合法，并不证明这条 provider→kernel 调用链可用。

`target/evidence/os-review-phase-control-20261014/result.json` 保存实际调用点、
kernel 门和合同快照。provider SHA-256 为
`529af6386ceb56351de4cf560053a238523bca3a5e39870e6eb559c44eefcff6`，
kernel source SHA-256 为
`a18ecf9a64649b32585e2d232af454604370c6b3a520ad4aac7ca58c403b2359`。
该结论来自实际源码的确定路径，未执行 RV64 IPC/Guest，也不称已交付产品回归。

须联合修正调用次序与原 phase 合同；仅扩大 Validate phase 谓词不够，因为 Chunk
有 control+bulk 两个 Borrow，而原门还按 Header/Move 的单 Borrow 结构检查。
七阶段完整成功路径应通过实际调用边界，错 phase/附件仍有功能性拒绝控制。
已同步 coding，沿原3a跟踪，不通过另起协议或放宽所有附件来掩盖分层不一致。

## P-06: rejected Source tail loses its identity

**P2：Close未知期间接受新Move，破坏拒绝尾部连续性。** 使用冻结实际 registry
方法和从handler逐字提取的SourceMove guard，Host反例 `attempt2.log` 首跑
1 passed，证明缺陷存在，不是修复通过。起点checked/expected_sources=2、
creator Reserved以及Validate/Close结果是明示夹具；未执行Package检查、实际
trap或Guest。当前P05仍阻断完整wire，不能声称本例已从该wire到达。

1. 首帧canonical SourceMove带offset1，而实际已接受数为0。Validate成功后，
   原guard因ordinal错误拒绝；实际Receive的引用A已在MM，Close未知使其保留
   为rejected_tail=1。后台再试Close仍未知，Query仍为Reserved。
2. 第二帧使用fresh request和offset1。它相对已接受数仍不正确，但原guard用
   `sources.len()`计入A，接受新引用B，使存储为[A,B]、rejected_tail仍1。
3. 后台首次成功清理从尾关闭B，留下原拒绝A；rejected_tail变0，state恢复
   Checked、pending选择为None。拒绝引用失去重试标记，业务接受引用却被关闭。

证据保存于 `target/evidence/os-review-rejected-tail-20261014/`，原registry
SHA-256为 `a7acb12cb3638382f8d640c52566b06077b51ddd496f57b3e94eb99dedb354c0`，
逐字guard SHA-256为
`c38966b35d461b3b8777264933a226142254c525f8cd0172851d2e6f0447f9fe`。
最终日志SHA-256为
`86286df7577c83658293988e980e2c4e6c657f0856432c775bcf6efc7e5a7d64`。
首轮曾用DeadlineExceeded后下一Validate成功的模型，后因同一outer end不可
恢复而撤销其可达性结论；原测试与日志保留，最终证据只使用上述错误序号路径。

须维持原owner的拒绝尾连续性，并仅按已接受引用计算业务ordinal。Close未知时
新Receive仍须先接住真实引用，再明确拒绝并沿原custody收尾；不能把新引用错当
旧拒绝项，也不能清空未决引用来恢复槽。已同步coding，沿原3a开放验收。

## Pre-Finalize seed death and expiry acceptance gap

`target/evidence/os-review-prefinalize-lifetime-20261014/result.json` 与anchors.json
冻结14份实际源码/合同，无漂移。此项是原3a未交付集成门及陈旧合同纠正，
不新增已执行的功能反例，也不声称观察到Guest泄漏。

已知key、Reserved且未begin/cancel/rejected-tail/terminal的记录不被后台选择；
Receive有限超时本身不扫描outer end或caller存活，held Query只观察Reserved。
活owner静默不等于死亡，期限/Reply结束也不能代签资源终态；必须由实际consumer
或已有运行期owner发起原key Cancel和Source收尾，不能人工设置flag当联合验证。

MM死亡的原路径确实存在：generation非Active时由原TerminationFact选择retained
creator，Cancel后受实际Source physical完成门约束，才consume并退休control。
但当前M1只将PM/MM/Audit设Foundation，assembler是WorkspaceSeed；seed死亡
保持Foundation/MM Active，终止root表的Source回收不扫描活MM的接收引用。
该路径不能代替active assembler死亡后的业务收尾。

原design约666行“assembler死亡走整代终止/重启”与上位
`docs/architecture/lifecycle/m1-runtime-composition.md:44-47`及当前new_m1/ledger
不符。已要求coding修正该假设并闭合seed死亡接管，保留原死亡/expiry验收范围：
成功Header/Validate之后、Finalize之前退出或期限届满，必须经实际原key
Cancel→NoCreator→逐项Source Close→ACK或同一原owner的接管完成。不得把seed
升级为Foundation或等待无关整代退出来掩盖缺口，unknown继续保留。

## P-06 finite repair verification; P-05 remains open

`target/evidence/os-review-p05-p06-fix-20261014/` 固定740份输入，原新增测试及
独立回归首跑2 passed/0 failed/435 filtered。registry SHA-256：
`2793b2f0ee4057801ed08a2052c61673d08768f33eac3bddab82ed5a5e0692e2`；
日志SHA-256：
`1941e2cbd6a8e5dd4df4fc0cacbf7af43d951a7179bfa0d5c402d02b8dbae7a0`。

原operation新增accepted_source_count，取sources长度减拒绝尾；已有拒绝尾时
新Receive延长同一尾部，provider先沿该custody清理并返回Pending，不准入业务
Move。独立测试覆盖0/1条已接受prefix：首帧错误ordinal留下A且Close未知，
新B只进入拒绝尾；Close(B)成功后A继续unknown/pending，A仅在成功时关闭一次，
已接受prefix保持。清理完成后合法C按真实已接受ordinal准入，未把拒绝引用计入。

P-06在原方法/逐字handler guard的Host范围通过；Validate及Close结果仍为明示
夹具，未执行实际IPC。Finalize在新source-check中拒绝非零尾部仅作静态确认，
未运行完整checker/Begin。旧反例保留。

同一冻结bin仍为全部Begin phase先Validate，故P-05尚未验收；Host服务库测试
不编译/执行该RV64 handler，不以P-06绿灯代签P-05或当前Native。实时文件仍在
coding编辑，未把中间语法状态另立产品缺陷，后续修复须绑定新快照验收。

## P-03 consumer recovery and P-07 known expiry

`target/evidence/os-review-assembler-consumer-20261014/result.json` 固定741份输入，
capture无漂移。原consumer SHA-256：
`32cd0ceb5cffd036fc671adf5582e9bf2d9d49823cd64bd10de160938c5f7d14`。
原owner、NativeHeap、AnonymousMemory和consumer执行1项/6场景，最终RC0、
1 passed/437 filtered。trap回应为Host夹具；没有Guest、实际kernel故障注入或
D90完成结论。前三次review夹具编译/Source集合构造错误与后两次通过日志全部保留。
测试后5文件发生漂移，清单已保存，未外推新production门已被本测试执行。

**P-03 / P2，consumer恢复仍缺失。** 首次Header返回已知WrongPhase或
InvalidRequest时，原Invocation已Close，但consumer在send closure外直接返回
Provider错误，未发Query/Cancel，也未关闭Header或清outer deadline。当前MM
unknown Validate返回WrongPhase并保留key0，而其恢复方法要求实际Query；这一
provider起因是静态调用链，Host只实测consumer对该回复的处理。bin已调用本模块，
错误沿fail_ordinary进入process_exit_declare/entry_contract_failure，不能把退出
本身当作原MM业务custody已取消。应按原operation恢复已发生的状态并收尾；明确
未准入与unknown不能混为一类。key0 Closing成功回复仅为非canonical负向控制，
实际先由Shared decoder拒绝，不声称正常Header应返回该回复。

**P-07 / P2，确定到期没有沿held取消。** Header已成功返回key91，下一CatalogChunk
在Start前读取Clock发现超过原outer end；原NativeHeap返回DeadlineExceeded并
保留尚未Start的pending Chunk。consumer把该已知到期当一般Heap错误返回，未发
held Query/Cancel，Header仍在。设计“权限到期只能沿held Query/Cancel收尾”尚未
实现；须依据原stream的实际未发出/未决事实解除或收束原操作后取消，不可只清
unknown状态、续期重发Begin或改用fatal冒充业务取消。

正向控制：Header有key后CatalogChunk被provider明确拒绝，当前实现能够发Cancel，
收到NoCreator后关闭Header、清outer deadline，再由原owner逐项关闭未Move Source
和child LA。另未知transport保留原pending且走fatal，属于既定错误策略，本轮不
另报缺陷。尚未验证完整Chunk/Move/Finalize成功链和Guest物理终态。

两项已同步coding，沿原2.1y.3a处理，未另开协议或扩大为安全review。

## P-05 dual-Borrow selection finite verification

`target/evidence/os-review-dual-borrow-20261014/result.json` 保留冻结源码、hash、
测试补丁和全部日志。capability SHA-256：
`e15c2468a3d2a344f23c3ab3f8e1a50bfae13ea621af1175501f5d8742a949d4`。
原helper测试1项、独立测试2项和旧路径回归4项通过：四种实际Chunk编码均按
原Invocation scope及bulk journal中的ObjectRef选bulk，再选唯一control；
Reserved→Occupied保持、slot变化、错generation/重复Borrow拒绝、同对象Owned
忽略及terminal释放通过。18组Reply往返与非法附件/key/state负向通过；MM不进入
C4 sole-Borrow reply分支。review harness曾误用encode_into，修正后通过，旧日志保留。

新production源码已允许各Validate phase并按journal区分双Borrow；因此不再将
旧“Validate只接Header/Move”描述成当前源码。但本轮冻结ipc_core
`20f0d8f247ddf6434b79215a74eb6e321d53e4914202ff0690c32209a35348e7`
的pending/preview/revalidation仍有单附件限制和sole-Borrow选择。该项作为在建
接线门保持开放，需实际双Borrow Receive验收，不以helper或production hook绿灯
代签完整IPC。production文件在测试期间变化已记录；没有Native/Guest结论。

## P-05 actual bounded Receive counterexample

后续 `target/evidence/os-review-dual-borrow-20261014/receive-followup/result.json`
已执行原IpcAuthority bounded Receive入口：真实Start prepare/commit成功发布
control budget0/depth0与bulk budget1/depth0两个Borrow，queue=1、Invocation pending。
期望Receive prepare成功的测试RC101，原单bulk prepare/abort/commit对照RC0。
另外断言当前错误的诊断测试RC0仅证明阻断，不能视为双附件交付通过。

冻结ipc_core仍为上节20f0d8f…；诊断显示expects_reply=true、depth=0、bulk为
实际Buffer、ReturnOnAnyTerminal，唯一触发项是3405行attachment_count != 1，
3414返回UnsupportedOperation，尚未到sole-Borrow helper或preview。拒绝保持
provider table snapshot、引用计数、队列和Invocation状态。

保存的production_runtime SHA-256为
`f450c2a5eb847ef87c2531ab2fb5247e62a18e82d5dcad54e8b9b8ee32ae8f33`：
preflight_formal_active_provider_receive_into在10243行无条件先调用该入口，
错误直接传播，后面的production hook修正不能绕过此门。SourceMove采用NoBulk，
control Borrow+Source Move共2附件，同入口None分支count>1亦静态拒绝，未额外
执行Move反例。preview、terminal expiry和revalidation须保持同一附件合同。

本例保留原共享测试policy与fixture ObjectAccess journal，未执行完整ordinary
production policy、MM bulk映射或Guest；它证明共用IPC入口的集成阻断，不称
已交付回归。原失败、诊断夹具缺std的失败和修正日志分别保留，未改产品或绕过
后续检查制造绿灯。已同步coding，沿原P05/3a处理。

## Seed/expiry owner takeover finite verification

`target/evidence/os-review-seed-expiry-takeover-20261014/result.json` 固定741输入，
原kernel测试3项及独立MM组件测试1项均首跑RC0，无准备失败。owner SHA-256：
`301cfb91f4a06d27012b49a12a6bb84392fd2da851ad378349f271cdcb6be248`；
production dispatcher为
`d800effd9f94f9eb1570753b9db9f9b678a33ec812fafa90b618e9c2f7940297`。

原lifecycle prepare/revalidate/commit D90 freeze使assembler caller停止，MM保持
Active；新Query owner分别将Reserved推进ConsumedNoCreator、Building推进
PhysicalClosed。实际LA Close、到期亦触发；截止前不触发，staged token使关闭
保持未决且ACK拒绝，abort后才物理关闭。Unbound单凭到期不取消或退款。测试使用
NoopPublication/test roots及Objects stub，不能代签实际WorkspaceSeed policy
dispatcher或Guest；没有人工death flag替代原生命周期事实。

生产非零key Query已静态接入该helper，仍缺后台选中：原MM header/observe取得
Reserved key31后，无Source与已有accepted Source两种状态均返回
pending_ordinary_index=None。它仍要求cancel_requested、begin_attempted、terminal
或rejected_tail，所以静默pre-Finalize操作不会发Query触发新helper。此项属于既有
death/expiry集成门，不能因为owner测试通过关闭它；已同步coding纳入原公平推进。

独立原MM方法控制也验证：Reserved/Building/AwaitingScrub不关闭accepted Source、
不能ACK；PhysicalClosed后Close失败保留原引用并阻止ACK，成功逐项Close才可ACK。
观察及Close效果是回调夹具，没有实际Source物理关闭结论。结束6文件漂移清单与
全部日志保留，原3a仍开放。

补充保留unknown/death组合验收：Validate结果未知使MM仍持key0时，
recovery_control要求实际caller Query Reply才能查原key，后台progress又仅对
非零key发control。若assembler在补Query前死亡，扩大已知key扫描不能证明此
组合已收尾。此为静态未闭合边界，尚无新的实际故障注入/Guest反例；已要求沿
原kernel/MM retained owner事实核接管，不新增伪key或将unknown当未创建。

## P-03/P-07 finite consumer repair verification

`target/evidence/os-review-consumer-recovery-fix-20261014/result.json` 固定741输入，
实际consumer SHA-256：
`72d4a53dc2ee711f4ea74204e23b685d5b3dfbbd4c678c1097957276bb7653b0`。
capture稳定，独立1项/8场景和原runtime 4项均首跑RC0，父review核743项test-input
hash无差异。先前反例及失败准备全部保留，新期望仅针对本次修复。

Header WrongPhase之后实际发Query，先Pending再恢复原key91，然后Cancel→NoCreator，
原owner关闭本地Source/LA，全程不新发Begin。Header已得key后，下一Chunk在Start
前由Clock确认到期，复用原retire_never_started证明退休该pending，清outer end后
held Cancel成功。此两条修复在原consumer/NativeHeap/owner Host范围通过。

反向控制：canonical Start拒绝但descriptor Close未知，保持pending、Header及
descriptor且不切Query/Cancel；malformed Start成功保留start_may_have_effect，
不得退休或重发。Header key0非canonical与transport未知也保留原未决。Query始终
明确拒绝只在64次后Pending/fatal，不铸造key或关闭未证明终态的业务owner。
原runtime测试另外核未知Move只收束原Invocation、不重复Move、不推断Source关闭，
精确typed request/Close失败重试/单次退休及请求ID不复用。

trap输出为解码请求后的Host回调，原runtime使用FakeMm；没有实际kernel Validate
故障注入、全输入/SourceMove/Finalize成功链、Guest或D90结论。5项后续候选漂移
已登记，未把新源码自动纳入本轮通过；death/unknown集成门继续开放。

## P-05 Receive repair: two remaining integration failures

`target/evidence/os-review-bounded-receive-fix-20261014/` 冻结ipc_core
`82c2997fe047220de29cf9e83e6fbdfa820e16aebb62602ca86de4d9969493ea`。
新集中shape已替换旧单附件前门，但原SourceMove测试首先编译失败：新测试调用
不存在的sealed_reply_fixture。仅在evidence副本改为实际sealed_source_reply_fixture，
不改产品逻辑后，原实际invoke_start成功，caller Source句柄不可用，而Receive
prepare返回StalePermit。SourceMove分支仍用旧sole-Borrow helper，后者把同一
Invocation发布的Source Move也作为必须Borrow的附件检查。此为原P05后续接线
反例，test-only修正及原编译失败分别保留。

四种Chunk采用实际MmOrdinaryRequest编码、MM revision和control budget0/bulk
budget1。正常交付首个CatalogChunk已通过prepare→abort→重新prepare→revalidate，
实际commit_bounded_receive在3935行assert_eq!(count,1)触发panic，actual=2。
该断言在Reply创建及附件发布之后；不能用preflight成功代签完整Receive。
`four-chunks-lifecycle-terminal.log` 为1 pass/1 fail、RC101，失败保留。

通过的一项覆盖四phase各自deadline/错误Header长度触发的transport terminal，共8种分类、revalidation
和abort控制；没有声称实际terminal commit完成或正常交付四phase全过。上述测试
使用Host原IPC函数及明示policy/ObjectAccess fixture，尚非生产映射/Guest联合。
已同步coding修正SourceMove选择及commit，并记录live后续修改；本节不将旧冻结
失败称为最新代码现状，须新冻结复验后更新状态。

## Known-key Reserved background scan finite repair

`target/evidence/os-review-seed-scan-fix-20261014/result.json` 固定743输入，registry
SHA-256：`1483701568ae931682637b6d4aaa6f83fc0d34d50959632e0dbaaf211c2af5cb`。
独立2项及原新增1项首跑RC0；父核743项test-input hash无差异。旧反例单独保留。
原Reserved零Source及已接受Source两种状态均选中；按production原cursor/action
表达式推进9轮，Reserved/Building/AwaitingScrub稳定按Query/Query/Cancel轮转，
没有live Reserved饿死后续待处理记录。

已ACK终态不再选中；若新增rejected tail且Close未知，则仍选中清理并保留引用，
成功一次Close后退出，不重发Query或ACK。accepted Source在非终态不关闭，
PhysicalClosed但Close失败仍阻止ACK。以上使用原registry方法、fixture observation
和Close回调，未执行完整bin、实际Source Close或Guest。

kernel owner/helper及测试hash与前次相同，复用前次3项证据未重复跑；dispatcher
变化仅SourceMove选择，Query接管分支未变，diff保留。有限timeout提供后续轮转，
没有立即死亡唤醒或延迟上界结论。key0 validate_unknown仍不由该扫描处理，
caller退出组合保持原3a开放；结束3文件漂移不自动纳入本轮验收。

## P-05 bounded Receive blockers: finite repair accepted

`target/evidence/os-review-bounded-receive-final-20261014/result.json` 固定741输入，
ipc_core SHA-256：
`955a033a9d9465d8773f984270048bd26486c70a75e71b72ea9b1c41c3127494`。
原新测试两处import先编译失败；仅在evidence副本把BulkBufferProfileKey及
VirtualLayoutReservationId引到实际shared::kernel_abi，不改实现或原断言后，
原ordinary测试2项通过。原失败与完整test-only diff保留。

SourceMove用实际sealed Source和control Buffer执行Start、Receive prepare/
revalidate/abort/重新prepare/commit；原Source capability交付provider，Reply只释放
Borrow，Source保持至provider实际Close，fixture keeper最后关闭才完成Source。
原四Chunk测试使用实际ObjectAuthority bulk journal，control0/bulk1、abort/commit
及canonical envelope通过；mapping/resident publication receipt仍为有限Host接点，
不是实际PTE映射执行。

独立原四Chunk反例现四phase全部通过：完整Received envelope再编码字节全等，
revision/op/count/deadline/call/endpoint/origin/currentSender/audit/inline/descriptor
和全部附件槽与原request/context/committed handles一致。额外SourceMove在成功
Start、Receive前到期：prepare/revalidate/abort零custody变化；重新prepare/terminal
commit排空原request scope、移除queue并发布DeadlineExceeded。caller Source不
恢复，provider不接收Source，原keeper仍持实际对象；不能混同正常Receive后的
provider持有。原single bulk/control测试及非ordinary Op42双附件拒绝对照通过。

前轮8项Chunk terminal classification/revalidate/abort所经代码未改，复用原证据，
没有冒称外部bulk映射返还的terminal commit完成。旧两个功能失败本次有限闭合，
完整caller/provider、Native/Guest、BSS/stack仍未验。

结束live变为4ce6bdaf…，新增publication interface_id/revision识别、default cfg及
调用参数，属于产品逻辑变化，不是仅测试import修正；diff已保存并单独排入复验，
本次955a033a通过不自动覆盖这些新分支。

## P-05 publication identity and default configuration finite verification

`target/evidence/os-review-receive-publication-20261014/result.json` 新冻结ipc_core
`7e522603f3fde424f83da9a7166dacf95c6aea1877abd8c50d88d2a3efd83513`，capture无漂移。
原SourceMove及四Chunk真实journal两项直接编译/执行通过，无需修原test imports。
另4项原IPC入口对照通过：同op14但非MM publication、MM id但不同revision，
各自合法single bulk仍可完整prepare/revalidate/abort/重新prepare/commit；双Borrow
被Receive明确拒绝且queue/table/pending不变。fixture policy特意接受该operation
和相应revision，request与publication匹配，用以隔离Receive分类，不代签真实
生产policy允许这些请求。不存在仅凭op14误认ordinary的本轮反例。

无c4-memory-import的`cargo test -p sos-kernel --lib --no-default-features`目标
构建成功，原single/control两项各通过，其他1150项filtered；不是全kernel测试。
共8项PASS，新增publication/default cfg门在此有限范围验收。

前轮完整envelope、SourceMove expiry和8项Chunk terminal证据保持原范围，未因
识别层变化重报整个生命周期通过。结束d18eb7a…仅cfg(test)区变化，整个production
section与冻结版逐字一致，diff保留；未将live代码混入测试。Native/Guest、实际
MM provider和外部bulk映射/返还继续开放。

## Actual production seven-phase coverage boundary

`target/evidence/os-review-ordinary-production-gate-20261014/result.json` 保留13份
相关源快照及hash，纯静态分诊未新增harness或重复Receive测试。production source
SHA-256：`c089165151bbbf02ba23946830adbf83ae5822c53107b488548f4e586ac31529`。
实际MM所有Begin frame先Validate，仅Finalize再Begin；kernel当前接受七phase
Validate，Chunk按原journal匹配Header与bulk，SourceMove先有真实Receive custody。
key0 lookup要求实际caller Query Reply，held Query/Cancel不用Reply。未发现旧
phase矛盾回归，但静态一致不证明真实整条链可通过。

现有source-caller-host的ordinary用例只测真实9-root assembler ordinal8及epoch，
其他6项是SourceFactory认证；received helper用INVALID descriptor且无附件。
没有原Host测试把真实nine_ready、assembler LA、完整Header、Start/Receive的
Reply及Chunk journal一起送入authenticate_ordinary_creator_invocation。其唯一
现有callsite在RV64 dispatch；完整MM handler受target_os=scriptos限制。

剩余门因此明确为原owner联合认证及真实current-execution→MM trap→control→
七phase状态推进，可沿既有nine_ready补聚焦集成测试或用稳定Guest producer验证。
不把root selector、codec和Receive各自绿灯组合成此门通过，也未构造逐项旁路的
替代harness。已同步coding，沿原3a留存该验收边界，无新确定产品finding。

## Current key0 unknown reachability refinement

`target/evidence/os-review-key0-origin-20261014/result.json` 保留11份源快照，
capture/end均无漂移；本轮仅来源追踪，无测试或故障注入。旧bin d6db1455…
的首次Validate非Kernel错误返回WrongPhase并恢复key0 unknown operation；历史
静态路径保留。当前bin `4c9f9a6739a76a7e4639f0b9f2e74f9bdfbceaffae17d43716a23e6afdefa70d`
新增first_validate非Kernel错误直接entry_contract_failure，差异单独保留。

实际MemoryControl为同步Blocking CapInvoke；正常成功返回合法非零key，canonical
拒绝清unknown，snapshot Close失败及首次非canonical响应均fatal。observe/清flag/
restore先于业务ReplyCommit，所以caller丢Header Reply不等于MM丢creator key。
未找到当前正常生产路径遗留存活的key0 unknown；现有该状态测试手动置flag，
只证明防御性lookup能力。不能据该假设要求新增journal、death flag或协议。

这修正当前验收分类，不撤销旧版本历史，也不把RV64 unimp等同实际D90完成。
异常首次Validate、MM死亡及真实Source/table/creator收尾仍沿原D90联合门验收；
caller死亡与known-key收束、unknown Start/Close及完整七phase集成范围保持。

## Header joint fixture input preflight

`target/evidence/os-review-ordinary-header-joint-preflight-20261014/result.json`
冻结16份源且首尾无漂移。原nine_ready要求完整成功producer的source.bin、32B
source-digest.bin与配套generated manifest；最新machine-a尚未生成，旧v4临时
产物已不可用。现有1004B pre-ELF ordinary输入不能作为九根M1BootSourceView。
本轮无构建、无联合测试执行、无新增finding。

最小后续连接已定位：原nine_ready启动→slot5 issuer派生真实assembler LA→原
ordinary_inputs Header与0-budget snapshot→原descriptor/Start/Receive Reply→
authenticate_ordinary_creator_invocation正向及仅revision漂移的拒绝控制。现有
received helper无附件/INVALID descriptor，需窄扩展而非替代auth或启动事实。
该Header门通过也只证明Host联合认证，四Chunk、SourceMove、Finalize/Query与
实际Guest trap/consumer/D90仍分别验收。完整producer输入到位后才能执行。

## Pending seven-phase auth test static review

`target/evidence/os-review-seven-phase-pending-20261014/result.json` 冻结coding
pending Rust/patch及相关owner源，首尾无漂移，patch新增正文与Rust一致。本轮
未应用、未编译或执行；未发现确定auth/checker旁路或伪造成功的测试逻辑错误。
原nine_ready派生LA，实际Start/Receive产生Reply，并调用actual ordinary auth。

Header为primitive字段后直接mint Buffer，未走原snapshot_control_buffer；Chunk
用fixture mapping/publication receipt，未执行实际VM/resident映射闭包。Source
经过原begin/provision/write/seal与Move，但birth/gateway仍Host seam。每phase
新runtime，Begin key固定1且无真实reserve，只能验action/phase认证。四Header
负控仅is_err，不能证明精确拒绝分支；已建议匹配实际typed status。未来即使通过，
仍须按这些有限边界登记，不能标七phase连续MM状态推进或Guest通过。

## New Native18 Host suite receipt coverage

`target/evidence/os-review-native18-host-coverage-20261014/result.json` 冻结33份
日志/支持收据，零漂移，无重跑。kernel原命令在joint checkout使用Jul20 nightly、
32MiB测试栈及`--lib --features formal-m1`，原工具回执RC0，1367/0/5。实际features
含c4-memory-import/default/formal-m1，不含source-caller-host；真实canonical caller
套件是未编译进入，不属于5项ignored（均actual-artifact bulk leaves）。

Shared 29 suites合计552/0/0（含2 doctests），既有14文件partial archive及当前hash
一致。kernel只有命令cwd/dep-info/fingerprint且checksum=false，无与命令绑定的
完整源冻结；不补签当前joint全量同源。Shared七phase为codec/shape，kernel
native_joint命名测试直接owner，不代签真实dispatcher/MM provider或Guest。

## New processing matrix evidence attribution

`target/evidence/os-review-matrix-attribution-20261014/result.json` 接纳矩阵
保留父3a/F1/F2/M1开放的总体范围；最小更正已同步coding。C01当前one-shot
终态后Source/LA Close须实测，连续>16只在交付实际retry策略后适用。P05的
12/default10数值有joint-resume日志及10项selected-hash收据；矩阵当前引用
独立bounded-receive-final不对应这些数字，应分别列原日志与两阶段独立review。
key0历史WrongPhase分支不追溯撤销，当前同步fatal分类与Guest D90未验保持。
旧packaging198/22、kernel1367/5不能继承为16MiB新代或七phase实际调用通过。

## Processing matrix corrections and F2 two-transfer contract finding

`target/evidence/os-review-f2-handoff-consistency-20261014/result.json` 窄核9份
直接引用（full SHA+excerpts），无漂移；更正矩阵SHA-256
`598b4b8ac0cffc0191b189db5959d51031e4ddea48a3e162ad0cd580476b02a8`。
C01 one-shot、P05原12/default10日志归属及key0历史措辞已更正，三项有限文档
finding关闭。P05所引hash roster仅10 selected输入，未升级成完整compiler冻结。

新增F2计划218–220行合同歧义：前文区分MM→assembler的AS export与
assembler→StartPrepare的AS Move，随后未限定取消分支地写“AS Move前detach/
scrub/root-ASID，Move后归permit”。这可能使成功export前销毁AS，或误把export
后尚无permit的窗口当作creator已失去取消权。原design509–526只在成功
StartPrepare消费AS后移除creator custody；相关生产入口均尚未实现，本轮无
测试或已观测runtime故障。

最小更正已同步coding并沿原3a登记：成功StartPrepare消费前若取消/死亡，才
沿creator终结token/attachment/TLB/borrow/scrub/root-ASID；MM→assembler
export本身不提前移除creator custody；成功StartPrepare Move后才归permit
Abort/StartFailed或published D90。未知export/StartPrepare保留原escrow/操作，
按实际结果查询收束，不预判转移。其他新增F2接点明示待实现、未见确定矛盾，
不把空Building或model Host当Prepared/Start通过。

## F2 transfer wording corrected

最新implementation-plan已明确成功export不走销毁分支，MM→assembler交付
保留creator custody；仅成功StartPrepare消费AS后移除creator cancel权并转
permit/D90。取消/死亡与unknown escrow/query单独限定，与design509–526一致。
B MM独立parent-check同时窄核这两段原义，文档待办有限关闭；实际mapped
Building、seal、两次Move、Ready/exit与D90仍未验收。

## Seven-phase auth slice applied and generation input wiring recheck

`target/evidence/os-review-seven-phase-pending-20261014/recheck-v2/result.json`
对原pending作增量静态复核，冻结15输入，capture/end/frozen均无漂移。
原12输入中2 pending和2 caller owner变化，其余8 owner保持；前145行positive/
IPC/Reply/auth及原副作用快照未变。四Header负控从is_err强化为准确
StalePermit/OperationDenied/StalePermit/InvalidDescriptor，fault0新增实际
PM/MM package_instance不等前提。逐项核到原错误分支，但尚无执行结论。

patch新增174行含append空行，与173行pending正文相同；coding已接入实际
571行caller文件，仅替换首条有限Host范围说明。旧expected generation1现改为
独立非零u64环境输入`SCRIPTOS_M1_CALLER_GENERATION_SEQUENCE`，沿原ready
参数交给原M1BootSourcePolicy/source+digest parser，未从Source字节派生expected。
真正执行须把该输入绑定本代producer请求/回执（B实际为9），同时提供原
完整machine-manifest.rs/source.bin/32B source-digest并启用source-caller-host。
当前producer脚本的formal-m1编译不启用该Host feature，不能由其编译绿灯代签。

此片已应用但未编译/执行；Header仍primitive mint，bulk mapping/resident及
Source birth/gateway仍Host seam，各phase为新runtime，Begin key1只验auth门。
不证明完整snapshot、continuous MM状态推进、真实AS/fees/收尾或Guest。
原pending静态历史保留，父核16个留存hash全匹配，回执位于
`target/evidence/os-review-resume-20261014/seven-phase-v2-parent-check.json`。

## Actual C caller execution and ordinary observer repair

C generation10的真实complete source已交原caller Host。原模块路径实际为
production_runtime::source_factory::tests::caller；错误filter的0test历史保留。
真正9项均在九根ready前置被BulkBufferWindowPolicyDenied{root_index:8}拒绝，
尚未进入auth/七phase体；单独NORMAL原验证也拒root3，两侧原因与辅助启动
预算见phase-capacity review新节。不能把已应用的测试或source parser通过
称为七phase成功。1958源/89 C输入冻结、686原Native投影及39项绑定均保留；
live后续kernel/helper变化另列，修复后须新freeze复验并重新绑定Native/Guest。

`os-review-ordinary-cancel-observer-20261014/result.json` 独立核原29 Host方法：
21为旧restart、8为ordinary reducer/callback（含subtests）；mock callback只验
Snapshot+首Header Start。actual C kernel的6个hook/offset symbols均唯一匹配，
原frame/PC+4、Ready角色、不可变Header snapshot、LA/launch/key/AS、phase完整
范围及SourceClose→ACK→LA Close顺序均有public-wire检查；marker来自GDB，
仅有字符串不能通过。SourceMove与receiver SourceClose仍只做distinct计数，
不证明跨命名空间私有对象同一性、实际mapping/Prepared或退款。

独立原fixture两字段反例：第30事件Cancel reply为PhysicalClosed5，第31同
key/AS回AwaitingScrub4，其他request/snapshot/sequence/frame/PC不变，旧
queried_closed粘滞bool使错误trace仍被接受。是observer漏检，并非观察到MM
产品回退；原MM operation observe已有终态保护。

coding已加独立physical_closed状态，拒其后的任何非5 Query/Cancel观测。
live-followup另冻结修正版，两Python及其原Host目标只执行一次，32方法通过；
新增三方法覆盖六种回退、重复终态合法、Query5后Cancel回退，原最小反例
也明确拒绝。旧29receipt/错误trace/旧源均保留，其他并行源码漂移未混入。
有限关闭observer P2，不代签实际Guest、连续MM、AS/Source私有收尾或F2。
父核7211个留存hash全匹配（回执见phase-capacity新节）。

## 2026-10-15：两侧语义修复后的 actual caller Host

`target/evidence/os-review-source-caller-c-20261014/recheck-v2/result.json`
以原C generation10的opaque Source/manifest/digest及独立expected generation
执行原production_runtime::source_factory::tests::caller：9pass/0fail/0ignore/
1372filtered、RC0，原32MiB栈不变。九方法、期望及nine_ready harness与失败
冻结逐字相同；1958源及89实际C输入capture/frozen/end无漂移。686项D源码
投影匹配，仅说明修复源对应，不把C输入执行写成D artifact执行。

九根Ready前置现通过，实际IPC/Reply/LA/auth及七phase测试体均已进入。
Header仍primitive mint，bulk/resident与Source birth/gateway仍有限Host seam，
各phase建立fresh Runtime，Begin key1只验auth、不作真实reserve。因此有限
关闭“只有静态未执行”的状态，continuous MM、实际VM mapping/charges/终结、
Native预算与Guest继续开放；旧错filter零测试及九项RC101失败均原样保留。

同轮两侧actual Source原语义门、blueprint和预算复验RC0，详见phase-capacity
新增节。父核4042留存hash全部匹配，回执为
`target/evidence/os-review-resume-20261014/c-kernel-two-side-repair-parent-check.json`。
D原producer/自动Native13已通过，但额外原kernel bootstrap两侧超65536，
SYS超720、NORMAL超576；该Native P1已登记原3a，Guest尚未启动。

E generation12随后通过自身原20calls/自动Native13、两kernel与HS原门；两侧
bootstrap降至65344/65200，均≤原65536。D栈超额有限P1已关闭，旧失败保留，
细节与1105父hash回执见phase-capacity E新节。scratch修复原Host已有focused2、
formal1368/0/5、default1148/0/4回执，本轮只审不重跑；无--locked和原全量
compile冻结的范围明确保留，不将当前1958源freeze追认为原测试时冻结。
实际E caller由coding另跑，Guest/continuous MM与父3a仍开。原observer LA后
只证额外restore，不强制Clock；除非实际trace另有证据，不称后续Clock通过。

## 2026-10-15：E 实际 Guest 的 protected-store 前置阻断

coding原E九caller已通过，随后启动两个原观察路径：
`target/evidence/m1-20261014/ordinary-source-cancel-e/`与`strict-system9-e/`。
两份实际request均选择E producer startup image、generation12、fresh raw、
restart null，原observer两Python与已审32方法一致，六个hook/offset与实际E
SYS ELF唯一符号匹配；没有使用旧C PREPARED_ONLY计划。独立审计仅观察，
不启动、停止或重启coding进程。

两qemu.log均在D121 inventory/PT-2 frames后输出原HS诊断
`formal raw-slot boot FAILED at protected-store; authority retained fail-closed`，
events.jsonl均为0，未进入kernel_placement/Ready/普通七phase。初次捕获时
observer仍等待，不能预填finalRC或把临时日志当最终回执。此为实际启动
前置阻断，原3a登记P1；当前没有Guest成功结论，也不能从stage名字推定
普通MM、第三窗口或Source取消的因果。保留实际输入/串口/终态，继续沿原
HS/raw-slot/protected-store构建消费链定位，有限Native栈P1关闭不影响此门。

最终独立审查为`target/evidence/os-review-native18-e-guest-20261015/result.json`
（SHA256 a64767f99f9d813b22d5c0809c7939f55bc2659cb5dc5acfbfc73466abce9e11）。
两原最终receipt均FAIL/inputs_stable/零events，outer均RC1；内层GDB/QEMU为0
不改变reducer失败。ordinary停止来自其owner对exact GDB的SIGTERM并由driver
finally清QEMU，审查者未控进程；strict outer1有原coding commandExecution
独立记录，不推定stop来源。688源（686 producer+2 observer）和73 E产物完整
冻结，before/capture/end/review-end零漂移；六hook/layout均等真实config。

两run.raw与E seed分别为不同inode/nlink1，初始100663296B均SHA79a4f7d5…44627，
after均675671a5…0e5d，逐字相同；对seed只有byte8192/LBA16的4096B页内134
字节变化。运行确已写盘，不能说“根本未读盘/未启动”，也不凭该差页签FLUSH、
payload IO、quiesce或seal完成。完整两after已冻结，fresh与同盘重试不能混称。
父核809个留存/冻结hash匹配并直接核两receipt/串口，回执为
`target/evidence/os-review-resume-20261014/e-guest-protected-store-parent-check.json`。
具体BootStoreError仍未确定；没有Ready、七phase、Source Close/ACK/LA或Clock
事实，P1与完整ordinary/F1/F2/M1继续开放。

## E protected-store 的有限静态缩界

`target/evidence/os-review-e-protected-store-20261015/result.json`
（SHA256 17dc3ffb9a4de85aa2f7fb12f6cc26707ca69705a7fdbb79e5ce20f29efadf3d）
冻结169份E原HS/Shared/producer相关源，capture/end无漂移。原HS实际启用
c4-memory-import/default/formal-boot；直接include其同一E machine-manifest.rs
的原Shared public reader首次compile/run各RC0，三镜像slot0 authenticate/
payload verify均通过，payload与E source.bin逐字相同，generation12、SYSTEM9/
NORMAL4。policy来自原manifest.validate/TrustedBootRoster/M1BootSourcePolicy，
未从raw或审批值重造；仅签静态产物按该公开policy可解析，不能替代HS运行
projection/I/O/quiesce/private seal。

两个after的第二控制页均解析为record_generation2、boot_attempt1、candidate_
attempts1、Candidate InFlight，与slot0 identity相符；fresh page1/slot1全零
InvalidMagic属原初始约定。该证据将实际路径下界收窄到控制页写入，未证明
WRITE completion、matching FLUSH、payload I/O或完整seal完成。原raw_boot将
19项BootStoreError统一显示protected-store，transport又把多个adapter错误
折为BootIoFailed，现有UART/GDB未保留具体inner error，不能猜选某一分支。

reader直接输入before/after稳定；74项dependency目录superset与E原proof及
本次post-reader两遍快照一致，但不是追溯的全依赖compile-before/open trace。
父核190留存hash匹配，回执为
`target/evidence/os-review-resume-20261014/e-protected-store-static-parent-check.json`。
继续由coding取得更细原错误/进度回执后复审修复；不重跑已绿套件，不放宽
policy、预算或observer，不据此宣称普通MM已执行。

## 2026-10-15：原 E 诊断正命中 PLIC threshold 条件

原严格两Guest的FAIL保持；coding另跑四个只读诊断，不作Guest验收。增量
证据为`target/evidence/os-review-e-protected-store-20261015/`下
`recheck-diagnostic/result.json`、`recheck-quiesce-positive/result.json`及
`recheck-irq-positive/result.json`，旧弱结论未覆写。每次原诊断receipt只pin其
记录的3输入（E seed raw/HS ELF/template），不是严格Guest的67输入证明；
组合observe.gdb和新取反汇编按本次capture另留，不追认为原执行前完整pin。

首次0x802513b2是poll_boot_attempt_commit Ok(Some)后的正命中，证明该诊断
已通过原matching-FLUSH/durable提交分支，不反签原strict运行。最终sret
tag33/ordinal18经exact E指令和枚举核为Store(BootIoFailed)。第二诊断实际
5个active hbreak（4 payload错误+final），没有错误点输出，不能单凭排除签
quiesce；辅助说明“四个”未计final已在审计更正，不据此改产品或验收门。

第三正命中offset=visible_bytes=10907904，完整payload验证后pending control
为0，begin成功，finish返回Err ordinal27 InterruptClosureFailed、reset flag
0→1，再转BootIoFailed18。此时仍未读PLIC具体谓词，保留该阶段历史范围。
第四实际4个hbreak才固定：hart0/context1/source1、SIE清、device ISR0、
pending0x2、priority0、threshold7、32 enable words全0；生产代码临时priority1
后原claim lw的a4=0，source=1，正走不等分支，恢复enable0/priority0后
WrongState5，pending仍0x2、threshold仍7。observer读取已返回的CPU寄存器，
未重读claim MMIO，也未写目标值。exact E反汇编、原脚本/receipt/标量和
169冻结源父核227个hash匹配，见
`target/evidence/os-review-resume-20261014/e-diagnostic-cause-parent-check.json`。

[PLIC规范的claim过程](https://github.com/riscv/riscv-plic-spec/blob/master/riscv-plic.adoc#L397-L421)
允许polling claim不受threshold影响；[已用QEMU 10.1.5的实现](https://github.com/qemu/qemu/blob/29e39cbdfe8432ac9d2b3bfb944a32c76afe33b8/hw/intc/sifive_plic.c#L70-L105)
在claim寄存器读时复用按context threshold选源的函数。因此本次threshold7/
priority1/claim0是已观察的平台兼容条件，不能用规范模型的绿灯替代。原
close_bootstrap_interrupt本就在E中，不能把它误写为E后的新增实现；相关
46项HiveBase/virtio源/Cargo hash与历史Native17通过回执相同，只签保留hash
比较，不声称重审丢失的旧/tmp源或旧QEMU/firmware等同当前。

当前修法在原owner保存threshold→临时0→exact source claim/complete→恢复
threshold/priority/enable，并回读临时/最终状态，失败保留quarantine；不跳过
device status/pending、全enable隔离、SIE或队列backing保管。新device.rs与E
分别冻结，原E诊断不因修法改判。静态方向合理，实际新Host/Native/Guest仍
须独立验收，父P1继续开放。

另登记有限P2：修复候选的PlicModel::new默认QEMU threshold-sensitive模式，
会让原baseline threshold3的quiesce_latched_target_consumes_only_target_and_
restores_foreign_enables及quiesce_without_retained_claim_preserves_foreign_csr_
and_consumes_target沿旧runtime commit_stop(priority1)变成claim0。此为静态
路径推导，尚无原执行失败结论；须保持原规范模型的默认语义和方法/断言，
QEMU专项显式选择，不能为Mock默认扩散修改不相关runtime产品或删测。

## PLIC 修正版来源、有限 Host 与 F 资源门

`target/evidence/os-review-e-io-quiesce-20261015/result.json`（SHA256 a81352b2…31208e）
核E686冻结及115项HS dep、原claim load→compare正命中、官方QEMU/PLIC来源；
post-E的ab269候选与fb924 v2分别完整保留。v2 device.rs为390110B，SHA256
fb924ebe2daaf8f05606b9120566f66f3455566fc5e1bc19d80ce6337905ea83；只3处
cfg(test)修改：恢复threshold-sensitive默认false，新增QEMU失败用例显式true，
high-threshold用例仍验两模型。生产prefix及两原runtime方法/expect与ab269
逐字不变，未因Mock扩散扩大runtime实现。父核700留存hash，回执
`target/evidence/os-review-resume-20261014/e-plic-cause-fix-parent-check.json`。

原直接cargo HiveBase Host在sbi-rt的43项RV64寄存器编译错误退出RC101，
未运行测试；旧观察“无test result”不能理解为仍在运行。首次carrier缺extern
RC1也保留。coding随后原rustc carrier编译RC0，8项closure测试通过；原shell
测试后又cat，其shell0不独立证明测试binary状态，owner最终receipt另记binary0。
core两组8+3 PASS，RV64 HiveBase --lib RC0分别登记，不把它们说成full HiveBase
Host、最终boot ELF或F预算门。Native --lib发生在v2 cfg(test)修订前，只按
相同production prefix接纳，未追认为fb924全量编译冻结。

增量报告为`target/evidence/os-review-e-io-quiesce-20261015/carrier-incremental-20261015/result.json`
（SHA256 308a9956…df53e5）。独立按原fb924文件7段raw byte ranges重建34472B
carrier，完整VerifiedPlicBinding、前置/closure/helper/Mock及8方法均逐字在内，
仅生成allow header/分隔换行/闭brace，无关键门stub或normalize；父30hash与
7切片再次复核，回执plic-carrier-host-parent-check。其范围不含原两runtime
quiesce方法，不签实际MMIO/CSR时序。有限关闭Mock默认值P2，PLIC实际启动P1
及全运行门保持开放。

F原请求generation13，实际producer PID567956曾独立确认存活，686输入及v2
device匹配原prelaunch/producer inventory。其自身20calls/自动Native13随后
通过；首轮外部kernel门RC1来自写formal-bootstrap-entry.normalized的目录缺失，
在真实栈结论前退出，属于门准备失败，不是产品超栈。原失败保留，owner仅
补目录，attempt2同F输入/原wrapper不变，SYSTEM65344/65536、NORMAL65200/
65536、每侧51 runtime根及后续检查通过；HS123552/131072和13负例RC0。
此时尚无F真实Guest结论，不能由这组Host/Native绿灯关闭原PLIC启动P1。


F最终有限审计为`target/evidence/os-review-native18-f-producer-20261015/result.json`，
SHA256 cb917357cdf953bdb1ab0613e580168f245032dd834cbfc4eeb78e58323035bc。
主审重新核1221个独立文件hash全部匹配，涵盖686冻结源、226 producer交付、
Native13实际proof、分离的首轮/attempt2 gate与元数据；见
`target/evidence/os-review-resume-20261014/f-native-producer-kernel-parent-check.json`。
两侧原runtime graph各51根、最大238512，实际LIMIT507904；首次派生审计误写
262144，现仅更正报告字段并保留metadata-first-pass-result及correction，不改原
预算或重跑门。报告的Guest未启动描述是该次snapshot边界；后续coding已实际
启动两F Guest并报告进入kernel、角色1–5 Ready。这是进行中进度，独立Guest
与九caller审计另记，不追改旧snapshot，也尚不关闭PLIC实际启动P1。


## F 原九 caller 与实际 Guest 的独立边界

F generation13原caller Host九项9pass/0fail/0ignored/1373filtered，原runner直接
保存cargo RC0并SystemExit，测试后没有cat覆盖退出码；总710.138秒、body704秒，
32MiB栈/单线程/原filter保持，未用--offline或--locked。686源测试前后相等并
匹配F completed，原九方法、caller harness和双侧typed bulk修复与C通过版本
逐字相同，未删改断言。39项F公开绑定与实际Source/manifest/digest相符；v2
fb924存在源清单，但HiveBase不是caller Host依赖，本门不签其IRQ测试。
独立报告`target/evidence/os-review-source-caller-f-20261015/result.json`，SHA256
42073c499d6268cef3c6392584c10bd8be2a7c3c4abe50e80be3bbe6424c353c；父核744
文件hash和九原方法名全吻合，见`f-source-caller-host-parent-check.json`。

本次nineReady实际只选择SYSTEM local identity及SYSTEM9 root policy，再通过
原blueprint/materializer/Host Start-Ready；完整Source虽同时解析NORMAL4的
结构/digest/generation，没有在这些方法物化NORMAL四根或验其root blueprint。
七phase仍是逐phase新建Runtime的认证门，Header mint、Source birth/content、
bulk/resident/device等原Host seam保持。原运行前未记录test ELF hash，现留存
ELF/dep-in/fingerprint不追认为原执行前二进制冻结；未以有限通过签continuous
MM materialization、NORMAL运行、F2/D90或Guest。

F实际Guest初始审计固定在2026-10-15 02:06:18 UTC，原ordinary7/9与strict
SYSTEM9 8/9 Ready；四QEMU/GDB进程当时在运行、均无最终receipt。686源全等
F completed，67项producer事实/实际ELF hooks及generation13交叉核通过，两个
driver与E逐字相同，observer仍要求九根Ready及各自原完整公共wire reducer，
未缩义。只读冻结报告`target/evidence/os-review-native18-f-guest-20261015/result.partial-initial.json`
SHA256 93e07fa630211b73e228b91dd91d51467e2dfebd80d0a1a8be9028fee2a5507e；父核
787个冻结文件hash，回执`f-guest-initial-partial-parent-check.json`。这是PARTIAL
而非通过，运行raw只stat，不读取/签其终态稳定。原1800秒timeout窗口尚未
到期，继续等待原最终回执，不为review另起或重启Guest，PLIC启动P1保持开放。


## F strict SYSTEM9 真实终态与 PLIC 启动 P1 有限关闭

原`strict-system9-f`已PASS，原coding工具对象exec-a0ef3d10-ee81-4741-a4a4-
fcb1c99741d2实际completed/exitCode0（799370ms），另核GDB/QEMU均0、无timeout，
没有从内部RC倒推外层或因PASS字串单独签名。原21events顺序为placement、
九对Ready、post_nine_restore、finish；canonical roles为[1,2,3,4,5,6,7,8,11]，
每对digest/同saved frame/canonical/status0/原PC+4均核。原observer/driver与E
逐字不变，原前后完整inputs相等，686源与67项实际producer事实无漂移。

独立终态报告`target/evidence/os-review-native18-f-guest-20261015/result-strict.json`
SHA256 22d23f84bfcd9b8cd29669cd2a3cb217d813100c3ee1d278b720b03eba902fa8；
metadata-map-strict另列冻结文件。父审814个冻结文件hash全匹配，并独立核九对
原events、完整before/after与原外层工具对象，见
`target/evidence/os-review-resume-20261014/f-strict-system9-terminal-parent-check.json`。
原QEMU PID退出后才取stopped raw，SHA256 05b5d2b9259a9d24d24a8dcde2328af1221fda3e72c7cf07c64aa52d00442d0c
匹配原terminal after；先前live raw未取hash。此结果足以有限关闭E的PLIC
protected-store启动阻断P1，原E失败、四次诊断及首轮门准备失败均保留。

本门只签F strict SYSTEM九根真实Ready和有限boot路径；ordinary此时仍为八根
Ready的进行中原运行，不由strict代签其Source取消/ACK/LA Close，更不签NORMAL
Guest、mapped/Prepared、连续MM/heap/D90、Clock进展、F1/F2或整个M1。3a父项
保持开放。coding已在独立ordinary-mapped checkout开始F2，review以其自身冻结
源另核，不把后续实现混入已验F。


## ordinary-mapped F2 首片的来源与实现边界

新checkout为`target/m1-worktrees/ordinary-mapped`、分支codex/m1-ordinary-mapped，
独立冻结02:14:14 UTC的686源相对已验F仅assembler_catalog.rs与mm_ordinary_input.rs
变化，before/frozen/after零漂移。新增check_selected_source_with/with_checked_plan
借用完整原NativeLoadPlan，保留旧wrapper、完整checker/source/winner/object验证和
错误传播；code_count直接来自原plan.members.len，不从projection反造plan。
当前未发现可证明的新功能或工程缺陷，也未新增owner表、资源上限或取消权威。

审计结束时mm_ordinary_input再增加两cfg(test)方法，另冻结为增量；生产prefix
逐字相同。这两项仅Host Vec placement/BSS/reloc和callback拒绝断言，尚未编译
运行，不表示PTE/真实mapped backing。resident/PTE/creator/Source/charges原owner
与F相同，Private Stack backing、实际detach/scrub/root-ASID与mixed published
Source+unknown预约收尾仍未交付，按原F2合同待后续真实接线及联合验收。
独立报告`target/evidence/os-review-ordinary-mapped-f2-20261015/result.json`，SHA256
f600b22e5aa59e82826d261cdcb8fdad34cf074dea5c4f81868f827957745c28；父核698
冻结文件hash及两文件差异，见`f2-mapped-initial-parent-check.json`。未运行新门，
未把活跃checkout后续修改追入本片，也不把本片混入F已验Guest。


## F ordinary 原失败与 Snapshot 观察器 P2

原ordinary-source-cancel-f已终结FAIL，耗时1743.929秒，timed_out=false、GDB1、
QEMU0。20events为placement+完整九对canonical Ready+MemoryError，失败地址
0xa5619600；无ordinary_call或取消阶段事件。原driver只有RC0才运行ordinary
reducer，这次RC1使reducer未执行，因此verdict_error=null不是验证通过。当前
原外层工具退出对象未取得，明确unavailable，不从GDB1反推外层1。独立报告
`target/evidence/os-review-native18-f-guest-20261015/result-ordinary.json` SHA256
b82fa2038f974cc73071d8f46debe8e6dd720ce7b5e704c69afd2edf3077b4c0；原67项
producer、686源、四冻结code与实际hooks/工具前后闭环，主审845冻结文件hash
匹配，见`f-ordinary-failure-parent-check.json`。原QEMU PID退出后stopped raw
才复制，SHA256 ae6678beef82b44db7a26a19e8ea701eac6c03158a6dee6eb06dd870a7855164匹配原after。strict PASS及其814hash报告均保持。

直接失败机制是原GDB Python内存读取异常，不能把这个prefix签为ordinary
取消通过，也未观察到MM业务拒绝、panic或产品fail hook。exact F的静态补核为
`static-translation/result.json`（SHA256 13abe738…c936b）：trap不改satp，原hardware
匹配gate要求read_satp等于本execution、sstatus=2<<32；公共NativeTrapFrame仅
regs/sepc/scause/stval，不含satp。原生产Snapshot先CurrentUserRangePermit，再
copy_from_current_user，uaccess leaf设置SUM后才load；observer在handler入口
直接inferior.read_memory(req[4],req[5])，两者读取条件并不相同。原失败未留
完整request/translation CSR/PTE，不能由地址大于RAM末端断定坏pointer或换错AS。

[QEMU10.1.5原debug页转换](https://github.com/qemu/qemu/blob/29e39cbdfe8432ac9d2b3bfb944a32c76afe33b8/target/riscv/cpu_helper.c#L1659-L1679)
使用当前mode/SUM的mmu_idx；[同一转换的user页检查](https://github.com/qemu/qemu/blob/29e39cbdfe8432ac9d2b3bfb944a32c76afe33b8/target/riscv/cpu_helper.c#L1513-L1528)
在S模式且SUM清时拒绝PTE_U，debug标记不豁免该检查。因此仅“active AS installed”
不足以授权observer直接读取合法用户descriptor。官方commit源已单独留hash。
原两observer函数在受限debug-read模型中各执行一次：拒读时精确MemoryError、
尚未建立Snapshot pending；允许读时才捕获64B。此为合成合法请求的有限模型，
不重演原未记录request，也不证明实际原PTE；证据及脚本见
`observer-memory-static/qemu-debug-memory-source.json`与`original-snapshot-read-model.json`。

3a新增P2只处理该观测缺口：沿原完整Snapshot/uaccess路径取有界公开descriptor，
绑定同frame/原请求及成功reply，保留immutable handle关联和全部七phase/Finalize/
Cancel/PhysicalClosed/Source Close/ACK/LA Close及cleanup终态。不得通过改产品
SUM/权限、放过异常、伪造descriptor或减少reducer条件取绿。新observer单独冻结
后重验原完整actual Guest；原FAIL/strict PASS均保留。verifier.py不在686产品
projection内，修正观测工具无需混入F2产品源。普通F1/F2/M1仍未闭合。

## ordinary-mapped 的有限 namespace 与 MM 增量

`os-review-ordinary-mapped-f2-20261015/recheck-kernel-actions-1/result.json` SHA256
09782df3f74a8f0868bb6fa4329012aa500ddbf32e783d38c7d1c9bd54aa0d3b冻结686源、
相对首片7项差异，父692hash匹配。新namespace prepare从原object/mapping/
operation/scope游标预检，不从creator key造ID，pending/溢出先拒、commit后不
回退高水位。生产boot materializer在完整registry/import投影通过后导入其已有
scope，新增非零/Minted guard并沿原release拒绝回滚；该生产效果不是整体inert，
但尚未新Host/Native/Guest验收，不继承F绿灯。冻结时InitialStack action6仅有
codec，未正式接生产parser；原actions1–5正文与C4 cfg保持，fresh MM/LA/deadline、
过期后原终结、Source交错及统一hard cut仍待实际接线。后五项live修改另存未审。

MM侧`os-review-ordinary-mapped-mm-20261015/result.json` SHA256
964e09d9340dd43dd97c4df316983665404c9177701eea7a0c8d2725a93665b3只冻结69项
system-services源/上下文，父82文件hash匹配。三文件变化为提前取correspondence、
assembly_runtime cfg和两个callback tests；原完整plan/place/materialize断言保持，
未发现stub或缩义，未执行。提前correspondence只静态取元数据，分配峰值未验。
registry/bin与首片相同，实际Stack/PTE/export仍未接线；不把WIP缺口写成已交付
回归，也不把这组静态增量签为mapped验收。


Snapshot ABI专项`observer-snapshot-abi/result.json`（SHA256 31b402b9…af46b）确认
req[4]/req[5]分别为caller-local用户VA/byteCount，两个actual F hooks均在原
Snapshot copy/mint Buffer之前，未发现索引误读。它与exact F静态补核、官方
QEMU来源和两状态原函数模型经父908冻结hash复核，见
`f-ordinary-snapshot-abi-static-parent-check.json`；这个数量含递归绑定的既有
冻结源，不能当作新增测试或失败时CSR/PTE证据。新observer版本另行review中，
P2不因源修正开始而关闭。


## Snapshot 观察修正的有限验收与两次独立失败

`observer-repair-v1/result.json` SHA256
acee096019b78de9b9cb413c9ab24a22c98eef106ea8b639e1c87531e37f017d分开保留
cd224 v1/34方法d1bbac初始快照、后35方法a9f447，以及c462 v2/35方法60578。
新链从同一saved frame的Snapshot原请求，经真实uaccess entry核输出/输入指针、
长度及direction，再于原success点核end指针/count0/direction0，只读取精确的
kernel输出副本。仍须原Snapshot成功Buffer/count、同frame/PC+4，才成为后续
immutable handle proof；不再入口raw读用户VA，不写CSR或目标数据。原default
OBSERVER literal与strict/ordinary两个reducer AST逐字保持，七phase门不缩义。
真实F ELF原hook方法RC0给出copy0x3fea0/success0x3ff38，独立四处机器码核符；
此为artifact/静态核查，不能当作新的运行期copy观察。

v1后35项与v2各35项Host均有joint/mapped两侧原commandExecution RC0回执，
主审核了四份原completed/exitCode0及完整Ran35/OK输出，未另跑。原执行命令
没有原子run-start/run-end源manifest；版本配对依据owner源/hash回执、独立冻结
源和原时间顺序，不追认后改测试为早先执行。v1初始34方法快照另存，不混为
后35。主审36个直接留存文件hash及三个版本default literal/两个reducer AST再次
核符，见`f-ordinary-observer-repair-v1-v2-parent-check.json`。

修正版原预检第一次缺libpmem加载路径：外层RC2、QEMU version RC127，无request/
events且未启动Guest，原stderr保留。随后cd224的actual uaccess Guest外层RC1，
GDB1/QEMU0、2.02981秒、非timeout、67producer/4code/3tool输入稳定；仅placement
后报runtime uaccess success opcode differs，未到Ready/ordinary_call。stop raw在
QEMU退出后才保全，原before/after/frozen均3663c303…6f9eb。此为原observer guard
拒绝，现场runtime字节/翻译未捕获，不推成产品uaccess异常。c462仅将同一
runtime指令核对后移到九Ready后首次capability；保留ELF与真实runtime检查，
默认literal/reducer不变。到独立报告时尚无c462新Guest request，P2保持开放；
后续actual原完整取消链仍须独立验收，前两失败及旧F ordinary/E失败均不改判。

## owner-1 中间态取消与 HS 顺序的接线前缺口

`os-review-ordinary-mapped-f2-20261015/recheck-mapped-owner-1/result.json` SHA256
e39c384d48ed435041303c415dc5c743587eb8c3e724d00f5d59c9a4d93549bd冻结687源，
before/frozen/after稳定，相对actions-1五改一新增；父693文件hash及6差异核符，
见`f2-mapped-owner-1-parent-check.json`。冻结时原生产parser仍actions1–5，新
owner函数没有生产或测试caller。以下是已成形函数的具体实现缺口，须在正式
mapped接线前修复/验收，不称当前已部署Guest回归；结束后八项live差异另存未审。

- `memory_control_initial_stack.rs:133–175`将Prepared mapping/leaf留在VirtualPrepare；
  原`lifecycle_ordinary_creator.rs:598–605`的D130因同一token返回WouldBlock，
  新stack release在320–328只接受detached+Mapped。finish在239还走fresh gate，
  到期/死亡后不能继续原物化；因此中间态不能仅重试Mapped release，须沿原
  mapping/leaf/HS pending token退出和查询，随后原detach/scrub/root-ASID及费用收尾。
- 原namespace在`memory_control_anonymous.rs:247–293`消费N+1/N+2，Source admission
  957–983与anonymous admission1701–1709仍只有原两类barrier，不识别ordinary
  in-flight。其他owner先发更高ID时，原HS workspace_memory570–586将未见过的
  低ID判Stale。必须使这组预留与原Source/anonymous共享真实单namespace顺序与
  原pending/互斥，不只验纯allocator；unknown沿原ID结果收束，不重复创建新账。

原initial_stack=None的Building Cancel仍走owner→无marker→Vacant原前置，13项
选定旧方法逐字相同，过期/死亡Query/Cancel不引入fresh create gate；新物化的
fresh MM/LA/deadline仍须正式caller接线。新creator内联state含16项数组，fault
槽另有marker，报告列按值构造/借用/Option::take边界，没有执行sizeof或推算
BSS/栈预算；以后同源Native原门必须独立验，不能继承F的65KiB通过。3a新列
接线前门，包含partial失败、unknown、到期死亡、Source/anonymous交错和actual
mapped取消；该有限review不关闭完整F2 loader/Prepared/Start/VU/exit。


## c462 同F uaccess2 的实际初始绑定

新原ordinary-source-cancel-f-uaccess2确已运行：driver779445，QEMU779511/GDB779512
同父且cwd为ordinary-joint，driver起于02:48:17 UTC；QEMU fd9指向该run.raw独立
inode。02:54:15 UTC初始snapshot为17events/八canonical Ready、0ordinary_call，
无terminal receipt。verifier c4626163…d1e69、observer0984fcc8…bc281c与已审v2匹配；
686源逐个before-copy-after相同并等F completed，67producer/4code/3tools全部
独立冻结核符，13个配置钩子与actual F ELF及原uaccess四处机器码绑定。
独立初始报告`observer-v2-guest-retry/result-initial.json` SHA256
d4849b637bb832e582970a1bbc867c318615e4c408b57e03c4046271783f0476；父772冻结
文件hash核符，见`f-observer-v2-guest-initial-parent-check.json`。运行raw仅stat，
没有取hash/复制或签终态稳定；全部原ordinary门和实际input-after仍待验。

初始报告两个派生字段有独立更正，原d484字节保留，见correction-initial-derived-
fields.json（SHA256 78dbfaf7…acdeb）。原driver的request hash是完整watched含
frozen4的json.dumps(sort_keys=True)语义digest，不是pretty文件字节SHA；父复算
452d4980ffe14421d84fa9ffbed907f4c802e671b8849bf246e70033cbef3368精确等原request。
初始raw byte0也不是slot0 header，零magic/gen0字段撤回；原manifest slot0 LBA2048
乘512为1048576，immutable seed正确header为SOSSLOT2、generation+32为13，source
+24/native原request/assemble参数也为13。父再次读独立冻结seed/header核实；
这些只更正审计派生计算，没有产品/输入漂移或新执行，不替代真实Guest终态。


## owner-2 三向 barrier 与局部 abort 增量

`os-review-ordinary-mapped-f2-20261015/recheck-mapped-owner-2/result.json` SHA256
d56df757fd697de3fdff35ea2508e7160395a71498e1aa74a362587679ca951c冻结687源，
before/frozen/after稳定，父693文件hash核符，见`f2-mapped-owner-2-parent-check.json`。
统一namespace_prepare_pending已覆盖ordinary namespace、Source producer/factory、
Source无owner新消费与anonymous新Prepare共5个新admission点；exact Source/
factory/NoOwner、anonymous及ordinary同key重放均在gate之前，原closure/release
不经过新gate。ordinary从原Created lease投影，非Mapped阶段含Aborted仍pending，
Mapped放行或abort原state.take后恢复。此片静态补了owner-1的ID overtaking，
未发现新barrier缺陷，不新增独立pending账；18个选定旧方法逐字Eq，过期/死亡
Query/Cancel及Source cleanup保留，不因新创建前置禁止原终结。

中间态abort实现已有begin→原HS请求replay→Aborted→原leaf/mapping/resident/fault
逆序→Cancel，不再描述为完全未实现。本片只核局部token逆序和barrier恢复；
原HS Stale不能证明资源未分配，必须核原权威terminal/absence语义才能签完整
退出。当前新增tests是mock/has_pending断言，不等于真实三向admission：仍需用
原Source producer/factory/NoOwner及anonymous入口验阻断且零效果、exact replay、
Mapped/abort后恢复，以及unknown/过期死亡的原收尾。完整Host/Native/Guest都
未由本轮执行或接纳。收尾后10项live变化含dispatcher另存未审；不将其接线
追入此片，也不继承F已有65KiB预算和Guest结论。


## 原 HS 终态语义与可复用收尾

`os-review-ordinary-mapped-hs-terminal-20261015/result.json` SHA256
aedf9998c234039f53c3f59dd86a66e59b28bdbed6eb49aa79d9a9f112d44ce5静态核27源，
分首21及后补6各自复制稳定，不是一次原compile闭包；父34留存文件hash核符，
见`f2-hs-terminal-semantics-parent-check.json`。三项live后续版本另列未审，本轮
没有执行Host/Native/Guest或把原测试意图转签PASS。

原HS workspace memory v8支持Prepare/Commit/Materialize、Observe、Abort、Release、
Acknowledge，没有generic Absent/NotApplied wire。Stale3合并内部NotFound、旧ID和
binding失配；Observe找不到也只返回Stale。Prepared已可持真实extent lease及
Preserve quota，未Materialize/mapped_extent=None不能退款。ACK只退休回放或记
upstream_acknowledged，原anonymous live Committed甚至可ACK且继续持物理owner，
不能从ACK或journal消失反推不存在。

沿原phase-aware owner已有确定路径：Prepared用Abort取得Aborted；Committed/
Sealed先关闭原访问域，再Release取得Released；记下exact terminal后再ACK。
首次NotSent/合法首次拒绝只有在原owner确定无earlier uncertain send时才可作
absence；unknown后的exact Prepare ResourceExhausted因journal lookup先于capacity
可作可靠负结果，其余genericStale/后续NotSent继续持pending/charges。Source
Unallocated6是原consume_source_absence生成的精确tag，不能借给Stack；ordinary
ConsumedNoCreator与PhysicalClosed也有各自原owner前置，不能凭高水位/lookup miss铸造。

新Stack冻结片的AbortPreserveObserve/AbortVirtualObserve实际发送Prepare；
恢复可能未到达的exact原创建意图与查询已存终态须区分，HS Prepare对Released
回放返回WrongState，而Observe可读取Released。same-id Prepare恢复可能新建
Prepared后再Abort，不是无副作用查询；它属于原未决cleanup，须保留原历史和
到期后收尾许可，而非重新开放fresh创建。该冻结没有把Stale消费为terminal，
也不能为绕过它强制清page/leaf/charges。可复用原adapter/BackingCustody/phase
aware absence discipline，不另造第二账或通用负回执；最新owner-3正按同一冻结
源复核具体修正与原4项Host范围，完整退出门继续开放。


## owner-3 原四项 Host、真实 dispatcher 与同片 HS 复核

`recheck-mapped-owner-3/result.json` SHA256
701ea4d7ef045fb9b89d161714e979db5c1d5f78720e7db36ce57e323acc321b与HS专项
`os-review-ordinary-mapped-hs-terminal-20261015/recheck-owner-3/result.json` SHA256
be481f37aa99f95fb81824210bac04db5a850be92c669543ad5e157b899074b6共享03:03:41 UTC
同一687源快照，manifest3e260afd…45d4，before/frozen/after稳定；不各自追live。
父698文件hash和共享manifest、原4方法名/结果行核符，见
`f2-owner3-four-host-hs-parent-check.json`。后7项live修改含MM新接线独立未审。

原coding child工具exec-06a07773-695e-47a5-aa9d-eddb94554831实际completed/RC0，
原log bca2cd3a…df71a记录4pass/0fail/0ignored/1375filtered、body0.19秒。原命令
stable/offline/32MiB、--lib formal-m1、ordinary_initial_stack_ --nocapture，没有
--locked。前置E0284的编译RC101没有执行测试；后续final-owner/ACK两个4pass
及仅tail+rg检查RC1另存，后者不是测试失败。没有原run前后完整source pin，
不能把原4pass追绑到本次687源或最新ACK/absence修改。四项确用原kernel lifecycle/
resident/fault/VM逻辑；HS每次新Fixture的Mode mock没有HS journal/FrameLedger，
不覆盖真实三向admission。所谓LA91分支是mock Materialized receipt后finish.is_err，
不单凭该断言签真实Clock到期/PTE零效果；原PTE preflight逻辑另有静态支撑。

此片action6 parser及实际RV64 dispatcher、Cancel/过期/MM死亡continuation已出现，
不再说完全无生产接线；但rv64-only dispatch没有编入这四项Host，冻结MM consumer
尚无InitialStack使用，仍须同源RV64编译/原预算/实际wire与mapped Guest联合门。
创建路径每次HS效果前后复核当前MM/LA/deadline；旧cleanup走retained owner，
到期后的same-id恢复不被fresh创建条件阻断。HS专项有限接受exact terminal后
ACK、丢失结果保留原action重试、Mapped真实physical close后才ACK；Creator
Acknowledge入口也先调用HS ACK再遗忘原key，不丢未决回放。Abort仍以原Prepare
恢复意图，未接可靠absence消费，Stale/unknown保留pending没有被当NoAllocation。
因此不能从局部4pass关闭完整HS退出/费用/Source混合态、F2或M1；最新MM接线
和absence修正按后续冻结片另核。


## c462 同F重试的原始超时终态

原ordinary-source-cancel-f-uaccess2已按原1800秒窗口结束，外层工具
exec-c06bce60-c877-4485-9307-9d084d2984fc为failed/exitCode124，主审另读原工具
对象核实；原receipt为FAIL、timed_out=true、elapsed1800.245548664秒。GDB返回码
为null：TimeoutExpired分支没有赋值，不能改写为1或-9；QEMU0来自finally清理，
early-exit为null，不能当作Guest成功完成。原reducer因RC124/timeout未执行，
verdict_error=null也不表示通过。

19events仅placement与九对canonical Ready，roles为[1,2,3,4,5,6,7,8,11]；没有
ordinary_call、failure事件或finish marker，末条为role11成功Ready回复。没有
post-nine实际PC/callback/pending、运行期opcode gate或uaccess copy成功记录，故
“零ordinary_call”不能推出没有执行业务，也不能凭本次timeout区分产品与observer
根因。35项Host模型和离线ELF钩子核对未替代实际完整七phase取消验收；下一步
先定位原路径post-nine进展，再决定修复与原门复验，不延长原timeout取得通过。

独立终态报告`observer-v2-guest-retry/result.json` SHA256
f638dc58f5ead261f993e7db10b37444043defed8312fbb6f05dcb3d6fb1f566；原receipt
SHA256 cee6d31d7030fc348afb952eb4fae693a33e1cc678667deef0261e02be1d985c。
686源仍逐项等F及初始冻结，原before/after相等、67producer/4code/3tools终态
全匹配；三原PID消失后才复制stopped raw，原/复制/复读均为
5d8a8c2a954cbdf94b8b0fd4a1d1164e4c952283069b1fedc2296c2564004cb7，等原receipt。
主审799个冻结文件hash、710个声明引用、686源初始/冻结/终态及原raw核符，见
`target/evidence/os-review-resume-20261014/f-observer-v2-guest-terminal-parent-check.json`。
初始两派生字段更正继续随报告保留。原MemoryError、loader预检失败、cd224
opcode拒绝与本次timeout是不同原运行，不互相覆盖；strict SYSTEM9 PASS独立
保留，Snapshot P2、ordinary/F2/F1/M1继续开放。


## Native19 / MC7 与 MM action6 的同片有限核查

`recheck-wire-hardcut-1/result.json` SHA256
c80676de271452968f60de25d2bac1e650a0e778da731b362ffd1e984b427c11冻结03:16:24 UTC
同一687源和13文档；源manifest a706d993…66d1，before/frozen/after完全一致。
Shared action6固定8word，经MemoryControl7、正式RV64 dispatcher、MM原snapshot
调用及3word观测一致；复用原op9/right1<<8，没有增加handle/right/op或response
附件。SystemMemory5/MM Entry5沿用，Native19要求exact major并拒旧18。第一
consumer只做一页Private Stack映射后原取消，不表示完整image/relocation/StartupData/
seal/AS export、Prepared/Start、实际VU/fault/exit已实现。

相对F，C3/default与C4 profile、机器数值和producer字节不变，原完整runtime_memory
Eq与exact negative断言保留。原独立golden preimage的变化只有MC revision/opset、
root/issuer major及派生digest，没有增加容量或放宽预算。MM仍借完整checked plan
复核原Source，保留同key/AS/layout与未知调用的attempted状态，不从普通Building
观测推成物化成功，也不在unknown后重新Begin。此次静态路径未找到可证新缺陷。

捕获时18个fixture ELF仍为Native18；原MM focused新4项在Manifest前置失败，
后续fixture/corpus迁移73项源变化另列未审。后来focused15/default332通过与C4
三项machine catalog失配是另一批输入，不追绑到这个旧ELF快照。原MM RV64
check RC0仅证明compile-check，未交付新ELF或通过Native13/内核HS资源门。
父838冻结hash、687源和13docs、五类原F policy字节Eq核符，见
`target/evidence/os-review-resume-20261014/f2-wire-hardcut-1-parent-check.json`。

主审另读原kernel child工具：exec-972a5d05…af02为原入口三向1pass，
exec-58b765fd…229a为formal1376pass/5ignored，exec-48632398…5227为default1148pass/
4ignored，均RC0、stable/offline/32MiB、没有--locked。后续strong replay首轮
RC101（1pass/1fail）与修正后2pass/RC0保留，死亡ACK后formal1377/default1148
也有原RC0；这些原工具及七份log冻结单列，没有原全源run前后manifest，不追
认其与03:16片完整同源。HS专项只沿此同片核已含的absence/死亡/三向方法，
后续方法按自身快照复核，不能用Host数量关闭实际HS回放或mapped Guest。


## 原F post-nine 的有界静态定位

`observer-v2-guest-retry/post-nine-static/result.json` SHA256
2873441eef35eb6a71132ad9d7df635c0ca193ce583d31e74aad866df2bd1984没有定位确定的
新observer顺序缺陷。最后Ready回复先emit，随后才更新pending/seen、安装两
capability断点并returnFalse，所以第19条不证明断点安装完成或Guest已恢复。
正常源码路径确实先安装再返回，没有明确必然漏掉首次调用或主动停住的分支。
原restore hook也是leaf入口，后仍有projection、CSR/GPR恢复和sret；保存的
sepc_after不是实际Native续点命中。Assembler在Ready后还先做Clock、LA narrowing
Snapshot与Source获取检查；这些调用及Snapshot proof成功有静默路径，因此零
ordinary事件不能将停滞定位到某次业务或observer异常。

下一次最小补证为独立diagnostic输出中的有界arm前/后状态，再确认实际Native
续点或sret、首次capability入口和原runtime opcode gate的positive命中。保持
canonical events、全部reducer条件与原1800秒验收门不变，不能由诊断标记签PASS。
本轮没有新Guest或产品修改；父7文件/41引用hash核符，见
`f-observer-v2-post-nine-static-parent-check.json`。P2根因继续待定位。


## 同片 HS absence 与两项后续修正边界

`os-review-ordinary-mapped-hs-terminal-20261015/recheck-wire-hardcut-1/result.json`
SHA256 83ce92da3c29cf17f93ff7f9aa4bb835058fc8a3d1e98507ce53d648e898d3cf复用03:16
同一687源，不读取后来fixture。exact correlated Prepare Rejected(ResourceExhausted)
才构造absence，并要求原request/action/Abort恢复phase一致；HS exact lookup先于
capacity，故可处理此前unknown。Stale/Uncertain/Conflict及后续NotSent仍保原
pending，不当退款或terminal；已经Committed的Virtual仍Release后ACK。五准入
点确实调用原方法并核selected零效果/恢复，HS结果仍来自Mode fixture，不等于
真实HS journal容量执行。父20文件hash核符，见`f2-wire-hs-absence-parent-check.json`。

冻结片两条问题须沿后续delta验收，不追认后绿覆盖旧错。第一，原helper在Source
Closed后仍期待创建入口返回Ok（anonymous_tests5532–5535），原对象合同应为
AlreadyCompleted，恢复查询应核原Closed记录；这也正是后续strong replay首轮
1pass/1fail的前置，不应修改生产合同取绿。第二，creator已PhysicalClosed但
HS ACK丢失且MM死亡时，旧death selector1808只选非terminal，consume1942–1952
也不查待ACK，会漏掉原HS回放退休工作并遗忘request；不能由此推成物理页未
Release或重复退款。后续原Host死亡ACK1377pass及Source replay2pass已另留，当前
只冻结四核心文件核修正与原replay/charges纪律，不借这些数量签实际Native/Guest。


## 两条精确增量的有限静态通过

`os-review-ordinary-mapped-hs-terminal-20261015/recheck-terminal-ack-1/result.json`
SHA256 2ac5f69a775d7fe64f1e6c4ebf12e413d4c0adddd2c579404961830bd0adbd76只冻结四
核心文件及一项明确helper，before/copy/after及review-end稳定；沿03:16原687源
关联，不重拷或混入后来fixture。production_runtime_source.rs逐字不变。Closed
Source创建重放和find_source_creation现保AlreadyCompleted，用原Query lookup核
同一Closed Source；Prepared anonymous重放保原请求且回调若新增HS立即失败，
原namespace/table/owner零效果断言保持，没有放宽生产创建合同。

同一has_unacknowledged_initial_stack谓词现覆盖死亡key选择及consume前置，
PhysicalClosed但ACK未确认仍选原key、consume返回WouldBlock；原两request保留
至MappedAcknowledged，unknown未提交ACK时不清state，也不二次Release/计费。
新增死亡断言在drop原ACK结果后，先核原Closed/两请求/不可遗忘，再核确切ACK
完成后才退休。这是原owner内的两处最小修正，没有新journal或terminal权威。

父19文件hash及上述关键代码/测试行核符，见`f2-terminal-ack-1-parent-check.json`。
原strong replay首RC101及后2pass、formal1377/default1148执行继续单列；没有原
全687 run前后pin，不能将本次五文件静态片追绑为原完整执行。只有限接受两条
具体增量，完整partial/unknown/死亡、实际HS集成、Native与Guest不由此关闭。


## 原 HS 两完整模块的 70 项 Host 有限验收

`os-review-ordinary-mapped-hs-host70-20261015/result.json` SHA256
1ff072b13ff51e3a5031652378bcbeccdd75154f6d2533cb7fe9862b8d919dfb核原工具
exec-d4c666d0-45e3-4cbc-9c7f-2a0e6113497c外层及cargo均RC0。原命令为stable/
offline/--lib/--nocapture，Host test stack32MiB，没有--locked。carrier直接path
包含完整原FrameLedger/WorkspaceMemory及其tests，不替换生产实现；20+50项
全部执行、零fail/ignored/filtered，70个原方法名与70条OK日志逐项相等。原F
69项方法及断言正文未删改，仅新增guard3页计费一项；两生产模块字节仍等F。

原before/after的123输入全等，115是shared子树，另有5项HS/Cargo和3项carrier/run；
独立复制与end核符，原receipt/log hash匹配。独立generated lock31记录及工具/
环境另保留，没有追认其为原run-start executable pin。父147文件hash与123源、
70方法名/日志独立复核，见`target/evidence/os-review-resume-20261014/f2-hs70-parent-check.json`。

原测试仍使用NoMaterialization/Data/ReleaseData/CacheData等trait doubles；名为
wire_commit_decommit_uses_the_real_data_plane的方法实际传ReleaseData记录器，
不等于在VS实际执行scrub。有限接受这两个完整模块的计费、journal重放、
unknown/absence合同Host，不能由其名称或70项数量签kernel action6→HS一体
执行、真实物理清理、Native预算、Guest、完整mapped loader或M1。


## Native19 G 的新 fixture、producer 与静态预算

新G generation14独立687源逐项等原completed，before/frozen/after/end保持；
source inventory manifest为69d49b9f…6c93，实际assembled/source.bin文件SHA256
为cdb873a5…336d，两者与domain-separated BLAKE3 source-digest不可混用。原工具
exec-5fa6a55f-645e-4c0d-be81-8e50792cc2d3外层RC0，20call全部原回执通过；17次
Cargo生产调用有offline/locked，原Native栈门13root共15次原执行RC0（编译、projection及13个shell门），13个
wrapper/139输出/193实际输入绑定均核。SYSTEM/NORMAL MM静态深度110048≤130800，
SYSTEM Package127728≤130800；这些是实际ELF静态分析门，没有运行13个Native程序。

独立SYSTEM/NORMAL kernel、HS和13negative四子门各有原RC0及终态日志，728项
before/after事实绑定同G；原verifier580–2456完整slice及预算不变。双kernel BSS
各比F增加12KiB，bootstrap深度65344/65200≤65536，51个runtime根的最大静态
深度241728≤507904，HS123552≤131072，13项预期拒绝通过。此处仍未取得静态
runner原outer工具引用：只签四子进程原回执及日志，不从它们推outer RC0，也
不把静态call graph深度当实际运行期资源测量。原preparation schema失败及
reviewer两个计算/投影误读已另存，观察修正没有重跑或改预算。

新fixture的18个ELF从实际PT_NOTE解析均为major19；A/B十四self工件加三source
记录与checked-in全等，82项原生成文件绑定核符，旧99项archive逐项仍等F。
catalog只两node revision共64B变化，与实际provenance package_revision及原
生成器四机器摘要一致。数值policy、完整Eq与exact旧major负断言未缩弱。
原exec-15fd29d4…ade6实际RC0，顺序三Host stable/offline/locked/32MiB分别为
Services C4 449/0/0、Packaging默认和C4各433/0/27ignored；Packaging数量为原
各目标结果汇总，ignored不算执行。selected Host输入pin只两README后文案变化，
没有追认687完整原run前后pin。旧Manifest/C4 catalog/packaging失败全部保留。

独立fixture报告`recheck-native19-fixture-catalog-1/result.json` SHA256
d09cc4571cb3911748f732a09e1a6688b226e9c857a51b53575c74c7ccc1e15d；producer报告
`os-review-native19-g-producer-20261015/result.json` SHA256
655ccb5e5d96434a2b68bc819e1d0d3b0676bcafe8ecbbe9596abd036e92f521保留静态outer
引用缺失的PARTIAL限定。父1325冻结文件、536项producer映射、687源及三原Host
各目标汇总再次核符，见`g-producer-catalog-parent-check.json`。本批新证据不
继承F，也不代签G actual mapped取消、NORMAL Guest、完整F1/F2/M1。


## G 取消观察器的强制 action6 成功门

新driver6d998eb7…18548/testfe8ec388…0de2a稳定冻结；独立
`os-review-native19-g-ordinary-observer-20261015/result.json` SHA256
f15884136615d059a2bdb4adaa77a8d2df7bdd11f9c75a22ca6b6be7368db5d6核必须先有实际
MM action6成功才接受完整取消：原64B immutable Snapshot、同retained key/Building
AS、一页与两侧各一guard、canonical对齐window、status0和原PC+4；首次Cancel后
补action6不能取绿。Building观测或失败action6后的空AS取消仍不足以通过。

除ABI19/action6/comment增量外，整个driver可逐字恢复c462；strict reducer、
default/ordinary literal、uaccess与main保持，七phase、Source Close→ACK→LA Close、
cleanup及PhysicalClosed回退拒绝都保留。CLI default仍300，原调用方显式1800
没有加宽；此版本尚未并入post-nine诊断。G实际ELF离线核copy0x3feb8/success
0x3ff50等唯一钩子与机器码，不等于运行期已命中。

旧35方法正文AST全保持，新增一方法六subcases。原first36/RC1因positive fixture
把action6放在Query后，旧PhysicalClosed负例先被新增门拒绝；second只移动fixture
顺序、36/RC0，旧负例正文保持。父独立读两原outer工具并核日志，36冻结文件/
13引用hash与AST、实际G strict冻结driver一致，见`g-ordinary-observer-parent-check.json`。
两次Host没有原全输入run前后pin；没有G actual ordinary结果，不由这次工具
有限验收关闭Snapshot P2、完整mapped取消或M1。


## G 九 caller Host 与 strict SYSTEM9 的独立终态

原G九caller工具exec-c5c15a2c-74a4-4816-814a-be5cc2e6df24为completed/RC0，
703232ms；原cargo9pass/0fail/0ignored/1382filtered，body677.66秒。stable/32MiB/
单线程/source-caller-host --lib，没有offline/locked。完整687源run-before==after
==Gcompleted==已冻G，4artifact/2authority前后和独立copy相同；九方法37741B、
nineReady helper9199B及五个typed bulk helper与F逐字保持，四精确状态断言未改。
actual Source11059456B与两bundle均generation14。原方法仅SYSTEM9做semantic/
blueprint/materialization/StartReady；NORMAL仅完整Source结构/digest解析，不签
NORMAL四root、连续MM、Mapped或Guest。原Host ELF没有run前/后hash，当前
ELF/.d/fingerprint仅事后留存，不追认原二进制身份。

原G strict工具exec-694239c9-323c-4c00-96d5-77a4eca4a6c0为completed/RC0，
GDB/QEMU0、无timeout、elapsed680.706166518秒，原1800秒门未改。21events严格
placement、九对roles[1,2,3,4,5,6,7,8,11]及post_nine_restore/finish；父再次独立
核各pair的G实际expected digest、九个唯一saved frame、canonical/status0、
同原PC与PC+4，events文件等原receipt。原完整inputs-before==after、语义hash
正确，78唯一watch含67producer/4code/3tools终态全符，复用687源仍等G。

独立初始03:59:22的17events/八Ready/PARTIAL及generation14原证据保持，直到
原三PID全部消失后才读/复制stopped raw。原/复制/复读及原receipt SHA256均为
cde5e68dc1726592ec7f6cecbdf404a18c43235c0a7bec70e4a4db04ec20753c，private inode
不同于seed；actual Source、Native请求、assemble参数及stopped slot0均为14。
这是新G自身的strict启动有限PASS，不从F继承，也不推成ordinary或action6
发生、真实Clock推进、NORMAL或完整F1/F2/M1通过。

caller独立报告`os-review-source-caller-g-20261015/result.json` SHA256
b2b387466531840133522a0ed1fa497ce476516a627a16fb1b1420d4e1972dd7；strict报告
`os-review-native19-g-guest-20261015/strict-terminal/result.json` SHA256
caa88f0cffc64eb8c00bbcd0c0e51169fdd763768c50d790a76d8c5b297f35a6。父亲读两
原工具RC0并核上述21events/完整源输入/停止raw，新增56冻结文件hash及复用
687源核符，见`g-strict-caller-terminal-parent-check.json`。G actual普通取消仍
按新原运行独立验，旧F MemoryError及timeout不覆盖、Snapshot P2继续开放。


## G ordinary 原运行的初始绑定

`ordinary-source-cancel-g`原脚本起于04:04:05 UTC，原1800秒门保持；独立初始
04:11:37快照driver1103045/QEMU1103105/GDB1103106同父且均活体，17events仅
placement与八对Ready[1,2,3,4,5,6,7,8]。新driver6d998、原ordinary literal0984、
actual G hooks/config和78唯一watch全核，687共享冻结源等G，generation14。
这是进行中的prefix，没有action6或取消验收，不从无ordinary记录推无业务。

初始报告`os-review-native19-g-guest-20261015/ordinary-initial/result.json` SHA256
0267f485966f5f3189d70ef269fefa833180e2ed11fd43b001cc80e50cd020da；父16冻结文件
hash及三原进程亲核，见`g-ordinary-initial-live-parent-check.json`。运行raw只stat，
未读取/签终态稳定；不另起Guest、不改原门，继续等待该原运行完成完整链。


## G 原静态 outer 引用的增量补齐

前次 G 静态审计只取得四子门终态，未取得外层工具身份；原报告655ccb5e…e92f521、
report.md及536项file-map继续保持原字节和历史PARTIAL，不用后补结果改写。
父级现从原historical_fixture会话取得exec-c74fa6d8-27e5-4a4a-bb5f-ca4afd792b83，
原turn01a13da9-b406-7353-a847-83b9841d0395，completed/RC0/22507ms。该原调用
修正旧call_count schema前置后才运行wait-and-run-g→qualified child→comparison；
首exec-7ad61661…RC1在四门执行前失败，仍单列，不能解释成资源门失败。

补充报告`os-review-native19-g-producer-20261015/outer-addendum-1/result.json`
SHA256 8a3686cd9f6df433944e50bff7795235d78f31d1eacbb9168565a5404e1aa63a，
只关闭缺原outer引用的证据缺口。没有重跑、继承后来H结果或放宽原预算；G四门
可有限接纳为自身原静态PASS，不推成实际运行资源、mapped Guest或完整M1。


## H supervisor 页表摘要的字节及资源扩散审查

H相对G687源只改`crates/sos-kernel/src/formal_bootstrap.rs`：私有helper在小端
直接借用每页512个u64的原不可变连续字节，原512次8B输入合为一次4096B输入；
大端仍逐项to_le_bytes。没有新4KiB scratch、cache、owner、token或ABI。成功路径
保留原domain、root/arena/usedPages/l2slot/rootEntry/kernelBindingDigest、tag1/L1
及按原次序的tag0/L0，全部512项含零尾保持，原bounds/alias/treewalk/flags和
verify_live检查未变。非法L0叶项仍None，但先哈希该页余下字节，不能声称错误
路径时序相同；局部hasher随错误丢弃，不发表结果或改变owner/charges。

原11项测试模块移除唯一新golden后逐字相同。新golden复用独立G固定preimage，
并保留零尾与leaf511变更、非法user flag拒绝。未发现可证明的新功能或工程缺陷。
算法报告`os-review-source-digest-batch-20261015/result.json` SHA256
68b03029b7d19a56f4d6b69172af3e0790ae9d0b4fa4396678853ab6b88877af；父28文件/
12引用和687源复合冻结已核，见`h-table-digest-batch-static-parent-check.json`。
复合源manifest79b53a0c…84c5896包含已冻G686项和唯一82310B改动文件c4d029ac…5e73479e，
不将它误称Source内容摘要或G超时修复。

原完整Host工具exec-cc66a9b0…RC0/48815ms，stable/offline/locked/32MiB/单线程，
formal-m1,c4-memory-import的--lib为1378pass/5ignored，default为1149pass/4ignored；
原687源run前后全等该冻结。没有重跑source-caller-host九方法。原H producer工具
exec-4cab7098…RC0/293991ms，generation15原20calls及自动Native13的15次原执行
（编译、projection及13个shell门）通过，服务ELF逐字等G；这些服务root本身不覆盖kernel页表摘要改动。
H实际Source11059456B SHA256 17758a83adcce55b02cb0ff2da960d8ab5c254c041a43cc778a25cfd1a606003。

另由H自身原exec-f3594e82…RC0/21433ms完成四静态门，每项732输入含完整687源
run前后稳定；wrapper仍原580–2456和原预算。SYSTEM/NORMAL bootstrap分别
65344/65200≤65536，各51 runtime根最大241728≤507904、restore0；HS123552≤131072，
13negative原RC0。实际bootstrap深度路径包含supervisor_branch_digest→Hasher
update→compress_subtree，正向覆盖新批量输入。两kernel全部规范化帧保持、摘要帧
2176B不增，BSS仍30662656B；HS BSS2985776B不增，manifest帧2384→2336，HS最大
深度不变。有限接纳H自身原静态门，未拿G或Host耗时替代。

资源报告`os-review-source-digest-batch-20261015/resources/result.json` SHA256
cc3b05fcfe1d0215dc2334d913352887e9e8d0c694fb42c5c92e8273e8c48990。父亲读H三项
及G补充共四原工具，核502项H资源文件、12项G补充及原536项G文件共1050hash；
旧G报告/map保持，见`h-resources-g-outer-parent-check.json` SHA256
1c4b113b5f02843ed3e07083485b67424096f23b73fe5eaa3af3079b9bb8a805。
父审计首读因把已冻结G seed raw一律排除而中止，随后只允许该确切冻结副本并
核原Guest三PID未打开它；没有读取live raw或新运行产品测试。

上述不签H实际Guest、QEMU提速、live峰值、连续MM/Clock、F或G停滞原因；原G
ordinary继续自己的原1800秒运行，Snapshot P2、完整mapped及F1/F2/M1继续开放。


## BULK-PROVIDER-01：已批准 ordinary 窗口仍被 MM provider gate 拒绝

coding报告新静态拒绝点后，父级独立核G冻结源及H manifest相同的四文件，确认
**P2 / 功能缺口**：`memory_control.rs:1267`的validate_bulk_provider在实际provider
为current MM时，只接纳Package entry+PACKAGE_SOURCE_PROFILE_KEY及其精确参数。
assembler的批准ordinary profile是key3/2页、owner entry不是Package，必在该
合取条件首项失败并返回OperationDenied。不是Source输入bytes或kernel root-plan
本身不支持第三窗，而是末端provider接点未同步。

同一方法既由实际publication（memory_control.rs:1988）也由成功MM bulk result
proof（production_runtime.rs:3192）使用；原assembler_ordinary.rs:180先申请该窗，
成功取得精确Buffer/GVA/8192B后才encode/Snapshot Header。因此即使Source取得、
Host auth和bootstrap准入都通过，真实consumer仍有确定拒绝路径。此前九caller
Host包含的fixture/bulk seam不代签这条真实provider gate；保留已验的有限范围。

修复留原谓词，保留旧Package精确正控，为机器已批准的SYSTEM assembler ordinary
profile增加同样精确的entry/key/slot/页数/mode/budget/deadline/实际MM路由检查；
self-provider、错owner/profile/tuple仍拒绝，不增加表、扩大窗口或放宽通用provider。
新代原Host/Native及实际Guest另验；不修改正在运行G/H原输入。

父静态报告`g-h-bulk-provider-static-parent-check.json` SHA256
a522e34fcf3b4c15601e875ab1298c6b3c33a401fc4f78822511fa98627ce1a5记录四冻结文件、
同G/H输入绑定和精确anchor，无新build/test/Guest。本项证明到达时的确定拒绝，
没有证明G/H实际已到达该调用，也不以其代签超时原因或零ordinary事件因果。

同一issue另确认更早的Ready准入缺口：原ledger2102–2122要求ready==post_ready，
post_ready仅原Audit sink。实际assembler先成功Ready再进入ordinary consumer，
故ready=true、Audit分类=false，原实际invocation gate（runtime3640–3648）会先
返回OperationDenied。父五冻结文件逐项等G/H，补充
`g-h-bulk-ready-static-parent-check.json`记录此确定条件；不从条件倒推原运行现场。
修法须沿五处请求/publication/result/reply重验同一不可变请求的profile，精确增加
SYSTEM assembler自身Ready后的key3例外，保留原Audit与全部preReady规则。
这不是新“key3只能postReady”的禁止条件：原preReady key1/2/3回退规则继续保持。


## G ordinary 原运行的超时终态

原1800秒运行于04:34后自然结束，outer/driver/QEMU/GDB四PID均消失后才冻结
终态和读取runtime raw。父亲读原exec-a46669a2-e898-41f2-ae17-8007175c9c4b：
failed/RC124/1801111ms；原receipt FAIL、timed_out=true、elapsed1800.237736140998秒，
GDB RC=null为原未赋值sentinel，QEMU0为finally清理，不是Guest自行完成。timeout
分支跳过原reducer，verdict_error=null不等于PASS。原门未改、没有另起Guest。

19events严格placement+roles[1,2,3,4,5,6,7,8,11]九对Ready；父重新核G实际digest、
九唯一frame、canonical/status0、同PC与精确PC+4，零ordinary_call。未取得成功
action6/same-key-AS、七phase或Cancel→PhysicalClosed→全部Source Close→ACK→LA
Close→cleanup完整链；不从零事件推业务未执行或判断产品/observer根因。

原完整before==after，78唯一watch包含67producer/4code/3tools全hash相符；共享
687冻结源等G，driver6d998及ordinary literal0984/actual hooks保持。停止raw
100663296B SHA256 641390fff7ad4f65e5f6ecb73fef41afd98ef9b8bf6d171ff70784af5361285b，
原before-copy-after和receipt相同，private inode不同seed，slot0仍generation14。
原初始PARTIAL、旧E/F失败与G strict PASS保持；Snapshot P2及完整ordinary/mapped
继续开放，BULK-PROVIDER-01静态拒绝不代签该超时的运行期归因。

独立报告`os-review-native19-g-guest-20261015/ordinary-terminal/result.json` SHA256
13cd6c9e5662853c9e1ba79eb263b6ab5a6a6bad7228884c3b0301ee7ab3af14；父22新增
冻结文件、26原metadata路径、78watch及687源独立核符，见
`g-ordinary-terminal-parent-check.json` SHA256 9393b49b56661b0fe497b45d6bc418c43e1b6e76dcad86c209aff41f62fabefc。


## DOC-CUSTODY-01：两次 AS Move 的当前文档矛盾及有限修正

04:32冻结三doc时，plan155–164和design518–531规定Prepared Success Reply发布
exact AS Move即第一次转AS-private/撤MM cancel、保真实Transferred；但plan355–360
及tasks原完成项仍规定export保留creator custody，只有StartPrepare才移除旧cancel。
后者明确写取消权，不能仅解释成保留origin marker。若用于新loader会让已发布的
AS继续受旧MM取消，并将abandoned result交错归错误owner。记录为**P2 / 合同矛盾**；
G尚无Prepared AS result，这不是G已部署取消回归。

coding已同步plan旧段，父同步tasks：首次发布AS Move的同一gate转AS-private并
永久撤空MM源槽；未发布的escrow可abort，unknown查询原transfer，不补铸handle。
已发布未领取、丢回复或Invocation Close由typed AS owner closure回收，不复活
MM cancel。StartPrepare成功是第二次AS owner→permit/目标转交，失败保assembler
AS；MM只据Transferred关原输入Source并业务ACK，不把仍活目标编码PhysicalClosed。
只关闭文档矛盾；完整接线仍按原3a和F2联合验收。

冻结G代码同时指出接线前具体机械缺口：原Reply附件预检经ObjectAccess
current_revocation只支持Buffer/Device/Source，AS会WrongHandleType；原abandoned
result最终ObjectAuthority::release对AS为no-op，无D130。需在原IPC/表/composite
接typed lifecycle/AS owner，不能只把附件改AS。现retained直到DraftBound、缺
Prepared/Transferred wire及真实StartPrepare dispatcher未携caller也仍是明确未接
前置，不据这些未交付入口另报已部署bug，不增第二owner registry。

独立报告`os-review-prepared-as-custody-20261015/result.json` SHA256
9e09b0ab766338dced001d76331bb5341038c604490344c9c65e9f8000030b5c保留原失败和
end仅plan先修、tasks尚旧的准确边界。父核11自有文件及10项共享G源码，并另冻
修后plan/design/tasks核两段合同，见`prepared-custody-doc-fix-parent-check.json`
SHA256 d6ef824ec8aca79de732fa4625740207c1cf4ceeebf169ae9218d5d78d56547f。


## F 独立 post-nine 有界诊断的实际活动

原observer_address会话turn01a13da2-eb3f-72e2-8f4a-d67fb0dc3e86的
exec-b98e85a0-542b-41f9-995c-6335279e9251为completed/outerRC0/976811ms；这是
diagnostic wrapper取得预定边界的返回，内层driver仍RC1/receipt FAIL，verdict强制
“diagnostic boundary only”。第九Ready后240秒主动SIGINT，原driver1800秒设置未改，
本次总975.802秒且非driver timeout，不与F/G原ordinary门混为一轮。

实际26events包括九canonical Ready、post_nine、同frame的80B Snapshot begin→
uaccess entry→copy-success→restore/status0/精确PC+4，首role11 Source dispatch
attempt和最终stop。postnine到80B restore0.034秒、首Source入口65.590秒、stop240.335秒。
55是hook最终计数，仅首个/每64次/256才emit，不能称55条读取成功日志；没有
Buffer identity/payload、Source成功结果或232B Header Snapshot证据。

停止PC1135144960减F实际placement1133228032为ELF偏移1916928，唯一落在
blake3::portable::compress_in_place；父按真实ELF PT_LOAD还原字节b30d2401，与
原objdump指令一致。没有stack/current hash对象，不能从一次采样认定hash domain、
唯一瓶颈或H加速因果。它只明确证明本独立运行postnine observer已工作且有业务入口
活动，不能把该运行描述为九Ready后完全没有继续；不向旧F/G原运行倒推现场。

诊断以c462/62671B driver载入未改default OBSERVER加diagnostic extension，并绕开
ordinary reducer强制FAIL；没有运行原完整ordinary extension。对比所取旧F初次
driver41c7/57109B并非字节相同，default literal相同；F后来的c462原1800重试仍按
自己的超时结果保留。本诊断不验收修复后的完整observer/ordinary取消，也未读raw。

独立报告`os-review-postnine-f-diagnostic-20261015/result.json` SHA256
9d111992d4a53031269f4ee2821bd569a7ac58b42a03917fff1ad1da2e52da5c，父亲取原
outer并核49冻结文件、686原F源、26events及实际ELF停止指令，见
`f-postnine-diagnostic-parent-check.json` SHA256 238fe5fd15cc798a67b6895537424eb58a1247891809ce1cdfe6db769755873d。


## H 自身 strict SYSTEM9 和九 caller Host 的有限终态

原H strict工具exec-829d6644-291f-4e58-8890-23b25f23bc2d为completed/RC0/259846ms；
原receipt PASS、elapsed258.636942697秒、GDB/QEMU0、无timeout，原1800门未改。
21events严格placement、九roles[1..8,11]canonical Ready和post_nine_restore/finish，
父重新核H actual expected digest、九唯一saved frame/status0/PC与精确PC+4。
原完整before==after、78watch全符，687复合源等H；Source及停止slot0均generation15。
QEMU1147641消失且/proc无原strict driver/GDB路径后才读stopped raw；原未记录历史
driver/GDB PID，未杜撰。停止raw SHA256
3d7fe2bb31b65bac2f67759fbcf417bdc26d155b17ddd601ab73ec5e705545af与原receipt及
before-copy-after相同，inode独立seed。这是H自身有限启动PASS，不从G继承。

H九caller原producer_c工具exec-a19ab34c-0b19-420e-9d92-c02a4b3f345e为
completed/RC0/750094ms，9pass/0fail/0ignored；原九方法、名字、断言与G逐字相同。
原before==after含687源、366producer文件/5tools/2authority，各自当前hash全符；
stable/32MiB/单线程/source-caller-host --lib，未加offline/locked。实际仍SYSTEM9
blueprint/StartReady、原Source-birth/HS fixture；NORMAL仅Source结构，不签NORMAL
四root、实际HS action6或Guest。Host binary仅原summary事后pin，不能追认run前身份。

caller原独立报告的一个派生source hash boolean因误用compact JSON记false，单独
correction保留原报告；父按原编码sort_keys+indent2+newline独立算得79b53a0c…84c5896，
精确等before/after/Hmanifest，纠正为true，非源漂移。ordinary初始报告沿用G字段名
亦另有label clarification：实际读取H producer、G686+H1复合源与H hooks，不能将
名字误读为全G输入。原报告字节均保留。

strict独立报告`os-review-native19-h-guest-caller-20261015/strict-terminal/result.json`
SHA256 62ad58ccc9daf4a793ffcf5da365babcfce630da3247728e8364dee2cf29652a；caller报告
SHA256 362da8ce325eab8c6974d94336d3c44d855f406473ee06543f7fa7797ff4db25及其
`correction-source-content-encoding.json`共同阅读。父50新增文件、78watch、687复合
源、366/5/2输入和两原outer均独立核符，见`h-strict-caller-initial-parent-check.json`
SHA256 37265b42976ebc4101e1a5896ad517ccacee1458f6908ab357cebf7cc500b1a8。

H ordinary另起于04:19:40，初始04:37:21三PID1147588/1147642/1147643仍活体，
19events九Ready；只是prefix，live raw仅stat。继续其原1800窗口，不以strict或
Host通过代签action6、七phase与完整取消链；BULK-PROVIDER-01仍按新代修法单验。


## I 首片 bulk provider 与 Ready 修法的有限审查

I隔离于`ordinary-bulk-provider`，04:39:07冻结687项manifest97aa85cb…554562，
仅复制相对G四变更源；其中formal_bootstrap等H，真正H→I生产diff为ledger/
memory_control/production_runtime三文件。没有扩大表、窗口或预算。

MC保原Package精确合取并增加canonical SYSTEM assembler的root8/role/entry、
initial handles、dependency、三窗和key3/两页/mode/budget/deadline及原MM route，
self-provider仍拒绝。两实际publication/result callsite复用同谓词。ledger新增
profile-aware helper只补SYSTEM实际source、自身Ready、三窗非零policy和key3例外，
其余回原Audit/preReady方法，不要求全九Ready。五处真实request/publication/result/
Reply使用原不可变请求decode出的key；失败Reply也重验，原两Reply门在immutable
decode之后、prepare/commit之前，移动区间未见持久cap/VM/Reply mutation。

旧Package完整测试逐字保持；ledger原fixture经同helper传None保原行为，新加四项。
production_runtime原两静态source-anchor测试确有函数名字符串同步，其他断言保持，
不能笼统声称旧测试全不变，也不能把静态anchor测试当作目标平台执行。

原Host工具exec-66f44ff8-2213-47c8-8036-1d58a6020521为completed/RC0/101257ms；
stable/offline/locked/32MiB/单线程，完整formal-m1,c4-memory-import --lib
1383pass/5ignored，default1150pass/4ignored；完整687 before==after==97aa冻结片。
原RV64 check exec-13e355d4…RC0/19375ms，为nightly2026-07-20 offline/locked
formal-m1 --lib target check；没有该check独立的687 run前后pin，不追绑Host pin，
也不当Native链接/资源或Guest通过。该冻结修法未发现新的可证明缺陷。

04:45:49又单独冻结后续两个生产文件：ledger增加assembler role/entry+key3在
preReady的明确OperationDenied，新测试从key1/2/3保留改为仅key1/2保留、key3拒绝；
runtime在原Receive revalidate后、publish前decode原envelope并再次复用active
provider/profile验证。父亲读两delta并核原before/copy/after，但它们**不在原97aa
Host输入内**；不能再对该后片声称所有preReady行为未变，或借旧1383/1150pass
给新expect签绿。后片全687重建为source-end09953a66…3368be，须按自身原输入复验。

独立报告`os-review-bulk-provider-20261015/result.json` SHA256
7c240fa162db8760eaf6e132446d06ffabb442fa863c1004fa199805affec7a7保留首片和后片
边界；父35自有文件、687复合源及两原工具独立核符，见
`i-bulk-provider-static-host-parent-check.json` SHA256
b4c2b7e814ab0fdf85f991ce5f50f50e1be70d39074bd1a9c667bb2e21d79d56。
BULK-PROVIDER-01继续开放；I最终源的原producer/Native/资源及actual Guest各自验，
不从H strict或旧I Host继承，也不以此归因G/H timeout。


## H ordinary 原运行的独立超时终态

04:50后H原运行自然结束；父亲取原main工具
exec-ebde091a-0759-4111-974e-e8a35c5eaa7f，failed/RC124/1801436ms，原1800秒门未改。
原receipt FAIL、timed_out=true、elapsed1800.2371902740015秒，GDB RC=null、QEMU0为
原timeout/finally路径，reducer未执行，verdict_error空不作PASS。四原PID
1147514/1147588/1147642/1147643全消失后才读取/冻结runtime raw，没有新Guest或调试器。

19events仅placement+九canonical Ready，父核literal roles[1..8,11]、H actual
digest、九唯一frame/status0/同PC与PC+4；零ordinary_call，不证明未执行业务。
mandatory action6/same-key-AS、七phase及Cancel→PhysicalClosed→SourceClose→ACK→
LA Close→cleanup链均未获证，不把H strict/Host PASS当作取消成功。

原完整inputs-before==after、78watch及687复合源等H，语义hash和Source绑定匹配。
停止盘100663296B SHA256
2e907f4ae8e8e79649a599679bc843a8d8dc7c10042f65f23bff95ff415815fa，原before-copy-after/
receipt相同，private inode独立seed、slot0仍generation15。初始PARTIAL、strict/caller
报告和两审计correction全部保留；该失败不定位产品/observer、provider调用现场或
页表摘要性能因果。Snapshot P2、BULK-PROVIDER-01及完整ordinary/mapped/M1继续开放。

独立`os-review-native19-h-guest-caller-20261015/ordinary-terminal/result.json` SHA256
e784dd879e150e52f14fd98ce09ecebbcec332d7ffe58ec8fb5c7e717508bd7c；H总报告
`os-review-native19-h-guest-caller-20261015/result.json` SHA256
3dd49a300e017a53dee1e7cda984446177f0098e395ffcbc109ef859fb639495。父核22新增冻结
文件、26原metadata路径、78watch及687复合源，见
`h-ordinary-terminal-parent-check.json` SHA256 9db490824a4797cdb0f2fba02681be1f73ec2444515990d06f9d222a44274d0b。


## I 后片 Ready 与 Receive 重验证的有限静态接纳

原09953两生产delta已另核，ed38静态冻结687项仅多两个Host test文件。新增
preReady拒绝仅对ordinary key3且assembler entry或role匹配的调用生效，这是
显式新收窄；Ready正控仍须canonical SYSTEM root8/role/entry、三窗非零policy、
retained SYSTEM source。Package原key2、catalog/raw key1/2及Audit原门保持，default
非C4回原规则，没有新表、cache、ABI或预算。实际Entry成功Ready后才调用普通
deliver_and_cancel，再申请key3；这是控制流证据，不代签Guest已到达。

Receive revalidate先核实际current execution/table/generation/MM/route，再由原IPC
重验live delivery与附件/队列快照，之后从原PreparedBoundedReceive的内核私有
encoded array重decode，调用同一active-provider/profile校验；没有新用户payload
或Buffer selector。Some只限真实delivery，WouldBlock/NeedsBulkTerminal不解码，
原typed terminal重验与abort/empty scratch路径保持。新拒绝在Receive/句柄/终态
的有效发布前，不是所有用户字节首次写入之前：原formal_runtime预写revision0及
其余envelope，joint commit成功后才写有效revision3。不得声称失败时用户buffer
完全未写，也不把暂存revision0当作已交付业务结果。

独立`os-review-bulk-provider-20261015/recheck-ready-receive-1/result.json` SHA256
0c929cf6dfed8cc462a9441a3c1ce0c4c4382561634c335fb9c694f6075d02bf未发现新可证明
缺陷，父21自有文件及687复合源/原G runtime、IPC、invocation引用核符，见
`i-ready-receive-static-parent-check.json` SHA256
f3aff2d586bff4ab51360d33cd3241913ddf42201f2afd207f6fa31f102d0617。
ed38中的新test存在原编译失败，不能给它签Host通过；其后e4ca只改该test的
ENDPOINT_RECEIVE全限定名，实际Host回归和动态方法另按自己的原工具/pin审计，
不回绑97aa。当前仅有限接纳两生产接点，BULK-PROVIDER-01及Native/Guest保持开放。


## I e4ca 的新完整 Host 和精确动态方法

ed38首方法原exec-c0e5aa89…RC101/13435ms，ENDPOINT_RECEIVE未引入scope（E0425），
方法未执行；日志和完整687前后稳定输入保留。v2只把该处改为全限定名，原
exec-e7733610-46a7-46ba-87b9-f731ecf319bd实际RC0/88349ms；1pass/1397filtered，
方法运行62.98秒、wrapper88.054秒。--lib/source-caller-host/--exact/单线程/32MiB，
未加offline/locked；原完整before==after，687 pin为e4ca880e…ba8017。它消费原H
generation15 Source/digest/manifest及completed，不声称当前I产物已经生产或验证。

同一e4ca另有原完整Host exec-71ec4400…RC0/34965ms，formal-m1,c4-memory-import
1383pass/5ignored、default1150pass/4ignored，offline/locked/单线程/32MiB；完整687
before==after==e4ca。两完整配置不包含显式source-caller-host十方法，此精确执行
也没有重跑原九方法。原97aa通过和ed38失败均不被这轮覆盖或追绑。

新方法两个实际World沿原Source parser、blueprint/materialization/StartCommit启动；
false分支只省略最后assembler Ready发布，未直接改ready bit。World1在同一保留
状态中先以Ready assembler key3通过，再以Package caller/key3拒绝（这是组合负控，
未隔离owner与旧Ready规则）；World2未Ready assembler key3拒绝。原通用IPC真实
InvokeStart/prepare/commit产生Invocation/Reply/envelope，但共享生产validator是在
Receive commit后调用，前后快照只证该readonly校验不再改变九表、ledger health和
Invocation/Reply/audit引用状态。key1/2/4及双role漂移仅改收到envelope的副本，原
Invocation仍key3，不当作多个真实wrong-key InvokeStart或实际route/current-owner漂移。

因此只有限接受共享校验函数的实际caller/Ready/profile判断和原IPC事实；不签
Native Receive preflight/revalidate/commit拒绝零发布、失败Reply回滚、完整窗口
物化/费用/cleanup或I当前九caller/Guest。未新增可证明产品缺陷，覆盖缺口仍留
BULK-PROVIDER-01的完整联合门。原RV64final工具ee27cfb8…RC0/2106ms另留，未取
该check自己的完整687前后pin，也不由Host pin代签Native链接与资源门。

独立`os-review-bulk-provider-20261015/i-bulk-dynamic/result.json` SHA256
306d5f635066859e88aacccab059d1bce4d8f10a6faa04efcfca2aff7f90aebe；父亲读三原工具、
核40自有文件/687复合源、365个非raw H产物/5tools/2authority，未消费的immutable
seed raw只沿原前后相同fact关联既有H父核，不另读取。见
`i-ready-receive-dynamic-host-parent-check.json` SHA256
43d1fe67bed2e0c9fc9043554c0568cad277786d7f7b876cfa5f213eceab9c34。

## I generation16 实际生产与原资源门

I最终e4ca687源由自己的原exec-b694b322…实际完成，RC0/301873ms；原20calls次序、
argv/env/include、receipt、dep-input及保留ELF均核符。Native proof实际15次执行为
compile、projection和原13个门，193输入/139输出前后稳定，13个实际lowest-SP仍用
各自原限制。Source与immutable seed均generation16；不能由13个service ELF与H
字节相等推作未执行，也不能把它们说成15个shell门或13次Native程序运行。

独立生产终态修正只涉及reviewer对原Cargo输出路径复用的错误比较：SYSTEM保留
ELF须匹配自己的原artifact receipt，后来NORMAL编译重写current Cargo路径不构成
SYSTEM保留工件漂移。原派生false与correction-cargo-output-reuse.json均保留；父139
自有文件、128 metadata项和687复合源核符，见i-producer-native-parent-check.json，
SHA256 1508d8f3c0672c5c506b8e6a33cbd9bd67438d2b49360adc464ec4db9c4127d8。

四资源原exec-0bccf291…RC0/20571ms另亲读，不由producer0推断。原wrapper逐字
使用verify-formal-abi.sh的580–2456行，预算保持bootstrap65536、runtime507904
加reserve16384、HS131072。每侧完整53根为bootstrap1/runtime51/restore1：SYSTEM
65344、NORMAL65200，runtime最大241728、restore0；HS123552、trap0及原13负例
通过。SYSTEM/NORMAL BSS30662656、HS2985776，均与H相同；六个H/I实际ELF的
.bss/.stack_sizes数值已独立解码，不能把相同BSS写成全部frame/depth不变。

新profile helper frame1840，Receive重验448→1136、provider validator1168→1232；
ordinary_capability与provider_capability_reply两root各增736至27296/27152，仍在原
预算内，整体最大未增。准备文件一处旧source_snapshot已在原运行前修正并保留。
父39冻结成员、四份完整733输入/728唯一、687 e4ca投影、原工具与预算核符；
i-resources-parent-check.json SHA256
425599db39dc827df64ef40eb350bb7307d64a8dce9dffc56d987bccf9af4cb0。
仅关闭这些实际静态资源门，不签运行峰值、时延、mapped/cancel或完整M1。

## I strict 通过与 ordinary 自然失败

同一I原strict exec-0f23b0bb…RC0/248148ms，内层247.104764秒、非timeout；21events
为placement、九对canonical Ready和post_nine_restore/finish。原ordinary
exec-62c70e83…RC1/410155ms，内层409.110854秒、GDB1/QEMU0、非timeout；27events
为placement、九Ready、7 ordinary_call和failure entered stop。inputs_stable=true，
原reducer因GDB1未执行，verdict_error=null不等于PASS；保留1800秒原预算及旧G/H
timeout，不把不同结果相互抵消，也不据此声称性能改善或旧timeout根因已找到。

七调用中assembler op14 Header/phase1长232与CatalogChunk/phase2长268已实际观测；
MM五次为Validate→key1 Reserved、Query→Reserved、再次Validate→Reserved、
Query→ConsumedNoCreator、ACK→ConsumedNoCreator。reply[0,1,6,0]的6是MC phase，
不是KernelStatus；a0=0只证该次syscall transport成功，没有证明Catalog业务成功。
未见action6、完整七phase或Cancel/PhysicalClosed/SourceClose/ACK/LA cleanup链。
stop marker仅证进入原绑定断点，不暴露其私有原因。

两轮78watch与687 e4ca源均前后相同；停止盘独立于immutable seed、slot0均16。
仅在原进程消失后读盘：strict原QEMU1294373，ordinary原outer/driver/QEMU/GDB
1294243/1294281/1294372/1294375均已消失。strict/ordinary停止盘SHA256分别
c8c4c5e521ecd9f804d253596965893955a29dc8bfc079f8303405541de94077、
ef22a2ec19621324f60c434401fad0467d842ee5ec8d786de7a7e1f57237b4be。
独立普通终态原报告ab4e276a…991bf4保留；reviewer旧phase collector误用op15漏记
两个assembler阶段，另附correction-derived-phase-operation.json按真实op14修为
[1,2]，没有修改原trace/产品/门，完整七phase仍不成立。

父亲读两原工具，复核22 metadata成员、console/停止盘、完整原输入及687源，见
i-guest-terminal-parent-check.json SHA256
4e567c16aca7af0d22491a17435b4265bb543115867ae1260937a10c4c01e555。
I自身完整source-caller-host十方法在此记录时尚无终态，另按原结果验收。

## MM-CONSUMER-ROUTE-01 / P2：Ready-MM 缺少必要窗口描述入口

冻结I实际CatalogChunk consumer沿Buffer.DescribeLocalWindow取得映射地址后直接
借用payload slice。Ready-MM basic trap仅接Buffer.ReadControl，op1 Describe落到
UnsupportedOperation；旧ordinary Describe helper又调用明确拒MM的ordinary-root
rebind，不能仅从MM分支跳去旧helper。该缺口在已批准的真实MM consumer上可证，
与本轮Catalog后ConsumedNoCreator一致，但原observer未记录Describe请求/返回，
不能把该一致性写成实际停止路径的逐trap因果证明。

沿当前root/trap、当前published table/AS和原typed Buffer检查复用入口，保留旧
ordinary/default行为及错root/table/shape的拒绝；核对同consumer所需Source READ
Observation、READ Content与Close。原I后面已有MM Source dispatch和共享typed
helper，不先假定都缺路由；payload没有额外ReadPayload syscall。修复先做真实
current-MM接点与负例Host，再按最终源验Native/原资源和实际Guest全链；不新增
旁路、第二owner或扩大预算。本项及BULK-PROVIDER-01、Snapshot P2和父3a/M1继续
开放，后续private-page初始化在隔离branch另审，不修改或追绑已冻结I结果。

## I 完整十 caller 的自身原 Host 终态

随后原producer_c chat的exec-aed46247-b8f7-4827-9440-a793c5013cfe自然完成，RC0/
724641ms，内层724.327650秒。原source-caller-host完整module prefix实际10pass/
0fail/0ignored，stable toolchain、单线程及32MiB栈保持；未使用--exact筛出新方法。
新增provider方法在source/request名单第1、实际Rust词法序第4，原完整唯一10集合
与receipt/log相同。旧H九方法体文本保持，原fixture helper变化及Source birth、
SourcePresented/NoopPublication、HS data-plane seam仍按此前有限范围保留。

这轮使用自身generation16 Source/manifest；完整687 before==after==e4ca、366个原
artifact/5tools/4authority均核符。测试binary仅owner/reviewer事后pin，非执行前pin。
实际只物化SYSTEM9，NORMAL4仍是结构/拒绝覆盖；该Host门未执行Ready-MM的RV64
Describe trap，不能抵消I ordinary FAIL，也不代签实际Source/HS读写或失败Reply效果。

独立caller/result.json SHA256
63a441d25f166db4dbccc92125ffed589c4506447242539d208eb0e77cb5c696。
新路由静态报告os-review-native19-i-ordinary-failure-20261015/result.json SHA256
566a455ca578f402179388051775dedf92398574164d4db10f71164c3a8f04a1，完整687引用和17自有
文件核符。父亲读caller原工具及实际consumer/两层route，核7 metadata加driver、
366/5/4原输入、687源及十方法原序，见i-caller-route-parent-check.json SHA256
ee218aecd431f5c8dda7527320857889e1020b995e86da69a327901edb01b0ba。
MM-CONSUMER-ROUTE-01的原缺口与将来修法验收保持分开；本轮未执行新Guest或测试。

## J 私有页后端初始静态快照，尚未接纳最终实现

隔离ordinary-private-init分支初片按I e4ca作最小差分，非git HEAD累计差异。
05:17:39的六文件before==frozen==after，05:20:23已有gateway、HS实现及HS测试三文件
变化；原快照与后改分开，不把随后Host或新版本追绑。22自有文件父核，报告
initial-static/result.json SHA256
6f1a84a412246bb5c9fb4804cc6fcfc64fdc3e85785442b7811c5df7ba85c627，父
j-initial-static-parent-check.json SHA256
73a77340c4bde5e4329d890047d178cb0f543bfb47ef2be8873073837ba3f9e7。

初片复用原HS op/extent owner/FrameLedger及charges，无第二表或任意GPA写入口；
Applied同digest重放不再次copy，ACK绑定init request digest，cursor拒绝已确认页
重写。原槽新增cursor/nonce/phase且gateway v8→v9，不能据表数不变声称资源成本
为零；最终源仍须自己的原预算和完整wire接点。旧anonymous typed/raw接口必须
明确拒绝这两个内部动作，不能由其旧public动作集合隐式漏入。

尚无本片kernel typed init witness/transport/PTE接线的证据。最终须在原creator/
resident owner核真实Building/AS/private页/lease/current MM+LA，确认exact init
receipt并重验后才能发布PTE。InitUnknown、AckUnknown各保完整原intent；ACK未知
继续同ACK，不回退重写confirmed页，Source借用、取消/death/Start与迟到回执沿原
owner串行收尾。缺少这些尚未交付的接线属于原完整loader联合门，不虚构为已部署
回归。初片无新增确定产品缺陷；后片delta、原Host和MM路由修法各自另验，不继承I。

## J MM Describe 专用入口的有限静态接纳

06:04:55冻结至06:06:49八相关文件无漂移；相对I两生产文件仅新增12行route与34行
wrapper。新入口先核实际Ready MM/current execution，再取actual publication当前
table及StartFact/AS，复用原typed Buffer窗口、live grant/epoch/deadline/预算1和
Published provider-local借用状态谓词。旧ordinary仍明确排MM，Source三路和
ReadControl未改；错误返回前无新mapping/句柄/VM/resident/业务custody变更。

新arm没有c4 feature guard，默认RV64 Ready-MM也新增Describe识别；这是明确的
行为扩展，不称default全行为不变。没有新增table/cache/ABI/预算，仍须最终源的
RV64及实际Guest证明MM Describe成功、Chunk字节和后续全链，不能由Host shared
validator或该静态片关闭MM-CONSUMER-ROUTE-01。

独立os-review-mm-describe-j-20261015/result.json SHA256
abc79a496a243b563f56996406c626872c215143c6e62013cd0519bdcde7db4c，父8自有文件、8源
引用和两完整diff核符，见j-mm-describe-static-parent-check.json SHA256
ba8989654e9442a10b7d182b4ff09a777aeca1c50fa1d8b4cf0495b698e12040。
只接受这段静态修法，无新增确定缺陷，原I失败及完整运行联合门保持。

## J 后端 v2 与成对 cfg 后片

后端v2七文件独立静态复核与原shared/kernel v2完整687 pin35cedaaa…8ce6c匹配。
Applied exact Init不重复copy、ACK绑定init digest/cursor防confirmed页重写、原
Release/terminal ACK/charges及匿名typed/raw六动作拒绝边界有限接纳；原Observe
只投影op Committed，不含init cursor/nonce，不能据此清除InitUnknown/AckUnknown。
完整字节/Init/ACK intent仍须未来原kernel owner持有，未确认ACK不能进下一页。
35ced两kernel相关文件的新增拒绝分支含生产AnonymousPhase::Prepared match，
不是仅test fixture。11字段Stats完整比较保持，既有wire/cache/decommit断言迁v9，
未见删除断言缩窄范围。原HS/helper doubles不当实际PTE/Source/终结闭包证明。

06:06:06的完整687 observation与两Host源pin相同；06:10:10仅两MM route文件随后
漂移，七后端仍同版，未追绑旧Host到新源。独立后端result SHA256
22a43c47f375852c40130a98cb5edd5109ac6528bf5ad4b3781b58f5c850559d，父34文件、七源与
两原完整687 pin核符，j-backend-v2-static-parent-check.json SHA256
b183bcb5088509c62317e7a4b54e472b7252377882590e17e36de52709165622。

之后MM route加cfg(c4-memory-import)，专用wrapper改为all(c4-memory-import,rv64)；
06:10:46至06:11:09两源稳定，机械逆替换这两处后逐字回abc79。默认RV64不再由
此patch新增Describe识别，c4保同一真实MM/table/typed窗口检查；旧abc79描述的
default扩展仅限其历史片。独立cfg-addendum-1/result SHA256
6e4123b31756d657e6994f84ad282dde0b9097b488b7ed6540d663cd9f773c40，父7文件及两最小
diff核符，j-mm-describe-cfg-parent-check.json SHA256
d99555ee12e64c7c2ab52459c84bba6b1bf8c5c69ea280d01162891853a70287。

九份冻结delta（七后端加两cfg）与I e4ca合成完整687，精确等新的final Host两侧
before/after及3617d2c7…985c0；源绑定另存j-final-static-source-binding.json。这里只
完成最终源对应与有限静态接纳；final Host/RV64原工具、J17 producer/Native与
原资源门及Guest各按自身执行另验，MM-CONSUMER-ROUTE-01和完整loader/M1仍开放。

## J 各版原 Host 与 final RV64 check 的有限接纳

原六个initial/v2工具已逐个亲读：Shared initial RC1（default319pass、full404pass/
2fail），kernel initial RC1（formal E0004编译失败、default未执行），HS initial
outer1/discovery101、没有实际测试。失败和各自输入pin保留；不得把编译失败说成
方法执行失败。shared/kernel initial完整687为f93e83ca…ced4cb，v2为35cedaaa…8ce6c。
v2原Shared319/406、kernel1384/1150（原5/4ignore）、HS两原模块74均通过。旧70为
FrameLedger20和WorkspaceMemory50，整份FrameLedger源及50个方法体字节等I，新增4
private-init方法；74 discovery/实际执行逐名对应，无新filter/ignore。

HS原137输入的生产workspace_memory从1b63965…03aa6变为7be4d8ad…e2c33，旧1b完整
字节未取得；不得拿更早ab13片代替，或声称这次生产差分只有格式/测试修正。
测试源码的Stats Eq确变为全部11字段tuple；Host-only catch_unwind刻意捕获写入
前panic，仅验测试double的Intent，不证明生产panic恢复。HS v2的Shared仍4496断言
片，不把该137输入执行说成35ced全源共同执行。原六工具/76 metadata与687复合源
父核，host-audit/result SHA256
b1369503eea0a84a20f7b9bb66365774b4262651b659cbd6c13e330f87869656；父
j-host-initial-v2-parent-check.json SHA256
4ebb3d88a887a10fa431b5767863feb832c6be09a052af31f644d662273d9885。

成对cfg后的final Shared exec4a588fb4…原RC0/1172ms，319/406；kernel execa3215180…
原RC0/38843ms，1384/1150与原5/4ignore保持；两完整687 before==after==final3617。
HS v3 exec177dda72…原RC0/2080ms、完整74与旧70保留，137 before==after；生产两
模块/测试等v2，Shared4496→fa46只修先前两测试literal。137中的repo子集匹配final
687，未对其余550建立HS执行前pin，不称HS完整687冻结。HS后的metadata校验曾因
误期望全687仍35ced而RC1，后置3617记录另修；该元数据失败不等于HS测试失败，
也不把后置记录当执行前冻结。

RV64 initial exec83663da9…原RC0/8434ms对应35ced；final exec53ea28c1…原RC0/
2208ms独立完整687 before==after==3617。实际命令是nightly-2026-07-20的kernel
--lib/formal-m1（其依赖c4）check，offline/locked/build-std；不是HS build、binary
link或Native/资源门。Shared/kernel原工具只绑定选定env和广泛source inventory，
不声称执行时compiler/dep-info/Cargo binary完整hash闭包；HS有137输入/6tools、原
data-plane doubles，均不代签真实HS写入、PTE、Guest或完整kernel-HS初始化流程。

独立final-addendum/result SHA256
d60219ead220414493b5d9576b75c147d8653093c7f085b123bb7c15efa43627，父亲读五原成功工具、
43 metadata及687源核符；j-host-final-parent-check.json SHA256
4c3c48e6817448eee1036ec8c749d8cb040266d7f47895a4ae81582737da6f71。
仅接受实际Host及该RV64 check范围，J17 actual producer/Native及原资源/Guest另验。

## J generation17 自身实际生产、Native 与四原资源门

原main exec4d6b7a48…实际RC0/330987ms，inner330.917309秒；20call、顺序及8个include
fact前后稳定，17实际compiler artifacts与原receipt及dep-info相等。13个service ELF
均不同I，使用本轮实际J工件执行了compile/projection/原13门共15次Native proof，
193输入及139输出逐项核hash；13原wrapper/有效SP限制未变，MM/assembler depth比
I各少16仅记数值差，不作性能或原因结论。687源prelaunch/completed/Native/后置
observation均3617，Source generation17；completed SHA256
4c359f8e78c23a1d76021e95a065cd6bf9465a687a89f8eebfe649e2abbdac20。
准备execd590…RC2与actual producer原RC0分开，session36198不是完成证明；亲见
1432235→1432287实跑链且随后两PID消失，再由原commandExecution补齐真实外层。

四资源原exec9b48815d…RC0/27451ms独立亲读，每项733事实/728唯一前后全相同并
投影完整687最终源；原verify-formal-abi.sh580–2456逐字wrapper及预算保持。每侧
53根完整，SYSTEM/NORMAL bootstrap65344/65200、51 runtime最大241728、restore0；
HS start123552/131072、trap0和原13负例均通过。六个I/J实际ELF section独立核得
两kernel BSS30662656不变，HS2985776→2996016，实际增加10240字节。新增原op槽
字段的成本被明确计入，不从表数不增推作零成本；不以静态预算通过声称运行期
heap/OOM、时延、实际private页/PTE或取消全链已验收。

独立os-review-native19-j-producer-20261015/result SHA256
51788378f215413b3a220fcdda96e7f1fa99db469ffa0e54960a5e168af0b344，424自有映射全核符。
父j-producer-native-parent-check.json（259 metadata/687源/20原receipt/17实际工件/
193输入/139输出）SHA256
d6744b2d70017c0b51c77f8168b8ea745232f15dbf520d7040e3159cf088689e；父
j-resources-parent-check.json（四原工具输入/完整预算/六ELF section）SHA256
5fdc6516a8ace4a454091a59a7f58eb9c1e55eb45e32b5a9f7b1765a3b81f0cf。
J实际Guest和完整caller按自己的request/原终态验收，不继承I strict或普通失败结论。

## J strict SYSTEM9 自身实际通过

原execa2bd70c4…RC0/265436ms，inner263.882354593秒；GDB0/QEMU0、非timeout、
inputs_stable=true。21events含placement、九对Ready、post_nine_restore/finish，
实际Ready请求序[1,2,3,4,5,7,6,8,11]保留。原default observer/reducer只要求PM first、
unique known role、同role成功request/reply、最终seen==expected set，不强制其余
role列表顺序；不能强套I恰好同序的父审计断言，也不得排序修改原trace。

父复核11 metadata加console/停止盘、完整78实际输入和687 final3617源，九份原
expected digest、canonical、同frame/status0/PC+4均核符。strict四原PID
1483752/1483794/1484001/1484002消失后才读停止盘；独立runtime inode与Source/
Native request/assemble argv均generation17，停止盘SHA256
026bf9d3a96acc95080ddcd49339262f39c65b75604d9f7808c1e7f77c0c4a46。
独立strict-terminal/result SHA256
d666488453ff93443fb85832376305050d9757c4a9d5e17983600d3374086b51；父
j-strict-terminal-parent-check.json SHA256
73107063fbbad2ad38dcad43e7aeca05e37360a53d9a1f4e7337fe2b2203a797。
仅签这次严格SYSTEM启动，不签MM Describe实际成功、ordinary/action6/取消/Source
Close/ACK/LAcleanup、NORMAL Guest或完整M1；普通与十caller按自己的原终态继续验收。

## J ordinary 的 RecordChunk Start 阻断与完整十 caller

原exec10025613…RC1/526333ms，inner524.824766609秒，非timeout/GDB1/QEMU0；
inputs_stable=true。28events为placement、九Ready pairs、8 ordinary_call与
failure entered stop；原reducer因GDB1未执行，verdict_error=null不是PASS。
三个Assembler描述符真正words位于bytes32..56，分别[1,0,232]、[2,0,268]、
[3,0,256]，第三seq37/request36/Launch1是RecordChunk，reply[10,0,0,0]为
InvokeStart WouldBlock。bytes10..12是附件数[1,2,2]，不能当业务phase；独立原
落盘分析已正确解码，父通信曾口误，另phase-summary-correction保原报告不改。
五个MM action仍为[1,3,1,3,5]，后Query/ACK回[0,1,6,0]；6是ConsumedNoCreator，
AS0，不将它或request deadline字段当当前Clock/到期原因，也不证明完整取消。

四原PID1483753/1483792/1483984/1483985消失后才冻停止盘；78watch/687 final3617
及generation17核符。原runtime raw SHA256
b5e4ea6e7d3bebce826ab067a0af879656b4cbcf9b7b45870e81006da053cd11。
独立ordinary-terminal/result SHA256
07f2194ee3b9bb102fc1584a678fcc153f2fa6c257cfcc3b4bd68640bd4fdd52；父11 metadata加
console/raw、78实际facts、28原events/完整descriptor words已核，父
j-ordinary-terminal-parent-check.json SHA256
5f1bbe83ea62342ac9b6338e1bbb507cb26d0bc56b2c066a380c63b5de1b8764。
无action6成功或完整Cancel/PhysicalClosed/SourceClose/ACK/LAcleanup/restore链；
不从缺记录推定没有执行，但完整ordinary门明确未通过。

自身完整caller原producer_c execc1f89f0e…RC0/835652ms，inner835.184835416秒；
10pass/0fail/0ignore、1389filtered，完整module prefix，非exact1。原10方法/三个
fixture源整字节等I，原期望不改；366 producer artifacts/5tools/4authority及687
final3617 before==after且generation17独立请求。Host实际SYSTEM9，NORMAL4仅
结构/拒绝；Source birth/HS doubles/NoopPublication原边界保持，binary只有事后
pin，不声称执行时compiler/dep/binary完整闭包。该通过不抵消实际J ordinary失败。
独立caller/result SHA256
b2f2615b4830f4223aa7ac4b617a84c23a413075e665bb7d0bca244953a9ba55；父亲读原工具、7
metadata加driver、366/5/4和十方法原log核符，父j-caller-terminal-parent-check.json
SHA256 d4149611912add0b3fb7896e6d1dda74ff9ffc6f8486a02e6606c8f6498f710d。

## MM Describe 确定拒绝有限闭合；Record Start 另立运行阻断

MM-CONSUMER-ROUTE-01只关闭其确定Describe拒绝：J已绑定的实际Record提交是
后继控制流正证。assembler_ordinary.rs234–257依次Catalog/Record/Source，
transfer_bytes97–145在前一个frame成功且ordinary(reply,Some(key))通过后才推进；
86–95明确拒Failed和零/错creator key。MM handle_ordinary所有Chunk在成功前必经
Describe1、窗口observation decode、READ/len检查与append（1818–1838）；其后
result Err返回typed Failed，只有Ok才commit_ordinary_frame/ordinary_response
（1932–1953）。因此同一Launch1真实Record提交可推出Catalog typed业务成功并
跨过新MM Describe，不是把a0 transport0当业务成功，也不强求另加hook才能认可
已由同源后继证明的事实。父j-mm-describe-functional-parent-check.json SHA256
120b671600d49b093d76779b12db014d4e71c3cf7974aa8d4fc0dab74124af64。
局部接点闭合不改变I/J原整轮FAIL，也不签Source后续读/Close、mapped取消或M1。

ORDINARY-RECORD-START-01/P2登记第三阶段启动背压的实际运行验收阻断，触发原因
待定位。静态可达候选包含Invocation audit capsule无Vacant、bulk active-hart/
active-set或AS/D130 mutation；quota/queue满的返回值须分别核对，不直接等同10。
当前没有现场私有状态以选定分支。client已将canonical Kernel(10)分类known-no-start，
可按原retire_never_started关闭Snapshot并同key Cancel；不凭背压就要求盲重试，
也不增加容量、改deadline或另造owner。后续须记录精确触发条件、沿原IPC/窗口/
audit/终结owner修复或恢复进度，原完整七phase/action6/取消门分别保持，不以
本轮局部路由闭合降低验收。父3a、BULK-PROVIDER-01、完整loader和M1仍开放。


第三阶段静态/解码正式报告os-review-native19-j-ordinary-prefix-20261015/result
SHA256 545da0c8550c8ebb689f895fd5c17b7c029f7b30f9ab76b0825c6a4a9f8a039b，父15自有文件/
687 frozen refs及真正Record words核符。五项相关WouldBlock候选明确非穷尽，未选定
现场分支；原ReadBorrowed恢复/custody/lease-release到terminal、InvocationClose到
Completed顺序未见新增确定缺口。不能仅凭本次背压判必须重试。K隔离分支的普通
MM恢复另审，原同request/end、关闭失败、unknown Move边界和J所有原结果保持。

## K Start 恢复的有限验收与 Yield 覆盖缺口

K完整687源pin为b8a9188410a450dcdfd111c8016ef74f088ecb4b3779b9615eb76c6d84f0bd7f，
相对J只有memory.rs、其测试和assembler_ordinary_tests.rs三项变化。canonical
ordinary Start WouldBlock进入既有Yield；先成功Close原Snapshot，才Yield→Clock→
同request新snapshot/attempt。原outer end、业务handles、query guard不换，sticky
start_may_have_effect不清；unknown Move仍清原transport后poison，不能重复Move。
不声称snapshot handle不换，或history=true禁止原所有非Move同ID重放。

原Host exec-ad1918ad…RC0/32178ms为default19/services449；RV64
exec-0ffba19d…RC0/5489ms是实际assembler类型检查，显式用J同schema immutable
profile，非K产物或资源门。最初Runtime71pass/1fail及随后原72pass保留；原72只有
事后两文件pin。reviewer另独立执行exec-1697045a…RC0/126ms，全72/0fail/0ignore/
0filtered，687源执行前后同b8，实际二进制执行前后SHA256
81815ca0f723d41932435bbd4e97080026fe678daa0e966be08100ef3f76f210。
这是新执行，不补旧运行的pin；不拿后续复用的Cargo路径倒推旧binary。原consumer
和codec/Close实际执行，MM Receiving/Building/Closing/Settled仍由trap夹具生成，
不能称真实MM/HS恢复。29旧memory方法体保留；assembler原方法扩展两模式，不能
称该方法体未改。原64poll与固定mock Clock不等于逐轮实际Clock到期证明。

自身producer原exec-f44539ad…RC0/286755ms，inner286.725286133秒，generation18；
原20调用/17保留compiler artifacts及include/dep核符。Native实际15次执行为compile、
projection与原13门，193inputs/139outputs及各自降低SP后的原limit稳定。独立
result-final.json SHA256 ca72d7ba131425bc1047a28387ad6560915a619e0fae0f1554a0264f72fd1a81；
父parent-check.json SHA256 1715ef3bee753476725b6bd2825935fee493ff0e058c969e7d1da24bdfe768ae
复核124 frozen metadata、687源、20原回执、17产物及193/139事实。初版outer Pending
保留，补原RC0另存addendum。K资源和Guest明确未执行，不继承J通过；coding转L。

ORDINARY-YIELD-PROGRESS-01是已接受恢复合同的P2覆盖缺口：真实ordinary dispatcher
允许Yield，formal_runtime.rs6287–6322的preflight失败在publication/AS switch之前
原样返回；production_runtime.rs7959–7964到lifecycle.rs8653–8678在源或目标AS
mutation非Idle时可返回canonical WouldBlock。K memory.rs688–694返回错误；原
never-started retirement不允许Yield phase，assembler保留intent/custody但当前Entry
最终fatal退出。未发现丢owner，也未见J现场Yield，不能称J唯一原因。
L仅ordinary canonical Yield WouldBlock留原Yield，success才Clock，其他错误保留原
处理；64是既有poll上限，反复拒绝期间不采样Clock。L独立源/Host/Native/资源及
Guest按自身执行继续验收，ORDINARY-RECORD-START-01、3a和完整M1保持开放。

Yield独立静态增量static/yield-addendum-1/result.json SHA256
dc6514f64f284dbd767d12553e75d307ad9d385a83fbd93131473da881948507，L687源
before/capture/after/end同1c3e183ad86da2c8d66f56410c8a23ed6ae4471f055e77cefac41cb8b93b6194；
不改K原静态报告。Runtime72新执行的独立审计runtime72-independent-audit/result.json
SHA256 50548748e85ed535b8f8fa0a8df8c73aba8f58bcbe75352d5282369f495099e3，
亲读原Root工具并核17成员；同时保留旧v1及50成员原字节。后续L复用Cargo ELF路径
已改变当前字节，正是不能以事后路径回绑K原执行的边界。

L完整Host原exec-dc47d77a…RC0/30031ms，72与449均0fail/0ignore/0filtered；
RV64原exec-6cfe6126…RC0/4873ms仍显式J同schema profile。四份执行前后687源全同
1c3e，父核精确三delta、10冻结源引用、两log全部unique方法名，记录
os-review-ordinary-yield-backpressure-l-20261015/static-host-parent-check.json SHA256
330fa83f50b74702dfebe55c15ba4647995a547b43647e2fb68bdef61d40f5f0。
L没有增删测试方法；只扩K两个新memory方法与原consumer mode13/14，分别一次
Yield拒绝后同ID Record恢复、持续拒绝耗尽原有限poll并保留custody。其余29原
memory方法体保持；生产MM/Kernel状态仍夹具，后续producer/Native/资源及Guest
以generation19自身原执行验收，不能把上述Host恢复当现场调度成功。

## ordinary observer 的 wire、重试与原期限绑定

旧reducer/fixture将CapInvoke words2/3的ticks/epoch读反；实际Shared
kernel_abi.rs3075为decode_deadline(words[2],words[3])，Borrow descriptor的ticks在
entry+16、epoch在+32，Header自身outer_end则word4 epoch/word5 ticks。还须接纳
canonical Start WouldBlock后同业务请求恢复，不能只收首次Start成功。两处修正由
独立静态/Host审查，初始修改中间态分别保留，不提前签最终门。

reviewer冻结observer a04c304e0f515967d46f693dc3d1abf690141c76d61166dfa8618ad3f7daca96、
test04899b740550db3ee6af61661513b47f53fc80244c1221763d99c466993b1ed2，实际执行原
OrdinaryFixture与validate_ordinary_events：完整七phase/action6/取消及清理trace，
只改一次Start refusal后success的deadline，同时同步其Snapshot和Borrow字段。
固定Header epoch9/end10001时，retry epoch10或ticks11000仍被错误接纳；合法基线
亦通过。原semantic特意略transport deadline允许新attempt是合理的，但缺同Header
epoch和ticks<=原end约束。这是验收器假阳性，不是产品client违反其Clock cap的
实证；不改变J原FAIL或证明其触发原因。

ORDINARY-OBSERVER-RETRY-01/P2按此登记。实际方法红控制在
os-review-ordinary-observer-retry-20261015/deadline-parent-probe/result.json SHA256
d564299a2c5022f47e6c1bd10fd94156c239911a41bc012a3db1137bef55dfb3，源before==after，
两完整错误trace和冻结两脚本保留。修法只限制Assembler Start/retry及相关snapshot，
不从此推导MM自身过期后Query/Cancel/收尾transport必须受相同cap。合法attempt
ticks可变化、descriptor handle可换；重试语义body保持，unknown/非canonical及
漂移必须拒绝。原observer只收descriptor/Header bytes，不直接读borrow bulk正文，
同handle/offset/length/rights/budget/mode不是实际正文相同的观测证据。Host实际
payload比较、同源控制流推断与Guest public-wire证据分别保留。

## L generation19 的实际 Native 与资源门

自身producer原exec-748ea8e9…RC0/278143ms，inner278.051917877秒，完整687源1c3e、
generation19；20调用/17保留compiler artifacts、include/dep及Native实际15执行/
13原门/193inputs139outputs均另核，不继承K。父parent-producer-check.json SHA256
ec2d7396c66c8d874f5596c890331091ccc56eeb34a7d1ad60da4a6887d7e729。

四原资源门exec-21e1f300…RC0/21523ms，各733记录/728 unique输入before==after且
当前hash匹配；原完整slice和预算不变。SYSTEM/NORMAL各53根，bootstrap65344/
65200≤65536，51 runtime最大241728≤507904、restore0；HS_start123552≤131072、
trap0及原13negative全通过。父独立解析六J/L实际ELF的ALLOC NOBITS，SYSTEM/
NORMAL各30662656、HS2996016，三份BSS与J均无增量。父38资源metadata/13入口map/
733输入记录及六ELF核符，parent-resources-check.json SHA256
9e552f2112294057bb2c328280e234b84a9e6162c2a4d3f58e326fb7467fe07d；独立总报告
os-review-native19-l-producer-20261015/result-final.json SHA256
747dd9a5ebdf4f417c2701c1d760c76913621349bad75cb0f1818645700d16ed。

独立producer阶段报告曾同时写真实execution/summary两个true和过时NOT_YET_STARTED
状态文案：原门07:03:42→07:04:04，早于stage07:04:17；这是审计派生文案错误，
原stage保留、42df4fd6…1f3250 correction另存，不修改原执行或猜测额外运行。
该审计没有资源活体采样，只亲读历史marker与原终态tool，不将marker PID冒充
app session。实际Guest、运行压力、Yield推进、action6/完整取消仍各自原门验收。

## observer 后续期限修正与独立 41 方法门

observer补充复验采用后续72d3f137…b199c/f5382bb6…e8e52：两原Start错误trace均
被拒，合法retry接受；单改MM ACK为fresh service deadline11000、Header end10001
并同步snapshot仍正确接受。原MM terminal/progress确实使用自身service_deadline，
不因Assembler到期而禁止原收尾。deadline-parent-recheck-1/result.json SHA256
2435beae8c0ae1e6a468339ae66185dfc61b719727d71908ad8cda0a0a89e6f1，前后源稳定。
最终原脚本41方法reviewer另完整实跑，无filter、41unique全OK，两Python前后同
72d3/f538；host-parent-recheck/result.json SHA256
be5c6319e7da239dd93d456c6f503b5c6aa6feb762711ac3530051f64d40d39c。
这是新独立执行，原child中间40/41及失败、事后pin边界保留，不追补旧run。

最终独立静态result.json SHA256 d000940557aa5ac4ca6c86e1a6cd32b92f5aef66407d71de5a0805b71a06b540；
父核15源引用、旧36测试方法体逐字保留、新总41，以及GDB capture extension/driver
reducer后缀与actual J6d998全字节相同。Reserved MM Query/Validate允许穿插，新的
Reply alias不是逻辑selector漂移；same key/AS0/其余原selector必须保持。所有进度
只由真正成功Start推进，canonical拒绝不增accepted request/phase/offset/Move，
缺最终success仍失败。原action6/PhysicalClosed单调/SourceClose/ACK/LAcleanup保持。
父parent-final-check.json SHA256
e5250d88117ff9a70f2b5137322cbca8e52e1b34d1f46cff155d246ac4c765f7。
据此仅有限关闭ORDINARY-OBSERVER-RETRY-01，不关闭原Snapshot取证P2、Record实际
运行阻断、Source私有同一性、完整ordinary/mapped取消或3a/M1。

## L actual ordinary：Record 已恢复，SourceMove 与完成顺序分别立项

原ordinary receipt为FAIL，330.18412339000133秒，GDB0/QEMU0、非timeout、
inputs_stable=true；verdict_error精确为“call is replayed or out of capture order”。
57events含ordinary_post_cleanup_restore/ordinary_finish，也不等于完整验收。原
36 ordinary_call中，seq37 Record[3,0,256]返回WouldBlock10，随后seq45同request36/
Launch1取得Invocation成功；业务附件handle/rights/budget/mode保持，实际后继
SourceChunk/StartupDataChunk已提交。这里只签原Record阶段进展，不签内核背压
具体触发原因，也不以同Buffer元数据声称已观测bulk正文相同。

真正后续阻断是seq105 SourceMove[6,0,0]，136B descriptor、count2=Header READ
Borrow+Source Move（kind21/mode1、零rights/deadline/budget/depth），reply[5,0,0,0]
没有Invocation。按实际L冻结Shared ABI，5是UnsupportedOperation，WrongState是22；
reviewer最初通信将5口误称WrongState，已即刻向coding/用户更正，正式数据未改。
后seq107 Cancel与109 ACK均[0,1,6,0]，6为ConsumedNoCreator、AS0；没有Building/
action6/Finalize及完整SourceClose/取消验收。

ORDINARY-SOURCE-MOVE-01/P2有直接静态拒绝证据：production_runtime.rs1506–1535/
1728–1733/9186–9217只将ordinary phase2..5路由bulk；phase6走NoBulk
prepare_invoke_start_into。ipc_core.rs1532–1554的live direct-output入口在解析
descriptor/policy/Source前对!BULK&&attachment_count>1返回UnsupportedOperation。
actual phase6两附件必被此早门挡；同文件2906–2914和6625–6629后续已有精确
ordinary_move/control两附件许可，根本到不了。修法须对齐原typed路径，不能改成
bulk输入、扩通用附件政策/容量或另造owner；原L失败保留，新代按自己的门验。

ORDINARY-OBSERVER-ORDER-01/P2是独立验收器问题：call ID在entry分配、恢复后才
emit；原完成流出现MM seq52后Assembler seq45等六个跨frame倒转，所有36 ID仍
唯一、每个frame自身严格递增。不能以global emit-order递增推断重放。修复须保
原entry去重、frame内次序、Snapshot先于consumer、同frame/PC+4及原业务门，
不修改原日志，亦不能通过排序忽略SourceMove明确拒绝而将本轮改成PASS。

父仅public trace/receipt与Shared枚举的独立解码在
os-review-native19-l-source-move-20261015/parent-public-evidence.json SHA256
410cd387e6e5eb998b564d4dbdb89ca1cddf1b7e4119e56ec7d063292098a949，保留完整原
request/reply、真正descriptor words、两附件、原完成序及口误更正。未读运行raw、
未新跑Guest；停止盘/原outer/78watch/完整687另由终态审计验收。原Record/Yield
有限恢复的收束与新SourceMove阻断、Snapshot/完整取消/3a/M1分别处理。

## L 终态独立证据与有限收束

strict原exec-b92bdb9c…RC0/236037ms，inner234.841665303秒，21events/九canonical
Ready、PM first/unique role set、sameframe/status0/PC+4与post_nine_restore/finish通过；
actual顺序[1,2,3,4,5,6,7,8,11]仅本轮事实。ordinary原exec-ed438432…RC1/331367ms，
inner330.184123390秒、57events/36calls、GDB0/QEMU0及原order verdict FAIL保留。
每组实际只观察到driver/QEMU/GDB三个PID，没有虚构第四个outer PID或app session；
各自原tool终态且三PID均absent后才读自己的停止盘，严格盘与仍跑ordinary/seed
device+inode不同已先stat核。父后续复核六PID均absent、两组各11 metadata/78watch、
完整687源L1c3e、Source/Native/assemble与两停止slot0 generation19均匹配。

strict停止盘SHA256 1896f88a4073a3109d0a681dc82014acda5ea2e9469ad02aa4181d353894057d；
ordinary停止盘3d2d5d9a9b0aafc6cc3bb75da936bc69bdfed524b7cdd51f63301a7e1b75d015。
独立Guest总报告os-review-native19-l-guest-20261015/result.json SHA256
664be14314a8d8aeb8df04dbf0d7b1ddf6a0c5598126e60513f45c8b2d01504f；父
parent-terminal-check.json SHA256 ed4776d2cc28ea23b5f6bbb64a7370e282975b4cd3e57f60af8bd423ccb965ee。
实际driver72d3、测试f538分别绑定；Guest strict/ordinary literals是各自生成的
f54cc/0984，不将test源或Host41执行充作Guest observer。

SourceMove独立static/result.json SHA256
3a47475c038acb6f28089712f0baeeecc5fc5ae0f6ae2de1762c0bfd3cc028d4，14原源均等
L1c3e；order独立trace-order/result.json SHA256
c3ef9ee310624fa82f93c08c31984d705188def08e11f8235652b8b104f82306，18映射核符。父
parent-static-order-check.json SHA256 6f03e187a30f429b107ee7dd35f81dbb662ccde4dcc37f9a4859705bd258f06e，
六跨frame倒转为52→45、62→55、72→65、82→75、92→85、102→95，36独立call ID/
36 Snapshot proof保持原顺序与因果，不sort重写原盘/日志。

旧Host未挡住此入口：production_runtime_source_caller_tests.rs584–599的helper将
Chunk走bulk direct，SourceMove却走旧ipc.invoke_start，绕过真实RV64调用的NoBulk
direct-output早门；612–617七phase canonical测试沿该helper。新回归须真正覆盖
live NoBulk prepare，不能只把旧helper再跑绿。确定静态拒绝门与现场status5一致，
仍未捕获现场内核最先返回的指令或Source内部状态。

ORDINARY-RECORD-START-01仅关闭原第三阶段不进展：seq45之后Source/StartupData
chunk提交结合同源caller只能在前Record typed成功后推进的控制流，给出实际恢复
正证，不把transport0独自当业务成功。内核具体背压触发原因仍未定位。相应
ORDINARY-YIELD-PROGRESS-01只关闭client对canonical Yield WB的有限覆盖缺口：
Host一次/持续拒绝、原64poll/outer end/unknown语义与L实际Record恢复分别有证；
Guest没有捕获Yield返回值，不声称真正命中Yield-WB分支或保证peer进展。
SourceMove/observer order两新P2、原Snapshot P2、BULK-PROVIDER-01完整联合门、
Source私有同一性/物理退款、完整ordinary/mapped取消、3a/F1/F2/M1均继续开放。

## M：NoBulk 实际入口、observer 因果与自身静态门

M最终编译源687项SHA256为
eb5f8df2e4ae63618b3f1f591819d16d41b82151af6b1cdcc64017f01c1ef05e。
对L只有ipc_core.rs与production_runtime_source_caller_tests.rs变化。生产前缀仅移除
NoBulk对attachment_count>1的过早拒绝，保留后续专用ordinary_move/control精确
双附件及原policy；未加owner/cache/ABI/预算字段。旧86 IPC测试及caller10方法体
保持，caller helper改走真实prepare_into→revalidate→commit_in_place NoBulk路径。
最初测试编译错误、随后case9被重复handle前门抢先拒绝的失败均保留；最终case9
改成同Buffer不同raw handle，不改生产政策。静态final-addendum/result.json保存
最终eb5对齐，原WIP报告不事后升级。

父独立执行真实三项ordinary_source_move_direct_output_*：原exec-c07a8064…RC0，
3pass/0fail/0ignore，编译前/后和运行后完整687同eb5，实际libtest ELF运行前后同
3c1c809fc931200d0849370b22a8a9e6c56074e8cc94d8652cba35baabc7cc3b。
结果focused-parent-v2/result.json SHA256
4673d6c37f3cfb8112ee553b5db6321c86b2cacc6914be550ee96985f99c6b95。
首个父尝试因WIP源precondition变化在Cargo之前停止，未执行测试，记录保留。
新三项覆盖真实无guard启动/提交/Receive与abort；fresh deadline案自身有Reply
guard，count1/3负例也有原OrdinaryAttachmentPolicy拒绝，不能夸大为一般宽松policy
或真实无guard fresh-sample全覆盖。主coding原formal1387/default1150与RV64 kernel
lib check各RC0已另核，Host报告file-map77项；三项ELF pin不替代原完整Host缺少的
测试ELF运行前后pin，也不代签完整caller10、生产Source birth或Guest。

M observer只增ordinary_entry_order与两处集成。保原entry ID全局唯一、同role/frame
返回先后及Snapshot owner/PC+4，允许同immutable Header proof复用；按原完成流
拒LAcleanup后调用，传播同frame完成边界，拒不可能跨role因果环。通过后只返回
新entry视图给原业务reducer，不改原events或放松清理。原全文件48方法
exec-4b790ee8-a33b-489a-b438-6ca20caec7c3 RC0/807ms，旧41 AST未变、capture/
default整个后缀逐字等L；新7项含真实callback嵌套、反序、环、Snapshot边界与
SourceMove5仍红。driver219d806d…、tests50619067…运行前后pin保持。父
os-review-native19-m-observer-20261015/parent-check.json SHA256
e28e1128700160bf49824df84fadb0908e26e2ea636d01035215c9e768fea6cf核20证据。原L
57events经新预检接受36calls，完整校验仍拒“Start lacks fresh actual Invocation
success”；原L receipt未改，故仅关闭ORDINARY-OBSERVER-ORDER-01有限验收器缺口。

M自身producer原exec-29ad436a…RC0/294266ms，20calls、17 retained artifacts与
includes/dep匹配；Native13是实际15次执行（compile+projection+13 scripts），193
inputs/139outputs、原lowered SP/type/call-depth/recursion门完整。service ELF字节
等L不代表继承执行。资源首轮exec-e6f4b8b6…RC1/12071ms：SYS/NORMAL在写首个
输出前缺目录，不是budget判决；HS及13negative已实际通过。原exec-6688ffb6…
RC0/11579ms仅修输出目录、重跑原两Kernel门，未改gate或预算。733输入稳定，
v2只有5 evidence路径事实delta，源/三ELF不变。SYS/NORMAL bootstrap为65344/
65200（65536预算），各51 runtime根最大241728/507904，restore0；HS123552/
131072、13negative。三BSS为30662656/30662656/2996016，对L无增长。完整逐项
比较另见m-resource-comparison，不能由max相同推断零局部成本：两Kernel各
invocation_grant_digest::<32>局部frame2176→2208，增加32B，仍在原门内。
os-review-native19-m-producer-20261015/result.json SHA256
cebf37039ab78b3e1706cd28f70f3964f2d6f0155c227a4187883396b5f2fe79；父核22成员与
三原outer，parent-check.json SHA256
5a65a94a49be245a653b4ce0056be5afdb20550b71f67bce88b6217492ec0a75。
launch原prep94e03aa7…保留，复制的旧L验证引用/“Kernel不变”文字另存correction，
按actual M源/argv/ELF判决，不改已启动输入。本节只签自身Host/静态门，M普通
Guest新FAIL与完整caller10另审，完整loader/私有同一性/退款/3a/M1继续开放。

## M actual Guest：SourceMove 有限恢复，Building 后取消另立 P2

strict原exec-bea3a6b9-142d-49e6-b335-2d2f1ff2be72 RC0/247133ms，inner
246.01289669999824秒、21events/九canonical Ready及原restore/finish门通过。
ordinary原exec-e2dd888d-0e52-4b14-a489-465b776bf10b RC1/465468ms，inner
464.38376806900123秒、67events/47calls、GDB1/QEMU0、非timeout、inputs_stable。
原最后事件为failure/entered stop；verdict_error=None是因GDB1未运行最终reducer，
并非ordinary通过，也不将它归为新的entry-order误判。

strict实际三PID1756017/1756103/1756105、ordinary1756018/1756104/1756106各原
outer终态且全部absent后才读各停止raw；先stat两raw与producer seed分别为
device46/inode7484840、7484839、7481174，互不共享。两组各78watch前后全等、
687 live/启动/结束均精确M eb5，Source/Native/原launch与停止盘slot generation20
匹配。strict停止raw SHA256
b9fdc78e81ed5af07ce46d637fd6957885cafdcddb4e2125e31fd923b8f40461；ordinary
36fb75ecd9cab25d2bb6a0f8b26459008b09ed6d928f686de20b946bda9e7ff0。没有虚构
额外outer PID或app session，不读运行raw。原M actual return倒转有9组，独立
entry/frame/Snapshot因果接受；初版派生审计误给Snapshot consumer的return rank，
原片保留derived-v1并另存纠正，不更改原receipt/events/raw。

SourceMove seq105(request42/Launch1,offset0)与115(request43,offset1)的136B
descriptor、Header READ Borrow+Source零grant Move形状精确；均成功返回各自新
Invocation。两个Source raw为0x1500007a000006、0x1500000300000a，只证明两个
caller-local handle，不能只据trace断言底层Source同或异。随后Finalize seq125
真实启动，MM seq129 Begin返回[0,1,2,4294967305]，即key1/Building/AS(slot9,gen1)；
seq131 action6同key/AS返回同成功观察，原请求one page、双侧各一guard。
后继受同源assembler/MM阶段控制流约束，提供旧SourceMove不进展恢复正证，
故仅关闭ORDINARY-SOURCE-MOVE-01。公开wire与原方法成功不代签private Init/ACK、
PTE/物理页内容或完整loader实现。

新ORDINARY-BUILDING-CANCEL-01/P2：seq133、135、138均是MM对同key1的合法held
Cancel，descriptor words精确[4,0,1,0,0,0,0,0]，reply全为[7,0,0,0]，7按本轮
冻结Shared ABI为OperationDenied。held请求无Reply是合同设计，不能据此认定
请求非法。mapped action6成功后进入原creator取消路径，必须修复原custody/
D130收尾；不能另造owner、提高容量或旁路原合法形状掩盖。尚未捕获内核首个
拒绝指令，静态候选与现场根因分别表述。没有PhysicalClosed、非空MovedSource
Close、ACK或LAcleanup，完整ordinary/mapped取消、3a/F1/F2/M1保持开放。

独立总报告os-review-native19-m-guest-20261015/result.json SHA256
b33f6c06d7d0f95296c300fd63962b0881cdb81f84f1e07ccfe6f8ae04a7f360；父核50证据
及两原outer、精确8实际calls，parent-check.json SHA256
29e51afdf477078e56934fe40995ceb915aa108622d89f67380a553275657438。
L原57events/SourceMove UnsupportedOperation5和M原FAIL各按自身结果保留。

## M 完整十 caller Host 终态

原exec-aaca8473-448b-45da-a7fd-5d2cb771dd69 RC0/772484ms，child772.178195235秒、
test744.31秒，10pass/0fail/0ignore/1392filtered；命令虽打印Guest GO说明，实际
此outer只执行caller10，不能把两Guest终态归到它。原request显式sequence20、
actual M Source/manifest、source-caller-host与32MiB/单线程；before/after完整687
同eb5，366 producer工件、5tools、4authority及工件path集合稳定。十原方法体/
期望未改，七phase helper确实走新NoBulk；实际进程环境和.d也绑定M manifest。
保留原Source birth/content/HS transport和fault-injection fixture，不代签完整MM
provider、RV64 failed-Reply效果、NORMAL四root实际caller或private-init/loader。
实际libtest181550992B，d845bdd0…只在运行中首次独立观察并对终态相同，原runner
未存运行前ELF pin；不得用独立三项的另一个ELF补成完整十方法原pre-exec pair。
os-review-native19-m-host-20261015/caller10/result.json SHA256
0d891b37a2c7a54a5d04987185be3dc206559a4d2da575d85e1699954482f545；父核20文件
及原outer/十条actual ok，parent-check.json SHA256
68ff2e7e0f0b6c521996d1e9e404f79ebf891122d77c676db3811d3e32ca0b38。
有限Host通过不抵消M ordinary的实际Cancel7/entered stop失败。

## M 后续静态缺陷：已知 Finalize 回复仍须收尾

ORDINARY-FINALIZE-CLEANUP-01/P2独立于Cancel7首拒。正式Native
assembler_ordinary.rs307–325取得Finalize的Ordinary回复后，只接受Building。
但mm_registry_ordinary.rs375–382在真实Begin后必设cancel_requested，MM正式
bin/memory-manager.rs1887–1895明确是有限cancel probe，action6路径也设该位；
ordinary_response1577–1585调用原state，mm_registry_ordinary.rs151–160返回Closing
或已ACK/空Source时Settled，不会返回Building。完整Prepared/Start/Ready原本尚未
实现是已知边界；这里另立的是有限probe已知回复与已实现清理的确定不兼容。

最短条件路径是frame成功返回已知Reply：runtime-native/src/memory.rs665–676
已成功Close Invocation并将pending=None，assembler将Closing报Error::Input，
随后assembler_ordinary.rs332–342在pending None时直接retired=false，不会调用
retire，不会进入346 Header Close、351 clear outer deadline及后续原held Cancel/
Query/ACK。bin/assembler.rs441–451随后fail_ordinary，455–461原local Source/LA
close不执行。该路径是实际m1-boot/c4-memory-import Native生产cfg，不能仅靠
kernel Cancel7修复保证完整清理。修法要保未知Start/Close的原custody，按已知
业务结果完成清理；不能把Closing/Settled当加载成功或构造假的Building回复。

公有trace没有捕获实际TakeResult/Invocation Close，因此不能据此断言M本次
entered stop就是该行，也没有将它认定为三次Cancel7的内部原因。后者仍按
ORDINARY-BUILDING-CANCEL-01定位，完整loader及M1继续开放。

静态扩散报告os-review-native19-m-cancel-20261015/result.json SHA256
c9f1e021dcc23bd11a036ca05bc90cf60647215af327816525ae122278f9e485，18主引用与2个
生产cfg/调用方补充引用均匹配M，完整687前后eb5，原67events逐字等M公有日志。
对Cancel7可限定mapped取消与本地preflight/HS NotSent等候选，但不能认首因；
HS Rejected/Uncertain原映射WouldBlock，不能直接称status7为HS拒绝。亦不能由
7推零效果：取消内部可能已detached/部分scrub或physicalclosed后ACK未完，原
trace无失败后的MC终态，须沿原custody取证。原已知结果红绿回归已独立核查，见下节。

## N：mixed-root 扫描与已知 Finalize 清理的有限修复

N候选在隔离ordinary-full-loader checkout，完整687源SHA256为
8843be430d7fa43765034d44c2fbe9444a3d75d75d2d22442f31c7fdcf57850e。
对M恰5文件变化，682复用原冻结bank；三个生产接点为lifecycle的global reverse
call、新VM过滤wrapper及assembler Finalize状态条件，另外两文件是原测试扩展。
未增production数组、动态分配、pool或owner token，具体RV64 frame/布局/预算
仍按自身Native与原资源门验，不能从源码直接称零成本。

global Resident反向闭包原来对每个peer root调用strict all-Resident iterator，
任一合法Device leaf会触发LeafOwnerMismatch→OperationDenied7，足以阻断无关
目标creator取消。N只在该global scan选择for_each_4k_resident_leaf，沿原owned
walker校验树/owner，跳过单个Device leaf后继续其后所有Resident；原target-root
strict iterator及其全部调用保持。reclaim_attachment_for_key→observe_attachment、
reversecount与原attachmentcount相等、后续owner/epoch/digest与预约检查不变。
8个关键原函数字节保持；增加mode flag去改所有caller没有必要，局部wrapper与
单调用点修法在当前范围内足够简单。没有将该静态充分阻断认成M实际首拒PC。

原focused exec-9dfd4dc0…RC0，VM1+creator2方法通过；其完整687 pin01e2e2b7…
与最终N仅差assembler两文件，kernel三文件逐字相同。原old-call red control
exec-a5e5ef36…outer RC0表示预期反证成立，真正test childRC101为OperationDenied
而期望WouldBlock；仅回退global原调用，源码hash可独立重建，结束精确恢复原
focused源。这不是新增产品失败或实际M指令捕获。独立
os-review-native19-n-kernel-20261015/result.json SHA256
89564346b8fafcbebb3519151c70abcb4d74ebe94d8be1f5de7e365d15692e94；父核687引用、
原focused/control证据及8原函数，parent-check.json SHA256
0fd9a1bb653bd44ec3b7603464d8ee8d70ad8cb52801a52bc192dbe7ac79b78b。

known Finalize回归用原实际HeapClient/NativeHeap/owner/helper。原red
exec-d47d7049…outer RC1/9271ms，child101，0pass/1fail明确新mode15 Closing→
Err(Input)；因此未动态跑到新16/17。原green exec-cd19992c…RC0/4591ms，实际
同一方法的原0..14与新15/16/17 Closing/Settled/NoCreator均过，实际Header Close、
held Cancel及原local-custody helper执行LA Close。全部Sources先已Move，只证未
错误sender Close，不证非空unmoved Source清理，也未执行assembler bin。
red pin62ca9a46…与green8843各687前后稳定，唯一compiled delta是assembler
production状态条件；red该生产文件逐字等M。原单个测试方法确实增添了case，
移除15处新增guard/记录/期望后投影逐字还原旧0..14文件，不能称整方法未变。
原测试ELF没有历史前后pin。reviewer准备的独立红runner未启动Cargo，发现原红绿
已足够后停止重复执行，NOT_EXECUTED与方向变更保留。独立
os-review-native19-m-finalize-cleanup-20261015/result.json SHA256
2c7c5988436afa88e492237ef00c0ba1dfc494bfc3fdbb0eff26ccb430f7d438；父核28证据，
parent-check.json SHA256 07915bd6d069ef83706d3bde68e4b9c377bf5028bb23af96c682acc3c904ff6c。

N自身完整Host原exec-8d171614…RC0/75361ms：formal1390pass/5原ignore、default
1151pass/4原ignore、services449pass/0ignore，均0fail/filtered。原两项RV64
exec-cdf7a389…RC0/14567ms，为kernel lib与正式assembler bin check，非链接/预算；
assembler显式用M同schema ABI19 profile，hash8085c15b…前后保持，不冒充N自产
profile。六份原before/after687同8843；旧方法名单/ignore/expected panic保持。
原runner未留cargo/rustc/rustdoc及测试ELF历史hash对，按实际argv/源与日志范围
验收，不追补旧pin。os-review-native19-n-host-20261015/result.json SHA256
7d8681df9f9fd6a686cc6d1a460534a94bcdb10a68a9300c8f447a69d853bbb7；父32文件，
parent-check.json SHA256 867df7443f443581fda7c3ffc0aba729d00e6bf0b7c81ffb39874d684f71a32d。
本节只接纳N有限Host/静态方向，两新P2及实际完整取消、Source/物理退款/loader/
3a/M1待N自身后续门，不继承M Native/预算/Guest。

## N generation21：自身 producer、Native 与原资源门

实际原wrapper1823410→producer1823414的argv/cwd/gen21/nightly/独立target与
ROOT_GO逐字匹配；原exec-ed051a31-47b8-451d-b663-17b5759ae275 RC0/284003ms。
原20calls、17 retained artifacts、includes与实际dep链完整；15次Native proof
执行（compile+projection+13 scripts）、193inputs/139outputs、原lowered-SP/type/
call-depth/recursion门通过。13 service ELF只有SYSTEM assembler对M变化，其他
字节相同也仍执行N自身全部13门，不继承M绿。完整687启动/当前/completed/Native
同8843。两producer PID退出并原outer终态后才读seed，Source与seed slot均gen21，
运行Guest盘未参与该seed读取。

原四资源exec-dab73987-e535-4e90-a4ec-0556511bd1a1 RC0/20946ms，四receipt各
RC0/stable；N首次已准备输出目录，没有复制M缺目录失败或继承其重跑结果。
原gate slice及预算不变，733输入（728 unique path）前后/当前核符；两Kernel各
bootstrap1/runtime51/restore1逐项同M。SYSTEM65344/65536、NORMAL65200/65536，
runtime最大241728/507904、restore0；HS123552/131072、原13negative通过。三BSS
30662656/30662656/2996016，对M无增长。

从六个实际M/N ELF直接解symtab与stack_sizes，SYSTEM2724/NORMAL2722/HS737
原frame记录均映射到符号。每Kernel旧strict实例640/1200换为新filtered实例
640/1200，同名normalized函数frame不变；HS无符号/frame变化。不能把两组新旧
名字当4处size增长，也不能由数值多重集相等称整体零成本；合法mixed-root现在
继续访问必需的后续Resident。invocation_grant_digest仍2208，与M相同，M对L的
2176→2208/增加32B历史保持。这里只签静态预算，不签运行压力/峰值/性能。

独立os-review-native19-n-producer-20261015/result.json SHA256
a5d914bd2fa3c0627657200a3de458823a88a47b0e8ec65f8885f334f70eb206；局部frame
比较local-frame-comparison.json SHA256
ff93bc728d6fe09db3b194b82a2de2a380957916c332909d161c025fe54d668a。父核全部报告
成员与18项检查，parent-check.json SHA256
08707709721825265d2037c1e1401fa2cbc5db723ea819bf2746f2057b1f3399。
N两实际Guest单独验，两新P2、完整mapped取消/loader及M1在本静态范围外。

## N actual Guest：产品有限恢复，新 terminal Query 误判

strict原exec-6d60d98b-a792-48c4-bfa9-77e847f7880f RC0/219099ms，inner
218.011598907秒、21events/九canonical Ready及原restore/finish门通过。ordinary原
exec-6546ccf1-ba36-4cc0-a247-30e46ab976c0 RC1/343947ms，inner342.874795143秒，
71events/50calls，GDB0/QEMU0、非timeout、inputs_stable=true；原verdict_error
精确为“Query is not a held live observation”。完成标记俱全仍保留原FAIL。

两组原3PID分别为strict1844000/1844104/1844105、ordinary1844001/1844102/1844103；
各自原outer终态且全部退出后才hash/decode停止盘，先stat strict/ordinary/seed
device46/inode7531664、7531663、7530235互不共享。各78watch/启动结束完整687
同N8843，Source/Native/停止slot均gen21；没有复用M Guest或复制96MiB盘。原停止
盘strict SHA256 d6bf7d982a2cf00ff18120453d456a601569d8baf52a4e658c931dca95abb7fa，
ordinary7c5e7d9fb04cc3b7d6746b0ff7f6cc038683aae32f40f9c447226cf1352a7be4。

seq129 Begin和131 action6同key1/AS4294967305成功，133 Cancel返回
[0,1,5,4294967305]，5为PhysicalClosed；MM Source Close134/135各canonical成功，
137 ACK返回同key/AS/phase5；Finalize125跨frame稍后return，MM held Query141
仍同key/AS/phase5，144 LA Close成功，post_cleanup_restore与finish齐全。独立
entry/Snapshot因果与有限publicwire链核符，提供旧Cancel7及known Finalize提前
退出两个产品缺口的实际恢复正证；它们有限关闭。Header Close没有独立公有
事件，以原consumer必须先成功Close Header/clear outer才能进入后继held清理的
控制流约束描述，不伪称捕获了Header Close指令。

新ORDINARY-OBSERVER-TERMINAL-QUERY-01/P2只指验收器：Kernel ACK仅置位保留
terminal记录，query_retained_ordinary_creator不拒已ACK key；MM原recovery_control
及后继held请求可继续Query。旧driver219d在action3分支因acknowledged=True无
条件拒绝，正好命中141；合法samekey/AS/PhysicalClosed Query不应被当live阶段
重放。只应接纳精确terminal观察，原PhysicalClosed不可回退、当前MM/完整
Snapshot/PC+4、两Source Close、ACK及LAcleanup门均保留。不能通过改原N receipt
升级PASS，后续必须以新Python pin/原Host及新actual ordinary门验收。

SourceMove的assembler-local raw与MM Close-local raw不同是namespace事实，不是
错关或未关的证明。初版派生审计的跨namespace raw相等比较及Close.snapshot=None
解析错误单独留档并纠正，原events/receipt/盘未改。这里只确认两个MM本地
Source Close成功及原typed custody路径，不扩为底层同一物理Source、private
Init/PTE或实际退款账。完整loader/Prepared/Start/Ready、NORMAL实际caller和M1
继续开放；原L/M/N各自失败均保留。

os-review-native19-n-guest-20261015/result.json SHA256
3ee215fc9fdb044e9e9027f8ab1085c13bc1dedb11ab2cdff2a1a0575f492a1b；父核59证据、
两原outer与8实际call，parent-check.json SHA256
03e2aa3abf7687a98aef382c19aa69a426e4d69624607e5165dfe3b8b0b1932e。

## N terminal Query：静态与完整 Host53 候选门

独立旧合同报告os-review-native19-n-terminal-query-20261015/result.json SHA256
ea233aedbd4600a20000e96e4bdf0130199527be5407547cd719307f6906e4e6，9个产品引用
匹配原N startup687。后继同launch held Cancel由MM recovery_control的terminal分支
转换为held Query，identity/launch lookup不换namespace；background progress排除
acked。因此ACK后的141不是新的业务Begin，也不是绕过原key/AS校验。

候选driver SHA256 ef3b878fa4a9b5f5e26f61cbf76ae12803ff7b824665527ae8a4f997fc3ad1d3，
tests a54acf674471ebc5395db91ef270580c74da1b225aacc371d929a06b5cf5d668。只将
Query guard改为拒非法phase或acknowledged且phase!=5；前置PhysicalClosed单调、
同key/AS及其余业务门不变。父将这唯一guard恢复后，整个driver AST等旧219d；
capture/default从OBSERVER起整个后缀逐字相同。旧48方法AST未变，新增5方法，
实际总53，不能用预期49/50的未执行结果代签。静态result777e595e…单独保留为
当时尚缺实际Host工具的状态，不事后覆盖。

父新独立完整53执行原脚本、无filter，原exec_command chunk53ff7e RC0，日志
“Ran 53 tests”/OK、0skip；执行前后完整687同8843，两Python各同上述pin，
interpreter/runner及全部日志固定。host-parent/result.json SHA256
790441c46a21208faddfbb647fd1f39f049c15ca948cd7c9568d487b6f6a886c；父静态/新执行
parent-check.json SHA256 828d568a1c1abda25cc43b8cc6d4b480846619d92aa602c45fab9c194bb8bc02。
两Python不在compiled687内，不重建已通过的N21 producer/Native/资源。新独立
ordinary-source-cancel-n2采用新私有raw验完整门；旧N FAIL与新派生解释分别保留，
ORDINARY-OBSERVER-TERMINAL-QUERY-01在其实际终态前保持开放。

补充独立Host红反证仅在隔离目录复制旧219d checker与新a54完整测试，不触碰N2
活动输入；原53方法一次执行childRC1，2failures/2errors，旧48方法全过。两合法
postACK Query子例被旧guard拒绝，两复合负例被同一前置Query抢先阻断，其余新
负控通过；不是导入失败或零方法。wrapper RC0只表示预期语义反证成立，不冒充
child绿。两Python前后稳定、解释器/完整日志保留；host-red/result.json SHA256
8aad4b2a768d6c2c6553cd5afa690df929030f9915462fdd0bf18489cd634f7c。未重复green
或Guest，也不称这是历史M/N原Host重跑。新checker53全绿与原N actual71红分别
证明局部合同差异，新N2 actual门仍单独验。

## N2 fresh actual：终态 Query checker 有限验收

原exec-4e41cd14-4cf2-4f1f-acba-3ed0bafb032a RC0/336793ms，inner
335.619190606998秒，71events/50calls，GDB0/QEMU0、非timeout、inputs_stable，
verdict_error=null且result=PASS。使用同N generation21 producer，新输出
ordinary-source-cancel-n2与独立raw；本轮只重跑普通门，不冒称再次strict或
producer/Native/资源。原N strict21自身PASS仍单独保留。

fresh actual driver1908431/QEMU1908490/GDB1908491各实见运行，三PID均退出且
原outer终态后才读停止盘；先stat N2 device46/inode7541536，与原N ordinary
7531663/seed7530235不共享。原78watch全等，compiled687在启动/终态/live均同
8843，driver ef3b/tests a54匹配完整原Host53与父新53执行pin；生成capture仍
0984fcc8…与原N相同。Source/Native/停止盘slot均gen21，停止raw SHA256
f2d86d05a16094eea82693f46f20d8ad827e88a02d981584f5172f7d45ada3c7，不复制盘。

实际同key1/AS4294967305：Begin129/action6 131成功，Cancel133为PhysicalClosed5，
两MM Source Close134/135 canonical成功、ACK137同phase5、141仍同key/AS终态
Query，144 LA Close与cleanup/finish齐。独立entry/Snapshot因果和全部mandatory
publicwire门通过，不靠仅transport0或事后排序重写日志签业务成功。原N失败
receipt/events/review结果前后hash不变；N71原FAIL与fresh N2新PASS分别成立。

据此有限关闭ORDINARY-OBSERVER-TERMINAL-QUERY-01。原main完整Host53的
exec-3c61fc4e…RC0/1028ms也已随后从原工具缓存补齐，父新53作为单独独立执行
保留，不把先前静态报告缺原Host工具的状态改成事前已知。源码修法仅Query
guard，旧48方法与capture/default保持，不放宽postACK重复ACK/Close或终态回退。

os-review-native19-n-guest-query-20261015/result.json SHA256
aaa276ab6652cc0bd90627ce76f22445e3e4059e1e8ccd5a7d5bae3b99c81226，父核41证据、
原outer及8实际calls，parent-check.json SHA256
ccead1b4fabea70a0130f88f9a5eabc6b385169f7780f9a76f179a31e00778a7。
本次只签有限mapped ordinary publicwire；私有Source物理同一性、Init/PTE/退款账、
完整loader/Prepared/Start/Ready、NORMAL实际caller、3a/F1/F2/M1仍按各自父门开放。

## primary 当前代码与冻结 N 验收分开

合回后的独立检查观测primary已为688项：bin/memory-manager.rs、mm_ordinary_input.rs、
mm_registry_ordinary.rs对冻结N变化，新增mm_registry_ordinary_layout.rs，无删除。
同一核验期间hash由98c10be8…变为d077bf7c…，路径集合相同，不能称before/after
稳定或当前primary精确等N687。observer两Python仍为ef3b/a54。只读报告
os-review-native19-n-integration-20261015/result.json SHA256
44ffb59ae38cbc1674fce87f3f541c50566f6853527f960de26e50a27238f43a保留两次原观察
及historical promotion metadata；未拿未来live N改写已验基线，没有修复/reset。
这不是对后续代码归属或合回错误的判定。N2通过只属于冻结N8843与其实际产物，
full-loader新代码须按新范围独立审查/测试，不能套用本轮绿；完整M1仍开放。

## N2 对两项旧阻断的有限收束

BULK-PROVIDER-01只关闭原批准SYSTEM assembler third-window不接纳。冻结N687的
三gate源沿用M，assembler必须先取得typed BulkBufferWindow（key3、精确8192B/
GVA/Buffer），才提交Header；MM phase2..5沿actual receive/source binding要求同
key3/MM/owner/AS/epoch/publication。N2完整七phase、Record已知拒绝后原重试、
MM Building/action6与最终清理提供必要后继控制流正证，不能简化为Start0。保留
G/H确定静态拒绝但未证明到达、I分版Host与doubles边界，不签wrong-profile实际
admission或failed-Reply零effect、私有Source物理同一性/完整loader。

Snapshot P2只关闭userVA观测的机械缺口。原N2 capture0984在同frame/request的
实际uaccess entry/success后读取kernel output，再绑定exact Snapshot成功reply。
原events有48唯一Snapshot，64B×35、96B×2、136B×10、232B×1，均exact byteCount/
Buffer/status0/PC+4；没有回到raw userVA读取、写CSR或改产品权限。原F MemoryError、
库预检/过早opcode失败以及F/G/H超时均保留，不追认旧CSR/PTE或timeout根因。
新自身53 Host与N2实际完整门通过，故该观察器缺口有限关闭；私有物理账与完整
ordinary loader/3a/F1/F2/M1继续按父任务验收。

两项范围独立复核报告os-review-native19-n-closure-scope-20261015/result.json SHA256
96c95d4377be5644382fdb39a8943dc7d1fe8b66d74d4abd5be77b215d8befbf；11冻结源匹配
N8843、三gate沿M，限定上述正路径与观察机械门，不触碰primary后续688代码。

## 完整 checked geometry：原 Host 门与容量错误分类

冻结 primary688/d2fc1d2ec67f04cfd7468f71b1103fba55cfe79e64b641265290ede80264f194，
相对 N687 为3改1新增。独立 before/copy/after 稳定，复用 N684 及四份新源；父逐项
核688份冻结文件全符，未将后继689项 cache/owner WIP 混入本片。完整projection由
原checker直接move进入同一MM operation，全部code/publication Source核读在Begin前；
所有member LOAD、file/zero/RELRO/relocation边界生成窗口，最终readonly均为
SealedOutput，RW实际内容为PrivateImage，其余ZeroedPrivate。gaps不产生窗口，
placement保留整member extent；一次plan.place与同registry Stack guards核整组。
15image+Stack的16槽对应现有kernel ceiling；unknown保原key/metadata/Source并转
原Cancel，不重复Begin，未观察到新的几何或custody缺陷。

原exec-79113f7e-f8a1-4626-bd05-7103f502206c RC0/31421ms完成services451/0/0、
实际MM RV64 check及sort verifier11；688 source前后同d2fc。原N449测试名均保留。
新两方法覆盖真实两member/7windows、两RELRO、readonly与RW relocation实际值、
完整projection与整组+Stack不重叠，以及unknown Begin后原metadata/no-reBegin。
16窗口边界与实际ZeroedPrivate输入未覆盖，未据此声称测试全覆盖。sort Python独立
pinned且不在compiled688，11项unit不代签新Native callgraph/stack/资源；原执行未
留compiler/testELF历史before/after pair，不事后补签。本片没有image backing/PTE、
Prepared/Start/Ready或新Guest验收，N/N2结果仍只属于原N冻结产物。

新增ORDINARY-LAYOUT-CAPACITY-01/P2：layout::prepare在窗口不足或try_reserve失败
明确返回Error::Capacity，actual Finalize:1884却将所有!cancel_requested错误统一
映射InvalidRequest。合法checked输入的资源不足因此被伪报格式错误；同一bin:1842
的check_inputs及原lib::mm_runtime_layout_failure_status均保留CapacityExceeded。
问题仅指错误分类，不将16槽本身立项，不声称已执行OOM/超窗Guest或存在泄漏。
应保留CapacityExceeded，同时保持Begin前不创建、Begin后unknown原Cancel。coding
已确认并在修；本项待新源码接点与有限验证后关闭，完整loader父项保持开放。

静态result.json SHA256 1571cee7565b88763d1243eb6ad6f9c5268a5fde32a45cdfe822da4a77ce2224；
父688文件及原错误分支复核parent-original-capacity-review.json SHA256
ff4c5f0f3e51ae50ffb2f86f440648c850f8ace915678daee2abc8860617c79d，均位于
os-review-full-checked-layout-20261015。后继 cache 抽取及 OrdinaryOutput 另片审查。

原门独立host/result.json SHA256 1913c85b99291acf9e9360cea8676e1e6ea2a4c7c56d309c992b3ca4869cfdab；
lifecycle/result.json SHA256 cc353003453f1c301f215818687bc7fa7239ff19d126289d25b8dbadcfd4ecd8。
父另核host25+lifecycle13证据、原outer及451/11实际清单；parent-reports-check.json
SHA256 6cccc6383848149b6cc6d9e3fa03dc6a68cf478ea9679d6ec281218aa525d59c。
后继窄修复bin为87971B/fc43d1eb2c290add0f6b5ccbd5f0bfa0ec32724ea1a43e5d6f9fdcc0e858c6cf，
相对原d2fc只新增Capacity→CapacityExceeded的Begin前分支；原generic及取消路径保持。
此处只记录静态候选，不以原451或当前文件hash代签新执行。

另对冻结689/08755 cache抽取作原Source等价复核：14/14 lexical归一匹配，原15个
测试仅消去.cache字段路径后全文逐字相同。Provision/Write/Seal/Close顺序、Source
publication refs/reservation及backing helpers保持；Closing+refs仍WouldBlock、其他
非法phase仍WrongState、PhysicallyClosed幂等。新content.validate提前只可能改变
非法内部Creation的错误优先级，原入口先验证且slot.creation不可变，原可达有效
Source路径等价；该结论不覆盖未来任意CacheSpec/OrdinaryOutput。无新执行或预算
结论，报告static/cache-extraction/result.json SHA256
ec6b5980f93e08a6cf6734c68670fdc550890a151258dcb4a45ce2e0f7d83c9d。

## 容量分类有限修复与 readonly output 内部机制

ORDINARY-LAYOUT-CAPACITY-01现有限关闭：父对87971B/fc43的actual bin逐字去掉新增
两行后等于原688/377b，仅在!cancel_requested时将Error::Capacity映射为既有
CapacityExceeded；原generic错误和Begin后unknown原Cancel分支逐字未变，无新增
状态、owner或资源预算。parent-capacity-candidate-check.json SHA256
eca25a12661551b9e855a5d703d12966617f3eddd7ee83d9aa9f82f478f1c46a。
原exec-9d182745-950d-4a5c-9fe1-491dae34903b RC0，实际nightly2026-07-20对scriptos-mm
RV64 bin check通过；这证明编译接点，不冒称执行了OOM/超窗错误回复。正确原
RUSTUP_HOME/CARGO_HOME下exec-9f27a42e…RC0/sort11 OK；先前默认1.88 sysroot的
11项1fail/2error保留，外shell最终RC0曾被后继命令覆盖，不能当该次unit成功。
这些新阶段未留完整source/tool/testELF历史before-after pair，后继690观察不追填。
本项只关闭明确错误分类，不关闭16窗口/ZeroedPrivate/实际资源或full-loader父门。

原Source共享backend focused15由exec-6c080b2a…RC0通过，Output专用3项由
exec-691ec777…RC0通过，均formal-m1，RUST_MIN_STACK=33554432、原test-threads1。
原output-entry中间编译exec-726d4447…RC101/五E0624保留，后继实现与新3方法才绿。
静态owner snapshot1报告SHA256 35cb9993e15c7e1d807356f60ebf10f1f79dcee5589dab91782756f1cac2755d。
同一SealedObjects表增加独立Output variant并复用CacheObject，无Source handle、
Package keeper或第二表；原sharedVacant容量、同bootgen object/mapping/opid双向冲突、
exact replay与关闭拒复活、variant/generation getter、PhysicalClosed后retire及旧代
拒绝符合内部合同。输出即使physically closed，在retire前仍阻挡generation完成。

父另冻snapshot3：原688+两新cache/output的690个known路径before/copy/after相同，
仅复制7delta、复用683，不称原阶段执行pin或完整新producer。objects wrappers只是
c4条件下转发原owner，三个新测试从真实Building lease取得owner；HS identity和
exchange为明示Host夹具。它们验unknown Write只重放原bytes、hash未全不发Seal、
Sealunknown原request重试、Release/两ACKunknown保journal、retire后才复用generation，
及Source API/keeper/MM Source-death scan不能误认Output。Source-death不选择Output
不等于Output死亡回收已交付，后者仍需creator joint。snapshot2/3另加actual-target
payload size断言，不能由此签新Native/BSS/运行成本。新full-loader各接点继续独立验。

本次只有限接受未attached cache的内部机制；current creator/namespace实际admission、
原RP同槽Live桥、D130与HS Close联合回收、private Init/InitAck、whole-view/PTE原子
publish、MM wire及Prepared/Start/Ready均尚待交付；不是将这些已知债务重报新P2。
新阶段的完整Host、Native/静态资源及实际Guest不由15+3focused或原N/N2绿代签。

owner-evidence/result.json SHA256 ddd56456c6bf2192ca7125da46449178cac2225285049515514b61eb924a41d8；
父另核其16项manifest及原outer/6日志/15与3实际名字，parent-owner-check.json SHA256
d0fd12f1fcd73e7eadda928b44752f35280509a64bb1237b717bc13256fc87ae，parent-owner-report-check.json
SHA256 27a3826c05fac0ba6ba7f1bae49ed8cf9553f49f73b48fe43fab98e49e35f5d1。
再次限定sort重试只记录内联RUSTUP_HOME/CARGO_HOME及实际11/OK；未显式记录
FORMAL_RUSTC_BIN/FORMAL_SOURCE_ROOT或选择后的compiler版本/hash，不以july20日志
文件名自证选择了该compiler。新MM bin check有显式+nightly-2026-07-20，两者分开。
后继namespace双向碰撞测试正在coding推进，另版另门，不改写本次原15/3记录。

## 690 完整 Host 与资源对照角色失配

后继namespace测试及完整Host是新阶段，不覆盖旧15/3的历史范围。原final outer
exec-ad6b556b-f369-4464-bc8c-1416842d8612 RC0/57484ms，正式formal1394/0/5、default
1151/0/4、实际Kernel lib与MM bin RV64 check、sort11全过。690文件原before/after同
cb190df2bf91a6b959b37dce8f250833b5b713a71cc895747dfe37d9d7e4ba7c，独立bank逐项
核符，仅新增第四方法的tests一文件138221B/bccfe074…ce4，其余689沿snapshot3复用。
相对N，formal只多4个通过的Output方法；全部旧方法/status/ignore reason与三项
should-panic名单保持，default集合全等。原3测试整个源文件为新文件逐字prefix。
新第四方法实测双向各六冲突：vv/rr/vr/rv opid、object、mapping.id即便epoch不同；
核reservation归还/rollback、table/HS calls/heldidentity/replay/关闭和generation终态。
合法Source+Output并存、共享容量填满/ResourceExhausted尚缺实际测试，已反馈coding；
当前仅有冻结生产array/Vacant与先预检后修改的静态支持，不立未证产品缺陷。

新原Native仅Kernel资源片：SYSTEM build后首gate因runner PATH缺rg失败，保留原件；
修runner另attempt2后，两侧原53门通过。未由此签新whole producer/Native13、MM/HS
资源或Guest。另立ORDINARY-RESOURCE-COMPARE-ROLE-01/P2（派生证据）：本地comparison
脚本第一次for role测量后new_gate停normal，第二次for role构造gate records时未重绑，
使SYSTEM也读attempt2/normal三组输出。原comparison实际new_path指向normal，summary
因此把SYSTEM bootstrap65344伪报为65200（-144）。实际SYS原result/system-stdout/
system/bootstrap均65344，NORMAL65200；原门通过不变，SYS余量仍192B，不能称下降。

原comparison/summary/script及实际分侧门输出已由review冻结保存，不覆盖原错误；
coding须用新版逐role绑定new_gate=NEW/role，从同一已固定原53门/ELF重做派生对照，
无需重编/重跑预算门。actual ELF/BSS与51runtime/restore仍独立核对；nm筛出的
Source/Slot/ObjectAuthority方法symbol代码地址/长度变化不等于Rust Source/Slot类型
内存layout已测。这个问题只影响派生角色归属，不据此判Kernel预算失败或新M1通过。

独立新Host result SHA256 55cee509a448cd2d275dd891cbddd9d84c89db093bbb46b362598c8d17d4f9ca；
namespace静态result SHA256 c4ed07bb7142484cba60d40f7c6ae36317fd11fff4d5af2eacc7c256773dd65f，
位于os-review-full-output-owner-20261015/owner-namespace。工具/testELF历史pair缺口
保留；source pair只加强本新阶段，不追填旧15/3。

父另独立核新Host24证据、690冻结文件、原outer、两份actual完整日志与原N日志逐条
解析比较，确认仅formal新增4个Output，其余method/status/ignore/panic全等；原3整个
测试文件为新文件prefix。owner-namespace/parent-host-source-check.json SHA256
b17a88cfd4d078762c7428344edb9c7beaf273f297ed5ab0c13256141f0bba31。
父按正确role重算两侧原53（12输入前后相同），SYS/NORMAL bootstrap对N均不变，
51runtime各六差（五-16B、一+32B），max241760；restore0。独立纠正对照oracle为
parent-corrected-gate-records.json SHA256 3d8ea222f8a207afacc0c5886375ec661e81c6aacb89df929f8611452684fac4。
它不替换原错误comparison或actual预算执行；待coding新版逐role映射与此核符。

## 资源对照有限关闭与后继合法并存正控

comparison-v2对每个role重新绑定原gate目录，全部106记录/路径与父独立oracle、
review自身分侧解析逐条相同；30原pins的当前hash及before/after相同。有限关闭
ORDINARY-RESOURCE-COMPARE-ROLE-01。父parent-comparison-v2-check.json SHA256
af41cf3ab6583ba810932c6fc8be7c2a16d3751e868a624086ac6f5c38dce637；resources/result.json
SHA256 9e03b2524f659d2e90da19d7b624d253155feebcc741e048f3ed5293e30a1a76。
原first outer ff20108f…RC1/30996ms为SYS build成功、rg PATH失败，未形成budget verdict；
attempt2原2194735a…RC0/13761ms复用该SYS ELF并新编NORMAL，原53+53门通过。actual
四新旧ELF及两dep-info、借用N21同schema profiles和未变HS引用均已核绑定cb190。
独立只读LLVM再解sections/frames/nm与原diagnostics逐字相同，原17-frame blake3
bootstrap路径求和为SYS65344、NORMAL65200，入口自身frame208由反汇编核实。
两BSS各30662656，delta0；每侧19组frame变化，linked symbol248组变化不等于类型
内存layout。OrdinaryOutput新方法未出现在本native frame清单中，成本不能代给未来
实际消费者；未新producer/Native13、MM/HS预算或Guest，原失败与v1错误均保留。

后继正控690/3b9cc152674d0e6c2b0530bc0a66577aba4ad388035c0f098f1e6084aed5a497
只扩第四测试，原3与双向六冲突及expect保持。原exec-f2701545…RC0实际4项Output
全过/1395filtered，独立15证据及690冻结facts核符。新正控实际覆盖两种插入顺序的
合法Source+Output占不同slot并存、同表满额后两类均ResourceExhausted、Source真实
birth返回reservation并rollback；Source先retire时Output仍阻挡generation，双retire
才complete。原cb190两Native dep-info完整内容均不消费此testfile、均包含新cache/
output生产文件，可保留原cb190资源证据，不称3b9新Native或新完整Host执行。
positive-host/result SHA256 c6608d5660412eabcc0242dc0f92d5b2d52504065b0feacd6468cc1718a1b25f；
positive-static/result SHA256 a48a63e130958f80eee51d0cf6f415fe9b9c0e4898948c898bd97aac3c6706e2。

## 分页准备前置失败的后继新 ID 重试

冻结分页WIP690/9b40911d273aa8cf1620e10e69d4ebe4ce43f87ec6f78e4d71854b2a266b8f04，
新增ORDINARY-PREPARE-RETRY-01/P2。prepare_checked_layout_with先写入Some(layout)，
随后4096B page.try_reserve_exact可失败为Capacity；attempted/cancel仍false，actual
Finalize返回CapacityExceeded且restore原operation、不commit frame。下一合法新ID的
Finalize可过frame准入与外层!cancel guard，却在prepare入口因Some拒Input，actual
变InvalidRequest；Query仍原key/Checked，不会清metadata。相同request ID已知失败
原本就按既有last_frame_accepted=false规则StaleRequest，修正初报的宽泛“同请求重试”
表述，不将该旧行为当新回归。当前assembler helper对known Failed会Cancel，未证明
其运行回归；共享wire/SDK未强制所有后续帧只能Cancel，故服务层next-ID重试仍受损。

应先在local完成scratch与layout全部fallible预留，再一次提交checked_layout，随后
Begin；这样前置失败可重试，Begin unknown仍保留完整metadata并同key取消，无需
新的allocator/owner/state字段。后继4c3f修法与原9b409分开审，未执行OOM注入、未
断言泄漏或当前实际Guest命中。独立retry-static/result.json SHA256
51a39de43981c53e68b9dd4e6ab389ca476e0b2f47e8b5f5731e7c57df849485，位于
os-review-paged-materializer-20261015；原exact分支与合同引用保留。完整loader仍开放。

## 单页物化与准备重试的有限验收

ORDINARY-PREPARE-RETRY-01现有限关闭。最终4c3f/mm_registry_ordinary.rs为74009B/
79a2c53e7ecb25a0c44b5fb5f5a405db2f55e5c59b66f7af23b4b3549aa48a74，父将原scratch
块从metadata提交后移到之前，仅改顺序与说明，其他guards/数据/Begin后取消全部字节
不变。page预留失败或之后layout::prepare失败均未赋值checked_layout，后继新ID可再
准备；actual Begin unknown仍留同operation完整metadata。没有新增allocator/state/owner。
parent-retry-candidate-check.json SHA256 540acbdc833dd2388e3f5adf78eda57687a6990fa467c553fd167e585a6666dd。

原host-cross exec-46603544-d6de-404c-88b7-69706b414649 RC0/31351ms，source690前后
同e879edc0ce1141b4aba4e23afee4ffab2378ba0609b117470bf193b39d88fa71：services451/0/0、
packaging的native_code_closure_corpus为7pass/1旧ignore、native_load为6pass，实际MM
RV64 check均过。没有单独package-native-core unit/doctest执行，不把integration称
完整core测试。修顺序后原final exec-403febaa-a8f5-4208-b3fd-e2ee603a7dc3 RC0/4124ms，
source690前后同4c3f11a1ef4bf3b6323bd462da362367f316911b8c7c46328846f78562c606c0，
只验受影响的原ordinary17/0、MM RV64、sort11；不把17称新451全suite。相对9b409，
e879仅追加corpus oracle；e879→4c3f仅scratch顺序。Python verifier c21d31b7…前后同，
只更新四source pin与说明，原sort类型/递归/预算不变，11项unit不代签新Native预算。

原17内两方法实际覆盖两member的9个LOAD页、2RELRO；每页与whole-member输出逐字
比较，6个SealedOutput窗口共8readonly页按原domain/窗口长度/最终全部页hash对照，
private window无输出hash。6类invalid page保持输出0xA5未写，unknown Begin保持原key/
metadata/allNone hash/no-reBegin；既有corpus名字、属性及ignore保持。纯零RW/readonly
整页、整页LOAD gap、专用page-edge relocation与OOM没有新专夹具，不签全覆盖。

静态核原recipe<=4096 sortedunique/8align relocation，binding保序支持每页两次二分、
仅处理本页写；place一次核整closure的geometry及target+value，页输出不重复provider
解析/placement。新page算法为每页O(logR+Rpage+S)，S原上限256；整组place
O(M²+ΣR)，原geometry boundary sweep仍O(B×R)，不泛称全部线性。MM生产只保一个
fallible4KiB scratch，不分配whole image，whole Vec只用于cfg(test) oracle；hash是新
最终输出事实，既有input projection/hash不变。4096总页（含Stack）的拒绝依据原RP
物理槽上限，不是放宽准入/可用页承诺。仅接受实际MM SV39与原Source界内的实现；
generic高64位加法中间溢出曾反馈简单括号建议，后继改动另版，未称本OS实际可达。

page-static/result SHA256 b50d77b3b04f5a59e769ab5372b6223193b027ce8f3b51975ff10a1b2cac0898；
host/result SHA256 246155c6dc5327d9b361eb38809535302d795bb5745aeea7b778aea55735ea0d；父两
outer/source/日志复核parent-paged-actual-check.json SHA256
cc5f2b66f3b2d0e262baaf9c800ea69bb543bab042a608672c89fe4661b64ee4，位于
os-review-paged-materializer-20261015。工具与测试ELF历史pair缺口保留，未新Native资源/
producer、actual Output Seal/Live桥/private Init/PTE/Prepared/Start/Guest或完整M1。
后继kernel owner joint已为691项独立WIP，不能继承本690/4c3f或cb190的绿，另片审。

补充cb190实际局部成本：每侧commit_factory_birth frame2912→4432（+1520）；旧
SealedObjects::drive1488变为wrapper144并新增CacheObject::drive1600，不能只用wrapper
下降量称改进或零成本。invocation_grant_digest同名frame2208→2176（-32），不抹去
M对L曾+32的历史。原runtime联合门max仍+32且通过，数值按实际role/ELF描述。

父最终另核resources27、positive-host15、paged-host31共73项manifest，六份静态/执行
result及原N两完整日志hash匹配。parent-final-evidence-check.json SHA256
690ea910b177585461619f5b31f38424431a3401a8ac53ef713b88c9c040ad5f，位于
os-review-paged-materializer-20261015；role纠正与prepare重试两P2仅按上述范围关闭。

## 原 retained creator Output 联合接线的有限复核

先冻结691/8529 WIP，不把它当执行版本；最终独立冻结691/
71527df317580eab28d4957210a81aa3b4755e613b25e32fa953d5c3fee4de99，复用旧bank，
只复制相对WIP变化的四文件。Host与资源各自before/after四份source清单逐字同，
父另逐份核当前691文件。原lease只留16个canonical Output ID/scope，完整请求/hash/
cache状态仍由原SealedObjects owner保留；Source、Output及anonymous/Stack共用原MM
namespace。单一typed pending_cache保留原Source NoOwner事实，unknown Prepare阻止
新namespace准入；exact replay在pending gate前核完整原owner/body，未增第二请求账本。

最终版另在原lease保留单调closing意图；同lease Output/Stack的recheck先拒新创建，
不能因AS仍Building或原Output已retire而重生。Source不读取该lease.closing，只受
共享unknown-Prepare屏障影响，不扩大取消范围。Query仍观察AS实际进度；当前MM
cancel_requested的恢复与fair loop继续发送原Cancel，不把Query的Building当新准入。
机械next/Close/retire和Stack abort沿原custody恢复，无需新的creating LA。显式Cancel、
到期/死亡Query和MM-death已共用实际runtime取消driver；每轮最多原16项Output，
未知Close保同ID，原cache两事务真实终态及HS ACK后才能retire、清lease slot，再
继续AS关闭。Output未清时AS cancel/physical closure、creator ACK及MM退休均受阻。

三新Host方法有限覆盖exact namespace/replay、未发送关闭、Prepare/Release/双ACK
未知边界及Source NoOwner跨Output settle/retirement保持；没有覆盖所有故障排列。
旧四Output方法及合法并存/共享容量正控仍执行。旧Stack的一处Cancel后继续prepare
成功断言改为WrongState，原前像另存，pending完整请求和零PTE断言保持；不能声称
所有旧测试正文逐字未变。当前测试在backend直接Provision/Write/Seal以验证旧请求
恢复，不是取消后新creating授权，也不等于实际Native创建/安装driver已执行。

实际Host outer exec-32a3ae59-e8d0-48c8-847c-9e07f93c54bf RC0/44553ms，最终源
formal1397/0/5、default1151/0/4、Kernel与actual MM RV64、closure corpus7/0/1旧ignore、
native_load6/0/0和sort11均过。保留先前两次RC101编译失败及旧Stack期望变更前像；
未观察到该Stack断言实际执行失败，不把前像当FAIL运行，也不追绑最终清单。
本段同时校正此前分页段两个corpus的名字/数量归属反写；原日志及独立host/result
一直是closure corpus7、native_load6，总数13和原ignored结论不变。工具/Host test ELF
历史前后指纹缺口不补填，sort Python仍在691语义清单外；另存执行后只读观测，
不据此追溯赋予原运行Python/test driver源码身份或同时before/after指纹。

新资源实际outer是exec-b24e090a-dea8-48e1-8027-ff42b1ab3a06 RC0/33598ms，后继
exec-c7cf0f0e为文档命令，不能当资源运行。691自身fresh编译两Kernel且各原53门RC0，
710验证输入自身前后稳定；明确借用N21已批准profiles与未变HS reference，无新whole
producer/Native13、MM/HS资源或Guest。父按三代/正确role逐条重算106记录：SYSTEM/
NORMAL bootstrap65344/65200，原余量192/336；每侧runtime max241792/507904，
余266112，对cb190仅generation-exit root总深度+32、对N +64，该root自身frame仍32。
BSS各30670848，对N/cb190各+8192；承认原lease接线的实际成本，不从nm方法符号
推断Rust对象内存布局。restore-prefix栈仍0不代表完整normalized反汇编逐字相同；
原门未放宽。未发射的creating prepare方法没有可借签的Native frame成本，未来实际
消费者仍须复验。

当前仅未安装cache Output，先Close再AS关闭的路径不得代用未来Live的D130顺序。
生产creating callsite及效果前后current grant复验、Live Closing→detach→release、
private Init/PTE、公开wire/Prepared/Move/Start及真实Guest仍开放。已实现范围暂未
发现新的确定P2；不把组件接线或Host内部调用升级为完整ordinary loader/M1完成。
父parent-source-role-check.json为8265B/SHA256
df42a304047bf227c5b758052d8dac9a929f300f2413213bfdd213baa276a797，位于
target/evidence/os-review-ordinary-output-joint-20261015，原20证据与691文件核符。

同目录final-static/result.json为13643B/SHA256
3ac5c729a25034a250bc70708578de0f977a21e99a315c7e6e55a8f50a70a2f8，完整filemap691项
的identity覆盖不等于691文件语义审查；实际审四文件增量及15份原冻结语义引用。
resources/result.json为11233B/SHA256
7eeefe23276595155791bd5bac178580e788abbc2b499039dbe1aaa33548f58b，原23项小证据
manifest与实际ELF/dep/原门分别绑定，124份本源dependency加正确role的N21 profile。
710只保证原枚举输入，不声称整个工具传递闭包；原新ELF post-build hash不伪补历史
post-gate pair。后继D130源码已另片推进，不覆盖本691/71527冻结事实。

host/result.json SHA256为23badf5b84d782e0ef39929023253127cfef9d627a91f805d335637d9340e166；
原outer/六日志/完整名单与新三实际断言有限接受。父再独立解析N/cb190与最终两份
完整日志，全部旧name/status/ignored原因/panic标签相同；formal仅对cb190新增三项，
default全等。父另重哈希最终691 frozen refs、resources23项manifest与host22原/副本
pairs，parent-final-evidence-check.json为7094B/SHA256
d4824ad37f52137a7a5d4bfc2ac37bc2fb3c0051ebb697f35a9fcca164fc993c。
这些identity核验不扩大组件的实际运行或全部故障排列覆盖范围。

最后另核Host完整37项manifest及上述六份result hash，parent-all-manifest-check.json
2399B/SHA256 f6f652914d8544702d307e6aa7b119ef46a8e652d075d5c1d4575a48b25afab5；
首个父解析器因误假设manifest wrapper失败，按实际relative-path平面表解析后全符，
原hash/证据未改，解析失败与修正范围在该收据中保留。

## 原槽 Output 与 D130 的中间片复核

后继另冻结WIP1共692项/e9e77cb5a487cfb9e910e1b82cb1bb1426bebf34fff2b0b94240fa5cd1231224，
before/copy/after稳定，相对71527为10项增改（含新增fault_ordinary_output.rs）、682项
旧bank复用，无删除。这里只是中间源码审查；692是身份覆盖，不是全文件语义审查，
更不继承691的Host/资源绿。实际Creating/MM consumer、Output attachment/PTE与D130
回收闭环仍未形成，后继live修改不回填本快照。

已实现promotion从真实Sealed owner借用证明与原creator target核对，在原RP slot中
把原CacheBacked改为Live，保持原generation/resolved GPA/lease/content。distinct Output
origin将原ID、generation、lease/request commitment纳入detach摘要；不增加页副本、
RP池或第二请求账本。泛resident handle、generic install、Bulk/DMA及legacy scrub均拒
该origin，所以ReadBorrowed/VerifiedImmutable不能被描述成readonly/execute PTE已发布。
本快照target与promotion均无调用点，special install/完整view/PTE链继续开放。

原位返回cache采用两次有界扫描：全部匹配页先核原请求/owner，且Idle、无attachment/
DMA/Bulk，才统一保持slot/gen/GPA退回CacheBacked。attached页只返回WouldBlock，
不冒充detach。现生产取消仍沿71527先Close Output再关闭AS，不能推进attached Output；
这是本片正在补的已知接点，不将未完成交付重复登记为新P2。真正链仍须先Closing
禁止新增proof，关闭未完成install tokens，撤本AS PTE/attachment/TLB后再关闭本地
execution borrows，沿原Cache Release/原D130计数核平，再HS ACK/retire；不能把
“先关借用”解释成PTE仍可达时已释放该execution borrow/backing。

Sealed/Released proof字段私有且借用原对象creation；Released只认Closing和实际原cache
custody=Released。close(false)只推进原Release/Abort已知，停在cache ACK之前，不关闭
virtual或形成PhysicalClosed；旧Source/default仍走close(true)。新增共同ACK预检要求
原request全部页均CacheClosed，再沿原reservation digest收receipt；unknown不跳过旧
请求/阶段。它是未来D130核平的必要门，不是“核平已经完成”的证明。旧Provision/
Write/Seal正文及原Source引用门保持，实际跨层效果仍需最终版本回归。

原163085B creator测试为新文件逐字prefix，仅追加5975B未promotion单页Release proof：
未知Release不能取released证明，已知terminal-only重放无ACK/virtual调用，unknown ACK
保同原RP digest/ID，完整双ACK后仍需显式retire才放行AS终态。尚无same-slot promotion、
多页全预检、真实PTE/detach和D130 count/ACK未知交错的新联合执行，已向coding列明。

当前主turn原exec-03bd1833…RC0/16429ms实际Source15/0/0，另exec-ba902b1c…RC0/21088ms
实际Release proof1/0/0；两call也含rustfmt，未留原source/tool/testELF前后pair，不据
计数推断它们执行e9e77。原Source轮与追加test轮保留各自阶段；不以新源反填旧运行。
未观察到仍运行的明确build/test outer/PID/session，不把聊天active当验证等待句柄。

已实现范围未确认新可达缺陷。cache-static/result.json 10534B/SHA256
fb2c9a3058d357cf63b476b33e8aaaf1e86c30a7a1bc3720cba2ef62453e3143；rp-static/result.json
2389B/SHA256 a6d4a7dea63e9d83f8b4a009d13e50b6396a322248b636be562ba8bf3c0430f3，位于
target/evidence/os-review-ordinary-output-d130-20261015。原RP/Detach联合体的BSS/frame/
runtime成本尚未测，不能沿用691的+8192或由字段大小推算；完整Live/D130/loader/
Prepared/Move/Start/Guest/M1仍开放，最终版本另冻另审。

diff-tests/result.json SHA256 fd5b18dedc46ff3f3dc584e2c323366843fd7da798101a207a3bfd4794031d17
补核旧test正文/ignore/panic、Output专用拒绝分支与缺例，11项证据manifest通过。父另
重核全部692 frozen refs、原creator163085B prefix/5975B append、三份result已报hash、
RP8与diff11共19证据，以及原两focused外层终态/实际15与1条ok。父收据
parent-evidence-check.json为4420B/SHA256
b18d09d5d525f4d7f8838daf5aae60eb0f4a9141a6effe5a3761dd5c57af6c7f，位于本D130审查目录。
外层RC0包含格式化后Cargo，不能单独证明前一formatter的RC；未补工具或ELF历史pair。

## WIP2 类型化 D130 进度与请求摘要工程项

另冻结WIP2共692项/6df254a162e25e918e23bd5889243fd796764e047eb079d8cbf97431198ddbd1，
before/copy/after稳定；对WIP1为7文件增量、685 frozen refs复用，无删除。新增类型化
Released proof与exact Detached页相核，两边只读预检都成功后，连续不可失败提交RP
CacheClosed及原D130 cursor/count/digest；不增第二回收游标。原slot/gen保留到实际ACK，
严格原key与next page拒乱序/重复。原generic D130/Stack release复用同一新planner，
原检查/计数/摘要经receipt两个scalar投影逐字核相同；只读计算提前可改变畸形/溢出
输入首错顺序，均在首mutation之前。原非Output摘要前像不变，Output原来源commitment
加入原包含GPA/scope/page的观察与detach摘要。target现在借用原lease/lifecycle，避免
持有该Rust借用期间创建、取消或改动原owner。实际effect/gate仍由后继生产joint核验。

新增两页test保留WIP1全文prefix，实际核不同原RP/GPA、unknown Seal不发布Live、错
target拒绝、same slot/gen/GPA promotion及exact replay、legacy install/scrub拒绝、
unattached原Release/ACK未知与retire。没有busy后页失败全预检回退或真实PTE/detach/
typed D130 closure断言。原exec-5e83bb25…和exec-7c03e275…两轮focused均5pass，仍只是
原三项+Release1+两页promotion1；日志名typed-closure-first不改变实际名单。原source/
tool/testELF pair未录，不能追绑6df。exec-4726d432仅rg/sed源码检查，不是编译或测试。
新增typed closure仅定义；原outputs_complete门和先Close再detach的runtime尚未修改，
因此不能声称现有canonical路径已带Output完成detach。这些明确WIP接点不重复立P2。
但共用planner已影响原generic D130/Stack，最终须包含旧完整Kernel回归，不以新5项替代。

新增ORDINARY-OUTPUT-REQUEST-HASH-01（engineering，不定P2）：cache_page_for的Live/
Detached分支先origin.matches_request，再比较operation/object/workspace/pagebound。
同代每个Output RP槽都会源码层构造同一incoming WorkspaceMemoryPage::request并
message_digest；原request_inner清零/编码4096B，BLAKE3覆盖整个4096B。一次P槽scan
有K个同代Output页时为O(P+K·H4096)，K指页数，不是对象数；无关Source请求也会因
这些Output槽重复hash。仍是有界线性常数放大，未测实际运行或最终LLVM是否消除，
不声称Guest/deadline回归。应先廉价拒不匹配对象，在现有scan局部只算一次完整摘要；
reserved_cache_operation已有sent.message_digest可复用。无需新常驻状态/owner/pool/
journal、配额或大型抽象，禁止把摘要改成仅canonical前缀。已向coding发出具体修复项，
待最终窄差分、原完整摘要/身份/receipt门与旧Source/generic回归核符后再有限关闭。

WIP2三路已实现范围未确认新功能P2；缓存原账、未发送/unknown/ACK前物理身份仍保留。
cache-static-wip2/result.json为11027B/SHA256
a3086ad7d26e65beaf9624833b931b2ad6fc7a24de1d73331015a9961e36c532；rp-static-wip2/result.json
2119B/SHA256 c4f9b8c775f4a121e8c22f69bacdd2698573738252ec8dac6cf1e2a75b49fd5b；
diff-tests-wip2/result.json SHA256 e01514fc2e9e164f22c5b1ba6b1f8e11478c036249738d37e42592ed5505e115。
均位于target/evidence/os-review-ordinary-output-d130-20261015；只是冻结增量静态/有限原
focused观察，不签新Native/BSS/frame、实际PTE/D130/完整loader/Guest/M1，后继另冻。

工程项具体源码证据另存rp-static-wip2/request-hash-scan-review.json，SHA256
5b53448223b4c4ed911ae1815e95d0a7cb77c55cfbbb3fcbc5a7fb43b0e51935；未改原RP result或8项
manifest，未把源码冗余估算冒作执行测量。

父parent-wip2-evidence-check.json为12531B/SHA256
fb649a073abd0388d2878cd7d06f94a133b4db4c18fc28babaf49f7666a9b9ac：全部692 frozen refs、
169060B旧test prefix/10809B追加、三报告及工程证据hash、RP8+diff11 manifest核符；
另独立按receipt scalar/空白归一比较原planner检查/计数/摘要文本，核原两focused5
名单与outer终态。仍不是完整generic回归或WIP2实际D130验收。Oct16继续另冻新接线，
不以之后live源或测试补签6df。

## Oct16 WIP3 映射、取消联合与首轮完整 Host 失败

Oct16重新冻结WIP3共692项/
e35556e4bfa3ebac2b0dff1537c0b9830647e4a3d40a8559bc0c7a9c1bd8566b，before/copy/after
相同；对WIP2为12文件增量、680 frozen refs复用，无删除，目录wip3-20261016。
typed mapping target核原canonical record/retained view/GVA，源object/page/scope/
readonly/execute同原sealed creation相核，进入原RP install claims与VM计划；prepare
不发布PTE。新增Host两页test的计划齐备、错页证明/abort零PTE、原slot/GPA install、
detach与typed每页Release计数及ACK未知断言已有实际执行ok，但未执行自动runtime
取消callee，不签Guest/RX实际执行、完整checked-plan creating consumer或whole-image
batch。普通wire/Prepared Move/Start仍开放。

取消首个effect仍先在原lease与objects Closing禁止新proof；新增typed取消预检要求
所有原Output同owner Closing/PhysicalClosed，才绕过旧outputs_complete的detach阻挡，
内层原全AS D130预检/commit保持。完整PTE/attachment/TLB closure后，runtime按唯一AS
cursor从真Detached origin取原Output ID，Release-only，再将每页变同代CacheClosed并
核原cursor/count/digest；cursor清空后原Cache ACK/virtual终态/retire，最后AS关闭。
next/retire取原objects.creation.owner并重核identitydigest/AS/opkey，不在Detached阶段
重mint Building-only owner。unknown仍保原HS阶段/lease/ID/cursor。旧pending Stack单独
沿原unmapped abort，actual expiry/MM-death仍共用本机械callee；不据静态接线声称已
真实触发全部死亡/超时组合。

HASH-01在WIP3仅部分修复：cache helper七入口均局部一次完整commitment，已有sent
的reservation scan直接复用；Live/Detached先廉价op/object/workspace/pagebound。
promotion replay也已先page_index，不再同对象兄弟页重复hash。确切剩余是新typed
install扫描先origin.matches才page_index，同对象逐页调用仍有源码层O(M²·H4096)的
hash冗余；未测LLVM/运行时，不定P2。最初反馈把promotion也列作当前剩余过宽，已
明确更正给coding，不改写旧消息。工程项继续open，包含typed install同模式；一次
eager digest会令Source-only scan由旧K=0无此hash变为一次固定4KiB hash，成本边界
保留，不称全Output/Source路径零成本。

首个actual完整host-cross已与e355自身692 before/after逐字相同：原outer
exec-2947210f-b164-49c0-9a80-2745dfd44abd RC1/18943ms，内kernel-formal RC101，
1399pass/1fail/5ignore。失败为原fault::tests::resident_backing_origin_preserves_boot_projection_without_growing
的sizeof(ResidentBackingOrigin)<=sizeof(Option<BootResidentPageIdentity>)；新增来源
记录突破旧Host布局门，后五门未执行。新增typed mapping/D130 fixture方法本轮确有
ok，不能代签完整门绿。另登记ORDINARY-OUTPUT-ORIGIN-LAYOUT-01（engineering）：
保原FAIL，核字段必要性/有界布局与实际BSS/frame/原预算，不据Host sizeof直接判断
Native超预算；禁止仅删assert、截短完整commitment或新side owner换绿。若确需有界
增长，必须明确新约束并在自身完整Host与两Kernel原资源门核成本后才有限关闭。

后继v2源692/50035e965d88923784b1c3a9e57c46937e78183d556a79ba69c128a3818ab6af
前后稳定，仍formal1399/1/5、RC101；这次失败是原unknown_prepare_release_and_acks
方法3378，新反向Stack准入返回WrongState而旧expect为WouldBlock，不是同一布局失败。
原expect调整是否符合“有Output时不再走singleton Stack”合同须按新差分验，不能
只因改断言后绿就关闭。原outer exec-61541d54…RC1/27876ms与日志分别保留。

v3原outer exec-3675fb18-9b74-4dc7-93bd-7c40c4974082 RC1/52172ms：formal1400/0/5、
default1151/0/4、两RV64、closure corpus7/0/1ignored、native_load6/0/0、sort11六命令
实际均RC0，但before692/8fff4ae85db228205d1efc0811a0c2e914bc65f6890ad825f63f05e48d786538
变after b0759ec14189e08cadcff66a8bc6cc4d6d3be78cca5d76a0e0802cb9b8f962ee，原runner
因此正确拒绝整体通过。唯一漂移memory_control_ordinary_output.rs从13766B/c624ab2f…
变6736B/44b48288…，精确等于旧691/71527完整文件；当前已恢复13766B/c624ab2f…。
旧bank/live inode不同，仅据这些事实不能认定写入者。三个原阶段不互洗绿、不追绑
后继源；接下来必须冻结稳定版本取得自身回执。曾见cargo2202371/libtest2204041
确实存活，随后同链已退出并有上述终态，不以聊天active或最新tool completed推断。

WIP3 rp-static-wip3-20261016/result.json为4167B/SHA256
3c9adc3c91957f987275321671ffb3157db3078ce2ed910f8eb734c37d638301；静态未确认新可达
功能P2，工程两项与完整Host/新资源/Guest门仍开放。所有后继尝试单独保留身份和范围。

WIP3其余两路已收束：cache-static-wip3-20261016/result.json为13043B/SHA256
f09488cb20282309dfd6524956fb5e82e16240f2a4e7b4f00803226d1b6469ec；
diff-tests-wip3-20261016/result.json为SHA256
7df3963a247f72665bb9a1e5641424adbd4ad4e614840ff72d80fd2b66c55b27，report.md为
7266352978432c4ba776d7a9668a6906eed65a3a6991d601f1c7aed347a1ec89。
原1402方法中只有上述旧size guard实际状态变FAIL；其余名单/状态、5ignore、3panic保持，
相对691新增3方法实际ok。原D130内层4324B逐字未变，旧56个creator方法仅8处新增
objects参数，新增两页安装/D130方法14106B；两fixture新增拒绝Output arm后旧tail相同。

父独立核692冻结refs、8+33 manifest项、原D130字节、原正式日志完整方法名/状态与三个
失败边界，parent-wip3-evidence-check.json为3849B/SHA256
3429db53b4155951f2d7d2edb22d7663cea4495f688818e87eb46bdb4ee93902。
父检查前两次RC1是自身固定长度截取遗漏8空格、日志原断言带core::mem及换行的文本
匹配错误，修正后RC0；两次诊断另存，不是产品新FAIL。没有重跑产品门或补填历史工具/
ELF hash。后继v4已另冻，不能更改本WIP3失败结论。

## Oct16 稳定 WIP4 的完整 Host 与两 Kernel 成本

01:21:40Z另冻692/8fff4ae85db228205d1efc0811a0c2e914bc65f6890ad825f63f05e48d786538，
live before/copy/after相同；对WIP3仅5文件增量、687 refs与事实复用，无删除，目录
wip4-final-20261016。该身份恰等于v3的before，但v3因after漂移仍失败；本次只接受
独立v4自身稳定回执，不覆盖三个原失败。

HASH-01原源码模式已消除：cache_page_for使用scan调用内Option，先比operation/
workspace/object/pagebound/generation，真正匹配Output才首次构造完整4096B摘要；
原Cache三态仍直接比原request，不给Source-only新增这次hash。七个scan局部复用，
reserved_cache_operation复用原sent摘要，reserve保留旧request验证。typed install/
promotion均在loop外只算一次，并先筛页号/OutputID；原full4096域及完整32B commitment
不变，无新常驻表/owner/pool/quota。有限关闭的是重复计算源码问题，不声称LLVM、
实测延迟、Guest/deadline或未来整幅image总成本改善。

v2的Stack首错问题最终通过移动新gate修复：先做原只读namespace预检，pending仍
WouldBlock；后拒同lease仍持有Output时新建legacy singleton Stack，发生在所有
namespace/AS/RP/leaf/view/state提交之前。原Stack exact replay仍在前。相对WIP3测试
全文只插1131B/16行，零旧expect替换或删除；新控制实际核无Stack pending/state、原
OutputID/creation.owner及两页既有PTE权限/resident、HS调用数保持。它未直接快照所有
分配器高水位，也未实际调用自动runtime取消callee；零新资源依据上述静态提交顺序。

Origin四字段均有实际消费者，完整commitment保留在原RP来源中，没有另建side owner。
WIP4 fault.rs生产部分对WIP3逐字相同，明确改名并拆分测试合同：非c4保留旧Boot
no-growth guard，c4用显式<=64B上限，Boot投影断言仍在。v4 formal启c4、default=[]
两条实际均执行新同名方法ok，因此分别验证Host条件约束；不能称原方法/旧c4约束
未改，也不能称测得该类型恰为64B或由此推算RV64字段布局。自身两ELF实际成本另核。

v4原outer exec-b8b8252c-25fe-4557-988b-553b5225d380 RC0/30317ms，六命令各RC0：
formal1400/0/5、default1151/0/4、Kernel RV64、实际MM RV64、原closure7/0/1旧ignore
及native_load6/0/0、sort11。两条Host均0filtered；与完整冻结692前后pair绑定，非focused
替代回归。新两页R/!W/!X安装/D130 fixture也实际ok。旧Origin方法的显式改名/合同变化
单列，不冒称全部旧测试逐字不变。

自身资源outer exec-422bc521-aecc-46a0-9e86-b1a68e03ee3a RC0/35596ms，692源及711
验证输入前后稳定，两Kernel各原53记录通过，原预算未放宽。各BSS30769152，对691
30670848增98304B，对N30662656增106496B；是整个ELF聚合测量，不是字段布局或
“零成本”。bootstrap仍SYSTEM65344、NORMAL65200，原65536上限余192/336。
最深静态路径243856，对691+2064、对N+2128，在原507904上限余264048；增加的是
generation-exit完整路径，其自身frame旧新均32。已发射取消helper单帧2384→2672，
scan_ordinary_creator reclaim closure单帧10912→12656；不能把2064写成单函数frame增长。
restore-prefix仍0，完整normalized有地址偏移差异，不声称全文相同。生产creating/
promotion/install尚未发射的未来caller成本不由这些ELF覆盖。

父逐角色解析新/N/691共318条原记录与comparison相核，40个输入pin核符，SYS/NORMAL
没有串位；parent-wip4-role-check.json为1220B/SHA256
bfff18029fab4418ab6ff97ad5f57daed9bc6c3042a339e83cbe627391b86339。
本片只关闭HASH-01源码模式与ORIGIN-LAYOUT-01成本/约束说明义务。N21 profiles/旧HS
仍显式借用，无新producer/Native13/MM/HS预算或Guest。整幅image准备/提交、实际creating
wire、private Init、Prepared/AS Move/Start、自动死亡/expiry与多Output交错继续开放。

最终三路报告位于本D130证据目录：rp-static-wip4-final-20261016/result.json为2445B/
ef850d95b9d316d9c572c9c2e63bc6b1060bf2aed3eacd4406178a691c9c4596；
cache-static-wip4-final-20261016/result.json为8019B/
4f16d3a1d26163814b4ca170d48d70371119ebf8eb48243d15fbc980d4be2af9；
diff-resources-wip4-final-20261016/result.json为SHA256
66b5489abc26b38def83ca638a7377f7d5ecf684c768898ccd1c26500659adc5，report.md为
376ea676eb142e76f3af767f5b05a7d126072f5cee3b7e9beae55e0c01f31b77。
资源审查仅另执行已有ELF的只读section元数据核对，与原报告字节相同，没有重跑门。
Host原compiler/test-ELF前后pin仍缺，不用当前target补填；资源release ELF/tool pin另计。

父再核全692 frozen refs、7+58 manifest项、711输入覆盖692+19原额外pin、四个原outer、
两个正式source pair与Host完整roster；formal共同1404方法状态相同，显式旧失败size方法
换成新有界方法ok；default共同1154方法相同。新旧creator全文仅上述1131B插入。
parent-wip4-evidence-check.json为11253B/SHA256
b1d612fa596c7febbd43e85ee2fbf3e64a530134ea782552d6273c87a8421097，首次执行RC0。
查验身份覆盖不等于逐行语义审查692文件；新coding turn的整幅image改动不在本冻结范围。

## Oct16 整幅 image WIP1 与 Output 集合边界

01:31:50Z另冻693/4ae619aea89123159518f762f114042bebb6cadae142788ba4600954e2ca5fc5，
before/copy/after稳定，7增量/686复用8fff4，无删除；目录
target/evidence/os-review-ordinary-layout-20261016/wip1。新增layout模块将短mapping/
install/leaf token消费回原AS/RP/VM状态，跨调用不留4096页token栈数组；原16 records/
views保留，完整VM/RP集合预检后才逐页发布PTE，取消先撤未发布prefix再走原D130。
这是WIP机制与待核合同，不继承上一片v4的完整Host或资源结论。

父与独立lifecycle审查均核到ORDINARY-LAYOUT-OUTPUT-SET-01（engineering，静态状态
机缺口）。最短序列：同lease birth Output0，prepare layout保其RetainedPrepared及
views；再对空slot1调用原prepare_retained_ordinary_output。其recheck只看原identity/
closing/Building，validate_ordinary_creator_custody只核原AS identity，未冻结Output
集合，因此slot1仍可birth。此后取消先置原lease closing、close两原对象，再在
preflight_retained_output_layout逐全部outputs要求retained_mapping；slot1仍Vacant，
返回WrongState，原prefix没有撤销，canonical取消尚未进入D130。重试仍有同一不匹配；
closing也不允许补布局。即使未取消，layout exact replay亦要求新slot有旧retained
record，不能扩充补齐。此处没有声称所有人工底层恢复均不可能，只证明原自动取消
路径无法自行推进。

原Output入口204–282、recheck244–265、custody483–498与新layout的retained_mapping/
preflight/abort共同构成该反例；需在原AS retention状态上给新增Output准入建立一致
边界，并核commit后集合，保exact replay与纯namespace pending先错；也可令原abort
正确区分未入layout的新对象，但不加第二owner/journal。后继真实fixture须验证拒绝
无新增namespace/HS/owner/PTE效果及旧prefix仍可取消。已向coding发送具体序列，尚无
新Host反例执行或实际creating wire/Guest可达证据，因此不冒称已复现运行P2。

本片首focused exec-e2a8f906-15be-4527-ae7b-8ed25840ee02 RC0/17747ms，次
exec-41242081…RC0/9123ms，均仅原Output6方法通过、1399filtered，无新whole-image
方法。objects_sealed_tests仅让原TransportState.unique_operation_backing可供同crate
fixture借用，未新增方法/改旧断言；冻结creator tests仍与8fff4全文相同。三个新
prepare/layout_page/commit API只有定义，abort只有原cancel新钩子，旧6测未构造
RetainedPrepared路径，不能证明新prefix取消。stage旧source-before仍692/8fff4准备锚，
不能补签本693执行。完整新测试、原回归/资源及生产creating仍待各自实际回执。

该集合反例精确限于仍有RetainedPrepared prefix时。整组commit后原reservation已清、
mappings已发布，abort因无retained prefix直接Ok，原D130可拆旧已安装页并按旧路径
清late uninstalled对象；未证同类死锁。commit后新对象不能再扩成同一whole layout，
由output_layout_root现有mappings门拒绝；后继是否限制新增应按实际consumer合同，
不能误伤旧Stack后仅uninstalled Output的原合同。

父独立反例源段及状态序列为本layout证据目录output-set-state-review.json，18150B/
SHA256 9fd28c744be5fc70d7cd84d8f92d4f26e5e40e044eb5d67b2b7deae97695e8c2。
diff-tests-wip1/result.json为SHA256
c0335dd86c39745ca177300a338c31e3e2cc457037c21b60d2d21de88871b144，report.md为
e4329d873afb9d06501b9a3538cfc833c41163c76708b4792ed35ffa6fc926ad，11项manifest核符。
新RP mutation variant与新caller可能改变目标布局/聚合BSS及frame，不能凭字段推必增
或超预算，也不能继承上一片资源；待自身已发射路径实际门。

WIP1其余静态报告已收束：rp-vm-static-wip1/result.json为3922B/SHA256
f7f0112242e3add6945b359afcbfa3a0ff7776fc2725cb89e0404527e8136aa7，VM/RP helper范围
未确认额外可达P2，不据Result/expect外形立缺陷；原typed token被消费进原RP marker，
完整VM retained zero-PTE叶集、canonical prepared prefix页数与同AS RP marker数相核。
每叶核原view/record/GVA/pending attachment；后继resume只走目标path，不在首PTE后
重新要求whole-root零PTE。仍非整片PASS或真实路径执行。

lifecycle-static-wip1/result.json为12761B/SHA256
bfada0f1c1d5e9d7765d472a5fc5a2fe17333725bb71f59a6f426a3d25740bab；独立
output-set-static-counterexample.json为4037B/
3a73a4163fce7cc9bafd12a6c4921cedd126333ffa3577b47cb518d1c6e67a7e。
父核全693 refs、7delta/686复用、8+11manifest、旧fixture字节与两轮原focused/旧692锚、
新API全inventory和反例源段，parent-wip1-evidence-check.json为8840B/SHA256
f8ab7bdbcb1e9476257b8a5643a6b1f191f06115c84f5275bd2c9b2710431d88。
父首轮RC1仅RP manifest使用artifacts相对路径而非files/path的解析假设，修正后RC0，
没有产品/hash失败。后继修复与完整回执已另冻WIP2，不覆盖4ae缺口或补签其执行。

## Oct16 整幅 image WIP2 的集合修复与新联合夹具

01:42:53Z另冻693/3bd4769a1636d32b00f5b5b0f439f4375bd43942f33a990b71539dcedad923af，
live before/copy/after稳定，5增量/688 refs复用4ae，无删除。新增原AS纯预检遍历
mappings及reservation.record()中的OrdinaryOutput；fresh Output birth在原namespace
纯预检后、Object/namespace提交前检查，故retained prefix不能再追加。已有exact
Output replay仍在前，纯uninstalled及旧Stack-only不因kind不同被此门拦截；已提交
Output记录也明确固定集合，不把该后半边当原已证死锁。无需新phase owner/journal。

同片还修正views的顺序：namespace MappingId由birth顺序决定，不等于canonical slot；
最多16项局部view按原MappingId插排，AS records仍保canonical slot。旧prepare_initial_views
要求递增MappingId的合同保持；新fixture刻意birth[1,0]、placements[0,1]并核原view epoch，
不是把两种顺序误当相同或放宽fault view校验。该WIP问题处理已列coding实施方案表。

原creator测试全文保留，只追加17876B helper与两个test wrapper，使用真实World/
ObjectAuthority容量3、两对象各两页、原唯一HS backing namespace按真实operation分配。
slot2尚有容量时late birth在WrongState门拒绝，前后纯namespace计划的virtual/backing/
scope、原ID/creation.owner、lease/table和HS次数相同，existing exact replay仍ok。
固定两views/逐页replay不增名额，前三页准备后全四个GVA仍无PTE，incomplete commit
仍WouldBlock；LA到期拒新准备后直接调用机械detach helper，先撤原三个pending RP/
retained leaf/record/views，再进零页D130。正向支路第四页齐后四页一并commit，R/!W/!X、
原RP/GPA核符，再真实原cursor按实际RP birth顺序选Output owner/page，逐页Released
计入原D130，最后一页前不许ACK，unknown ACK保原ID/gen/request摘要，双ACK/retire后
原AS terminal及pool/table恢复。两对象分组RP次序覆盖不是任意逐页跨对象交错。

本片没有实际调用自动runtime dispatcher/MM死亡，也没有晚页真实VM/leaf容量失败
注入；out-of-order InvalidDescriptor及incomplete commit WouldBlock不能代签该分配
失败。已要求后继actual consumer联合测试覆盖prefix零PTE、晚页容量失败及可取消/
退款，不新增池或owner。实际creating wire、private Init、Prepared Move/Start仍开放。

首完整Host原exec-db464c03…RC1/40211ms，稳定693/eae2c7f94d9e0bf87abe5bb5d5a6189f1fe35025b6405eefdc30271d37ba4868，
formal1403/1/5、内RC101，其余五门未执行。失败是新增VM负例
retained_resident_leaf_walk_rejects_unretained_resumed_and_live_entries预期Corrupt，
原拓扑预检先返回LeafAttached。final仅改该精确错误码预期，仍精确拒绝，不改生产
walker、不改成is_err或放行成功。原失败与source pair保留，不当作OUTPUT-SET运行复现。

v2原exec-ec324437…RC0/46337ms，693/3bd前后稳定，六命令均RC0：formal1404/0/5、
default1151/0/4、Kernel/实际MM RV64、closure7/0/1旧ignore及native_load6/0/0、sort11。
新增四方法为两个whole-image wrapper与两个VM测试；完整旧roster/ignore/panic另核。
资源原exec-960d37d2…RC0/35831ms，693源/712验证输入稳定，两自有Kernel各原53门
通过，预算不变；BSS各30769152，对8fff4无增，最深静态路径244432（对8fff4+576），
原507904上限余263472。bootstrap仍SYSTEM65344/NORMAL65200；576为完整路径，
不能当单帧增长。新prepare/commit实际consumer尚未发射，其成本不由此片取消路径覆盖。

父独立逐role解析本693/前692/691/N共424原记录、24个原报告pin，新旧各自53名目相同，
对8fff4仅generation-exit路径+576；parent-wip2-role-check.json为31488B/SHA256
a2bdc01e815a202dab7d51dd3b9d3e6792814293c65e84ee2471be67a9e17a98。
三路报告/父核对已完成，OpenSpec集合工程项有限关闭；原4ae静态反例和eae2失败不覆盖。

最终报告位于本layout证据目录：lifecycle-static-wip2/result.json为12186B/SHA256
ed7ecac976db2b4d4c0199a0c24eb8a14ca63e0ebdc64a454235176ffe7dd2ec；
rp-vm-static-wip2/result.json为SHA256
f14794ef6ef6ec39746c81b846645262693adfa6574bcaafd336f89005242914；
host-resources-wip2/result.json为SHA256
72ab07f0ae6b1647e0a9a996d1cf95cb4f9d0e7c312b6f7a72acbbf6287f40f8，report.md为
ff5438d6afcca67e6d0413e80364581bddf5b148a602524e9164a505c0284de3。
现存failed-source VM前像与原eae2 map hash精确相同，逆改唯一expected也可重得该字节，
但其历史捕获来源未独立证明，不能仅凭目录名/mtime冒称当时冻结，更不补测试ELF。

父独立核693 frozen refs、5delta/688 reuse、8+68manifest、712输入覆盖693+19原额外
pin、四原outer、40comparison pins、两Host完整roster、原VM失败前像及唯一expected
差分。原1405formal方法/attrs/状态及1155default roster完全保持，新增四方法均ok。
creator旧195186B前缀全同，新增17876B；原page/preflight/commit/abort代码及前置注释
20165B suffix逐字相同（peer从fn起算20011B）。父首轮仅截取起点长度假设误差RC1，
旧新相等已成立，修正后RC0，不是产品失败。parent-wip2-evidence-check.json为6898B/
SHA256 a5b92172fe528f2a1dec41d50ff8deee607c8d489caf5c63c2902d8364c6078e。
Host原compiler/test-ELF前后pin仍缺；资源release ELF/712输入不能填该历史缺口。N21
profiles/旧HS仍显式借用，无新producer/Native13/MM/HS预算或Guest。完整M1目标保持开放。

## Oct16 PrivateImage WIP1 的原槽迁移与单页 intent

01:54:19Z另冻695/a9ae404ab4ba1b5d0233666b7236d068322a8492928ca28c865588de42ac1aca，
before/copy/after稳定，11增量/684 refs复用3bd，无删除；目录
target/evidence/os-review-ordinary-private-20261016/wip1。原creator的16个outputs槽改为
同一initial_backings typed enum，Output只由ordinary_output(s)投影，Private保存原
VirtualReserve/Preserve请求和原owner；没有第二组canonical槽或新配额。完成/AS
terminal门改为全部backings为空，Output路径不拿Private当Cache释放。当前混合layout/
Private取消仍明确拒绝或WouldBlock，不以这些保护分支冒充已交付的私有清理。

新PrivateImage记录按原AS生成Anonymous/Private/RW/!X、无guard的record；私有名从
原namespace分配，原Stack仍要求两侧guard。新单页状态先要求原Building owner与
无已发布mappings/PTE，原HS Preserve materialization后再由当前MM的私有RW/NX输入
范围分段UAccess拷贝。MemoryControl只留一个当前页4KiB body，补零尾部后构造完整
Init请求；exact retry在重新fill之前返回，unknown继续用原body/request，不从同VA
再次取样。Init与InitAck均须确切回执，后者之后才试图绑定OwnedInitialized。现有HS
仍拥有原Init/InitAck cursor，不复制HS operation journal。此为新wrapper的静态顺序，
不是其证据链或真实初始化执行已验收。

本冻结materialize_ordinary_private_page、initialize_ordinary_private_page、
preflight_ordinary_private_backing、bind_ordinary_private_initialized仅有新调用，
尚无对应Gateway/RP实现定义；新Private cleanup/Release/retire和实际consumer也未齐。
不因明确WIP编译/接线缺口另立运行P2，但不能签OwnedInitialized、Private HS双回执、
私有PTE或成功取消。其后补齐版须另冻，不用3bd原门背书695。扩大的typed union、
单页body及新路径可能改变目标布局/聚合BSS/frame，待自身资源测量，不能字段推必增。

新增ORDINARY-BACKING-EMPTY-ASSERT-01（engineering，测试合同）：旧late birth
fixture的outputs[2].is_none迁成ordinary_output(2).is_none，Private占同slot也返回
None，已不等价“原canonical槽为空”。应直接查initial_backings[2].is_none，一行保
旧语义，不加新helper。原Some/unwrap等其他投影仍要求真实Output binding；当前该
夹具仅创建Output，因此不据此定运行P2或冒称混合Private反例。已交coding修正。

晚页真实VM容量失败已在本695冻结版加入：两Output四页的第4页跨L0 table，先通过
原alloc_root耗尽剩余table pool并确认leaf capacity仍足，再准备该页要求实际
ResourceExhausted；保原三RP pending/retained叶、四GVA零PTE、原view/namespace/
owner/HS数不变。table仍满时直接机械detach，检查原准备路径与leaf名额退款，最后
单独释放压力root恢复总pool。新wrapper是旧helper(false,true)，旧commit/LAexpiry
两个wrapper仍原false/false与true/false支路。它没有手写故障状态或把WouldBlock当
容量失败，但截至本冻结证据核查尚无cargo/test原回执，不先写成实际通过。

三路静态报告收束，未确认额外可达P2，未将已知WIP的缺定义/接线当运行故障：
lifecycle-static-wip1/result.json为11939B/SHA256
d5934a513d4756196014751e25a66d39c45794961d1c8167b258bd01e138e48c；
private-intent-static-wip1/result.json为SHA256
0dc68cfb1618a7335b712f514004ca3325f9ba2f7631c99e86e7fe40bef75c69；
diff-tests-wip1/result.json为SHA256
4a1335c9d25937399e1c171e5690eb741a0aeb868038e82a5c8ae70d3f0e2c3e，report.md为
19ca145fd05290cda32514e4c3f6c2e8936e51f686b438a0d74d4a1309403f61。
原Output/Stack迁移归一proof为1559B/
e329ee9d64f28f5e068da58334d805e5a46fda5e2ea49b0312c1f878fd8bf63e；Boot与runtime
整文件各只有一处typed投影，Stack整文件只改complete谓词名，纯Output layout归一
全同。双向same-slot拒绝、all-backing终态门均保原custody，未签Private清理推进。

EMPTY-ASSERT-01后继已作最小源码修正：另冻单测试文件217010B/SHA256
ad2f87e376026ebfb50944afd8e999efa4ca7a1c2fd28720bab0e12d8fecf395，读/copy/after
稳定；相对a9ae该全文仅将ordinary_output(2).is_none改为initial_backings[2].is_none，
恢复统一槽空语义，没有增helper/新测试或改变其他断言。empty-assert-fix/result.json
为1143B/SHA256 6726c1513433e1c204257372cd6dd981b25c5ce0d2bdca1a2f46fa2b025c890f。
只有限关闭此测试合同源码项，不将后继文件改成a9ae原件，也不声称编译/执行通过。

父核全695 frozen refs、11delta/684 reuse、8+12manifest、Boot/runtime/Stack整文件
投影、旧free函数名序列与新增一个capacity wrapper、intent先重放再fill顺序、四个
Gateway/RP定义缺口，以及后继空槽断言的唯一替换。parent-wip1-evidence-check.json
为5266B/SHA256 d528b1232f47eb54fae17e78cdada9145a9c9858a30167771f11df1b62f95357。
父首轮是正则字符串拼接少加号的SyntaxError，修正后RC0，未执行产品编译；原诊断
另存。695身份覆盖不等于全文件语义审查；Private真正Init/InitAck/OwnedInitialized/
mixed layout/取消与新Native资源及Guest/M1均继续开放。

## Oct16 PrivateImage WIP2 的 typed 回执、私有清理与窗口准入

02:09:16Z另冻696/f8fd0aba7b5dc94be19cd0cb9362b8c4e82f2aa14ed283c35d7a369031115d27，
before/copy/after稳定，9增量/687 refs复用a9ae，无删除。新增fault_ordinary_private，
前片四个Gateway/RP定义现已补齐：materialize仅提供原Reserved页的backing，尚不
initialized；Init回执只使单intent转ACK阶段，RP bind要求typed InitReceipt的实际
action为AcknowledgePrivatePage。ACK未知保原body、页、backing与phase；只有确切
ACK回执、原Reserved ID/gen/GPA/lease预检及原bind_initialized_private_backing后，
才推进本地ordinal并清当前intent。共享HS operation/cursor仍原账，没有另造HS页journal。
单页snapshot前增加当前MM完整StartFact核对；精确retry不再读输入，换地址/长度
拒绝，原body完整4096B摘要不变。此处为新链静态核验，执行范围另按原方法回执。

新Private取消先在原lease Closing禁止新初始化，逐当前已materialize/initialized
prefix预检无attachments、DMA/Bulk或VM叶；完整预检后只把原RP置Closing。再沿原
Preserve的Observe→Abort/Release→ACK、Virtual的Observe→Abort/Release→ACK推进，
unknown保原request/phase/ID/intent。两真实终局ACK及全部原RP关闭之后才recycle、
清该slot与其单intent，不在HS未知时放回名额。runtime在AS detach之前按原16槽调用，
每槽最坏六条transaction加LocalReady，七步有界。原Output和Stack仍走其原分支；
当前Private只允许unpublished页，mixed layout/已安装Private的D130接线尚未交付。

登记ORDINARY-PRIVATE-WINDOW-OVERLAP-01（engineering，准入合同）：原a9ae
ordinary_private_record只与empty iterator比，两个不同槽可声明重叠GVA。反例必须
先把Private0从VirtualPrepare经四步到Ready，解除全局namespace pending，再给空
slot1申请base+4KiB/两页等重叠范围；不是在第一窗口unknown时绕过WouldBlock，也
不声称已发布重叠PTE或实际Guest故障。f8fd复用原validate_new_mapping_record遍历
同lease所有已保Private records，在namespace commit前精确OperationDenied；不
加区间表/owner。exact replay在前，原pending优先级保留。新fixture实际源码先使
slot0 Ready，再核重叠拒绝前后原namespace tuple/state/HS次数相同，之后合法非重叠
后继可birth；真正执行及有限关闭仍待对应回执核符。

原compile1 exec-190bfc12…RC101/13136ms仅E0308，未执行测试；compile2
exec-8b89017f…RC0/24538ms实际过滤retained_ordinary_two_output，只有原full batch、
prefix expiry及新增真实晚页table耗尽三方法3/0/0、1407filtered。由此晚页容量测试
已有一次实际PASS，但没有该次source-after/tool/test-ELF pair，不追绑本696/f8fd。
新Private两个applied-reply方法虽已进入本冻结源码，却未在这轮过滤名单中执行。
生成后继七门Host/资源runner只是脚本准备，不等于门已跑或原资源通过。

## Oct16 PrivateImage 最终增量与自身执行、资源回执

WIP2三路静态报告已齐，未确认额外可达P2。typed intent报告6f8a59cf…，lifecycle
报告0f186dc7…，test差分报告fbc9293e…；8+17份manifest及696 frozen refs由父核复核。
这些静态结论仍归f8fd，不把后继执行倒签到中间片。

02:22:06Z另冻最终696/f0c2a26511a842dfe170da107b224f9fd47879f46dd45ec018873b0024b10380，
before/copy/after与原verified-source-f0c2及三组最终source pair一致，4增量/692复用
f8fd，无删除。生产实质差分只有snapshot两处chunk上限改引shared::kernel_abi原常量，
修正RV64访问私有导入的编译错误；typed receipt、原RP bind、单intent/unknown/ACK链
主体不变。其余生产差分为格式化。测试另修fixture的已发布AS定位与正控构造，并
新增PTE权限漂移时精确InvalidUserBuffer断言，不能把全部四文件称作只有编译修复。

原完整Host首轮exec-cb50d594…RC1/45352ms，696/a45f source pair稳定：formal
1408/0/5、default1151/0/4通过，Kernel RV64因两处E0603失败，余四门未跑。
后继exec-98ceca95…RC1/35833ms的696/f0c2自身source pair稳定：原六门均RC0，
formal1408/0/5、default1151/0/4、Kernel与MM RV64检查、corpus7/0/1加native_load
6/0/0、原sort检查。第七项whole HiveBase Host编译因sbi-rt不支持该Host寄存器
报43条错误，RC101；不是测试断言失败，也不能把七门统称全绿。原失败均保留。

最终formal确实执行两个private_image_applied_lost_*、一个staging-owner及真实
第四页跨表耗尽夹具。Private fixture为真实Kernel World/Gateway与独立后端模型，
未知回复发生在模型已apply之后；其写入计数不代表实际HS写入次数。overlap断言
内嵌于两个已通过方法：先Private0四步Ready，再使空slot1重叠，精确拒绝且原名字、
state与HS调用次数不变，随后合法非重叠birth。因此OVERLAP-01有限关闭；不扩成
Private/Output/Stack全混合几何或实际creating入口验收。

另行原两模块carrier exec-97292649…RC0/3654ms，完整frame_ledger/workspace_memory
及原include tests共74/0/0，包含四个private_initialization方法。自己的696/f0c2
source pair及7项carrier inputs pair稳定。它覆盖原HS模块/ledger算法与Host数据面
夹具，既不替代whole HiveBase crate，也不证明真实SBI、IPC、硬件或Guest集成；
不能借资源715项inputs补造这次Host compiler/test-ELF历史pair。

SYSTEM与NORMAL各自新ELF通过原53项资源门，696/f0c2 source pair和715项原
verification inputs稳定，保持原N21 profiles/HS reference。同角色原件比较如下：

| 计量 | 原693 | 最终696 | 增量 |
| --- | ---: | ---: | ---: |
| 每角色BSS | 30,769,152B | 30,896,128B | 126,976B（124KiB） |
| SYSTEM bootstrap路径 | 65,344B | 65,392B | 48B |
| NORMAL bootstrap路径 | 65,200B | 65,232B | 32B |
| 最坏完整运行路径 | 244,432B | 244,784B | 352B |
| creator Begin自身frame | 3,152B | 18,512B | 15,360B |

原bootstrap预算65,536B，SYSTEM/NORMAL余144/304B；原运行图预算507,904B，
最坏路径余263,120B。generation-exit自身frame仍32B，路径增长不能写成其自身frame
增长。Begin成本据实际frame报告登记，不据符号大小推Rust对象布局或精确字段成本。
restore零帧projection仍通过，但normalized原件相对旧基线不是逐字相同，差异保留。
未发射的Private creating/init、组合安装和未来调用者仍须自身实测；本次不继承或
替代MM、HS、Native13、新producer/Guest资源或M1整体验收。

最终三路报告与父核存于target/evidence/os-review-ordinary-private-20261016，
private-intent-final、host-hs-final、lifecycle-resource-final分别记录增量、原执行与
角色资源；parent-private-final-check.json核全部f8fd/f0c2引用、manifest、原source/
inputs pair与新ELF事实。父核首次把inputs list当map的AttributeError单独保留，
修正父脚本后RC0，不是产品测试失败。Host test-ELF/compiler历史配对缺口不回填。
实际创建dispatcher、混合layout首PTE前联合seal、AS Move/StartReady及Guest仍开放。

最终增量报告1fa7456a…（6项manifest），Host/HS报告846eabb2…（51项manifest），
lifecycle/resource报告195c234c…（3项原artifact）；父核再核全部manifest与原件
RC0，原3bd formal1409/default1155的旧方法名、ignore/panic属性与状态保持，新增
四方法均actual ok。父核最终记录SHA256为2b60c6f9d6adafda52813dc8e2e717dc46b354f736dba55258f6badb5b17c8fa，字节数266919。

原资源producer工具另从已缓存原turn提取：exec-a359800a…RC0/38989ms；原comparison
exec-f4dbdd47…RC0，工具记录durationMs0。exec-74c6e68d…仅后续只读核查，不能冒充
comparison producer。独立补件resources-original-tools.json为11461B/
587a00f91ceee13ba810da473f2924df0a61601a00bfd2adad7709268be713fe，原51项manifest不改。

## Oct16 mixed WIP 的 seal 阶段与 Private D130 路由

下一轮按原owner冻结三个中间片：d5076f1d…共696项，单memcontrol Private增量/
695复用f0c2；81fc800c…共696项，对d507四增量/692复用；71dc0dd1…共696项，
对81fc五增量/691复用。三个before/copy/after均稳定，无删除，不继承f0c2的执行或
资源通过。目录target/evidence/os-review-ordinary-mixed-20261016/wip1、wip2、wip3。

新ClosePreserveReleased只能由原请求的typed Release/Released进入；proof借用原
window，保整个Preserve range与实际resident prefix区别。Detached页经原身份/owner/
attachment/请求预检后转同gen/identity、closing=true的原AnonymousReserved，尚不
增generation或退款；原reserve/materialize拒closing，原anonymous lookup仍可找到，
原终局ACK尾才finish回收。81fc尚无composite caller，不把该静态片签作全D130已通。
71dc新增caller准备原closure progress、转换原RP、再提交同AS reclaim游标；不新增
回收表或另一页游标。首PTE前联合consumer与完整混合布局仍未交付。

seal的原规则已抽纯records校验，保原boot/seal与Start的PTE核对。原seal需已提交
mappings、initial_reservations全Vacant及真实PTE一致性，不能直接在retained prefix
阶段调用。81fc的candidate曾附带ThreadPlan；71dc纠正为仅seal输入和Result<()>，
复用StartupData/Env、窗口含guards、generation/digest、pager/creator规则。Entry/SP/
TLS仍归后续InitialThreadPlan/Start，不为了提前检查给seal增加输入。新generic
candidate测试源码包含九种负例和无PTE/AS records/reservations效果断言，尚无本片
执行声明。creator测试相对f0c2仅两调用加resident参数共34B，归一后整文件逐字同，
没有新installed-Private或联合consumer夹具；原Output D130不代签新Private游标。

登记ORDINARY-PRIVATE-D130-STACK-ROUTE-01 / P2，root与独立agent从71dc原源码
分别确认：fault.rs原bind_ordinary_initial_stack_backing复用bind_initialized_private_backing，
因此合法singleton Stack也是Anonymous origin、OwnedInitialized、一条原AS attachment。
Mapped后retained_ordinary_initial_stack_pending=Some(false)，不会进入未安装Stack
abort分支；原D130 detach生成RequiresScrub、remaining=0、detached=1的原页。新
production_runtime_source.rs1127的detached_ordinary_private_identity对这页返回Some；
该helper只识别Anonymous backing，不含同lease的Private归属。新分支随后在空的
Private集合查slot，1128–1130返回StalePermit，截断原1148的Stack Release fallback。
这影响原已实现mapped Stack取消，而非等待未来mixed ingress才出现；当前为静态
可达反例，不声称实际新Guest失败。必须让Private分支同时命中原lease真实Private
identity；未命中保留原Stack路径，不能把Stale当成功或增一套origin/回收registry。
已交coding修复，需用原mapped Stack实际选择路径与新Private路径覆盖后有限关闭。

原合同审查目标记录于original-contract-review-targets.json（5168B/
155064d110f8e72f3509551c50d501de37ef8f4a9f08a4db9bdf17fdfcd84baa）：首PTE前seal、
同RP绑定、唯一D130游标、实际prefix与reservation tail、后继自身资源门五个交点。
它是原合同定位和测试目标，不是已执行测试，也未新增seal的Entry/TLS要求。

## Oct16 Private D130 路由修复与自身完整门

02:47:05Z另冻696/d04df2569e88b550169e810047144370b4d8f27bb03d5afa08bd6e053ed9a826，
对71dc四增量/692复用，无删除，before/copy/after稳定；与本轮host-cross及resource-run
自身source-before/after精确相同。唯一生产路由判别新增
ordinary_creator_private_release_slot：先用原lease Detached key校验RP，再匹配该lease
确实保有的Private identity。runtime调用同一selector；合法Stack无Private匹配返回
None，回到原Stack分支；不是把RP/key的StaleHandle/StalePermit吞为None。原Output
仍其原分支。Private commit另重查原lease的held Released owner/request/mapping，
再按原prepare-resident-closure-progress→RP closing conversion→同cursor commit。

原mapped Stack方法增加原cursor页一致与生产同selector返回None断言，随后旧
Release/legacy-scrub拒绝、双ACK及MM死亡custody断言保持。新增两个installed_private
方法使用两个已InitAck的原RP/GPA，经原record/view/VM leaf/install helper手工安装
RW/NX，再实际走原D130 cursor 2→1→0；wrong-window/wrong-page/duplicate拒绝、
Release未知前不推进游标、ACK未知保同代closing identity、终局后才回收均有断言。
分别丢已apply的Release与terminal ACK回复。其HS transport仍旧有限独立后端模型，
不是实际HS FrameLedger；原HostVM/RP/D130与模型HS证明的边界保持。它不是新联合
consumer或unsafe Runtime/IPC全路径执行，首PTE前全混合原子发布仍开放。

本轮host exec-a64da69e…RC0/50169ms，六原门均RC0：formal1411/0/5、default
1152/0/4、Kernel和MM RV64检查、corpus7/0/1及native_load6/0/0、sort原11项。
原mapped Stack、两个installed-Private与prospective_seal方法在原formal日志均actual ok；
prospective同时在default actual ok。由源码修复与同生产selector/helper实测，
ORDINARY-PRIVATE-D130-STACK-ROUTE-01有限关闭，保留71dc原反例，不补签旧source执行
或Guest故障。没有本轮HS74/whole-crate、Native13、新producer或Guest验收声明。

纯seal prospective测试首轮一处预期InvalidDescriptor不符原validator更早返回的
OperationDenied，原完整失败日志及当时lifecycle文件保留；d04仅将该新负例改为精确
OperationDenied，生产validator未放宽。早期WIP check的RC101原件同样保留。后继
prospective-v2工具exec-4ff48328…RC0/5517ms，再由本轮完整formal/default覆盖；
没有用精确断言改成is_err。未给早期失败补造完整source/compiler/test-ELF pairs。

本轮原资源producer exec-060b66dd…RC0/38728ms，comparison exec-c333cac5…RC0。
自己的696源/715 verification inputs pair稳定，两新Kernel ELF各通过原53项门。
同角色对f0c2：BSS均30,896,128B、增量0；SYSTEM bootstrap65,360B、NORMAL65,200B，
各减少32B，原65,536预算余176/336B；最坏完整运行图244,928B、增加144B，原
507,904预算余262,976B。creator Begin自身frame18,512B不变；新具体Private selector/
commit帧有实际记录，不能把substring命中的iterator closure零帧当目标函数成本。
restore零帧projection保持通过，normalized不等于旧原件。原N21预算/profile/HS参考
没有放宽；尚未发射的组合consumer候选仍没有未来调用者资源验收。

三个早期bank与独立静态报告已由父核身份校验RC0，parent-wip3-check.json为
4785B/eac9e6d43805a01a06dc58f49ff4be7de2c2c48cab1bd870b40d063e74e0fb1e。
原main工具metadata从同一已缓存turn保存为main-original-tool-metadata.json及独立
comparison补件；重定向的原日志另核，不把不存在的工具输出或Host test ELF pair补造。
最终差分与执行报告、资源报告按d04自身回执归档，未缩小完整混合loader/M1范围。

最终route修复报告523e75bf…、测试/原执行报告fb90da32…及其35项manifest、资源
报告898986ee…及5项原artifact均已父核。旧f0c2 formal1413/default1155方法总名单
和状态、ignore/panic属性保持；新增formal三/default一均actual ok。父核d04全696
冻结引用、715输入、原完整工具metadata、六门日志/requests和两ELF事实RC0，
parent-final-check.json为9943B/
9c2d8ca58d502887f1aef6eb7666de589861cfc834dd0416c89179312aea6516。
实际混合首PTE前联合consumer、PrivateImage/ZeroedPrivate/Stack统一迁移、创建wire、
AS Move/StartReady与真实Guest/M1仍需自身实现及相同原预算下的完整证据。

## Oct16 统一 retained layout 的首 PTE 前联合门

02:58:21Z冻结696/72799d4a1b8b6806ca1b537684575dd67d8aab08f8591873191ea124e832cf54，
对d04八增量/688复用；03:02:21Z后继696/e079d91be02aff3ddce59e5ca31d2a8f888fda209713098809f341f9132878bc，
对727六增量/690复用。两组before/copy/after稳定，无删除。727仍缺一个operator，
不可称其可编译或倒签后继focus。e079仅修编译/同AS owner重放等小增量与格式，
本轮自身Host/resource pairs另按e079验证。

原16个initial_backings同槽保Output及typed PrivateImage/ZeroedPrivate/Stack，kind参与
exact replay；Stack仍用原VR覆盖guards、原typed Stack record/DownwardStack，不建
第二池/页表/初始化journal。Zeroed专用路径address0、完整4096B并强制全零，原
user snapshot不能代填Zeroed。原页InitAck后才有same-RP Ready window；统一retain
锁定原AS，允许已有同AS owner、拒另一AS。取消prefix的abort保原身份和同AS归属，
之后原local-close/Released/D130/双ACK尾收尾，不以Closing重新mint页面。

统一prepare读取完整canonical backing集合，仍将views按原MappingId排序；数量、
exact records、view与generation一致。commit生产入口seal_retained_ordinary_initial_layout
必传seal，允许无seal的commit wrapper仅cfg(test)。提交前完整原VM retained叶/
RP mutation集合数、每个record页数与原owner逐项核对，再复用纯seal candidate核
StartupData/Env、窗口含guards、generation/digest及pager。所有Result、分配、transport
和clock读取都在第一张PTE之前。后半仅从原journal恢复短token、逐页commit原RP/VM，
再直接发布同creator/root/generation的InitialLayoutSealed；不另造永久install capability。
这些是Kernel机制接点，actual MM/creating wire尚未调用，不能签真实创建已接通。

新两个混合fixture调用统一prepare/layout-page/seal API：5个单页mapping分别为
RX Output、R StartupData Output、PrivateImage、ZeroedPrivate、双guard typed Stack；
逆birth/canonical顺序、3页prefix重复prepare仍0PTE、五类坏seal保持原5个prepared，
合法seal后真实VM/PTE/RP查询和原D1305→0关闭。另一方法LA过期后3页prefix通过
同mechanical abort零D130回收。HS依旧有限独立transport模型，非实际HS FrameLedger；
本混合序列没有注入unknown/丢回复，旧独立Init/ACK、Release/terminal ACK测试仍保留，
不把它们扩大成mixed unknown interleaving已测。首PTE联合consumer函数本身有机制
覆盖，完整Native loader/真实wire/AS Move/StartReady/Guest仍开放。

本轮原host producer exec-7d24bdab…RC0/32877ms，自己的e079 source pair稳定，六
原门RC0：formal1413/0/5、default1152/0/4、Kernel/MM RV64、corpus7/0/1加native_load
6/0/0、原sort11。两个mixed方法actual ok。早期compile1 exec-6723c4cc…RC101/10131ms
为syntax一错；compile2 exec-fbed75e4…RC101/9696ms为E0618一错，原日志保留。
compile3 exec-dc05a6f7…RC0/18405ms仅no-run；focus exec-467a09c1…RC0/3999ms实际
2/0/0、1416filtered，没有其完整source pair不追绑e079。旧Private fixture不完整的
Output-only placements断言由WrongState改为InvalidDescriptor，统一API现先核完整
backing数量，仍为精确拒绝；不得写旧expect逐字全同，也没有改成is_err或放行。
其余新断言增强原namespace/Output IDs、Unbound及初始化字节守恒。

原Kernel两角色本轮各53门/715输入自身pairs通过；资源producer exec-b9e30037…
RC0/31486ms，comparison exec-84ba9a42…RC0/120ms。BSS每角色30,904,320B（对d04
增加8192B）；bootstrap SYSTEM65,360/NORMAL65,200B，原预算余176/336B；最坏完整
运行图244,688B（对d04减少240B），原507,904预算余263,216B。Begin自身frame
19,280B（+768），cancel3120B不变。缺失混合prepare/seal/candidate具名stack rows
不等于零成本；未来actual创建caller需要自身原预算门。符号大小/aggregate BSS不
推Rust单字段布局，substring命中的closure不当目标函数自身frame。

容量边界另核：NoEnvironment只省可选Env，不省独立sealed StartupData；原16槽
最多容14个image窗口，再加StartupData和Stack。冻结MM CheckedImageLayout仍旧
15 image+legacy Stack1，同d04未变，实际consumer尚未交付，所以只记录接线义务，
不声称actual MM已落实14+1+1，也不把这个未交付计划重报P2或增大16槽。

登记ORDINARY-MIXED-PRIVATE-CAPACITY-01 / engineering（验证缺口，非P2）：e079
Private先prepare_private_initial_install，后reserve_resident_leaf若真实table耗尽，
必须abort_fault_install补偿。现有晚页容量负例最后一页为Output，混合两方法未触发
此新分支。请复用原mixed helper令最后Private/Stack需要新L0，原alloc_root压力真正
耗尽table池，核零PTE、prefix与同RP identity/mutation不漂移，压力池满时abort/原HS
终局ACK仍能回收，最后释放pressure roots恢复原容量。不新增registry/owner/pool、
不改预算；当前仅验证缺口，没有功能FAIL或静态反例。已交coding补实际回执。

本片三路有限报告与父核已完成：RP的727/e079报告c786d31e…/45813554…，custody
报告050278be…/b83e993a…，test报告b356ec94…/3879bf51…（6+9项manifest），
资源报告416aae91…及原artifacts。旧d04 formal1416/default1156方法总名单、ignore/
panic属性和状态保持，两个新增mixed方法actual ok；精确拒绝分类变更单独记录。
父核两组696 frozen refs、e079自身Host/resource pairs、715 inputs、两ELF和原工具
metadata/六门logs/requests均RC0；parent-e079-check.json为14353B/
0f3b3efe871ce075eba690b45678e344ae248be16b7543cfa19092c30d8aeeb2。
工程项ORDINARY-MIXED-PRIVATE-CAPACITY-01仍开放，后继补测需另按新source回执记录；
该分支尚无实际FAIL或静态反例；当前绿色门不覆盖未测分支或M1整体验收。

### 2026-10-16 创建前准备与容量补偿复核

后继696/fa87（06:16:50Z）对e079只有6项增量；新增Private容量夹具和MM元数据
准备分别复核，不能把它们视为实际creating wire已接通。原容量工程项
ORDINARY-MIXED-PRIVATE-CAPACITY-01在本片有限关闭，替代上一片“仍开放”的状态。
fixture保留4页prepared前缀，最后slot3 ZeroedPrivate需要新L0；Stack在前缀内，
不是Stack末页专项。原alloc_root真实占满VM table池，两次ResourceExhausted后
原RP install已补偿为Idle授权，同identity/backing/epoch/OwnedInitialized及0PTE/
4页prefix不漂移。压力roots保留到原取消、窗口Release/ACK和creator ACK完成，
最后释放压力恢复原池及handles。未加owner、journal、registry、pool或预算。

root独立执行该原方法，chunk6580ce RC0，1/0/0、1418filtered；自身696/528a42fd
source pair稳定，测试源与fa87精确相同，唯一增量为MM layout push可见性。独立
报告capacity-review/result.json保留旧53方法及断言、原VM/RP路径和实际回执；
HS仍是有限transport模型，不扩大成实际HS账本/Stack专项/完整Host或Guest通过。
coding先前exec-da97488a…RC0日志保留，但缺历史完整source pair，不追绑新快照。

MM现按合并后的image窗口限制14，再保独立StartupData与Stack，仍用原16槽和
原4096页上限；不是增容。完整checked projection、RELRO、member偏移和一次
plan.place保持；StartupData/Stack在同一registry内避让放置，全部成功后才发布
placed。StartupData来自同一已检查selected Action的EntryContract；固定128B v2
header的argv/env等为空，reserved为零，原decoder不变。128B payload与补零到
4096B的backing及其page hash分开，不将整页误作128B decoder输入。原Source
关闭顺序未改，actual MM bin仍是Finalize→prepare checked layout→旧Stack action6
→Cancel；新metadata getter尚未被实际统一创建入口消费。

root独立两个MM方法分别实际1/0/0、451filtered：容量14+2，以及完整projection/
RELRO/分离放置；chunk95ff3e RC0。自身696/bc8af2f3 pair稳定，相对fa87只有
两个Kernel控制文件和上述push可见性变化。证据在
target/evidence/os-review-ordinary-create-20261016/{capacity-independent,mm-focused-independent}；
两个focused MM通过不等于完整Host/RV64/原资源或actual MM/creating wire通过。
本片新准备/未来caller没有自身原53资源回执，不继承e079预算结论；原65536及
507904上限不变。AS Move/StartReady、完整ordinary loader、Guest及M1继续开放。

06:24:21Z另冻696/825a5d5c，对fa87为7增量/689复用，仅按在制代码复核，不签
编译或执行通过。Private/Output enum共用原唯一4096B body；Output完整intent
重试保首次字节，跨variant在fill前WouldBlock，失败不覆盖另一owner。每次Write
重核原ID/owner/residency commitment，Objects原prepare→hash→gateway Write→RP
consume均成功后才清body；错误或unknown均保留。Private原Init/ACK及匹配清除
不变；Output只在exact对象retire成功后清除，不以其他窗口或Private关闭代清。
没有新增buffer、写cursor或内容摘要账。单步Provision复用原custody/RP reservation，
每call最多一个HS effect；precheck或确定NotSent还原本次intent，unknown或执行后
复核失败保原Prepare/Commit/Reserved，原Close负责终局。未发现本静态范围确定
可达的新P2，完整wire和成本仍未验。

后继live新增单页intent测试的静态观察另存output-intent-test-review，不回绑825a：
原FakeHS明确在应用Write前失败，所以其重放/争用/取消ACK前持body断言不称为
“Write已apply后丢回复”。新增单步Provision夹具亦另片；本片未执行它们，不将
方法存在视为PASS。执行后复核失败及实际apply后丢回复已反馈coding补相应回执，
在制覆盖义务不凭人为乱序调用另立P2。配套静态报告为page-intent-review及
objects-provision-review.json，均不扩大成actual MM creating/IPC或Guest验收。

父核见同目录parent-check.json：两个冻结片的13项增量引用、4组source pairs、
三个实际focused结果及capacity报告15项manifest均核对。冻结身份只界定输入，
不代表已语义审查全部696文件。后继测试单文件另有独立报告，不继承此执行签认。

### 2026-10-16 共享页事务与执行后复核回执

06:33:50Z冻结696/d035d6a9，对825a为5增量/691复用；其中Output只加test getter，
MM layout仅改注释，Packaging改用同值shared header encoder，旧decoder/测试不变。
Objects去掉未使用first_commit tuple成员，原单步Provision状态转移未变；未另增
buffer、cursor、摘要账、owner表或预算。配套小差分和原53资源均另有有限报告，
不能把冻结身份或未发射的函数当作完整creating consumer的验证。

新one-effect方法用真实creator fixture lease/owner调用原接口，实际覆盖：先本地
reserve不发HS；precheck拒绝零HS；Prepare unknown同request重放；Virtual Prepare/
Commit及Materialize已返回后第二次recheck失败，原intent/Reserved保留，后继仍重发
同action/id，最终才推进并完成原Close/retire。新单页方法实际覆盖immutable body、
Output/Private双向争用、取消及Release/两个ACK不确定时不误清、exact retire后清零。
其Write仍明确是原FakeHS的fail-before-apply；不签已apply后lost reply或实际HS账本。
旧54个creator方法全文/属性保持，e079全formal/default名单、ignore及panic属性保持。

首Host exec-0f91fd25…RC1/31661ms、自身e8becb85 pair稳定：formal1415/1/5，新fixture
已确认Prepare后又错期望Prepare，实际Commit，原FAIL保留。修正只动creator测试，
生产输入不变；没有失败测试完整历史前像，不伪称逐字复原删文。后继原Host
exec-3e83e306…RC1/97607ms，自身d035 pair稳定，前8门RC0：formal1416/0/5、default
1152/0/4、两RV64、corpus7/0/1与native_load6/0/0、MM452/0/0、Startup shared6/0/0
及Packaging5/0/0。容量、页intent及postgate三个新增Kernel方法均actual ok。第9门
sort11为1FAIL/2ERROR，因startup_abi proof source pin变化拒绝；此轮不是全9门通过。

重审后原排序类型/key、递归和64/32、4096、16384等上限未放宽；14 image是收窄。
与此前已接受full-checked-layout的proof源码，仅归一化64hex fingerprint literal后
Python AST完全相同。coding独立sort重审exec-7b7ca7c7…RC0/194ms；root最终独立
chunk57c52a RC0，原11项全通过，自身product696/d035及67项compiler/core/proof/test/
完整fingerprint源before/after稳定。product696不含两个sort脚本，不能以产品pin代签
tooling；root较早只有696 pair的sort观察另保留，不追绑后补67 pair。失败sort原日志
及source drift拒绝保持，补充结果见intent-20261016/sort-input-complete。

原资源v2 exec-90c664fb…RC0/19696ms，自身696/d035、715 verification inputs稳定，
两Kernel各原53门通过。BSS30,904,320B、SYSTEM/NORMAL bootstrap65,360/65,200B、
max完整图244,688B、Begin自身19,280B和cancel3120B均与e079相同；原65536余176/
336，原507904余263216。实际v2两ELF/完整graph与早期e8资源件同hash，e8自己的
receipt不改标签。此结果只计已发射Kernel，实际MM Native/创建caller成本继续开放。

本轮证据在target/evidence/os-review-ordinary-intent-20261016：test-review保原FAIL及
46项manifest，delta-review保3个小差分，resource-review保自身ELF/715/完整graph。
未发现新增确定P2；实际wire hardcut、首次Reply Move发布的MM→AS custody移交、
AS-owned payload跨MM死亡保留与原D130回收、第二次Start Move及Guest/M1尚未交付，
不由本片内部机制/Host/Kernel资源结果代签。

### 2026-10-16 实际创建 wire 与 AS Move 扩散性复核

创建wire仍在hardcut。本片只冻结新codec和3个HS测试/import文件，不对改写中的
整树作编译结论。最初3d2fb71f codec后继改为const words时，root自身Shared 109项
输入稳定，fc7b63ab实际cargoRC101：for Range、From<u32>和Option::map_or在const
函数中产生7诊断，未执行测试；原日志保留。修后928b8a28改回新创建动作的checked
普通fn编码，root同一focused组actual8/0/0、504filtered，chunk7fe914 RC0，109项
Shared/Cargo输入before/after稳定。15word上限、动作/规范零尾、旧8word拒绝、SV39
低半范围、16槽packed u32页索引保持。PrepareLayout.bases现在明确是字节GVA，
编码先验对齐/范围后除4096，解码乘4096，避免调用者单位歧义；不借此签Kernel/MM
dispatcher、所有Shared测试或新Native/资源/Guest。

新19958B/044ff362测试模块通过Host-only path引用完整原HS FrameLedger与
WorkspaceMemoryJournal。Transport先调用原journal/ledger应用并编码Success，
然后才lose_after返回Uncertain，无替代journal/缓存成功回复。断言核首次Write
已改后台字节，sender改动后仍以相同完整request/scratch/backing/hash重放；copies
从1到2符合原允许重复制合同，不称exactly-once。Seal、Release及两个ACK也在原
HS应用后失联，原owner与RP继续按known terminal收尾。两路静态审查已核此机制，
物理RAM/G-stage仍是Host plane，未模拟真实PTE/fence微步或生产BootServiceSet。
静态fixture不是执行PASS；独立执行按下段自身隔离源与回执记录，不追绑live wire。

登记ORDINARY-AS-MOVE-PUBLISH-01 / engineering接线验收：原IPC preterminal真实
发布Move后，terminal可在caller已无Invocation观察者时同步release结果。既存
successful_result_is_abandoned_when_caller_closed_its_last_observer已在d035原formal
日志2641实际ok，使用Move(File)，证明时序合法，不是新AS实现通过。新AS owner
须在真实publish后、该同步release前同gate切换，全部fallible预检在先；不能等整个
Reply返回后才stamp。MM死亡consume与control retire原两处逐槽None须同时保护
AS-owned唯一payload；当前generic Handle close先take再external.release，原Objects
没有AS typed关闭，不能代称已有D130。第二次Start Move、StartFailed/Live末引用
关闭及AS payload跨MM D90/原ACK退役同属本项。10文件有限选段报告保原范围，不签
未交付新owner/wire，不据这些接线义务冒称旧P2。

新runtime静态另见Fill的staging copy后沿用copy前now发送Output Write/Private
Init；rdtime可在拷贝中越过原期限，发送后postcheck才拒绝。已反馈coding在copy后、
HS前重做完整current-MM/descriptor/LA/deadline/pager gate并把fresh now交给drive。
21696B/08c963a7在制片仅作接线复核，不签其编译、执行或Guest，也不扩大成已发布
产品FAIL。实际creating父项的每effect复核与本次AS Move联合验收保持开放。

本轮小证据目录为target/evidence/os-review-ordinary-transfer-20261016；applied-write-
review、hs-plane-review、move-impact-review各保有限静态事实；Shared v2失败/v3
成功及首次源漂移导致的执行前拒绝分别保留，不修改既有回执。

真实HS目标方法现另有独立实际PASS：基底为immutable d035生产源，仅换上述3个
test/import文件，697个输入；不使用正在hardcut的live新wire。首次b1dc隔离编译
因原HS单元测试vec!宏前导缺失cargo101，未执行方法，原日志/源pair保留；后继
仅隔离lib增加Host std宏前导，所有生产和测试方法字节不变，得到05f2b399/697。
compile RC0/33.0001秒，再运行同实际libtest的exact目标1/0/0、1495filtered，
testRC0/0.0576秒，原终态chunk eec6f2 RC0；source、Cargo/rustc可执行文件及实际
libtest hash前后稳定，不称完整动态库/registry工具链输入配对。
这补足原journal/ledger层已apply后lost reply的有限机制证据，不能称live新wire、
其余1495方法、新资源或Guest通过。详情见applied-write-independent/attempt2。

coding已在后继WIP将Output/Private snapshot后各补一次完整复合recheck，并以其
fresh now驱动Write/Init。creating-effect-static保08c963a7前像、后像和实际差分，
只接受此静态顺序修复；跨拷贝期限的实际runtime交错及完整wire联合门仍未验。

### 2026-10-16 Prepared 双 Move 与创建屏障复核

07:18:30Z冻结698/445cb3e7，对d035为18增量/680复用；07:25:12Z后继699/55184780，
对445c为12增量/687复用，均before/copy/after稳定，仅用于在制差分审查，不能继承
旧Host/Native/资源。三路独立核原owner、IPC与测试范围：新owner是原move-only lease
内的标量，仍只有原16槽payload；exact AS slot+generation反查拒重复。MM死亡只清
MM-owned，control退休仍要求全部原physical/ACK终态，不能清活AS-owned。原layout
核心从retained_mapping至prepare/commit/seal/abort逐字保持，不新增每AS backing副本。
实际AS-owned Closing/D130进展、第二次Start Move与跨MM死亡回收仍按原工程项开放。

登记ORDINARY-CREATING-OUTPUT-BARRIER-01：445c的新Window(Output)单步Provision
完成后未settle原namespace pending_cache，后继StartupData Output或Private准入
会持续WouldBlock，只有取消旧close路径才结算。要求每次Provision尝试后按原custody
settle，仍可能absent的Prepare unknown继续阻挡；两个Prepare确认后的Commit或
materialize unknown可放行后继但保原custody/retry。恢复原source_absence tag，不加
新pending状态。551
已在传播done/error前补该调用；此时只接受静态顺序修复，实际连续窗口、unknown及
cancel/ACK回归另验。output-barrier-static.json保留原反例，不称已发布Guest失败。

登记ORDINARY-PREPARED-TWO-MOVE-RECHECK-01 / P2静态接线反例：551的Prepared明确
为AS+136B metadata Buffer两个Move，mandatory revalidate却逐项调用旧singleton
helper；其whole invocation count==1前置使合法count2固定StalePermit，formal路径
随后abort，不到publish。原Move可撤回，不据此声称数据丢失。后继改用专用pair
helper，整批恰好2、源handle/对象不同，再逐项exact escrow/reservation；旧Source
singleton==1保持。修复及新增IPC方法分别冻结、实际执行后单独记录，不能回绑551。

Shared metadata原负例把start_words[8]写0，与原值相同；未运行旧错误负例，不称
实际FAIL。修后改为[9]=1，root独立三方法actual3/0/0、512filtered，原launch506fdf/
session61278、terminal68e0b7 RC0，9.2158秒。自身109 Shared/root Cargo输入与额外20
workspace manifest支持，共129/7f790f53 pair稳定，Cargo/rustc executable前后稳定；
未保历史libtest ELF pair，不追补签认。实际metadata源c9e8e8ce，另memory_service.rs
新增helper亦在执行范围内，不能概称全部Shared只改一行测试或旧Shared矩阵全文保持。
仅签136B规范投影、版本/reserved/layout generation及原StartPrepare词校验三方法。

MM新engine静态复核复用同checked plan/projection/header与原placed view，14 image
加独立StartupData/Stack仍用16槽；原单页staging用于全部fill，Whole PrepareLayout和
逐页PreparePage后再Seal，entry offset来自唯一checked ENTRY窗口。exact有限重试
复用同words/outer deadline，错误请求原Cancel；无新增确定缺陷。此三文件有限报告
mm-engine-static.json不签实际MM/Kernel联合执行、Native成本或Guest。

本轮证据在target/evidence/os-review-ordinary-owner-20261016。旧56 creator方法/属性
与真实HS fixture字节保持只说明测试源未改；05f2实际PASS不继承至新698/699。新IPC
模型的发布后放弃亦不等于caller在Reply前已无观察者时terminal同步release，更不
代替真实lease owner stamp、StartFailed/Live末引用及原HS终局退款。完整创建父项、
ORDINARY-AS-MOVE-PUBLISH-01、资源、Guest、3a与M1仍开放。

独立pair首轮另冻699/ff02b238，IPC78cf9f42；extra负例的AS请求已改规范全零，
不回绑364ac旧fixture的非零请求前提。原launch85a74c/session20783，terminalcf6a9a
outerRC1，cargo101/25.4441秒，source pair稳定。三个编译错误均在新增fixture：
缺Vec导入，以及两个GrantCeiling误传要求Capability的pair接口。无libtest产物，
pair两方法和原Source singleton均未执行，不称test FAIL；已交coding修复，原失败
保留，后继须另片回执。该快照已补Reply前无观察者分支，但存在不等于实际通过。

后继独立attempt2为699/d98eb655、IPC773ca008；cargo101/24.7645秒，仍未执行测试。
前次三个错误已消失，新增导入alloc::vec::Vec在Host test crate无alloc引用而E0433；
已交coding按原std测试环境修。该次底层launch chunk/session未完整保留，只有实际
log/result/source pair；不把后补只读观察器chunk当原outer终态或补造原RC。两次
编译失败分别留存，均不改写为测试失败或回绑后继修复。

后继publication-glue-review另作有限静态签认：runtime7de67836已在实际commit构造
publish:true typed router，调用无bulk helper；真实两Move publish得到receipt后立即
切换原lease owner及sealDigest，随后terminal才可能同步release。TakeResult三阶段、
Invocation Close、本地AS Close均经原owner router，generic AS transfer/retain拒绝，
typed分支提前返回不再重复generic commit。Finalize phase7规范[7,0,0]携一个control
Buffer，并非零附件；原请求/provenance合同强制NoBulk，所以callee的assert只核内部
不变量。第六源c4::is_provider不含MM，不能绕过此合同。五源捕获独立稳定，后继IPC
漂移另记不替换旧片；outer revalidate→commit次序沿既有formal Runtime证据引用。
只签源码callee链，无实际wire运行、真实lease D130收尾或新资源验收。

第三个current片699/85ed97f5、IPC51bd9ea0仍compile101/21.6694秒，launchb8d0d7/
session92799、terminalc8b518 outerRC1，输入稳定。IPC测试编译点已消失，三个错误
来自新增boot_runtime WIP把initialized/resident_gateway成员用于只有authority/
generation的ProductionResidentPageState；已反馈coding，不按未齐接线重复立P2，
仍无pair/Source方法执行。为停止追逐live半成品，另以ff02不可变生产基底仅替换
已修IPC51bd创建隔离机制片；须按其新source/实际结果独立签认，不代签当前85ed、
后继整树或完整AS teardown。三次原FAIL与第二次工具元数据缺口保持不变。

独立机制片现实际通过：699/23b87cb4严格以ff02不可变699生产基础，仅替换IPC51bd
测试修正；production prefix与capability2d7ef234未变。原launch512e95/session79602、
terminald7af7b outerRC0，compile0/30.6908秒。同一实际libtest逐一exact运行：
pair合法发布、extra result拒绝、原Source singleton分别1/0/0，各1497filtered。
positive实际覆盖Take、terminal后放弃、Reply staging前已无最后observer三种情形，
最后一种确认真实IPC publish回调先于terminal同步release；它仍用AS owner模型，
不签真实lease状态机。Source旧方法实际8种escrow/reservation/grant/operation漂移
拒绝并保原退款/回滚断言；不是为pair额外negative矩阵全面背书。699源、Cargo/rustc
executable、同ELF在各方法前后均稳定，详情isolated-pair-mechanism。

ORDINARY-PREPARED-TWO-MOVE-RECHECK-01据此仅有限关闭“合法count2固定StalePermit”
阻断，替代本片最初OPEN状态。三次current编译FAIL不改，23b不回绑为551/live85ed
或当前整树通过。ORDINARY-CREATING-OUTPUT-BARRIER-01仍待真实连续窗口/unknown/
取消回归，ORDINARY-AS-MOVE-PUBLISH-01仍待真实lease发布、MM死亡及D130终局回收；
完整creating wire、Native/原预算、Guest、父3a与M1保持开放。

### 2026-10-16 真实 transfer 与标识域复核

07:55:21Z新冻701/13571c11，对独立23b为19增量/682复用、无删除，before/copy/after
稳定；只用于新增真实owner/Finalize/Start接线，不继承前片隔离测试或旧资源通过。
新增transfer fixture恰一个方法，原56 creator方法全文与属性保持；实际运行另按
本片自身输入和工具回执记录。原HS Fake adapters与真实FrameLedger仍分开，方法
存在不等于PASS，手动owner API推进也不替代production dispatcher。

登记ORDINARY-PREPARED-HANDLE-IDENTITY-01 / P2静态反例：assembler_ordinary.rs
680–692把prepared.address_space.raw()交给MemoryControlAddressSpaceIdentity::from_raw，
再与metadata arena identity比较。RawHandle是进程local24/24/16编码，AS selector
是内核arena32/32，原kernel_abi两个独立type没有此转换。合法AS arena(3,5)的
Move target local slot7/gen1，其raw低32重解为16777223而非3；调用会Close AS并
返回Input，在构造StartPrepare descriptor之前终止。未运行该片Guest，不称数据
丢失。Kernel Prepared proof已用解析后的as_cap.object精确绑定metadata arena，
应保此边界和后继StartPrepare内核resolve，不在userspace猜arena身份。修复须保
原metadata规范、LA/key/instance/revision/start words，补local≠arena合法消费正例，
不增registry/影子映射或ABI。已交coding处理，原1357 source与反例保留。

formal Runtime新增AS cleanup接在原runtime-layout之后、generation-AS reclaim之前；
正常resumable idle5200同样调用，WouldBlock保pending并让ready/timeout先调度，
不只是整generation退出时才工作。原Active-MM precheck疑点经独立排除：MM是
foundation，真实MM termination在同gate提交并将Active切为Unhealthy，后继不走
旧live-MM gate。任意手造“MM已死而ledger仍Active”不是合法反例，不据此立P2。
终局物理ACK、D130单cursor、全容量回收与真实Finalize/Start仍在联合复核。

另登记ORDINARY-PREPARED-LA-CLOSE-01 / P2独立静态反例：1357 bin/assembler494–525
成功consume并缓存Process/StartPermit后，即调close_prepared_local_authority_with；
helper767–779实际Close原LA再ordinary_closed。原lifecycle_system_launch830–847
在childLA staged!=0或任一Prepared permit指向它时明确OperationDenied，成功
StartPrepare恰留下该permit，尚无Commit/Abort消费。因此修好identity之后仍会
在成功尾先fail，不能进后继PM；后继live新增PMhandoff时同关闭仍在其前面，
仅作补充观察，不回绑1357 source。要求LA/ordinary_closed延后到PM已知commit或
abort终态，保原Kernel guard与unknown Move custody，不以存好permit、Start成功
或已发Invocation冒充终态。该问题独立于标识域错误，后者会先遮蔽前者；未称
Guest已到此失败。新PM固定endpoint/完整消费协议另片审，不由本片代签。

1357新真实lease方法已独立执行：compile0/38.605秒，list恰1方法，同ELF exact
RC101/0PASS1FAIL、1498filtered、0.040秒。原launch92ebb1/session21805、terminal
a12c2c outerRC1；在transfer fixture354的preflight_ordinary_address_space_transfer
unwrap得到OperationDenied，尚未到pair publication、AS-owned、MM death和D130/ACK
后半断言。自身701、工具exe及188746072B/1f00a5d1 ELF前后稳定；原56 creator方法
仅证源码body/attrs保持，没有运行旧56。失败原件在transfer-tests-independent，
不能把测试名或后半存在当成通过。

另登记ORDINARY-PREPARED-STACK-SP-01 / P2：1357实际MM create262–269只建1页
Stack，419–428却用SPoffset=PAGE4096，fixture209/290同形。原lifecycle25903
算SP=base+offset，25906取committed range，25910明确sp>=end即OperationDenied，
在26056的PTE实查前已拒。不是放宽Kernel guard或加Stack页的问题，应让MM/fixture
共同取已映射页内16B对齐SP。Shared metadata codec不知道mapping范围，不能用其
validate通过代签此语义。原354实际FAIL首拒PC未动态捕获，不将其唯一原因追认SP。

08:08:55Z另冻702/63950126，对1357为22增量/680复用，无删除且稳定；MM和fixture
已同改PAGE-16，新transfer模块还加Output seal guard方法，须另按本片实际执行。
creator新补一个既有多行签名方法的test属性，不概称702全文件只加include。
新Shared PM protocol、Packaging固定endpoint和bin PM handoff仍在制，冻结身份不
代表已审查全702/完整PM协议、编译、资源或Guest。

后继702 Kernel有限门独立实际通过：compile0/40.081秒，list新transfer两方法，
逐exact各1/0/0、1500filtered，lease0.07884秒、sealguard0.04543秒。原launchdb82cf/
session14654、terminalcf5e51 outerRC0，source/工具exe/同正式ELF前后稳定。新
lease完整跑过原preflight、actual IPC pair publication→原lease AS-owned stamp→
无observer terminal Close，后继手动原API的MM-death selection/consume不清活payload、
5页原D130 cursor及全部FakeHS ACK后容量/VM/pool/leaf恢复。HS仍为原Fake适配器，
不是实际FrameLedger，也不是production dispatcher/真实MM死亡整链。第二方法只
单Output seal的effect前拒绝和post-effect unknown原intent重放，没有后继Output1/
Private namespace birth，不关闭ORDINARY-CREATING-OUTPUT-BARRIER-01。

ORDINARY-PREPARED-STACK-SP-01据actual702仅有限关闭SP上界阻断，替代本片最初
OPEN状态；旧1357原FAIL不变。creator为既有one_effect_output_provision多行签名方法补test属性
使direct test roster为57；本轮未运行该新收集方法或旧56，不能继承旧绿色结果。

同702另有SystemServices identity helper独立actual1/0/0、455filtered，compile0/
8.876秒、test0/0.00379秒，原37f3dc/session85589→039503 outerRC0，own source/
工具/ELF稳定。该方法只用local RawAS(3,8)与schema arena(901,17)检查metadata及
prepared_metadata_matches_header，901不是实际Kernel AS fixture，不执行consume、
read/Close或Kernel Start。6395源码已删除错误转换，canonical decode/key/instance/
op/revision仍在；本片确认源层修复，端到端验收保持OPEN。

6395同片还把LA Close移到finish_pm返回且retained phase为Closed(Some(Started/
TargetFailed))后，Waiting/Terminal/ResultTaken/unknown均不关LA，原Kernel guard
保持。纯phase/status测试不等于PM实际消费permit；原capability1918–1921仍禁止
StartPermit经Invocation generic Move，新PM完整typed transfer/owner合同继续在制，
不以这个未齐联合入口另报missing-route P2。ORDINARY-PREPARED-LA-CLOSE-01当前
源层已修、实际PM终态回归未验，保持OPEN；不把Start成功/发出Invocation当终态。

702后继owner-terminal-review-wip2另核实际published bind caller：runtime6425先
commit原D130，6432由同termination exact AS slot/gen绑定原lease，原witness复核
process/exit/epoch/context/seal/prepare digest；同gate无HS/外部yield，替代1357
“尚无生产caller”的历史状态。它的selector是reclaimable_root_terminations(true)，
true含canonical unpublished/rolled-back boot roots，不涵ordinary动态app child。
单项aggregate5035保backing ACK→实际completion→原closure/retire尾；generation
root wave直接life/ledger commit不能视为该尾。因此只签这个root限定caller及原
单项API顺序，动态StartFailed/Live driver、完整published AS闭环继续工程OPEN，
不因未齐动态caller重报P2，不用unbound手动fixture代签。

with_retained_ordinary_creator将同move-only entry take进局部再放回，每个Result
均恢复；closure内只结算同ID原namespace tag及直接传入lease的backing，不重新
namespace准入，也不建立新持久payload。但局部move不等于零栈成本；本片没有
自身Native/原资源图，65536/507904等原上限不变、不继承旧裕度。

### 2026-10-16 PM attempt 期限与 Permit proof 复核

08:21:43Z冻703/b7fded3b，对6395为10增量/693复用、无删除，before/copy/after稳定。
新lifecycle_ordinary_start_ipc只生成只读fresh Permit Move及terminal-release token，
绑定原Prepared Permit/Process epoch、LA generation/revocation、DraftBound AS、
空target表和双处未pin coordinator；原distinct/same-process generic IPC拒绝
StartPermit保持。冻kernel全符号仅定义与两个新lifecycle测试，没有production
consumer；readonly proof不等于已入escrow/真实Close，未齐联合接线不另报P2。

新增ORDINARY-PM-COMMIT-DEADLINE-01 / P2静态反例：process-manager516–525的
Commit分支对所有Err保存完整TrapCall，retry604–610重发且不清过期attempt，
serve369–377对所有错误无限yield。合法Clock产生D后，调度延迟至now>=D；原
lifecycle validate_start_operation_request26490–26505在resolve/commit前明确回
DeadlineExceeded或ClockEpochMismatch，不terminalize目标。PM却永远重发原D，
没有fresh Clock、Close/Reply或新Receive。要求known no-effect attempt错误与
unknown分流，同permit取新attempt或原等待；LA/grant原ceiling不能刷新，已过
原ceiling须沿原terminal/abort。可能已作用的unknown/malformed不能仅清pending。
这是已写协议分支与原Kernel合同冲突，独立于实际typed transfer尚未齐；未称
Guest已走到此失败，原源反例/后继实际probe另按各自输入记录。

同703新Permit两方法独立实际compile0/39.510秒，list恰2；negative exact1/0/0、
1502filtered，positive exact0/1/0、1502filtered。positive此前fresh proof字段、
直接旧lifecycle commit和consumed terminal-release token已通过，最后generation+1
检查实际StalePermit，fixture30771预期StaleHandle而FAIL。原launch e7f8be/
session87173、terminal753f83 outerRC1，source703/工具/ELF配对稳定，原FAIL
保留；不是actual IPC Move/Close失败，因为测试本身不执行那些动作。先核原
map_permit_locate_error合同再修oracle，不以新期望追改旧实际结果。

本片沿旧creator57名称/attrs，唯一旧body差异是one_effect fixture内相邻
CommitVR/PrepareRP期望换序，无删断言；旧57未重跑。主chat提到Shared/native/
服务链绿色仅作进展消息，没有以本片703回绑其历史输入或宣称这些门独立通过。

另记陈旧C4测试（非产品route P2）：helper现在只支持M1 root_count4/9，PM仅
m1-boot才serve，而非m1 C4 fixture仍以11走queue_after_roster_receive并unwrap
Endpoint。它在运行PM之前即不满足新helper前提；历史C4应保idle。此时仅静态
观察，若实际运行另保原结果。固定Endpoint/proof/纯phase测试不签完整PM或Guest；
child Process目前只保存，关闭和dynamicapp D130仍需后继真实链证据。

本轮已将期限反例实际化：commit-deadline-red/attempt1在原703业务上仅追加一
方法，实际先因顶层KernelCallSuccess缺导入而compile101，未执行方法。attempt2
再仅追加cfg(test) import shim，production函数与原测试逐字不变；703 test overlay
fc3b9a90前后精等，原base b7fd保持。唯一exact方法实际0/1/0、9filtered，8.801秒，
Cargo101/outer runner0：第一次Clock(ticks100,epoch1)→Commit(D100000000100)
模拟合法调度延迟后的known no-effect DeadlineExceeded；第二次真实progress仅
重发同permit/同D的Commit，fresh Clock断言1612失败。未复制状态机、未经过实际
Kernel调度器/HandleTable；不称Guest失败或原b7fd/Native编译成功。实际PM ELF
30410352B/a946dd98…、dep-info与原工具/source pair封存；原attempt1按RC推
expected_red字段已由独立assessment否决。报告3598B/85d60730a0f467ab20549d8de96d1cf8efff942187e0abe2d104076ac1943138，
manifest5531B/c119d8a43f979e2a4122773bdaf4162cbebeef38bf3c77ebdb424d7a994cc54c，
路径target/evidence/os-review-ordinary-pm-20261016/commit-deadline-red。

原Kernel补合同：lifecycle16197–16223先核同exact本地Permit observation，Consumed
直接AlreadyCommitted原StartFact，16495–16532原样返回；Aborted才StalePermit。
原dispatch先校attempt deadline，故过期retry只证明这次未进入Commit，不能否定
首次unknown。应保同Permit及历史unknown，fresh合法attempt可取原Started事实或
推进尚待Commit；原授权ceiling仍生效。Wait terminal共Commit/Abort/Unhealthy位，
不能推TargetFailed；typed tag2原ABI属Authenticated BootServiceSet termination，
单靠DeadlineExceeded/StalePermit/terminal位不构成该凭据。此为原core静态合同，
当时ordinary实际wire未齐，不能称fresh PM dispatch已执行。补件2893B/
ceec4e3148d4b5926af019417ac1892bea34e70ea75aa89e1f9ff6e745d4600c。

ORDINARY-PM-PROFILE-CHECK-01已记engineering：独立原703历史C4只启
c4-memory-import,package-verification，cargo test --no-run --bin scriptos-pm
实际101/8.4346秒；472/569/639缺KernelCallSuccess的3E0425，另6E0599可能级联。
没有libtest artifact/list/exact结果，所以上述11端点unwrap仍仅静态预期。source703
与Cargo/rustc executable前后稳定，launch8a5370/session88612→cdeba0 outer1。
不加m1-boot掩盖历史配置；23manifest3da753fa3100817a51bd935c0f85c514bcafb87c7a7616190534e835d6192258。

08:38:05Z后继冻结706/1f7dce87a144c7a5ff555c33bb6793c07c433ff121d3e1f42e4773c50a42b6e2，
对b7fd 15delta/691复用、无删除，before/copy/after稳定。含PM deadline/profile修复、
typed Permit辅助合同及dynamicapp reclaim；新source identity本身不等于已编译或
完整审完。三路独立source/测试复核进行中，主chat的绿色进展不回绑此片。

706原LA合同再核：16302–16312的authority recheck失效会先terminal_abort再回status，
21526–21530原LA ceiling到期同样可回ClockEpochMismatch/DeadlineExceeded；所以
PM predicate按status称no-effect只在outer attempt gate适用，不是所有Kernel同名
错误的保证。该工程/功能边界仍在原期限项验收内，保OPEN直到canonical target
terminal与unknown恢复联合验证。706 typed Permit Move/Close/failure、Startviews
helper当前完整symbol scan仍只定义与测试调用；生产新路径是dynamic Live reclaim，
因此不追认其为实际Permit dispatcher接线，也不因未齐缺route重复立P2。

706独立formal Kernel实际compile0/36.913秒，list所选9个exact均存在；各自1/0/0、
1508filtered，同ELF/源706/工具前后稳定，c5f5a4/session28030→439eff→a0dcdb outer0。
两原Permit proof方法均过：旧positive最后oracle由StaleHandle修为原合同StalePermit，
不回写703原FAIL。新consumed-after-exit方法实际HandleTable terminal Close及
observation single-use，但router仍Host fixture。新failure方法原abort→真实StartFailed
ExitPending，未走D130；三dynamic iterator方法仅选择/identity负控，不是production
回收。原无observer AS pair publication/unbound owner cleanup方法仍实际完整通过。
新genuine Prepared delivery方法实际pair TakeResult→StartPrepare→direct commit_start_with
原Fault views发布/幂等重放；start_target分支433即return，未执行下半关闭回收，
更不是Permit IPC/PM dispatcher。没有把这9次通过扩成完整Host/Guest或动态尾ACK。

root静态核706 Live生产尾：formal idle先原owner cleanup，再dynamic selector。
selector仅原ExitPending/Reclaiming User/System slot并核exact Process/Exit/AS/context，
非root且IPC/device关闭后原begin/prepare/commit D130→同AS owner bind；原backing
Release/双ACK完成再旧D90 finalizer。非root终局另核原ASOwned/完整backing/同cleanup
Process/Exit，record原closure后retire payload，最后acknowledge_completion使原slot
可重用。ACK本身只在已完成tombstone上生效，不替代closure。StartFailed显式skip，
仍待actual unpublished rollback；不伪走Live。此处未见新确定P1/P2或新owner表，
但没有实际production动态链/Native成本/Guest验收；局部move/closure不称零栈成本。

706 PM修复独立official profile回归：无shim、无产品或原测试修改，先M1仅m1-boot
实际9PASS/0FAIL（9.147秒），再历史C4仅c4-memory-import,package-verification且无m1
实际11PASS/0FAIL（9.851秒），各自706/source before-after及工具/ELF稳定。历史C4
保idle，新测试覆盖known deadline/epoch重新Clock、NonCanonicalSuccess exact replay。
ORDINARY-PM-PROFILE-CHECK-01因此有限关闭原Host构建/profile回归，不称Native/Guest。

两official过后才将原RED oracle3216B/8a609c7f7479665bcd0b011451b22402119e2a7c38271208b87cdfe4bcaa5a77
逐字追加到当前m1_tests，无import shim/业务变更；706 test overlay
6db3fe50e61a589249e03f4f13e98417416e644b73d5f332ea1b8e34a7dd075c实际1PASS/9filtered、
10.865秒。原相同断言由RED转GREEN：known no-effect后pending=None，retry先
Clock再同permit/Reply新D200000000101；再次known拒绝仍不保存过期call。源/tools/ELF
配对封在pm-fix-independent，旧RED/两compileFAIL保持，不用新结果覆盖旧输入。
这只关闭attempt刷新的具体分支；LA/grant ceiling引发target abort的同名status，
及unknown后canonical Started/StartFailed结果恢复仍需actual typed PM联合验证，
ORDINARY-PM-COMMIT-DEADLINE-01整体保持OPEN。

706扩散静态报告wire-diffusion-review/result.json5522B/
695fc97f7b0174496601920b1933db5bc7a7dc2ce296481e4e99e11787b53617，
13源hash及87 frozen kernel .rs完整新API调用扫描；未确认新P1/P2。独立9exact的
81manifest1ceea801db0512d1f9abfe74f9940dd23eab84b55a8da5cfc965f3924026caa1。
上述工程有限关闭不勾选actual creating/AS-owned production terminal/typed PM整体，
原身份域、LA关闭、publication联合项仍按各自尚缺runtime证据保持开放。

本轮父核已通过：parent-check.json核两冻结pin及全部原/后继8组actual source pair、
9份manifest共233条记录、引用工具executable/ELF/dep-info等，5601个唯一文件实hash。
覆盖度只指输入/证据完整性，不称706全部语义审完。PM回归报告3744B/
eb02ee845324a6ed49919288c48fe26b141d8d80282387c90b9236a62c016c57，
45manifest6e1efbbd6f994008c8cb9bf035019165cb1a7c89f1b85a41acfd97a9870dcfbb。
原703两方法1PASS1FAIL、C4 compileFAIL、probe首compileFAIL及次RED均保留原结果。
本轮仅改tasks与本progress，其他两review文档不改；源/工具/产物父核与文档门分别
留在target/evidence/os-review-ordinary-pm-20261016，不把文档validation当功能验收。

### 2026-10-16 端点 domain 与 Published 动态尾复核

前轮为progress：原RED/修复同oracle、official PM与Kernel回归及OpenSpec均已封。
本轮08:47:14Z冻结706/2a936931b48fa3db4f65cf456739e25b286b6997fd297b90188caa5efe907a91，
相对1f7d仅4delta/702复用，无删除；before/copy/after稳定。变更为packaging domain
分类与legacy fixture、formal MM源合同文本检查、PM terminal解析/3fixture及新
Published D130 finalizer/ACK tail fixture，不把4文件hash当作完整接线已经执行。

ORDINARY-PM-INTERFACE-DOMAIN-01 / P2已复现并有限关闭。原1f7d m1_boot_source
632起只以interface_id等于PM接口即进入approved_pm_start_intent；原ProcessSelf
常量同为[0x534f5350524f4353,1]，合法PM slot0因此命中仅接Endpoint的helper并
ApprovalMismatch。独立不可变1f7d实编packaging lib0/14.724秒，原正向
validates_approved_normal_four_root_bundle实际0/1/0、225filtered，原1704断言
left Err(ApprovalMismatch)、right Ok(())，659b96/session2132→9c3a41 outer1。

后继2a93 guard仅对EndpointProvider/EndpointClient/M1SystemEndpointClient的PM
interface匹配，并仍对所有kind的PM reserved resource key核原helper；helper本体、
PM全部槽/role/profile/publication及ProcessSelf typed形状核保持。独立自身packaging
compile0/14.032秒，原normal正向、SYSTEM+NORMAL source reconcile正向，以及legacy
PM grants/different local root/other workspace roster三负控各1/0/0、225filtered，
803261/session73028→ebb9af outer0；全部706源/工具/各方法同ELF前后稳定，无shim
或源/测试修改。3负控断言区域字节同旧；7 helper恢复真legacy8项，11 helper恢复
真C4十二项但无直接11调用，不称11负控已执行。未生成整机镜像/运行Kernel或Guest。

2a93 PM terminal fresh/replayed两分支均保同Permit/Reply，转Commit解typed winner；
不再直接由Wait terminal位推TargetFailed。独立C4两feature无m1：compile/list0/10.349秒，
list14只执行新增3exact，各1/0/0、13filtered，同706/source/tools/PM ELF稳定。
第3方法保首次NonCanonicalSuccess的exactcall、过期retry后fresh Clock/同Permit，
并接受fake typedStarted；这是组件分流，未执行真实core applied-lost、LA terminal同名
status/失败回收或production Permit dispatcher。manifest55035ab8af1eb8701d152dca634d90f1b41bb102e2411b408f65011c027b7359。

新Published tail独立实际compile0/41.186秒，唯一exact0/1/0、1508filtered，
fixture469:46 release_ordinary_output_cache.unwrap=NotSent(WrongState)。原
19d8d7/session76817→24bb28 outer1，706/source/tools/同ELF稳定。已到真Prepared
AS交付/directStart/Faultviews发布/Exit freeze/D130/同Process+Exit绑定及Output分支；
该页releaseproof、后续terminalACK、D90 finalizer/completionACK均未执行，不能签尾部通过。

首拒静态原因是fixture缺Closing intent，暂非生产P2：实际D130后detach helper因
已detached直接return，没走unbound分支的objects.close_ordinary_output；bind只置
lease.closing。新fixture直接release，objects_sealed_output217先要求Output Closing
因此拒，尚未到resident/cacheborrow。生产boot_runtime close_ordinary_output_owner
724先原objects.close再release，保原guard。已同步coding按同canonical owner先置
原Close intent再验，不放宽guard或虚构闭包；任何后继结果须另冻，不回写此RED。

首拒根因补件published-release-repro-review/result.json3229B/
e89e9f35fb901b7e048df31cef1591153982856ab64734c6efd9df76895979b7：
确切Closing gate在resident/Cache close/HS之前，不能据此次RED推published view借用与
finalizer循环。原objects Closing/RP/ACK guard均保；最小修正仅沿原同id/owner置Close。

08:52:53Z后继冻结706/c41354e7db44c3f95d11ce1954147237d666f896fdaaecdf638a07a7ed6a3daa，
对2a93仅1delta/705复用，无删除且before/copy/after稳定。仅transfer fixture加原
Output Close、同fact.thread绑定final WaitCore、两D90预检断言，以及真正再分配Draft
核原Process slot/generation+1；其余生产/旧false支路保。独立actual compile0/39.797秒，
list原1方法后exact1/0/0、1508filtered、0.06491秒；acf270/session55045→0a550c outer0，
自身706/工具/同ELF稳定，原2a93 RED不覆盖。

这次确实走完原真实authority手工尾：同StartFact的Process→真实freeze Exit→原D130
reservation/commit→同MC lease Process/Exit绑定→原五RP游标与Output/Private Release/
已知terminalACK→旧publishedD90 prepare/commit→record原closure/retire payload→
completionACK。实际allocate_draft返回原Process slot且generation+1，证明该有限
Process槽可回用；未新分配AS，不签AS槽复用。final Wait/IPC/Endpoint/Reply/router
域仍是Host fixture，这条方法未调用production动态driver，不能借其代签实际MM死亡、
全局IPC/device busy/unknown ACK、StartFailed unpublished rollback、真实PM Permit
移交/最后观察者关闭或Guest。原AS publication联合工程项仍保持OPEN。

本轮原packaging两targetELF各48012624B/43c5810c…与48014616B/72c35810…独立保，
旧/新manifest分别568674004de5500fa860078db51b9f394f332a750836c579e511cb6406726ae2
和1508628722878c8cae17440acddf6df672e328997abad000233cf93891f4b21e；原source/tools/
每方法binary pair由父核另记，不以1f7d旧Kernel绿色抵消这次packaging原FAIL。

本轮父核parent-check实际通过：两冻706 pin、8组actual source pair、7manifest
185条记录、4542个唯一文件实hash，工具executable/各自ELF引用齐；不扩语义覆盖。
原packaging正向FAIL和2a93尾RED保持，c413 successor报告2509B/
be29f4e65dc1c6106fd99246ee063f200cc09bf470b40bffececb6606e717a3a，
34manifest3744601c89535493f665d439edeba025bdc7906d8957d08742fcc61c317727f1。
本轮9次定向方法PASS（packaging5/PM3/Published tail1）各按自己的源/工具/ELF计，
不合成全suite或完整PM/Guest绿色；只改tasks与本progress，其他两review文档保持。
证据根target/evidence/os-review-ordinary-dynamic-20261016，文档门独立留原工具结果。

### 2026-10-16 StartFailed 原合同、MM 先退出交错与 Native 成本

前轮为progress：跨类型误拒的原正向FAIL/新5PASS与c413原authority回收+同槽复用
已封。本轮先复用c413不可变706作合同与实际Native基线，未把main最新WIP当已验收。
原failure fact确实Abort→StartFailed→真实ExitPending，但AS仍DraftBound/Fault
Unpublished；旧Live D130只Frozen，旧Boot detach/finalizer强BootRoot/Draft/BootWired/
BootServiceSet LA且会撤Boot LA，Building creator cancel也拒DraftBound，不能借假Boot
字段、creator或published closure。原completion/tombstone ACK可复用，ordinary
provenance须在原typed owner中完整绑定，原Permit observation另外single-use；common
合同允许先Close observation再target final，但两事实齐前不得退Permit预算或复用槽。

StartFailed合同result4870B/e5bf3bf6fba794c7bcec04a5976424f1ddbc94982875e508285944f4ca4d8035；
PM失败合同report3844B/8cf55f5fd626153daa46c18a2a3f6b361f54cd116849de7271f73db07a9a274b。
原tag2规范v13§1继承到v19仅BootServiceSet，ordinary适用域须同批hardcut登记；
failure status:u64/test0x44不自动是canonical非Success KernelStatus。Aborted不保原
issuer/epoch/status，新普通关闭不能裸放generic guard；unknown-first已Consumed应
取原Started，不能因expired retry强转Abort。此为源/规范合同审查，未执行新wire。

09:03:55Z新WIP冻706/6eb3bda5a06f52963a9fb1210c942163371a4cbe27eb9c6e0bae760da8fe34a2，
对c413仅4delta/702复用、无删除，before/copy/after稳定。新ordinary witness从原
ASOwned/DraftBound、真实Kernel StartFailed、Aborted/LA/parent/seal/context/空表再
mint同生命周期key；Fault只exact typed key例外，旧None门仍拒生命周期key。复用原
D130事务、reservation与cursor，成功同gate留compact rollback receipt于原lease。
新增ordinary closure detail不填Boot字段，五个Boot detach/finalizer逐字同c413，
共享constructor物理字段归一相等、原digest tags0/1不变。整detach不是零效果preflight：
whole-AS可失败prepare前有Reclaiming/Closing单调intent，保原payload可重试；未见
确定新P2、额外owner表或另一套journal。此片未运行编译/新finalizer/caller/ACK，
不把WIP source identity或静态签名当完成。报告4538B/
1973c1b6fca22eb2bb15eeee4e9ff59bc4058c5547e55cd118342966f08e19a9。

MM先退出交错在c413纯test-only overlay实跑，非6eb3：两处insert-only保原child
整个directStart/D130/backingACK/finalizer/ACK/再分配oracle不变；先原MM control
revocation、World真实D90 freeze生成TerminationFact，核child仍Live且same ASOwned/
key、nextMMdeathKey=None，两个本代Output令source_generation_complete=false、
consume精确WouldBlock且owner不丢。原child后续全链通过，末尾原MMconsume=Ok和
retirement_ready；一次唯一exact实际1/0/0、1496filtered，Cargo0/39.974秒，方法约
0.06秒。706 test overlay4a2d676b0f17e0fb49db905f5f5e095f0655602c6d8fda19a12faa4530410579
源前后精等，生产业务字节不变。本次仅c4-memory-import，不是formal-m1：12个
unrelated formal方法未启，七个本链核心文件无formal分支，不为凑count扩跑。
尚未经过production foundation Unhealthy调度/driver，亦非真实HS/Guest。

本轮c413自身Native成本补证：原nightly-2026-07-20、正式RV64 release/PIE/原linker与
emit-stack-sizes，SYSTEM/NORMAL各实际Kernel ELF，非cargo check。两角色build0
分别37.606/3.212秒，原未改门各53OK/0FAIL、7.113/6.872秒；0f286c/session2331→
1e69a6→ba8dc8 outer0。706 compiled输入与额外60项profile/HS reference/同role旧
ELF/工具exe/原gate/awk+fixture输入均前后稳定。原706 inventory不含2awk及16个
.in/.out，故本次独立freeze/copy/pair，不能倒填d035旧门或称整toolchain全文件已pin。

两role原51 runtime根实际graph中，新dynamic driver、cleanup driver、with_retained
cleanup callback、finalizer callback及生产finalizer均有真实FUNC/SIZE，并从
formal_progress_generation_exit_rust可达；按原BOUNDARY、symbol normalize与重复SIZE
取max，保完整callpaths。对应实际frame分别2096/128/10944/9776/10496B，不是nm
代码size。两role最深root244720（d035244688，+32），原限507904；runtime stack524288、
reserve16384保持。SYS bootstrap65360/65536（余176）、NORMAL65200/65536（余336），
restore prefix0，三原terminal frame预算各16384不变。prefix0不证明整个restore全文
相同，缺失/未单独发射符号不算0；本片这五条关键链已有实际发射与可达性证据。

两role实际.bss均30904320，相对各自N+241664、相对d035+0，
FORMAL_RUNTIME_STORAGE真实size30896128；PRODUCTION_LEDGER无独立匹配符号，
不写0。原门/Kernel linker没有BSS数值阈值，本轮只量尺寸/同角色delta，不造新限。
SYS ELF3055064B/1d35107dc6931d5549de5bd72fbce8d5ddeeb6b02f09197989392d93eac4da05，
NORMAL3039480B/41f43d82f5be40e44ed041e99848c28b684f860116654af88c1b2bb21aaee3e8，
两角色即时独立保存与dep-info，旧N/d035以及原Host ELF保持。

该成本结论只属于c413源码＋本次已pin的原N角色profile/HS reference。不是当前整机
producer/普通PM真实IPC/HS硬件或Guest验收，不能转移到6eb3的新失败receipt字段、
未发射的新finalizer/最终hardcut。MM先死交错报告3405B/
ff29f14c1e62a6291fa91ba75f21bb7c64fd4839659d831f1a3eaa1a7f97a5ef，
manifest96206ecfab9f364a6bed4e89b0db8e6f641935c15eb403e16ce229f7883a1af0。

本轮父核通过：6eb3冻结、c413两次实际Native source pair及4a2d纯测试source pair，
六manifest232条与2520唯一文件实hash，Native额外60input原/副本/pair齐，未把当前
ABI规范归入706旧product map。Native报告3038B/
d32b69e11a4b2273d6bd96713ffd13f4c2aaf7ef24e0f03786fffe3dd2b55443，
196manifest e81637198e857501a8eca08df980205f3158509d35bacbfa7aa9f48595c63ad7。
本轮无新增确定P1/P2，更新原AS publication工程项的有限机制/成本证据，不勾整体；
root仅改tasks与本progress，原两review不改，证据根为
 target/evidence/os-review-ordinary-failure-20261016。文档门单独保原结果，不作功能门。

### 2026-10-16 ordinary StartFailed 终局与 bootstrap 成本复核

前轮为progress：c413自身两角色正式release与原53成本门、MM先死authority交错均
已封。本轮13:40:44Z再冻706/59e56de9e05817d5eb237a1edd77cabb868d41015d02068de8dd79f87196dad5，
对6eb3为6delta/700复用，无删除且before/copy/after稳定；观察前live2029的身份不
绑定本片。新增ordinary finalizer、Aborted provenance及production回收selector，
未由main进展绿色推断本片已通过或当前PM wire已齐。

新StartFailed selector区分DraftBound+StartFailed与Frozen+Live，沿原AS lease/typed
rollback、单D130 cursor和backing双ACK，独立ordinary closure/completion、MC retire
及exact tombstone ACK。Aborted issuer/epoch从原Prepared捕获并跨targetFinalized保；
early observation Close不提前退slot/LA/parent预算，late Close不再退款；same target
finalize与observation closed两事实齐才复用Permit。五Boot/两Live终局及原LA restore/
terminal release函数对6eb3逐字保，没第二owner/cursor/full payload。静态未确认新
功能P1/P2，但实际生产Close仍旧Boot route、generic IPC仍拒Permit；不是PM移交完成。
新genuine失败方法确用真实LA到期的原Commit preflight abort，随后手工declare真实
StartFailed TermFact、D130/5backing Release+knownACK/ordinary finalizer/MC retire/
completionACK；不含末尾Permit Close或再allocateDraft，不能把Live那支覆盖移给它。

独立formal Host编译0/38.186秒，初6exact各1/0/0、1511filtered，含三genuine及三
Permit方法；新增两个Aborted wrongepoch/nonStartFailed与finalizedObservation unit
随后同ELF各1/0/0、1511filtered，无再次编译。初28fb64/session41872→1d69fd outer0，
补0cc332/session55117→fa3a4f outer0，源706/工具/同ELF稳定。两个顺序unit用private
recycle及手工ProcessVacant模拟targetFinalized，不代签真实回滚两顺序/PM死亡。

新ORDINARY-STARTFAILED-BOOTSTRAP-BUDGET-01 / P2实际回归：独立59e5两正式
Native ELF+原N角色profile/HS reference，沿原nightly/release/linker及未改限gate。
SYSTEM build0/31.758秒，gate1/5.481秒，51 runtime roots OK，bootstrap FAIL
_start65632>65536，超96，对c41365360增272；System restore-prefix门因前失败未执行。
NORMAL build0/2.620秒，gate0/5.717秒、53OK/0FAIL，bootstrap65472/65536余64，
不能抵消SYSTEM失败。原182a6c/session56150→4f253c outer1，全部706源与60
额外profile/工具/gate/awk/fixture引用before-after精等；18输入另核同c413旧hash。
这是实际静态硬预算门失败，不是Guest已观察溢出；原FAIL/ELF/source/tool结果保留，
不提高栈/graph/reserve限，不换profile补绿。

SYS ELF3075552B/b02d0f09f8bac4b6524fdc14a47e057f2737c52b836d81e8c4c447d68b65fd5e，
NORMAL3059888B/5b96594aac240710fe5862040404fb809c19231a10fc1b9b383ba500da2befcb。
两.bss仍30904320、RuntimeStorage30896128，无新BSS阈值/缺符号0；runtime最深
formal_progress_generation_exit_rust两role248400/507904，不能替bootstrap结论。
新driver/回调/ordinary失败prepare/commit均按实际FUNC/SIZE和原root可达性记录；
最初探测不存在的with_retained detach callback所得zero-match草稿已另存，源实际为
原slot直接借lease的detach_control/lifecycle，frame176/3280，不当零成本或新owner。

bootstrap最深路径与c413拓扑相同；同demangled
BootRootMaterializer<128,4096,236>::rollback_ledger_owned_prepublication frame
33424→33696，全部272落该caller。前14层其余frame相同，包括旧Boot commit2128、
validate1776、preflight_typed_final_release4208。该caller原源码未改，具体lowering
原因尚待定位，不武断归某字段，也不改旧Boot校验来凑预算。已同步coding优先减少
该caller真实临时值/捕获及跨call存活，保新ordinary与旧Boot/Live合同。

后续Native因果补准：原Boot materializer函数在9188保16个
PreparedLedgerOwnedRootRollback，其start_failure→PreparedBootStartFailure.abort
跨原数组携带新AbortPlan.issuer。真实SYS assembly旧array基址sp+208、mask25424，
stride1576；新mask25680，stride1592，每项+16×16=256。局部copy长度336→352，
frame非数组余量8208→8224，另+16，共272；SP序言总量33424→33696。前者可精确
归到新增issuer穿过原预备数组；最后16只归ABI/local lowering余量，不武断绑定某
Rust变量。可修方向是保原Prepared真实issuer与同gate/full preflight保证，避免在
16项Boot预备计划里重复保存普通字段副本；不改旧Boot检查或放宽预算。

后继13:55:30Z冻结706/e4af4ec9291fc3ecce3f038db3eee37ec142aaacd027810465fb59ab27f1ed3d，
相对59e5为3delta/703复用，before/copy/after稳定。AbortPlan去issuer副本，commit
覆盖原Prepared槽前核generation、Process、epoch、launch、LA再捕获真实issuer。
独立静态核原Boot批量root唯一性与同gate全preflight→commit；逐项table abort及LA
return/cancel/revoke不会先Abort待读Permit。预算/observation helpers与ordinary
Close模块对59e5逐字不变。未新增第二所有者或为Boot伪造普通身份。

独立e4af正式Native：SYSTEM build0/36.496秒、原gate0/5.760秒，NORMAL build0/
2.642秒、原gate0/5.356秒，各53OK/0FAIL；be41d3/session55011→5a42f4 outer0。
bootstrap恢复SYSTEM65360、NORMAL65200，各余176/336。对59e5，同最大路径
SYSTEM19/NORMAL18帧，demangled拓扑一致，唯一frame变化为原rollback caller
33696→33424，其余相同。两role runtime最大248400/507904、BSS30904320与
RuntimeStorage30896128均不变，restore-prefix各0。11个新driver/回调/finalizer/
失败detach/prepare/commit探针均实际FUNC+SIZE且原root可达，不把缺符号当0。
706源与60额外输入前后稳定，原N profile/HS reference/限/gate/18额外门输入保。
因此ORDINARY-STARTFAILED-BOOTSTRAP-BUDGET-01仅于本e4af有限关闭，59e5原
SYSTEM失败及ELF/日志完整保留。初seal审计仅因nm把LLVM suffix打印为括号形式
而停止，修正demangled归一化后通过；草稿另存，未重跑或改实际门结果。

独立e4af formal Host新target编译0/35.734秒，list核名后同ELF8exact各1PASS/
0FAIL/0ignore/1511filtered，5af01d/session89300→ecfd81 outer0。genuine失败链新增
真实Fault marker阻塞/释放与无副作用、ACK未齐finalizer受阻、有限FakeHS私有清理
applied后丢一次reply的exact replay、typed rollback来源/digest断言，以及completion
ACK后实际allocate_draft同Process槽/generation+1，均通过。该真链仍无Permit
observation Close或Permit槽复用；另两个private recycle/手工ProcessVacant顺序
unit不是两条物理finalizer/Close链。正式旧test名称/属性/定义未改但共享非test
fixture加强，不称旧全suite已执行。实际PM Move/dispatch/reply/Close/死亡清理、
LA终态/unknown回复联合、新完整Native producer及Guest继续开放；Aborted只保
issuer/epoch不保status，后续PM必须在原失败winner尚可辨认时保住精确canonical
失败结果，不能从已回收tombstone臆造typed TargetFailed。

证据根target/evidence/os-review-ordinary-finalizer-20261016：静态capture报告
3579B/af333038e67f9ca01341bbaf4964df8b4df9b12180f41c25aabfd89e3f040b56；
Host后继报告2894B/ff0fade3bd41cdc06df0aa807a7d3b08cac57a542ff699bdc1ae2d861b47a768、
79manifest 7a44b1fdd8cf97f2ee56afe78c81a0fb70ca8933badb6aee5eac84b6d0a34815；
Native后继报告1502B/d34e8cc974571c6325fdad99115375385d6b987a8ceaeaa5d78a6c703a49c6df、
179manifest e45b13fa4f6301805c150b5789678e480ec07491292c63e7e6586fa2c6aec53e。
旧59e5 Host91manifest ba534f1e84f500bf29a3c1e40792e50a8381da09209ff9450bbf50121a083a6b，
失败Native161manifest 74c6c54c4bfff41fa3a30f100227d4b133955f98398c700072900eadf8b098ff。
本轮root仅改tasks与本progress，另两review不改；文档门另保结果，不代功能验证。

### 2026-10-16 StartFailed 物理终局与 Permit Close 两顺序

上一轮为progress：59e5实际bootstrap预算FAIL已由e4af自身原两角色53门恢复，
issuer去重复捕获与8exact Host有限接纳，未签PM实际接线。本轮不把继续写的IPC
WIP套旧绿色：14:10:30Z冻结706/3b15d377285229cfe1abe1093e8562c4b027c52316ad5c52205da4f0bec0cdf4，
仅capability.rs对e4af改变、705复用，before/copy/after稳定；只作局部静态预审。
该片原fresh Move proof须在Occupied时铸造，再由同gate绑定source snapshot/raw/
exact Invocation/目标PM endpoint及provider表；Move真实发布在原FIFO/Dispatched
之前。新Reserved custody需同原request-release plan消费一次；Receive后已Owned
Occupied不再属undelivered reservation，None不能当观察已关。原bounded Receive、
Reply、Cancel、transport/provider死亡与D90全入口需联合接线，不能只接Cancel。
此为未写caller的接线义务，无新增可达P1/P2，也未构建3b15。

独立test-only overlay仅基于已封706/e4af产品，唯一改变test模块；706/
266e78bb71896aa134cd835f3ec9b6c259bd56a270de94b425ebf474a9db9a61。新增可逆
插入/包装，逆向可恢复原模块全文；旧genuine控制仍取None，原Fault marker、D130/
5backing Release+ACK/lost-reply exact replay、typed closure/pool/leaf/Private退款
断言保留并执行。formal编译0/42.894秒，同ELF list后原genuine StartFailed控制与
新早Close/晚Close三个exact各1PASS/0FAIL/0ignore/1513filtered。原112d15/
session56294→d4df6a→225129 outer0，全706 source/工具/同ELF pairs稳定。

早顺序在真实StartFailed TermFact后执行canonical lifecycle-core meta Close，
真实原assembler HandleTable移除观察，重复Close返回StaleHandle且table不再变。
Permit仍Aborted(observation=false,target_finalized=false)，原槽不可选，LA/parent
预算未提前返还；继续原真实backing ACK/physical finalizer后才Vacant(nextgen)。
晚顺序先真实physical finalizer→MC retire→completion ACK→allocate_draft实际复用
Process slot2/gen2，再对仍在原table的旧Permit执行相同Close。新Draft generation/
epoch、旧completion及完整child-LA/parent槽精等，不二退。实测held LA(0,0)、
parent(1,1,0,false)，finalized变LA(1,0)、parent(1,2,0,false)。两事实齐约束Permit
槽，预算则由physical finalizer结算一次，不能混为“预算也等Close”。

两新链真实Permit Vacant next_generation=old+1且成为下一allocator候选；没有实际
再铸新Permit，也没有将tick101已过期LA倒拨至50来制造预算可花。core handler+
原assembler表/既有TerminalBootPermitRelease有限外部release hook不是production
current-PM Close授权/Move，未造Boot身份。原genuine仍是Kernel authorities手工
组合与有限FakeHS/MC-aware fixture，不能代签生产driver、物理HS、全Host或Guest；
3b15及后继IPC、完整Native producer与LA终态/unknown联合继续开放。本轮无产品
修改、无新P1/P2，不勾完整ORDINARY-AS-MOVE-PUBLISH-01，补其有限机制证据。

证据根target/evidence/os-review-ordinary-ipc-20261016。transaction预审3919B/
b32970a497affe59547190c038d74a389fd904015ac556a35b2a22724074b43b，3manifest
2f02ace5bf8b45cc01ae1dd0f7dd8a0f38081e4a9bc35dcb110601e5bf63860c；两顺序
报告2996B/eabc69c5bcb9c3f9b03d723fdf0f2745ec2865cd29fa2654ee2bb87fb73f18f5，
50manifest 77cd7cf6cde88d9a4997c0cf37341b3b682287924af350498b48ec595591f6ee。
父独立核1472文件/引用及完整反向test edit恢复；准备脚本曾因非唯一anchor断言在
Cargo前停止，原记录保留，修证据选择器后首次Rust编译及三测试即通过。

### 2026-10-16 typed Start core与撤销后清理

上一轮为progress：e4af唯一产品底座的266e test-only overlay，真实StartFailed物理
finalizer与Permit core Close两顺序及原控制三exact已过；未签生产PM IPC。本轮
14:24:15Z冻结706/d1f750cccb4b7c2a1ca9f3a9f967e48c5ce2babc6c0c16137f2cf73d98473065，
对e4af为4delta/702复用，before/copy/after稳定。新增typed core prepare/revalidate/
原visibility tail，原Invocation在原allocator产生，不再要求proof预猜Invocation；
source snapshot在Occupied时绑定，Escrow后重验原slot/generation/对象/完整零grant。
16个选定旧函数逐字保留，原generic/Bulk/Source形状不放宽。生产caller与terminal
hooks仍WIP，缺route不另立P2，不把未执行的新API当已成功。

该片独立正式formal Host compile实际Cargo101/25.806秒，e6c143/session5320→
d6b2c6 outer1，未产Kernel libtest artifact，未list，四目标实际执行0。原E0432为
ipc_core:42导入尚未定义的OrdinaryStartPermitRequestTerminal；E0027为
capability:3075 Reserved pattern漏generation。源706与工具前后稳定，不修片/
不加shim/不继承旧ELF；编译FAIL属正在写的WIP边界，不另报已发布产品回归。

新ORDINARY-PERMIT-REVOKED-CLEANUP-01 / P2静态helper反例：该片
preflight_ordinary_start_permit_reserved_failure在768–780要求原LA仍Occupied
且current revocation等于Permit旧epoch。合法fresh Move已发布Reserved后，原
set_authority_revocation_epoch(authority,旧+1)只更新LA，不扫描/abort原Prepared
Permit；此时target/AS/空initialtable/custody仍在，但deadline/Cancel清理必被
StalePermit阻断。revoke原LA同样不扫Permit，后续locate先失败。原
preflight_prepared_abort16707–16794不要求旧admission仍有效，StartCommit
16321–16334也明确将LA失效当terminal abort。清理须绑定原Permit/Process/epoch/
AS/parent与唯一custody，而不能要求已撤销授权重新有效；仅向仍同代LA退账，
不污染重铸授权。当前是确定静态条件反例，无typed成功、production或Guest
泄漏声明，任务保持开放，需后继真实typed发布后epoch推进/撤销的回归。

14:37:48Z另冻707/9d569f0d549f01758f9825f5fe003451f91ba873796f94f6685ce32dab78f13b，
相对e4af为6delta/701复用，新增production_runtime_ordinary_start模块；该片已移除
reserved cleanup的LA当前有效门。只记录源修进展，完整来源/新receipt语义复审与
实际执行待验；该片Reserved pattern仍有已知静态编译阻断，未借修改冻结源补绿。
真实typed core提交/abort及撤销后cleanup夹具设计已保存，尚无执行，不代签测试。

证据根target/evidence/os-review-ordinary-ipc-20261016。core-start-wip-review报告
3863B/e937af66492afbe8babb29c062128afd375c50af9750a9dda626f39c9af125f5，
manifest a2bc05fc694a35e120c98ff06db75f110681cf7487d6f96b3a809dd52c492e80；
core-start-wip-tests报告2752B/44091daf3d36800119280d3d02bf5395b56faf0a42d000c4adfde4062cc82677，
31manifest fc9475623bc7222886f0255f614322faf754471da53e3ea47f0344f2d88c3d19。
原失败、源/工具回执与静态反例保留。root仅改审阅docs，不改产品，未关闭此P2或
完整ordinary/M1；后继Native成本与Guest继续开放。

后继窄核9d569去旧LA当前门的方向正确，原exact published custody/Permit/Process/
AS/parent及代际退款仍在，9个旧结算/定位函数逐字相同。receipt只证明reservation
移除与观察Close，不冒充物理D130完成。P2保持联合尾开放。源修报告2707B/
c0db05f251ba375c51de350e8a4afb53d6a744df5c93f154e3604886edef6343，2manifest
69180240e03e0c8c23aafbbe58d5705ca245285ab62ac27744e255ccf819557a。

15:23:57Z再冻707/d34499749053d907fc4274218b8e28754ac60b1bdff237b1970a486128bf784c，
对e4af为8delta/699复用，before/copy/after稳定。原编译字段匹配已加rest pattern，
terminal类型已定义。自身独立formal Host compile0/35.691秒，同ELF list后原三cap
custody helper与只读proof/direct lifecycle控制4exact各1PASS/1522filtered；
9bbcb6/session17093→915f95 outer0。它们仍不是实际typed IPC composite。对旧
d1f750，capability/lifecycle test定义逐字保持；不将对e4af的旧proof调用与断言
修改混成“全部旧测试未变”。

另在唯一d344产品底座上做独立cfg(test) overlay：仅生命周期测试helper泛容量/
可见性与ipc_core新三test，其他705源精等，两变更逆向恢复原全文。采用真实
mint→start_prepare→start_commit产生caller/provider及Prepared target，取得真实
lifecycle proof与SealedCaller；有限policy严格限定原process_service schema/
Own Start/单canonical零grant Move，不构造opaque proof或伪Boot/approved graph。

首次overlay795ad7实际compile0/36.461秒，positive执行到真实typed prepare、双
revalidate、visibility commit、Invocation/FIFO/readiness/target仍Prepared等断言
后，新增Reserved不可见断言误期望OperationDenied而FAIL；abort/cleanup未执行。
原契约cap locate规定Escrowed为OperationDenied、Reserved为InvalidHandle，root
独立确认后仅改这一个新增错误码，原业务及旧oracle不改。原b963fc/session28177
→84ca44 outer1、ELF/源/工具全保，736manifest
59a227f11c6a6685a7aaa265dadc802aa7ce639b9191fc83fd8f00174f1e1c72，不作为产品P2。

新707/f2f09823bf25bf4a1c84514bb04427a9f3bb1337cdce9c263786662cb00cb4d6以独立target
编译0/36.552秒，list1526后原三exact各1PASS/1525filtered，25d0ab/session98972
→12c672 outer0。实测真实typed Start发布原Move/FIFO及原Invocation；prepare后
原abort精确恢复source raw/generation/grant、两表snapshot/pending、FIFO/readiness/
audit；第三方法在真实typed发布后分别真实set_epoch与revoke，再走原provider表
reserved_failure，移除原reservation、关闭观察并取得真实StartFailed TermFact/
ExitPending，source不复活。source/helper修复有限接纳；该方法未执行外层IPC
terminal/FIFO queue-ref释放或D130/物理finalizer，不能关闭联合尾或开放生产Move。

全707源/工具/同ELF pairs稳定，旧失败manifest逐项保持。d344原4报告2700B/
1a7c7ecbddaa28ea770807200837b18def95ef3411ee7925cf922514f93c2a4d，56manifest
0e5e8d164cac619b05440062c53e3001856b31d75b8fd2b8096c1251eff45daf；新三test报告
3189B/fcc734750f48aa67e55a4bb806b10b20e6ca08f58248aaa7e322a3a4ddb781c1，750manifest
bcdd85c6b413cb98b72c199a9ecfcc8f298ff1d5ab61fb607deb4d5b21f59830。父核8manifest/
4459文件引用及完整逆向恢复、唯一新enum token修正；父检查曾因写死断言标点停止，
修证据检查器后通过，未改测试或重跑实际执行。未接受完整Host/生产PM终局、新
Native/Guest。审阅docs已按用户要求及时commit，caaaffa仅补主review，产品由coding
checkpoint管理，不将该checkpoint当本轮功能验收。

### 2026-10-17 d344 Native终局路径预算复核

独立在同一707/d344不可变底座，以归档N SYSTEM/NORMAL角色profile及原HS参考，
实际构建formal RV64 release并运行未修改的原53项artifact gate。SYSTEM构建0/
28.272秒、gate0/5.067秒；NORMAL构建0/2.079秒、gate0/5.097秒，各53OK/0FAIL。
原9c442d/session45873→f46c96→55bd46 outer0已终结，不重跑补签。707源及60项
额外输入、各角色ELF在build/gate/测量前后稳定，原门、18项伴随输入与预算未改。

bootstrap分别65360/65200，小于原65536；最深runtime仍248400/507904，restore
prefix为0。两角色.bss30904320、FORMAL_RUNTIME_STORAGE30896128，与前片同
角色e4af相同，无新BSS阈值。对e4af原根累计值：Cancel21952→29744（+7792），
ordinary capability28016→29888（+1872），Receive24784→25968（+1184）；真实
graph已计入新PM terminal preflight/commit与lifecycle reserved-failure preflight/
commit，独立帧960/1520/1552/1264。四者均从原mm_capability、ordinary_capability、
invocation_cancel和provider_receive根可达，所核路径不跨栈域BOUNDARY；从实际
ELF重读相关AUIPC/JALR并按PC数值核对，未仅凭demangle注释推断调用。

补充Python审计曾以ROOT显示标签直接起步，漏解析到唯一Rust mangled FUNC，
产生“不可达”误报；原AWK门已有正确resolve_root，并无新预算证明缺口。修正
附加IPC审计后，两角色各51个binding中37个需别名解析；原错误脚本、两coverage
与诊断保留为superseded草稿，不据此立产品P2。另一附加审计的11项原driver路径
从精确no_mangle的formal_progress_generation_exit_rust出发，已独立逐字复现，
不受该通用别名遗漏影响。未单独发射的typed Move/Receive批量/death/ownedClose
符号不解释成成本为0或已运行生产路径。

证据根仍target/evidence/os-review-ordinary-ipc-20261016。native-budget-d344报告
2494B/7b22b8176730548f3a6bbfaaba7f35e9f33f830d6f5a37038f87ea037d94e193，
185manifest ae24828c310c8d768e207cbd6eaddc70d8c35a080b2f89fbcb9d908d36ab4c9e；
callback复核报告3159B/4858028e414f6bb227fdc2cb8b363fdc04878a8bb0960407d80ed3187370687a，
manifest aef91e6c5264f045f690afc96b69b0bd884b35d600b974e3965dab53cd4444dc。
只有限接纳上述角色profile/原静态门，先前Host closeout不改写。后续新生产PM
Commit/Wait/Close/Reply与调度yield改动已另冻708/1b49c5738008c0be3c0a3ea024ca72c7081ba942b7d0d5234a8ed2e11b81ebdf，
相对d344为13delta/695复用，尚未继承本轮测试接纳。原撤销清理P2仍待外层IPC
terminal/FIFO引用及物理尾联合验收，完整Native producer、生产运行与Guest开放。


### 2026-10-17 PM Reply终态重试

新增ORDINARY-PM-REPLY-TERMINAL-01 / P2，冻结708/1b49c573的确定静态功能反例。
PM原OrdinaryStartPending在Commit成功后Close Permit，phase变Reply；服务外层
对Ok(false)先Yield，caller因此可在原Invocation有限deadline前Cancel。原Cancel
不消费已交付的Reply，production_runtime的late PM Reply分支也明确允许已完成
Invocation继续走原consuming loser，不要求重新有pending请求。

ipc_core:5067–5075把prepare_reply的AlreadyCompleted记录成terminal=None/
invocation_status=AlreadyCompleted；5440–5448仍consume一次性Reply并关闭其
原handle。formal_runtime:8344返回[AlreadyCompleted,0,0,0]，原SDK trap:2391–2402
精确译为Kernel(AlreadyCompleted)。这已是有确定消费结果的输家回复，无须假设
传输结果丢失。PM bin:557–559却把任何Err存为pending_call；631再次提交原raw
Reply只会StaleHandle，外层378–383持续Yield，不能再Receive后续ordinary Start。

修复须尊重原内核Reply是否实际消费的合同，将已知消费终态与真正unknown分开；
保unknown的原call/Permit/Reply及exact重试，不能把任意StaleHandle当成功。原片
与真实调用链已保留并通知coding，最小SDK解码→原pending状态机诊断另行执行。
本登记只签静态二端合同矛盾，不冒称实际Cancel→trap→PM联合运行或Guest活锁。


旧片PM诊断已实际执行，非“修复green”：708/1b49只插入单cfg(test)方法3762B，
其余707文件精等，逆删除全文还原；test-only708/54000b50bf8e798d177b1f87624fdc154f63a0a7423d4b6339342af81fdbb628。
正式scriptos-pm C4 compile0/6.972秒，同新ELF两exact各1PASS/14filtered，
ab9652/session85824→468c75 outer0。真实pending new→Wait→typed Started Commit→
Close→SDK canonical AlreadyCompleted错误后保原Reply phase/call，再StaleHandle仍
不前进；stdout明确DIAGNOSTIC_OLD_BUG。原unknownCommit exact重试控制逐字保留
且通过。mock transport不等于实际Kernel取消运行，外层无限loop只作静态关联。
报告2505B/b3d15aaa46162269d0bfe725011e08b09917bde3af2775cb0d841247eebd3bab，
45manifest 2f3039ced1423cecaf132d04fef8d4a11ad6e06cb989d374afe817b08b38d4fe。

另在未改708/1b49源上正式formal-m1 compile0/31.162秒，原generic
revalidate_reply_attempt_already_completed_is_effect_free与
source_move_lost_result_and_reply_cancel_races_preserve_single_custody两exact各
1PASS/1525filtered；d2bdd2/session34789→58452a→12ed1c outer0。同一新ELF实测原
Receive→Cancel→late Reply的prepare/revalidate、abort保原Reply及consuming loser
AlreadyCompleted，caller结果仍Cancelled、Source单custody。原方法未断言消费后
raw的第二次使用，stale含义仍由5440–5448源码补证，不加签其未做的断言。报告
2576B/5e20e9dc6fb3b3668f29d7867024f0e61ecbe787dff1a2a5c03279d25370eb4a，
manifest 38c6d5047909c0444c422cb660b88fbc488ed83647d86696eaa4009893e853d8。

coding的82eaa78窄修已另冻708/09212ebe7e375a6528d8babf8fc47ecf7a700011bd59b2e2a47fd94624f6d2c9，
对1b49为7delta/701复用，含另行ABI切换WIP，不继承完整验收。原两个Reply分支
只新增canonical Kernel(AlreadyCompleted)结束pending，其他unknown、非规范返回
与StaleHandle继续exact retry。独立原封源PM C4 compile0/8.180秒，同新ELF两个
新Reply回归及原unknownCommit控制3exact各1PASS/15filtered；9cae0b/session91238
→daacc5 outer0，旧25测试定义/body/属性逐字保持。有限接纳该Cancel输家分支，
不签完整ABI/生产trap/Native/Guest。报告2371B/
aac34aa83fb0e45523a4342e2552b60db5316a1e9759c80085800c13cdb83955，47manifest
ec8c117623da9e04eb7da15f7676cdad3d4437de05666b71bcfea41ebd23024f。

P2未整体关闭。新增同源精确deadline反例：PM普通标量Reply只采一次now，原
ReplyGrant期限D允许now<=D；Invocation的deadline_result却now>=D产生Deadline
terminal。故now恰D时同一core attempt能consume并关闭Reply、返回DeadlineExceeded，
PM窄修仍保同call，后续StaleHandle。ecall路径无强制Invocation到期sweep，普通
标量Reply重验证继续用prepared.now；不以“timer也许先发生”排除合法调度。now>D
则grant门先无effect拒绝，不能把同一DeadlineExceeded错误一律认作已消费。该
边界已通知coding，当时只签静态到达链；后继实际三边界证据如下。

同时，原撤销清理P2的联合core尾另已首轮实测通过：test-only708/5324b78d282a74cdaf5506615fe016611e008afeb7c5913820b3b865d612ddb7
以1b49原底座仅两个cfg(test)区变更/706复用，逆向全文还原。正式formal-m1
compile0/29.555秒，list1527后唯一typed_ordinary_permit_cancel_receipt_and_completed_receive_release_queue_once
1PASS/1526filtered，方法内LA不变/set_epoch/revoke×caller先/后Close共6case，
不是6个exact。2a05b5/session72653→f1334a outer0，首轮无夹具修正。

实际从typed发布ref=3、原Cancel的release只消费一次、真实Permit WaitSource
TERMINAL与destroy、reserved_failure生成opaque receipt，接原IPC terminal到ref=2。
重复Cancel AlreadyCompleted无副作用；completed Receive使用全None receipts，
terminal_count=0，实际dequeue释放queue ref。caller先Close时queue是最后引用并
销毁原Invocation；后Close时ref到1再真实Close销毁；下一空Receive WouldBlock，
原TermFact/audit/两表保持。源与Permit观察不复活，无新Reply或reservation。只
有限接纳真实core/lifecycle/Wait联合，未伪Boot穿过MC creator lease来源；实际
生产Boot/MC/trap、PM server、物理D130/Guest仍开放。报告3151B/
b11b693316e22e1475da00d4a233a737cc2d16c87159e78f0752d5b7be7ae221，739manifest
15ccfc3f9bddb60955f2eec21f796635f25e15535111806cd4a8cd0166ba6adc。
父已重hash上述7manifest/4449文件引用与全源/ELF/工具配对，PM单插入和联合两
cfg(test)修改均逆向恢复原全文；身份核对不冒称708文件已逐行语义review。

静态二端源review报告3559B/4d146278af8f7c5ab1eb1060822f537dabc8bb2270ce957be705e014a0ab20d6，
manifest 39f11451a269025bacc268f622f13c20ab9b73876a39532f78966be9b8fe86b5；
精确deadline复核报告2713B/65a56f1161955a4b9b8c02d940c0363467bd7790648be64452156bd9d3863aaf，
6manifest 7db6cbdb38b8712d3eb8db22ebe4c6ed03492378f063433b6b7a7aa519df1e2b。
本轮root只提交tasks和主review；产品修复由coding原commit管理。两P2仍分别保留
生产/物理联合尾和精确deadline消费边界，文档门不代签功能完成。


精确deadline已实际core复现，P2继续开放。首次test-only708/07595fdf54f21c128d9f0fa6abc323cd10180d26ebfdec9a85194a143aeafa0f
正式compile101/20.572秒，2d38bd/session92479→cab084 outer1，0list/0exact/无新
Kernel ELF。唯一E0624来自新增测试调用InvocationResult私有transport构造器，
不是产品编译退化；失败28manifest
3ab1f2d08882b4b740b6ffd099864063d9d7e96975f7b77b63a8cbc6cc5ccd58完整保留。
root逐字核原构造器四字段后，仅将新增测试这一表达式换成相同完整字段literal，
完整Eq断言与旧业务/oracle不变；新目录/target，不补改冻结产品或借旧ELF。

后继test-only708/b32477fe967b8f7a92713caf318cb8ad9572c9a76e4987c833ddf5c2fb4c9035
以09212e为底座仅插入新test6019B/其余707精等，逆删除全文还原；对首次新增test
全文只有上述一个可见性表达式替换。原ipc_core 93个测试body/属性逐字保留。
正式formal-m1 compile0/31.074秒，list后唯一
review_reply_deadline_boundary_distinguishes_consumed_from_no_effect实际1PASS/
1526filtered，方法内三个freshcase，625c04/session31650→976f85→074f4c outer0。

每支实际Invoke→Receive取得原opaque Reply、原grant期限D=100，无result附件。
now=99时原prepare/revalidate/commit Success、Reply已StaleHandle且Invocation终态；
now=100时仍过grant门、commit DeadlineExceeded、Reply已StaleHandle且Invocation
终态；now=101时prepare先在grant门DeadlineExceeded，Reply仍Available、Invocation
仍Pending、两table snapshot不变。这个观察PASS证明错误码相同但消费状态相反，
不能当作产品修复green，也不能统一接受DeadlineExceeded或把无限retry当最终方案。
已把实际结果同步coding；生产PM消费协议及联合回归仍未签收。

reply-deadline-core-repro-v2报告2618B/
911dd822249a935d02a16ee122dff14c071b7c7b582ff951672dbfab907ab59a，42manifest
0fc52e649f09ff1f65ece0d0f9802f016177baba418aa5f6060342cbf8bc3064。父核3manifest/
1500文件引用、708源/ELF/工具配对及两次全文逆向恢复通过，原FAIL保留。仅签
原generic Host core的grant→Invocation→Reply事务，未执行实际生产PM trap、完整
ABI切换、Native或Guest；先前d344 Native预算不替后续新协议代签。


### 2026-10-17 Native20 Reply消费回执与已知过期收束

新证据根target/evidence/os-review-pm-terminal-20261017。独冻708/
e3f5693e1d7a6b9389684f9e94cd829ec27bd475cd5ee45230520f21cb059902，相对09212e为
90delta/618复用；producer仍17725B/eea336e1f85d7b4d5d0a34dfb699cef0ab0b4ea668d3a826d3309e3bfeb9155d，
before/copy/after稳定。Native20/MC8/SystemMemory6常量在09212e已存在，本片主要
补fixture/golden/digest/catalog及消费回执，不能称本轮才完成整个hardcut。

原ReplyCommit新增native_reply_status，只把实际消费回执的非Success规范成
AlreadyCompleted；原invocation_status、Invocation/audit与五个generic Reply函数
逐字保持。完整520个冻结Rust源扫描，唯一产品Native投影caller为formal:8344，
位于原commit之后；提交前Err无receipt，不被映射。单独pin的Native20文档明确
该合同，它不属于708源码库存。源码修复无新owner表、额外回收journal或通用
grant放宽；原Deadline终态和caller TakeResult仍保持真实transport。

独立test-only708/cf8cc6d6611ca467147fbb03ceaaedcc5810a1becb128eb20d6a4cb4598cb070
只插入单test6214B，其他707精等，逆删除全文恢复。移植旧三边界witness只增加
真实committed.native_reply_status完整Eq，不改旧oracle；旧core94测试body/属性
精等。正式formal-m1 compile0/30.364秒，同一新ELF三exact各1PASS/1527filtered，
620a15/session98912→61fbd4→efbf56 outer0。新witness内D−1原/native都Success；
恰D原Invocation仍DeadlineExceeded且Reply已关闭，Native投影为AlreadyCompleted；
D+1仍是无receipt的原grant DeadlineExceeded、Reply可用且Invocation Pending。
原deadline result Move回滚与新原D+1表/Wait无effect控制也实际通过。只有限接纳
source/core消费规范化；RV64实际trap、当前完整Native成本与Guest未由此签收。

同P2仍有确定活性尾：D+1的Reply grant期限D已固定，重试不可能在单调时钟下
恢复。即使Invocation后来Cancel/expire，grant门在读取terminal前仍拒绝。e3f的
PM与09212e逐字相同，Reply错误继续保同call，未有已知过期观察者Close/reap阶段；
存活PM只Yield和重试，不能用杀PM的D90回收来代替服务恢复。canonical raw
DeadlineExceeded并非unknown，更不能冒充已消费完成。

另做独立PM test-only708/fb017de1aae56808ffa92bab47cb1bff3b838a6a23c293574d6d63bfeac5f392，
单插入诊断3787B，其余707精等，原27测试body/属性及完整实现逆向还原。正式
PM C4 compile0/7.397秒，同新ELF原三Reply/unknownCommit控制与新诊断共4exact
各1PASS/16filtered，082449/session56814→4fbdf2 outer0。诊断方法内Started与
TargetFailed两fresh分支都从真实PM new→Wait→typed Commit→Close到Reply，原SDK
解码canonical DeadlineExceeded连续3次，均仅发同Reply、保原phase/pending；
stdout明确DIAGNOSTIC_KNOWN_EXPIRED。观察PASS证明旧片问题，非修复green；
transport为mock，与真实core D+1只是两端证据，未冒称实际生产PM trap联合运行。
已同步coding沿原引用Close路径收束，保unknown精确重试，实施/实际验收仍待后继。

source-fix-review报告3586B/e49de490769ffb3f57149aa113ed62bc5f68bedadf1b88c0569e6cdbca735f38，
manifest 87b1a33d772869f800187ec62716a29fffc94ff282c988528931492de19c5f6c；
core-normalized-reply报告2392B/9b21dba2c8d8caa41b4e70216b32519f12f9653ada5d7d3145192ab5381f0d79，
53manifest 1dc4351077f008bffe044e252103f41c6af5db33c08731f98fee2e1dada5993d；
pm-known-expired-diagnostic报告2443B/e68adc9e012f79e4c7faf126e11738ce76c0f85d386b6f79201a6b13d5586b20，
56manifest 8e7c2215274bf150bcb35c69a4a2f607af6ee92caf250a75bbac6a25d892ae9c。
父核3manifest/2252文件引用与708源、工具/ELF配对和两单插入逆向恢复通过；
旧私有ctor compileFAIL与后继三边界PASS manifest身份保持，未覆盖前像。

ABI扩散仅静态有限接纳：18个相关ELF PT_NOTE由19到20而note framing1/Startup2
不变，16manifest相关ABI/Startup/Requirement字段与各ELF一致。两Shared独立
golden分别只在offset36/1712改major，原18负控保持并补19负控；未放宽validator。
Requirement v4域、Native ABI v2、MM Entry5及C3内存profile边界未无谓升格；机器
source diff仅四组hex pins。字节投影不验证完整摘要、object closure或catalog
内容承诺，BLAKE3 source-input记录与SHA256库存不得跨算法声称相等或漂移。
abi-diffusion-review报告3688B/5f7ef3c561296144c9351e1173442a77ff536d74057a8e8fe3dfc2c69cdfb8e5，
15manifest 0d5c6cfe45a778dba8967dc1f2943ea1ece62dfb64e55ea564b95a0f8d5b3f0e。
原Shared完整C4/C3与Packaging实际parser/Source/catalog门另行启动，不预写PASS；
原producer同源完成、完整ABI切换、新Native和Guest仍开放。


### 2026-10-17 rootless D90 组合执行测试独立复核

有限接纳原 `766ff730` Life WIP 的 Host 组合执行测试。公开统一 diff 477行/16hunk，
独立在内存逆向恢复原115292B测试文件，SHA256与实施前冻结完全相等；原16项测试保留，
新增8项，未删除原assertion。原WaitCore thread容量由2对齐World的32，同步IPC token/
outcome/wake类型；无生产容量或产品源码改动，无第二owner/BootRoot row。

新场景实际调用同一prepare/revalidate/in-place commit：真实child ThreadKey slot>=2；
缺wait binding、错seal、StartFailed及无coverage的SourceReserved拒绝保原Live/Ready/
Live/Published、表快照与reservation；prepare后Source reservation、provider Closing或
wait注册漂移拒绝旧token。两个真实已发布Endpoint的两source仅产生同一observer WaitId
的一次ProviderDead结果。无Endpoint的sticky义务来自真实unpublished Endpoint的末引用
Close；它和已有Closing场景均不冒充已取得IPC receipt。原Permit Close/LA revoke/MM
D90后child仍用原AS-owned lease；Kernel Fault/actor/status23也实际执行。

成功freeze后沿同一EndpointArena/WaitCore走原D130和五页backing Release/ACK；缺IPC
receipt仍拒绝final release，原reclaim_provider_ipc_step取得真实receipt，completed重放
零重复效果，随后published D90 finalizer、MC closure/retire、completion ACK及原Process
同槽generation+1复用均实际断言。SourceReserved仅为原表API的未交begin_source/HS
reservation负控；不声称Source birth/成功coverage。HS仍为原有限FakeHS adapter。

独立完整回读host-v4 request/receipt、两日志和实际Host executable，核JSONL唯一测试
产物fresh=false及formal-m1+c4 features。600项当前公开构建输入逐文件精等冻结，599项
与实施前原map相同；完整1537项状态为1532pass/0fail/5原ignored/0filtered，8新case均ok，
5项ignored身份与失败v3完全相同。没有由review另行构建或运行测试。

本机证据根`target/evidence/m1-20261017/rootless-d90-tests-v1/`：host-v4 request为
97447B/`14fab7a0225f6b2d871be62e9961536ab6d236f5568bd21c2d559b4010f7a524`；
receipt为771B/`28b8f1405901db190433cea6f023a78c17a8c510d71628f602de3daecc296d5a`；
实际程序65353312B/`f167b6b311542103d01f455e5cd668c09b973b8d55837742f6270fb2cb2db507`。
最终测试源码132850B/`2f27995e6aa158253a827469e2323f83e21e74685335dd1942aed78aac9996df`；
统一diff28653B/`c5b3da2a5459cb809a1c59c69e3f33e321790962f461f817c336acc8643c5302`。
日志与失败收据的完整pins见[实施证据](20261017-rootless-d90-execution-tests.md)。

保留v1离线resolver失败、v2测试泛型/trait编译失败和v3实际1524pass/8fail。v3的重复
live admission实际返回InvalidHandle、fresh SourceReserved返回InvalidDescriptor，分别
由原start_fact_ref与has_unpublished_staging独立复核；published Endpoint另持publication
引用也经原publish_bound核实。最终修正精确测试oracle和Sticky构造，产品门未放宽。
本轮无新增确定产品缺陷；仅关闭上述Host执行证据缺口。Runtime物理provenance、动态
scheduler/current/dispatcher、终端栈与inactive kernel D90接线、Native真实调用成本和
13根产物/Guest均继续开放；完整F1/F2、登录/shell、`/app`/`/deps`及M1未由本片代签。


### 2026-10-17 Runtime 物理 owner 与 lineage 联结独立复核

有限接纳handoff第1项从`a2271067`接续的只读MC owner校验。最终公开diff为405行、
15hunk、4文件，23363B，SHA256
`92987117e64f0b8688594a4a6160ad10a352611742bbb32a86e817a9f8b7b70b`。
独立逐hunk在内存逆向恢复四文件，bytes/SHA均与before.json基线精确相同；未改
scheduler/current/dispatcher或原ledger实现。原24项transfer测试完整保留，新增1项。

MC沿原AS exact-generation lookup取得唯一AS-owned lease，复用Life原Live StartFact、
seal、pager、ThreadSlot证明，再比较private creator捕获的control对象、control_epoch、
MM process及lifecycle epoch。原identity布局/digest不变，无BootGeneration字段或新owner表。
Active仍核完整active_fact；Revoking仅核原prepare_d90_revocation(expected,true)保留事实，
fresh active_fact仍ProviderDead。真实Permit Close、LA撤销、MC转Revoking及MM D90后原
child物理身份仍可证明；child自身D90/Frozen或原lease退休后拒绝，不把清理身份当恢复授权。

审查发现测试覆盖缺口：仅破坏expected的六个副本，即使去掉新增captured lineage比较，
仍可能被原MC整事实校验拒绝，不能独自证明新增join。已补原测试内的隔离负控：
另一control由原mint/bind/activate建立，分别使用真实另一World BootRoot StartFact、或同MM经原
pre-activation release/re-mint推进control generation/epoch。仅移置原journal，先证明
self槽与expected完整相符且Life原child证明成功；此时只有captured MM/control不符，
新增校验在Active及真正Revoking均精确StalePermit，原MC整事实预检仍成功。还原同一
journal后原owner仍成功；未安装伪造成功fact/receipt。该helper由新增named test实际
调用，不能把内部两个case另计为两个独立test。异control负控不代签机器policy或生产多MM。
Vacant负控及原状态/资源不变断言也保留。

独立回读最终host-v3/default-v2 request、receipt、日志和retained executable，核JSONL
唯一lib-test artifact、features、fresh与实际程序pins；600项当前公开输入逐文件与最终
formal冻结相等，default-v2及rv64-check-v4 map全等；相对基线只有上述4文件变化，其余
596项不变。formal完整1533pass/0fail/5原ignored/0filtered，新增owner与原8项rootless
wrapper均ok；default完整1166pass/0fail/4原ignored/0filtered，两配置不相加为不同测试数。
ignored身份与本片旧运行相同。formal实际程序65392032B，SHA256
`61bf7d7e99043abfde06d1d0da5df7955f04e25e9b5e2a374ef21eb48dd517b9`；
receipt `1469ca8327da393ba94af9b7b7ac283de2f38e669416bd0c53c9f9c295f7ca33`。
default-v2复用fresh=true程序但实际执行完整harness，receipt
`64d6b28fe14f170ce406de47c0efce8f7c718920402f06d95f92f4cdf9312be3`。

生产RV64 lib check沿固定nightly-2026-07-20、原target/build-std/json-target-spec、
offline/locked与formal-m1执行，RC0；独立核唯一kernel lib metadata artifact、fresh=false、
build-finished success与日志pins。receipt
`e27d8b8d7af539f380ecc15c4f85b3f10dae9ad3b957ae5bb2eb514c3d3942cf`。
这是check元数据证据，不是最终ELF、实际helper发射/调用或栈/BSS资源验收。
host-v1缺phase import编译RC101、host-v2/default-v1早于隔离join、RV64-v1 runner
NameError/v2误用stable/v3离线缺sysroot依赖均保留；锁定fetch后最终v4仍offline，
不将失败覆盖为通过。完整pins和实施线程缓存清理记录见[本片实施证据](20261017-ordinary-runtime-owner.md)。

Runtime wrapper只读原ledger retained MM Ready/handoff/materialization receipt，在
Active/Unhealthy阶段接受非BootRoot System child，当前只有定义、没有caller。World只
执行MC+Life，不含真实ledger组合，原FakeHS仍是有限adapter。下片须沿handoff第2/3项
接实际scheduler/current/return：generation健康、PM barrier、prospective root loss、
ReadyCommitted、exact publication tuple与VM证明仍须各自满足。不可改用只收live
BootRoot的terminal_started_root_runtime_facts(child)，也不可把物理owner证明当执行许可。
本轮有限机制及测试缺口已闭合，无新增确定产品阻断项；实际Runtime/ledger组合、动态
终端/Exit接线、Native调用成本、13根产物/Guest、登录/shell、`/app`/`/deps`及F1/F2/M1
继续开放。review未另行构建、运行产品或清理缓存，亦未修改实现。


### 2026-10-17 动态 System 调度与终端接线独立复核

有限接纳从`a1df2426`接续的handoff第2–5项最小Runtime机制。最终v4公开diff为8文件、
80hunk、124891B，SHA256
`9e355f575ebfef2e35c7a403b2e8dcf68a17eb78af24c375f4092b895f775026`；
source-final-v4.json为97247B，SHA256
`ecd863dd36aea44ac0e5d8773158dc35260f467d5458236c089154ad36259106`。
独立逐hunk在内存逆向恢复8文件，bytes/SHA全等before.json；600项公开输入当前逐文件
与最终运行精等，恰8项改变、592项未改。三处测试reexport扩围先登记，均在cfg(test)。
所涉文件原测试roster536→542，新增ledger策略、typed dispatcher leaf及4个Runtime测试，
无旧test删除/ignore增删。原RootReady classifier仅新增Dynamic穷尽route及stop计数3→4，
四个原leaf和原route保留；未把此结构断言调整写成原oracle逐字不变。

政策审查：共同入口复用原ledger generation/policy、完整health观察及PM真实termination
屏障。unavailable PM位可因其他foundation loss覆盖，不能冒充PM死亡；prospective plan
仍等原canonical Root plan且已Started/未终止。System恰prospective PM时不可恢复，其他
foundation loss只预示terminal-only。BootRoot StartFact/receipt精确检查仍由原inner覆盖
role、process/thread、AS、epoch、launch、seal、context、ABI、sequence及issuer；Yield/
Wait统一入口没有丢弃这些约束。动态System只收原非Root ASOwned lease/Life/MC身份；
Active还需原MM Ready、Committed handoff、MM Live及MC Active，Unhealthy只获终止路由。
idle观察scalar不跨WFI缓存，局部after-health rebind未新增逐候选全局健康扫描。

dispatcher显式Dynamic/DynamicTerminalOnly，未并入ordinary_current或放宽原Root能力。
正常最小集合为原startup寄存器、Yield、单初始线程ThreadExit/ProcessExit及fatal；终止
模式仅Exit。BootReady/ReadyFailed/Install、Cap/Wait在实际使用的typed leaf先拒绝；
本片没有动态Wait syscall、demand pager或应用typed Ready。generic current/return只
接纳正常Dynamic，终止回复保专用复核。外部IRQ仍完整消费合法wakes，终止模式不preempt。
scheduler、active Yield/Wait source/target、fault successor与idle resume均沿同一subject
证明，publication exact tuple和Life VM switch没有被owner bool替代。

原operation-local enum改名PreparedGenerationD90，Dynamic持MaybeUninit，原字段producer
直接写scratch payload。未手工计算Rust tag/payload offset，未制造未初始化T。所有读取
Dynamic payload的投影均unsafe且要求matching prepare成功；实际payload独立核无Drop。
prepare Err沿原stop，部分payload不读/不arm，不把WRITING当CONSUMING清空；成功后
才全组publication/wakes/successor、revalidate/current/handles/trap和AS预检，切栈后
一次in-place consume。dynamic prospective Root为None；原inactive by-value入口仍只收
Root，不以该rename代签第6项。Source coverage=None仍拒无覆盖SourceReserved。

审查发现与修复：v14虽完整1539PASS，新增夹具在安装自引用raw owner之后仍按值返回/
解引用Box<Storage>，稳定地址不能替代当前pinned标准库列出的Box/raw别名合同。
参见[Rust Box的unsafe约束](https://doc.rust-lang.org/stable/std/boxed/#considerations-for-unsafe-code)。
该问题属于新增Host证据，不追认Guest或生产global storage已失败。修复仅在cfg(test)：
init前Box<MU<Storage>>::into_raw，唯一小guard只携raw指针和init标记，四测试只从原raw
base投影；init返回才标记完整，末尾分别以原MU或完整Storage回收。曾错误断言整个Storage
无Drop，v15真实1535PASS/4FAIL；原resident/boot确有条件析构，最终guard保留它们的原Drop，
不以MU回收跳过已初始化payload。独立读取修后guard及原Drop，未见其他必须修改项。

4项真实组合在同一稳定FormalRuntimeStorage内，用原三根fixture提交真MM Ready/handoff，
原MC/Life/Resident/Object与同一个Endpoint/Wait/Invocation/Reply namespace，沿五页backing、
实际AS+metadata IPC Move和owned StartCommit建立System child；临时fixture Endpoint
按原owner关闭，没有移动Life/VM或复制arena。policy/issuer、F2 transport身份、FakeHS及
direct owned commit仍是明确有限输入，不代签生产PM typed Permit IPC、完整assembler或HS。

实际核验包括：Permit observation Close/LA撤销后System generic current仍成功；原scan
经Roots再回child、两subject的Yield和Wait target VM预检及错SATP拒绝。Roots中段仅核
Life exact current，有限三根fixture不签完整PM/MM角色trap。idle场景把三个Root与child
沿真实WaitCore/publication置Waiting，再以真实readiness batch恢复同一child/current/frame，
拒wrong generation/thread/SATP。terminal在Active、Unhealthy、真实MM D90→MC Revoking
下执行原scratch prepare/revalidate/arm/consume/freeze与successor/真正全Root Waiting后
的idle；Exit/Fault的canonical cause/actor/status均核。实际PM测试保持child Ready/Live，
由原inactive idle PM D90后核scheduler ProcessExiting，而physical helper仍可证明原child；
这明确证明第6项inactive child freeze尚未实现，不能声称已清理全部动态进程。

最终五门经独立request/receipt/log/实际artifact核验，归一化600项输入全等：host-v16完整
formal1539pass/0fail/5原ignored/0filtered，四项genuine Runtime均ok；default-v2完整
1166pass/0fail/4原ignored/0filtered。两配置不相加为不同测试数。C4无test lib check、
pinned nightly生产RV64 check及release lib codegen均RC0。Host唯一JSONL测试产物
fresh=false，实际程序68424608B，SHA256
`b45364c13c1e447aa9dae9de479363e87728fe1ed27276ab66f1cc2eb68707d5`，
receipt `a5ba667dff67ea5a0e8842151299e5dde5a0f06f3b19b55135070d946bea0b3d`。
request `13347b03f1e399d62294b0d05958126713f42063aee76549524f2bc2fc2b978a`。
完整五门pins、各编译/夹具失败及v14历史PASS均见[实施证据](20261017-ordinary-dynamic-runtime.md)。

release lib实际ASM/LLVM及类型日志已独立核pin；ASM为17285005B，SHA256
`7347bbfc670bc656b074b388cbd1f46207e1fb80971aa8f67caaf25bf493c0ae`，
LLVM为57424576B，SHA256
`6dc3a75f4c339af4dc56ee2f7b2cafa3b38bb3b4c5c0902b76f156de63387036`。
实际.stack_sizes的quad/ascii ULEB128逐项解码与报告相符：Life producer8912B、rootless
producer608B、post-switch tail352B、finish416B、Dynamic handler224B。handler LLVM只见
120/56B局部alloca，tag直接写原global scratch，未构造大Plan临时；后四函数无memcpy/
memset，Life producer仍有10个memcpy，不能宣称全链零copy。实际Dynamic18704B、
原MM和新enum均20336B、scratch25584B、FormalRuntimeStorage30896128B仅为该次compiler
布局；各frame不相加为全路径预算，不据此签linked机器BSS/bootstrap/runtime/restore53门。
实施清理v1保历史，最终v4清理v2记录缓存原allocated706560000B及103 dep-info保留；
这不是净释放量，review未执行清理或任何产品构建/测试/Git。

本片机制有限接纳，尚未执行CSR、汇编切栈或Guest；原hardware gate源码保留不等于
硬件恢复已验。handoff第6项PM后inactive动态freeze、第7项原IPC reclaim动态候选与完整
物理尾、第8项Native20完整producer/实际SYSTEM-NORMAL资源门/Guest仍开放；完整Root
角色trap、生产PM typed Permit、typed应用Ready、登录/shell、`/app`/`/deps`及F1/F2/M1
未由本片关闭。原engineering父任务保持未完成，review仅维护既有四账本。


### 2026-10-17 PM D90 后 inactive 动态冻结独立复核

从efc0cbd8接续handoff第6项，仅接纳实际PM D90后的inactive kernel动态System冻结。
按[handoff](../handoff-20261017.md#接手顺序与架构控制点)逐项核原事实、caller与失败路径，
完整读六源diff及原Life/MC/publication/WaitCore周边代码，未确认新的必须修改产品缺陷。
交接文档一处仍称Live iterator/恢复退出caller未交付的过时描述已反馈实现方修正；
它不构成另一个运行时缺陷。精确运行、失败历史与原工件见[实施证据](20261017-ordinary-inactive-freeze.md)。

原PM-dead proof从Root selector原样提取，核完整published health、Unhealthy及原PM
termination的process/epoch/AS/context，不由unavailable位或user gate失败推断死亡。
Life先验证全部原Live槽，再借原槽枚举；Runtime完整遍历后才给首candidate，实际Root
走完整terminal StartFact且拒已终止仍Live，非Root System走原AS-owned lease/Life/MC/MM
lineage。User或membership矛盾拒绝，没有静默跳坏后槽或第二owner列表。kernel prepare
固定Killed/Kernel/ProcessExiting，Source coverage=None，原无覆盖SourceReserved拒绝门保持。

新步骤位于原inactive循环的PM D90之后、Root completion/Root D90之前，每步只冻结一项。
原enum与future wakes均直接写局部MU槽，只有prepare成功才投影；所有Result/revalidate
在D90效果前。Life原freeze已经核publication exact WaitId、WaitCore、Fault与provider
Closing，沿原同门in-place commit及future wake发布，不新增第二freeze token、global
scratch、current tuple或用户恢复。MM selector拒Live child；已ExitPending/Reclaiming的
payload由原ordinary_creator_retirement_ready要求terminal+ACK，并在原final root wave前
以preflight_retire阻止MM退役。没有把freeze当成IPC/D130/backing/lease/completion完成。

独立核source-final-v3的600公开输入：6变、594与efc0不变，六源12hunk在内存逆向后
逐字节恢复写前pins。最终patch26820B，SHA256
`96df52094f462df07193a63496616a71ffcfe38945cd37fe6279efe84e1f5df1`；inventory97136B，
SHA256 `465f5018396c6f0c88365b0b83511820864cefbb4189390765470a1aea329fa6`。
新增两项原Auth Live枚举测试及一项真实FormalRuntime多场景测试，原测试无修改、删除或
ignore变化。后槽七种身份漂移在暴露首fact前拒绝；Runtime实际Ready/Waiting child、
Permit Close/LA revoke后冻结、MM先死的Revoking lineage、PM仍Live时unavailable拒绝、
Running拒绝均执行。新增第四场景以原readiness与publication真实wake改变Waiting后，
旧D90 revalidate拒绝且child仍Live，fresh prepare才冻结；原MC ready=false及实际
preflight_retire WouldBlock直接证明未回收ExitPending child不能使MM退役。

五门request归一到同600最终输入，均source_stable/RC0；独立核request/receipt/log及
保留实际工件hash，Host JSONL各仅一份对应features的fresh=false libtest：

| 最终运行 | 实际结果 |
| --- | --- |
| host-v5 formal-m1 | 1542pass、0fail、5原ignored、0filtered |
| host-default-v2 | 1168pass、0fail、4原ignored、0filtered |
| host-c4-v1 | 无test C4 lib check RC0，无harness |
| rv64-check-v2 | pinned nightly生产formal-m1 lib check RC0，实际rmeta已核 |
| rv64-codegen-v5 | pinned nightly release lib实际ASM/LLVM代码生成RC0 |

formal实际程序68533632B，SHA256
`9399ca836e9ed332ba6b729f78842427f8e80414ff0cd0a34a4a77181dd7fb22`；receipt
`b5f84beb4ce4d1a819219a5535508198cb635d36db8714f7f75433f44c98683b`。
原stable/offline/locked、32MiB Host测试栈、jobs2与incremental0保留；RV64仍固定
nightly-2026-07-20、自定义target/build-std，未调整ABI、profile或生产容量。

独立读实际release ASM17311883B，SHA256
`64a85d41dcdb32ccbb4998f36bc08883c10e3f82b74548b3585c3c0a81b79c5a`；LLVM57514921B，
SHA256 `c2ce138d30fe976521b7528e59daac1fe0b6540c86906026b8a9f54e2c2d8e24`。
逐条解码2589项.stack_sizes的quad/ascii或byte ULEB，并按八个exact symbols核frame/
calls：inactive24496B/2 memcpy、selector384B/1 memcpy、caller32B；Life8912B/10 memcpy、
rootless624B、terminal tail336B、finish448B、Dynamic handler224B，后四无memcpy/memset。
LLVM确认新inactive函数只余196/196B StartFact片段copy；v4的3728B future临时已通过
复用原into producer消除，不存在20336B enum/16项AbortPlan整体copy。实际类型仍为
Dynamic18704B、原MM/enum20336B、scratch25584B/align16、storage30896128B/align4096。
这些是本轮lib布局及各自frame，不求和冒充完整调用链或最终linked BSS/53门。

Host-v1/codegen-v1的E0277 error mapper编译失败、后续PASS及v4 emitted临时发现均保留，
最终以v3源和上述五门认定。review仅维护四份既有账本，未运行产品构建/测试/Git/VM或
清理缓存，未读取或hash私钥/opaque Source。实现方清理回执由实施证据追踪。

本片第6项机制有限接纳；Runtime后槽Root/MC损坏矩阵不是本片新增执行覆盖，原三根
policy/issuer/FakeHS/transport/direct owned commit限制仍在。Host不执行CSR、汇编idle
栈重置或Guest。第7项原动态IPC/Device候选与物理尾、第8项完整Native20 producer、
SYSTEM/NORMAL53门及Guest继续开放；完整PM typed Permit/Root角色trap、User/typed
Ready、登录/shell、`/app`/`/deps`与完整F1/F2/M1未关闭，engineering父项保持未完成。


### 2026-10-17 动态进程回收与 completion ACK 独立复核

按[handoff第7项](../handoff-20261017.md#接手顺序与架构控制点)核原候选、typed IPC/Device
receipt与物理尾；规范单一权威仍为architecture/interfaces，不另造spec delta。本片从db7b
有限接入动态System退出候选，不关闭完整第7项。源码、运行与失败历史见[实施证据](20261017-ordinary-dynamic-reclaim.md)。

原Life先验证全部bound ExitPending/Reclaiming槽，再借原槽枚举。Runtime先保原ledger
Root eligibility/Unhealthy全代D90门，再核actual membership与subject双向一致；Root
精确匹配canonical termination，非Root System由原MC retained_ordinary_slot核captured
control/MM四字段与完整Active/Revoking事实。退出payload核原Frozen layout/seal/process/
ServicePager，或StartFailed producer与同Process，或Detached reclaim witness的exact
process/exit/epoch/prepare/layout digest。不要求旧Permit开放、LA有效、MM或child Live。
IPC/Device/dynamic AS共用全表验证后才选择效果，不新增owner表、generation字段或游标。

独立审查确认并推动处理的边界：

- 原BootRoot subject在形状验证前过滤，会使损坏记录消失；现先保留bound事实，交Runtime
  actual membership核Root与child双向矛盾，坏后槽不能被首个合法Root候选掩盖。
- 原context/AS同时缺失即跳过，遗漏仍requires_address_space的真实退出记录；现明确拒绝。
- 新StartFailed退出checker最初忽略AS原producer证明的是哪个Process；现DraftBound分支
  显式核同Process。隔离反例保持A的真实lease/AS/aborted Permit及原producer成功，仅将
  另一个实际退出B改成自洽声称A的AS/context，B仍须StalePermit，未用破坏A证明代替新join。
- 原dynamic尾在真实closure/MC退役后无条件ACK普通进程，违反
  [D130-K](../../../../docs/decisions/D130-address-space-reclaim.md)及
  [completion handoff合同](../../../../docs/architecture/execution/startup-and-exit.md)。现删除
  提前ACK，资源关闭后保原CompletionPendingAck。独立工程项
  ORDINARY-DYNAMIC-COMPLETION-ACK-01仍开放，追真实PM交付/DeathJournal/typed exact ACK。

PM生产入口当前仅boot permits与ordinary Start服务/idle，正式Process分支和Native
helper未提供本次所需completion consumer证据；不由名字无命中断言整个仓库不存在。
PM必须先接收并写入有界DeathJournal再ACK，BootRoot ledger例外不能给普通child使用，
PM死亡也不能被当作日志已写。删除越权提前ACK关闭了该偏离，未代签完整交付。

新增六项实际测试，原test roster/ignore保留；共享genuine helper仅增加新场景分支：

- Life两项核BootRoot shape先验证、合法首记录/坏后exit，以及None/None仍requiresAS拒绝。
- World两项在各自同一原authority namespace验证TerminalActive/Revoking与A/B StartFailed
  隔离。关闭Permit/撤LA后，真实rootless D90与D130 Frozen/Detached均核captured owner；
  自洽但不同package的实际Life context不能替换lease。该World原五页（Output0–1、
  Private2–4）逐项沿原typed producers及有限Host gateway完成Release/ACK、PublishedD90
  closure与MC退役。ack前false且allocator跳过原槽，随后夹具手工ACK；不证明PM日志。
- Runtime IPC同一Storage执行sticky零Endpoint与真实Pending Invocation两场景：缺receipt
  时D130等待，原wake admission拒绝保pending事实，fresh step产生ProviderDead/真实
  receipt后实际D130进入Detached；后续whole scan接受原Detached witness。三种损坏
  context均使三driver返回错误，Root前缀未提前消费；Device当时IPC未齐，不能把该负例
  夸成三driver各自完全隔离的损坏矩阵。
- Runtime Device由受控HS lease grant经原install_device_live形成sticky obligation，缺
  generation owner拒绝；受控quiesced/released grant驱动原DeviceAuthority journal，
  原生产closure分支实际铸造并消费driver/exit/nonzero-count receipt，再放行D130。
  这不证明生产transport的Begin/Stop、真实DMA quiesce或外部HS执行。

Runtime只执行至D130/Detached；World五页闭环与它没有共享owner namespace，禁止
拼接签成同一生产Runtime的Release/ACK/closure。原Root三根policy/issuer/FakeHS与
direct owned commit等有限输入保持。没有伪造成功receipt或放宽原producer以通过测试。

独立核600公开输入与最终v1精等：7源变化、593与db7b相同；七源23hunk内存逆向后
逐字节恢复before pins。patch49151B，SHA256
`63c75161cfa80823d49848beff44828eb3cbc35c94d535adc472d37cd68f162e`；inventory97348B，
SHA256 `ae574cb55cc3e03d6fba60fd44a002ae73455c8ece50a7d10d2acbe2e2bbd075`。
五门request/receipt/log/实际工件链均独立核hash并归一同600源，source_stable/RC0：

| 最终运行 | 结果 |
| --- | --- |
| host-v5 formal-m1 | 1548pass/0fail/5原ignored/0filtered |
| host-default-v1 | 1170pass/0fail/4原ignored/0filtered |
| host-c4-v1 | 无test C4 lib check RC0，无harness |
| rv64-check-v1 | pinned nightly生产lib check RC0，actual rmeta已核 |
| rv64-codegen-v1 | pinned nightly release lib实际ASM/LLVM代码生成RC0 |

formal实际程序69380720B，SHA256
`138c354f4fa67ba9c6f4026773d237320c1c271537e30be3c1f14705c36db079`；receipt
`db16d64b6f39a0e5f541d77efc46576f3e63ae2e7b8f01cef90c41c65bcd306f`。Host JSONL各为唯一
对应features的fresh=false libtest；沿原stable/offline/locked、32MiB测试栈、jobs2及
incremental0。RV64沿原nightly/custom target/build-std，没有调整profile/生产容量。

actual ASM17361275B，SHA256
`0f02bb64cc50b8304b4dca8a733a19a9d4eaf382d50c288b78e1aef8e8022287`；LLVM58047150B，
SHA256 `992672d0b68c694692e78b8d77fa65c01be4a17b11fbe1e10934bd4b88d7f029`。
逐项解码2593条.stack_sizes ULEB并核13个exact emitted symbols/calls：共同selector
5360B/14 memcpy、IPC14512B/14、Device2896B/5、dynamic AS方法2592B/4；其迭代closure
另为48B/2，不能拿closure冒充方法成本。inactive24496B/caller32B、原Life8912B/10、
rootless624B、tail336B、finish448B、handler224B；后四无memcpy/memset。实际Dynamic
18704B、MM/enum20336B、scratch25584B/align16、Storage30896128B/align4096不变。
这些仅为本次lib各自frame/type，不能相加冒充完整图/最终linked栈BSS/SYSTEM-NORMAL53门。

v1编译5错、v2 caller/provider身份夹具缺失1FAIL、v3 Device import编译失败、v4 deadline/
Permit夹具2FAIL保留；最终v5修正原夹具而非削弱gate，完整PASS不抹去历史。review仅
维护四账本，未做产品构建/测试/Git/VM/缓存清理，未读取或hashkey/opaque Source。

本片有限接纳，未完成的第7物理尾继续推进到同一Runtime原lease的五页Release/ACK、
PublishedD90 closure、MC退役与PendingAck；真实PM read/DeathJournal/typed ACK、生产
Device gateway成功、完整13根producer及SYSTEM/NORMAL53门/硬件/Guest仍开放。
User/typed Ready、完整Root/PM/MM trap、登录/shell、`/app`/`/deps`和F1/F2/M1均未关闭，
原engineering父任务及新completion交付子项保持未完成。


### 2026-10-17 同 Runtime 物理释放尾独立复核

基底79633b6b1405aab32294b92a8f0c6e2be36515a0，只扩展两份test源码，未改生产实现、
ABI、容量或transport。本次把前片两个独立namespace的证据推进为同一Runtime原owner
机制；不把有限Host transport升级为生产HS或Guest验收。逐项依据原handoff第7项、
startup-and-exit的typed IPC/Device→D130顺序及D130-K，父项和
ORDINARY-DYNAMIC-COMPLETION-ACK-01保持[ ]。实现证据见[同Runtime物理尾](20261017-ordinary-runtime-reclaim-closure.md)。

**逐项执行链与对抗性核验。** 原builder从同一FormalRuntimeStorage的Life/MC/Fault/
resident/objects及原IPC Move建立AS-owned lease；原五页为两个Output和PrivateImage/
ZeroedPrivate/Stack，不拼接新World。返回FnOnce捕获原raw target、fact/key/AS/页数组及
owned Rc/gateway；callback实际调用时才短投影Life/MC/resident/objects，未捕获builder
既有mut引用。allocation存活、独占inactive gate和同process/exit/AS真实D130绑定的
unsafe条件已注明；原init前into_raw、成功后末尾执行Storage Drop的guard保持。

原两个Runtime测试的body确有扩展，原98/27 test roster、ignored及其他测试未删减。
IPC sticky零Endpoint与pending Invocation两个场景延续真实receipt和原wake预检拒绝
无effects；Device场景延续受控HS grant经原DeviceAuthority生成的typed receipt，vacant
production transport仍拒绝。三个场景都先实际D130，随后调用同一原backing callback：
原cursor恰好给出五个不同原page；Output用真实cache Release proof→cursor commit→
Close/owner retire，Private用原cleanup transaction/Preserve Released proof→cursor
commit→原terminal/ACK→owner finish。五页进度逐个5到0，所有Private Preserve/virtual
operation Acknowledged、initial_backings_complete=true，未合成成功receipt。

本片loss分支位于Preserve Released之后，第一次实际命中Acknowledge：真实HS adapter
已成功处理后丢弃reply，不提交producer；再次cleanup_step精确返回原action/request，
原cleanup exit和cursor progress不变，再沿同一adapter重试取得原typed receipt。
这里只签一次ACK成功回复丢失，不声称分别覆盖Release与ACK两种loss。

callback末尾仍要求MC retirement-ready=false、无CompletionRecord；callback结束、
短投影释放后，真实dynamic AS driver才调用原PublishedD90 finalizer，记录同一AS closure
并退役原MC lease。三个CompletionRecord均与原完整TerminationFact/process/exit精等，
kind=PublishedD90；原finalizer exact replay返回同一事实，driver再调用无剩余进度。
保持CompletionPendingAck、completion_acknowledged=false；实际allocate_draft跳过原
Process槽，completion仍可读且未ACK。没有fixture手工ACK，也未冒充PM写DeathJournal。
这补齐同Runtime原typed owner机制，不关闭D130-K的真实交付子项。plan中原Oct16
认可机械owner ACK的三处历史裁决已明确撤回，以Oct17修正及现行D130-K为准。

**最终源和五门。** 独立逐项核600公开输入：2变、598同；11566B patch在内存精确逆向
恢复before两源。两源实际pins：

- lifecycle_ordinary_transfer_tests.rs 171672B / 5c9f1105a78dee05588494016f8c7d85f6a6c4fb470dc4daaa7ae2cb18cff221；
- formal_runtime.rs 823784B / af6f92964122b108472b93661128b90d76a4b3ca0a7b13a3f365c90742877fec。

证据目录target/evidence/m1-20261017/ordinary-runtime-reclaim-closure-v1；
source-final-v1.json 97046B / 0b01696d929c2f635fab459c0004f85a01cc45a4f083ab021cdc1ca26d6efa54，
source-final-v1.patch 11566B / b0db33f185d0efd45241204549f7119bb94da7d58a8085ccf62e07699bf6ab93。
五request归一后精确同600最终源；独立读取actual stdout/stderr、cargo artifact/build-finished、
实际保留工件并核bytes/hash，不仅依赖receipt结论。沿原offline/locked、jobs2/incremental0、
Host 32MiB栈；无过滤或预算放宽。结果：

- host-v1 formal1548/0fail/5原ignored/0filtered，实际两扩展测试均ok；receipt SHA 4d2fd8e8a7394e083b2b1119387d26b42f5b9168d6babaf3c13936400936e67f；
- host-default-v1 1170/0fail/4原ignored/0filtered，receipt SHA 83b557f9954c61cb3de627c9bdc7b3dfe562da8a197c7142742ffa08e373efa6；
- host-c4-v1 no-test C4 lib check RC0，receipt SHA 0c65421c810468161e6a141efb866a58133928e06666a84884a46448159f29a1；
- rv64-check-v1 pinned nightly生产lib check RC0，receipt SHA 3d85c8bd3411798e052a17196d9bfa6fcb6e94e7c43daafbbc6ebcd038fabf80；
- rv64-codegen-v1 pinned nightly release ASM/LLVM RC0，receipt SHA 87231072c438d09e330c86b7e56480a1705916527e69d2e35f6635dfea15330c。

实际formal执行工件69451840B / ed4a87ab6929deab51a3e27d043f7714342a7f1a0573dfcc0643790d6fd60fd9；
default44346352B / 1a20cefb9b3d9932d08b6e2f266f4328140211d2634ae438431c441cd1df6fe9；
RVcheck rmeta10792904B / c6ead3f33f8f18ec9608bd5d27d754d5e3e3b4c4a607d60e079d5fbbcbd86a75，
三项cargo均fresh=false。首轮通过，没有以新成功覆盖本片失败。实际ASM与7a逐字节相等，
LLVM只有6条metadata行变化；重新解码2593 stack records/13 exact symbols与5类实际布局，
不能以单库局部frame/type代签完整图或SYSTEM/NORMAL53门，详见[容量接续](20261014-ordinary-phase-capacity-review.md)。

有限接纳本片。callback通过有限Host adapter直接调用原typed backing producers，未实际
执行BootRuntime固定production transport；受控Device grant不证明真实HS Stop。真实
PM read/有界DeathJournal/typed exact ACK及日志满/丢回复、完整13根producer、机器资源/
硬件/Guest、第8项、User/typed Ready、登录/shell、/app与/deps、F1/F2/M1继续开放。
review仅维护四账本，未运行构建/测试/Git/VM/清理，未读取或hash私钥/opaque Source；
保留实际运行证据由实现agent维护。


### 2026-10-18 PM 空 Receive 与 Endpoint Wait 独立复核

基底11cfbe7821c53eb390a40ede22eba2039efdc3e2。继续按handoff第7项与startup-and-exit
的typed资源回收顺序、PM协调合同审查。确认生产前进缺口并推动最小修复；本片独立
有限接纳，完整active bounded progress另列ORDINARY-LIVE-PM-RECLAIM-PROGRESS-01，
D130-K真实权限/read/DeathJournal/ACK继续由ORDINARY-DYNAMIC-COMPLETION-ACK-01追踪，
两项及ORDINARY-AS-MOVE-PUBLISH-01/M1父项均保持[ ]。实现证据见[PM Endpoint Wait](20261018-ordinary-pm-idle-wait.md)。

**确认的调用链。** 原PM空Receive在WouldBlock/deadline/epoch的no-custody分支只Yield；
原Yield没有其他Ready目标时可选自身，直接restore。健康child D90若有Ready PM successor
同样直接恢复用户。实际资源pipeline只有resumable idle和terminal idle两个生产caller，
因此不能从该PM忙轮询推导健康代会进入IPC/D130/backing driver；7b的PM已死后手工
driver执行也不能补这一前进条件。formal PM原Wait分流没有Endpoint，误落child-permit叶。

**本片实际接线。** PM只增加本地endpoint_sequence；空Receive后重新取deadline，调用
原wait_endpoint_request，保存实际IpcWaitResult序号，包括readiness=0的sequence-only
观察。这样下一Wait不会反复使用旧0造成Immediate忙循环。deadline/epoch no-effect后
可重新取时钟；其他错误沿原fail-after-Ready。原已接收Permit的Wait/Commit/Close/Reply
unknown custody循环未改，不以新Receive越过未知结果。

formal健康PM的One/Endpoint分流调用原active_endpoint_wait；原叶以完整current tuple、
原ledger PM provider contract、current表snapshot、Receive|WaitReceive、route/package/
workspace、wait source/revocation、Ready/health/MM/handoff及VM/scheduler联合预检。
拒绝不发布WaitCore/AS/scheduler变更，真实Waiting后才走原target切换或resumable idle。
机器PM endpoint原grant已含WaitReceive；未扩任意Endpoint/fault-bit/WaitMany/
TerminalOnly，Native20/权限/生产容量不变，没有新owner registry或回收游标。

**执行证据的边界。** PM原ordinary_pm_empty_receive_yields_before_retrying按新行为改名
ordinary_pm_empty_receive_waits_on_the_same_endpoint_and_retains_sequence，扩为SYSTEM/
NORMAL×三种Receive no-effect×三种Wait结果；真实server通过mock trap执行，包括第一次
sequence-only17、下一Wait仍带17及request-level结果。新增route测试核两profile正控、
错profile/selector generation/provider/interface/revision/opset/package/workspace拒绝，
使用原生产HandleTable32；原SmallTable12未扩。该ledger是role/source projection，
不是实际PM-current Runtime。

新增IPC test沿原Endpoint/Invocation/Reply/WaitCore/Policy：先真实empty Receive，再分别
在Wait前原Invoke入队得Immediate、或提交Waiting后原Invoke产生exact wake，最后同call
Receive/Reply/Close；没有人工造readiness。它证明被复用的IPC机制。三层证据不能拼成
同一实际PM-current Runtime的Wait→VM→idle物理全链，尚无该整链Host行为或Guest执行。
若其他Ready负载始终存在或PM持待完成目标，仍须原bounded主动回收入口/真实exit观察/
公平前进，不能把空Receive窄修等同完整ProgressReclaim或completion交付。

**最终输入与验证。** 四源完整22368B patch已读，内存逆向精确恢复before；600公开输入
逐项匹配、4变596同。Kernel增加IPC/route各1测试，PM原测试重命名扩充；其他同名测试
body、原ignored均保留。source-final-v1.json 97512B /
26bf205e333e658ce655a1dbf2fe3954a2fcc50626449aaf313611be3f97aae9；
source-final-v1.patch 22368B / 929a9d49318142387e38aa822eea70f984968d9d5bf5335b249816e17c329df9。
本次before误复制7b旧test-only constraints/docs_scope，原件99056B /
8649897b9ee4aa0c93fb44c19a0d29923a1996d6bac3b1e0b3ec4f45cdb2755f保持，
独立registration-correction-v1.json 3100B /
99c69e01a453878b5f571373ddfd92c6e554d62d9a75623276c90d5337c2a28e明确撤回旧字段，
登记生产Wait修复四源/八文档与边界；不是将最终改动伪称原两源test-only。

证据目录target/evidence/m1-20261018/ordinary-pm-idle-wait-v1。独立核九request归一
精确同600最终源、source_stable/RC0，并读取实际stdout/stderr、cargo artifact/fresh/
build-finished和11个保留最终工件bytes/hash，未只读汇总结论。原offline/locked、
jobs2/incremental0、Host32MiB栈与pinned nightly/custom target/build-std保留，无过滤。
最终结果及receipt SHA：

| 门 | 实际结果 | receipt SHA256 |
| --- | --- | --- |
| host-v3 | formal1550/0fail/5原ignored/0filtered | 4abe140387c6c3d2c7d634a65a0c965dc9bbb36debc9111384478e96a6b22b30 |
| default-v1 | 1171/0fail/4原ignored/0filtered | 00d3cb159423a906f65ec632a1c61bee7973285acdcf7eb2c89c90226a6932f3 |
| pm-default-v1 | 18/0fail/0ignored/0filtered | 23e23a897136feb7987aacbf8214d7010bbebf2599b546ac159ff5e5a5a06a65 |
| pm-c4-v1 | 18/0fail/0ignored/0filtered | 55cfd80d67c8fc606f23432e45931b2885d707d48d7375a7d4e4bc0fc3cea362 |
| pm-m1-v1 | 11/0fail/0ignored/0filtered | 7a7ff4cf9764b98914039f308e8f161ccdfe16d381abeead65e64fe0e48eebc1 |
| host-c4-v1 | no-test lib check RC0 | 14718c91278e0b32f7a073f4460bfcd70eaea0dbb0df8164a814ec5edabe9d8d |
| rv64-v1 | 生产lib check RC0 | d9ecf0a4dd4b15be32b0ce6c57ef9cfce6d0a5874602a328179ff99e2b332755 |
| codegen-v1 | Kernel release ASM/LLVM RC0 | 9725cbfd3c590ecaa11ca0bbca30ab7ae3673786913a54a57fe34c42fad158f7 |
| pm-codegen-v1 | PM release ELF/ASM/LLVM RC0 | 1aa8e27a0d1eae98a6568a88edaac016cfcf8fb9690547383a7d3977a51aa257 |

实际formal工件69471920B / 5bc5ed42d5fc805e12c5f65bf5ea0b0a710482ef4d996d974bb76009c9f4c72a；
PM M1实际1498608B / 02ef3056a3d7ee14017b0b87679985aeb87d6534227a8dee7b7716925d2ba3e4。
host-v1仅前三源1549pass是中间态；host-v2新增IPC测试误用Empty/observed_sequence导致
两个编译错，保留原失败日志，最终v3使用原WouldBlock/readiness_sequence且全量通过，
不覆盖失败。不能以v1或v2替最终四源。

**本轮实际成本。** Kernel实际ASM17361589B /
b9d2aa857d28b87c9a7d7da28c44a18c5964cf907fecabc7431c2641449300f7，LLVM58048416B /
eb4ec06fc1b50e0e009ec9694ad6c58354681b0d5ae200137009b3a981367586。
枚举2593 stack records，独立ULEB核17个exact symbols及calls/memcpy/memset、五类布局，
report7229B / 3cf8d03b425f4df0f28d0550f9997b2d01adf187e53799e0a9e75e896e99e1af。
本片涉及formal_handle_wait160B/0memcpy、active_endpoint_wait3104B/16、
endpoint_wait_commit2304B/10、resumable_wait_deschedule112B/0；没有把单帧相加作完整图。

PM实际ELF64320B / 1d8e63d8b1d9d58507b2f41d158a2d8396690061f24231c560a074d2b6f5e1cd、
ASM45614B / b248090274251c150f81981425f1f5aa9644f8a2bfbb550644c11ebd75edfbdc、
LLVM216846B / a0db82df6ebb99448c904d012a5a0e1013dd4ea91f55588517848e762737aa96。
按原PM producer flags、非alloc build-std实际生成；独立核binary-crate六个exact symbols：
serve1504B/66calls/1memcpy，pm_main624B/52/0，entry272B/3/1，fail-after112B，
fail-before144B、unwind0。逐项读ELF type3/RV64/section/load segments，与report10714B /
40bdd3a4cf4f9c449f43121efaae989060431be6ed90e128524981ce4c483edd一致。
.text33286B/.bss400B；linked ELF的.stack_sizes569B不是binary-crate六记录或全调用图预算。
这些仅component/local证据，不签完整Native栈、linked Kernel BSS或SYSTEM/NORMAL53门，
详见[容量接续](20261014-ordinary-phase-capacity-review.md)。

库存勘误：上一片7b文字记录formal_runtime为98个test，提取器漏掉#[test]后另有
#[should_panic]的formal_reply_commit_rejects_sepc_drift_after_preflight；正确前后均99。
此为库存计数纠正，不改变已留实际1548/1550 harness结果，旧历史bytes保留。

本片无剩余源码mustfix，有限接纳空Receive调用/路由修复。完整active reclaim、
completion权限/read/PM有界DeathJournal/exact ACK、生产Boot/Device transport、
13根producer/机器资源/硬件/Guest、User/typed Ready、登录/shell、/app与/deps、
F1/F2/M1仍开放。review仅维护四账本，不运行构建/测试/Git/VM/清理，不读取/hash私钥、
opaque Source或private handoff；原运行/失败/清理证据由实现agent维护。


### 2026-10-18 PM target capability 与 Native21 独立复核

**有限结论**：基底 `2c0452ee9098fbbdedae1116314d8726442d027a`，仅签收 handoff 第7项的原Permit派生目标能力、core exact replay、typed observation Close 与正式RV64接线。依据仍为 [D130-K](../../../../docs/decisions/D130-address-space-reclaim.md)、[启动退出合同](../../../../docs/architecture/execution/startup-and-exit.md) 与 [Native21](../../../../docs/interfaces/kernel-abi/native-abi-v21.0.md)。`ORDINARY-DYNAMIC-COMPLETION-ACK-01`、`ORDINARY-LIVE-PM-RECLAIM-PROGRESS-01`、AS publication父项及第7/8、F1/F2/M1继续开放。实现的完整边界与失败回执见[本片证据](20261018-ordinary-pm-target-capability.md)。

| task/spec控制点 | 独立核对的实现与证据 | 验收边界 |
| --- | --- | --- |
| PM目标授予权来自原handoff，不来自PID/ProcessSelf | Runtime先核actual current PM完整execution tuple、原ledger generation/role/local source与owned unique/unpinned ordinary Permit；fresh再核retained AS/MC及完整WorkspaceGeneration。通用Life intrinsic实际调用拒绝operation4 | 正式PM/current/Unhealthy route只有源码/RV64与emitted；没有Host实际PM-current联合执行 |
| 首次issue与重试必须同一个目标观察 | 原PermitSlot内24B witness初始化/Consumed/Aborted/finalize保留、真正recycle清除；Prepared issue失败先于任何发布。表满、foreign workspace、terminal未缓存首次claim拒绝均有实际core测试 | fresh仅Prepared；Receive已terminal、未交付PM前cancel等uncached目标的死亡交付仍未完成 |
| target物理终态不能使已授予观察失效 | 原typed Permit Receive后Acquire，Published及真实CommitDeadline→StartFailed两路径沿原五页Release/ACK、各自closure与MC退休；fixture机械ACK后同Process槽generation+1仍返回原PM-local raw/epoch | World provider是原MM actor；手工completion ACK只为机械复用，不证明PM journal。新cap未与nonempty Device联合执行 |
| 不得复制/洗掉right/转交协调权 | HandleTable最终Close/Restrict/Duplicate及原request/result/initial reservation边界按Process+Coordinate bit拒绝；实际same/cross request四mode零effects/retain/release | source gate覆盖全部transfer；不将每个wrapper都说成新增联合执行测试 |
| typed Close只移除本地观察 | canonical Coordinate-only grant/right4，deadline/budget/delegation/revocation0；Close不查target arena、不释放target lifetime、不ACK。已Close/本地slot复用后Acquire不补发；permit回收后cap仍可独立Close | PM自身D90的原final-close plan和Life Process分支也不查旧target，可源码闭环摘观察；未实际执行新cap+PM-D90联合 |
| ABI与SDK必须严格 | exact Native21、Requirement v4完整正文改21，原Self known mask3/StageSelf Snapshot不扩权；SDK拒绝错kind、零epoch、保留非零；新Shared shape test与SDK test实际通过 | 没有completion read/ACK/ProgressReclaim opcode，PM server尚无Acquire caller |

这里执行的是保存首次tuple作oracle后的core cached/exact replay；没有模拟ecall回复丢失或PM客户端Unknown状态机。PM后继必须在Acquire-before-Commit后实际保有cap跨Reply/endPending，按完整CompletionRecord→有界DeathJournal→exact ACK交付，不能临时塞入Pending后丢失raw，也不能靠立即Close代签。资源关闭继续保CompletionPendingAck；没有新增Runtime自动ACK。持续Ready负载下的主动有界前进与真实ExitOperationId观察仍属原开放项。

**冻结输入与测试完整性**：原600公开source/config扩充5个Shared wire，再在改动前封存86个受影响Native fixture artifacts及machine catalog，形成692项（689现存、3个注册删除）。最终99变化/593未变；3删除仅是被真实LLVM替代的旧integrated-assembler records。final-v5 JSON为128046B/SHA256 `36f59c1fa7fe26707f123899314adc19e5387d3782ed0dc6757ef32f07d373e1`；233843B patch为 `cd0d969bfd1d8f413f22d413bcbf43e3fdf025bfc9254dd6e43326b0f7264808`。40个text部分按原byte/LF及无末尾换行逆向；59个binary部分独立解Git base85/zlib/delta、118方向块，均正反恢复exact base/final bytes/SHA及Git blob。两个无NUL的32B public key被Git当text处理，未误用UTF-8或Unicode splitlines。没有读/hash私钥、opaque Source或raw disk。

15份改变Rust源的声明475→482，新增5个Kernel与2个Shared/SDK tests，无删除；原ignore1、should_panic1保持，formal_runtime仍99个声明。旧ABI断言/golden与原genuine fixture helper有已登记变化，不能说旧测试体全部未变。Shared wire各只在offset36/1712由20改21，fictional对象/interface hash不重定义；18/19负控保留并增加20拒绝。LLVM原producer最终四次RC0，双content的14份self artifacts与3份完整source records逐字相同，83份当前artifact逐字安装；119个Rust source输入的producer快照与最终相关源相符。README当前83行bytes/SHA也已逐项核。机器catalog仍两action/268B，使用原RawStore ObjectId/commitment及完整source selection；公开fixture signer更新，不代签13根机器producer。

**实际最终门**：18条命令均join同692冻结输入，17条RC0；唯一RC101为下述既有单C4配置。独立核request SHA/source map、实际stdout/stderr、各harness与141份保留工件（562432727B）的bytes/SHA；不是仅接受summary。Host测试没有过滤，原ignored保留。

| 最终配置 | 全部harness合计 pass / ignored / filtered |
| --- | --- |
| Kernel formal / default | 1555 / 5 / 0；1174 / 4 / 0 |
| Shared default / all features | 439 / 0 / 0；684 / 0 / 0 |
| Runtime SDK default / C4 | 20 / 0 / 0；76 / 0 / 0 |
| system-services default / 正式C4双feature | 332 / 0 / 0；456 / 0 / 0 |
| packaging default / all features | 各437 / 27 / 0（lib各203 / 23） |
| PM C3 / C4 / M1 | 18 / 0 / 0；18 / 0 / 0；11 / 0 / 0 |

另no-test C4 check、固定nightly RV64 Kernel/SDK check及actual release codegen均RC0。Shared/package数是全package integration/doctest合计，不混成lib数。Host的32MiB测试栈不代表生产栈验收。原历史compile失败、错误Aborted-Close新断言、旧wire/topology/descriptor、Native corpus失败、catalog辅助脚本漏alias/错hash domain、独立golden probe与fresh codegen缺type stdout均保留，后继修正未覆盖旧失败；没有以减少roster/容量或放宽checker换取通过。

**新增确认债务**：`ORDINARY-SYSTEM-SERVICES-C4-TEST-CFG-01`保持开放。base及最终的lib.rs中assembler_ordinary需C4+package-verification；assembly_runtime.rs却仅按C4 include其测试，造成六处E0433。原单C4 final gate `services-c4-v3`确实未产libtest，正式双feature456PASS不覆盖它。当前只记录，后续独立修feature测试边界，不混进capability产品改动。

**成本与剩余验收**：actual codegen-v5的2598条stack记录、20个exact symbols与7类布局已独立解码核对，旧17项frame/call/copy数不变；Acquire224B/8calls/0copy，typed Close112B/3/0，PM caller1728→1776B、47→60calls、copy仍5。dispatch helper在实际PM caller内inline，LLVM alias scopes可达，不等于零成本。PermitSlot344→368B，witness与Option均24B/align8；FormalRuntimeStorage仍30896128B/align4096属于结构对齐观察，不能签linked BSS或完整机器预算。详见[局部成本复核](20261014-ordinary-phase-capacity-review.md#2026-10-18-pm-target-capability-的布局与局部-emitted-成本)。

源与root文档冻结后仅作本次四账本CAS。提交前111个原stage路径（108文件+3删除）已核bytes/SHA与Git blob。原Gate/日志/fixture/emitted均保留；实现agent的owned-cache清理回执记毛移除2068520960B而非净节省，reviewer未执行清理。生产Boot/Device transport、真实PM read/journal/ACK及公平progress、新cap与nonempty Device联合、完整Native21 13根SYSTEM/NORMAL53门、Guest登录/shell/普通应用与/app /deps仍不由本片证明。


### 2026-10-18 单 C4 测试配置独立复核

基底f508d954，本片仅将assembly_runtime原cfg(test)中的assembler_ordinary_tests include条件对齐lib.rs被测模块既有的双feature边界；产品行为、依赖、ABI、测试体均未改。独立核对689份公开输入与单hunk patch，688份未变；原单C4六处E0433失败request的有效输入与before一致，失败历史保留。

独立读取三组整lib request/stdout/receipt及保留actual工件，default332、single-C4 433、dual456均RC0，0failed/ignored/filtered；所有request与final源一致。default与dual名单分别逐名等于原332/456；single433是dual456子集，23项差集按既有模块条件解释，原include的1case/18mode未删。冻结三份Root blob的bytes/SHA及Git blob身份匹配；仅有限关闭ORDINARY-SYSTEM-SERVICES-C4-TEST-CFG-01，不推导生产回收或Guest完成。见[本片证据](20261018-system-services-c4-test-cfg.md)。第7/8项、真实PM completion读取、有界DeathJournal/exact ACK、健康代主动ProgressReclaim与M1仍开放。


### 2026-10-18 完整 completion 观察格式独立复核

基底d5819053，有限接受ORDINARY-COMPLETION-OBSERVATION-01。独立对照原CompletionRecord、私有closure getter和1280B绝对offset表，完整保留32 Option附件槽、三种AS details与可选IPC/Device；整数宽度固定，None/union padding/尾部为零，重复process/exit及context Process相等。数据解码不验证物理关闭真实性，不恢复Kernel proof/receipt或live VM handle。Native21/现有opcode、PM server和原回收driver均未变。见[字段、合同与执行证据](20261018-ordinary-completion-observation.md)。

逐分支核Reader：先拒非1280长度，此后各tag/Option分支读取长度固定或早退，不由输入值形成索引长度；Writer完整validate先于清空输出，Kernel checked usize转换及原getter单向投影均在写入前完成。Shared独立literal/offset oracle覆盖Published与两rollback，另有三subject、附件满/空/稀疏和framing/tag/absence/padding负向；不声称每种组合或identity比较均有独立负例。Kernel oracle直接按原getter与绝对offset组装，已在原genuine Published/Ordinary及原Boot Unpublished实际finalization后调用；原Device minted receipt只置于ledger身份fixture投影，不拼成同一进程的Device/物理全链。

691输入仅7源变、684未改，2新文件与5旧文件patch逆向匹配原前像；原source-before-v1固定833af8c5，before.json仅后补scope/review元数据，原三字段可精确恢复旧2ca58669身份。5命令request/current/final源逐项一致，实际stdout/receipt与59份工件（200038354B）哈希已独立核对：Shared完整package444/689（lib330/525），Kernel完整default1174/4ignored、formal1555/5ignored，均0failed/filtered；RV64 formal-m1及依赖Shared check RC0。原Shared名单仅新增5case，Kernel含ignored原全名单不变。只签格式与投影，不关闭ORDINARY-DYNAMIC-COMPLETION-ACK-01或ORDINARY-LIVE-PM-RECLAIM-PROGRESS-01；sealed PM单槽Discover/长期custody、actual-current下目标有界回收、DeathJournal先接收再exact ACK、Assembler真实持久consume和第7/8、F1/F2/M1继续开放。


### 2026-10-18 当前 Native21 测试签名材料与原 sort gate 独立复核

本轮按第7项复核实际PM入口和原IPC/Device/物理释放边界；原同Runtime两类IPC与受控Device用例各自包含同一Process/lease的五页Release/ACK、D130、finalizer与MC retirement，这条已验基线保持。它们仍要求全局inactive，不能代签actual PM-current的主动回收。原bulk terminal要求owner/provider两侧VM active set均为零，Current投影不接Frozen；当前canonical M1 PM的MM client为空且正式PM dispatcher无InvokeStart入口，只支持后续沿原双AS门验证PM作为第三方current，不构成任意拓扑/SMP前进性证明。原StartFailed typed failure会先declare真实退出再放弃观察，Discover不得另造Term；原Device retained Stop不得被另一target/新operation替换。后续仍须实际Prepared Permit经Assembler→PM typed Move/Receive及完整current tuple联验。

为恢复当前输入，独立审查M1-TEST-BOOT-SIGNER-REFRESH-01的有限WIP。沿原人类“自己创建”测试key授权，唯一机器hunk只替换两公开数组及注释；新public的SHA256等于KeyId，逆换后全文恢复原5371dbe6前像。710公开输入仅1变/709同，未改原Boot roster1、epoch8、provenance roster2、算法/checker/预算。新Boot及外移provenance路径只核regular/nonlink/0600元数据；私钥、opaque Source/raw/private handoff未由review读取或哈希。公开生成receipt的inode连续性是原执行记录，review只独立核当前元数据。原v1历史signer拒绝、系统LibreSSL与后继comment literal失败均保留；原脚本AST实际regex可匹配，不能将JSON显示转义误认成原regex失败。见[登记、授权与完整边界](20261018-current-native21-m1-producer.md)。

独立读取v2 request/receipt/stdout/stderr及21份原receipt，710输入与当前精等，20个原编译/producer调用RC0且includes稳定；13 roots、两个kernel、HS及host共17份retained actual（23736824B）分别匹配原receipt，不能用后继构建覆盖的Cargo同名路径代替原工件。新签名链实际通过原prepare-kernels/assemble-source；同一actual host与同inputs/prepared/provenance/sequence仅换历史Boot key的负控RC1，原checker明确拒绝未在manifest roster的external signer。packaging仅完整lib为203pass/23原ignored/0failed/0filtered，226项名字/结果/多重性与原lib完全一致，不称整package全部程序已执行。

v2整体仍RC1，receipt4015B/193290dc6ac6a76cc3cb12946a0ec4f8bd9a722dbc946a6dff63cc92785134e7；原Stack/SP门仅system-pm通过（_start11728），system-mm首拒Shared lib源码指纹，另外11根未执行，无completed.json，显式source-caller未跑。这不是已观测的MM栈超限，也不由20calls绿消除。两map的71个repo声明/65个唯一文件中5文件、6行漂移，Shared lib旧pin等原completion片不可变preimage，唯一新增module export；其余变化及新completion模块完整闭包另按M1-NATIVE-SORT-CLOSURE-REAUDIT-01核查，不机械替换hash或放宽sort/递归/预算。当前key子项与输入parent均待联合验收；真实PM长期custody/Discover、目标主动progress、完整DeathJournal→exact ACK、Assembler持久消费、生产transport及第7/8、F1/F2/M1继续开放。


### 2026-10-18 原 sort 闭包与当前输入联合验收独立复核

有限接受M1-NATIVE-SORT-CLOSURE-REAUDIT-01，并补齐此前M1-TEST-BOOT-SIGNER-REFRESH-01原联合验收。原v1 signer拒绝及v2 sort source pin首拒均保留，不将后继成功改写为旧执行通过。本片只有两份Python变化，Rust/ABI/机器信任/roster/容量与预算均未改；source-final118354B/92b36903f0e819c12fdde8fb955f344511c1c222a34256d7f6010a55da6793ff，patch8553B/57a8480ad0311d94410aae8ec23818f4dce4342d98a67b68f39f30b2ef3fefea。Root稳定读取全部712当前公开输入，Luna另核两py/六hunk逆向前像与AST。见[完整审计与结果](20261018-native-sort-closure-reaudit.md)。

原5个漂移文件由current+公开patch在内存逆向复原，bytes/SHA均精确等原pin：Shared lib仅导出completion模块，memory_service仅SystemMemory revision/opset 5→6，package_manifest与system_boot仅测试内容，Services assembly_runtime仅test include补原feature条件。新增completion完整生产体为固定1280B编码、32附件槽及固定六项循环，无sort/分配/递归；唯一非core依赖为Kernel ABI数据类型与有限from_tag。两map现73声明/66唯一文件全匹配。归一化仅两fingerprint Dict后verifier AST全同，sort_bound/audit_sort_bound和全部原输入数量/descent/未知递归及indirect拒绝不变。原11方法AST保留，新方法在Native/Audit两入口图各核模块内容/绑定漂移，四负控均经共同base map拒绝，不称隔离测试audit-extra map。完整12项原log通过；execution1153B/c5ef39d007383b4b788de7c4e0c6c871a12d109a53583487c33b946d18451456明确为实际tool结果的事后转录，不伪称预执行request。

fresh v3原20calls RC0、21原receipt和include/verifier before/after稳定，13根+两kernel+HS+host共17actual23737144B逐一匹配原receipt。原producer自身生成completed118232B/e402cfd7cfd602b52e1d80e7b54da6f7a6c720111b469c4ed0f761f04df54886，外层receipt4155B/ff2b99893e6d2190494e16e86feac44fd2fe7cb6e770608515251a25beaaa967、runtime_admission=false。Root另核13SP proof190718B/bddd61bb06595665ef03df3466c03795e7617a4dbbdba596dc91a36c9f3e157c：185公开输入、139原输出pins精等，三个opaque Source/selection不读；15原执行RC0，13行canonical projection、实际ELF、graph LIMIT及最低SP逐字段相联。SYSTEM Package静态127728/130800，余3072B；两MM112272/130800，SYSTEM Assembler117792/131072。只签此静态门。

同v3 public manifest265904B/7c9b0eee4340aaf745487d39147a8cc423f9e8d9c5a1a12350f56392cc9a77e6、Source目录及sequence1显式进入原完整source-caller-host lib：1565pass/5原ignored/0failed/0filtered，原formal1560名单/结果/多重性全保持，恰加原feature的10个caller方法均通过。实际Cargo与保留libtest同70353872B/285b238f708159c65349cb53f6e572199b7a25dd0c29f634c887d3db27fb970f；stdout209314B/6a840238c79b4b4b6c394bcf0dc903d0637decbdc95a9458379fcde07d645de3，receipt673B/bf7299d1df9705f944b23b1528a623d9ea6e175de5bd13e5555cb37e6a4cfce9。710输入同producer，712最终再读全等；Source只核lstat元数据。原packaging完整lib203/23原ignored的710输入同本v3，旧Boot key原checker拒绝也保留。join15705B/df26b1ff32f57d4933781f1269b0aba9b0db4ca66f1455547cf4e9669a576efc的53登记项已逐个核实；stage4 current bytes/SHA/Git blob及12链接、两strict原日志均精等。

第7项逐合同仍开放：原同Runtime IPC/受控Device后的五页Release/ACK、D130与MC退役机制已验，当前production dynamic driver仍要求execution_inactive，并保CompletionPendingAck及allocator背压。D130-K/PM §2.15.5要求完整CompletionRecord先入有界DeathJournal，再持exact ProcessHandle/CoordinateReclaim ACK；Assembler持久确认消费后才回收日志。当前caller使用原Noop publication，只证明Source/ordinary授权，不是actual PM-current联合执行。后继ORDINARY-PM-CURRENT-FOUNDATION-01先验SYSTEM9、stable raw allocation、StartPrepare Prepared边界、Assembler[8]→PM[0]真实typed Move/Receive与原resume完整current tuple；Host仅替换rdtime观察，同一leaf保持原验证和clock顺序。Discover/长期custody、健康代目标主动progress、完整journal/ACK/持久消费、真实Device transport、53资源/Guest、完整第7/8及F1/F2/M1均不得据本片勾选。四文仅本次CAS，产品/rootdocs冻结后未由review修改。

### 2026-10-18 PM endpoint 退休 journal 独立复核

按Native21、startup-and-exit协调身份合同与D130-K逐项复核。真实MM Ready成功尾已commit_retire_registry，清initial-handle journal并置Retired；原PM fresh Move与retained来源门仍读initial_handle_object，实际SYSTEM9的PM canonical slot10合法Endpoint(0,1)而journal=None，原foundation v3 StalePermit、v4诊断断言原FAIL均保留。登记ORDINARY-PM-ENDPOINT-RETIRED-JOURNAL-01单独修复，不改MM退休合同，不复制或保活旧registry。

fresh改沿当前PM canonical provider表、真实route与sealed角色；retained只依原Invocation不可变ReplyBinding/AuditBinding/CallContext及外层typed custody门，不重新要求死PM live表、旧Endpoint arena代或死亡前epoch。Receive/Reply/own ReplyClose与reserved preflight/commit五处调用分别核过，原完整来源及释放门保留；pre-Ready MM journal使用未动。真实core回归执行typed Assembler→PM Move、Cancel/恰deadline/受控Endpoint ProviderDead的StartFailed与intrinsic Wait销毁/IPC receipt terminal，以及Endpoint最后引用释放、原slot gen+1复用后的历史观察关闭；新wrong role/provider/Endpoint generation/clock epoch/Invocation generation负控均保持九张真实表与Permit Wait零效果。该Endpoint ProviderDead不等于PM lifecycle D90，own ReplyClose case不是actual-current wrapper；原Noop publication/Boot attempt1与Host deadline9只用于core actor，不代签formal当前元组。

必要前置只提取原source create→Eligible→Life StartPrepare→失败destroy→同Permit bind joint，保原clock/descriptor/lease/active/grant admission与rollback。旧Live wrapper保原trusted issuer/Audit64，Prepared canonical builder用原As slot5 NARROW_SYSTEM issuer及Boot Audit2048，未扩LA/Audit/生产容量；原五页backings closure仅替换等价process捕获，global inactive断言保留。712输入5改/707同，patch40865B/64bd104712b1e6dd1cc58f9199249371775be9719f69208862796b8c1a51bd2d可逆恢复ccad五源前像；final-v2 source118978B/8a144738d5c68ac8484b7b1c9c57d2816aa2e7a0ad90dd2e675c8a80f20f8d3f，v1→v2唯一新增小joint inline(always)。原旧测试与source-caller669行保留，仅新增2case。candidate缺import编译FAIL、v2旧输入2pass/1570filtered诊断、final-v1功能PASS和已确认局部成本回退均保留。

最终default1174pass/4原ignored、formal1555pass/5原ignored，均0filtered；原1178/1560完整Counter、各3 should-panic和完整ignored reason不变，request/日志/实际compiler-artifact绑定。默认fresh=true按缓存事实记录。fresh v7实际20原calls、17保存actual、17dep-info、16include/7唯一及13根SP/15原执行通过；710 producer与712 audit map精等final-v2。原请求历史audit_source_receipt误指Foundation由独立erratum说明，不覆盖原请求或把旧引用当当前冻结。188 proof输入before/after metadata精等；复核时117公开actual匹配，68份已清理的34对host rlib/rmeta只有原receipt记录，2182metadata副本不含它们，不能声称185公开actual全重读；3 opaque只按登记metadata比较。139输出精等，无actual hash mismatch。早前v6库存agent一次误读ordinary-source.bin已披露并纠正，未输出或复用该值，Root未读；本v7入口硬拒全部opaque basename及私钥/raw。

最终同v7公开manifest/Source目录/seq1的完整source-caller为1567pass/5原ignored/0filtered，429.53s；actual70733280B/55fba760953a9c9284d82b82af9f8f763ace61d21ce96a50a3c216d670ccbeb3，compiler-artifact fresh=false。全1572条名字/结果/完整ignored reason/should-panic/多重性与v1精等，旧1570+2新增均实际覆盖。request119006B/c766d62143e43b93a0f4f7a49f5d34d591d15113662acb11c5f2f8475b11b37a，receipt677B/096c16b3b55c68be1953001ed97407e10e6e273d459c75237702232a0bd005fe；stdout209675B/241f44687c14a5bde5c665ca2f0be73bad607d0cfdddc00d39e851294c9e15c2与当前265904B公开manifest已连上。

实际发射曾因joint outline令局部直接失败链15632→31632B，确认+16000B，不以资源预算仍通过掩盖；一行inline(always)后实际ASM恢复2599 records、原Life6800B，最终dispatcher2448+destroy13200=15648B，较原+16B明示。25方法与7布局已独立解析，不据局部相加代签全图或Guest。fresh v7两Kernel重跑原verify-formal-abi.sh 580–2456完整body、原AWK正负fixture与51runtime+bootstrap+restore各53项；SYSTEM/NORMAL测得bootstrap65456/65296、runtime最大248400、restore0、BSS30904320，原限65536/507904/0及reserve不变。30checker输入及实际LLVM resolved目标前后稳定。历史wrapper缺工具/变量失败、readelf别名补提取失败与原gate PASS分开保留。

只有限关闭退休journal错接。ORDINARY-PM-CURRENT-FOUNDATION-01仍须新基底恢复四源后实测原SYSTEM9 current tuple/Acquire/replay/full-table/Close，不能继承本Noop caller。第7项已有同Runtime inactive IPC/受控Device→五页Release/ACK→D130→MC retirement有限证据；原production drivers仍要求execution_inactive，CompletionPendingAck/allocator背压保留。按startup-and-exit:936–956、PM §2.15.5及D130-K，Discover/长期custody、健康代非idle负载下单目标bounded progress、full DeathJournal先接收→exact ACK→Assembler持久消费、真实Boot/Device transport、Guest、第7/8、F1/F2/M1继续开放。问题/失败/成本与后继见[实施证据](20261018-ordinary-pm-endpoint-retirement.md)。

### 2026-10-18 真实 PM-current 授权联合前置独立复核

接Native21 Acquire/Close及startup-and-exit:936–956，在bcd2c787已提交退休journal修复后，只恢复四个剩余源。713冻结输入4改/709同，patch28477B/55bf48a84cc101d7f3854c28961d64fa862c04a82e31f1327a25125d25aae97d逆向精确恢复before120190B/c15c05c0d88ef8c084499e231649ffbbb8f9bf38502d49e098dffe63630a4281；新增test前像为None。final118487B/a59eab4607834e26233a664ea1fa78bccfe500dd8a2c6d22056b5f9d4d5ad2f2，未覆盖已提交的两helper、inline joint、fresh canonical provider或retained历史来源门。

生产改动仅提取同一PM target leaf的clock observer seam、保RV64 wrapper调用原formal_boot_now并把原纯preflight开放至crate内。将read_clock()?替回原调用后，原leaf body逐字一致；current process/thread/SATP/frame/kernel stack、descriptor/coordinator→deadline形状→clock→epoch/到期→owned Permit及Unhealthy只读已有cache顺序均保。typed Close保持zero deadline且不读clock。旧with_assembler_ready仍默认attempt1，新fixture只将Host上游local_identity的attempt设9，沿原Presented/Bind/Freeze流入实际ledger epoch9；没有手填ledger或重写clock。

新增用例在init前Box.into_raw，FormalPublication原表保持stable地址；真实SYSTEM9走原materializer/Ready，live PM表canonical Endpoint resolve成功，同时明确MM Ready后Boot journal为None。用实际As slot5 NARROW_SYSTEM issuer、原Boot Audit2048和已提交joint建立真实intrinsic Wait/Prepared，不扩大容量。原typed Move reservation与Receive在实际Formal publication两张表上交付同Permit，sealed actors来自实际Life；仍是core IPC，不代签Assembler trap-return。随后用原resume/park、VM与publication形成实际PM current，wrong Assembler role与旧execution在clock之前拒绝；malformed deadline、epoch先于invalid owned Permit、恰deadline失败均零效果。满表Acquire不发布witness，留一槽后首次取得exact child且只具CoordinateReclaim；表再满时缓存重放不分配，typed Close后同local slot gen+1发给无关Buffer并另留容量，旧Permit retry仍拒绝，排除借HandleTableFull掩盖remint。末尾notLive/notCompletion只界定未Commit，不冒称完整Prepared观察。

旧99测试名单/属性保留，仅新增1；default1174pass/4原ignored、formal1555pass/5原ignored均0filtered，原1178/1560完整Counter、三should-panic和ignored完整理由精等bcd，实际request/日志/binary匹配，两编译记录fresh=false。旧v7产物的exact诊断1pass/1572filtered/27.55s仅定位；原ccad issuer容量、Audit重复绑定、attempt1/9错接、退休journal四类失败保留，不把旧六源或filtered结果当新四源验收。

fresh v8原20calls与17保存actual、17dep-info、16include/7唯一及13根SP/15执行均通过；711 producer精等713 audit子集，当前audit_source_receipt直接引用本freeze，没有继承旧Foundation引用。completed118411B/357d0c09c09eadd94501957a2580b3767b949ca8434858439a9337f0e5c71cae，outer4156B/3a3e5fb3617aa4dea0d643dd258284c5d588859fe06eda5b27581c86ecc6b88b。Root与Luna在清理前各自实际复读185/185公开proof inputs，包括34对rlib/rmeta；188原before/after精等，3opaque仅metadata，139outputs逐pin匹配，未读取Source/private/raw payload。此后才保留17actual/2182metadata、双lsof空后清理结束v8 Cargo，不能把后来缺cache误作输入漂移；gross2055839744B是毛分配量，非净释放。

最终绑定v8 manifest/Source/seq1的完整source-caller为1568pass/5原ignored/0filtered，450.55s；actual71007984B/f6eff83efcf70040b9b7668ebfdf3f1fbe1ec975ac9c55e93964b15c0d339cd2，compiler-artifact fresh=false。原1572完整Counter精等，只增唯一PM-current PASS，共1573；候选binary虽同size但hash不同，不互代。request119185B/f47934909ef5d884b243f456e4e306ea1befec9500794e13a1b3dffc00ddde72、receipt676B/b46fc15c21f6ec5239ad86a015fd34b10f64739ec582b633ee6a4a32f9431a64；stdout209825B/2282174815cd819baad0cf4e2a581f1c59e5d8d74fac9facda6dcacd2c3cbb23，当前公开manifest265904B/86ddab71114df1203fb89998197474159daa9aaca5edf3b4888e01f901394f44已连合。711运行输入恰为713冻结除两verifier Python的子集，全部原名单/should-panic/ignored理由与结果保留。

实际RV64 codegen源713、ASM17419321B/5cb7154fb9e528c432a332a89bd2db16fcb5e1ae86648b97e9fb8f366ee800d7与LLVM58268727B/73d8b5fdcc649ba73d7b37d54f6da6bfbfb03ab31e69973dcc65979d3f6e7d79均与receipt绑定。独立解析2599 records、25所列方法与7layouts，指标逐值等于bcd：PM caller1776/60/5、dispatcher2448/45/4、Acquire224/8/0、Close112/3/0；不声称ASM/LLVM字节相同或局部报告覆盖完整图。两侧freshv8 Kernel各跑原verify-formal-abi.sh580–2456整块、AWK正负fixture及51runtime+bootstrap+restore各53门，names/results与bcd精等；测得bootstrap65456/65296、runtime最大248400、restore0、BSS30904320，原65536/507904/0与reserve不变，30checker和实际resolved LLVM工具逐项绑定。Boot实际991232B/3e766d391e0b378ffd5f053e62c621a9916b76e6b3ce46730c72c28cab1d0602也精等原hivebase-m1 compiler receipt artifact及本次checker输入；不能仅因completed未另列Boot字段误认该digest链缺失。

仅有限关闭ORDINARY-PM-CURRENT-FOUNDATION-01：证明已有Native21 target授权在真实Host current下可用。未执行PM server、Assembler trap-return、StartCommit、动态physical driver或completion ACK，不能代签健康代主动回收和第7闭环。后继Discover只能以原物理Process槽逐index投影真实Term/unACK tombstone，Rootmembership/subject双向join、完整workspace-generation与sealed PM在grant effect前由Runtime原权威证明；core独立片不得冒称这些外层门已接入。长期target custody、非idle负载下bounded ProgressReclaim、full DeathJournal先接收→exact ACK、Assembler持久消费、真实Device/Boot backing transport、Guest、第7/8、F1/F2/M1继续开放。见[实施与历史](20261018-ordinary-pm-current-foundation.md)。

### 2026-10-18 Discover Core 独立有限复核

对应ORDINARY-PM-DISCOVER-CORE-01及D130-K、startup-and-exit的exact completion交付合同。本片base为b169bf631879617aa29d7fa0ac6b1ea6e8648a79；before121721B/2dab8a587164101e9fc0fb5b733ef0048ad74d7845b9d75a477072907e74ea60，final118452B/bb0e4edbfff602c8888c8f17d135dc3af58e1a10dd1ac81f7aefbac6e6186658、patch25607B/8343fce4eb46ba92703e332669d63505f0de130786163391ba8a149467b253b4与实测candidate-v2逐字相同。713源逐项匹配，4改/709同；四源patch逆向均精确恢复before，未增ABI、容量、结构字段或owner表。v1完整通过后另补可选IPC/Device closure目标身份核及foreign IPC负控，再完整复验v2，原历史不覆盖。

源码逐项复核：只查给定物理ProcessSlot及同index tombstone，checked next/end、越界明确拒绝；只投影真实ExitPending/Reclaiming或自洽unACK Completion，bare StartFailed不合成Term。Root保持可见供外层actual membership↔subject校验；unACK max-generation Retired保留，ACK旧tombstone即使后继占槽也不再候选。申请前重投影并比较完整原Term，完整WorkspaceGeneration及本地Root拒绝在缓存返回之前；同一Term合法推进到原unACK Completion可重放，ACK/context/generation变化不绕缓存。原HandleTable只把exact ProcessRef的完整canonical GrantCeiling且非borrow Coord当缓存；普通Process观察可共存，畸形/重复Coord无表变更，缓存先于容量。Close后unACK可重新Discover，但原Permit witness仍保存已关闭旧raw，留容量后旧Acquire仍拒绝，不能remint。

新增八项测试均在原文件，旧测试体、属性、ignored及容量保留。completion正向沿原World child创建/commit、D90 freeze、D130、published finalizer，未手写正向Completion；最大代次只预置空槽初始allocator generation，再走原路径。覆盖真实Root可见/本地拒绝、bare StartFailed、后续槽漂移、workspace generation、十类completion/tombstone/closure漂移、unACK占槽/ACK后gen+1复用、满表known-noeffect前进及同输入cached replay。World仍为原NoopPublication、Host Objects/scrub seam，受控Permit表移交不等于生产IPC；不是actual PM-current、五页AS-owned/MC lease或PM Unknown协议联合证明。

default-v2完整1182pass/4原ignored/0filtered，actual44653872B/c4f432ece5f6556a1f372a198ddc416e45006ac4311fe80402863c9d1aec8dfd；formal-v2完整1563pass/5原ignored/0filtered，actual69764528B/7108d5f85c63ed35de278dbf40ddd6a85955de6b48af386ab1ec299e9ea3dc38。Luna逐名Counter核原Foundation1178/1560全名单（含三should-panic、ignored完整原因及多重性）完全保留，各只增八PASS。两request分别121336B/344f9133b2ebdaf84dd1c8f04110b67c23de272b74add593501cd7ea6ad7a647、121371B/c7b35b04a35c25f025cadced8a344fbbcd7bb01859df7f34e108eb72cacf2791；receipt、实际binary、compiler-artifact、logs和同713源逐项连接，fresh=false。单C4无test Host/RV64均RC0，实际rmeta9797864B/3e20cc6cee2970d051d10f8265e874b6dee376b042a3b59d4aa178b7bd9ec03a与10363269B/f522e8487d7fc1970bd6e1acdb92444b3d706db7d319e09e757fc9badc8f380f已独立复读并retained；Host原receipt未改，以实际compiler路径映射补足。

Root从实际RV64 ASM/LLVM独立解析：ASM17415773B/944cfb72260f28ddad2946e9a5497fa6a95bd87c395aa4af1c31ed331d69a928、LLVM58274611B/5df19f9aab41b8a0707fb95e715c4594b5dab559de1b06cccd800dfcd637c4ef。stack_sizes2599→2598，原25所列方法仅dynamic AS局部frame2592→2560/calls29→27、generation_resource_terminations5360→5328/calls35→32，copies4/14不变；其他23指标及原7layouts精等。新三Core方法无生产caller、未发射，不能记为零成本；后继真实接线必须重新测量。

共享validator改变已有reachable代码，因此重编当前SYSTEM/NORMAL Kernel；保留v8原两侧argv/env，仅改owned CARGO_TARGET_DIR，原local profiles/13 Native Root ELF/Boot逐份核对。711原producer源恰为713当前子集，仅同四源变，actual两Kernel分别3183344B/4c9729dfea63004fbb7d1b3ec56b2307d080e7a224a95dca20dd0b7909d30f4d、3167776B/c23cf14e522f74093cf1374a11ec9f9f86fdd343833b6f8e292a8ddedf88de29，与compiler-artifact/独立保留副本/dep-info相符。原verify-formal-abi.sh580–2456整块81777B/6f0242771d1211a74e0d950b9a0afb57195a35ca7fa171178231cfa020ee9341与wrapper精确匹配，30checker inputs及3实际resolved LLVM目标逐项核对，原AWK正负fixture/51runtime+bootstrap+restore两侧各53名/值精等Foundation。bootstrap65456/65296、runtime最大248400/507904、restore0；另从两个actual ELF节表重算BSS30904320，与原log相符。resources-v2 receipt8768B/4a80e3360a6c2efb1bd076e961c5c08880a021cdb2785be7ff472b83f14fd47c。这里只签当前linked静态子集，没有fresh producer/completed、Source/SP重验或Guest/M1结论。

Root证据文档曾误把source清单pin填入resource receipt字段，独立复核退回修正后才接受新冻结；实际运行证据与四账本前像未改。最终Root六文件、17本地链接、两strict实际日志与joint七组门的14个pin已核。仅有限关闭Core，actual Runtime必须在授予前同gate联合sealed/current PM、actual Root双向membership/subject、完整workspace和阶段物理身份；Term沿原owner/lease，unACK completion沿原kernel closure/tombstone，不能要求已合法退役的live owner。Native22及真实caller、长期custody/Unknown exact重试、健康代单目标bounded progress、full DeathJournal先接收→exact ACK、Assembler持久消费、生产Device/Boot transport、完整第7/8、F1/F2/M1继续开放。见[实施与同源证据](20261018-ordinary-pm-discover-core.md)。

### 2026-10-18 Discover Runtime 授权联合独立有限复核

有限复核 ORDINARY-PM-DISCOVER-RUNTIME-01，基底522f7993b894ccb2d877c0a7e15b31a660ce3dde；before124062B/d06dbd446d28f66687b3481eb54ab021ab4d0863baf484db2048475946c4c39e不覆盖，tasks原单路径登记另由task-registration-v1连接。最终713公开源仅三文件变、710保持；source-final118084B/fc773acfcf879bb15940a5aae98b4aba0f0c2d03c9027114cec8683963c7f1ec、patch25772B/36d2ff837128096d47775f376b82da17bd70e8665f66474faf8c708b7df9dd88与v5候选相同，三源逆向精确恢复before。原completion_ref仅可见性变pub(crate)，body不改；原SYSTEM9测试体/属性保持，v5修改旧header边界说明，不能写整个22995B旧prefix逐字保持。不扩ABI、结构/容量、owner/phase表或持久cursor。

源码沿原Active且健康的current PM叶核完整Process/Thread/SATP/frame/kernel stack，再核sealed coordinator；没有Unhealthy fallback，授权先于缓存/容量。单槽原Core投影保持真实Root可见，actual Root membership↔subject双向核，真Root还须ledger exact Term相同才skip。System完整WorkspaceGeneration相等；Term必须通过原retained MM/MC AS-owned lease，unACK completion则沿原kernel closure/tombstone，不要求已合法退休的AS/ordinary MC payload仍为live owner。结束共享借用后只拷504B Term短借Life mut重投影，不能用旧投影绕授权。outer错误不授予cursor next，inner仅HandleTableFull是known-noeffect且保checked next；合法空/Root skip与grant/cache分别保原语义，未交付transport Unknown consumer协议。

两个新增case沿同一stable raw SYSTEM9、真实Presented/Bind/Freeze attempt9、actual As slot5 issuer、原五页Prepared和canonical Move/Receive/owned commit/Fault views。实际child current经原terminal scratch/D90/wakes/VM回健康PM；PM原Wait park到inactive，原dynamic D130及同owner的两Output/三Private typed Release/ACK（一次真实ACK已提交但回复丢失后exact重试）、PublishedD90 finalizer/closure/MC retirement，再原readiness/future wake恢复实际PM，首次发现未提前Acquire的unACK completion。夹具crate-private exact ACK只验后续eligibility排除及旧raw保留，不是PM DeathJournal或typed ACK交付；没有新增非空IPC/Device义务，沿inactive driver也不是其他Ready负载下健康PM主动progress证明。

对抗核wrong role/current/execution、valid PM OOB、完整workspace generation-only、assembly/lease-only及两向Root tear，三类context漂移在cache后再验；满表首次无effect保next、腾一槽issue后满表cached replay成立。Root[4] Life-only D90是故意Life/ledger tear；另有真实RNG[4]非Foundation复合D90仍Active/healthNone、Root skip表不变的正向。真实Audit[2] Foundation复合D90后ledger Unhealthy/原failure index2，valid child cursor及MAX都精确返回原health_error；不能只用越界.is_err代替健康门隔离。v2的AS历史观察误预期Err导致1PASS/1FAIL/1581filtered，原API为Ok(Reclaimed)；v3仅过滤诊断通过。v4加强健康负控后完整1577PASS/1FAIL/5ignored/0filter暴露误选RNG非Foundation，保RC101及实际旧binary/receipt，再仅修测试为Audit并保RNG合法路径；未确认生产健康授权缺陷。

whole-v5 RC0，1578PASS/5原ignored/0filtered，462.152s（harness461.36）。Root与审查侧Luna各自逐条完整Counter核1583事件精等Foundation-v2已通过1573+Core8 PASS+Runtime2 PASS，原多重性/全部ignored reason/三should-panic保持；不拿失败v4作已通过旧基线。request125086B/d11b26e17801a8689c22af5d11fa4f0f8f9a09a6ac3001e7f82c239139bd8894、receipt1078B/f5ad8d064f2d901a8ef41235df47b009911d5fcb68404616db13e9f96741517d；实际保存libtest与Cargo compiler-artifact路径71160480B/b7aeb8c0aff1d9022f553a6eda46ecee5e5b0c7bbfe738ba8605882f2802bccc逐字相等，fresh=true，明确为缓存产物完整重执行。default1182/4ignored与formal1563/5ignored均0filter，完整1186/1568事件精等Core；两Runtime新case只在sourcecaller配置，两个Host配置及单C4 Host/RV64均为cached reuse，不称重编。

713当前source及21 retained公开inputs逐份匹配full request；v8原13Native+Boot的14实际ELF/原dep-info与两profiles先独立核，七个Kernel变更不在复用Native/Boot依赖，旧Kernel dep-info含变更故不能冒称当前Kernel。opaque只核metadata，从未读/hash payload。实际RV64 release31.440s/fresh=false，ASM17415750B/6755dfb694bfc60b625d629406108ae33dc6163e2e4773f0d79c07ff3e9efedd、LLVM58274593B/c169ff04d1c6a979a125c7045dec59f681fb96fc81da7dd83a984ba7e1b145ed，与v4逐字同。Root独立核全部2598已有函数：17个Rust panic Location按同file/len/column、仅line+59一一重命名后body精等Core，所有frames/direct calls/tails及25facts/7layouts保持。新Runtime方法与Core三方法无机器caller未发射，成本未测；本片没有current linked Kernel/53、fresh producer/SP/Source或Guest验收，不继承旧Core53。

只有限关闭Runtime Discover授权联合；Native22真实operation/SDK/caller、PM长期custody/Unknown exact重试、健康PM bounded active progress、完整有界DeathJournal先接收再typed exact ACK、Assembler持久consume、生产Device Stop/IRQ quiesce/attachment-pin与Boot backing transport、完整第7/8、F1/F2/M1仍开放。IPC/Device/D130剩余生产验收由原AS-MOVE-PUBLISH父项及handoff7承接，不为没有独立checkbox重复造项。见[实施与失败历史](20261018-ordinary-pm-discover-runtime.md)。

### 2026-10-18 M1 Root 健康合同文档债务

另登记开放M1-ROOT-HEALTH-DOCS-01（P2 spec/docs），不混入三源Runtime修复。startup-and-exit的:40、:2587–2592、:2653–2655等宽泛required Root死亡→整代Unhealthy，以及process-manager部分恢复表，与已接受D139及M1 runtime composition的Foundation PM/MM/Audit、WorkspaceSeed分类需要统一；当前new_m1 foundation mask和原Root termination按分类工作，未确认生产健康门缺陷。required roster presence与Foundation死亡策略不是同义。下一独立片须澄清legacy C3/C4 Strict/current M1 profile、required/Foundation/seed及topology v3/Source版本化producer绑定；不为旧概括改变生产策略，不增兼容分支，不将Seed失败写成Unhealthy回Active。当前只登记，架构正文未改，完整D139恢复交付也不由本Host测试代签。

### 2026-10-18 M1 Root 健康文档债务独立关闭

M1-ROOT-HEALTH-DOCS-01接24a93f060908193ad37609296ddfaef2af639c5a独立处理，只改启动退出与PM两篇架构正文、新证据及handoff。before120159B/7068c96765330d8f7aeb2934f4f001b606c6f5ee8e6a80496811de65d46bbe86；最终architecture-final-v2 829B/f63336a01174ec88a1cb2b660a47cf6bcb7b370ecfad417055bb86afc6b9fcdf、patch27854B/e3cad87e11e707582ff669189f07cf6ed419390b0d484738ddb01ef7203da647。两正文17hunk逐项语义复核并逆向精确恢复原before；handoff原30089B前缀精等，仅后附1026B。D139/Composition原两权威未改，不是更改生产健康门。

Root独立对照原new_m1 mask、两root termination commit、unstarted failure及依赖closure：Foundation仅PM/MM/Audit；Seed失败保exact终态并阻断批准的依赖范围，普通服务按装配图处理。文本把completion handoff、StartFailed、单root Close、Active死亡及terminal Ready失败的健康归因统一；每Root首份exact TerminationFact与整代失败首因幂等分别描述，已有Unhealthy不得回Active或被后继终态改首因。单Assembler贯穿M1，BootRoleLease热接管明确后置，不增加同代seed/root热替换、兼容部署或恢复机制。required roster presence不能当Foundation身份。

独立反查发现v1仍有generic D90 router理由泛称普通Root死亡必生Unhealthy，已退回同片修正；v2限定Foundation loss，同时明确Seed仍须ledger exact终态/依赖closure，generic D90对所有BootRoot仍mutation前拒绝，未放开旁路。v1冻结、patch与库存首次把两ignored pyc当tracked的失败保留；修正库存分类不是产品改变。两正文最终262554B/982f1e1ee16bbd663e54c57830ce7759ed339e6db36b38af03c8738a7f801373、34489B/c70526e72a4904e774efc9a50ea8d021ace6e6ae05b883a6a60c67ab606b2106；证据4396B/5b7543b31991e0df58f48c6e6119d1eef89b26c1707e702262b6ee8b85e19316、handoff31115B/264f6ad5b4def83f359350b2fe6beea566e55cc5426e88dc590b2c1b51b95e5c。

原PM §2.15.5正文2014B/0693f1e20d89b2d34720cf76faa45994c1e634e1d58a8549caffd3bda77a7d75（连标题2060B/34b3dc2af41feb633b9fa5ef38edb6948618d14177b0a0832942030e7dd0b7bc）逐字保留：完整Completion先入有界DeathJournal→typed exact ACK、Assembler持久确认后journal才回收、满日志不覆盖/不ACK且按原合同背压/健康升级。Foundation归因修正不弱化这种独立Unhealthy原因，也不改变PM死亡的整代收口。

source-unchanged118498B/46929e532cec53cc43180cf9d6bb021cf53852f1dd141fcf64a09557a386ebfe与Runtime候选713条完整map精等；审查侧Luna实际逐份双读全部713（含40公开非文本）无差异，两额外fixture pyc仅库存保留项。711 tracked/base的身份来自实施方记录，review没有运行Git；此前实施侧Luna只核673文本的边界也如实保留。D139/Composition及四review前像核对保持；Root4实际bytes/SHA/git_blob内容hash、42本地链接、两strict实际日志逐项匹配，diff_check只核实施方记录。

只关闭这项文档合同债务。Rust/ABI/profile/topology、资源容量与原journal机制无变化，未运行Cargo/RV64/资源/Guest，也不借Runtime或旧53绿色作本片新运行结论。Source/profile完整交接、Native21真实PM Acquire/custody及后继Native22真实operation/SDK/caller、主动progress/full journal→typed ACK、Assembler持久消费、生产Device/Boot transport、完整第7/8与M1仍开放。见[文档修正与原历史](20261018-m1-root-health-docs.md)。

### 2026-10-18 PM target custody 独立有限复核

对应ORDINARY-PM-TARGET-CUSTODY-01，基底32f53f37494c2407dbfacf55541a5d6787d69baa。before120175B/b2965749c9bf173cdd7bf65d32f29d57274579a8c9872b214899e60b23be5521与tasks-only登记CAS分开保留；最终map117854B/5efd311564ebafbf86f56425b50a2f4d4246a180e309bcd01b8a1ce13409134e、patch48759B/c3e1d00afb41d0402f505b81bdec9ce210ecbc9f55c4c74c868f6c2ec0391b18逐字等candidate-v3。713公开源仅PM一个变化、712保持，逆向patch精确恢复原104337B PM。Native21、Kernel/Shared/SDK/profile/容量与三权威保持；不建owner/phase表。

逐项读原Pending、serve及全部patch：Wait观测Eligible后先Acquire，规范解码且exact raw/epoch保存后才Commit；32项Option cache在Receive循环外，跨Permit Close/Reply/下一请求保留，不立即Close target。unknown pending_call优先于容量和Clock，所有非canonical success/failure保原exact call/phase/pair，除Yield外无其它接点越过；canonical deadline/clock-epoch/HandleTableFull只刷新本attempt，不刷新授权ceiling或抹除早前unknown效果。fresh Acquire前local满背压，Terminal可重放cached witness去重；Receive满表known-noeffect也沿原Wait背压。只有确有此前Terminal且canonical OperationDenied/ProcessExiting才允许无cap typed Commit，TargetFailed可收尾，无cap Started保持原Commit unresolved，不Close/Reply Started。此片保已交付观察，尚无target Close/槽回收或从未取得cap的终态恢复。

五组完整PM Host分别22/22/22/15/15PASS，均0failed/ignored/filtered、fresh=false；actual五binary、compiler artifacts、request/receipt与十日志逐项核。原30唯一name/属性保留，13旧body因Acquire前置/参数/trace修改，未冒称AST相等；四common新case每配置执行。local32满与Terminal→Started是SDK协议mock，不能拼成真实PM+Kernel联合，原实际baseline只有default/C4-only/M1+C4三种，新两official配置不虚构旧运行。v1新test compile101/noELF、v2 M1旧expiredReply trace14PASS/1FAIL原binary/log，以及wrapper/rustfmt拒绝均保留。v3仅补旧M1测试11行/557B，生产部分精等v2；原winner/unknown Close/Reply/取消/CloseExpiredReply-before-next-Receive oracle保留。

全新v9原producer247.656s/RC0，outer request238931B/e9ddd90f4ac35c7db5aa383c105bfa3876d179f1f91bc7ac715858f75124a576、receipt4178B/7153b5eff353a4c3fd62f66d10a215a1db96f30faba3f9b1b5b3cd7e6ee3a65d、completed118434B/9b2fd9e1ef26bc26073d8b854f058b2b47c9ab60ce4e2dabe7b39a571d8ad245实际join。20调用argv/receipt全RC0、21公开receipt相符；17保留artifact与dep-info逐份相符，normalPM/MM为fresh=true、其余15为false。三个system Cargo basename已被normal后build覆盖，以原保留inputs实物+receipt/post-ELF binding绑定，未称现时cache相同。39 postbinding中37public实读/2protected metadata；13-root proof188before/after相等，185public逐份实际读取、3protected仅metadata，139输出与15内部执行全匹配。producer711与audit713差两sort-verifier.py，两map均含2pyc，不能混成tracked711集合。原opaque Source/selection/digest、keys/rawdisk/privatehandoff未打开/hash。

actual PM两role各64192B/f0a0094af2ce505ab25e53fd4f0c959847254bb98cf80e0aa49c025bbcb68040，原v8各63536B/63f30eb1719b05f058a04140309fe6782d087436042f6c9541d6fc2fc7e1e8a0；旧cache已清，仅核保留ELF/receipt。serve frame1504→2128B(+624)，pm_main624保持，新outlined execute_pending_phase96；两role各自实际graph depth11728不变、SP有效限65264（stack65536/top65520/maxpad256），其余13-root各自depth/SP门通过。局部帧不当成全图峰值，不推Option/cache布局或dynamic peak。

当前双Kernel各原完整53项名/值精等Core；原81777B checker块、30checker inputs/3resolved LLVM target实际核对，wrapper未改门/预算/fixtures。bootstrap65456/65296（限65536，余80/240）、runtime max248400/507904、restore0；从actual ELF节表另算.bss均30904320。resources receipt8731B/d0dadd6c3540dc0555471021b8b7d3b28ca30482e29515cf989ac6fe73513a86；linked-cost comparison7166B/daf9a6a55d98d0350d32b15701e4bdaef855fa5fe879119c2d02ef31c729ccf2。只签linked静态门，不推Guest或运行时峰值。

当前新v9Manifest/Source/seq1完整SourceCaller RC0：1578PASS/5原ignored/0filtered，480.121s/harness457.40。request242219B/fdf07f07573c315b020891b7d69b065c2930a4f9baece21dba1e97e3149620ac、receipt1212B/8ed40a8eab270630fe556cf31a206c8c01ad1238ea07dff7c79db25f95f4bcf0、actual保存libtest与实际Cargo artifact71160480B/d8d63b6172b8a1a71742026c557e82deffab08cb54ff53f3484bdad1fc85e5a4精等，fresh=false为实际重编。1583完整Counter精等已通过Runtime-v5，全部ignored reason/三should-panic/多重性保持；713当前源、22新公开inputs实读、opaque仅stat metadata稳定。新PM Host mock与原Kernel内部真实current/D90/D130链分别验证，不拼成实际Native PM ecall/Guest交付。

对抗追踪WaitEligible→Acquire外部Prepared abort：LA revoke/epoch仅使Commit快照失效，issuer Close/epoch不直接abort PM-owned Permit，D90只从原owner表取owned Permit且Assembler Move后不持raw；Prepared child不运行、single Pending无并发self Close/Commit，未确认当前Active生产入口，不为假设新增阶段。Foundation loss后的nonActive边界真实存在：Acquire可ProcessExiting、原Wait只Active、未提交Commit拒绝nonActive，alive PM持Pending时的有界整代收口尚未证明。明确留原开放2.1y.3/ORDINARY-AS-MOVE-PUBLISH-01及handoff6/8，健康代progress不能代签，也不扩写旧cutover2.4历史PM-loss证据；最新no-effect不得抹去早前unknown。

冻结Root4实际bytes/SHA与独立计算Git blob content hash、35本地links、两strict实际日志已核，design/handoff原prefix精等before，diff_check只核实施记录。只有限关闭custody consumer；真实Native22 Discover operation/SDK/caller、健康PM bounded active progress、完整bounded DeathJournal先接收→typed exact ACK、Assembler持久consume后journal回收、typed target Close、生产Device Stop/IRQ quiesce/attachment-pin与Boot backing transport、完整第7/8/F1/F2/M1仍开放。见[实施与原失败历史](20261018-ordinary-pm-target-custody.md)。

### 2026-10-18 Native22 PM Discover wire 独立有限复核

ORDINARY-PM-DISCOVER-WIRE-01基于33fb137cd829400401bf8d9f36398a59ffa46d45，同片接真实CurrentExecution subop6、SDK、PM单槽consumer与Native22 exact-major。最终source-candidate-v7为713公开输入93改620同，完整binary patch196242B/b175ac6a11fd593c7bc1b647c02df60ebb31bf79669c073dfb60ad66af84436d；source-final逐字相等。原21 primary范围含14 Rust，11新test/无删除，旧属性/cfg/signature保持、11旧body调整，不称旧AST全等。Shared/Native positive均由原producer重建，旧21 golden/catalog独立复现、旧major负控保留；原sort73 pins仅package_manifest cfg(test)整模块pin变，production前缀与公式/预算保持。

actual Active/current PM五元组、sealed角色先于Clock，原Root membership↔subject、完整workspace与阶段物理owner先于cache/capacity/grant。当前普通目标仅System，User/F1/F2未交付；generic Unsupported与terminal-only拒绝保持。SDK保outer拒绝无next/inner-full checked next，Some(next)严格cursor.checked+1，规范raw/epoch才是target；原14槽编译期可表示，不引入grant后编码失败。PM无ordinary unresolved Pending才在请求边界扫一槽；unknown exact call/cursor先于本地容量与Clock，除Yield外不得越过，canonical deadline/epoch不抹旧unknown。target先存原32 cache后前移，满cache fresh前背压。仅新exact Discover canonical ProcessExiting可请求原PM exit，可能grant仍由原Kernel表保留至PM D90，不ACK/Close/recycle、不将旧unknown判无效果，不扩大旧Pending例外。

同最终713 map的17完整Host配置6209PASS/63原ignored/0filter，PM26/26/26/21/21、Kernel1183/4与1564/5；全名单/ignored/should-panic保留。Host-v6报告旧SourceCaller-v6 in-flight元数据已由独立final-source-caller-rosters-v7报告纠正：v6实际编译失败，v7完整1580PASS/5原ignored/0filter、501.93580575s，1585 Counter恰旧custody1583+真实wirepair/generic拒绝2PASS；actual ELF71227296B/28ea46a840531bd3fb6fec4da14f0540755584d6894a6ff0e855dba82ac3d5ea fresh=false，request/49Cargo events/原artifact绑定与22公开producer输入、713源稳定。opaque仅stat，不读/hash字节。真实SYSTEM9证明Acquire→Start/child D90→wire Discover原exact raw/epoch，另证同Runtime AS/MC退休后首次wire发现unACK completion；mock、真实Kernel内链分别签，不拼成Native PM trap-return/Guest。

fresh v13原20calls/完整13SP通过，235.716643334s、actual公开inputs/outputs/16ELF/21receipt已核。两Kernel原各53门逐名逐值保持，但原51runtime ROOT不达旧formal_handle_pm_capability及新直接Discover，不能借53门签两分支完整成本。本片用最终完整graph只替换ROOT行、原AWK两侧正向19552B及missing-size/unknown两类负控各RC1；actual asm current stack reload后retained assembly0、dispatcher1008B，总20560B，分别按原496KiB+16KiB域核。v8 BFS未解析mangled根的元数据盲点由reachability-sidecar-v9纠正：51根唯一解析、37mangled、各2240可达，两actual routes均不达；原v8正向AWK证明不变。长期自动coverage债M1-PM-STATIC-ROOT-COVERAGE-01仍[ ]，下一独立change处理，未发现栈越界或产品运行回归。

Root100 staged files/8文档pins与git_blob、84本地links、strict2实际日志/source-final/authority4保持已核；diff_check为实施方记录。原Shared/Host/catalog/digest层失败、machine-v11/v12旧源绿、whole-v6 borrow compile101、过滤诊断与补充proof-v7 readelf alias失败均保留，不借作最终验收。只有限关闭发现/custody wire。健康代bounded progress/真实ExitOperationId观察、完整DeathJournal先收→exact ACK、Assembler持久consume/typed target Close、原Unhealthy+ordinary Pending有界整代尾、生产Device/Boot transport、完整第7/8/F1/F2/Guest/M1仍开放。见[实施与原失败历史](20261018-ordinary-pm-discover-wire.md)。

### 2026-10-18 PM 静态根覆盖独立关闭

M1-PM-STATIC-ROOT-COVERAGE-01接c0e6ae2019b79fdcd95553a75373ca4cec58dd3f独立修复。唯一checker变更verify-formal-abi.sh，原runtime list加入formal_handle_pm_capability和dispatch_formal_ordinary_pm_discovery，完整graph生成后新增内联53总数/两alias各exact1守卫。完整patch1513B/80870e1929dc44c3a8b6f25f4d3c6427e4c47f7c8adc7e21fbc4988c0b95d51b可逆恢复原139608B checker；713产品输入及authority6全保持，checker不在原713/producer711，无Rust/ABI/profile/容量变化。原算法/全部fixtures/BOUNDARY5/递归界/unknown与missing-size失败门、496KiB runtime+16KiB retained prefix预算不改，无新增模块或重复fixture。

复用Wire最终v13 actual-linked双Kernel/Boot，实际ELF与原保存compiler request/receipt/dep-info逐份绑定；旧Cargo已删，不假称原cache仍相等，也不虚构重编/fresh producer。新完整checker块两侧实际RC0/55项，逐name/value/multiplicity恰旧53+capability98240B/Discover19552B；原51 runtime ROOT全文保留，移去两新ROOT后全部graph行/顺序精等原图。bootstrap65456/65296、runtime max248400、restore0/.bss30904320保持；共同actual prefix1008B由未变ELF/asm/Wire v8证明绑定，新增分支runtime各落原507904域，prefix仍在16384域。两route是独立closure，不合并相加或记runtime peak。

coverage-controls-v1 receipt25423B/3e71272f62f330fbc9ef295823ab382b0378f53893acf67ce4b6af2a2ac77b9a的24次实际图执行符合预期：4正向、20负控。每侧每newalias漏/重复均补偿旧root保持总数53，独立击中exact1；oldroot漏/重复保newalias各1，独立击中52/54 count；两actual emitted Runtime深层callee删SIZE/追加UNKNOWN均保完整53root/预算/boundary，并在对应新root由原AWK明确拒绝。全部53 runtime hottest paths另行完整输出，原AWK fixtures在完整Kernel块全部重执行；没有缩名单或新增boundary漏callee。

Root最终3实施文件（checker/新证据/handoff）、精确旧前像/最终patch、22本地链接与strict2实际日志已核；diff为实施方记录。只关闭长期自动覆盖债，不扩成产品运行缺陷修复或Guest验收。本片无Cargo产物。后继健康代真实ExitOperationId/阶段观察与单目标bounded progress、full DeathJournal先收→exact ACK、Assembler持久consume/typed Close、Unhealthy+ordinary Pending有界整代尾、生产Device/Boot transport、完整第7/8/F1/F2/Guest/M1仍开放。见[实施与完整收据](20261018-m1-pm-static-root-coverage.md)。

### 2026-10-18 ordinary reclaim 原事实 Core 有限关闭

ORDINARY-PM-RECLAIM-OBSERVATION-CORE-01 接 bf5c5f4621680879f7926412d43018176a76f626，仅三份 Rust：原 lifecycle re-export、ordinary_reclaim 与 System World 测试。exact canonical nonborrow CoordinateReclaim raw/local generation 解析原 Process object，再短借用原 Prepared/Live/StartFailed/ExitPending/Reclaiming/Completed，真实 kernel exit 只来自原 Term/Completion，不由 epoch/PID/零值推导。仅完整同 workspace 的普通 System，User/显式 BootRoot context 拒绝；实际 Root membership 双向、Active/current/sealed PM 五元组与独立物理 epoch/MC-AS lease 留 Runtime 联合。无新 owner/phase/cursor、完整 Completion 拷贝、容量/ACK/Close/阶段/ABI22 变化。

exact old generation completion tombstone 先于新 occupant，ACK 后同槽 Prepared/Live/Retired 可读历史直到下一份 completion 覆盖；跨代不互认。共享 bound_completion 保原 Discover unACK slot-next/maxRetired 与 Term/Finalized/Handle/AS/可选 IPC-Device 交叉校验，ACK 沿原 after-generation predicate。该共享 helper 实际发射且 Discover 可达，不能把整个改动记为未发射/零成本。Prepared/Live/StartFailed 不泛称完整 AS arena/MC lease/单字段自洽变造校验。

原 World14 测试完全保持，新增7项真实 Acquire-before-Start/Start/原 D90/D130/finalizer/ACK/槽复用链、bare StartFailed 无 exit、exact raw/grant/满表/typed Close、subject/workspace/context/operation 撕裂、completion closure 字段负控与 max-generation Retired 历史。World coordinator 是 MM/BootRoot，NoopPublication/Host scrub receipt seam、空 IPC/无 Device；canonical Coord Borrow 在原 transfer gate 拒绝，不能说独立执行了 reader borrowed 分支。这些不代签新 Runtime reader/current PM/HS/VM/scheduler/active progress。

最终 candidate-v2 713 source（3变710同）、producer711 与 authority6 冻结。完整 default1190PASS/4原ignored、formal1571/5、SourceCaller1587/5，三者0failed/0filtered；全原 name/result/multiplicity、完整 ignored reason/3should-panic 保持，仅同7项新增OK。SourceCaller506.978849875s，实际保存 Mach-O arm64 71298208B/329f8e72133ce8fb9bbda4af9437a98f02fcb21df6987a0b915847c7aab4b157、fresh=false，当前22公开新 producer 输入/713/711/opaque stat stable，agent不读/hash opaque，原编译 Rust parser 消费。不是 RV64 ELF/Guest。

全新原 producer20calls/13Native SP通过；当前双 Kernel 实际完整 checker55门/原fixtures通过。旧55逐名逐值/多重度相同，capability98240/Discover19552、runtime max248400、bootstrap65456/65296、restore0、BSS30904320保持；预算507904+16384/原53runtime roots/5boundary/递归/失败门不放宽。共享 helper FUNC448B/local0，Runtime Discover frame1584、thin dispatcher112、可达节点81→82；actual prefix1008，closure仍19552，图非字节同。Kernel文件+296/+304B/.text各-504/.rodata各+8；Boot文件size同而.text+48、rodata同size异hash、data逐字同/BSS同。prefix结构/frame同但部分jalr relocation不同，不冒称normalized bytes全同。Native13/39输出与PM两侧64896B/8880a05a…、depth11728≤65264保持。新reader/enum在已保存完整FUNC/SIZE/PMsymbols中无生产符号，未来成本未测，不推Rust布局/runtime峰值。

只关闭本Core前置，完整patch/Root两文档/实际收据与独立名单核验见[实施证据](20261018-ordinary-pm-reclaim-observation-core.md)。后继Runtime同gate短投影与阶段物理join、active bulk current-peer/frozen-target、survivor wakes、单target bounded step/lease Unknown重试/sequence、full journal先收→exact ACK/持久consume/typedClose、Unhealthy+Pending整代尾、生产transport/Device、完整第7/8/F1/F2/Guest/M1继续开放。formatter前两wrapper失败均写产品前guard，原历史保留，candidate-v1未编译。

### 2026-10-18 ordinary reclaim observation Runtime 有限关闭

ORDINARY-PM-RECLAIM-OBSERVATION-RUNTIME-01 接 df74bf83，仅原 creator/ordinary Runtime/formal-current 三源。同gate先actual Active/current/sealed PM五元组/原role，再Core canonical nonborrow Coord raw、实际Root membership↔普通System/完整workspace、各阶段原MC-AS lease联合。Prepared由原ProcessSlot.permit派生并exact核PermitSlot.process，bareStartFailed由原Aborted metadata唯一target派生，复用原retained-owner/seal与独立epoch、MC object/control_epoch/MM process+epoch；Live/Term沿旧physical preflight，不依赖closed/reused StartPermit。ACK历史Completion保原closure/tombstone，不重建退休owner。只返回既有phase/epoch/Option真实exit三小字段，borrow不逃gate，无新owner/phase/cursor/整份Completion拷贝或ABI22/profile/容量/SDK/server/active step。bareStartFailed仅typedFailurePending同gate中间态，生产StartCommit原样立即转Term；Frozen Term只沿原可交叉Term/lease/context/seal，Detach另核原reclaim/AS epoch，不泛称任意自洽字段变造都可检出。

新增三sourcecaller测试实际跑原Acquire-before-Start→Live→child D90→inactive D130/backings→Completion/fixture ACK/正常typed child LA Close→slot replacement/旧completion历史；StartPermit已Close仍读、物理owner退休后不重建；另有真实bareStartFailed→typedTerm、Root外观撕裂/actualUnhealthy与control/unstarted epoch/单Permit.process/context/workspace/current负控零效果。原test前缀保持。HS/SATP/ACK/backings是原Host fixture/seam，IPC为空无Device，不代签Native PM trap-return/真实Assembler持久consume/Guest。LA正常终态typed Close只为原child1合法replacement，ORDINARY-PREPARED-LA-CLOSE-01完整unknown custody/终态链仍开放。

v3完整SourceCaller仅编译E0502无test，v4 move修复新closure后filtered实际2PASS/1FAIL：第二Prepared需第二childLA，正式child_ceiling=1导致ResourceExhausted。v5不改profile/容量，改合法单Permit.process负控并恢复；不声称独立运行过双真实owner替换绕过。原早期finding/计划/失败保留。v5 filtered诊断3PASS/1592filtered只做准备，非验收；producer-v2复用旧target被exclusive mkdir拒绝，最终原producer用全新target，不放宽guard。

最终candidate5同源713/3变710同、producer711/authority6冻结。完整default1190/4原ignored、formal1571/5、SourceCaller1590/5/0filtered，SourceCaller539.815910s；旧全roster/result/reason/多重度/3should-panic精等，仅sourcecaller+3。保存实际Mach-O arm64，Cargo fresh=false且本次Compiling实际重编译，不是RV64 ELF。713/711/22公开inputs/opaque stat稳定，agent不读/hash opaque，原compiled Rust parser消费。

原producer5 request描述candidate指针误留3，保原收据，新增immutable binding-correction sidecar核实际audit713/source711/current/completed精等5、21原receipts/16actualELFs/15compiler副本；不称原指针直接5、不代入旧3成本。最终fresh原producer20calls/Native13与当前双Kernel原完整55门/fixtures均通过，旧55 name/value/multiplicity保持，capability98240/Discover19552/runtime max248400/bootstrap65456或65296/restore0/BSS30904320；原53runtime roots/5boundary/507904+16384预算与递归/失败门不变。Kernel文件各+48B而text/rodata/data bytes+SHA同Core、BSS大小同；Boot总size同、text-88B/rodata同size异hash/data逐字同/BSS同。Native13/39outputs/PM64896B、8880a05a…/depth11728≤65264保持。新observer/helper名称在已保存完整Kernel FUNC/SIZE和PM symbols/stack无发射符号，不能排除inline/改名，未来生产成本未测，不推零成本/Rust布局/runtime峰值。Host roster首版fresh语义误述保原报告、由独立v2/更正收据修正，不改实际事件。

只关闭本Runtime联合前置，精确patch/当前新producer绑定/完整回执见[实施证据](20261018-ordinary-pm-reclaim-observation-runtime.md)。后继active bulk current-peer/frozen-target VM/双AS quiescence、survivor wake preflight/admit/publish、单target bounded step/原lease Unknown/真实sequence、完整journal先收→exact ACK/持久consume/typed target Close、Unhealthy+Pending整代尾、生产transport/Device、第7/8/F1/F2/Guest/M1继续开放。

### 2026-10-18 terminal bulk execution 有限关闭

ORDINARY-TERMINAL-BULK-EXECUTION-01 接ff0561d6，仅原Lifecycle bulk execution/terminal mapping、原formal-runtime联合测试及原child测试helper；短Terminal projection由同gate actual非Copy五元组+原exact Term构造，绑定Process generation/真实exit/epoch/AS，不增持久owner/phase/cursor或整份Term/Completion拷贝。current peer仅Live exact单hart、Frozen仅selected target且active0；第三方current保两参与AS inactive。prepare/revalidate同核原identity/phase/active及原execution引用。普通Current/is_current_space及Published-only terminal/publication不放Frozen，新mode在view lookup前拒旧入口；全局inactive driver/current位不改。原phase-exact views/digest/RP/VM逐页reservation/dual-AS lease/逆序abort/shootdown保留，无新receipt mint或survivor-wake caller。本地effect前仅prepare/revalidate/rollback，不消除外部HS Unknown。仅startup-and-exit D90原局部合同同步为新terminal-only例外，authority5精等，ABI22/profile/容量/checker预算/roots/fixtures不改。

同一次原genuine Runtime current/Publication/VM/Lifecycle+actual FaultDispatch views+双页RP/custody，12组合=2share×owner/provider target×currentpeer/第三方otherLiveinactive/双Frozen；各组合独立新allocation、原Buffer Cancel终态prepare/revalidate/abort/retry/commit，不是IpcAuthority ProviderDead winner/完整Pending消费。负控实际执行Process/exit/epoch/AS/view/digest、supplied与actual frame/stack、active集合/VM pool压力回滚及旧入口零view lookup。provider-target是同实例原nonFoundation Root typedD90，只验generic Life VM，不授普通PM Root权限；原provider BootWired准入guard保持，不代签ServicePager动态provider准入。第三项独立无bulk测试真实六页D90/inactiveD130/backing callback/全部page先闭合再window ACK/CompletionPendingAck，不能拼成同实例完整IPC→D130物理尾。有限Host MMbinding/Invocation publication、HS/SATP/backing seams明确，无真实MM profile请求/FIFO/BorrowScope/wakes consumer/生产transport/Guest。

最终candidate-v5三源变710同/713公共source，producer711及22publicinputs/opaque stat稳定，仅原producer和compiled Rust parser消费opaque。完整default1190P4原ignored、formal1574P5原ignored、SourceCaller1593P5原ignored/0fail/0filtered（Source 539.121090s），旧全Counter/name/result/完整ignored reason/3shouldpanic/多重度保留，仅formal与Source各加三项。actual saved Mach-O与Cargo fresh=false/Compiling绑定。v1有限/v2第二window overlap导致负控前caseFAIL/v3filtered3P只作准备；v4 default testcrate E0433编译FAIL，0binary/0harness，不叫caseFAIL；v5仅收紧6helper C4 test cfg后跑新门。原v4 producer不代签v5。producer-v2 request audit_candidate陈旧字段不参与wrapper build/assert，原request/receipt保留，immutable binding correction核当前candidate/source/21receipts/17compiler saved output及17saved dep-info；candidate_source/patch与actual713/711正确，不称原错误字段正确或为metadata重跑。成本author首版曾仅覆写自己的v5报告再按打印恢复，无逐字备份不称原报告immutable；未写产品/producer receipts或saved ELF/.d，Root实核63public pins全同，以另建v5-v2/incident更正，不沿mutable cache路径冒认system saved输出。

全新原producer-v2 20calls/Native13与当前两Kernel完整55门/原fixtures通过，55 name/value/multiplicity精等已提交Runtime-v5（53runtime ROOT+bootstrap+restore，不叫55runtime roots），runtime max248400、capability98240/Discover19552、bootstrap65456/65296/restore0；原507904+16384预算/5boundary/递归/失败门保持。SYSTEM实际ELF3195192/5a926fdd…比Runtime-v5+5024B，NORMAL3179632/af988fac…+5032B；两Kernel .text各+2096B，rodata/data逐字同、BSS size30904320同（NOBITS无SHA）。Boot总size991248/text size511800保持而text/rodata SHA变化，data逐字同、BSS同；PM64896/8880a05a…逐字同。共同validate_terminal_bulk_execution在两Kernel已实际发射FUNC text804B/frame224B（非closure depth），bulk_terminal_views text294B与permits_frozen text146B也已发射，.stack_sizes各+40B，原完整CALL图14个原runtime ROOT可达共同validator且已由53根覆盖，不增root/预签未来caller；新prepare_for_reclaim/revalidate_reclaim/terminal_projection/target_identity独立名称未见只限inventory、不排除inline/改名，旧路径成本已变化，不能称整片零成本；不外推未来PMcaller/Rust布局/runtime峰值/Guest。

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

冻结候选基于 03ebb9de518257a7b27d030259cc94b6ccae7483，final-candidate-v1/index.json 为 260466B / 4f415a46da5bd7073dadbd2e212c3a4e46c29c8e4df4f3e4f7e0775c4de07d16。独立逐文件核对 714 源、5 个产品/root文档、4 个登记账本及 520 份公开证据；opaque 仅核 stat。3 源和 2 root文档共 6 hunk，逆向恢复逐文件 index Git blob id，新 evidence 为完整新文件。仅本 child 有限完成，F2 / 2.1y.3a 及第7/8项不关闭。

产品只删除 graph-local u16 index 与运行期 PackageInstanceId 的错误数值比较。原完整 target/projection/startup/AS/stack 及 current-MM、retained creator、LA/MC 每 effect 身份门不变；新增 2850B cfg(test) 回归，逆删精确恢复旧整文件。原 sort guard 仅两 exact fingerprints 和注释重绑；替换旧 hash 后 Python AST 与新文件完全相同，类型、计数、递归下降、roster、预算不变。

同一实际回归红 0P/1F/459 filtered、绿 1P/0F/459 filtered，binary/.d/源/日志全部保留；测试 Begin 为 fixture Observation，首 Window Snapshot 用 ResourceExhausted 哨兵拒绝，只签 client 边界及原 cancel 意图。受影响服务库原完整 c4-memory-import + package-verification 实际 460P/0F/0I/0 filtered，460 个唯一 ok。Host 后仅 proof 脚本改变，Rust 编译输入不变，correction-v2 单独保留，不改写旧 receipt。未重跑或借用无关 profiles / 完整 SourceCaller 结果代签。

fresh producer-v3 原 20 calls、17 个保存产物及 .d/log 独立核等，Native13 原 15 次执行全部 RC0，185 份公开输入和 139 输出实物 hash 全等；3 个 opaque proof 输入只 stat。approved Stack/SP projection 和原 Native 检查函数字节摘要与 Native24 基线一致。第一次 producer 的旧 source fingerprint 拒绝、第二次 exclusive target 首 call 前失败分别保留，不记为栈超限或删除历史。

双 Kernel 各原 54 runtime ROOT + bootstrap + restore 完整通过，wrapper 正文逐字原 block、ROOT 顺序与全部 OK 报告相符。runtime 最大 248432B <= 原 507904B，bootstrap SYSTEM/NORMAL 64224/64064B <= 原 65536B，restore 0。双 MM 静态 depth 112256B <= 原 130800B；text 各 +58B，其他三段尺寸及可 hash 内容相同。双 Kernel 四段尺寸相同，data 摘要改变；Boot text +32B，rodata 尺寸相同但摘要改变；NOBITS 只核尺寸。均不代表运行峰值或独立 HS 峰值实测。

原 strict SYSTEM9 RC0，21 events 的九组请求/回复按角色和 digest 精确匹配、同 frame/sepc 且返回 PC+4，后继 restore/finish 齐全；saved observer 逐字等原 OBSERVER，GDB/QEMU0、无 timeout、输入前后完整 metadata 相等，714 当前源仍合冻结。只签 SYSTEM9，不签 ordinary 或 M1。

同源诊断保持 original FAIL/GDB1/QEMU0、非 timeout，811 events / 333 唯一 call-reply 全部同 frame/PC+4。121 个 MM Snapshot selectors 逐项与同 frame、Buffer 和后继 MC 请求联结。Window 9 次 Success(index0..8)及 50 次 WouldBlock 重放，最终 seq327 SealLayout(action11) Success；无旧 Cancel(action4)，证明越过原比较/取消边界。后续 seq333 Assembler Snapshot160 成功，再见 mapped role11 ProcessExitDeclare(status11, StageAssembly14)及原 stop。未独立证明 exact ordinary Process 身份、LA StartPrepare、PM Start、VU 或 typed Ready，不将该 FAIL 改成启动 PASS。

后继静态问题单独跟踪：SDK start_prepare 固定 InvokeMode::Start，而 shared 正式 LA START_PREPARE decoder 要求 Blocking；cap_invoke 的 validate_round_trip 经 decode_request 必然本地 InvalidDescriptor。该合同冲突与当前 Snapshot160 后无 LA 调用的现象一致；未观测私有内部错误路径，仍不写 Guest 唯一因果。本片不改 SDK 或 Kernel decoder，后继另按窄 child 登记红绿；空 argv 与 consumer 要求 argc=1 亦保留为独立 F2 问题。

第7项已有有限同 Runtime IPC/Device typed receipt、backing Release/ACK、D130 closure/MC retirement 及 PM full1280 DeathJournal 先收再 exact ACK 的分层证据；本片不补签其生产全链。active caller/bulk/provider publication、active Device/实际 HS transport、Assembler 持久 consume/确认后 typed Close/行回收、Unhealthy 完整整代尾、DYNAMIC completion 父项、第7/8、/app /deps 实际执行与 M1 均继续开放。原证据及失败边界保持。

### 2026-10-18 F2 StartPrepare SDK mode 合同冲突登记

在 54e246804fd854b84a8e1e8eeef936112bccf604 的原 F2 / 2.1y.3a 下登记 ORDINARY-START-PREPARE-MODE-01，保持未勾。原 MM instance child 继续仅有限完成；本问题不混入 argv、typed Ready 或动态回收机制。

独立源码链确认：TrapCall::start_prepare 固定使用 InvokeMode::Start(1)，但其 cap_invoke 经 validate_round_trip 调用正式 shared decode_request；LA START_PREPARE op1 的正式合同要求 Blocking(0)、0 inline、1 attachment、finite deadline 和 descriptor Buffer。即便 typed LA/Buffer/deadline 合法，SDK 也会在 ecall 前本地 InvalidDescriptor。修复仅该 SDK 一值，不放宽 Shared/Kernel decoder 或改变 ABI、descriptor、权限、checker、预算。

原 Assembler consume_prepared_with 在160B descriptor Snapshot成功后调用此 helper，Error::Kernel 经 fail_ordinary 报 StageAssembly14。前片 Guest 在 Snapshot160 Success 后确见 mapped role11 ProcessExitDeclare(status11, reason14)→原 stop，尚无 LA StartPrepare hook；与静态冲突一致，但未直接观察私有内部 Error，不写 Guest 唯一因果或启动 PASS。

冻结设计为 ordinary-start-prepare-mode-v1/design-frozen-v1.md（1722B/a32ad4fb4ff9e850b450916bf1e37d9b673603cbf7ab675e7f58b7dece2e5480）。同 SDK 新增30行/1151B typed roundtrip 回归；删去该唯一测试块可精确恢复原整文件52ced6d6e9135a889bf6952738876a24d7c66a1f9f862bf26fbb7cab2640267a。实际红0P/1F/23filtered，在 constructor 的 InvalidDescriptor 失败；同 exact 绿1P/0F/23filtered。两实际源仅 Start→Blocking 三字节增长，binary/.d/request/receipt/log均保留，714输入只有该源差异。回归实际走 helper 与正式共享 decoder，验证完整 canonical请求；只签SDK envelope，不代签Kernel descriptor/owner/effect。原测试体/oracle/ignored保持。

必要矩阵为完整 SDK default+c4、受影响 services c4-memory-import + package-verification 原完整460、fresh原20-call producer/Native13、双Kernel原54runtime+bootstrap+restore及公开ELF实际成本、原strict SYSTEM9与现只读diagnostic-v3。trap.rs未列原sort固定fingerprint，不改证明；无关Shared/PM/packaging/完整SourceCaller不机械重跑，旧结果不换基底重标。完整受影响门和新Guest推进未审查前不关闭本child；所有失败和未知边界保留。

空 argv 与原consumer要求 argc=1 仍独立跟踪。精确 ordinary身份/实际VU/typed Ready、active caller/bulk/provider责任、Device/HS transport、Assembler持久consume/typedClose/行回收、Unhealthy整代尾、DYNAMIC completion父项、第7/8、/app /deps实际执行、F2/M1继续开放。此登记不授予本scope外实现。

### 2026-10-18 StartPrepare SDK mode 独立有限验收

以 54e246804fd854b84a8e1e8eeef936112bccf604 为基底，独立核对最终 index263364B/09bff48e33a3ecc917d7043eb8a5894a8a6ebc87c8a3250048f98916ac89c763：714源、3产品/root文档、4登记账本、543公开证据全等，5个opaque仅stat。SDK与handoff逆向全部hunk恢复index原Git blob id，新evidence为完整新文件；只关闭 ORDINARY-START-PREPARE-MODE-01 的 SDK canonical mode 边界。

SDK生产只把StartPrepare的Start改为Blocking，完整原helper其余字节、Shared/Kernel decoder、handle/deadline/descriptor/attachment、ABI、权限及预算不变。新增30行/1151B cfg(test)回归，删除该唯一块并逆改单值后精确恢复原222208B/52ced6d6e9135a889bf6952738876a24d7c66a1f9f862bf26fbb7cab2640267a；其余713份源未变，未改sort证明。

实际同exact红0P/1F/23filtered，constructor返回InvalidDescriptor；绿1P/0F/23filtered。两实际源/binary/.d/request/receipt/log全核，红绿714仅SDK一源不同。回归以合法typed LA/Buffer及finite deadline实际走helper→cap_invoke→validate_round_trip→正式Shared decoder，核完整Blocking/op/0inline/1attachment/descriptor/deadline请求；只签envelope，不代签Kernel effect。完整SDK default24P/C4 80P、服务库c4+package-verification460P，均0F/0I/0filtered，5个实际test binaries及.d/log核等。旧SDK23/79与旧服务460的实际方法/status/执行多重度逐项保留，SDK仅新增这一方法；原bin/doc目标仍执行。

fresh原producer20calls、17保存产物及.d/log核等。Native13原15次执行全RC0，185公开proof输入/139输出全部实物hash核等，3个opaque proof输入只stat；原approved projection和Native检查函数摘要保持。13个实际graph ROOT/原LIMIT与报告逐项核平，depth全等上一片：PM53824≤65264，双MM112256≤130800，SYSTEM/NORMAL Assembler117792/116976≤131072，Package126656≤130800；其他原门同样通过。曾口头误写Assembler130800已纠正为实物131072，不是预算变更。

双Kernel各原54runtime ROOT+bootstrap+restore全部通过，40公开pins核等，wrapper正文逐字原block、ROOT顺序/全部OK与原预算保持。runtime最大248432≤507904，bootstrap64224/64064≤65536，restore0。16对公开ELF逐section独立解析：SYSTEM Assembler.text-2B，Boot.text-36B/rodata-16B；双Kernel.data尺寸同而hash不同，其他已列段相符，NOBITS只核尺寸。不签运行峰值或独立HS峰值。

原strict SYSTEM9通过：21events、九组canonical exact角色/digest请求回复，全部同frame/sepc且PC+4、后继restore/finish齐备，saved observer逐字原OBSERVER；GDB/QEMU0、无timeout、输入metadata前后全dict等，714当前源稳定。无关Host profiles和完整SourceCaller未机械重跑，也不借旧结果代签。

同源只读v3诊断保留原FAIL/GDB1/QEMU0、非timeout和真实stop，813events/334唯一call-reply全部同frame/sepc/PC+4；121MM Snapshot selectors与同frame/Buffer/后继请求逐项联结。9Window Success、50WouldBlock重放和SealLayout Success保持，无旧Cancel。seq333 Assembler Snapshot160成功；seq334 target精确等seq2 Narrow返回的本地LA，control=(1<<48)|1为op1/Blocking/0inline/1attachment，descriptor精确等seq333返回Buffer、deadline相同。Kernel实际规范回复[OperationDenied7,0,0,0]，再见mapped role11 ExitDeclare(status7,StageAssembly14)及原stop。SDK本地InvalidDescriptor11已越过，不能把这条FAIL改写为Start成功。

Kernel OperationDenied的具体拒绝门/owner/descriptor因果仍未知，后继独立定位，只有确认缺陷后才按窄OpenSpec实施，不由状态码推定某一权限或owner检查错误。本片不签Kernel接受、实际StartPrepare/PMStart、精确ordinary Process身份/VU/typedReady。argv交付、active IPC caller/bulk/provider责任、Device/真实HS transport、Assembler持久consume/typedClose/行回收、Unhealthy完整整代尾、DYNAMIC completion父项、第7/8、/app /deps实际运行与F2/M1继续开放。MM旧child保持既有有限完成，所有旧task正文及其它checkbox不变。

### 2026-10-18 F2 child LA intrinsic 与 generic grant 域冲突登记

以77d1c7a877608e25ec3cc2dad28ba4f08c808b4e为基底，在既有F2 / 2.1y.3a登记ORDINARY-LA-INTRINSIC-GRANT-DOMAIN-01，保持未勾。旧MM与SDK仅保持各自有限完成；本v2替代未授权的registration-proposal-v1，旧提案保留但不得应用。

确定静态合同冲突已独立确认：真实NarrowSystem child经install_kernel_handle以NONE/deadline0/0/budget0/depth0/stamp0/0的intrinsic观察handle安装，授权属于typed/meta层。call-preflight在完整typed creator与identity==lease之后，重复resolve并将该中性grant送入generic permits，强制与child对象非零撤销域比较。permits先比较stamp且无NONE/零budget豁免，必Revoked→OperationDenied7；deadline0亦非此generic域。生产仅删这四行335B，3ac768…→3df0aa…，不改neutral mint、generic Grant规则、其它Narrow父grant路径、权限/ABI或预算。AS-owned/nonclosing、原11words解析、actual local LA resolve/nonborrow/Occupied scope/issuer/workspace/deadline/epoch/parent revocation+charge、完整identity==lease/custody及outercurrent-MM/physical joint全保留。

冻结design3056B/70fbcd9b3f43d25b08ca46306b724c844ca679b4d27e2405fc48aee9aca84322与validation-addendum1486B/19a1a5bc2bad2e5abdf0006d01906285bfbfd3c9178697fa6a948e1b2a5f4ccf共同约束本片。复用原genuine derived child→MC seal→MM Reply pair Move的AS-owned接点，在原StartPrepare前补16行1131B prefix；另在既有真实TypedPermitAdmissionRevoked分支、旧early return之前补9行590B，确认原lease仍AS-owned/nonclosing并重进同prefix拒StaleHandle，原table snapshot不变。最终仅扩既有helper净25行1721B；旧方法/ignored/后继StartPrepare/StartCommit/reclaim oracle保持，不能说旧helper逐字不变。无新fixture/enum/callback，不手工铸造替代grant或恢复撤销状态。

初步red-v1源和失败独立保留。最终测试字节af39cb22c1e3b529d2cad01b6a45c373f1ef414b79918eadcb9849cae0f72397在red-v2与green-v1完全相同；同exact既有Started方法实际0P/1F→1P/0F、1587filtered，红合法prefix Err(OperationDenied)而期望Ok，错MM-as-assembler拒7、错launch拒StalePermit均先通过。actual binary/.d/log/request及两实际源独立核等，红绿714只有production四行删除这一源差异。red-v2 receipt996B/3f784cf5a5021b165fb4a8825d91e389e3b6a5680e8ded7f451bbe8c3cccf698；green receipt994B/3aa41d0d87a36f7eeb653301df0ae7d6938eb9caa638d5902fe4787c695c7ef3。Started exact不执行撤销分支，真实撤销负控须由完整formal旧方法实际执行后分别验收，不能拼称exact已覆盖。

旧同产物v4命中诊断保原FAIL/GDB1/QEMU0、820events/334pairs、source/输入稳定：仅seq334装7hooks→dispatch/rebind/call-preflight/creator/charge五入口命中→规范reply7→全部disable→Assembly14退出。所有PC联结实际ELF，未见custody或StartPrepare-core命中；入口不等于检查返回成功，未直接观察私有Error/charge返回，不签Guest唯一因果。新静态错误由真实红绿和后继fresh Guest分别建立证据。

最终必要矩阵为完整受影响Kernel formal-m1、fresh原20-call producer/Native13与双Kernel原54runtime+bootstrap+restore及16ELF成本、fresh原SourceCaller完整source-caller-host、同源原strict SYSTEM9与原v3只读ordinary诊断。完整roster/status/ignored reason/shouldpanic/执行多重度及旧失败须保持。layout叶仅c4 cfg，default=[]不编本leaf；曾提出的default补充gate已在执行前依cfg核对撤回，未执行/不声明通过，无关SDK/services/packaging也不机械重跑。SourceCaller/Guest只由原工具内部消费Source/raw，agent仅读公开源码/ELF/日志/metadata和opaque stat。

完整矩阵、新Guest及最终freeze独立审查前本child不勾。Kernel StartPrepare/PMStart、精确ordinary身份/VU/业务Ready、argv、active IPC caller/bulk/provider责任、Device/真实HS transport、Assembler持久consume/typedClose、Unhealthy整代尾、DYNAMIC completion父项、第7/8、/app /deps实际运行与F2/M1仍开放。此登记不授予reviewer产品/构建/Git权，不扩大其它实现。

### 2026-10-18 child LA intrinsic grant 域修复独立有限验收

最终冻结候选以77d1c7a877608e25ec3cc2dad28ba4f08c808b4e为基底，index270376B/1c4703e78872dc033b56f6ede5215a918926e1365545021ed91437c0d6e63964。714源、4产品/root文档、4个v2登记after及552公开证据逐项独立hash核等，5个opaque仅stat。产品/rootdoc的5hunk逆向恢复原index Git blob id，新evidence为完整新文件；范围仅本child有限完成。

静态合同与修复已核：实际derive_for_process经install_kernel_handle铸造中性intrinsic LA，typed/meta层持授权；generic permits对0/0 stamp与非零child对象域先比，必Revoked→OperationDenied7。生产仅删除call-preflight重复resolve/generic permits四行335B，保AS-owned/nonclosing、11words、完整actual LA/nonborrow/scope/issuer/workspace/deadline/epoch/parent撤销+charge、identity==lease/custody和outercurrent-MM/physical joint。其余typed/mint/generic Grant、权限/ABI/表/预算不变。红绿714仅这一production源不同。

最终同字节helper净增25行1721B：原genuine child→seal→Reply pair Move后插production prefix，另在原真实revoke分支早退前重进该prefix。无新fixture/enum/callback或伪grant。red-v1初步版本保留；最终red-v2 actual0P/1F、green-v1 actual1P/0F，均1587filtered，binary/.d/两实际源/request/log核等。错MM-as-assembler拒7、错launch拒StalePermit，合法case红为7而绿Ok。原方法/ignored/后继StartPrepare/StartCommit/cleanup oracle保留；旧helper确有扩展，不声称全部测试代码逐字未变。

完整formal-m1实际1583P/0F/5原I/0filtered；1588行完整Counter与旧formal逐字相同，含ignored reason、3个shouldpanic标签和执行多重度。真实revoke旧方法实际执行到新增AS-owned/nonclosing prefix并拒StaleHandle，表snapshot不变，原fresh-Move拒绝及Prepared目标断言仍在；该负控只签此接点。当前714精等最终green。layout为c4专属叶，default=[]不编此叶；default gate曾提出后在执行前核cfg撤回，未执行/不作PASS；无关SDK/services/packaging不机械重跑。

Fresh原20-call producer、17保存产物/.d/log、Native13原15次执行全RC0。185公开proof输入/139输出实际hash核等，3个opaque proof输入只stat；approved projection/原Native函数摘要保持。13个实际ROOT/LIMIT逐项核平，depth全等SDK基线：PM53824≤65264，MM112256≤130800，SYSTEM/NORMAL Assembler117792/116976≤131072，Package126656≤130800。双Kernel原54runtime+bootstrap+restore完整通过，40公开pins、wrapper原正文、ROOT顺序/全部OK均核；最大248432≤507904，bootstrap64224/64064≤65536，restore0。16ELF逐section独立解析：双Kernel.text各-128B，其余已列段同；Boot.text/rodata尺寸同但hash不同，其余已列段同，NOBITS只核尺寸。全部是静态成本，不代签运行/独立HS峰值。

Fresh完整SourceCaller实际1609P/0F/5原I/0filtered；1614行实际Counter精等C基线和roster-audit，包含完整ignored reason、3 shouldpanic标签、多重度，缺/增项均空。70,481,504B实际binary/.d/log/request/receipt全核，.d明确freshA manifest env-dep并含两受影响源码；正确fresh Source dir/generation/原22公开roster映射及714源核等，2opaque只stat前后稳定。原Rust测试705.51s、outer726.459738s，无过滤/改oracle/调timeout。Source仅由原Rust内部消费，agent未读/hash外部Source/raw/key。

同源原strict SYSTEM9独立通过：13公开pins、21events/9个exact角色和digest的canonical请求回复、同frame/sepc且PC+4，restore/finish全齐；saved observer逐字原OBSERVER，GDB/QEMU0/无timeout，输入完整metadata前后dict等，当前714稳定。只签SYSTEM9。

新同源v3原FAIL/GDB1/QEMU0保留，非timeout，815events/335唯一call-reply全同frame/sepc/PC+4，121MM Snapshot proofs逐项联结，9Window Success/50WouldBlock重放及SealLayout保持。seq333 Snapshot160返回Buffer与seq334 LA op1/Blocking/0inline/1attachment/descriptor/deadline精确联结，target等seq2 Narrow返回的child；Kernel本次规范Success[0,Process1125900007505931,StartPermit2533274857504780,0]。它们仅为Assembler-local RawHandle，不反推arena ObjectRef或实际运行身份；只签真实StartPrepare成功并越过旧7拒绝，不签StartCommit。

seq335后继Snapshot72亦规范Success，之后mapped role11 ExitDeclare(status3 StaleHandle,StageAssembly14)→原stop；原v3未捕获StartPermit staging等后续细节，不把3归给某一未观测调用。该新前沿独立定位，未确认错误前不放宽合法门或混入本片。PMStart、精确ordinary身份/VU/typedReady、argv、active IPC caller/bulk/provider责任、Device/真实HS transport、Assembler持久consume/typedClose/行回收、Unhealthy整代尾、DYNAMIC completion父项、第7/8、/app /deps实际运行及F2/M1继续开放。只勾此既有child，其它旧task正文与checkbox保持。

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

见[实施证据](20261018-ordinary-pm-caller-endpoint-domain.md)。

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

见[实施证据](20261019-ordinary-pm-receive-endpoint-domain.md)。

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
