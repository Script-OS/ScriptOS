# Native23 普通进程 active reclaim wire

2026-10-18，`ORDINARY-PM-ACTIVE-RECLAIM-WIRE-01`，实施基底 `11f827cd93f27c846f0a3712fc65524bef23822d`。

本片有限实施与最终验证已完成：13 个完整 Host profiles、同源 fresh producer/Native13、完整 SourceCaller、同批双 Kernel 原资源门与成本均已收齐；最终独立 review 与任务完成更新按冻结候选精确记录。M1、第 7/8 父项及 Guest 均未完成。

## 有限交付范围

正式合同见 [Native ABI v23.0](../../../../docs/interfaces/kernel-abi/native-abi-v23.0.md)。本片在原 ProcessHandle 上接入 ObserveReclaim/ProgressReclaim（3/4），同时硬切 Shared、SDK、formal PM dispatcher 与 PM client；ProcessSelf known rights 仍为 3，CoordinateReclaim 的 canonical facet 单独为 4。Native ABI ID、Startup2、Requirement v4 framing/domain、MM Entry5、SystemMemory6、MemoryControl8 与独立 C3 合同不扩张。

请求仍需实际 sealed/current PM 的完整五元组、原 generational target capability 和同 workspace 的非 Root SYSTEM/MC/AS 阶段联合证明。先读 Kernel 的真实 exit，再以 exact exit 与 completed-step sequence 请求一个支持单位。错误 exit 先于 future sequence 拒绝；stale、Completed 和 lost-reply replay 不额外执行下一单位。Counter 留在原 ExitRecord，最终与原 Completion 同 gate 写入 SlotTombstone，不建立另一张 owner、journal 或运行身份表，也不改变 CompletionRecord 的 1280B 观察格式。

原 IPC 实际 Invocation terminal/wake、最终 FIFO closure、D130 detach、owner 首次 Closing、RP return、已确认 HS custody/absence、原 typed page account、owner retirement 与最终 Completion 各沿原提交点确认一个单位。Device 只在原最终 typed closure 被 Life 接受时计数；其先行 Stop/wake/HS/PTE prefix 未确认前不因 sequence 不变推断无效果。StartFailed 的逐 owner Closing 与 unpublished detach 分开，HS Prepare absence 与后继本地 reservation cancellation 分开。原 inactive driver 复用这些 leaf，继续保留全局 inactive 限制；active caller 使用 exact target 入口。

PM 复用原 32 项 raw+epoch cache，Observe 与 Progress 分 turn；已知规范结果后轮转，未知或非规范 Native 结果保留 exact call，仅 Yield/retry。已知 attempt timeout/epoch mismatch 只刷新同 target/exit/expected 的 syscall deadline。Endpoint 与普通 StartPermit Wait 使用独立 1,000,000 BootMonotonic ticks poll，Acquire/Commit/Reply 仍遵守原请求窗口。原未知 Start/Discover 优先，fresh Discover 不越过 StartPending request boundary。实际 PM terminal-only 的 ProcessExiting 只转向 PM 自己的 ProcessExitDeclare，不 ACK/Close target。

## 测试层次与未完成责任

- Shared/SDK 测试验证 canonical shape、三字 observation 与严格结果 decoder；PM 五个真实 feature profile 验证 client、原 Start/Discover 调度和 exact unknown custody。
- `native_pm_reclaim_wire_drives_initial_output_and_private_backings_to_completion` 在同一 genuine Source Runtime，经真实 SDK/Shared/formal route 连续推进无 Device 的五页 initial Output/Private、D130/HS/page/finalizer，到 CompletionPendingAck；每步检查实际 Ready survivor、PM current、最多一个已确认单位/HS action/page account，并检查 stale replay。
- `native_pm_reclaim_wire_closes_provider_ipc_before_active_detach` 沿原实际 Pending Invocation、BorrowScope/FIFO 与 Waiting caller，先发布真实 ProviderDead/wake、接受最终 IPC closure，再 active detach；该用例不承担全部 physical tail 的完成证明。
- 原 Device 用例 `genuine_dynamic_device_reclaim_consumes_authority_receipt_before_d130` 仍为 global-inactive driver 与 controlled HS grant。新 wire 只按真实 requires/closure、pin/window/attachment 做 admission，未完成 Device 责任在首 physical effect 前 Unsupported。没有“typed Device 闭合后 current PM active Native23 Progress/D130”的阳性执行证据，不能拼接称 active Device 生产或硬件闭环。

