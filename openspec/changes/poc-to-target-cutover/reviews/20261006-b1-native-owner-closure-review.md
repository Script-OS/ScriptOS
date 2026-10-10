# B1 原 native composite 与双本地 owner 接入审计

固定基线：`6bda10999b83fc0410bab8a3bfad665248f60737`。本次审计原生产 owner、资源账本和 terminal 调用顺序；不修改产品、不解除 M1 NativeNotAdmitted。19 份固定输入及 Git blob、逐字节摘要见 `fixed-source-manifest.json`；两份 Luna 盘点仅作为源码定位辅助，Root 另行回读原函数。

## 审计结论

原 B1 2.3 的双 VM owner 尚未闭合。除已单独立项的 kernel receipt identity 外，原资源身份、reservation、resident storage、inventory phase 和生产 composite 都仍以单 VM 为单位。直接调用两次现有 SYSTEM 启动流程不能交付 M1。以下是确认需要在**原 B1 2.3**处理的接入前置，不是当前 single-kernel 运行故障，也不能以本报告代签双 VM 启动。

本轮新增的具体因果证据是 kernel backing 的 ledger 身份冲突：两侧沿同一个 sealed parent 的 source epoch materialize 时，相同 purpose 的 ordinal 都从 0 开始；原 FrameLedger 会拒绝第二份仍存活的同 ID claim。更换 HPA 或增加可用 RAM 不会改变这一拒绝。原 ledger 的拒绝是正确的唯一所有权保护，需要修正其生产 consumer 的局部 owner 身份，不能删掉保护。Root 已直接编译原 ledger，对四个 purpose 分别执行 live/quarantined duplicate，并用原 test helper加三项 metadata 比较核全部 ledger 字段，8 次拒绝全部零 effect；另一 purpose/ordinal 控制成功。

| 对照原 task/spec | 固定实现事实 | 原 owner 内待闭合内容 |
|---|---|---|
| B1 2.3；source v2 §4 唯一 parent 与两项 local loan | BootPrivateHandoffOwner 同时持有一份 source、kernel、aperture、session、resident ledger；一个静态 Option 安装槽 | 一个 parent 保留在原 composite 外层；两项固定本地记录分别 move-own 既有资源，禁止复制 parent 或另建 registry |
| B1 2.3 每 VM owner 与真实资源预检 | kernel claim 同一 source epoch、四类 purpose，各自 ordinal 从 0 起 | 原 FrameLedger 内两侧 lease ID 必须不冲突且不别名；优先核原 checked local reservation epoch 的复用，不另建 epoch registry，保留 exact token/physical owner 的逐项 join |
| B1 2.3 原 handoff/resident 所有权 | BootReservationAuthority 的 handoff/resident 各一个 scalar record；ProductionLedgerStorage 一份 claimed static | 原 authority 内两项 local records/storage，与 exact checked physical workspace、backing、epoch 配对；queue/source 仍由机器层唯一持有 |
| source v2 §4 两侧独立 Bound→Frozen/Failed | 原 InventoryAuthorityState 只有一个 state/transition sequence；不同 Bound request 冲突 | 保留唯一物理 discovery，增加两侧本地 generation phase；一侧 terminal 不可覆盖 peer phase，也不可用一侧 receipt 关闭父 source |
| B1 2.3；source v2 §4 原 typed terminal | 原 commit_terminal 同时关整 source、激活唯一 resource floor、提交一个库存终态 | 原 local source revoke/fence、kernel/resident/rootset、local inventory 和 ack 联合提交；machine floor 只激活一次；parent physical release 单独等待两项合法 closure 与 DMA/reader quiesce |
| B1 2.3；B4 normal 延后执行 | raw_boot 获取 v1 presentation、一次 SYSTEM profile/materialization；所有 dispatch 查一个 owner | 生产入口消费原 approved M1 source 与 native route；exact stopped execution record 选择 local owner。normal 延后执行与实际调度仍属 B4，不靠复制 legacy dispatcher 完成 |

## 1. kernel backing 身份冲突的原始调用链

`frame_ledger.rs:85` 的私有 BootFrameLeaseId 是 `(purpose, epoch, ordinal)`，epoch 必须非零；BootFrameLease 是 exact Interval 的 move-only token。`claim_boot_extent`（529–557）在找可用 extent/写 ledger 之前检查所有 Boot 和 Quarantined 记录中的完整 ID，重复直接拒绝。

