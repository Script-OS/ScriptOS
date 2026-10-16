# Native17 测试代际：原 producer 与 SYSTEM9 首次/同盘重启

本轮使用用户授权自行生成的两份角色分离 Ed25519 PKCS#8 DER 测试密钥。
私钥只保留于 `/tmp/scriptos-m1-20261013-keys/`，不写入源码、manifest 或日志。
在隔离 checkout 中更新原 machine 的对应公开测试 trust inputs；主工作树的
machine trust roster 未变。原签名 checker、profile、预算与 Guest observer 均保持原门。
完整测试 trust 身份在 `target/evidence/m1-20261013/test-generation-trust-v2.json`。

冻结输入为 `/tmp/scriptos-m1-20261013-candidate-v2`，基线 HEAD
`a01c8102cc292c41fb25ccb87862ab192694785e`。原 `build-m1-machine.py` 完成20次
compiler/producer调用与17份实际binary；原13根 Native形状/调用深度与canonical最低SP
投影门通过。原件位于 `/tmp/scriptos-m1-20261013-native-candidate-v2/`，包含完整
`completed.json`、实际 compiler/include receipts 和 `native-stack-proof/receipt.json`。
独立复核在 `target/evidence/os-review-machine-20261013/review-receipt-v2.json`。

两次原严格 SYSTEM9 运行均使用同一个 producer 输入、ELF、工具和固件
`e357bf25978dabdbdf5458b5f7a9f240b8f8da55e5c1129bfa33ffe186a5a32b`。
重启显式绑定前次 PASS receipt SHA，并以已停止的原 `run.raw` 为 seed。

| 运行 | 原收据与 SHA-256 | 结果 |
| --- | --- | --- |
| 首次 | `/tmp/scriptos-m1-20261013-system9-candidate-first/receipt.json`，`5c933299948963a70a82217f04a77b36d27fb8a4735e356face900730c22874b` | RC0，535.184秒，21 events，inputs stable |
| 同盘重启 | `/tmp/scriptos-m1-20261013-system9-candidate-restart/receipt.json`，`d670ab56664f7d349a4c1199d5571e6a9503dfc4645845858e51ccb0ffe16221` | RC0，802.768秒，21 events，inputs stable |

每次21事件包含kernel placement、九组exact canonical Ready request/Success reply、
额外post-nine restore及finish；没有timeout。harness按自己的观察范围停止QEMU，
这不是orderly shutdown、ordinary target、NORMAL、login/shell或完整M1验收。

后续新增 MM 独立完整输入 checker、kernel retained creator operation及其最终
production入口收口不属于该冻结Native17输入，不能继承这份预算或Guest验收。
当前新输入已另建 candidate-v3 原producer进行量测；Native18/MemoryControl6/
SystemMemory5/MM Entry v5仍未启用。`2.1y.3a`、F1/F2及M1继续开放。

原失败和薄日志保留于 `target/evidence/m1-20261013/`。已清理本轮完成且不再使用的
candidate-v1 Cargo target与早期ordinary-kernel target；工具缓存和实际producer/Guest
输入、ELF、raw及收据保留用于后续验收。
