## 1. 审计与提案

- [x] 1.1 按授权收窄、ClockEpoch、revocation、slot generation、transfer/borrow 和 typed release 条款核对实现及调用边界。
- [x] 1.2 复验现有 security/capability 与定向 IPC 场景，区分静态、host 和既有 C4 guest 证据，交付限定文档修正提案。

## 2. 文档修正（尚未实施）

- [ ] 2.1 将 AUTH-1、meta dispatcher 与 §2.16.3 composite IPC 结尾的过期现在时限定为历史切片，同步已核实的受限 formal 输入、路由、当前代操作政策和 provider-death receipt/回收证据。
- [ ] 2.2 保留完整 D70、ordinary user/DataGrant、File/VFS、SMP 和 C5 未完成门，不修改现有授权语义或有日期历史记录。
- [ ] 2.3 执行 OpenSpec strict validation、链接与范围检查，确认没有修改 Rust、ABI、预算、phase 或任务完成状态。
