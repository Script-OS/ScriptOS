# ScriptOS coreutils——路线图（crate 内独立演进；本文件 churn 高于规范故独立成文）

> 本文件是 ScriptOS coreutils 的**路线图权威来源**，随 `crates/apps` crate 独立演进；规范/预算/编写约定见同目录 `COREUTILS.md`，任务立项与 D# 决策见 `docs/roadmap/plan.md` Task M 系列。
> 2026-08-17：**E1/E2/E3 + wc pilot 已随 Task M5（D55）落地**（见 `docs/roadmap/plan.md` Task M 系列 M5 行）。
> 2026-08-18：**Task M6 P0 选批已落地**：touch / pwd / clear / sleep / cmp / blake3sum / find / rm -r / 小文件 cp/mv。
> 一切实现类条目必须先经 `docs/roadmap/plan.md` Task M 系列立项（Coder Task Spec 九字段 + 架构师 review），不得从本文件直接开工。

## 1. 演进原则

- crate 内独立演进：命令 backlog、框架演进项的决策都在本文件内闭环；唯一对外接口 = docs/decisions/index.md §4「OS 依赖清单」（只标注需求，不实现）。
- 每条演进项必须带 **ceiling / trigger / upgrade**（Skill 延期规范）；没有真实触发条件的不立项。
- 优先级定义：**P0** = 零 OS 依赖、纯 app 层可做（含 crate 内依赖调整）；**P1** = 需要 OS 侧小扩展（清单 ①②③⑦⑨⑩）；**P2** = 需要管道/fd/退出码/环境变量等大件（清单 ④⑤⑥⑧）。
- 用户可随时在本文件调整 backlog 取舍与优先级（文档即接口）；选定后立项实现。

## 2. 命令 backlog（草案，待用户取舍）

### P0——零 OS 依赖（可直接立项实现）

| 命令 | 分类 | 实现要点 | 备注 |
|---|---|---|---|
| **`wc [-c|-l] <path>`** | A | **pilot 已落地（M5/D55）**：vfs READ 整文件 → `-c` 字节 / `-l` 数 `'\n'`（默认 `-l`）；`parse_opts` 首个用户 | 第 15 命令 |
| **`touch <path>`** | A | **已落地（M6）**：vfs WRITE 0 字节创建 | tmpfs WRITE 更新 STAT mtime（CLOCK-1）；无 `-d`（见清单②⑦） |
| **`pwd`** | A | **已落地（M6）**：`encode_exec_argv` 注入 cwd，打印 `pwd -> <cwd>` | 第 17 命令 |
| **`clear`** | A | **已落地（M6）**：ANSI `ESC[2J ESC[H` + 证据行 `clear -> ok` | 无 OS 依赖 |
| **`sleep <secs>`** | A | **已落地（M6）**：syscall 10（rdtime）忙等 + yield；0 秒立即成功 | 单调时钟，无墙钟依赖 |
| **`cmp <a> <b>`** | A | **已落地（M6）**：双 vfs READ 切片逐字节比较 | 文件 ≤ 15872 限制内 |
| **`blake3sum <path>`** | A | **已落地（M6）**：apps 直接依赖 blake3 1.8.6 no_std | 内容寻址基因 |
| **`find <dir> -name <pat>`** | A | **已落地（M6）**：vfs LS 递归、子串匹配、深度上限 8。**FIND-1 已落地**：`-newer <ref>` 严格大于 | 组合谓词 / glob |
| **`rm -r <dir>`** | A | **已落地（M6）**：parse_opts `-r` + LS 递归 + RM 自底向上；tmpfs 空目录可删 | 无 `-r` 仍 EISDIR |
| **小文件 `cp`/`mv`** | A | **已落地（M6）**：READ → WRITE（mv 再 RM src） | 大文件/流式 = 清单①③ |

### P1——需 OS 侧小扩展（先标注清单，OS 侧立项后再实现）

