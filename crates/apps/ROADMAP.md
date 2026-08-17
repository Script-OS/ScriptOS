# ScriptOS coreutils——路线图（crate 内独立演进；本文件 churn 高于规范故独立成文）

> 本文件是 ScriptOS coreutils 的**路线图权威来源**，随 `crates/apps` crate 独立演进；规范/预算/编写约定见同目录 `COREUTILS.md`，任务立项与 D# 决策见 `docs/PLAN.md` Task M 系列。
> 2026-08-17 文档化阶段（Task M4，D53）所立：**本文件全部条目均为「计划」，无任何已实现内容**（pilot 与框架演进项均未开工）。
> 一切实现类条目必须先经 `docs/PLAN.md` Task M 系列立项（Coder Task Spec 九字段 + 架构师 review），不得从本文件直接开工。

## 1. 演进原则

- crate 内独立演进：命令 backlog、框架演进项的决策都在本文件内闭环；唯一对外接口 = §4「OS 依赖清单」（只标注需求，不实现）。
- 每条演进项必须带 **ceiling / trigger / upgrade**（Skill 延期规范）；没有真实触发条件的不立项。
- 优先级定义：**P0** = 零 OS 依赖、纯 app 层可做（含 crate 内依赖调整）；**P1** = 需要 OS 侧小扩展（清单 ①②③⑦⑨⑩）；**P2** = 需要管道/fd/退出码/环境变量等大件（清单 ④⑤⑥⑧）。
- 用户可随时在本文件调整 backlog 取舍与优先级（文档即接口）；选定后立项实现。

## 2. 命令 backlog（草案，待用户取舍）

### P0——零 OS 依赖（可直接立项实现）

| 命令 | 分类 | 实现要点 | 备注 |
|---|---|---|---|
| **`wc [-c|-l] <path>`** | A | **pilot**（用户已确认 2026-08-17）：vfs READ（data_len=0 整文件）→ 计数（-c 直接取协议返回字节数、-l 数 '\n'）；首个使用 parse_opts 的命令 | 同步落地演进项 E1（槽头）+ E2（parse_opts）；**第 15 命令**（shell = 第 14，D54）——已立项 Task M5（D55） |
| `touch <path>` | A | vfs WRITE 空内容（0 字节）创建语义——需核实 vfs WRITE data_len=0 语义 | 无 mtime 语义（见清单②） |
| `pwd` | A | 打印 argv[0]（shell 已把 cwd 作为参数传入——M2 事实） | 极简；验证约定 |
| `clear` | A | 输出 ANSI 转义 `ESC[2J ESC[H`（putchar 逐字节） | 无 OS 依赖 |
| `sleep <secs>` | A | syscall 10（time/rdtime，G 扩展）忙等 + yield | 单调时钟，无墙钟依赖 |
| `cmp <a> <b>` | A | 双 vfs READ + 逐字节比较 + 差异行 | 文件 ≤ 15872 限制内 |
| `blake3sum <path>` | A | 复用 blake3 哈希（lore-store 已依赖 blake3 1.8.6 no_std；实现前核实 lore-store hash 模块公共 API 暴露程度，否则 apps 直接依赖 blake3——workspace 级依赖决策，无 OS 依赖） | 内容寻址基因，很 ScriptOS |
| `find <dir> -name <pat>` | A | vfs LS 递归（无 OS 依赖；子串匹配纯逻辑）；深度上限防栈/时间失控 | 无 `-newer` 等元数据选项（清单②） |
| `rm -r <dir>` | A | LS 递归 + RM 自底向上（或单层 + 结构化 EISDIR 提示递归未实现） | 先最小形态 |
| 小文件 `cp`/`mv` | A | READ → WRITE 复用共享块数据面；≤ 15872 限制 | 大文件/流式 = 清单①③ |

### P1——需 OS 侧小扩展（先标注清单，OS 侧立项后再实现）

