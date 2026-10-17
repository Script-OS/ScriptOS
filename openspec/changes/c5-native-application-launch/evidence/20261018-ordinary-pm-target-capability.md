# 2026-10-18：普通 PM 的 per-target CoordinateReclaim 观察

基底 `2c0452ee9098fbbdedae1116314d8726442d027a`，接 handoff 第7项。本片完成授予、原槽缓存、exact replay 和 typed Close 前置机制。`ORDINARY-DYNAMIC-COMPLETION-ACK-01`、健康代主动 reclaim、完整机器与 M1 仍开放。当前接口见 [Native21](../../../../docs/interfaces/kernel-abi/native-abi-v21.0.md)。

## 原权威链与最小交付

原 boot sealed PM 身份、当前 process/thread/frame/SATP/workspace/generation、原 PM publication 与其原表中的 unique/unpinned ordinary Prepared StartPermit，共同授权 operation4 `AcquireTargetProcess`。原 retained AS/MC 与 workspace 检查先于 table.issue；表满、非所属和错 scope 零发布。通用 Life intrinsic 没有 PM role 事实，明确拒绝该操作。正式 PM route 才能调用它。

首次授予原 target 的精确 Process generation，rights 仅 `CoordinateReclaim=4`，deadline/budget/delegation/revocation 为0。原 ProcessSelf known mask仍3，boot/StageSelf 不扩权。Prepared Permit 原槽新增一个 `Option<OrdinaryTargetProcess>`，保存原 PM incarnation 和唯一 raw，沿原 Consumed/Aborted/finalizer 保留。cached retry 重核原 local slot、exact target、canonical grant 和非 borrowed 属性，无需旧 target arena/LA/MC 仍活；Close或local slot复用后返回 stale，不补发。首次获取限 Prepared；终态从未缓存和在PM接收前cancel的authority恢复仍未交付。

原 HandleTable 的 Restrict/Duplicate、所有 request/result/initial transfer 共用边界拒绝该观察。typed Process MetaClose 只摘原 local slot，不保活、不 release target lifetime、不查 target arena，也不 ACK completion。正式 unhealthy PM 只能收回已存在的缓存观察或 Close，不能新授予。实际 epoch/deadline 拒绝仍在原 clock gate，SDK严格解码 `[raw, nonzero epoch, 0]`。

Native ABI硬切21，Requirement v4 framing/domain、Native ABI ID v2、Startup2不变。没有 read/ACK/ProgressReclaim opcode。PM server尚未调用Acquire：必须先有跨 Reply/endPending 的长期custody，再接完整记录/DeathJournal，避免新增不可达cap。

## 执行边界

- 新 capability test 执行 Move/Borrow/Delegate/DelegateExact 的 same/cross table拒绝，Restrict/Duplicate/generic Close拒绝，typed Close及local槽复用；无 retain/release target effect。
- 新 Life tests 执行表满零效果、exact repeated acquire、Close后不补发、真正foreign workspace、终态未缓存拒绝与原通用intrinsic拒绝。它们不伪造正式PM身份。
- 原 genuine owner World 的 Published 和真实 CommitDeadline→StartFailed 路径，在Commit前从原 typed received Permit获取观察；跨原五页Release/ACK、对应Published/OrdinaryUnpublishedRollback closure、AS finalizer、MC退役与同Process槽generation+1复用仍重放旧target。保原必要IPC/Device门，未执行新cap与nonempty Device联合路径。原Permit关闭/回收后，typed观察Close仍不访问旧target。保留原容量、全部旧测试和ignored。
- World provider实际是MM actor，不能签正式PM/current/health授权。该fixture原手工completion ACK只用于机械复用控制，不证明PM journal，也未新增Runtime自动ACK。实际执行core cached/exact replay，保存首次tuple作为oracle；未执行ecall回复丢失或PM客户端Unknown状态机。
- 真实PM-current/Unhealthy route只经源码独立审查、RV64检查和实际emitted核对，尚无Host同Runtime联合行为执行，更无Guest。PM长期custody、完整CompletionRecord读取/DeathJournal先接收再exact ACK、有界主动ProgressReclaim、PM死亡前未交付的恢复、完整13根资源53门/F1/F2/M1继续开放。

## Native21 测试语料与失败保全

证据根 `target/evidence/m1-20261018/ordinary-pm-target-capability-v1/`。原before600公开源/config输入不足以覆盖所有嵌入语料；先登记5份Shared公开wire binary，再在编辑前保全86份完整公开Native fixtures和machine catalog，扩为692输入。全部新增baseline逐字匹配Git base，三份旧adapter记录的删除亦在允许范围；不读取/hash私钥、opaque Source、raw disk或private handoff。

