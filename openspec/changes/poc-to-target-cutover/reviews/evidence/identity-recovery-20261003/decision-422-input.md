## 422. wait 模式判明＋journal 重试寿命机制定案（2026-10-02）

MM serve 等待模式（源码 memory-manager.rs:377-470）：**阻塞等待，无忙轮询**——每轮 ≤1 步 journal 推进＋一次 `wait_endpoint_request_with_interests`（空则睡至截止），DeadlineExceeded 才续轮；§421 的「MM serve 忙轮询」嫌疑在 MM 侧不成立。§421 的陷阱稀疏（22k/25min≈15/s）也否定热自旋：指令烧在陷阱间的计算段。

mtime 速率实测（icount shift=1，monitor `xp /1gx 0x200bff8` 每 30s，600s 墙钟）：guest 时钟 28–83M ticks/s 推进，总 777 guest-s；`info icount` 在 QEMU 11 无输出（改用 mtime 直读，免分页免校准）。

**机制定案（修正 §420 的 H2 否证）**：失败 transact 的 deadline=10.9G ticks＝journal 项创建时（now≈90 guest-s）＋RECEIVE 窗（×10000=1000 guest-s）；死亡时 now≥1090 guest-s。链：`transact_anonymous` 重试与原始 Prepare **逐字段相等匹配（canonical request 含 deadline，memory_control_anonymous.rs:810 StalePermit 检查）** ⇒ 重试寿命＝调用方 envelope 窗口 ⇒ **journal 驻留时间受窗口上限约束**；仿真下 MM 串行队列驻留 ~1000 guest-s 恰好吃穿窗口。§420「snapshot 同 deadline 通过 ⇒ H2 否证」有误：snapshot 走 ProcessSelf 能力不做 now 检查，transact 才做（`validate_request_shape`）。H2（陈旧 deadline 重放）实为**真机制**，但根因不是 bug 而是「窗口＝重试寿命」的设计在慢仿真下的必然失效；真机窗口 1s vs 真实驻留 µs–ms，裕度 ~1000×。

结论：缩放需要按**总 boot 虚拟时长**定尺寸（所有被缩放窗口 ≥ 预估 boot guest 时长 × 裕度），而非按单调用时长。实测 boot ≥1090 guest-s 未完成（Ready 8）；估全 boot 2000–5000 guest-s。最终仿真缩放 ×100000（10M 基座窗→1e11 ticks=10000 guest-s；entropy 2.5M 基座→2.5e11）——有机制依据，非盲目放大；wall-clock 运行约 8–12× guest 速率 ⇒ 全 boot 预计 5–10min 墙钟。u64 无溢出（max 2.5e11≪1.8e19）。验收仍以 ×N 镜像 wall-clock census Ready ≥9 为门。5.1–5.9 仍未勾。

