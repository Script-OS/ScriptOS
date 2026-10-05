## Context

P0-C 将旧固定用户映射列为迁移债务，C7 §15.6 同时明确保留 HiveBase 内部 2MiB G-stage extent。数值相同不足以证明同一职责。原 `fixed_megapage` pattern 为 `MEGAPAGE|map_block|unmap_block|0x0?20_?0000`；它覆盖 eligible host tests，却没有区分本次两个非用户映射 fixture。

当前两处源码来自固定 Git，不依赖并行 D90 工作树。DTB 用例检查 enabled RAM union 能否覆盖 firmware/reserved-memory reservation，HALF 只是区间长度。Native 用例使用已验证 signed ELF 与同一静态 System/User deployment，`NativeLoadPlan::place` 只检查完整 member 数量、地址加法、各 segment alignment 和非重叠；它明确不进行 MM installation、randomization、seal 或 publication。

## Goals / Non-Goals

让这两处已确认反例不再被解释为固定用户大页契约，同时使同文件或 fixture 中真正的旧映射定义、wrapper 和 consumer 仍可被扫描。复用原分类入口、POSIX sh 和既有外部 host 对照，不新造通用 AST/parser 服务或 debt authority。

不忽略所有 cfg(test)/tests，不免审全部 kernel/HiveBase 私有地址，不以改变测试地址、注释或文件名绕过门。retained VFS/store 的实际 Message/ST_PID consumer、旧 boot 镜像槽及 DMA HPA 路径保持可见，不能用本项授权恢复或扩展旧架构。

## Decisions

1. 原规则 SHALL 依据已确认观测职责区分宿主区间/placement fixture 和固定用户大页消费；采用足以闭合当前两个反例的最小原脚本修正。扩展排除范围前必须另有真实来源与消费者依据，不按目录一概屏蔽。
2. 真实 MEGAPAGE、map_block/unmap_block 和旧固定用户布局 SHALL 保持命中；同文件混入真例仍必须拒绝。合法 fixture 旁边的真实旧 consumer 不能因 fixture 排除而丢失。
3. 初始与当前 SHALL 使用同一最终规则、同一 baseline 与完整 eligible corpus，保存 argv、RC、details、输入和排除依据；baseline 不得上调，expect-zero 和扫描/计数失败拒绝不得弱化。
4. 先前原始 `237/236` 收据和三项回归事实 SHALL 保留。当前235只是限定两条排除的审计投影，最终数值以实际脚本复跑为准，不预先签收正式门、C5/C7 或 guest。

## Validation

外部宿主对照包含两个反例、其同文件的真实 MEGAPAGE/map_block/unmap_block/旧用户布局控制、无匹配与扫描/计数失败。随后冻结实际初始/当前输入并运行原 default/details/expect-zero，保全真实剩余债务，不要求本项把 PID/Message 或裸地址类别清零。执行 strict、引用、限定 diff 和证据读回，避免 Cargo 编译残留。
