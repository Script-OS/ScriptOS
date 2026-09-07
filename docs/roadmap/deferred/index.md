# 演进触发条件（原 §6）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../../architecture/index.md)。

## 6. 演进触发条件

- lore centralized → 去中心化：当"无服务器组网"成为硬需求时重估（D8/D17）。
- 异构队列调度升级：当多核/异构设备成为主要矛盾时（D15）；多 hart **机制**演进已立项（D56–D64，`docs/architecture/kernel/process-thread-and-scheduling.md` §2.9），异构算子队列仍后置。
- central → 分层 DSQ（S3）：当 hart 数超过 4 或需要 hart 亲和/负载均衡时（D58）；届时分配器/全局队列引入锁与原子。
- 分配器/共享状态上锁：当所有权需要离开决策 hart 时（R9 维持期间无需）。
- emergency/debug console Phase 2/3（先格式化后持锁 → record ring buffer + console owner）：当真实硬件波特率下持锁诊断输出成为可观测瓶颈时（D59；用户 terminal presentation 已由 D105 分离，不能复用这条 raw console 作为 stdout）。
- 运行时策略热切换：当 NORMAL 用户想现场对比调度策略时（boot 时选择 + 重启生效先行）。
- 用户态调度策略服务（scx_rustland 思路）：当策略需要动态状态或频繁实验时；届时新增 versioned `SchedulerPolicy` typed interface，由 assembler 固定 provider、由授权控制面生成有界 activation permit，内核只消费策略输出并执行调度机械动作；不得向旧 syscall 12 追加 workspace op 或恢复 passthrough 转发链。
- 进程级调度策略（优先级/截止期）：当 guest 内服务延迟/吞吐竞争成为主要矛盾时（S4 之后；内核 next_running 契约点已预留）。
- persistent WaitSet/time fast page/专用 trap fastpath：先按 D101/D102/D110 跑通 bounded wait_many、恢复时 copyout、AtomicWait、ClockHandle.Now、absolute deadline 与 ready-empty WFI；只有真实 runtime/网络/GUI 基准证明重复 registration、wait-many 分片、clock trap 或 generic cap dispatch 成为主要成本时才增加，并且必须复用 WaitSource/sequence/terminal CAS、workspace time view、typed handle 校验与同一提交点，不能以优化名义新增第二 ABI 语义。
- IC0/IC1 式特权隔离重估：只有 profile 证明 activation prebinding、O(1) 鉴权、direct handoff、共享数据面和 combined provider 全部落地后，地址空间切换仍是主要瓶颈时才允许重新提 ADR；触发只允许讨论，不自动授权服务入内核。
- 预授权缺页 fastpath：先按 `docs/architecture/system-services/memory-service.md` §2.19 跑通逐 fault pager、fault injection 与恢复对账；只有 profile 证明 pager IPC 频率/尾延迟成为主要矛盾时才启用 FaultPermit/page reserve/oplog，且只缓存 MM 已作出的有界决定。
- CPU/RAM/device live hotplug：D121 只要求每个 BootGeneration 启动时发现并冻结 DTB
  资源全集。只有出现不中断 workspace 即改变硬件拓扑的需求时，才另行定义 resource
  inventory revision、online/offline、迁移、撤销、失败回滚与持久恢复；不得把启动期
  自适应自然延伸成 live hotplug。
- per-hart 时间统计（N5）：当需要测量 guest 亲和性/决策开销时（D64）。
- 恒等 GPA=HPA → 帧池 + 非恒等 G 阶段（D65）：当 QEMU `-m` 成为唯一硬件内存输入、写死 HPA 表成为主要矛盾时（Task PT 系列；本条件已触发，2026-08-18）。
- 统一虚拟内存升级：当真实异构内存（GPU/DPU）进入验证范围时（内存三层之上的第四层扩展）。
- 自研组网并入：当分布式组网实验线（Aware/PBFT，全 Rust）验证成熟时（D17）。
- 系统内存储子集 ↔ lore 对象格式桥接：当 POC 二阶段 lore server 跨机同步接入时评估（D35）。
- 动态资源申请/冻结（E1）：MEM-1/5/6 已落地相邻 grow/shrink + quota 查询（动态 guest、无鉴权）。完整 sudo 式升级 / 冻结 / 非相邻 / 远程算力调度仍后置。
- workspace 存储扩容选择：M1 先由 D121/DEV-1 识别完整 block physical capacity，并
  由 VFS-4 报告当前 grant。只有扩容授权主体、可用余量快照、quota/grant 联合事务、
  crash recovery、审计和并发 reservation 已形成契约后，才向用户提供扩容选择；不做
  自动扩容，也不让 block driver 暗改 workspace 账本。
