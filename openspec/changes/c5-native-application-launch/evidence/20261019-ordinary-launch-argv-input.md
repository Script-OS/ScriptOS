# 逐次 launch 的显式 argv 输入

`ORDINARY-LAUNCH-ARGV-INPUT-01`，基底 `0d0fc31ae95e7dbb25ff1173ccbe1791e1ad0d97`。
最终产品候选为 `implementation-candidate-v4`，714份源码固定；本证据只支持既有 argv engineering child 的有限交付，不关闭F2或M1父项。

## 输入和原有权威

调用方逐次给完整参数序列，包含是否提供 argv0。Runtime 在分配 launch ID 或取得 Source 前编码并持有唯一 canonical StartupData；未退休的 operation 不允许替换参数。NoEnvironment 与 argc0 是两个约束。共享编码仍是 Startup2，最多256参数、单参数4096B、总长128..65536B；先检查再写，错误不部分修改输出。

MM Header 硬切 rev2/264B，word10 固定 startup_bytes，末32B 为现有 object_hash 的 domain+length+完整 canonical bytes digest，仅绑定输入。StartupChunk8 使用原借用窗口、控制字段、deadline 和双层 replay；线上顺序1/2/3/4/5/8/6/7。Source Move/Finalize 前五段必须齐全。五个 Vec 由同一 operation 保管；完整 checker 在各原检查点重查实际 EntryContract、完整 parser、NoEnvironment、无 display/provision，不移动取空原 Vec 或 clone 第二份64KiB。

StartupData 使用原一个 OutputRO mapping slot，按实际页数填充/PreparePage，尾部补零；全程复用一份4KiB staging，SealOutput 一次，SealLayout 带真实 canonical 长度，原11字 Start 参数不变。至多14个 image windows，加 Startup/Stack 仍为16槽；Kernel 只验原密封 RO+NX 映射与范围，不解析 argv payload。

仅独立 typed M1 SYSTEM Assembler、SourceSome、实际 ELF 只读 profile 和 typed source 精确匹配时，可将本次已签 Root 自身参数转交一次 selected action。测试机器显式配置 `["native-content"]`；通用 Runtime/checker 不推导该字符串，consumer 未修改。NORMAL、C4、SourceNone 保留 argc0，Root 含 provisioning 仍限4096B。

新增第八阶段需要每集合23条规则，canonical policy payload 从6688变6992B；原 Kernel 16集合/256总条目保持。新 Host fixture实际验证11×23=253后下一集合拒绝，余3条可填满256，失败不部分更改注册表。静态表示容量不代签实际 boot aggregate，后者由原 producer/SourceCaller/Guest 分别验证。

## 保留的失败

- 首份完整 Host 矩阵的 formal profile 因一个调用遗漏显式 `&[]` 编译 E0061，未产生测试 roster；修复后新冻结重新跑完整矩阵。
- 首次 fresh producer 的前15步通过，`prepare-kernels` 报 SYSTEM root8 InvalidArtifact。原 `minimum_startup_memory_usage` 仍无条件拒绝 Assembler 非空 argv；修复仅限 SYSTEM+typed SourceSome，entry/NoEnvironment/provision 检查和 heap/scratch/checked-add/预算保持。原命名测试补 SYSTEM 有/无参数容量相等、NORMAL/SourceNone 非空拒绝。最终原20步联合 producer 已成功通过此处。
- 原 sort proof 按预期拒绝变化后的源码；保留12项中的8P/1F/3E。完整重审12个既有 caller/codec 文件，补 independent assembler_runtime selector pin及旧命名方法内的 drift 负控，保原排序类型/数量/键/递归算法/编译器源码与界。reviewer 核准后才应用，原12项全部通过；实际 Native13调用图仍单独必验。
- macOS 高地址 Host allocator 被原 Sv39 SDK 拒绝，完整 MM creator 定向运行的失败保留。该新 fixture 在默认全量 profile 明确 ignored 原因，另以真实 Linux LP64、non-PIE、单 arena执行；没有 fake GVA、全局 allocator hack或放宽原 guard。

## 最终 Host 与静态门

根目录：`target/evidence/m1-20261019/ordinary-launch-argv-input-v1/`。

| 完整 profile | 通过 | 忽略 |
| --- | ---: | ---: |
| Shared all-features | 697 | 0 |
| Services M1+C4+package lib及两bin | 465 | 1（新 low-address fixture） |
| Services C4+package lib | 465 | 1（同fixture） |
| Services default lib | 337 | 0 |
| Packaging all-targets | 438 | 27（原有） |
| Native SDK all-features | 80 | 0 |
| Kernel default | 1196 | 4（原有） |
| Kernel formal-m1 | 1585 | 5（原有） |

