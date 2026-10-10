# B1 M1 PM complete root artifact

状态：B1 2.2 的局部 producer 交付；2.2/2.3/2.5 保持开放。

## 构建与批准边界

`build_m1_pm_root_artifact` 在既有 `C3SystemRootArtifact` owner 中，从同一 PM
ELF 生成两侧的 RootImagePlan、RootImageBytes、ExecutionContext、InitialHandlePlan
和 build provenance，再用 `m1_pm_machine_boot_root_profile` 核对后返回。局部 PM
固定 index 0、image object 3、无依赖、唯一 PM genesis；其 StartupData 必须为
NoEnvironment、无 provisioning、唯一 `system` 或 `normal` argv。两侧 package
revision 相同，image 与 grant plan 不同。

QEMU 的唯一 typed machine input 现在明确批准以下数值，而非从测试 fixture 或
调用方给定的 profile 反推权限：

| 字段 | SYSTEM | normal |
|---|---:|---:|
| 本地 root count | 9 | 4 |
| initial handle count | 10 | 5 |
| ProcessSelf slot | 0 | 0 |
| 按本地 index 排列的 RootStartPermit slots | 1–8 | 1–3 |
| BootMonotonicClock slot | 9 | 4 |
| grant policy revision | 4 | 4 |
| launch timeout ticks | 120000000000 | 120000000000 |
| 每 handle deadline window ticks | `u64::MAX / 2` | `u64::MAX / 2` |

launch window 对应现有 QEMU 有限的 12000 秒窗口（10 MHz），并非旧注释所写的
120 秒。M1 revision 4 与历史 C3/C4 的 revision 2/3 不同。ProcessSelf 使用既有
snapshot 权限/budget 1，clock 使用 ReadNow 权限/budget 1；只有 clock 发布既有
BootMonotonicClock machine facet，其余 slot publication 为 None。机器表是
const array/static slice，逐 handle policy 构造不使用 allocator，可被正式 boot
和 kernel 的 no_std include 消费。旧 C4 表仍只属于旧 generation；M1 表从本地
root count 构造，不截取旧十一根表。

profile projection 按 exact intent、plan digest、machine deadline/publication、
revision、launch window、argv、Entry/Ready、provenance 和原有 context/plan
合同拒绝不一致输入。它只产生数据 profile，不签发启动权限；完整机器 manifest
仍须以真实 build provenance 批准两侧整组 artifact。

## 验证

输入基线为 `d6c0702992ffb36f0cb77b4de3ce2aef97ca8383` 加本片 worktree；精确产品
文件 hash、ELF hash 和构建输出见 [receipt](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261005-b1-pm-root-artifact-receipt.json)
及 [日志归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261005-b1-pm-root-artifact-logs.tar.gz)。

- `cargo test -p packaging --lib --locked --offline`：147 passed，9 ignored，0 failed。
  新测试包含两侧 exact slot window 与 clock facet、非零 digest/index 边界；artifact
  同 package/different image+plan；拒绝反侧模式、旧七/十一根 profile、混用 argv、
  canonical 旧 revision plan（已重新计算 digest 并重绑 policy）、更改 deadline、
  非 canonical image object。
- actual PM ELF 的专用 ignored test：1 passed，155 filtered；同一实际 ELF 跑上述
  两侧完整 artifact 和拒绝语料。该 host 测试使用 fixture signing/provenance，
  不代表生产 trust chain。
- 固定 `nightly-2026-07-20` PM RV64 cross：exit 0；ELF SHA-256
  `27a5ca7132fe752e158a68709b3bbdb827a8ef01dfc50fb1111c272a76a265ea`。
- 同一机器输入的正式 boot 和 kernel no_std cross：均 exit 0。对应 ELF SHA-256
  分别为 `525ac8d74d8f50e771a8617e02e24e9f1c0b8612f7080eddba4cc531f003c783`
  和 `3d7b9bd69d3ce2ebc7964bb0fa377fecaf506b982ea049e6c432cedc7d7fef4a`。
  这两次构建使用现有 C4 formal feature，验证共享机器输入无需 allocator；并非
  M1 双 VM 构建或 guest。
