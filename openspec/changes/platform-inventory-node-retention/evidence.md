# Node retention / IRQ-only admission 实施证据

2026-10-04。源码为 `crates/hivebase/src/platform.rs`，SHA-256 `617911030144f0bd35e043e68a992a419814bffc8ee3ab48dc7a58ad5760d636`。只在原 inventory 中保存每个 FDT node 的既有 `NodeId`/parent/kind，不新增表、范围或 PhysicalDevice。`Empty` 在 populated prefix 中表示纯拓扑；IRQ-only unknown node 的 interrupt 先计预算并校验 phandle/specifier，随后返回 `UnsupportedResource { node }`。`Frame` 已将拓扑 bus 的 `interrupt-parent` 继承给子节点，其 `InterruptProperty.parent_phandle` 是 device IRQ consumer 的输入，故本轮不增加另一 parent 字段。

## 实际执行

- Host：macOS aarch64，rustc 1.98.1。临时 `/tmp/scriptos-platform-node-host-20261004` Cargo harness 以绝对 `#[path]` 编译真实 `platform.rs`、`frame_ledger.rs`、`workspace_memory.rs` 和真实 `shared` crate，无 parser/runtime stub；`blake3` 锁定为根 `Cargo.lock` 的 1.8.6。`SCRIPTOS_QEMU_DTB=/tmp/scriptos-platform-node-host-20261004/qemu-virt-1g-4.dtb CARGO_TARGET_DIR=/tmp/scriptos-platform-node-retention-20261004 cargo test --manifest-path /tmp/scriptos-platform-node-host-20261004/Cargo.toml --lib platform::tests --offline --quiet`：**23 passed, 0 failed**。含 root/bus/cpus parent closure、纯拓扑 phandle 冲突、topology digest、node/IRQ 预算、IRQ-only 有效/未知 inherited parent、reg counterpart。256M/smp1 导出另以同一外部 DTB test 运行，**1 passed**。
- Cross：使用 rustup stable 的 `RUSTC`/`cargo` 和同一专属 target 执行 `cargo check -p hivebase --target riscv64gc-unknown-none-elf --offline`：**通过**。普通 `cargo test -p hivebase --lib` 无法直接在 host 执行，因 `sbi-rt` 的 RISC-V 寄存器汇编；普通 Homebrew `rustc` 的 cross check 无目标 `core`，改用已安装目标的 rustup stable 后通过。这些失败发生于工具/目标选择，非 parser 断言。
- 格式：`rustfmt --edition 2021 crates/hivebase/src/platform.rs` 与 `git diff --check` 通过。
- 清理：专属 `/tmp/scriptos-platform-node-retention-20261004` Cargo target（最终 416 MiB）及临时 host harness 已在取证后删除；仅保留本 change 内两份原始 DTB。

## QEMU DTB 对账

QEMU 11.1.1 使用 `-machine virt,dumpdtb=<临时路径> -nographic -bios none` 导出后退出；原始字节保留在下表链接。DTC 1.8.1 独立计数结构节点，host census 用同一真实 parser 读取导出字节。`digest` 为 `PlatformInventory::canonical_digest()`。所有计数低于原 node/range/hart/IRQ ceiling `96/96/16/64`，且结构 parent 全部存在于同一 node 表。

| 参数 | DTB bytes / SHA-256 | DTC / parser nodes | topology | ranges / harts / IRQ | orphan parent | digest |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| `-m 256M -smp 1` | [5044 bytes](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/platform-inventory-node-retention/evidence/qemu-virt-256m-1.dtb) / `271e84c1e115a400258c78afe581d32106f1176cd3422395725859a648217aba` | 31 / 31 | 12 | 18 / 1 / 12 | 0 | `011efd8090da3490f032013d09199aa11055f5771311155ff83d30e0597aceca` |
| `-m 1G -smp 4` | [8140 bytes](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/platform-inventory-node-retention/evidence/qemu-virt-1g-4.dtb) / `952f4b4dfc4892b9e7b20be74f26611690fa5d20baf1d5e6280a3ad54b40c7c1` | 40 / 40 | 15 | 18 / 4 / 12 | 0 | `0f116e36654ac60839d3e2f4e016e47ad134641b3aeeddf202b23f8af943ecc3` |

两种配置各有 1 RAM range（256MiB / 1GiB）、8 virtio-mmio transport、1 UART、1 TimerIpi、5 个 `MmioOther`；interrupt controller 分别 2 / 5。上述仅证明导出 DTB 的 parser 对账，不是 guest boot、virtio config/self-description、driver 消费、硬件分配一致性或 all-hart schedulability 证明。

## 分拆的既存债务

带 `reg` 的未知 compatible 原本就被 `classify` 归为 `MmioOther`，`device::adopt_inventory` 对其不建 PhysicalDevice，也未给出 D121 的显式 ownership `Unsupported(reason)`。本轮只修复 IRQ-only 漏保存及 topology closure；reg-bearing unknown 的统一 admission/ownership 应作为独立改动处理，不能借本 change 扩展 device authority 范围。
