# Buffer custody 与 D130 回收逐项审计（2026-10-03）

审计输入 HEAD：`cfd15922aae84050444c614339d50321fb791a4d`。按原 tasks 2.2/2.3/2.5 的 IPC、Buffer 与生命周期机制，以及 5.2/5.8 的 bulk/D90 闭包核对。当前 C4 phase exit 保持已达，唯一 ActiveBatch 仍是 C5 设计门；本轮未修改主工作区 Rust、权威架构/接口、启动输入或 C5 apply 状态。

## 1. 结论与证据边界

本范围内没有确认新的实现缺陷，因此没有新增修复提案或直接修改实现。上一轮三个文档修正 proposal 继续保留 PROPOSED。

本轮复现了一个容易误报的现象：`CustodyLatent` provider view 在首次 ServicePager 激活后，未进行 bulk invocation/publication 也能捕获、投递普通 fault，并占用一个 pending 槽。激活在 view 安装前、后两种顺序都成立；BootWired 尚未激活时则返回 `BootstrapInvariant`，pending 保持零。

这个现象只证明 fault admission，不能证明授予访问或安装了非法 PTE。[IPC 架构](../../../../docs/architecture/kernel/ipc.md)明确允许撤销后的访问 fault/失败；当前 MM 只从 committed anonymous journal 选择安装目标，正式安装桥再次要求 exact `AnonymousReserved` record，resident authority 还拒绝当前 bulk custody 页。因此没有把“捕获 fault”推导为越权、跨域泄露或必须增加新的 kernel policy。若以后需要提前拒绝 custody-only fault，应先明确架构是否要求改变这条判定边界，再独立立项；本报告不授权这种行为变更。

下面区分静态审阅、本轮实际测试与既有验收。host fixtures 不代签 ordinary consumer、实际多 hart TLB、普通登录/shell、真实 `/app`/`/deps` 或整个 OS 的正确性。

## 2. IPC 与 Buffer 规范核对

权威依据：[IPC Buffer custody/terminal disposition](../../../../docs/architecture/kernel/ipc.md)、[MM provider runtime projection](../../../../docs/architecture/system-services/memory-service.md)、[D130](../../../../docs/decisions/D130-address-space-reclaim.md)。函数和测试定位另见[代码清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/buffer-20261003/buffer-d130-evidence-inventory.md)；清单仅用于定位。

| 规范/任务条款 | 当前实现与审计判定 |
| --- | --- |
| exact owner/window/provider/Endpoint/reservation，创建期不可见且原子 | `buffer::reserve_bulk`、`memory_control::publish_bulk_buffer_window_inner` 与 lifecycle runtime slot 联合预检；先不可见 reserve，再 projection/view/Buffer/local handle 无失败发布。重复请求核对原 binding 和 handle。静态核对，未发现第二套 allocator/route authority。 |
| 一种 sealed share mode；actual child rights 必须精确相等 | `prepare_bulk_invocation_publication_with_execution` 核对 sealed mode、Borrow 与实际 child grant；Read 为 R，WriteTransferred 为 R/W，BindDma 不属于 non-DMA bulk。operation maximum 不替代 actual grant。静态核对，不把 policy ceiling 当访问证明。 |
| Read 冻结 owner 写；Write 先撤 owner，再给 provider | lifecycle multi-page prepare 保留双侧 mutation/execution lease，resident publication 要求 exact owner attachment，VM closure 在 outer visibility 前提交。允许的 provider view 权限来自 sealed mode；静态核对顺序，复用原 C4 guest 验收，不声称本轮重新证明实际 hart fence。 |
| 额外 alias 不能保留未冻结写入口 | `fault::prepare_bulk_publication_with_views` 不仅验证 exact owner attachment，还要求该页 attachment 总数为一。现有 `bulk_resident_custody_rejects_aliases_and_forged_provider_projection` 本轮精确复跑通过，未发现 alias 绕过。 |
| resident 不能从普通 install/unmap/DMA 操作绕过 custody | `authorize_install` 拒绝 mutation 非 Idle 或存在 bulk custody；`preflight_resident_install` 复验同一 gate、MAC/epoch/claims/private owner。相关流程静态核对；本轮 alias 测试不是全部这些负例的执行证明。 |
| Reply/cancel/deadline/provider death/D90 消费原 sealed disposition | `buffer::prepare_bulk_buffer_terminal_with_action` 从原 Published journal 读取 disposition/cause，lifecycle prepared terminal 在 IPC 结果发布前闭合映射。未从 provider status、payload 或 digest 猜终态策略。静态核对，原 outstanding Read/Flush 及双退出验收见 C4 出口报告。 |
| return 先 provider closure，再 resident return、owner restore、BorrowScope/result terminal | lifecycle terminal composite 保留 move-only prepare/revalidate/commit；Buffer internal reference 在外层终态前保留。静态核对，没有把先发布 capability 后补 PTE 当合法路径。 |
| RevokeOwner 保留恢复真值，旧 handle 只可关闭，scrub/release/ack 后复用 | `BulkRevoked` 保存 exact Buffer/operation/resident set；runtime journal 与 resident authority 同步推进，generation tail 仍等 scrub 和 exact MM ack。普通 Close 不等于擦除或 placement ack。静态核对，未发现 handle close 直接归还物理页。 |
| generic Close 与内部引用的职责 | `capability::HandleTable::close` 摘除 exact slot 后调用 `ObjectAccess::release`，**不调用** `preflight_final_reference_release`；后者用于 typed final/D90。Published bulk 的内部引用由 `prepare_bulk_custody` 保留，最后一份普通 observation Close 不能销毁 in-flight custody。`buffer::release_reference` 对 in-flight 零引用是 invariant panic，不是可供普通 Close 消费的安全分支。 |
| DMA observation Close 不能被当成 unpin/quiesce | DMA window Buffer 的 generation 可以在 observation 关闭后结束；独立 `dma_pins` journal 仍阻止 driver reclaim，generation cleanup 同时查 window/pin journal 并等待硬件 quiesce/unpin。未确认 DMA 页提前复用，不能只看 Buffer slot Vacant 就判页已释放。静态核对。 |
| latent provider view 登记不赋予 PTE；ordinary fault 不等于 custody publication | 见下一节实测。view 的 `Active` 状态与范围天花板不能单独代表已安装 PTE；后续 MM/anonymous/resident gate 仍决定是否可安装。未确认非法 PTE。 |

