# 范围与现有 owner

Package 的 sole initial Thread 串行接收 query；已有 PackageAllocator 持有 RefCell<NativeHeap> 与 Ready 状态。Heap 控制页、MM request 身份和 Reserve/Commit/Decommit/Release 序列均由原实例拥有。先逐项核清失败时的 pending request、invocation terminal、snapshot/invocation close 与 backing-change 状态，再确定具体可恢复入口；不根据一个 ResourceExhausted 状态号概括所有失败。

## 容量与 custody

已完成且原 backing change 回退成功的容量拒绝，与未完成/Pending/unknown/Poisoned 状态不同。bootstrap_heap 的 exhaustion arm 1 汇总多种 allocator 错误，arm 2/3/4/5 也不能整体变成 null 返回。保留实际源错误与终局状态，只有确知原 heap 仍可分配且没有未收束请求的容量拒绝才允许结束当前 query 并回复 ResourceExhausted；布局/身份/phase 错误及未知 custody 保持原 fail-stop。

具体实现必须在充分读完 NativeHeap 与 AnonymousMemory 后选最小接点。优先复用原 allocator 与 stream，避免复制完整 verifier 或通过新 cache 回避内存生命周期。query 的 private staging 和 caller Buffer publication 继续保持完整验证、末次 Ref 对账、late Describe 与无后续 trap 的 copy 区间；任何资源拒绝不得发布部分结果。

## Deadline

query 发起的业务 MM backing 调用必须接受同一外层 absolute end 并核 epoch。不能每次 Commit/重试重新获得完整 attempt window；query 已取消或到期后只允许收束同一已开始请求的有限 grace，不再开始下一业务 MM 操作。Ready 前无外层 query 的启动恢复仍沿原 machine policy，但不得用这条路径绕过 Ready 后 query 的边界。

这不引入普通调用链的新的 charge owner 或 delegation 规则；完整 OriginExecutionContext/CPU 调度捐赠的独立工作不混入本片。

## 验收

在实际 Native allocator/MM 组合上观察可恢复容量拒绝的 terminal/rollback、当前 query ResourceExhausted、caller Buffer 不变，以及随后同 Package provider 的成功调用。分别验证 pending/unknown 拒绝恢复、epoch/outer expiry 阻止新 backing 操作、有限 grace 只收束原 request。使用真实 producer/guest 时绑定源码、原 MM 请求身份、调用日志与结果；host Vec::try_reserve 或假的 Commit success 不能替代它。
