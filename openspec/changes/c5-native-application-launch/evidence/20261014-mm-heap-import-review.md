# MM heap 初始化：import 字段与地址空间范围

## Scope

原 `2.1y.3a` ordinary MM 联合候选的功能 review。候选曾位于
`/tmp/scriptos-m1-ordinary-joint-20261013`，环境恢复后目录缺失；本次使用保留的
`memory-manager.rs` 快照（SHA-256
`dda991a4230b07c96a4306a08dcf929c762d777dfa31f368663ca3f3a7924bf8`）
审查 `wired_heap::initialize`，不宣称主工作区已交付或实际 Guest 已启动失败。

原始快照、最小实验和逐次结果保存在
`target/evidence/os-review-ordinary-joint-20261013/mm-heap-scope/`。
实验调用实际 `BootMemoryImportStreamView::parse` 与 `MmBootRegistry::stage`，
selector 判断复制自候选；没有运行 RV64 allocator 初始化或修改产品。
持久主工作区的 import 文件与快照完全一致，registry 文件虽有其他分支差异，
本次调用的 stage 函数一致；差异与 hash 已记录。

## Findings

1. **P2：合法 FullyMapped heap 必然被拒绝。** 候选同时要求 `population == 0`
   和 `committed_size == BYTES`（2MiB）。实际 import parser 要求 FullyMapped
   的 word41 为零，typed `committed_size` 直接读取该字段；原 materializer 也仅
   为 DownwardStack 编码非零值。合法 heap 经 parser/stage 后仍为零，因此候选
   会在 allocator 发布、Ready 之前进入 `entry_contract_failure`。
   [现行 ABI 所继承的字段定义](../../../../docs/interfaces/kernel-abi/native-abi-v9.1.md)
   同样要求 FullyMapped 的 `initial_committed_size` 编码零。应遵循 population
   的实际语义和原 import 完整覆盖校验，不将栈的增量字段解释为通用已映射大小。
2. **P2：全表按 GVA 匹配混淆不同地址空间。** 候选先匹配所有 object 的 base，
   再将 root/AS 不同视为失败。协议只禁止同 root 内重叠，合法其他 root 可以在
   同一 GVA 放置对象。应先限定 MM root/AS 的对象集合，再检查 heap 的唯一性与
   属性；不能要求所有进程共享全局唯一虚拟地址。仅修第一项仍会触发此拒绝。

## Validation

两组合法 stream 均含两个 root、两个 object、513页；MM heap 为2MiB、512页，
另一 root 为单页对象。两组只改变另一 root 是否使用同一 GVA。实际 parser 与
registry stage 均成功。`attempt4-contract-controls` 的分解对照 RC0：

| Selector | 不同 GVA | 不同 root、相同 GVA |
| --- | --- | --- |
| 原候选 | 拒绝 | 拒绝 |
| 只限定 root | 拒绝 | 拒绝 |
| 只修 FullyMapped 字段语义 | 接受 | 拒绝 |
| 两项均修正的实验判断 | 接受 | 接受 |

额外对照将 FullyMapped word41 改为2MiB，重新计算 digest 后实际 parser 返回
`InvalidRecord`。这排除了通过修改 fixture 去迎合候选错误判断的做法。
原首次 offline 缺 hmac 未编译、attempt2 的合法对照拒绝（RC101）、attempt3
非零字段被 parser 拒绝（RC101）全部保留；最终对照通过不代表产品已修复。

## Repair verification

持久候选 `target/m1-worktrees/ordinary-joint` 已将判断收敛到原服务库的
`mm_core::approve_boot_wired_heap`，Native 初始化调用同一函数。实际快照先限定
MM root/AS，使用 FullyMapped 的零字段语义，并检查512页。逐字提取整个实际函数
编译运行，没有改写谓词或错误出口；实际 parser/stage 的异址与跨AS同址两组合法
stream 均返回 generation7，非法非零字段仍被 parser 拒绝。

`attempt5-extracted-candidate/result.json` 记录 RC0、768份输入与工具 hash 稳定。
实际函数 SHA-256 为
`52588d09ccf74d283a245bc96159065641c489dc0422d9b07542b77165c0ff20`，
服务调用点快照 SHA-256 为
`bc0066f8e56aea8f2dde9d8bea5a199e75739170da05ec004b72060f86a876c2`。
两项判断缺陷在此快照的有限 Host 回归已通过；尚未执行 native 地址计算、
`Heap::new`、allocator 分配或 Ready。自有312541653B构建目录已清理，源码、
日志和收据保留。

