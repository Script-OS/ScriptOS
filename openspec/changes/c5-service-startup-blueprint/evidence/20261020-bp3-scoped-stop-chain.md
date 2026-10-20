# BP3 所选 loader 节点 Stop：受限入口的局部收据

这片把已存在的 PM exact-child `StopOrdinary` 接到所选 loader 的同一 Namespace view。`StopNode` 是 operation 7，初始权利精确扩为 `READ|REPORT_HANDOFF|LAUNCH_NODE|STOP_NODE=15`。请求只带非零节点 ID、原 PM Started child epoch，以及一个零权 Namespace Borrow；不带 Process handle、PM endpoint 或目标选择权。Kernel 保持原 caller、view、Borrow、endpoint 和 reply 门；Assembler 在原 `DescribeBinding` 后复核本次所选 loader、已交接的 launcher epoch、已启动节点与 exact child epoch，再用自己的 PM endpoint 请求 D90。成功回 D90 exit 与原 child epoch；失败零 inline。

原 PM 的 D90 成功只证明 Stop 已发布。loader 状态机的 `complete_stop` 仍要求原 owner 的完整 cleanup receipt；本片没有把 Namespace Stop 回复、进程死亡或 Ready 业务报告当作该收据。未知 PM Invocation 效果保留原调用与 Reply，不按超时重新发起 Stop。

验证：`shared` Stop codec、`system-services` Namespace Reply FSM、机器 policy 定向测试通过；`scriptos-assembler` 使用固定 Native target 和 M1 features 编译通过；`sos-kernel` formal-M1 library check 与 `source-caller-host` 精确 PM operation4 同源 Core Invoke/Receive/Reply/Take/Close 测试通过，测试同时核零 epoch 在副作用前拒绝。Native sort 证明 pin 经新增代码审计后刷新，12 项原证明测试通过。使用外部测试签名密钥的离线原 producer 完成 24 次调用，`source_inputs_unchanged=true`，13-root Native Stack/SP proof 为 PASS；`completed.json` SHA-256 为 `48c7a280bf031c24234519d062eaac4aca63e15eb11564029b86970d5d006fb8`，stack receipt SHA-256 为 `ef9862bc948b3e84528d2b6ad7fcc4baf28075f1fbb29899a946377b8860e39e`。该产物基于测试密钥与尚未提交的当前工作树，`runtime_admission=false`，不代表正式发布来源。

对抗性审查发现 formal runtime 曾把 Namespace 控制成功回复误用 Read 的 `[count,eof]` 门，导致合法 `[D90,epoch]` 被拒。本片将 Read、Handoff、Launch、Stop 的成功形状分开，统一失败零 payload；原 IPC 门继续核 Borrow 与 reply binding。定向 formal-M1 测试 `namespace_control_reply_uses_its_operation_shape_not_read_eof` 通过。提交 `9fc84ae7` 后用同一测试密钥及最终源码重新冻结 producer：24 次调用通过，`source_inputs_unchanged=true`、Native Stack/SP proof `PASS`，source revision 精确为 `9fc84ae7f106058af5092884fb4377bb6753a188`；`completed.json` SHA-256 为 `047f0517276481ac09ce4f1fdf8e1537dcda0052206769ba8f18c02219e10c7f`，stack receipt SHA-256 为 `f1e16482132f2d21ca19581be547a88c5ca0fb35c7fc67d90aead16683f9ea52`。该 committed-source producer 仍标记 `runtime_admission=false`。

使用首次冻结产物（formal reply 修正前）的现有 fixture Guest 回归第一次在 180 秒预算超时，停在九个 SYSTEM Ready 后；保留 `/tmp/scriptos-m1-scoped-stop-guest-20261020/receipt.json` 的失败记录。按既有同类 PASS 的约 286 秒耗时，将预算改为 360 秒、使用该次 PASS 同款本地 OpenSBI 后重跑：原 `--native-namespace-mainline` observer 为 PASS，272.47 秒、67 事件、输入稳定，收据 SHA-256 `b233effb4e7ab2e80362c751398e062a5508fbce5acae13803ffccf482e7b156`。本地 OpenSBI 的摘要不是 M1 已批准固件摘要，且机器仍选择 `native-content` fixture；它只证明原只读 Namespace mainline 回归，尚未执行新 Stop operation。

最终 committed-source producer 的同一 Guest 回归亦为 PASS，360 秒预算内完成、输入稳定；`/tmp/scriptos-m1-scoped-stop-guest-20261020c/receipt.json` SHA-256 为 `40eca44e00e6ef21294931d4428912f7b49e64c2f6cdba2208728cd08b543582`。此轮仍使用上述本地 OpenSBI 与 `native-content` fixture，未覆盖 Stop operation，也不构成 M1 正式固件准入。

loader 入口尚未消费 Launch/Stop/Ready/cleanup 的闭环；BP2 首启 Selection、BP3 子树清理、BP4/BP5 与 M1 均继续开放。
