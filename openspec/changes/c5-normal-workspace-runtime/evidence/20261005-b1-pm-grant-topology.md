# B1 局部 PM 授权表与本地根数对账

状态：B1 2.2 的 host producer 防线，**不是**真实 M1 PM 工件或启动消费完成证据。

`encode_approved_m1_boot_source` 在编码签名源前已核对每个 local bundle 的根对象、批准摘要与原 kernel ELF。本片在相同对账入口补上 PM 的本地授权形状：对于已批准的四根 normal 或九根 SYSTEM bundle，PM 初始表必须有 `root_count + 1` 项；slot 0 为 `ProcessSelf`，slot `1..root_count-1` 分别是指向同序本地 root 的 `RootStartPermit`，slot `root_count` 为 `BootMonotonicClock`。原有逐项核对继续要求 source kind 与机器 publication 类型相符。错误表在 source 编码前返回 `ApprovalMismatch`，不让 C3/C4 的固定授权窗口被重新批准摘要后混入 M1。

测试 fixture 已改成与此形状相符的独立四根/九根表，而非无 PM grant 的占位根。负向测试将七根 PM 表的 digest、机器 handle 数和 publication 一起重批准到四根 bundle，仍被拒绝；另一个测试将 permit 指向别的本地 root，并重批准 digest，仍被拒绝。

验证（仓库 `main`，2026-10-05）：

- `CARGO_TARGET_DIR=/tmp/scriptos-m1-pm-guard-target cargo test -p packaging --lib m1_boot_source`：13 passed，0 failed。
- `CARGO_TARGET_DIR=/tmp/scriptos-m1-pm-guard-target cargo test -p packaging --lib`：143 passed，0 failed，7 ignored（需外部 formal ELF 的既有测试）。
- `rustfmt --edition 2021 crates/packaging/src/m1_boot_source.rs`；`git diff --check`：通过。

当前 `scriptos-pm` ELF 仍只消费 C3 七根或 C4 十一根固定表；尚无与四根/九根匹配的编译输入、初始 grants producer、真实双 kernel manifest、HiveBase/SoS 消费或 guest 证据。因此 B1 2.2/2.3 与 B2 保持开放。PM/MM 编译输入须来自同一机器 provisioning source 的早期角色/授权投影，不能反向依赖包含其自身 ELF/PackageRevision 的后期完整 profile。
