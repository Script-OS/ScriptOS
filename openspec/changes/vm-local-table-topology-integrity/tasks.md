## 1. 审计与立项

- [x] 1.1 按 MM-1、D130 与 local/external table authority 核对 map/unmap/protect、root、ASID 和 production 消费者。
- [x] 1.2 执行既有 VM host tests，并在隔离 worktree 中保全同根 detach、跨根 detach 与跨根 free 三项当前行为观察。
- [x] 1.3 区分内核私有状态人工腐化、机制预检缺陷与尚未证明的普通用户/完整 D130 可达性，交付限定提案。

## 2. 修复（尚未实施）

- [ ] 2.1 完整核对各 root owner、绑定/未绑定 ASID、Published/Unpublished detach 与 final release；确定复用现有事实的有界拓扑预检及预算。
- [ ] 2.2 在首个 effect 前拒绝同根重复/环/跨级与跨 root 本地 table 引用，统一 detach/free 检查；保留 external supervisor branch 与合法 data-page alias。
- [ ] 2.3 将三项观察转为坏输入拒绝且零效果的主线回归；增加合法独立树、合法多 leaf resident alias、seal branch、active/stale/capacity 正反项。
- [ ] 2.4 检查 lifecycle 与原有 map/unmap/protect/device/D130 回归，完成正式 ELF 栈/资源门；RFENCE 硬件证据按实际执行范围标注，不能用 host counters 代签。
- [ ] 2.5 更新修复证据与审计结论，执行 OpenSpec strict、链接、主线范围与清理检查，不推进无关 phase/C5 apply。