Shared原Python生成器只把Kernel ABI20改21；独立wire golden分别只改offset36/1712一字节，fictional对象hash和interface digest保持原README合同。保留18/19拒绝并增加真正20拒绝。两个其他golden分别为M1 topology与SYSTEM Root PackageRevision：补充topology probe将13个root及issuer major还原20，重现旧pin，再核21；它复用原canonical hash实现，17 filtered为独立probe，不计测试门。root revision另以独立LE preimage重现20/21两个pin。

Native ELF、manifest、EntryContract和Ed25519 provenance由原 content/closure/note producers重建；使用真实Homebrew LLVM23.1.3 clang/lld/objcopy，删除3份过时Native20 integrated-assembler记录。外部新测试key仅由原producer消费。content双次的14份self artifacts及3份完整source records必须逐字相等；83份当前输出逐字安装，不patch ELF notes或放宽checker。machine catalog保留原两项action、268B和原provider选择；原checker派生新的RawStore ObjectId/commitment与完整source selection，保独立machine builder公钥，仅替换fixture signer并按原KeyId排序。这些是公开fixture批准，不是完整机器producer证据。

所有失败历史保留：早期Host测试compile WaitCore shadow错配、Aborted close结果断言错误后修test；Shared旧wire goldens3fail、topology旧pin1fail；随后 Shared integration descriptor字面值20的1fail；旧Native corpus导致services81fail/packaging8fail；scratch catalog helper先漏alias（194B未安装），后误用Package ObjectHash替代RawStore ObjectId（Binding拒绝）均记录并修原helper。root revision scratch encoder先遗漏p_paddr/loader宽度，独立probe失败保留，修正后重现两pin。fixture v2 wrapper未处理3份已删adapter记录而在任何producer启动前失败，v3修证据inventory。没有通过减少roster/容量、过滤测试、替换真实输入来让门通过。

单`c4-memory-import`的system-services lib test仍有base已存在的六处missing assembler_ordinary编译错：lib.rs需要c4+package-verification，assembly_runtime.rs的include只需c4。该债务单列 `ORDINARY-SYSTEM-SERVICES-C4-TEST-CFG-01`，本片不混修。正式双feature门独立记录，不能覆盖单feature失败。

## 最终验证与实际成本

原692公开输入，99变化（含3删除）、593与基底相同。source-final-v5.json SHA256 `36f59c1fa7fe26707f123899314adc19e5387d3782ed0dc6757ef32f07d373e1`；exact binary patch233843B SHA256 `cd0d969bfd1d8f413f22d413bcbf43e3fdf025bfc9254dd6e43326b0f7264808`。18条最终命令归一同692输入，17条RC0，单C4既有配置编译失败1条独立保留；不宣称18门全绿。final-source-join-v1.json SHA256 `7d3b945dbe887b39e2d27e33cd3a6c365c2d4ac5f8e339ef87e546ba973f2266`。

