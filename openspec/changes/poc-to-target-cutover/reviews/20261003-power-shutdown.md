# 2026-10-03 Power、关机与重启逐项审计

源码基线 `d1445c956776fb10c78f0e7d5ff6e81f5f345adf`。按 POWER-1/2/3、C5 tasks 6.1–6.3、D99 与本轮工作副本中的 D136/D138 核对24项。**正式受权 poweroff/reboot、全机关闭准入和持久关闭协议尚未实现；这些缺口已由既有 `c5-orderly-shutdown` 覆盖，没有确认需要另立项的新实现缺陷。** 该项目已确认最小保证，具体停止依赖、wire、预算与故障出口仍在设计，生产 apply 未开。

正式 HS trap 没有沿旧 guest SRST 路径转发 reset；未知扩展进入失败关闭。这个事实只证明当前路由，不证明 MachinePowerControl、正常拒绝回复或完整关机事务已实现。旧 POC 的关机、当前整代 D90 回收后的 WFI、盘格式支持 Closed，均不能替代正式关机验收。

| ID | task/spec 不变量 | 实现证据与限制 |
|---|---|---|
| P01 | POWER-1/2/3 与当前切片验收分开 | plan 的三个 POWER task 仍为 TODO。C4 exit 只证明其限定启动/故障/资源闭包，不能给长期 Power task 或 C5/M1 勾选。现有项目的工作副本保存在证据目录，避免把未提交文档当成基线实现。 |
| P02 | 正式运行不能落回旧 rotation | `hivebase/lib.rs:40–57` 以 feature 隔离 formal bootstrap 与旧 `trap`，旧 `run_rotation` 及 `close_out_all:760` 是 `not(formal-boot)` 路径。旧 NORMAL/VERIFY 的全机收口不是 formal 启动的隐式兜底。 |
| P03 | 运行期 HS 入口须沿真实 handoff 追踪 | `formal_start` 经 `raw_boot::start_formal_generation:66`、`boot_private_handoff::enter_formal_kernel` 到 `boot_kernel::enter_formal_kernel:2130`。bootstrap 的 `formal_bootstrap_trap:72` 在 private entry 前，不能单凭它的 halt 推导运行期 SRST 策略。 |
| P04 | formal HS 只分派明确扩展 | `boot_kernel_trap_handle:2135` 先重绑 frame/current hart/hgatp provenance；处理 TIME、external interrupt、RFENCE、认证 private handoff 与 device gateway。`:2221` 的未知扩展分支没有 SRST 转发，随后 `:2239` halt。此处为静态源码核对，没有执行 guest SRST 负例。 |
| P05 | fail-closed 不等于受权 Power 协议 | 当前 unknown extension 的终点是启动代失败关闭，不是 typed MachinePowerControl 的权限拒绝与可继续执行回复。也不能据当前 SYSTEM 单 workspace 路由推断未来 ordinary VM 的故障隔离或 poweroff/reboot 支持；后续仍归 POWER-1。 |
| P06 | gateway handle 不能冒充机器关闭权 | `shared/kernel_abi.rs:138` 的当前 HandleType 没有激活 MachinePowerControl；保留 tag 被 `from_tag` 拒绝。HiveBaseGateway 和 per-device quiescence 事实均不能自动获得全机 reset 权。审计不为尚未设计的接口分配新 tag。 |
| P07 | 旧 guest SRST 缺少目标授权合同 | `hivebase/trap.rs:451–458` 只检查旧 SRST function 0，再返回 rotation 标记；没有目标 capability、shutdown operation/epoch 或 replay 绑定。这是 D99 明确要删除的 POC 路径，不作为新 formal 实现漏洞重复立项。 |
| P08 | shell/service exit 与全机关闭分开 | 旧 shell 的 exit 经 PM 请求/授权再 process_exit；旧 assembler `shutdown_cascade:282`、PM 和 IPC-reg 使用固定服务协议，旧 kernel `trap.rs:139–146` 在场景退出条件后调用 `ecall_shutdown`。这些是既有 C5 迁移范围，不能作为普通 Native shell 的关闭机制。 |
| P09 | poweroff/reboot 共用原关闭操作 | 当前可见旧物理 reset 调用 `hivebase/lib.rs:750` 固定为 Shutdown/NoReason，没有正式 RebootCurrentGeneration 关闭链。console 的旧 inline ecall 未设置 reason 寄存器，也不能据此认定最终 firmware reason 错误：外层调用重新指定了 NoReason。 |
| P10 | Running→ShutdownCommitted 唯一提交 | formal 当前扩展分派没有 MachineShutdownOperation、operation identity、epoch/deadline 与 poweroff/reboot CAS 竞争状态。D99 要求的原操作幂等、并发重复请求和 ResetCommit 单向性仍属 POWER-1/3；未知扩展 halt 不能代签。 |
| P11 | 关闭事实须到达所有有副作用入口 | 全机 admission close、各 workspace 的 CloseEpoch，以及 provider 在提交竞争时重验关闭事实尚待工程设计。只设置旧 guest Done/timer MAX，或只停止调度，不能证明 raw/device/IPC 等入口同时停止新业务。现有 C5 tasks 1.2/1.3 已覆盖。 |
| P12 | 已准入操作须有界收尾 | D99/D138 保留已提交操作的必要完成、清理、flush 和审计交付资源，未提交操作按原合同取消；不能用一刀切禁调用堵死关闭依赖。当前没有正式全机关闭状态下的 maintenance 入口与 deadline 竞争执行证据，归已有 tasks 1.3–1.5。 |
| P13 | 停止依赖依据收尾需求确定 | 最新 D138 与关机正文已明确不能机械逆转 StartAfter。Audit 的持久交付先于 raw/block 退出，传输/内存等资源活到其依赖的收尾完成。旧固定 PID cascade 没有提供这张正式 stop graph；已更新的工作正文不再作为新文档缺陷立项。 |
| P14 | owner/D90 与 KernelQuiesced 不混用 | PM/assembler/默认加载器协调停止，各 owner 负责原 D90 barrier；HS 保有全机关闭权。C4 终局资源归零是已有局部事实，不是关闭 operation 下的跨 VM KernelQuiesced receipt；PhysicalDeviceQuiescedGrant 也只是设备租约事实。 |
| P15 | hart ACK 演习不证明有界 forced reset | `mp::wait_halt_acks:933` 使用固定4,000,000轮轮询，`:949` 演习明确不 SRST。旧 `halt_secondaries_for_srst:970` 若 ACK 超时在 `:984` 本地 halt，调用方不会到达 reset；既非 BootMonotonic 绝对 deadline，也非 D99 forced 路径证明，已有 C5 范围覆盖。 |
| P16 | ResetCommit 后不得重新调度 guest | 旧 rotation 最后先等 secondary ACK，再唯一调用物理 SRST；若 SBI 返回在 `lib.rs:754` halt。这个局部后置行为与未来要求相符，但前置收尾/receipt/ResetCommit 状态缺失，不能扩大成 formal POWER-3 验收。 |
| P17 | Closed 格式识别与实际关机写入分开 | `raw_store.rs` 已定义并解码 RawStoreSessionState::Closed。seed/pristine Closed anchor 及 reader 测试只提供盘格式/恢复输入，不能证明真实服务在用户关机时持久写入 BootSessionClosed(...,Clean)。 |
| P18 | 当前 BootSession authoring 是启动 Open/RecoverOpen | `build_raw_store_boot_session_plan:5234` 从 Closed 开新 Open session，从 Open/RecoveredOpen 开 RecoverOpen 并递增 unclean；`raw-store::commit_boot_session:3077` 完成启动 COW/两次 Flush/owner promotion。该正式写链不是 shutdown close writer。 |
| P19 | staging Close 不能代替 storage session close | `raw_store_service::finish_durable:1659` 后的 Close 结束的是 ObjectPut staging stream；raw tree/traversal 的 close helpers 也是解析生命周期。名称含 Close 不提供机器关闭 receipt，不能用这些现有测试填补 POWER-3。 |
| P20 | D136 与 D138 接受有限审计尾部丢失 | 普通业务可以先返回成功，审计随后持久，断电允许有界丢失；关机要求必要数据与选定业务审计批次持久完成，最后维护/退出尾部可易失。Drain 仍不等于 durable ack，审计投递业务也不被豁免。精确批次与额度合同尚待设计；不要求无限自审计追写。 |
| P21 | 盘上 Clean 只证明已持久的数据关闭 | D138 将 Closed 的事实限定到对应 session 的必要数据关闭条件；不保证最终 reset 前每一步健康，不新增持久 reset witness。关闭前失败/超时/receipt 缺失不能写成功；关闭持久后故障不抹除已成立的数据事实，也不证明整机关机全过程成功。下次仍核查原存储完整性并做必要恢复。 |
| P22 | 正式 stop/idle 不代表电源状态 | `formal_runtime_stop:4651` 是 spin loop；`formal_trap.S:296–306` 在整代退出进展完成后关闭中断并 WFI。它们没有 MachineShutdownOperation、durable close 或 SRST，不能把回收成功、安静串口、QEMU 退出码解释为正式 poweroff。 |
| P23 | M1 最小范围与后置任务分开 | 本轮使用 D138 已接受的单 normal workspace + SYSTEM 最小依赖、正常 poweroff/reboot、必要保存失败/超时/receipt 缺失及 Closed 前后断电解释。原长期多 workspace、完整自愈和全部故障组合不新增为 M1 前置；必要 deadline/forced/no-early-reuse/授权保证仍保留。 |
| P24 | 声明、静态核对与实际执行分开 | scoped inventory 找到5项相邻 CSR/trap classifier/ABI decoder 声明，直接 machine-power 机制测试声明为0；本轮均未运行。原 C4 证据仅引用，不重新签名/QEMU，不据字符串匹配宣称整仓无 reset 或动态授权已验证。实现输入 SHA 保持基线，新增材料只记录本轮审计。 |

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/power-shutdown-20261003/README.md)保存初始输入摘要、物理源码切片、inventory、最新工作决策/既有 C5 项目的字节快照及各次捕获 SHA。D136/D138 与 C5 原文件当时未提交，报告引用这些快照作为本轮设计上下文；快照不另立权威，不代替原项目，也不把并行文档变化计为本轮实现。

本轮未运行 Cargo、signer、guest 或 QEMU，没有生成 Cargo 缓存；未改 Rust、ABI、预算、锁文件、权威正文或原 task 勾选。OpenSpec strict 与本地链接检查仅验证审计文档。下一步仍沿既有 C5 设计门收敛启动后登录、shell、普通应用及 `/app`/`/deps` 的实际运行闭包。