## Open work

修复验证已同步 coding。后续须核完整生产构建和实际 Native/Guest 启动；
完整 heap 预算、OOM/D90、ordinary wire
与 AS/source 生命周期仍按父任务验收，不能由此最小 Host 对照代签。

## Independent MM Native build and remaining proof gate

`target/evidence/os-review-mm-native-20261014/summary.json` 保存持久候选735份
冻结输入、135项 dep 输入哈希及原命令。原 nightly-2026-07-20、fat LTO、
mm-linker 单 MM 构建 RC0，输入稳定。实际 ELF 为1490984字节，SHA-256：
`e5b34c077e6a8544105a2c0dbd55bd8e3df946750d1525bfb5d484d684f78f78`。
其独立堆 PT_LOAD 精确为2MiB、文件大小零、RW、32KiB对齐，地址
`0x190000..0x390000`，符合本项布局约定。

原样提取的 Native ELF/call-depth 检查函数在原131072上限下返回 RC1：
`formal-native-sort-bounds.py` 报 shared/src/lib.rs 证明输入指纹变化。
`sort-input-mismatches.json` 保留 general 闭包的 shared/lib、memory_service
及 Audit 附加闭包变化。此结果是证明前提失效，不是编译失败，也未证明栈超限
或栈预算通过。必须重审对应闭包后恢复原检查，不能仅刷新哈希。最大单函数帧
serve_system_memory 为10400字节，不能替代调用链上界。

本次未取得整代 canonical Stack/SP 投影，不签完整13根 Native 或 Guest。
Heap::new、实际分配与 Ready 仍未执行。结束时仅两个非 MM dep 的 packaging
文件变化；构建源码、ELF、工具身份和原检查日志均保留，自有190733478字节
构建缓存已清理。已同步 coding，原3a与完整运行期预算继续开放。

## RootImage and assembler window accounting follow-up

`target/evidence/os-review-ordinary-resources-20261014/result.json` 冻结738份输入，
通过实际 packaging 方法的两个原 Host 测试：SYSTEM assembler 第三窗口为
8KiB/2页，virtual、preserve、resident 各精确增加2页；缺失窗口、NORMAL使用、
地址别名拒绝。MM独立startup及2MiB/32KiB对齐的ZeroedPrivate heap通过，512页
计入原resident/preserve账，startup不重复计费。测试使用合成ELF输入，不是最终
编译Native映像，不能代签整代物理/import预算。

原 `m1_system_assembler_artifact_binds_checked_profile_and_local_shape` 首跑
RC101，仅因旧断言bulk_windows=2，而新合同明确3。独立review测试保留原完整
流程，期待3并核第三mapping、原MM client、profile3和ReadBorrowed，首跑通过；
原失败未删除，coding已收到原测试维护项。此处未发现新产品功能反例。

静态linker在通用data段非空时为6个PT_LOAD，加startup/stack恰好达到原
MAX_ROOT_IMAGE_MAPPINGS=8；仍须对最终实际ELF和整代import容量验收。
结束时mm_core等四文件漂移已登记，不将冻结测试外推到新增初始化合同。
仅清理自有407004945字节build，五项日志/测试工件hash已独立复核。

## SourceSelection scope change: current fixture prevents acceptance

新approve_boot_wired_heap增加SourceSelection参数，静态生产链从实际MM builder
核source workspace/generation与policy一致，经startup原样传入初始化，比较import
memory_policy中的同域字段；未把业务generation与import header.generation混同。
此处尚未发现新的判断缺陷，但不能继承此前不同函数/ELF的验收。

`target/evidence/os-review-mm-native-20261014/heap-provenance/` 保存739文件
冻结和两次原定向测试失败：首轮review命令缺package-verification，纠正features
后仍RC101，均在qemu_system_source_fixture构造处失败，未执行新增Some(source)
检查。仅review副本的临时诊断定位到DependencyBindings::check返回
Profile(Declaration(AbiRequirement))，诊断改动已恢复并保留diff。

