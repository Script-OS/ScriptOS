# E1格式前置证据

> 2026-10-13，host-only。当前ActiveBatch `C5-FIRST-USER-ACTIVATION`；E1父任务开放。umbrella plan当前状态与本记录的同步由主执行者合并。

交付：`docs/interfaces/storage-formats/vfs-revision-v1.0.md`、`crates/shared/src/vfs_revision.rs`及单行模块注册。codec固定稳定scope、三类B+树单节点、branch Head、256-byte inline、64KiB extent与4KiB更新单元的编码界限。生产runtime未接入，`decode Ok`不构成raw对象验证或授权。branch身份只在Head。

验收命令（在仓库根执行；自有target `target/m1-cow`）：

```sh
RUSTUP_HOME=$PWD/target/m1-tools/rustup CARGO_HOME=$PWD/target/m1-tools/cargo CARGO_TARGET_DIR=$PWD/target/m1-cow CARGO_INCREMENTAL=0 ~/.cargo/bin/cargo +stable test -p shared --lib vfs_revision
RUSTUP_HOME=$PWD/target/m1-tools/rustup CARGO_HOME=$PWD/target/m1-tools/cargo CARGO_TARGET_DIR=$PWD/target/m1-cow CARGO_INCREMENTAL=0 ~/.cargo/bin/cargo +stable test -p shared --lib
RUSTUP_HOME=$PWD/target/m1-tools/rustup CARGO_HOME=$PWD/target/m1-tools/cargo ~/.cargo/bin/rustfmt +stable --check crates/shared/src/vfs_revision.rs
git diff --check
```

结果：`vfs_revision` 3/3通过；`shared --lib` 319/319通过；本文件定向rustfmt与`git diff --check`通过。全仓`cargo fmt --all -- --check`因大量既有、非本切片文件格式差异失败（例如`crates/apps/tests/line_edit_tests.rs`），未改写它们。测试有既有unused警告，不影响退出结果。

当前事实：格式子切片host正反例覆盖Directory/Inode/Extent/Head roundtrip、独立字段偏移、损坏checksum、wrong scope、reserved、截断/多余长度、无序/重叠、越界extent和encode失败零写。未执行tree split/path-copy、真实raw对象/Head CAS、typed VFS/Env、guest或同盘重启；完整E1及E2/E3/H不能凭此勾选。

## 2026-10-13 Native排序闭包有限重审与解码视图修正

新增codec初次使`crates/boot/test-formal-native-sort-bounds.py` **fail closed**：10项中1 error、1 failure，首个拒绝为`Native sort proof input changed; re-audit bounds: crates/shared/src/lib.rs`。此结果保留为初始事实，不将哈希更新冒充未曾失败。独立review指出`NodeView`公开`kind/level/count`可在decode后改写、令`entries()`按伪造布局迭代；现将全部解析事实字段私有，只给Copy只读getter，并加入compile-fail doctest及getter/iterator正向测试。迭代仍只消费已完整校验的原bytes，不逐项重复校验。

重审`vfs_revision.rs`全模块：没有`sort`/`sort_unstable`调用或递归函数；解析/编码仅有按4096-byte节点、条目数和固定256-byte Head界限的循环。原formal脚本保护的47个仓内文件逐个与HEAD比较，只有`shared/lib.rs`的单行模块注册有差异；原`package-native-core`、Audit生产者/共享类型、Rust排序源、sort count、输入上界与下降公式均未变。随后只在formal脚本的Native和Audit两处保护集合更新`shared/lib.rs`整文件SHA-256，并各加入`vfs_revision.rs`整文件SHA-256；未改任何sort分类、计数、公式、unknown拒绝或预算。

修正后：`python3 crates/boot/test-formal-native-sort-bounds.py` 10/10通过；`cargo +stable test -p shared --doc vfs_revision` 2/2通过（相同外部setup的正向编译与私有字段改写compile-fail）；`cargo +stable test -p shared --lib` 319/319通过；定向rustfmt及`git diff --check`通过。新的Native frozen producer与完整formal门由主执行者另行重跑，本段只证明本机脚本单测和codec。
