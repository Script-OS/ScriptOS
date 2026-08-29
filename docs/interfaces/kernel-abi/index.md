# kernel ABI

> 状态：VU v4.1 定量规格 = [`native-abi-v4.1.md`](native-abi-v4.1.md)（原 `docs/NATIVE-ABI.md`，单一事实来源）；
> HiveBase 第一次进入 SoS kernel 的独立机器契约 =
> [`kernel-bootstrap-abi-v1.1.md`](kernel-bootstrap-abi-v1.1.md)。二者不是同一 revision domain，
> 不保留旧 VU ABI 或 QEMU loader 兼容路径。
> formal kernel运行期间的HiveBase-private resident operation wire =
> [`boot-resident-gateway-v1.1.md`](boot-resident-gateway-v1.1.md)，它复用`SBH1`但不是VU kernel ABI。
> 语义与边界由 [`architecture/kernel/faults-and-interrupts.md`](../../architecture/kernel/faults-and-interrupts.md) §2.24（D110）定义；
> Rust 侧可执行定义 = `crates/shared/src/kernel_abi.rs`。
> 版本命名统一遵循 [`../versioning.md`](../versioning.md)。
