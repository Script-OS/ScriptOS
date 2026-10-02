# C4 outstanding I/O evidence

## Why

C4 tasks 5.8 的既有证据分别证明 bulk terminal、双方 D90 freeze 与 D130 reservation，但没有直接组合“WriteTransferred 仍 Published 时双方退出”。unknown write 的源码 fail-stop 也不能代替实际 Write/Flush 阶段和最后 terminal 的观察。本切片补这两处已确认的验收缺口，不预判存在生产语义缺陷。

## What Changes

复用原 host bulk fixture，在 terminal 前冻结双方，核对 quiescent transaction、stale/replay、PTE/resident/runtime layout 的唯一闭包。另在独立 checkout 装配块驱动故障工件：真实 Read 完成后、ReplyCommit 前退出，证明 outstanding Buffer 经原 IPC/D90/D130 闭合；真实 Flush 完成后、ReplyCommit 前退出，证明调用者尚无成功 receipt 时 generation 停止业务。所有 fault 只存在于独立工件，生产根和 kernel 不增加模式或分支。Raw→block 窗口由原 storage security contract 固定为 SystemSecret，不能误记成 Ordinary。

## Impact

只改 host tests、外部 fixture builder/只读 observer 和证据。依据 D90/D130、IPC 的 ReturnOnAnyTerminal 与 bounded provider-death 事务、D124 原 block transport 和 D131 终止预留。若测试确认生产缺陷，另立最小修复项；C5 持久 Audit、普通 ReadBorrowed owner gate、真实登录和应用启动不混入此项。
