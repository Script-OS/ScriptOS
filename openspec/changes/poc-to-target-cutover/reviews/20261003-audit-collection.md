# 2026-10-03 Audit collection 逐项审计

源码基线 `9b1eb136b3f1d4d9649c22f7fe44d3c75535e64f`。按 AUDIT-1、tasks 2.6/2.7/2.8/5.8、D131、audit-record v1.1 与 Native v10.0 继承的 v9.1 AuditStream 条款核对25项。**未确认新的 Audit 实现缺陷；确认 record 文档无日期的当前接线/证据说明过期**。后续 change [`audit-record-current-evidence-reconciliation`](../../audit-record-current-evidence-reconciliation/proposal.md) 已完成文档同步：保留 v5 codec 历史边界，引用当前 v10.0/v9.1 与既有验收；未改 ABI 布局、代码或历史任务记录，验证和状态分层见该项[证据记录](../../audit-record-current-evidence-reconciliation/evidence.md)。

32条既有 host 命令实际通过42项，0失败/0忽略：codec 11、initial-handle/spool contract 1、wire 1、typed trap helper 1、Invocation arena/source 23、ledger 4、capability 1。初始 inventory 的48项声明中另6项是既有 Wait/uaccess overlap，本轮未运行、不累计。Audit bin 的 host `main` 为空且没有测试，不当作 collector 验证。未改 Rust、测试、ABI、预算、锁文件、权威正文或原 task 勾选；未运行 signer、QEMU 或普通应用。专属 Cargo 缓存934548KiB已清理。

