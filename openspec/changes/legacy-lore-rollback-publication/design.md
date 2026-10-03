# 设计边界

目标分支的已知 tip 和未知分支历史都能在当前分支未切换时查询；checkout 由 exact revision 寻址，不需要先改变 Repo current。因此将候选 tree/tip 放在局部值，完成所有读取/解析再调用 branch_switch，成功后以不可失败本地赋值发布 current/tree/tip。

本项保证已成功切换之后没有剩余可失败读取，不以失败后的反向 branch_switch 作为恢复，因为反向操作本身仍可失败。branch_switch 的 transport unknown-result 闭包由其真实 owner/正式迁移项目负责，不能在本项假定所有 Err 都是零效果；不得为 retained host rollback 新增事务服务或重试 manager。

回归覆盖已知目标根 checkout/parse 失败、未知分支 history/checkout/parse 失败、不存在分支以及双向正常切换。失败后比较 store current、FS current、exact tip 和 tree，并执行下一写入、重建 FS 后核对两个分支，证明没有把旧分支树带入目标。
