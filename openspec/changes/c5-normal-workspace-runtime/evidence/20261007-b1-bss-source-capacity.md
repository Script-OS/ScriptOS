# 原 B1：纯 BSS source 容量闭环

2026-10-08（证据目录沿用20261007批次），parent `c482b545c30961b321aefe9ed0cfca47eef79f74`。仅完成已记录 `2.2-joint-native-source-capacity`；完整 provisioning／资源冻结／publication／guest／M1 开放。

## 最小产品改动

正式 linker 增加六个显式 PHDRS，按原 RX／R／RW 顺序保留 text、metadata/rodata、GOT/data，再把页对齐 NOLOAD BSS 指定到独立 RW PT_LOAD；原 PT_DYNAMIC 为 R、空 GNU_STACK 为 RW。没有改变 section 顺序、地址、入口、隐藏 bounds、sealed RELA/GOT 或初始化逻辑。原 ELF converter 对空文件 RW segment 已生成 ZeroedPrivate，plan/materializer 不改；完整 BSS 仍计入 Resident backing，零源映射仍须原 extent scrub 和逐页零内容检查。

现有实际输入测试增加两真实 ELF→完整 BSS→ZeroedPrivate/source0 的检查，并改用原 QEMU `BOOT_SLOTS` 作正控；独立8KiB host slot作容量负控。generic gate不固定当前runtime偶然字节尺寸；Root按实际旧／新 ELF核完整尺寸和地址相同。没有增加运行实体、codec、预算、quota或owner。

## 实际构建与不变性

保留 E18 已实际编译的十三个 SYSTEM9／NORMAL4 root ELF、原每root编译器/target/Cargo/codegen/linker契约和原build-history身份字段，逐字重用；不称本项重新构建十三roots或批准正式签名。两个immutable local include亦与原123277／42597 B完全相同。

本项 Native source-v1 的674 scoped inputs与当前基线只差正式linker；两个kernel输入表相同，Nightly2026-07-20、原RV64 target/formal-m1配方，实际include新路径及前后身份／`.d`留存。两kernel fresh=false、RC0，20.243698667／1.904983042 s。

| 实际工件 | B | SHA-256 |
| --- | ---: | --- |
| SYSTEM ELF | 2523312 | `8475f2259e8e8195e7866ba0be9e61ec68a652652919be34c5fe720da2f0b987` |
| NORMAL ELF | 2506856 | `d96f4e56cf11ee3b5382961eb8393f92927938ce9ddc027708409886be57b95a` |
| SYSTEM KernelImageBytes | 1777664 | `46e1e53f567ec33feb44814eb30af9b00843cbd37c2ff1df76f4b8acec5c0454` |
| NORMAL KernelImageBytes | 1765376 | `018fd9b2d7f415fb1a9662c637079597c7542dd69219aba558c470be6d082d7c` |

对旧／新两ELF的每个 SHF_ALLOC section核类型、flags、地址、大小、alignment及源字节SHA，全部完全相同，包括text、RELAs、GOT、data、完整BSS。BSS每侧25038848 B，原FORMAL_RUNTIME_STORAGE25030656 B保持；SYSTEM BSS仍从0x1b2000、NORMAL从0x1af000，原image_end不变。两image各减少25038848 B；四ELF PT_LOAD加stack/table共六个既有plan mappings，未放宽12上限。另留readelf/符号完整日志。Native source-v1→最终host source-v3仅现有actual测试文件不同，Native producer相同，不称host重编译为Native rebuild。

## 原槽容量与控制

两个generation21／22 source均为 **6750400 B**，含原4096 B槽头最低 **6754496 B**；在原 **33554432 B**槽中保留 **26799936 B**余量。原RawStore/local memory、placement、stack64KiB/table256KiB与workspace4096V/2048P/2048R、512×4 reserves不变。source少50077632 B；此完整source差值包含plan/padding变化，与两image合计50077696 B减量分别计。

每代原9／4 roots、38／18 objects，经原approved Manifest/topology/ELF/localinclude/provenance/Catalog/trust/peer/bulk gates验证、canonical source parse与slot signature preparation；56原对象跨generation同字节，两个source/header不同。13root objects和detached provenance仍与E18原输出完全相同。两头真实protected_slot_bytes为32MiB。这里仍是显式fixture epoch7／provenanceA5／boot55的typed构造控制，未代表唯一受审阅machine provisioning或正式trust批准，未写RawStore namespace/disk WRITE/FLUSH、执行publisher/handoff或guest。

