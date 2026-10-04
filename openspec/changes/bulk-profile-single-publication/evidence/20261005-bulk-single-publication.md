# Bulk profile 单次发布完成收据

## 状态与保存点

MM 在同一 `MmBootRegistry` generation 内，先恢复 exact requester/request；新请求随后扫描现存 `Projecting`、`Reserved`、`ReleasePending` 的 requester/profile，命中即返回 `StaleRequest`，不会进入新 target 的选址、operation id 或 C4 计费。确定失败的 `Projecting` abort 回滚占位与 high-water，保留原 request 的等值重试；成功 bulk `Reserved` 在当前 registry 中没有 device release 路径，因此原 profile 事实保留到 registry teardown。

kernel op6 复用已封存的 `MemoryControlBulkProfileBinding` journal，在全部 fallible preflight 后提交 provider view、Buffer、MM source handle，最后将首次成功的 request id 写入该 profile 条目。新 request id 被独立拒绝；原 request 只可恢复同一个 live Buffer 和原 grant。若 source Close 或 Buffer 回收后 live 查询为空，已消费标记仍在 MemoryControl generation 中，op6 返回 `StalePermit`，不会计算新 deadline 或创建新对象。普通 custody terminal 不写此 profile journal；D90 retire 才清除整个 generation 的 profile 前缀。policy digest 仍只覆盖原 sealed policy 字段，不把运行时消费状态混入启动策略。

## 验证

- `cargo test --locked --offline -p scriptos-system-services --lib mm_registry::tests`：11/11；`--features c4-memory-import`：12/12。扩展的合法导入 fixture 有两个 owner/profile，验证 Projecting 和 Reserved 后的更高 request 均零新增 region、high-water、operation id 与 C4 charge，原 key 等值恢复和失败后重试保留，另一 profile 可独立选址。
- `RUST_MIN_STACK=67108864 cargo test -p sos-kernel --lib production_bulk_window_publish_is_atomic_and_exactly_replayable`：1/1；同一测试加 `--features c4-memory-import`：1/1。原 production-shape 夹具验证首发、原 Buffer/handle/grant 的 lost-success 恢复、错误字段和容量失败后原 key 成功；新增有余量的同 profile 新 request 返回 `StalePermit`，没有新 Buffer、handle 或 provider view。caller-owned Buffer terminal revocation 后另一 request 仍被拒绝；原 source handle 与 Buffer Close/回收后，原 request 也不能重新签发。
- `RUST_MIN_STACK=67108864 cargo test -p sos-kernel --lib memory_control::tests::`：22/22。C4 formal kernel 使用项目 `nightly-2026-07-20`、`targets/scriptos-rv64.json`、正式 feature 与 link flags 独立构建成功。按 `verify-formal-abi.sh` 的 ELF stack-size、call-graph/depth awk 输入规则重算：`_start` 63184/65536，51 个 S1 root 全过，`formal_handle_mm_capability` 200512/507904；op6 发布函数 frame 7184 字节，旧 ELF 为 7168 字节。

本次验证限 MM 模块、MemoryControl 与三根 production-shape host 夹具以及 formal ELF 静态构建/栈深；没有运行十一根真实 guest、C5 登录/shell 或 `/app`/`/deps`。原始错误现状夹具不再作为正确性证据。正式全链 gate 仍受已登记的架构债务超限与独立 guest 阻断项约束。
