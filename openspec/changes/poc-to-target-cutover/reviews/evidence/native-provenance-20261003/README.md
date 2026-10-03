# Native notes/profile/provenance 审计证据

对应[逐项报告](../../20261003-native-provenance.md)，基线 `7e3f797e77971d7076acbf99c3e68c3fe32bcf4c`。137项测试输入保存在 `frozen-inputs.zip`，包括原source、49个实际测试声明涉及的文件、54个fixture文件、接口/任务/先前审计和根Cargo.lock。`baseline.json`保存SHA与34项并行tracked修改。

`raw-execution.zip`保存实际最小workspace manifests/lock、原source路径、完整runner及逐命令日志。77条命令中14条早期失败均保留；33项唯一原测试通过，按函数名和原文件声明去重，不把重复、零匹配、零测试或编译失败计为通过。属性5项在原core模块树中运行，三组集成文件14项通过原core reexports执行；shared显式开启原machine-generation/raw-store-format/package-format，6组过滤共14项。38个非harness依赖tuple均属于根锁。

离线metadata缺未使用的可选curve-derive；临时harness先有path/模块隐私配置错误；workspace默认feature选择又出现5项notes与其余零匹配。原生产文件、可见性、feature声明和fixture未改，没有联网下载。修正后的命令均成功。每条runner命令前后检查137 inputs和34 foreign tracked的169个不同路径；最终摘要与本轮root独立提取见 `root-summary.json`，原始输出仍在zip。

`inventory.json`为更正后的只读盘点；`inventory-correction.json`说明初稿将packaging reexports误写成不存在wrapper文件，以及完整初稿JSON未单独归档的范围。`source-slices.json`保存29段原文。`publication.json`记录两处导航的精确插入和HEAD候选哈希；`validation/`保存两项OpenSpec strict实际结果；`cleanup.json`记录仅删除本次初始不存在的Cargo target，释放138432KiB。

`owned-documents.zip`保存本轮报告与扩充后的proposal/design/tasks全文，供历史检查使用。后续源码或文档有意变更时，仍可核验这里封存的原始状态与对应测试日志。

执行只读核验：`python3 openspec/changes/poc-to-target-cutover/reviews/evidence/native-provenance-20261003/verify.py --current`。不加参数只核对历史封存内容；`--current`额外检查当前source、提案及并行修改保留。后续有意变更相关文档会使当前检查失效，历史封存仍可独立核对。

复验材料绑定原机器路径与被冻结的137项输入。重跑应先在隔离checkout恢复这些输入，调整harness/runner的本地source路径并使用原lock；不能在当前共享树回退并行修改来满足历史基线。此目录没有QEMU/cross、重新构建corpus、当前publication或普通应用执行证明。
