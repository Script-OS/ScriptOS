# HiveBase 物理账本与租约边界逐项审计（2026-10-04）

基线 `6bb4c53a71342d01660ebd120efc6c834d703de4`。本轮补审 `frame_ledger.rs` 全模块及其正式 owner 调用边界，按 MM-1、BOOT-1、DEV-1 与 D121/D123/D124 核对18项。本轮范围内未确认新的实现缺陷，因此不新增修复项目，不更改产品代码、原任务勾选或架构正文。

最终完整输入保护下，20项原 FrameLedger tests、4项审计宿主观察全部通过；前期相同测试也各运行一次，共48次测试执行、24个不同测试名。原 WorkspaceMemory 的43项 tests 本轮被筛掉，不能计入通过数。没有执行 HiveBase runtime wrapper、RV64、QEMU、实际物理清零或 fence。本报告不代签整机启动、登录、shell 和 `/app`、`/deps`。

## 1. task/spec 与范围

umbrella 没有需要在本轮另建的 `specs/` 副本；权威来自 [D121](../../../../docs/decisions/D121-dtb-resource-adaptation.md)、[D123](../../../../docs/decisions/D123-boot-store-control-authority.md)、[D124](../../../../docs/decisions/D124-modern-virtio-boot-block.md)及原 [plan](../plan.md)/[tasks](../tasks.md)。MM-1 的物理容量根是唯一 FrameLedger；BOOT-1 的分配和归还仍由 typed bootstrap owner 驱动；DEV-1/Frozen 需要完整资源与账本对账。本轮仅补其物理租约机制，不能关闭整项里程碑。

此前 [匿名 operation 审计](20261003-anonymous-operation.md)以原 FrameLedger 运行43项 WorkspaceMemory tests，却筛掉20项 FrameLedger tests；[平台审计](20261003-platform-inventory.md)核 parser 与 RAM 联集接缝。本轮直接运行遗漏的20项，并静态阅读 `frames.rs`、`boot_reservation.rs`、`boot_kernel.rs` 和旧 `alloc.rs` 的消费关系。shared 契约作为实际依赖编译，不把所有 shared 文件列入本轮逐函数审查范围。

当前 RAM 联集、DTB 准入、节点保留、MMIO owner 隔离四个既有修复项目的 tasks 均为5 checked/0 unchecked；这只是当前任务记录，不表示本轮重新执行了其全部验收。调用定位工具返回的缓存行号与物理文件不一致，以下判断以固定的实际文件字节和物理行号为准。

## 2. 逐项判断

| 条目 | task/spec 条款与实现 | 判断和实际证据 |
| --- | --- | --- |
| FL01 | MM-1 / D121 唯一物理容量根；`frames.rs:88–146,182–262` | 初始化从 enabled RAM/reservation 构造同一 POOL；legacy、boot、workspace 都消费原 ledger。runtime wrappers 静态核对；宿主测试仅构造本地 ledger，不执行 POOL 或初始化流程。 |
| FL02 | D121 多 RAM、相邻范围和对齐尾部；`frame_ledger.rs:290–378` | 先排序、拒绝重叠、合并相邻 RAM，再按2MiB纳管；raw byte 与 alignment tail 分开记录。原多范围/尾部 tests 通过，不表示所有平台配置已验收。 |
| FL03 | D121 有界但不静默截断；`frame_ledger.rs:294–306,355–378` | RAM、reservation、frame 三类预算在写入对应容量前拒绝；checked arithmetic 不回绕。512-frame 上限是结构化拒绝条件，不是截断后继续启动。 |
| FL04 | D121 reservation 应由 RAM 联集覆盖；`frame_ledger.rs:381–400,768–779` | 合法相邻跨界保留区成功，两端覆盖不掩盖实际 hole。跨界/真实 hole 宿主观察通过；既有 platform 联集修复保持原归属。 |
| FL05 | MM-1 reservation 不可分配、不可由 runtime 归还；`frame_ledger.rs:245–250,470–489` | free candidate 同时要求 owner=Free 和 reservation mask=0；free 仅接受 exact LegacyRuntime frame。原保留区 test 通过。mask 不是另一个可退款 owner。 |
| FL06 | MM-1 legacy 区间操作的失败原子性；`frame_ledger.rs:492–527` | 全区间先核 alignment、owner 和 matched count，再统一修改；尾部已占用或未占用都不改变有效前缀。新增双向前缀观察通过。 |
| FL07 | MM-1 typed owner 不被 generic free/mark 回收；`frame_ledger.rs:478–527` | Boot、Workspace 与两种 Quarantine 均不满足 LegacyRuntime 释放条件。原混合 owner test 与组合观察通过；释放 Workspace sibling 不退款隔离容量。 |
| FL08 | BOOT-1 / D124 连续 extent 不能跨物理洞；`frame_ledger.rs:631–661` | 搜索核相邻 frame 的实际 base，Free 的数组邻接不等于物理邻接；洞后重新起算。原失败、洞后起始及 ordinal scatter tests 通过。 |
| FL09 | BOOT-1 typed boot identity；`frame_ledger.rs:532–556,665–696` | live/quarantined 的相同 purpose/epoch/ordinal 不可重领；exact extent 与全部 frame owner 预检后归还。原重领拒绝和 exact ownership tests 通过。 |
| FL10 | BOOT-1 boot token 的实际生命周期；`boot_reservation.rs:105–120,422–458,688–729`；`boot_kernel.rs:659–687,702–746` | ledger 本身允许已归还 boot tuple 再次领取，不能宣称它独立阻止 boot ABA。实际 reservation authority 递增 epoch、Closed token 拒绝再次 close；kernel 的回滚使用 Option::take 消费原 token，重试仍须重领。未发现当前生产 caller 保留旧 token 后释放新 owner 的路径；这些 owner 仅静态核对。 |
| FL11 | MM-1 Workspace lease identity 不因同址重用复活；`frame_ledger.rs:562–574` | 原 ledger 的独立 checked epoch 在成功分配时消费；workspace slot/generation、epoch 与 extent 共同匹配。原同址旧 token test 及审计观察通过。 |
| FL12 | MM-1 Workspace release/quarantine 的完整预检；`frame_ledger.rs:577–628` | 所有 frame 必须 exact identity/extent 且无保留位；失败把 move-only lease 交还调用者，不提前释放前段。原 late-frame 错配与错误 identity/range tests 通过。 |
| FL13 | MM-1 不确定关闭保留容量；`frame_ledger.rs:612–628,699–718` | Quarantine 改 owner 类，不改 Free；typed release、legacy free 与新 claim 均不能回收它。原 boot/workspace 隔离 tests 通过；没有实际 DMA/reset 故障运行。 |
| FL14 | MM-1 物理 charge 与 logical commitment 分开；`frame_ledger.rs:404–459` | `allocated = legacy + live boot + live workspace + quarantine`；保留位和 owner 不重叠是构造/分配 API 保持的不变量。workspace counts 按 exact identity 统计完整2MiB frame，不伪造4KiB resident/Preserve receipt。原全 owner 分区 test 通过。 |
| FL15 | MM-1 epoch 耗尽和失败回滚；`frame_ledger.rs:1286–1300,1315–1408` | 低级失败不消费 epoch；成功领取后上层回滚仍消费 epoch，避免同址重用。原耗尽 test 与原 WorkspaceMemory 部分 claim 失败 test 通过，旧 commitment/receipt 保留。 |
| FL16 | D124 opaque lease 与 CPU/DMA mapping authority；`boot_reservation.rs:310–370,499–533` | QEMU HS-Bare profile、decision hart 与 exact lease 是 mapping 前提；CPU/DMA 事实分开签发，不能由裸地址取代。仅静态核；本轮观察中的数字地址未被解引用。 |
| FL17 | BOOT-1 / D124 归还前的关闭和 scrub；`boot_reservation.rs:443–458,688–729,1207–1236`；`boot_kernel.rs:795–818` | ledger 不签发 closure/scrub 证明；queue/source/arena 与 kernel backing owner 负责关闭后 scrub、归还或隔离。本轮检查调用顺序，不执行数据面、PTE/TLB closure、HFENCE 或 all-hart ACK。 |
| FL18 | 原 MM-1 / BOOT-1 / DEV-1、C5/C6/C7 完成条件 | host 账本 tests 不替代正式 generation 联合对账、原 HS 栈门、完整 RAM/hart/device 矩阵或普通应用路径。旧 REGION reservations 和 adapter 仍沿 C7 删除门；普通 Workspace、登录/shell/app/deps 沿原 C5 实施与真实运行验收。 |