每组0失败/0过滤，保存实际完整 stdout/stderr、test binary、相邻 `.d`、request/receipt；714同v4固定。仅两项批准的 Shared 名称由232→264B、seven→eight；原 method/status/ignore reason/shouldpanic/多重度按 harness 核。历史33fb/00ba/54e2是前置基线，并非0d原样完整旧树；v4与v2完整 Counter 精等。SDK旧C4/current all-features的实际 Cargo feature集合均仅c4-memory-import。

`linux-mm-complete-v5` 真实执行新完整 MM fixture，128/4224/65536B对应1/2/16页，所有Fill/Prepare/oneSeal/真实长度/零尾/同一4KiB地址和 Prepared replay；最后Fill注入的规范结果是 WouldBlock，重试原15字，不能称 noncanonical/UnknownKernelStatus/lost reply。该 Host seam不代签真实 Kernel/HS/Guest。

应用后的原 Python reducer56项、sort12项全部通过。新 Header/分片顺序/旧rev1和旧descriptor19拒绝同时验证；原 finite mapped-cancel reducer仍不是完整 launch/D90验收器。

原 producer B2：`/Users/lordcasser/workspace/scriptos-artifacts/m1-argv-input-0d0fc31a-20261019-v2`。20个原步骤全部通过，Native13原 `_start` 图与 canonical SP 界全部通过。双 Kernel 各54 runtime roots+1 bootstrap+1 restore-prefix，即每侧56个根；全16 public ELF 与A3逐section成本保存。预算未抬，静态门不代签运行期 heap/resident/HS峰值。

## 同次实际 Guest 观察

B2同源 strict SYSTEM9 原门通过，9个规范Ready请求/Success回复逐个同frame/PC+4，21events，GDB/QEMU0，非timeout，188.180s。独立的v14诊断仍保留原FAIL/GDB1/QEMU0、非timeout、240.086s，原1024calls/600s上限与provenance/cleanup未改。

v14有929events/381calls/381同frame、role、sepc+4回复，零pending。实际VU入口与VS发布frame的SATP/HGATP、PC/SP/TP/a0/a1/a2精确相同；a1为150、a2为2。仅一次128B公有header显示argc1、8B record、payload14B、contract0x77、NoEnvironment、无display/provision/reserved。没有读取参数、环境或provisioning payload。

同一Native frame后继实际CurrentExecution请求为 `[2,1,0,0,0,0,0,2]`，即ExitDeclare(status1,reason0)。公开provider1的actual answer为`C.LI a0,1; C.JR ra`；原consumer源码/ELF均未修改。以公开consumer entry0x17f8推算的base关联后，实际exit sepc落在其0x38f8 ecall；这是代码位置的相符关系，并非Guest执行字节的独立hash证明。

PM在360取得target/epoch，362同Permit Start为Started；同target Observe/Progress先见Reclaiming序号1、2，375见Completed序号71/无pending。2→71之间由原idle driver前进，不冒称PM主动执行69个单位或逐步观测HS transaction。

378原Read取得完整1280B公有Completion：Process9/1、exit1、ExitDeclared/ProcessSelf、status1、epoch10，context为System1/1、workspace1/1、PackageInstance1，AS9/1。AS闭合结果Reclaimed→generation2，11leaf/11unique/11scrub/0retained、0remainingAttachment/owner；Published historic_owner是Thread9/1，pending0，finalized为1thread/0handles。current_view_count9是全局观察，不能当目标剩余9份资源。

Read的原uaccess成功分段为8+1272+8，共观察1288B、canonical1280B；output取原请求word5，word4是exit。381 exact Process/exit ACK回复 `[0,0,0,0]`，分类Acknowledged；未读PM私有journal，内存接受顺序由原PM代码和实际ACK调用联合说明。未观测持久consume、typedClose、slot重用。

另存offline `public-satp-completion-join-v1.json`：VU SATP `0x8000a00000052f98` 经原vm::satp_encode公开编码反解为mode8、asid10、root GPA1392082944，精等同次完整Completion的AS闭合公开字段；term/closure的AS、Process/exit、epoch10精等。该附录不修改原入口事件“仅uniqueStarted不足身份”的限制，也不比较VMID与workspace数字。它用于硬件地址空间与公有Process事实关联，未增加Guest读取。

完整 SourceCaller 实际运行1611通过、5原忽略、0失败/0过滤，harness806.21s、含编译/保存826.395s；原22项public输入和714源码均稳定，opaque只stat，旧1614事件全保留，恰增两Kernel方法。保存70,600,624B实际binary及相邻13,312B `.d`。

