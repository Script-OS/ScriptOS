# PM 拒绝请求时的 Reply 已知终态

## 故障与边界

普通 Start 的无效请求仍携带 PM-local Reply。原 `reject_ordinary_start` 先关闭已收到的 StartPermit 和 Namespace，再以 `ReplyCommit` 返回 `InvalidRequest` 或 `NotAuthorized`。它把所有非 Success 结果交给 `fail_after_ready`；因此 Reply 已被消费后返回 `AlreadyCompleted`，或者 grant 在提交前已过期返回 `DeadlineExceeded` / `ClockEpochMismatch`，都会使 PM 退出。正常 Start 的 `OrdinaryStartPending::Reply` 已按 Native20 的消费语义区分这三类结果，拒绝分支漏了相同的终局处理。

拒绝分支现在接受 `Success` 和已消费的 `AlreadyCompleted`。对已知提交前过期的两个结果，调用原 `CloseReply` 释放该 observation；精确 Close 的 `StaleHandle` 也表示原 handle 已消失。其他 ReplyCommit 或 CloseReply 错误仍走原 fatal 路径，未把未知提交结果推断成成功。StartPermit、Namespace 的原关闭顺序、错误应答状态和 Reply payload 不变；未增加 owner、缓存或重试状态。

## 执行证据

- 在原 PM Host 测试的真实拒绝入口上，使用原 encoded envelope 和 mock trap queue 覆盖 `Success`、`AlreadyCompleted`、两个已知过期结果各自搭配 Close `Success` / `StaleHandle`。每条路径精确核对 StartPermit Close → Namespace Close → ReplyCommit → 条件性 Reply Close，且无剩余调用。
- `cargo test -p scriptos-system-services --bin scriptos-pm --features 'm1-boot c4-memory-import package-verification' expired_reply_is_closed_before_pm_receives_the_next_request -- --nocapture`：1 passed，0 failed。相同 feature 的完整 PM bin suite：29 passed，0 failed，0 ignored。
- 使用正式 Native producer 相同的 `nightly-2026-07-20`、RV64 target、release profile 和 linker/RUSTFLAGS，离线构建 `scriptos-pm` 成功。新 ELF SHA-256 `1571ba274745b323f636e4dbee3a1fe71f86b4168f37edc953127484a26daaef`，122800 bytes；原 generation84b PM 为 122768 bytes，新 `.bss` 仍为 1280 bytes。构建日志保留在 `/private/tmp/scriptos-pm-rejected-reply-20261023-build.log`。

该 Host 队列证明 PM 分支的精确调用及状态分类，RV64 构建证明目标代码可链接；尚未在真实 PM binary/硬件 trap 中注入截止交错，也未由此证明第二条 canonical Start、完整 Native Stack/SP 或 Guest 门。`ORDINARY-PM-REPLY-TERMINAL-01` 父项及 M1 继续开放。
