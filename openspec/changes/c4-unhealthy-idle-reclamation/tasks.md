## 1. Confirmed audit

- [x] 1.1 保留 assembler 原 RC124 与两次独立诊断；直接核 PM Waiting/empty specs/长 deadline、已提交 RootLost 与 inactive tuple。
- [x] 1.2 核实原 PM D90、WaitCore 与 scheduler freeze/reclaim 周边，固定 effect-free/infallible 分界。

## 2. Minimal repair

- [x] 2.1 将 inactive Unhealthy 的 PM barrier 接入原 terminal dispatcher；复用精确原 PM D90，不建立新 authority 或制造 CurrentExecution。
- [x] 2.2 添加必要反例及 Waiting PM 正例，核 first cause、Wait/Publication 一致和无普通执行。

## 3. Exit evidence

- [x] 3.1 正式门、exact ELF 调用图/栈、profile 双次复现与签名链通过。
- [x] 3.2 新盘/重启和直接消费者观察通过；四新根、PM 死亡和原持久损坏完成 canonical closure，失败轮原样归档。
- [x] 3.3 校正 C4 tasks 5.8/5.9 与 ActiveBatch；未达门不勾选，不提前宣称 C5/M1。

完成判定（2026-10-03）：见 [C4 出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。本 change 的窗口完成不授予长期 VERIFIED 或 C5 apply。
