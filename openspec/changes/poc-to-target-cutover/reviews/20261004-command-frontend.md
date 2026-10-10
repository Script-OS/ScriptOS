# 保留命令前端逐项审计（2026-10-04）

基线 `736f8393f37fcbc4caf6178b6c6ae358fa8a8b34`。本轮补查保留 apps 命令库、PM argv 写入和 shell 行编辑接缝，按原 M1/M2、Shell-app、M5–M8、ENV/PIPE/HIST 的实现合同逐项核对，并与当前 C5 StartupData/普通 shell 任务分开。719个仓库物理输入在执行前冻结，包含34项其他工作持有的 tracked 设计改动；实际编译的118项本地 dep-info 路径全部属于该快照，无测试后补取源码。冻结输入不包括工具链、stdlib或外部 registry 源码的全部字节，不声称完整可重现构建环境。

**确认两项 P2 和一项 P3，实现均未修改：**

- P2：公开 safe 的裸地址 argv 读取和静态引用没有表达真实存储前提，归 [legacy-argv-rust-memory-boundary](../../legacy-argv-rust-memory-boundary/proposal.md)，4项未实施任务。
- P2：PM 接受末尾未终止的满容量源，writer 自动补 NUL 后超出 argv 区一字节，归 [legacy-argv-write-bounds](../../legacy-argv-write-bounds/proposal.md)，3项未实施任务。
- P3：Tab 表漏列九个已实现命令，shell 的32项候选容量也不足，归 [legacy-shell-command-completion](../../legacy-shell-command-completion/proposal.md)，3项未实施任务。

三个项目只持有各自最小修复，没有改 OS 源码、根锁文件、权威正文、原 task 勾选或 C5 apply。此前 [Native raw invoke 审计](20261003-native-client.md)与[正式 stream/terminal 审计 I16](20261003-stream-terminal.md)继续持有各自边界，本轮不复制它们的验收。

## Task/spec 与原执行

[apps COREUTILS](../../../../crates/apps/COREUTILS.md)明确 D52–D55 是旧 POC 记录，只对当前 crate 实现负责；[ROADMAP §2.1](../../../../crates/apps/ROADMAP.md)记载 ENV、HIST、Tab 和顺序临时文件管道的实现状态。当前正式 StartupData/EntryContract、shell 与普通应用由原架构和 C5 项目持有；设计 handoff 已勾选不能解读为实现或 guest 通过。

两条原命令均为 `rustup run stable cargo test --locked --offline -p apps --test <target>`，默认 features，专属 target，incremental/debug关闭。`cmd_tests` 实际43项、`line_edit_tests` 实际8项，共 **51个唯一原测试通过，0 failed/ignored/filtered**。Root逐个对照完整stdout、冻结的 `#[test]` 与函数名/行号，不将 host bin 的空 main 桩计为 guest 命令运行。

两份 `#![forbid(unsafe_code)]` 原库 consumer 仅编译到 metadata：safe raw reader、任意/固定基址包装器均被编译器接受；其中函数全部未执行。另用原安全补全 helper 执行九项缺失名观察、两个对照及32项容量观察，共12条。PM 的两个完整函数体逐字提取，仅将底层 VA 原语替换为安全 Vec/RefCell 索引，四条观察核实际写入次数、最大地址及区外 guard。**这些16条观察与两份编译见证均不是51项原测试，也不是修复后通过。**

初始全 workspace `cargo metadata --locked --offline` 试图读取未缓存的 `curve25519-dalek-derive`，RC101；尚未运行测试或生成本轮 Cargo target。改为只列本地包的 `metadata --no-deps` 后 RC0，随后原两个测试各执行一次并通过，未改锁文件或下载依赖。原失败、初版 runner、修正 runner和全部日志保留。库存代理先前误称补全表含齐内建，已撤回并保存修正；Root重新从冻结数组、BIN_APPS、Cargo和实际 classify 计算集合，不沿用该错误结论。

Atlas遵循 project(open)与限定文件查询；RawVaMem和PM writer的缓存行号偏移，以下判定以冻结物理源码为准，未将局部查询的空结果视为全仓调用方不存在。

## 逐项核对

