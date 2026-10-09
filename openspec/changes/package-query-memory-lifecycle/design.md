# 范围与现有 owner

Package 的 sole initial Thread 串行接收 query；已有 PackageAllocator 持有 RefCell<NativeHeap> 与 Ready 状态。Heap 控制页、MM request 身份和 Reserve/Commit/Decommit/Release 序列均由原实例拥有。先逐项核清失败时的 pending request、invocation terminal、snapshot/invocation close 与 backing-change 状态，再确定具体可恢复入口；不根据一个 ResourceExhausted 状态号概括所有失败。

## 容量与 custody

已完成且原 backing change 回退成功的容量拒绝，与未完成/Pending/unknown/Poisoned 状态不同。bootstrap_heap 的 exhaustion arm 1 汇总多种 allocator 错误，arm 2/3/4/5 也不能整体变成 null 返回。保留实际源错误与终局状态，只有确知原 heap 仍可分配且没有未收束请求的容量拒绝才允许结束当前 query 并回复 ResourceExhausted；布局/身份/phase 错误及未知 custody 保持原 fail-stop。

具体实现必须在充分读完 NativeHeap 与 AnonymousMemory 后选最小接点。优先复用原 allocator 与 stream，避免复制完整 verifier 或通过新 cache 回避内存生命周期。query 的 private staging 和 caller Buffer publication 继续保持完整验证、末次 Ref 对账、late Describe 与无后续 trap 的 copy 区间；任何资源拒绝不得发布部分结果。

### 2.1 当前实施

原 DrivenHeapError 保存 Allocation/Heap/Kernel/Provider/ProgressLimit 的实际原因；原 ReadyFailed 数字摘要仍只作诊断投影。仅 Ready、已有 query deadline binding、原 MM stream 无 pending 且 active allocator 无 backing change 时，允许 allocation 的 Exhausted/BackingUnavailable 或已完成的 CommitAnonymous CapacityExceeded 返回 null。Provider 原 request/status 只在 AnonymousMemory 完成规范 reply、原 Invocation Close、NativeHeap exact range/action abort 后交出。Reserve、Decommit、Release、未完成 Close、unknown、phase/identity/layout 错误均不能套用容量恢复。

共享 Native checker 的13个 query 可达 Vec push 均先 try_reserve，沿原 Error::Allocation 传递到 WinnerRecordError::Capacity；原表格式 Capacity 仍是无效内容。临时表仍按原 Drop 回收，不复制 verifier 或改变结果发布区间。第三方只核当前 query 可达低层 ELF borrowed slices、固定 hash/signature 路径及实际 NativePackage features/backend；这不代表所有第三方 API 的分配审计。

host46 实际覆盖 quiescent 拒绝后重试、活跃 payload 不变、Reserve/Decommit 不可恢复、unknown 和 Close 失败保留 custody，以及错 range/action 的拒绝；6个真实内容 fixture 的114个实际 alloc/realloc 失败均传递 Allocation、临时表清空且随后原 checker 成功。生产 GlobalAlloc/receive wrapper 仅由当前 RV64 编译和静态门核，host 未执行。2.2 的真实 Native Buffer/句柄收束/同 provider 后续服务，以及1.2b取消准入仍开放。

## Deadline

query 发起的业务 MM backing 调用必须接受同一外层 absolute end 并核 epoch。不能每次 Commit/重试重新获得完整 attempt window；query 已取消或到期后只允许收束同一已开始请求的有限 grace，不再开始下一业务 MM 操作。Ready 前无外层 query 的启动恢复仍沿原 machine policy，但不得用这条路径绕过 Ready 后 query 的边界。

这不引入普通调用链的新的 charge owner 或 delegation 规则；完整 OriginExecutionContext/CPU 调度捐赠的独立工作不混入本片。

### 当前取消接点缺口

当前 Package immutable query policy 为 Own、maximum_delegation_depth=0；原 Receive 按该 policy 只授 Reply USE。MM请求codec明确拒绝delegated及origin/current_sender错配，正式BootRoot provider也核相同sender。通用delegated InvokeStart虽可原子核父Reply，但会继承父origin、charge owner与预算，不能通过放宽这些门把当前Package自身heap的Own调用改成父query计账。

现有 `Invocation::Cancel` 只取消持有的原MM Invocation；deadline绑定不会观察外层query在end之前取消。late Describe继续保护结果发布，但不能代替每次MM业务Start的取消准入。额外的Reply/Buffer liveness观察再Start也有竞态，不能作为上述不变量的完成证据。

