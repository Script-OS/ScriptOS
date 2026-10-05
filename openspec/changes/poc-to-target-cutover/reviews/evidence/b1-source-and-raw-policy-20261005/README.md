# B1 source 与九 raw policy 独立复审收据（2026-10-05）

对应[17接点报告](../../20261005-b1-source-and-raw-policy-review.md)。本包保存已发布 parser、成功/失败 terminal 规格修订、host encoder 与 raw policy 的固定 checkpoint；后续 slot/control shared codec `6dad682f` 未纳入，继续另审。

- [manifest.json](manifest.json)：外层压缩包及每个原输入/结果成员的尺寸与 SHA-256。
- [inputs-and-results.tar.gz](inputs-and-results.tar.gz)：可移植固定输入、Git patch、test/spec/task 快照与实际日志。
- [report-qa.json](report-qa.json)：独立归档、Git、输出、OpenSpec 与本地链接 QA；QA 不替代运行测试。

压缩包 `host/workspace-verification/` 包含 f4 与 c4 两份完整 fixed workspace tar 及规范 JSON Git manifest，各 634 个输入（Cargo/所有 crates 跟踪输入与三个显式编译需要的 machines 文件）。shared 的 87 输入与 parser 提交 cd7 相同；c4 只改两份 shared 源，其他 632 输入、Cargo.lock 与机器输入相同。所有测试使用同一专属绝对 Cargo target，`--locked --offline`；feature/dependency tree、Rust/Cargo 版本、argv/cwd/env/RC/stdout/stderr 在旁。默认/feature 定向测试实际为12/13；此前 full shared 为256、encoder为2/136 filtered。列表、多个 assert 与实现代理日志不算新增独立执行。

`root-observation/` 保存四个已发布 commit patch、14份固定 docs/tasks、c4 的457 eligible源码对账和实际 default/details 两次 RC1，808/800 与624/610保持。`owner-attributed/` 下的既有日志只作实现代理证据转引。

初次 standalone locked RC101、派生 scratch lock 出现固定根锁之外版本而停止、一次冻结准备脚本错误、两次 packaging list 因缺外层 machines 输入而 RC101，均原样保存。补输入仅在 scratch，使用同一固定 Git bytes；未更新产品锁/源码。部分历史 TSV 使用字面量反斜杠 t，本包以规范 JSON 与逐字 Git/tar对账为准。原631范围tar与独立shared源的重复副本未再打包，完整634输入已包含相同 bytes；省略记录在 `source-copy-omissions.json`。

未运行完整正式门、cross/ELF、签名 raw、QEMU、同盘重启或登录/shell/app-deps。B1 2.2/2.3仍开放；测试通过只核机械 codec/policy，不证明生产两 VM 启动。
