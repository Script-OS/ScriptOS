# 设计边界

使用已有 bounded ranges 与局部检查，或复用合适的纯区间机制；不新增持久规范化 RAM 副本。先保持 RAM 不重叠检查，再从 reservation.start 推进覆盖 cursor；所有 byte 都被相邻/连续 RAM 覆盖才成功，任一 gap 失败。必须对输入顺序无关，并统一 header 与节点保留区。

FrameLedger 仍是 allocation/accounting owner；parser 只验证 hardware facts。观察中的 4MiB 模型没有加入 pre-C7 legacy reservations，它证明纯账本已支持此形态，不声称这个小内存配置可启动当前 OS。

实现前按当前周边代码再次复核；本审计只交付设计和 tasks，不改 OS 实现，也不开放 C5 apply。
