# 2026-10-03 IPC 生命周期逐项审计

源码基线 `21247d932d5d9a0593e3f8080c51aebb207aef2f`。按 plan 的 IPC-1、AUTH-1/LIFE-1 接缝、IPC 正文 §2.16.3/5/6/8/13 与既有 C3/C4 tasks 核对28项。**本轮未确认新的实现缺陷；确认的无日期当前状态漂移，与既有 Capability 文档问题同因，扩展原提案，尚未修改权威正文或实现。** 本轮53条 exact host 命令各实际选择并通过1项测试，0 failed/ignored；52项 kernel 机制测试与1项 production_runtime MM op1 host fixture 分开计数。

正式 Receive 使用整批有界事务；旧 generic helper 的逐项弹队或 Blocking 投影不能代替其证据。Reply、Cancel、deadline、Wait 和 Close 各自承担不同的状态转换：观察结束不自动取消 operation，operation 终局也不等于结果 handle 已交付。这里只核对当前受限正式路由与机制，完整 D70、普通应用、跨 workspace/SMP 和 C5/M1 仍按原门推进。

| ID | task/spec 不变量 | 实现证据与限制 |
|---|---|---|
| I01 | IPC-1 长期任务与当前切片分开 | plan 的 IPC-1 仍 ACTIVE，已有带日期 Start/Receive/Reply 和 C4 checkpoint 不等于全部后置验收。tasks 2.2–2.4 与5.x的既有完成证据按原限定读取；本轮不改原勾选，C5生产apply仍未开。工作副本文档的捕获SHA单独记录。 |
| I02 | legacy PID message 不成为正式 authority | `ipc.rs` 的旧Message/固定进程通信与 `ipc_core.rs` 的 typed arenas 是不同路径。正式入口来自 `formal_runtime` 与 `production_runtime`，不能用旧 helper 成功或源码中存在同名函数证明 Native trap 已执行。 |
| I03 | 操作政策来自当前代且请求固定 | `BootGenerationLedger::authorize/authorize_recorded:8515–8549` 先取得 active runtime generation，再读取该代已安装政策。IPC准备时固定 canonical request、sealed caller、endpoint route和授权结果，后续重验当前表/对象，不重新信任用户可变descriptor。已安装的受限操作集合不是完整通用registry/D70验收。 |
| I04 | 同进程调用只有一份可变表 | `prepare_invoke_start_live_into:1291` 区分 SameProcess 与 Distinct；同Process只用caller表，跨Process要求不同slot，同slot错generation拒绝。不能为同进程构造两份可变HandleTable投影，fixtures范围也不证明所有正式自调用已开放。 |
| I05 | 拒绝准入与队列背压无可见半状态 | Start先核验政策、预算、对象/handle容量及Endpoint FIFO；满队列返回资源/背压错误，不丢请求。`denied_policy_does_not_allocate_invocation_or_touch_queue` 与 `send_queue_full_is_backpressure_and_does_not_drop` 已运行；generic Send机制通过不代表正式 bounded Receive 已支持Send。 |
| I06 | Start发布前失败可完整撤销 | Start的未发布Invocation、附件reservation、queue引用、WaitSource与审计占用受 CreatedCallerAbort 管理；outer失败不读取半初始化aggregate。`commit_prepared_invoke_start_in_place:1485` 重验后才进入附件/FIFO/audit/caller handle机械尾段；bulk先完成lifecycle/MM门。该正式准备路径本轮静态核对，不把相邻未选测试计入53项。 |
| I07 | Endpoint publication与queue引用生命周期分开 | `EndpointAuthority` 的 Unpublished→Published→Closing→Dead单向；Closing保存回收journal/FIFO引用，即使最后provider handle已Close也不能提前释放pending调用。endpoint的最后handle关闭、canonical关闭顺序及queue exhaustion测试已运行。 |
| I08 | 正式Receive只选择固定容量FIFO前缀 | `preflight_receive_prefix:1217` 检查exact provider/epoch，queue声明容量超过PREFIX直接拒绝，不截短容量。`production_runtime:9027` 调用 `<MAX_HANDLES_PER_PROCESS,4,6>` 的bounded准备。当前支持有Reply、depth0、零附件或受限单Buffer请求；generic Send/多附件/delegation机制不扩大为正式支持。 |
| I09 | Receive准备与abort不产生可见效应 | `prepare_bounded_receive_into:3097` 预检Reply arena/provider handle容量、附件交付和canonical envelope，保存原token；`:3394` abort无需撤销可见状态。准备/abort和sink失败等既有host场景已运行，容量前置为静态核对，实际VU用户页copyout本轮未执行。 |
| I10 | 前缀到期与readiness联合发布 | ordinary零附件到期项按FIFO预备terminal，已terminal项先核对request scope/loan已闭合再计划queue引用释放。联合事件顺序为terminal FIFO→至多一次Audit可读边→最终Endpoint level；当前6事件容量不能用历史4/5/32数值代替。多到期、WaitMany一次唤醒和Audit drift回滚测试已运行。 |
| I11 | bulk终局先完成原MM资源闭包 | 遇到bulk到期/交付拒绝，头项返回NeedsBulkTerminal；前面已有ordinary前缀时先提交该前缀。正式外层先完成mapping/custody terminal，再发布终局；已完成bulk头仍留队，下次Receive清理。不会在第一个effect后重做prepare或提前复用资源。三项bounded bulk prepare/classification/continue场景已运行。 |
| I12 | 整批重验发生在第一个提交effect前 | `revalidate_bounded_receive:3405` 核对exact表、capability/revocation、endpoint route/FIFO、terminal cause、Audit/source和附件preview；`:3656` 重验完成后提交joint readiness与状态尾段。批内共用charge/parent局部递减在预备整体证明后机械完成，不能逐项弹队再把后续错误当成原子失败。 |
| I13 | copyout先无效化revision，最后发布 | `formal_provider_receive_path:7596` 为exact当前Process/Thread/地址空间准备Write permit；commit前写revision0/body，所有可恢复错误abort并清scratch。IPC/wake提交后以同一permit最后写revision，失败为不变量fatal。`:7848` revision发布先于返回/可能地址空间切换；host sink failure/revision-last场景通过，不代签硬件trap执行。 |
| I14 | wake与调度消费原准备结果 | 正式Receive外层预备future wake，commit结果必须与其一致；准备抢占后提交wake，但source回复/copyout仍在原地址空间完成。current frame、Thread/Process、SATP、表snapshot与BootGeneration受重验，scratch在返回前Empty。仅静态路径核对，实际抢占证据继续引用既有调度报告。 |
| I15 | Reply一次性作用于对象而非raw handle | `reply.rs:113/141/169` 的Available→Consumed共享给Duplicate handles；consume只释放held Invocation ref一次，最后raw handle Close再收对象。当前provider/endpoint epoch和Reply grant必须匹配。roundtrip、重复Reply和forged context拒绝测试已运行。 |
| I16 | Reply结果附件失败不留下提前终局 | `prepare_reply_attempt_into:4331` 先准备result Move/Delegate保留和terminal。caller容量失败发生在terminal之前；deadline/既有terminal获胜时撤销未发布result Move，撤销后再捕获表snapshot。preterminal释放request Borrow scope/完成bulk外层清理，才提交terminal和Reply consumption；相关满表、Move恢复、snapshot drift场景已运行。 |
| I17 | Reply在deadline当刻败给到期，provider status独立 | Invocation的operation deadline使用 `now >= deadline`；epoch mismatch同样进入确定失败终局。before deadline的provider非零status仍是Reply cause，transport success与provider status分别记录。三个Invocation cause/deadline测试已运行，未改观察grant的等号语义。 |
| I18 | Cancel与Reply/到期只产生一个终局 | `prepare_cancel_attempt_into:4720` 使用原operation deadline；期限前为Cancelled，到期/之后为Deadline。revalidate当前观察grant与完整terminal proof，cleanup先于联合发布；formal Cancel复用原scratch/bulk门。Cancel/deadline/provider-death竞争测试通过，本轮没有新的实际Cancel trap运行证据。 |
| I19 | Wait结束与handle Close不取消operation | WaitCancel、wait timeout、D90 freeze只结束等待/观察，pending Invocation继续由provider/原operation期限推进。最后观察handle Close不读使用授权deadline；未终局的queue/Reply/operation引用继续持有对象。相关WaitCancel/timeout、last handle与blocking freeze机制测试已运行。 |
| I20 | Result观察与TakeResult交付分层 | `invocation_result:4869` 可重复读不可变terminal fact；TakeResult在`:4887/5030/5129` 准备一次性交付，失败delivery status与原transport/provider status分开。授权撤销导致交付失败时释放reservations并consume一次，不改原终局。result Move/DelegateExact与revoked delivery测试已运行；File/Directory fixture不证明production VFS。 |
| I21 | 最后观察者放弃结果也必须精确回收 | `prepare_invocation_close:5197`/`:5286` 仅在当前表最后observer且result Available时准备abandon；release返回handles/consume后Close。caller早已Close时，成功Reply不会留下无人可领取的result。相关abandon测试通过；不能据单owner表证明跨Process observation转移的完整合同。 |
| I22 | provider死亡先关闭入口，再有界终局化 | begin_provider_death一次预检exact provider Endpoint集合，按canonical source顺序Closing/销毁readiness；不能晚发现Registering再留下半关闭。每项Invocation清理与terminal由原lifecycle/bulk门推进；generic provider_died的bulk Unsupported预检和正式split路径分开。关闭顺序、失败无效应及非bulk queue drain测试已运行。 |
| I23 | D90只接受原authority的资源闭包receipt | `finish_provider_death:5796` 要求没有Pending provider Invocation、open Endpoint、bulk projection或未闭合request scope，全部Closing FIFO预检后才机械释放queue refs并铸造 IpcReclaimReceipt。`lifecycle::record_ipc_reclaim_receipt:18886` 将exact provider绑定到Reclaiming中的exit operation，不接受raw enum/boolean。本轮静态核对及相关host回收机制通过，真实C4五份receipt等运行证据仅引用原D90审计。 |
| I24 | 单hart authority gate不代替SMP合同 | 当前formal trap独占与exact表/epoch/permit重验构成当前路径的提交门。该结论不填T5多hart close/invoke/move/revoke/D90竞争验收，也不新增第二套authority或多核快路径。 |
| I25 | Blocking/Send机制与formal支持集分开 | generic InvokeBlocking/ReceiveBlocking测试可证明同一WaitCore与typed result机制，却没有执行VU fused blocking调度。正式受限服务走Start/Receive/Reply及显式Wait/TakeResult；Send混队测试与old receive helper不作为formal bounded prefix支持证据。 |
| I26 | terminal只发布一次，审计额度按原profile处理 | Invocation准备保留不可变terminal/audit fact，联合发布先证明source与审计容量，再释放operation资源；source sequence只按本次事件推进，结果record可在对象回收后保全。既有D131累计额度abort/Drain不退款与未来D136 durable退款分属不同profile，本轮不改预算/协议，也不把未来容量策略报告为当前实现缺陷。 |
| I27 | 声明清单与实际运行严格分开 | inventory共72项唯一声明，执行53项唯一测试，其余19项为重叠、source assertion或helper声明，未运行。每条exact命令的binary、选择数、pass行、RC与原始stdout/stderr SHA保存；host fixture没有运行HS/VU、QEMU、signer或普通应用。所有被锁定的源码/Cargo输入运行前后SHA与HEAD稳定。 |
| I28 | 当前证据同步不重写目标架构 | IPC工作正文459–472行仍无日期地写composite arena、当前代immutable policy、provider-death receipt和正式typed接入缺失。真实受限路由已存在；完整delegation/provenance仍未由此证明。扩展[Capability当前证据同步](../../capability-current-evidence-reconciliation/proposal.md)的拟修正段落，proposal/design/tasks保持PROPOSED，3项实施task仍未勾选。 |

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/ipc-lifecycle-20261003/README.md)包含输入SHA、物理源码切片、72项声明清单、53项exact选择/命令/运行记录，以及106份字节保真的原始stdout/stderr压缩归档。静态条款与测试覆盖逐项分层；scoped Atlas未完成/过期的查询没有被用作“整仓不存在”的证据。

本轮未添加测试或修改Rust、ABI、锁文件、预算、权威正文及原task勾选。专属Cargo缓存实测755,004KiB，清理RC0并确认路径不存在；只清理本轮拥有的缓存。OpenSpec strict及本地链接检查只验证审计与提案。普通登录、shell、应用以及`/app`/`/deps`的运行闭包仍沿既有C5项目继续。