Host 正向 bootstrap 变体仍使用原 Source/manifest parser、Presented/InventoryBound、完整 materializer 与原 semantic receipt parser；仅内部 semantic Acquire/Initialize RPC 经过按 exact work-page/protocol 隔离的 test-only TLS callback。Import window/MM Ready 仍是原独立 fixture 输入。所有 shared scrub 直接 WrongState，不走另一 gateway fallback；失败 world 丢弃，不签 bootstrap failure recovery。Hook 的词法 guard 在 return/panic 清除，不借用 Runtime/raw world pointer，不接管 Source、private channel 或 Device transport。

PM client 与同 Runtime 的 SDK→formal route 属分层集成，未动态联跑真实 Native PM binary 与 Kernel Runtime。生产 provider/sticky publication、owner/client death、ordinary dynamic bulk、active Device/硬件 HS/PLIC/DMA、Completion→DeathJournal 先收→exact ACK→Assembler 持久 consume→typed Close、日志满 Unhealthy、Unhealthy+Pending 全代尾与 Guest/M1 继续开放。CompletionPendingAck 不等于这些责任已交付。

## 诊断失败与修复谱系

本地不可变证据根为 `target/evidence/m1-20261018/ordinary-pm-progress-wire-design-v1/`（下称 W）。所有失败保留原 request、源 pin、编译产物、stdout/stderr 与 receipt。

1. `final-host-matrix-v1/v2` 的唯一失败均为本片新增 tombstone 测试夹具：原 helper 只接受 Live AS，应在 declare_exit 冻结前取快照；更高代已退休 slot 的原 Core 状态是 StaleHandle，不能期待 InvalidHandle。保留精确断言和所有旧测试。
2. `final-host-matrix-v3/shared-default` 发现独立 Native23 golden 已更新而原 interface_contract positive 仍写 22。同类静态核查补齐 ordinary_native18 的当前 ABI、descriptor 与 positive note；保留所有旧负控并新增实际历史 Native22 完整 Requirement 拒绝。历史全文已与 HEAD 的 462B Native22 规范逐字节重现，SHA256 `281b25977e8fab3e3dd0a7377213a47bc169d38033a67b4b1a8d94a4fa53eaf6`。
3. 原 producer-v2 实际完成 20 calls，随后 Native13 SYSTEM MM 在 package_manifest 整文件 source pin 拒绝；不是预算超限。64 个 sort/type/key closure pins 仅此漂移，12 个 Audit 与指定 nightly sort 源全匹配；生产前缀 32460B / `1c34262c496aa81b3d1a23c3631fd81b3e82116eb1117908eb732324ec944313` 与原版精等。仅更新对应 whole-file hash 与邻接 Native23 注释，算法/bounds/其他 pins 不动；原 12 checker tests 全通过。
4. `final-host-matrix-v4/shared-all` 与 `remaining-host-diagnostic-v1` 集中收齐剩余 profiles：两个旧测试 digest 尚为 Native22；三个非 M1 PM profile 各 9 个 Wait 夹具仍期待原请求窗口。两个 digest 均用独立旧→新 preimage 重现：Boot topology 14 处 ABI u32 22→23；Root Package 特定 12288B fixture ELF 不变，12434B preimage 仅 offset72 的 major 首字节改变。PM 只改五处 expected Wait 与局部 poll helper，Acquire/Commit/Reply、exact queue 和失败断言不动。

### 本片实际 SYSTEM bootstrap 栈回归

原 producer-v3 的 20 calls 与 Native13 已通过，但同源原 Kernel 完整 block 在 SYSTEM bootstrap 失败：`_start` 最坏路径 **65584B > 65536B**，此前已提交基线同路径 **65456B**。54 个 runtime roots 已通过，包括新 outer dispatcher 108400B；NORMAL 当次尚未执行。不能把这轮称双 Kernel 通过。原失败在 `W/resources-pre-golden-diagnostic-v1/`，producer-v3 的公开 ELF/原命令与工具 pins 均绑定保存。

