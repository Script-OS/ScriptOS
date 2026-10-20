# BP3 普通节点 Ready reporter 候选

新增独立 ordinary Native Ready reporter：EntryContract ID `[0x79;16]`、无 argv/environment/provisioning、两个原始 ProcessSelf/Namespace 槽。进程通过原 Runtime `ControlClient::ReportNodeReady` 发出一次报告，只接受 Namespace owner 返回的 `Ok` 和非零 child epoch/sequence，然后常驻 `Yield`；其它返回进入原入口失败路径。它不自行命名节点、epoch 或 Ready 序号。普通 `scriptos-service-loader` 的入口注释同步现有 owner-provided workspace/budget 消费事实。

原离线包构建器改为显式 16-byte EntryContract ID 的按需 `build-native-service-package` example，保留相同 Native profile、签名 provenance 和双槽合同。用上一轮 loader 的精确 ELF、构建事实与测试签名密钥复验，新旧四份包文件逐字一致。Ready reporter 以独立 `[0x79;16]` notes 和现有 ordinary service linker 构建为 RV64 ELF，`llvm-readelf --notes` 确认 ABI/imports notes 与 ID；后续冻结 producer 将分别签出 loader 与 reporter 的候选包。

本片仅增加真实普通节点报告入口和离线包候选；机器 source/catalog、初始 Blueprint、原 PM Started 后的 Guest Ready 与 loader 观察均尚未执行，BP3/M1 保持开放。

提交 `5f376c1e` 上冻结完整 producer，使用已批准的测试密钥和 generation 6：27 个调用完成，源码输入前后相同，Native Stack/SP proof 通过。`/tmp/scriptos-m1-ready-candidate-20261020-output/completed.json` SHA-256 为 `c94adc355567069fa576d5ad66d3e5cdc382c613f53e00fb7dc1068876970382`；栈收据 SHA-256 为 `3a37ceba7bef5431f4d337f2bd983fad9e6fa5b560f0bc3bbb36d06224f476cc`；签名 raw SHA-256 为 `755a5ada8116fe5497f11bb9930cb3155ade7e4ec3f39bb3146a1ffcb4640c85`。两个候选包分别保留完整 manifest、ELF、EntryContract 与 512-byte detached provenance；loader manifest SHA-256 `28959a086b4dff0d857938e40ad1f0baa826048515299e39ea5061c99a237ecb`，ready reporter manifest SHA-256 `5ecb85fc0c3655e2125c15d411d73db783e8cd2f2397dcc3d282428af71c79e7`。该镜像仍选择旧 fixture，`initial_blueprint={}`、`runtime_admission=false`。
