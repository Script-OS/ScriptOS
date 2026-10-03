## 1. 限定修正（PROPOSED；未实施）

- [ ] 1.1 完整核对 RX producer/consumer、容量、原始 id 和游标合同，沿当前源码重现已记录现状。
- [ ] 1.2 在效果前验证完整 completion 与 exact published slot；区分 caller BufferTooSmall 和 malformed DeviceError，保留未知 DMA backing。
- [ ] 1.3 增加正常/边界/高位 id/超长/短 header/used 距离/wrap 定向回归，断言失败前后数据、游标和指标。
- [ ] 1.4 执行 net host 回归及所保留驱动的受控设备故障/reset 验证，明确各证据层级并清理专属缓存。
- [ ] 1.5 完成 OpenSpec strict 与审计回填；不据此勾选 NET-1、DEV-2 或 M1 用户运行门。