`boot_kernel.rs:572` 的 KernelExtentSet::claim 对每个 extent 传入 `ordinal = index`；index 从 0 起。`KernelBootstrapBacking::claim`（699–755）取 `prepared.presentation.lease().source_lease_epoch()`，分别为 resident、stack、VS tables、G-stage tables 调用相同的原 claim。故在首个 kernel 的对应 lease 仍 live/quarantined 时，第二个 kernel 的该类第一个 extent 请求相同完整 ID，返回 BackingExhausted；ledger 不会因更多空闲 RAM 接受同 ID。

这不是“当前 OS 已经尝试第二个 kernel 失败”的证据：固定 `raw_boot.rs:97–112` 只调用一次 SYSTEM materialization。验收时要覆盖两侧 simultaneous live、任一侧 quarantine、部分 claim 失败和后续释放，核 peer 的原 owner/extent 不变。disjoint ordinal 的 host 控制只验证 ledger 区分 ID，不批准某种生产编号方案；不能截断 manifest 的 u64 workspace。

更小的设计候选是复用原 BootReservationAuthority 单调且 checked 的局部 handoff token epoch（`candidate_epoch`/`consume_epoch`在84–131），令 kernel backing 的 allocation epoch 来自已核 exact local token，而 source tuple 仍保留 parent source epoch。两者表达不同生命周期，不应同值替代。若采用此候选，必须先把原 scalar handoff/resident records 同 local composite 一起迁移，并核 token record、批准 physical workspace、extent digest、control reservation epoch 和后续 release；不能接收 caller 提供的 u64 epoch。这是待实现/验证的方案，没有计为已解决，也不要求增 FrameLeaseId 字段。

## 2. reservation、resident storage 与 inventory 必须同一个接入闭环

`boot_reservation.rs:84–131` 只有 queue/source/handoff/resident 四个 scalar ReservationRecord。record 匹配包含 state、epoch、exact backing 和 visible bytes；token 的后续映射/释放必须继续经过这些原核对。把 handoff/resident API 调两次而不迁移原 record 无法同时保留两个 local owner。queue/source 属于 parent/受保护读取阶段，不应跟 local slot 一起复制。

`boot_resident_gateway.rs:1454–1511` 的 ProductionLedgerStorage 是一份 operation ledger、一份 memory journal、可选 memory admission，加 claimed 标志。init hart 一次 claim，重复报 LedgerInvariant；返回的 NonNull lease move 入原 composite。该 storage 是 runtime memory 与 DMA pin owner，不是 terminal 后可重置复用的临时 scratch；不能为了启动 normal 清空 SYSTEM 的 ledger。

`platform.rs:980–1004` 的 InventoryAuthorityState 只有一个 SlotState、writer_hart、transition_sequence。`1073–1109` 仅允许 Discovered→Bound，相同 request 在 Bound 返回原 receipt，不同 request Conflict。`1112–1224` 的 Frozen/Failed preflight/commit 都要求同一个 exact Bound 与下一 sequence。runtime `2165–2190` 只持有一份 InventorySlot。已经带完整 M1 local identity 的 request 数据不会自动变成两套本地 phase。

因此迁移必须同时保留唯一物理 inventory 和两项本地 typed phase，并使原 resident/control/kernel/table owners 与它们逐项对应。仅添加一个双 VM selector，或单独设置 Borrowed，而 resource token 仍查同一个 record，都没有完成所有权闭环。

原 `prepare_kernel_handoff`（`boot_kernel.rs:882–899`）内部直接执行 `commit_aperture(prepared)`，因此正常返回的 PreparedKernelHandoff 已持有 live source 映射；不能因类型名有 Prepared 就仍记作 Unused。唯一 loan 的 Borrowed 与此真实 publication 点共同提交。其 Drop（967–975）明确先撤 aperture，再丢 device tables，最后回收 kernel backing；迁移时保留这个原析构次序，并确保 publisher/finalizer 后续失败仍有 parent 与 local cleanup owner。这里核对的是原 mapper publication，尚未证明 guest 已开始访问。

## 3. actual trap provenance 已包含 VMID，不能误报现有检查缺失

`boot_kernel.rs:1526–1542` 的 exact_formal_trap_provenance 对比完整 `current_hgatp == frame.hgatp_value`，同时核当前 hart、saved sepc、非零 root/value 和 packed physical workspace。完整 hgatp 包含 VMID；`formal_hgatp_value` 由原 profile 的 VMID 与 root 组成。因此不能仅因 `BootPrivateHandoffOwner::validate_trap_provenance` 参数是 workspace/root，就声称 formal trap 未验证 VMID。

