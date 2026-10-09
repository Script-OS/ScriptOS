# 1.1：当前 Package query 内存边界

本项只完成实际源码、请求身份、终局与回退点的核对。Ready 后 query 的可恢复容量回复、同一 MM absolute end 和真实 Native 拒绝后再次服务仍未实现；1.2、2.1–2.3 保持 OPEN。此次 Ready 前 Heap 失败用于明确原 bootstrap 边界，不纳入这些 query 实现项。

## 实际调用与发布

原 sole Thread 的 PackageAllocator 串行持有一个 RefCell<NativeHeap>，所有 bootstrap 和 query 分配共用同一 MM stream。初始 Acquire owner window 使用 request1；AnonymousMemory 以 high_water1 构造，Reserve 从request2开始。begin 只接受 next request ID，pending 未收束前不能提高身份。transport 重试保留原 request/reservation/range；Invocation Close 不撤销 MM mapping 效果。

Ready 后 Receive 先授权，再把 envelope.deadline 传入 read_package_range_with。原 ContentQueryBudget 约束 Raw/nested Block 工作和 Raw 的 epoch/end，MM backing 尚不接收该 end。AnonymousMemory 每次进入 Clock 都按 attempt_ticks/reap_ticks重新计算 deadline，因此现有 Raw end 不能证明 MM 具有同 query 上限。

query 的 objects、每个完整 Native object、borrowed slice table 通过 Vec::try_reserve_exact 分配；共享 Native verifier 还会构造 contracts、load segments、dynamic symbol/version 等 Vec，存在普通 push 分配。它们均经过同一 GlobalAlloc。当前 alloc/zeroed/dealloc 的任何 DrivenHeapError 都直接 fail_heap：Ready 前 ReadyFailed，Ready 后 ProcessExitDeclare。它不返回 null；host try_reserve 的 Capacity 分支不能证明 Native OOM 可回复。只改外层 try_reserve 也不能覆盖 verifier 的普通分配。

query 在 private output 中暂存，完整内容/当前 provenance/Native profile 验证及末次 Ref 对账通过后，才做 caller Buffer 的 late Describe 和无后续 trap 的 copy。Capacity 与错误分支未进入成功 copy，但现有 fatal allocator 不能因此被记作已回复 ResourceExhausted。失败时已构造的 Vec 会 Drop，经原 dealloc_and_decommit 驱动 MM；恢复设计必须同时收束这段清理，不能只观察某次 alloc 返回。

## 终局与 rollback

| 当前观察 | 原客户端/heap 行为 | 容量恢复边界 |
| --- | --- | --- |
| allocator mem::Error::Exhausted/BackingUnavailable | 无新 backing 可供分配；helper 的 arm1 也包含其它 allocator 错误 | 不能把 arm1 整体恢复；须保留具体错误及无 pending/quarantine 的证据 |
| layout、owner、corruption、generation、phase 或非 canonical 回复 | 保持具体失败/Poisoned；不推测句柄或 mapping | 原 fail-stop |
| matching definitive Take reply | 仅缓存；Invocation 仍处于 Close | 尚未 quiescent，不应用 finish/abort |
| Close 成功且 cached definitive reply | AnonymousMemory 清 pending，返回同 request 的 Completed | NativeHeap 才 finish 或 abort exact backing change |
| Completed Commit/Decommit Failed(CapacityExceeded) | 原 NativeHeap abort_backing_change 成功后返回 Completed | 是已知回退候选；尚未实现 query 可恢复回复 |
| Failed(Pending) | Take 推进 Close但不缓存 reply；成功Close后按原 identity 重放 | 未完成；不得当作容量拒绝或提高 request ID |
| Failed(Unavailable) | UncertainProvider；保留原请求，未证明旧未知操作回退 | 原 fail-stop；不按其 ResourceExhausted 状态恢复 |
| StaleRequest/WrongPhase/NotAuthorized | poison_after_close；冻结原请求 | 原 fail-stop |
| Deadline/Epoch/Audit transport错误 | wrapper 仅在原64poll内继续；cancel/reap/Close不取消MM效果 | 保留quarantine与同request；耗尽仍fail-stop |
| descriptor或Invocation Close失败 | 原句柄/pending保留；非canonical错误Poisoned | 不清pending、不退款、不恢复分配 |

