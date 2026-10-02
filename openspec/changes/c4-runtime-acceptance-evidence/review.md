# C4 实现审查记录（2026-10-02）

> 历史记录：保留初始审计与各日期执行输入。2026-10-03 修复后的当前结论、最终链与出口见 [post-repair-acceptance.md](post-repair-acceptance.md)。

## Scope

基线：`939306ef`。主要审查 Identity Native 入口起点 `2fe4c155`（含该提交）至 HEAD 的 17 个提交：累计 341 个文件、94,559 行新增、4,449 行删除，其中大量为测试、工件和历史证据。HEAD 单独改变 64 文件。

本轮按架构与风险沿真实调用链核查，不宣称逐行穷尽上述全部历史增量。没有修改 `crates/`、`machines/`、权威架构/接口或已有 umbrella 的实现与状态；首轮新增三份 proposed OpenSpec change，逐项续审确认 F4 后新增一份，现共四份。没有暂存、提交或代替用户批准 apply。续审的 task/spec 条款矩阵见 [task-spec-audit.md](task-spec-audit.md)。

阅读依据：OpenSpec config/project、architecture index、implementation/testing 指南、plan §2、phase §15.2.1、M1、C4 design、内存准入设计、D127/D130，以及 catalog/preparation 接口。能力语义与状态证据分别核对，不用测试数量覆盖架构。

## Findings

### F1 / P1：已提交正式门依赖未提交证明文件

- 位置：`crates/boot/verify-formal-abi.sh:217,2559`。
- `git ls-tree HEAD crates/boot/formal-native-sort-bounds.py crates/boot/test-formal-native-sort-bounds.py` 无结果；`git status --short` 为两项 `??`。
- 本地两个文件确实可运行，五项单测及当前指纹轻门通过；但 clean checkout 不拥有它们。正式门会在缺失 test 文件处失败，后续 Native sort call-depth 同样缺必要证明工具。
- 修复边界：纳入既有工具并验证干净检出，不放宽证明规则或增加 runtime 实体。
- 立项：[c4-formal-gate-clean-checkout](../c4-formal-gate-clean-checkout/proposal.md)。

### F2 / P1：ELEVEN_READY 在最后一次 Ready 提交前判成功

- 位置：本地保存的 `target/review-2026-09-30/abi-gate-1002/final-raw-59/census59.gdb` 与 `gdb.log`；umbrella tasks 5.6–5.9、历史 §437/§439/§442 的出口判定。
- census 在 `kernel_base + 0xe4b14` 每次命中后 `n += 1`，`n == 11` 即打印 `ELEVEN_READY` 并 `quit`，未读取成功结果或 root identity。
- 当前 ELF 的 `llvm-nm -n` 返回：`0xe4b14 formal_handle_boot_root_ready`；`0xea1be formal_handle_ordinary_boot_root_ready`；`0xef926 formal_handle_ordinary_ready_failed`。证据与最终 census 地址一致。
- `formal_runtime.rs:10749` dispatcher 入口先于 ordinary handler；`:10816–10845` 的两个预检仍可返回失败，`:10852` 才提交 ledger Ready，`:10858–10864` 才写成功回复和提交 wake。因此最后一次命中尚不能证明 assembler Ready 已提交；重复某根的 Ready 请求也不能凭计数证明 exact 十一根集合。
- PM StartAfter 可间接约束前面根顺序，但不能证明最后根已提交。日志未显式核对 root/generation 集合；Ready dispatcher 命中不能与 ReadyFailed 后续零命中组合成最后根成功，因为脚本已退出。
- 正式 `verify-formal-c3-qemu.sh:120–122` 只证明 authenticated source/private owner 已安装，不能代签 C4 Ready。它的 stage-only 职责本身没有错。
- tasks 5.8 的 guest 三实验主要是坏槽头、死页容忍和 persistent corruption/raw-store ReadyFailed；四新根死亡及 PM 丢失的 exact 最终输入资源闭包仍需逐项覆盖对账。现有 host 回归和历史故障有价值，但不能仅凭汇总数量当作完整直接运行矩阵。
- 这是确定的判定缺陷与证据缺口，**没有据此认定运行实现实际失败**。需修复外部观察并复验，不能直接回滚运行实现。
- 立项：[c4-runtime-acceptance-evidence](proposal.md)。

### F3 / P2：当前执行状态与已写完成记录互相矛盾

