# ORDINARY-PM-COMMIT-DEADLINE-01：current-PM Commit 有限执行验收

基底 `146b5d271c45e3ed636188a8c636cbc0b27956d2`。本片补既有 Commit attempt 期限协议的执行层：原 PM 协议测试、SDK/Shared framing 到真实 current-PM 生产共享 body、原 genuine 生命周期机制分层验收。它们不组成 PM server binary 与硬件 trap 的联合执行证明。

## 改动与实际状态

仅改两个文件。`production_runtime_ordinary_start.rs` 把原 Commit body 抽为共享函数，生产 wrapper 仍提供原 `formal_boot_now`；Host 仅替换 rdtime 来源。共享 body 除 now 来源和同一 Shared Commit 常量的完全限定名称外，归一化后逐字等于原 body。原 current 五元身份、请求形状、attempt 时钟门、owned permit/source、缓存终态、Unhealthy 与独立 LA/grant preflight 的顺序和状态保持。`formal_runtime_pm_current_tests.rs` 只追加两个方法及两个短 helper，原测试全部字节保留。

新方法从原 SYSTEM9 Ready、真实 Assembler LA、MC/AS、typed Move/Receive 建立同一个 Prepared target 与 PM-owned permit。current 负控经原 park/Wait/idle/resume/wake 事务切换，没有手填身份或清 active 绕过 gate。实际执行覆盖：

- attempt 早于/等于 now、epoch 不符、Clock 错误零效果；坏形状和非 current proof 在读 Clock 前拒绝。
- 合法提交的 wire epoch/sequence 等于真实 StartFact；本次 attempt 过期的缓存重放先被 no-effect 门拒绝，fresh same-permit attempt 返回同一 Started，LA 期限已过也不重发 views。
- 新 world 的真实 child LA 在 1900/epoch9 到期；1901 的有效 outer attempt 不延长 LA，返回与真实 Term epoch/status 一致的 TargetFailed，Wait terminal 和原 MC initial teardown owner 已建立。
- 经原 Audit D90 进入真实 Unhealthy；Consumed/failed 的同 permit 规范重放保原结果，fresh Commit 拒绝。

同 Runtime 直接观察 PM/Assembler tables、target lifecycle/StartFact/Term、child LA usage、MC lease/AS phase/free pages 和 Permit Wait source。父 SystemIssuer 的 `children/drafts_remaining/staged/closing` 没有新增 getter：它们由原 genuine World 测试实际断言，结合原共享 body 的无效果顺序审查分层验证，不写成 current-PM fixture 直接采样。原 genuine replay 另核 Fault views 不二次发布。把第一次 Host 返回值不交给假想客户端只模拟未观察结果，不称实际硬件丢回复。

## 同源完整门

冻结候选 `candidate-v1/freeze.json` 为 118521 bytes / `fbef34e2fa7dd256b9f894691ff0ef2d4d8b8603afb4c36617415bb5a242ee69`，补丁 16477 bytes / `9541d028e1f4e684719a238396264c483bb409a219e4ca0c8763d17c2aa7e2cd`。714 源固定，其他 712 等上片已验收源。

11 个完整 Host profiles 全部 0F/0filtered，旧 Counter、ignored reason、should-panic 与次数精等：PM official M1 27P、official C4 32P、M1+C4 27P；Services M1+C4+package 与 C4+package 各 467P1 原 I（原 MM/Assembler bin 各 0），default 337P；Shared 697P、SDK 80P、Packaging 438P27 原 I；Kernel default 1196P4 原 I、formal 1585P5 原 I。C4 完整门实际包含原三项期限/unknown 协议方法，formal 实际包含原两项 LA terminal/replay 方法。实际保存的 77 个 executable 与 .d、Cargo artifact/Running 和源码固定独立复核。default .d 不含本片两变更源，formal 含生产共享源但不含 current tests；不能把外层 714 固定说成各 profile 都编译全部文件。

最终断言版两个 exact 各实际 1P，使用旧 B2 ABI24 输入，只签该 Host 共享路由。新 producer 输入的完整 SourceCaller 同最终714源实际通过：1613P5原I、0F0filtered，870.16s（测试本身848.64s），旧Counter/reasons/should-panic/次数精等，仅新增这两个方法。实际新编译并保存的binary/.d、Cargo/Running与fresh manifest以及原22公开输入重hash稳定；两opaque输入仅stat前后稳定，原编译Rust fixture内部消费Source。