下表 `lib` 指 `crates/apps/src/lib.rs`，`edit` 指其 `line_edit.rs`，`shell` 指其 `src/bin/shell.rs`，`PM` 指 `crates/sos-services/src/bin/service_pm.rs`。

| ID | 原 task/spec 不变量 | 实现、结论与证据界限 |
|---|---|---|
| CF01 | 原 M1/M2与正式 C5 分期 | COREUTILS:6/43、ROADMAP:65限定旧 POC；C5 launch/shell tasks 的已勾选内容明确只为设计交接。本轮不将旧 fixed-VA `/bin` 链签为普通 `/app`/`/deps`。 |
| CF02 | argv 常量/布局一致 | lib:39–46与sos-services/lib:612–616均为 base0x40000000、off0x1f000、max1024、argc16；linker布局末端断言小于0x40014000，源写入区与 argv 区分开。原 geometry test通过；没有新目标链接验证。 |
| CF03 | argc读取与坏计数钳制 | lib:85–96逐字节读LE，结果min16；原header/argc999/zero tests通过。钳制不证明头地址本身可读，裸地址义务归CF07/08。 |
| CF04 | 索引与指针范围拒绝 | lib:103–116先核i<argc、指针不落头/区外。原越界索引、头内与区外指针tests通过；注入mem真实执行解析，未映射低于4GiB的host VA。 |
| CF05 | NUL、UTF-8与空参数 | lib:118–128区内有界扫描，缺NUL/非UTF8返回None；原空字符串/roundtrip/负例通过。这是已物化块的读侧行为，不能替代CF09的源区验证。 |
| CF06 | 纯 parser 的真实借用 | arg_at_with返回寿命绑定`mem`；FakeBlock实际持有bytes，read_bytes有界切片。safe注入本身可保留，不为raw缺陷复制decoder。无效调用的panic与语言访存义务分开。 |
| CF07 | safe raw reader须对公开输入成立 | lib:62–76公开ZST及safe trait方法允许绕过解析层，直接volatile读整数或from_raw_parts任意长度。内部范围注释不是公开调用保证。**F1/P2**；仅编译见证接受该调用，不执行无效访存。 |
| CF08 | 返回引用须有存储寿命依据 | lib:79/134–150用静态ZST返回`&'static str`；任意base与host固定base均无映射/寿命义务。读取器寿命不等于bytes寿命，几何也不证明初始化/不可变。归同一F1，不另立寿命项目。 |
| CF09 | PM源字符串与总量必须合法 | PM:5506–5535核源off+len≤2MiB、argc≤16、头+指针+len≤1024，但内层循环可在源末端结束且无NUL。满长未终止源返回argc1；**F2/P2**。 |
| CF10 | writer最终写入不越argv区 | PM:5545–5583每段自动写NUL。1016非零源实际写1025次、最大相对offset1024、guard从a5变00；同长末尾NUL只写1024次，guard不变。四项safe seam观察，未执行真实VA store。 |
| CF11 | 写入后再启动的实际consumer | PM handle_exec:1839/1875及CMD_RUN原路径先scan再writer；boot shell初始化argc0。当前shell encoder输出末尾NUL，合法路径未被F2观察否定；固定源块、映射、GO都是旧POC证明来源，不是formal StartCommit。 |
| CF12 | tokenize/split_cmd的明确容量语义 | lib:300–336只按ASCII空格，out满则截断；split_cmd保留参数余段空格。原空白/多token/容量/echo余段tests通过，没有引入POSIX quoting要求。 |
| CF13 | 内建与PATH分发 | lib:340–354与shell:716–728实际支持8个内建，未知走Path；原classify test覆盖初始5个。后加3个内建由实际分发静态核对，不声称该原test覆盖全部8个。 |
| CF14 | resolve_path是当前POC有界投影 | lib:360–391显式截断到out/128，空参数取cwd、根目录拼接不加双分隔。原truncate/relative/absolute tests通过；不凭目标Namespace更强要求把已有明确截断语义另报回归。 |
| CF15 | encode特殊命令参数 | lib:822–1021处理pwd cwd、write余段、cp/mv双路径、find -newer、rm选项、tr/cut末参、dd键后路径和echo余段。原综合test覆盖这些例子；不声称逐个命令的VFS实际运行。 |
| CF16 | encoded argv受输出容量约束 | lib:823–830 append用checked_add且含NUL；溢出返回None，原tiny-buffer负例通过。此处容量正确不自动证明PM对另一个坏源的CF09/10成立。 |
| CF17 | PID/seconds和短选项边界 | lib:219–236只收1..3位数字；parse_opts:462–484先核idx<32再移位，未知/组合/--明确。初查移位溢出候选被该guard排除，没有误立项目；原对应tests通过。 |
| CF18 | 当前utility helper的有限语义 | head/tail count、dd、test、line spans、sort/uniq、tr/cut、substring、mtime、hex/cmp/LS解析按原注释执行，相关原tests通过。sort/uniq的span来自line_spans；不声明任意外部span索引有效，也不外推bin I/O。 |
| CF19 | env存储与已有错误出口 | lib:1099–1212 pack/get/set/unset限定原pair数、scratch长度和output容量，覆盖pack/get/set正常替换。unset及坏输入细节以静态核对为主；此POC env无capability生成语义。 |
| CF20 | 变量/PATH的当前语法 | lib:1216–1275展开未知变量为空、未闭合花括号拒绝，PATH跳空段且受bytes界限；原ENV test覆盖正常展开和两段PATH。不补GNU/POSIX语义或把数据变量当可信UserId。 |
| CF21 | 纯重定向/管道与正式stream分开 | lib:1288–1371 token/strip/join/split helpers有界，原PIPE解析test通过；shell仍顺序捕获临时文件。正式并发ByteChannel/EOF/StartCommit闭包归旧I16与C5 shell，不重复立“缺少pipeline实现”项目。 |
| CF22 | byte key decoder与ESC持久状态 | edit:73–146跨字节更新Esc，识别Ctrl/方向/Delete/Tab/history，shell在NoData期间保存状态。原decoder test通过；ASCII筛选是当前输入策略，不凭目标UTF8需求推断新实现缺陷。 |
| CF23 | len/cursor与token替换不变量 | edit:148–309在shell受控len≤256、cur≤len内insert/move/kill/replace；原插入、kill、token和replace tests通过。没有将任意损坏len/lens视为受支持输入，未新增状态对象或无关防御重构。 |
| CF24 | HIST ring/序列化受原owner控制 | edit:322–430与shell:449–535维持count≤50、head模cap、nav≤count；push去相邻重、load重建、dump整行有界。原两项history测试覆盖小环操作与roundtrip；50次满环/跨boot持久性没有本轮执行证据。 |
| CF25 | 命令表覆盖当前注册集合 | Cargo/BIN_APPS均35，classify/dispatch8，并集43；COMMANDS34漏6个bin+3个builtin，九项完整名前缀观察均零候选。shell:555直接消费该表；**F3/P3**。 |
| CF26 | 第二次Tab完整列候选 | shell:549只存32，edit:253受out.len限制。原表空前缀34项时已丢write/ws，原helper的32槽观察确认；补齐九名字后仍需足量存储。归同一F3，通用helper的容量钳制不是另一缺陷。 |
| CF27 | formal StartupData借用与raw entry分工 | shared/startup_abi:152/353从借入bytes按offset/length返回`&'a str`；runtime-native/lib:35保持safe借入解析，:54的裸entry-register路径已unsafe并要求process-lifetime immutable mapping。两条argv格式分期，本轮三修正不改变v2/wire或打开C5生产apply。 |

F1语言判断依照 [read_volatile](https://doc.rust-lang.org/stable/core/ptr/fn.read_volatile.html) 与 [from_raw_parts](https://doc.rust-lang.org/stable/core/slice/fn.from_raw_parts.html) 的公开安全契约；外部I/O的volatile例外也要求有效且不trap，借用必须满足实际存储条件。本轮没有执行错误地址、已释放存储、别名违规、真实guest或QEMU。

完整冻结源码、测试实名、原执行失败/成功日志、两份编译见证、safe补全和PM模拟观察、独立对账、严格校验与专属缓存清理记录见[证据manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/command-frontend-20261004/manifest.json)。[verify.py](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/command-frontend-20261004/verify.py)只核历史证据；追加 `--current` 可核当前源码/foreign与本轮文档。三项目10项修复任务全部未勾选；其他设计改动保留，不重签启动后登录、shell、普通应用及 `/app`/`/deps` 成功运行。
