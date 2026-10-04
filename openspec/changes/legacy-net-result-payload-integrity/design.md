# Design: 同一32-byte结果合同贯通app与PM

原`Message`的40字节含两个u32路由头，不能把总长当成payload容量。当前H结果七字段总宽为40字节；末尾均值的写入会panic，接收端的裸volatile helper没有数组边界检查。真实guest已在发送RESULT之前停住，因此未证明PM实际执行越界读取，但这条接收路径必须与发送端一起修正。

当前app在上报之前已经通过`rx_frames as u64 * FRAME_LEN as u64`计算rx_bytes，FRAME_LEN固定1024。不需要两个计数字段同时占wire。现有合同可最小收敛为下表，PM从frame数导出相同rx_bytes，保留原H检查和u64输出。该布局是本提案的局部方案，不是新增formal网络接口。

| Payload范围 | 字段 |
|---|---|
| 0..4 | APP_RESULT_MAGIC u32 |
| 4..8 | round_ok u32 |
| 8..16 | throughput_bps u64 |
| 16..20 | rx_frames u32 |
| 20..24 | echo_samples u32 |
| 24..32 | avg_send_call_to_echo_ticks u64 |

样本数0表达无样本，均值槽为0；样本数非零时均值0仍是合法测量。不能截断完整u64 ticks，或删除样本计数后用0混淆不可用与真实零。优先把已有codec/helper放在`net_protocol`内供双方消费并固定32字节上限，不引入新service、trait层、frame头或多消息重组。上报错误轮也应保持有界而完整，不让原panic充当失败协议。

host应覆盖编码/解码往返、错误轮、空样本/真实零、大数值和末字节边界，并直接使用实施后的同源codec。审计的三种紧凑控制只是布局可行性模型，不能当成修复已通过。RV64 app/PM及retained H两轮必须复验RESULT抵达PM、样本/byte-exact检查及退出，不改其他guest场景或放宽性能门。完整VERIFY仍可能受独立B读盘故障阻断，分开记录。
