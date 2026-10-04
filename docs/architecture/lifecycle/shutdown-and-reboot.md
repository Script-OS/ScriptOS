# Workspace 停止与整机关机/重启事务（原 §2.20）

> **M1停止次序（D139）**：关新准入→停止输入/用户应用→VFS/Env/assembler数据提交→normal Audit选定业务cut→normal服务/根→SYSTEM普通业务→SYSTEM Audit业务cut→raw Close/flush→剩余根/transport→HiveBase reset。provider/transport活到依赖它的收据被消费，尾部维护记录可失；收到请求和关机已完成分别报告。详见[M1交接](m1-runtime-composition.md#9-普通应用shell与关机交接)。

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.20 Workspace 停止与整机关机/重启事务（D99）

关机不是“最后一个 shell 退出以后顺手发一次 SBI”，而是跨 machine、workspace、process 三层的单向生命周期事务。这里先定义基本系统必须具备的最小闭环；完整设备热拔出、通用跨服务持久化事务和网络会话迁移仍然后置。用户身份认证已由 §2.25 独立收口，关机只能消费已经签发的 MachinePowerControl/可信 CallerContext，不能借此把密码或成员策略塞进 HiveBase 或 PM。

**M1保证补充（D138）**：[D138](../../decisions/D138-minimal-orderly-shutdown.md)确认必要数据和
选定业务审计完成持久关闭即可满足数据关闭保证；最后维护/退出尾部允许易失。盘上Clean
不证明之后到reset之间全程健康，不要求额外持久reset witness；下次仍核对存储完整性和
必要恢复。下文的运行期Unclean结果与盘上已成立的数据关闭事实必须分别解释。

### 2.20.1 三种终止必须分开

ScriptOS 把下面三件事作为不同 operation：

| operation | 作用域 | 最终权威 | 结果 |
|---|---|---|---|
| `ProcessExitOperation` | 一个 ProcessInstance | PM 协调、内核提交，见 D90 | 发布 CompletionRecord，workspace 继续运行 |
| `WorkspaceStopOperation` | 一个 workspace generation | HiveBase 控制 workspace 状态；assembler/PM 完成内部收口 | generation 停止或按明确请求重启 |
| `MachineShutdownOperation` | 当前 machine generation | HiveBase | 全部 workspace 收口后 PowerOff 或 Reboot |

shell `exit` 只结束 shell 进程或它代表的交互 session，不推导 workspace stop，更不能推导 machine shutdown。`PowerOff` 和 `RebootCurrentGeneration` 必须由显式的受权请求产生；更新到另一个 machine generation 还涉及 boot selection/rollback，不在 D99 中伪装成普通 reboot。

### 2.20.2 唯一权威与防伪边界

HiveBase 是唯一可以接受整机 power operation、改变 machine shutdown state 并最终调用 SBI SRST 的组件。用户态调用者只能持有由 boot/assembly policy 签发的 generational `MachinePowerControl` handle，经内核附加可信 CallerContext 后向 HiveBase 请求；当前没有完整用户认证并不等于可以使用 payload 中的 username、PID、workspace id 或命令名代替授权。

一次被接受的请求形成：

```text
MachineShutdownOperation
  ShutdownOperationId
  MachineEpoch
  Action: PowerOff | RebootCurrentGeneration
  Reason
  TrustedInitiator
  DeadlineProfile
  State
```

`ShutdownOperationId` 和 `MachineEpoch` 由 HiveBase 产生，绑定当前 machine generation，不能由 guest 自报。相同 request/operation 的重试返回同一状态；陈旧 epoch、伪造 operation id 或来自未授权 workspace 的请求必须拒绝并审计。第一个成功提交的普通请求固定最终 Action，后续调用者不能把 poweroff 改成 reboot、撤销关机或重新打开 admission；HiveBase 自身的 fatal/emergency 路径只允许把 orderly 模式升级为 forced 模式，不改变调用身份历史。

SoS kernel、PM、assembler、shell 和普通服务都不得直接向 M 态发送整机 SRST。guest kernel 最终只能向 HiveBase 提交“本 workspace 已 KernelQuiesced”的可信机制事实；真正 reset 始终发生在 HiveBase 已经停止所有 workspace/hart 之后。

### 2.20.3 全机状态机和提交点

```text
Running
  -> ShutdownCommitted
  -> Quiescing
  -> Draining
  -> Finalizing
  -> ResetCommitted
  -> PoweredOff | Rebooting
```

`Running -> ShutdownCommitted` 是全机唯一线性化点。HiveBase 以 compare-and-swap 提交 operation，并同时关闭至少下列 admission：

- 新 workspace create/restart 和 generation switch；
- 新 exec/LaunchOperation、AssemblyRevision activation 和 provider activation；
- 包 promote/GC、snapshot/rollback 以及新的持久 mutation；
- 会延长 shutdown 依赖闭包的新长期 lease、device ownership 或 commitment。

已经进入不可回滚提交点的 operation 可以完成；尚未提交的 operation 必须取消并返回 `SystemShuttingDown`。每个 provider 仍然必须按自己的 operation 语义报告“已完成”或“已取消”，不能因为全机要关机就丢弃 reply、伪造成功或留下调用方不知道结果的半操作。

提交以后状态单向推进，不能回到 `Running`。原因不是形式上的状态机洁癖，而是 provider 一旦停止接收新调用、CAP/endpoint 开始撤销、进程进入 D90，就已经不存在安全的全局 rollback。

### 2.20.4 WorkspaceCloseEpoch 与职责分工

HiveBase 为每个待停止 workspace 签发一次性的 `WorkspaceCloseEpoch`，经内核分别绑定到当前 assembler、PM 和 kernel generation。它只是关闭当前 generation 的授权和幂等关联键，不是新的 supervisor 服务，也不能转授给普通进程。

- assembler 收到 close epoch 后冻结环境 mutation，依据当前 AssemblyRevision 把普通 action/provider 置为 Draining，并按 consumer/provider 反向依赖撤出；
- PM 接受 assembler 已批准的普通进程 stop 请求，对正常退出、超时强制终止和启动中取消统一执行 D90；
- PM 依据同一个 close epoch 暂停 BootServiceSet 对“预期关闭”的 root restart，不能因为 root 主动退出又把它拉起；
- 内核关闭新 thread/process/attachment admission，执行 freeze、handle/endpoint revoke 和页表/调度机制销毁；
- HiveBase 只观察 workspace close state、deadline 和最终 kernel fact，不解析包依赖，也不逐个杀 VU 进程。

没有合法 close epoch 时，PM 仍必须执行 BootServiceSet 的 restart policy。也就是说，普通进程不能通过伪造 shutdown 消息关闭监督，再杀死 root role 制造一个无人恢复的 generation。

### 2.20.5 正常收口顺序

单个 workspace 的目标状态机是：

```text
Running
  -> StopPending
  -> AssemblyDraining
  -> RootDraining
  -> KernelQuiesced
  -> Stopped
```

正常路径按下列顺序推进：

1. assembler 停止新的 action lookup/exec、装配切换和 provider publish；新调用从仍存活 endpoint 得到 `SystemShuttingDown`/`ProviderDraining`，不能排入一个永远不会再处理的队列。
2. 普通 command、应用和 provider 收到 typed stop notification。provider 先停止接新调用，再在有界时间内完成或取消 in-flight operation，随后由各进程自行声明退出并进入 D90；这不是向 PM 申请退出许可。
3. assembler 按 AssemblyRevision 的反向依赖图撤出普通 provider。固定 PID、注册顺序、服务名字典序或手写 shutdown 链都不能替代依赖图。
4. 普通 assembly 完全退出后，assembler 发布 `AssemblyDrained`。runtime/bootstrap assembler 随后也可以退出；PM 仍保持 generation 生命周期根。
5. 根和存储服务按显式停止依赖收尾，不能机械逆转`StartAfter`：Audit早于存储启动，却必须在存储退出前持久提交选定业务批次。store/block保持到必要数据及审计收口，SYSTEM MM保持到其他VU地址空间和D90内存attachment已回收；PM是最后退出的VU root。
6. 内核确认没有可运行 VU thread、pending D90 kernel attachment、可达 user endpoint 或未关闭地址空间后，停止本 workspace vCPU/timer/interrupt delivery，向 HiveBase 发布一次性 `KernelQuiesced` fact。
7. HiveBase 把 generation 标为 Stopped。若 operation 是 workspace restart，只有旧 generation 的 G-stage/资源账本已经达到可安全复用的终态，才允许重新创建；这一要求不能用整机关机的“不再复用、马上 reset”捷径替代。

多个普通 workspace 可以并行执行前五步。dedicated SYSTEM control workspace 最后收口，因为其他 workspace 可能仍依赖它的 Package Store、持久 store 或系统资源 provider；全机依赖存在时仍按显式依赖关系决定顺序，而不是按 workspace id 猜测。

### 2.20.6 Graceful 不是 veto，forced 也不是假装成功

每一层都使用 boot monotonic time 上的有界 deadline；具体 clock/timer ABI 在后续时间章节固定，但不得使用可回拨 wall clock 判断关机超时。应用可以利用 stop notification 保存状态，却没有无限延期或否决已经提交的 power operation 的权力。

正常 deadline 耗尽后逐级升级：

1. assembler 停止等待业务级 drain，PM 请求内核冻结未退出进程，并以 `ShutdownForced` 原因进入 D90；
2. provider/MM/IPC receipt 无法闭合时，workspace 保持 forced/unhealthy 标记，不把未确认资源重新分配给另一个运行中 workspace；
3. PM、assembler 或 kernel 本身失效时，HiveBase 停止调度整个 workspace、解除 timer deadline，并把它从 machine runnable set 移除；
4. machine shutdown 路径不再复用该 workspace 的 frame/device resource，直接在全机 freeze 后进入 reset，因此可以在完整 driver detach/DMA reclaim 尚未实现时保证最终可终止；同样的 shortcut 不允许用于运行中机器的 workspace restart。

观察到forced、receipt缺失、持久flush失败或SYSTEM root异常时，运行结果为`Unclean`，仍允许按最终deadline关机，但不能发布伪造的durable receipt。若数据关闭尚未成功，不写Clean；若Closed已持久后才发生异常，原记录仍只证明此前数据关闭，不能解释为整机关机全过程成功。下次启动执行原存储检查和必要恢复，不要求失效存储补写最后失败见证。禁止因shutdown IPC发送失败而panic/spin，禁止普通服务用不回复永久阻止关机。

fatal/emergency shutdown 可以跳过普通用户态 draining，但仍应先冻结所有可控 workspace、停止副 hart 并解除调度；如果平台已经失去这些机制，HiveBase 必须记录它实际完成到了哪一步，不能把 emergency 路径描述为 orderly shutdown。

### 2.20.7 最小持久边界，不提前发明通用事务

D99 不定义跨全部服务的通用 transaction manager。关机只要求一个最小、可判定的 durable boundary：

- boot 时，bootstrap persistent store 为当前 machine/boot generation 写入 `BootSessionOpen(SessionId, GenerationId)`；
- ShutdownCommitted 后，VFS/safe/store 停止接收新 mutation，已经提交的写必须完成到 durable revision 或明确取消；
- store 在自身 operation 全部 settle 后请求 block provider drain queue，并在设备支持时执行 cache flush/barrier；
- 必要数据及选定业务审计已持久、所需receipt成功且关闭阶段尚无forced失败后，由persistent store追加对应的`BootSessionClosed(SessionId, Clean)`并再次确认durable；随后维护/退出审计允许形成有界易失尾部；
- HiveBase 只持有并校验绑定 SessionId/ShutdownOperationId 的 opaque completion receipt，不把 lore、文件系统或 block transaction policy搬进 HS；
- closed record 缺失、flush unsupported/失败、receipt 不匹配或上次 session 仍为 open 时，下次启动必须进入 unclean recovery 判定。

`BootSessionClosed`按D138只证明本session必要数据关闭条件已持久满足，不原子包含所有workspace snapshot，也不证明之后的服务退出、硬件状态或最终reset健康。无法写入close record时仍继续poweroff/reboot，运行结果保持Unclean；下次以实际持久状态检查和恢复。

### 2.20.8 ResetCommit 与 poweroff/reboot 共路

当所有 workspace 已 `KernelQuiesced` 或被 HiveBase forced freeze，并且 clean/unclean 结果已经固定后，HiveBase 才能提交 `ResetCommitted`。提交以后不再进入 guest，不再执行用户态恢复逻辑：

1. 从 runnable set 移除全部 guest，解除所有虚拟 timer deadline；
2. 停止/park 副 hart 并收齐平台允许范围内的 halt acknowledgment；
3. 固定当时可观察的最终ShutdownResult与审计尾记录；按D138不要求这些最后尾部再次持久化；
4. `PowerOff` 调用 platform shutdown，`RebootCurrentGeneration` 调用 platform reboot；两者此前的收口路径完全相同；
5. SBI 意外返回时进入本地不可运行 halt，不得重新调度一个已经 ResetCommitted 的 workspace。

由一个 guest 请求 SRST、再由 HiveBase 临时观察其他 guest 是否“看起来结束”不是这个协议。guest 只报告自身 quiesced，HiveBase 维护全机 operation 和 quorum；普通 workspace 的故障也不能被误判为全机 power request。

### 2.20.9 当前 POC 的取代关系

当前 NORMAL 的 shell exit、PM 固定 PID shutdown cascade、fabricated provider withdraw、MM/assembler/IPC 固定顺序、PM self-exit 后内核直接 SRST，以及 HiveBase 为 VERIFY 临时 boot/同步收口另一个 guest，只保留 bring-up 和 QEMU 退出码证据。它们没有 `MachinePowerControl`、ShutdownOperation、WorkspaceCloseEpoch、admission close、依赖图 drain、bounded forced path 或 clean/unclean durable boundary。

迁移时先建立 HiveBase machine operation 和显式 power capability，再贯通单 workspace close epoch、assembler/PM/D90 收口、KernelQuiesced 和最终 SRST；随后补多 workspace 并行 drain、SYSTEM-last、最小 flush/BootSession record 与 fault injection。VERIFY 可以继续检查最终 QEMU exit code，但不得再要求生产 PM 内置测试场景的固定 PID 级联。
