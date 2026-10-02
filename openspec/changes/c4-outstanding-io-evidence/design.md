# C4 outstanding I/O evidence design

## Target invariant

双方 Frozen、active set 为零后，原 provider-death 单 Invocation 事务必须先闭合 provider PTE/resident custody，再移除 BorrowScope，最后发布 terminal。ReturnOnAnyTerminal 恢复原 caller window，随后原 exited-layout 与 whole-AS D130 回收；revoke disposition 则保存原逐页 scrub journal。冲突、错误 invocation/generation 和重放不能第二次返还、擦除或释放。SYSTEM termination facts 与普通 Audit capsules 独立，消费者退出不阻塞最终回收。

## Current implementation evidence

原 lifecycle.reclaim_provider_ipc_step 已串联 IpcAuthority、ObjectAuthority、真实 VM 与 ResidentPageAuthority；production_runtime 只在 exact root TerminationFact、inactive 与完整 Wait freeze 后推进。既有 host fixture 使用真实 typed bulk/PTE/resident 事务，但 Invocation 与 HiveBase backing/scrub receipt 是测试构造，必须保留这一边界。现有 Native 逐根死亡矩阵证明 canonical root final closure，尚未直接保存 outstanding Buffer 的中间状态。

## Verification design

1. 原 host fixture 中核双方 exit 先于 terminal，原 quiescent prepare 的 abort/retry、wrong invocation effect-free、原 terminal 与 layout release；不以 fixture 代签 Native Invocation 或物理擦除。
2. 外部 builder 仅在独立 block-driver source 的 execute 返回后、commit_reply 前插入原 ProcessExitDeclare，限定 Read 或 Flush 且原 status=Success。官方 ELF→双 profile→kernel→签名 raw 门保持，fixture source/profile 在 finally 恢复。
3. 只读硬件断点 observer 在原 exit trap 观察原 Pending Invocation 的 operation/custody metadata，禁止读取 Buffer/secret/业务 payload。Read 工件应保存 exact WriteTransferred/ReturnOnAnyTerminal journal，继续观察原 provider-death transaction 的闭包，最终十一根 completion/双 ack/WFI。Flush 工件应保存 exact Flush Pending 与尚无 ReplyCommit 的终局，并对 Audit issued/consumed/retained 序号完整对账。
4. unknown 的边界是 caller 未取得成功 receipt；故障工件已见设备完成并不宣称真实断电的物理写效果未知。物理 Write/Flush cut 恢复仍由原 raw/COW host corpus 独立证明，不把这次 guest 退出算作断电模型。

## Migration debt

C4 空 Credential recovery 不读持久 secret 对象。最初草案把 Raw→block 窗口误记成 Ordinary；原 shared::system_boot::raw_store_storage_security_classes_match 要求 Buffer、put staging 和 scratch 都是 SystemSecret，Native 观察也读到了该 class。本切片因此覆盖真实 Raw→block secret pending Buffer，另以 Ordinary host fixture 覆盖双方退出的细粒度拒绝/重放；不读取任何 secret 内容。C5 首次凭据认证与普通长期 ReadBorrowed consumer 保持各自前置门。

## 2026-10-03 Exit evidence

[联合出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)已闭合设计中各层级的验证。真实 Waiting PM、最终正常/重启、逐根故障、outstanding Read/Flush、双冻结/Buffer retirement 和完整 Audit 对账通过；先前 pending/失败描述保留当时阶段。外部 observer 对 Rust enum 投影先检查实际 public tag，并显式保存原 preterminal/retired metadata；Block CLI 在缺完整 Audit 对账时于任何运行 effect 前拒绝。Native ABI/source/预算不因工具加固改变。
