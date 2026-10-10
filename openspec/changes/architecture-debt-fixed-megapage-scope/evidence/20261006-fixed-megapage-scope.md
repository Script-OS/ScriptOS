# 固定用户大页观测的限定分类修复（2026-10-06）

## 原职责与修改

依据 P0-C 和 [C7 §15.6](../../poc-to-target-cutover/milestones/closed-world-cutover.md#156-c7-符号模块级删除清单2026-08-23-固化稳定标识行级明细由-debt-scan-动态生成)，本类别观测固定用户映射；HiveBase 内部 2MiB G-stage extent 保留。独立审计的[原三项回归](../../poc-to-target-cutover/reviews/20261006-debt-regression-delta-review.md)及旧正式日志不改写为通过。

产品修改只在原 checker 的分类入口加入 `fixed_megapage`，复用严格的 `path:line:source` 拆分和错误传播，限定两个 path 与完整行文本全等：

- `crates/hivebase/src/platform.rs` 的 `const HALF: u64 = 0x20_0000;`：用于 enabled RAM union/reservation 的宿主 DTB 测试，不安装用户映射。
- `crates/packaging/tests/native_deployment_realms.rs` 的 `.place(&[0x20_0000, 0x40_0000][..plan.members().len()])`：对实际 signed ELF 的 checked Native plan 提供宿主 bases。原 `place` 检查完整 member 数量、溢出、真实 segment alignment 和重叠，不安装 MM、随机化、seal 或发布进程。

排除不依赖行号。完整 source 必须全等；旁边或同一行混入真实旧消费者仍命中。原 pattern、baseline、产品 fixture 字节和其它类别保持。未增加 parser、配置、registry 或债务账本。checker SHA256 `9dbad2e5df89c0be13497b32ad81252a914f627acca906ec2f1d9645a6fd3579`；baseline SHA256 `1aab9ca4d69e77699e1591eb212fec333e38aca3dbec49f3bd82842dd89a4fb9` 与父代全等。

## 完整输入实际复跑

初始固定 `4315d58e93d3f905838c5f6a80cfdf3a6abe5e35` 的 156 个 eligible 文件；当前固定 `60dcd3c52b59f6dfea8cbaaff6289cf97d9b0810` 的 463 个 eligible 文件。按 checker 原 rg glob 取得完整集合，全部长度/SHA 与对应 Git blob 逐字核对，运行前后输入全等。当前 working tree 的 eligible 内容亦与当前固定输入全等。

两侧都使用同一最终 checker 和同一当前 baseline。初始原 baseline 的 PID 上限为819；应用的当前 baseline 为800，其余相同。此覆盖只发生在临时导出中，仓库 baseline 未改。对照也在两侧使用同一父代 checker 和同一当前 baseline，不拿初始旧 checker 的不同错误处理与分类混比。

| 完整 corpus | 父代 checker fixed 计数 | 最终 checker fixed 计数 | 最终 default / details / expect-zero RC |
|---|---:|---:|---|
| 初始4315 | 236/236 | 236/236 | 0 / 0 / 1 |
| 当前60 | 237/236 | 235/236 | 1 / 1 / 1 |

完整 details multiset 只从当前去除上述两条，初始无排除；其它11类别均与父代结果全等。当前 PID/Message `808/800` 和 raw HPA/GPA `624/610` 仍是实际 REGRESSION；当前 working-tree default 亦返回 RC1。235是本轮真实执行结果，不能称为债务清零或完整正式门通过。

所有12次完整对照及当前 default 的 argv/cwd、输出、RC、固定输入和工具身份见归档 `full-corpus.json` 与对应 stdout/stderr。原 F1 与 D90 正式日志的 `237/236` 继续保留为各自当时的执行事实；本轮未重跑 Cargo/formal producer/QEMU、签名 raw、guest 或 kernel root 回读，不代签其它 OpenSpec。

## 有界宿主对照

Luna 执行 `python3 /tmp/scriptos-fixed-megapage-evidence-20261006/host_cases.py`，最终 suite RC0，14个子案例均通过预期断言：合法反例与同文件 MEGAPAGE/map_block、其它文件裸数值/unmap_block 保持可见；default/details RC0，expect-zero RC1；无匹配 RC0；空白近似及两条排除行同排追加 map_block/MEGAPAGE 均 RC1；rg 空输出/partial 错误、awk 分类失败、wc 失败、非法数字、fixed 类坏记录均 RC2。

这些临时文本语料只验证 scanner 行为，不是新 Rust 工件或运行授权。三个早期 suite 错误（表格空白断言、shim目录未创建、近似语料意外丢掉邻行真例）及改正原因保存在 `failed-attempts.txt`，未用修改产品规则弥补。初版 malformed shim 的第12次扫描实际属于raw类，只证明raw坏记录拒绝；原 JSON 已冻结，最终改为第4次并断言 `category=fixed_megapage`。职责摘录初次 Git 使用大写PLAN路径失败，实际受跟踪路径为小写plan；失败记录及正确Git字节证明均保留。

最终 `host_cases.json` SHA256 `c484295bd4bd0a75378bab95ec4b38f05b62a65c2a3decb9ebc23351b08a629d`，脚本 SHA256 `4e535a36ad3b8c9ddc4ccccc9750ce51f311711e8df66d7e831df76c13308657`。首轮 suite 的 JSON SHA256 `601b34ef807fa94d48c752b0c832cc4835379e3ca78956406cfdc79fc05cdd1b`，其解释边界保持。

## 交付与磁盘

本项及 umbrella OpenSpec strict、sh语法、限定diff、Markdown文件引用检查均RC0。只完成本项四个任务；PID/raw真实旧消费者沿原 C5/C6/C7 退役项目处理。

[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/architecture-debt-fixed-megapage-scope/evidence/20261006-fixed-megapage-scope.tar.xz)包含初始/当前全部 eligible 输入、两代规则、原始及应用baseline、职责依据、宿主真反例及失败控制、完整运行收据与逐成员manifest。归档2706696字节，SHA256 `baa754ad0f761d54ade2ef8f6b66b1f73734ef754113b58c8aacbf88b310fea6`；802个文件成员、801项清单，全部长度/SHA逐项实际读回一致。

本轮未运行 Cargo。临时完整导出及 host 语料在推送、固定Git/归档逐字核验后清理；保留仓库证据包和小型最终收据，不触及共享 target。
