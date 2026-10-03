# Boot trust 审计证据

输入基线：`2706a0d70cdd232656a2a61047bf7146b5dcbdc8`。

- `runs/`：54份原始文件的逐字节副本。13条既有host命令、41个唯一 `(package,name)` passed、0失败/ignored；HiveBase候选声明未执行。
- `test-summary.json`：按原stdout重建的执行结果及源声明；`inventory.md`为静态导航，不能代签执行。
- `baseline-refs.json`：Git基线文件的blob/长度/SHA；`baseline-slices.json`与`baseline/`保全六段规范/task原字节。`external-source.json`另绑定锁定dalek源码的strict拒绝片段，只是静态事实。
- `corpus/`：限定语料库存初版、更正版及更正来源。早期magic变异和post-repair实际signature-bit证据分开；不是本轮测试失败，也没重新执行guest。
- `delivery/`：OpenSpec strict、链接/条目/限定diff与raw EOF诊断记录；不改原始日志以消除whitespace。
- `manifest.json`：冻结本目录完整文件集合、长度/SHA；`verify-evidence.py`只读核验它、Git基线及实际测试结果，可从任意cwd运行。

专属Cargo target初始不存在，清理前1087044 KiB，已删除。未访问外部私钥，未产ELF或签名raw镜像、运行QEMU或修改实现/权威正文。shared crypto unit fixtures在内存使用既有测试seed签名，不属于外部私钥/正式签名链操作；raw元数据的笼统“no signing operation”由`evidence-boundaries.json`澄清。source/receipt机制和host fixture不代表硬件DMA/flush、完整BOOT-1或普通 `/app`/`/deps` 执行。新增测试提案为PROPOSED，C4出口证据保留，C5 apply未开。
