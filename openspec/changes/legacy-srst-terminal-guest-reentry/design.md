# 设计：terminal current 与无 successor 的收口

## 原 owner 与触发路径

`run_rotation` 持有 current、shutdown_requested、B_KERNEL_BOOTED 和 B_READY 计数。`sched::rotate_to_next` 只选择 live 且非 idle 的 guest；其 `None` 同时可表示单个 live current 留下继续运行，或当前也 terminal 而没有任何 candidate。SRST caller 已先将 current 标 Done，不能套用前一种解释。

有效序列是首次 A SRST→A Done→创建并进入 WB；随后 WB SRST→WB Done，其他条目均 Dead/Done。原 `unwrap_or(current)` 使下一轮以 WB Done 调用 `run_guest`。宿主 adapter 在该进入请求边界停止，实际 `_enter_guest`、CSR 与固件没有执行。真实 trap 的 SRST 返回分支没有推进 saved sepc；若重复恢复它，可能再次落到同一 SRST 请求，不能凭源码直接宣称已复现无限循环。

## 最小闭环

原 SRST 分支没有 successor 时，退出轮转并进入既有全系统收口/reset 尾段；若有合法 successor，继续现有轮转。核对本分支与循环入口的 terminal entry 前提，避免其余控制流仍恢复 Dead/Done。保持 timer/STIP 单个 live current 的继续运行、NORMAL 的立即同步收口、VERIFY 首次 B 创建和 B_READY 五点窗口。

落点仅在 `run_rotation` 的 VERIFY 再次 SRST 分支：`rotate_to_next` 返回 `Some(next)` 才更新 current 并继续；返回 `None` 则先调用既有 `close_out_all` 再离开循环，沿原 SBI reset 尾段结束。timer/STIP 的 `None` 保留其 live current 含义。

不为两个局部结果新增跨模块枚举或状态，不增加 generic idle 等待、重启 fallback 或恢复已终止 guest 的分支。若发现别的实际 consumer，不在本项扩建调度系统，而按其合同独立记录。

## 验证

使用当前原轮转函数与调度模块，覆盖 A 与最后一个 WB 连续 SRST 后没有 terminal guest 进入并沿 reset 收口；另有 Ready guest 时选择它；最后 guest 的普通 termination 退出；NORMAL 一次 SRST 收口；单个 live current 的 timer/STIP 不被误关机；原 B_READY 五点窗口与 RR/前台策略保持有效。模型中的 trap/guest/firmware仍应标为宿主接缝，不把测试 panic 当实际 guest crash。

构建实际受影响的 RV64 HiveBase consumer。保留启动链可运行时再观察同一 SRST 收口；当前 HPA 重叠阻塞时明确写 guest 未执行，不由宿主控制流通过代签整机或正式 shutdown。原错误现状观察应替换为正确性回归，不能继续以“进入 Done”作为修复 PASS。
