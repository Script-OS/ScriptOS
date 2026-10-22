# A3 准入预留复审：物理余量与 Audit 创建序窗口

## 已核实的边界

`DescribePhysicalHeadroom` 返回当前 RawStore anchor 后仍可分配的数据页字节数。它不预约页，也不包含随后其他调用的写入。当前 Audit 只在 99 条闭合前缀时 seal；写一个批次依次走 BeginObjectPut、WriteObjectChunk、CommitObjectPut、CompareExchangeRef，再 exact Ack。Commit 和 CAS 分属两个独立 Raw generation，不能用一次查询的余量当作两个 generation 的原子承诺。

对当前 63 MiB normal 区，99 条记录的批次长 `192 + 99 × 656 = 65,136` 字节，Raw object record 最多占 17 个页。一个 ObjectPut 新对象代的 write set 为 receipt、record、object tree、ref/claim tree、allocation tree 与新 segment header，另有一个 transaction 页；CAS 代的 write set 为 receipt、ref tree、allocation tree 与 segment header，另有一个 transaction 页。当前 63 个 segment 的 allocation tree 为 2 leaf + 1 root。以源码固定的每种 COW tree 最多 17 authored pages、每代最多跨一个 segment 为上界，ObjectPut 最多 73 页，CAS 最多 39 页，合计 **112 页 / 458,752 字节**。这是只覆盖这两个写入代的保守上界，不是完整 Audit 批次的全链预留；它也不能替代当代 plan 的实际 `write_set_page_count()`。现有 Runtime 在第一笔设备 Write 前用该精确页数预检 nested Block invocation 尝试预算，但未向 Audit 暴露一个可原子预约整条写链的物理页凭证。

另一个独立边界是 kernel 的 2048 条创建序窗口。`InvocationArena::create_with_audit_failure` 对每个 Start 先占一个 Audit 序号；序号最早的 Pending 调用未终结前，后续 Terminal 无法让 `SealPrefix` 越过它。当前 Package query 与单 Raw 请求各允许最多 2048 次 Raw+Block Start；这只是各自用户态局部累计预算，kernel 在准入父调用时没有收到后续 Start 的预约量。满窗的 `AuditCapacityFailure` 当前直接将整代置 Unhealthy，ACK 也不唤醒或重试被拒绝的 Start。因而仅以 caller role 划分普通/维护，或只在普通 Start 前读一次物理余量，均不能证明已准入调用有终结空间：RawStore 对普通与 Audit 请求都以同一 BootRoot 身份调用 Block。

2026-10-22 接线复核：Package/Assembler→Raw 与 RawStore→Block 已使用现有 `OwnGuard`。IPC 在 Start 前通过 Reply USE 和 live parent Invocation 核 exact Pending、已Receive的provider身份及 child deadline，提供可验证的工作因果事实；但这仍是 Own Start，`create_with_audit_failure` 收到的 delegation parent 为 `None`，子调用的 `CallContext.delegation.parent_call` 仍为空。后续预约必须单独把这个已验证的 guard 事实交给唯一 Audit 窗口 owner，并在父终结而已启动子调用仍在途时保留后者的额度；不能按 Delegated ancestry 或 caller role 推断。Package 的新记录解析后完整映射成本门能在映射读取前拒绝超 2048 的输入，但父 Package Start 已经发生，不能代签 kernel 的准入预留。

同日复核 99-record `persist` 的完整成功路径：`DescribeSession`、两次 `ReadRef`、`BeginObjectPut`、一次 64 KiB `WriteObjectChunk`、`CommitObjectPut`、`CompareExchangeRef` 共七个逻辑 Raw 请求。每次父 Raw Start 最多四次，共 28；两次 Ref 读合计最多 64 个嵌套 Block Start，Begin 最多 32；Commit 与 CAS 使用当前保守局部上限 980/424。因此一次孤立批次为 **1,528** 个 Start。按当前 63-segment allocation tree 的 3 页而非支持上限 26 页计算，Commit/CAS 为 888/332，批次为 **1,344**；支持上限 1,023 segments 仍为 1,528。完整既有 Head 恢复再接一批持久化的静态局部上限为 2,260，超过 2,048；按实际容量收紧读取与 allocation tree 后，63/1,023 segments 分别为 1,692/1,876，但这仍只是没有其他 Pending 工作时的算术。一个已准入普通 Raw `CommitObjectPut` 的现有局部父子上限为 981；即使采用当前容量较紧的 889，和 1,344 的 Audit 批次同时全额预约也超过 2,048。不能把两个峰值直接相加后提高窗口；需要在已认证的因果链上控制准入或执行顺序，并证明早期 Pending 能终结，维护链能等到可持久化的闭合前缀。

## 下一实现门

