## 1. 审计与提案

- [x] 1.1 按 current identity、range、mapping/resident、security class、fault containment 与 copyout 提交条款核对实际消费者。
- [x] 1.2 执行定向 host tests，保留原始日志，区分 fixture/源码字符串/硬件证据，交付限定修正提案。

## 2. 文档及注释修正

- [x] 2.1 限定 IPC 的通用 480B 范围并引用 AuditDrain 固定 656B 例外，保持两页证明与 generic gate 不变。
- [x] 2.2 同步 uaccess 完整/分段 helper 的真实消费者注释，保留各自事务与 fault 语义，不修改执行逻辑。
- [x] 2.3 检查无 ABI/常量/预算/phase/apply 变化；原审计的 14 项 host tests 不代签真实 fault 或全 Native 验收。
- [x] 2.4 执行 OpenSpec strict、链接与范围检查，详见[证据](evidence.md)。
