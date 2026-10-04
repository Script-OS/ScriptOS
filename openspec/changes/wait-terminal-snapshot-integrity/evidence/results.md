# WaitSource Terminal snapshot 修复验证（2026-10-04）

`next_ordinary_sequence` 在 direct publication、generic preflight、batch preview 与 prepared-freeze 重验中统一拒绝普通序号进入保留值 `u64::MAX`。`publish_readiness_exact` 原有 MAX 拒绝保持不变；`consume_readiness_exact` 现在拒绝消费 MAX，因此 ordinary ACK 不能清除合法 Terminal level。失败发生在 source、WaitEntry、registration 或 wake 发布之前。

定向回归从 `MAX-2` 验证最后一个合法普通序号 `MAX-1`，再检查 direct/preflight、exact 外部发布、普通 batch、freeze 后 batch 均拒绝且 source、wait、registration 完全不变。合法 Terminal 随后唤醒唯一等待者，MAX ordinary ACK 失败且不改状态，同 level retry 不重复唤醒，最终 result、destroy 和 generation 复用保持原顺序。另一回归在 prepared-freeze preview 后将 source 推进到 `MAX-1`，重验拒绝且不发布。Device ACK 仍先校验 Armed/pending claim 和 exact source；Audit Drain 仍用普通 source 发布/消费，均无独立序号 authority 需要修改。测试使用内部 source seed，不证明自然运行中会耗尽序号，也不证明 guest 可以绕过 typed caller gate。

- `CARGO_TARGET_DIR=/tmp/scriptos-wait-terminal-target CARGO_INCREMENTAL=0 RUSTC="$(rustup which rustc --toolchain stable)" rustup run stable cargo test --locked --offline -p sos-kernel --lib wait::tests`：57 passed，0 failed，复跑新增 external exact 边界后仍为 57 passed。
- `rustup run stable rustfmt --check --edition 2021 crates/sos-kernel/src/wait.rs`：RC0。
- 初次按 crate 默认 linker 构建 `sos-kernel-formal-c3`：RC101，缺少 formal linker 定义的 `__formal_*` 符号；这是构建命令选择错误，未生成正式 ELF。随后按 `crates/boot/verify-formal-abi.sh` 的 formal kernel 参数，以 `nightly-2026-07-20`、`targets/scriptos-rv64.json`、`build-std=core,compiler_builtins`、`formal-linker.ld` 及 `formal-c3,c4-memory-import` 构建：RC0，ELF 2,447,672 字节，SHA-256 `fca0e3c8af8e5ace6288ce5ee6661b854b54d35cc35386c9fbc9aa671ec2d057`。编译警告来自未修改代码。
- `openspec validate wait-terminal-snapshot-integrity --strict --no-interactive`、`git diff --check`：RC0。

构建目标为独占 `/tmp/scriptos-wait-terminal-target`，峰值约 540 MiB，记录摘要后清理。本轮没有执行修复后的 guest/QEMU 或完整 formal ABI 验收；host 机制回归和目标构建不代签 C5 运行。
