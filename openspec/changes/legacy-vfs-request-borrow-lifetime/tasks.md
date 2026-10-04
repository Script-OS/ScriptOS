## 1. 保留 VFS 请求借用边界（已实施；guest 限制见 evidence）

- [x] 1.1 对账 RECV/REPLY、三处请求接收与四个 shutdown caller，确定原消息读取、请求与回调的真实寿命及回复目标。
- [x] 1.2 用原 Message 值在处理前结束静态接收缓冲借用，复核所有嵌套 cap/store/blk 等待；保持授权、回复与晚到 FS 拒绝，不增加 owner/协议实体。
- [x] 1.3 复核实际调用链、sender/recver/payload 和拒绝分支，构建 RV64 consumer；可运行时验证受控 teardown，未运行 guest 的限制明确保留。
- [x] 1.4 保全输入、命令及证据，清理本项独占缓存；确认未混入 backend、未完成 I/O、正式关机或 C5/C6/C7 任务状态改动。
