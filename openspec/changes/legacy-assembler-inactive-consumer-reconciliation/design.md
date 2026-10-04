# Design: inactive 与 failed 分开处理

原 inactive 表示依赖者因 provider 撤出而停止提供；failed 表示启动失败已经执行 L-Raise。二者有不同原因。当前同 revision 分支同时跳过两类状态，使 provider 已恢复的 inactive 消费者也永远不再装配。

同次更新的移除步骤还会先清掉绑定，随后仅从 revision 替换根计算闭包，因此不能从当时已丢失的旧边找回消费者。现有 preflight 已在移除前把新图每条 descriptor 存入固定 `prepared` 表；`remove_entry` 保留消费者的需求 descriptor 并标记 inactive。实施时直接在新图顺序处理中识别同 revision 的 inactive 条目，按其需求检查当前已注册 provider，再走原 `re_attach`；跨次更新同样使用保留 descriptor。无需另建持久图或保存一份旧边快照。

按当前新图顺序处理受影响条目。仍缺依赖的消费者保持 inactive，不能直接调用会执行 L-Raise 的 `re_attach`；依赖已由前序条目或系统 provider 注册时，其活跃键和 used 绑定应与同图冷装配一致。当前条目自身即将注册的 provider 键也可满足自依赖。缺依赖导致的 inactive 与 cold-failed 不要求历史字段相等。原 failed revision 仍不因依赖出现而自主重试；只有显式图更新中的 inactive 消费者进入本项恢复路径。无关活跃条目仍不重复 checkout 或注册。

测试必须把本次三条错误现状观察改成恢复预期，保留消费者 revision 已改变、provider 持续缺失和原同 entry 同键替换的控制；另核 failed 不重试、共享需求、有限环和无关条目。不能直接复用打印错误现状的审计程序作为修复 PASS。真实 IPC、生命周期以及 NORMAL 的普通 launch 属于独立验收，当前启动阻塞应按实际结果保留。
