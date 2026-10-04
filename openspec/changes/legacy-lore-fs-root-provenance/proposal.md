# lorefs 恢复根必须来自成功发布的 FS 根

## Why

逐项审计 L19/L20/L24 确认 P2：FsBackend 把树与普通文件都提交到同一 Repo 分支，bootstrap 通过内容是否可解析为树推断根。合法文件字节可以恰好是完整树编码；write 在内容提交后因树容量失败，当前 FS tip 保持旧值，Repo tip 却已指向文件内容。重新 bootstrap 将该文件提交当成根，旧文件消失、payload 目录出现。

未修改库的真实 host rlib 已观察：旧 `/base` 保持可读；以64-byte树上限写入普通文件返回 NoSpace；重建 FsBackend 后 root 恰等于失败写入的文件内容 commit，`/base` 不再可见，`/payload-dir` 出现。没有 IPC、guest、掉电或正式 VFS 证据。见[逐项审计](../poc-to-target-cutover/reviews/20261003-lore-store.md)。

## What Changes

恢复只接受既有分支上成功发布的 exact FS 根身份，不再从任意 blob 字节推断提交用途。文件内容落入对象库后若树发布失败，不能改变恢复根。retained 路径把根身份并入现有 `Repo` 分支 tip，由 store owner 经共享块协议读写；没有另造 root catalog。实现和验证见[结果记录](evidence/results.md)。

## Capabilities

`skip_specs: true`。修复既有 FS 根发布/恢复不变量；正式 VFS、RawStore、Workspace fork 格式与授权仍由原 C5 项目定义。

## Impact

涉及 lore-store 的 FsBackend/FsStore 根选择与对应 host adapter；若 retained legacy adapter 仍保留，须同步其真实根身份来源。Repo 通用 history 本身是全链 API，不改其语义；FS 根恢复应避免先完整物化所有 blob 历史。若 C5/C7 先删除该路径，以 exact removal/替代证据关闭。不新增 scanner manager、journal 或 legacy↔formal 兼容层。
