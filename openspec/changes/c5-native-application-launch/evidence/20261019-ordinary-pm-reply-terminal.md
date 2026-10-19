# ORDINARY-PM-REPLY-TERMINAL-01：current Reply 与过期 observation Close 执行

基底 `cbaa2022f92384faf73121bc29c40122ca7aa528`。这一片补当前生产 Reply/Close 的实际 Runtime 执行和原 PM server 的分层回归。原 PM 已有 `CloseExpiredReply`、SDK `close_reply` 与 Kernel Close 路由；没有把历史活锁当成当前缺 API，也没有复制 PM 实现。

## 改动边界

只改四个 Kernel 源文件：

- `production_runtime.rs`：原 preflight Reply 由 RV 薄 wrapper 传原 `formal_boot_now`，Host 只传 Clock 来源。原 service-current/健康/完整五元证明 → ledger →唯一 Clock → Reply table/shape/immutable request/provenance/IPC prepare 的顺序保持。请求 shape 本来在 Clock 后，不改成 StartCommit 的前门顺序。
- 原 revalidate 也共享同 body，两个条件晚 Clock 仍在 `ordinary_result`、`delegated_result` 原位置；完整 MM/Package/Block/RNG/C4 分支保留。PM 不携带这两类结果，新测试的 panic clock closure 实际没有被调用。bulk prepare、abort、commit 三个原 body 逐字相同；prepared/future wakes/revalidate/commit 仍走原 owner。
- 原 private service validator、Reply 四个 sibling leaf 的 cfg 允许 test。service validator 两 enum 与 Close 的 META 用原同 crate/Shared 限定名，未扩整组 import。`production_runtime_ordinary_start.rs` 的 Reply Close 只有 cfg 和同常量名调整，业务 body 不变，无 Clock、无 LA/grant renewal。
- `production_runtime_ordinary_create.rs` 仅既有 `validate_ordinary_prepared_result` leaf 的 cfg 增 11B。它属于完整旧 MM 分支的 Host 编译依赖，整个 body、module、imports 保持。没有因 PM 不走该分支而跳过它。
- `formal_runtime_pm_current_tests.rs` 只追加两个方法和有限帮助代码。原 192795B 前缀 / `3f14016906a494b301d4d57d3897011453c804c54f846f48271dbf26f8f41bfc` 完全不变。其他 710 个 producer/audit source 逐字等 183 最终源。

原 preflight 21758B、revalidate 10280B body 把 Clock 替回后逐字等旧 body；bulk 495B、abort 1552B、commit 2124B 全 body 相同。HW no-return trap tail、Shared/SDK/PM 产品逻辑、ABI、policy/profile、表容量、Native/stack 预算均未改。

## 八个真实 Runtime 场景

两个新方法各自循环四个 world。每个 world 都沿原 SYSTEM9 Runtime/真实 current、MM retained Prepared child、typed Invoke Move 与 Receive；Clock、Source presentation 和有限物理 transport 是 Host 输入。opaque Source 由原编译 Rust 夹具内部读取，agent 不读其字节。

1. 实际 StartCommit 得到 Started；另一个 world 仅把原 LA epoch 推进，经原 StartCommit 产生真实 StartFailed Term/TargetFailed。都核原 Process/epoch/StartFact 或 Term，未手填终态。
2. Reply grant/Invocation 的 D=1800/epoch9。D−1 原生产 Reply 被消费且 transport Success，保原 Started/TargetFailed provider result。恰 D 被消费，Invocation transport 是 DeadlineExceeded，Native 消费回执投影是 AlreadyCompleted；两者没有混写。
3. D+1 已知 grant 拒绝，Reply binding 仍 Available，PM/Assembler 表、Invocation Pending/引用3/Wait readiness、MC lease/AS/target fact、child usage 与 SystemIssuer 四字段不变。
4. foreign epoch 是 Host Clock 错误输入，Runtime ledger 一直是 epoch9。它只验证原 ClockEpochMismatch 拒绝，不证明真实 Clock 9→10→9。后续合法 core 操作按 epoch9 的 1801→1802→1803 前进。
5. wrong execution 在 Clock 前拒绝；malformed Reply shape 在原 Clock 后拒绝；Clock 错误不产生效果。还实际 prepare/bulk 后 park PM、让 current 变化，原 revalidate 拒绝并 abort；wake 后才重新提交。
6. 被拒后经 SDK `close_reply`→Shared decode→实际生产 Close：规范 current/完整五元、shape、PM-local Reply raw、原 binding/immutable request，再原 table/IPC reference release。引用3→2，旧 raw Stale，caller Invocation 继续 Pending，已有 StartFact/Term、MC 与 parent accounting 不被 Close 改写。Close 不替 caller Cancel/expire，也不伪造 terminal。
7. 同 canonical PM endpoint 原 bounded Receive 面对空队列返回 WouldBlock，表/引用/Wait/target facts 保持。没有读失败返回后的未初始化 prepared，也没有把它拿去 commit。
8. 同一 Runtime/原 PM-local table 另建一个明确的 generic 测试 Endpoint，经合法 core Invoke/Receive 得到新 Reply，原 local slot 实际复用且 generation+1；旧 raw 再次调用原生产 Close 得到 StaleHandle，新 binding/Invocation context（含绑定 budget）/引用3/Pending 与 target facts 不变。没有 Arena→Raw cast、复制 Permit、扩 issuer child ceiling 或回退时间。context 检查不冒充无 getter 的 aggregate charge 直接采样。

