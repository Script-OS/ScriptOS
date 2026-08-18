# Shell app（`/bin/shell` 用户态应用）——架构与任务文档（D54）

> 本文件 = **Shell app 任务的单一权威**：背景、架构决策（ADR D54）、ironclad-shell 参考映射、模块边界与数据流、布局与资源账、判定迁移清单、验证标准、roadmap 与任务拆分。任务状态与验证记录在 `docs/PLAN.md` Task Shell-app 行；crate 编写规范见 `crates/apps/COREUTILS.md`（十要素必须逐条对照）；coreutils 命令 backlog 与 OS 侧 ABI 依赖见 `crates/apps/ROADMAP.md`；公共契约（syscall/协议常量）owner = `shared/` 与 `sos-services`（只消费，不复制）。
> 用户指令（2026-08-17）：shell app 的实现**参考** [leonardo-kazu/ironclad-shell](https://github.com/leonardo-kazu/ironclad-shell/tree/main/src) 的**基本功能与模式**（不照抄），结合 ScriptOS 特殊性自建；需要 OS（pm）与 coreutils（apps）**协同更改**；在 docs/ 下建单独文档；**当前 shell 作为 OS 启动默认 shell**，后续再扩展。

## 1. 背景与已确认事实

### 1.1 现状（2026-08-17 代码事实）

- **shell = 服务形态**（D49）：`service_shell.rs`，well-known pid 10，映像在共享包 cache 区（0x89600000，R|X，**零可变 static 硬纪律**），全部可变状态在 pm 分配的 W 块（0x40400000：行缓冲/消息缓冲/cwd/argv 转发区/栈）。REPL = getchar syscall 11 非阻塞轮询 + echo/backspace；命令分发 = 手写 tokenize → 内建（cd/exit/help/about/feat/demo）vs `/bin` PATH exec（vfs STAT → pm CMD_EXEC → argv 共享块数据面 → 前台存活探针）；cwd = shell 进程状态；`exit` = NORMAL 关断级联触发点；W2 起带 `[A]/[B]` workspace 标签 + W2-FIX 前台跳变提示符重印；N2 banner；N1 quiet()/clean() 分级。
- **boot 流程（NORMAL）**：`service_pm::normal_boot` = store(6) → blk(11) → vfs(13) → `/bin` 填充（13 命令）→ assembler(8) → **shell（fillers 5/7/9 占位后 precreate 落 pid 10）** → GO（J_GO_MAGIC + W HPA + vfs pid）→ FS_READ|FS_WRITE 长授权。
- **exec 链（M2）**：`handle_exec` = vfs READ `/bin/<cmd>` 物化镜像块（RWX，VA 0x40000000，argv 块 @ ARGV_OFF 0x1F000）→ 独立 W 块（VA 0x40400000 数据面）→ process_create → map_block → cap grant（app 长授权 + pm/shell 刷新）→ watch → GO（EXEC_GO_MAGIC + W HPA）→ 回复 pid。argv 源 = 调用者（shell）的 W 块（pm 固定映射 `SHELL_W_VA_PM` + argv_off）。
- **exit 级联（NORMAL）**：`sender == SHELL_PID(10)` 触发 NORMAL 关断级联；`exit_protocol_steps` 内 `sender == SHELL_PID` 释放 shell W 块（SHELL_W_HPA）。
- **判定面**：VERIFY（B1–J 全链 76+ 判定逐字）与 interactive-debug（'D'，现 NORMAL 全判定集）/ interactive（'N'，收窄判定集）三段；shell 生成锚点 = 提示符 `sos:/>`、banner、cd 委托行、unknown command 行、回显、demo ×7 段、W1/W2 ws 计数（demo ws 贡献）。

### 1.2 参考（ironclad-shell，已完整阅读）

std 用户程序 shell：`Ironclad` REPL 主循环（PS1 → read → prepare → set → go）、`ReadStdin`（读行 + `.history` 追加）、`Parser`（空白分词 + `$VAR` 展开）、`CommandList`（内建 vs PATH 命令分发 + 重定向/管道/后台）、内建 `set/export/cd/exit`、`ErrorHandler`。**只能借鉴结构与组织方式**（std/regex/libc 不适用：no_std + 镜像 ≤15872B 预算）。

### 1.3 已确认范围（用户 2026-08-17）

- 形态：**crates/apps 新增 `/bin/shell` 用户态应用**（替代 boot 服务 shell 成为 OS 启动默认 shell）；非照抄，参考基本功能与模式。
- 协同：OS 侧（pm boot/exit 面）+ coreutils 侧（apps crate）共同更改。
- 特性：v1 = **核心 REPL/解析/分发**；环境变量、历史记录、管道/重定向**进 roadmap**（后续参考 ironclad 实现）。

## 2. ironclad-shell 参考映射表（采纳 / 改造 / 拒绝）

| ironclad 做法 | 处置 | ScriptOS 对应 |
|---|---|---|
| REPL 主循环（PS1 → read → parse → dispatch → loop） | **采纳（模式）** | shell app `run` 循环：`prompt()` → `read_line()`（getchar 11 + 行编辑：Ctrl+A/E 等 + Tab）→ `parse` → `dispatch` |
| 内建 vs PATH 命令分发 | **采纳（模式，已有）** | 内建（cd/exit/help/about/feat）vs vfs STAT → pm CMD_EXEC（D52 既有链） |
| 错误处理（ErrorHandler 模式） | **采纳（模式）** | 结构化错误行（`... -> ERR (structured, not silent)`，N1 纪律；不 panic 不吞没） |
| 空白分词 parser | **改造** | 语义同构（空格 tokenize、空段跳过）；`$VAR` 展开 = roadmap（ROADMAP ⑥） |
| PS1 变量（MYPS1） | **改造（计划）** | v1 固定提示符 `[A]sos:/>`/`[B]sos:/>`（cwd + workspace 标签，格式逐字延续）；env 驱动 PS1 = roadmap |
| `.history` 文件 | **拒绝（v1 → roadmap）** | 经 vfs 落盘（P0 级 shell 内建；ironclad 的 50 行上限可参考） |
| 环境变量 set/export、动态 PATH | **拒绝（v1 → roadmap）** | argv 块无环境区、PATH 固定 `/bin`（D52④；ROADMAP ⑥ 依赖 + D52④ 修订需用户确认） |
| 管道/重定向（\|、>、<）、后台 & | **拒绝（v1 → roadmap）** | 无 pipe 原语（ROADMAP ④，内核 Task C + shell）；job control = D49 非目标 |
| std/regex/lazy_static/libc | **拒绝** | no_std 手写最小逻辑（镜像 ≤15872 硬限，COREUTILS.md §6） |

## 3. 架构决策（ADR D54；D49 对 NORMAL 模式被本决策取代，VERIFY 保留）

### AD-1 形态：coreutils crate 第 14 命令

`crates/apps` 新增 `shell` bin（`src/bin/shell.rs`），**逐条满足 COREUTILS.md §5 十要素**：双目标形态（riscv no_std+no_main+entry.S / host std 桩）、`wait_go()` 起始、argv 语义（argv[0] = 首用户参数）、quiet() gate、`exit_protocol()` 退出、`app_panic_handler!`、真实行为证据行、共享块数据面纪律、纯逻辑下沉 host 可测、尺寸纪律。镜像 ≤ FS_CONTENT_MAX（15872，双层校验）且 < 16KiB 槽。

### AD-2 boot 替换：pm normal_boot 末步 = boot shell exec 链

`normal_boot` 的 shell 相位从「precreate(cache 映像) + map_block + GO(J 魔数)」改为 **boot shell exec 变体链**（handle_exec 同款步骤，无回复方）：

1. 分配单块（`SHELL_W_VA_PM` 映射 VA，沿用 J4 共享块纪律：BOT_BLOB 写块 → fillers 5/7/9 占位 → 归还）；
2. vfs READ `/bin/shell` → 内容拷到块 offset 0（链接 VA 起点）；
3. `write_argv_block_at`（argc=0）；
4. `process_create(块)`（落 pid 10——fillers 5/7/9 与旧相位相同，**SHELL_PID 常量语义延续**）；
5. **不做** `map_block(0x40400000)`（见 AD-3：数据面在同一块内，零第二映射）；
6. cap grant FS_READ|FS_WRITE（长授权，handle_exec ⑥ 同款）→ pm 自身刷新 → watch（F1b）→ GO（EXEC_GO_MAGIC + W HPA）；
7. 记录 `SHELL_W_HPA`（复用既有字段；块 owner = pm，退出路径 `sender == SHELL_PID` 分支释放——见 AD-9）。

**协议零新增**：GO 魔数/载荷、CMD_EXEC/CMD_RUN、退出协议、op 6 全部沿用。`exit` 级联触发点（`sender == SHELL_PID(10)`）、handle_exec 的 `SHELL_PID` 授权刷新、exit_protocol_steps 的 `SHELL_W_HPA` 释放分支**全部零改动**——pid 10 固定是 AD-2 的核心收益。

### AD-3 单块布局：镜像块即数据面块

shell app **只有一块**（2MiB RWX，映射 VA 0x40000000），数据面区位于同一块内的保留区：

| 区 | 块内 offset | 用途 |
|---|---|---|
| [0, STORE_IO_SIZE) | < 0xC000 | vfs↔store 数据面（协议硬编码 offset 0；E4 ①b 48KiB）。**与 `.text` 重叠**——vfs `StoreIpc` 必须 save/restore；STAT 不得再 checkout 取 size |
| [0, _stack_top) | < 0x14000 | 代码/rodata/data/.bss + 16KiB 栈（**链接布局断言收紧点**） |
| 0x10000 | — | （v1 不使用；blktest 为子进程，用其自身 W 块——预留对齐） |
| 0x14000 | PATH_OFF | vfs 客户端 path 区（shell 写 → vfs 读） |
| 0x18000 | DATA_OFF | vfs 内容/ls 结果区 |
| 0x1C000 | SHELL_ARGV_OFF | 子命令 argv 转发区（pm 经 `SHELL_W_VA_PM + off` 读——隐式源，CMD_EXEC 零改动） |
| 0x1F000 | ARGV_OFF | 自身 argv 块（pm 写入；与 apps 既有协议一致） |

- **布局断言**：`apps/linker.ld` 的 `ASSERT(_stack_top < BASE + 0x1F000)` 收紧为 **`< BASE + 0x14000`**（共享脚本单处改动；13 个既有 bin 布局余量已核实——当前最大 ws 布局 ≈0x8000，均 < 0x14000；链接期断言保证新 bin 不越界）。
- vfs/blk/pm 的 HPA+offset 协议不变（shell 发送自身块 HPA + PATH_OFF/DATA_OFF——同一 HPA，自己映射内读写）。
- **不做** `map_block(0x40400000)`：消灭第二映射（无 mmu 别名面），且 exec 链为其他命令分配的 W 块流程不受影响。
- 复用：`apps::client` 的 `wait_go/send_msg_mut/recv_msg_mut/wait_reply/vu32/vu64/w_hpa/pm_cap_query/probe_exit`；shell 自写 `vfs_io`（协议同构、数据面 VA 指向自己块内区）；纯逻辑（tokenize/dispatch/路径解析）进 `apps::cmd` 或 shell 内可注入模块 + host 单测。

### AD-4 VERIFY 保留服务 shell（测试归测试）

- **VERIFY（'V'）**：J 相位继续 precreate 服务 shell（cache 映像，pid 10）——B1–J 全链 76+ 判定**逐字零迁移**；J 相位内建命令、关断级联、死亡计数全不动。
- **NORMAL（'N'/'D'）**：boot 走 AD-2 的 app shell；服务 shell 的 NORMAL 路径（exec/demo 等）成为 VERIFY 驱动死面——**保留代码**（与 client-store/client-test 同为 VERIFY 场景进程的先例，W2 A3），不删除、不 gate 改造。
- 原则：测试归测试（Task K）；单一 shell 化（VERIFY 也切 app shell + J 判定迁移）为**后续演进项**（触发条件见 §6）。

### AD-5 v1 命令面（与现 NORMAL 等价）

内建：`cd`（cwd = 本进程状态，vfs STAT 校验 + ENOTDIR 结构化）、`exit`（pm 退出协议 → NORMAL 级联）、`help`（分组）、`about`/`feat`（N3 小件）。其余全部 `/bin` PATH exec（14 命令，含新增 shell 自身）：vfs STAT `/bin/<cmd>`（ENOENT → unknown command 结构化行）→ 路径类命令 argv 按 cwd 解析为绝对路径（resolve_path 语义）→ argv 转发区（0x1C000）→ CMD_EXEC → 前台存活探针。W2/W2-FIX 面：`[A]/[B]` 标签（op 6）+ 空闲段每 512 次 NoData 前台跳变重印；FS 授权自刷新（CapDenied → CMD_CAP_GRANT 自授 + pm 刷新 → 重试一次）；N2 banner（'N'/'D'）。

### AD-6 demo ×7 → roadmap（v1 不迁移）

- 理由：镜像预算（≤15872 硬限，双层校验）下 400+ 行 demo 故事线不可容纳；用户 v1 范围 = 核心 REPL/解析/分发。
- 影响：interactive-debug 注入序列删除 demo ×7；N3 判定段（help/about/feat 锚点保留——文案逐字、前缀无关锚点）demo 锚点删除；**W1/W2 ws 计数重基线**（demo ws 贡献的 list/create/destroy 计数从断言期望中扣除——见 §6）。

### AD-7 输出格式与判定迁移原则

- 协议/证据行：`[sos-services] apps-shell: ...` 前缀，`if !quiet()` gate（'N' 静默）；委托行（cd）`if !clean()` gate（'D'/'V' 打印、'N' 静默）——与 apps 既有惯例（`[sos-services] apps-echo:` 等）一致。
- 用户可见行（提示符/banner/回显/命令结果/错误行）：**不 gate**。
- **提示符、banner、unknown command、help/about 文案逐字延续**（锚点多为前缀无关子串 → 零/低迁移）；仅 `[sos-services] service-shell:` 全前缀锚点迁移为 `apps-shell:`。

### AD-8 嵌套 shell / CMD_EXEC 显式 argv 源 = roadmap

v1 保持 CMD_EXEC 隐式 argv 源（`SHELL_W_VA_PM`——boot shell 块固定映射，协议零改动）。嵌套 shell（用户运行 `/bin/shell`）需要 CMD_EXEC 载荷增加 argv 源 HPA 字段（CMD_RUN 已有 [16..24] 先例，M1）——列入 roadmap（§6）。

### AD-9 资源账（不变式）

- 区块池 8：稳态 **6/8**（store 3 + blk W 1 + vfs 1 + shell 单块 1）；exec 子命令峰值 **8/8**（+镜像+W）；`run hello` 峰值 **7/8**（+1）。与现状一致。
- 进程槽 14 / IPC 池 88：不变。
- 退出账：boot shell 单块 = `SHELL_W_HPA` 记录，`sender == SHELL_PID` 分支归还；**boot exec 不得写入 M2_EXEC_PID**（防与 exec_freed 双重释放）；崩溃路径（F1b）经 watch 死亡记录走既有失效流程（不触发级联——与服务 shell 现状语义一致）。
- B workspace：B 的 pm 运行同一 normal_boot（B-clone）→ B 亦 boot app shell（B 的 /bin 已填充——W2 实证），同 pid 10 语义、同区块账。

## 4. 依赖方向与数据流

```
src/bin/shell.rs ──► apps::cmd / apps::client ──► sos_services（协议常量/console/syscall/quiet/clean）
                                        └──► shared（Message/Error/syscall 编号）
服务调用面（IPC）：vfs（STAT/READ…）、pm（CMD_EXEC/CMD_RUN/CMD_CAP_GRANT/退出协议）、syscall（11 getchar / 10 time / 12 op 6）
共享块数据面：PATH/DATA/argv 转发 = shell 自身块；禁止 IPC 消息流冒充内容（D52 不变量）
```

- 启动：run.sh 装配 → 内核 → pm normal_boot（store→blk→vfs→/bin 填充（含 shell）→assembler→**boot exec /bin/shell**）→ GO → REPL。
- 命令执行：REPL → parse → dispatch → vfs STAT → CMD_EXEC → pm（READ→块→argv→create→grant→watch→GO）→ 前台探针 → 回读行。
- 退出：`exit` → exit_request → pm（sender==10 → NORMAL 级联；SHELL_W_HPA 归还）→ 批准 → 内核 exit。

## 5. 判定迁移清单（run.sh 三段；本清单为骨架，coder 以 run.sh 实际锚点逐行核对）

| 判定段 | 处置 | 说明 |
|---|---|---|
| VERIFY（'V'） | **零改动** | 服务 shell 不动；pm 的 normal_boot 改动 NORMAL gate；VERIFY 分支路径逐字（quiet()=false 全打印） |
| interactive-debug（'D'）提示符 `sos:/>` / banner / 零洪水 / exit protocol pid 10 / cap grant → pid 10 / vfs/стore 行 / app 行 / run hello 三行断言 / W2 HS 行 / W2-FIX switch 拒绝 + `[B]sos` 重印顺序断言 | **保留（零迁移）** | 格式逐字延续；pid 10 固定 |
| cd 委托行 `[sos-services] service-shell: cd -> ok (cwd = /tmp)` | **迁移** | → `[sos-services] apps-shell: cd -> ok (cwd = /tmp)` |
| unknown command 行 | **保留** | 文案逐字（前缀无关锚点） |
| help/about/feat 段 | **保留（文案逐字）** | 帮助命令列表更新为实际命令面（含 demo 移除）→ 涉及锚点若含 demo 列表则迁移 |
| demo ×7 段 + 注入 | **删除（→ roadmap）** | 注入序列删除 demo 条目；N3 判定块 demo 锚点删除 |
| W1/W2 ws 计数断言 | **重基线** | demo ws 贡献的 list/create/destroy 计数扣除；B 侧 ws list 保留 |
| exec 链行（`exec /bin/ls -> pid N`） | **保留** | pm 侧行；首个 exec 目标变为 shell 自身 boot 行（新增 pm 证据行：boot shell exec，'D' 打印） |
| B 侧 shell 行（FS 授权自刷新等） | **迁移** | 同 cd 委托行规则（前缀换 apps-shell） |
| interactive（'N'） | **零改动判定** | 提示符 + banner + 零噪音扩展断言 + 退出码 0；注入序列删除 demo snapshot |

**新增证据行**（'D' 打印、'N' 静默）：pm boot shell exec 链行（`NORMAL boot shell: exec /bin/shell -> pid 10 (...)`）、`/bin populated: 14 commands`（触点 6）。

## 6. Roadmap（shell 特性增量——单一权威已迁 `crates/apps/ROADMAP.md` §2.1）

> **2026-08-17 增量分析裁定**：`/bin/shell` 是 OS 启动后的默认交互 shell，在 coreutils 框架中**作为一个 app 独立演进**——v1 之后的一切特性增量（环境变量 / 历史记录 / 管道与重定向 / 退出码与 `&&`·`||` / demo ×7 迁移 / 行编辑增强 / 嵌套 shell / VERIFY 单 shell 化）由 `crates/apps/ROADMAP.md` §2.1 驱动立项（Task M 系列批次，与其它命令同治理；每条带 ceiling/trigger/upgrade）。**本文件只管 v1 实现与判定迁移**，特性表不在此重复维护（单一权威原则）。

## 7. 验证标准（可证伪）

1. **尺寸**：shell 镜像 ≤ 15872（vfs WRITE 硬限）且 < 16KiB 槽——构建产物实测 + run.sh 打包前置校验 + pm 运行时检查三层；链接期 `ASSERT(_stack_top < BASE + 0x14000)`。
2. **host**：`cargo test -p apps` 全绿（新增 tokenize/dispatch/路径解析纯逻辑单测 + bin 表一致性 13→14：项数/tag 唯一/槽对齐）。
3. **VERIFY**：1/1 全判定逐字回归 + EXIT=0 零 panic（服务 shell 路径零漂移——最高风险门禁）。
4. **interactive-debug**：迁移后判定集 ≥3/3（含 boot shell exec 证据行、cd 委托行新锚点、未知命令、W1/W2 重基线计数、B 侧 [B]sos 重印顺序断言、关断级联、SRST 0）。
5. **interactive（'N'）**：迁移后判定集 ≥3/3（提示符 + banner + 零噪音扩展断言 + run hello 三行断言 + 退出码 0）。
6. **区块账**：稳态 6/8、exec 峰值 8/8、run hello 峰值 7/8——pm 注释行级核算 + 运行期 alloc 日志核对。
7. **退出账**：shell 协议退出 → 级联收口 + 单块单次归还（无双重释放）；shell 崩溃（F1b 注入）→ 死亡记录 + 失效流程 + 无级联（与服务 shell 语义一致）。
8. **B workspace**：B boot app shell（[B]sos:/>）+ B 命令族 + B 退出收口。

## 8. 风险与缓解

| 风险 | 缓解 |
|---|---|
| shell 镜像超 15872（demos 已剥离仍超限） | **Reject Condition → 打回架构师**：评估 lean 化（去 about/feat）或 FS_CONTENT_MAX 扩容（vfs 协议契约变更，另裁决） |
| 单块布局断言收紧影响既有 13 bin | 链接期断言 + 构建实测全部 bin 布局（当前最大 ws ≈0x8000 < 0x14000） |
| VERIFY 判定漂移（pm 共享路径改动） | 约束：normal_boot 改动全部 NORMAL gate；exit 路径 SHELL_PID 分支零改动；VERIFY 1/1 门禁 |
| 判定迁移遗漏 | §5 清单 + coder 逐行核对 run.sh + 架构师 review 交叉核对 |
| W 块交接/双重释放 | AD-9 不变式（boot exec 不写 M2_EXEC_PID；SHELL_W_HPA 单次归还）+ 退出账验证 7 |
| O2 误编译/共享面纪律 | 沿用仓库 volatile 纪律（GO 载荷/W 块数据面/argv 区读写 volatile；跨 ecall 不普通读） |
| B workspace 行为漂移 | B 同款 boot exec + B 侧判定迁移 + 验证 8 |
| chardev/W2-FIX 面 | 不涉及（其他 agent 线处理）；shell app 不触碰 console/输入交付链 |

## 9. Coder Task Specs（顺序执行：A → B → C，单一 coder；合并顺序同）

### Task A：apps crate——shell bin + 注册表（coreutils 侧）

- **Implementation Goal**：`crates/apps` 新增 `shell` bin：REPL（prompt `[A]/[B]sos:cwd>` + getchar 轮询 + echo/backspace + 前台跳变重印）+ parse/dispatch（tokenize → 内建 cd/exit/help/about/feat | PATH exec）+ vfs STAT/READ 客户端（自块数据面）+ argv 转发（0x1C000 区，隐式源）+ CMD_EXEC 等待 + 前台探针 + FS 自刷新 + banner + 结构化错误；`apps/linker.ld` 断言收紧 < 0x14000；`bin_protocol` 追加 `TAG_SHELL`（"shel"）+ `BIN_APPS` 第 14 项 + `SHELL_BIN_LEN`（构建后实测）；纯逻辑（tokenize/dispatch/路径解析）host 单测。
- **Allowed Change Surface**：`crates/apps/`（src/bin/shell.rs、src/lib.rs 纯逻辑模块、linker.ld、Cargo.toml、tests/cmd_tests.rs、COREUTILS.md §3/§6/§7 索引）；`crates/sos-services/src/lib.rs` `bin_protocol`（TAG_SHELL + BIN_APPS + SHELL_BIN_LEN）。不得动：service_pm.rs、run.sh、服务协议语义、shared/。
- **Required Invariants**：COREUTILS.md §5 十要素逐条；镜像 ≤15872；布局 < 0x14000（链接断言）；argv 区/数据面区互不重叠；协议行 quiet() gate、用户可见行不 gate；退出走 exit_protocol()；panic handler 声明；纯逻辑不依赖绝对 VA（注入/纯函数可测）；BIN_APPS 顺序与 run.sh 顺序互指（本任务先登记，Task C 同步）。
- **Authorized Complexity**：单 bin ≈600–800 行（REPL + 客户端 + 内建）；apps::cmd 纯逻辑模块新增（tokenize/dispatch/路径解析，host 可测）；复用 apps::client 能力优先。
- **Forbidden Simplifications**：不得绕过协议（禁止直读 vfs/pm 内存替代 IPC）；不得用「手写中间状态」替代真实 exec/退出链；不得为省尺寸删减既有命令面等价性；不得 gate 用户可见输出。
- **Dependencies And Ownership**：依赖 Task M4（COREUTILS/ROADMAP 已存在）；lib.rs bin_protocol = 共享契约（本任务唯一 owner，Task B/C 只消费）；无并行任务。
- **Verification Tier**：Tier 2（host 单测 + QEMU interactive-debug 全判定集；判定迁移清单 §5）。
- **Deferred Concerns**：env/历史/管道/demo/嵌套 shell = §6 roadmap（本任务不实现）。
- **Reject Conditions**：镜像 >15872（打回架构师裁决）；任何既有 bin 布局越 <0x14000 断言；host 单测或 QEMU 判定失败无法归因。

### Task B：pm——boot shell exec 变体（OS 侧）

- **Implementation Goal**：`service_pm::normal_boot` shell 相位改为 AD-2 boot shell exec 变体链（单块：alloc @ SHELL_W_VA_PM → BOT_BLOB → fillers 5/7/9 → vfs READ `/bin/shell` → 拷 offset 0 → argv 块 argc=0 → process_create → grant FS（app + pm 刷新）→ watch → GO（EXEC_GO_MAGIC + W HPA）→ 记录 SHELL_W_HPA，**不写 M2_EXEC_PID**、**不做 map_block(0x40400000)**）+ 'D' 打印证据行（'N' clean gate）；退出路径零改动（SHELL_PID 分支既有）。
- **Allowed Change Surface**：`crates/sos-services/src/bin/service_pm.rs`（normal_boot shell 相位 + boot exec 辅助函数；exit/级联分支**零改动**）。不得动：VERIFY 路径（j_scenario 等服务 shell 创建）、handle_exec 本体（可提取共用步骤函数，但 CMD_EXEC 语义/载荷不变）、其他服务。
- **Required Invariants**：pid 10 固定（fillers 5/7/9 不变，n_create_filler 期望 slot 断言）；区块账 6/8 稳态、峰值 ≤8/8；单块单次归还（无双重释放）；VERIFY 分支路径逐字（quiet()=false 全打印）；崩溃路径 = 死亡记录 + 失效（无级联）；argv 隐式源 SHELL_W_VA_PM 不变。
- **Authorized Complexity**：boot exec 辅助函数（与 handle_exec 共用 vfs READ/argv/GO 步骤的提取——若提取需保持 CMD_EXEC 语义与证据行逐字）；无新协议/新字段。
- **Forbidden Simplifications**：不得复用 handle_exec 的回复流程伪造 sender；不得跳过 watch/grant/GO 任一步；不得把块双映射到 0x40400000；不得改 SHELL_PID 常量或级联触发条件。
- **Dependencies And Ownership**：依赖 Task A 合入（BIN_APPS 含 shell 项 + SHELL_BIN_LEN 真实值）；service_pm.rs 本任务唯一 owner。
- **Verification Tier**：Tier 3（VERIFY 1/1 全判定回归 + interactive-debug/interactive 判定集 + 区块账/退出账运行时核对）。
- **Deferred Concerns**：CMD_EXEC 显式 argv 源 HPA = §6 roadmap；VERIFY 单 shell 化 = §6 roadmap。
- **Reject Conditions**：VERIFY 判定任何漂移；pid ≠ 10；稳态区块 ≠ 6/8 或峰值 > 8/8；双重释放；boot exec 与 M2_EXEC 记录冲突。

### Task C：run.sh / 判定迁移（协同面收口）

- **Implementation Goal**：run.sh（+ 需要核查的 verify-normal.sh / normal_retry.sh）按 §5 清单迁移：shell 第 14 槽（IMG 变量 + 打包循环 + BIN_LENS 14 项）；interactive-debug 注入序列（删 demo ×7）+ 判定段迁移（cd 委托行新锚点、unknown command 保留、N3 段 demo 删除、W1/W2 ws 计数重基线、B 侧 shell 行新锚点、新增 boot shell exec 证据行）；interactive 注入序列（删 demo snapshot）；`/bin populated: 14 commands` 触点；docs 同步（PLAN.md Task 行验证摘要 + crates/README.md apps 行）。
- **Allowed Change Surface**：`crates/boot/run.sh`、`crates/boot/verify-normal.sh`（核查）、`crates/boot/normal_retry.sh`（核查）、`docs/PLAN.md`（Task Shell-app 行验证记录）、`crates/README.md`（apps 行）、`crates/apps/COREUTILS.md`（§7 触点核对，若有变化）。不得动：VERIFY 判定段、服务 shell 路径、hivebase/kernel。
- **Required Invariants**：VERIFY 判定逐字；判定迁移清单逐项落实（无遗漏锚点、无残留 demo 锚点）；计数断言重基线精确（W1/W2 ws 计数 = 扣除 demo ws 后期望）；B 侧判定保留。
- **Authorized Complexity**：判定段文案调整（锚点字符串）；注入序列节奏调整（demo 移除后的 sleep 节奏复核）。
- **Forbidden Simplifications**：不得以「放松断言」替代真实判定迁移；不得删除既有保留锚点；不得手写日志伪造证据。
- **Dependencies And Ownership**：依赖 A+B 合入（shell bin 存在 + pm boot 链输出格式确定）；run.sh 本任务唯一 owner。
- **Verification Tier**：Tier 2（QEMU interactive-debug ≥3 + interactive ≥3 + VERIFY 1/1 回归门禁全跑）。
- **Deferred Concerns**：无（本任务为收口）。
- **Reject Conditions**：任一保留锚点丢失/误删；VERIFY 回归失败；计数重基线错误（与 W1/W2 判定语义不符）。

## 10. Review Plan

- **Task A review**：十要素逐条；布局/尺寸断言；纯逻辑 host 单测真实性（注入接缝）；argv/数据面不变量；quiet/clean gate 正确性；输出格式与 §2 映射一致。
- **Task B review**：pid 10 与区块账核算；单块归还路径（SHELL_W_HPA vs M2_EXEC_PID 无冲突）；VERIFY 分支逐字（diff 核对）；崩溃/退出语义与服务 shell 等价。
- **Task C review**：§5 清单逐项核对 run.sh 实际锚点；W1/W2 计数重基线数学核对；注入序列与判定一一对应。
- **最终集成 review**：interactive-debug 全判定集 1 次独立复验 + VERIFY 1/1 独立复验；NORMAL 交互实测（提示符/命令族/exit 级联）；B workspace 复验；区块账/退出账行级核算；文档一致性（本文件 vs PLAN.md vs COREUTILS.md vs crates/README.md）。
- **回看范围**：service_pm.rs normal_boot/exit 路径、apps crate、run.sh 三段判定、verify-normal.sh/normal_retry.sh、docs/PLAN.md、crates/README.md。

## 11. 文档与契约更新

- 本文件（新增，D54 权威）；`docs/ARCHITECTURE.md` §2.1 追加 D54 指针（D49 对 NORMAL 被取代，VERIFY 保留）；`docs/PLAN.md` Task Shell-app 节 + 状态表行 + 当前路线更新；`crates/apps/ROADMAP.md` §2.1 shell 特性条目（历史记录新增；env/管道引用既有 ⑥④）；`crates/apps/COREUTILS.md` §3 命令分类/§6 预算表更新（14 命令 + shell 布局断言）；`crates/README.md` apps 行。
- 不新增公共契约：syscall/CMD_EXEC/CMD_RUN/退出协议/GO 全部不变（AD-2/AD-3/AD-8）。
