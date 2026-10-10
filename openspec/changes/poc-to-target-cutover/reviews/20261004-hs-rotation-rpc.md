# HS 轮转、跨 hart RPC 与正式 trap 接线审计（2026-10-04）

本轮从已实现的HiveBase入口补查S1/S2的轮转、请求槽和正式HS trap接线，共22项。确认一项限定P2：**watchdog会把idle-disarmed guest重新选为Running**，已先立 [idle资格修复项目](../../legacy-scheduler-idle-watchdog-eligibility/proposal.md)，5项任务未实施，产品Rust未改。

原guest尚未调用此idle hook，正式C4也走独立入口；本轮不据该机制缺陷声称当前启动失败、真实UART空闲失败或M1多hart运行已经完成。原 [formal profile P1](../../formal-profile-artifact-reconciliation/proposal.md) 与C5/M1 runtime继续沿各自项目处理。

## 输入、原代码与实际执行

冻结HEAD `7a0e7d206e671496d4340dbe2316da694644bd85`，59项输入中44项源码/构建输入全部与HEAD相同；15项文档含本轮4项新提案、1项另一聊天未跟踪组成正文、2项另一聊天的tracked编辑。全部59项在11条命令执行前后SHA无漂移。

Rust 1.98.1 Apple host编译一个独占观察binary。`#[path]`直接导入**原完整** `hivebase/src/sched.rs` 和 `rpc.rs`，没有提取或重写它们的函数；邻接context/lifecycle/workspace/console/mp为宿主mock。context只保留本轮使用的状态字段，lifecycle按原接口返回值副本/unsafe mutable slot；sched观察单线程访问该表，RPC worker仅使用线程局部hart身份和原atomic slot，不并发接触mock生命周期表。dep-info列出的3个本地Rust输入是observer与两个原模块；不声称完整HiveBase crate、SDK/stdlib或硬件构建闭包。

一次原模块test filter实际运行10个RR/前台测试（6个observer filtered）；另6条exact命令分别运行3个调度观察和3个RPC观察，每条1项（15 filtered）。**10个原模块tests在host fixture中通过；6项观察符合预期，其中idle项断言错误现状，不是修复PASS。**加compiler版本/编译及2条strict，共11条RC0。没有Cargo、RV64构建、CSR、SBI、IPI、QEMU或guest执行。

只读覆盖清单扫描58份报告和427个tracked Rust/汇编路径，用于定位；报告常用局部简称/定义，字符串未匹配不表示未审计。Atlas限定查询受旧结构缓存影响，`rotate_to_next`返回空但物理源码存在；归档该输出，不以空结果证明缺少函数或caller。以下行号全部来自冻结字节。

## 按原 task/spec 核对

S1/D60/D61/D62与调度正文§2.9、R1–R11持有旧机制；D112/D121/D126和正式bootstrap持有目标边界。表内“静态”没有隐含guest验证，“host”均指上述mock邻接模块。

