## Context

VmCore 页池 metadata 只保存 allocation/generation，non-leaf PTE 指向 pool GPA；leaf ledger 以 table index/slot 保存 tagged owner。`free_root` 的有界队列已排除目标树内部 alias/cycle，但整根 detach 的固定深度 count/hash 允许同一 table 重复到达，两条路径都没有验证其它 root 对本地 table 的引用。production 上层另外核对 mapping/resident claims，不能用原始 VmCore 夹具推断其全部输入已被绕过。

## Goals / Non-Goals

使本地整树完整性失败在首个 PTE effect 前返回，并保持 exact-hart closure 的适用对象真实。不得增加长期 page-table owner ledger、refcount、manager、ABI、兼容入口、profile 扩容或 teardown 进度表；不禁止 ResidentPage data alias，不遍历/释放 sealed external branch，不把 host counter 当硬件 ACK。

## Decisions

1. 复用现有 pool 和 sparse root/ASID/lifecycle 事实，通过有界只读遍历核对目标本地 table 集及其它仍持有 root 的引用。必须覆盖 target 内重复/环、跨级重复与跨 root 指向；未绑定 ASID 的 fresh-root abort 也要明确由现有 owner 证明，而非忽略该路径。
2. 能复用的结构检查统一到同一原语，避免 free_root 与 detach 继续各自漏项。实现选择需核对全部调用方和预算；不预先指定一张新持久表或以公开 table GPA 补洞。
3. prepare 对坏拓扑返回 `VmError::Corrupt`，保留全部 PTE、attachment phase、allocation/generation、active/resident 与 fence counters。commit 在同一 gate 最终重验后，仍按 PTE 失效 → exact target closure → 附件/表 storage 释放的既定顺序执行；不把首个 effect 之后的完整性失败变成可重试结果。
4. supervisor seal 的唯一 external slot仍按 exact entry/live digest证明后跳过。普通 resident page 多 leaf 引用仍依靠独立 leaf attachment 和 ResidentPageAuthority；只共享 data PPN 不等于共享本地 non-leaf storage。

## Risks / Trade-offs

全 pool/root 的预检可能增加栈与热路径成本。需采用当前静态 ceiling 的有界 scratch，实测最坏调用深度，不能借“加强防御”扩大 profile或引入无界搜索。观察测试断言当前错误行为，未来主线回归必须改为拒绝坏输入且零效果；不能把观察 tests 通过写成修复已完成。内部腐化前提与实际生产可达性分开记录。
