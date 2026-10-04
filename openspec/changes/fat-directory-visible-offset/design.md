## Context

当前adapter先`dir.iter().enumerate()`、比较i/offset，再取name并排除点目录项。root的既有list test仅使用offset0，未检查带点目录entry的子目录。五个offset观察只需要同一静态子目录和三个普通文件，不依赖并发或目录mutation。

## Goals / Non-Goals

保证offset=N恰好跳过公开列表的前N项；root与子目录使用同一合同，越过末尾返回空。保持底层迭代顺序和现有错误出口。不新增并发目录快照、continuation handle、可见性权限、排序约定或FAT对象身份机制。

## Decisions

1. 先取得并检查每个底层entry，过滤不公开的`.`/`..`，只对实际可见entry计数和skip；不让底层raw ordinal进入FileOps的逻辑offset。
2. 超过可见项数量返回空，不wrap或对最大offset分配巨大列表。保留正常backend错误，不能把读取失败当作隐藏entry静默略过。
3. 固定同一静态目录的offset0顺序作为基准，对0/1/2/最后一项/末尾/超过末尾分别断言完整名称和kind；覆盖root和子目录并确认点目录项始终不返回。
4. 现有lib与FAT格式/remount corpus只证明对应backend机制；补充回归也不能关闭formal grant、mutable directory revision、partial provider I/O或guest门。

## Risks / Trade-offs

新实现可能比原先多读取被skip项的metadata以辨别是否为点目录entry，这是计算可见offset所必需的工作。仍沿当前有界输入与backend错误处理，不借本项建立分页缓存或扩展公开协议。

实施及验证记录见 [evidence/results.md](evidence/results.md)。
