# 计数结果完整性：修复后收据

本项只修改 `crates/boot/check-architecture-debt.sh` 的计数阶段。`wc -l` 直接读取同一批匹配行，脚本先检查其退出状态，再接受完整十进制非负且当前 POSIX `test` 可比较的结果。失败按类别和 `wc`、`parse` 或 `range` 阶段返回 RC2；原 12 类规则、过滤、baseline 和状态比较未变。

[manifest.json](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/architecture-debt-count-result-integrity/evidence/final-count-result/manifest.json) 记录脚本 SHA-256 `45f76a84bbbc39ede87014d61bba02a5bb64d2b3f75ca2d93d2ed6ffc54c2365`、baseline SHA-256、15 个外部 fixture 的 argv/注入/预期与实际 RC，以及两次真实仓库执行的输出哈希。[原始输入和输出](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/architecture-debt-count-result-integrity/evidence/final-count-result/inputs-and-results.tar.gz) 保留每次 fixture 的脚本、baseline、probe、必要 shim、stdout/stderr，并保留真实 default/details 的完整 stdout/stderr；归档 90 个普通文件、61771 字节，SHA-256 `3fceb09fb56f9c21ed49e9e48e781412060b64ac06fff08643642ad1b8370708`。fixture 均在仓库外独立目录运行，不修改生产扫描输入。

15 个 fixture 全部符合预期：有匹配且 limit=0 时 default/`--expect-zero`/`--details` 均 RC1；无匹配时 default 与 `--expect-zero` 均 RC0；`wc` 返回2而输出为空或 `0` 在两种模式下均 RC2；`wc` 成功但输出空、`1x`、超出 shell 比较范围的十进制数均 RC2；可比较的十位十进制数正常进入原阈值比较并 RC1；原 `rg` 与分类 `awk` 错误仍 RC2。所有计数错误都没有该类别的成功状态或整体通过/归零结语。

真实 `sh crates/boot/check-architecture-debt.sh` 和带 `--details` 的运行均 RC1，仍报告 `pid_message_ipc=808/800`、`raw_hpa_gpa=624/610`。`sh -n`、限定 `git diff --check` 与本 change 的 OpenSpec strict 通过。本项没有运行 formal ABI/ELF、签名 raw、QEMU 或 C5 guest；正式 profile 与真实架构债务依原项目继续处理。未产生 Cargo 构建目录。
