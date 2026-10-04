# Design: 汇编入口与 Rust 可调用函数分别表达前提

原汇编 `_start` 从 StartCommit 的 fresh TrapFrame 获得 sealed StartupData VA、exact length、revision和初始 stack，PC-relative 建立 gp 后 tail 到 bridge。这条合法入口可承担 raw parser 的义务。宏同时在调用方模块生成普通 Rust 函数项；private 默认可见性不阻止同模块的 safe Rust 直接调用或取得 safe 函数指针。

bridge 内的范围检查只拒绝零地址、长度越界和加法溢出，无法证明任意非零数值地址指向实际存活、初始化、不可变且可读的 allocation。原 `from_entry_registers` 因而正确保留 unsafe；其调用者不能仅凭“按惯例由 kernel 调入”的注释公开一个无前提的 safe 函数项。

现有 bridge 改为 `unsafe extern "C" fn`，并在生成函数的 Safety 文档写明首次入口、StartupData 地址和长度、初始化、可读不可变及进程寿命合同；保持原 C ABI、参数、返回型、symbol 和 `_start` 跳转。核查13个原宏调用声明及其 cfg；无需为阻止 safe 手动调用建立 once flag、额外 token、借用 registry 或第二套入口。safe `StartupContext::parse(&[u8], revision)` 继续借用调用方有效 bytes，不扩大为 raw pointer wrapper。

定向编译回归应证明 safe 直接调用和 safe function-pointer coercion被拒绝，显式承担原合同的合法路径及所有实际宏消费者通过目标构建。审计的中性依赖 stub只证明原宏的Rust可调用类型；不能把它作为完整libOS、RV64 `_start` 指令或StartCommit的验证。合法 Native consumer/原入口门按实际受影响范围补验，不执行任意地址、过期存储或实际UB来测试合同。
