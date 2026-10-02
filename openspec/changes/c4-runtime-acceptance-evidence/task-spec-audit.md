# C4 task / spec 逐项审计（2026-10-02）

> 历史记录：保留初始审计与各日期执行输入。2026-10-03 修复后的当前结论、最终链与出口见 [post-repair-acceptance.md](post-repair-acceptance.md)。

基线为 `939306ef`。按 umbrella tasks 5.1–5.9 的条款拆开核对；完成记录是待核实的声明，不能替代规范或原始观测。本文件只记录审计，不改变原任务勾选、phase exit 或实现。

证据分三层：源码实际路径与规范相符；host 测试运行同一公共核心/adapter；最终 signed generation 的直接运行观测。host 持久块模型、scripted IPC 和真实 guest 各有范围，不能互相冒名。上一轮 host 测试的结果与限制见 [review.md](review.md#validation)。

## 5.1：合同、catalog 与唯一 provisioning 来源

依据：tasks:473；C4 implementation design 的十一根拓扑、catalog 与离线输入；Startup ABI、BootstrapPackageCatalog、四服务协议。

| 条款 | 实现与测试落点 | 审计结论 |
| --- | --- | --- |
| 四服务 Entry/Ready、operations、rights、initial handles | `shared/src/system_boot.rs:594` Identity、`:636` Credential、`:1077` Package、`:1301` assembler；`shared/tests/{identity,credential,package,assembler}_boot.rs` 独立编码并核 digest/handles/rights | 各服务使用对应 Entry、5/5/5/6 个句柄和精确操作集。Native Entry 先核启动输入再调用 Clock/MM/Ready；没有 opaque 配置或伪授权 handle。源码/host 符合。 |
| bulk、queue、deadline 和持久记录边界 | 同一合同表绑定页面数、operation/deadline/CPU 上限；`startup_abi.rs:14` 固定 64 KiB StartupData；Package/assembler 携带 typed selector，catalog 正文本身经 raw 读取 | selector 与大 catalog 没有混入同一启动配置区。完成记录将最终 ×100000 窗口归到 §410 有误：§410 是 ×10，最终授权及源码注释指向 §422。归状态同步 change，不据此改常量。 |
| canonical catalog wire 与共享 codec | `shared/src/bootstrap_catalog.rs:163` 解析 exact length/count/order/forest；`:359` 拒绝 corpus；`packaging/tests/bootstrap_catalog.rs:250` 导入负例 | 无堆借用 parser 限制 `MAX_BYTES=154532`、action/node 数和规范顺序；截断、错 commitment/source 与畸形输入拒绝。源码/host 符合。 |
| expected commitment / trust 的独立来源 | `packaging/src/{package_root,assembler_root}.rs` 接收独立 binding；`c4_profile.rs:60` 从工件投影再与原 manifest/provisioning 复验；`package_runtime.rs` 读取 StartupData trust roster | 磁盘对象不能自报 expected 或信任根。Package 当前 trust 的 epoch/roster 取自启动 selector，不取 record 中的历史 policy。源码/host 符合。 |
| 工件 → manifest → kernel 无环 | `build-c3-profile-source.rs:28` 从十一 ELF 生成 profile；`verify-formal-abi.sh:422` 重生后逐字节比较 checked profile；`c3_generation.rs:214` 联合四工件与 kernel plan | 一个完整 profile 决定当前 runtime 路由。`assemble_c4_boot_bundle` 自身不签发，raw-image CLI 后续调用 `write_machine_raw_image` 签发，函数职责边界没有确定矛盾。 |
| 原 raw objects/claims/索引离线 provision 与恢复 | `packaging/src/bootstrap_provision.rs`；`packaging/tests/bootstrap_catalog.rs:377` 使用实际文件恢复和消费 | 没有 RAM published 表代替索引；离线 provision 不制造 Promote caller/token 或服务 journal。host 直接覆盖，guest 证据另归 5.7。 |

**结论：** 本项未发现新的确定实现偏差。文档交叉引用需校正；不能以本项 host 成功替代 5.7 集成验收。

## 5.2：四 domain、MM/bulk 与失败闭包

依据：tasks:496；C4 design 的 raw 取号、secret 中转、D90/D130 条件；raw-store-service、memory-service 与 bulk 合同。

| 条款 | 实现与测试落点 | 审计结论 |
| --- | --- | --- |
| 四独占 domain 和 put staging | `system_boot.rs:408` domain/role 配对，`:500` 操作子集及 staging；`bin/raw-store.rs` Receive 后按当前 caller/operation/domain 授权 | Package/Identity/Credential/assembler 对应 1/2/3/4，不由 role 算 domain；assembler 不含 ReleaseObject。静态合同与 provider 使用同一规则。 |
| 新根的实际 MM 窗口来源 | `{package,identity,credential,assembler}_runtime.rs` 获取并核 exact GVA/length；`bootstrap_heap.rs` 驱动 `runtime-native::AnonymousMemory` | typed handles 来自 initial table，窗口不靠固定地址猜权限。Package 保留 2 MiB heap arena；assembler scratch 用 heap，Ready 前 decommit/release。 |
| actual anchor checked 加一 / exact replay | `assembler_raw.rs:149` DescribeSession + Head 复核，`:315` checked_add；`bin/raw-store.rs:1073` commit admission/replay；原 stream/public verifier | 不把 journal ordinal 当 raw operation ID。已知 durable replay 与 Fresh/Stale 分开；终端丢失不能换号猜结果。源码路径符合，guest 的逐操作证据仍需整理。 |
| unknown write fail-stop | `assembler_raw.rs:245` 只有已知 canonical Write 拒绝才 Abort；transport/custody 错误立即返回；Native `fail_prepare` 走 ReadyFailed；raw `write_runtime_page` / `flush_runtime_block` 将未知效果归 Fatal | 没有看到效果未知后继续写下一块/下一事务的路径。QueueExhausted 是保留 exact deadline 的明确 backpressure，不等同写效果未知。 |
| 容量不足不截断 | MM/heap、history 完整上限和 stream 边界有 host 负例；`shared/src/raw_store_service.rs:3868` 的新例只测 `total_bytes > MAX_OBJECT_BYTES` | **验收仍缺已用 raw 持久容量耗尽的直接例。** 单对象协议上限、history 上限、MM/bulk 上限和实际持久空间不足是不同边界。§442 没有关闭 §440 自认的这一缺口。见 E1。 |
| D130 长作用域 ordinary ReadBorrowed consumer 门 | C4 design:213–219；现有各 raw/catalog/Identity IPC 窗口采用 `WriteTransferred/ReturnOnAnyTerminal` | 目前没有新增普通包 immutable page 的长期跨地址空间借用。D130 剩余 owner/RetainedShared 门尚未触发，保留后续首 consumer 前置门；不能用“都是 BootRoot”作为豁免理由，关键是实际 custody 与寿命。 |
| secret class 不降级及 bulk/D90 | Credential raw 窗口 Secret、Identity 窗口 Ordinary；raw/block staging、DMA、stack 分类；`credential_runtime_tests` 与 class downgrade 负例 | adapter 成功/失败与拥有权门有 host 直接覆盖。真实根死亡、stale Buffer、并发退出的最终 generation 资源闭包仍归 5.8，不能笼统写已完整验收。 |

**结论：** 已核路径没有新的确定写入/权限缺陷；容量负例和实际死亡闭包不足，原任务的完整完成判定需复验。

## 5.3：Package 原始事实、current trust 与 journal

依据：tasks:509；PackageRecord、PackagePublicationJournal；publication design:103–121，特别是“journal 显示成功但索引/闭包缺失或不符，恢复失败”。

| 条款 | 实现与测试落点 | 审计结论 |
| --- | --- | --- |
| 从 actual claims、原始 record/object/proof 验证 | `bin/package.rs:191` journal recover，`:218` catalog binding，`:250` winner verification；`package_raw.rs:342` 分页读完整对象并核 raw ID，`:458` 遍历 winner 的全部 mappings | catalog 中每个 revision 的 winner 都由独立 Ref 得到，再读完整 record、index/fragment 和 provenance，缺页/错 hash 不作为 absence。源码/host 符合这一选中集合。 |
| current trust 来自 independent selector | `package_raw.rs:482` 解 epoch/roster，`:551` 验完整 mappings，`:605` AttestationWalk，`:631` 共用 Native profile checker | 旧 policy 不是信任根；roster 增补可保留原有效证据，key 撤销/epoch 变化拒绝当前 admission。坏 signature、错误 profile、错 revision 的 adapter 测试实际执行这些路径。 |
| first-published-wins / Ref sequence | `package_recovery.rs:143` 核全部历史 Published/Existing 的 exact winner 与 publication sequence；`package_catalog.rs:53` 原 revision Ref 绑定 | 没有用 journal phase 或 RAM 索引制造发布事实。host durable publication corpus 覆盖 CAS 成功后 reply-loss 与不同候选 Existing，属于原 raw 块模型，不是 Native 服务实施 Promote 的证明。 |
| 全 journal 恢复与成功记录闭包 | `package_recovery.rs:59` 明确将 contents/claims 留给 adapter；`package_raw.rs:76` 只读 journal bytes/Refs；后续 verifier 的输入是 `VerifiedCatalog::publications()` | **F4/P2：已由实际 recover → bind → verify 组合复现确认，catalog 外的历史成功 revision 不进入完整闭包检查。** C4 features 下单一 proof 通过；严格脚本没有提供 A root/children，B 完整校验仍成功。这不是 metadata 核心单独成功的错误，见独立 [修复立项](../c4-package-history-closure/proposal.md)。 |
| exact catalog commitment / revisions 的服务结果 | `package_catalog.rs:94` 编码 receipt；`package_runtime.rs` 当前来源授权后读已绑定 catalog；Native 在完整 winner 验证后 Ready/Receive | receipt 没有 user/admission/LaunchAuthority。核对 current generation/role/SYSTEM workspace，先授权再接触 Buffer。源码/host 符合。 |
| 缺页、坏内容、撤销、reply-loss 与容量 corpus | `package_raw_tests.rs:1668,1705,1822,1944,1954,2195`；`package_recovery_tests.rs:243`；`packaging/tests/package_publication_durable.rs:343` | 真实共用 verifier 与 adapter 有直接 host 负例，但现有 winner tests 针对 catalog 内节点，metadata history tests 不要求候选内容，二者分开运行会遗漏上述组合。 |

**结论：** catalog 内完整内容/current-trust 检查有源码与 host 支持；全历史成功闭包存在确定的 adapter 组合遗漏，需修复，不宣布本项整体已满足。

## 5.4：Identity / Credential 分离恢复

依据：tasks:577；UserRecord、IdentityMembership、IdentityCreationJournal、CredentialRecord、CredentialEnrollmentJournal、两服务协议。

| 条款 | 实现与测试落点 | 审计结论 |
| --- | --- | --- |
| 分根、分 domain、严格 schema/hash/history | `identity_recovery.rs:90` 读完整 creation/user/membership 后共用 `creation::check_history`；`credential_recovery.rs:107` 读 journal/credential 后共用 enrollment checker | C4 没有复制对方 authority 或合并数据库。完整链、token/name/never-reuse、不可变 record 等由既有规范 checker 处理；超过完整 prefix 容量拒绝，不截断。 |
| Credential 的 Identity 关联必须来自 actual recovered Head | `credential_recovery.rs:164` DescribeRecovery 保存 `(head,sequence,created_users)`，`:209` 每个 ResolveCreation 都比较同一 triple，再构建原 HistoryEntry | orphan event 或每次不同 Head 不能拼成成功恢复。`identity_store_event_and_snapshot_must_match_every_reply`、wrong hash/length 负例执行同一 checker。 |
| 空库无默认 user/password/membership | Identity empty Head 的 summary 为零；Credential empty Head 仍查询 Identity 后返回零历史；Native roots 无 enrollment/user mutation 操作 | 原服务源码没有默认用户写入者，host empty/occupied library 用例直接验证观察行为。最终 guest 对“无用户”的直接观测仍归 5.7，源码推导不冒称观测。 |
| 恢复不签发 auth/admission | Identity reply 是 recovery/creation 原始事实；当前 caller policy 只允许同代 Credential/assembler，assembler 只能 DescribeRecovery；Credential 无 verify/login 服务循环 | 能力与返回值保持当前授权和历史事实分离。没有 UserId/LaunchAuthority 生成入口。未发现确定绕过。 |
| control Ready 与 CryptoReady 分开 | `bin/credential.rs:96` 恢复后提交 recovery Ready；CryptoReady 是 Entropy core 状态，非 Credential Ready digest | C4 不实施新 enrollment、salt/KDF/可信登录；它们是 C5 明确范围，不作为遗漏要求加实现。 |
| Secret 暂存、失败清零与 custody | Credential history 尾部逆向填充，不复制 live secret 来 reverse；`invalidate`/Drop zeroize；runtime 两页独立分级且 terminal/close 后才读 | `every_source_failure_erases_old_and_partially_written_secret_state`、`failed_terminal_never_reads_or_scrubs_unknown_raw_owner` 等直接覆盖。转移 owner 未返回时不本地擦页，后续 D90 负责闭包。 |

**结论：** 本项已核源码/host 条款未发现新的确定偏差。C5 认证/KDF 和真实死亡闭包没有被这些测试代签。

## 5.5：assembler 的准备输入与 domain 4

依据：tasks:616；BootstrapPreparationRecord、catalog receipt 与 Identity recovery 协议。

| 条款 | 实现与测试落点 | 审计结论 |
| --- | --- | --- |
| 同代已授权 Package / Identity 来源 | `assembler_prepare.rs:68` 顺序为 Identity Describe → raw Head recover → Package Describe/Range；两 provider 的 CallerPolicy 检查 generation/role/current sender | 初始 handles/operations 和 StartAfter 来自同一 profile；不是从 receipt 反向制造权限。contract 与 host 旧代/错 caller 负例相符。 |
| exact commitment/revision 与坏来源拒绝 | `assembler_catalog.rs` 重新绑定独立 CatalogBinding；`assembler_prepare.rs:148` 比 action/node count 和每个 forest revision | Unavailable 不是空库，错 store/source/commitment/receipt 在写前停止。`catalog_unavailable_or_mismatched_receipt_cannot_reach_persistence` 直接断言没有持久写。 |
| 默认唯一 normal 准备输入 | 共用 `bootstrap_preparation::encode_in_place`，record 的 `normal_workspace_count=1`；正文为原 canonical catalog | 持久化的是声明/依赖输入，没有用户 workspace 激活或新的平行 registry。 |
| 旧 Head 恢复、当前内容幂等与原 CAS | `assembler_raw.rs:63` 读完整旧 record；`:149` 重观 Head 必须等于恢复值，内容相同则复用；不同内容先 ObjectPut 再 exact Head CAS | matching Head 仍先做本代 Package/Identity 查询。`matching_head_reuses_without_object_put`、`newly_present_head_cannot_replace_the_verified_absence` 及 durable cut corpus 覆盖。 |
| unknown effect、取消与资源寿命 | `assembler_raw.rs:245` 中 terminal rejection/transport unknown 分开；`bin/assembler.rs:157` prepare 返回后依次 free/decommit/release，再提交 Ready | 没有让 preparation payload borrow 穿过 heap release。当前函数栈存储的接口描述已过期，修文档即可；不需为此重构 heap。 |
| 无 user Head / fake UserId / LaunchAuthority | record codec、provider operations 与 prepare 返回值只带 raw object ID/Ref sequence；Identity 仅 Describe | `occupied_library_is_observed_without_resolve_or_user_creation` 直接检查无 Resolve/创建；LaunchAuthority 没有专名断言，但当前产物和调用链没有其构造面，不凭测试名缺失推定代码错误。 |

**结论：** 已核源码/host 条款未发现新的确定偏差。双启动时真实消费/Head 幂等的最终链证据另归 5.7。

## 5.6：exact 十一根工件与正式门

依据：tasks:632；C4 topology、runtime memory admission、原完整 ELF/call-depth 门。

| 条款 | 实现与测试落点 | 审计结论 |
| --- | --- | --- |
| 11 roots / 46 objects / 12 StartAfter | `system_boot.rs:242,341,381` 精确布局；`c4_profile.rs:691` 对实际 assembled bundle 每根/每边/每对象断言 | 44 个 root 对象加 kernel 44/45；四新根被完整工件验证。源码/host 符合。 |
| grants/handles/domains/staging/catalog/trust 一次对账 | `c4_profile.rs:1279` 核 17 clients/7 providers 的配对和精确合同；checked profile 与实际原始 StartupData/manifest 复验 | 当前 runtime 由整代 profile 准入，host 保留旧 corpus 本身不构成 runtime C3/C4 兼容分支。 |
| resident、boot slots、Audit spool、真实栈及余量 | Audit spool 固定 328 页；runtime Thread/idle 512 KiB；Native root 128 KiB；formal kernel boot stack 64 KiB 是另一栈域；正式门测 ELF 页数/完整调用图 | 不把 host 64 MiB 测试栈当 target 栈证明。已有 ELF/签名记录有材料；未在本轮重新跑完整 target 门。 |
| source-bound sort 递归证明、host/cross/ELF/debt/raw 门 | `verify-formal-abi.sh:217,2559` 调用 sort 工具；当前源码 fingerprints 与五项轻测试通过 | **F1/P1：工具仍未 tracked，clean checkout 无法执行已提交正式门。** 必须先补交付并在干净检出验证，不能仅采用当前目录成功。 |
| 成功以后才声明整代可运行 | 原 §439 正式门日志存在，guest census 另属 5.7 | 不能由“ABI gate RC=0 + Ready 入口 11 次”得出最终运行出口已闭合。 |

**结论：** 精确工件/布局有支持；正式门可复现性被 F1 阻断，最终 runtime 判定被 F2 阻断。

## 5.7：同一 signed input 的正常验收

依据：tasks:665；C4 design:244–245；testing 指南关于实际实现与证据边界。

| 要求 | 现存证据 | 缺口 / 判定 |
| --- | --- | --- |
| PM-first / exact 十一根真实 Ready | `final-raw-59/census59.gdb` 在 Ready dispatcher 入口计 11，日志只打印计数 | **F2/P1：第 11 次尚未提交就退出。** 未核 exact root/generation 集合、返回 success；PM-first/root 身份靠 roster 推断。需提交后观察。 |
| CryptoReady | §437 文字声明；现存 census 未采样 Entropy state/Random observation | Entropy 源码在 initial core 建立后先 Ready，后续 serve 才可能达到 CryptoReady（`bin/entropy.rs:304,317,830`），所以十一 Ready 本身也推不出 CryptoReady。需同链直接观测。 |
| 离线 Open / 首次 runtime RecoverOpen / 同盘重启分别记录 | 离线 provision code + §437 的 Run A/B 声明；§437 明确将首次 runtime RecoverOpen 记为架构推断 | raw Ready 可以约束恢复前置，但不是所要求的逐状态直接记录；旧输入 §271 的直测不能代替本项同一 signed input。 |
| catalog 被 assembler 实际消费 | 代码 Ready 前确实必经 prepare，§437 声称 Stage Recover→Catalog→Persist | 当前保存的 census 没采样这些事件，且最后根提交未证实。不能将阶段文字和另一轮计数合成同一成功链。 |
| 空库无用户 / 唯一 normal 准备输入 | 源码无默认写入者、host 空库例、§437 盘哈希变化 | 无写入者的推断有价值，但要求消费者证据。盘 hash 变化只能说明写入，不能证明 exact Head/record/sequence 或 no-user fact。 |
| Run A/B 镜像、ELF/profile、盘及日志可独立复核 | §437 列 `ed9de68d→83fd7ca1→97b598fb`；现存 abi-gate-1002 为后续不同链实验 | 本地保存材料未包含这组 A/B 原始日志/脚本；需保持不同轮身份，不拼接。原文声明暂不能独立复核。 |

**结论：** 未达到可复核的完整正常验收，尚未证明 runtime 实际失败。修复观察，再同链重跑。

## 5.8：真实服务 / 外部 harness 故障矩阵

依据：tasks:774；C4 design:246–248；D90/D130/D131；按实际故障阶段证明相应结果，不要求每个 host 负例重复跑 guest，但实际整代死亡闭包必须覆盖真实 roots。

| 要求 | 已核证据的实际范围 | 判定 |
| --- | --- | --- |
| 坏 package / signature / catalog | Package adapter 真走缺页/hash/signature/profile；boot-slot host 真测 UnknownSigningKey/SignatureMismatch/BundleDigestMismatch；catalog host 真测 wire/binding/import | host 直接覆盖保留。§441 guest “badsig”翻的是 `SOSSLOT1` 槽头，不是签名负例；guest 三实验未注入坏 catalog。不能误标故障类型或范围。 |
| 跨 domain / 旧代 caller / Buffer 拒绝 | shared/kernel/provider 合同与实际 service adapter 的授权/长度/alias/terminal 测试 | host 核心证据有效；最终 generation 的 stale Buffer 与并发退出联合闭包不能仅由通用测试名承诺。 |
| partial content / cancellation / first-winner / reply-loss | 原 raw stream、Package durable corpus、Native reader/assembler invocation cleanup 测试 | 正确区分持久块模型和 scripted IPC。保存 host 覆盖，不伪称全为最终 guest 注入。 |
| 容量不足 | §442 引用 `begin_object_put_over_capacity_fails_closed_without_truncation` | **E1/P2：只测单对象尺寸上限，不测已用 raw 持久容量不足。** 必须补直接 commit/admission 负例及不截断/不继续业务证据。 |
| 每个实际持久点恢复 | Package journal、Identity/Credential、domain-4 preparation 原 raw Write/Flush cut 模型 | 有直接 host 模型覆盖；当前 Run A/B 留存不足，三次 guest corruption 不替代全部事务前缀。必须列清逐事务/阶段覆盖，未覆盖项不得计数掩盖。 |
| Package/Identity/Credential/assembler 逐根死亡和 PM 丢失 → D90/D130 | §441 引用的 `semantic_three_root_bundle`/`THREE_ROOT_POLICY` fixtures；旧链 Package/Entropy/raw 失败历史 | 三根 synthetic fixture 和旧链失败不是当前四新根逐项死亡矩阵；PM-loss cleanup unstarted roots 不证明当前 started children 的最终回收。缺 exact generation/root/resource release 证据。 |
| Audit 失败/终止预留，无覆盖/full-drop | audit capsule reservation/full-terminal host 机制断言；spool 静态预算 | 机制测试有效，但未与四新根死亡/PM-loss 的最终 Audit receipt 和 resource closure 串联。不能由 reserve 测试推出当前 guest 无丢失。 |
| unknown write 停止业务 | raw writer Fatal、assembler错误→ReadyFailed 的源码路径，host transport cleanup | 源码符合；故障矩阵必须记录失败发生于哪个实际写/Flush 与最后终端结果，不能用“未知 operation 拒绝”测试代替“写效果未知”。 |

**结论：** 大量 host 故障覆盖确实存在；完整任务的勾选仍超出保存证据，E1 和四根/PM/Audit 组合矩阵应补齐。

## 5.9：出口复核、authority 与后续窗口

依据：tasks:777；plan §2、phase cursor §15.2.1、project/changes 索引及 testing 指南。

| 条款 | 已核事实 | 判定 |
| --- | --- | --- |
| 成功/失败证据联合出口 | F1 正式门交付、F2 Ready 判定及 E1 矩阵缺口尚在 | 原全勾选不能直接视为 C4 exit。顺序应是修证据/必要语义缺陷，复验，再同步状态。 |
| 当前 authority docs 一致 | plan/phase/project 仍 C3/C4 未闭合；tasks 却 5.x 全完成；接口当前实现段仍写无 heap/函数栈 | **F3/P2：确定状态冲突。** 同步当前事实并保留历史；不要先批量改为 EXIT REACHED。 |
| 临时接线及替代 executable source | raw-image build 从 host fixture provision 原 raw objects；Package Native 完整 verifier 从 raw 原 bytes 重查 | host authoring fixture 不是 SYSTEM executable 的 fallback。`assemble_c4_boot_bundle` 与签名 CLI 的职责不同，不因命名旧 C3 就认定兼容实现。 |
| architecture debt 不混入本轮 | 上一轮 architecture-debt gate 通过；H5/H6、C5 Audit/self-accounting、首长期 ReadBorrowed、真实身份与默认 POC 整体 cutover 各有后置边界 | 保留既有门，不增加服务专用回收层、debug capability、平行 registry 或本轮 C5 实现。 |
| C5 projection / 不宣称长期 VERIFIED | 当前权威需依赖复验结论 | 待复验后投影；本次 review 和 proposed changes 不授权 C5 apply，也不完成 M1/C7。 |

## 本次增量与立项边界

- F1、F2、F3 延用前次三个 proposed changes，尚未实施。
- E1 补入 [验收证据 change](proposal.md)，单独列“实际已用容量不足”负例，不能再以尺寸/history/MM 上限代签。
- 最终窗口记录 §410/§422 引用错误补入 [状态同步 change](../c4-phase-state-reconciliation/proposal.md)。
- F4 的临时组合复现已完成：无 feature 与实际 C4 feature 两次均通过，后者 `1 passed; 0 failed; 256 filtered out`。新增独立 [c4-package-history-closure](../c4-package-history-closure/proposal.md)，与验收 harness 分开；小型 proof 源码/log 已归档，临时 workspace/编译产物已清理。

本次没有修改生产代码、现有测试、machine profile 或权威状态。没有重签镜像或再次运行整代 QEMU；不能据审计结果替代实际 apply 后的正式门。
