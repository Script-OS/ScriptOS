# BOOT-1 / resident 容量与物化事务逐项审计（2026-10-03）

基线 `2905e7d0ccf6cfc042fdf8ad04ce417e8e52c6b0`。本轮承接 [slot/source trust 审计](20261003-boot-trust.md)，检查 resident 的容量、内容提交、PTE 发布、联合回执与回滚 owner。确认一处 **[P1] 内容提交前 backing 清理入口断点**，已立[独立修复项](../../boot-precontent-backing-cleanup/proposal.md)，状态 PROPOSED，未实施。正常 C4 出口证据仍有效；本断点属于失败闭包，不证明所有正常启动失败。

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/boot-resident-20261003/README.md)保留基线输入、原始运行日志、隔离补丁和实际配置。Atlas 先 open 后 scoped 搜索；旧结构索引不保证当前行号，物理源码确认优先，空结果不证明不存在。本轮不覆盖完整 PM/MM StartCommit、DMA、所有 D90/D130/终止语义或 Boot ELF relocation；涉及这些主题只核原入口与 owner 分工，不代签完整长期任务。

## Task / spec 对账

| ID | Task / spec 条款 | 实现、证据与结论 |
|---|---|---|
| R01 | BOOT-1、tasks 2.2/5.6–5.8 与当前窗口 | BOOT-1 仍 ACTIVE；原 tasks/phase exit 对应已归档 C3/C4 输入，不能推出任意失败都覆盖。本轮独立 review 不勾选新修复 tasks，不重开 C4 正常出口，不打开 C5 apply。 |
| R02 | §2.18.5 source borrow 与 begin 前 admission | `boot_runtime.rs:729` 先验证 source/bundle/profile 和预算，再本地 ledger begin；`production_runtime.rs:4580` coordinator 持有 snapshot/transaction，经 bind 后才 commit residents。错误清理保持同一 transaction，成功联合回执后消除 borrow 再 freeze。这里是源码接线，源认证动态证据沿上一轮。 |
| R03 | semantic+transport 共同计真实 ceiling | `boot_materializer.rs:204` 从 actual stream words checked 算字节及向上取整页数，合计 semantic+transport，与长期 resident/global VM leaf ceiling 同时比较；不能把两个 1024 数字当两个 pool。原预算模块两项 host tests 通过。 |
| R04 | final-storage 初始化与单一 owner | `init_from_transaction:1379` 在首写前验证 blueprint capacity，逐字段写最终 MaybeUninit；`ProductionBootGenerationState` gateway/materializer 同门发布，resident 是 kernel incarnation 长期 owner。源码核对不替代正式栈/ELF 门，本轮未改或重验 guest 栈预算。 |
| R05 | 全 root lifecycle barrier | `reserve_root_lifecycle_capacity:1521` canonical 接管 exact Building AS，再 reserve Process/Thread/Permit/Authority/目标初始表及 publication 槽；最后一个 root 才进 CapacityOpen。失败不把前序 owner 零散返 caller。lifecycle exact abort-preflight 失败返 token 测试通过。 |
| R06 | mapping/resident/VM leaf 为真实 capacity | `reserve_root_capacity:1634` 先冻结全部 placement/range/page 转换，再逐 mapping reserve slot，逐 page reserve resident/leaf。leaf 失败立即归还当前 resident，前序 token 留 journal。mapping 槽阻断 ambient mutation、VM attachment 耗尽不建 path 等定向 tests 通过；未执行完整多 root materializer failure corpus。 |
| R07 | 部分预留与唯一恢复权 | journal phase 仅在 exact token 写入后推进；`release_root_lifecycle_capacity:10025` 失败原样退回 launch token，成功才累计 digest/count；全部 launch 槽归还后才释放 AS。early capacity count 不冒充已取得 backing，本轮没有确认新的纯容量算术缺陷。 |
| R08 | object namespace 与 source policy | `prepare_root:1858` 核 signed mapping/placement/context，image slice checked end，ZeroedPrivate/Stack 用 ZeroFill；`commit_root:1974` 完整 preflight 后递增 namespace，逐 root 一个 scope、每 mapping 一个 object。`boot_root.rs:515` 要求 image source_bytes==memory_bytes，不能把未允许的整页 BSS tail 当此实现缺陷。 |
| R09 | Prepared MappingRecord 全批提交 | `prepare_mapping_records:2085` 先生成全集、核 same-AS planned predecessors 的累计 overlap/guard，然后只消费 token 的无失败尾。prepared→live 仅在最后一页；真实 mapping slot 和 record 最后发布两项 lifecycle tests 通过。 |
| R10 | fault views 与 ledger lease 单 owner | `prepare_initial_view_tokens:2165` 核 canonical root/view prefix；prepare 失败逆序 abort staged token。`publish_prepared_pages:2493` 先核 ledger adoption 与全部 fault token，失败返全集，成功在首 attachment/PTE 前移交 lease，materializer token_count 清零。未新增第二 fault registry。 |
| R11 | acquire receipt 先入 journal 再核 authority | `materialize_next_backing:2270` gateway receipt 先入 BackingAcquired，resident preflight 成功才消费 reserved/receipt 进入 Materializing；非法 receipt 仍有 exact abort owner。原 adapter semantic workspace 测试核同一 authenticated physical workspace，非真实 HS 数据面执行。内容尚未开始时 cleanup 断点见 R19。 |
| R12 | exact source copy / zero / sealed evidence | HS `semantic_page_bytes:1255` 独立重核当前 bundle 的 plan/image object digest、mapping kind/page ordinal/range；scratch transport 先校验 digest、scrub scratch 再写 backing。初始化从零页开始，sealed policy 非零 seal epoch。此处物理代码跟踪；HS fixture 声明本轮没有执行，不能声称已测试真实 copy/fence。 |
| R13 | 内容、未发布 VM plan 与 attachment prepare | `prepare_next_page_install:2346` 先 bind exact leaf，失败返 token；gateway Initialize 与 resident content receipt 核 exact page/backing/object/policy，成功才留 live fact 与 install token，mapping progress 最后推进。VM wrong bind/abort、resident exact materializing-abort tests 通过，但这些低层 fixture 不代签原 composite，也未覆盖 R19 的 adapter 入口。 |
| R14 | 全页 prepared barrier 与 PTE V 最后 | `publish_prepared_pages:2493` 先核每页 phase、canonical ordinal、actual mapping count 与 token identity；lease adoption 后不可失败尾依次 resident attachment、VM owner/PTE V、mapping progress、最后 live record。没有再 allocation/lookup-prepare。既有 VM/lifecycle 定向测试通过，不是 guest 全代 atomicity 故障实测。 |
| R15 | seal 全 root barrier | `seal_published_layouts:2874` 对全部 live records 核对，再 prepare 所有 root seal，全部成功后 commit；mapping_set_digest 请求全零，由 lifecycle 重算。MM transport projection、layout generation、startup/pager 来自原 journal。ordinary StartStack 债务已有独立提案，不能据此推断 signed boot plan 同样允许错 kind。 |
| R16 | capacity/root/resident 联合回执 | `commit_resident_receipts:4895` 核 actual root/object/mapping/page/handle/endpoint/device 数；`:7354`/`:7452` canonical hash journal/facts、exact provenance/layout/table/content，并查 page/GPA 重复。ledger `:2726` 先核全集/lease binding，再在独占 borrow 内原子推进至 SourceReleasePending。journal/hash 不是第二 authority；本轮仅代码核对，没有完整 receipt 故障实验。 |
| R17 | release ack 与 Frozen 后才 PM | coordinator success 消除 source borrow后走同一 freeze；错误走 exact local rollback/source closure。HS 联合 terminal source/inventory 的深入核对沿上一轮，不把本轮 host gateway fixture 当 SourceRelease/Frozen 硬件证据。source pending 不能因普通 ack/计数自推 RootsMaterialized。 |
| R18 | 已发布 rollback 的 prepare barrier 与单向 tail | `rollback_published_pages_step:8035` 先全集 mapping removal、页 unmap/release；任一失败 abort 前缀/必要时恢复 seals。commit 清 PTE/fence/leaf 后 release attachment，进入 Detached；之后 scrub/recycle 按逆序 journal/count/digest 推进。live mapping removal fixture 通过；真实 all-hart shootdown 未重跑，完整 D130 分支仍沿原审计/出口。 |
| R19 | **[P1] Materializing 的外部 backing cleanup** | `abort_prepublication:9821` 对 Materializing/VmBoundMaterializing 调 trait scrub_backing；adapter `:1185` 固定 Scrub，`:990` 只接受 ContentLive。真实 Acquire 后或认证 Initialize 拒绝后 record 仍 BackingLive，隔离 trait 观察均得 WrongState、无新增 wire。原正确 AbortAcquire helper 被绕过，production rollback `:4656` 将该错误升为 fatal，无法出 rollback/source closure。独立 PROPOSED 项修正式入口。 |
| R20 | pending/terminal/cross-kind 清理边界 | adapter `:507` 保留 exact PendingUncertain 与同 id；authenticated rejection 不等于成功，fatal/correlation drift quarantine。`:965` release 核 resident generation/backing/identity/operation，terminal replay 本地完成，不再上 wire。15 项既有 gateway tests 通过，包含 partial/uncertain/reply-loss/operation exhaustion；低层 success 不抹除 R19。 |
| R21 | MM 接管后清 shadow、resident 留长驻 owner | `commit_terminal_registry_retirement:6661`/`commit_retire_registry:6692` 要 exact registry/closed import/无 staged view/prepared import，擦除 boot draft/mapping/page/handle/object journal 后 Retired。resident 不随 boot wrapper retirement 重建/清除。仅 owner/入口静态核对，未重新验证整个 MM Candidate/Ready/终止 composite。 |
| R22 | 已有债务与首次用户边界 | VM local-table topology、ordinary StartStack/布局及当前证据同步分别沿既有提案，不混入本项；D131 durable Audit/self-accounting 仍为 C5 首用户门。登录、shell、普通 `/app`/`/deps` 无本轮执行证据，host 物化机制不能授用户执行权。 |

