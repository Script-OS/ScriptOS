## 1. 原 argv 裸地址边界（已实施）

- [x] 1.1 逐个复核实际 argv 消费者与 PM 写入/映射/GO 时序，列明读取、切片、返回寿命和不可变性前提。
- [x] 1.2 在原模块收拢 raw reader，明确裸地址包装器的 unsafe 契约，保留有真实存储借用的 pure parser，不新增 safe 转发旁路。
- [x] 1.3 迁移真实命令调用点，验证安全直接调用的编译拒绝、借入字节解析可用，以及原 host 回归和受影响 RV64 构建。
- [x] 1.4 保存实际检查与缓存清理证据，核对没有格式、authority、原 phase/task 或 C5 运行状态变更。记录见 [evidence/results.md](evidence/results.md)。
