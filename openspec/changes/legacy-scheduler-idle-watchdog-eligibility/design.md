# Design: watchdog 与普通轮转共享资格

`QueueSnapshot::capture` 使用live且非idle来形成值快照，`is_valid_pick`同样核idle；`apply_starve`在它们之后重新从workspace表选一个Ready，漏了idle资格。修复应在原owner内对账这三个入口，使watchdog只能在已可运行的Ready中计量并选取，不能因计数超过阈值恢复被disarm的guest。

inactive时段不是饥饿等待。计数的连续性在原 `starve_skip` 生命周期内处理，不新建watchdog队列、第二个真值或唤醒operation。继续运行的current、普通Ready、idle、Dead/Done和显式rearm分别核验；不能为了排除idle而关闭其它Ready的强制保护。

验证使用原完整sched模块与受控context/workspace接缝，覆盖超过阈值仍idle、从idle显式rearm后的合法选取、eligible guest在前台策略下最终取得执行权及terminal状态不复活。另核普通RR/前台策略原测试及RV64原模块构建。host接缝不执行guest、CSR、UART或SBI，不能代签真实唤醒或M1资源矩阵。

## 实施核对（2026-10-04）

`apply_starve` 仅为未 idle-disarm 的 Ready guest 累计 skip；其它非选中状态在原计数上归零。`idle_disarm` 立即清除旧 skip，使显式 rearm 后重新开始连续等待。策略、阈值、诊断和 `rotate_to_next` 顺序未改。host fixture 经原完整模块验证实际轮转，RV64 构建与边界详见[证据](evidence.md)。
