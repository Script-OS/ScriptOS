# 保留 guest 创建、内容初始化与回收逐项审计（2026-10-04）

本轮核对旧B1/B2/W1创建、销毁、restart及allocator接缝，共18项。确认一项P2：**普通identity create复用region时，只复制新镜像，旧镜像尾部与镜像外旧内容仍留在Ready guest的整个映射范围内**；先立 [完整backing初始化项目](../../legacy-guest-create-backing-initialization/proposal.md)，5项未实施。另将容量/允许销毁状态的旧说明拆为 [说明对账项目](../../legacy-guest-lifecycle-contract-reconciliation/proposal.md)，3项未实施，不混入内容修复。

观察直接运行原lifecycle控制流，但使用宿主backing和受控allocator接缝；没有实际guest读取旧数据、HS物理内存操作、页表/TLB或正式C4 scrub执行。当前保留动态guest是固定探针，本轮确认初始化机制缺口，不能据此宣称已发生用户数据跨workspace读取或M1失败。

## 当前输入与执行范围

冻结HEAD `a4808b9a75ffe557293cda27b110573f089c3135`。核心26输入中12项源码/构建输入全部与HEAD相同，4项未跟踪初始化提案，4项其他聊天tracked文档编辑。前13命令执行前后全部26项SHA无漂移，三个adapter文件也逐次固定。说明提案在观察后建立，另补充10项文档（4新提案、6原change的proposal/design）；仅第14条strict及出版对36项输入核SHA，**没有把补采输入倒算成两次编译的输入**。

两次standalone Rust 1.98.1 Apple host构建，均 `#[path]` 导入原完整lifecycle，未提取或改写其函数。context fixture按原文件12–197行逐字保留纯结构、默认值、方法和offset断言，另复制26个pub常量；不编译原global assembly/硬件入口，不称完整context模块。MMU、frame accounting和console为mock。

memory模式由mock allocator返回本轮独占、2MiB对齐的有效宿主backing，原create/destroy/recreate确实读写该backing；4项观察核复用、identity fixture、restart与Running拒绝。allocator模式同时导入**原完整alloc.rs**，4项观察核region/PT/guest耗尽及Ready回收；它使用零长度镜像，MMU不写PTE，故不解引用原固定HPA。该模式证明原记账与回滚，不证明原物理内容清理。

8条exact观察各1项通过/3 filtered，0failed/ignored；前两项断言错误现状，不能合入作修复PASS。加版本、两编译、三strict，共14条RC0；原lifecycle/alloc模块没有既有test被运行，原模块tests计数0。memory dep-info列3个本地Rust输入，allocator列4个（新增原alloc）；这不是SDK/stdlib全闭包。没有Cargo/RV64/QEMU/guest/设备/CSR/TLB执行。binary/dep-info及全部stdout/stderr保留归档。

## 按 task/spec 核对