最终actual ignored case另行RC0／8.782611250 s，1passed／210filtered；完整packaging lib同最终binaryRC0／4.231462083 s，**190passed／0failed／21ignored**。其余historical ignored gates没有代签执行，不称whole workspace tests。实际最终hostbinary11487176 B SHA `88d0786e543ac1bea24c60b86d589a80928be772b795317f582fc21ab0b1b052`，actual fresh=false、full库fresh=true。

23精确负控保持：8KiB source容量；zero sequence；交换或追加ELF；交换或追加实际source；两固定object indices；epoch；两侧memory／placement／stack／table；完整RawStore、ManifestCatalog、混合ownerCatalog、同workspace、实际NormalAssembler必要memory下界。22原漂移错误与E18同类型，容量门在原encoder继续返回SourceCapacityExceeded。

Root读回 **386checks／0fail**，独立15份Ed25519（13 detached＋两个不同槽头）、跨两代112对象与56同字节、13原对象／records、实际ELF/includes、源scope和准确错误均通过。Python未独立计算BLAKE3／revision／key-id或建立native process read trace／registry/sysroot hermetic性；原Rust gates承担完整语义和摘要。85份本项实际Cargo `.d`保留。

## runner／读回更正和未完成边界

第一次host copied spec的metadata-only includes监控列表仍指E18旧路径，测试INPUT_DIR已读取E19复制后的完全相同include；真实两Native receipt及`.d`均消费E19新路径。保留第一次spec/回执，修正监控路径后同测试重跑；最终source-v3再次使用正确路径。此更正没有产品改变，也不把旧路径监控写成新路径消费证明。

Root第一次手工plan读回误把offset24的bootstrap ABI当作mapping_count，RC1；读原shared解码后修正到offset32，386项读回通过。原错误脚本／失败原因留存，没有产品门失败。source-v2实际gate也通过；v3只移除两项偶然size常量，完整旧／新尺寸由独立实际section对比核，不修改Native输入或编译include。

原2.2／2.2-local-compile-producer的唯一受审阅机器入口、final Manifest发行、原2.3／2.3-resource-startup／2.3.4完整MM退款/Ready与物理准入、两actualkernel nested stack、2.5／3.1.13／普通应用／guest／M1继续开放。source不携带零字节不等于runtime存储或Resident/backing预算减少。独立审查、归档成员回读、自有target清理和commit/push在交付前完成。


## 独立审查与交付保全

独立候选审查已接受并 STOP：8663checks／0fail、2918选定输入稳定；两轮完整census3906payload／252078713逻辑B集合mode/bytes/SHA相符。两侧各11个alloc section与12关键symbols保持，完整BSS source0但Resident totals不减；15Ed及15内存signed-prefix变异负控通过。原candidate五live paths和未来第六archive边界准确，原global完成项保持开放。

审查原11files／6169255 B及2465 B outside freeze独立核原／复制mode/bytes/SHA（含目录）相等并保全；主MD5977 B SHA `5b61281eca3102205034c19f1da3b5bc8be7e7f35205563321006b2844afd441`，主JSON2056851 B SHA `be863119ca1ef565e513b43abf25bd7bb96a2d351634cc390681d5060901504b`，outside SHA `5fca1ec3dbb0f5fe2e4f575013416040f3c7e803e7fad1ae7c97cebfe8579926`。保留审查器最初SOSSLOT1误用及按原M1 SOSSLOT2合同更正，未当成产品失败。

最终[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-bss-source-capacity.tar.xz) **13619424 B** SHA `a8e422eaf05a18e2de52a9c98860d642e2eb6011d8d682cab624f393ad4c38a3`。3922 payload＋1manifest，2931hardlinks只指先前核验成员；流式核每个实际regular／link成员mode/bytes/SHA、合法prior target与完整集合，全通过。manifest SHA `d153b9c9cabd2f5b41c08fec1f262740d28f55ee3a837a1e867f32a0696d1c53`。

归档回读后仅删除 `/tmp/scriptos-b1-bss-segment-target-20261007` 的802files／436540512逻辑B，无evidence inode交叠，全部冻结payload清理后仍逐项相符，自有target不存在。候选公文副本仍是审查时原字节，本交付事实没有倒改3906原payload，亦未修改旧E18证据／归档。
