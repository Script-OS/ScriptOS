# Block 数据面审计证据

对应[24项逐项报告](../../20261003-block-data-plane.md)，baseline `057bf1d2149ccce3d5472fa88470de348f430389`。本目录只保存审计事实与一个简化 compiler-lowering 观察，没有主线实现修复。

- `baseline.json`与`status-before.txt`在本轮报告/提案写入前保存29个输入的Git/工作树SHA及24个并行tracked路径；`additional-inputs.json`补7个静态输入，运行后与baseline比较，不能宣称runner运行前覆盖它们。
- `inventory.json`原样保留18个输入、27个primary及6个auxiliary测试声明。`selection-reconciliation.json`说明实际第8组多选中formal_runtime的1项helper；源fn位置与运行后baseline SHA单独绑定。声明不等于测试执行。
- `runs/`原样保留8组stable Cargo命令、明确RUSTC、`--locked --offline`、实际argv/env/UTC/RC、stdout/stderr与34个通过名字。27个主范围+7个跨层helper；0failed/ignored。block bin的1项仅测试CPU owned memory清payload，非整个bin runtime。
- `runs/post-run.json`记录发生在cleanup之前，当时cache仍存在；`runs/cleanup.json`随后记录926064KiB专属cache、删除RC0及absence。复核器检查两个不同时间点，不把post-run的存在误判为清理失败。
- `lowering/`是指针化的简化Rust Release/volatile序列，用stable rustc预编译`riscv64gc-unknown-none-elf` core编译到汇编，RC0。它绑定源码/命令/工具版本，显示`fence rw,w`且idx与MMIO store之间没有fence；不是生产源码精确抽取、ScriptOS自定义target、block ELF、guest或乱序故障复现，也不计入34项测试。
- `source-slices.json`与`source-slices/`按实际工作树编号保存23段。大部分与baseline源码一致；共享plan已有并行改动，保留其工作树SHA和实际行号。`external-references.json`只记原始官方URL与简短转述，不复制整页。
- `shared-index-scope.json`精确记录HEAD正文加本轮操作形成的README/plan候选；共享工作树保留其他聊天的改动。`validation/`保留OpenSpec严格校验；`manifest.json`绑定所有证据、报告及新提案。`verify-evidence.py`只读核对，不运行Cargo、guest或签名。

新增提案全部task保持未勾选。未改主线Rust/ABI/预算/规范/原task完成状态，未读测试私钥。C5 apply保持未开放。B20的post-I/O复核疑点还没有正式成功Reply/RawStore恢复可达性证据，不冒充已确认实现漏洞。
