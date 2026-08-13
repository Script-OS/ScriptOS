# crates/ — Cargo workspace 代码目录

Cargo workspace 已初始化（Task A，2026-08-13）：共 10 个成员 crate（`boot` + `hivebase` + `sos-kernel` 已实现 + 7 个占位），
成员列表见根 `Cargo.toml`，目录与任务映射见 `../docs/PLAN.md` §1。

## 各 crate 状态

| crate | 状态 | 说明 |
|---|---|---|
| `boot` | 已实现（Task A） | HiveBase-H 进入点：rustsbi-qemu（M）→ boot（HS，链接 0x80200000）；hgatp CSR 实测验证 HS + 交接 hivebase；经真实 QEMU 启动链验证 |
| `hivebase` | 已实现（Task B1/B2 review 通过，M1 达成） | H 扩展 hypervisor 基础（D28）：HS trap 入口/出口（stvec/hedeleg 为 HS 配置面；medeleg 为 M 级 CSR 归 rustsbi 配置，见 PLAN.md「B1 平台事实」）、guest 上下文、hgatp Sv39x4 恒等映射（GPA=HPA，叶 PTE 含 U 位）、顺序运行循环、SBI console 虚拟化（VS ecall → HS → M 转发）、崩溃隔离（A 非法指令仅 A 终止、B 继续）。B2：HPA 区域分配器（2MiB first-fit + 配额拒绝，0x84000000..0x8fe00000）、页表池分配器（8 组）、workspace 生命周期（create/destroy/restart，真实回收与重建）、G 阶段 fault 越界遏制（scause 20/21/23 显式分类）、SYSTEM 边界占位（类型级不可构造）。C1 扩展（D30）：TIME set_timer 与 SRST 转发、S-timer→ack→hvip.VSTIP→hideleg 注入、sie.STIE 每因使能位。全部经真实 QEMU 验证（A Dead/B Done/C 越界遏制/地址复用/重启/配额拒绝/SYSTEM 拒绝，退出码 0） |
| `sos-kernel` | 已实现（Task C1+C2，review 通过） | 极简微内核（D29/D30，VS 级 guest，链接 0x85000000、QEMU loader 装入）：VS 级 Sv39 页表（内核 U=0/用户 U=1）、VU 进程（PIC 映像）、trap 入口（sepc 区间区分来源）与 syscall 分发、真实 VS 定时器时间片轮转（SBI set_timer → HS 注入 VSTI → 内核调度）、IPC（D31：send/recv + 阻塞唤醒 + 结构化错误）。经真实 QEMU 验证：C1 六时间片交替输出、C2 IPC 往返/QueueFull/InvalidPid、SRST shutdown 退出码 0。C2 时序缺陷根因闭环（HS resume 尾部 SIE=1 中断窗口，详见 PLAN.md Task C C2 行 + hivebase hs_entry.S 注释）；压力验证：修复后连续 49 次 + 3×`yes` 扰动负载 5 次全部退出码 0 且 C2 OK（修复前 ~1/8 失败） |
| `shared` | 已定义（Task C2，契约 owner=sos-kernel） | 公共契约（D31）：syscall 编号表（print/yield/ipc_send/ipc_recv，固化只可追加）、Error 枚举（Success/InvalidPid/QueueFull）、Message 结构（40 字节定长，sender@0/recver@4/payload@8）；只含契约不含实现；汇编测试进程按布局硬编码互指 |
| 其余 7 个 | 占位 | 仅空 `lib.rs`（文档注释，无任何公共 API），职责由对应任务定义（`../docs/PLAN.md` §3） |

- 各 crate 职责与验证标准：见 `../docs/PLAN.md` §3
- 共享契约（syscall ABI、错误语义）owner：`sos-kernel`（`shared/` crate，Task C）
- boot 局部配置 riscv 目标（`boot/.cargo/config.toml`）；workspace 级不强制 target，
  其余 crate 保持 host 构建能力（如 lore-store 的 E1）

## boot 构建与运行（Task A + B1 + B2 验证复现）

```sh
cd crates/boot
./build-fw.sh   # 下载并校验 rustsbi-qemu 固件（sha256 锁定；幂等）
RUSTC="$(rustup which rustc --toolchain stable 2>/dev/null)" \
  "$(rustup which cargo --toolchain stable 2>/dev/null)" build --release
./run.sh        # 真实 QEMU 启动链；成功要求 QEMU 退出码 0 + 日志含
                # "HS mode CONFIRMED"（Task A）、"guest A = Dead, guest B = Done"（B1 回归）
                # 与 "[hivebase] B2 OK:"（Task B2 quota/lifecycle/isolation）
```

说明：

- 产物在 workspace 根 `target/riscv64gc-unknown-none-elf/release/boot`。
- 本机 PATH 中 Homebrew rustc 缺少 riscv bare-metal 目标，故上面用 `RUSTC` 环境变量
  指定 rustup stable 工具链的 rustc；若 PATH 中 rustc 自带该目标，直接
  `cargo build --release` 即可。
- 固件来源与治理（Unreleased CI 资产 + sha256 锁定、v0.2.0-alpha.2 否决原因、
  源码构建升级路径）见 `boot/build-fw.sh` 头部注释。
- QEMU 完整日志写入 `boot/target/boot.log`（由 `run.sh` 落盘并打印）。
