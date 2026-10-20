# BP3 真实机器 loader grant 与 SYSTEM9 Guest

generation 10 的独立 Guest 诊断在第九个 root Ready 后见到 assembler 的普通 StartPrepare 成功，随后在本地 `launch_initial_plan` 失败：初始 source 只给所选 loader 与 ready-reporter `Namespace RIGHT_READ`，而原 assembler owner 对 loader 要求 `READ|REPORT_HANDOFF|LAUNCH_NODE|STOP_NODE|OBSERVE_NODE`，对 reporter 要求 `READ|REPORT_NODE_READY`。这不是 PM Start 或普通进程运行的证据。

本轮把机器 source 的两种 grant 分别收窄到上述精确组合，并让原 `InitialCapabilityBindings` 使用共享的有限 `valid_initial_rights` 集合，同时要求正的 operation budget、零 delegation depth。独立机器 source/selection pins 随 canonical source 改变；从真实输入重新 `derive-service-inputs` 和 `root-profiles` 均通过，未改 catalog pin。

使用仓库外测试密钥的 generation 11 完整 producer 位于 `/tmp/scriptos-m1-real-loader-rights-20261020-output`：28 个生产调用通过，`source_inputs_unchanged=true`，Native Stack/SP 静态证明 `PASS`，`completed.json` SHA-256 为 `66c9aa9fc086ad415cb26262405ee41390f6e5448284bf6b0b8c69f613fe548e`，原 raw image SHA-256 为 `792184dccf9fd4e63f7e8126b072929ff103af86e47bdbec34ba2a861590b6b4`。`packaging --lib`、`package-native-core --lib` 和 Native sort bounds 12 项测试通过。

默认严格 SYSTEM9 Guest 收据在 `/tmp/scriptos-m1-real-loader-rights-system9-guest-20261020` 为 `PASS`，`receipt.json` SHA-256 为 `099b10a73acb56eb7168ed823f01af97f0140c630ff62c4548a36746e0256124`；九个 root 均有 canonical Ready 请求、成功回复及后续真实 restore。扩展的旧 `native-content` Namespace 观察器另在 `/tmp/scriptos-m1-real-loader-rights-loader-diagnostic-20261020` 超时（退出码 124）：它见到第九个 Ready 后 assembler 进入 provider 循环，多次空 Receive，却未捕获真实 loader 的 Namespace 请求。该观察器的旧 fixture 终态本来也不适用于这套真实包；超时仅是诊断，不能称为 loader Guest 通过。

因此本轮只验收权限输入和 SYSTEM9 主链。普通 loader 的首次配置读取、Handoff、ready-reporter Ready、last-usable 与恢复仍开放。下一步须从原进程 fault/exit 或调度事实定位第一个 Namespace 请求之前的边界。
