# D121 平台清单审计证据

冻结基线 a70f509c，原测试输入79个；observer另加context.rs至80；最后解释formal trap的只读boot_kernel.rs使最终输入81。原zip分别保留，不替换测试时快照。

18项平台内建与3项shared digest tests实际通过；real QEMU DTB环境已设置，不是optional空返。三个Cargo命令、QEMU export、23个observer命令的实际argv/RC/输出保全于JSON及raw-execution.zip；20个fixture bytes均保全。22条观察是错误现状/正反对照，不是22个新增回归tests。

observer链接未修改platform.rs的实际host rlib；FrameLedger用原文件path编译。frames::init输入projection含原五项legacy reservations，但没有执行runtime POOL发布、guest、真实MMIO、CSR/PTE或device grant。相邻RAM纯ledger对照不含legacy reservations，不能证明4MiB是可启动profile。QEMU仅dumpdtb退出，没有OS镜像或签名链。

report-check保留发布中间态：当时manifest尚未生成，记录的唯一缺口由本目录现存manifest补齐；最终verify检查所有文档链接，不覆盖原核对记录。4提案PROPOSED、20tasks未实施。独占Cargo cache与observer binary已清理，原源/日志/DTB留存。

运行 `python3 verify.py` 只对账证据；`--current` 另核当前输入/foreign编辑（剥离本轮own索引块）与清理。它不执行新测试、build、guest或修复。

首次证据verify因初步census给错三个shared测试名称而RC1；原inventory、原verifier与实际错误记录保全，census-correction从未改变的物理源码提取正确声明。最终verify同时核对物理声明与真实pass名称，不以修正清单代替测试。