| 命令 | 依赖清单条目 | 说明 |
|---|---|---|
| `head`/`tail [-n N] <path>` | ①（offset+len 读） | 全文件读可先做最小版，但语义不完整 |
| `dd if= of= bs= count=` | ①③（部分读 + 流式/追加写） | 无流式前只能 ≤15872 复制 |
| 大文件 `wc`/`cp` | ①③ | 同上 |
| `ls -l` | ②（STAT 元数据：mtime/大小） | 当前 STAT 值 1 恒 0 |
| `touch -d`/`date` | ②⑦（元数据 + 墙钟） | date 单独也需 ⑦ |
| `kill <pid>` | ⑨（kill 原语） | F1b 已记录「强杀需内核 kill 原语」 |

### P2——需管道/fd/退出码/环境变量（大件，OS 侧立项优先）

| 命令 | 依赖清单条目 | 说明 |
|---|---|---|
| `grep <pat> [file...]` | ④（管道/流式） | 单文件全读最小版可先做（P0 化）；管道形态才完整 |
| `test`/`[ expr ]` | ⑤（退出码） | 无退出码则无意义 |
| `printenv`/`export`/`set` | ⑥（环境变量） | 当前 argv 块无环境区 |
| `sort`/`uniq`/`tr`/`cut` | ④⑤（流式 + 退出码） | 内存内全文件版可 P0 化起步 |

### B 类扩展（ScriptOS 系统命令候选）

| 命令 | 依赖 | 说明 |
|---|---|---|
| `quota [ws <id>]` | OS 侧：workspace 配额查询（W3 Deferred 已有；syscall 12 或 HS 侧扩展） | workspace 级配额查询/调整 |
| `lore log/status/checkout <branch>` 命令族 | 无（store 协议已有 history/branch/checkout） | 内容版本操作的用户面，很 ScriptOS |
| `providers` | OS 侧：IPC-REG 列表查询协议（现状仅 register/lookup，无 list） | 统一键空间可见性 |
| `meminfo` | OS 侧：MM 服务查询协议（现状 alloc/free/map/reclaim，无 stats） | 区块池状态 |
| `netstat`-like | 无（service-net CMD_METRICS 已有） | 渠道指标展示 |
| `caps` 扩展（授权列表） | 无（pm cap_query 已有） | 现状 caps 已覆盖查询面 |

## 2.1 Shell app 特性（Task Shell-app/D54 引用；2026-08-17 用户确认进 roadmap，后续参考 ironclad-shell 实现）

> **治理（2026-08-17 增量分析裁定）**：`/bin/shell` 是 OS 启动后的默认交互 shell，在 coreutils 框架中**作为一个 app 独立演进**——v1 实现任务 = Task Shell-app（D54，`docs/SHELL-APP.md` 只管 v1 实现与判定迁移）；v1 之后的一切特性增量（下表）由本文件驱动立项（Task M 系列批次，与其它命令同治理）。**单一权威 = 本表**；`docs/SHELL-APP.md` §6 只作指针不重复维护。

> `/bin/shell`（第 14 命令）v1 = 核心 REPL/解析/分发（Task Shell-app）；以下特性全部为**计划**，不随 v1 实现。除历史记录外，依赖均引用 §4 清单既有条目。

