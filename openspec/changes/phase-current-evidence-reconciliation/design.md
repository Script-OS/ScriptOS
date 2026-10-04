## Context

当前状态由 plan §2 和 closed-world §15.2.1 持有。M1 的无日期实现段与 umbrella proposal 的粗粒度阶段摘要仍沿用旧 roster，可能被后续实现者误当成需重开 C3/C4 的指令。

构建指南的无日期“当前”说明也沿用旧 selector、六根 object layout 和未执行的签名/runtime 状态；原两个 host CLI 已在同一当前 machine source 下构造十一根，generic root parser 提供五个 selector。D125 的带日期六根章节属于历史输入，不作为本项当前漂移或替换范围。

## Goals / Non-Goals

同步当前状态和构建入口的上述投影，不更改阶段定义、目标、历史证据、唯一 ActiveBatch 或任何运行行为。不得把 phase exit 解释为长期 task VERIFIED、C7/M1 或普通用户启动完成。

## Decisions

1. 以当前唯一 phase 游标与原 C4 出口为输入，将过期现在时/roster 摘要同步为受限的当前证据；指南的 selector、API 和布局从原当前 parser、CLI、shared 常量与 machine source核对，不从旧说明反推。
2. M1 与 proposal 只引用证据 owner，不另建状态 authority；保留 C5 尚未开放 apply 及普通用户闭包缺失的边界。
3. 保留带日期历史 checkpoint，不全仓替换“六根/十根”历史字样。
4. 构建指南保留 no-clobber、role separation、`PublishIndeterminate` 和 host/runtime 区分。环境私钥配置按执行窗口记录，不把指南变成私钥路径 owner，不内嵌密钥、不重建签名产物或重跑 QEMU。
5. BootstrapPreparationRecord 只替换“当前实现与验收”末段的过期 C4 出口声明，指向原 C4 复核及唯一 phase 游标；保留 codec/Head/unknown mutation/Write-Flush corpus 的原边界。原 C4 无用户 preparation 与尚未实施的普通 Assembly 激活分别陈述，不改文件格式或验收要求。

## Risks / Trade-offs

phase 退出与长期任务/production cutover 是不同完成门。同步旧数字时须保留此区分，不因状态投影而跳过 C5 架构决策、可信身份或普通装配验收。
