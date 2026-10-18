# 默认 Kernel ABI metadata revision

2026-10-18，`FORMAL-DEFAULT-KERNEL-ABI-PIN-01`，基底 `dff4b4aba19d31ac4e05c871cedbb60b12d0ced0`。

默认 `sos-kernel` 由 `main.rs` 的 `global_asm!` 将 Shared 的 `KERNEL_ABI_REVISION` 注入 `entry.S` 的绝对符号；当前值为23。原验证器对同一个默认 ELF 却写死12。本片只把该期望改为从 Shared 唯一的十进制 const 声明取值，以现有 awk 格式化16位hex，再交原 `expect_absolute_symbol`。缺失或重复声明使现有 `set -eu` 下的赋值失败。其余七项 metadata 检查与脚本其他字节不变，无新增工具、依赖、构建入口或旧major兼容。

## 实际验证

不可变本地证据根为 `target/evidence/m1-20261018/default-kernel-abi-pin-design-v1/`。`scope-v1.json`、`implementation-plan.md` 与未应用 draft 先固定范围，并与独立 review 对齐；原 before/after/patch 保留。

`default-build-v1/` 以原脚本默认 producer 的精确 argv 构建：stable Cargo/Rustc、`build -p sos-kernel --release --target riscv64gc-unknown-none-elf`、原 linker/panic RUSTFLAGS、默认 features；只添加新 owned Cargo target、jobs2/incremental0 与 offline 环境。原编译RC0，14.547s，全部713输入前后稳定。fresh公开 ELF1493592B / `42538a43aafb36c17f2510ff3b7523b0ed83346eb34a61982686bc7d6f5e5b55` 与原 .d10385B / `ee8e132fa94ea8b059eea48cf3878d48a338d95d9e807fe461514eae6174b0de` 已复制保存；原命令、工具版本/二进制pins、stdout/stderr与receipt一并保留。

`metadata-gates-v1/` 从当前脚本逐字抽出默认 ELF 的完整八项metadata段，以保存的真实ELF执行，RC0；其 `SOS_KERNEL_ABI_REVISION` 实际为 `0000000000000017`。同一真实nm文本仅将该行改为22、12或删除，三项均RC1，并由原精确谓词报该符号不匹配。另只替换 Shared 声明输入为缺失或重复，均RC1。负控没有patch ELF；声明夹具只验证读取基数，不是Rust编译输入。完整脚本的 `sh -n` RC0，713源、ELF和nm工具前后不变。所有负控属于期望拒绝，不能误记为未修复的产品失败。

## 验收边界

本片只验收默认Kernel revision来源与上述准确八项metadata检查段。不宣称完整 `verify-formal-abi.sh`、默认Kernel运行合同、C3/C4资源门、Guest或M1完成，也不重签前一Native23 wire矩阵。Shared/main/entry、其他metadata、原55+新增root名单和全部预算均未变。最终差分、只读权威、完整输入与实际验证统一由本地 `final-candidate-v1/index.json` 绑定，独立review完成记录以精确CAS追加。结束后仅清理本片已结束的owned缓存，保留上述saved ELF/.d和原日志。
