# 设计边界

旧 superblock 的 version 与 claim 是格式和分区状态，attach “已claim半区”的入口必须检查二者；用于选择的 claim 值也必须属于既有合法集合。几何计算必须有界，used 超出半区应拒绝，不能静默缩窄。日志逐条验证长度，结束要求 pos==used，尾部1–35byte不足完整头同样是损坏。host `DiskBackend` 已执行这些校验；确定性错误在 mount 写 claim 前拒绝。

mount 可先选候选半区、建立并校验索引，成功后才提交claim；不能让确定性坏日志在返回错误前占走半区。这里只要求已知格式/日志拒绝不提前写claim；SectorIo write 返回 Err 是否已经写入无法由现有接口判定，不将所有 I/O 错误宣称为零效果。多owner并发 claim与掉电持久性不是该已退役 backend 的新增任务。无效 magic 仍保留显式 legacy mount autoformat；已知 magic 但版本不匹配则拒绝。

旧 autoformat 是显式 legacy 行为，当前 RawStore 另有“未知介质不得自动format”的权威格式；不拿旧行为证明正式 mount 缺陷，也不借本项维护格式升级兼容。回归以纯 host sector fixture覆盖合法attach、错误version、未claim/非法claim、used超界、完整对象后的尾部、半对象头/内容截断以及失败后claim保持。
