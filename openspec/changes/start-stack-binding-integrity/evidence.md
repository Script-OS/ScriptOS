# 初始栈 typed binding 修复证据（2026-10-04）

## 机制与回归

- `crates/sos-kernel/src/lifecycle.rs` 的共享 `validate_layout_snapshot` 现要求所选 `MappingRecord` 为 `Stack`，双 guard 各至少一页，并使 `ServicePager ↔ DownwardStack`、`BootWired ↔ FullyMapped` 精确配对。原 permission、SP、seal digest、PTE 和全树 W^X 验证未另立平行规则。
- `initial_stack_selector_requires_typed_binding_and_pager_population` 以真实 host VM 建立并 seal 两个原先错误接受的布局：选择原 Anonymous/FullyMapped TLS 作栈，以及 ServicePager 选择经受控 sealer 重算 digest 的 Stack/FullyMapped。两者均可 Prepare，Commit 返回 `OperationDenied`，Process 为 `StartFailed`，未产生 StartFact。FakePublication 的 launch reservation 释放一次，source 的 Move exact handle 恢复、Delegate retain/release 配平、permit unpin、staged budget 归零，初始 Thread 留在 Created。
- `service_pager_accepts_fully_committed_downward_stack` 证明普通 `DownwardStack { committed_size: size }` 可完整 Prepare/Commit 到 Live。原普通部分 commitment fixture 与 BootWired FullyMapped fixture 仍在全库和定向正向测试中通过；通用 Anonymous/TLS record 保持合法数据角色。

## 执行记录

| Gate | 结果 |
| --- | --- |
| `RUST_MIN_STACK=67108864 cargo test -p sos-kernel --lib --target-dir /tmp/scriptos-stack-target --quiet` | 1004 passed，0 failed。host VM/HandleTable/FakePublication，不代替实际 VU。 |
| `cargo test -p sos-kernel --lib boot_root_d90_identity_requires_consumed_permit_exact_scope_and_zero_staged --target-dir /tmp/scriptos-stack-target --quiet` | 1 passed；BootWired fixture 经 draft、preflight、commit。 |
| `RUSTC=<rustup-stable-rustc> cargo check -p sos-kernel --lib --target riscv64gc-unknown-none-elf --target-dir /tmp/scriptos-stack-rv-target --quiet` | 通过。 |
| `RUSTC=<rustup-stable-rustc> RUSTFLAGS='-C link-arg=-Tcrates/sos-kernel/formal-linker.ld -C panic=abort' cargo build -p sos-kernel --bin sos-kernel-formal-c3 --features formal-c3 --release --target riscv64gc-unknown-none-elf --target-dir /tmp/scriptos-stack-rv-target --quiet` | 通过；从 `crates/sos-kernel` 执行，使用 formal 专用 linker script。 |

正式 build 的首次尝试沿 crate 默认 `linker.ld` 编译，因缺 formal image linker symbols 链接失败；改用已有 `formal-linker.ld` 后通过。没有改动 linker 契约。主线完整 QEMU/普通应用验证仍受独立的 `legacy-boot-image-hpa-overlap` 启动镜像重叠项和普通 User producer 尚未就绪限制；此处不据 host 结果宣称 guest 验收。构建输出仅在本机 `/tmp` 专属 target，验证后清理。
