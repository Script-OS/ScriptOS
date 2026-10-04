# 设计边界

目标分支的 exact FS root 能在当前分支未切换时查询；checkout 由 exact revision 寻址，不需要先改变 Repo current。因此将候选 tree/root 放在局部值，完成所有读取/解析再调用 branch_switch，成功后以不可失败本地赋值发布 current/tree/root。bootstrap 先从 store owner 查询当前分支，再读取该分支的根，避免重建后写入分支与本地树不一致。

本项保证已成功切换之后没有剩余可失败读取，不以失败后的反向 branch_switch 作为恢复，因为反向操作本身仍可失败。branch_switch 的 transport unknown-result 闭包由其真实 owner/正式迁移项目负责，不能在本项假定所有 Err 都是零效果；不得为 retained host rollback 新增事务服务或重试 manager。

回归覆盖已知目标根 checkout 失败、外部创建分支的无效根、不存在分支以及双向正常切换。失败后比较 store current、FS current、exact root 和 tree，并执行下一写入、重建 FS 后核对两个分支，证明没有把旧分支树带入目标。retained IPC 的当前分支查询已编译验证；guest IPC 故障注入及 branch_switch 回复丢失后的未知结果不属于本项验证结论。
