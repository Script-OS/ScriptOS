# Pending Yield 消费侧测试模型补充

仅修改原bootstrap heap、真实MM journal回归和Package catalog heap的测试执行器，识别canonical CurrentExecution Yield；production客户端保持ca27efa2同一源码。

原Host-v4自然失败：Shared639通过，services原lib383通过/3失败且RC101，Runtime58通过；三个执行器拒绝新的合法Yield。原输入、stdout/stderr和29个实际Running二进制保持，1071 compiler文件447,083,050 B已在E完整保留并清理独占target。该轮没有Guest接受含义。

补充后fresh Host-v5全部通过：Shared639、services420、Runtime58，共1117/0/0、46 suites、44原Running bin，共89,751,704 B。原夜间工具链RV64 services lib/C4-memory、M1 boot、package-verification check RC0，10.8036962秒；全程Source646稳定。原完整1371 compiler585,640,319 B逐文件保留复核后仅清理独占target。

测试原64次预算保持：Reserve Pending Take在4+6n，最后一次Take仍为64，11 Starts/10 Yields，没有terminal额外Close。真实MM journal的260次Commit/Decommit与lost terminal控制继续通过，Yield必须在Reply custody关闭后；Package replay保持原request ID，并观察恰好一次Yield。

原输入、命令、Cargo JSON、完整stdout/stderr、原Running binaries、fresh完整compiler及failed完整compiler复制映射见[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/native-memory-pending-yield/evidence/consumer-fixtures/manifest.json)。2142归档成员经全成员SHA/bytes/mode及gzip CRC/EOF读回，共6部分221,565,238 B，manifest SHA256 `f4acf741130accfd7562f64eb6f7243c83dcbf06ea047cece8ec33cac5f583a6`。failed compiler payload完整保留在manifest标识的E路径；该payload本次没有重复归档。

Source646含未提交C5 2.1h上下文；补充commit只接受这三个测试模型，不能代签实际首次启动/同盘重启、NoChange或M1。新Native58仍需实际构建与原Guest验收。
