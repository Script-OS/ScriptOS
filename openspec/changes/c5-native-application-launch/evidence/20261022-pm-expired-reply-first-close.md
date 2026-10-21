# PM 过期 Reply 首次 Close 的终态

## 修复

`OrdinaryStartPending` 只有在原 `ReplyCommit` 收到规范的提交前 `DeadlineExceeded` 或 `ClockEpochMismatch` 后才进入 `CloseExpiredReply`。此阶段第一次精确 `META_CLOSE` 返回 `StaleHandle` 时，原 PM 保存相同 Close 并再次尝试；未知 Close 的后继重试却已将同一 `StaleHandle` 视为原 Reply observation 消失。本片统一这两个分支：精确 Close 的成功或 `StaleHandle` 都结束；其他错误仍保留原调用和阶段，Reply 阶段不吞 `StaleHandle`。

原 HandleTable 的 `Reserved` 槽已区分旧 raw generation：旧 Reply raw 小于新预约代时返回 `StaleHandle`，猜测当前/未来未发布 raw 仍为 `InvalidHandle`；`spent_reply_raw_stays_stale_when_cross_table_move_reserves_its_next_generation` 覆盖未发布、已发布、最终交付及零额外释放。正式 PM `META_CLOSE` 在访问 ReplyArena 前先经该 HandleTable `resolve`，所以本片不增加内核分类分支。整条 production META_CLOSE 与 Reserved 交错的联合执行尚未由此 Host 表测试代签。

## 验证

- `cargo test -p scriptos-system-services --bin scriptos-pm --features m1-boot --quiet`：29 passed。原服务循环测试扩为两类提交前过期 × 首次 Close 成功/`StaleHandle` 四种组合，均只做一次 Close 并抵达下一次 Receive。原未知 Close→同一调用重试→`StaleHandle` 测试继续通过。
- `cargo test -p scriptos-system-services --bin scriptos-pm --quiet`：36 passed。
- `openspec validate c5-native-application-launch --strict --no-interactive`：RC0。
- 使用已授权的既有 Ed25519 测试密钥，原 `build-m1-machine.py` 的 generation 55 完成 28 次 producer 调用，SYSTEM9、NORMAL4、两个 kernel、签名 raw、HiveBase 与 Native Stack/SP 证明全通过，`source_inputs_unchanged=true`。`completed.json` SHA-256 `292d9ce17ef2eb0663100a4b594ebd9863d46de25fab1329b9cc92d578c22d13`；Stack/SP receipt SHA-256 `142e2e801d8c10bf0ae374794de45ca5dd13a83ff399d163d83dd0a14cc5191c`；raw SHA-256 `045d373399fa5c879829674555b302ade2d9daaceda6b3e025d619c7e6c4966d`。
- 同代原严格 SYSTEM9 Guest `PASS`，21 条事件含九根规范 Ready、restore、finish，耗时 504.8 秒；receipt SHA-256 `6ddac937e83778477a1bf5c21854f902703a36eef96e2038c69a3b7ef62b45d5`。完整产物与收据保留在 `/private/tmp/scriptos-m1-pm-expired-reply-generation55-20261022-{output,system9}`，本轮 Cargo target 已清理。

首次 generation 54 使用旧代 `initial-blueprint` 时，原 `assemble-source` 以 `bootstrap catalog provisioning rejected: Input` 拒绝。原 seed 的 Assembly 绑定旧 source；generation 55 沿同一 producer 的 `seed-initial-blueprint` 对本代批准 source 重建后通过。失败输出保留在 `/private/tmp/scriptos-m1-pm-expired-reply-generation54-20261022-output`，其 Cargo target 已清理。

## 边界

严格 Guest 证明改动后的常规启动主链，未注入硬件上的首次 stale Close。原 PM Reply/Invocation 的 deadline、Cancel、unknown 交错及动态普通进程联合验收继续开放；本片不关闭父 `ORDINARY-PM-REPLY-TERMINAL-01`、3a 或 M1。
