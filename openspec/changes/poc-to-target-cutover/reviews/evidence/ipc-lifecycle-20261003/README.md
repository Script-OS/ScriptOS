# IPC 生命周期审计证据

源码基线 `21247d932d5d9a0593e3f8080c51aebb207aef2f`。本轮53条exact host命令各运行并通过1项唯一测试；52项机制测试与1项MM op1 host fixture分开标注。其余19项声明未运行，没有新增测试、guest/QEMU或signer命令。

- `baseline.json`、`supplemental-inputs.json`：初始输入与补充周边代码的SHA/字节数；实现输入比对Git基线，工作文档为捕获上下文。
- `inventory.json`、`selection.json`：72项唯一声明和冻结的53项exact选择；重叠、source assertion与helper未运行条目分别记录。
- `commands.json`、`pre-run.json`、`post-run.json`：53次实际命令、binary/test/result行、RC、选择数与运行前后输入身份。所有锁定输入SHA与HEAD在运行期稳定。
- `runner.py`：本轮执行与记录脚本。它不属于OS实现，也没有加入产品测试集。
- `raw-host-logs.zip`、`raw-host-log-members.json`：106份stdout/stderr原始字节及每份SHA/字节数。读取压缩成员即可复验，不需要还原Cargo缓存。
- `cleanup.json`：专属Cargo缓存755,004KiB，清理RC0、路径不存在；只清理本轮拥有的路径。
- `source-slices.json`：31段物理源码，每行保留原文与一基行号；选段不构成整仓缺失证明。
- `documentation-context.json`：IPC过期状态段、operation语义及原tasks/plan的捕获SHA和行快照；并行原文件未修改，快照不另立规范权威。
- `proposal-before.json`：扩展前原Capability同步提案的三份已提交文档，用于检查同因范围扩展与实施task未勾选。
- `validation/`、`publication.json`、`manifest.json`：严格校验、链接/28行/53次运行/范围检查、最小索引插入与发布时输入、证据成员SHA。

generic Blocking/Send机制、FakeObjects支持的File/Directory和formal源码断言均不能代替实际VU执行。本轮只引用原C3/C4验收与D90报告，没有据host数量勾选长期IPC-1、AUTH-1、完整D70或C5/M1。
