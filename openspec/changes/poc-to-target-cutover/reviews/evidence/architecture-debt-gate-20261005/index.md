# Architecture debt gate evidence — 2026-10-05

[24项报告](../../20261005-architecture-debt-gate.md)确认两个独立P2，各4项PROPOSED未实施；接受7d2a80cc/18f27e7c的限定文档原6/6，保留runtime和真实运行未覆盖范围。

| Bundle前缀 | 可读回内容与边界 |
|---|---|
| controls | 原checker/baseline/formal verifier三份冻结源；七次私有PATH shim执行、每次12类argv与原输出；一次真实rg权限错误。最初两次未单独保全stderr原因，后两次只补诊断trace，所有原收据保留；不是生产扫描出现读取错误的证明。 |
| live | 两次Root真实worktree原门：7d2a80cc default、18f27e7c details，均RC1。847/819及626/610超限继续成立。 |
| census | 9c89f1c0当前453份eligible源（20096478 bytes）与4315d58e历史156份（2392140 bytes）；完整SHA库存及原checker default/details四次输出。当前12类与live完全相等；历史RC0/0、当前RC1/1。multiset以path+行文字比较，不以行号或净数代替语义审阅。临时执行副本已清理。 |
| doc-repair-receipts | anonymous/Block effect两个精确提交diff、目标正文和change文档；两个3/3原完成状态与提交内链接核验，纯文档，无Root新Rust/guest验收。 |
| spec-inputs | HEAD字节的cutover/实施纪律与原profile项目；两个Root新提案的精确PROPOSED快照。foreign工作字节是否相同另标，不纳入产品提交。 |
| checks/checks-initial | 六项目strict最终RC0。首轮两个新change缺skip_specs元数据RC1；补齐.openspec.yaml后只重验这两项，四项原RC0沿用。保留首轮及最终argv/RC/原stdout/stderr，不把验证器错误当runtime缺陷。 |
| cache-cleanup | 不活跃Cargo缓存清理前后清单、28份保留ELF SHA、完整C4归档SHA及清理脚本。移除的是24个缓存目录约4.0GiB逻辑大小，C4 frozen/raw/签名材料与最终ELF未动；卷即时余量24GiB。 |

[bundle.zip](bundle.zip)由[manifest](manifest.json)逐成员绑定；[scope](scope.json)区分命令类别、输入时点和未运行项目。执行`python3 verify.py`只验证字节及已记录观察；`--current`额外验证本报告、新提案及Root导航，不要求共享工作树干净，不运行任何测试/扫描/guest。

归档读回后已清理22641255-byte自有源码/fixture复制目录；完整609份输入继续由bundle保存。删除仅限本轮专属复制，原工作树及两个新提案未动，清理后归档再次验证通过。

七次shim、一次真实权限错误、两次worktree门和四次冻结门共14次宿主shell/ripgrep执行；六项目strict实际首轮6次加纠正后2次。没有Cargo测试、RV64构建、密钥读取/签名或QEMU。本轮发现只改变审计/OpenSpec权威状态；原checker、baseline及OS runtime未修改，登录/shell/普通app-deps没有完成证据。
