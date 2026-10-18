# Active PM：单目标非 bulk provider IPC 阶段

`ORDINARY-ACTIVE-PROVIDER-IPC-STEP-01` 的 base 为
`9a2cdd9e9af51cc5e7f8c74bc8cb1b3db92e4376`。本片接通 kernel-local 的有界 IPC
调用与正式 wake publication，尚未安装 Native dispatcher/SDK/PM server 的 ProgressReclaim wire。

## 原事实与一个阶段

Runtime 先复用现有 sealed/current PM 五元组、canonical generational target ProcessHandle 的
CoordinateReclaim、完整 workspace/非 Root System membership 与原 MC-AS 物理来源联合校验。
只读 observation 还支持历史 Completion，因此新 effectful 入口必须再借原 Observation 精确匹配
ExitPending/Reclaiming；payload exact exit 不等返回原 AlreadyCompleted，其余状态在 IPC 枚举前
拒绝。不复制 Term/Completion，不增加 owner、阶段表、游标或 progress-sequence。

先遍历原 provider Invocation 有界集合，发现残留 bulk journal 即 UnsupportedOperation，位置在
wake admission/原 leaf/首个 effect 之前；不回退到 Quiescent。当前生产 sealed bulk 入口限制为
Root/Root、provider BootWired，因此此 guard 只有源码顺序核验，**没有 actual Published 分支执行
覆盖**，也不称上片 terminal-bulk primitive 已接到普通 IPC caller。原 inactive driver/Quiescent
和所有 policy/profile/ABI22/容量/checker 保持。

无 bulk 时复用原 Life `reclaim_provider_ipc_step`。每次至多一份 Pending ProviderDead terminal：
真实未来 wakes 先经 Formal 预准入，原 request reservation/BorrowScope 先清退，再提交 Invocation，
随后同 gate 消费 WaitCore 并发布 survivor Ready。PM 的 actual current 五元组与 VM active 不清空。
另一次原 final step 在无 Pending/scope/bulk 后排空 Closing FIFO，并把原 opaque receipt 消费到
exact ExitRecord；已完成 Term 的重试沿原 leaf 幂等。没有向 PM 返回 receipt。

## 执行测试及有限输入

新增两项测试只在 `source-caller-host` 编入。主方法分别执行未 Receive 的 published reservation
与已 Receive 的 BorrowScope：同一 canonical Source Runtime 经原 LA/creator/MC、StartPermit
Move/PM acquire/StartCommit 得到真实非 Root child；caller 实际 current 时建立真实 Pending 与
one-Borrow control Buffer，请求经官方 descriptor parser/table/FIFO 发布，caller 在原 Invocation
source 注册实际 Waiting。child 随后实际 current/D90，原 successor 选择 PM；新入口在 PM active
时产生 ProviderDead、清退 scope、即时唤醒 survivor，再取得最终 receipt 并重试。

Endpoint create+require_ipc+Live handle issue/publish 是同 gate Host 安装输入，policy 是有限 Host
输入；不证明生产普通 Endpoint 首次发布与 sticky requires_ipc 的 joint 已实现。SATP 写入是 Host
回调。生产发布责任与动态 bulk admission 已各作为 healthy 父项下未实现窄验收记录，原
owner/client 方向也保持开放，见[tasks](../tasks.md)。

实际拒绝覆盖 Prepared/Live/bare StartFailed、历史 Completion、Root target、错 exit/供入 frame、
MC control epoch、survivor publication SATP 与 wake admission ResourceExhausted；精确重试成功。
失败断言检查 Term、child table、Pending、wait、IPC closure 与 current 等选定不变量，并非全 Runtime
零 mutation 快照。FIFO 只验一个元素的保留/排空，没有多元素排序矩阵。历史 Completion 负控使用
**原 inactive physical driver**及原 backing transport 回调；不能拼成 active IPC+physical 全闭环。

## D130 与历史失败

诊断1是 Cargo 分隔符错误；2–4是新测试类型/closure capture 编译失败，均无 binary/harness。
诊断5实际1P1F，正向在 provider 场景以前误用非 joint StartPermit Close，触发原 WaitSource 保护；
后继改用原 terminal/destroy/owned Close composite。诊断6实际1P1F，只到主方法 received=false，
ProviderDead/scope/Ready 后的额外断言错误地要求 lower D130 prepare 拒绝缺失 IPC receipt。
该 primitive 可以安装 AS/Fault/RP 预留，不能当作 effect-free probe，也不能丢弃成功 plan。
这属于测试层级假设错误，不是新产品 D130 缺陷。

诊断7改为证明 active PM 下原 physical Runtime gate 返回 WrongState、AS 仍 Frozen；该拒绝
**不能归因于 IPC receipt**。原 `genuine_dynamic_ipc_reclaim_requires_real_receipt_before_d130`
在 inactive gate 下独立证明 receipt 屏障，包含在完整旧 roster。D130 决策的分层与原
[AS Memory](../../../../docs/architecture/kernel/address-space-and-memory.md)保持。
全部失败原 request/log/receipt/已产 binary 保存。诊断7的 filtered2P 只作准备；验收用后续
完整同源门，不把诊断或分开的 fixture 合并为新机器执行证据。

