# 正式对象转移与 Invocation 观察边界逐项审计（2026-10-04）

本轮核对当前正式入口的 attachment 类型限制、InitialHandle staging、Reply 失败回滚与本表最后观察者回收。18项条款未确认新增实现缺陷，不新建修复项目，不修改产品实现、原 task 或架构正文。**generic helper 能接受 Invocation/Reply，不能据此认定当前正式入口允许跨表迁移观察权**；当前 IPC 合同明确以单表观察为边界，C5 普通 launch 的新入口必须继续核验这一前提。

## Task/spec 对照

| 编号 | 原 task/spec 接缝 | 物理实现与本轮判断 |
|---|---|---|
| TB01 | umbrella IPC-1 / AUTH-1；tasks 2.2–2.4、5.1–5.9 与 C5 分层 | 捕获工作副本 task/spec；原勾选和旧 signed guest 的完成记录不等于本轮执行，也不扩大为 C5 登录、shell、普通应用完成。C5 native-application-launch 的三个设计勾选只交设计，其 F1–F5 runtime 明确 NOT IMPLEMENTED。 |
| TB02 | capability-model；IPC shared transfer 最终预检 | `capability:90` 的 generic object 分类对 Buffer 默认拒绝，其它类型交具体 authority；`objects:464` 分类真实 Buffer custody。该函数不是所有控制对象的统一禁转移表，不能用一个默认 Ok 推导生产可达性。 |
| TB03 | IPC InitialHandle/attachment 长期引用、线性权威 | `prepare_handle_reservations:1491` 在 retain/escrow 前拒绝 Borrowed source、AuditStream、BootMemoryHandoff/MemoryControl、自身 controlling StartPermit、非 Move/IPC 中的 StartPermit、Invocation 事务中的 Device 和 pinned permit。该函数没有 Invocation/Reply 专用拒绝分支；记录为支持边界，不把已有更宽 helper 当新缺陷。 |
| TB04 | StartStageHandles / InitialHandle 合同 | `lifecycle::start_stage_handles:13882` 接受 Move/Delegate 并调 `prepare_initial_handles_at:1463`；它是机制 API，不等于当前正式 PM trap 暴露相同操作。原 Borrow/原始 slot/容量/retain/revocation/abort 合同仍有效，本轮没有重新计入旧 staging tests。 |
| TB05 | D114 signed InitialHandlePlan 与普通 staging 分离 | `lifecycle:13921` 在普通 source-table staging 前拒绝 BootServiceSet issuer，避免扩展已密封 boot table。`formal_runtime::formal_handle_pm_capability:9135` 当前只接 Clock、StartPermit Commit/Close，末支 UnsupportedOperation；这里没有经 generic dispatcher 开放 ordinary StartPrepare/StartStageHandles。此判断来自实际 match，不来自文本零匹配。 |
| TB06 | 正式 Start 的 caller/provider 身份与表投影 | `production_runtime:7878` 从 current execution、StartFact、active generation/receipt、canonical endpoint、Ready mask 和 sealed identity 固定 distinct caller/provider，再投影 `live_tables_mut`；同进程正式 route 在此拒绝。未执行该 RV64 trap，本轮只静态核对。 |
| TB07 | C3 请求 attachment 支持集 | `validate_formal_ordinary_invoke_start_request:1289` 限定 root/operation；MM range 是 descriptor Buffer、零 attachments；block/rng bulk 只有一项 attachment，其余零项。解码后的 `validate_formal_ordinary_invocation_request` 再核 NoBulk/ReturnOnAnyTerminal 与 descriptor 形状。descriptor 的 Buffer 类型本身不证明其内每项附件类型。 |
| TB08 | C4 raw/Package/Identity 请求与本体 codec | `production_runtime_c4:122/155/175` 依据实际 operation shape 固定 attachment 数和 disposition，并经 shared request codec 重验；有 bulk 的请求不走零附件 fallback。该 helper 的 descriptor Buffer 检查和下一项 actual object custody 门共同构成限制，不能只读外壳。 |
| TB09 | 正式 bulk prepare 的真实对象类型门 | `formal_runtime:8599` 的 Start leaf 必须经过 bulk publication sibling，失败先 abort 未发布 Start；`production_runtime:8130` 核 count=1、Borrow 与 exact rights；`lifecycle:9385/9409` 逐项分类真实 Buffer，ReturnOnAnyTerminal 却没有可用 bulk Buffer 时拒绝。把唯一附件替成 Invocation/Reply 因而不能完成当前这条 bulk 发布门。静态路径证明，未运行 guest 注入。 |
| TB10 | 正式 Reply 的附件支持集 | `production_runtime_c4:231` 只接零附件 canonical replies；MM ordinary anonymous 和失败 replies 同样零附件，窗口结果才允许一项 Buffer。shared result codec、actual mapping/custody receipt 和 exact source descriptor 共同固定该 Buffer。没有由这些服务结果开放一般 Invocation/Reply 转移。 |
| TB11 | MM result exact Delegate 与有界来源 | `validate_formal_mm_exact_result_descriptor:2973` 要求唯一 expected source、DelegateExact、零请求 bounds、无 words/delegation parent；descriptor 本身也经 real object classifier。`FormalMmReplyExactResultObjects` 仅放行 receipt 证明的 exact source。此项静态核对，不将后面 File 夹具误算为真实 MM Buffer 授权测试。 |
| TB12 | Reply 在 deadline 当刻失败后的回滚与快照 | 原测试 `formal_active_mm_deadline_reply_outer_snapshot_follows_move_cleanup:18691` 通过：now==operation deadline 时未发布 result Move 已恢复，caller pending=0，随后记录外层 snapshots、重验、提交 DeadlineExceeded。实际 `production_runtime:9746/9757` prepare 后才在 `:9767/9768` 捕获两表快照；`:9886` 重验两表。 |
| TB13 | Cancel 已终局后的迟到 Reply | 原测试 `formal_active_mm_already_completed_reply_outer_snapshot_follows_move_cleanup:18823` 通过：Cancel 后 prepare 迟到 Reply 先恢复 Move，再记录/重验 snapshot；终态 AlreadyCompleted，Reply handle 消费一次。fixture outer helper `:14473` 只重验 snapshots 和 IPC proof，没有执行 production 的 current-root/receipt/VM/wake gates。 |
| TB14 | distinct 表漂移与 SameProcess exact identity | 原测试 `prepared_invoke_start_binds_distinct_snapshot_and_same_process_exact_identity:7754` 通过：distinct peer prepare 后变表使 generic commit 的既定断言失败，caller/FIFO/wait fact 无发布；SameProcess 不绑定虚构第二表；同 slot、不同 Process generation 被拒绝且 audit occupancy=0。预期 panic 被原测试 catch_unwind 捕获，不是 guest crash 证据。 |
| TB15 | SameProcess Start 同表容量联合预留 | 原测试 `same_process_start_reserves_attachment_and_invocation_slots_before_enqueue:9280` 通过：只余一个 local slot 时，附件 reservation 与 caller Invocation handle 同时所需容量不足，HandleTableFull；snapshot/source/FIFO 不变，retain/release 均0。此为 generic one-table Start，不能混同当前正式 distinct route 或跨表 observation transfer。 |
| TB16 | Invocation.Close canonical wire 与 typed leaf | 原测试 `formal_ordinary_invocation_close_request_is_exact_meta_close_on_allowed_roots:15727` 通过：四个原 ordinary roots 接 canonical zero-shape MetaClose，PM/MM 被拒绝，错误 kind/mode/附件/descriptor/deadline/words 拒绝。`formal_runtime:8933` 获取 exact current table、重验后走 IPC typed commit，不调用 generic Close。未运行 source-string 断言测试，不计实际 trap 证据。 |
| TB17 | 最后本表 observer 的 result abandon | `ipc_core:5197/5244/5286` 绑定 exact handle/capability/table snapshot、本表 observer count、pending/immutable result/availability；最后观察者预检全部 published result reservations 与 attachment count 后才 release/consume/Close。其它 observer 不领取结果，Pending Close 不等于 Cancel。IPC 正文和原 I21 已限定单表，不能把本轮五测试扩为跨 Process 全局观察计数证明。 |
| TB18 | C5 F1/F2 的真实入口新增门 | generic InitialHandle staging 的范围宽于当前正式入口。F1/F2 接入 ordinary launch/InitialHandles 时，必须重验 Invocation/Reply 类型、observer 所属表、result reservation 归属与最后观察者释放是否闭合；保留当前拒绝边界或交付对应完整生命周期合同后再开放。这是原 C5 consumer 的待实现核验点，没有证明当前正式入口已违反合同，因此不另造实体、跨表 registry 或重复修复项目。 |

