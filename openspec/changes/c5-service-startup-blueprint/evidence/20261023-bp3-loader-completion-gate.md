# BP3：所选 loader 死亡的原 owner 回执门

此前 assembler 在空闲 Namespace 边界消费 PM Completion，先持久化 history 并 Confirm，再只把普通图节点的退出回填到 `RuntimeAssemblyOwner`。所选 loader 自身的 Completion 虽经同一原始链路消费，却没有改变图运行态。若必需节点的 Ready 仍留在 owner 中，后续 Ready 请求仍可能触发 `last-usable` 候选；这与当前图的 loader 已终结不符。

本片在原 `record_loader_completion` 入口先匹配所选 loader 的原 PM Started Process/epoch，并核对 Confirm 后记录的 SYSTEM context、workspace 与 package instance。错代、缺 context、零 exit 和重复终结拒绝；确认为该 loader 的回执后保留其 D90 exit。已终结的 loader 不再通过新节点解析或 Handoff，必需目标 readiness 保持 Pending，因此已存的节点 Ready 不会把该图发布为 `last-usable`。普通节点沿原入口和原检查继续消费。assembler 的单线程原 Namespace/Completion 顺序不变，PM 仍是子树 Stop 和清理的 owner。

验证：`cargo test -p scriptos-system-services --features c4-memory-import,package-verification --lib assembly_runtime:: --quiet`，22/22 通过；`cargo test -p scriptos-system-services --features m1-audit-durable,package-verification --lib --quiet`，523 通过、1 ignored；`openspec validate c5-service-startup-blueprint --strict` 通过。针对真实的原 owner 测试先保留全部必需节点 Ready，再送错 epoch 和正确 loader Completion，分别验证拒绝且仍可发布、接受后不可发布，以及重复回执拒绝。

生产目标首次尝试在 `assemble-source` 被拒绝：传入上一代的 Blueprint seed 与本次源工件身份不同，未产出 completed build。去掉该外部 seed 后，producer 自行生成同源 Selection，`assemble-source` 和 HiveBase 已通过，但 Native Stack/SP 原 sort fingerprint 门按预期拒绝变更的 `assembler.rs`。重新核对本片唯一的两个受 pin 源文件：assembler 仅将原单条 Completion 交给新的 owner 方法；owner 只增加对单个 loader 的固定字段比较和 readiness 门，没有新 sort、递归或输入数量上界。更新这两份完整源码摘要后，`python3 crates/boot/test-formal-native-sort-bounds.py` 12/12 通过。

最终使用用户授权的外部 Ed25519 测试密钥，generation 91 正式 producer 在 `/private/tmp/scriptos-m1-bp3-loader-death-generation91-20261023-output` 完成 28 个调用，`source_inputs_unchanged=true`，13 根 Native Stack/SP `PASS`。`completed.json` SHA-256 为 `b5ace7a2e539f1fafc00cbc5135c2b72e2c19ba00c2517b2421468f1462d2fd0`；source SHA-256 为 `5bbf7b97e689cd0912638bf1f4c823adf2c009b066317f31c813fb5ba498e3c7`；Stack/SP 收据 SHA-256 为 `912f575b6a9acaccb2df14048fda7810b9ec9644a8b6193362dff4721ed6a68c`。签名 raw SHA-256 为 `eecfdbe3c552b0075d0d356f60d1a3c4c87d8be2dfadd71ccebb03203f3772d7`。`runtime_admission=false` 是 producer 的范围标记；本片未运行 loader 死亡 Guest 故障注入。

同一份 generation 91 签名机器随后通过严格 `--native-namespace-mainline --ordinary-completion-consume` 首启 Guest：九 Ready、真实 loader/Namespace/Completion 主链共 1,519 个公开事件，`result=PASS`、`inputs_stable=true`、QEMU/GDB 返回 0，耗时 1030.709 秒。收据在 `/private/tmp/scriptos-m1-bp3-loader-death-generation91-20261023-guest/receipt.json`，SHA-256 为 `11d81a4cf3fd2fe0181265f7870067f17ace3da683b90bc8a1e256c96f0f0e21`。这只核正常主链回归；当前严格 harness 不提供按 PM Started 身份精确注入 loader 死亡的入口，故不代签本片的死亡子树清理验收。

此片只关闭已确认 loader 死亡后的误发布路径。PM 子树停止、完整 cleanup receipt、loader 死亡 Guest 故障注入和持续恢复仍归 BP3 后续验收；M1 未据此完成。