六个有/无section的consumer/provider ELF均已声明ABI18，但嵌入requirement digest
为 `dec414239f59a1ee12459d5512cf4c91f12b1e1248f0eeb438dc7f3a90aa51cd`，
同冻结shared实际计算为
`713ef3007bddef869beb91610c78c4a6af0fbf522d61b63db1cc72708b2ef2fc`。
因此不能只看ABI数字，或沿用更早的1test通过日志。须对当前完整ABI依赖重新
生成一致fixture/产物并重验正控制；未修改fixture或checker来绕过拒绝。已同步
coding，新增provenance门与当前Native/Guest仍未独立验收。

## SourceSelection finite repair verification

`target/evidence/os-review-mm-native-20261014/heap-provenance-v2/review.json`
保存新740文件冻结；三个原定向测试各1 passed，输入全程稳定、完成时candidate
无漂移。实际parser/stage/approve接受匹配的Some(source)，原generation错配
拒绝；独立workspace单轴负控制先同步charge owner确保import本身合法，再由
新增门拒绝。mm_core SHA-256：
`676ded94b489337eabbdc98b06c1a117d80e2e194c1d95cba7b8ad2895a8c923`。

原build_m1_mm_root_artifact实际生成image并经RootImagePlan validate、MM角色
StartupData decoder往返，精确保留同一selection；另有原startup角色测试通过。
仅review保留产物的插桩再跑通过，输出plan448字节、image12288字节、selection
496字节，三份hash已独立核对。image SHA-256：
`aa8b39a16d3683d2171221f81f4cc405f247b883df45208698c0d6112c0b8463`。

此正控制输入来自原机器m1_system_native_source_selection，即独立pre-ELF
批准输入；producer ELF为原mm_fixture_elf。并未通过qemu_system_source_fixture
完整content checker，也未运行实际新Native ELF的ignored测试。此前因ABI摘要
失配失败的快照/日志原样保留。新增scope判断在此范围内验收通过，完整checker、
实际Native、运行heap和Guest门仍开放。最新Native成功日志缺完整编译输入绑定，
不能继承为当前候选验收；仅自有1462302759字节build已清理。

## Preserved real ELF to RootImage verification

`target/evidence/os-review-mm-native-20261014/real-elf-producer/review.json`
把现存实际MM ELF独立保留，SHA-256
`eb3a58006399188db519ade58c552f381e4020673721ad15e2a614bb79cc7729`，
1490984字节。原真实ELF ignored测试显式执行为1 passed/0 ignored；仅review
插桩保留输出，不改产品判断。740份producer输入恢复后稳定，ELF前后相同。
原coding日志虽然写通过，但未记录实际ELF路径/hash；独立结果只绑定本次保留
输入，不替其补签历史来源。

SYSTEM、NORMAL及Some(source)三组真实plan/image经原Shared RootImagePlan、
StartupData与memory_page_usage独立解码通过，八项输入/输出hash已复核：
每组6 mappings，image1630208字节，startup872字节占1页；唯一堆为2MiB、
ZeroedPrivate、0 source bytes、32KiB对齐，512页只计一次。测试profile采用
64KiB stack和2个guard页，对应virtual928/preserve785/resident926页。

这些是原test root_policy下的实际产物，不能代签完整machine配置或整代容量。
Some(source)仍为机器独立pre-ELF批准输入，完整content链另验。保留ELF的
原编译输入代际缺完整receipt，本轮没有重建Native，也不证明当前源码生成此ELF
或静态栈预算通过。结束时仅c3_profile.rs并发变化已记录，自有515698322字节
build清理；源码、ELF、三组产物及原解码reader均保留。

## Native18 actual compiler provenance and heap layout

`target/evidence/os-review-native18-mm-receipts-20261014/result.json` 独立保留
原native18-joint-machine-a的685项producer源输入，前后全部一致；MM dep-info
136项均在原manifest且hash相同。实际Cargo receipt SYSTEM fresh=false、NORMAL
fresh=true复用同ELF，各RC0，ELF 1490984字节，SHA-256
`0db3d829580f8170ba0f951291eaabb7009cd60637f3dbb4c9bc50de67649d8a`。
原命令、flags、target、linker、lockfile、compiler contracts和工具可执行文件身份
一致；MM按原producer不使用generated include。工具身份不扩称完整外部sysroot/
registry/transitive shared-library内容清单。此证据关闭本次新MM产物的编译来源
缺口，不追溯补签旧eb3a ELF。