第8步是 generic core seam，**不是第二条 canonical PM Start admission**。原 Assembler issuer child ceiling=1；这一片不虚构第二个 MC child，也不为测试扩大该授权。

## PM server 与完整 Host 门

原 PM M1/C4/combined 完整 binary-test roster 实际重跑，含 unknown Reply 保存 exact call、已知过期才转 CloseExpiredReply、unknown Close exact 重试及 close phase 规范 StaleHandle 消费、清 pending 后再次发出 canonical Receive。原 server 测试的下次 Receive 输入是 WouldBlock，只证明再次调用，未收到或处理第二条 canonical Start 请求。

| 原 profile | 完整 summary |
| --- | --- |
| pm-m1 | 27P/0I |
| pm-c4 | 32P/0I |
| pm-m1-c4 | 27P/0I |
| services-m1 | 467P/1I, 0P/0I, 0P/0I |
| services-c4 | 467P/1I |
| services-default | 337P/0I |
| shared | 533P/0I, 2P/0I, 8P/0I, 3P/0I, 2P/0I, 6P/0I, 2P/0I, 8P/0I, 4P/0I, 8P/0I, 4P/0I, 4P/0I, 4P/0I, 6P/0I, 8P/0I, 8P/0I, 5P/0I, 11P/0I, 15P/0I, 4P/0I, 5P/0I, 4P/0I, 13P/0I, 6P/0I, 5P/0I, 7P/0I, 4P/0I, 6P/0I, 2P/0I |
| sdk | 80P/0I, 0P/0I, 0P/0I |
| packaging | 204P/23I, 3P/0I, 4P/0I, 0P/0I, 0P/0I, 8P/0I, 1P/0I, 5P/0I, 3P/0I, 2P/0I, 1P/0I, 17P/0I, 80P/0I, 10P/0I, 0P/1I, 1P/0I, 5P/2I, 2P/0I, 11P/0I, 1P/0I, 1P/0I, 7P/1I, 1P/0I, 2P/0I, 8P/0I, 6P/0I, 5P/0I, 6P/0I, 4P/0I, 7P/0I, 9P/0I, 2P/0I, 10P/0I, 2P/0I, 10P/0I, 0P/0I, 0P/0I |
| kernel-default | 1196P/4I |
| kernel-formal | 1585P/5I |
| fresh SourceCaller | 1617P/5原I |

所有完整运行均零失败、零过滤。11 组旧 Counter（含 ignore 原因、should-panic、次数）精等，共 77 个实际 test executable，原 Cargo artifact/Running 与保存 binary/.d 均核符。SourceCaller 使用本片 fresh producer，自身 request/receipt + completed/manifest/2 prepared/16 ELF 共22公开输入 before/after 实际重hash，2 opaque 文件仅 stat；原1620行加新2行，共1622行。没有用早期 exact 或跨文件依赖重绑定代替最终 full run。

## fresh producer、资源与 SYSTEM9

原20 calls 逐个 RC0/includes stable，Native13 的原完整静态门通过，producer source712/audit714 稳定。原188 input metadata before=after，root 与 review 都在删除 cache 前实际重算185公开输入；3 opaque input 只 stat。清缓存后其中68个是已独立核过的历史 cache input，117公开 input及3 opaque 与17个公开产品、所有 proof/request/receipt/.d/日志保留；不声称现在仍可重算已删68文件。

双 Kernel 各原54 runtime +1 bootstrap +1 restore，原 checker fixtures 均通过。runtime max248400≤507904；Reply root26768；bootstrap System64192/Normal64032≤65536；restore0。对183产品，13 Native ELF全文件相同，System/Normal Kernel .text各+66B，Boot .text+20B；所有 rodata/data/BSS 大小无增量，原预算不变。这些是 linked/static 成本，未签运行时或HS峰值。

fresh strict SYSTEM9 保原300秒 timeout，原 verifier RC0，GDB/QEMU0、nonTimeout，9个 canonical Ready 同 frame/原sepc+4请求回复、placement/post-nine restore/finish 共21事件，原输入 JSON before/after等。只验九根 Ready，不代签 ordinary Start/Reply/cleanup、业务Ready、外部HS或完整Guest/M1。

