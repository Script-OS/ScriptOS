# DiskBackend 准入修复证据

## 实施与测试

- `crates/lore-store/src/backend.rs`：attach 验证 magic/version、两个 claim 均属于 `{0,1}`、请求半区已 claim、used 不超过半区。mount 保留显式 legacy autoformat（magic 不匹配）；已识别 magic 的版本不匹配拒绝。mount 验证 claim 状态、选中半区几何、used 与完整日志并建立索引后才写 claim。去掉 used clamp；日志必须精确耗尽 used，残余不足 36B 的头和对象内容截断均拒绝。
- `crates/lore-store/tests/disk_backend.rs`：通过计数 SectorIo fixture 验证有效 attach 不写扇区；版本/claim/used/日志拒绝无写；坏 mount retry 未占 claim，修复 used 后仍选择 part 0；成功 mount 只写一次 claim；legacy 未格式化介质仍经历 autoformat + claim 两次写入。
- `CARGO_TARGET_DIR=/tmp/scriptos-legacy-lore-disk-admission-target CARGO_INCREMENTAL=0 cargo test --offline -p lore-store --test disk_backend`：通过，5 passed，0 failed。计数 fixture 证实有效 attach 0 写、确定性拒绝 0 写、坏 mount 不消耗 claim、修复后 retry 选 part 0 且 mount 只写一次 claim；legacy autoformat 仍是两次写（format + claim）。覆盖精确 512B used 成功及超界、尾字节、35B 短头和内容截断拒绝。
- 完整 `CARGO_TARGET_DIR=/tmp/scriptos-legacy-lore-disk-admission-target CARGO_INCREMENTAL=0 cargo test --offline -p lore-store`：通过，20 passed，0 failed（disk 5、E1 6、FsBackend 9；unit/doc 各 0）。
- `openspec validate legacy-lore-disk-mount-admission --strict`：通过，change valid。
- `git diff --check`：通过。
- 专用 Cargo target 清理后确认路径移除。

## 保留的边界

DiskBackend/SectorIo 是已撤出生产路径的 legacy host backend。没有改 RawStore v1、服务接线、生产 block API、Flush、journal、receipt 或 durable recovery。SectorIo 的 `write` 返回 `Err` 可能已经造成介质效果，本项不声称未知 I/O 错误零效果；claim 仅保证所有确定性格式/日志拒绝发生在写 claim 之前。扫描仍沿用已有对象地址/统计处理合同，不新增 payload hash 验证或并发 claim 保证。
