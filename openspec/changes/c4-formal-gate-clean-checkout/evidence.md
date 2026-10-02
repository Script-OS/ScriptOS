# Sort proof evidence

2026-10-02，基于 `HEAD=939306ef` 的工作树内容。两份新工具仍未追踪；没有暂存或提交。工具 SHA-256：`formal-native-sort-bounds.py` `85a3e893d8d00f2214389e46642a704ce26145f397de79aa97b853a51f9825b5`，`test-formal-native-sort-bounds.py` `0c4dc152a21f94837fd7a0a71a7009120a19740244dd1ea03452f52333b42946`。

上界核对：三个独立 Native table 类型的最大长度 4096，Rust `ipnsort` 的 `2*ilog2(len|1)` 限额包含终止 heapsort frame 后为 25；版本区间 TyyE 的闭包最大长度为两个表、每表 headers 与 auxiliary 各最多 4096，合计 16384，对应 29。`median3_rec` 从 `len/8` 起，每层最多再缩为 1/8，三个递归子调用依次执行，4096 与 16384 两种上界均最多 4 个活动 frame。symbol 分类仅放行 `ImportSymbol`、`ExportSymbol`、`Relocation` 和 `TyyE`；未知类型及未授权算法抛错。对 3 个 Rust sort 源和 7 个 package-native-core 闭包源执行 SHA-256 固定，任一改变则拒绝注入。未发现需修改实现的确定问题。

隔离验证复制了两个 Python 工具、原有 `formal-call-graph.awk` / `formal-call-depth.awk` 及其指纹输入源到 `/tmp/scriptos-sort-bounds-proof/tree`；真实 ELF 与 toolchain 只读使用。Python 单测：`python3 crates/boot/test-formal-native-sort-bounds.py -v`，RC=0，5/5 passed。真实 graph 输入为 `target/scriptos-rv64/release/scriptos-package`，SHA-256 `4f4403ed84b9619263dcb05e0d9c44dd6eb4ae2af79a43db79b27b49ae514444`；ELF 含 222 FUNC 与 221 stack records。Rust 工具链为 `rustc 1.99.0-nightly (9f36de775 2026-07-19)`，sysroot `/Users/lordcasser/.rustup/toolchains/nightly-2026-07-20-aarch64-apple-darwin`。

图构造沿用正式门 `verify_native_call_depth` 的提取方式：`llvm-readelf -sW`、`llvm-readelf --stack-sizes`、`llvm-objdump -d -z --no-show-raw-insn --no-print-imm-hex -M no-aliases`，经原 `formal-call-graph.awk` 加边；测试 driver 为已有 SerialJoin BLAKE3 递归显式带上正式门的 17-frame bound，再调用 sort-bound injector 及原 `formal-call-depth.awk`。命令结果：

- `python3 crates/boot/test-formal-native-sort-bounds.py -v` — RC=0，5 tests。
- 隔离树 `python3 formal-native-sort-bounds.py package.graph <sysroot>` — RC=0，注入 8 条 sort recursion bound：ImportSymbol/ExportSymbol/Relocation 的 quicksort 各 25、median3 各 4；TyyE quicksort 29、median3 4。
- 隔离树 `awk -f formal-call-depth.awk package.graph` — RC=0，`OK _start 116096`；全图共有 9 条显式递归 bound（另有 BLAKE3 17）。
- 使用真实 sort symbol 但将隔离副本 `native_load.rs` 改动一个字节后重跑 injector — RC=1，报 `proof input changed`。
- 构造未知 Native sort type 的 self-call，重跑 injector — RC=1，报 `unaudited Native sort element type`。
- 构造无 bound 的 unrelated self-call，运行原 `formal-call-depth.awk` — RC=1，报 `recursive-cycle`。

本次验证没有编译、运行 Cargo、签名或启动 QEMU。隔离文件树和逐命令日志在本次检查后已清理。此项覆盖 sort 工具与真实 package ELF 的 call-depth 组合，不代替任务 1.3 的完整正式 ABI 门。任务 1.1 的审计已完成，但其“纳入版本控制”仍待主审统一暂存提交；任务 1.3 保持未完成。
