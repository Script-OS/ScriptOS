# 设计边界

检查发生在原局部 parser/builder 中。用一个 root 生命周期记录，禁止 root 完成后再 BEGIN 或 NOP；END 必须在完整 root 之后并恰好结束 declared structure。node name align4 前检验跳过的 padding 为零，不把 outer block gap 当 structure padding。property value 仍按声明 len 读取并对齐，但不检查 padding 值，因为冻结 QEMU 输入在这些字节上不符合 DTSpec §5.4；严格检查会破坏项目当前启动输入。此偏差记录为独立债务，不加入特例、不改写输入。

reservation-map 的已录条目是有界事实，checked end 后逐条检查它们互不重叠；这与 reserved-memory 节点的重叠所有权规则分开，不能为了此项禁止两种来源覆盖同一保留字节。保留当前合法重排测试，不依赖 blocks 固定先后。

实现前按当前周边代码再次复核；本审计只交付设计和 tasks，不改 OS 实现，也不开放 C5 apply。
