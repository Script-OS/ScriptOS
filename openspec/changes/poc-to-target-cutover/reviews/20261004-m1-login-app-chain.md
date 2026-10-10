# M1 启动、登录与 app/deps 主链逐项审计（2026-10-04）

冻结基线 `fc16f68bf8668b7a87db022bd9ae6ba231ea80fb`。本轮按 A、B、BP、C、D、E、F、G 的33个实施切片，核对权威组成、前置交付物、当前入口、提交/失败边界及真实 consumer 的验收要求。**当前仍不能认定正式系统已能登录、进入普通 shell、运行普通应用，或实际提供 `/app`、`/deps`。**这些缺口已由现有 C5 change 明确承接；本轮未确认需要另行修复的新缺陷，不重复立项，不修改产品实现、原规范或 task 勾选。

历史 C4 出口已有 signed generation 新盘/同盘重启、十一根 Ready、无用户 preparation 和故障回收证据；其输入和范围见[出口复核](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。这只能说明该历史输入完成 C4 启动，不能替代当前工作树复验，更不能证明 M1 用户闭环。上轮 formal-trap 的 S/U fixture 同样不含正式 HS/VS/VU 启动和服务链。本轮没有编译、原 Rust 测试或 QEMU 执行。

## 输入、状态与证据层级

126个物理输入包含24个源码/清单文件和102个文档。24个源码输入均与冻结 HEAD 相同；57个文档未跟踪，另24个受跟踪文档有其他聊天的工作树编辑。本报告保存实际字节与 SHA，不把另一聊天尚未提交的 M1 设计发布为本轮实现成果。语义按 D139 与组成正文的明确修订解释，旧 C3/C4 合同和证据保留其原代际。

七个 B/BP/C/D/E/F/G change 合计29片；加 Audit 的 A1–A4 共33片。它们的当前 tasks 勾选指向设计交接，未来 runtime 步骤在 implementation-plan，唯一进度账本仍为 umbrella plan。Luna 只做了切片、状态文字、字面路径、SHA 和 bin 清单的机械核对，不代替架构判断。记录中17个计划源码路径尚不存在；这仅是这些确切路径的事实，不能单独证明别处没有同义代码。正式 system-services 的 Cargo 清单仍列11个 C4 bin。

源码检查得到的直接事实：

- `system-services/src/bin/assembler.rs:67–180` 核 boot context、调用 `prepare_inputs`、释放 scratch/heap，报告 Ready 后反复 SleepUntil；它没有在这个入口推进普通 launch 或默认 loader。
- `system-services/src/bin/credential.rs:1–4/91–130` 明确无 provider endpoint；恢复历史后报告 Ready并休眠。原恢复机制不能当作秘密输入、KDF、Verify 或 admission 的实际 consumer。
- `system-services/src/bin/identity.rs:49–132` 有真实恢复与 provider 服务循环，不能因此认定 Credential/Terminal 所需认证链已存在。
- `system-services/src/bin/audit.rs:49–90` 将 Drain 记录写入固定私有 spool，offset 只增；这不是 A2–A4 的 durable Head、exact ack、窗口退款和两侧 startup cut。
- `packaging/src/namespace_bindings.rs:1–9/119–130` 是静态 namespace checker，明确不发布 runtime handle；`dependency_bindings.rs:605–634` 从 checked self/直接 ContentBindings 得到 `/app`、`/deps/<alias>`，不追加传递依赖、service 或 absent optional export。
- `packaging/src/native_load_plan.rs:1–2` 是未密封的 host plan；`package-native-core/src/native_load.rs:1–5/109–123` 的 recipe/最终 flags 也不证明 MM 已安装、封页或进程执行。
- `apps/src/bin/shell.rs:1–15/39–73/168–185` 仍依赖旧 Message、固定 PM/VFS PID、固定数据地址和 GO，header 明写 `/tmp/.pipe` 顺序交接。其存在不能满足 C5 的 ShellAction、ControllerReady、typed stdio 或并发 pipeline。

Atlas scoped search/calls用于定位入口；outgoing 查询报告64/41个未解析调用 token，响应仅列出其中部分，namespace 搜索还受既有结构缓存覆盖限制。负向结论以上述物理入口、完整 bin 清单和明确 runtime 状态为依据，不以搜索未命中证明全仓不存在。表内行号来自冻结字节。

## 按 task/spec 逐项核对

以下 `组成` 指 `docs/architecture/lifecycle/m1-runtime-composition.md`；各切片的完整合同见对应 change 的 implementation-plan。表中的“待交付”不新建一份进度状态，也不把计划中的 T1/T2/T3/T4/T6 写成已经运行的测试。

| ID / 切片 | task/spec 与接缝 | 当前实现判断及必须取得的出口 |
|---|---|---|
| MC01 / A1 | 组成§5、Audit plan:22；闭合创建前缀与唯一 in-flight seal/ack | 当前 Drain/spool 不产生该前缀合同。待原 AuditStream 内的有界状态与唯一 codec；跨 Pending/未交付 Terminal、错代、重复 ack 必须拒绝或无重复退款，不能用最大已读 ID 代替闭合。 |
| MC02 / A2 | Audit plan:32；durable Head 后才 exact ack | 现有 spool 是易失记录。待 SYSTEM 真实 raw Object→Head durable→ack consumer；各 Head 边界重启、ack reply-loss 保留原 operation。存过对象不等于 checkpoint 发布。 |
| MC03 / A3 | Audit plan:42；高水位暂停、有限维护预留与净额度 | 当前 finite spool 不能证明长期持续交付。待超过一个窗口的真实业务、暂停仍能落盘/终结、低水位恢复；normal→SYSTEM raw 两侧分别核账，不用一批成功代签循环。 |
| MC04 / A4 | Audit plan:52、组成§5–6；两侧启动 cut 先于交互 | 触发先接受并终结，随后推进 cut，避免等自己的 Terminal。待真实 Terminal 查询两侧 cut/sink；旧代、缺任一侧或 Pending 未闭合不得开门，关闭时固定业务 cut。 |
| MC05 / B1 | normal plan:24、组成§2；Foundation/WorkspaceSeed signed profile | C4 的11根与新三 Foundation/有限 seed 是不同 profile。待 producer/consumer 同代硬切、九 raw domains、普通 SYSTEM authority 与 normal source lease 的输入/owner/grant 表；角色名称不得授权或请求新 seed。 |
| MC06 / B2 | normal plan:34；一次物化、MM接管后退役、seed 延后执行 | 目标复用一次性 materializer，不增第二 bootstrap 服务。待 OSReady 时上层零执行、seed 后续 Ready 的 guest事实，以及未执行 seed、接管前后失败的同一 owner 回收；不重开 MM 后物化入口。 |
| MC07 / B3 | normal plan:44、组成§4；本机 typed 导出与 Move | 等待两侧真实 kernel consumer。每请求绑定双方代际/seq/interface/origin，局部重 mint；Move escrow 发布前后、unknown、peer death 与完成/取消预留均须验收。host 模型或复制 RawHandle 不能代签。 |
| MC08 / B4 | normal plan:54；真实 normal generation 与本地 PM/MM/Audit/assembler | machine预配置容器先以无用户启动，membership 由 D2生成。待独立 G-stage/VMID/handles、normal loader、source lease清理和 all-hart workload/预算证据；不把旧 A/B POC 或 SYSTEM 对端表当本地 authority。 |
| MC09 / BP1 | blueprint plan:21、组成§3；公共 loader 合同与默认 DAG | loader入口不强制所有实现用DAG。待 codec/whole-graph权限预算预检和不同格式 consumer；StartAfter 仅排序，Requires 含失败传播；Live 不等于最小交接或图目标 Ready。 |
| MC10 / BP2 | blueprint plan:33；assembler 单 writer、next-start/last-usable | 现有 preparation Head 不等于配置选择 runtime。待双域分别持久的 exact loader/config/包引用；host 可预置初始选择，在线管理来自真实 owner grant。新选择不改变本代，未全达目标不得发布 last-usable。 |
| MC11 / BP3 | blueprint plan:45、组成:93；普通 loader 与生命周期 | 当前无正式 loader bin/consumer。待 F2 ordinary SYSTEM 先闭合；各服务 BoundToLauncher 由 assembler密封，loader死亡后 PM停止子树，seed不在子树；不依赖已死loader，不自动重启或重发unknown业务。 |
| MC12 / BP4 | blueprint plan:57；SYSTEM/normal 默认图与 Terminal 门 | SYSTEM-only可先接服务，但不得称 InteractiveGateReady。待normal VFS/Env、本机 refs、两侧Audit与Terminal真实Ready后联合开门；完整默认图可用不要求用户已登录。 |
| MC13 / BP5 | blueprint plan:69；坏图的显式同盘离线恢复 | 待VM停止时的 provisioning consumer核 raw/last-usable/工件后改同一 next-start选择；坏盘/缺引用拒绝。无需guest免认证shell，不改凭据或数据、不自动回退。 |
| MC14 / C1 | terminal plan:26；有限 ByteChannel、partial/EOF/credit | 旧 `/tmp/.pipe` 不是此实现。待shared唯一codec与真实队列的partial、wrap、背压、半关闭、broken pipe和取消；超过容量producer/consumer仍交错前进，copyout失败不误消费。 |
| MC15 / C2 | terminal plan:36；普通 UART driver 的 exact grants | 待F2普通启动与机器设备授予；真实UART输入/输出/IRQ、driver死亡撤mapping/IRQ。Terminal只持typed字节接口，不继承DeviceHandle或靠root role取得MMIO。 |
| MC16 / C3 | terminal plan:46、组成§6；trusted presentation/login-control | 无正式 Terminal bin，旧 raw getchar不替代。待秘密采集/取消scrub/旧epoch隔离、可查门状态；秘密不进scrollback/argv/env。Terminal承载控制逻辑，KDF和身份策略留Credential/Identity。 |
| MC17 / C4 | terminal plan:56；detached session→exact ready→attach | 待真实normal stdio/controller refs及跨VMconsumer。ControllerReady联合核密封caller/session/workspace/epoch，清旧输入后attach；detach不等于EOF，SessionLost和ControllerLost分开，失败撤全部准备。 |
| MC18 / D1 | activation plan:22、组成:129；跨服务 Move、本地KDF借映射 | 当前Credential入口只恢复历史。待实际Argon2id规范向量、真实secret→KDF→scrub、栈/heap与Entropy来源；无CryptoReady拒绝新salt操作，已有verifier验证不误要求新salt。 |
| MC19 / D2 | activation plan:32、组成:131；首用户持久提交 | 当前C4 absent-user观察不是首用户。待Prepared credential→UserCreatedFact/membership CAS→Active逐持久边界恢复与first-winner；bootstrap permit绑定真实normal generation，成功返回登录仍需Verify。 |
| MC20 / D3 | activation plan:42；session、一次性admission与撤销 | 待Verify/rotate/disable与exact WorkspaceAdmission真实consumer；commit重验account/membership/credential epochs，deadline边界、旧/已消费会话与撤销竞争拒绝。快照和新boot不能恢复session。 |
| MC21 / D4 | activation plan:52、组成§6；真实登录到普通shell | 待两侧cut/support→Verify→admission→namespace/env/stdio→StartCommit→ControllerReady→attach。pre-Start撤准备、post-Start走D90；shell exit关闭session/overlay/BoundToLauncher子项后回登录。首shell可用批准初始包，无需先实现用户安装。 |
| MC22 / E1 | VFS plan:27、组成§7；typed VFS/Env与CoW格式 | 静态namespace/EnvPolicy不等于File/Directory provider。待4KiB metadata、256-byte inline、64KiB extent的唯一codec及实际record/路径写放大；child scope与长度校验、fork读深度不随lineage增长。 |
| MC23 / E2 | VFS plan:37、namespace权威；durable文件操作及/app/deps接线 | normal服务NoEnvironment恢复；admission后取授权子树。待真实File/cwd/symlink/DataGrant与Package受限只读内容consumer；write/rename/unlink以本branch Head durable为成功，large write/unknown不能伪报全成功或零effect。 |
| MC24 / E3 | VFS plan:47、Environment§2.22.1；base/session/RO EnvBlock | 现有StartupData env引用和policy只是前置。待base CAS、session overlay、immutable RO EnvBlock及父子consumer；旧进程不追随新base、logout不暗写base。Environment位于normal VM、以SYSTEM主体运行，见该文:3与D139，不按旧正文推出全机单实例。 |
| MC25 / E4 | VFS plan:57；授权容量与完整child closure保留 | 待真实统计与raw committed占用对账、满盘旧数据可读、新write失败、reader/snapshot/candidate完整保留。逻辑unlink不能伪报物理free；M1物理GC后置，不为本链额外引入collector。 |
| MC26 / F1 | Native plan:29、D113/组成§9；共同 ordinary launch规格 | 当前assembler入口未消费此合同。待唯一shared codec、Action lookup、Launch prepare/query/abort、EntryContract/MM收据及scoped SYSTEM authority；User另需admission。StartCommit不做Package查询、provider调用或新分配。 |
| MC27 / F2 | Native plan:39；首个普通SYSTEM consumer | host recipe/plan和C4 root成功不能代签。待最小NoEnvironment普通VU entry→typed Ready→exit，再复用同路径启动loader等；由MM准备代码/栈/W^X/guard及Start上下文，首长作用域ReadBorrowed核真实source/live attachment，失败遵D90。 |
| MC28 / F3 | Native plan:49；真实User single-member | 待D4同一首次激活消费真实admission、Assembly/Action、namespace、EnvView、stdio；不得借BootRoot grants或payload身份。实际Completion、heap合法fault/guard拒绝与进程退出回收，unknown查询原LaunchOperation避免双Start。 |
| MC29 / F4 | Native plan:59、组成§9；Promote/Head/运行分离与只读投影 | 静态content_mounts已有exact self/直接export，尚无运行投影。待staging→Promote→AssemblyHead三个提交的真实安装/更新、旧Action/进程pin旧revision、新lookup见新Head；safe候选先durable再随StateBinding共同发布，无迁移拒绝，VFS不竞争另一个当前safe指针。 |
| MC30 / F5 | Native plan:69、Native ELF§2.18.6；多member /deps和资源闭环 | 待真实非纯RELATIVE依赖调用、两个provider版本的可观察结果、相同consumer不同binding的不同closure/instance。host relocation bytes/flags不能代签guest执行、MM封页或all-hart资源回收；运行期不得按SONAME/路径搜索。 |
| MC31 / G1 | shell plan:18、ShellEntryContract；普通shell和最小语法 | 旧shell的REPL功能不是此启动合同。待真实ShellAction入口、slot/StartupData核验、ControllerReady与typed输入；字面word/quotes/escape/$NAME/pipe/redirection有界解析，builtin仅help/cd/export/exit，parser不产生capability。 |
| MC32 / G2 | shell plan:28、D111；公开文件/env/包Action consumer | 旧coreutils不能因名称相同自动完成此片。待真实用户ls/cat等经File/Directory及包接口操作，cwd用Directory handle；权限失败、readonly投影、partial write/cp与结构化Completion/退出码都有公开证据。 |
| MC33 / G3 | shell plan:38、组成§9；并发pipeline、重定向、中止 | 待超channel容量的多stage→file真实输出，预建stdio后连续启动并关shell多余端点；部分Start/早退/crash/broken pipe/旧Ctrl-C与EOF回收对账。末stage默认code不抹掉其他Completion；已truncate的effect不因launch失败消失。 |

## 前置交付物与提交点的交叉核对

`B2 → F2 → BP3` 的 SYSTEM本地部分可以先闭合，随后 B3/B4接normal；不能把所有B和所有BP互相等待。D1先交SecretBuffer合同，C3只消费该合同，真实采集/KDF再联合验收；D4与F3是同一次真实用户闭包的两个consumer出口。E2/E3以NoEnvironment启动并恢复无用户控制状态，用户view晚于admission。这些拆分在总交接:28–40及各plan明确，**未据整change的文字互依报依赖环缺陷**。

同样区分几个容易误判的点：SYSTEM主体不等于SYSTEM VM部署；OSReady不等于InteractiveGateReady；Process Live不等于service Ready；Package Promote不等于AssemblyHead激活；文件树read不等于execute授权；host load recipe不等于密封NativeLoadPlan；AssemblyHead发布不替代VFS普通文件Head提交；旧Action固定旧revision也不允许恢复已撤销safe write lease。正文已有明确owner与提交选择，本轮没有为它们再造服务、兼容桥或第二Head。

未重复运行此前namespace/Native/Identity/Wait等模块测试，也未将历史数量累计为本轮PASS。已有报告只用于定位已审合同与独立债务；例如长作用域D130、request deadline、MM import、boot source等仍须在首个受影响consumer前沿原change验收。H/I/J/K的fork、关机、资源矩阵与生产切换未在本轮完成，整体OS审计继续。

## 验证与交付

9条严格OpenSpec验证命令（umbrella及A/B/BP/C/D/E/F/G）全部RC0；126个输入在每条执行前后SHA均无漂移。它们只验证文档结构，**0次编译、0项原Rust测试、0次QEMU、0份新签名盘**。执行期间其他聊天推进了不在24个源码输入中的boot ELF修复，本轮不将其算作自己的修改或启动复验。

[证据清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/m1-login-app-chain-20261004/manifest.json)包含冻结inputs.zip及逐文件索引、33项范围表、命令/原stdout/stderr、Atlas定位输出、Luna清单和只读verifier。准备脚本首次误猜cmd模块路径导致freeze RC1，修正为实际inline模块文件并加完整路径preflight后成功；只归因于observer准备，原记录见preparation-notes，不是OS失败。未创建Cargo编译缓存；只保存本轮小型审计工件，不清理其他任务的缓存。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/m1-login-app-chain-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/m1-login-app-chain-20261004/verify.py --current
```

默认核归档证据，`--current`另报当前输入漂移、源码/字面路径范围；不运行compiler/QEMU。导航插入有单独publication记录，与另一聊天原有工作树编辑分开。审计交付仅包含本报告、证据与两处导航插入，原架构草稿和原tasks不归本轮提交。