因此1.2拆成期限实施1.2a与原owner取消准入1.2b：先交付不改authority的固定end/epoch/grace；取消接线与其判定边界单独处理，完整1.2保持开放。保留当前fail-stop处理未知custody；不引入第二allocator/journal，不以新的delegation规则扩大本片。实际源码核对记录随1.2a证据固定。

### 1.2b 原子准入与独立清理边界

按[ABI v14](../../../docs/interfaces/kernel-abi/native-abi-v14.0.md)与[D122补充](../../../docs/decisions/D122-native-runtime-heap.md)，复用原 descriptor 的互斥 OWN_GUARD flag和Reply USE，在 prepare与最终commit核已Receive原query的Pending、完整provider identity、同epoch/end。新MM保持Own；无新authority、stream或父预算。Reserve/Release的空business descriptor仅携带guard，Commit/Decommit保持原两range words。取消与Start由原mutation lease排序，取消后Drop的Decommit也不能绕过准入。

本片不将guard拒绝编码成容量或确定回退：原client保留pending/backing quarantine并沿原fatal。即使某个全新request从未成功Start，当前仍可能终止Package；这是另列1.2c的取消后可用性缺口。尤其原Invocation已Close但unknown的同request重试，其INVALID handle不证明整个request无effect，不能据此abort或开始更高ID。确定无effect退休与local cleanup必须先明确完整request history及descriptor Close，再独立实施；完整1.2继续开放。

### 1.2c 确定未 Start 的退休与 query Drop

原唯一 Pending 增加整个 request 的 sticky Start 历史：执行 Start 返回成功形状或歧义时，
在解码 handle 前记录可能有 effect；仅规范 Kernel 拒绝保留未开始。历史跨 Pending、
Invocation Close 和同 request 重试保留。INVALID handle、单次拒绝或诊断 phase 不作证明。

原 heap 只对绑定 OWN_GUARD 的 exact Commit/Decommit 退休；先核 request、reservation、
range、action 与 sole BackingChange，且整个请求未开始、phase 为 Clock/Snapshot/Start、
没有 Invocation/reply/poison。owned snapshot Close 规范成功后才 consume 原 Pending，
并 abort 同一 local prepared change。不伪造 MM reply，不发 Decommit/Release，high_water
不回退；原 MM 接受更高 authenticated ID，拒绝旧 ID。Close 失败或先前 success/unknown
保留 request 与 backing quarantine。

snapshot Close 的实际失败保留 DescriptorClose typed cause，不能因为其 status 与 query
expiry 相同就变成 QueryAdmission。query driver 立即返回该 Close 错误；bootstrap None
仍保留原 bounded retry policy。清理 Close 和普通 poll 的 Close 均不得伪作准入拒绝。

allocation driver 仅在 AlreadyCompleted 或 DeadlineExceeded 经上述实际退休后交出原
typed QueryAdmission cause；仅 Ready、active query、MM/local 均 idle 时允许 null。
epoch、身份、协议错误仍 fatal。原已确定容量拒绝继续相同入口，不把超时概括为 rollback。
普通 poll 上限64，额外至多一次确定终局 Invocation Close 或本次未开始请求的 snapshot
Close；两者互斥，总 syscall 上限65。finish-pending 的原合同不扩大。

query 内 quiescent Drop 仅调用原 allocator dealloc，保留 committed backing 与 commitment，
随后 query 从原 heap 复用；无需先探测 query liveness，也不新发 Decommit。query 外仍做
原显式 empty-page maintenance。取消后的 Reply.Commit AlreadyCompleted/DeadlineExceeded
沿原 terminal 返回 Ok，继续同 provider receive loop；失败结果不 Describe/copy caller Buffer。
实际 Native query/句柄与同 provider 恢复由2.2验收，host 与静态门不替代 guest。

## 验收

在实际 Native allocator/MM 组合上观察可恢复容量拒绝的 terminal/rollback、当前 query ResourceExhausted、caller Buffer 不变，以及随后同 Package provider 的成功调用。分别验证 pending/unknown 拒绝恢复、epoch/outer expiry 阻止新 backing 操作、有限 grace 只收束原 request。使用真实 producer/guest 时绑定源码、原 MM 请求身份、调用日志与结果；host Vec::try_reserve 或假的 Commit success 不能替代它。
