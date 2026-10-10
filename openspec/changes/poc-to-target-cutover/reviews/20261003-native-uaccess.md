# Native immediate uaccess / copyout 逐项审计（2026-10-03）

审计输入 HEAD：`e2e0d79ae1c648a205af5b9a8c1f8fd950ff65dd`。按原 tasks 2.2/2.3/2.4、Native current-memory、Receive/TakeResult 与 AUTH-1 的 effect 边界核对。唯一 ActiveBatch 仍为 C5 设计门；本轮没有改主线实现或规范正文，没有新 QEMU/签名输入或 C5 apply。

## 1. 结论与范围

在下表列出的当前路径中未确认新的 immediate-uaccess/copyout 实现缺陷。14 项既有 host tests 通过，其中 13 项为 lifecycle/VM/IPC fixtures，一项为汇编/包装器源码字符串断言；都没有执行 RISC-V leaf copy 或真实访存 fault。不能据此宣布所有 Native 用户内存操作、普通多线程或 SMP 完成。

确认一项限定文档/注释修正：generic 480B 与 AuditDrain 固定 656B 范围需要明确区分，完整 copy helper 的 production 不可达/Receive-TakeResult 消费者注释已过期。已立[Native uaccess 范围同步](../../native-uaccess-contract-reconciliation/proposal.md)，状态 PROPOSED，修正任务未实施。它不调整现有上限、权限或提交语义。

权威：[Native ABI v10.0](../../../../docs/interfaces/kernel-abi/native-abi-v10.0.md)及明确继承的 [v9.1](../../../../docs/interfaces/kernel-abi/native-abi-v9.1.md)（§2 trap/uaccess、§4.2.2 Receive、§4.2.3 TakeResult、AuditStream v1 与 §6.2 FaultReceive），[IPC](../../../../docs/architecture/kernel/ipc.md) 的 CurrentUserRangePermit、result publication、Audit 与 control snapshot 条款。物理实现/测试声明见[12 项索引](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-uaccess-20261003/native-uaccess-evidence-inventory.md)。Atlas scoped 查询用于定位，已有 structural cache 的空 methods/局部 incoming caller 不能作为全仓 absence；dir query 的 refinement snapshot 最后明确 expired，未用其 pending/partial result 作结论，关键证据均核对当前物理源码。

## 2. 任务与规范逐项核对

