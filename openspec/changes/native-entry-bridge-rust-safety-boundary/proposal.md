# Native 入口 bridge 表达原始地址安全合同

## Why

`StartupContext::from_entry_registers` 已是 unsafe 方法，要求地址指向 StartCommit 发布的 process-lifetime、immutable、readable StartupData。但公开 entry 宏在调用方模块生成的 `__scriptos_native_rust_entry` 是 safe `extern "C" fn`，在其内部无条件承接这些义务。宏的注释假定它只在 kernel-published entry 执行一次，Rust 类型没有限制调用方直接把任意三个 usize 传入该函数。

使用原宏的仅 metadata 编译观察确认：调用方模块可在 safe 函数中直接调用 bridge，也可返回 safe 函数指针。局部只增加 unsafe qualifier 的控制版按预期以 E0133/E0308 拒绝这两种调用；保留明确合同的 unsafe 调用版通过。依赖是中性、签名一致的 stub，全部函数未执行，不证明实际无效访存或 guest 故障。见[逐项复审](../poc-to-target-cutover/reviews/20261004-native-entry-bridge.md)。

## What Changes

在原宏生成的最低层 Rust bridge 表达一次性首次入口及 StartupData 地址/长度、初始化、不可变、可读与寿命义务；核对全部真实宏消费者。正常借入 bytes 的 safe parser 保持原职责。原 `_start` 汇编仍按同一寄存器契约跳入该 bridge，不新增入口、运行状态表、地址 registry 或 fallback CRT。

## Capabilities

`skip_specs: true`。Rust 调用合同修正，不提升 Startup ABI、KernelABIRevision，也不改变 StartupData wire、StartCommit 或 kernel mapping authority。Rust 语言依据见[unsafe 函数合同](https://doc.rust-lang.org/reference/unsafe-keyword.html#unsafe-functions-unsafe-fn)及[soundness 规则](https://doc.rust-lang.org/reference/behavior-considered-undefined.html#undefinedsoundness)。

## Impact

限定 `runtime-native/src/lib.rs::scriptos_native_entry` 及其实际调用点和编译回归。原 `native-trap-rust-safety-boundary` 继续处理 raw invoke 的执行时读写/别名责任，两者不混为一个入口。当前合法 kernel 首次入口未被本轮证明失败；普通 User 登录、shell、`/app`、`/deps` 和完整 guest 验收仍归原 C5/M1 任务。本项已实施，定向结果见[证据](evidence.md)。
