# BP3 loader 运行循环的 Native 栈界复核

提交 `124969a3` 的完整离线 producer 使用已批准的两份测试密钥构建了全部 13 个 root、loader ELF/签名候选包、双 kernel、源和 HiveBase。随后 `native-stack-proof` 因固定源码指纹仍指向旧 Assembler 内容而停止，未生成有效整机构建收据；保留失败输入于 `/tmp/scriptos-m1-loader-loop-20261020b-output`。这是 proof 输入变化拒绝，不是已测得的栈超限。

复核本轮变更：Assembler 调度和完成回填、Assembly owner 状态、Namespace 8/9 的共享与 Native codec、PM completion consumer 都只添加固定格式解码、有界槽位扫描和迭代状态推进。没有新增排序调用、排序元素/键或递归入口；原 Package/PM/MM/Audit 的排序计数上界及调用图证明语义不变。更新 `formal-native-sort-bounds.py` 对应七份源码的精确指纹后，对上述失败构建已保留的实际 ELF/Manifest 原输入独立重跑 `verify-formal-m1-native-stacks.py`：PASS，收据 `/tmp/scriptos-m1-loader-loop-20261020b-stack-recheck/receipt.json` SHA-256 `45db85660a3bf8660759eb93b2a30f24b6d7d96cda0541b809a301884f08d708`；`test-formal-native-sort-bounds.py` 12 项通过。

这份重跑只恢复 Native Stack/SP 证明，不替代完整 producer 的同源输入和签名 raw 产物；后者须在本次指纹变更提交后重新冻结构建。机器仍选择旧 fixture，尚无实际 loader Guest 启动。
