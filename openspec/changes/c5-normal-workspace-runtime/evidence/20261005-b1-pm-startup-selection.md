# B1 M1 PM 本地 roster 输入与 ELF 消费

状态：B1 2.2/2.3 的局部 PM producer/consumer 合同；完整机器启动仍开放。

M1 的两个本地 PM 使用同一 Native ELF。机器批准的 RootImageBytes 中，StartupData v2 只携带一个 `system` 或 `normal` argv，分别选择九根或四根本地表。packaging 从 ELF 生成相同 PackageRevision、不同的 RootImageBytes，并在 `encode_approved_m1_boot_source` 编码前核对 PM Entry/Ready、无环境/无 provisioning、唯一 argv 与本地 root 数、已批准 image digest 及逐项 permit/clock grant 表。该 argv 不铸造身份或授权；机器 profile 和本地 bundle 才批准初始 handles。PM 在任何 clock、Ready 或 permit trap 前拒绝缺失/未知参数；随后只消费本 VM 的 `root_count-1` 个 permit 和 slot `root_count` 的 clock。

验证（2026-10-05）：

- `CARGO_TARGET_DIR=/tmp/scriptos-m1-pm-runtime-target cargo test -p shared --lib m1_pm`：1 passed。
- `CARGO_TARGET_DIR=/tmp/scriptos-m1-pm-runtime-target cargo test -p packaging --lib`：145 passed，8 ignored，0 failed；真实 ELF 用例默认 ignored，已用下面的实际 ELF 单独运行。
- `CARGO_TARGET_DIR=/tmp/scriptos-m1-pm-runtime-target cargo test -p scriptos-system-services --bin scriptos-pm --features m1-boot`：4 passed；normal 三个、SYSTEM 八个 permit 的完整 mock trap 顺序和无效输入早拒绝均覆盖。
- 同一 PM test target 以 `--features m1-boot,c4-memory-import` 运行：4 passed，说明当前 MM feature 合并时 PM 仍选择 M1 本地窗口。
- 同一 PM test target 分别以默认配置、`--features c4-memory-import` 回归：各 7 passed。
- 按 `crates/boot/verify-formal-abi.sh` 中正式 Native codegen/linker flags 交叉编译，实际命令如下，exit 0。所得 ELF 43,648 bytes，SHA-256 `787579bc7c6e31e43ae7f28b24e5605613bfc9554ce4867bb9883c0d51bba8d7`。

  ```sh
  CARGO_TARGET_DIR=/tmp/scriptos-m1-pm-runtime-target \
  RUSTC=/Users/lordcasser/.rustup/toolchains/nightly-2026-07-20-aarch64-apple-darwin/bin/rustc \
  RUSTFLAGS='-Zunstable-options -C panic=immediate-abort -Z emit-stack-sizes=y -C jump-tables=no -C link-arg=-pie -C link-arg=--no-dynamic-linker -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none -C link-arg=-Tcrates/runtime-native/linker.ld' \
  rustup run nightly-2026-07-20 cargo build -Z json-target-spec \
    -Z build-std=core,compiler_builtins -Z build-std-features=compiler-builtins-mem \
    -p scriptos-system-services --release --target targets/scriptos-rv64.json \
    --features m1-boot --bin scriptos-pm
  ```

- 将该 ELF 指给 `SCRIPTOS_M1_PM_ELF=/tmp/scriptos-m1-pm-runtime-target/scriptos-rv64/release/scriptos-pm`，运行 `CARGO_TARGET_DIR=/tmp/scriptos-m1-pm-runtime-target cargo test -p packaging --lib m1_pm_real_elf_converts_to_both_local_startup_images -- --ignored`：1 passed；实际 ELF 可转换成两份不同的 canonical 启动 image。此 host 用例用测试 provenance key/字段，不能代替生产来源批准。
- `git diff --check` 与 `openspec validate c5-normal-workspace-runtime --strict`：通过。

尚无把此 ELF 和真实 build provenance 接入 machine manifest 的完整 root/初始 grant producer；MM、Audit、seed、九 raw domain、两 kernel 私有 handoff、资源预检及 guest 启动未完成。B1 2.2/2.3 不勾选。本片的 cross 成功只证明 PM ELF 可构建，host 转换只证明 ELF→PM plan/image；均不等于已运行两 VM。

## Seed terminal 的 PM 边界补正

2026-10-05 复核发现：旧 PM 循环把任意 permit terminal 都转为 `process_exit_declare(ProviderDead, PermitTerminal)`。在 M1，索引 3 起是 WorkspaceSeed；其 terminal 不表示 Foundation PM 死亡。现在 M1 PM 只在 Foundation permit terminal 时保留旧退出路径；seed terminal 跳过 StartCommit，继续观察后续固定 seed，并保持 PM 自身存活。未在 terminal 分支调用 Close：当前 kernel 的 typed boot-permit Close 要求目标 root 已有 live start，未启动失败 seed 不符合该前置。该行为不制造成功、Ready 或额外授权。

验证使用独立 `CARGO_TARGET_DIR=/tmp/scriptos-m1-seed-pm-target`：

- `cargo test --manifest-path crates/system-services/Cargo.toml --features m1-boot --bin scriptos-pm`：7 passed，包括两侧 seed terminal 和 Foundation terminal 分支。
- 同命令以 `--features m1-boot,c4-memory-import` 运行：7 passed；默认配置：7 passed。
- `cargo fmt --manifest-path crates/system-services/Cargo.toml -- --check` 与 `git diff --check`：通过。
- 按上文正式 Native flags 重新交叉编译 `--features m1-boot --bin scriptos-pm`：exit 0，当前 ELF SHA-256 `27a5ca7132fe752e158a68709b3bbdb827a8ef01dfc50fb1111c272a76a265ea`。

这只纠正 PM 自身的错误退出。当前 `boot_generation_ledger::commit_root_start_failed` 仍将任意非 PM root 失败记为全代 `Unhealthy`，并 terminalize 所有未启动 permits；当前 typed Close 仍拒绝未启动失败 seed。B1 2.3 必须在同代 signed entry 分类的实际 kernel consumer 中完成局部依赖失败、观测释放与 D90 owner 回收；此处 host mock 和交叉编译不构成真实 kernel/guest 验收。
