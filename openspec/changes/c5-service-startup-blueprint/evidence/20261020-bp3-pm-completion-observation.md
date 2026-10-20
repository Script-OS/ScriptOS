# BP3 PM completion 回填普通节点观察

Assembler 仍在原 Namespace 空闲边界消费 PM completion：Fetch 完整记录、验证、持久提交到原 history，然后 Confirm。此函数现在只在 Confirm 成功后返回小型 `ConfirmedCompletion` 事实；空队列返回 `None`。Assembler 使用记录中的精确 Process slot/generation、PM lifecycle epoch、SYSTEM assembly revision、package instance 与 workspace 绑定到自己保存的已启动节点。匹配成功才把节点观察更新为 typed `Exited`（ExitDeclared 且 status 为零）或 `Failed`（其他 completion cause 或非零 status），分配新的单调序号并保留 D90 exit。重复 completion、错 epoch/context 或完成后再报 Ready 均拒绝；不相关的其他完成记录仍照常持久/确认。

loader 的 `ObserveNode` 只会在上述持久确认之后看到这些终结状态，因而不会把自报故障、Process Live 或 Stop D90 发布当成 PM 清理收据。现有 RawStore/PM 同源完整事务测试更新为断言 Confirm 后返回的精确事实；`scriptos-system-services` host 库 511 项通过，RV64 库检查通过。loader 尚未消费终结观察或驱动停止，实际 Guest 仍选 fixture；BP3/M1 保持开放。
