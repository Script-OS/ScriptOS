## Context

当前状态由 plan §2 和 closed-world §15.2.1 持有。M1 的无日期实现段与 umbrella proposal 的粗粒度阶段摘要仍沿用旧 roster，可能被后续实现者误当成需重开 C3/C4 的指令。

## Goals / Non-Goals

同步当前状态的两个投影，不更改阶段定义、目标、历史证据、唯一 ActiveBatch 或任何运行行为。不得把 phase exit 解释为长期 task VERIFIED、C7/M1 或普通用户启动完成。

## Decisions

1. 以当前唯一 phase 游标与原 C4 出口为输入，将两处过期现在时/roster 摘要同步为受限的当前证据。
2. M1 与 proposal 只引用证据 owner，不另建状态 authority；保留 C5 尚未开放 apply 及普通用户闭包缺失的边界。
3. 保留带日期历史 checkpoint，不全仓替换“六根/十根”历史字样。

## Risks / Trade-offs

phase 退出与长期任务/production cutover 是不同完成门。同步旧数字时须保留此区分，不因状态投影而跳过 C5 架构决策、可信身份或普通装配验收。