## 3. 排除的误报与证据边界

Workspace 的物理 epoch 与 boot reservation epoch 是不同 identity。Workspace exact lease 的复用保护由本 ledger 实现；boot token 的线性生命周期还依赖原 reservation/materializer owner。不能将纯 ledger 的公开方法名、可复制 stats 或测试内构造 stale token，直接解释成普通进程可调用这些接口。

`FrameLedger` 是纯账本，复制本地 fixture 供失败前后比较不是创建另一份 production capacity authority。原 runtime POOL 的串行化假设、hart routing 和 trap 关闭仍由正式 runtime 保持，本轮没有执行并发、interrupt reentry 或重初始化。没有新增第二个 epoch 服务、退款表或资源 owner。

## 4. 输入、执行与保全

初始75份输入中65份 source/Cargo 文件均与 HEAD 相同；检查 Cargo dep-info 后发现原 WorkspaceMemory 模块包含独立 `workspace_memory_tests.rs`，补冻结此文件后在76份输入、66份 source/Cargo 文件的保护下重新运行20+4。以最终两条测试命令作为完整依赖证据，前期日志保留且不合并成更多独立覆盖。43项 WorkspaceMemory tests 在最终原 ledger 命令中被筛掉；其4个审计观察同时被筛掉，故原测试输出为20 passed/47 filtered；观察输出为4 passed/63 filtered。

原两个模块通过绝对 `#[path]` 编译，原文件没有替换、摘录或补丁；shared 使用当前本地实际 crate，启用 machine-generation/c4-memory-import。harness 不是 HiveBase 全 crate，也不是实际 SoS/HS 启动。`RUST_MIN_STACK=67108864` 仅设置宿主测试线程栈，不改变 guest/HS 预算。审计观察只使用 ledger 数字地址，不操作这些地址处的内存。第四项同址 stale-lease 观察是原回归的独立调用复核，不扩大其测试能力。

工具版本、全部命令/输出、输入时间边界、harness/lock、实际 dep-info 与测试程序、Luna 的只读条款/状态清单均保全于 [证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/frame-ledger-20261004/manifest.json)。Luna 另读的三份既有修复 tasks 在测试之后收集，属于状态盘点证据，不宣称它们受前两组测试的输入保护。只读 [核验脚本](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/frame-ledger-20261004/verify.py)检查归档字节，不能执行 ZIP 中的程序。

本轮没有修改修复项目状态，也没有把旧报告中带日期的 PROPOSED 历史记录改写成当前事实。仅追加本报告与两处导航；独占 Cargo target 在相关程序和 dep-info 归档并逐文件校验后清理，保留其他 worker 的缓存与所有未提交实现。
