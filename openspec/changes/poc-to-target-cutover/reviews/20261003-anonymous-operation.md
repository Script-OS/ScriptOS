# MM-2 / 匿名内存 operation journal 逐项审计（2026-10-03）

审计输入 HEAD：`4ecee81d61ec37f96f11684bee24e099824be57b`。接续 FaultDispatch，检查 Reserve/Preserve/Decommit/Release 的 MM 子账、kernel 恢复意图、HS 父账/物理 lease 和终态 ACK。唯一 ActiveBatch 仍是 C5 设计门；本轮没有主线实现、权威正文、预算、QEMU 或 C5 apply 改动。

## 1. 结论与范围

下列当前路径中未确认新的实现缺陷。确认一处当前状态文档修正：[匿名内存当前证据同步](../../anonymous-current-evidence-reconciliation/proposal.md)，状态 PROPOSED，未实施。已有 Wait terminal 和 VM topology 问题仍由各自提案持有，本轮测试不表示这些缺陷已修复。

权威是 [Memory Service](../../../../docs/architecture/system-services/memory-service.md) §2.19.4、[D127](../../../../docs/decisions/D127-memory-control-authority.md)、[Native ABI10 op7](../../../../docs/interfaces/kernel-abi/native-abi-v10.0.md) 和 [HS gateway v5](../../../../docs/interfaces/kernel-abi/workspace-memory-gateway-v5.0.md)。任务按原 [MM-2、MEM-HEAP-1/H3–H4、PAGER-2](../plan.md) 与 [M1 范围](../../../../docs/roadmap/milestones/m1.md) 分层；本轮不覆盖 CoW、sealed/file page-in、pager replacement 或普通进程完整启动。

物理声明和测试索引见[证据索引](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/anonymous-operation-20261003/anonymous-operation-evidence-inventory.md)。Atlas 先 project open 后 scoped 查询；kernel journal 的两条局部 caller 边只证明本文件范围，dispatch 的空 caller 结果不是无生产消费点。HS/lifecycle 缓存遗漏新方法或返回旧行号，均用当前物理源码复核，不用缓存定义缺失。

## 2. 任务与规范逐项核对

