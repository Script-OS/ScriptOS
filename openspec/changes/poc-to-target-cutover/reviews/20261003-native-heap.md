# MEM-HEAP-1 / Native heap frontend 逐项审计（2026-10-03）

审计输入 HEAD：`8d9720c58f777a502a45111e071b44496c35af26`。接续匿名内存 operation journal，核对进程内 allocator、Native MM client、bootstrap 驱动及 Package/assembler 实际消费者。本轮只提交审计与 PROPOSED 提案，没有修改实现、权威正文、预算或 C5 apply。

## 1. 结论与范围

本轮覆盖的18项条款中未确认新的实现缺陷。确认两项独立状态修正：[heap README 当前消费者与控制区证据](../../native-heap-consumer-evidence-reconciliation/proposal.md)、[M1/umbrella 当前 phase 与 roster 投影](../../phase-current-evidence-reconciliation/proposal.md)。两项均 PROPOSED、未实施；原 Wait/VM 修复及 Memory Service 当前接线提案保持各自范围。

权威为 [D122](../../../../docs/decisions/D122-native-runtime-heap.md)、[Memory Service §2.19.4](../../../../docs/architecture/system-services/memory-service.md)、[Native ABI10](../../../../docs/interfaces/kernel-abi/native-abi-v10.0.md)。按 [MEM-HEAP-1 的 H2–H6](../plan.md)与 [M1 单 Thread 边界](../../../../docs/roadmap/milestones/m1.md)审计；H5并发、H6完整安全/压力策略及真实回收矩阵仍沿原门推进。

[物理证据索引](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-heap-20261003/native-heap-evidence-inventory.md)保存声明、消费者与输入SHA，不作为测试执行证明。Atlas先project open后scoped查询：`crates` NativeHeap搜索为partial closure；mem的prepare搜索为空、caller为unresolved，memory poll_with缓存返回161而当前物理行是187。关键判断均重查当前源码，不由空查询推出无实现或无caller。

## 2. 任务与规范逐项核对

| 条款 | 当前实现核对与判定 | 证据边界 |
| --- | --- | --- |
| block 与 backing authority 分离 | mem仅保存block/队列/本地commitment观察；NativeHeap经原MM Endpoint请求四类操作。BackingChange不具MM权限，没有HeapHandle、PTE/HPA或第二张物理账。 | mem/client源码及既有host fixtures；原三层journal见前轮审计。 |
| wired控制区与构造 | new_reserved只初始化独立Page控制表，checked arena范围/64KiB对齐/页数/控制区重叠；payload零commit，不触碰未映射地址。Heap自身与controls的外置/Wired由unsafe调用契约和实际消费者布局承担。 | unmapped sentinel与constructor tests；本轮未重跑ELF wired预算或MM Ready硬件门。 |
| Layout与profile | size非零、align≤PAGE；small class同时满足capacity和alignment，page alignment需求落独立large range。requested与padding/capacity分账；不支持layout不开始MM请求。 | mem/API及NativeHeap alignment fixtures；64KiB/64页/size classes为内部profile。 |
| range-first pointer验证 | checked_sub和arena上界先于descriptor/payload读取；随后核committed/quarantine、owner/cookie、slot alignment/live/pending bitmap。foreign/interior/tail/double free拒绝。 | corruption/API tests；不承诺地址重新使用后的通用stale ABA或任意写control防护。 |
| 三list、队列与remote计量 | class-exclusive page保留allocation/local/atomic-remote；publication不直接改owner队列或减账。collect每次最多32项，full候选最多两个；owner收集后减requested/allocated/live。 | 串行&mut Heap fixtures；AtomicU32/CAS存在不等于并发frontend、迁移/退出竞争已验收。 |
| incarnation与large原子预检 | selector绑定base/seed/owner/不回绕epoch/range/action；fresh unsafe incarnation需要新seed。large alloc先核全段旧descriptor/generation，large free先核全部tail；失败不留下半range。 | stale selector、epoch耗尽和坏tail/后页fixtures；cookie不是MAC，H6不可预测seed仍待实现。 |
| Commit前不暴露allocation | prepare_commit不读payload；只有exact外部Committed并finish后才开放页。begin失败时本地abort；未知/close失败不finish。前端一次准备一个慢路径，等待后重试alloc。 | reserved inert、commit rejection、frontend lifecycle fixtures；fake Commit不证明真实映射。 |
| 大对象按需承诺连续run | prepare_allocation_commit在可用/未承诺page mask中选能完成请求的span，仅提交其第一段未承诺run；已有commit不重复收费，后续重试才继续。 | uncommitted middle-run、64页mask、独立large拆分fixtures；不是MM容量或性能承诺。 |
| Decommit全范围预检 | 先检查所有descriptor为空、无remote/pending/live、原队列与commitment一致，再消耗epoch/detach。later-page失败或epoch耗尽不改早页队列/pending。 | backing later-page/remote fixtures；没有H5 owner竞态证明。 |
| Unknown保留quarantine | pending范围不能alloc/free/collect或换class；其它已commit范围可继续使用。committed_bytes保留旧本地观察；未知结果不能退款、Release或复用地址。 | unknown Decommit、range-only quarantine fixtures；实际MM五账仍由三层authority持有。 |
| exact finish与abort | exact selector才能收尾；Decommit finish仅清metadata，保留generation，不读已scrub payload。确切abort恢复原队列；recommit不沿旧link分配。 | wrong-selector/poisoned-payload/repeated-transition fixtures；unsafe finish依赖真实MM结果契约。 |
| 单request stream和高水位 | client接续所有bootstrap/bulk request，begin只能下一ID；pending时拒绝新request，max不回绕。超时后仍同request/descriptor，不能用更高ID猜旧请求失败。 | client exhausted/replay与frontend130轮fixtures；fake registry不代签全journal运行。 |
| timeout、cancel、reap | 每poll至多一个syscall；Wait超时先Cancel旧Invocation，再用新的有限reap deadline等终态/Take/Close，关闭后才重发原request。sequence变化重新检查，Take WouldBlock回Wait。 | 真实TrapCall codec与fake handle生命周期；没有真实时钟或跨进程取消实验。 |
| owned handles与one-shot Take | Start后descriptor关闭成功前保留两个owned handles；TakeResult一次性消费后即进Close，错误不重复Take。Invocation关闭前不交Completed；close失败保留reply和handle，禁止新attempt。 | descriptor/invocation close与malformed fixtures；并未执行kernel HandleTable实际副作用。 |
| uncertain provider与poison | Pending、Unavailable及transport failure不作为rollback；StaleRequest/WrongPhase/NotAuthorized或malformed syscall/reply关闭已知owned handles后冻结原request。只有client交付的确定终态Failed才让heapabort。 | MM原exact journal终态/拒绝路径静态核对与client fixtures；不把所有Failed或取消当absence。 |
| empty Release与本地drain | can_release要求无pending、commitment、live/requested/allocated、队列和残descriptor；客户端关闭Invocation并交付exact Released后才进入Released。remote须先显式有界drain，commitment不能因最后block free消失。 | 基本生命周期/remote/drain fixtures；不代签all-hart/HS scrub、压力purge或D90全矩阵。 |
| OOM非递归与有限driver | mem不依赖alloc；client descriptor/result为固定inline栈数据、单pending。bootstrap最多64poll，超预算保留未知请求；finish只接受进入时的exact pending，zeroed仅初始化已成功allocation的requested范围。 | 11项bootstrap tests与静态无alloc慢路径；本轮没有RV64完整调用深度测量。 |
| 正式消费者与账本口径 | Package使用同一MM-backed GlobalAlloc，catalog保留至D90，验证scratch精确free；assembler接续high-water3，在Ready前free→Decommit exact→Release exact。控制表在BSS，owner/seed为单Thread runtime-local incarnation；确定seed不宣称H6。 | 正式bin静态核对、原C4独立出口与本轮host分层。Stats只是requested/capacity，非MM/HS五账；ordinary consumer未完成。 |

