# Capability / IPC 授权链逐项审计（2026-10-03）

审计输入 HEAD：`d12b3a52d53afb1f59f99b198c56a77f148952c5`。按原 tasks 2.2/2.3/2.4、AUTH-1 与 D70/D83/D84 的 handle、授权派生、可信调用身份和 attachment 条款核对。唯一 ActiveBatch 仍为 C5 设计门；本轮只审计、补机制证据和立项，未修改主线 Rust 或规范正文，未开放 C5 apply。

## 1. 结论与范围

在以下边界内没有确认新的 capability 实现缺陷。49 个既有 host tests 与一个隔离补验通过；不能据此把 AUTH-1、完整 D70 授权或普通用户运行闭包标为完成。首次隔离补验编译失败也保留，不计为通过或产品回归。

确认一项文档问题：IPC AUTH-1 的无日期当前陈述仍把 production object 输入、Native VU 接线与 D90 回收写成缺失，同章随后和当前受限正式实现/既有 C4 证据却已有对应路径。已立[Capability 当前证据同步](../../capability-current-evidence-reconciliation/proposal.md)，限定修正文档，仍为 PROPOSED。完整 D70、用户/DataGrant、File/VFS、跨 workspace 与 SMP 仍分别由原任务持有。

权威来源：[capability model §2.4](../../../../docs/architecture/system-model/capability-model.md)、[authority and trust](../../../../docs/architecture/foundations/authority-and-trust.md)、[IPC AUTH-1、§2.16.3/2.16.6](../../../../docs/architecture/kernel/ipc.md)、[D70/D83/D84](../../../../docs/decisions/D066-ipc-and-original-design.md)、[Native ABI v10.0](../../../../docs/interfaces/kernel-abi/native-abi-v10.0.md)及其明确继承的 [v9.1](../../../../docs/interfaces/kernel-abi/native-abi-v9.1.md)。历史 ABI 只用于现行引用链，不表示引入兼容 decoder。物理源码索引见[12 项清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/capability-20261003/capability-evidence-inventory.md)；索引只定位声明，不单独证明行为。Atlas 用于 scoped 符号/调用边界检索，关键结论回到物理源码核对；局部 caller closure 不用于声称全仓不存在其它路径。

## 2. 任务与规范逐项核对