| 特性 | 依赖 | ceiling | trigger | upgrade |
|---|---|---|---|---|
| 环境变量（set/export/PS1/`$VAR` 展开/动态 PATH） | §4 ⑥（argv 块环境区；D52④ 修订需用户确认） | argv 块 1KiB 参数区、PATH 固定 `/bin` | 用户确认 D52④ 修订 + 命令面需求（printenv/export 等） | argv 块扩展环境区或新协议字段 + shell 传递；PS1 读 env（ironclad MYPS1 参考） |
| 历史记录（.history，ironclad 同款 50 行上限） | 零 OS 依赖（vfs WRITE/READ + cwd 落盘） | v1 无历史 | v1 收口后用户确认 | 与行编辑（§4 ⑧）联动；上限/位置可配置 |
| 管道/重定向（`\|`、`>`、`<`） | §4 ④（pipe 原语 = 内核 Task C + shell 语法 + stdout 抽象） | 前台串行、无进程间数据流 | §4 ④ 立项（多进程数据流需求出现） | pipe 原语 + 解析语法扩展（CommandList 分发模式参照 ironclad） |
| 退出码（RESULT）与 `&&`/`\|\|` | §4 ⑤ | 前台等待无结果码 | test/`[` 类命令立项 | RESULT 载荷 + 语法扩展 |
| demo ×7 迁移（v1.1） | 零 OS 依赖（vfs/pm 既有协议） | v1 无 demo | v1 收口后用户确认 | 按 N3 现有故事线移植；镜像预算超限时走 E4 |
| 行编辑增强（tab 补全/光标移动） | §4 ⑧（终端面或保持 shell 内编辑） | 单字符编辑（echo/backspace） | 用户实测体验不足 | shell 内编辑扩展（零 OS 依赖）或终端面查询/设置 |
| 嵌套 shell（`shell` 命令） | CMD_EXEC 显式 argv 源 HPA 字段（M1 CMD_RUN [16..24] 先例） | 隐式源固定 boot shell 块 | 嵌套 shell 需求立项 | CMD_EXEC 载荷 + argv 源 HPA（协议追加，VERIFY 零影响） |
| VERIFY 单 shell 化 | Task Shell-app 收口后 | 双 shell（服务 = 测试驱动） | 用户要求消除双实现 | VERIFY J 相位判定迁移为 app shell 输出（判定迁移清单扩展） |

## 3. 框架演进项（未实现；**已立项 Task M5（D55，`docs/PLAN.md` Task M 系列 M5 行——推荐实现顺序 = Shell-app（D54）先行 → M5（wc = 第 15 命令）后行）**；其余实现 = Task M 系列立项）
### E1 槽自描述头（消灭尺寸镜像 + 错序运行时检测）——首个框架改造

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

- **目标**：`crates/apps/new-command.sh <name>` 幂等生成 `src/bin/<name>.rs` 骨架（§5 规范全要素）+ 追加 `Cargo.toml [[bin]]`（已存在则跳过）+ 打印剩余手工步骤（COREUTILS.md §7 清单 3–10）。
- **ceiling**：现状 = 9–10 触点全手工。
- **trigger**：pilot（wc）之后、第二批命令立项时。
- **upgrade**：触点 3/4 的进一步自动化依赖 E1（槽头后尺寸不再手工）。

### E4 /bin 槽区预算演进

- **ceiling**：/bin 区 0x89810000..0x89A00000 ≈ 124 槽（16KiB/槽）；当前 13 槽。
- **trigger**：run.sh 打包前置校验因区预算拒绝新命令。
- **upgrade**（按序评估）：①槽宽 16KiB→32KiB（run.sh 与 bin_protocol 各一处、区预算减半至 62 槽）；②新打包区（hello 槽外另寻 cache 区或 RAM disk 区，需装配面协调）；③multicall（E5）。

### E5 multicall 二进制（拒绝中的保留项）

- **现状理由**（COREUTILS.md §2）：与 argv[0]=第一个用户参数的不变量冲突；/bin 树每名字一个内容对象是现状 exec 模型。
- **ceiling**：镜像总数 × 链接重复成本（每命令自带 apps::client 副本）或 launch 延迟成为瓶颈。
- **trigger**：槽区预算告急且命令同质度高（E4 的 ①② 评估后仍不足）。
- **upgrade**：单一镜像 + 名→子命令注入（argv[0] 语义需 Task M 系列重新确认；lore 内容寻址使多名字共享一镜像天然去重——/bin 树多条目同对象）。

## 4. OS 侧 ABI 依赖清单（**只标注，不实现**）

