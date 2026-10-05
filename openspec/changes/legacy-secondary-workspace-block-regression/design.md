# Design: 先保全确切失败，再决定最小修复

现有事实只有已提交收据中的B扇区2144读取失败。原`handle_disk1_read`在此日志之前已通过virtio readiness、capacity和client offset准入；日志之后没有执行成功分支的copy-out。因此首先检查transfer的真实失败分类，而不是先重写FAT解析或调整镜像位置。

诊断应保全同一次A→B运行的启动工件来源、GO地址、device-visible QueuePFN/descriptor地址、提交/完成idx与status，区分poll耗尽、设备status非OK、错误完成来源和A/B设备切换。上述是外部harness/隔离观察的证据，不增加生产监控service或公共对象。现有driver的固定偏移猜测和PFN重装早已在LB17记录为退役债务；没有证据时不得把它们认定为此次扇区失败原因，也不得再叠加补偿分支。

[2026-10-06边界复核](../poc-to-target-cutover/reviews/20261006-legacy-block-boundary-review.md)将两类条件明确分开：40轮只覆盖首次A→B；原未插桩二进制在A→B→A→B之后复现2144，两者不能互相替代。当前enqueue每次复用head 0与同一status位置，因此used.id/len快照只能补形状观察，不能单独关联新旧请求；legacy len未校验本身不是本项新增缺陷。隔离诊断需关联执行VM、原GO、ring VA/实际DMA/backing、PFN、原提交及退休时序，迟到观察必须在reset/新enqueue/notify前保留原Err。ws_switch只改变console foreground，不构成block设备所有权移交。该诊断范围不定义新的queue epoch ABI、长期device owner或生产日志协议。

根因确定后优先限定既有消费者中的传参、对象生命周期或错误处理；若真正依赖旧transport的机制升级，应按D124及原C6/C7替代闭环处理，不在C5前增加第二个长期块驱动。决定实施之前必须明确修改范围和必要回归。保留A NORMAL成功控制，复验B读到原cmp及shell，H/完整VERIFY待对应独立故障修复后再汇合。
