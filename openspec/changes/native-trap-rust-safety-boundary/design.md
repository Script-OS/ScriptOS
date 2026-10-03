# 在原执行入口表达调用方义务

## Context

`TrapCall` 的私有字段只含 `KernelCall` 和七个数值寄存器槽。`validate_round_trip` 能证明它与 shared decoder一致，不能证明数值地址对应活跃 Rust allocation。公开安全构造器本身只编码、不访存，保留这一职责是合理的；问题发生在安全执行入口把该值提交给真实 kernel。

Receive/TakeResult 的正式路径取得 `CurrentUserRangePermit::Write`，写 revision=0和body，再按原事务发布；AuditDrain执行完整656-byte copy后消费record。它们没有 Rust borrow 元数据，也不应让 kernel 引入语言对象 registry。对象寿命与别名必须在 libOS/服务调用方表达。

## Decision

拟将当前最低层 `invoke` 明确为 `pub unsafe fn`，并添加 `# Safety`。契约至少覆盖：

- 本次 operation读取的用户范围对应活跃、初始化且允许读取的存储；写入范围对应活跃且允许外部写入的存储，不与仍有效的不可变借用或其它互斥借用冲突。
- 这些事实维持到本次实际访存结束，数值地址不会因存储退出作用域、重用、移动或 mapping/custody变化而失效。当前 immediate-copy operation 不在返回后保留该VA；不能因此省略执行期间的保证。
- 含共享 Buffer转移或映射释放的调用，按既有契约终止相关 Rust 引用，并在原完成/返回边界后重新建立有效访问；canonical descriptor不证明这些语言层义务已经满足。
- 返回字节只有在原成功/长度/信封检查后才能被解释为对应Rust值，部分写入、失败或 WouldBlock不能视为已初始化的完整结果。

在统一原始入口承担 unsafe义务，避免将同一组typed operation再复制为第二个trap执行器。没有访存的 Yield/Clock调用仍可通过该原入口，由实际调用点说明此调用不涉及用户范围或映射变更。当前没有必要增加面向未来的通用安全包装器；后续真实consumer确需安全便捷接口时，另按其borrow和effect设计最小闭环。

## Callers

逐个核对 `system-services` 的 assembler/package入口、`identity_runtime`、`assembler_prepare`，以及feature-gated Native memory/heap和contract probe。特别检查将函数项传入 `FnMut(TrapCall)` 的位置：改签名后必须在原已证明范围/所有权的边界构造受限执行闭包，不能用一个新的公开安全adapter接受任意 `TrapCall`。

现有 caller-owned输出数组应在执行期间保持活跃、独占，descriptor source在snapshot期间不可变；已为unsafe的owner-window/heap seam保留其原义务，并结合具体阶段说明。此项只接合实际调用点，不改MM journal、provider业务、kernel权限或生命周期提交点。

## Validation

apply时保留原54项host编码/解码回归，并增加有意义的编译检查：安全代码直接调用原始入口应被编译器拒绝，实际合法调用方在最小unsafe边界通过目标构建。仅编译构造器观察仍应接受authority-free寄存器值；它不是需要禁止的行为。

再运行受影响的正式构建/ABI门和合法Native consumer回归，证明签名迁移没有破坏真实路径。不得执行无效地址或故意违反Rust别名规则来“测试UB”，也不能用host codec通过代签guest访存、register保存、登录/shell或普通 `/app`/`/deps`。
