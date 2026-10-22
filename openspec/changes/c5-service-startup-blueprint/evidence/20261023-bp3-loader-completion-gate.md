# BP3：所选 loader 死亡的原 owner 回执门

此前 assembler 在空闲 Namespace 边界消费 PM Completion，先持久化 history 并 Confirm，再只把普通图节点的退出回填到 `RuntimeAssemblyOwner`。所选 loader 自身的 Completion 虽经同一原始链路消费，却没有改变图运行态。若必需节点的 Ready 仍留在 owner 中，后续 Ready 请求仍可能触发 `last-usable` 候选；这与当前图的 loader 已终结不符。

本片在原 `record_loader_completion` 入口先匹配所选 loader 的原 PM Started Process/epoch，并核对 Confirm 后记录的 SYSTEM context、workspace 与 package instance。错代、缺 context、零 exit 和重复终结拒绝；确认为该 loader 的回执后保留其 D90 exit。已终结的 loader 不再通过新节点解析或 Handoff，必需目标 readiness 保持 Pending，因此已存的节点 Ready 不会把该图发布为 `last-usable`。普通节点沿原入口和原检查继续消费。assembler 的单线程原 Namespace/Completion 顺序不变，PM 仍是子树 Stop 和清理的 owner。

验证：`cargo test -p scriptos-system-services --features c4-memory-import,package-verification --lib assembly_runtime:: --quiet`，22/22 通过；`cargo test -p scriptos-system-services --features m1-audit-durable,package-verification --lib --quiet`，523 通过、1 ignored；`openspec validate c5-service-startup-blueprint --strict` 通过。针对真实的原 owner 测试先保留全部必需节点 Ready，再送错 epoch 和正确 loader Completion，分别验证拒绝且仍可发布、接受后不可发布，以及重复回执拒绝。生产目标离线构建另记于本收据后续。

此片只关闭已确认 loader 死亡后的误发布路径。PM 子树停止、完整 cleanup receipt、loader 死亡 Guest 故障注入和持续恢复仍归 BP3 后续验收；M1 未据此完成。
