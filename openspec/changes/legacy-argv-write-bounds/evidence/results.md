# PM argv 写入边界修复验证（2026-10-04）

生产修改只在 `service_pm.rs::argv_scan`：源区每个非空字符串必须在 `len` 内遇到 NUL，最终头、指针和源长度用 checked arithmetic 核对 `ARGV_MAX`。`handle_exec` 和 `handle_run` 原调用均先扫描、失败回 `InvalidArg`，再进入分配/写入/launch；boot shell 仍直接写 argc=0。当前 `service_shell::append_exec_argv`、原 service-shell `CMD_RUN` 编码以及 apps `run` 转发都写末尾 NUL，不需要格式迁移。

`python3 openspec/changes/legacy-argv-write-bounds/evidence/proof.py`：RC0，一次执行。脚本逐字从当前 PM 源码提取扫描和写入两个完整函数，只把 volatile VA 原语替换为安全、越界会 panic 的 host `Vec/RefCell` 接缝；不复制扫描器。观察：

| 输入 | argc | 写入次数 | 区外 guard |
|---|---:|---:|---|
| 1016 字节全非零 | 拒绝 | 0 | 完整 |
| 同长末尾 NUL，总输出恰 1024 字节 | 1 | 1024 | 完整 |
| 1017 字节末尾 NUL，超限 | 拒绝 | 0 | 完整 |
| 空输入 | 0 | 4 | 完整 |
| 空段及两个合法字符串 | 2 | 16 | 完整 |
| argc 16 / 17 | 16 / 拒绝 | 100 / 0 | 完整 |
| `off+len` 溢出或越过源块 | 拒绝 | 0 | 未触发写入 |
| `alpha\0beta\0` | 2 | 23 | 完整；字符串和首个绝对指针回读一致 |

首次 `rustup run stable cargo build --locked --offline --release --bin service-pm`：RC101。主机 PATH 的 `/opt/homebrew/bin/rustc` 被 Cargo 选中，其 sysroot 没有对应 riscv64 `core`；这是构建环境选择错误，尚未编译 PM。随后在 `crates/sos-services` 以 `CARGO_TARGET_DIR=/tmp/scriptos-pm-argv-target CARGO_INCREMENTAL=0 RUSTC="$(rustup which rustc --toolchain stable)" rustup run stable cargo build --locked --offline --release --bin service-pm` 重跑一次：RC0，stable 1.98.1，`riscv64gc-unknown-none-elf`，release/O2，139324 字节 flat binary，SHA-256 `ff11d30c543580c3ccd51f740863b2036df7825c2f0e570e9b1bdf668c2dae27`。21 条 `shared` dead-code 告警属于未改代码。构建专用 target 为 26 MiB，验证后删除。

`openspec validate legacy-argv-write-bounds --strict` 和 `git diff --check` 均 RC0。原审计的修复前观察保存在 [command-frontend-20261004](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/command-frontend-20261004/README.md)，不能当作修复后通过。本轮没有执行 PM guest/QEMU 或正式 C5 用户链；host 接缝只证明扫描/写入算法和模拟内存边界，交叉构建只证明本次 PM 工件可构建。
