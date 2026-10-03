# D90 completion 与终态观察证据

基线 `17a5a4a02e9209c02ebb65ec742b8e45f49bd985`，对应 [14 项审计](../../20261003-d90-completion.md)和 [限定提案](../../../../start-permit-terminal-observation-lifetime/proposal.md)。

`runs/`保留01–11全部命令 metadata、原 stdout/stderr；stderr仅无损 gzip。01–09各exact选中并通过1项既有host test。10因新增测试的枚举名和引用可变性错误编译失败，stdout为空。11只修正这两处测试代码，运行1项错误现状观察：typed PublishedD90 completion、6页fixture scrub完成，原StartPermit在ACK前后均不能Close，raw观察仍在表中。该观察不是修正验收。

观察复用已受 pinned 保护的工作树。两版新增 cfg(test) 补丁及最终源码已保全；旧 bulk/MM test-only 改动仍在该工作树，11全部过滤。Git 基线输入、继承补丁及工作树 pre/post SHA区分 production 源码和测试新增部分。source HandleTable、publication 和 backing/scrub receipt使用host fixture；没有真实普通PM、Native trap、BootGenerationLedger、硬件清零或QEMU用户交互。

18个声明的只读inventory不计为18次执行；ACK/slot fixtures含private completion/tombstone seed，与本轮调用原typed freeze/D130/final-release的观察分开。`existing-c5-scope.json`保存并行工作树中已有Native launch和shell任务快照，仅用于划分既有支持缺口，未把它们并入本轮实施或提交。

`cleanup.json`记录两个owned Cargo target的确切路径和清理结果。`manifest.json`绑定完整文件集；只读核验不运行Cargo、不写文件：

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/d90-completion-20261003/verify-evidence.py
```