| 任务/规范条款 | 实现核对与判定 | 本轮执行证据及限制 |
| --- | --- | --- |
| wire / security / kernel authority 分层 | `shared::kernel_abi` 保存编码；`security` 只计算 ceilings；`capability.rs` 拥有 table/slot/事务。HandleTable 非 Copy/Clone，entry 不保存用户 VA 或 PID 路由。32 项容量是实现参数。未确认第二张授权表。 | 静态核对依赖与结构；`raw_value_is_scoped_to_one_process_table`、`type_tag_cannot_confuse_the_occupied_object` 通过。 |
| Restrict 与同 Process Duplicate 逐域不扩权 | `GrantCeiling::restrict` 检查 rights 子集、同 ClockEpoch 且不更晚、budget/depth 不增加，原样复制 revocation stamp。Duplicate retain 后才安装 target，保留 source object、retention 和 mobility。 | security 6 项及 `restrict_and_duplicate_never_expand_rights`、`wire_restrictions_preserve_operation_budget_ceiling` 通过。测试名不能代替逐条断言；deadline equality 另见下节静态判定。 |
| Delegate / DelegateExact 消耗深度且不能刷新撤销域 | Delegate 要求父深度非零且子深度严格更低；Exact 复制当前 bounds，只减一层，保留 stamp。普通 transfer 不能以 Duplicate 伪装跨边界 Delegate。 | `delegate_consumes_depth_and_cannot_refresh_it`、`derived_grant_preserves_revocation_stamp`、`exact_delegate_preserves_bounds_and_consumes_one_level`、kernel exact delegate 场景通过。 |
| deadline / ClockEpoch 与 operation terminal 分层 | grant 使用允许截止 tick 当刻，epoch 必须相同；operation 的 `now >= deadline` 已到期。MAX 是普通有限 tick，不借用 WaitCore 的 Terminal sentinel 语义。 | 静态核对 `Deadline::is_not_later_than`、`GrantCeiling::permits` 与 IPC 正文 443–445；本轮没有独立 expiry 竞争或 MAX deadline fixture。不是 off-by-one 缺陷。 |
| 解析当前 local slot 与 object authority 分开 | `resolve` 只核对 local generation/type/rights；使用点另查 arena generation/current revocation 与 ceiling。历史 snapshot/digest 是 provenance，不是授权恢复源。 | `sealed_slot_resolution_observes_exact_endpoint_generation_after_reuse`、`table_snapshot_tracks_exact_authority_state_and_transaction_rollback` 通过；不是完整 service policy 验收。 |
| 可信 subject 与 CallContext 来源 | `lifecycle::sealed_caller` 只接受 Live StartFact；Draft/Prepared/StartFailed 拒绝，ExitPending/Reclaiming 返回 ProcessExiting。IPC 从 exact caller、endpoint route provider 和 typed parent Reply 盖章，不相信 descriptor 自报身份；parent 还需 REPLY_DELEGATE、当前 endpoint epoch/binding。 | 静态核对 `lifecycle.rs:16533`、`ipc_core.rs:2492` 和 `InvocationCallContext`；对应 lifecycle/provenance 全模块未运行，不能代签普通用户、gateway 或所有 D70 交集。 |
| per-interface budget 与多维资源归因分开 | `operation_budget_ceiling` 只属于 exact interface domain；CallContext/BudgetSet 另管 CPU/内存/I/O。Snapshot 覆盖所有 bounded slot 状态及 staging phase，不构造可刷新第二 epoch。 | 纯规则与 table snapshot tests 通过；未验证真实跨 workspace 资源计费、direct handoff 或 quota 完整门。 |
| descriptor 一次有界读取，不保留用户地址 | `dispatch_cap_invoke` 的 Restrict/Duplicate 先查 exact typed immutable Buffer、Read grant/epoch/revocation 与恰好 32B，再按小端读取；普通 invocation descriptor 进入 fixed arrays，校验 canonical 布局、count、保留位与重复 source。 | formal meta buffer、effect-free bad buffer/expired grant、descriptor copy-once/canonical/typed-parent 既有 tests 通过。generic helper 的 non-meta UnsupportedOperation 不能代指整个 production dispatcher。 |
| request prepare 先全量检查，再 retain 与 staging | 共用 `prepare_handle_reservations` 先查全部 source、mode、borrowed/linear gate、ceilings/重复项及 target capacity；retain 前缀失败逐项 release，table 尚未改变。cross/same-process 入口另查当前 revocation/now。 | `batch_rejects_duplicate_source_before_any_move`、`move_is_all_or_nothing_when_target_is_full`、`transfer_retain_failure_rolls_back_before_table_publish` 通过。FakeObjects 不代表 production File owner。 |
| Move prepare / publish / abort / delivery | source 先 Escrowed、target Reserved 不可解析；publish 永久消耗 Move 的 local generation，target 仍要 Receive 后可见。publish 前 abort 恢复原 generation；之后 terminal cleanup 不复活。same-process 用同一可变 table，未制造双重 mutable alias。 | request move 基线与 `same_process_move_attachment_uses_one_table_and_publishes_only_at_receive` 通过；pub/abort 边界按真实 helper 及 IPC caller 核对。 |
| Borrow Duplicate 必须保留 exact scope，不能再次转交 | Duplicate 保留 `Retention::Borrowed(scope)`；四种 transfer 均拒绝 borrowed source。terminal request cleanup 的 preflight 扫全部 reserved 与 scope entries，commit 在同一 gate 内检查释放数。 | 新隔离补验真实 Duplicate 两次，三个 handles × 四种 mode × cross/same 两路径共 24 次重转交全部 effect-free 拒绝；真实清理 helper 释放全部三个引用。未运行真实 Invocation arena/guest terminal 全路径。 |
| delivery 撤销重验与坏 FIFO head 收口 | Receive 在弹队列/创建 Reply 前重验 attachment；不可交付 head 转可信 transport failure 并释放。result delivery 撤销后 release 并一次消费，不无限保留坏结果。 | `revoked_attachment_rejects_queue_head_and_wakes_caller`、`revoked_result_delivery_is_released_and_consumed_once` 精确 tests 通过。 |
| Send 与 result 不制造无归属 Borrow lifetime | Send 无 Reply lifetime，在任何 reservation 前拒绝 Borrow；result attachment 只允许 Move/Delegate/Exact，长期 caller capability 不套 request scope。 | `send_rejects_borrow_before_any_attachment_reservation` 精确 test 通过；result Borrow gate 静态核对，未把所有 result 场景计为本轮执行。 |
| InitialHandle prepare 与 StartCommit 重验 | prepare 限 Move/Delegate，StartPermit 只走 lifecycle-owned Move；prepare 完成不发布。preflight 在任何发布前重查 child current revocation/deadline，publish 机械提交，abort 恢复未发布 staging。 | initial commit/abort、mixed、full-table/retain-failure 与 `initial_handle_commit_rechecks_revocation_and_deadline_before_publish` 均通过；正式普通用户 StartCommit gate 本轮未跑。 |
| Close / slot reuse / typed terminal | local Close 不读 grant deadline/revocation，也不等待 provider；摘除 exact entry 后不可失败 release。max 24-bit generation 关闭后永久 Retired。Audit/StartPermit/BootHandoff/MemoryControl 等 typed authority 不能通过 generic meta 逃过 terminal。Invocation 最后 observer 与结果清理有 typed prepare/revalidate route。 | close/ABA/retired、线性 kind gate、`last_invocation_meta_close_releases_published_result_reservation` 通过；正式跨 Process observation/并发关闭仅静态核对，未宣称完整模型完成。 |
| D90 composite routing 与 object ownership | `ObjectAuthority` 处理 Buffer/Device；IPC router 处理 Endpoint/Invocation/Reply/Audit，其余走 external authority。Close_all 拒绝未收口 escrow，release 与 lifecycle finalization 同门。未发现应新增统一 grant 服务的依据。 | 当前路由静态核对；真实 SYSTEM roots D90/D130 仍引用既有 [C4 出口](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)，本轮没有新 QEMU 或十一根验收。 |

