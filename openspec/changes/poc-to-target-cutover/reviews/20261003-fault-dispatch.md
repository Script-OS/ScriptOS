# FaultDispatch / PAGER-1 逐项审计（2026-10-03）

审计输入 HEAD：`f50664d8d946c263657aaee0145626663c61cffc`。按长期 PAGER-1、原 tasks 2.3/2.4、Native boot-key/fault ABI 和 D130 fault-domain 条款检查当前捕获、交付、安装、终止与回收。当前唯一 ActiveBatch 仍是 C5 设计门，本轮没有主线实现、权威正文或预算修改，没有新 QEMU/签名链或 C5 apply。

## 1. 结论与范围

在下表列出的当前路径中未确认新的 fault 实现缺陷。确认一项限定状态文档/注释修正：[Fault 当前证据同步](../../fault-current-evidence-reconciliation/proposal.md)，状态 PROPOSED，尚未实施。它不把“已有受限正式接线”转换为 PAGER-1 全量完成。

权威是 [Memory Service §2.19.6–7/10](../../../../docs/architecture/system-services/memory-service.md)、[Native ABI v10.0](../../../../docs/interfaces/kernel-abi/native-abi-v10.0.md) 明确继承的 [v9.1 §6.1–2](../../../../docs/interfaces/kernel-abi/native-abi-v9.1.md)、[Native trap 职责](../../../../docs/architecture/kernel/faults-and-interrupts.md) 和 [D130](../../../../docs/decisions/D130-address-space-reclaim.md)。[M1 范围](../../../../docs/roadmap/milestones/m1.md)仍要求 PAGER-1 全量；普通进程、replacement/deep concurrency 的证据不能由 C4 boot-root 支持集代替。

物理源码和测试声明见[证据索引](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/fault-dispatch-20261003/fault-dispatch-evidence-inventory.md)。Atlas 先 project open 后 scoped queries；局部 graph pending、空结果或缓存旧行号不作为 absence 证据，核心调用和当前声明均由物理源码复核。代码只证明实现事实，不能反向改写规范。

## 2. 任务与规范逐项核对

