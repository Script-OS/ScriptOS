# Package 历史闭包修复证据

## 实现路径

`crates/system-services/src/package_raw.rs::recover_with`（约 `:77–135`）通过 Native raw adapter 读取已认证 session、journal Head、完整 bounded journal records 和每条成功 publication 的 revision Ref。`verify_history_records_with`（`:451–537`）遍历整个 recovered history，而非 catalog 节点：历史 `Published` 使用原 `candidate_record` 作为 winner；历史 `Existing` 先读取 exact candidate 并校验长度和 revision，再读取独立的 `observed_winner`。两种终态都调用 `verify_record_with`，检查根记录及其逐项 manifest mapping/claim/index/fragment；当前 Prepare 按 recovered head 的 observed phase 判定，`NotPublished` 不读子对象。任何错误统一 `history.invalidate()`。

Native Entry `crates/system-services/src/bin/package.rs` 在 Ready 前按 `recover` → `bind_published_catalog` → `verify_history_records` → `verify_winner_records` 排序（约 `:188–292`）。历史 verifier 失败调用 `fail(Stage::Recovery, status, false)`；`fail_with_exhaustion` 的 not-ready 分支调用 `boot_root_ready_failed`，随后 `entry_contract_failure`（约 `:378–410`）。这证明当前源码接线与既有失败出口；未由下列 host tests 直接执行 Native Entry、ReadyFailed trap 或 kernel D90。

`verify_history_records_with` 对历史 bytes/claims 做持久完整性验证，不使用 historical policy snapshot 作为当前 trust。独立 `verify_winner_records_with` 仅以 selector policy 为 current trust 输入。测试 `history_complete_record_ignores_current_trust_but_current_catalog_gate_rechecks_it` 分别证明旧 key/epoch 完整历史可以恢复，当前 catalog gate 对撤销 key 或改变 epoch 拒绝。

## Host 回归与记录

存档 `target/c4-audit-20261002/formal-abi-attempt4.log` 中 `scriptos-system-services` release lib suite 无测试过滤器运行，结果 `265 passed; 0 failed`（RC=0，日志约 `:5385–5449`）。该 suite 包含：

- `package_raw::tests::history_published_non_catalog_checks_its_own_complete_closure_and_invalidates_on_missing_child`
- `package_raw::tests::history_complete_record_ignores_current_trust_but_current_catalog_gate_rechecks_it`
- `package_raw::tests::history_existing_reads_exact_candidate_then_observed_winner_and_checks_winner_closure`
- `package_raw::tests::history_current_prepare_observing_existing_checks_candidate_and_winner_closure`
- `package_raw::tests::history_published_and_existing_reject_missing_roots_and_fragments`
- `package_raw::tests::history_current_published_prepare_requires_closure_and_not_published_prepare_reads_no_children`
- `package_raw::tests::history_rejects_wrong_candidate_length_revision_hash_and_explicit_source_failure`
- `package_raw::tests::durable_tests::durable_non_catalog_published_existing_and_missing_claim_recovery`
- `package_raw::tests::durable_tests::durable_history_midstream_timeout_custody_and_budget_failures_revoke_observations`

`package_raw_durable_tests.rs` 使用 `raw_store_write::put`/`cas` 构造持久 raw-store image，借助原 COW writer/observer、claims、revision Refs 和 journal Head；恢复测试重新 mount image，FakeIPC 的 object/ref 响应从认证后的实际 image 派生，并按精确 request script 消费。Positive corpus 中 B 是独立完整 current catalog，A 是 B 之外的历史 `Published`，其后还有不同 candidate 的 `Existing(A2 → A)`；两条历史闭包恢复成功。Negative corpus 保持 B 完整，只移除 A 的 Native ELF claim，恢复闭包返回 provider `NotFound` 并撤销观察；再次加载仍拒绝。

History 失败测试在该 durable image 上注入 `Timeout`、`Take` custody failure，以及第二个 candidate/winner read 的 provider `ResourceExhausted`；三种错误均停止后续读取并 invalidate recovered observations。此处 `ResourceExhausted` 是 Fake IPC response，不是从 raw-store allocator 写入失败产生的物理 committed-capacity exhaustion。`package_recovery::tests::exact_capacity_succeeds_but_budget_or_capacity_exhaustion_never_truncates_history` 测的是 bounded journal history record 数/调用 limit 的内存模型，亦不是物理盘容量压力测试。

组合坏输入目前由彼此独立的 host fixtures 覆盖：durable B+A missing-claim；Fake `Published`/`Existing` missing index/fragment；current Prepare 观察已发布时的 record root source failure、claimed length/revision/hash 错误。它们通过相同历史 verifier 分支，但尚无覆盖“有效 B catalog × A 的每一种坏 root/claim/index/fragment/length/revision”全交叉组合的单个 corpus。

## OpenSpec 与运行边界

