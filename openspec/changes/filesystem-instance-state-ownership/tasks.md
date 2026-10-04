## 1. 原文件系统状态 owner（已实施；验证层级见 evidence）

- [x] 1.1 对账全部 global/init/register 消费者、GO 后初始化和请求存续，确认 registry 无真实查询消费者并列明与 inode-retention 的改动交界。
- [x] 1.2 取消库公开 safe 的隐式全局可变状态，删除未消费的注册支架；让原 RamFs 实例由实际服务持有并沿现有处理链借用，不增加兼容旁路或新状态服务。
- [x] 1.3 验证 safe 实例使用、线程移动的拒绝、全局旁路消失和同一实例跨访问保留状态，复验原 fs tests与实际 RV64 消费者，保留 host/guest 证据边界。
- [x] 1.4 保存执行与专属缓存清理证据，核对未混入其他 backend 修复、formal wire/authority 或原 C5/phase 状态变更。

> 服务主循环跨请求持有同一实例的路径已编译，未运行主线 guest tmpfs/teardown；边界见 [evidence](evidence.md)。
