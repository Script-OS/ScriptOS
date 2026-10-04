# 设计边界

先核对ChannelMetrics注释、simulated可证明enqueue→dequeue时延、virtio tx_times、旧service CMD_METRICS、net_test query和PM比较条件。TX used completion只证明设备完成读取，不证明对端收到；RX和TX槽号独立，顺序FIFO或槽号相等也不能成为generic L2 RTT权威。

把RTT关联留在确实持有echo frame身份的既有应用/benchmark，驱动不窥探或改写任意payload。当前确定性帧样本只用于该benchmark，不能成为正式普通应用新增wire。明确样本起点是send调用/提交还是完成，名称须与选择一致。无样本或无法相关时明确不可用，不能拿收包时刻减开机0作为latency；不以相同接口数字格式维护错误语义。

本轮两条观察仅调用实际unchanged rlib的TX/RX primitives及modeled init，手动注入相同payload；不是完整Channel send→真实对端echo或网络测量。报告不声称当前PM吞吐比较因该缺陷失败。吞吐长期范围/时钟频率治理仍需NET-1性能接口，避免借此添加第二个监控系统。

实现将 `ChannelMetrics` 限定为收发计数、字节和吞吐；`service-net` 的 metrics 回复中原时延槽现为 `rx_bytes`。保留的 `net-test` 和 PM echo 场景以完整帧字节匹配唯一已发送帧，在发起 send IPC 前记录起点，在收包复制到本进程后记录终点；未匹配、重复或歧义帧不形成样本。每轮显式输出样本数和平均 ticks，空集以无样本表达。host 模拟设备测试和 RV64 编译的层级见[结果记录](evidence.md)。
