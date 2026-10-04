# 验证记录

## 代码与调用边界

`RamInode::write_at` 先 checked-add完整 `u64` offset 与输入长度，再拒绝非零且超8KiB arena的请求，最后才缩窄到旧helper的 `u32`。这样 `u32::MAX`、`2^32`、`2^32+1`、`u64::MAX` 都不能变成旧sentinel或较小有效位置。offset 0仍使用旧整内容替换helper，超容量保持 `NoSpace`。

修复前的截断现状由[VFS审计观察](../../poc-to-target-cutover/reviews/20261003-vfs-environment.md#confirmed-observations-and-limits)记录；其中`2^32`/`2^32+1`的错误成功仅为基线诊断，不计作本轮修复测试。

核对旧consumer：`crates/sos-services/src/bin/service_vfs.rs::tmp_write` 从u32协议字段直接调用 `RamFs::write_bytes`；协议的 `WRITE_APPEND` 为 `0xFFFF_FFFF`，helper沿既有u32内部边界识别append。`disk_write` 则将显式append转换为 `file.size()`，再走FileOps。此项未修改service或协议，helper的旧u32 append行为有独立host回归。

## 验证

- `CARGO_TARGET_DIR=/tmp/scriptos-ramfs-file-offset-integrity-target cargo test -p fs`：19 passed，0 failed，doc-tests 0；覆盖整crate既有host tests与本change新增4项回归。
- 回归覆盖普通offset写入、整页8KiB尾端可写、超界拒绝、u32最大值、`2^32`、`2^32+1`、`u64::MAX`、`offset + length`溢出，以及失败后的bytes/len/mtime不变。
- 回归确认offset 0空写仍清空文件、非零空写保留原helper的零填充扩展语义。
- 回归确认旧u32 helper的append sentinel仍追加；该结果不代表u64 FileOps接受append sentinel。
- `openspec validate ramfs-file-offset-integrity --strict`：valid（RC 0）。
- `rustfmt --check crates/fs/src/fs_impls/ramfs/mod.rs`：通过（RC 0）。
- `git diff --check -- crates/fs/src/fs_impls/ramfs/mod.rs openspec/changes/ramfs-file-offset-integrity`：通过（RC 0）。

Cargo使用本change独占的 `/tmp/scriptos-ramfs-file-offset-integrity-target`，最终结果记录后删除并核验路径不存在；没有清理共享缓存。

该host验证不证明formal VFS/文件authority、durable/partial I/O或C5应用链。本change不代签VFS-1/4、普通应用或C5 apply。
