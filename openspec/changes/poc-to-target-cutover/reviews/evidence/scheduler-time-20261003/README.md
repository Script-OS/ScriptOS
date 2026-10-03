# Scheduler / time 审计证据

对应 [18 项逐项报告](../../20261003-scheduler-time.md)，源码基线 `b988f96ff0f27ccdd16380100b55623c77000d56`。

`runs/` 保存 28 条实际命令的 argv、环境、UTC、RC、stdout/stderr，以及 runner 与前后源码 SHA。每条 exact 命令实际选中并通过 1 项：28 passed、0 failed、0 ignored，无零选。stderr 仅作无损 gzip；`original-copy-map.json` 记录保存字节和解压原字节 SHA，不改原输出。`postprocessing-correction.json` 记录归档时不存在文件路径的错误与修正，不属于测试失败。

`actual-tests.json` 按实际执行名称及物理声明区分 21 项 host 状态 fixture、2 项纯 helper、5 项源码/汇编字符串断言。`inventory.json` 是此前 17 项未执行声明盘点；`selection.json` 才是本轮 28 项选定集合。命令使用 `formal-c3,c4-memory-import` 与 host `RUST_MIN_STACK=67108864`；不证明 guest 栈深度、CSR、WFI、SBI TIME、SMP、普通进程或新 QEMU 行为。

`baseline-inputs.json` 绑定 20 份 Git 输入；`existing-policy-choice.json` 保留原 plan §389 用户选定规则，`task-scope-snapshots.json` 是并行设计工作树的四份任务范围快照，不能作为 apply 授权。`shared-index-scope.json` 只列本轮写入共享索引的新增内容；并行 M1 修改不纳入本轮提交。

`validation/` 保留三项 OpenSpec 严格校验的命令与原输出。`cleanup.json` 记录本轮独占 Cargo target 清理前 772160 KiB，原日志保留。`manifest.json` 覆盖本目录全部文件（自身除外）并绑定报告及提案；只读复核不运行 Cargo、不修改仓库：

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/scheduler-time-20261003/verify-evidence.py
```

本轮未确认新的调度实现缺陷。readiness-preemption 的正文合同已独立 PROPOSED；栈预算副本补入既有提案，修正任务仍未实施。