### 父调用准入前的成本缺口

2026-10-22 对实际调用入口逐项复核后，局部计数与可供全局准入预约的成本须分开。下表的 Start 数包含已接收的父调用；Audit 批次则从其七次 Raw 逻辑调用开始计数。四次尝试界和 Raw 内 Block 页上限均来自当前运行 profile，不是观测均值。

| 工作 | 当前有限上界 | 上界最早确定的位置 | 父 Start 前可供内核预约？ |
|---|---:|---|---|
| Package content query 的 Raw＋Block | 2048；完整 mapping 需求超过此数即拒绝 | 父 Package Start、winner record 解析之后；每次 Raw 调用仍按实际对象结算 | 否 |
| RawStore 单请求的父 Raw＋nested Block | 2048；已挂载 63-segment profile 下 ReadRef 33、ReadObjectRange 325、Begin 33、Commit 889、CAS 333 | 父 Raw Start 后，收到请求并读到已认证 mount/operation 时 | 否 |
| SYSTEM Audit 的 99-record persist | 当前 63-segment 上界 1344；支持 1023-segment 上界 1528 | Seal 前已选中 batch、按七次 Raw 调用及其 Block 路径合成 | 不适用单一父 Start；目前无整批预约 |
| Audit Head recovery＋一批 persist | 当前 63/1023-segment 的收紧上界 1692/1876；静态未收紧界 2260 | 原 Audit 恢复与批次流程内 | 否；2260 已大于整个创建序窗口 |
| Assembler preparation | 尚无同一父调用下所有未来 Raw＋Block 的合计界 | 每个阶段独立计算 | 否 |

`InvocationArena::create_with_work_guard` 在核实 exact live OwnGuard、caller、provider 和 child deadline 后，只按 `outstanding < capacity` 准入并分配一个 Audit 序号；它继承 `work_root_role`，没有从父调用转移未来 Start 额度。Package→Raw、RawStore→Block 的 OwnGuard 已使因果链可验证，但不能把局部 2048 计数追溯成父 Start 前的预约。父调用即使先终结，已启动子调用仍可能 Pending；预约不能在父终结时把这些子调用的终结空间退还。

因此全局门至少须维持 `已占用但未 Ack 的序号 + 所有已准入链剩余可创建 Start + 维护及终止保留 ≤ 2048`。每个子 Start 只能消费已归属的额度，失败若确证未创建 Invocation 才可退款；已启动子调用的余额及其审计记录须活到自身终局。若一个父调用的可信上界只能在 Start 后通过完整认证获得，就必须在任何业务效果前取得后续额度，且无法取得时能在原父调用内有界、无效果地终结。仅接受调用方自报较小值会使它在已发生业务效果后耗尽额度；仅按 BootRoot role 分类又不能区分同一 RawStore 对普通业务和 Audit 的 Block 后继。

当前 63-segment 的普通 Raw Commit 上界 889 与 Audit persist 上界 1344 相加为 2233，尚未计窗口已有序号。这是两条已准入链**不能同时按最坏值全额预约**的算术反例，不表示实际每次都执行至该上界。实现必须规定二者的 admission/执行次序或收紧经认证的请求成本，并让已准入链在高水位时完成；不能靠调大窗口、事后单次余量查询或在 Block 层把两条链错分为不同 caller role。对支持 profile 还须核 `99` 条 Ack 后维护自身新增的审计记录能否净减少 backlog；现有实施计划的 1023-segment 最低 104 个新增 Invocation 反例说明不能把单批成功当作稳态进展。

这个复核只固定准入不变量和反例，不宣称已有成本传递、全局预约、物理预约或持续压力闭环。

1. 沿现有 Raw/Package request-local work counter，给每种可准入业务建立在父调用开始前可用的有限最坏 Start 数；必须小于窗口扣除 Audit 持久写、已准入调用终结及并发在途预留后的余额。超过所选运行 profile 的输入在任何业务效果前拒绝。不能把 2048 直接当作可预约值，也不能把全局窗口数量加大代替成本证明。
2. 在原 kernel Audit 创建序 owner 中预留在途成本，并用可验证的因果事实区别普通调用的 Raw/Block 后继与 Audit 的维护后继；匿名 BootRoot 分类不够。准入达到高水位时效果自由地暂停新普通请求，保留已经准入的链和 Audit 的写/ACK 通道；低水位恢复必须由真实 ACK 与物理余量共同授权，不靠错误状态码猜测。
3. 物理余量判断要在其他新业务写入被门住且旧业务的尾部已有上界时进行；Audit 整批 ObjectPut+CAS 的预算应以当前 Raw plan 或保守 profile 界验证。余量不足时先于 Seal/第一笔写进入有界停止，保持未提交前缀和真实 sink 状态。完整磁盘可持续暂停，但不能用增加测试盘容量、无界重试或跳过维护记录作为恢复。
4. 在真实 SYSTEM 与 NORMAL 两侧分别验早期 Pending、并发、99 条满批、ACK 后再准入、刚低于预算的无效果拒绝、未知写效果和同盘重启。当前已合入的严格 SYSTEM9 只证明新 operation 12 的授权未破坏既有启动；未合入的 Audit 调用实验见下。