## 原有测试与证据边界

从 kernel Cargo path dependency 范围构建原 host libtest，`c4-memory-import`，host `aarch64-apple-darwin`。显式 rustup stable `RUSTC`/`RUSTDOC` 为1.98.1，清除继承 Rust flags、关闭 incremental/debug；`RUST_MIN_STACK=33554432` 只用于原 host fixture。首轮五条 exact 命令全部通过、两项 OpenSpec strict 通过，10条命令按338份输入守卫。

发布核验发现按扩展名捕获没有包含 path 依赖的外部 include 资产，首轮核验作废为最终发布依据，原日志仍保留。先追加39份 literal assets；第11条 host 构建RC0，但实际 rustc depfiles 找到间接宏引用 `machines/qemu-virt-m1-c3.rs` 未冻结，审计驱动在执行任何 selected tests 前以RC1中止。补齐第40份资产后清除专属缓存，第12条 fresh build及第13–17条 exact 原测试在378份输入守卫下全部通过。最终49份实际 depfiles 列出166个本地依赖路径，全部在冻结集合内；三个构建的 host binary SHA256相同。共17条命令、3次构建、10次 exact 测试执行，**5项唯一原测试**，不把复跑累计成10项测试。初轮、中间及最终范围与守卫均独立记录。

这五项补充本轮具体接缝；不把旧 IPC 53项、Capability 49项、Start 48项或 stack 123项重新累计。两项 Reply 外层测试用真实 IPC/lifecycle arenas 和 fake File/descriptor object adapter；outer fixture 只重验快照与 IPC proof。它们没有调用 RV64 正式 trap、production MM mapping/receipt 或 VU copyout。typed Close 原测试验证纯 canonical request；实际 leaf 静态读源码。本轮未跑全套 tests、RV64 build、签名、QEMU、SMP、D90 guest 或普通进程启动；没有生成跨表错误操作或新增产品测试。

