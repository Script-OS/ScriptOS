# FAT 可见目录 offset 修复验证（2026-10-04）

`FatInode::readdir_at` 现在先读取每个底层 entry 并传播错误，再过滤 `.` / `..`，仅对剩余可见项递减 `u64` skip 计数。底层 raw ordinal 不再作为公开 offset，`u64::MAX` 也不会缩窄为 `usize` 后回绕。原顺序、kind 与后续错误出口保持不变。RamFS 与 fake backend 已按返回列表 skip，本次没有改它们。

扩展原内存 FAT32 mount/lookup/read fixture：root 含文件与子目录，子目录含三个文件；分别以 offset 0 的完整可见列表为基准，核对 0、1、2、最后一项、末尾、越过末尾与 `u64::MAX` 的完整返回序列及 kind，且不公开点目录项。旧实现会在子目录 offset 1/2/3 返回错误序列。测试仍经真实 FatFs mount 与 `FatInode::readdir_at`，没有创建新的目录协议。

- `CARGO_TARGET_DIR=/tmp/scriptos-fat-offset-target CARGO_INCREMENTAL=0 RUSTC="$(rustup which rustc --toolchain stable)" rustup run stable cargo test --locked --offline -p fs --features fatimg --test fat32_format`：5 passed，0 failed。
- 首次同 target 的全 crate `cargo test -p fs --features fatimg`：22 个 lib、5 个 FAT 集成测试通过，但 doc-test 阶段因环境选择 Homebrew `rustdoc` 与 rustup `rustc` 不一致而 RC1；这是工具链混用，不是源码编译失败。补充 `RUSTDOC="$(rustup which rustdoc --toolchain stable)"` 重跑：22 个 lib、5 个 FAT 集成测试通过，doc-tests 0，RC0。
- `rustup run stable rustfmt --check --edition 2021 crates/fs/src/fs_impls/fatfs/mod.rs crates/fs/tests/fat32_format.rs`、`openspec validate fat-directory-visible-offset --strict --no-interactive`、`git diff --check`：RC0。

专用 Cargo target 完成后清理。此 host FAT 结果不证明 formal VFS grant、并发目录 revision、guest 或 M1/C5 运行。
