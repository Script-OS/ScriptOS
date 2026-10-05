## 1. 原 Process observation final-close 合同

- [x] 1.1 核对 Process lifecycle owner、所有合法观察 producer、exact table plan 和 production BootGeneration/普通 consumer 边界；在原 published final-handle gate 修正 foreign Process observation 关闭，不增加引用账本或 target 终止动作。
- [x] 1.2 将实际 StartPrepare→child permit Close→父 D130/published D90 的现状观察反转为正常完成，核验 actual closed count/quiescent snapshot/completion replay/target 状态/引用不变；覆盖 Live、StartFailed、target finalize/复用、自身与 foreign 混合及空表。
- [x] 1.3 保留 unsupported type/错 snapshot/generation 的零修改拒绝、StartPermit terminal/child abort 与 BootRoot composite；执行适用 host、实际 binary/cross/栈/容量门，原预算和债务基线不变，普通 PM/guest 不由 host 代签。
- [x] 1.4 完成 strict、引用和 diff 检查，回填独立审计及原 D90/LIFE-1 证据，保全失败尝试和工件并清理专属 Cargo residue；保持 C5/C7 与登录/shell/app-deps 开放。

实施与证据边界见[本片收据](evidence/20261006-process-observation.md)。完成/复用两例由真实已发布 holder 走完整 D130/published D90；NoopPublication 把实际 StartPrepare observer 的整张 creator table 赋给 holder 是 host fixture 所有权步骤，不是 production Move 或普通 PM/guest 接线。

最终默认/C4 kernel lib 1048/1146 passed；原正式脚本14组共3690通过执行/10 ignored，profile/cross/ELF/调用图/栈/格式均通过，原债务门以PID808/800、固定大页237/236、裸地址624/610返回RC1。三项与F1实际正式日志相同，基线和规则未改；正式 signed raw/guest 与 formal-profile 1.3/2.1/2.2仍开放。15实际ELF、645首尾一致输入、失败/中止尝试与专属清理见实施收据。
