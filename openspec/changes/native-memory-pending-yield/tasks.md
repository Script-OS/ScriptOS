## 1. 有限客户端修复

- [x] 1.1 仅明确 provider Pending 接入 ClosePending→成功Close→独立Yield→原Clock，保持同请求与原授权/截止时间。
- [x] 1.2 验证关闭/Yield失败、noncanonical冻结、固定outer end/epoch、guard/descriptor重放、Unavailable/transport无额外Yield及原definitive终态预算门。
- [x] 1.3 运行原 runtime-native C4-memory Host 和 RV64 no_std 编译门，保存完整命令、输入、RC及原产物；回填有限证据并独立commit/push。

关联验收：`../c5-native-application-launch/tasks.md` 2.1h 继续开放。该项新 Native 与同盘重启结果决定实际恢复是否成功；本 change 不签定深层 Entropy 原因或完整 M1。

有限客户端门已通过，见[证据](evidence/20261010-client-mechanism.md)。实际Guest、2.1h、F1与M1保持开放。

## 2. 消费侧测试模型补充

- [x] 2.1 三个既有执行器支持canonical Yield，保留原64 poll边界与exact request/原journal检查；完整Host1117/0/0及RV64门通过，见[补充证据](evidence/consumer-fixtures/20261010-consumer-fixtures.md)。