冻结 baseline `ef44caed2068842fbb2510541f2b5df6afb7785a`：12个 Cargo path crates、320份 Rust/asm/linker/manifest 等源码构建输入、18份合同/原 task/原报告，初始共338份完整 bytes；追加40份外部 include 资产后最终378份。追加资产全部与 baseline HEAD 一致，含未编译的依赖 test/bin 资产，不能把保守收集全部视为实际消费。只有 `lifecycle.rs` 源码与 HEAD 不同，为原有 stack 修复；SHA256 `8113585e9121c1778bd1309115929c217e6ee08cdb4f237a40ac6e8c6a6fa619`，完整 patch 归档，本轮不归功为自己的修改。path/扩展名/literal include 及实际本地 depfile 覆盖不是 registry/generated/compiler/environment 全输入封闭证明。Luna 原物理 inventory 的10份源码和7份合同全部与 Root freeze 对齐。架构和 C5 工作副本文字单独捕获，不签为 runtime 完成。

[本轮证据目录](evidence/formal-transfer-boundary-20261004/)包括完整 input bytes、各命令 argv/environment/rc/原始 stdout/stderr、five-test census、真实 host test binary、physical line witness、Luna inventory/comparison、Atlas定位限制、工作源码patch，以及 publication/manifest/read-only verifier。只清理本轮三次专属 Cargo cache，累计386,763,180 bytes，保留 test binary 归档，不删除其它 agent 的编译目录。初轮checks及暂定publication check、补充资产索引、实际depfiles和中间审计驱动RC1一并保留。`--current` 验证严格区分冻结输入漂移与本轮在 plan 的精确导航插入。

本轮无新增修复提案、无产品/原 task/架构改动。已有 VFS/assembler 借用生命周期、StartPermit terminal observation、start-stack 与 Native Rust boundary 项保持各自原修复范围。普通 launch、登录、shell、`/app` 与 `/deps` 的运行出口继续按 C5 和 M1 原切片推进，本轮不代签。
