## 1. 原 StartPermit 终态观察闭包

- [x] 1.1 核定 permit terminal/observation 唯一所有权及两种关闭顺序，在原有界状态内固定预算、容量、退休和释放点；核对普通 Move/escrow 与 BootRoot 组合。
- [x] 1.2 实现 target finalization 后的 exact terminal observation Close 和 holder D90 清理；原启动权不复活，资源/预算只归还一次，拒绝错误 raw/generation，不增加通用 stale 旁路。
- [x] 1.3 加入 typed D90 completion 后关闭、反向顺序、Aborted、Move/reservation/escrow、holder 退出、槽再占用、MAX generation 与容量回归；将现状观察替换为修正验收。
- [x] 1.4 完成限定生命周期与 BootRoot 组合回归、适用 cross/栈/容量检查及 OpenSpec 范围审查；普通 PM 接线、真实 trap 和完整用户启动另行验收。

命令、正反项和边界见[实施证据](evidence/20261005-terminal-observation-fix.md)。