## 3. 排除的误报与证据边界

`GrantCeiling::permits` 的 deadline 使用 `<=`，与 IPC 明确要求的 grant 截止 tick 可用一致。operation 到期用 `>=`，它决定 Reply/Cancel/expiry 单赢家。不能为“统一边界”修改比较符。security 六个测试本身没有穷尽这些边界，本条结论来自规范与实际比较逻辑。

`HandleTable::restrict/duplicate` 可机械派生一个已经过期或已撤销的 ceiling，但不会刷新 stamp、延长期限或复活 object；后续有 effect 的使用仍重查当前 object authority。Close 反而必须允许清理这类本地引用。仅见到派生 helper 不查询 revocation 不能判为越权。本轮没有发现派生后绕过使用 gate 的具体 caller。

`consume_without_release` 是 crate 内部的引用所有权转移，不独立校验 kind。物理全仓检索所得 lifecycle 调用先在同门中 `resolve(address_space, AddressSpace, NONE)`（`lifecycle.rs:13679`），继续核对 exact sealed space 与 ownership 后才在 `:13815` 消费；没有证明公开 type bypass，不增一个无调用证据的 guard。

原 capability Borrow tests 只证明原 Borrow 与 delivery identity；没有真正 `.duplicate()` borrowed handle 后清理。补验因此创建真实副本，而不是因函数注释或测试名称宣称已有覆盖。测试使用真实 HandleTable/transfer/release helpers、FakeObjects 和 Directory fixture；provider 原引用及两个副本共 retain 3，24 次重转交均不变 source/peer snapshot，preflight 不变 table，commit release 3，旧 handles 全 Stale、owned source 仍 live、第二次清理返回 0。它不运行真实 IPC queue、Reply winner、MM 映射或 VU，不能外推 File/VFS、DataGrant 撤销屏障或 guest 全链路。