原 owner 的 provenance（`boot_private_handoff.rs:1324–1372`）进一步核 aperture、G-stage、kernel record 和 exact backing，Frozen 时核 runtime backing。双本地接入应保留这条完整链，由受信 stopped frame/原 execution record 选择匹配 local slot，而不是让 ECALL payload、逻辑 workspace tuple 或 caller 任意 VMID 获得选择权。私有 exchange 门还要求六个 register arguments 全零。

## 4. local terminal 与机器一次性 transition 的衔接

原 `commit_terminal`（1388–1473）先核 Bound/kernel materialized operation，再 preflight aperture/source/inventory；成功路径还预检 machine resource floor 和 resident memory，memory frozen 是最后可能失败步骤，之后 close source、commit floor、commit Frozen/session/page。rollback 沿 exact cleanup receipt 提交 Failed。这个原不可失败尾段的原则应保留。

原 `device.rs:2932–2963` 的 floor preflight 要求此前为 None，commit 同样断言 None；SYSTEM 激活后第二侧照搬提交一定被拒绝。原 20261006 local-terminal-consumer 审计已记录此问题，本轮不重复立项；后续 local terminal 应消费现存受信机器 transition fact，不能再 commit，也不能删除 floor 检查。

原 resident_exchange（1190–1231）从 parent 的 single-kernel getter 取得 source，再比较 attempt/slot/source epoch/local digest。未来切换为原 authenticated local loan 时，lease→Bound 的 join 仍须全等保留完整 local identity；不能以这些旧字段相等替代九元组。当前 getter 对 M1 拒绝且只装一个 owner，本报告不将该未来 join 当成现行 M1 串线运行证据，也不要求把同一身份复制到每个 resident wire 字段。

成功 local terminal 只撤该 source aperture/fence 与借用，留下 control/resident 供本地 MM runtime。父 backing 保留至两项各自合法 typed closure；Unused normal 的 whole-attempt abort 不能伪造 kernel rollback/Frozen。SYSTEM driver cutover 所需 protected reader/DMA quiesce 与父 bytes scrub/free 必须分开，否则 normal 延后执行会反锁 SYSTEM 固定就绪步骤。以上沿 source v2 §4 与原已有 local-terminal-consumer 审计验收，不新增第二套 source closure authority。

## 5. 原 OpenSpec 验收边界

在原 B1 2.3 下明确 composite 子闭环：原 native route、local capability/loan publication、两侧资源槽与 exact trap selection、success/rollback/Unused abort、machine floor once、parent typed release 必须共同完成，不能逐个 setter 测试后预先放开 NativeNotAdmitted。kernel receipt identity 的窄修复单独验收，实际 kernel pair/route 仍由整体 2.3-kernel-identity 消费；启动期预算由 2.3-resource-startup 闭合，完整 actual producer 由 2.2-local-compile-producer 闭合。

至少覆盖 SYSTEM 已 Frozen 而 normal 尚 Unused/Borrowed、两侧先后完成顺序、任一侧 cleanup failure、foreign/stale preflight 零 PTE 作用、同值 exact terminal retry、Unused abort、parent 在 peer live 时拒绝释放、两项 closure 后 exact release 只执行一次。host 原账本/mapper/owner 控制与 Native 交叉构建仍不代签两 guest；实际 normal 延后 activation 属 B4，最终必须在原 QEMU 入口证明该路径。启动、登录、shell、普通 app 及 `/app`、`/deps` 的目标继续开放。

本轮没有产品实现、Cargo 或 guest 结果。Root 独立 rustc runner 已完成四类 actual FrameLedger predicate 控制，保存原命令、源码前缀、exact shared身份 shim、原 test helper、stdout/exit及 binary hash；已删除 Root 自有 runner/rlib。Luna 的首轮 inner-doc include 和 empty-reservation fixture 错误，以及 Root 的第二 inventory schema key 错误均保留并排除。两份源码 inventory分别27/26项定位检查、Root47项source/anchor QA、Root实际ledger运行各有自己的收据，不相加为OS runtime测试数量。

已发布的窄identity修复固定为 `bb302c063a98f72e99ed63829ccd48dd24b9a4c3`，独立复验见[receipt复审](20261006-b1-kernel-receipt-fixed-review.md)。本报告resource/publication引用仍以6bda1099固定行号为准；三份source的窄identity diff不改变这些原owner形状。两份审计共同证据见[Root evidence](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-owner-and-kernel-identity-fixed-20261006.tar.xz)及[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-owner-and-kernel-identity-fixed-20261006-manifest.json)。
