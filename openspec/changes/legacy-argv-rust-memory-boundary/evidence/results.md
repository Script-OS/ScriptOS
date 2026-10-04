# 保留 argv Rust 访存边界验证（2026-10-04）

`RawVaMem` 现为 `cmd` 模块私有类型；外部安全代码不能直接构造读取器。四个裸地址包装器 `argc_at`、`arg_at`、`argc`、`arg` 均为 `unsafe fn`，其安全条件明确包括映射、初始化、无回绕、单一 allocation、借用期间不写与返回引用的寿命。公开 `VaMem` 的借入存储解析接口保持 safe；原 `FakeBlock` 持有实际字节存储。ZST 读取器本身不能证明地址或 `'static` 寿命。PM 在 `handle_exec` / `handle_run` 中先扫描并写完整 argv，再创建/launch，命令入口收到 GO 后才读；legacy app 块在进程存续期间保留，后续写者不得修改活跃 argv 引用。

在独占 `/tmp/scriptos-argv-rust-boundary-target` 上以 stable rustup `rustc` 运行 `cargo test --locked --offline -p apps --lib --test cmd_tests --test line_edit_tests`：43 个 cmd 与 9 个 line-edit host 测试通过。另以同一编译出的 `libapps-*.rlib` 编译两份 `#![forbid(unsafe_code)]` 外部代码：直接 `use apps::cmd::RawVaMem` 被 E0603 私有类型拒绝；安全调用全部四个裸包装器被 E0133 unsafe 调用拒绝。构造的源文件与工件都位于临时目录，未执行固定地址读取；原借入块解析在上述 cmd tests 中仍可安全执行。

30 个实际命令 bin 的 75 处 `argc`/`arg` 调用都位于 GO 之后且带有紧邻的 `SAFETY` 注释。`ws_id_arg` helper 也声明 unsafe，由 GO 后的分发显式调用。逐文件检查没有其它可直接构造的 raw reader 或安全裸地址转发器。首次 RV64 全体 bin 构建选中了 PATH 的 Homebrew rustc，因缺少目标 `core` 而 E0463；指定 `RUSTC="$(rustup which rustc --toolchain stable)"` 后，以 `cargo build --locked --offline --release --bins --target riscv64gc-unknown-none-elf` 构建全部目标：RC0。专用 target 峰值 28,548 KiB，验证后清理。随后将 `ws_id_arg` helper 自身改为 unsafe，定向重建 `ws`：RC0，独立 target 26 MiB 也已清理。`rustfmt --check`、OpenSpec strict 与限定 diff 检查通过。

本轮 host/构建证据不代签 guest/QEMU、真实错误地址访问、正式 Native StartupData 或 C5 普通 `/app`/`/deps` 链。依据 [Rust `read_volatile` 的安全条件](https://doc.rust-lang.org/stable/core/ptr/fn.read_volatile.html)与 [`from_raw_parts` 的借用条件](https://doc.rust-lang.org/stable/core/slice/fn.from_raw_parts.html)；volatile 不消除真实映射与别名义务。