## 4. 确认的文档问题与 OpenSpec 范围

`ipc.md:157–161` 没有日期的现在时说 Buffer 尚未接 production object authority/析构 receipt/D90，当前退出必须 table 完全 quiescent；紧接着 `:162–170` 又描述 ObjectAuthority install_live、D90 close_all 与 opaque IpcReclaimReceipt。前者历史切片不能继续代表当前受限 formal 链。

该段另称 File/device 在 ObjectAuthority 为 WrongHandleType；实际 `objects.rs:426/479/487` 已分别把 Device current_revocation/retain/release 交给 DeviceArena。File 仍无此路由，不能一并宣布生产 File/VFS 完成。

`ipc.md:402–411` 的 generic meta helper 描述本身有效，却再以 D114/C3 尚不能 mint Native process、production 无实体输入，断言 VU runtime 尚未激活。当前受限正式 trap/composite 路径与 C4 原验收已超过该历史状态。修正必须分别说明 generic helper、legacy empty-table create、正式 StartCommit/Native 路径，不把 helper 的 UnsupportedOperation 擅自改成完整 dispatcher 支持。

以上合并为一个限定文档 change；已带日期的 plan AUTH-1 Progress（2026-08-24）保留历史原貌，AUTH-1 状态不凭此次 host 测试勾为 VERIFIED。第一切片的 `GrantCeiling` 并不是完整 D70 Grant；已有 sealed context/provenance 也不证明用户、DataGrant、普通应用、跨 gateway 或 SMP 目标全部实现。其它 Native/Wait/预算文档问题由原提案持有，不混入本项。

## 5. 实测与证据保全

基线六条[完整命令及环境](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/capability-20261003/baseline/01.meta)均 RC=0：security 6、capability 39、四个精确 IPC tests 各 1，合计 49 个不同既有 tests。原 stdout/stderr、UTC 起止、HEAD、输入 SHA 与清理日志均保留；stderr 仅以无损 gzip 存储，解压字节的大小/SHA 由 manifest 校验，不裁剪 warning 或改写原日志。

隔离 managed worktree 从同一 HEAD 创建，生产代码不变。第一次 [69 行 test-only patch](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/capability-20261003/borrow-first/diff.patch)包含 `std::println!`，当前 no_std tests 模块未引入 std，因此编译 RC=101，测试没有运行；原失败 stderr 保留。去除这一行后，[68 行 patch](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/capability-20261003/borrow-retry/diff.patch)精确运行新增测试 RC=0，1 passed / 0 failed / 1091 filtered。八条 Cargo 命令中七条成功、一条夹具编译失败；通过的是 49 个基线加一个补验，不是 51 个或两次补验通过。

均显式使用 `RUST_MIN_STACK=67108864`、独占 Cargo target；这是 host 线程栈，不是 guest kernel 的 512KiB 预算。本轮未运行完整 release formal gate、其它 lifecycle/provenance 模块、QEMU 或重新生成签名输入。

三个编译 target 删除后确认不存在：基线清理前 758864KiB、第一次补验 404008KiB、成功补验 755060KiB；这些是清理前测量，不是峰值。保全补丁与日志后归档 capability-scope-review，原 C4 fixture 不变。主线源文件与规范 SHA 仍等于审计 HEAD。[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/capability-20261003/manifest.json)及[只读校验脚本](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/capability-20261003/verify-evidence.py)核对证据字节、压缩前原文、输入身份、精确测试数、失败分类与两版 patch 可应用性；[交付检查](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/capability-20261003/delivery-checks.json)记录 OpenSpec strict、链接、staged 范围和原日志空白处理。

新项仅 PROPOSED，文档修正任务尚未实施。此前 Wait 两个已确认机制缺陷仍待修复；C5 durable Audit 裁决、真实认证/admission、ordinary MM/env/namespace、terminal/shell 与 `/app`/`/deps` 激活继续沿原门推进。本文不宣布全 OS 审计结束或普通用户启动已完成。
