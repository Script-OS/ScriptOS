# 验证证据

## 实施范围

- `crates/lore-store/src/fs.rs`：对 codec 已成功解码的候选树逐项复用 `check_path(path, false)`，因此显式 `/`、相对路径、空/重复/点分量、尾斜杠和超过 128 字节均拒绝。父查找复用 codec 保证的 path 排序，用二分查找要求父条目存在且为 `Dir`。
- bootstrap、未知分支 rollback 和已知 tip rollback 均在发布 `tree` 前运行 namespace 校验。rollback 先完整读取并验证候选，随后才切换底层分支及发布 current/tree/tip，因此验证错误保留调用前全部状态。错误通过现有 `BadPath`、`NotFound`、`NotADirectory` 返回。未修改 store codec、对象校验、IPC、symlink、mount、权限或正式 C5 实现。
- `crates/lore-store/tests/fs_semantics.rs`：覆盖合法多层层级与 128 字节合法路径；非法路径类别、129 字节路径、显式根、缺父及 File 作父；验证 bootstrap 候选失败不发布条目或推进空 backend 的 tip，根仍可 stat/ls；rollback 的非法候选保留调用前 store branch、current、tree、tip 和可读文件内容。

## 命令与结果

- `CARGO_TARGET_DIR=/tmp/scriptos-legacy-lore-tree-namespace-target CARGO_INCREMENTAL=0 cargo test --offline -p lore-store --test fs_semantics`：通过，9 passed，0 failed。包括新增恢复 namespace 回归及既有 FsBackend 语义测试。
- `CARGO_TARGET_DIR=/tmp/scriptos-legacy-lore-tree-namespace-target CARGO_INCREMENTAL=0 cargo test --offline -p lore-store`：通过，17 passed，0 failed（disk 2、E1 6、FsBackend 9；unit/doc 各 0）。
- `openspec validate legacy-lore-tree-namespace-validation --strict`：通过，change valid。
- `git diff --check`：通过。
- Rust 构建仅使用专用 `/tmp/scriptos-legacy-lore-tree-namespace-target`；完成后执行 `cargo clean --target-dir` 并核对路径移除。

## 边界

此证据仅证明保留的 host `lore-store` adapter。旧路径以 LFST codec 成功解码候选为树；blob 与树的用途身份、formal exact-root 选择、VFS handle/ResolutionRoot 与 C5 正式验收不由此项签署。结构损坏/非树的分类仍沿用原 codec 行为。审计中关于普通文件 payload 完整图校验、symlink/mount/auth 和 CoW 的事项未并入。
