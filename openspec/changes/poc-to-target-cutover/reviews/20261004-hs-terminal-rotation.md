# HS terminal guest 退出与 SRST 轮转复审（2026-10-04）

冻结基线 `6f91c5fb0f07c3ad41c7398e912bd058e08e68fd`，24份输入/14份source-Cargo，按原guest四态、退出/SRST与旧轮转函数合同核18项。确认一个限定P2：VERIFY 的 B workspace 已创建后，最后一个 guest 再次 SRST，被标 Done 后仍因 `rotate_to_next(current).unwrap_or(current)` 留作下一轮 current。已独立立[terminal重入项目](../../legacy-srst-terminal-guest-reentry/proposal.md)，4项未实施；本轮不改产品源码、原tasks、spec或架构正文。

本轮是上一份[HS轮转/RPC报告](20261004-hs-rotation-rpc.md)的 caller 接缝补审。已修复的 idle watchdog 负责候选资格；这里的 `None` 不会把 Done 重新标 Running，是 caller 把 terminal current 继续送入 guest entry。原状态没有 Paused/Blocked；future idle hooks没有现行guest caller，本轮不以它们再立重复缺陷。D61/D62沿调度正文的既有引用核对，当前decision index仅保留D44历史项；没有捏造缺失的独立ADR或S1 task编号。umbrella tasks的formal S1栈图不是这条legacy轮转task。

## 1. 原路径与宿主观察

从原 `lib.rs` 精确摘录完整 `run_rotation:530–755`、`close_out_all:760–770`、`reprogram_timer:775–788`，以及原context的GuestState enum/impl，共5段；三个函数体逐字不改。`#[path]`导入原完整sched模块。相邻guest/context表、Workspace、trap、CSR、SBI、console和hart接口均为宿主adapter，`run_rotation` 的 non-formal cfg只用于分型，不能称完整HiveBase或正式工件编译。

宿主 `run_guest` adapter记录原caller实际请求进入的handle/state，再返回脚本trap事件。A首次SRST创建WB，WB第二次SRST使所有条目均terminal；第三次进入请求记录WB Done后在adapter边界用受控panic停止。原loop/sched没有修改或替换这条选择分支；console halt与控制组停止边界也用typed panic，由测试捕获，不是实际guest crash。

```text
entries: [(0, Running { hart: 0 }), (2, Running { hart: 0 }), (2, Done)]
resets: 0, stops: 0, timers: []
```

这是错误现状观察，RC0表示断言确认当前错误，不是修复PASS。五个控制组核另一个Ready successor、最后普通termination、NORMAL SRST、单live timer None、B_READY五点窗口。真实G-stage/B镜像创建、SBI reset、CSR、guest trap均未运行，没有把输入脚本当普通用户可达证明或QEMU hang复现。

## 2. 按合同逐项核对

