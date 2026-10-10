## 原 source 序列恢复

- [ ] 1.1 完整核对设备成功批次、sequence 更新、ReplyCommit 各终态、source delivery 与首次观察/quarantine；区分 commit/delivery 证明和未知结果。
- [ ] 1.2 固定首项未观察的公开规则，与原 forward gap、non-idempotent output、epoch reset 和连续双批 seed 证明协调；必要时修订唯一协议正文。
- [ ] 1.3 实现原 provider/core 所需最小转换，保持 health screen、anti-replay、真实 quarantine、更高 epoch 恢复和零/溢出拒绝。
- [ ] 1.4 验证首项成功、首项未观察后 sequence 2、已知 baseline gap、连续完成、更高 epoch、duplicate/replay、真实 health failure 与相关 ReplyCommit 终态。
- [ ] 1.5 分别记录完整源码、Host、适用 production artifact 与 Guest 层次；无独立事件绑定不声称重启因果。

当前仅记录独立债务，没有实现或验收。