| ID | 合同与接缝 | 当前实现、结论和验收边界 |
|---|---|---|
| HR01 | 旧轮转与formal source不能互代；lib:40–62/135、formal_start:6–26 | 旧start/run_rotation受非formal feature约束；formal entry初始化平台后进入raw generation，未沿旧rotation。rpc/sched模块的编译声明不等于formal dispatcher可达。没有构建新ELF或作完整链接调用图证明。 |
| HR02 | init owner不由固定hart0推导；mp:113–143、boot formal entry:15–20 | claim由首个hart原子选举，inventory校验实际init及enabled mask。旧路径拉secondary并做证明；formal额外entry被claim拒绝后halt。当前一vHart record与M1全hart可调度不是同一个出口，D121/B4/J2仍待实际consumer。 |
| HR03 | RPC同hart本地、未知op拒绝；rpc:50–67 | OP_PING回echo、OP_WS转原workspace dispatcher、unknown返回MAX/0。host确实走原call/local_dispatch；workspace实现为echo stub，仅证明参数转发，不代签create/destroy授权或状态效应。 |
| HR04 | 请求字段先于REQ发布；rpc:68–83/91–103 | relaxed字段store→REQ Release，owner Acquire读REQ后读字段；结果字段→DONE Release，caller Acquire读DONE后取结果并发布IDLE。真实原atomic代码在模拟secondary往返通过；没有新hart/设备内存顺序证据。 |
| HR05 | 每hart slot的串行caller前提 | 原call没有额外reservation或重入队列。当前源只在secondary boot prove_rpc及旧trap OP_WS接入；secondary仍park、普通rotation由init执行。未确认现有nested/同hart并发call，不凭未来多vCPU假设报race；将来接新consumer需核该前提，不能把此次host线程模型外推为通用并发RPC。 |
| HR06 | boot ping必须覆盖已启动secondary；mp:856/900–902、rpc:110–122 | successful bringup固定need，secondary先online再发一次PING；serve轮询并同时核online_complete，16M次未齐返回false，lib:189–191 halt。current唯一PING接点不是任意业务计数器。host三模拟secondary取得原往返；online=true由mock提供，不证明enabled/online硬件集合。 |
| HR07 | runtime owner持续poll、外hartpoll无效；lib:557–558、rpc:87–104 | 旧rotation每决策点poll，poll核this_hart==init后才dispatch。host主线程poll完成一个secondarycall；未执行原trap/SBI或实际决策hart调度。忙等/无reentry为现有形态，不能充作M1 transport或停止协议。 |
| HR08 | HSM/IPI/停止quorum与RPC结果分开；mp:821–931、lib:184–193 | 原kick是SBI边界，secondary进入后RPC完成再park，park负责remote fence与halt ack；启动联合检查ping/quorum/fence。本轮全部是静态接线，mock kick不发IPI，没有重跑verify-mp，旧C2证明也不代签C3 scheduler。 |
| HR09 | 队列为owner值快照；sched:78–105 | workspace按occupied handles给值列表，ctx也返回GuestContext副本；runnable=live且非idle，fg同次捕获。没有把活引用跨策略函数传递。本轮workspace和context形状为mock，未证明其真实表/代际回收。 |
| HR10 | RR从current后一位置扫、单guest不切；sched:163–181 | 原tests覆盖双/三live、dead跳过、single None、current dead仍前进，均在host fixture通过。current缺失返回None的静态分支不被写作已测试的销毁当前guest场景；真实workspace owner仍须保留/关闭current锚点。 |
| HR11 | 前台优先不关闭背景饥饿保护；sched:129–135/231–279 | 从后台回fg，从fg仍RR；原5个FG tests通过。三guest下A/B可反复互转，第三eligible Ready须由watchdog保护。rearm控制组实际第64点选第三guest，未把它解释为CPU时长公平或SMP配额证明。 |
| HR12 | 无效pick回退仍核live/idle；sched:201–226 | raw/inject返回经is_valid_pick检查，失败诊断后RR并再次filter。此路径静态核对，未执行inject负例；10个原test仅覆盖pure policy，不能称已验证完整fallback/diagnostic。 |
| HR13 | watchdog计数只应衡量可运行等待；sched:231–279 | selected清0，其他Ready用saturating_add，stable ws序下第一个达阈值强制。现代码漏idle检查，形成HR14独立缺陷。terminal控制组128点保持Dead、skip0；没有把饱和运算当成资格正确性的证明。 |
| HR14 | **P2：idle-disarm不得被watchdog绕过** | 原QueueSnapshot/is_valid_pick均排idle，但apply_starve:251只检查Ready；原rotate:303–319接受force并mark_running。host有效三guest序列的第64点选到idle guest，Running{0}/idle=true/deadlineMAX同时成立；见下节。 |
| HR15 | rearm是显式恢复资格；sched:326–335 | idle_disarm置MAX/idle=true，rearm只置false，不自动武装timer。控制组经原两hook后合法被选；不证明UART/IRQ或timer真实唤醒。inactive计数连续性随原watchdog修复核对，不另建queue/state/唤醒服务。 |
| HR16 | Ready/Running变更归原owner；sched:283–321 | park current→capture→pick/validate→watchdog→mark；无candidate时只有current live非idle才重新标Running。该顺序本轮沿原public rotate实际执行。secondary仍park，未把Running(any hart)的旧形态外推为多执行hart单所有权已验收。 |
| HR17 | formal bootstrap mask/drop只能动指定bit；formal_trap:10–34/56–69 | hideleg/SIE/hcounteren由明确函数形成，hvip按mask只清private VS timer/external，bootstrap最终清HS SIE。3个原pure tests存在但本轮没有编译/执行formal_trap；本表只核源码，不声称CSR行为或masked pending的硬件回归。 |
| HR18 | 大临时frame释放先于raw启动；formal_start:11–26 | initialize_formal_platform是inline(never)边界，配置trap、discover/adopt、frame ledger及reservation失败均halt，返回后才raw start。仅静态核对，不用host邻接模块代签DTB、source认证或HS栈深度。 |
| HR19 | 私有entry替换初始vector并保存exact HS continuation；boot_kernel_entry.S:14–69 | 原asm先保存HS sp/ra/gp/tp及s寄存器，然后安装私有stvec、写已授权hgatp、准备VS寄存器和record frame sscratch。它明确不用GuestContext/HOST_FRAMES/run_rotation；无新instruction/CSR执行证据。 |
| HR20 | trap期间恢复host环境、禁止nested HS解释guest寄存器；asm:77–174 | 原asm从HS sscratch取record frame，保存guest GPR/VS CSR和hardware SPP，再恢复HS continuation、关闭nested SIE、将sscratch清0后call handler；异常走fail loop，返回0才restore。未据字符串或host模型宣称完整汇编/硬件证明。 |
| HR21 | 真正来源/route来自record；boot_kernel.rs:2130–2192、asm:180–233 | 私有unsafe enter/asm提供frame，handler核exact provenance后分流timer、physical IRQ及RFENCE；restore消费hardware SPP，不借guest vsstatus决定返回特权。frame指针依赖此私有owner/asm约定，不是公开Native安全trap客户端；未因此扩张既有Native raw-invoke修复。没有运行错来源/VU IRQ/route故障。 |
| HR22 | 启动证据和目标用户闭环分别验收 | 新host fixture仅运行两个原模块；当前profile比较P1、十一根新盘/重启、正式idle及M1 normal全hart工作均未在本轮复验。C5/B4/J2沿原task交付，旧watchdog修复也不能让普通登录/shell/app/deps自动完成。 |

