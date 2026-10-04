# 保留 argv 适配器的 Rust 访存边界

## Why

命令前端审计 CF07/CF08 确认 P2：`apps::cmd::RawVaMem` 是公开可直接构造的类型，两个 trait 方法均为 safe。调用方可以跳过 argv 解析层，传入任意整数地址与长度进行 volatile 读取或构造借用；内部“解析层保证范围”的注释不适用于这些直接调用。公开的 `argc_at`/`arg_at` 同样接受任意基址，固定地址 `argc`/`arg` 在 host 也可调用，没有表达有效映射前提。

`&'static RawVaMem` 只借用了一个零大小读取器，不能证明被读存储有 `'static` 寿命。数值地址落在 argv 的 1KiB 几何范围，也不能单独证明可读、已初始化、单一 allocation 及返回借用期间的不可变性。两份 `#![forbid(unsafe_code)]` 观察源码链接原 apps 库、仅生成 metadata，均编译成功；没有调用其中函数或执行无效访存。[逐项审计与证据](../poc-to-target-cutover/reviews/20261004-command-frontend.md)保留实际签名、生产调用和原51项 host 测试。

## What Changes

在原 argv 适配器收拢裸地址访问，取消公开 safe 的任意地址读取路径；原裸地址包装入口显式承担 unsafe 前提。纯 `VaMem` 注入解析仍以真实存储借用返回结果，保持可安全执行的 host 解析接缝。逐个复核实际命令调用点，表达固定映射、初始化、寿命和借用期间不可变性的依据，不用一个公开 safe 转发器消除编译错误。

本项已按 [tasks](tasks.md) 收拢裸地址入口并迁移必要消费者；验证范围见 [evidence/results.md](evidence/results.md)。只处理保留的 D52 POC argv 库与必要消费者，不改变 wire、PM 发布顺序或 argv 区布局；不新增 memory registry、映射 authority、loader、启动格式或兼容 API。

## Capabilities

`skip_specs: true`。这是已有接口的 Rust 调用义务修正，原 POC 格式由 [apps crate 说明](../../../crates/apps/COREUTILS.md)持有。语言依据为 [read_volatile 的安全条件](https://doc.rust-lang.org/stable/core/ptr/fn.read_volatile.html)与 [from_raw_parts 的借用条件](https://doc.rust-lang.org/stable/core/slice/fn.from_raw_parts.html)。volatile 的外部 I/O 特例也要求访问不 trap，不能解释为任意整数地址安全。

## Impact

修改 `crates/apps/src/lib.rs` 和实际调用 argv 包装器的命令；必要编译拒绝/合法消费者检查随修复交付。独立的 [Native trap 边界修正](../native-trap-rust-safety-boundary/proposal.md)持有 formal raw invoke，不混入本项。`runtime-native::StartupContext` 已将裸 entry-register 解码声明 unsafe、将借入字节解析保留 safe；正式 StartupData v2 和 C5 普通应用启动继续由原项目持有，本项不重开 C5 apply。