| 命令 | 依赖清单条目 | 说明 |
|---|---|---|
| `head`/`tail [-n N] <path>` | ①（offset+len 读） | **M8-1 已落地**：`[-n N|-c N]`，默认 `-n 10`；`-c` 走 FS-2 部分读 |
| `dd if= of= bs= count=` | ①③（部分读 + 流式/追加写） | **M8-5 `if=`/`of=` 已落地**：整文件复制。`bs=`/`count=` Deferred |
| 大文件 `wc`/`cp` | ①③ | 同上 |
| `ls -l` | ②（STAT 元数据：mtime/大小） | **M8-2 已落地**；**CLOCK-1b**：`f\|d <size> <name> @<mtime>`；**CLOCK-2**：lorefs 非 0 |
| `touch -d`/`date` | ②⑦（元数据 + 墙钟） | date 单独也需 ⑦ |
| `kill <pid>` | ⑨（kill 原语） | F1b 已记录「强杀需内核 kill 原语」 |

### P2——需管道/fd/退出码/环境变量（大件，OS 侧立项优先）

| 命令 | 依赖清单条目 | 说明 |
|---|---|---|
| `grep <pat> [file...]` | ④（管道/流式） | **M8-3 已落地**：子串匹配；管道经 `/tmp/.pipe` |
| `test`/`[ expr ]` | ⑤（退出码） | **M8-3 `test` 已落地**（`-f|-d|-z|-n` / `=`/`!=`）；`[` Deferred |
| `printenv`/`export`/`set` | ⑥（环境变量） | **shell 内建已落地（ENV-1）**；独立 `/bin/printenv` 仍缺（M8） |
| `sort`/`uniq`/`tr`/`cut` | ④⑤（流式 + 退出码） | **M8-4 `sort`/`uniq` 已落地**。**M8-6 `tr`/`cut` 已落地**：`tr` 等长 1:1；`cut -f N` 空白字段 |

### B 类扩展（ScriptOS 系统命令候选）

| 命令 | 依赖 | 说明 |
|---|---|---|
| `quota [ws <id>]` | OS 侧：workspace 配额查询/调整（**MEM-5/6 已落地** `/bin/ws quota` op 8 + `shrink` op 9；MEM-1 grow = op 7）。非相邻 / id 0/1 sudo 仍后置。 | workspace 级配额查询/调整 |
| `lore log/status/checkout <branch>` 命令族 | **M7 已落地**：status=vfs mounts；checkout=vfs rollback；log=store branch-tip | 全链 history 块仍后置 |
| `providers` | OS 侧：IPC-REG 列表查询协议（现状仅 register/lookup，无 list） | 统一键空间可见性 |
| `meminfo` | OS 侧：MM 服务查询协议（现状 alloc/free/map/reclaim，无 stats） | 区块池状态 |
| `netstat`-like | **M7 已落地**：CMD_METRICS；net 未常驻 → `not running` | 渠道指标展示 |
| `caps` 扩展（授权列表） | 无（pm cap_query 已有） | 现状 caps 已覆盖查询面 |

## 2.1 Shell app 特性（Task Shell-app/D54 引用；2026-08-17 用户确认进 roadmap，后续参考 ironclad-shell 实现）

> **治理（2026-08-17 增量分析裁定）**：`/bin/shell` 是 OS 启动后的默认交互 shell，在 coreutils 框架中**作为一个 app 独立演进**——v1 实现任务 = Task Shell-app（D54，`docs/archive/shell-app-2026-08-17.md` 只管 v1 实现与判定迁移）；v1 之后的一切特性增量（下表）由本文件驱动立项（Task M 系列批次，与其它命令同治理）。**单一权威 = 本表**；`docs/archive/shell-app-2026-08-17.md` §6 只作指针不重复维护。

> `/bin/shell`（第 14 命令）v1 = 核心 REPL/解析/分发（Task Shell-app）；以下特性全部为**计划**，不随 v1 实现。除历史记录外，依赖均引用 docs/decisions/index.md §4 清单既有条目。