- `rustfmt --edition 2021 --check`（本片两产品文件）、`git diff --check` 和
  `openspec validate c5-normal-workspace-runtime --strict`：通过。

交叉编译使用独立 `CARGO_TARGET_DIR=/tmp/scriptos-b1-pm-artifact-target`，固定
`RUSTC` 为本机该 nightly 的 rustc。全部构建为 `--locked --offline`，未安装依赖。
精确命令：

```sh
CARGO_TARGET_DIR=/tmp/scriptos-b1-pm-artifact-target \
RUSTC=/Users/lordcasser/.rustup/toolchains/nightly-2026-07-20-aarch64-apple-darwin/bin/rustc \
RUSTFLAGS='-Zunstable-options -C panic=immediate-abort -Z emit-stack-sizes=y -C jump-tables=no -C link-arg=-pie -C link-arg=--no-dynamic-linker -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none -C link-arg=-Tcrates/runtime-native/linker.ld' \
rustup run nightly-2026-07-20 cargo build -Z json-target-spec \
  -Z build-std=core,compiler_builtins -Z build-std-features=compiler-builtins-mem \
  -p scriptos-system-services --release --target targets/scriptos-rv64.json \
  --features m1-boot --bin scriptos-pm --locked --offline

SCRIPTOS_M1_PM_ELF=/tmp/scriptos-b1-pm-artifact-target/scriptos-rv64/release/scriptos-pm \
cargo test -p packaging --lib \
  c3_system_boot::tests::m1_pm_real_elf_builds_both_complete_root_artifacts \
  --locked --offline -- --ignored --exact

CARGO_TARGET_DIR=/tmp/scriptos-b1-pm-artifact-target \
RUSTC=/Users/lordcasser/.rustup/toolchains/nightly-2026-07-20-aarch64-apple-darwin/bin/rustc \
RUSTFLAGS='-C link-arg=-Tcrates/boot/linker.ld -C panic=abort -Z emit-stack-sizes -C jump-tables=no -C llvm-args=--enable-machine-outliner=never' \
rustup run nightly-2026-07-20 cargo build \
  -Z build-std=core,compiler_builtins -Z build-std-features=compiler-builtins-mem \
  -p boot --release --target riscv64gc-unknown-none-elf \
  --features formal-c3,c4-memory-import --bin boot-formal-c3 --locked --offline

CARGO_TARGET_DIR=/tmp/scriptos-b1-pm-artifact-target \
RUSTC=/Users/lordcasser/.rustup/toolchains/nightly-2026-07-20-aarch64-apple-darwin/bin/rustc \
RUSTFLAGS='-Zunstable-options -C panic=immediate-abort -Z emit-stack-sizes=y -C jump-tables=no -C link-arg=-pie -C link-arg=--no-dynamic-linker -C link-arg=-z -C link-arg=rodynamic -C link-arg=-z -C link-arg=norelro -C link-arg=--build-id=none -C link-arg=-Tcrates/sos-kernel/formal-linker.ld' \
rustup run nightly-2026-07-20 cargo build -Z json-target-spec \
  -Z build-std=core,compiler_builtins -Z build-std-features=compiler-builtins-mem \
  -p sos-kernel --release --target targets/scriptos-rv64.json \
  --features formal-c3,c4-memory-import --bin sos-kernel-formal-c3 --locked --offline
```

输出含既有 dead_code/unused warnings，exit 0 不等于无 warning。本片未读私钥、
未生产签名源、未执行 QEMU；现有 C4 manifest 未切换。完整双 VM producer、MM/
Audit/seed、本地 kernel approved input、HiveBase/source lease、seed failure、
九 raw domains、真实总页/槽/栈预算与 guest 验收仍在原任务中开放。

独立 target 约 425 MiB；保留小日志、receipt 与独立复审所需的单个 PM ELF 后清理，
共享 `target` 不改动。ELF 保留路径只供本次复审，不作为版本化生产输入。