| ID | 合同与接缝 | 当前实现、判断与验收边界 |
|---|---|---|
| LC01 | 旧guest owner与formal生命周期分开；lib:135–149、formal_start:6–26 | 旧fixture/create与rotation由非formal start接入，formal入口走独立raw/boot generation。此表核旧guest表，不代签Process StartFact、D90/D130或C4根服务完成。 |
| LC02 | 两种独立容量；lifecycle:3/32、alloc:424–442 | MAX_GUESTS=8，PT_POOL_GROUPS=64；模块头“与页表池组数一致”失真。allocator观察实际占8个guest后还有56组页表，清理后64组。说明债务由独立项目处理，不修改容量或加表。 |
| LC03 | region拒绝不领取后续资源；lifecycle:80–95 | 原allocator拒绝超过范围的请求，create返回NoRegion；host观察free_total不变、slot0不存在、仍可分配64个PT组。没有非法指针/镜像长度输入，也不声称原机器RAM准入已测。 |
| LC04 | PT失败归还已领region；lifecycle:96–105 | 原allocator先占满64组，create取region后PT失败，返回NoPageTable；free_total恢复、guest槽未发布。原被占PT组保持可逐一释放，最终64组可取。frame mark为mock，不代签真实清内容或frame ledger。 |
| LC05 | guest满槽归还region和PT；lifecycle:106–117 | 原8次empty create填guest表；第9次返回GuestTableFull，free_total与失败前相同，剩余56个PT组。Ready guest全回收后region总量和64组PT恢复。没有增加reserve队列或改变失败继续运行语义。 |
| LC06 | 初始化后发布完整context；lifecycle:626–650 | init_guest_slot先建identity映射，复制image_len，再写新context及region/prefix/image信息，默认Ready。alloc_slot已置in_use，但当前路径由单决策owner串行，无已确认重入观察；本轮不将其扩为SMP Draft/Prepared发布协议。 |
| LC07 | **P2：新guest所属完整范围必须有初始内容** | 原region_free/alloc只记账，init只写image_len。原create→写旧owner内容→Dead→destroy→较短create同一区域，Ready的新context/image正确，但旧image[16..64]及128..160 marker均仍存在。是内容初始化缺口，不是无效指针或OOB实验。 |
| LC08 | identity fixture使用同一初始化入口；lifecycle:440–476 | host先填有效2MiB范围0x5a，再原create_fixture复制32-byte镜像，余区保持0x5a且Ready。该控制限定identity镜像owner，不执行B1 guest，也没有把初始宿主填充值声称真实固件RAM内容。 |
| LC09 | Running不得直接回收；lifecycle:499–518 | 原destroy返回BadHandle，slot/region/PT仍归原guest；host控制确实观察到未释放。将状态Dead后可清理。ws_destroy还另核current_guest_ptr，当前secondary仍parking，不据旧注释断言多执行hart drain已完成。 |
| LC10 | Ready回收与extras/prefix顺序；lifecycle:510–529 | 原guard只拒Running；empty-image Ready destroy实际成功并恢复资源。extras先独立free，再按region_start还前缀，region_free按原start记录忽略传入size。本轮没有运行散帧销毁、实际fence或D90 closure；旧“仅Dead/Done”说明由对账项目修正。 |
| LC11 | 原restart重载与上下文复位；lifecycle:535–566、lib:353–354 | 当前唯一直接restart caller在B完成后调用；hostidentity控制恢复原镜像、Ready、寄存器/idle/starve初值，尾内容仍保留。同guest操作不等于新owner handoff，未将尾内容另报第二个缺陷；也未把该入口推广为offset/loader/scatter或Running重启支持。 |
| LC12 | loader/offset内容不能整区误清；lifecycle:180–198/270–305/375–403 | kernel/B fixture由QEMU loader拥有完整镜像；offset probe只复制probe_hpa局部，入口按GUEST_OFFSET换算。它们未走普通init_guest_slot，修复不得无条件擦除32MiB已装载镜像。本轮静态核接点，未执行这些fixture。 |
| LC13 | 有效镜像/region几何是既有caller前提 | 原create入口传compiled guest symbol范围，内部直接做pointer差与复制；本轮使用有效source及足够且对齐的backing。未执行非法长度/指针、超界写或把未来可变producer假设写成当前失败。实施需重新核现有镜像和实际返回region范围。 |
| LC14 | 当前动态slot修复已实施 | 原change的5项任务已勾，workspace当前next_dynamic_slot从2起选；不重复立项或把历史W17当当前未修复。本轮未重跑其专属host harness，已有证据仅沿原项目保留。 |
| LC15 | 其它workspace债务分开 | scatter-prefix-integrity与restart-contract-reconciliation当前各5项未勾；本轮直接restart不是ws_restart的destroy+create/new_id语义。两项由原change承接，不用内容初始化顺手修改散帧布局、地址保留或new_id。 |
| LC16 | 正式resident/scrub仍为唯一formal权威 | address-space正文要求attachment/PTE/TLB闭合及exact scrub后复用；原formal生命周期与旧整数guest表不同。本轮未执行正式scrub、generation推进或RootLost回收，旧内容观察不能证明正式owner存在相同缺陷。 |
| LC17 | 证据计数与输入时序 | 26 core在前13命令守卫，10 supplemental仅第14命令/出版守卫；2build、8观察、3strict，0原模块tests。context为精确纯摘录，memory allocator与两模式MMU/frame是fixture，不能称完整HiveBase/实际HPA验证。 |
| LC18 | 用户启动闭环仍独立验收 | 两个新项目合计8未实施任务；初始化修正不让登录/shell/app/deps、M1 normal多hart或persistent fork自动完成。当前profile P1及原C5/C6/C7项目继续，整体OS审计不关闭。 |

