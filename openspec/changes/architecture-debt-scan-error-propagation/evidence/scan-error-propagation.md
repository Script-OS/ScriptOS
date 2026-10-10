# 架构债务扫描错误传播验证

原始审计 [G09–G17](../../poc-to-target-cutover/reviews/20261005-architecture-debt-gate.md)区分扫描错误与真实债务超限。修复仅处理 `check-architecture-debt.sh` 的 `rg` 返回状态；formal verifier 在 `set -eu` 下直接调用该脚本（`verify-formal-abi.sh` 第 2998 行），因此 checker 的非零结果会阻止后续 gate 成功。未运行完整 formal build/signing 链。

## 外部宿主 shim

通过临时 PATH 中的 `rg` shim 替换扫描工具，原 checker argv 与 pattern/scope 保持不变。每个模式都分别运行 default 与 `--expect-zero`：

| shim `rg` 状态 | default | `--expect-zero` | 观察 |
|---|---:|---:|---|
| 1，无匹配/空 stdout | RC 0 | RC 0 | 保持正常空扫描行为；仅此路径可打印原归零/无增长结语。 |
| 0，一条 `pid_message_ipc` 匹配 | RC 0 | RC 1 | 分别按原 baseline 与零阈值处理。 |
| 2，空 stdout、stderr 报错 | RC 2 | RC 2 | stderr 保留 shim 原因并给出 `category=legacy_syscall rg_status=2`；无类别结果或整体结语。 |
| 2，部分 stdout、stderr 报错 | RC 2 | RC 2 | 不计入/打印部分命中；保留原错误与类别状态；无整体结语。 |

shim 在独立临时目录创建和删除，没有进入仓库扫描范围。

## 真实读取错误与工作树

在 `crates/` 中临时创建含 `ProcessContext` 的 `.rs` 文件并设为 mode `000`；真实 checker 按原 `-g '*.rs'` 扫描时，首类 `rg` 报 `Permission denied (os error 13)`。修复后 checker RC 2、stdout 为空，stderr 保留 rg 诊断及 `category=legacy_syscall rg_status=2`。文件权限恢复为 `0600` 后删除 fixture。

工作树真实命令在修复后各运行一次：

- `sh crates/boot/check-architecture-debt.sh`：RC 1，stdout 1302 bytes，SHA-256 `920b8642d531842fd96ecb83a858aa2c93bd81105979cdf31d2f22cbc1499270`；仍报告 PID/Message `847/819` 与 raw HPA/GPA `626/610` 两类 `REGRESSION`。
- `sh crates/boot/check-architecture-debt.sh --details`：RC 1，stdout 234663 bytes，SHA-256 `fe2ff964ba9f24c771a05715d6902bc9833255bc34646f9e174a25323a2de4c5`；完整真实stdout/stderr分别保存在[default输出](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/architecture-debt-scan-error-propagation/evidence/real-default.stdout.txt)/[details输出](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/architecture-debt-scan-error-propagation/evidence/real-details.stdout.txt)及对应stderr文件；当前逐条命中输出仍保留，超限分类不变。

本项没有运行全量 formal verifier、签名、QEMU 或 Cargo；未改 baseline/pattern/scope/runtime，也没有为通过扫描改动真实债务源。
