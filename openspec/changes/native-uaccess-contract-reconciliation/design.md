## Context

当前 permit 从 lifecycle authority 与 production scheduler publication 的 exact Running Thread/Live Process/AddressSpace 得到，按每页 MappingRecord、U 权限及 ResidentPage owner 验证。通用 `prepare_current_user_range`/control snapshot 限 480B；crate 内 Audit write 只允许既定 656B。两者均最多两个 4KiB leaf，不是修改通用常量获得例外。

## Goals / Non-Goals

同步既有边界与真实消费者，避免误读。不得扩大 generic copy 范围、对用户公开专用 permit constructor、修改版本或 wire、增加 pin/refcount/service、改变提交顺序、提前开启普通用户或 SMP。

## Decisions

1. 把 IPC 的未限定 480B 总上限改为明确的通用控制/IPC 范围，并引用 Native AuditDrain 固定 656B 例外；不复制全部 Drain wire 或数值表，不改变 generic 上限。
2. 完整 copy helper 说明当前 typed AuditDrain 消费者；Receive/TakeResult 使用分段 helper完成 revision=0/body、不可失败 commit、final revision。FaultReceive 在 final revision 成功后才标 delivered；AuditDrain 在完整 copy 成功后才消费 source，均保持原规范。
3. 注释只解释路径，实际可达性仍由 dispatcher、typed grant 和 current execution gate 决定。未由本轮 14 个 host tests 证明的真实 RISC-V fault recovery、各 store fault 注入、普通多线程与 SMP 继续按原 gates 验收。

## Risks / Trade-offs

禁止全仓机械替换 480→656；这会错误扩大 ProcessSelf、descriptor 或普通 IPC 范围。源码字符串断言不等同真实汇编执行；host sink callback 也不等同 Native copyout。两个层次保留独立证据，不为统一统计创建新生产入口。
