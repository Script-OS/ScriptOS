# kernel ABI

> 状态：仓库当前VU v5.1逐字规格 = [`native-abi-v5.1.md`](native-abi-v5.1.md)；D109已完成无兼容
> 原子切片为无兼容Native ABI v5.1 / Receive envelope v2，完成时本文件与全部链接一起切换，不保留
> v4 decoder或并行规格。v5完成前RandomInterface不得production-reachable。
> HiveBase 第一次进入 SoS kernel 的独立机器契约 =
> [`kernel-bootstrap-abi-v1.1.md`](kernel-bootstrap-abi-v1.1.md)。二者不是同一 revision domain，
> 不保留旧 VU ABI 或 QEMU loader 兼容路径。
> formal kernel运行期间的HiveBase-private resident operation wire =
> [`boot-resident-gateway-v1.1.md`](boot-resident-gateway-v1.1.md)，它复用`SBH1`但不是VU kernel ABI。
> 语义与边界由 [`architecture/kernel/faults-and-interrupts.md`](../../architecture/kernel/faults-and-interrupts.md) §2.24（D110）定义；
> Rust 侧可执行定义 = `crates/shared/src/kernel_abi.rs`。
> 版本命名统一遵循 [`../versioning.md`](../versioning.md)。