## P2 的完整原路径观察

mock workspace包含三个有效guest：A为foreground/current，B为Ready，C为Ready。先经原 `idle_disarm(C)` 设置 `idle=true` 和deadline=MAX，没有直接写starve counter或调用private `apply_starve`。随后每次调用原 `rotate_to_next(current)`：普通策略只选A/B，C的原watchdog却每次增加1。第64次，watchdog返回C，原mark_running将其标为Running。

完整stdout观察为 `idle_first_forced=Some(64) state=Running { hart: 0 } idle=true deadline=18446744073709551615 skip=0`。这是有效inactive状态的选择错误；不需要制造非法地址、超容量队列、代际替换或SMP同时修改。反例测试断言当前错误，只用于review，不能合入为修复后的正确性test。

另外两控制：C经原disarm→rearm后在第64点取得合法选择；C为Dead时128点不复活且skip0。三RPC观察分别核local Ping/unknown/WS stub转发、一个secondary原slot往返、三secondary原serve window。每个exact观察在独立进程中运行，PING_SEEN/slot初值不跨案例沿用。在线拓扑、IPI、真实Workspace effect及HS执行均来自mock或未执行，不计作硬件证据。

修复保持同一owner和原计数，不能为一个eligibility漏洞增设状态服务、全局queue或正式idle路径。原guest不调用hook的说明及限定caller搜索被保留；当前formal和NORMAL可用性不得由此发现重写。其他潜在HS多hart/stop/输入架构工作由原D121/C5项目承接，不混入本项。

## 交付与磁盘

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/hs-rotation-rpc-20261004/manifest.json)保存冻结59输入、完整observer源码/dep-info/binary、11条原命令及stdout/stderr、22项scope、Atlas和Luna机械清单。2条OpenSpec strict通过只证明文档结构。本轮未修改原tasks、权威正文、产品Rust/Cargo/lock或启动工件；提交只含报告、提案、证据和两处精确导航插入。

没有创建Cargo cache。standalone observer binary及dep-info先归档/核SHA，再清理本轮重复编译产物，其他agent目录不动。只读定位D126文件时先查真实文件名再修正freeze列表，未执行缺路径freeze；没有将定位名字差异当作OS失败。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/hs-rotation-rpc-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/hs-rotation-rpc-20261004/verify.py --current
```

verifier只核归档字节，不能执行ZIP内的代码或binary。`--current`另报当前输入漂移；它不是新的test/boot结果。整体OS审计继续，不因本轮机制覆盖关闭总目标。

## 后续修复追踪（2026-10-04）

上文 HR14 和原 host 观察是修复前历史状态。独立 [legacy-scheduler-idle-watchdog-eligibility](../../legacy-scheduler-idle-watchdog-eligibility/proposal.md) 已使 watchdog 仅对未 idle-disarm 的 Ready guest 计数和强制选取，并在 disarm 时清旧 skip。其[执行证据](../../legacy-scheduler-idle-watchdog-eligibility/evidence.md)含原模块 host 轮转测试及 RV64 库构建；真实 idle consumer/guest 验收仍独立。