| 条款 | 实现核对与判定 | 本轮执行证据及限制 |
| --- | --- | --- |
| current identity 来自 production publication，不接受 PID/payload/SATP 自报 | `FormalPublication::current_execution` 先查真实 Running Thread、Live Process、exact frame/stack/SATP；lifecycle permit 再核对 Live StartFact、线程归属、Live AddressSpace owner/root/ASID，重算 SATP。不是单凭同一数字身份。 | lifecycle range fixture 覆盖真实 permit 输出与 SATP 漂移拒绝；production publication 全模块与真实硬件 SATP probe 本轮未运行。 |
| StartFact 初始 Thread 不限制全部 Thread | 通用 permit 接受归属同 Process 的另一个 exact current Thread，不直接把初始 fact.thread 当永远唯一线程。受限正式 boot-root 消费者另有初始线程/role gate，当前只代表其支持集。 | `current_user_range_rejects_projection_permission_and_residency_drift` 实际构造 secondary Thread 并取得 permit；不证明 Native 普通多线程调度/operation 全部开放。 |
| checked range、canonical 与半区先于 current lookup | 非零地址/长度、checked_add、last byte、Sv39 canonical 与 same-half；generic 长度门在前。按所有字节覆盖的 page range 验证，不持久保存用户 VA。 | `current_user_range_rejects_malformed_ranges_before_current_lookup` 覆盖零、超长、溢出、非 canonical 和无 current；未穷举所有 canonical 地址。 |
| 每页完整 MappingRecord/Resident/U/R/W 证明 | 每页匹配唯一 record、current layout generation、正文范围与 exact permissions；VM 联合查询 U bit 和 ResidentPage owner，Device/corrupt attachment fail closed。未提交 downward stack/guard 无 resident 许可，不进 pager。 | 三个 range fixtures、VM `wrong_resident_bind_returns_the_linear_reservation_for_abort` 与 `device_leaf_is_nx_owner_separated_and_exactly_revocable` 通过；后两项实际包含无 U 与 Device 的查询拒绝。 |
| 跨两个 mapping 合法，不能只核首尾 VA | permit 保存最多两个独立 page facts；每页独立查 record/security/resident。相邻不同 record 也可共同覆盖；readonly code 不能当 writable output。 | range 两页 fixture通过；control class fixture实际跨两个不同 records 验证 second-page Secret 被 snapshot 拒绝，regular typed IPC Read 可用。 |
| 普通 control source 与秘密内存分开 | control snapshot 只准 Ordinary；regular typed IPC copyout 可使用 Secret stack；boot fault key 另需 private SystemSecret RW/NX 并先过 root gate。不因共享 copy adapter 取消 class 门。 | `control_snapshot_requires_ordinary_source_but_ipc_uaccess_keeps_secret_support` 通过；boot fault-key 完整路径仅静态核对，未计为执行。 |
| generic 480B 与 Audit 656B 不互相扩张 | `prepare_current_user_range`/snapshot 限 480；Audit constructor 固定 record 长度，仍最多两页。相同 permit 形态不表示所有 constructor 共用一条 max 常量。 | `audit_record_write_checks_both_pages_without_widening_control_ranges` 通过，含两页 Write、generic 656 拒绝、第二页权限漂移和 overflow。IPC 未限定总上限的表述另立文档项。 |
| adapter 只消费 exact permit / checked subrange | Read 要求 readable exact len；Write-part 要求 Write、非空、offset+len 在 permit 内，并 checked local_va+offset。RISC-V wrapper先核外层 ecall scause/sepc；不以传入 VA 构造授权。 | 静态核对 `uaccess.rs`。host tests 不执行 extern leaf，不能把边界代码或源码字符串测试当成功访存。 |
| sscratch marker 只包用户 load/store，kernel fault fatal | leaf 在 exact 用户指令前设1、之后立即清0；kernel load/store 时 marker 为0。formal entry在触碰内存前识别 marker，恢复原 sp 后进入公共 checker；其余 S-mode fault 不伪装 VU。 | 静态逐指令核对 `uaccess.S`、`formal_trap.S` 与 legacy entry 的同一公共 checker；本轮没有 bad PC/cause/kernel-buffer 真实 fault 注入。 |
| SPP/cause/PC 精确 fixup，恢复外层 CSR 与栈 | checker先 SPP，再只接受load/store access/page fault及各自 exact PC；fail tail清SUM/marker/SPIE，保存的 sepc/scause/stval 与32B frame/sp共尾恢复。正式 trap在进入Rust前已关SIE/SPIE/interrupt mask。invalid方向/零长在打开SUM前拒绝。 | `formal_uaccess_checker_is_artifact_neutral_and_closes_spi` 是 include_str label/顺序存在性检查；真实寄存器、interrupt 或 fault 行为本轮未验。 |
| Receive body 前无 FIFO/Reply/attachment effect，final revision 后才返回 | 计算 exact envelope/future wakes → permit/revision0/body → current table/route/Invocation 重验 →不可失败 IPC与wake commit → final revision。copy/revalidate 失败abort；postcommit store失败stop。WouldBlock不持用户permit，但仍提交已准备的terminal prefix。 | `receive_sink_failure_preserves_pending_head_and_revision_publish_is_last` 通过，host sink失败保持队长与HandleTable occupancy，成功路径发布可解码信封。正式 router提交及final revision顺序另作静态核对；sink并非真实 Native copy。 |
| TakeResult prepared token一次性结果与失败交付均精确 | 同一 token编码未来handle/失败delivery status，body copy之前不发布/consume；重验后commit长期结果handles或释放失败reservation、推进object one-shot，最后revision。convenience take_result不代替正式copyout事务。 | `prepared_take_result` 五项通过，含abort/replay/一次消费、table/revocation drift与永久交付失败status保留；commit invariant panic由fixture捕获，见下节。 |
| FaultReceive revision fault也不能标 delivered | 当前192B路径写revision0、body及final revision均成功后才commit fault delivery和readiness/wakes；当前MM不能在同一短gate尾段提前运行FaultReply。不同于普通Receive的postcommit revision顺序，符合其独立ABI。 | 静态核对 `formal_receive_fault:6782` 和 v9.1 FaultReceive；没有本轮真实copy/fault执行或故障注入。不能以顺序不同判实现错误。 |
| AuditDrain 完整copy成功后才消费source | typed Audit/current grant先验，取656B permit与exact身份后encode/revalidate、完整copy成功才commit。部分目标字节不表示成功，失败source仍可重试。 | 两页Audit permit fixture通过，真实Drain/byte-store failure仅静态核对；既有C4 issued/drained对账不等同此轮negative copyout门。 |

