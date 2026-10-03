# Device/IRQ/DMA 审计证据

对应[22项逐项报告](../../20261003-device-irq-dma.md)。baseline `6625cc724f587197aeebc5c8a54e7fbafb883ac5`；两个 change 均为 PROPOSED/未实施，不改变 C5 apply。

- `inventory.json`：初始18个物理输入/126个声明/9组候选；生成者没有执行 Cargo，声明不能作为通过结果。
- `inputs/pre-edit.json`：扩大后的39份 baseline Git blob/SHA256 与 observed working SHA；并行设计脏文件明确保留，规范比较采用保存的基线片段，不吞并其修改。
- `source-slices/`：带原物理行号及源 SHA 的合同、Native/Device/pin/HS、IRQ与回收、工具链、phase/task 片段。Git blob 可由 baseline 回读。
- `runs/`：三轮执行器与完整原始 argv/env/UTC/RC/stdout/stderr。01/02/07–09 是73项主线 host tests；03 只到 host 编译失败，04–06未发起。10-cross 工具链失败，11-cross-stable 使用相同 stable cargo/rustc 后 cross 通过，均不执行 HiveBase tests。
- `observation/`：既有 worktree HEAD `277731d4afc15872a4e798809cbfee8bfc568925`，本轮 initial/final test-only patch、SHA与三个前存 seams 的独立 diff。source 由 Git+patch 重建，不重复提交完整源码副本。原 Native host fixture 改名并追加第二 pin 本地 admission；不是 second HS bind/guest/普通用户证明。
- `runs/observation-01.*`：初次输出宏编译错误完整保留，root 只把 `println!` 改为模块已有 `std::println!`；`observation-02.*` 实际1 passed。诊断打断 libtest 单行 status，初版派生计数、raw 和 metadata correction 分开保留，没有为了 parser 修正重新执行测试。
- `inputs/scheduler-before-*` 与 `scheduler-scope-extension.json`：既有 proposal 的原输入与本轮 IRQ 段范围扩展，不改正文，不重新选择策略。前轮28项 scheduler tests 不计入本轮执行。
- `validation-original.json`：三个 OpenSpec strict 的原始工具结果。
- `diff-check.json`：完整 index 检查仅报告原始 patch、Cargo 输出和编号源片段的空白；保存完整回读输出，保留原 bytes。可编辑文档/JSON/脚本的限定 diff check 通过，不把 raw 格式诊断当作 OS 缺陷。
- `verify-evidence.py`：只读核对 manifest、Git 输入、原始测试名称/结果与声明、全部失败、观察范围、proposal 状态、主线源码/规范边界与清理结果；不跑 Cargo/QEMU，不修改文件。

两个 initially-absent owned caches 在日志归档后才清理，`cleanup.json` 保存测量及确切路径。不能清理其它 target、签名 fixture 或既有 worktree。

复核：在仓库根执行 `python3 openspec/changes/poc-to-target-cutover/reviews/evidence/device-irq-dma-20261003/verify-evidence.py`。离开本次基线的后续实现会使“工作文件仍等于输入”检查失效；原 Git blob、run 与 manifest 的完整性仍可独立检验。
