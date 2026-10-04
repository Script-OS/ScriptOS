# 在请求处理之前结束静态消息借用

## Context

当前物理源码的最短链：`rust_main:981/993` → `handle_fs:1113/1121` → `pm_cap_query:565–566` → `shutdown_flow:1019` → `wait_exit_approval:1069` → `recv_msg_mut:442`。store/blk 等待也有同一 shutdown 路由。普通回复使用另一个 `REPLY` 缓冲，随后逐字段复制为局部 Message，因此不能把正常回复误判成 RECV 覆盖。

Rust 的共享引用参数在函数调用期间仍受保护；从外层 UnsafeCell 取得普通 `&Message` 后，Message 本身的字节仍受该引用约束。进入一个不返回的子函数没有让外层调用返回。该判断是源码和语言合同的推论，不是 Miri、guest 或并发 UB 实验。

## Decision

1. 复用原定长 `Message` 值。在内核接收完成后，以当前运行路径要求的真实读取方式形成 owned 请求；其 sender、recver 与32-byte payload 必须来自同一次接收。快照完成即结束接收缓冲借用，再调用任何可能处理 shutdown 的请求函数。
2. 所有真正消费请求的函数只能借用该请求值，或消费它的值/已校验字段，不能从 RECV 重新拼回一个跨回调的引用。回调取得 RECV 时不得与外层请求引用指向同一 Message。必要 helper 沿原模块组织，不增加全局 owner、线程局部备份或可变缓冲池。
3. 保留原回复目标与内容，普通 provider 回包仍由原 sender/command 关联；shutdown 后 late FS 仍返回 ERR_STORE，mounts 仍只读纯 metadata。不得为修复借用重新进入 RamFs/lore/FAT，也不得以丢弃 shutdown 绕过原 PM 退出协议。
4. 不改变 store 操作提交/unknown、scratch 保存恢复、PM 批准退出或停止依赖。这些与消息借用是不同问题；本项不宣称给旧协议增加 durable close、清理收据或完整 in-flight drain。
5. C7 继续删除旧 Message/PID 服务链。本修正让当前保留 consumer 的 Rust 边界成立，不为旧 runtime 建立长期兼容接口。

## Validation

逐点检查原 RECV 的三个取得点、四个 shutdown caller，证明所有可嵌套路径不再持有指向 RECV 的外层消息引用；核对正常 sender/recver/payload、cap 拒绝和 late FS 的回复目标没有漂移。构建实际 RV64 `service-vfs` consumer，并保存真实命令和源输入。

若已有可运行保留链，受控验证 FS 请求等待期间的 PM shutdown、晚到 FS 拒绝和退出批准；仅在合法修复后路径验证，不执行旧无效借用。旧 boot HPA 问题未闭合时明确记录 guest 未运行，源码/编译不能代签 guest。不得用只检查 helper 字符串或复刻实现的测试冒充运行证明。

本项不要求为测试抽出新 executor/transport 服务。普通登录、shell、应用及 `/app`/`/deps` 沿 C5 原验收，整机停止和持久重启沿 I2/I3。

## 实施核对（2026-10-04）

GO 后主循环在一次 `ipc_recv` 成功后沿原逐字段 volatile 纪律复制 sender、recver 与32字节 payload，形成局部 `Message`；静态 RECV 的独占借用在 `handle_fs` 前结束。后者仍按原 cap/store/blk、回复与 shutdown 路径执行。`reply` 对 RECV 当前 sender 的原读取纪律保留；正常 provider 回包仍使用独立 REPLY，shutdown 后晚到 FS 的 `ERR_STORE` 路由也未改。实际构建与未运行的 guest 边界见[证据](evidence.md)。
