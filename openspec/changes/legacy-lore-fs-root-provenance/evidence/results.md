# lorefs exact root 身份修复证据

## 实施边界

`Repo` 现有 `BranchTip` 增加 `fs_root`；普通内容提交保持该字段，分支创建复制该字段，只有 `commit_fs_root` 在对象和 commit 写入成功后更新。`FsBackend` 的 bootstrap/rollback 直接读取分支的已发布 root，检出并校验该树；不再扫描全链或维护 `known_revs`/本地分支根缓存。文件内容即使是完整合法树编码，也没有获得根身份。已发布根若解析或 namespace 校验失败，恢复返回明确错误且不发布到当前 FS 状态。

retained store IPC 的 `CMD_COMMIT_FS_ROOT` 复用 commit 共享块数据面；`CMD_FS_ROOT` 请求包含客户端 HPA 与分支 tag，store 将 32B root 写到共享块 offset 0，IPC reply 只带状态。`Message.payload` 实际为 32B，不能把 root 放在 `[8..40]`。store 限制根字节不超过 `FS_CONTENT_MAX`；VFS 的树 cap 与之相同，并在 checkout 请求给出物化上限，store 在共享块写入前拒绝超限结果。因此现有 48KiB I/O 窗口不会接受一个随后只能截断恢复的根。

`Repo` 根指针仅驻留内存；store 服务的 RAM 后端同样不持久。成功发布后 reply 遗失的结果未知边界未变，本项没有 durable/掉电原子性结论。正式 C5 VFS Head、RawStore 与 Workspace fork 的持久化和授权均不由该 retained 适配器代签。

## 回归

- `cargo test --locked --offline -p lore-store`：disk 5、E1 6、FS 12，全部通过。FS 回归包含分支隔离、普通 blob 交错、完整合法树形文件内容在容量失败后不成为 root、内容提交后树后端写入失败仍保持旧 root、无效已发布树拒绝、131 次 blob commit 后 bootstrap 只增加不超过 4 次对象 get。
- RV64 `cargo check --locked --offline -p sos-services --bin service-vfs --bin service-store --target riscv64gc-unknown-none-elf`：通过。命令显式使用 rustup stable 的 cargo/rustc；Homebrew 默认 rustc 不含该 target core。
- `openspec validate legacy-lore-fs-root-provenance --strict`、`rustfmt --check`、`git diff --check`：通过。

测试使用 `/tmp/scriptos-lore-root-target` 和 `/tmp/scriptos-lore-root-rv-target` 独立 Cargo 目标目录，验证后清理。host 回归直接运行 `Repo<MemBackend>`；RV64 仅编译真实 service adapter，没有在 guest 中执行 IPC，也没有正式 durable Head 恢复证据。