| 特性 | 依赖 | ceiling | trigger | upgrade |
|---|---|---|---|---|
| 环境变量（set/export/PS1/`$VAR` 展开/动态 PATH） | docs/decisions/index.md §4 ⑥ | **ENV-1 已落地（2026-08-18）**：env 区 + `$VAR` + `export`/`unset`/`printenv` + PATH `:` 查找。默认仍 `PATH=/bin` | 用户确认 D52④ 修订 | PS1；`/bin/printenv` 独立命令（M8） |
| 历史记录（.history，ironclad 同款 50 行上限） | 零 OS 依赖（vfs WRITE/READ + cwd 落盘） | **HIST-1/2 已落地（2026-08-18）**：50 条 + ↑/↓/Ctrl+P/N；`/tmp/.history` 空闲刷盘 | cwd 相对路径 | lorefs 跨 boot |
| 管道/重定向（`\|`、`>`、`<`） | docs/decisions/index.md §4 ④ | **PIPE-1 已落地（2026-08-18）**：解析 `|` `>` `>>` `<`；stdout 捕获 + `/tmp/.pipe` 顺序交接（无内核 pipe） | 多进程并发流 | 内核 pipe syscall + stdin 读 |
| 退出码（RESULT）与 `&&`/`\|\|` | docs/decisions/index.md §4 ⑤ | 前台等待无结果码 | test/`[` 类命令立项 | RESULT 载荷 + 语法扩展 |
| demo ×7 迁移（v1.1） | 零 OS 依赖（vfs/pm 既有协议） | v1 无 demo | v1 收口后用户确认 | 按 N3 现有故事线移植；镜像预算超限时走 E4 |
| 行编辑增强（tab 补全/光标移动） | docs/decisions/index.md §4 ⑧（shell 内编辑，零新 syscall） | **已落地（2026-08-18）**：Ctrl+A/E/B/F/K/U/W/L/C、方向键、Delete、Tab（命令表 + vfs LS 路径；二次 Tab 列候选） | 用户实测体验不足 | 历史联动 / 终端查询面 |
| 嵌套 shell（`shell` 命令） | CMD_EXEC 显式 argv 源 HPA 字段（M1 CMD_RUN [16..24] 先例） | 隐式源固定 boot shell 块 | 嵌套 shell 需求立项 | CMD_EXEC 载荷 + argv 源 HPA（协议追加，VERIFY 零影响） |
| VERIFY 单 shell 化 | Task Shell-app 收口后 | 双 shell（服务 = 测试驱动） | 用户要求消除双实现 | VERIFY J 相位判定迁移为 app shell 输出（判定迁移清单扩展） |

## 3. 框架演进项（**E1/E2/E3 已随 Task M5 落地**；E4/E5 仍为计划）
### E1 槽自描述头（消灭尺寸镜像 + 错序运行时检测）——**已落地（M5/D55）**

- **目标**：`bin_protocol` 的 `*_BIN_LEN` 常量与 run.sh `BIN_LENS` 两处尺寸镜像删除；run.sh 打包时自动生成槽头；pm `bin_fill` 运行时校验。槽布局 = `|tag u32 LE|len u32 LE|镜像@槽+8|`；tag = 命令名前 4 字节（不足右侧空格补齐——与既有 TAG_* 编码同规则，run.sh 从名字派生、零新增镜像表）；len = 构建期实测自动写入。镜像上限 = FS_CONTENT_MAX − 8。
- **ceiling**：现状 = 尺寸同步靠人工、顺序错配静默装错命令。
- **trigger**：已触发——Task M5（D55）立项随 pilot（wc）一并落地。
- **upgrade**：无（自含改造）；后续槽区耗尽走 E4。
- 影响面（届时核定）：`bin_protocol`（BIN_HEADER_LEN/IMAGE_CAP/BinApp 去 len）、`service_pm`（bin_fill 读头校验 + PANIC、handle_exec 的 len 守卫迁至 vfs READ 返回的真实 rlen）、run.sh 打包段、`cmd_tests.rs` 表测试。VERIFY 零影响（不跑 /bin）；/bin 树每次 boot 重建（RAM 后端）→ 零迁移。

