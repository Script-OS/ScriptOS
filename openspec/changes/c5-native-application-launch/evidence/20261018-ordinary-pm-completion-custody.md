# Native24 普通进程 Completion 的 PM custody

2026-10-18，`ORDINARY-PM-COMPLETION-CUSTODY-01`，实施基底 `34d9a925ff92279480b77daedc4224261e77c010`。

本片接通原 PM 读取完整 Completion、先接受到本代 RAM journal、后 exact ACK 的有限链路。最终完成勾选由独立 review 按冻结候选精确 CAS 记录。父项 `ORDINARY-DYNAMIC-COMPLETION-ACK-01`、第 7/8 项、Guest 与 M1 继续开放。

## 同一个入口与事实来源

正式合同见 [Native ABI v24.0](../../../../docs/interfaces/kernel-abi/native-abi-v24.0.md)。Shared、SDK、Kernel formal route、PM、公开 fixtures 与机器派生 bindings 同时硬切到 24；ProcessSelf known rights 仍为 3，原 canonical CoordinateReclaim facet 仍单独为 4。ReadCompletion/ACK 为原 Process 入口的操作 5/6，没有第二种 grant 来源、运行身份表或 Kernel journal。

每次请求先验证实际 sealed/current PM 的 Process/Thread/frame/stack/SATP、原表 nonborrowed Coord grant、clock/deadline 与当前 HTable。Read 从该 grant 指向的原 bound Completion 取完整 1280B，核同 workspace、非 Root SYSTEM、原 closure 与 exact exit。固定 typed write permit 复用原 private bounded range proof，跨页时完整校验当前映射和 Write 权限；generic 480B 与 Audit 656B 入口不变。完整 encode 后按 invalid magic→body→magic 发布；copy 失败不 ACK、不推进 counter。成功回显 identity、原 exit/epoch 与完整 DTO 必须同时经 SDK 严格核验。

ACK 复用原 Life exact ACK。旧 tombstone 保留时可幂等重试，包括槽位已有新 occupant；若下一份真实 bound Completion 已覆盖旧历史，原 canonical grant 的同槽严格更高代可返回 `HistoryReplaced`。这是只读 stale 分类，不 ACK 任何 occupant，不证明旧 exit 或 absence，不授予 Close/释放权。PM 只在已有完整旧 journal、仍保留同一 capability/exit、确处 ACK pending 时接受该分类，保留全部旧事实并单独记录 outcome。普通 stale、未知 tag、保留字、高位和不递增/越界 generation 均拒绝。

## 原 PM 的有界保管

原 32 项 target cache 与单 cursor 保持唯一；同一行追加完整 canonical bytes、checked 非零递增序号和 ACK outcome。40KiB body bank 在原 serve 栈最终位置按行初始化，不按值移动整 bank，也不对未初始化行形成完整引用。先复制全部 bytes，再发布 accepted marker，后继 turn 才发 ACK。已 journaled 行不再 Observe/Progress，不被 Discover 覆盖，保留 capability，不 Close、不复用行。

Read 暂借原 static Receive storage 的 1280B 物理窗口；Receive 的逻辑 envelope limit 不变。首次 Read 保存 VA 和本地 storage address，unknown/noncanonical 只 Yield/exact retry。canonical timeout/epoch mismatch 可以刷新同 target/exit 的 deadline，但持有 Read 窗口期间不能让 Receive 或其他业务覆盖数据。Host copy seam 和 decoder 共用唯一 output buffer；生产固定原 uaccess。

最后一个可用行接受完整记录后立即 Full，该最后记录不 ACK；序号耗尽不接受新记录、不 ACK。两者进入原 fatal→PM 自身 ProcessExitDeclare→Unhealthy。实际 profile 也可能先达到原 HandleTableFull，此时没有新 grant/ACK；不能把该背压称为 32 行日志满。没有扩大 HTable、PM 栈、Kernel 预算或机器 profile。

## 执行证据的层次

本机不可变证据根为 `target/evidence/m1-20261018/ordinary-completion-delivery-design-v1/`（下称 C）；原 producer 证据为同级 `current-m1-native24-completion-custody-producer-v1/`（下称 P）。

