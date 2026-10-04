# C1 host 核心独立复审证据

报告：[C1 ByteChannel 部分机制复审](../../20261005-c1-byte-channel-review.md)。此处只证明冻结源上的 host 机制，不签署生产 stream 接线或 guest。

- [result.json](result.json)：十四次执行、十三个唯一身份；四个独立 WaitCore 组合、修正 close fixture 后的一次复跑、最终核心九项。
- [freeze-final.json](freeze-final.json)：Git50944 的 570 条依赖与四个 C1 overlay，共 572 条；四源匹配实施方声明。
- [source-initial-drift.json](source-initial-drift.json)：初次捕获遭遇 peer 修改后保留的旧源，只用于精确哈希的反例，不作为最终候选。
- [source-final-test.json](source-final-test.json)：最终九项原模块测试的命令、exit、工具链及输入前后检查。
- [validation.json](validation.json)：C1 和 umbrella 的 strict 校验、diff check 均 RC0，属于工作树校验。
- [capture-history.json](capture-history.json)：初次漂移、重复执行受目录 guard 拒绝，以及最终成功捕获的区别。
- [doc-closure.json](doc-closure.json)：32 条未提交 Markdown 链接依赖的交付范围清单，未代表内容验收。
- [cleanup.json](cleanup.json)：归档回读后删除两个自有冻结源及独占 Cargo target，释放 214,005,187 逻辑字节；清理前后 verifier 均 RC0。
- [independent-qa.json](independent-qa.json)：独立核对成员、源、测试身份、四个当前输入、十三项报告及部分任务边界通过。原 checker 一次措辞断言错误及修正输出保留于 [independent-qa.tar.gz](independent-qa.tar.gz)，清单见 [independent-qa-archive.json](independent-qa-archive.json)。

[inputs-and-host-evidence.tar.gz](inputs-and-host-evidence.tar.gz) 含两轮完整源、独立 harness 两版、原始输出、逐路径哈希和规格/状态引用。1195 个成员，7,755,736 字节；SHA256 `17c2f9e1cd218ed4fae08f508e88a740b5485dc9e472cb8150bd02e361cbcfc8`。成员清单见 [manifest.json](manifest.json)。

运行 `python3 verify.py` 可无解包核对归档和两轮输入，再从原 stdout 校验测试数量。归档内命令保留原绝对路径；重跑时需将 harness 的 path dependencies 和 CARGO_TARGET_DIR 指向解包位置。未尝试重跑 RV64、签名或 QEMU。