官方 `crates/boot/verify-formal-abi.sh` attempt4 已完成，保存日志 `target/c4-audit-20261002/formal-abi-attempt4.log` 最终记录 `formal ABI host/cross/ELF/debt and signed raw-image gates passed`（约 `:23677`，父代理记录 RC=0）。同一门运行了无过滤器 `scriptos-system-services` release lib suite：265 passed、0 failed；随后完成所有 Native root 的 ELF shape/call-depth 与架构债务门，并经 `formal_c4_store` 内核 root semantics 测试读取签名 raw image。

Package history 加入后的 ELF 通过完整 stack-size + objdump call graph 分析，root 顺序由 `verify-formal-abi.sh` 的 `verify_native_call_depth` 输入固定为 PM、MM、Audit、block、rng、entropy、raw-store、package、identity、credential、assembler。attempt4 对应 `_start` 栈高分别是 11,520、20,672、11,408、12,192、12,416、12,272、65,296、115,856、52,048、56,528、32,096 bytes；所有 11 root 都低于 131,072-byte 上限。Package 的余量为 15,216 bytes。分析根据各 ELF 实际 `.stack_sizes`、反汇编调用边及被明确建模的递归上界计算，并保留调用路径报告；这不是只检查 `_start` 自身帧。Native handler 与 kernel S1 callgraph 也在同一门中通过。

启动预算来源于当前源码常量：Package NativeHeap arena 为 2 MiB（512 × 4 KiB pages）；history 是静态 `RecoveredJournal`，最多 64 × 256 = 16,384 bytes；catalog 上界 154,532 bytes；逐 winner 的 record scratch 上界 156,000 bytes，mapping/read scratch 为 64 KiB。两块最大 winner scratch 在校验后释放；bounded history/candidate 数由代码限制，额外分配仍通过此 heap/MM provider admission，越界在 Ready 前失败。Raw read 单次请求最大 64 KiB；durable history 测试逐项检查 exact FakeIPC request 与顺序，但不单独声称统计了实际设备启动 I/O 总量。Audit 是独立 root，spool 上界 2,048 × audit record bytes = 1,343,488 bytes（328 pages），其链接/映射由 formal ABI gate 检查。Package heap 与 Audit spool 是不同 root 的独立 MM reservations；这些是配置上界，不等价于对所有并发 provider RAM 压力做 QEMU 压测。

因此 task 3.1 的官方 host/cross/ELF/debt/signed-image 门、call graph 和静态 heap/spool/I/O 上界已核验并勾选。四新 root 死亡、PM 丢失及 D90/D130/Audit reserve 的同链故障矩阵仍缺，task 3.2 保持未完成。历史闭包回归仍是 host/raw COW + scripted FakeIPC 证据，不冒称 Native ReadyFailed/D90 或 QEMU runtime fault-matrix 验收。

### 实际 raw committed-capacity 压力测试可行性（只读评估）

最小归属点是 `crates/packaging/tests/package_publication_durable.rs` 中现有 durable raw COW fixture，或新增同模块近邻用例；该文件已有 16 MiB legal image 的 `formatter()`、COW helper imports 和 mount checks。复用 `support::raw_store_write::{boot,put}` 逐个写入不同的 2-byte payload（u16 序号可产生足够多唯一 object ID），每次把 `support::raw_store_observe::complete(&image, &events)` 产生的两次 Flush 后字节重新作为下一轮输入，再由 `support::raw_store_mount::mount` 验证最新 generation、claim/ref/object 与 receipt。遍历到 allocator 返回容量错误后，断言旧 image 字节不变、重新 mount 仍是最后一个成功 anchor，并对未完成 operation 作 fresh admission / receipt 查询，证明无成功 receipt。`put` 当前对各容量错误使用 `.unwrap()`，所以可靠测试需要给 test-support writer 一个 `Result<Vec<Event>, …>` 的 fallible 入口；用 `catch_unwind` 隐藏 panic 虽可测 bytes immutability，但不建议作为长期测试接口。

这是 shared RawStore 的真实 COW/page allocator 与 committed-image remount 路径（不是之前的 admitted synthetic facts 或 Fake provider capacity status），但 helper 的 `render_events`/`complete` 仍是 Vec-backed flush 模型，并非文件/block provider 的真实 I/O 或 QEMU。16 MiB 最小容量中 arena 从 1 MiB 起，约 15 MiB 可分配；现有小 ObjectPut core test 的 write set 是 7 页：ReceiptTree、SegmentHeader、ObjectHeader、ObjectPayload、ObjectTree、RefTree claim、AllocationTree；transaction 和 anchor 分别作为后续写事件处理。随着树分裂平均页数会增加。因此容量大致是数百个成功 Put，具体数应以实际 allocator 负例取得为准，而不是预先硬编码。内存峰值至少需保留约 16 MiB 原 image 与 16 MiB 新快照，单次完整镜像复制约 16 MiB；数百轮累计复制量在数 GB 到十余 GB，mount/closure scan 也会逐轮增长，host optimized 预计秒至几十秒量级，debug suite 可能更久。建议放入独立 integration test 并记录计数/耗时；不应当作每个小单测都便宜，也不需要超过最小合法 image 来制造压力。
