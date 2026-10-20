# BP3 普通节点 Ready 报告的局部接线

普通节点的初始 Namespace view 可以单独取得 `READ|REPORT_NODE_READY=17`；所选 loader 的既有控制 view 不取得此 bit。`ReportNodeReady` 是 operation 8：零 inline、零 descriptor words、一个零权 Namespace Borrow。Kernel 对原 caller、精确 view、Borrow 和回复形状做现有同级门控，Assembler 使用 `DescribeBinding` 的原启动 selector、assembly revision 与 package instance，匹配自己保存的 PM Started 节点。请求不携带 epoch 或序号；Assembler 从该启动事实回复非零 child epoch 和单调序号，同一节点重复报告拒绝，失败回复零 payload。未知 Reply 效果继续保留同一个服务游标。

验证覆盖 shared request/reply codec、独立权利与 plan 往返，Kernel formal 成功/失败回复形状，Assembler exact binding 的错 selector/revision/instance 与重复边界，Namespace Reply FSM，以及机器 policy 定向测试。`scriptos-system-services` 的整组 host 库测试通过（510 项）；`sos-kernel` 定向 formal 回复形状测试通过；带 `package-verification,m1-boot,c4-memory-import` 的 RV64 库检查通过。OpenSpec strict 与 `git diff --check` 通过。

此片只接收 Ready，不提供 loader 查询、Failed/Exited 或 PM cleanup receipt；机器仍使用 fixture，实际普通节点没有发出 op8。BP3 和 M1 保持开放。
