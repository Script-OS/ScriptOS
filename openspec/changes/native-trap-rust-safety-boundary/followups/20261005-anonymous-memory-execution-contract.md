# 原 Native trap change 的 AnonymousMemory 执行契约 follow-up

## 复审结论与原任务归属

P2；归属原 task 1.1–1.3 的 mapping effect 与真实 consumer 接合。`4b970a93057f856cf4232fe0faa1ae0ba6cdc908` 已把原 `trap::invoke` 改为 unsafe，但 `AnonymousMemory::poll` 仍是公开安全执行入口。它通过内部 unsafe 闭包执行任意已接受的匿名内存请求，其中包括 `DecommitAnonymous`。对象只持有 scalar handles、request 和协议状态，没有持有被影响 payload 的所有权或 Rust 借用。

原注释把“请求串行化”当作“没有活跃 payload 引用”的证明。这两个事实不同：MM 检查 authenticated caller、reservation、范围和原 kernel/HS source ownership；这些检查不包含 Rust 引用寿命。合法 Decommit 在 kernel 的 `close_live_anonymous_range` 中实际撤销 leaf，并进入不可逆的 CommitPending。它可以在 client 的多次 poll 之间发生，不能只约束某一次同步 copyout。

`NativeHeap::new` 的 unsafe 契约、空页/remote-pending 检查和 backing quarantine 为其私有 client 提供更强的 owner 前提。这些前提没有覆盖另行公开构造的 `AnonymousMemory`。Whole-reservation Release 自身要求页已 decommit，不能把它描述成任意 live mapping 的直接批量释放；待闭合的是原低层 client 执行完整 Reserve/Commit/Decommit/Release 请求所需的控制存储与 payload 寿命契约。

## 可复核观察

同源基线 `c802da8fc6474ec036a7dc46cdd712d6672935c0` 的 ScriptOS RV64 仅编译 fixture：

- safe 直接调用原 `invoke` 得到准确调用位置的 E0133，RC101，说明 raw 边界已生效。
- `#![forbid(unsafe_code)]` 的 client fixture 可以安全调用 `new`、`begin(DecommitAnonymous/ReleaseAnonymous)` 和 `poll`，并在 `poll` 返回后继续使用一个未被 API 关联到 reservation 的借用，RC0。它证明接口接受这段代码，不证明某个具体 request 被 kernel 接纳或已经发生 guest UB。
- pure `TrapCall` 构造和有局部证明的 scalar unsafe 调用均编译通过。所有 fixture 均未执行。

源码因果链与原始输出见[独立复审](../../poc-to-target-cutover/reviews/20261005-native-trap-safety-recheck.md)。Rust 引用的有效性/别名义务见 [Rust Reference](https://doc.rust-lang.org/stable/reference/behavior-considered-undefined.html)。保留 asm 默认内存效应不能代替语言对象寿命证明，见 [inline assembly rules](https://doc.rust-lang.org/stable/reference/inline-assembly.html#rules-for-inline-assembly)。

## 最小修正边界

在原执行入口表达尚未由类型/owner 证明的义务。当前最小候选是使 `AnonymousMemory::poll` 成为 unsafe，并由调用方明确保证：client 及其同步 copyin/out 控制存储始终有效；受影响 payload 的 Rust 引用在提交 mapping effect 之前结束；Pending、超时、取消、Close 或 unknown outcome 不允许提前恢复这些引用，必须保持原请求与 quarantine，直到已知结果允许重新建立访问。

`new`、纯 `begin`、value codec 和不执行 hardware 的 host callback seam 可以继续保持各自的纯状态职责。不要把所有 host seam 一律 unsafe，也不要新增公开 safe raw forwarder。若保留安全的真实执行 API，必须给出覆盖 payload 与 wired control storage 的实际 owner/borrow 证明，不能只补注释。`NativeHeap` 的安全外观在其原 unsafe constructor 与 allocator 约束成立时可以保留。

不增加语言对象 registry、第二套 trap executor、ABI/wire/profile 容量；不改 MM journal、kernel authority 或 C5 用户闭环。此项不执行无效地址、悬垂引用或别名违规的 guest 实验。

## 实施结果

原执行入口已改为 `unsafe`，控制存储、payload 引用终止及跨 Pending/unknown 的 quarantine 义务由调用方承担；`NativeHeap` 的安全外观继续以原 unsafe constructor 和 allocator 空页/隔离约束为前提。实施范围、原始命令与清理记录见[本项收据](../evidence/20261005-anonymous-memory-execution-contract.md)。本项的 host 与目标编译检查已完成；完整 profile、签名 raw、guest 与 C5 用户链路继续由各自原 change 验收。

## 原 change follow-up 任务

- [x] R1 沿 client Start、MM admission/op7、kernel Decommit/Release 和 unknown recovery 核清 effect 时序；分别说明 AnonymousMemory 与 NativeHeap 的 owner 前提。
- [x] R2 在原 client 执行边界表达未被证明的 Rust 寿命/别名与 wired control storage 义务，覆盖跨 poll 的 Pending/unknown 时段；合法 heap consumer 用原 owner 证明接合，无新增安全执行旁路。
- [x] R3 将当前安全真实执行的接受观察转换为编译拒绝；保留 pure constructor/纯 begin、合法 scalar 调用和合法 NativeHeap 路径控制，明确仅编译不执行的范围。
- [x] R4 回归原 54 项 host 身份及 C4 memory/heap、受影响服务；验证合法 RV64 consumer，并归档原始失败/成功命令、同源输入和自有 Cargo 清理。profile 重建及正式签名/guest 门由原 owner 对新一代工件验证，未通过部分继续保持 OPEN。

原五项 implementation checkbox 和原 owner 证据保留为历史声明；本 follow-up 的完成情况决定后续独立验收，不能以原五项已勾选代签本问题。