- 原 13 个完整 Host profiles 全部 RC0、0 filtered，汇总为 `C/host-matrix-final-v1.json`。两个 packaging profile 采用完整重跑，各 36 个 harness 合计 437 passed / 27 原 ignored；初次离线失败另行保留。其余 11 个采用初轮原结果。旧名称/状态/reasons/should-panic/多重度精确保留，只有下述一项经独立批准的 PM 阶段替换例外。
- 新共享 PM client 的完整 `--lib` 为 335 passed / 0 failed / 0 ignored / 0 filtered，保存原 binary/.d、日志和 receipt。三个新增测试实际验证 unknown Read 的相同 VA/storage、deadline 后继续持有窗口；最后一行/序号耗尽不 ACK；HistoryReplaced 仅接受于完整 journal 后的 ACK pending，且保留旧事实。
- 原两个 Native23 Runtime 测试继续执行：provider IPC terminal/wakes 后 active detach，以及 initial Output/Private 物理尾。后者接实际 SDK Read→同一个 PM client 接受完整 bytes→原 exact ACK，检查坏 facet/stale capability/torn frame、错误 exit/VA、copy 中断、lost reply 与 accepted-before-ACK。
- 新 Runtime 测试执行 ACK reply 丢失后槽位复用、下一份实际 StartFailed Completion 覆盖后的非 ACK 分类；另一路实际 unpublished StartFailed closure 的完整 Read/journal/ACK；PM capacity failure 的自身 ExitDeclare 经原 PM D90 建立 Unhealthy。该最后一项独立验证 PM 终端屏障，不把 Host 的 32 行模型拼成真实 profile 日志满或完整资源尾。
- 完整 Source caller 无过滤执行为 **1609 passed / 0 failed / 5 原 ignored / 0 filtered**，harness667.21s、完整 runner688.842s。原1610行 Counter（1605P5I，含原3项should-panic）全部保留，新增4项。`C/final-source-caller-v1/roster-audit.json` 为491358B / `ec6f4d5641007ef59981ab323eb2623dc81f18f997ef1440dbc7e6254088f6cd`；实际 binary72671792B / `76cfbc604db06e8fb29eadf8cf74adcbada55acf26e2f8b15563f7cbc05d6960` 与 .d 均保存。714源、22项同批公开 producer 输入与 opaque metadata 前后稳定，不用先前 filtered 诊断代签全库。

原 PM 测试 `thirty_two_cached_targets_finish_within_sixty_four_canonical_calls` 被精确替换为 `thirty_two_cached_targets_complete_reclaim_then_full_custody_stops_before_last_ack`。保持全部 32 个原 ExitPending→Completed 夹具和 64 次 Observe/Progress 上界，随后 32 Read + 31 ACK，共 127 calls；第 32 行接受后 Full，全部记录/序号/outcomes 留存，无最后 ACK/Close。替换提案 SHA256 为 `03ccf379759effd125935ade2de1a49bd23610e7f6fffe903df05759a6d96bfe`，原测试完整保存。不能把本片描述为所有旧测试名称逐字不变。

## 同源 producer 与实际成本

当前 714 输入冻结于 `C/final-host-matrix-v1/source-freeze.json`，245594B / `b1a344324092ad7047c3dc5a0bb5e753f75a510fd489e37af6ea2747ce166e4b`。原 713 输入保留为历史 baseline；当前 path set 仅增加共享 PM module，并逐项绑定本次实际 714 pins。producer 的 712 输入是同一清单去掉两个原 sort checker 源。

公开 Native24 fixtures 由原四命令重建，content 两跑 14 self artifacts 与 3 complete source records 精等；只安装登记的 83 项公开输出。两份 Shared independent golden 各两跑一致；两个测试 digest 先独立重现 Native23 再序列化 Native24。原 Rust catalog builder 产出 catalog268B 与公开 facts，机器只替换四项派生 32B bindings 和一处当前 provenance 短语。trusted keys 与其余机器 bytes mask 精等。sort checker 只更新获准的精确 source pins、登记新 module，不改算法/bounds。

fresh 原 producer RC0，20 calls / 21 份公开 stage receipts，保存 17 个实际 compiled objects 和各自 .d。request240636B / `658810f566d859e8f5ff5ac5752a54ac35d4d1a0e91d4f5a64657343f8e24436`；receipt4201B / `921061e84ad194f6e52e9f0750869bfa02bcb9eb7caea270375be07b3f77b93d`；completed118615B / `362660b1183ccf3bf132e6e6cc1bb2e598f3ffea1d52c746fbe0a6ce138d0504`。712 source / 714 audit pins 前后稳定。原 request 留有六项上轮描述性 metadata；其 immutable 原 bytes 与本轮 scope/design/freeze 由 `P/request-context-correction.json` 明确绑定。实际 argv/env/source/audit、原编译输入和产物均为本轮，不借旧描述代替本轮 provenance。

Native13 原 compile/projection/13 checker 共 15 executions 通过；双 PM `_start` depth 为 **53824B**，原有效 SP 上限 **65264B**、映射栈 **65536B**。真实 `serve_ordinary_starts` self frame44736B、SDK decoder2432B、Shared decode3808B；不能以 self frame 代替调用深度或运行时峰值。

