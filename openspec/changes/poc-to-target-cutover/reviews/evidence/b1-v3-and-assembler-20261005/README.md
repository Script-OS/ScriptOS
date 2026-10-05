# B1 v3 与 assembler：独立固定输入

当前审计基线 `a04064ac83bbd133b63e5ffa8da4f65131da306f`，默认测试的因果控制为其直接父
`a0e724def024af09b91ad54c173d6d84938f0018`。两版本的 89 shared 输入只差 `boot_policy.rs`；
当前 default rustc test 编译 RC1/E0599、default Cargo test RC101/E0599、default library 编译 RC0，父 default topology case 1/1，
当前 boot-handoff topology case 1/1。这是测试编译回归及现有值层验证，不是运行缺陷。

[归档](inputs-and-results.tar.gz)内有当前完整 636 项仓库构建输入的 `source.tar.gz`、两份
shared 清单及父 `boot_policy.rs` delta、固定权威/任务/owner 收据、生产路径 inventory、原
stdout/stderr 和 argv/cwd/env/exit/时间/hash。父版本只需在当前 shared 输入中覆盖该 delta；
当前 direct rustc 的 89 项输入与 Cargo source 的同路径输入相同。外部 Cargo 依赖按原 lock
离线解析；该档案不是 compiler/sysroot/registry 的 vendored 分发。

[manifest.json](manifest.json)记录成员和 nested source 的 mode/bytes/SHA；[独立 QA](report-qa.json)
核固定 Git、命令记录和新增直接链接。Luna producer inventory 的原调查基线为 53e，Entry 补审
基线为 a0e；本报告使用的实际 producer/assembler 文件已另核与 a040 Git blob 相同，不能把旧
M1 topology v2 描述当新 v3 实现证据。

旧 producer/Entry 是 C4 的既有行为；其不能直接满足 M1 的 9/4 grants 和 assembler→loader→Identity
顺序。实际变化归 B1 2.2/2.3、F1/F2/BP3，本次只新增原 B1 2.4 的 assertion gate 修复任务。
没有新 guest、签名、RV64/资源或登录/app-deps 结果；没有读取实际私钥。
