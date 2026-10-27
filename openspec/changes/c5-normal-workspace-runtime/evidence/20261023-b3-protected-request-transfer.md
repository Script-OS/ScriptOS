# B3：HS 单帧请求搬运检查点（2026-10-23）

原 `BootPrivateHandoffOwner` 现保留一个 NORMAL→SYSTEM 待取请求。NORMAL 在真实 private ecall 停止点按原 frame/root 验证，把本地 TX 复制到同一 control lease 中 guest 不可映射的尾页，并核 request codec、当前两实例、SYSTEM 已观察的 export 和递增序号。SYSTEM 在自身真实停止点才把这帧写入本地只读 RX；消费确认只标记接收，最终 terminal ACK 清 RX 与暂存。忙碌提交返回 `WouldBlock`，不覆盖未确认帧。三个 private selector 为 4 Submit（参数0为帧长）、5 Receive（返回帧长，0为空）、6 Acknowledge。其余参数为零。没有新物理页、guest alias、代理进程或独立 queue owner。

已验证：实际 generation40 M1 RV64 release ELF 构建成功；原正式 HS 栈门 `_start 123536/131072`、`_boot_kernel_trap_entry 93136/131072`；shared 两项 selector 定向测试通过；`git diff --check` 通过。原 reservation host fixture 增加暂存稳定性、目标 RX 清尾和确认擦除控制，但 HiveBase host 测试因 `sbi-rt` 的 RISC-V 寄存器汇编不能在 aarch64 上编译，尚未执行。`shared --features c4-memory-import` 全量 445 通过、3 项与本 selector 无关的断言失败，不能记为全绿。

此片仅为 HS 字节阶段。SoS 尚无 Submit/Receive/Acknowledge 生产调用者，也尚未将原 source Pending Invocation、目的端 Invocation/Buffer、双侧预算/Audit、terminal、cancel、peer death 与 D90 接通；没有真实 guest RPC。B3 3.1、B4 和 M1 均保持开放。

## 同日 SoS transport 接口

原 `BootResidentExchangeTransport`、`BootResidentGatewayAdapter` 和 `ProductionBootGenerationState` 增加 4/5/6 的窄接口。RV64 Production transport 沿固定 TX/RX 地址做有界 volatile copy 和同步 private ecall；Submit 消费成功或 `WouldBlock`，Receive 返回实际长度，ACK 只关闭 HS 字节阶段。Receive 未确认时可重读同一 RX 长度，避免调用方输出容量不足后丢失帧；目的端 provider 观察撤回后仍允许领取/确认已交付帧。原 mailbox 的零寄存器约定保持用于 function 0–3。

使用现有 generation40 NORMAL local source 编译 `sos-kernel-formal-m1` RV64 release 成功；这只验证类型和链接，当前没有业务路径调用这些新接口。原 source/receiver Invocation 与完整 RPC 仍开放。

后续检查发现 SoS transport 首版 TX/RX 读写误用 guest physical 地址；正式分页只把该 control lease 映射到 `BOOT_PRIVATE_CHANNEL_*_VIRTUAL_BASE`，RX 另设只读页。已改为读写固定 supervisor 虚拟别名，并用同一 NORMAL local source 重新完成 RV64 release 编译。该修复消除生产调用一旦发生即触发页故障的阻断，但不代表业务入口或 RPC 已接通。

SoS 原 local workspace binding 定向 host suite 在 `RUST_MIN_STACK=8388608` 下 9/9 通过；默认 host 测试线程栈在既有大型 gateway fixture 中溢出，不能以首次 abort 计为产品失败。该 suite 未执行新的 4/5/6 生产调用，验证范围仍限于原绑定观察。

业务准入下一处原 owner 阻断已定位：`InvocationBinding`、`CallContext` 和 D90 终态仍把 caller/provider 定义为本 kernel 的 `SealedCaller`/`Process`。远端的 `ReceivedCallerIdentity` 虽已有 canonical wire 表示，却不能合法构造本地 `Process`；请求进入原 Invocation 前需区分本地对象身份和受保护的远端身份，再沿原预算、Audit、Reply/terminal 和 provider-death 路径处理。此项是 B3 主链工作，不由本次字节修复代签。