| 条款 | 实现核对与判定 | 证据边界 |
| --- | --- | --- |
| 唯一 authority 与限定授权 | MM 保存逻辑子用量，HS 保存 workspace 用量与 FrameLedger lease；kernel journal 只保存原 request/projection/recovery intent。C4 roster 只给 Package/assembler 匿名操作；op7 核 exact Active MM/grant/ledger，当前 target 必须是本代 BootRoot。 | 正式接线静态核对；BootRoot 限制是当前支持集，不能代签普通进程授权。 |
| 原 wire 与封闭 action/state 矩阵 | Native 15-word descriptor 固定所有 identity/range/import digest，Materialize 和 Preserve Release 拒绝；HS v5 整页 MBZ/digest/correlation、owner/status/action/state 矩阵封闭。refund 只由 Committed observation 携带。 | 13 项共享 codec fixtures，非真实 Native copy 或私有 doorbell 执行。 |
| exact replay 与已消费 identity | kernel 将 action 归一化为 Prepare 后比较完整键，参数漂移拒绝；MM/HS 各自保留请求高水位。已遗忘 ACK 不使旧 Prepare/Commit/Release 复活；object/mapping consumed bounds 独立保留。 | kernel/MM/HS 原 journal fixtures；不是全局并发或普通多主体测试。 |
| 有界容量与新请求顺序 | 先占原 journal 容量，再 placement/metadata；未知 Prepare 阻止后来的新 Prepare 越过 HS floor。MM 先推进最早 prepared/retirement，再向 kernel 发送新工作；不增加 worker/queue/第二张回收表。 | journal-full、较低 snapshot 未送达和跨 caller ordering fixtures。 |
| 未 Armed Reserve 不消费槽或水位 | 合法 view 预检遇到未 Armed 返回 WouldBlock，kernel 保持 operation absent；MM 原 Prepared 与子额度继续保留。arm 后同键重试；目标退出或非法布局不能被迟到 arm 复活。 | unarmed/arm/exit fixtures；不证明真实 Entropy 时间关系。 |
| quota 与可靠容量先担保 | MM Prepare 子账，HS Prepare 父账和真实 lease；Resident demand 包含已 Resident 与仍未物化的 Preserve，不重复计算物化页或 boot baseline。四类 recovery reserve 不借给 ordinary。 | MM headroom、HS quota/物理 ledger fixtures；不是 machine pressure benchmark。 |
| Preserve 元数据预留与前缀回滚 | HS Prepare 前按真实 resident identity、首次 attachment 和 VM retained leaf 占容量；页数先受 arena 上限约束。任一失败精确回滚本次前缀，未建立 PTE；Unknown 保留原容量。 | kernel 真实 lifecycle/resident/VM host authorities；未运行硬件页表访问。 |
| Unknown 与 absence 分开 | 首次 NotSent 可关闭重发并退款；Unknown 后的 NotSent/generic Stale 不行。HS Prepare 先找 exact record 后查容量，因此该动作的 ResourceExhausted 可以证明 absence；本地 tombstone 禁止重新 Prepare。 | 原 kernel callbacks 和 HS journal-full 反例；未故障注入真实 transport。 |
| Commit 意图与 target exit | 进入 gateway 前保存 CommitPending；后来的 Abort 只能恢复同一 Commit。尚未发 Commit 的 exited target 转 Abort，已可能送达的 Commit 不被退出覆盖；Revoking 保留原 journal。 | pending/target-exit/D90 recovery fixtures；没有新 guest 整代退出运行。 |
| 当前 page owner 与 Preserve 完成出口 | Virtual 原 projection 选择对象，resident 原槽选择当前 source，历史 Preserve range 不覆盖 recommit 洞。正式外层在 Committed 成功返回 MM 前逐页 materialize/bind 整个 Preserve range，target 来自原 journal 的 caller StartFact；重试不重分配、不清已物化内容。 | 全范围/超过16页/非driving Thread fixtures及 production 外层静态核对。该 eager backing 不表示所有 VS PTE 已安装或 MM 子 Resident 已收费。 |
| live Decommit 先全范围预检 | 新 OperationId 固定 exact range；先验证原 source count、当前 fault/view、private attachment 和每页 VM leaf。关闭前 Pending fault 明确 Abort，无首段 unmap/退款；prepared install/借用阻挡关闭。 | later-source、pending-fault和真实 host VM fixtures；下层 topology 已立项问题仍保留。 |
| 关闭后未知 Commit 保留来源 | 全段 PTE/TLB/attachment 关闭后立即保存 CommitPending，后到 fault 保留原 FaultWait、安装受范围锁阻挡。HS exact Committed 后才释放 closed page identity、更新 discarded_pages；owned + discarded 必须等于原 page_count。 | unknown/两段不相交乱序/洞/D90 fixtures；host fence 不是 all-hart ACK。 |
| HS owner tag、scrub 与 extent 返回 | Prepare 原 owner tag 绑定 operation slot；Decommit 可跨 source，Release 仅选原 source 仍拥有的页。全 extent/数据面/accounting 预检先完成，后 scrub；保留 sibling leaf/bytes，最后 owner 消失才整 extent scrub、归还原 lease、减额度。 | 43 项 HS 原模块 tests，真实 FrameLedger、测试 data-plane；正式 aperture/G-stage/HFENCE 只静态核对。 |
| mapped-only refund 与子账一次结算 | kernel 记录实际关闭的 mapped attachment 数；HS 已物化但未安装的页不计 MM resident refund。MM 验 original slot/lifecycle/refund 上限及 boot floor，exact terminal 才退 Preserve/resident；重复 Committed 不二次退款。 | kernel mapped/unmapped组合、MM bad receipt/stale placement/exact replay fixtures。 |
| empty Virtual Release 与 unknown | public Release 复用原 Reserve key；必须无 pending fault、真实 PTE、resident object/attachment 或未终结 source。开始后 Closing 和 guards 保留，未知不复用；HS Released 后才移除 view、推进 slot generation并退 Virtual。 | live empty/nonempty/replay/D90 fixtures；不把 private Preserve source Release 开给 Native。 |
| MM reply 退休与 live Virtual 分开 | 高 authenticated request 即使拒绝也退休较低终态重放；live Reserve 继续作为 layout/fault fact。失败 Release wrapper 清理不复活旧 Reserve 回复，新 Release 只重置自己的退休位。不同 caller 不互相退休。 | MM 原 journal fixtures和实际 SDK→MM host组合；callback transport不是跨进程 MM 服务运行。 |
| ACK 无退款、丢回复与 forgotten floor | live Committed Reserve/Preserve 的上游 ACK 只记确认位；后续 Release 清位。Released/Aborted/Committed Decommit 先核零引用并完成 HS ACK，再删 kernel record；Decommit ACK逐条排空已确认 source。absent old ACK 只证明不能重执行。 | 三层反复超 journal容量/丢ACK fixtures；没有把 Acknowledged 当原 Commit/Release 成功事实。 |
| D90 恢复顺序与有限尝试 | Revoking 与全代关闭后重验所有 retained target，先恢复 Decommit，再源剩余页，Virtual 最后；全部终态仍逐条 HS ACK，原 slot 全空才允许 control 退休。MM service 用新的有限 attempt deadline 恢复同一 operation，RPC 到期不撤销资源承诺。 | D90/ACK host fixtures和 MM waiting-loop/production recovery 静态核对；非实际时钟推进或新 QEMU 证据。 |

