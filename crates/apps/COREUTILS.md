# ScriptOS coreutils——仓库规范与框架（crate 内单一权威）

> 本文件是 **ScriptOS 独有 coreutils（默认二进制应用仓库）** 的仓库规范与框架权威来源，随 `crates/apps` crate **独立演进**（维护规则见 §9）。
> 本文件只描述「规范、约定、预算、流程」；**命令 backlog 与未来演进计划**见同目录 `ROADMAP.md`；**对 OS 侧 ABI 的新需求**只在 ROADMAP 的「OS 依赖清单」标注、不在本 crate 实现（由 OS 侧单独分析立项）。
> 本文件为 2026-08-17 文档化阶段（Task M4，D53）所立：全部「现状」条目以当时代码为事实，「计划」条目显式标注（未实现）。
> 全局事实来源：任务拆分与 D# 决策见 `docs/PLAN.md` Task M 系列；D52 ABI 三层（syscall 面 → 服务 IPC 协议 → 进程启动契约）见 PLAN M 系列行。

## 1. 定位与非目标

**定位**：`crates/apps` = ScriptOS 的 coreutils——默认 `/bin` 二进制应用仓库。参考 [uutils/coreutils](https://github.com/uutils/coreutils) 的工程组织方式（共享核心库 + 每命令单入口 + 命令级测试 + 新增命令清单），但语义为 **ScriptOS 独有**（不做 GNU 兼容）。每个命令 = D52 第三层 ABI（进程启动契约：统一链接 VA + 可写块 + GO + 退出协议 + argv 块）的可执行体现，经真实 /bin PATH exec 链运行。

**非目标**（显式声明；理由与触发条件见 §2 与 ROADMAP）：

- 不做 GNU 兼容 / GNU 测试套件（ScriptOS 语义优先；uutils 的 drop-in 目标是它的定位，不是本仓库的）。
- 不做 multicall（BusyBox 式单二进制分发）——与 argv[0]=第一个用户参数的不变量冲突（ROADMAP 有 trigger/upgrade）。
- 不做流式 fd / 管道 / 重定向 / 动态 PATH / 环境变量——全部为 OS 侧依赖（ROADMAP OS 依赖清单）。
- 不实现命令所需的 OS 侧 ABI 新功能——只标注，实现归 OS 侧任务。

## 2. uutils 参考映射表（采纳 / 改造 / 拒绝）

uutils/coreutils 的工程结构（2026-08 web 核实）：`src/uu/<util>/` 每工具独立 crate、`src/uucore/` 共享库、`src/bin/coreutils.rs` multicall（build.rs 生成名→(uumain, uu_app) 映射）、`tests/by-util/` + `uutests` 测试 crate、clap 参数解析、Fluent l10n、GNU 测试套件、rustfmt+clippy 零警告门禁、commit 前缀约定（uucore:/uutils:/README:）。

| uutils 做法 | 处置 | 本仓库对应 / 理由 |
|---|---|---|
| 每工具单一入口（薄 main + 主逻辑） | **采纳** | `src/bin/<name>.rs`：entry.S include + `rust_main` + 薄主逻辑（50–150 行/命令） |
| `uucore` 共享核心库 | **采纳（形态已存在）** | `apps::cmd`（argv/退出协议/纯解析 helper）+ `apps::client`（GO/IPC/vfs/blk/pm 数据面）；稳定 API，不重命名 |
| 每工具 usage + 结构化错误 | **采纳** | `name ... -> ERR (structured, not silent)` 行约定（§5）；错误不吞、N1 纪律 |
| 纯逻辑 host 可测 | **采纳** | 解析/计数类逻辑进 `apps::cmd`，host 以注入接缝（VaMem 先例）真实单测 |
| 命令级测试 | **采纳** | host 单测（逻辑）+ run.sh 证据行断言（真实入口）双层（§8） |
| 新增命令清单化流程 | **采纳** | §7 的触点清单（现状 9–10 处；收敛为机械清单 = ROADMAP 演进项） |
| rustfmt/clippy 零警告门禁 | **采纳（已存在）** | 仓库既有门禁：五 crate + apps riscv 构建零警零错 |
| commit/文档前缀约定 | **采纳（已存在）** | 仓库既有：任务名 + D# 前缀（uutils:/uucore: 同构形态） |
| clap 参数解析（每工具 uu_app） | **改造（计划）** | no_std + 单镜像 ≤15864B 预算下 clap 不可行 → 自研最小选项解析（ROADMAP 演进项：单破折号短选项，组合/长选项/带值为 Deferred） |
| GNU 测试套件（build-gnu.sh 对照） | **改造（已存在）** | 无 GNU 兼容目标 → run.sh 证据行判定 + host 单测替代 |
| multicall 二进制（coreutils.rs） | **拒绝（Deferred）** | 与 argv[0]=首用户参数不变量冲突；trigger/upgrade 见 ROADMAP |
| 每工具独立 crate（uu_<name>） | **拒绝** | 单 crate 内命令 50–150 行；拆 crate = workspace 爆炸 + 协议常量跨 crate 传播，无收益 |
| Fluent l10n（.ftl 每工具本地化） | **拒绝** | 系统无运行时 locale 设施；镜像预算不允许 |

## 3. 命令分类法

- **A 类——经典 coreutils 子集**：文件/文本操作（现状：echo/ls/cat/mkdir/rm/write；候选见 ROADMAP backlog）。
- **B 类——ScriptOS 系统命令**：系统能力面（现状：ps/caps/run/snapshot/rollback/blktest/ws；候选见 ROADMAP backlog）。
- **shell（B 类，第 14 命令，计划；D54）**：OS 启动后的默认交互 shell（替换 boot 服务 shell）。**在 coreutils 框架中作为一个 app 独立演进**（2026-08-17 增量分析裁定）——v1 实现 = Task Shell-app（架构权威 `docs/SHELL-APP.md`，只管 v1 实现与判定迁移）；v1 之后的一切特性增量（env/历史/管道/demo 迁移/行编辑/嵌套 shell/VERIFY 单 shell 化）由 `ROADMAP.md` §2.1 驱动立项（Task M 系列批次，与其它命令同治理）。
- **注册表唯一权威** = `sos_services::bin_protocol::BIN_APPS`（tag ↔ 名 ↔ cache VA ↔ 镜像字节数，13 项；tag 编码 = 命令名前 4 字节、不足右侧空格补齐，与 TAG_* 常量同规则）。本文件与 ROADMAP 的索引表只引用、不重复维护；新增命令必须同步登记（§7）。
- **shell help 分组**（service_shell `help_grouped`）= 运行时展示分组（文件/系统/内建/ScriptOS 特性），随命令增加同步更新，但展示归展示、注册表归注册表，二者不互相替代。

## 4. 仓库组织规范

```
crates/apps/
├── Cargo.toml            # 每命令一个 [[bin]]（path = src/bin/<name>.rs）
├── .cargo/config.toml    # 仅 riscv64 rustflags（-T linker.ld、--oformat=binary、
│                         #   panic=abort、opt-level=2——O3 误编译病史纪律）；不设
│                         #   [build] target → host `cargo test -p apps` 保持可跑
├── entry.S               # 全部命令共用进入点（gp/sp/清 bss → rust_main）
├── linker.ld             # VA 0x40000000 统一链接；布局 < 0x4001F000 静态断言
├── COREUTILS.md          # 本文件：规范权威
├── ROADMAP.md            # 路线图 + 命令 backlog + OS 依赖清单
├── src/
│   ├── lib.rs            # apps::cmd + apps::client + app_panic_handler!
│   └── bin/<name>.rs     # 每命令一个 bin 源文件（50–150 行）
└── tests/cmd_tests.rs    # host 单测（解析/计数逻辑 + bin 表一致性）
```

依赖方向（单向，禁止反向）：

```
src/bin/<name>.rs  →  apps::cmd / apps::client  →  sos_services（协议常量/console/syscall）
                                                        →  shared（Message/Error/syscall 编号）
```

- apps **不得**直接依赖 lore-store/net（经 sos-services 传递即可；命令只用服务 IPC 协议，不直触服务实现）。
- 服务协议常量一律引用 `sos_services::{vfs,blk,pm,cap,...}_protocol`，命令内不复制常量。
- 共享契约（syscall ABI、Error 语义）owner = Task C（`shared/` crate）——apps 只消费，需要扩展时走 ROADMAP OS 依赖清单流程，不自行改。

## 5. 命令编写规范（强制元素清单，以现状为事实）

每个 `src/bin/<name>.rs` 必须满足（13 个既有命令全部符合；新命令逐条对照）：

1. 双目标形态：riscv64 = `#![no_std]` + `#![no_main]` + `global_asm!(include_str!("../../entry.S"))`；host = `fn main() {}` 桩（cargo test 的 bin harness）。
2. `rust_main() -> !` 以 `client::wait_go()` 起始（/bin exec 路径携带 W 块 HPA；M1 launch 路径补发 GO、HPA=0）。
3. argv 语义：`apps::cmd::argc()/arg(i)` 解析 app 块 argv（pm 在 CMD_LAUNCH/CMD_EXEC 前经共享块数据面写入）；**argv[0] = 第一个用户参数**（无程序名参数——M2 实现期事实 ⑦）；argv 缺失/坏块 → 结构化 usage 行 + `exit_protocol()`，不 panic。
4. 协议步骤行（boot/exit_request 发送等）一律 `if !quiet()` gate；**用户可见输出（结果/错误行）不得 gate**（N1 纪律）。
5. 退出必须走 `apps::cmd::exit_protocol()`（pm 退出协议：exit_request → 等 pm 批准 → 内核 process_exit）——协议退出零死亡记录（F1b 不变量）。禁止绕协议 exit。
6. 每 bin 以 `apps::app_panic_handler!("apps-<name>");` 声明 panic handler（打印标签 + 位置后 spin，经 watchdog 可见；禁止吞没）。
7. 输出纪律：证据行由**真实行为**逐字节产生（禁止硬编码）；错误行 = `name <ctx> -> ERR (structured, not silent)`；未知选项/ENOENT/CapDenied 等全部结构化可见。
8. 数据面纪律：vfs/blk 数据经 W 块共享区块（PATH_OFF/DATA_OFF 等），禁止 IPC 消息流冒充内容。
9. 纯逻辑（解析/计数/子命令映射）下沉到 `apps::cmd` 并以 host 单测覆盖（VaMem 注入先例：macOS 无法承载 sub-4GiB 映射，解析层必须可注入）。
10. 尺寸纪律：镜像 ≤ FS_CONTENT_MAX（15872，vfs 协议常量；实际安全余量见 §6 预算表）；命令功能膨胀逼近上限时先查 ROADMAP 演进项（槽头自描述/槽宽提升），不得静默突破。

## 6. 预算与限制（权威数值表；改动必须回本表）

| 项 | 数值 | 事实来源 |
|---|---|---|
| 镜像字节上限 | ≤ FS_CONTENT_MAX = 15872（STORE_IO_SIZE 0x4000 − 512） | `sos_services::vfs_protocol` |
| /bin 槽大小 / 对齐 | 16KiB / 4KiB（镜像 < 16384 才不越槽） | `bin_protocol::BIN_SLOT` |
| /bin 打包区 | cache VA 0x89810000 起、终点 ≤ 0x89A00000（hello 槽 2MiB 边界；预算 ≈124 槽） | `bin_protocol::BIN_CACHE_BASE/BIN_REGION_BUDGET` + run.sh |
| argv 块 | ARGV_OFF 0x1F000、区 ≤ 1KiB、argc ≤ 16 | `apps::cmd` + pm 写入侧校验 |
| 链接布局 | VA 0x40000000；text/rodata/data/bss+16KiB 栈 < 0x4001F000（linker.ld ASSERT） | `apps/linker.ld` |
| 系统资源账 | MM 池 8 / IPC 池 88 / 进程槽 14 / 区块账峰值 8/8 | sos-kernel/sos-services 常量（apps 不得突破） |
| 构建形态 | riscv = 显式 `--target riscv64gc-unknown-none-elf` 平铺二进制；host = cargo test | `apps/.cargo/config.toml` |

**现状镜像尺寸**（2026-08-17 实测，与 `bin_protocol::*_BIN_LEN` 及 run.sh `BIN_LENS` 三处互指）：echo 5104 / ls 9448 / cat 9496 / mkdir 9480 / rm 9448 / write 9632 / ps 4808 / snapshot 9520 / rollback 9512 / caps 9224 / blktest 9352 / run 9288 / ws 14016（总 104312B + ws = 118328B，13 槽 × 16KiB = 208KiB）。

**互指纪律（现状）**：镜像字节数在三处维护（`bin_protocol` `*_BIN_LEN` 常量 / run.sh `BIN_LENS` / 实际构建产物），构建后按实测同步；run.sh 打包前置校验（镜像存在 + ≤ 表上限 + ≤ FS_CONTENT_MAX + 槽预算）与 pm 运行时检查双层。**已知缺陷（现状事实）**：BIN_APPS 顺序与 run.sh 打包顺序错配无运行时检测（静默装错命令内容）——修复 = ROADMAP 演进项「槽自描述头」。

## 7. 新增命令清单（现状 9–10 触点；收敛计划见 ROADMAP）

新增一个命令的**现状**全触点（每步都不可省）：

1. `src/bin/<name>.rs`（§5 规范 + 双目标形态）
2. `Cargo.toml` 追加 `[[bin]]`
3. `sos-services/src/lib.rs` `bin_protocol`：`TAG_<NAME>` + `BIN_APPS` 表项 + `<NAME>_BIN_LEN`（构建后实测同步）
4. `crates/boot/run.sh`：IMG 路径变量 + 打包循环列表 + `BIN_LENS` 表项
5. `tests/cmd_tests.rs`：bin 表测试（项数/tag 唯一/槽对齐）与纯逻辑单测
6. `service_pm.rs`：「FS /bin populated: N commands」证据行名列表与计数
7. `service_shell.rs`：`help_grouped` 分组（若属既有分组）+ 非内建路径解析覆盖核实
8. `crates/boot/normal_retry.sh`：注入序列（正向 + 负向各 ≥1）与 watchdog 预算
9. `crates/boot/run.sh` NORMAL 判定段：命令证据行断言（计数/存在性）
10. 文档：本文件索引（§3）+ ROADMAP backlog 状态 + `docs/PLAN.md` 任务行 + `crates/README.md` apps 行

收敛计划（**未实现；已立项 Task M5，D55**——E1/E2/E3 + wc pilot 同批，九字段规格见 `docs/PLAN.md` Task M 系列 M5 行）：scaffold 脚本 `new-command.sh`（自动生成 1/2 并打印剩余步骤）+ 槽自描述头（消灭 3/4 的尺寸镜像 + 错序运行时 PANIC 化）+ parse_opts（选项约定锚点）——全部见 ROADMAP 演进项，落地时本清单同步改写为机械流程。

## 8. 测试矩阵（发布门禁）

| 层 | 门禁 | 说明 |
|---|---|---|
| host 单测 | `cargo test -p apps` 全绿 | 纯逻辑（解析/计数/子命令映射）+ bin 表一致性（项数/tag 唯一/槽对齐）；失败判据 = 任一条不绿 |
| 交叉构建 | 五 crate + apps riscv 构建零警零错 | apps = 显式 `--target`；`cargo test -p lore-store` 12/12 与 sos-services lib 不回归 |
| VERIFY 回归义务 | QEMU VERIFY 1/1 全判定逐字回归 + EXIT=0 零 panic | VERIFY 不跑 /bin——任何 /bin 侧改动必须证明 VERIFY 零影响 |
| NORMAL 真实入口 | normal_retry.sh（'D'）连续 ≥3/3 | 命令注入（正向+负向）+ 证据行判定 + 既有全序列不回归 + 关断级联 SRST 0 |
| 入口矩阵 | 每命令覆盖其真实入口 | /bin PATH exec 为主；`run <app>` 双路径仅 echo 特例（M1 launch 路径）；新增命令默认只有 /bin 路径，如需第二入口须在任务规格中明示 |

禁止：用手写中间状态冒充端到端（命令输出/exec 链/填充行必须来自真实 QEMU 运行）；Golden 只能锁定中间转换。

## 9. 演进规则

- 本文件随 apps crate **独立演进**；改动仓库规范/预算/清单时同步本文件，并遵守仓库文档纪律（同一类事实单一权威：注册表 = BIN_APPS、展示分组 = help_grouped、路线图 = ROADMAP.md、任务与 D# = docs/PLAN.md）。
- 涉及公共契约（打包格式/协议常量）的改动必须遵守「互指 + 双层校验」纪律（run.sh 前置校验 + pm 运行时 PANIC），并同步全部互指处与测试。
- 需要 OS 侧 ABI 新功能的：在 ROADMAP「OS 依赖清单」标注（需要什么/需求命令/当前阻塞/建议方向），**不在本 crate 实现**；OS 侧立项后本 crate 只消费。
- 实现类任务（新命令/框架演进项）不直接开工：经 docs/PLAN.md Task M 系列立项（Coder Task Spec 九字段 + 架构师 review），保持仓库三阶段纪律。