| 条款 | 实现核对与判定 | 执行证据边界 |
| --- | --- | --- |
| Reply key 初始 Unarmed，BootWired 不等待 pager | `FaultDispatchAuthority::unarmed/init_in_place` 独立保存 view journal 和 key 相位；BootWired 可登记 owner，不能派发。ServicePager publish、bind、capture/reply 要求 Armed，全零 key 不 arm。 | bootwired/service arm gate fixture；不证明真实 entropy 质量或硬件 copy。 |
| 只有当前 Active Ready exact Entropy 可 deposit | `BootGenerationLedger::install_boot_fault_reply_key` 在读取前核健康代、完整 started-root fact、immutable Entropy role 与 Ready 位、one-shot。正式 consumer 重验 current Process/Thread/AS/SATP，使用 private SystemSecret permit；复制失败和成功均清显式临时数组。Entropy 服务从 CryptoReady DRBG 生成专用 key，发送失败不重复 deposit。 | 两个 ledger fixtures 覆盖 wrong role/Ready/身份/Unhealthy/re-arm 不读、zero/partial-read 失败不 poison。SystemSecret permit、真实 DRBG 和 uaccess 仅静态核对，本轮未运行。 |
| PagerBinding 来自现有 MM/BootServiceSet authority | 初始 BootWired 前缀不因 runtime 激活改写；动态激活由外层 Ready MM/control/Endpoint 联合认证，独立 PagerEpoch 首次为 1。capture、receive、reply 的 formal consumer 都重查 exact 当前 route。 | arm/capture/route fixture；Ready-MM 激活完整组合与硬件链本轮未运行。 |
| fault 捕获只保存可信 trap/owner/view 事实 | capture 输入是 kernel-local trap 和 ThreadKey；Process/Lifecycle/AS/origin/MappingEpoch/charge 由原 journal/view 生成。正式入口从硬件 frame 和 live StartFact 取得事实，将 stval 归一化为页基址；原 frame 和 PC 保留。 | trusted-context fixture检查身份和 charge；真实 byte-offset hardware trap 本轮未执行。 |
| supervisor、guard、随机地址与权限先拒绝 | supervisor 在首个 owner lookup 前直接拒绝；地址必须落在 body view 且 access 在 MaxPermissions 内。guard 不属于可派发区；初始 BootWired view 的 fault 是 bootstrap invariant。view violation 在资源 budget 前判定。 | supervisor、violation、classify、权限与 budget fixtures；不会用 budget 耗尽把随机地址转成 pager work。 |
| 原 Thread 单槽与 AS pending 有界 | Bound/Terminal 只读 prepare，Pending 不能二次捕获。per-thread 0 fail closed；非零仍最多一个。AS ceiling 限原全局槽，generation checked 前进，不签发 MAX/不回绕，失败保留 exact terminal 供 D90。 | pending、budget、fault-id、generation exhaustion fixtures；没有无界 queue 或新 envelope ledger。 |
| capture 与 FaultBlocked/readiness 联合提交 | 正式 handler 在 capture/readiness/future wakes/deschedule/AS switch/hardware 预检后提交，保留原 PC 和寄存器，使用独立 FaultBlocked 状态且无 WaitId。Install 后 exact context 才能恢复 Ready。 | formal publication fixture只执行 scheduler record，使用人工 FaultContext；它不验证 MAC，也不运行正式 RISC-V handler。 |
| Pull 轮转只在 delivery commit 推进 | 原 FaultWait 保留 page/PC/access/kind/epoch/delivered。prepared delivery 可丢弃，旧或竞争 token 必须重验；delivered 只置一次，接收不增加 pending。capture 只返回 FaultId，preview 内的 reply capability 在 delivery 前不能 Reply。 | pull/rotation/competing capture-delivery fixtures；drop token模拟外层失败，不是实际 copyout fault 注入。 |
| FaultReceive 的 body/revision 全成功才消费 | canonical Receive shape、192B exact length、zero deadline/no attachments/descriptor INVALID；当前 Ready MM 和 target live lifecycle/FaultBlocked 先验。准备 current output permit，写 revision 0、body、final revision，成功后才 commit delivered/readiness。 | formal source顺序静态核对；本轮没有真实 partial-store/final-revision fault 或并发用户访存证明。 |
| fault readiness 与普通 FIFO 共用 source | fault 可读只由当前可交付且未 delivered 的原记录派生，排除 Frozen/PagerDead/D130 marker；pending 数不等于 ready。formal receive 按 owned mask 聚合，MM 等待 FIFO/fault 双 interest并轮换接收机会。 | delivery-available及状态重验 fixtures；D90 整 source closure和所有 ordinary source更新本轮未重新运行。Wait terminal已立项问题仍由原 change 持有。 |
| 24B MAC capability 与 exact route/epoch/one-shot | MAC v2 域绑定 FaultId slot/generation、pager Process、AS和捕获 PagerEpoch；认证同时检查当前 route/endpoint、capture epoch、expected view epoch、delivered。wire decode 仅检查形状，不能认证 MAC。Terminal 重复 reply返回 AlreadyCompleted，不再 install/wake/debit。 | wire-roundtrip、forged/foreign pager、epoch drift、duplicate reply fixtures；没有把可解析 opaque bytes 当能力。 |
| FaultReply 仅表达 action，不接受任意 target/page | canonical Blocking shape、zero inline/deadline/no attachments；descriptor 是当前 MM 持有的48B immutable Buffer Read，borrowed 拒绝。InstallAnonymous 不携带 resident id/GPA/HS op，由原 committed journal生成。 | typed reply/epoch fixture和 formal reader静态核对；完整 Native descriptor/current grant消费者本轮未执行。 |
| MM 与 kernel epoch 分域、owner归因一致 | MM selector核原 Committed Virtual、process/AS/lifecycle/mapping、origin/charge、range、NotPresent Read/Write；opaque kernel view epoch只回显，不与 MM sealed layout generation做数值相等。kernel安装桥另验完整 start/mapping/view/object/security/charge事实。 | retained anonymous fixture明确两个 epoch 不等仍成功。MM selector源码已核对，其 service host tests本轮未运行。 |
| 安装前的未知 HS 结果保留原承诺/backing | formal install只接受 committed匿名页；HS 不确定返回 WouldBlock，不退款。bind backing后重新读取原 journal；后续预检失败仍保留 live backing、dormant leaf和同一 delivered reply供重试/原 D90。 |真实 lifecycle/resident/VM host桥覆盖 retained-leaf竞争失败、retry和已初始化未映射页的退出回收；HS 是 typed fixture，不是真实 transport。 |
| 安装 effect 先于 terminal/wake，失败不留半预约 | adapter预检 exact resident claims与保留 VM leaf；leaf/bind失败释放短期 mutation reservation。提交 resident attachment→VM PTE/fence→FaultWait terminal→exact scheduler callback，无后置可恢复步骤。权限必须解决本次 access、受 ceiling/对象限制、禁止 W+X。 | install gate、permission/zero/source与真实匿名安装 fixture；简单 TestFaultInstallCommit 的 flag证明不等于真实页写零/硬件 fence。 |
| Reject/Fail/Cancel 经原 D90 freeze，不恢复 PC | wire Reject固定PagerRejected；不能伪造SupervisorFault/SpaceUnbound。正式 terminal先认证live delivered context，准备并提交 ordinary D90 freeze，再消费 exact pending record、发布 wake facts；Unhealthy MM仅完成本次终态reply。PM目标走原PM终止屏障，freeze后消费fault并切idle，MM目标不能self-pager。 | typed-terminal/freeze fixtures；PM跨栈/idle、generation Unhealthy真实routing仅静态核对，不是本轮QEMU验收。 |
| 冻结、pager death、D130 reservation 保留 pending | 原 marker阻止capture、delivery、reply、freeze/pagerdeath与domain prepare。freeze先赢则旧安装拒绝；PagerDead不重新路由。D130 snapshot核完整Thread集合、身份、pending计数，release digest绑定PC/page/access/kind/epoch/delivered和终态。 | route/reservation/freeze/pager-death、release-proof漂移与D130非双射集合fixtures；不宣称SMP锁/未来replacement已实现。 |
| 原 MM 固定重试期限与成功后计费 | MM保留 delivered capability，每次snapshot使用同一BootMonotonic deadline；Install至多转一次terminal action并取得一次终态窗口。失败不退款，AlreadyCompleted不当二次成功；确认Installed后才加resident子账。新的terminal buffer关闭失败直接fatal，不重试成功Install。 |静态核对 MM service和snapshot deadline consumer；本轮没有时钟推进、真实重试/服务死亡或MM子账测试。 |