## 完整内容观察与最小修复边界

memory观察取得本轮独占2MiB宿主region，原create复制64字节旧镜像；fixture模拟旧owner在128..160写0xa5。经原ctx_mut置Dead、原destroy归还，再用16字节新镜像调用原create。allocator接缝回同一范围；原返回context Ready、image_len16，新前16字节正确，16..64仍是旧镜像，128..160仍是marker。stdout为 `reuse same_region=true new_ready=true old_image_tail=true old_marker_tail=true image_len=16`。

这是有效backing上的实际宿主字节观察，没有解引用guest/HPA或制造内存破坏。原固定探针未在本轮执行，也未新增读取旧数据的guest。应在原identity初始化owner领取范围后、Ready发布前清完整实际范围，再复制镜像；不得只清本次image_len，也不得把allocator/model范围当作formal安全receipt。

同guest restart控制用于限定复位合同，不要求本项变成完整workspace重建。loader/offset内容不属于该普通整区初始化owner，不能为清理尾内容破坏已装载kernel/services。说明项目只同步8/64和Ready/Running事实，不改变现有状态机；这使两项都保持最小闭环。

## 发布、保全与复核

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-guest-lifecycle-20261004/manifest.json)保存26 core、10 supplemental、原源码/adapter、两binary/dep-info、14命令与原输出、18条scope、Atlas和Luna清单。Atlas restart缓存行514与物理535不同，行号以冻结源码为准；不将缓存输出作为caller缺失证明。Luna当前机械清单的五份源码及九份change文档按SHA保全，任务状态仅表示各原项目当前声明，不替代新guest执行。

本轮没有Cargo缓存，四份standalone编译产物（二进制及dep-info）先归档/核SHA再清理scratch重复原件；源码和日志保留，其他agent目录不动。提交仅报告、两个提案、证据及两处精确导航。产品Rust/Cargo/lock、原task/spec、loader和其它工作正文保持。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-guest-lifecycle-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/legacy-guest-lifecycle-20261004/verify.py --current
```

只读verifier不执行ZIP代码或binary；`--current`另报core/supplemental漂移，不能产生新的test/boot结果。全部源码行号来自冻结字节。

## 后续修复跟踪（2026-10-04）

[legacy-guest-create-backing-initialization](../../legacy-guest-create-backing-initialization/proposal.md) 已在共享 identity 初始化入口清完整实际 region，再覆盖新镜像和发布 Ready；[验证记录](../../legacy-guest-create-backing-initialization/evidence.md)保全 7 项宿主测试、RV64 构建和原 guest 阻塞边界。上述观察是修复前的历史记录，容量/状态说明由独立项目同步。

## 后续说明对账（2026-10-04）

[legacy-guest-lifecycle-contract-reconciliation](../../legacy-guest-lifecycle-contract-reconciliation/proposal.md) 已按当前源码同步 guest 槽为 8、页表池为 64 组，以及 `lifecycle::destroy` 只拒绝 Running 的说明。workspace 的 `current_guest_ptr()` 仍是独立活动 guest 守卫。此项只更新注释和文档，不宣称完成 all-hart stop/drain；历史 Ready 回收观察的宿主模型限制见该项目的 [证据](../../legacy-guest-lifecycle-contract-reconciliation/evidence.md)。backing 初始化修复已在当前基线独立完成，不属于此说明对账。
