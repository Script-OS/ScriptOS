## Context

segment header 是 `(store, index, generation, previous, activated_anchor_generation)` 的 immutable fact。同 generation 的 data slot 为 committed write-set 范围内 write-once；offset 复用必须同时满足 generation 与 parent/anchor digest 绑定。

## Goals / Non-Goals

统一同一计数的状态边界，不另设 reclaim generation，不改变 transaction operation 7/8 或引入 cleaner。维护 reserve、victim 选择、reader/base 保留和掉电矩阵仍属于 C5 回收提案。

## Decisions

1. 以 `raw-store-v1.1.md` §8 的完整 lifecycle 与 header 写入规则为已有合同来源。
2. Cleaning(g)→Free(g) 只改变受提交的 allocation 状态；Free(g)→Active(g+1) 才写下一代 header。中间的 Active/Sealed/Cleaning/Free 不重写同 generation header。
3. 纠正“变Free并递增”不能放宽 root 切换、全部保留引用退出、Flush/anchor 或 overflow/Retired 要求。
4. 当前 activation/header host tests只证明现有 authoring 分支，不能当作 cleaner 或物理 offset 复用验收。

## Risks / Trade-offs

提前递增会使 allocation/header lineage 不闭合；重复递增会使防 ABA 合同与回收实现分叉。限定正文副本同步，不把未来回收策略混入本项。