## 3. Latent fault 的隔离反例与后续 gate

独立 managed worktree 起点与主 HEAD 相同；只在既有 `fault.rs` tests 模块加入 48 行审计测试，生产代码逐字节保持起点。原[补丁](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/buffer-20261003/audit-test.patch)断言观察到的当前行为，不是拟采用的回归修复，也没有写入主工作区测试。

| 操作顺序 | 实际输出 |
| --- | --- |
| 安装 CustodyLatent → 尚未激活 pager → 对窗口 Write fault | `BootstrapInvariant`，pending=0。 |
| 安装 CustodyLatent → 激活 pager → 同一 Write fault | `Captured(FaultId { slot: 0, generation: 1 })`，mapping=210，pending=1，delivery 成功。 |
| 激活 pager → 安装 CustodyLatent → Write fault | 同样 Captured/pending=1/delivery 成功。 |

原[命令](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/buffer-20261003/proof.command.txt)、[stdout](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/buffer-20261003/proof.stdout.log)、[stderr](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/buffer-20261003/proof.stderr.log)与 RC 均保全。两种顺序在同一个测试内执行，不能按两项独立 test 计数。fixture 使用 SystemSecret view 只是沿用既有 helper；没有 actual bulk invocation、resident page、VM PTE 或真实 MM loop，所以它不能证明完整 op6/IPC 或 guest 越权路径。

静态路径：`preflight_custody_latent_view_install` 检查 population 后将 record 投影为 Active view；`KernelMappingView` 不保存 population。`preflight_fault_capture` 排除 BootWired 初始前缀，但动态 view 按范围/最大权限定位，随后普通 FaultWait capture/delivery。首次 pager 激活的既有测试也允许在已有 latent view 的情况下提交激活。

后续校验分别在真实实现中存在：

1. `mm_registry_anonymous::anonymous_fault_target` 只查 committed、未 release、同 requester/origin/charge/AS/lifecycle/mapping/range 的 `ReserveAnonymous` operation；bulk placement 不会被当成 anonymous operation。`memory-manager::reply_fault` 无 anonymous target 时选择 Reject。
2. `formal_install_anonymous_fault` 先取 `memory_control::committed_anonymous_page`；`lifecycle_anonymous::reply_anonymous_fault_install` 再要求 `MappingPopulation::AnonymousReserved` 和原 runtime anonymous slot、exact context/view/page。CustodyLatent 不能用结构相似的 record 替代它。
3. resident install 另核当前 page generation、authorization epoch、MAC、claims、private owner 与 mutation/custody gate。

