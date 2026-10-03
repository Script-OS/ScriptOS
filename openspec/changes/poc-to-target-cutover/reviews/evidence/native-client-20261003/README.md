# Native 客户端审计证据

基线HEAD为`46ea957bc19e3cafce298184c706d005503763ea`。本目录服务于[26项逐项报告](../../20261003-native-client.md)与[PROPOSED修正](../../../../native-trap-rust-safety-boundary/proposal.md)，不是实施完成凭证。

- `baseline.json`/`frozen-inputs.zip`：执行前174个物理输入，含34个原dirty tracked文档。两条原host test命令各自前后SHA保存在原execution记录。
- `supplemental-inputs.*`：开发指南与D066/D110表两项在测试后捕获，明确不并入上述174项前置检查。
- `inventory.json`/`inventory-check.json`：23项物理来源、54个真实test声明及Root行号/SHA复核；Atlas局部空caller不代表全仓absence。
- `raw-execution.zip`：`host/`保留实际runner、两条命令metadata、原stdout/stderr和child summary；`observer/`保留三个编译命令的全部日志。两个测试binary合计54 unique pass（14 trap、1 StartupContext、39 shared），shared另178 filtered，不计为通过。
- `observer.rs`/`observer-execution.json`：原runtime-native库的host仅编译观察，两个函数都未执行，无ecall。首次rustup compiler metadata不匹配E0514为真实失败，后两条使用对应Homebrew compiler并RC0；编译结果不计入54项tests。
- `source-slices.json`/`root-summary.json`：19段编号物理源码与Root独立原日志/声明对照；第一次相对日志路径读取错误已记录，没有覆盖或重跑test命令。
- `language-sources.json`：两份Rust Reference的准确链接与限定用途，未归档完整网页或声称Rust别名模型已完全形式化。
- `publication.json`/`owned-documents.zip`：本次五份报告/提案原文、五项未实施tasks及两个准确导航插入。foreign正文不整体暂存。
- `independent-check.json`：Luna在导航插入前对编号、测试实名、未实施任务及174输入/34foreign作机械复核；当时待发布的三个evidence链接由最终Root链接检查补齐。
- `cleanup.json`：仅删除本轮新建Cargo cache与observer-artifacts；清理前读数分别16480/480KiB，不是峰值，不清其它agent缓存。
- `validation/`：当前OpenSpec strict及最终本地链接检查。原日志按字节保留，不修剪其EOF空行。

历史自包含核验：`python3 openspec/changes/poc-to-target-cutover/reviews/evidence/native-client-20261003/verify.py`。
另核当前源码/提案/foreign与缓存：同一命令追加`--current`。今后源码变化可能使当前模式失败，不改变冻结历史证据。

没有修改Rust、根Cargo.lock、ABI、权威正文、fixture、原task勾选或启动签名；没有guest、QEMU、RV64目标构建、实际copyout/UB或完整NATIVE-1及普通 `/app`/`/deps`运行证明。
