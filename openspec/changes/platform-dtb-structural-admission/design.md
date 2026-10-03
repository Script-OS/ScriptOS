# 设计边界

检查发生在原局部 parser/builder 中。用一个 root 生命周期记录，禁止 root 完成后再 BEGIN；END 必须在完整 root 之后并恰好结束 declared structure。align4 前检验跳过的实际 padding 字节，不把 outer block gap 当 structure padding。

reservation-map 的已录条目是有界事实，checked end 后逐条检查它们互不重叠；这与 reserved-memory 节点的重叠所有权规则分开，不能为了此项禁止两种来源覆盖同一保留字节。保留当前合法重排测试，不依赖 blocks 固定先后。

实现前按当前周边代码再次复核；本审计只交付设计和 tasks，不改 OS 实现，也不开放 C5 apply。
