# kernel ABI

> 状态：VU v2 定量规格 = [`native-abi-v2.md`](native-abi-v2.md)（原 `docs/NATIVE-ABI.md`，单一事实来源）；
> HiveBase 第一次进入 SoS kernel 的独立机器契约 =
> [`kernel-bootstrap-abi-v1.md`](kernel-bootstrap-abi-v1.md)。二者不是同一 revision domain，
> 不保留旧 VU ABI 或 QEMU loader 兼容路径。
> 语义与边界由 [`architecture/kernel/faults-and-interrupts.md`](../../architecture/kernel/faults-and-interrupts.md) §2.24（D110）定义；
> Rust 侧可执行定义 = `crates/shared/src/kernel_abi.rs`。
