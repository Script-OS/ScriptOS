# 设计边界

先理解 tx_enqueue 在发布前后的 cursor/tx_times 与 send 的 metrics 提交点，及旧 service 返回 ERR_DEVICE 后继续处理请求的路径。保留一条 pending 事实，发布与设备确认分开；完成必须是原 descriptor 的 exact used entry，不能用 idx 非等或任意跨越值代替。

bounded polling 耗尽后驱动进入结果未知/停止准入状态。未知提交不能被另一 send 覆盖、后来的 used entry 不能给新帧签成功，任何 backing 释放必须等实际 device stop。优先复用驱动自身状态；不得新建 manager、扩大 queue 容量或用无限轮询掩盖失败。legacy service 若保留，须传播故障并防止 switch/reset 凭空消除 DMA ownership；正式 D90/Device authority 仍由原任务接入。

验收覆盖迟到确认、wrong id、used delta、129 次调用、16-bit wrap、reset 后重新准入和失败不计成功指标。当前观察是真实 host 方法在 modeled MMIO 上的执行，不证明 guest 故障或普通用户路径。

本轮仅立项，不实施上述修正。