## 3. 当前状态修正与剩余门

`crates/mem/README.md:48–50,68–70,89–92`仍把实际Package consumer/匿名授权/正式Native消费者写成缺失，并沿用NativeHeap1128/AnonymousMemory168的当前host数值。本轮既有测试输出为Page9304、Heap912、NativeHeap1136、AnonymousMemory176。仅立README同步项；原5872-byte RV64 probe为历史证据，本轮不将host大小投影为guest budget。

前置M1输入的无日期`m1.md:65`仍称六根且完整C3未通过；umbrella proposal行18仍写六根/十根阶段摘要。当前[phase游标](../milestones/closed-world-cutover.md)与[plan §2](../plan.md)明确C3七根、C4十一根exit已达，C5设计门未开apply。单独立phase投影项，保留proposal行19和其它带日期历史记录，不改phase owner或阶段验收。

Package保留已空小页供复用，尚未具完整MM pressure/purge策略；H5多Thread/owner exit、H6随机reuse/quarantine/guard和安全seed、单Thread普通进程admission/D90/cross-scope scrub的完整运行门仍未完成。M1只后置H5深并发，不能把OOM非递归、安全与真实回收一并后置。SYSTEM MM bootstrap Wired、RV64 frame和完整硬件回收本轮不重复验收。

## 4. 执行与证据保全

三命令RC均0，共69项既有tests：mem release14unit、heap_baseline3、heap_corruption7、heap_tests15，共39；doc-tests0不计。runtime-native精确选择memory11+heap8，共19/15filtered；SYSTEM bootstrap11/254filtered。物理test声明集合与实际执行名另由[只读核验](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-heap-20261003/verify-evidence.py)独立比对，无新tests、source-string assertions或隔离实现补丁。

mem baseline的两组固定2000-step shadow/payload/non-overlap通过；32页arena本轮OOM0/最大瞬时内部比例0.2708，4页OOM269。时间输出只为host观测，不设阈值，不证明guest性能或系统resident/extent下降。无stderr panic，完整原stdout/stderr保留，不trim末尾空行。

统一`RUST_MIN_STACK=67108864`只影响host测试，不改guest预算。测试前后输入SHA和tracked/index均一致；专属target初始不存在，清理前495504KiB、删除RC0并确认absent，其他缓存与原C4fixture保留。

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-heap-20261003/manifest.json)保存原日志SHA、执行名、规范/实现输入与baseline任务片段。[交付检查](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-heap-20261003/delivery-checks.json)记录OpenSpec strict、链接和精确原始stdout空白排除。本轮没有QEMU、RV64构建、真实trap/copy/PTE/all-hart/scrub运行；原[C4出口](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)是独立既有证据，不代签完整H3/H4、C5、登录、shell或普通`/app`/`/deps`。