| 最终运行 | 全部harness合计：pass / 原ignored / filtered | receipt SHA256 |
| --- | --- | --- |
| `host-v8` | 1555 / 5 / 0 | `02db3825da22adffed636d49e3d29644d642ef899c1832e99c6df4425d2c3ef6` |
| `default-v3` | 1174 / 4 / 0 | `cd2656341d0262686454d6757b34880864162e962a9b4dc999fbaacdb2abe006` |
| `shared-default-v4` | 439 / 0 / 0 | `841b8d29847f07e123d86a10b4739be00c3c1d5a2a270932fc4edd818360e419` |
| `shared-all-v3` | 684 / 0 / 0 | `6626350414af57c9fce57bf5e222e2f2e0e5ef09c44d4832c436ae36b3e84b22` |
| `native-default-v3` | 20 / 0 / 0 | `2a5f9d1c2d7876c95761e3867f93f02ef3eda75f13ea7e86fb776b09e6b0dcc4` |
| `native-c4-v3` | 76 / 0 / 0 | `699538cada2d176640cdd21568201912ca662a1f6e9a38fa7badd2275e7a3869` |
| `services-default-v3` | 332 / 0 / 0 | `71cce6edcf242955c11c95b166ece9b1da057108d6e826697ae899aff3ff3b37` |
| `services-c4-v3` | RC101；六处既有cfg错误 | `a0ea3147759b09bd0f4cd5548895645342c8d273c510b9678b674d9bbe303fff` |
| `services-c4-verified-v2` | 456 / 0 / 0 | `8f97562fcba4b3bc30a4fa03649fd5888d39f2cd02698d8a6cbc4046b2c95dad` |
| `packaging-default-v3` | 437 / 27 / 0 | `50c6b5d4f3fe565751c3dc9a74b3d3ad774f75ceaaf678e4b211e2557ab830d9` |
| `packaging-all-v3` | 437 / 27 / 0 | `e329ed3b6f468f301aa221fd1cf16b647a219327bf78364c60be269baa2d014e` |
| `pm-default-v3` | 18 / 0 / 0 | `d808be06232fb511f2e007739030b42e9e89d0afb9672e30c09c536aaa45bf07` |
| `pm-c4-v3` | 18 / 0 / 0 | `4ee664963fd8a3be0be97b3c050c0173d1b32a757b64ada7f27a191ee78b9c11` |
| `pm-m1-v3` | 11 / 0 / 0 | `42d9defa3e7e80151fa28436a45f0bfa4d1fec79cee6a51b398f6c3a0071e6f9` |
| `host-c4-v3` | RC0；check/emitted | `0022e5bfa33f457d7ed7dca20faca17bb585d3b0fafc35025092962419f3a0aa` |
| `rv64-v5` | RC0；check/emitted | `eff3ecd1f91dba8cb51402275a359df720606c803eb4ab0fa58bd4eec611efb9` |
| `rv64-native-v4` | RC0；check/emitted | `fa6996f1a47c919f5e5c2bb554ea385cc00f617f76c0fa8c252e6ade67a6e30c` |
| `codegen-v5` | RC0；check/emitted | `2582b8d05fdf9902b9ffe769808ea122c76e52cace1231e6ef0830c8e6218277` |

Host stable、原32MiB测试栈、jobs2、incremental0；offline/locked，无测试过滤。Shared与packaging全量package执行含integration/doctest，最后一轮使用Cargo no-fail-fast显露完整roster，未跳过失败。packaging每配置lib203pass/23ignored，全package437pass/27原ignored。changed15份Rust文件声明475→482，新增7、无旧声明删除；scope原ignore1和should_panic1保持。原Kernel5/4 ignored保持。RV64固定nightly-2026-07-20/custom target/build-std。actual artifacts与全部失败、日志和compiler identities均保留。

### actual emitted 的有限成本

codegen-v4命中Cargo fresh，缺compiler type-size stdout，分析器拒绝。随后只更新lib.rs mtime、内容SHA不变，强制codegen-v5实际compiler重跑。692输入稳定；不是借旧source布局签新片。actual ASM17396418B SHA256 `56d68c066b280e756ba4c9746c20c369ee6c05910a8c23b0338b61f32f9a4c93`，LLVM58181372B SHA256 `a217a87f089836cae43bdea4209f87629e952cd886c749a228da8d0cc1038d5c`；2598条stack records、20个exact symbols和7类布局，report SHA256 `e530468f7e8d6781faf677cb115e80f426aa664611daed3afd23b3d283d2a0b4`。

| 新路径实际方法 | 单帧 bytes | call数 | memcpy/memset数 |
| --- | ---: | ---: | ---: |
| acquire_ordinary_target_process | 224 | 8 | 0 |
| close_process_reclaim_coordinator | 112 | 3 | 0 |
| formal_handle_pm_capability | 1776 | 60 | 5 |

PM dispatch helper没有独立ASM/LLVM define；它的alias-scope metadata和Acquire/Close调用位于该实际caller，不能写成零成本。相较上一片caller1728B/47calls/5copies，现在1776B/60calls/5copies。PermitSlot344→368B、OrdinaryTargetProcess及Option均24B/align8。FormalRuntimeStorage仍30896128B/align4096，FormalTerminalScratch25584B/align16，PreparedOrdinaryDynamicD90为18704B/align8；结构padding不能签linked BSS或机器image成本不变。单帧不可相加代签完整调用图、SYSTEM/NORMAL53门或Native/Guest栈。

### 磁盘

最终命令全部结束、核461个历史/最终实际工件并双次lsof无打开文件后，只删除本轮两个Cargo target和两轮content的四个rust-build树；1779项依赖/指纹与C4 metadata保留。移除cache allocated毛量2068520960B，非保留证据后的净磁盘增量。cache-cleanup-v1/receipt.json SHA256 `a58e8e40158175b3d37076191470c3a6629273fa16343b9230fb76f4a5e9598e`。原public fixtures、失败和emitted证据均保留，无无关缓存删除。
