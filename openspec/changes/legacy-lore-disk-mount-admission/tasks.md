## 1. 旧格式准入（retained host DiskBackend 已实施）

- [x] 1.1 核对 superblock、半区几何、claim、used 与日志扫描；保留生产撤回及 SectorIo 非durable边界。
- [x] 1.2 验证 version/claim/几何/used/日志精确结束，拒绝 clamp；mount 确定性校验通过后才写 claim。
- [x] 1.3 回归合法、错误 version/claim、used 越界、尾部/截断及失败后 claim/retry；记录真实 sector 写入次数。
- [x] 1.4 完整复验 lore-store 分区/去重/重挂载；记录 I/O unknown-effect 限制、清理专属缓存，不新增生产接线。
- [x] 1.5 完成 strict/证据回填；不代签 RawStore mount/Flush/recovery/M1。