修复只改原 lifecycle 私有 `preflight_typed_final_release` 两行：匹配时借原 ProcessSlot，并返回 `&ExitRecord`，不按值复制整份只读 record。三个调用者 `prepare_published_d90_final_release`、`validate_prepared_published_d90_final_release`、`validate_prepared_unpublished_rollback_final_release` 均为 `&self`；返回的 prepared proof 不保存引用，validate 返回 `()` 后借用结束，再进入原 mutating commit。没有更改任何身份/phase/IPC/Device/Handle/AS/headroom 验证、错误顺序、counter 提交点、owner 或预算。

`W/borrow-kernel-diagnostic-v1/` 用原 pinned SYSTEM Kernel argv 与既有公开 prepared profile 重编，保存新 ELF `3221704B/d8762c9c7107a02205c98d57669674e6dfaa6c3e23e7ed72bb65fdd498adf9c8`；原完整 block RC0，bootstrap `_start` **64224B**。旧 producer-v3 所有保存的公开产物 pins 保持不变。此为局部修复诊断，最终仍需 fresh producer 对 SYSTEM/NORMAL 的全部旧 55 roots 加新共用 outer dispatcher（总 56），含原 bootstrap/restore、预算和拒绝 fixtures，重新验收。Observe/Progress 不虚列为两个独立 roots。

## 当前冻结与最终门

当前完整 713 输入清单为 `W/final-host-matrix-v5/source-freeze.json`，117997B / `cce97a451ff287b798161b1b4ba078e3bc4d389fa19f06a95ecae4089e02d001`。13 个原完整非 Source profiles 的 argv/environment、所有保存二进制、原日志与逐 Counter roster 审计在同目录；summary 18309B / `5f652af010f175f217ee0394050a696ef736151947a1b28ccc3aa25f59491217`。全部 RC0、source stable、0 filtered，所有旧名称/状态/ignored 理由/should-panic/多重度均保留。

公共 Native23 corpus 已由原 producer 在 `W/fixture-production-v3/` 重建：content 两跑 14 self artifacts 与 3 complete source records 精等，closure/notes RC0；仅安装登记的 83 个公开输出。所有中间 Native23 与旧 Native22 公共文件、旧 README 表保留。Shared 两份 independent golden 各两次一致生成，未 patch ELF/manifest header。

原 Rust catalog builder 先复现当前 Native22，再用最终 corpus 生成 `W/catalog-native23-production-v3/`：catalog268B / `23db286a8b7190fb746007758d38df383cc1fb5ca510392e339215a6ecbcb4de`，public facts1036B / `7502d4d68b8cccaa6165018e5561dbfeb5784a32d51b86c896e9b7aef649efef`。机器 Rust 仅四项派生 32B bindings 与唯一 Native22→23 provenance 短语变化；同算法 mask 后其他 UTF8 精确 120994B / `8479e815a88cc362fc0206258e9eede5c66b96aa1963eb152113a97cb52b38ea`。trusted keys、domain、Source1004B/catalog268B、roles/ceilings/EntryContracts/动作名和其余机器字节不变。

最终原 producer-v4（`target/evidence/m1-20261018/current-m1-native23-active-reclaim-wire-producer-v4/`）RC0：20 次原调用、21 份公开 stage receipts、17 个保存产物与各自 .d；711 producer inputs 与完整 713 audit inputs 稳定。request240092B / `5723bff33918dd165d29f1f5131cb18cbfa7c0a1e598ac6a7eeb1f8d8fbb72a7`，receipt4195B / `19aa8da37fa02df025b4d96c9502bc4442f7fbaba570e6eadaac96b4eced9e10`，completed118454B / `b84a9027a04b8111da963e9e9cb9f49f3e53cbbb135116f1d7bfc3c85ea8b2f2`。Native13 原 compile/projection/13 checker 共 15 executions 全通过，各自 canonical SP limits 未改；这是静态 proof，不是 runtime/full M1 acceptance。