## Finding 的因果链与证据层级

Acquire 成功后，adapter record 为 BackingLive，receipt 被 resident authority 消费为本地 Materializing；原 source transaction 和 reservations 都仍被唯一 coordinator/journal 持有。`reserve_and_materialize_roots` 先取得全代 backing，再开始 Initialize，所以后续 Acquire 失败时，前序页天然尚未 content-live。内容前 VM bind/Initialize 失败同样保留 Materializing/VmBoundMaterializing。该状态需要原 wire AbortAcquire，而现有 cleanup trait 固定 Scrub，在发送前即 WrongState。production coordinator 对这种 rollback error 进入 fatal，不能产出本地 rollback receipt 与 HiveBase source closure。

两项隔离观察真实调用 adapter acquire/request encode/response parse 与 cleanup trait，没有手写修改 phase；观察的是当前错误返回和零新增 wire。它们没有运行完整 BootRootMaterializer/HS backing/guest，整代失败影响来自上述实际 production 调用链静态跟踪。没有证明正常 C4 generation 失败、可由用户触发、非法 PTE 或数据泄漏。观察 tests 通过表示复现现状，修复 tasks 全部未勾选。

## Verification and limits

既有 host 验证：10 条命令、25 项唯一 tests，通过25、失败0、ignored0；15 项 gateway、2 项预算及8项 lifecycle/resident/VM。精确名称/声明、argv、UTC/RC、stdout/stderr 与 source SHA 保存在证据目录，不把零匹配计通过。三次隔离实验中，默认配置观察通过2项；正式features首次因overlay缺machine源码include在编译阶段RC=101、零test执行，补原源码链接后相同命令通过2项（正式features与既有验证一致）。原日志均保留，不同配置重跑同名两项不增加唯一 test 数。

本轮没有修改主线 Rust、authority 正文、wire、roster/信任根、签名链，没有读取外部密钥或构建新 raw/ELF，没有 QEMU、cross 或硬件验收。原 C4 fixture 与其它缓存保留；仅清理确认本轮拥有的专属 Cargo target 和隔离源码副本。原始失败/首次配置日志保持字节原样，最终数量、配置纠正和清理见[证据摘要](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/boot-resident-20261003/README.md)。这里只交付逐项审计与修复提案，整个 OS 审计继续。
