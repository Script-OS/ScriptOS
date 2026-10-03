# 设计边界

先核对 region_grow 返回的是 in-use 连续记录长度、GuestContext 三字段不变量、map_frame 的 GPA 起点、shrink 的 prefix-relative 散帧坐标及 destroy 的资源归还。region_free 实际按 start 查记录且忽略 size，因此本轮没有把 destroy 传入总大小误报为连续区域泄漏。

最小方案在 extra_n>0 时不尝试前缀扩容。若邻区变得空闲，可仍把其 HPA 当作下一散帧 backing，而 GPA 始终追加到总窗口末尾；不重排旧 GPA、扩大 prefix 或伪造总大小。无散帧时保留当前连续路径。任何新检查必须在修改布局前完成，成功后保持精确映射和资源计量。

回归覆盖纯连续、持续散帧、邻区释放后 grow、scatter→shrink→再次分配以及 destroy/recreate；验证映射与 metadata 同步，尤其不能在 free/reuse 后保留旧尾部映射。host harness 的 MMU/frame/lifecycle 依赖是模型，必须用 retained legacy guest 的真实映射查询/回收证据补齐；本轮不声称完成 TLB 或多 hart closure。

若 FINAL-1 先删除该旧路径，用明确删除/替代证据关闭，不为保留演示 API 引入新架构实体。
