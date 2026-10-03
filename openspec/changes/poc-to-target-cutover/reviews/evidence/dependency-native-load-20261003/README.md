# 依赖与 Native 装配审计证据

基线 `b855a8840a3a16889e3d8a00dafc90b0dd4d443a`，对应 [18 项逐项审计](../../20261003-dependency-native-load.md)。本轮没有新增实现缺陷或修正提案，没有修改生产/测试代码。

`runs/` 保留两条实际 Cargo 命令的 argv、cwd、UTC、CARGO_TARGET_DIR、RC、原 stdout/stderr 与 SHA。实际执行五个 binary：dependency_bindings 15、dependency_resources_services 75、native_code_closure_corpus 7、native_code_variants 1、shared dependency_forest 4；102 passed，0 failed/ignored/filtered，无零选。`actual-tests.json` 从 Cargo stderr 的 binary 顺序和 stdout 的实际 test blocks 独立核对，绑定 102 个 `(source, test name)` 与物理声明行。

runner 初版错误地从 stdout 查 Cargo Running 行，导致派生 metadata 没有 binary。原始日志未变，初版 JSON、原 runner 和 metadata-correction 保留。root 的声明映射首次把 argv 的 `--test` 位置当 package 值，生成不存在的 shared 路径而停止；更正记录在 `postprocessing-correction.json`。这些是证据后处理错误，没有新增 Cargo 执行、源码修改或测试失败。

`baseline-inputs.json` 绑定 35 个 Git 输入。`fixtures.json` 绑定五个测试源静态引用的 69 个已提交 fixture；测试中合成的 metadata、golden wire 和签名由原源码定义，不能当重新构建的实际服务或运行证据。provider1/provider2 是同 PackageId 的 1.0.0/1.0.1 替代选择；双 import corpus 的 p variants/重复节点则同为 1.0.0。两者都没有执行普通进程的多版本调用。

`inventory.json` 的 27 个声明仅属于较窄盘点，不计为测试执行数。`consumer-scope.*` 保存限定目录/文件的物理查询，不证明全仓没有其他消费者。`task-scope-snapshots.json` 保留工作树当前 4.1/4.2、phase 边界及已有 C5 Native launch/VFS 任务片段；它们是审计输入，不是 apply 授权，并行原文件未纳入本轮提交。

测试验证 host 内容检查、精确绑定、拓扑和 placement；没有签名镜像、真实 MM layout/seal、普通 StartCommit、运行期 mount、shell、QEMU 或硬件权限验收。`cleanup.json` 记录初始不存在的独占 target 实测 567416 KiB，已按确切路径移除，原日志保留。

`manifest.json` 绑定完整证据文件集。只读核验不运行 Cargo、不写文件：

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/dependency-native-load-20261003/verify-evidence.py
```
