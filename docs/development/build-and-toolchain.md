# 构建与工具链

> 状态：**部分内容**（自 `archive/handoff-2026-08-17.md` §6 提取的环境纪律种子）；工具链权威事实随 crates 演进，正式手册待建。

## 环境与操作纪律（原 HANDOFF §6，2026-08-17 快照）

- **构建咒语**（系统 crate）：`cd crates/<x> && RUSTC="$(rustup which rustc --toolchain stable)" "$(rustup which cargo --toolchain stable)" build --release`；apps 加 `--target riscv64gc-unknown-none-elf`；固件 = `./build-fw.sh`（幂等，sha 校验）。
- **QEMU 纪律**：每轮后 `pkill -f qemu-system-riscv64` 清理；netdev socket 端口 18001 独占（并发 QEMU 必冲突）；NORMAL 注入 = `sh normal_retry.sh`（自适应等提示符）；interactive 模式本身不注入（stdin 直通）。
- **flake 纪律**：已入档环境性类（F2 首轮转 scause=0xc 家族已由 FIX-HS 根修；残留 = demo net IPC 队列消息损坏类、宿主高负载时间片边界落入打印中段类）——平静重试 + 如实披露。
- **判定纪律**：VERIFY 判定 = grep 存在性 + 计数（death 恰 6 等）；B/VU 证据行可被轮转切分 → 归一化流（LOG_FLAT/W2_FLAT）或 HS 侧原子行锚点（W1/W2 review 先例）；判定行纯 ASCII；迁移必须「等价迁移」并逐条入档。
- **历史关键裁决**：FIX-HS 双根因（trap_priv/vsepc）；W2 demo net 裁决 A；W2-FIX 探针 20ms spin 零 VSTIP 终稿；三模式 'V'/'D'/'N'；内核 entry.S t1 保存次序修复；B-clone/B-ramdisk 布局。迁移后的现行 PLAN 不再复述这些调试过程，细节以 Git 历史和 `docs/archive/` 快照为证据。

> 注：以上为历史快照提取；固件版本与 sha 以 `crates/boot/build-fw.sh` 当前实现为准。
> 执行窗口与切换里程碑见 [`roadmap/milestones/closed-world-cutover.md`](../roadmap/milestones/closed-world-cutover.md)。