### E2 parse_opts 最小选项解析——选项约定锚点

- **目标**：`apps::cmd::parse_opts`——单破折号短选项、单字符、不支持组合（`-ab`）；已知选项表 → bitmap + 位置参数索引；`--` 终止符；未知选项 → 结构化拒绝。pilot `wc` 首个使用。
- **ceiling**：现状 = 命令只有位置参数、无选项约定（新命令各自发明）。
- **trigger**：pilot（wc）立项时落地（E1 同批）。
- **upgrade**：组合短选项 / 长选项（`--lines`）/ 选项带值（`head -n 5`）——trigger = 首个需要它们的命令立项（head/tail 属此类）。

### E3 scaffold 脚本 new-command.sh

- **目标**：`crates/apps/new-command.sh <name>` 幂等生成 `src/bin/<name>.rs` 骨架（docs/architecture/index.md §5 规范全要素）+ 追加 `Cargo.toml [[bin]]`（已存在则跳过）+ 打印剩余手工步骤（COREUTILS.md §7 清单 3–10）。
- **ceiling**：现状 = 9–10 触点全手工。
- **trigger**：pilot（wc）之后、第二批命令立项时。
- **upgrade**：触点 3/4 的进一步自动化依赖 E1（槽头后尺寸不再手工）。

### E4 /bin 槽区预算演进（**BIN-LORE 已取消槽预算**）

- **ceiling（历史）**：原 /bin 区 0x89810000..0x89A00000、41 × 48KiB。**BIN-LORE（2026-08-19）**：投递改走 FAT `/disk/bin` → lorefs `/bin`，cache 槽退役。余下硬限 = `IMAGE_CAP` = `FS_CONTENT_MAX`（48640）。
- **trigger（①/①b 已消耗；② 取消）**：blake3sum / apps-shell 曾超 16/32KiB。② 新打包区不再立项。
- **upgrade**：①**已落地** 16→32KiB；①b**已落地** 32→48KiB；②**BIN-LORE 取代**；③multicall（E5）；超 48KiB 镜像走 FS Deferred 流式。

### E5 multicall 二进制（拒绝中的保留项）

- **现状理由**（COREUTILS.md §2）：与 argv[0]=第一个用户参数的不变量冲突；/bin 树每名字一个内容对象是现状 exec 模型。
- **ceiling**：镜像总数 × 链接重复成本（每命令自带 apps::client 副本）或 launch 延迟成为瓶颈。
- **trigger**：槽区预算告急且命令同质度高（E4 的 ①② 评估后仍不足）。
- **upgrade**：单一镜像 + 名→子命令注入（argv[0] 语义需 Task M 系列重新确认；lore 内容寻址使多名字共享一镜像天然去重——/bin 树多条目同对象）。

## 4. OS 侧 ABI 依赖清单（**只标注，不实现**）

> 本清单 = coreutils 路线图对 OS 侧的**需求说明**。每条：需要什么 / 需求命令 / 当前阻塞点（引用已核实协议事实）/ 建议方向 / OS 侧归属。**本 crate 不承载实现**；OS 侧（Task C/D 系列）单独分析立项后，本 crate 只消费。序号即 §2 backlog 的引用编号。