| ID | task/spec 不变量 | 实现证据与限制 |
|---|---|---|
| A01 | 最小 collection 与 AUDIT-1 全职责分开 | tasks 2.6/2.7/2.8 已有切片验收；AUDIT-1 全覆盖仍有后续任务。Invocation Terminal collection 不等于全部 capability/package/namespace/device/workspace 动作、持久 hash-chain/redaction 或普通应用审计。 |
| A02 | 当前规格入口必须与实际 ABI/接线一致 | **确认文档问题。** `audit-record-v1.1.md:4` 无日期地称 handle/Drain/Wait 未激活，`:77` 把生产 Drain 证明全部指向后续2.7。Native v10.0 已继承 v9.1 typed stream，实际 dispatcher 和原验收均存在。仅立状态/证据同步项，不重写有日期的 v5 codec 历史或字段规范。 |
| A03 | 每项固定656-byte显式LE，不使用Rust布局 | `audit_record.rs:102/166` encoder/decoder exact revision/length/kind、reserved/presence/tag；11项独立字节与负例通过。先验证再写输出，失败不改输出；不是只由同一encoder回喂decoder。 |
| A04 | 四个sealed身份与publication事实一致 | `InvocationAuditRecord::validate` 复用56-byte ReceivedCallerIdentity，校验provider重复package/workspace数组；kernel `to_wire_record:292` 拒绝非Process源，不能由记录反向铸造authority。合法opaque ObjectRef/CallId身份不等于可调用RawHandle。 |
| A05 | canonical结构不能擅自缩窄合法domain | OperationId=0、opaque全零digest、零revocation words、received ticks=0均按已有domain/presence规则解释；未知transport tag拒绝，provider status保留完整u32，跨clock epoch时间不强行排序。对应codec负例/合法边界通过。 |
| A06 | 投影/编码不能消费source | `to_wire_record`只读准备好的Terminal快照，完整保留origin/sender/charge/provider、delegation、operation、reservation与时间。Start/Send投影及错Process拒绝的arena测试通过；decode成功不是真实性或授权证明。 |
| A07 | 唯一初始handle合同与Ready范围固定 | shared固定ProcessSelf/Clock/AuditStream三项，stream slot2/kind33仅Drain与Wait；Ready digest绑定容量/字节/handle。initial contract测试与typed-call/wire helper通过，后两者只验证编码/返回解析，没有执行真实trap。 |
| A08 | 累计容量由真实private spool证明 | `system_boot.rs:125` 固定2048×656=1343488 bytes，等于328×4096；没有不足一条的尾部。Audit linker的NOLOAD RW spool、零data/bss及page alignment断言提供布局输入；本轮未链接新的实际ELF。 |
| A09 | 有真实BootWired空间才可mint | `boot_materializer.rs:3623`要求exact Audit intent、无资源/RootSource，并找到唯一328页AnonymousZeroFill RW/NX Private resident事实后，在`:3670` mint。已保留源码边界；该文件没有直接Audit专属host测试，不能以其它materialization测试冒称此门执行。 |
| A10 | activation在首次Invocation及Runnable前 | `boot_start.rs:3896/3958`将prepared Audit activation放进原StartCommit尾段；arena exact generation/root/role/Process/lifecycle/AS/initial snapshot及pristine状态先检，commit安装唯一source/admission。该路径的Audit profile没有Device，不由通用代码的后续Device分支推断实际同slot竞争。 |
| A11 | 用户消费来自当前live authority | `resolve_formal_audit_authority:10840`重绑定实际当前root、active generation receipt、live表与初始publication provenance，要求唯一occupied handle、exact StartFact、grant rights/deadline/revocation。arena generation/activation/retirement与generic meta/transfer拒绝测试通过；production current硬件绑定本轮静态核对。 |
| A12 | Audit死亡撤销用户观察，内部source保留 | `release_active_audit_stream:1175`退休用户observation，source/admission保留至本代重启；不允许同代换consumer重置。保留source使其余D90终局可继续发布；不是死亡后继续允许原用户Drain。generation-scoped activation/release测试通过。 |
| A13 | 累计额度与并发capsule是两种上界 | next event sequence持有全代准入计数，capacity2048与64个并发capsule分开。成功create后abort、Drain、Close与slot复用均不退款；同代exact重入不重置，额度/代际变更拒绝。相关arena测试通过，符合D131明确的有限启动代规则。 |
| A14 | create失败不得留下半副作用 | `create_with_audit_failure:1921`在delegation/Invocation/capsule/charge/WaitSource分配效果前验证admission；所有预检完成，最后fallible WaitSource创建成功后才提交charge/event/capsule。未绑定、安装失败、WaitSource不足及真实create拒绝测试通过。 |
| A15 | 仅真实capacity+1产生容量首因 | `preflight_audit_admission:1671`要求已安装且source/readiness一致，只有exact cap+1输出typed AuditCapacityFailure；source坏、未绑定、sequence非法或并发capsule满不伪造该首因。same-trap临时输出清理/重验对应arena负例通过，不由通用AuditUnavailable事后猜因。 |
| A16 | 审计capsule先预留，Terminal不覆盖 | 创建阶段预留capsule；Invocation对象回收不删未交付Terminal，64项满载拒绝新create。capsule reservation/reclaim与满槽测试通过。Drain释放并发slot而非累计额度，两者不能混成可无限循环的spool。 |
| A17 | Drain选择当前最早Terminal，允许Active洞 | `prepare_terminal_audit_drain_into:2202`只选择当前Terminal中的最小event sequence，Reserved/Dispatched洞不阻塞。事件序号是创建顺序，不能假设交付严格全局递增；未来durable prefix checkpoint须处理未终局洞。现有hole/empty/prepare无effect测试通过，不新增第二队列。 |
| A18 | 成功copyout后才释放capsule/最后level | prepare快照含exact record、source sequence/level及other-Terminal；revalidate拒绝slot复用或最后性漂移。`dispatch_formal_audit_drain:10892`编码并复核后调用copy，成功才commit。arena stale/lastness/slot reuse测试通过；内部`take_terminal_audit`不是正式copyout路径。 |
| A19 | typed 656-byte uaccess是局部例外 | production只接受Drain/Receive/inline2/attachment0/零deadline/INVALID descriptor/bytes656，typed Write permit还须exact current Process/Thread/AS/lifecycle/SATP。拒绝和partial-copy错误不消费source，目标部分字节不算交付。本轮没有直接执行RV64 copyout/fault；已有uaccess报告与原guest验收分层引用。通用480-byte说明问题归既有独立项目。 |
| A20 | Readable是level，边与Terminal共同提交 | 首Terminal只发布一次edge；多个Terminal保持level，最后成功Drain exact清level、不增sequence。source installation、first/last与prepare后新Terminal的测试通过。可读边数受累计2048约束，既有Wait MAX-terminal问题不能无条件视为此profile中的实际缺陷。 |
| A21 | Wait复用现有WaitCore及当前执行事实 | `preflight_formal_audit_wait`只接受WaitOne/exact Readable与有限BootMonotonic deadline；prepare检查AS switch/scheduler target，commit重绑live authority再进入现有object Wait。旧Wait/uaccess的6个overlap声明本轮不运行、不当作AuditDrain执行证据。 |
| A22 | collector保存成功交付，满spool不越界 | `audit_main:33`先验EntryContract并ReadyCollecting，checked end≤spool，只有exact656 success才推进offset；WouldBlock进入Wait，deadline/epoch拒绝重取Clock，其它错误退出。spool满时停止Drain并等待；2048个已交付记录已用完本代准入，无正常第2049项可被静默覆盖。bin静态核对不是host空main测试。 |
| A23 | kernel-local Drain/Wait不生成递归Invocation | formal AuditStream分派直接消费既有Terminal/source，无普通跨服务Invocation来审计Drain。此结论只覆盖当前collection；未来Audit→RawStore等持久投递如何审计自身动作仍由C5 durable/self-accounting设计门持有。 |
| A24 | 容量Unhealthy与D90独立预留共同闭合 | `formal_handle_audit_capacity_failure:8526`先重验当前/arena/ledger/future-wake批次，复用StartScratch提交AuditCapacity首因和未启动permit Terminal/wakes，随后失败回复AuditUnavailable。ledger4项host测试通过，later Root不覆盖首因。D90预留root槽不从ordinary capsule或spool借容量；当前record只编码InvocationTerminal，root事实durable导出仍待C5。 |
| A25 | 原C4证据、C5设计和本轮验证分层 | 原C4验收有五轮真实故障的issued=drained⊎retained与十一根D90/D130闭包；本轮仅引用原记录，没有重跑或重新校验冻结ELF/盘。C5 apply未开，正常工作区本地Audit设计不是当前SYSTEM stream已经多实例化，更不证明登录、shell、普通 `/app`/`/deps`运行。 |

本轮[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/audit-collection-20261003/README.md)保留48项声明、42项实际选择与类别、32条argv/RC/原始输出、pre/post输入SHA、专属cache清理记录、编号源码切片和只读复核器。测试输入保持基线；共享README/plan仅追加本轮入口，提交以HEAD加本轮操作生成候选，保留并行M1设计。

[原C4出口](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)按其原任务口径组合host满载/预留/无覆盖与真实故障conservation，不要求全部host负例与每个guest故障作笛卡尔积。本轮不新增这种门，也不把历史故障/partial-copy或当前host结果扩张为硬件掉电、持久sink或普通应用完成。D131与boot-audit-design中明确标日期的六根/codec阶段历史保持原样。
