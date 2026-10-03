# Workspace/focus/membership 审计证据

对应[24条审计报告](../../20261003-workspace-focus-membership.md)，三个提案均 PROPOSED，15项实施任务未勾选。没有修改OS实现或开启正式create/focus/group。

- `baseline.json`与`raw-inputs.zip`：34项输入全文/SHA，含当前并行D137/D139设计；34项foreign tracked摘要。输入快照只供对账，不是第二份规范，也不代表本提交交付未提交的M1设计。
- `inventory.json`：Atlas定向导航、真实消费者、16个既有test的属性/fn行；空结果限定本地scope，实际引用以物理源码为准。
- `test-execution.json`：一次Cargo命令、同stable RUSTC/RUSTDOC、显式host target、UTC/RC、前后SHA、16个实际唯一通过名称。只证明两个shared codec targets，不证明membership/group admission。
- `observer.rs`、`observer-runner.py`、`observer-construction.json`、`commands.json`、`observations.json`：原workspace/allocator全文嵌入，14个原context常量声明；最终link及8个独立进程均RC0。外部lifecycle/GuestContext、MMU/hfence、frame accounting、console均为明确模型；不是actual HiveBase rlib、guest或硬件PTE/TLB。fixture不复制镜像，所有地址只作为模型整数，没有访问guest物理地址。
- `link-input.json`：最终shared rlib和observer binary SHA，构建产物已清理；仅库存在不构成其余形式化路径验收。
- `raw-execution.zip`与`raw-execution-members.json`：28个原件，含shared测试、首次E0425链接失败的原harness/runner/元数据，以及最终8次原stdout/stderr。首次漏常量失败是审计harness问题，0观察；修复后8条才计入最终结果，没有新增OS测试。
- `source-slices.json`：30段物理行/全文SHA/相关源码；完整输入仍以zip为准。
- `cleanup.json`：本轮owned Cargo缓存和observer binary共24017624 bytes已删除，不触碰其他缓存；原日志、源码、元数据保留。
- `publication.json`：三个导航插入块，Git候选仅为HEAD+这些块，排除并行改动；`validation/`为四条strict实际输出与RC。
- `manifest.json`：全部成员、三个提案及报告的SHA；`verify.py`只读对账，不构建、运行观察器、删除文件或修改索引。

运行 `python3 openspec/changes/poc-to-target-cutover/reviews/evidence/workspace-focus-membership-20261003/verify.py --current` 可核当前输入和foreign保留。后续正式apply可能使当前检查失效。不要执行publisher/runner来代替只读验证；重放需先按test-execution的完整argv/env生成已清理的shared rlib，并使用受控host模型，不能把历史stdout称作新的guest验证。