独立ELF检查heap为RW PT_LOAD/NOBITS，0x190000..0x390000，filesz0、
memsz2097152、align32768；ALLOCATOR 0x143538、PAGES 0x144000均在arena外。
这只验证布局，不证明运行期heap import/分配/OOM或D90。未重建Native，无新build
cache；实际ELF、输入、编译回执和失败日志已独立保留。

13根compiler receipts均RC0，但原prepare-kernels RC1：
`SYSTEM roots rejected: InvalidArtifactProfile`。无post-ELF bindings、prepared
kernels、原Stack/SP proof或completed产物；不能从.stack_sizes存在推调用链预算，
也不代签整代内存、runtime admission或Guest。该generic错误尚未定位具体拒绝
分支，不能直接指认为MM root构建失败；具体根错误通常另带root_index。

同目录provenance-triage.json窄只读核对实际公开key与冻结源码一致，Package、
Assembler和group使用同keys slice/epoch1及同roster encoder，未发现确定不一致。
现场未保留两root startup bytes，不能宣布实际相等门已通过或彻底排除该分支；
未执行producer、不重复预算测算。

## Actual root footprint and aggregate resident rejection

`target/evidence/os-review-native18-mm-receipts-20261014/root-footprint/result.json`
及footprint.csv保留13根ELF独立metadata，全部与原receipt/copy hash匹配。NORMAL
复用同MM，携带2MiB heap、REGISTRY 746808B及allocator PAGES 300544B；heap
初始化先于side contract preflight。此为资源扩散事实，未证明NORMAL功能故障，
其runtime operation/Ready仍保持NORMAL合同。SYSTEM assembler独有8KiB ordinary
window，NORMAL无该段。Package/assembler动态allocation floor不在ELF heap段，
不能用PT_LOAD和代替RootImage全部启动页账。

e5b34c旧MM到0db3当前MM的RW/BSS/heap/registry尺寸相同，text只增792B；旧
e5属于同ordinary heap方案的早期候选，不是已验收Native17基线。此比较不能否认
整个ordinary功能相对Native17的成本，也不能替代整代预算。

coding既有actual-root-diagnostic日志SHA-256
`f8e352a4696b3e56eaba36da6a48a6b3634d69d4659eca4a908fc2996330a4ec`
沿同machine-a inputs运行，保留原check_minimum_startup_memory判断。日志显示
root_profiles/verify_provenance通过，各根均在1024页内；SYSTEM合计virtual3943、
preserve3396、resident3925，对照原workspace4096/3584/3584，仅resident超341页
（1396736B）。13个当前输入与原receipt相符且copy前后稳定，但该诊断执行时未
逐项记录hash；这是原失败的具体分诊证据，不是正式producer通过收据。

NORMAL裁剪不能解决SYSTEM超额；仅删除heap段会破坏当前无条件初始化。沿原
3584页预算核实际owner数据和存活期以选择最小SYSTEM改动，不能将ELF缩小自动
当作可回收页证明，也不为本次SYSTEM拒绝另引入NORMAL编译变体。实际producer、
原Stack/SP、运行期heap/OOM/D90与Guest门继续开放。

## Heap capacity basis and architecture decision boundary

`target/evidence/os-review-mm-heap-capacity-20261014/result.json` 冻结314份相关
源且零漂移（非完整compiler输入），检索35份既有日志未找到实际MM有限heap峰值
回执。mem allocator允许1..64个32KiB页，因此2MiB不是硬最小值；但当前linker
ASSERT、RootElfMode::Mm、approve_boot_wired_heap及Native BYTES共同精确绑定
2MiB。现有完整checker Host PASS使用Host allocator，heap import测试只验映射
页账，均不能证明更小heap可运行正式consumer。

Header预留catalog/record/source/package四个Vec；checker借用输入并分配packages/
object refs/graph/namespace/state/loadplan/projection，Source核验再运行checker。
完整内容没有因此复制第二份，但辅助结构与原输入同时存活。successor先reserve
新输入再退休旧operation，仅属于owner支持的条件路径，当前one-shot bin未实际
执行，不当已发生峰值。不能从单Source或单Package上限推整个heap容量。