| # | 依赖 | 需求命令 | 当前阻塞点（已核实） | 建议方向 | OS 侧归属 |
|---|---|---|---|---|---|
| ① | vfs 部分读（offset + len） | head/tail/dd/大文件 wc/cp | CMD_READ = 整文件读入客户端共享块、文件 ≤ FS_CONTENT_MAX 15872（vfs_protocol） | CMD_READ 载荷加 offset/len（或新命令 READ_AT）；保持零拷贝共享块数据面。**OS 侧已立项 FS-2**（`docs/roadmap/plan.md` Task FS-2：复用 CMD_READ=3，[28..32]=offset；coreutils 本条不实现 head/tail） | vfs 服务（FS 系列） |
| ② | vfs 元数据（mtime/大小/更多 kind 位） | ls -l/touch -d/find -newer | **FS-4 大小已落地**（树条目带 size，STAT 不 checkout——AD-3 单块 offset 0 = shell `.text`，checkout 取 len 会盖 execute_line）。**CLOCK-1（2026-08-18）**：STAT `[24..32]`=mtime u64（rdtime ticks）；tmpfs 写/mkdir 填。**CLOCK-2**：lorefs 树 `reserved=1` + mtime；STAT 不 checkout；v0 `reserved=0` mtime=0 | `find -newer`；`date`/`touch -d` 仍要 ⑦ | vfs 服务 + 存储层 |
| ③ | 流式/追加写（offset write / append） | 大文件 cp/dd/`>>` | **FS-3 已落地**。**FS-FAT-W（2026-08-19）**：`/disk` 可写；测试面 = QEMU vvfat 宿主目录。用户文件权威副本改走 QEMU raw（STORE-DISK），禁止再划 guest RAM 存文件 | 超上限流式；store 上 raw | vfs + store |
| ④ | 管道与重定向（`\|` / `>` / `<`） | 命令组合/grep 管道/sort 流式 | **PIPE-1 已落地（2026-08-18）**：shell 解析 + W 块 stdout 捕获 + `/tmp/.pipe` 顺序交接；`>`/`>>` = vfs WRITE/APPEND。无内核 pipe | 内核 pipe + 并发流 | shell（POC）/ 内核（upgrade） |
| ⑤ | 进程退出码（RESULT 落地） | test/`[`、`&&`/`\|\|` | **RESULT-1 已落地（2026-08-18）**：exit_request `[4..8]`=status，pm 写入 shell 块 `LAST_STATUS_OFF`，apps-shell `'D'` 打印 `last_status N`。`&&`/`\|\|` / `test` 仍缺 | 语法扩展 + 内核 exit 带码后置 | pm/shell 协议 + 内核 |
| ⑥ | 环境变量 / 动态 PATH | printenv/export/set/自定义 PATH | **ENV-1 已落地（2026-08-18）**：env 区 `ENV_OFF`；`$VAR` 展开；`export`/`unset`/`printenv` 内建；PATH `:` STAT；默认仍 `/bin`（D52④ 修订） | PS1；独立 `/bin/printenv` | shell + pm |
| ⑦ | 墙钟时间 | date/touch -d/ls -l 时间戳 | **CLOCK-1 起步已落地（2026-08-18）**：STAT `[24..32]`=mtime（rdtime ticks，非 Unix 墙钟）；tmpfs 已填。**CLOCK-2**：lorefs 树带同一时钟。`date`/`touch -d` 仍缺纪元 | RTC 或 boot 纪元 + 偏移；真机 RTC 后置 | 内核/服务（时钟源） |
| ⑧ | 终端控制/行编辑面 | stty（clear 可纯 app 实现，无此依赖） | **TERM-1（2026-08-18）**：取舍 = **shell 内编辑为唯一终端面**（已落地 Ctrl+A/E/B/F/K/U/W/L/C、方向键、Tab）；getchar 11 不变 | 规范 termios/stty 后置（trigger=查询/设置需求） | shell（评估已收口） |
| ⑨ | kill 原语（强杀挂起进程） | kill/超时兜底 | F1b Deferred ① 已记录「强杀需内核 kill 原语，另立项」；协作式退出假设 | 内核 kill 原语 + pm 失效流程复用（F1b 死亡记录同路径） | 内核 + pm |
| ⑩ | 熵源 | shred/sort -R | 系统无熵源 | **app 侧可绕开**：blake3 哈希序列作伪随机（lore 依赖已有）——此项为可选项，仅当需要真熵时升级为 OS 依赖 | （可选项）内核/服务 |

**统一声明**：本清单只说明需求；每项的实现由 OS 侧在 `docs/roadmap/plan.md` 以对应任务系列（FS/内核/pm/shell）单独分析立项，coreutils crate 不承载、不催办；coreutils 侧在立项落地后按新协议消费。