- `tasks.md:468,632,665,774–778` 已把 5.1–5.9 全勾；`plan.md:74–79` 仍说 Ready 前置门和联合运行未闭合。
- phase cursor `closed-world-cutover.md:72` 仍列 C4 出口未达、下一项 5.1、尚无新 root 运行证据；`:74` 要求回查 plan §2.1。project/changes 索引仍保留 C3 当前主线。
- `package-catalog-v1.0.md` 的当前实现段仍称不引入 heap、十一根在 5.6；`bootstrap-preparation-record-v1.0.md` 仍称 destination 是返回函数栈。现代码 Package 全局 allocator 使用 MM-backed NativeHeap，assembler preparation 也由 NativeHeap 分配并在 Ready 前 Decommit/Release。
- 风险是后续 agent 从错误权威入口重做历史任务或将未核实出口当作 C5 已授权前提。
- 必须在 F2 证据复核后同步状态，不能简单把全部旧状态替换为 EXIT REACHED。历史 checkpoint 要保留日期与输入；C5 Audit/self-accounting、D130、真实登录/激活门继续保留。
- 立项：[c4-phase-state-reconciliation](../c4-phase-state-reconciliation/proposal.md)。

### F4 / P2：Package 非 catalog 成功历史未核完整闭包

- 位置：`package_raw.rs:76,471,513`、`bin/package.rs:194,250,276`。
- 原规范要求 journal 中的 Published/Existing 绑定原索引、根记录和全部闭包。metadata 核心明确不做 contents；实际 adapter 恢复只查 journal/Refs，后续完整 winner verifier 却只遍历当前 catalog 节点，catalog 外的成功历史遗漏。
- 隔离组合复现执行实际 recover → bind → verify：A 有合法成功 journal 和 Ref，但不提供原闭包；catalog B 完整有效。三步都成功且 A publication 仍可查询。严格 transport 脚本证明没有查询 A root/children。
- 实际 C4 features 的单一复现 RC=0，`1 passed; 0 failed; 256 filtered out`。它证明 adapter/verifier 的组合行为，不是签名盘/QEMU 故障观测；临时 workspace/target 已清理，源码/log 已保存。
- 修复不要求实现 Promote 或 C5，也不能让当前 trust 撤销回滚完整历史。pending Prepare/NotPublished 与 offline catalog 的原语义继续保留。
- 立项：[c4-package-history-closure](../c4-package-history-closure/proposal.md)，完整证据见其 [review.md](../c4-package-history-closure/review.md)。

### E1 / P2：raw 持久容量负例与完成记录范围不符

- `raw_store_service.rs:3868` 的 over_capacity 测试实际只拒绝单对象 `total_bytes > MAX_OBJECT_BYTES`，注释明确 store-level committed capacity 是 commit-time fact。
- §440 自认 raw 域容量不足无直接负例，§442 引用该测试宣称补齐，仍不能证明已用 raw 持久容量耗尽时不截断/不伪成功。
- 原分配器确有 committed-capacity guard（`raw_store.rs:6299`），故这是确定的验收范围错误，不是据此断言功能失败。补入现有验收 change 的直接负例任务。
- 2026-10-02 已在 shared 原始 raw-store host 核心新增配对用例 `object_put_new_commit_succeeds_with_one_record_fitting_committed_capacity` 与 `object_put_new_commit_rejects_exhausted_committed_capacity`。两者使用相同的 `total_bytes=0` intent、payload、store/domain/operation、空 Object/Ref/Receipt roots、segment ledger 规则、真实 mutation admission、Object/claim 缺失路径和 staged payload 验证；只把同一活动末段内的 allocation cursor 从 `capacity - 3 pages` 移到 `capacity - 1 page`。正例中 receipt 后恰有两页，原 record layout 成功并将游标推到 capacity；负例中 receipt 自身占最后一页，游标到 capacity，原 `raw_store_place_object_record` 返回 `InvalidObjectPayload`，没有成功 record layout。相邻既有的 `object_put_new_record_recover_before_device_effect` 还保留跨段成功覆盖。定向命令 `cargo test -p shared --features raw-store-format raw_store::tests::object_put_new_commit_` RC=0，2 passed、0 failed、283 filtered out。代码/断言见 `crates/shared/src/raw_store.rs:17884–18080`。这是 host 核心容量边界回归证据，仍不代替 §440/§442 的历史目标盘运行日志或宣布 2.5 全部覆盖。

## Architecture coverage

