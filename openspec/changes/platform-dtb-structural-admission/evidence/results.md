# DTB 结构准入修复证据

## 改动与验收

- 在 `crates/hivebase/src/platform.rs` 原 parser 中要求单一空名 root，拒绝 root 关闭后的第二棵树；`FDT_END` 仅在 root 完整关闭后接受，且 token 必须恰好结束 `size_dt_struct`。
- node name 后的 alignment padding 必须全零。reservation map 通过同一个有界 inventory 收集；每条新记录与先前 map 记录逐对比对，重叠返回 `InvalidRange`，地址 end 仍使用 checked arithmetic。
- property padding 仅按声明 len 对齐，不核验填充值。冻结的 QEMU DTB 实测不满足 DTSpec §5.4 的零填充要求，记录在下方“规范偏差”；本 change 不声称该项格式合规。
- 回归覆盖双 root、非空 root 名、`FDT_END` 后隐藏结构、重复 `FDT_END`、root 关闭后 `FDT_NOP`、非零 node padding、重叠 reservation map；现有 block 重排测试及带真实 QEMU DTB 的整组 parser 测试均通过。

## 实际验证

标准工作区命令 `cargo test --locked --offline -p hivebase --lib platform::tests` 在 host target 失败于依赖 `sbi-rt`：该依赖的 inline asm 使用 RISC-V `a0`–`a7` 寄存器。沿用审计中用于编译原 `platform.rs` 的 host harness manifest，以 `aarch64-apple-darwin` target 编译和执行：

```text
SCRIPTOS_QEMU_DTB=/Users/lordcasser/workspace/projects/ScriptOS/target/os-review-20261003/platform-root/qemu-virt-256M-1.dtb
CARGO_TARGET_DIR=/tmp/scriptos-platform-dtb-admission-target
CARGO_INCREMENTAL=0 cargo test --manifest-path target/os-review-20261003/platform-host/Cargo.toml \
  --target aarch64-apple-darwin --offline --lib 'platform::tests::' -- --test-threads=1
```

结果：`19 passed; 0 failed`，包含真实 QEMU DTB 解析、parser 原有重排测试和新增 malformed-structure 回归（含 root 结束后的 NOP 拒绝）。共享 crate 产生 5 条既有 dead-code warning。

实施时曾短暂将 property padding 也设为零值准入；同一真实 QEMU DTB 的 parser 测试因此以 `InvalidStructure` 失败。遵照规格审计与项目当前启动输入的冲突决策，最终实现移除此项填充值检查并重跑 19 项全绿。临时独占 target 峰值约 94 MiB，之后以 `cargo clean --manifest-path target/os-review-20261003/platform-host/Cargo.toml --target-dir /tmp/scriptos-platform-dtb-admission-target` 删除；workspace 现有 `target/` 未清理。

## 规范偏差与后续债务

官方 DTSpec §5.4 要求 FDT_PROP 的 value 后至下个 4-byte 边界填零。实际导出文件 `qemu-virt-256M-1.dtb` 的根 `compatible` 属性为：

| 项 | 原始值 |
|---|---|
| 结构块起点 | blob offset 56 (`0x38`) |
| FDT_PROP token | blob offset 96 (`0x60`), token 3 |
| big-endian `len` | offset 100 (`0x64`), value 13 (`0x0000000d`) |
| big-endian `nameoff` | offset 104 (`0x68`), value 6 (`compatible`) |
| value 范围 | `[108, 121)` (`0x6c..0x78`) |
| value hex | `72 69 73 63 76 2d 76 69 72 74 69 6f 00` (`riscv-virtio\0`) |
| padding 范围 | `[121, 124)` (`0x79..0x7b`) |
| padding hex | `71 65 6d` (`qem`) |
| 下一 token | offset 124 (`0x7c`), FDT_PROP (3) |

property `len=13` 不包含这三个字节；下一属性另有独立 token 和 value。`dtc -I dtb -O dts` 能解码导出文件，原 parser 也能接纳，但输入 padding 与 DTSpec 文字要求不一致。当前 change 按项目运行输入保留解析兼容性，不引入 QEMU 特例或篡改 DTB。调查/修复 QEMU 导出中的零 padding 偏差属于独立债务，不由本 change 扩展处理。

## 范围声明

此证据只确认原 bounded parser 的本地格式准入和所列回归；不签署 BOOT-1、签名链、完整资源矩阵、guest 启动或实际设备消费。既有 `openspec/changes/README.md` 有并行改动，本 change 未编辑该索引。