原 `Invocation` 的 source-side provider 身份现分为 `Local(SealedCaller)` 和 `Peer(ReceivedCallerIdentity)`。Peer 使用现有导入 Endpoint 作为本侧保管对象；创建时要求 provider 与 endpoint 为同一对象、远端 workspace 与本地 caller 不同，并保留原 charge/audit/terminal 存储。本地 Reply 绑定和 delegation 拒绝 Peer；本地 Process D90 不会误终结 Peer。定向用例覆盖 Peer Pending 快照、Reply/D90 隔离及取消后的 audit wire provider，43 项 Invocation 和 95 项 IPC host 用例通过，NORMAL RV64 formal M1 release 构建通过。该分型尚未把原 IPC Start 接到导入 Endpoint，也未处理目的侧远端 caller、附件、受保护终态或 ACK，因此不构成 RPC 或 B3 3.1 完成。

目的侧 caller 身份也在同一 `Invocation` owner 内分为 Local/Peer；M1 Peer 只接受已规范化的 BootRoot `ReceivedCallerIdentity`，不持有虚构的本地 `Process` 或 `HandleTableSnapshotId`。原预算键复用 `ChargeOwner`，另区分 Peer workspace generation，防止不同通道代的未完调用合并计数；原 Audit wire 对无本地 caller table 的记录编码零 digest，保留源端 Received 身份。原本地 Receive/Reply 门需要本地 caller 才会铸造普通 ReplyHandle。host 定向验证 Peer caller 的本地预算、不同 workspace generation、取消 Audit 和本地 Reply 拒绝；44 项 Invocation、95 项 IPC 测试及 NORMAL RV64 M1 release 构建通过。这仍是原 owner 的身份/计账准备：受保护 RX 准入、目的端 Borrow Buffer/Reply、terminal 回传和生产双侧调用尚未接通。

同日 RX 消费入口改为原 gateway/boot generation 门内的 HRTB 同步借用：private function5 返回长度后，仅在 384..=65952B 内借用已映射的只读 RX，原 `Request::decode` 在借用中消费帧；不再要求调用者在 64KiB kernel stack 提供最大帧缓冲，也不留下第二个复制入口。零长度不调用 consumer，解析/consumer 失败不自动 ACK，原 HS RX 留待显式终态。实际 bootstrap 将 RX 映为 U=0 只读页，HS 在同一 stopped decision hart 的 ACK 前保留 backing。宿主 canonical 帧/损坏帧定向测试 1/1、formal M1 RV64 lib check、`git diff --check` 通过；M1 bin 的独立 check 需要离线生成的 `SCRIPTOS_M1_LOCAL_KERNEL_PROFILE_RS`，本项未重跑整套 bin。当前没有生产业务 caller，也没有目的端完整准入/terminal，因此 3.1/M1 仍开放。

同日补上同一单帧 owner 的 terminal 字节往返。HS request ACK 只标记接收，保留 SYSTEM 只读 RX 与 NORMAL 私有请求快照供终态生产者重读；SYSTEM function7 从本地 TX 暂存 terminal，复核当前 pair 与原请求后由 `Terminal::decode` 核完整关联；NORMAL function8 将暂存送到本地只读 RX，function9 确认后清双侧 RX 和私有暂存。request/terminal Receive 在最终 ACK 前可重读，单一 in-flight 阻止覆盖。SoS 原 gateway/generation facade 复用固定 TX/RX 映射与 HRTB 借用，terminal decode 必须给出保留的原请求，不自动消费 Invocation/Buffer。一个 owner 同时只容纳一项请求及其终态，不新增 lease、队列或代理 Process。终态 ACK 先预检两份原 control lease 的完整清理区域，再擦除任何一侧，避免半程失败使 retained request/terminal 不可重送。