| 范围 | 审查重点与当前结论 |
|---|---|
| Package / raw / trust | 沿 Entry selector → journal recovery → catalog revision Ref → winner record/storage mapping → provenance roster/epoch → shared Native verifier → Ready 检查。current trust 来自独立 StartupData；catalog 内缺失/损坏拒绝。逐项组合续审确认非 catalog 成功历史的闭包遗漏 F4。 |
| assembler / domain 4 | 沿 Identity Describe → Head recover → catalog receipt/range → exact revision → encoded preparation → ObjectPut/CAS → heap Decommit/Release → Ready 检查。匹配旧 Head 仍重做本代查询；写效果未知停止，canonical Write 拒绝才 Abort。未确认新的持久提交缺陷。 |
| Identity / Credential | 检查当前 Receive 来源授权、history 容量拒绝、双 domain/Secret 与 Ordinary window、失败后 history invalidation/secret 擦除。C4 只恢复控制面，KDF/可信输入/认证是 C5，不当作漏实现立项。 |
| Native heap / MM | 检查统一 request stream、未知结果 exact replay、close failure 保留 handles、decommit quarantine、MM terminal refund/ACK、H4 及 eager materialization journal caller。最初疑似 Release 等待时可分配，经 `mem::Heap::can_release()` 复核排除：必须 committed=0，不能返回旧 backing。未把该疑点列缺陷。 |
| kernel formal / IPC | 检查 readiness preemption 的 source reply/copyout 先于地址空间切换、wake 后 target Ready、bulk RW 四方一致、stval 页基对齐同时保留原 trap 值。host 回归通过；没有新确认的权限或生命周期实现缺陷。 |
| boot / ELF / gate | 核对单一 profile、无环工件构建、sort 证明输入及正式门调用，确认 F1。架构债务门未增加。没有重新签名或重建 RV64 链。 |
| acceptance / state | 原始 census/ELF symbol/源码线性点与记录联合复核，确认 F2/F3；不能仅用已保存全绿声明排除这些问题。 |

Atlas 使用了 project open 与限定目录/文件 search。一次目录级查询报告 partial closure，另一次文件 query 的缓存行号与当前源码不一致；本报告关键位置均由当前源码和 ELF 重新核实，不使用 Atlas 空结果证明全仓无调用。

## Validation

本轮执行结果：

| 命令/范围 | 结果 |
|---|---|
| `cargo test -p runtime-native -p scriptos-system-services --features c4-memory-import,package-verification --lib` | RC=0，runtime 34、服务 256 全通过 |
| `RUST_MIN_STACK=67108864 cargo test -p sos-kernel --features formal-c3,c4-memory-import --lib` | RC=0，1087 全通过 |
| `RUST_MIN_STACK=67108864 cargo test -p shared -p mem -p package-native-core -p packaging -p scriptos-system-services --lib --tests --features shared/c4-memory-import,scriptos-system-services/c4-memory-import,scriptos-system-services/package-verification` | RC=0，73 个测试套件、1174 全通过；包含持久 raw/Identity/Credential/Package/preparation 测试。与前一服务测试有重复，不累加为独立覆盖数。 |
| `python3 crates/boot/test-formal-native-sort-bounds.py` | RC=0，5 tests OK |
| 当前 sort 输入源码指纹与临时 TSV 轻门 | RC=0；quicksort=25、median3_rec=4 |
| 两份 shell gate 的 `sh -n` | RC=0 |
| `sh crates/boot/check-architecture-debt.sh --details` | RC=0，architecture debt did not increase |
| 三个新增 change 的 `openspec validate NAME --strict --no-interactive` | 均 valid |

保留失败尝试的解释：初次 kernel 测试未设置仓库要求的 64MiB host 栈，出现 host stack overflow/RC=101；按正式门 `verify-formal-abi.sh:207,212` 的参数重跑通过，不是 target ELF 栈通过的替代。初次组件 `--all-features` 未向非选中 consumer 传播 c4 feature，触发 `mm_registry` 的 intentional feature 一致性断言/RC=101；改为显式同步 consumer features 后通过。没有为这两项正确拒绝修改代码或测试。

没有在本轮重新运行完整 RV64/call-depth/signing/raw/QEMU 门。原 §439/§442 记录与工件属于已存在证据，核查不等于新运行；F2 要求的提交后复验尚未完成。本轮测试只验证相应 host 语义，不授予 C4 phase exit 或长期 VERIFIED。

## Deferred debt

已有 H5/H6 多线程/owner 退出与不可预测 cookie、C5 durable Audit/self-accounting、D130 首个长作用域 ReadBorrowed consumer 和仿真窗口真机定稿均保持原 backlog，不混入本轮四个修复 change。微小编译警告没有独立立项。没有发现足够证据支持扩大为服务/内核重构。

## Next boundary

顺序为 F1 工具交付、F4 历史闭包修复 → F2/E1 提交后与故障验收 → F3 当前权威同步。四个 change 均为 proposed，tasks 全未勾选；审查不形成第二条 apply 主线，不启动 C5 实现。