若提出缩容，最低证据应使用正式consumer完整输入、原mem::Heap与原checker，
记录各阶段requested/allocated/live/peak和实际分配失败layout、页占用/连续空闲
范围；payload peak不能独立排除size-class保留和碎片。同时验明确Capacity拒绝、
unknown保留及原fatal/D90收尾；有限容量允许拒绝，不要求所有语法合法最大输入
都成功。没有这些证据时，不按341页缺口倒推heap大小或裁剪checker输入。

3584同样是当前批准的machine/profile预算，而非本review新增的永久架构上限。
不能只改门槛让旧代绿灯；若完整需求和代价分析支持正式profile变更，应在原
OpenSpec明确选择并统一重验物理arena、import、VM、HS和Native等实际容量门。
局部heap优化期间保持其他consumer quota与recovery reserve；不能为了守住当前
数字牺牲所需功能，也不把未经验证的profile扩张当作已解决。

## Confirmed stale current architecture capacity descriptions

`target/evidence/os-review-resident-doc-consistency-20261014/result.json` 冻结
main/candidate共18份文件，零漂移；两侧四份架构正文逐字相同。两侧实际C4
BOOT_PRIVATE_RESIDENT_ARENA_BYTES均14MiB，slots按4096B派生为3584；VM leaf
独立4096。正文仍称当前C4 8MiB/2048，另有未限定C3的M1 4MiB/1024段落，
属于确定工程文档不一致，不是本轮新增的runtime失败。

最小同步位置保留于minimal-sync-locations.json：memory-service.md的317、
392–405、467、1363–1366行；execution/startup-and-exit.md的2374/2437行；
kernel/address-space-and-memory.md的108–115行；architecture/index.md的98行。
当前14MiB的正确end-exclusive为0xC5000000（base0xC4200000），7个2MiB
extents；C4 codec公式38+16*22+128*55+3584*27+128*19=106630 words，
853040 bytes。这些是当前代码事实，不批准未来扩大profile。

随coding最终容量决策同步上述正文及公式，沿原3a新增明确待办；不另起大型
change。C3仍4MiB/1024及37448words/299584bytes，C4独立4096leaf和每页
16attachments不机械改动；历史产物/回执保留其原容量。review未改架构正文，
避免与正在形成的容量选择冲突，也不从文档修正代签任何Native/Guest门。

## Capacity dependency graph for the pending architecture decision

`target/evidence/os-review-capacity-dependencies-20261014/result.json` 冻结414份
相关源，零漂移；未选新容量、未构建或测试。当前machine logical workspace
preserve/resident3584是独立literal policy；physical arena A=14MiB派生N=A/4096
=3584，进而决定fault/materializer resident、MM page-record和HS ledger数组。
修改quota本身不增加physical storage；修改arena也不会自动修改quota。

C4实际import按W=38+22R+55O+27P+19B个u64 words计算，transport
T=ceil(8W/4096)，原boot门要求P+T<=min(N,4096)。最大record storage为
106630words/853040B，对应209页transport，不表示最大P可同时占满N。原边界
测试条件R16/O128/B0为P3390+T194；B128为P3386+T198。producer诊断3925页
包含Package/assembler未来启动allocation floor，不能直接替换canonical blueprint
的semantic P。

VM的4096 leaf attachments及240个4KiB页表页是独立上限，aliases/devices/
transport各自占leaf；地址空间拓扑还可先耗尽页表页。HS按2MiB frame持整个
arena lease，当前每local为7frames，SYSTEM/NORMAL各持实际backing。arena
改变还会移动后继WORKSPACE_MEMORY_RESIDENT_BASE；须核对齐、private branch、
真实frame availability及kernel/source/control/table/recovery完整账。四类各512页
reserve是独立lease，不能当ordinary spare capacity。

派生数组增长须重编MM/kernel/HS并验证真实ELF/BSS、原stack/restore及placement
门，不能按页差机械加栈或手改restore偏移。最小同代复验是选定policy和physical
profile→重发root/local-kernel/manifest→原logical startup门→canonical
semantic+transport admission→独立VM/HS双workspace账→原Native/kernel/HS
预算与恢复门。此依赖图不使任何尚未运行的门变成通过。

## Candidate 16MiB profile preimplementation review