验证：shared selectors 的 c4/default 定向测试各 1/1，SoS canonical request/terminal 与损坏帧宿主测试 1/1，HS formal-boot+c4/default 与 SoS formal-m1 的 RV64 库 check 通过；`git diff --check`、OpenSpec strict 通过。尚无 M1 final Manifest 下的 HS ELF/128KiB 栈门复验，也未运行 HS owner 的真实 trap 测试。业务生产 caller、目的侧独立准入/本地 Invocation 与 Buffer、source Start、独立预算/Audit、one-winner/cancel/peer death/D90 和真实双 guest RPC 均未接通，3.1/M1 仍开放。

同日目的侧 Reply/Receive 内核保管继续沿原 owner 接线：`InvocationReplyBinding` 的 caller 现在可缺席；仅 Peer caller 使用缺席值，原 `CallContext` 仍保留完整 Received 身份。原 `ReplyArena` 可为 Peer caller 铸造目的端本地 Reply，授予 `REPLY_USE`，不授予或接受本地 delegation；本地调用和普通启动仍须持有本地 Process。原有界 Receive 的重验证和 envelope 由 `current_sender` 验证可选本地 caller，输出不虚构远端 Process。SYSTEM request ACK 保留只读 RX，provider 在终态 ACK 前可重新读取原帧；终态 ACK 清理两侧 RX 与暂存。

定向回归：`ipc_core::tests` 95/95、`invocation::tests` 44/44、`reply::tests` 1/1；SoS formal M1 与 HS formal-boot+c4 的 RV64 lib check 通过。这是现有 Receive/Reply 的 Peer 身份准备；还没有真实 protected RX→目的端 Invocation 入队、附件重铸、终态生产/回传、取消/peer death 或双 guest RPC，3.1/M1 继续开放。

随后沿原 `EndpointAuthority` 队列、`InvocationAuthority` 的预算/Audit 与 `IpcAuthority::receive_with_sink` 做 Peer caller 完整内核投递回归：原 provider 的本地 Endpoint 领取该 Invocation，envelope 的 origin/current sender 保留受保护身份，本地 ReplyHandle 仅含 USE。`ipc_core::tests` 96/96、SoS formal M1 RV64 lib check 与 diff 检查通过。该控制确认原内核队列机制可承载 Peer；生产端 `validate_formal_bulk_provider_receive` 仍按本地 caller 查询 StartFact，真实 RX 入队、copy/Buffer custody 与业务终态尚未接通，因此不能据此放开 Native peer route。

原 `IpcAuthority` 现提供同一 Endpoint/Invocation owner 的 peer 入队事务：限定已由 transport 认证、无附件的首批请求，核当前 endpoint route/publication 后创建带独立预算/Audit 的 Peer Invocation；Endpoint FIFO/readiness 与审计都预检成功后才保留 queue ref 并发布。队列满时撤销未发布对象，恢复 charge/audit 占用。定向正控与队列满回滚、完整 IPC96、默认 host lib 和 formal M1 RV64 lib check 通过。此接口尚无生产 ingress 调用者；带 Buffer 的请求必须在同一可见性事务中交接原 custody，不能由此无附件入口代签。真实双端 terminal/cancel/D90/RPC 仍开放。

目的端原 gateway 的借用 RX 现按可用的当前 pair 核 machine epoch、channel generation 和 peer→local 方向；源端读取 terminal 时按原 Request 的 local→peer 方向核对。当前 pair 已撤回时仍允许读取保留帧，以便原 owner 产生错误终态和清理。原 target provider/policy 预检复用同一 `InvocationRequest` 投影；新目的端绑定从已认证 wire 的 peer origin 与当前本地 provider/route 形成，期限和四维预算只取目的端 policy 与本地 clock，不拿 source deadline epoch 或预算当本地权限。Gateway 10 项、target 定向 1 项、formal M1 RV64 lib check 与 diff 检查通过。该绑定尚未由生产 RX 调用者提交到 IPC，带附件的 Buffer custody、Reply 后 terminal 和双 guest RPC 仍开放。

