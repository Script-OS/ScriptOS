# 从 C4 到 M1 端到端：架构与实施分解

> 2026-10-03，盘点基线`1d2d4685bdfa3e247ba9655633e3e24a280a23a6`。**架构语义与实施交接已完成，runtime未实施**。本文件是[plan](plan.md)的展开，不是第二份状态账本；当前C5设计窗口不因本文而成为运行完成。
> 阅读顺序：[已定决策](m1-architecture-decisions.md) → [权威运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md) → [46个切片实施总交接](m1-implementation-handoff.md)。

## 1. 完成的对象与边界

M1是可以真实登录、执行应用、保存数据、重启恢复和受控关机的实验性OS，唯一验收范围仍为[D111十二项](../../../docs/roadmap/milestones/m1.md#31-m1最小相对完善系统里程碑范围d1112026-08-20-用户确认)。C4十一根只证明旧SYSTEM准备链，不是M1。

保留一个normal VM、每kernel本地PM/MM/Audit、每进程一个Thread、Native优先、单seat/session。远程workspace、网络、WASM、多normal/focus、通用内存CoW/file pager、完整group与物理GC后置。普通业务可先成功，审计异步且有界丢失；容量压力暂停新业务。当前持久分支名为fork，clone未来另定。

## 2. 实现基线与目标差距

| 链段 | Current implementation evidence | Target / 后续切片 |
|---|---|---|
| 启动/设备/原始存储 | [C4出口](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)已达，原代十一根正常/恢复/失败及资源证据有效 | B/BP新分阶段profile和两个VM；不把原代历史改成新代实现 |
| Audit | Atlas局部读取audit_main仍Drain到有限易失spool | A1–A4闭合前缀、durable Head、exact ack/退款、压力与启动门 |
| assembler | Atlas局部读取native::assembler_main为prepare_inputs后Ready/sleep | 每VM单writer；F普通SYSTEM/User launch，BP配置和图入口，H分支选择 |
| 身份/包 | C4控制面恢复、Package发布/Native codec有已有证据 | D真实secret/KDF/enroll/auth/admission，F真实用户Promote/Head/普通应用 |
| normal/stream/文件/env | 既有语义和局部机制不能证明真实端到端 | B/C/E独立VM、本机typed通道、可信终端、CoW VFS和Environment |
| 数据管理/电源 | D137/D138已确认实验性边界，无当前formal完整consumer | H静止fork/rollback与I业务cut/数据关闭/HS reset |
| 最终切换 | 旧POC保留至C7 | J完整矩阵/删除清单/Git回退；K唯一正式路径复验 |

Atlas证据是2026-10-03局部入口观察，不推论全仓不存在其他实现。早期shared查询因旧缓存失败的空结果不作证据。本轮无Rust/QEMU验收。

## 3. 用户可观察流程

```text
signed machine input → 两VM各自Foundation PM/MM/Audit → OSReady
  → 固定workspace seed（只在MM前准备，OSReady后执行）
  → 本地assembler普通启动loader（就绪蓝图末项，最小交接完成）
  → 默认上层服务图 → 两侧Audit durable启动cut + trusted Terminal
  → Terminal交互门 → 空库enroll后返回登录 → Verify + exact admission
  → normal namespace/env/detached session → 普通shell StartCommit
  → ControllerReady → seat attach → Action/Native/apps/pipeline
  → 停writer取静止cut → snapshot/fork；选择/rollback后重新登录
  → 显式受权shutdown → 必要数据/选定业务审计durable → raw Close/flush
  → 剩余根/transport收尾 → HiveBase reset → 同盘恢复并重新认证
```

SYSTEM和normal并非同步串行启动；完整依赖见权威组成与实施总交接。配置由各本地assembler持久保存，RO view不依赖完整VFS/env；坏图显式next-boot恢复，不自动回退。SecretBuffer跨服务Move，登录控制在Terminal，loader仅编排服务。

## 4. Change与切片

12个M1 change、46个slice的入口、可并行边界、规格产出与验收表集中在[实施总交接](m1-implementation-handoff.md)。A/B/C/E/F的纯codec和机制可先行；B2→F2→BP3先实现SYSTEM普通服务启动，B3/B4和无用户支持接入后才D4/F3真实User激活。不能按整个change做互相等待。

每项的proposal/design/implementation-plan/tasks均已同步；tasks仅列当前设计成果，未来代码步骤在implementation-plan。H-R [物理回收](../c5-raw-store-space-reclamation/proposal.md)保留独立后置立项，不计M1硬门。

## 5. D111 全覆盖映射

| 验收 | 主交付 change | 最终观察 |
|---:|---|---|
| 1 formal微内核 | ABI-5/CORE-1/AUTH-1/WAIT-1/IPC-1/LIFE-1/P0-B已有切片及修复 + B/F/J/K | 普通User只走formal三trap；wait/IPC/Start/D90；旧0–12/PID路径为0 |
| 2 内存 | B/F | normal VM 4KiB、heap/stack合法fault、guard/W^X、资源无提前退款/复用 |
| 3 可信启动 | B/J/K，复用C3/C4 | 新exact signed来源，PM-first，实际kernel/root不取QEMU loader bytes |
| 4 身份登录 | C/D/G | 非空真实verifier；enroll后重新认证；disable/rotate/revoke与恢复 |
| 5 包与装配 | E/F | staging→Promote→Head→Action；版本更新与旧handle固定；`/bin`非ELF文件 |
| 6 Native工具链 | F/G | 从SDK构建；真实multi-member dependency调用；无runtime名字搜索 |
| 7 VFS/容量 | E/G | 创建/读写/rename/unlink、cwd/symlink、受限data/safe、脱敏空间 |
| 8 env/stdio/terminal | C/E/G | EnvBlock不可变；一个输入消费者；真实并发有界pipe |
| 9 应用闭环 | D–G | shell是普通Action；coreutils用公开接口；completion/失败/exit闭合 |
| 10 数据关机 | H/I | 同盘T6、静止snapshot/rollback/fork投影、凭据排除；rollback干净启动并重新登录；clean仅证明数据关闭事实与选定业务审计持久，最终维护尾部可失 |
| 11 资源自适应 | B/J | 同构建RAM/hart/block矩阵、全部enabled hart可调度、账本集合守恒 |
| 12 熵与验证 | A/D/J/K，复用RNG-1 | 无熵secure操作拒绝；真实消费者；生产test mode与M1旧旁路为0 |

## 6. 先修的审计债务与后置债务

复用已有 change，不把它们混写成新服务实现。以下生产缺陷应在其首个受影响 C5 consumer 之前单独修正/验收；不会因此重开 C1–C4 phase。

| 已有 change | 限定影响与最晚前置 |
|---|---|
| [boot-precontent-backing-cleanup](../boot-precontent-backing-cleanup/proposal.md) | 内容提交前BackingLive cleanup；B新generation/失败回收前 |
| [vm-local-table-topology-integrity](../vm-local-table-topology-integrity/proposal.md) | 本地table alias预检；B/F回收验收前。人工私有PTE夹具不证明用户可达 |
| [wait-terminal-snapshot-integrity](../wait-terminal-snapshot-integrity/proposal.md) | Terminal序号/ACK；C的stream/terminal等待消费者前 |
| [start-stack-binding-integrity](../start-stack-binding-integrity/proposal.md) | 初始Stack kind/pager/population重验；F ordinary StartCommit前 |
| [request-deadline-boundary-integrity](../request-deadline-boundary-integrity/proposal.md) | request deadline==now拒绝；D/F有限调用边界前，不改grant ceiling |
| [boot-slot-negative-corpus-completion](../boot-slot-negative-corpus-completion/proposal.md) | 专项负向覆盖而非已确认认证漏洞；J前闭合 |

版本/header范围冲突由 [native-version-chain-contract](../native-version-chain-contract/proposal.md) 独立裁决；不能由F随手兼容两种解释。[layout-digest](../layout-digest-contract-reconciliation/proposal.md)、[Native接口](../native-interface-state-reconciliation/proposal.md)、[startup](../startup-current-evidence-reconciliation/proposal.md)、[phase](../phase-current-evidence-reconciliation/proposal.md) 等已立文档债务先在相应合同消费前同步，历史checkpoint保留。其余审计目录的文档/证据同步不自动成为A的实现前置，全部保持原change范围与状态。

本轮过程中其他工作新增了[boot import profile合同同步](../boot-memory-import-profile-contract/proposal.md)与[MM import window retirement对账](../mm-import-window-retirement-contract/proposal.md)。已读取其proposal并列为B复用bootstrap/handoff前的合同输入；它们的审计证据和暂存改动属于原工作，本轮不修改、计为自己的验收或重复立项。

## 7. 规格与工件交付

D132–D139已固定owner、来源、提交/失败/恢复与非目标；不再以“待用户决策”阻止实施分解。opcode/LE字段/handle注册、格式codec向量在各首个规格切片固定，真实页/栈/IO/最小RAM在对应工件切片实测。语义完成不代签这些产物，后续agent也不能在不同模块各写一套wire。具体清单见[总交接§3–5](m1-implementation-handoff.md#3-首个规格切片必须交付的内容)。

## 8. 任务状态与开工

唯一ActiveBatch仍由plan §2和phase游标持有。C5设计交接已完成，A1有限实施及C1局部机制host复审状态按原change tasks投影；继续逐项消费审计债务、生产接线、B1/B2及普通启动前置。每slice完成同步真实证据，host/ELF/guest/T6分开。C5出口需A–I/BP适用consumer共同满足；C6不能补生产旁路，C7才做一次默认runtime切换。M1不代表umbrella/FINAL-2完成。

## 9. 本轮文档验证

初版提案检查（2026-10-03）：`openspec validate --all --strict --no-interactive` 为43/43通过；当时42个新增文件的87个本地链接、其中2个fragment及文件末尾/空白检查通过，`git diff --check`通过。十个新change当时共70项未勾选任务。

D132/D133讨论后更新（同日）：加入独立raw回收提案，确认项和仍待讨论的具体协议分别标记；strict validation为46/46通过，57个本轮新增/修改Markdown文件中的417个本地链接与17个fragment、文件末尾/空白检查通过，`git diff --check`通过。只读复核消除了本机通道认证发布者及clone成员关系的两处潜在歧义。这些检查只证明提案结构和导航有效，不证明wire完整或运行时达标。本轮未修改Rust、未运行cargo/QEMU、未产生编译缓存。

M1工程交接完成复核（同日后续）：12个change共46个实施切片；新增D139及权威运行组成，按owner同步启动/PM/MM/IPC/Audit/身份/Terminal/VFS/env/分支/safe升级/关机正文。`openspec validate --all --strict --no-interactive`为58/58通过；本轮95个相关Markdown文件的新增或修改链接共360个、fragment 28个，全部可解析；`git diff --check`通过。链接检查不把历史构建产物路径当成本轮新增交付。未运行Rust/cargo/QEMU，没有新wire数值、工件预算或runtime验收。
