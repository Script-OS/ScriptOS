# 当前执行窗口：Closed-world 构建与一次切换（原 PLAN §15）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/PLAN.md` §15 迁入，正文未改写；
> 后续执行窗口的入口指针见 [`roadmap/plan.md`](../plan.md)。

## 15. 当前执行窗口

当前只允许推进 `P1-CLOSED-WORLD-BUILD`；表中 P1 五项共同构成一次 cutover 的机制
闭包，其他阶段不得接入 production runtime：

| 顺序 | Task | 当前动作 |
|---|---|---|
| 1 | P0-A | 已完成本计划重写 |
| 2 | ABI-1 | 固定 formal ABI v1 的代码类型、布局测试与规格 |
| 3 | P0-B/P0-C | 两者已实现第一条外部 ABI/债务门；继续迁出 production VERIFY 场景 |
| 4 | CORE-1 | 第一轮纵向切换已实现并通过 T0/T2/T3；补 T4/T5 后才能 VERIFIED |
| 5 | AUTH-1 | generational handle 与可信 CallerContext |
| 6 | WAIT-1 | wait/time/AtomicWait |
| 7 | IPC-1 | EndpointHandle 调用闭环 |
| 8 | LIFE-1 | StartCommit + D90 + completion |

**生产切换规则（D112）**：production 不允许双 dispatcher、按服务 strangler、旧
PM/loader bridge、内核临时启动器或“用旧路径装载 new-ABI probe”。旧 POC 继续由
Git 保存；新闭包只能在 host/cross tests 和独立 test BootGeneration 中运行。下面的
阶段是构建/证据里程碑，不是七个可部署 runtime 版本：


## 15.1 Closed-world 构建与一次切换里程碑（2026-08-21 用户确认）

| 阶段 | 构建内容 | 出口锚点 |
|---|---|---|
| C1 机制闭包 | ABI-1、CORE-1、AUTH-1、WAIT-1、IPC-1、LIFE-1 全部 host/cross 可测；typed LaunchAuthority/StartPermit 取代 generic KernelPermit | 无旧 PID/地址输入的机制测试；Start/D90/IPC/wait 失败原子性闭合 |
| C2 内存机制闭包 | MM-1、MM-2 minimal、PAGER-1、PAGER-2 anonymous/stack slice、DEV-1；sealed-unbound AddressSpace、per-AS random layout、系统 stack、逐 fault pager；code mapping 先用 typed sealed fixture | 独立地址空间能映射 sealed code fixture，PC/SP/W^X/guard/pager 负向全过；不冒充 Package Store 已接入 |
| C3 引导、存储与 SYSTEM 根闭包 | raw boot slot、PM-first BOOT-1、DEV/STORE/Package Store、RNG-1 与 IDENTITY-1 roots；root Wired plans 与 PM exact permit DAG | test BootGeneration 只先 PM，QEMU loader 不供 bytes；SYSTEM stores 重挂载/unclean recovery、virtio-rng→CryptoReady、首用户事务可验证 |
| C4 控制面与执行闭包 | ASM-1、ENV-1、NATIVE-1 + PAGER-2 sealed-package integration；custom target/CRT/libOS/package builder、ActionHandle、EnvBlock、StartCommit | hello/coreutils 由真实 PackageRevision/Action 启动，A@1.1/A@1.2 与多-member ELF corpus 通过 |
| C5 用户闭包 | IDENTITY-1 trusted terminal integration、VFS-1/2/3/4 minimal、STREAM-1、TERM-1/SHELL-1 minimal、POWER-1/2/3 | test generation 中以真实 credential 登录后完成 shell、env/cwd/symlink/容量、pipeline、凭据不随 snapshot 回滚、持久重启和 clean shutdown |
| C6 Cutover rehearsal | 外部 harness 对完整 test BootGeneration 执行 T0–T4/T6；debt scan 生成“切换删除清单” | 不依赖 production mode branch，所有 cutover 输入/输出/rollback 都可重复 |
| C7 原子 production cutover | 同一变更启用 0/1/2 和新 BootGeneration，删除旧 0–12、Message、固定地址/flat loader、FAT executable、NORMAL/VERIFY/A/V/D/N 分支与旧 harness | 只有一个 runtime 世界；M1 验收从正式启动路径全绿，debt 对应项为 0 |

C1–C6 可以按模块提交和 review；它们不得被宣称为可部署的“半新系统”。C7 可以是
一个预先排练的合并序列或单个 merge commit，但对可构建 release 的观察必须原子：
仓库不能长期保留一个同时接受旧 0–12 和 formal 0/1/2 的 release。若 C7 失败，回退
整个 Git 变更并继续修复 test generation，不在 runtime 中增加 compatibility switch。

root 的 Wired preparation 只绕开普通 pager 依赖，不绕开 MM-1 的 4KiB/PTE/W^X
机制；所以 BOOT-1 schema/host parser 可提前开发，QEMU root 启动证据必须等 C2。
QEMU 过程退出在 POWER-1 完成前由外部 harness timeout/terminate，不能因此把 direct
SRST 或 test exit mode 留进 production kernel。

`ABI-1` 的第一个提交必须是 host 可测试、riscv 可编译的真实公共契约；不能只增加 TODO 名字。C1–C6 的每个模块提交都必须有 closed-world consumer 或 harness，不能把“只定义结构体、没有任何消费者”的长期脚手架标为完成；但不得为了获得早期 QEMU 证据把它桥接到旧 production runtime。旧消费者和旁路集中在 C7 原子删除，计划与 debt scan 必须在此前列出 exact targets。
