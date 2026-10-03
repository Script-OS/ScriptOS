# 网络逐项审计证据

对应[26项报告](../../20261003-network-channel.md)，基线 `3da143bd84b2b390bc6a36694a26a79b03cc0d40`。五项P2提案均PROPOSED，25项实施任务未执行。

- `baseline.json`：执行前24项输入SHA（19项源码/Cargo、5项工作树设计）与34项foreign tracked SHA；`publication.json`记录只属于本轮的三个README/plan插入块及HEAD候选摘要。
- `inventory.json`：17个真实test声明、feature/build/consumer清单；声明行指`#[test]`属性，其后是fn。Atlas为局部结构导航，cached line不能用于编辑。
- `execution-summary.json`：固定absolute stable RUSTC/RUSTDOC的第二轮；17项唯一host tests通过。首轮及第二轮原件均在zip，重复不增覆盖；cargo build/toolchain命令不计测试。
- `observer.rs`、`observer-runner.py`、`observation-execution.json`、`observations.json`：最终14条；13条actual unchanged-net-rlib方法，1条source-derived reduced初始化序列。modeled MMIO和owned backing不是实际NIC、guest或ordinary用户接口。两个RTT样本只执行TX/RX primitives。
- `raw-execution.zip`与`raw-execution-members.json`：48个原件。分组保留首轮Homebrew-rustc构建、固定rustc重跑、首次E0514链接失败、第一次primitive观察和最终modeled-init观察。首次link源码SHA可与primitive组原observer交叉核对，未覆盖历史源码。未归档完整继承环境或构建产物；环境记录仅明确Rust/Cargo overrides，不能冒称最小洁净环境完整复现。
- `source-slices.json`：32段当前物理坐标/全文SHA/相关源码文本；`documentation-context.json`为10个当前工作树文件的相关段落，含并行未提交D139输入。冻结上下文不成为第二份规范，不表示本commit单独交付完整M1设计。
- `external-context.json`：OASIS primary VirtIO规范URL及使用范围；未复制外部整页，也不从旧注释推导当前QEMU实测。
- `cleanup.json`：两项owned Cargo缓存共14248KiB和555528-byte observer已删；原日志、source与metadata保留，不清理他人缓存。
- `validation/`：六条OpenSpec strict原命令/日志与RC。`manifest.json`绑定成员、提案及报告SHA；`verify.py`只对账，不运行测试或删除文件。

可运行 `python3 openspec/changes/poc-to-target-cutover/reviews/evidence/network-channel-20261003/verify.py`。源码切片取原Git基线验证；`--current`另核当前19个不可变输入、foreign修改反向对账、cleanup与PROPOSED任务状态，后续正式apply可能使该当前状态检查不再适用。不要重跑publisher清理脚本来代替复核。