`target/evidence/os-review-resident16-preimplementation-20261014/receipt.json`
明确为PREIMPLEMENTATION：coding已选择新候选resident16MiB，保留Preserve3584、
per-root1024及原栈/quota；检查时代码、决策文档及review处理矩阵尚未落地。
本轮仅原公式/策略源码预检，无新构建、原方法测试或容量门PASS。

| 项目 | 当前14MiB | 候选16MiB的公式预期 |
| --- | --- | --- |
| physical resident slots | 3584 | 4096 |
| 每local 2MiB frame lease | 7 | 8 |
| 后继dynamic GPA base | 0xC5000000 | 0xC5200000 |
| C4最大import bytes / transport页 | 853040 / 209 | 963632 / 236 |
| 独立global VM leaf ceiling | 4096 | 4096 |

原三轴memory policy不要求Resident<=Preserve，V4096/P3584/R4096满足现有
关系；这不证明实际用量或物理足够。boot_materializer的原hardcoded边界负控
须迁移而保留：R16/O128/B0预计P3877+T219=4096成功，next3878+T220=4098
拒绝；B128预计P3872+T224=4096成功，next3873+T224=4097拒绝。仅P4096
可放入record ceiling，但加最大T236为4332，仍应拒绝；不能删这一负控。

按既有Host OptionPageRecord160B，新增512槽单项预计81920B/20页，不含其他
派生metadata及新编译layout；旧MM resident943不能补签新per-root1024。待实际
变更冻结后，仍沿原producer、semantic+transport、VM/HS及Native/Guest门验收。

## Implemented 16MiB original Host boundary and codec verification

`target/evidence/os-review-resident16-implementation-20261014/result.json` 保存
743项稳定冻结源，首尾无漂移。Jul20 nightly、原32MiB Host栈、offline/locked：
kernel formal-m1/joint的原resident_budget_tests两项、no-default C3两项、原
Shared容量/stream roundtrip/policy codec五项均首次RC0，共9 passed。14份原日志/
回执hash父独立复核全部一致；原失败未发生，本轮没有修改产品/测试判断。

P+T比较器body与14MiB冻结逐字一致；新3877/3878、3872/3873及P4096+
transport拒绝均实际执行，小schema控制通过。C3原959→Ok65、960拒绝保持；
两版Shared容量37448/299584及120454/963632与canonical stream/codec一致。
仅test的physical/leaf关系由>改>=，因为两者现在同为4096，未增加runtime leaf
headroom。自有688MB build已清理，所有源码/commands/logs保留。

此有限门通过不认证新MM根仍在1024页、kernel/HS/frame/restore/stack预算、
设备/alias瞬时leaf需求、整代runtime admission或Guest。producer A的编译来源
只属于原14MiB Native18快照，新16MiB必须重新编译并完整绑定。

## Capacity docs reconciled; new matrix attribution review

`target/evidence/os-review-matrix-attribution-20261014/result.json` 冻结49份
处理矩阵/原回执/文档；四架构正文正确区分main14MiB与candidate16MiB，并保留
C3与独立leaf。两份文档后续main/candidate共4个漂移已记录，父保存diff确认
没有容量数字漂移：扩容前逐轴核定替代机械一起增加，resident G-stage描述另
修正。原文档陈旧数值待办在主3a有限关闭，未改任何历史artifact。

矩阵SHA a9704611…冻结版还须更正C01当前one-shot验收范围及P05引用：12/
default10确由joint-resume两份原日志和selected source-hashes支持，不能归给
bounded-receive-final独立receipt。后者8次成功执行只有7个unique test（其中
四Chunk复跑），后来publication/default是另一阶段freeze；分开引用不混代计数。
key0只修正当前正常恢复前提，保留旧WrongPhase分支。198/22与1367/5属历史
有限结果，未升级为新16MiB或source-caller七phase通过。已同步coding改其矩阵。

## New full Host logs and preserved stack preparation failures

`target/evidence/os-review-resident16-host-coverage-20261014/result.json` 保存
19份日志/feature context，零漂移；父补原parent/ordinary_inputs工具命令与RC。
新kernel formal-m1全库在原32MiB Host测试栈下1367/0/5，source-caller-host未
编译。Shared default仅lib319；C4完整显式含raw-store-format等features，29suites
650/0/0（含2doctests），与旧552不同配置，不能直接当新增98项覆盖。VM71、
gateway38的独立retry使用64MiB Host栈；父核全部109个unique test名也在原
32MiB全kernel通过集中，因此不需扩大产品栈或为这些已绿用例另重跑。

