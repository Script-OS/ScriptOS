## 1. 限定修正

- [x] 1.1 复核单 in-flight、发布后超时、used entry 与 service ERR_DEVICE 后续路径，保留审计中的 late-ack 和复用观察。
- [x] 1.2 让 exact pending submission 持有 descriptor/used 游标，完成共同核对距离和 id；超时阻止后续提交。
- [x] 1.3 增加迟到、错 id、异常距离、16-bit wrap 和 reset 回归，检查未知状态不得复用 DMA 或计为成功。
- [x] 1.4 执行定向 host 故障/reset 测试和 retained service 目标编译，记录 backing 归还条件并清理专属缓存；没有运行 guest 设备故障注入。
- [x] 1.5 完成 OpenSpec strict 与证据回填；不开放正式 NET-1/DEV-2 或 C5 apply。
