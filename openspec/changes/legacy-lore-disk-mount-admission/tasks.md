## 1. 旧格式准入（PROPOSED；未实施）

- [ ] 1.1 核对 superblock、半区几何、claim、used 与日志扫描合同，保全生产撤回及 SectorIo 非durable边界。
- [ ] 1.2 完整验证 version/claim/几何/used/日志精确结束，拒绝 clamp 掩盖损坏；确定性校验成功后才写claim。
- [ ] 1.3 回归合法、错误version/claim、used边界、尾部/截断和失败后claim/retry选择；核对实际sector写入次数。
- [ ] 1.4 复验已有分区/去重/重挂载语义，记录 I/O unknown-effect 限制并清理专属缓存，不加生产接线。
- [ ] 1.5 完成 strict/证据回填或 exact 删除验证，不代签 RawStore mount/Flush/recovery/M1。