## 3. 排除的误报与剩余门

Commit 成功前预留的 resident/leaf 元数据不是 Resident；HS backing、已安装 VS PTE 与 MM resident 子账也是不同事实。正式 Preserve 外层目前先完成 backing 再返成功，但 fault 安装仍从同一个 page owner 解析，不新增持久 materialization ledger。本轮没有据 host enum、public Rust 名称或可解析 descriptor 推导普通应用可达。

HS 原 journal 的提交 data-plane 是同一 stopped owner 内的不可失败操作；内部不变量失败应 fail-stop，不能被解释成允许部分成功。测试 data-plane 记录 preflight/commit 或操作测试 bytes，不能代替正式物理 aperture 写零和 HFENCE。HS harness 不编译其余 HiveBase 模块，FrameLedger 的20项 tests被筛掉；FrameLedger代码仍由43项 journal tests真实消费。

完整 allocator empty/drain、普通进程 admission、sealed/file/CoW/shared backing、pager replacement 与深并发仍沿原 MM-2/PAGER-2/MEM-HEAP-1 门推进。本轮没有重新执行 C4 signed chain/QEMU、Native CSR/copy、actual all-hart closure 或故障整代账本，不代签完整 H4、C5、登录、shell、`/app`/`/deps`。

## 4. 已确认的文档修正

`memory-service.md:1718–1719` 的无日期当前结语仍把 anonymous grants 与 HS 十一根 guard 关闭作为当前事实。同章后面的带日期 §256 已记 Package 授权，当前 `system_boot.rs:216–240` 更明确授权 Package/assembler；`production_runtime.rs:3770–3895`、`boot_private_handoff.rs:980–998,1465–1506` 是当前正式消费者。原 [C4 出口复核](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)独立记录 phase exit，而普通用户仍在 C5 前。

该处应区分历史 checkpoint、受限 C4 接线和仍缺少的完整 H4/hardware 门。只立 PROPOSED 文档项，不改正文，不全仓改写 dated §253–256/D127 历史记录，也不并入 Fault 当前接线提案。

## 5. 执行与证据保全

四条测试命令均 RC=0：kernel journal 41 passed/1050 filtered，MM journal 45/220，HS journal43/20，共享 codec13/261，共142项既有host tests。完整实际名字与原 stdout/stderr保全；没有新增测试、隔离补丁或源码字符串测试，无 stderr panic。本轮不把过滤计数或 RC=0 当其它测试已运行。

HS临时Cargo package以绝对 `#[path]` 引入当前 `frame_ledger.rs`/`workspace_memory.rs`，保留其Cargo.toml/lib.rs/生成lock。它绑定本地checkout路径，不宣称任意checkout位置可直接运行；manifest固定输入字节。统一host `RUST_MIN_STACK=67108864` 不改变guest预算。

初始三组清理前专属Cargo target为988248KiB；追加共享codec重建后为130952KiB，两次均确认删除。这是两次独立清理读数，不是峰值或同时占用；既有缓存、原C4 fixture和助手配置目录保留。

原前三组129项汇总和追加13项的142项汇总分别保留，不改旧日志。证据[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/anonymous-operation-20261003/manifest.json)与[只读核验脚本](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/anonymous-operation-20261003/verify-evidence.py)核对完整文件集、原stderr gzip字节、baseline/current输入、真实执行名、筛选范围和两次target清理。原MM-2/H3–H4/PAGER-2任务片段另按baseline完整plan SHA与精确行号保存；当前plan只追加本轮审计状态。OpenSpec/链接/diff检查见[交付记录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/anonymous-operation-20261003/delivery-checks.json)。
