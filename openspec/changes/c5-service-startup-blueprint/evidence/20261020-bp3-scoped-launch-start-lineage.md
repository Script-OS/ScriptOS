# BP3 scoped LaunchNode 到 PM Start 的局部接线（2026-10-20）

这片从 loader 的 Namespace `LAUNCH_NODE` 请求走到原 assembler 普通 LA/MM/PM 启动事务。入口先让 Kernel `DescribeBinding` 给出 selector/revision/instance，原 `RuntimeAssemblyOwner` 再从已提交配置的 DAG 解析 node ID、exact Action 和该节点预算；请求不能自带目标或预算。assembler 在首个外部启动效果前为节点结果预留 owner 存储，把请求 deadline 限定到原 LA 的较早期限；PM 返回 typed `Started` 且原 LA/launch 退役后，owner 才保留 `(node ID, operation, ProcessHandle, lifecycle_epoch)`，Namespace 回原 operation/epoch。未知启动结果沿原 Invocation/permit 失败停，不重发第二个 Start。

同一请求带一字 `launcher_epoch` 到 PM。零值用于原 bootstrap/AssemblyManaged 启动；非零值由 assembler 已记录并接受最小交接的 loader PM epoch 提供。PM 先查自己的已 Started 缓存，再对原 coordinator 做 `ObserveReclaim=Live` 检查，错 epoch/非 Live 拒绝并关闭本次 Move 的 Permit/Namespace。子项的 `StartCommit=Started` 后、Reply 前，PM 在原目标槽记录 `BoundToLauncher(parent epoch)`；重复、自绑定、已接受死亡记录的父项和不在缓存的目标均拒绝。Kernel IPC、ordinary permit 和机器 endpoint policy 的 Start 形状一并从零字改为一字，两个 Move attachment 与原 11 字 plan 没变。

验证：`shared` Process Service 12 项、`system-services` M1 库 507 项通过；正式 `sos-kernel --features formal-m1` Host 1594 项通过（`RUST_MIN_STACK=33554432`，默认测试线程栈在原大型 case 溢出）；机器 PM policy 的定向测试通过；SYSTEM assembler 与 PM 的 RV64 编译型检查通过。PM binary 的 26/27 项通过；唯一失败的 `expired_reply_is_closed_before_pm_receives_the_next_request` fixture 仍构造旧的 0 descriptor/1 attachment 请求，却预期进入完整 Start 状态机，需单独重建该集成收据，不能用它代签 Guest。

后续将该 PM fixture 改为当前 1 字 launcher epoch、11 字 plan、Permit/Namespace 两个 Move，并选终局失败 permit 验证原 Reply 过期的 Close 顺序。事务进行中不插入 reclaim 观察；只有 Reply 原观察关闭后才进入下一轮 reclaim、Discover 和 Receive。`cargo test -p scriptos-system-services --bin scriptos-pm --features 'm1-boot c4-memory-import'` 现在 27/27 通过。这只修复 Host 集成收据，不代表存活目标 Stop 或 Guest 已可用。

这还不是完整 `BoundToLauncher`：Kernel 目前只有 PM 对退出后目标的 Observe/Progress/Completion/ACK，没有对存活子进程的 D90 Stop 操作；PM 尚不能在 loader 死亡后停止子树。loader 也尚未消费 LaunchNode 与 provider Ready/退出、Stop 状态；机器还未选择已签的真实 loader 包，故此接线没有 Guest 执行证据。BP3 2.3 与 M1 保持开放。

Stop 接线应复用原 `lifecycle_ordinary_dynamic_exit` 的 exact StartFact/creator lease 准备、重验和原位提交；PM 死亡后的 inactive kernel kill 已使用它。新增入口需要用当前 PM 的 canonical Coordinator grant、目标原 epoch、同 workspace 与 MM owner 联合验权，并在保持 PM 当前运行的同时预检和发布目标 WaitCore wake。对丢失的 Stop 回复，须用同一目标/终结事实解析，不得重新准备第二次 D90。现有 PM `ProgressReclaim` 对 Live 明确拒绝；仅给它扩展一个状态分支不能满足当前执行/调度发布合同。