| 条目 | task/spec 与实现接点 | 判断与证据 |
| --- | --- | --- |
| HT01 | 原guest四态；context:18–45、调度§2.9 | Ready/Running可调度，Dead/Done terminal；原enum/impl逐字进入fixture。不存在Paused/Blocked；不能把普通Thread Waiting模型套入旧guest。 |
| HT02 | legacy与formal分型；lib:529、formal_start | run_rotation在not(formal-boot)下；正式私有bootstrap entry/record不走这条loop。只静态核cfg，不代签formal链接闭包或CSR执行。 |
| HT03 | RR与None；sched:163–181,307–325 | None既可能单个live current继续，也可能没有任何live候选。原10项RR/前台pure tests通过；它们不验证SRST caller，因此原策略PASS不关闭本缺口。 |
| HT04 | termination不得再进入；lib:606–615 | 原TRAP_TERMINATE在None时break；host控制仅一次entry后调用原reset尾段，已标Dead者不重入。 |
| HT05 | timer单live继续；lib:617–630 | 原timer None→continue时sched已把合法current恢复Running；host两次entry均Running，timer adapter记录100。不能把所有None机械改成关机。 |
| HT06 | STIP与无candidate；lib:631–684 | 静态与timer同型，但本轮未脚本执行STIP分支/定向pending注入；真实IRQ、hvip与mtime仍未验收。后续修复须按该接缝保留语义。 |
| HT07 | NORMAL全局SRST收口；lib:685–704,760–770 | host NORMAL控制一次entry后收口所有live条目并到reset/halt adapter；无terminal重入。没有扩大缺陷为NORMAL当前shutdown故障。 |
| HT08 | VERIFY首次SRST创建B；lib:705–728 | 原分支标A Done、创建/注册/标WB Running，再continue。原caller在观察里实际走此分支，创建本身为host stub；不代签B HPA/loader。 |
| HT09 | B_READY五点窗口；lib:560–574 | host由WB的5次timer事件设置Ready并计数，之后原loop先收口再进入下一guest；6次总entry，reset一次。实际shell op6/超时1200点未执行。 |
| HT10 | **P2：VERIFY再次SRST后无successor**；lib:697,732 | A Done、探针Dead、WB刚Done时原rotate返回None；unwrap_or保留WB，下一轮原caller请求WB Done entry，reset0。沿独立项目，不修改旧watchdog。 |
| HT11 | 尚有合法Ready successor；lib:732、sched | 控制组第二次SRST后选另一个Ready条目，第三次entry为Running。缺陷限定无合法candidate；不改变合法选取或Done提供者状态。 |
| HT12 | SRST saved sepc；trap:451–458 | 原合法SRST只返回rotation码，没有推进sepc；再次恢复可能重复同一请求。仅静态核对，没有运行真实trap或证明必然无限循环/所有IRQ时序。 |
| HT13 | entry依赖caller状态；trap:195–212、hs_entry.S | run_guest直接恢复hgatp/hvip并调用_enter_guest，未检查ctx.state；asm恢复寄存器尾段也不做GuestState选择。源码核对，不执行terminal guest或实际机器指令。 |
| HT14 | idle资格与本项分离；sched:330–340 | 原guest不调用idle hook；已经修复的watchdog不能修caller unwrap_or。future idle consumer接线需自己的无candidate合同，本轮不扩为新idle系统。 |
| HT15 | 新change1.1–1.4与最小owner | 要求terminal无successor沿原收口/reset尾段，保留NORMAL、timer/STIP、B首次启动和Ready successor。不添公共枚举/queue/cursor，不以重标Running撤销退出；4任务未实施。 |
| HT16 | 四项既有修复状态导航 | e953 backing5项、caa22 guest说明3项、6f91 restart说明5项、7b8b G-stage5项已勾；导航按原tasks/evidence同步，均为实施收据，本轮没有重跑其测试/构建。G-stage收据另于host执行后采集，不改变已执行输入。 |
| HT17 | 实际host与输入身份 | 成功冻结后原模块10tests＋6项不同接缝观察，9条命令RC0；再2条strict。dep-info只有fixture与原sched两个本地Rust文件，5原摘录按完整输入字节/SHA核验，不声称完整crate依赖。 |
| HT18 | 启动与正式用户consumer | 原HPA项目仍负责retained boot，formal profile同步与C5登录/shell/app-deps沿各自门。此P2及host观察不证明当前整机启动、不授予M1/正式ResetCommit验收。 |

## 3. 交付与限制

全部24输入在成功冻结后的9条执行命令前后SHA稳定。10项原sched tests与6项观察各运行一次；每个有状态观察使用独立process，以免原run_rotation的static收口字段串联场景。预备adapter最初误猜不存在的HiveBase local cargo config，形成未完成的输入ZIP；后续run因未生成index也未开始编译。保留原adapter、partial ZIP及实际观察的恢复记录；修正路径清单后才冻结和编译，不把该准备失败算产品缺陷或测试失败。

只读verifier初次还在一条未使用的辅助表达式中误把compiler的`--emit`参数当路径，出现IndexError；删去该表达式后，实际dep-info仍按原fixture路径核对。原verifier和观察记录另归档，测试/编译工件没有改变，也未重跑测试。

完整[证据manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/hs-terminal-rotation-20261004/manifest.json)保存原输入、5段摘录、fixture、dep-info/observer字节、原命令/输出、准备失败记录、Luna定位和四项状态收据。[只读核验](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/hs-terminal-rotation-20261004/verify.py)只读归档字节，不执行ZIP中的程序。没有Cargo target；独占observer与dep-info在归档SHA回读后删除，其他worker缓存保留。

OpenSpec strict只核文档结构，不代表修复实施。Atlas有scoped symbol定位，但incoming closure空不等于没有caller；四个实际rotate caller以冻结lib原字节核对。本轮仅新增报告、限定提案/证据和两处导航，保留其他聊天的架构及产品修改，总体OS审计继续。

实施追踪（2026-10-04）：[terminal重入项目](../../legacy-srst-terminal-guest-reentry/evidence.md)已在原 `run_rotation` owner 修复 `None` 分支，当前函数与完整sched模块的宿主回归覆盖7个轮转场景并通过RV64 HiveBase库构建。上文进入 `Done` 的记录是修复前冻结观察；真实guest因独立启动链阻塞未复验。
