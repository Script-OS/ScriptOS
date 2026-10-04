# 在原适配器表达真实存储前提

## Context

当前 `VaMem::read_bytes` 的返回借用绑定到 `&self`。FakeBlock 的 `self` 就是实际字节存储，切片的安全性由 Rust 借用和长度检查保证；RawVaMem 的 `self` 是 ZST，没有映射、allocation 或初始化信息。这两种实现不能共享“只要有读取器借用，就可从任意整数构造切片”的公开保证。

原 PM 将 argv 写入镜像块，再建立 app 映射并发 GO；现有 app 使用固定基址包装器。这是实际调用点的证明来源，不能据此给所有公开整数参数授权。边界检查、NUL 扫描与 UTF-8 校验只证明数据几何和编码。

## Decision

将原 raw reader 限制在模块内部，取消外部可构造、可直接调用的 safe 任意 VA 路径；原真实地址包装器显式声明 unsafe。不能只把构造器标为 unsafe，而让持有读取器后任意地址、长度仍可安全调用。保留 `argc_at_with`/`arg_at_with` 的纯解析与有存储依据的 `VaMem` 接缝，不增加另一套 decoder。

每个裸地址入口的 `# Safety` 要明确：参与访问的范围可读且已初始化，整数运算不回绕；形成切片时满足单一 allocation、非空指针、长度上限与借用要求。返回引用的存储寿命和不可变性来自实际 argv 映射及 owner，不能从静态 ZST 推导。只有证明映射覆盖整个引用寿命，才可保留 `'static` 返回；否则按真实存储借用缩短寿命，不能添加虚构 owner 对象制造类型上的证明。

复核调用点时同时核对 PM 写入完成、GO/entry 时序、进程存续和后续写者。固定 VA 常量只是定位，不是证明。每处 unsafe 边界写出实际理由；host 不通过运行固定 VA 函数来测试。

## Validation

修复后安全代码直接构造 raw reader 或调用裸地址入口必须被编译器拒绝，原借入内存的解析仍可在 `forbid(unsafe_code)` consumer 中执行。回归原 cmd/line_edit tests，并构建实际受影响的 RV64 命令消费者。

本轮51项测试与两份仅编译观察是修复前证据。不得执行无效地址、已释放存储或违反别名要求来验证语言未定义行为；不把 host 编译、旧固定映射命令或本修复视为正式 Native StartupData、登录、shell、`/app`/`/deps` 运行验收。

实施将 `RawVaMem` 留在原 `cmd` 模块内部，四个真实地址入口均标为 unsafe；30 个实际命令 bin 的调用在 GO 后显式承担条件。`ws_id_arg` 是其中的内部 helper，也显式标为 unsafe，避免出现可在 GO 前安全调用的转发路径。编译拒绝、host 与 RV64 构建记录见 [evidence/results.md](evidence/results.md)。