原kernel full默认线程栈失败RC101与gateway默认栈失败均保留；前者独立副本
`os-review-resident16-host-stack-preparation-20261014/original-failed.log`
SHA-256为840cd7cb70bee98f39b3836e5fa85ecf299417414629518ad09ccfd4a1136998。
它在1372项刚开始时stack overflow/SIGABRT，无完整套件结果；原命令未显式
设置32MiB，coding确认遗漏并按原配置复跑通过。不是Native栈预算finding。
HiveBase Jul20 RV64为`check --lib` RC0，无Host test执行或实际link/预算证明。

这些命令/RC已认证，但日志与fingerprint未建立完整当时source freeze，不能
替代独立743源九项有限门，也不能补签新Native整代、实际源/七phase或Guest。

## Recovered original HS harness and actual caller Host input connection

`target/evidence/os-review-local-source-harness-origin-20261014/result.json`
核实原Git archive及恢复record hash匹配，Cargo/lib源码只更换路径。此HS
boot_store/FrameLedger/source/aperture原模块harness使用epoch7 synthetic
manifest、model root和kernel bytes，不消费producer B，不进入nine_ready或
ordinary auth；未来PASS仅对应其运行的原组件。测试DTB初始缺失且原archive
保留准确字节，lockfile随后修改留.original；后续运行须按新实际输入记录，不
拿初始恢复hash代签当前文件。review未执行或修改harness。

同`os-review-resident16-diffusion-20261014/source-caller-host-connectivity.json`
窄核：实际caller-host需B assembled/machine-manifest.rs与source.bin/32B digest
（原fixture sequence1）。`--lib --features source-caller-host`不需要仅formal
binary使用的LOCAL_KERNEL_PROFILE env，也不调用旧tracked manifest()，因此
旧tracked3584并非该Host门的阻断；该文件仍须纳入完整source freeze。新M1 CLI
输出独立prepared/assembled目录，不刷新tracked qemu-virt-m1-profile；晚改
tracked文件必须新freeze。配置扩散22源无漂移，未发现新overflow或删功能。

## Producer B real progress and old HS harness compile failures

`target/evidence/os-review-hs-harness-b-progress-20261014/result.json` 只读保留
B初期回执/输入/MM，观察时13根compiler RC0、prepare-kernels RC0，正在
system-kernel阶段、无completed。B 685项source-content与live逐项一致，未
复用A；MM新ELF SHA-256
`da9eef77d0d04d4012c125b1ff3017fa16d4b101e970c79d9398b6a6abc2f50b`。
prepare通过是越过A驻留拒绝点，不证明后续kernel/HS/stack/runtime或Guest。
后续独立核来源及实际RootImage/整代预算后才可更新验收。

旧HS恢复harness三次失败完整保留：前两为offline缺blake3/hybrid-array依赖；
project-lock版lib8编译错误、lib-test最终9错误，没有Running tests/test result。
当前模块需要FormalTimerPlan/KernelBootstrapReceipt及device退休API，旧stub
没有；旧for_test/source_view与DTB fixture也未同步。它是过时测试接口准备
缺口，不证明产品容量故障，不要求产品迁就旧模型，本轮无重跑/产品修改。

## B actual MM compiler and prepared RootImage budget verification

`target/evidence/os-review-native18-b-mm-20261014/result.json` 绑定新B MM ELF
SHA-256 da9eef77…2f50b，1589312B，SYSTEM/NORMAL各136项dep输入全在原685
manifest并hash匹配，request/flags/contracts/Cargo和actual generated kernel
includes一致。冻结输入、保留产物与原packaging/shared rlib稳定；live随后仅
m1_boot_source.rs修复漂移已独立保存，结论不外推到live。

窄utility链接原B库、使用精确MM ELF/公开同代输入，原startup encoder与ELF
builder重构后先断言package revision/plan/image三个digest强等prepared原profile，
首次compile/run各RC0，再由原Shared reader读取。两侧实际plan512B/image1716224B、
startup872B/1page、6mappings；128KiB真实stack（不是旧test64KiB profile）。
唯一2MiB heap是ZeroedPrivate RW、source0、32KiB对齐，512页三轴各单计。
resident139+2+277+512+1+32=963，preserve277+512+32=821，virtual963+2guards
=965，均<=原单根1024页。没有签名重验或新producer替代，prepared强digest绑定
本次重构；只关闭B MM实际初始根预算有限门，不证明heap运行峰值。

