## 1. 修复后整代投影

- [x] 1.1 重新核对 D125、机器输入、十一根原 producer 与已合入修复，冻结当前源码/工具链/参数，确认原 profile 比较失败及完整差异。ABI11 checkpoint 的 642 项构建输入与后续门见[2026-10-06 证据](evidence/20261006-abi11-reprojection.md)。
- [x] 1.2 沿官方命令两次生成整份 profile，证明字节相等并审阅所有字段，再同步唯一 checked source；保持原比较门、角色/权限/窗口/预算不变。ABI11 及五文件机械格式修正后，最终两份 140799 字节候选与 checked source 逐字节相同；原官方复跑已越过比较与 rustfmt 门。
- [ ] 1.3 对同一输入完整运行官方 host/cross/ELF/调用图/预算/debt 门，生成签名 raw 并通过原 kernel root semantics 回读，保存完整命令、RC 和工件身份。

## 2. 当前启动复验

- [ ] 2.1 构建同源 observer 类型和布局，核对 delivered kernel，然后以原 C4 consumer harness 完成新盘及同盘重启：十一种唯一角色提交、PM-first、CryptoReady、提交后 Active/healthy 与 mask=2047。
- [ ] 2.2 用原 mount/Head/record 对照确认 RecoverOpen、preparation 持久化与重启幂等；同步证据状态、执行 OpenSpec strict 并清理本项 Cargo 缓存。按实际范围记录未覆盖的故障矩阵与 C5 激活，不代签登录、shell 或普通 `/app`、`/deps`。

## ABI11 历史实施状态（2026-10-06）

最终原官方完整调用返回 RC=1：14 组测试结果合计 3666 次通过执行、10 ignored，profile、cross、ELF、调用图、栈与 rustfmt 均已通过，原 architecture-debt 门仍以 `pid_message_ipc=808/800` 和 `raw_hpa_gpa=624/610` 拒绝。计数规则和基线未改；余债沿 C6/C7 的实际替代/退役处理。签名 raw、原 kernel semantics 回读、新盘/同盘重启与 mount 对照尚未运行，1.3、2.1、2.2 保持开放。自有 Cargo target 已清理；完整输入、命令/RC、ELF 与失败/成功门记录见本轮证据。

## ABI12 同源投影（2026-10-06）

F1 4.1 分配普通 ProcessSelf operation，按原规则硬切 ABI 12，并沿同一十一根 producer 重建 checked profile。官方候选和两次重放均为 140799 字节、SHA-256 `cb6cd1f738a28bbdd26797b0e6562a9f414d70dc31afb721c6ff1199a01b4ed8`；55 个派生字段变化，其余源码字节及角色/权限/预算未变。最后正式门 14 组结果共 3686 次通过执行/10 ignored，profile、cross、ELF、调用图、栈和格式通过，原债务门仍以 808/800、624/610 拒绝。558 项最终构建输入首尾相等，15 份实际 ELF 已保全。见 [F1 同源证据](../c5-native-application-launch/evidence/20261006-f1-process-self.md)；1.3、2.1、2.2 和签名 raw/guest 仍开放。

## ABI12 当前制品同步（2026-10-06）

原 D90 正式验证在 profile exact compare 处拒绝当前制品漂移。沿官方 argv 两次重新生成完整候选，140799 字节、SHA-256 `507c287766eefdc8e89b444589de46f27230a2201d26ea9c5f5f641ea9fe85f9`；仅 role 6/9/10/11 的 12 个制品派生摘要变化，其余 profile 字节、全部 RootImageBytes 摘要、ABI12、角色/权限/窗口/预算保持。同步原 1.2 的唯一 checked source，不绕过比较门。381 项 root producer normal/build closure inputs 与固定 Git 相同，lifecycle WIP 在闭包外并不纳入本片提交；实际十一根 ELF 和两次完整候选见[本片收据](evidence/20261006-abi12-artifact-refresh.md)。完整同源原门继续由 D90 修复复跑，1.3、2.1、2.2 和签名 raw/guest 仍开放。
