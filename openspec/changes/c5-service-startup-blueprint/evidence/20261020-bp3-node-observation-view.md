# BP3 loader 对 exact 节点的受限观察

所选 loader 的初始 Namespace rights 扩为 `READ|REPORT_HANDOFF|LAUNCH_NODE|STOP_NODE|OBSERVE_NODE=47`。`ObserveNode` 是 operation 9，请求带非零节点 ID、原 PM child epoch 和一个零权 Namespace Borrow。Kernel 保持原 caller/view/endpoint、请求和回复形状门；Assembler 在 `DescribeBinding` 后匹配已交接的所选 loader、已启动节点和 exact epoch。尚未收到 Ready 报告时回复 `Unavailable` 与零 payload；收到后回复 typed `Ready` 与原 Assembler 的单调序号。错 selector/revision/instance/epoch 拒绝。`Failed` 与 `Exited` 类型保留在线级合同中，尚无原 owner 来源，不会伪造。

本片只读查询，不触发 PM Start、Stop、cleanup 或新的 Ready；原服务游标对未知 Reply 效果保留同一调用。shared codec、Kernel formal 回复形状、机器 rule、Assembler exact owner 与 Reply FSM 有定向测试；`scriptos-system-services` host 库全组 511 项通过，RV64 核心库检查通过。原普通服务尚未发送 Ready，loader 入口也尚未消费观察；真实 Guest 与 M1 准入保持开放。
