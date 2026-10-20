# BP3 loader 运行循环的局部接线

普通 loader 在验证所选配置、完成 DAG admission 并取得原 PM Started handoff epoch 后，开始消费已接好的 scoped Namespace 控制链。它为每个本地 Launch/Stop 请求先保留一次性 token，再发出原 Assembler 调用；`ControlClient` 在未知 Trap 结果时只保留并重试同一调用，不构造第二个 Start。Launch 回复只取原 PM child epoch；Assembler 自身 operation 名与本地 token 分开。loader 用节点 ID 和 child epoch 轮询原 owner 的 typed Observe，忽略已经消费的序号，Ready 推进 `Requires`，而由持久 Confirm 后产生的 Failed/Exited 通过 `complete_from_pm` 精确关闭节点并传播依赖失败。Stop 回复只证明 D90 已发布，StopPending 保留到后续 PM completion 观察；空闲循环 Yield。

`LoaderRun` 新增已确认 PM completion 的状态入口，拒绝错 epoch、重复/倒退序号和 Ready 冒充清理，并保留 StopPending 的上一观察序号。`scriptos-system-services` host 库全组 512 项通过；使用既有冻结 Native notes 与独立临时 Cargo target 构建 `scriptos-service-loader` 成功。真实机器仍选 fixture，普通服务尚未报告 Ready；Assembler 的节点 Start 失败目前仍会使根失败，loader 尚未发布 last-usable，也没有实际 Guest 运行证据。BP3/M1 保持开放。