## 3. 排除的误报与剩余证据门

仅获得 delivery preview 不具备 Reply 权限，capture 本身也不会签出用户可用 envelope。现有 host 用 drop(prepared) 模拟外层失败，因此不能把它写成已经证明 RISC-V copy 的每个 fault 点。formal publication fixture用人工零MAC上下文测试 exact PC/状态；MAC authority由独立 fault fixtures验证，二者不能合并成一次完整 Native trap执行。

`reply_fault` convenience入口是 cfg(test)；简单 install commit fixture只有flags。正式匿名 consumer使用生命周期/resident/VM桥且仅支持committed匿名RW/NX，不因为通用host enum含fresh-zero/stack/sealed variant就得到相同wire支持。低层Cancel和release观察helper也不能替代正式prefreeze terminal或完整D90 domain release。当前生产消费点和原组合约束分别核对，不从public Rust名称推导VU syscall可达性。

M1当前独立PagerEpoch固定为本代1，MM死亡进入原整代D90；这与通用恢复/replacement目标分层。没有把未实现原位替换当成当前受限路径错误，也没有以保留pending宣布未来reconciliation完成。PAGER-1全量所需普通进程StartCommit、深并发、故障矩阵与PAGER-2 backing类型继续由原tasks/gates持有。

此前Wait terminal完整性和VM本地table拓扑缺口依旧PROPOSED；fault consumer复验不表示下层缺陷已经修复或原whole-gate证明自动更新。C5 durable Audit、可信enrollment/login/admission、普通Native/env/namespace、terminal/shell和`/app`/`/deps`运行仍沿原门推进。

