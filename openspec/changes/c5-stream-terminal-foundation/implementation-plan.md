# Implementation Plan: 流与可信终端

> 状态：C1 bounded channel host core/shared I/O wire 部分完成；普通 UART→Terminal 字节循环、trusted input collector 和 typed Terminal provider/client 已进入源码。生产 ByteChannel 创建/全路径计费与ABI32 Guest交互验收仍未证明。本文件是umbrella plan的逐片展开，不是第二份进度账本；验收项继续保持开放。
> 权威：[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。共同的规格产出、资源和验收规则见[实施总交接](../poc-to-target-cutover/m1-implementation-handoff.md)。下列语义名不是已分配opcode；标为“计划”的文件尚不存在。

## Scope and files

- `crates/shared/src/startup_abi.rs`（既有语义/模块入口；不代表目标已实现）
- `crates/shared/src/byte_stream.rs`（现有host facet及读写codec）
- `crates/shared/src/kernel_abi.rs`（现有Native ABI decoder）
- `crates/shared/src/device_gateway.rs`
- `crates/system-services/src/device_data.rs`
- `crates/sos-kernel/src/ipc.rs`
- `docs/architecture/system-services/terminal-and-io.md`

实现入口（部分已存在；后续仍按邻近模块组织，不复制legacy服务）：

- `crates/shared/src/terminal_service.rs`
- `crates/system-services/src/bin/uart.rs`
- `crates/system-services/src/bin/terminal.rs`
- `crates/system-services/src/terminal_runtime.rs`
- `docs/interfaces/service-protocols/terminal-v1.0.md`

## Ordered slices

### C1 — typed stream与有界ByteChannel

| 项目 | 合同 |
|---|---|
| 前置 | 既有Wait/handle合同；wait-terminal-snapshot-integrity完成 |
| 交付与提交点 | 固定ByteSource/ByteSink读写、partial count、WouldBlock、EOF、broken pipe与wait sequence；ByteChannel有限credit、atomic write上限、半关闭；同一队列承载真实并发数据，不做临时文件pipe。唯一codec及stdio slot校验共享。 |
| 拒绝/失败/恢复 | 读端关则writer结构化失败，写端全关才EOF；copyout失败不误消费，credit不重复归还，cancel不丢完成；所有长度和total budget checked。 |
| 必须验收 | T1wrap/partial/背压/close/死端/丢唤醒，超过容量的producer与consumer交错前进；T2普通测试包互传；guest验收随C4/G3。 |
| 交接给 | C2/C3、G3、E2文件stdio adapter |

当前完成有界ring及与既有WaitCore组合的host机制测试，见[独立复审](../poc-to-target-cutover/reviews/20261005-c1-byte-channel-review.md)和[机制收据](evidence/20261005-c1-channel-core.md)。ByteSource/ByteSink 的[读写wire v1.0](../../../docs/interfaces/service-protocols/byte-stream-v1.0.md)与shared codec另有[部分证据](evidence/20261005-c1-byte-wire.md)，它只验证请求形状、结果解码和既有stdio slot/type，不签发实际handle或sequence。原子写因credit不足返回`WouldBlock`时，生产adapter须在同一gate返回sink当前readiness sequence；调用方以`BROKEN` interest与该sequence等待变化后重试。已接受字节被读取而credit增加时，即使`WRITABLE` level不变，也必须发布sink sequence；Ready不预留credit。受权创建者、typed对象权限/关闭、生产CapInvoke copyin/out、资源计费、D90与普通测试包T2仍未交付，C1不算完成。

### C2 — UART普通driver

| 项目 | 合同 |
|---|---|
| 前置 | C1接口、F2 SYSTEM普通启动、B1设备授权迁移 |
| 交付与提交点 | 实现普通driver独占UART MMIO/IRQ及既有device lease，向Terminal提供typed字节输入输出。profile明确设备选择、ring/IRQ预算和Ready，不借root role字符串获取设备。 |
| 拒绝/失败/恢复 | 坏设备/IRQ/队满有界错误，退出沿device D90撤mapping/IRQ；Terminal没有DeviceHandle，普通User不能读MMIO。 |
| 必须验收 | T1寄存器adapter与队列边界；T2ELF/栈；T3真实UART输入/输出/IRQ；T4driver死亡撤设备后Terminal不可继续假Ready。 |
| 交接给 | C3、BP4 |

### C3 — Terminal trusted presentation及登录模块承载

| 项目 | 合同 |
|---|---|
| 前置 | C1/C2；F2；D1 SecretBuffer codec可先定义 |
| 交付与提交点 | Terminal持seat/session/controller/foreground epochs，trusted login采集不依赖User HOME/env。加入login-control逻辑模块的typed接口（D4实现流程），发布可查询交互门；输入关闭/清空与秘密Move各有明确点，diagnostics脱敏。 |
| 拒绝/失败/恢复 | Terminal失败停交互依赖而不是基础OS；controller未Ready不输入，旧epoch字节不重新贴标签；secret不得入scrollback/log/argv/env，取消scrub。 |
| 必须验收 | T1trusted/普通输入状态互斥、旧epoch/ready重放、SecretBuffer超长与取消；T3真实受控呈现与采集，尚无认证时不开放shell。 |
| 交接给 | D1/D4、BP4的登录目标 |

### C4 — normal detached session与stdio交接

| 项目 | 合同 |
|---|---|
| 前置 | C3、B3/B4、F2；真实用户consumer在D4/F3之后 |
| 交付与提交点 | 预建detached session，传normal exact stdio/controller refs；ControllerReady匹配密封caller/session/workspace后attach。detach不EOF，Ctrl-C按ForegroundEpoch发事件；shell退出/死亡收口session，login-control重新开放可信入口。 |
| 拒绝/失败/恢复 | 部分准备取消撤全部handles；旧controller不能夺输入；SessionLost与ControllerLost分开，Terminal不负责选择包或偷偷重启shell。 |
| 必须验收 | T3普通shell前置probe及随后真实shell，单消费者/有序输出；T4peer/controller/provider死亡、Ctrl-C旧epoch拒绝、退出后旧输入不泄漏。 |
| 交接给 | D4、G1/G3、I2 |

源码现已具备 `terminal_interactive::run` 的 trusted collector→Enroll/Verify→WorkspaceAdmission→Seat 主循环，以及 `terminal_session`/`terminal_client` 的 typed Terminal service 路径。当前 `report_node_ready` 仅表示普通服务活性；尚无 `InteractiveGateReady` 的 ABI32 Guest证据。NORMAL Assembler 现有源码调用 Terminal client 做 detached prepare/attach 与stdio/Ctrl-C relay；但没有 ABI32 Guest 的 shell StartCommit、ControllerReady、已知RX或退出重登成功证据。InteractiveGateReady 也未从源码/Guest证据确认，普通 NodeReady不替代该门。C3/C4验收保持开放。

## Exit and evidence

每片输出实际修改文件、唯一wire/codec版本、原operation与commit边界、测试命令/输入/exit及证据位置；未运行项目显式标记。先关闭对应consumer所需机制，再扩大场景。外部harness只观察/注入规定测试能力，不改变production安全状态机。各slice完成投影到umbrella plan；本计划无运行完成勾选。