- 进程独立地址空间（E5）：Task D 实现进程管理服务时（Task C 的共享页表简化随之替换）。
- 2MiB VS huge-page 合并：4KiB 已由 D93 变成正式 VM 前置条件，不再等待“浪费明显”才升级；只有连续 512 页在 backing/权限/security/lifecycle 上完全一致且基准证明 TLB 收益显著时，才增加可拆分 huge-page promotion。
- shared writable file mapping：只有 VFS/MM 单一 dirty owner、write lease、truncate/commit/crash recovery 和 revision publication 形成独立 ADR 后才允许；此前 read-only mapping + anonymous PrivateCow 是唯一文件 VM 语义。
- hardlink：只有 FileObjectId/DirectoryObjectId、多个 NameBinding 的 owner/charge、unlink 后引用、safe/data 跨域限制、snapshot/rollback 与 GC 语义形成独立 ADR 后才允许；不能把 D108 symlink entry 换成对象 id 就声称支持。
- live namespace update / 动态 mount：只有运行中新增 DataGrant 必须稳定出现在路径树、且 direct handle 不足时才讨论；届时必须定义 NamespaceRevision 更新、现有 DirectoryHandle view、revoke 和并发 open 的事务，普通应用不能直接编辑 mount table。
- 持久 entropy seed / 跨重启随机连续性：只有设备根密钥、受认证 secret store、anti-rollback counter、crash-atomic 更新和清除/轮换语义形成独立 ADR 后才允许；此前 Entropy Service 重启必须 fresh seed，无 source 就保持 DegradedNoEntropy。per-hart/consumer-local DRBG 只有 profile 证明单一服务成为瓶颈时才讨论，并且必须保持 D109 的唯一逻辑权威、domain separation 和 reseed 状态。
- 进程内细粒度组件 / fiber（D40 推论）：当出现进程内插件式组合需求（服务内多组件动态装卸）时（届时在服务进程内引入 fiber 层）。
- 进程状态迁移（DSU 式）：当「干净重激活」语义下的保活迁移成为硬需求时（D37）。
- 反应式语义全面推广：Task F1 落地撤出顺序 + 存活绑定后，若需推广到全部服务调用时（D40①）。
- 多 physical seat / view-only mirror：单 local InteractiveSeat 与多 TerminalSession 已由 D105/D106 收口；只有出现多个用户同时交互的硬需求时，才定义 focus domain、scheduler foreground集合、mirror disclosure与独立输入 ownership，不能简单复制当前全机 FocusRecord。
- Linux ELF compatibility（D92）：只有在版本化 syscall 语义、4KiB VM/page fault、thread/futex/signal、fd/poll/socket、ELF initial stack/TLS/dynamic loader、VFS namespace 和 assembler-authoritative exec 都形成可测试契约后才允许立项；起步范围为用户态 personality/libOS 承载的静态 musl profile，不能以“ScriptOS Native ELF 已能加载”提前触发，也不能把 Linux syscall/VFS/signal policy 搬进微内核。
- group enforcement（D120）：M1 先完成单用户真实认证、direct User grant 和 PrincipalRef schema。只有 IDENTITY-1、workspace membership epoch/revocation、VFS typed owner 与 DataGrant 已经通过故障/恢复验收后，才依次实现扁平 User→Group CRUD、group-derived grant/workspace membership、VFS group owner/DefaultCreateGroup；group nesting 必须有独立 ADR、有界展开与 cycle policy后才允许。POSIX uid/gid 映射等 Linux personality 需要时再建 adapter，不能反向成为核心身份。
- 账户恢复与凭据 at-rest protection：只有设备根密钥、anti-rollback counter、可信恢复介质/seat、凭据轮换与 crash-atomic recovery journal 形成完整威胁模型后才允许宣称离线磁盘保密或自动账户恢复；在此之前 store corruption 进入显式 recovery，不能创建同名新 UserId 覆盖旧 owner。

- 每 workspace 选择 kernel / 外来 guest OS（D77，2026-09-07 确认保留）：M1 后置。
  当多 kernel 版本或外来 guest 成为下一可用路径时，先固定选择、可信分发、workspace generation
  绑定、设备/内存边界与失败/回滚契约，再开实现窗口；当前 machine kernel pair 不构成长久限制。
- 直接 RPC 命令（D71，2026-09-07 确认保留）：M1 后置。当需要把已有 typed provider operation
  直接暴露为命令时，先固定 action binding、参数/结果、stdio、取消/completion、授权与版本失效
  契约，再实现真实 consumer；不得仅因底层已有 IPC 就宣称已支持，也不强制创建包装二进制。