同批 16 个公开 ELF 与前一已提交 active-provider 的保存文件逐一比较；原 LLVM 工具、各 section、符号/stack 原输出、Native13 depth/SP 与双 Kernel 原完整 linked block，统一在 `W/actual-linked-cost-v4/runner-report.json`，623549B / `304b83f0873e1626ebcacb61decb70e1ff2d16f48650128b772709edf1e7022b`。所有 ELF、713 源、checker/拒绝 fixtures 与工具前后稳定。每个 Kernel 54 runtime + bootstrap + restore，共56；原55项保留，仅增加 Observe/Progress 共用 outer dispatcher。SYSTEM/NORMAL bootstrap 分别64224/64064B，原65536B门通过；outer depth108400B，runtime最大248432B。outer self frame16B、实际发射的 with_clock inner672B；inner不另计ROOT。双PM实际发射 serve_ordinary_starts。

| 相对前一已提交公开 ELF | .text | .rodata | .data | .bss |
| --- | ---: | ---: | ---: | ---: |
| SYSTEM / NORMAL Kernel（各） | +15020B | +42B | 0 | +4096B |
| SYSTEM / NORMAL PM（各） | +3002B | 0 | 无该 section | 0（仍400B） |
| SYSTEM / NORMAL Assembler（各） | -1434B | -3B | 0 | 0 |
| SYSTEM / NORMAL MM（各） | -2154B | -3B | 0 | 0 |
| SYSTEM Package | -7392B | +5B | 0 | 0 |
| Boot | -48B | 0 | 0 | 0 |

其他 Native 的表中 section 尺寸未变，不据此声称 ELF byte-equal；Native23 hardcut 已改变整个产物。NOBITS 只记录尺寸，不 hash 虚拟 .bss 内容；未发射/inlined/改名符号不推为0。Stack physical records、raw name 集合、demangled display 集合分开，self frame不代替调用链深度，也不代替运行时峰值。

最终完整 SourceCaller lib 位于 `W/final-source-caller-v2/`，RC0，**1605 passed / 0 failed / 5 原 ignored / 0 filtered**，耗时661.345s。完整713源、fresh producer公开输入与opaque metadata前后稳定；原1595P5I共1600行 Counter（名称/状态/理由/should-panic/重复次数）全部保留，新增10项，包括上述两项真实route执行。roster-audit3520B / `3737488285cd7ab03615280925567e2464795be5d3ac2c75fe5818aa6c9d355a`；保存实际binary72417936B / `d8815c9e44d5205780bbf857ceb24bf8e08e4307479c1f685f71af3df1321e1f` 与 .d。该轮不使用 name filter，也不以先前 filtered 诊断代签全库。

Boot stack 本轮准确口径为737 physical readelf records、725 distinct raw names、737 demangled records、722 distinct demangled names；`--wide`输出与保存raw字节相同。历史摘要raw732无法从本轮证据重现，不能沿用；复核与更正在 `W/actual-linked-cost-v4/boot-stack-count-discrepancy-v1.md`。全差分、权限边界、task/spec映射、最终文档与独立完成复核统一由 `W/final-candidate-v2/index.json` 绑定；review ledger 的最终完成更新另行按该冻结候选精确CAS记录。

## Opaque 与独立债务边界

外部 Source/raw/private key/private handoff 只由原 producer 或原 compiled Rust parser 消费。Agent 不读取、hash 或重写这些 opaque bytes；public facts/ELF/catalog 与 metadata-only stat 分开记录。测试密钥使用用户允许的测试输入，私钥未进入仓库或公开证据。清理仅在结束后处理已确认 owned build cache，保留产物/metadata/原失败谱系；gross removed bytes 不冒充净可用空间增量。

`FORMAL-DEFAULT-KERNEL-ABI-PIN-01` 仍为独立静态债务。默认 `KERNEL_ELF` metadata literal12 未改，本片执行的是原 linked-kernel block，不宣称完整 verify-formal-abi.sh 或默认 ELF 门通过。审计发现的其他父项债务不混入本片。