## 完整门与链接成本

- kernel-default-v1: test result: ok. 1190 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out; finished in 1.90s；elapsed 25.659s。
- kernel-formal-v1: test result: ok. 1574 passed; 0 failed; 5 ignored; 0 measured; 0 filtered out; finished in 11.58s；elapsed 38.983s。
- source-caller-full-lib-v1: test result: ok. 1595 passed; 0 failed; 5 ignored; 0 measured; 0 filtered out; finished in 586.05s；elapsed 616.240s。

默认/formal 仅保完整旧 roster，不执行新增 SourceCaller-only 方法；最终 SourceCaller 保旧名单、
ignored 原因、3 should-panic 与多重度，再增加两项新方法。新 producer 完整20 calls/Native13、
SYSTEM/NORMAL 各55原门通过。原预算、53 runtime roots+bootstrap/restore、boundary/7 fixtures不改。

13 Native 服务 ELF 与上片逐字节相同；双 Kernel .text/.rodata/.data/.stack_sizes 的 bytes SHA与
size保持，BSS30904320为NOBITS size only。SYSTEM ELF文件+8B、NORMAL文件size同但file SHA变。
Boot文件991248B size同，.text511800→511888（+88），.rodata/data size同，BSS2996016 size同；
原Boot .stack_sizes有737 physical records，join为732 distinct raw STT_FUNC名字；supplement的722
是llvm-readelf输出经“大小+demangled名”正则、再按demangled名字作dict键的数量：重复键会覆盖，
未匹配行不入表，不是ELF物理记录数，也不与raw名一一对应。其唯一差异manifest2336→2384（+48）
经独立纯ELF核验确认，不以该有损dict统计完整性，也不推测text增长归因。
两条新 IPC 函数为 dead_code 且在 saved ELF 无符号；当前 linked 旧路径通过不代表新入口零成本，
未来实际 Native caller 的 frame/live-depth仍未测。

原cost-v1报告的current_product误保留旧4b5b7d描述标签，原报告不覆写。context erratum明确排除该
字段，并把实际base9a2cdd9e、candidate6、request/receipt/saved output绑定为source authority。
本片代码713仅3变710同，规范authority8全部精等。原producer独占opaque Source/raw/key/private
handoff解析；agent只读公开产物，opaque只stat，不把mutable Cargo cache路径当saved ELF。

| 收据 | bytes | SHA256 |
| --- | ---: | --- |
| source-candidate-v6.json | 118383 | 069d0a8b941d6ef0afc65fe7e414e4385af41ebc90cccbcdc3e741b5751307ee |
| source-candidate-v6.patch | 37855 | af7877d0f806afe0cb67921f47701d6e2b38e635474cdefb8db3946d042cda82 |
| diagnostic-history-v1.json | 6018 | 50039a8674b50f9c22889c87bacc23d12c08c19a03ffe763abdcefcfb910be51 |
| old-tests-and-scope-inventory-v2.json | 34515 | 73b398afd2db62ffb403ff31f1f71efffba2f8beb76bcd0c5550119d69e4a621 |
| producer-binding-audit-v1.json | 36846 | 55fce6e4d516e2cb56a4009bc5759612659f5b6b7e8eff2df5e00884d7f9c9ce |
| resources-v1/receipt.json | 8809 | d85dfd7b86075dfa88ef49d024a1bbb3da5e454b476c27b5603bc7ffa131ab67 |
| active-provider-linked-cost-v1.json | 3819 | 30d3435dcfb1b474d7363a999cc98ef84b6ec20941ad3c39d471133dbf08a20d |
| active-provider-linked-cost-sections-v1.json | 16891 | 8cd7c69ef9194c8f70ebfbb4044aeb1d13d35adc7d1be529968150f3f94cf427 |
| cost-context-erratum-v1.json | 1824 | 2b8942cda99c166cd26335b069bc3333086662dc5ccbcabf2cbeffedc6f2af53 |
| full-roster-audit-v1.json | 1007251 | 5eb521e01d8fd5abc761213f625512edb880caba6de4b87605b914202f969bc3 |

证据目录 `target/evidence/m1-20261018/ordinary-pm-active-reclaim-step-v1/`。
仅关闭本非 bulk provider 阶段。生产 Endpoint/sticky joint、dynamic bulk admission/实际terminal-bulk
caller、owner/client死亡方向、通用 ProgressReclaim wire/progress-sequence/公平、Device/真实
HS-HiveBase/PLIC/DMA、active D130/backings、full DeathJournal先收→exact ACK/Assembler持久consume/
typed Close、Unhealthy+Pending尾、第7/8/F1/F2/Guest/M1继续开放。见[handoff](../handoff-20261017.md)。
