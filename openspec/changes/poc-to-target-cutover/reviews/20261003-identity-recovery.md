# Identity 创建历史与只读恢复逐项审计（2026-10-03）

审计输入 HEAD：`0694fc2cfc95a65788c031801b1a4e7c557d3f28`。按 IDENTITY-1 的 C4 边界、task 5.4/5.5 和已实现的 §141–156/§310 合同核对24项。未确认新的实现缺陷；恢复协议的 descriptor/Ready/窗口数值与当前证据说明存在确定冲突，另立[限定文档同步项](../../identity-recovery-contract-reconciliation/proposal.md)，状态 PROPOSED，未实施。

## Scope and evidence

权威来自 [D117–D120](../../../../docs/decisions/D117-identity-and-credentials.md)、[身份服务 §2.25](../../../../docs/architecture/system-services/identity-and-credentials.md)、[只读恢复接口](../../../../docs/interfaces/service-protocols/identity-recovery-v1.0.md)、[UserRecord](../../../../docs/interfaces/storage-formats/identity-user-record-v1.0.md)、[创建日志](../../../../docs/interfaces/storage-formats/identity-creation-journal-v1.0.md)和[初始 membership](../../../../docs/interfaces/storage-formats/identity-membership-v1.0.md)。本轮只审已存在的 C4 recovery/control-plane，不扩大到 Credential/KDF、首用户创建、当前账户修改、认证会话或 admission 的实现审计。

源码、声明行与 SHA 索引见[库存](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/identity-recovery-20261003/identity-recovery-evidence-inventory.md)。Atlas 本轮命中旧结构缓存（例如 recovery 内部函数仍显示旧行16），故行号逐项以当前文件核对；没有用其局部空结果证明全仓无消费者。测试声明、源码接线、本轮 host 执行和原 C4 guest 证据分别保留。

## Clause review

