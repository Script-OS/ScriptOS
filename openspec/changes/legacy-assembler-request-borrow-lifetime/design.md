# launch 前结束静态请求借用

## Context

当前物理源的最短链：`cascade_service_loop:374/406` → `handle_launch:539/625` → `recv_reply:1360/1361`。主请求和 checkout 回包均使用 RECV，handler 的普通共享参数指向同一 Message。参数提前读取并不使仍执行的外层调用结束；外层 UnsafeCell、单 hart 和 volatile 也不放宽取得普通引用后的义务。

与 VFS 独立：无需收到 shutdown，仅合法 which、map 成功、checkout send 成功即进入这一源码路径。本审计没有运行该时序或非法引用，没有用历史“实测卡死”注释冒充当前 UB 复现。

## Decision

1. 在进入可嵌套 launch 之前取得原定长 Message 的 owned 快照。sender、recver、payload 必须来自同一次接收，静态槽借用在 handler 调用前结束。需要保留的跨 ecall 真实读取按现有纪律组织，不抽出新 transport/executor。
2. handler 的参数可以是该值、对局部快照的借用或足够表达原请求的固定字段。任何跨 checkout 等待的引用都不能指向随后重新取得的 RECV；不能回到静态槽补读请求身份。
3. 保留原 PM+CMD_LAUNCH gate、三种 which/revision、InvalidArg/map/send 失败回复与正常 target。正常 map/checkout/len/unmap/create/reply 顺序不变；不混入身份、权限、回包过滤、长度错误 spin 或 I/O 提交策略改动。
4. 核对 GO、主循环、退出批准及 recv_reply 四处接收点，确认新增快照没有改变 VERIFY/NORMAL 共用 cascade 或其它顺序 helper 的数据。无需为所有静态状态另建 owner，也不要求把服务整体改成 formal runtime。
5. 保留 C5 F3–F5 的真实 User/Action/Namespace/EnvView、ordinary MM 与多版本依赖执行出口，C7 K1 删除旧路径。本项只修当前 retained consumer，不复制长期 ABI 或另立 `/app`、`/deps` 权威。

## Validation

逐点复核原调用链，证明 launch 嵌套接收时没有活跃外层引用指向 RECV；核 sender/recver/payload、错误回复与退出路由。构建实际 crate 配置的 RV64 service-assembler consumer，记录输入、命令与 RC。测试应验证真实请求快照/消费与目标保持，而非仅断言 helper 字符串或复刻实现。

已有可运行 retained 链时，在合法修复后的路径验证 hello/crash/echo launch、拒绝分支及退出批准；旧 boot HPA 重叠尚阻塞时明确保留 guest 未验收，不执行旧无效借用来“证明”finding，不用编译成功代签登录或 formal 多 member 执行。

## 实施核对（2026-10-04）

共用 `cascade_service_loop` 在成功接收后，把原 `Message` 的 40 字节 Copy 值移入局部请求，再以该局部值完成 withdraw/PM launch 判别。`handle_launch` 只借用这个局部值；`recv_reply` 对静态 RECV 的独占读取与请求对象已经分离。原 sender、which、HPA、size 提取及 map→checkout→长度校验→unmap→create→reply 顺序未改。没有新 owner 或协议。验证层级和受阻 guest 路径见[证据](evidence.md)。