原 IPC owner 的 attachment-free peer Reply 终态也已闭合内核侧：从目的端本地 ReplyHandle 与当前 Endpoint route 取得 one-shot authority，经原 Invocation deadline/one-winner 与 WaitCore readiness 预检后提交；ReplyHandle 消耗并关闭，Invocation 终态及两个 transport-owned 引用留给后续受保护 terminal。测试在实际 Peer Endpoint→Receive→Reply 路径核结果和一次性关闭；IPC96、默认 host lib、formal M1 RV64 lib check 与 diff 检查通过。该 core 尚未接正式 `preflight_formal_active_provider_reply`/trap scratch，未生成或提交 protected terminal，未处理 copy output 与 source ACK，因此真实业务仍不可用。

随后把这一无附件 Peer Reply 改为原 IPC gate 内的预检、重验证、提交三段，供正式 provider Reply trap 在终态提交前插入 future-wake 预检。预检 token 持有原 ReplyHandle、Invocation 与 WaitCore 终态快照；现有 Peer Endpoint→Receive→Reply 用例核预检后 Invocation 仍 Pending、readiness preview 已可读、提交后本地 ReplyHandle 一次性关闭。`ipc_core::tests` 96/96、默认 host lib、formal M1 RV64 lib check、`git diff --check` 通过。正式 trap 尚未调用该三段，也尚无 protected terminal 与真实 RPC；3.1/M1 不勾选。

正式 provider Receive 的原有界投递预检与提交前重验证现识别已在原 Invocation 中封存的 Peer caller：只对无附件的 Package/Raw 候选检查目的端 Endpoint、Reply、policy 和远端 Received 身份，按远端 BootRoot 角色复用服务 wire 解码，不把远端 Process 槽拿去查本地 StartFact。定向正例为 NORMAL Assembler→SYSTEM Raw DescribeCapacity；错配的远端角色和非导出 provider 被拒绝。`production_runtime::c4_service_tests` 13/13、默认 host lib、formal M1 RV64 lib check 通过。这一步只解除目的端正式 Receive 的本地 caller 假设；受保护 RX 仍未在生产中提交 Invocation，正式 Reply/terminal 和真实双 guest RPC 仍开放，3.1/M1 不勾选。

正式 resumable idle 现在在原 binding 刷新后读取受保护 RX：仅当前 pair 与远端 BootRoot 角色获准的无附件 Package/Raw 请求进入原 `IpcAuthority::enqueue_peer_invocation`，原 boot generation owner 保存单帧 `RequestBinding→Invocation` 关联，随后调用 HS request ACK；Endpoint 入队产生的 wake 交给原 `formal_resume_wait`，保留帧的重复读取不再重复入队。binding 查询暂时不可用仍保持原 idle 的观察性行为。`local_workspace_binding_tests` 10/10、`ipc_core::tests` 96/96、formal M1 RV64 lib check 通过。此项是生产接线的编译与机制证据，尚无实际 guest 请求观察；Reply trap、terminal 回传、附件/copy custody、source Start 与双 guest RPC 未接，3.1/M1 不勾选。

目的端正式 provider Reply trap 已复用原 static scratch 与 future-wake 提交顺序：若本地 ReplyHandle 绑定 Peer caller，则按远端角色及已封存的服务请求解码结果，核 boot owner 中的单帧 Invocation，再用无附件 Peer Reply 的预检、重验证、终态提交；本地 caller 继续原 bulk Reply 事务。提交后 idle 从同一 Invocation 读取结果，借原保留请求编码 attachment-free terminal 并调用 HS terminal submit；source 最终 ACK 清帧后，目的端 idle 释放两份 transport-owned Invocation 引用。RV64 formal M1 与默认库编译、formal runtime 102/102、IPC96/96 通过。shared terminal 17 项初跑揭示旧 DescribeSession fixture 仍写 256B，实际 canonical 大小为 264B；修正 fixture 后该定向用例通过。此项尚无 RV64 实际 Reply/terminal 观察，source Start/TakeResult/ACK、copy custody、cancel/D90 和双 guest RPC 仍开放；3.1/M1 不勾选。
