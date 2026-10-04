## 1. 限定修正

- [x] 1.1 核对 RX init/refill/avail/reap/recv、服务接收错误映射、descriptor capacity、原始 id 和 used 游标合同；复核并引用 N07–N09 基线。
- [x] 1.2 在任何 payload 读取或状态效果前验证完整 completion 与当前已发布槽；区分 caller `BufferTooSmall` 和 malformed `DeviceError`，错误态保留 DMA backing 并禁止 reap/init 续用。
- [x] 1.3 增加正常边界、高位/越界/未发布 id、超长/短 header、used 距离超限和 u16 回绕测试；断言拒绝前后输出、DMA descriptor、avail/used 游标和指标。
- [x] 1.4 完成 `net` host 全库测试和 RV64 check；以 modeled used-ring 故障检查粘滞错误态及拒绝未经 quiesce 的 init，并清理专属缓存。没有真实设备故障注入，证据中明确边界。
- [x] 1.5 完成 OpenSpec strict 与证据回填；未据此勾选 NET-1、DEV-2 或 M1 用户运行门。
