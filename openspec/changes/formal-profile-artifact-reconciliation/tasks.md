## 1. 修复后整代投影

- [x] 1.1 重新核对 D125、机器输入、十一根原 producer 与已合入修复，冻结当前源码/工具链/参数，确认原 profile 比较失败及完整差异。当前 ABI11 的 642 项构建输入与后续门见[2026-10-06 证据](evidence/20261006-abi11-reprojection.md)。
- [x] 1.2 沿官方命令两次生成整份 profile，证明字节相等并审阅所有字段，再同步唯一 checked source；保持原比较门、角色/权限/窗口/预算不变。ABI11 及五文件机械格式修正后，最终两份 140799 字节候选与 checked source 逐字节相同；原官方复跑已越过比较与 rustfmt 门。
- [ ] 1.3 对同一输入完整运行官方 host/cross/ELF/调用图/预算/debt 门，生成签名 raw 并通过原 kernel root semantics 回读，保存完整命令、RC 和工件身份。

## 2. 当前启动复验

- [ ] 2.1 构建同源 observer 类型和布局，核对 delivered kernel，然后以原 C4 consumer harness 完成新盘及同盘重启：十一种唯一角色提交、PM-first、CryptoReady、提交后 Active/healthy 与 mask=2047。
- [ ] 2.2 用原 mount/Head/record 对照确认 RecoverOpen、preparation 持久化与重启幂等；同步证据状态、执行 OpenSpec strict 并清理本项 Cargo 缓存。按实际范围记录未覆盖的故障矩阵与 C5 激活，不代签登录、shell 或普通 `/app`、`/deps`。

## 当前实施状态（2026-10-06）

最终原官方完整调用返回 RC=1：14 组测试结果合计 3666 次通过执行、10 ignored，profile、cross、ELF、调用图、栈与 rustfmt 均已通过，原 architecture-debt 门仍以 `pid_message_ipc=808/800` 和 `raw_hpa_gpa=624/610` 拒绝。计数规则和基线未改；余债沿 C6/C7 的实际替代/退役处理。签名 raw、原 kernel semantics 回读、新盘/同盘重启与 mount 对照尚未运行，1.3、2.1、2.2 保持开放。自有 Cargo target 已清理；完整输入、命令/RC、ELF 与失败/成功门记录见本轮证据。
