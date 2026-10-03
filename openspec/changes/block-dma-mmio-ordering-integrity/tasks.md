## Apply 前审查

- [ ] 1.1 核对 VU block 的 bootstrap、prepare/publish、completion、reset/reactivate、MMIO adapter 与 HiveBase 对照，明确 admitted coherent-DMA profile 下内存与 I/O 的顺序责任；不混入 post-I/O status 疑点或 C5 新消费者。

## 实施与验证

- [ ] 2.1 在既有 block adapter 补齐 descriptor/entry→avail.idx 与 avail.idx→QueueNotify 的硬件顺序；核对同一 MMIO adapter 的 read/write 使用点并修正过强 safety 注释，保持两个 core authority-free，不新增公共实体或 ABI。
- [ ] 2.2 用实际 ScriptOS RV64 编译产物核对发布、completion、reset/ACK 的关键访问和 fence 指令集合/位置；保存准确 target、argv、工具版本、源 SHA 与原始汇编，不把简化 fixture 或 source-string assert 当正式 ELF 证据。
- [ ] 2.3 执行既有 Block codec/queue/adapter/core 定向回归及真实 guest Read/Write/Flush/reset 验证，分别记录 mock 与设备结果；保持 unknown effect 规则和原 absolute deadline，及时清理本项专属 Cargo 缓存。
- [ ] 2.4 更新本项实施/验收记录与相应当前证据，仅在实际门通过后调整本项状态；不重勾原 task，不代签 DEV-1 全平台、C5 登录/shell/普通 `/app`、`/deps` 完成。
