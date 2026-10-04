## 1. 可运行资格与计数

- [ ] 1.1 重新核对S1/D60/D61、QueueSnapshot、普通pick/校验、watchdog及run_rotation调用方；确认idle-disarm有效状态和当前consumer边界。
- [ ] 1.2 在原owner中让watchdog计数/强制选择遵守可运行资格，处理inactive计数连续性；保持eligible Ready保护、策略、阈值及诊断。
- [ ] 1.3 定向复验超过阈值的idle、显式rearm、eligible饥饿控制组和Dead/Done；原完整模块路径验证，无fixture私有状态代替实际决策。

## 2. 原路径验证与交付

- [ ] 2.1 运行原RR/前台策略测试及RV64模块构建，记录实际范围、RC和输入；仅在已有真实idle consumer可用时另取guest证据，不伪称当前guest已调用hook。
- [ ] 2.2 同步本项证据并运行OpenSpec strict；核没有混入SMP、UART、formal idle、C5/C7或其他agent改动，清理本项专属编译残留。
