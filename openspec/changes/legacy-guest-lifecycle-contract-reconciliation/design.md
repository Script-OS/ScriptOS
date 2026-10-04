# Design: 同步当前旧 owner 的说明

guest槽与页表组是两个独立容量：MAX_GUESTS=8、PT_POOL_GROUPS=64。destroy按当前执行状态拒绝Running，Ready/Dead/Done可经原owner回收；workspace另有current_guest_ptr守卫。说明应表达这些事实，不能把历史B2的“无调度”状态写成今天的唯一规则。

该变更只改注释，复核差异和OpenSpec结构即可，不新增执行测试、不调整原guard、不为正式stop/drain作验收结论。