16 对公开 ELF 以前一已提交 Native23 A4 为 baseline，完整 section/符号/stack/原工具输出与双 Kernel 完整 linked block 统一在 `C/actual-linked-cost-v2/runner-report.json`，882697B / `1a73c9891c4810032ea4cd2e218e4766594ad820a2390e67a3b2d3616d4b058c`。每个 Kernel 仍为 54 runtime + bootstrap + restore，共 56 roots；原 roster/budgets/拒绝 fixtures 全保留。SYSTEM/NORMAL bootstrap **64224/64064B**，outer dispatcher depth **109504B**，runtime 最大 **248432B**。outer self frame16B；实际发射的 `with_io` inner1776B，旧 `with_clock` inner672B；inner 没有加成另一 ROOT。

| 相对 Native23 A4（每侧） | .text | .rodata | .bss |
| --- | ---: | ---: | ---: |
| SYSTEM / NORMAL Kernel | +9288B | +8B | 0 |
| SYSTEM / NORMAL PM | +18298B | +8B | +880B |
| SYSTEM / NORMAL Assembler | 0 | +8B | 0 |
| Boot | +16B | +144B | 0 |

SYSTEM Audit 的 .text 为 -284B；其余表中 section 尺寸不变不等于 ELF byte-equal。NOBITS 只记尺寸；Boot 两轮各 737 physical records / 725 distinct raw names / 737 demangled records / 722 distinct demangled names，分别统计。

fresh 默认 Kernel producer 也为 RC0，保存 ELF/.d；原准确八符号 metadata 段读取同一 Shared const24 通过，revision23/12/缺失及 const 缺失/重复负控按预期拒绝，完整脚本 syntax 通过。此为默认 metadata 段，不宣称完整 script、默认 Kernel 运行或 Guest 验收。

## 失败与修复谱系

1. design-v1 曾误用 generic480 输出入口，未实施；design-v2 改为固定1280 typed proof。原方案保留。
2. review 发现 canonical timeout 会把已有 Read window 交还 Receive；增加原 client 的 `holds_read_window` 判断，production 继续原 Read/Yield 直至完整接受。此前 bytes 残留不算 journal success。
3. 原 32 target 测试曾拟改成 Pending 夹具以保留旧名，独立 review 拒绝；恢复 Completed 夹具，只接受上述完整新阶段测试与明确的一项 rename。首次 PM 编译的 fixture helper 误带 `#[test]` 也已修复，失败日志保留。
4. Source diagnostic-v2 因前一 StartOrdinary Invocation 尚未原 Reply/TakeResult/Close 耗尽容量；v3 因未经过原 Runtime rollback preparation 而 WrongState。修复夹具使用原 Core terminal 消费与 Runtime prepare、park、backing callback/final release，没有扩容或跳过状态。v4/v5 局部通过均只作诊断，最终用 fresh Native24 的无过滤全库验收。
5. 初轮 packaging 三项离线失败来自隔离 CARGO_HOME 未带已有 source replacement 配置。只补已有 source/registries 配置 symlink，未下载/填 cache、改产品或编译 flags；两个原完整 profiles 重跑通过，初轮失败与环境 correction 保留。
6. cost runner 的未执行 draft 缺 helper、错误要求 old713 值等于 current714，均由 root 修正后才执行。首轮 cost 在已收齐 16 对 ELF 后误要求 A4 的完整 verifier 与上一独立 ABI-pin commit 相等而拒绝。第二轮强核两个准确已提交 preimages，原 linked block82503B / `ffeafbce2ee383f7da8bd0d8d3d92e59b073b48100603b097a0a34657ada1273` 全字节相等，其余 checker inputs 精等；原文件/ROOT/预算未改。

## 未完成责任与保留边界

PM binary/client 与 genuine Runtime route 是分层执行证据，没有真实动态联跑 Native PM binary 与 Kernel Runtime。RAM journal 不跨 PM 死亡持久恢复；Assembler persistent consume/确认→typed Close/行回收、active Device、provider/sticky publication、owner-client/bulk、完整 Unhealthy+Pending 资源尾仍未完成，不接着勾父项。

外部 Source/raw/private key/private handoff 只由原 producer/compiled Rust 消费；agent 不读取、hash 或重写 opaque bytes，Native13 三项 opaque 输入仅 stat。测试 key 未因本片轮换，私钥不入仓库。清理限已结束且确认 owned 的编译缓存；公开产物、ELF/.d、metadata、原失败谱系与人类备份保留。最终完整差分、task/spec 映射和证据 pins 由 `C/final-candidate-v1/index.json` 绑定，review ledger 的完成写入另按精确 CAS 记录。
