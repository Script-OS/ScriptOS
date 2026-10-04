# C5 typed 标准流与可信终端底座 — 设计

## Status

C1 host 核心与 shared 读写 wire/codec 已有限实施；生产对象/受权创建、WaitCore 发布、D90、资源预算与普通 guest 互传未完成。C2–C4 保持设计交接状态；现有权威继续有效，部分 codec 不能作为生产可用的证明。

## Context
权威：[terminal/stream](../../../docs/architecture/system-services/terminal-and-io.md)、[D128](../../../docs/decisions/D128-interactive-activation.md)、[shell entry](../../../docs/architecture/execution/shell-and-command-execution.md)。
前置：A/B协议、D139自举合同、wait-terminal-snapshot-integrity修复。ByteChannel不解释文本，Terminal不持物理设备权。
启动/Ready合同与[D3服务蓝图](../c5-service-startup-blueprint/design.md)联合固定；蓝图只消费本项真实事实，不让Terminal因声明插件而取得设备或认证authority。

## Decisions
- ByteChannel拥有两端引用、bounded buffer/credit、generation及原WaitCore readiness。单writer顺序；AtomicWriteLimit内不交错；partial I/O/WouldBlock；最后writer关闭且buffer耗尽才EOF；所有reader关闭后BrokenStream。D90关闭真实attachments。
- I/O在effect前联合预检权限、buffer、credit与wait publication。原子写`WouldBlock`须在同一gate返回sink的exact WaitCore sequence；调用方以`BROKEN` interest/该sequence等待credit或peer变化后重试，避免部分credit令`WRITABLE`持续为真而空转。成功读取返还credit时即使`WRITABLE` level不变也发布sequence，Ready不预留credit。Flush只表示provider声明的边界及Delivery/DurabilityClass，terminal flush不能成为磁盘receipt。
- UART driver从DTB inventory取得exact device grant，IRQ只唤醒可信adapter；Terminal消费typed bytes/events，不读MMIO或按PID路由。
- Terminal在用户存在前用NoEnvironment提供TrustedPresentation，secret采集接D的专有buffer；普通输出不能覆盖可信提示域，审计不保存密码/原始按键/屏幕bytes。
- session绑定exact UserId/WorkspaceGeneration并以detached创建；stdio/control/events由Launch escrow进入唯一InitialHandleTable。ControllerReady核caller、startup digest与ControllerEpoch。
- attach先关闭trusted ingress，scrub/丢弃未归属旧batch并记gap，失效旧trusted-input generation，推进SeatBindingEpoch，再启用唯一session。ready/attach失败无输入泄漏。
- input/line/escape/event/output/scrollback/每轮CPU均有界；处理不过来backpressure，历史只能在应用到presentation后截断并显示marker。危险escape无专有授权即拒绝。
- detach不EOF；close/provider death才SessionLost。ControllerLost交assembler，不由Terminal拉起包。Terminal在D3上层交互配置中失败停止受影响依赖、关交互准入并保留诊断，不能因它是登录必需项就使基础OS Unhealthy；仅当前已签为required root的generation继续执行原整代合同。
- Ctrl-C是ForegroundEpoch event，由shell对exact ProcessHandles逐一RequestStop，不引入异步signal/进程组。

## Interface Gate
固定Byte/Channel/Terminal/UART协议：op/rights、slots、transfer、read/write结果、WaitSource、credit/atomic write/所有buffer预算、Seat/Controller/Foreground/Geometry epoch和stale规则。数值配真实artifact预算；不为M1外handoff预造handle。

## Validation
host：零credit、partial、writer泄漏、全reader关闭、copyout失败、terminal ACK。guest：真实UART、output flood/backpressure、旧epoch输入、trusted切换scrub、ready前不可读、escape伪造拒绝、provider死亡/D90。使用普通test Action，不向生产服务塞场景脚本。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出C1, C2, C3, C4的前置、模块、提交/失败和验收。Target语义已闭合；C1 读写 wire 已固定且有 host codec 测试，创建与生产路由、其余 wire 数值、实际 profile 数值和 guest 运行证据仍按各自切片产出。
