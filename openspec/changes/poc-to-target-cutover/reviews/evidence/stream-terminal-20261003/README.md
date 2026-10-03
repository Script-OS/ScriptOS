# 标准流 / terminal 实现边界证据

对应 [20项审计报告](../../20261003-stream-terminal.md)，基线 `b93149fc7239f6f061a1855dc887c41f63efe324`。

`runs/` 保存本轮两条 `cargo test --locked --offline -p shared --test ...` 的argv/env/UTC/RC及原stdout/stderr，每个binary实际选择并通过8项，共16项host codec tests，0失败/ignored/零选。`actual-tests.json` 绑定每个实际测试名、物理声明和源码SHA；它们不执行ByteChannel、UART或TerminalSession。

`reused-packaging-evidence.json` 单独列8项上一轮已通过的initial capability checks，绑定原日志/manifest及相同源码，明确标记未重跑。旧baseline至本轮baseline的crates/manifest/lock没有改动，包含fixture；不把旧75项binary或102项整轮计数加入本轮16项执行数。

`baseline-inputs.json` 固定35份Git输入，`task-scope-snapshots.json` 保留现行C5设计/tasks与M1第8项的工作树快照，只用于范围核对。`inventory.json`为agent静态盘点，声明未执行；不能代替实际执行清单。`inventory-initial.json`保全修正前的属性行引用；最终盘点以物理fn声明为准。`cleanup.json` 记录owned Cargo target清理前76856KiB，已删除，原日志保留。

`validation/` 保存umbrella OpenSpec严格校验，`shared-index-scope.json` 限定两处共享索引的本轮新增文字。`manifest.json` 覆盖目录文件（自身除外）及报告SHA。只读核验不运行Cargo、不写仓库：

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/stream-terminal-20261003/verify-evidence.py
```

未确认新缺陷，沿已有C5 stream/terminal/shell提案处理缺口，没有新建重复change或开放apply。没有guest、CSR、WFI、真实pipeline、secret输入或普通应用运行证据。