Reserve Failed 后 storage 仍 Unreserved；Release 只在成功 Completed 且 empty reservation 后变 Released。Commit 成功对应 exact pending change/range/action；失败只在原 Completed 分支调用 abort。mem::Heap 的 Commit abort 清该范围的 committed/free 标记；Decommit abort 从保留 descriptors 重建可用队列，不触碰 payload。未完成的 backing change 保持隔离。

MM provider 在原 journal 中关联 operation ID/epoch。Prepare/Commit 的裸 WouldBlock、timeout、ResourceExhausted等 transient 返回 Pending；prepared charge 仅在相关 terminal Aborted observation 后退款。因而客户端收到成功解码的 matching definitive Failed 并完成 Close，与 bare kernel Capacity 状态是不同证据。服务级 Terminal 也不等于 kernel operation 已 Acknowledged；旧 terminal replay 由原 MM retirement 路径收束，不能新建第二份 journal。

## 失败分类与实际 v2

bootstrap_heap 保留64次业务poll。exhaustion1为多种 allocator 错误；映射表2/3/4分别是 provider Pending/CapacityExceeded/Unavailable，5为64poll仍未Completed。当前 AnonymousMemory 在 Take 排除了 Pending 的缓存，并将 Unavailable 作为 UncertainProvider，正常 Completed 不会沿这两条表项返回。memory/poll/phase等失败通常是exhaustion0；相同 ResourceExhausted 不代表相同可恢复性。

当前 producer22 的只读重启诊断在 Package Ready 前失败。实际 CurrentExecution ReadyFailed public frame status14、digest `a54361b88c84d7e145e428a5205b38541868043a5baa9cf2dcd6a8cdbf5fc2f0`；当前 Package ELF SHA256 `3f63f7197b595bc2f6b05eabd0420ddd15f43c9eecaec400d88717296caa6cf9`。沿原 domain/preimage，用绑定的官方 BLAKE3 1.8.6 rlib实际重算572候选，唯一命中 Stage Heap9/status14/exhaustion5/step3/phase6。

该落点表示第64次poll进入Take，接受matching canonical reply后推进Close；不是Take WouldBlock（它是step2）。Failed(Pending)也可同落点，且两处helper都能生成同摘要。因此没有provider状态、唯一allocation callsite、Close成功、rollback、进程bulk teardown或query拒绝证据。诊断仍OPEN、Audit目标恢复样本零；原严格首次SYSTEM9 Ready已通过，扩展观察不签严格restart。

## 后续最小合同

1.2 沿原 query owner 和唯一 MM stream 传递 absolute end/epoch；到期只有限收束同一已开始请求，不开新业务 MM。2.1 仅在 exact terminal Close、原 backing finish/abort 和 query 临时对象清理均已确定的回退点，允许当前 query ResourceExhausted；未知 custody 保持 fail-stop。完整 verifier、当前信任、末次 Ref和 private publication 保留，优先修改原分配入口，禁止复制 verifier/allocator。2.2–2.3以真实 Native容量拒绝和同 provider 后续成功另验。

Ready 前64poll末尾的终局收束候选由原c5 A3 MM/heap有限成本前置单独处理：不以diagnostic step/phase为生产授权，不扩大业务预算；不得把Close后会开启新Commit的allocation retry记作清理。该候选目前没有本项生产修复结论。

## 封存后独立核对

review agent 的 v75 实际 RC0：83个固定输入两次完整SHA/metadata稳定；小包683125字节、23个regular成员（22个payload）的size/SHA/mode、gzip CRC/EOF及完整tar均通过，source16匹配producer22与F1 exact members。独立报告163836字节，SHA256 `9ae718f321549491ba22b3a3dae513b5c596aa179a64f8b734961b7bd67bc1ee`；reader18626字节，SHA256 `30f4dc04f18a5fdeda6a1b56842e741c5e4300bfe970d463c053f23d83ae495f`。仅准入1.1清单，后续实现与Native恢复继续OPEN。

Root物理readback实际通过（34605字节，SHA256 `2d0d9d0575a69d7ce7ae9f45f3bd992cfabdb79f8cda7ac8ae178f6d4d5d13ad`）。此前v4因d10规范更新改变四个文档输入而停止；原错误保留，v5将这四项明确绑定到与v75 SHA逐字相同的历史snapshot，未改写旧报告或当前正文。其余输入及当前四文档前后稳定；v75不签新65call规范。报告、reader、Root读回与历史路径说明保留在外部证据根 `audit-durable-20261008-v1` 及 `target/os-review-20261008`，本附记不回写已封存包。