## 失败与保留

- 首编译 `reply-boundary-exact-v1` RC101，0 test row/无test exe。新测试缺两处 Endpoint 限定名、KernelStatus 无 TryFrom<u64>，原 service validator 的两 RV-only enum import，以及旧 MM validator RV-only 依赖，共7条编译错误全部保留。Host dependency delta 经独立核准，未绕 MM 分支。
- failed probe-v1、probe-v2、probe-v3 完整 source/patch/freeze 保留。C2 boundary 四 world 曾通过，只作历史；最终 C4 full SourceCaller 重新执行。
- 新 empty Receive 夹具曾错误期待 Ok，实际 WouldBlock；保 `reply-close-exact-v1` 原FAIL。这时未到 generic Invoke/Receive/ABA，不能计通过。
- 后继 generic Invoke 实际 StalePermit，保 `reply-close-exact-v2` 原FAIL。原 publish_fixture 固定 [A5;32]，新增 policy 错给 [84;32]，原精等 guard 在创建 Invocation 前拒绝；只修新增 fixture 输入为原 [A5;32] 后才走通。产品 guard 不改。
- 新 generic policy 曾在未成功编译或执行前临时把 origin limit1/budget(1,1,0,1)放大；没有实测必要，已恢复原首冻值。exact前后与理由单列 `new-policy-restoration-v1`，没有混作编译纠错或产品预算调整；最终合法 core Invoke/Receive 以原最小值实际通过。

Native 自有 cache 已在进程结束、lsof 空且双方185公开输入实际核符后清理 2052308112B（约1.91GiB）。active Host target/home与最终 full SourceCaller 输入在运行时保留，清理另留原receipt。

## 验收边界与下一片

这是当前 Kernel Reply/Close 与原 PM server 的分层有限执行证据。第二 canonical Start 请求、PM binary+真实硬件 trap/lost reply、实际 Guest continuation 与更广 provider/initial-source/staging/coordinator/escrow、owner-client/bulk/Device/Unhealthy/persistent journal 仍按原开放项推进；本记录不无条件关闭整体184、父7/8/F2/DYNAMIC/M1。没有把本片新增 generic endpoint 当作 ordinary provider 交付。

本地证据根：`target/evidence/m1-20261019/ordinary-pm-reply-terminal-execution-v1/`。新产品根：`/Users/lordcasser/workspace/scriptos-artifacts/m1-reply-terminal-cbaa2022-20261019-v1`。以下 hash 固定本片实际证据：

- `candidate-v1/freeze.json`：120002B / `3bdf05dcc8ffb19f47b4daf420e37081067573dc350048c4611b60cfb54def8e`。
- `candidate-v1/candidate.patch`：31319B / `504baf1d6c92fb01f4a334297d16c18e48a1231ce1b60a24776d97d0a056c112`。
- `contract-draft-v5.md`：7227B / `28aedbb1aa5a551f3b0d81c5f7d15ae62e175d448c1afba34e67fed53e4b6363`。
- `route-extraction-audit-v2.json`：2092B / `d6af9c6619fa5cc4c4c5cc899e3804d161b12fe3c25f707ea3b237e36dee1ca0`。
- `final-host-audit-v1.json`：73789B / `296b8d422ad6371c491607f9755948d9f6cb35be7158a045940f021675799fb8`。
- `source-caller-full-audit-v1.json`：2031B / `3119a081f777d89bf957c86a2e653a8eb750176ebe799f8e7cd68b59630b247b`。
- `producer-native-audit-v1.json`：36876B / `7f9ddae81b92e0109336b27657ec9c8b300f7f831214aca646802009d5607f12`。
- `native-all-inputs-audit-v1.json`：48372B / `e85ccee7bb296fba874bbcf67feed5273d5e3cae51770507bd242c633391b2ae`。
- `current-linked-gates-v1/receipt.json`：167687B / `f454f409137bc35eb027a4243677c68934454737580d5e365811a8769c20765f`。
- `linked-cost-summary-v1.json`：12792B / `5012d426779e82e2176871ca4853d9ed6f8fd2d9d4a4cdc91a186d851e3d12c4`。
- `system9-audit-v1.json`：1026B / `12915b31c10552d38596516b4fba5ae5dec21a45f1d9792cbe18cfb4832e6d68`。
- `ended-native-cargo-cleanup-v1.json`：20272B / `30c2608447c4825ff53d1b1ab3c21a43a4fef6b9a3715b6dada9994bf0a99df3`。
- `native-retained-inputs-audit-v1.json`：28398B / `b4082a0f7602d43d961d0e5f25aff75e9314d1092454c875e4d326addd0368e5`。
