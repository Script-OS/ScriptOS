# BP2 初始 Blueprint 的生产构建输入（2026-10-20）

`build-m1-machine.py --initial-blueprint DIR` 可从外部目录读取 `assembly.bin`、`configuration.bin`、`selection.bin` 三份不可变输入，复制到本次新建的 `INPUTS/initial-blueprint`，记录原件与副本的长度/摘要并在每次后续构建调用前复核。`prepare-kernels` 与 `assemble-source` 都从同一三份字节推导 Selection ObjectId，构造同一 SYSTEM assembler root；后阶段仍对前阶段的原 root provenance 和 local kernel source 逐字复核。最终 raw image writer 使用同一份记录，并要求 assembler 已签 locator 等于所预置 Selection 的 RawStore ObjectId。缺任一文件立即拒绝；未传参数保持空 locator 与无 seed。

定向验证：`cargo test -p packaging --bin build-m1-machine initial_blueprint_input_is_optional_and_all_or_none` 1 项通过；Python 源码编译和 `--help` 通过；`git diff --check` 通过。此片没有真实三记录输入，未运行完整双阶段生产构建或 Guest；已存在的 raw image 两遍测试负责有效记录与实际 Package Ref 序列的验证。

机器仍独立选择 `native-content` fixture，正式构建脚本也尚未把已签 service-loader 候选包纳入 catalog/source/Selection。这个输入接点不批准目标或产生可启动 loader，BP2/BP3/M1 继续开放。
