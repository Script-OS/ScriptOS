## 1. 原 PM argv 写入上限（已实施；host 边界验证）

- [x] 1.1 复核 CMD_EXEC/CMD_RUN/boot shell 原调用，在同一生产 owner 内拒绝源区未终止字符串，并统一最终写入量的 checked 容量门。
- [x] 1.2 回归合法/未终止1016字节、1024边界、空输入、argc上限和源区越界，检查输出 guard 及拒绝后无 argv/launch 发布。
- [x] 1.3 构建受影响 PM 并核对合法旧 POC consumer，保存原测试/观察与缓存清理证据，不变更格式或 C5 apply/运行状态。

执行命令、结果和证据边界见 [evidence/results.md](evidence/results.md)。