parent-check-receipt.json再次独立核792保留文件hash、685冻结源、两136dep和
两库/输入/output算式全部匹配，并直接解保留plan。B十三根、prepare及两kernel
RC0，但assemble-source RC1 Source(ApprovalMismatch)，无HS/原Stack-SP/
completed。实际运行heap、Source/AS/PTE/D90和Guest以及整代预算仍开放。

## C source, independent startup import budget and remaining runtime gates

C原20calls含13根、两kernel、source/raw及HS均RC0，generation10 complete source
已存在；原自动Native栈门缺rg失败，未产生completed。另一次原Native13栈门
RC0只按其实际范围记录，不覆写失败或代签完整producer/Guest。C原686源与
caller Host的投影匹配，后续kernel/helper改动另列，不混入C编译回执。

`os-review-resident16-actual-transport-20261014/result.json` 以C实际source经
原RootImagePlanView逐13plan/image校验，与B prepared十三组字节全等。
MM实际计划的965/821/963页账仍由同字节计划支持；不据此替代新代原compiler
所有输入绑定或实际heap分配执行。辅助initial Wired/import计数SYSTEM为
P2921/T162=3083，NORMAL P1610/T88=1698，原budget都接受。两侧原kernel
语义验证此前已因Assembler bulk拒绝，辅助计数不能绕过该前置签准入。

这与A原policy minimum resident3925并不矛盾：minimum_startup_memory_usage
在初始Wired数上加Package2MiB以及SYSTEM Some Source的Assembler64×32KiB
两个动态arena floor，各512；它们仍由MM按需commit。A MM初始943而C/B为
963，故3925-512-512+20=2921。只验bootstrap import同时live未超，不宣称
16MiB覆盖完整运行期峰值或由此撤回A的原失败；MM heap真实分配/OOM、Source
收尾、MM fatal D90、完整Native/Guest仍沿3a。原库/reader/gates未放宽；详见
phase-capacity新节及父7211留存hash回执。

## 2026-10-15：D 完整 producer 与两侧 kernel 资源门

D generation11原20calls/自动Native13均RC0，有原completed；C自动门缺rg
失败及无completed历史保持。独立D库/原Shared reader对C→D逐13计划/image
及13 Native ELF全等，MM实际965/821/963与128KiB栈/2MiB heap初始预算可按
同字节布局有限沿用，不把它说成新的实际heap分配测试。D两kernel已改变。

修复Host以C实际Source通过两侧原root-plan、实际blueprint及原admission/
resident预算，初始Wired+transport分别3083/1698页；不是运行期两个动态
arena floor或16MiB完整峰值承诺。九caller原Host方法也已9pass，相关
source/input冻结及4042父hash回执见phase-capacity/progress新增节。

D额外原kernel栈门两侧均失败：SYSTEM bootstrap66256/65536，NORMAL66112/
65536；每侧51 runtime根及HS原栈/13负例通过不能抵消。原3a已登记P1，保持
原预算修复；Guest未启动，实际MM heap/OOM、Source/AS lifetime及D90和完整
ordinary运行期联合门继续开放。D producer completed不含这些额外验收。

E generation12已随后完成自身原20calls/自动Native13，原两kernel/HS静态门
也均通过，bootstrap65344/65200≤65536；只有限关闭D栈超额，未提高预算。
686源/366保留交付稳定，13 Native ELF及approved plan/image digest保持，
两个kernel实际变更。MM初始根布局不因此当作新的heap运行测试；实际OOM/
Source/AS lifetime、D90、continuous MM与Guest仍待联合验收。原Host scratch
回归只复核已有回执及其来源限制，详见phase-capacity E新节和1105父hash回执。

E随后两条实际Guest均在HS protected-store前置启动失败，未到kernel/Ready，
尚未执行MM heap或ordinary请求；新P1沿原3a定位，不把该stage诊断推定为
heap分配/OOM或第三窗口因果，详见progress实际E启动证据。