以上门保留原 `2.3d`/`2.3r` 开放状态。物理 112 页只是当前 63 MiB profile 的两次写入代上界；1 GiB 支持 profile 的 allocation tree 更大，维护一次完整批次在该上限下可能净增加创建序，详见实施计划现有算术。此复审不新增 ABI、权限或已交付结论。

## 2026-10-22 未合入的物理预检实验

在 Audit 每次 99 条满批 Seal 前单独调用 `DescribePhysicalHeadroom`，并按 ObjectPut + Head CAS 的两代写入页上界比较余量。host 边界测试通过；首次正式工件暴露了 C4 形状门漏列 op12，已单独修复。修复后的 generation 76 完成 28 步签名构建及 Native Stack/SP 门，但严格联合 Guest 在九个 root Ready 后失败。只读 GDB 诊断抓到 Assembler 以 `ProviderDead`、`LaunchAuthority` 请求退出，随后内核进入 stop；失败盘的 normal allocation cursor 仍有数十 MiB，Audit 最后可见进度为已 ACK cut 13563、当前 cut 13650 / delivered 87。此轨迹没有证明新增查询与普通目标失败之间的具体因果，也没有触发 Audit 的余量不足分支。失败收据：`/private/tmp/scriptos-m1-a3-headroom-generation76-20261022-guest-completion/receipt.json`，SHA256 `cc6e4e3796c0f853da686c72c2bc3d2dfbf702f53a4f5f0684041205552a9793`。

该 Audit 预检未合入：单次查询不预约后续两代物理页，且自己再占一个 Audit 创建序。后续须先建立跨层在途工作及维护空间的准入门，再以严格 Guest 和同盘持续压力检验物理预检；不能以 host 页数算术或这次失败的原因猜测代签 A3。

## 2026-10-22 同源物理下限后的复验

在已合入的 RawStore 非 Audit 写入 112/158 页物理下限上，候选再次把同一下限查询接到 SYSTEM Audit 每个满批的 Seal 前；余量不足会以 `ResourceExhausted`、stage 11 退出，保持未 Seal 的前缀。共享页数函数、原 RawStore 下限和 Audit 查询复用同一算术。host 页数测试及 Audit sort 证明器 12 项测试通过；使用授权测试密钥的 generation 79 完成 28 步正式构建、Native Stack/SP 门，源码输入稳定。`completed.json` SHA256 为 `9cb0705b7946eb3a92ae85b8ec9db0c0d2b091bc799ef2ab5b7e4c46bd4f274b`，工件在 `/private/tmp/scriptos-m1-a3-audit-preseal-generation79-20261022-output`。

同源严格 `--native-namespace-mainline --ordinary-completion-consume` 首启 **FAIL**：九个 Ready 均成功，但 Namespace 标记前进入 kernel stop；共 21 个公开事件，780.946 秒，未超时，GDB 返回 1、QEMU 返回 0、`inputs_stable=true`。收据 SHA256 为 `5749ca5b4507133fe1110c37909634fa491e51546f005fdc0116046ee1318eb3`，位于 `/private/tmp/scriptos-m1-a3-audit-preseal-generation79-20261022-guest-completion/receipt.json`。失败上下文最后可见 Audit 已 ACK cut 13563，当前 cut 13650、delivered 87，与 generation 76 的失败进度同形。在正式输入盘的独立副本上进行的只读 GDB 诊断抓到第一个 SYSTEM 根 `ProcessExitDeclare` 为 Assembler role 11、`ProviderDead(16)`、`LaunchAuthority(15)`；事件 SHA256 为 `ab2e440c04a8a24253aec37c7b9eb4d1c54ba34363e8062a64de341252bff411`，保留 `/private/tmp/scriptos-m1-a3-audit-preseal-generation79-20261022-debug-root-exit/events.jsonl`。诊断不代替严格收据，也未捕获 Raw 内部首因或 Audit 余量不足分支。

该候选代码和对应源码指纹已撤回，`main` 仍是 generation 77 已验收的 RawStore 下限。额外查询会占用创建序及 Audit spool，严格首启回归表明不能在当前预算下直接加到每批 Seal 前；是否由该额外工作触发具体退出路径尚未证明。下一步仍须先完成跨层创建序/物理维护预约，再验低余量无效果停止和持续同盘恢复。
