# Native entry bridge 安全合同实施证据

## 修改

`scriptos_native_entry!` 仍导出同一个 `__scriptos_native_rust_entry` C ABI/symbol，保留原三个 `usize` 寄存器参数、返回型与 `_start` 的 `tail`。生成的 Rust 函数项现为 `unsafe extern "C" fn`，Safety 文档由调用方承担一次性首次入口、StartCommit 发布的 StartupData 完整地址/长度、已初始化、可读不可变及进程寿命义务。桥内仍用原 `StartupContext::from_entry_registers` 检查 revision/范围并解析；安全的 `StartupContext::parse(&[u8], revision)` 不变。没有增加状态对象或兼容入口。

核对生产源码中的 13 个宏消费者：11 个 `system-services` bin、`runtime-native` 的 contract-probe bin 和 native-content-consumer example。宏更改不要求这些合法 `_start` 调用点增加 Rust `unsafe` 块，因为汇编跳转不是 safe Rust 函数调用。

## 编译与回归

- `tests/check_entry_bridge_types.py` 从当前生产 `lib.rs` 提取原宏，仅用中性签名一致的 parser/failure stub 做 metadata 编译，不执行任何原始地址。safe 直接调用报 `E0133`，safe 函数指针强制转换报 `E0308`；显式 `unsafe` 调用和 `unsafe extern "C" fn` 指针通过。**2/2 定向案例通过**。
- `cargo test -p runtime-native --lib --locked --offline`：**15 passed**，包括原 StartupData parser 和 trap/wait 单元回归。
- nightly-2026-07-20、`-Z json-target-spec -Z build-std=core,compiler_builtins`、`--release --target targets/scriptos-rv64.json --locked --offline`：`runtime-native` 的 contract-probe bin 与 native-content-consumer example **构建/链接 RC 0**，验证真实宏及原 RV64 `_start` 装配。
- 同一 custom RV64 target：`system-services` 中除 package 外的 10 个 bin 在 `c4-memory-import` 特性下 **cargo check RC 0**；package bin 在 `c4-memory-import,package-verification` 且 build-std 包含 `alloc` 下 **cargo check RC 0**。这是所有 11 个宏消费者的目标编译，不宣称它们全部已逐一链接。直接批量 `--bins` 链接没有提供各服务原有的专用 linker script，出现未定义布局符号；混用 package 的 `alloc` 特性编译其余 bin 又缺各自 global allocator，故不将该尝试作为目标构建通过证据。
- `rustfmt --check`、`git diff --check`、本 change 的 OpenSpec strict 和本地 Markdown 引用检查均通过；独立 Cargo target 在验证后清理。

这些编译检查没有启动真实 Native process 或 guest，不代签 StartCommit 端到端、普通用户登录、shell、`/app`、`/deps` 或 M1。