新 producer 原 20 calls 全 RC0，251.12s，712/714 before-after 稳定。原 Native13 proof 各 root、canonical SP、输出与 stage receipt 实际复核。双 Kernel 各原 54 runtime + bootstrap + restore = 56 门全通过；runtime 最大 248400/507904，bootstrap System 64192、Normal 64032 均小于 65536，restore 0。原 ROOT/BOUNDARY、递归与 unknown 拒绝及预算未改。

16 个公开 ELF 实际与前片 B2 比较：13 Native ELF 字节全同；两个 Kernel text 各 +18 bytes，Boot text +40 / rodata +16，所有 .data/.bss 大小不变。Kernel BSS 各 30908416，Boot BSS 2996016。这是静态 section/stack 成本，不是运行峰值。新 SYSTEM9 原严格observer实际RC0，wrapper189.40s，GDB0/QEMU0/non-timeout/inputs stable，21 events包含九组canonical Ready与后继restore/finish；范围仍仅九canonical Ready，不代签ordinary Commit硬件联合门。

## 失败原件和边界

首次 Host 编译 RC101/E0425，0 rows、无新 test executable；原 Commit 常量的 parent import 仅 RISC-V 可见，改同常量限定名后重编译。随后 v2 与 backtrace v3 各实际 1 FAILED/RC101，有真实 binary/.d；测试错误地在 PM 仍 current 时调用 observed-idle 恢复 helper。只补新 test 的原 park/wake 事务后 v4 通过。v4/LA 初探早于 wire-fact/Term 断言；最终 exact 重新执行，不能追绑旧 PASS。

证据 runner 的旧 PM baseline 选择也保留：v1 未区分 M1/C4，v2 是 pre-custody 阶段；v3 改用 post-custody official pair，v4 加精确完整 Counter、所有 summary 零过滤和总行数硬门。11 个完整门实际使用 v4。原 post-custody official PM 源 173123/fe1742… 在已验收的 endpoint domain 提交 `2e820cc5` 后为当前 173113/3a269…；M1 old official27 与最新 combined27 Counter 精等，C4 old32 精等，无新增豁免。

Native/cache 原生产和 linked 已结束、原公开 executable/ELF/.d/proof/receipt 保存复核、lsof 无打开文件后，清自有 Native Cargo cache 2052243494 bytes；本记录生成时Host cache/home保留供最终review复核，不宣告已经清理。Native proof原request/receipt的188 inputs前后metadata精等；清理后117个保留公开input另实际重hash、3opaque仅stat，68个历史compiled cache（34 rlib/34 rmeta）已不存在。root删除前原helper只核13报告/stack输出/canonical SP/原stage及20artifact/.d，未独立预先重hash全188；该68仅保留原内部自检与历史pin，不补造文件，不追称agent全188重验。未读取/hash opaque Source/raw/private handoff 或私钥；原 producer/verifier/Rust parser 内部消费与 agent stat-only 分界保持。

只允许本 ID 有限验收。真实 PM/硬件 Commit lost-reply 联跑、物理 D130 完整尾、revoked cleanup 与 Reply terminal 其余联合门、required initial ProcessSelf/Namespace 的合法 source/coordinator/escrow、provider159、owner/client、bulk、Device、持久 consume/typed Close/full journal、父7/8/F2/DYNAMIC 和完整 M1 继续开放。

## 原件索引

本轮原件根：`target/evidence/m1-20261019/ordinary-pm-commit-deadline-execution-v1/`。主要是 contract v2、candidate v1、route-extraction-audit v2、probe-history-audit v1、final-host-audit v1、fresh-producer v1、producer-native-audit v1、current-linked-gates v1、linked-cost-summary v1、SYSTEM9 与 source-caller-full v1 各 request/receipt/完整 logs、system9-audit v1、source-caller-full-audit v2、native-retained-inputs-audit v1、ended-native-cargo-cleanup v1。post-run audit v1把仓库六个公开.bin fixture也拒绝，未生成audit，后继proposal builder v1因缺audit中止，只有ignored partial after图；没有动正式账本。v2仅明确允许这六个frozen repo fixture，外部opaque仍禁hash。源、实际 binary/.d 和失败日志均保留；各层保持上述实际覆盖边界，受保护账本仅按review接受的exact after图应用。