| ID | task/spec 条款 | 实现与本轮判定 |
| --- | --- | --- |
| I01 | 原 UserId、名字与历史来源分域 | UserRecord 复用非零 u64 UserId、56-byte Receive origin 和32-byte creation token；名字不是当前身份或 bearer。LoginName 按原 UTF-8 字节比较，固定 v1 control/separator 规则，不随 Unicode property table 漂移；符合 codec 边界。 |
| I02 | UserRecord 唯一有界编码、错误不写 output | `identity_user_record.rs:53/106` 核136-byte header、exact total、456-byte上限、tag/reserved、UTF-8与长度；Some 空 display 拒绝。encoder 完整预检后只写有效前缀，余部不改；所有截断/编码原子性 corpus 通过。 |
| I03 | 相邻修订不回绕，Tombstoned 终态 | `check_successor` 固定原 UserId/created_by/token、revision checked加一，覆盖四态矩阵。它不建立当前 Head 或 mutation authority；当前 v1 创建历史只接 revision1/Active，不能由此宣称 rename/disable 已运行。 |
| I04 | 创建 journal phase/kind/ordinal 精确 | 176-byte SOSICJ01、Prepare奇数/terminal偶数、唯一 genesis Bootstrap Prepare/ID1、checked terminal空间、Credential tuple仅 Created非零均重验。ID1只是 allocator起点，不是默认登录用户。 |
| I05 | 相邻链接与预留烧号 | `identity_creation.rs:165` 核原 raw hash、store、checked ordinal；terminal保持Prepare的完整候选引用，下一Prepare须在旧terminal UserId高水位上checked加一。Aborted不归还ID，数量耗尽不回绕；原Head key/raw ID使用不同域。 |
| I06 | Head 是唯一 visibility，不接受孤立 Created | `check_history` 要求独立store/Head、完整genesis→tail及预算，None只能配空entries。durable test 从domain2实际Ref/claimed对象观察；1项测试的16个该CAS中断快照只得到Prepare或同一Created，RecoverOpen保持结果，孤立Created不发布用户。这是 host盘语义，不是可信首用户运行。 |
| I07 | 持久重试 namespace 不由进程槽决定 | 每个Prepare按 Bootstrap 或 Managed(UserId)+token 检查此前Prepare；Aborted之后不能复用token，process/workspace incarnation变化不重建namespace。不同Managed User可拥有各自相同token；当前许可另验。 |
| I08 | 完整历史核名字、真实creator与bootstrap资格 | 只由早前Created占名字，Aborted候选名可重用；Managed creator须在此前Created出现，不能靠小数字、Prepare或自引用。更早Created即永久关闭Bootstrap，即使最新记录是Managed Aborted；相邻checker不能代替完整遍历。 |
| I09 | Credential版本与初始membership不是摘要授权 | HistoryEntry限长解析原bytes并核hash；membership须同新User、epoch1/Prepared、原origin/token完全一致，零引用仅配None。完整历史拒绝两个用户共用同 CredentialId/Generation。当前Credential来源、exact workspace/rights/permit仍不由这组内在检查认证。 |
| I10 | 有界获取不截断，失败撤销旧恢复 | `RecoveredHistory::recover` 先 invalidate，从捕获Head经read_object逆序取得原bytes，最后反转并完整重验；local budget与64取小。Head ordinal超预算只读journal即拒绝，64事件通过、65拒绝；任一短/超长/缺失/错绑定/Head读取失败后不可查询旧Head。 |
| I11 | Native raw只读同一sealed domain/session | `identity_raw.rs:55` 先核独占页，DescribeSession与ReadRef原body/inline相互绑定；ReadRef NotFound才表示Head缺席，object NotFound为错误。每个对象必须完整长度、原raw hash及同store/history绑定；没有全局扫描或跨domain读取fallback。raw实际Receive按本代caller/operation映射domain2三项读取。 |
| I12 | owner页不能由provider-local观察代签 | Native raw调用复用原boot_invocation：snapshot→Start→close descriptor→原Invocation terminal/take→close。超时只cancel并收割同一Invocation，late success不作为恢复事实；close失败和Unknown不读取owner页。host脚本及原MM页安全前提分开。 |
| I13 | 当前caller policy不认证任意落盘投影 | CallerPolicy只从自身ProcessSelf及唯一machine role表构造；拒绝零/别名/自身角色。每次授权核well-formed、direct origin=sender、BootRoot/BootServiceSet、本代boot/issuer和SYSTEM workspace；Credential两项、assembler仅Describe。结构合法的伪造ProcessSlot/EndpointEpoch仍不能替代真实Receive边界。 |
| I14 | Request形状与原attachment固定 | 两项Own/Start需reply、revision1、0inline、恰1或5descriptor words、一个Buffer，拒绝delegate/非直接来源、zero event、offset overflow及尾部。Borrow RW attachment与Ordinary WriteTransferred bulk分别核验；ceiling1而非无界授予。 |
| I15 | Reply/body重绑独立store与requested event | Reply先核transport/delivery、无attachment、精确Success长度或无body错误；Observation重验header/total、原HistoryEntry/hash、requested event、独立expected store，以及event/Head sequence等价关系和Created计数界限。body不是可离线转交的账户来源证明。 |
| I16 | 授权先于历史，缺席先于mapped output | 公开查询入口先authorize，再重验完整immutable history；NotFound只查该完整Head中的event。失败/未授权不写output，错误历史不转换成NotFound。运行adapter在本地数组编码，再决定是否触及mapped Buffer；不是把不可信window当历史存储。 |
| I17 | Success当前window核验后紧接有界copy | `identity_runtime.rs:155` Success才DescribeLocalWindow；typed observation拒绝零/未对齐/端点溢出，provider要求RW并checked范围。该trap后只有local copy和ReplyCommit，没有跨trap保留provider指针；NotFound/错误不读写mapping，晚取消按原terminal收尾。host测试不认证真实页表/CSR。 |
| I18 | MM只在明确Pending上重试 | acquisition绑定初始MM endpoint、同request ID/profile/原deadline；每次先take并close，close失败停止。仅显式Pending yield后重试；timeout/未知completion不重发，成功必须exact linker GVA/1页，错owner/window/provider状态拒绝。 |
| I19 | 真正Identity Entry恢复后才Ready | bin核Entry/argv0/NoEnvironment/absent provisioning，读取ProcessSelf并核自己的role，再获MM页、完成Head恢复、Ready和wait/Receive。恢复失败经原ReadyFailed/D90，Ready后失败走ExitDeclare；没有default用户、密码、User admission或login分支。此条静态复核Entry，本轮未重跑C4。 |
| I20 | root工件/profile来源单一 | producer重验独立ELF/plan/context/provenance/initial-table，exact五handle、Ordinary NOLOAD raw页、C4 MM版本和raw profile，构造metadata与PackageRevision分域。3项synthetic ELF artifact测试通过；第4项需formal ELF的测试ignored，本轮无真实ELF输入或RV64构建证明。 |
| I21 | actual消费者保持只读恢复边界 | assembler client只Describe并对独立expected_store重绑，原prepare_inputs消费摘要；Credential恢复core对每个event核独立store并固定同一Head/sequence/count。这里只读核对两端源码；assembler client/Credential专项未包含于本轮76项，不冒充执行。原C4 guest只证明空库104B consumer与重启，不代签非空账户历史。 |
| I22 | 定量协议不能继续要求旧ceiling/domain/窗口 | **[P2] 确认文档冲突**：协议:71为ceiling0，源码:155/测试:207/InvocationPolicy为1；协议:191 Ready域v1，shared:631为v2；协议:161–166旧ticks与现行:612–616不同。沿既有§310/§422/§438同步，不改实现、budget或wire revision；归独立PROPOSED项。 |
| I23 | 当前证据不与历史切片混写 | **[P3] 确认当前说明过期**：协议开头/结尾仍把Native/MM/Entry/Ready、十一根与5.1列为未接线；架构§2.25的Identity证据段仍称完整创建history/actual Endpoint待接。原最终C4出口已有有限证据。只同步明确当前段，保留历史checkpoint与真实C5剩余门；归同一限定文档项。 |
| I24 | 完整IDENTITY-1与普通用户仍待原门 | Parsed Active、Created数量、空库Ready及初始Prepared membership不签发session/admission。trusted seat、enrollment/KDF、当前账户与membership修改/撤销、exact LaunchAuthority、登录到shell及`/app`/`/deps`仍须C5；已有request deadline等号债务沿[既有项目](../../request-deadline-boundary-integrity/proposal.md)，本轮不重复立项。 |

