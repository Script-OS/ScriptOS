## 1. 原 SRST 收口闭环（PROPOSED；未实施）

- [ ] 1.1 核对原 guest 四态、rotate None、VERIFY 首次/再次 SRST 与 saved sepc/entry 合同；保全最后 guest 的原进入请求观察和所有控制组。
- [ ] 1.2 在原 run_rotation owner 修复 terminal current 无 successor 时的收口，不再进入 Done guest；保持 timer/STIP、NORMAL、合法 successor 和 B_READY 窗口，不引入新状态或调度 owner。
- [ ] 1.3 用当前原代码回归最后 guest 连续 SRST、另一个 Ready guest、普通 termination、NORMAL、单 live timer/STIP 和 B_READY；完成实际 RV64 consumer 构建，真实 guest 按 boot 链可用性验证并如实记录未执行边界。
- [ ] 1.4 回填证据、OpenSpec strict、引用和限定 diff；清理专用编译产物，不混入 HPA/idle watchdog/Workspace/C5 改动。
