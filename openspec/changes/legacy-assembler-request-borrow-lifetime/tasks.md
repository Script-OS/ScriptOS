## 1. 保留 assembler 请求借用边界（已实施；guest 限制见 evidence）

- [x] 1.1 核对 RECV、四处接收点、唯一 handle_launch caller 及嵌套 checkout 等待，固定请求与回复的真实 owner、读取纪律和目标。
- [x] 1.2 在 handler 前结束静态槽借用，以原 Message 值/局部快照消费请求；保留 PM gate、which/revision、错误分支和正常启动顺序，不增加协议或 owner 实体。
- [x] 1.3 复核真实调用链与 sender/recver/payload，完成有意义的消费验证及实际配置 RV64 consumer 构建；可运行时验证合法 retained launch，guest 未运行的限制明确保留。
- [x] 1.4 保全输入、命令、证据并清理独占缓存，确认未混入 VFS、其它服务、formal 启动/app-deps 或 C5/C6/C7 任务状态改动。