## 4. 已确认的限定修正

`memory-service.md:1858–1860`仍以“当前实现证据”声称fault位、MM双interest和typed wire尚未开通，KernelABIRevision仍为7；同章`:1882,1913`及当前ABI10明确相反的受限wire。实际正式consumer分别在`formal_runtime.rs:6506,6782,6863,6932,7096`，MM双来源和reply在`memory-manager.rs:378,486`。

`fault.rs:1,21–25`仍将模块整体写成C2-D host-only、不接production trap。这属于过期说明；应该标明历史切片与受限正式consumer，并保持未验收目标。其它已立项ABI/stack/uaccess或Wait文字不混入本项。现仅交付PROPOSED提案，不直接修正文案或代码。

## 5. 实测与证据保全

三条完整命令均RC=0，实际分别44、2、1 passed，共47个唯一既有host tests。它们都是状态机/codec/VM/publication fixtures，无新增test patch，不包含源码字符串存在性测试，也没有执行RISC-V trap、copy、RFENCE或真实HS transport。

选测问题逐项保留：首条命令提交46个filter，实际只执行44项；两个BootKey测试实际位于`boot_generation_ledger::runtime_gate_tests`，而原清单写为`::tests`。补跑正确exact名字后两项通过。随后交付复核发现脚本以属性行筛选，漏掉函数声明17454、属性17453的`fault_pull_retains_trap_until_receive_commit_and_delivers_once`；独立补跑一项通过。原脚本、两版46项清单、完整47项清单、三条命令及说明均保留，不能把首轮RC=0直接记成46项已执行。

首轮stderr有一处`panicked at`：既有terminal fixture用`catch_unwind`验证freeze前commit的断言失败、pending不变，随后完成exact D90 freeze并commit成功。它是主动捕获的invariant observation，不是未捕获测试失败、普通可重试status或修复证明。完整原stdout和无损gzip stderr见[Git证据manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/fault-dispatch-20261003/manifest.json)。

统一`RUST_MIN_STACK=67108864`只是host测试线程配置，不修改guest栈预算。专属Cargo target两次清理前读数分别754288KiB和755192KiB，均有absence确认；这是独立清理时读数，不是峰值或同时占用量。既有target、配置目录与原C4 fixture保留，本轮未创建worktree。

36个源码/规范/构建与phase输入与审计HEAD逐字一致；PAGER-1原task excerpt以baseline完整plan SHA和精确行区间保全，当前plan仅追加本轮审计状态。[只读核验脚本](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/fault-dispatch-20261003/verify-evidence.py)核对完整文件集、gzip原字节、输入SHA、真实跑名、两次选测修正、caught panic和target清理。核验时另发现after记录多一行tracked-input diff RC；按HEAD/hash记录比较并独立验证该RC，未改原日志字节。

[交付检查](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/fault-dispatch-20261003/delivery-checks.json)保存OpenSpec strict、链接与diff范围结果。原test stdout的EOF空行保留并明确排除，不清洗原证据。新提案仍PROPOSED，主线与权威正文未修改；本报告不宣布全OS审计或用户启动完成。