`restricted-source-entry-chain-v2.json`把生产链另列：独立机器System/workspace1/domain4的run选择，source object64cf6507…与complete-selection29b49962…由原producer `checked_native_source` 精确核等。公开fixture的instance0/root0/entry0/executable0绑定consumer，slot9显式绑定provider1；实际MM复用完整catalog/selected-source、实际held Source每byte和intrinsic metadata复核，原creator用同checked placement的唯一exec window entry_va生成Start words。B2原producer、SourceCaller和实际entry/exit位置关系按此受限来源链核对。未独立读取或hash Guest executable bytes，不把代码位置相符当额外测量；没有为了补身份扩大Guest读取。

父7/8、业务Ready、实际ProcessSelf/Namespace初始slot交付、DYNAMIC/生产IPC/Device/满journal与Unhealthy整代、Assembler持久consume/typedClose/slot复用、F2及M1均保持开放。进程内Native dependency调用不能称为生产IPC业务调用。

## 磁盘与输入边界

仅原 producer/verifier/SourceCaller内部读取 actual external Source/raw和外部测试密钥；agent stat-only，不打开或hash这些 bytes。v14只读一次128B公有 StartupData header及1280B公有 Completion（原copy观测8+1272+8），不读 argv/env/provision payload或PM私有journal/Rust layout。

失败 native Cargo cache结束且无open fd后清理1.629GiB，实际 public ELF/log/.d、失败回执和诊断产物保留。自己已结束的 byte-identical Host test binary副本做hardlink去重，原路径/bytes/mode/pin全部保留；活动 cache未清理。

## 原件索引

以下路径均相对上述ignored证据根；原件保留，不将诊断FAIL改写为PASS。

| 原件 | bytes | SHA256 |
| --- | ---: | --- |
| `implementation-candidate-v4/freeze.json` | 127521 | `0e3c068fce5f2d4a206094d4b1d378cc3e3c40f4b208077fff84f270422e5257` |
| `fresh-producer-v2/receipt.json` | 513 | `2a2b4d983d7c44b598b064a0537ecd2ede8331b57bd34b9342729b4a83f75912` |
| `producer-native-audit-v1.json` | 36684 | `d880ae04ac15365ff8dc40be4e0a3cbe984a6e9a6760ccb5969c04b329553773` |
| `source-caller-full-v1/receipt.json` | 1380 | `54d56739322d76c769216340044382a386bece1d973290bc8485b744cc3defa7` |
| `source-caller-full-v1/roster-audit.json` | 374279 | `66618fa06d31c7fb46d9ee5a1b8f58c36cce3054aaabccc4c6297026f5c47ea1` |
| `current-linked-gates-v1/receipt.json` | 167387 | `d3a46b47f1231a78d48329b24a50c6d1c5f8db4008ced93fd1191320024dad3a` |
| `elf-cost-summary-v1.json` | 9931 | `6fba3bfbc17c7a721062a6eae9f06a23c013f11957888660b51d2cfcefd03500` |
| `system9-receipt-v1.json` | 3859 | `944e9d2cd1289073078d7b798975225d471eb91517bd83d3e9b47e52892cefe9` |
| `strict-system9-audit-v1.json` | 1428 | `bf1d217515f85c28c1d56aee3e40a6e1ff1e9eb7d15d73a122ded4a96d075940` |
| `guest-argv-completion-v14-prepared/index.json` | 2393 | `c43aca27c0d753046b860bf4d733847d6b36e6960a5b382274eec15e03e7d77f` |
| `guest-argv-completion-v14-prepared/diagnostic-receipt-v14.json` | 3609 | `655b2919d280f9f80cfefe614cdb4a8cd59c27319208d4ee7550f8231aa156d8` |
| `guest-argv-completion-v14-prepared/diagnostic-disposition-v14-v1.json` | 24511 | `6f977b213853f6d2e1fb2c008c34decb46546d76636dad6ca4bf9c1acec1fd21` |
| `guest-argv-completion-v14-prepared/public-satp-completion-join-v1.json` | 2356 | `b3f2a15caa24c292f97144e0bafb142aeb05de18dfe63dad36e2b27011284603` |
| `guest-argv-completion-v14-prepared/restricted-source-entry-chain-v2.json` | 5681 | `02c3a52f2e9fd688454cadef498438d56db94942ffa74bbc1c4bcd58f3866740` |
| `roster-inventory-v4.json` | 1080876 | `b7a3a113f4a46cedfe3256f6d87d321bb62f501ee31663e8d24479ecb31bdaf9` |
