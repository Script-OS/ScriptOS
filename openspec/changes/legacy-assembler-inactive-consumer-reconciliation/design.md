# Design: inactive 与 failed 分开处理

原 inactive 表示依赖者因 provider 撤出而停止提供；failed 表示启动失败已经执行 L-Raise。二者有不同原因。当前同 revision 分支同时跳过两类状态，使 provider 已恢复的 inactive 消费者也永远不再装配。

同次更新的移除步骤还会先清掉绑定，随后仅从 revision 替换根计算闭包，因此不能从当时已丢失的旧边找回消费者。实施前核清移除、替换、新增的统一影响范围，在破坏旧边前保存本次所需事实；跨次更新可由现有 inactive 条目和保留的需求 descriptor 判断本次影响。具体算法由现有四槽表收敛，不为这一旧路径建立第二张持久图。

按当前新图顺序处理受影响条目。仍缺依赖的消费者不得保持 active；依赖已由该图提供时，其活跃键和 used 绑定应与同图冷装配一致。缺依赖导致的 inactive 与 cold-failed 不要求历史字段相等。原 failed revision 仍不因依赖出现而自主重试；只有显式图更新中的 affected inactive 消费者进入本项恢复路径。无关活跃条目仍不重复 checkout 或注册。

测试必须把本次三条错误现状观察改成恢复预期，保留消费者 revision 已改变、provider 持续缺失和原同 entry 同键替换的控制；另核 failed 不重试、共享需求、有限环和无关条目。不能直接复用打印错误现状的审计程序作为修复 PASS。真实 IPC、生命周期以及 NORMAL 的普通 launch 属于独立验收，当前启动阻塞应按实际结果保留。