> 本清单 = coreutils 路线图对 OS 侧的**需求说明**。每条：需要什么 / 需求命令 / 当前阻塞点（引用已核实协议事实）/ 建议方向 / OS 侧归属。**本 crate 不承载实现**；OS 侧（Task C/D 系列）单独分析立项后，本 crate 只消费。序号即 §2 backlog 的引用编号。

| # | 依赖 | 需求命令 | 当前阻塞点（已核实） | 建议方向 | OS 侧归属 |
|---|---|---|---|---|---|
| ① | vfs 部分读（offset + len） | head/tail/dd/大文件 wc/cp | CMD_READ = 整文件读入客户端共享块、文件 ≤ FS_CONTENT_MAX 15872（vfs_protocol） | CMD_READ 载荷加 offset/len（或新命令 READ_AT）；保持零拷贝共享块数据面 | vfs 服务（FS 系列） |
| ② | vfs 元数据（mtime/大小/更多 kind 位） | ls -l/touch -d/find -newer | CMD_STAT 值 0=kind、值 1 恒 0（无时间戳/大小） | STAT 元数据字段扩展；时间戳源联动 ⑦ | vfs 服务 + 存储层 |
| ③ | 流式/追加写（offset write / append） | 大文件 cp/dd/`>>` | CMD_WRITE = 全量覆盖写（无 offset/append） | WRITE 载荷加 offset/append 语义 | vfs 服务 |
| ④ | 管道与重定向（`\|` / `>` / `<`） | 命令组合/grep 管道/sort 流式 | 无 pipe 原语；IPC 为 40B 定长消息（shared 契约）；shell 无重定向语法 | pipe 原语（IPC 流式化或新 syscall）+ shell 管道/重定向语法；进程 stdout 抽象 | 内核（Task C）+ shell |
| ⑤ | 进程退出码（RESULT 落地） | test/`[`、`&&`/`\|\|` | RESULT 协议 M1 起 Deferred；exit_protocol 无结果码通道 | pm/shell 协议 RESULT 载荷（退出码）+ 内核 exit 带码（如需） | pm/shell 协议 + 内核 |
| ⑥ | 环境变量 / 动态 PATH | printenv/export/set/自定义 PATH | argv 块无环境区（ARGC_MAX 16/ARGV_MAX 1KiB 仅参数）；PATH 固定 `/bin`（D52④） | argv 块扩展环境区或新协议字段 + shell 传递；PATH 动态化 | shell + pm（D52④ 修订需用户确认） |
| ⑦ | 墙钟时间 | date/touch -d/ls -l 时间戳 | SYSCALL_TIME=10 = rdtime（单调计时，G 扩展；VU 不可直接 rdtime） | RTC 或 boot 基准 + 偏移（先起步）；真机 RTC 后置 | 内核/服务（时钟源） |
| ⑧ | 终端控制/行编辑面 | stty（clear 可纯 app 实现，无此依赖） | getchar syscall 11 = 非阻塞单字符面（NoData 语义）；行编辑在 shell 内 | 终端模式查询/设置面（或保持 shell 内编辑为唯一形态——评估后取舍） | shell/内核 |
| ⑨ | kill 原语（强杀挂起进程） | kill/超时兜底 | F1b Deferred ① 已记录「强杀需内核 kill 原语，另立项」；协作式退出假设 | 内核 kill 原语 + pm 失效流程复用（F1b 死亡记录同路径） | 内核 + pm |
| ⑩ | 熵源 | shred/sort -R | 系统无熵源 | **app 侧可绕开**：blake3 哈希序列作伪随机（lore 依赖已有）——此项为可选项，仅当需要真熵时升级为 OS 依赖 | （可选项）内核/服务 |

**统一声明**：本清单只说明需求；每项的实现由 OS 侧在 `docs/PLAN.md` 以对应任务系列（FS/内核/pm/shell）单独分析立项，coreutils crate 不承载、不催办；coreutils 侧在立项落地后按新协议消费。
