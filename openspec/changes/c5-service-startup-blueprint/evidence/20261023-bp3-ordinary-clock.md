# BP3 ordinary Clock（2026-10-23）

`CoreInitialPlan` 的 Clock 项现明确表示内核为目标创建的槽：至多一项，rights 固定 ReadNow=1，不占 PM Move attachment。Namespace、Endpoint 和 Byte 两端继续使用原 Move 链。原 PM `StageProcessSelf` 同门创建 ProcessSelf 与隐藏 Clock；Clock 保存在原 `BootMachineFacetAuthority` arena，记录真实 StartPermit、目标 Process/epoch、launch、context 和 checked plan。原 StartCommit auxiliary 在 Thread Ready 前激活它。root Clock 的不可 retain 与 caller binding 规则未放宽。

Clock 的暂存计费仍归原 LaunchAuthority/system parent；暂存 abort 经原 HandleTable 释放 Clock，PM 死亡的原 prepared-child 清理与已发布进程 D90 使用持有同一 facet owner 的原 object router。普通内容进程的 ClockNow 使用实际当前执行、原表、grant 与 facet authority，返回真实本代 ClockEpoch。InitialGrantDigest 只对 ProcessSelf 使用 lifecycle revocation，Clock 使用原 facet 的实际撤销戳。

## 有限验证

- `canonical_owned_clock_start_reads_real_epoch_and_abort_releases_hidden_view`：1 passed（67.23s）。使用 gen133 实际 runtime、retained creator、StartPrepare、factory Namespace 和原表的类型化 Move custody，随后执行生产 AcquireTargetProcess、Stage、StartCommit、普通 ClockNow。确认隐藏 Clock 提交前不可读、retain 被拒，成功提交读取 epoch=9；过期提交释放原 Clock 并清零暂存收费。
- 该 fixture 的 gen133 已签 PM profile 早于 UART tuple。测试直接调用原类型化 Move 的 custody/Receive 机制，不声称已通过新 PM machine policy、UART 或 Guest 验收。
- 复用 gen133 `system-kernel-receipt.json` 的 pinned nightly、profile、target 与 release argv 增量构建 `sos-kernel-formal-m1` 成功；日志 `/tmp/ordinary-clock-rv-build.log`。未覆盖冻结的 gen133 输出 ELF。
- `git diff --check` 通过。

此证据不关闭 BP3、C2 或 M1；新 tuple 的机器/Guest 接受由原生产主链继续执行。
