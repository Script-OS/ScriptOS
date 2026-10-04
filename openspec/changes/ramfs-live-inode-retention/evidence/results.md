# 验证记录

## 对象与消费者核对

修复前的对象复用观察见[VFS审计](../../poc-to-target-cutover/reviews/20261003-vfs-environment.md#confirmed-observations-and-limits)：unlink清空slot后，旧文件引用读到replacement并可改写它，旧目录引用也可换型。

对 `crates/` 的inode使用与RamFS写入口执行全局源码搜索后，唯一业务 `ino()-1` 写消费者是 `crates/sos-services/src/bin/service_vfs.rs::tmp_write`；backend自身unlink也曾通过临时child的 `ino()-1` 回查slot。前者改用exact `InodeRef::write_at`，后者改成在父目录绑定中直接找slot。`ino()` 仍作为metadata ordinal，不提供对象访问能力。tmp协议的 `WRITE_APPEND` 明确转换为exact inode当前 `size()`，没有把哨兵传给通用FileOps。provider在该调用边界保留旧 `FS_CONTENT_MAX` 与8KiB arena错误分类。

Node现有slot记录同时持有名称绑定与本地对象状态。`linked` 控制lookup/readdir可见性；`live_refs` 数RamInode wrapper，而不是其 `Rc` 强引用数，Rc的clone会让同一个wrapper延后Drop。unlink保留live Node；最后一个wrapper Drop且NameBinding已撤除时清空Node，arena allocator随之释放原content范围。目录unlink仍要求没有linked子项；旧目录handle保留原type/readdir语义，已脱链目录不能创建不可达子项。

## 验证

- `CARGO_TARGET_DIR=/tmp/scriptos-ramfs-live-inode-retention-target cargo test -p fs`：23 passed，0 failed，doc-tests 0。覆盖整crate default host corpus、文件/目录旧引用、同名重建、旧引用独立写入、Rc clone最后关闭、arena/node slot保留与释放；同时保留相邻offset回归。
- `RUSTC=/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/rustc CARGO_TARGET_DIR=/tmp/scriptos-ramfs-live-inode-retention-target cargo check -p sos-services --bin service-vfs --target riscv64gc-unknown-none-elf`：通过，检查了旧provider的exact inode调用适配。直接Homebrew rustc缺少对应target `core`，故使用已安装rustup toolchain的rustc重跑成功；没有添加toolchain或组件。
- OpenSpec strict、`rustfmt --check` 和本change范围 `git diff --check`：通过（RC 0）。

Cargo target为本change独占，验证后执行 `cargo clean --target-dir` 并删除目录；不影响共享target。host测试与service交叉检查不证明formal FileHandle、grant revoke、durable commit、guest启动或C5 E2完成。
