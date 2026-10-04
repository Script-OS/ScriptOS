## 1. 最小终态判别闭环

- [ ] 1.1 核当前两个 owner 的 wait/trap/watchdog/清理语义，保全自然终态与中断返回值相同的迟到信号观察，区分实际 shell 执行、runner 摘录和未运行的 guest。
- [ ] 1.2 以明确完成/超时事件收口本轮 child；完成后不再 signal 旧 PID或改写退出结果，真实超时仍终止并等待本轮存活 child，不新增 owner/长期 PID 表。
- [ ] 1.3 复验自然成功、普通非零、信号状态同值终态、真实等待中断、迟到通知、重试和 stdin；保持无关 child 及本轮回收，错误现状观察改为修复预期。
- [ ] 1.4 执行脚本语法、定向宿主回归与 OpenSpec strict，归档具体 shell/输入/退出/信号请求；真实 QEMU 沿原 task2.1，记录产物/HPA 阻塞，不代签 M1 power。