## Findings and remaining runtime

两类文档问题由同一[合同与证据同步项](../../identity-recovery-contract-reconciliation/proposal.md)处理，只拟修改恢复协议和架构正文的 Identity 当前段。创建日志/UserRecord中“仍须当前创建权限、外部Credential来源、账户变更恢复”的要求继续有效；不能因为只读服务已运行而全部删除。原C4最终新盘/重启、根死亡与预算/Audit对账见[出口复核](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)，本轮没有重演或更新该签名链。

## Validation and preservation

[实际测试清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/identity-recovery-20261003/test-summary.json)共12命令、76个唯一既有host tests全部通过：shared6个完整targets共42；system-services两项integration共17、两个lib互斥filter共13；packaging durable1及artifact3。formal ELF case明确为1 ignored，不计passed或本轮硬件证据。durable目标采用PID+纳秒唯一temporary path并读取后移除；对应Head CAS原stderr报告16个快照，没有将其它Credential64快照混入。

原stdout/stderr、准确argv/env/UTC/RC、测试声明与读取范围、输入Git HEAD/SHA及清理记录见[证据清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/identity-recovery-20261003/manifest.json)和[验证脚本](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/identity-recovery-20261003/verify-evidence.py)。ignored行含Cargo原因后缀，原runner的行尾regex漏匹配；元数据更正记录保留原误说明和SHA，最终计数/名称从原stdout及source属性独立核对，无重跑或改写日志。既有unused/dead-code warnings保留，未见panic或构建失败。

专属target初始不存在，清理前660876KiB，已删除并核验不存在。没有新测试、Rust/权威正文/fixture/签名密钥/镜像/QEMU/cross/worktree改动；原C4 fixture worktree保留。C5仍为唯一设计门、apply未开，本轮不推进任务状态。