## 3. 排除的误报与未取得证据

FaultReceive 在 final revision 成功后才标 delivered，AuditDrain 则以完整 copy 和成功返回确认交付；不能统一套用 Receive/TakeResult 的“commit→final revision”，更不能为避免 fail-stop 把已提交结果退回普通可重试错误。规范分别规定其提交点，本轮没有发现这几条路径混用。

检查 Receive 的 bulk terminal 分支时，确有 lifecycle mapping cleanup；但该 outcome 并非 Delivered，正式 leaf 的 permit 只在 Delivered 建立。普通成功Receive commit不改lifecycle mapping，只发布已准备的handles/IPC事实；未证明存在“持有output permit时由bulk terminal把目标mapping回收”的当前路径。unsafe runtime投影仍依赖同一单hart trap/mutation gate，这不代签未来SMP或所有Rust别名模型。

TakeResult stderr 包含四段 `panicked at`：源码测试明确用 `catch_unwind` 调用漂移后的 invariant commit，断言失败且结果仍可重新prepare，或attachment/source仍未发生effect。命令 RC=0，五项 tests全通过。这些是测试主动捕获的 fail-stop observation，既不是未捕获回归，也不表示正式dispatcher返回了普通错误。日志逐字保留。

当前没有执行真实用户load/store的每个fault点、outer CSR/callee saved动态检查、copyout在另一个Thread map/unmap竞争、普通User/多hart或全Native syscall验收。本轮不把静态顺序、fixture状态转换、旧C4一般成功链混合成这些证据；完整目标仍由原tasks/gates持有。

## 4. 已确认的限定修正

`ipc.md:269` 将同一 CurrentUserRangePermit 的“当前ABI上限”笼统写为480B；v9.1 AuditStream v1（`:1069–1070`）明确AuditDrain固定656B且不扩大control/descriptor 480上限，`lifecycle.rs:16279`正是专用constructor。需要限定正文的通用范围并引用原typed例外，不是把480统一替换成656。

`uaccess.rs:69–72` 将完整Write helper说成Receive/TakeResult预提交用途且production尚不可达；实际二者走`copy_to_current_user_part`保留同一permit跨revision publication，`production_runtime.rs:10946`的AuditDrain直接调用完整helper。注释应同步，不改变调用图或权限。其它AUTH-1/Native旧状态和bulk接线陈述仍由已立项或原任务持有，本项不扩范围。

## 5. 实测与证据保全

八条完整命令均RC=0，真实stdout counts为3、1、1、5、1、1、1、1，共14个不同tests；无新增测试或实现补丁。命令、UTC、前后HEAD/输入SHA、原stdout及无损gzip stderr见[Git证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-uaccess-20261003/manifest.json)。gzip解压原文的大小/SHA独立校验，包含全部compiler warnings和上述caught panic。

统一设置`RUST_MIN_STACK=67108864`与独占Cargo target。这是host测试线程栈，不是guest 512KiB kernel预算。本轮没有跑完整release formal gate、ELF反汇编重验或QEMU，也没有生成新启动签名链。

专属target清理前754552KiB，现确认不存在；这是清理前读数，不是峰值。本轮无需创建worktree，原C4 fixture保持。主线Rust、规范、ABI和phase输入SHA与审计HEAD一致。[只读证据核验](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-uaccess-20261003/verify-evidence.py)核对完整文件集、原日志、当前/历史输入及真实测试数；[交付检查](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-uaccess-20261003/delivery-checks.json)保存OpenSpec strict、链接和staged范围结果，原stdout的EOF空行保持原始字节并明确排除。

该文档/注释项仅PROPOSED。Wait两项已确认机制缺陷仍待修复；C5 durable Audit、真实认证/admission、普通MM/env/namespace、terminal/shell及`/app`/`/deps`激活继续沿原门推进。本文不宣布全OS审计或普通用户启动完成。
