# Creating Output 的 Prepare 屏障：有限机制验收

2026-10-18，`ORDINARY-CREATING-OUTPUT-BARRIER-01`，文档基底 `c3167b5e8d779149a732661a8bf9f8190e4bef3f`。

本片归档已有生产修复和已经完成的同源执行证据，只关闭这一项有界 namespace Prepare 屏障责任。产品、测试、ABI、机器输入和预算均未改变，没有新增构建。完整 creating/MM wire、实际 RV64 dispatcher/HS、父项与 Guest/M1 继续开放。

## 原反例与当前顺序

旧 445c 的 Window(Output) 单步 Provision 返回前没有结算原 `pending_cache`，后继 Output/Private 的 shared namespace 准入可能一直 WouldBlock。551 已补调用，当时只签静态顺序，未签回归执行；历史记录见[创建屏障复核](20261014-ordinary-progress-review.md#2026-10-16-prepared-双-move-与创建屏障复核)。不能把旧反例表述为当前生产代码仍然漏调用或已发生 Guest 失败。

当前 `dispatch_ordinary_creating` 每次调用原 `provision_ordinary_output_one_with` 后，先执行 `settle_ordinary_output_prepare_barrier`，再传播原结果或返回 WouldBlock。settle 只处理相同 Output id。两份原 custody 中的 Prepare 始终保留屏障；Unsent 仅在尚未进入 Closing/PhysicallyClosed 时保留屏障，已进入这两个终态阶段的未发送项无需等待 Prepare。可结算时清的是 namespace Prepare 屏障，恢复原 `SourceNoOwner` tag；Commit/materialize/Close/ACK 状态仍在原 cache owner，不因放行 namespace 消失。exact replay 在新 namespace 门之前处理，没有新 pending 状态或 owner 表。

## 已实际执行的四项机制

以下都是当前已有测试。每项在原完整 Kernel formal 与原完整 Source caller 的 stdout 中各有一个 OK；不是本片新增运行，也不把旧 request 的基底/时间改写为 c316。

| 原测试 | 实际覆盖 |
| --- | --- |
| `one_effect_output_provision_settles_real_namespace_before_output_private_birth_and_cancel_refunds` | Output0 首个 Virtual Prepare unknown；unknown 期间新 Output1 拒绝；同 operation 的 Virtual Prepare 精确重放两次，随后 VirtualCommit→CachePrepare→CacheCommit→Materialize。Output0 完成后 Output1 可完成，继而 Private transaction/materialize/init。每次 Provision 至多一次 HS exchange；原三个 backing cleanup、creator cancel/ACK 后 pool/table/reservation 恢复。 |
| `ordinary_output_one_effect_rechecks_and_replays_original_prepare_commit_and_materialize` | 单步 effect 前后 recheck 拒绝，以及原 Prepare/Commit/materialize 请求重放。没有和新 namespace birth 联跑。 |
| `retained_ordinary_output_unknown_prepare_release_and_acks_keep_original_namespace_and_as_owner` | 原批量 Provision 夹具分别注入 Virtual/Cache Prepare unknown；拒新 Output、旧 Stack 及四种原 namespace admission，拒绝时状态不变。Release/两份 ACK unknown 保留原 owner，取消/终局 ACK 等待原退休，最后回收。 |
| `retained_ordinary_output_preserves_exact_source_no_owner_receipt_through_pending_settle_and_retirement` | 两种 settle/retire 顺序保留同一 SourceNoOwner receipt；三个 identity 漂移负控拒绝；不存在 Source owner 时不伪造 lookup/keeper，原 cancel/ACK 收束。 |

第一项注入的是 `creation0.virtual_reservation.operation_id`，不是第二个 Cache Prepare。unknown 期间直接尝试的是新 Output1，Private 在两个 Output 全完成后才启动。后两项与单步测试是独立夹具，不能拼成“unknown Private”“两个 Prepare 后 unknown Commit/materialize 立即放行新 birth”的动态证据。后者只按原 custody/pending 代码静态核验。

## 同源与原执行结果

本机证据根为 `target/evidence/m1-20261018/ordinary-creating-output-barrier-design-v1/`（D）。`D/existing-execution-map-v1.json` 绑定原请求、回执、完整日志、roster、实际保存的 binary/.d 与四个精确测试行。

复用的原证据来自 `target/evidence/m1-20261018/ordinary-completion-delivery-design-v1/`（C）：

- `C/final-host-matrix-v1/kernel-formal/`：**1583 passed / 0 failed / 5 原 ignored / 0 filtered**，四方法行号分别为 995、990、1037、1032。
- `C/final-source-caller-v1/`：**1609 passed / 0 failed / 5 原 ignored / 0 filtered**，四方法行号分别为 1009、1004、1051、1046；保留原完整1610行 Counter 和新增4项，不改旧 ignored 理由/should-panic/多重度。
- 原冻结为 `C/final-host-matrix-v1/source-freeze.json`，245594B / `b1a344324092ad7047c3dc5a0bb5e753f75a510fd489e37af6ea2747ce166e4b`。当前完整714份输入逐项精等；原源/公开输入前后稳定回执、实际二进制与 .d 均保留。原执行的 request/freeze 基底仍为34d9及当时 WIP，不重写为本片 fresh c316 运行；c316 提交的是同一份代码，本片只补独立需求映射。

这些测试使用原 MemoryControl/Object/creator、resident/pool/handle table 机制和 controlled HS transports。它们直接调用 settle seam，不经过 RV64 current-MM dispatcher，也不是真实 HS FrameLedger、硬件或 Guest 验收。当前生产调用顺序另以源码静态核验；没有用分层机制测试代签完整 creating 父项。

## 完成范围

独立审查确认该已登记有限项的连续窗口、unknown Prepare、SourceNoOwner 和取消/终局 ACK 机制证据已齐。root 只新增本记录并更新 handoff；四份 OpenSpec 账本以新的精确 completion CAS 更新现有条目，上一 CUSTODY grant 不复用。首份文档候选曾漏写 Unsent 的 Closing/PhysicallyClosed 例外，审查后仅纠正文案，原候选与未消费 grant 保留并撤销；不是产品新缺陷。完整文档候选、当前714精等、只读代码/合同、纠正谱系与两 strict/diff/link 校验统一在 `D/final-candidate-v2/index.json`。

本片未运行新测试、producer 或资源门，没有新增 Cargo cache；不借此追加新的 Native/成本/运行结论。原失败、公开产物、binary/.d、两个原 pyc 与人类备份保留；外部 Source/raw/key/private handoff 未读取或 hash。
