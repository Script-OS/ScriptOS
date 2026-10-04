# 2026-10-05 block ordering / 合同修复审计证据

[28项报告](../../20261005-block-ordering-and-contract-receipts.md)以四个合同修复原16/16任务与block原5/5任务为接点。最初输入冻结于c4779601，发布时收取2ecd60b6；冻结草稿与提交源SHA相同。Root仅做静态复核、六个项目OpenSpec strict及只读归档检查，没有运行Rust测试、RV64构建、签名或guest。

| Bundle前缀 | 内容及证据类别 |
|---|---|
| document-receipts | 四项修复的精确提交diff、proposal/design/task/evidence、引用核对和Luna清单；4/6/3/3项已勾属于各自原提交。 |
| document-source-facts | 17份shared/kernel/service/build-script和原C4 acceptance输入；before/after稳定、全部匹配c4779601 Git blob。只是字节冻结，旧acceptance不是本轮guest。 |
| block-adapter-ordering | 11份adapter/core/HS/spec/profile输入、草稿diff及引用身份。冻结时5项未勾，完整源已为io,i；不伪造早期o,i完整快照。公共规范仅保留引用URL/抓取身份，不分发整页。 |
| block-committed-receipt | 2ecd60b6六路径原提交、diff、188行反汇编与101行设备trace摘录。源匹配草稿，后来5项已勾；完整ELF、31,115行trace和raw已由实施方清理，仅有原身份和统计，Root未重新hash或重算它们。 |
| uart-marker-inventory | 11份checker/writer与旧文字收据，逐字节syscall/SBI链和被检查的锁范围；没有新guest或完整旧UART日志恢复。 |
| design-inputs | C5 terminal/C6实施方案和cutover milestone当时工作字节；包含未提交并行设计，单独标记是否匹配HEAD，不授实施完成。 |
| checks | 六个项目最新strict的argv、真实RC、stdout/stderr；全部RC0，不是runtime验收。 |

[manifest](manifest.json)记录98个成员的字节数/SHA及bundle身份；[scope](scope.json)区分初始冻结与后来实施收据。[bundle.zip](bundle.zip)可独立提取。执行 `python3 verify.py` 验证归档字节与两个任务状态时点；`--current`另检查本报告和Root导航片段存在且未变，不要求整个共享工作树干净，也不重新执行测试。

实施收据中的216项host、签名raw语义1项、设备读写/reset属于实施方运行。Flush为限定推断；完整门仍因既有两项架构债务RC1，150秒QEMU外部TERM的RC0不是自然guest完成，无十一根Ready/SRST。UART问题留在现有旧断言迁移，普通登录、shell和/app/deps没有由此签收。

本轮未生成Cargo target或guest磁盘。只保留约1.2MB归档及小型审计工作文件，不清理其他agent的主target。仅提交本报告、证据和README/plan §2指定导航，不提交并行架构正文或产品修复。
