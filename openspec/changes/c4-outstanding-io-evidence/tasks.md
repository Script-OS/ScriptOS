# C4 outstanding I/O evidence tasks

## 1. Evidence gap

- [x] 1.1 核原 task/spec、D90/D130/D131、原 bulk 与 provider-death 路径；记录 host/native 和 Ordinary/SystemSecret 的边界。

## 2. Joint closure

- [x] 2.1 补双方退出先于 outstanding bulk terminal 的 host 组合、abort/retry、stale/replay 与唯一 release/scrub 断言。
- [x] 2.2 独立真实 Read 回复前退出工件通过正式签名门；观察原 Pending Invocation、bulk terminal 与十一根最终闭包。
- [x] 2.3 独立真实 Flush 回复前退出工件通过正式签名门；记录实际阶段、最后 terminal、停止业务和完整 Audit 对账。

## 3. Delivery

- [x] 3.1 保留全部成功/失败输入、命令、RC、原日志与 source diff；验证 Git 证据归档并回填 C4 5.8 覆盖表。

完成判定（2026-10-03）：见 [C4 出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。本 change 的窗口完成不授予长期 VERIFIED 或 C5 apply。