这些后续路径本轮做了静态核对，没有使用会无条件返回成功的 mock 来声称实际 PTE 已安装或已被证明拒绝。本轮结论是尚未确认 illegal-install 缺陷；未来扩大通用 pager 安装面时，须继续保留 custody access boundary，不能只复用范围/最大权限检查。

## 4. D130 逐项核对

| D130 要求 | 当前实现与证据 |
| --- | --- |
| prepare 完整 AS/leaf/attachment/hart/root/ASID closure，失败零效果 | `prepare_d130_reclaim_vm_seed` 和 `scan_d130_reclaim` 在 detach 前核对双向 leaf/attachment、root 和 translation seed。`d130_j_pte_attachment_bijection_failures_are_effect_free` 本轮精确复跑；不是仅检查一个计数。 |
| remaining owner 必须是 exact D90-owned DraftBound/Live/Frozen | `d130_owner_observation` 从生命周期 slot 分别核 Prepared、StartFact、Termination/Exit 的 exact AS/lifecycle；Frozen 不误判成已无 owner。静态核对，不以任意裸 AS id 证明 owner。 |
| remaining view/PTE/claims/security/charge/只读权限都全等 | `d130_observe_attachment` 读取当前 fault view、VM resident leaf 和 resident claims，核 MappingId/view epoch/GVA/object/page/share/security/workspace/source/charge/perms；`inspect_reclaim_site` 只把合法 ReadBorrowed 记为 RetainedShared。没有用旧 mapping record 或 digest 代替当前观察。 |
| target 与全部 remaining owners 同时占生命周期、fault、resident mutation lane | prepare 先扫描、全有或全无安装 reservation、再 reserved rescan；commit 再核同一 scan/digest。`d130_j_live_owner_reservation_blocks_exit_fault_phase_and_dynamic_views` 与 `d130_j_two_frozen_owners_reserve_all_or_none_and_retry_after_abort` 本轮精确复跑，确认 Live mutation 阻止与 dual-Frozen abort/retry。 |
| 最后引用页 exact scrub；有剩余合法引用不能误擦 | detach 按 unique ResidentPageId 分类，zero-reference 进入 DetachedAwaitingScrub，RetainedShared 只摘 target attachment；scrub receipt/epoch 后才能 release/reuse。静态核对，不用空 PTE 或普通 Close 代签 backing scrub。 |
| pending fault、view mutation 和 pager route 变化不能越过 owner proof | fault capture/delivery/reply、freeze、动态 install/revoke 与 pager activation 都核原 D130 marker，current/release digest 绑定 route 与 fault 记录。定向 tests 覆盖列出的竞争；没有证明全部 interleaving。 |
| ordinary 长作用域 shared consumer 的验收归属 | 当前是机制及 C4 BootRoot 证据。tasks 5.2 所列首个 ordinary ReadBorrowed consumer 的真实 stale-view/alias/cancel/并发退出 gate 仍属于 C5；不因 host fixture 的 Live owner 名字就勾选 ordinary guest 门。 |

## 5. 验证与保全

本轮覆盖一个新增隔离复现与六个既有精确 host tests，共执行十条命令：复现与三个 fault/bulk 基线首次 RC=0；三个 D130 首次未显式设置 host thread stack，均在到达断言前 stack overflow/SIGABRT、RC=101；随后按既有 `verify-formal-abi.sh:207/212` 的 `RUST_MIN_STACK=67108864` 精确复跑，三项均 RC=0。最终七个不同测试各运行恰好一个 test 并通过，三个失败尝试没有删除或记成通过。全部命令、stdout/stderr/RC 与输入在[证据清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/buffer-20261003/manifest.json)。

这次复验只复用正式门规定的 host 测试线程栈环境；命令仍是 `--lib --features c4-memory-import` 的定向 debug host tests，没有宣称执行了完整 `--release` formal gate。64MiB 是 host test-thread 配置，不能与 guest kernel 512KiB预算或运行深度混为一谈。没有重复全正式构建、重签 generation 或运行 QEMU；C4 的最新实测范围继续以[出口复核](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)为准。

主工作区 Rust hash 与审计起点一致。测试补丁、命令、工具版本、源码/authority SHA、原日志和三次独占 Cargo target 的清理记录均保留；编译 warning 原样保留，不以 warning 本身判新缺陷。管理工作树在证据保全后归档，测试修改可恢复，主实现未变。

本轮审计不重开 C4 已达出口，也不把系统能启动推导为首次用户闭包已完成。C5 durable Audit/self-accounting 决策、真实认证/admission、terminal/shell、ordinary MM/StartCommit/VFS 和 `/app`/`/deps` 激活仍沿各自门推进。
