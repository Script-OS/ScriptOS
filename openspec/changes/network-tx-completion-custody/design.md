# 设计边界

先理解 tx_enqueue 在发布前后的 cursor/tx_times 与 send 的 metrics 提交点，及旧 service 返回 ERR_DEVICE 后继续处理请求的路径。保留一条 pending 事实，发布与设备确认分开；完成必须是原 descriptor 的 exact used entry，不能用 idx 非等或任意跨越值代替。

bounded polling 耗尽后驱动进入结果未知/停止准入状态。未知提交不能被另一 send 覆盖、后来的 used entry 不能给新帧签成功，任何 backing 释放必须等实际 device stop。优先复用驱动自身状态；不得新建 manager、扩大 queue 容量或用无限轮询掩盖失败。legacy service 若保留，须传播故障并防止 switch/reset 凭空消除 DMA ownership；正式 D90/Device authority 仍由原任务接入。

验收覆盖迟到确认、wrong id、used delta、129 次调用、16-bit wrap、reset 后重新准入和失败不计成功指标。当前观察是真实 host 方法在 modeled MMIO 上的执行，不证明 guest 故障或普通用户路径。

实施沿用现有单飞行路径：`tx_enqueue` 在 avail 发布前记录 exact descriptor/used 游标；`tx_reap` 仅接受距离为一且 id 与 pending 相同的完成。超时或错误完成将 pending 标为结果未知，后续 enqueue 直接拒绝；迟到 used 不会使旧调用重新成功。`init` 写设备状态零后读回零，成功重建队列才清 pending 和游标。legacy service 原 send 错误继续映射为 `ERR_DEVICE`，切往 simulated 不释放 virtio DMA，切回后仍由同一 pending 拒绝新发送。实际验证及运行限制见[结果记录](evidence/results.md)。
