# B1 M1 Entropy WaitMany 与剩余索引消费

## 固定输入与范围

本项 `2.3.2.5` 的 parent 为 `bf42ad961922f6a6a1c9ca7128fefd9bbb06e44e`，外部 origin/main 已回读同一 commit。上一 Device 子项已独立固定归档与实际控制验收 `2432 checks / 0 fail`；其原收据产生于 push 前、保留历史 remote=false，另附 `root-fixed-remote-publication.json` 精确外部回读，不改写历史控制。

原 `validate_formal_entropy_wait_many_specs` 只凭 caller index6，纯 specs fixture 没有消费 retained source；NORMAL 中不存在的 index6 无法由该 helper 拒绝。原 native WaitMany 先核 current root/StartFact/receipt，NORMAL 只有四根，随后还有 actual client/provider 与 route 门；此反例不证明 native 调用越权。

现在沿同一 ledger 给原 helper 增加首参，四个原 caller 全部接线；native preflight/commit 的 Many caller 均核实际 role7，Random endpoint 两处复验使用实际 caller index。原 spec 顺序/flags/interest/expected/user key、Buffer 读取/同表/revocation/grant、Invocation provenance/provider Ready、Endpoint、WaitCore、budget 与 receipt 门保留。未新增持久身份或 owner。固定 parent 的其他生产 prefix 以及 36 个 struct/enum 块均保持；仅三原生产函数有这七项具名接线变化。

## 剩余索引的限定清点

固定批准表为 SYSTEM `[1,2,3,4,5,6,7,8,11]`、NORMAL `[1,2,3,11]`。SYSTEM 的 role2/4/5/7 固定 local1/3/4/6；NORMAL 只有 MM role2 的 local1，没有 Block/RNG/Entropy。合法 single 源保留原 C3/C4 canonical roster。getter 先核 retained source/inventory 与 blueprint 批准 roles，Err 不能视作 Ok(None)。canonical array 位置在本项只读取角色常量。

原 Start/Invocation 的 index 分支前已有同源 actual client/provider 门，C4 actual provider 在这些 codec 前派发。Receive RNG descriptor 在同源 client/provenance/rights 之后重复核 wire shape；Reply parser 先由 actual-provider trap 约束，caller/provenance 在解析后的原路径再次核验。index 只在上述门和固定批准映射共同成立时解释 codec。新增有限值层控制枚举三种合法来源的 caller/provider 组合；SYSTEM Raw5→Block3 的四操作和 Entropy6→RNG4 的 FillBatch 分别由原 Start/Invocation/Received shape 消费，拒绝错 revision 与 NORMAL/missing source。

Luna 对固定 bf42 三份源码做文字清点：60 个 C3 具名 index 条件、28 个函数。v2 的 119 是屏蔽注释/字符串后的同名引用数，旧文将其误称实际直接调用；后续 v3 按 callee/receiver 排除 `ProductionLifeAuthority.enter_formal_first_vu`，得到 118 个直接调用，shared6/native55/test57，未解析引用0。C4 外置测试的父 cfg(test) 已纳入；v1 曾误把这些 caller 当生产、并把 formal_runtime:14684 `.find` 字符串计作调用。历史报告和本归档保留，不作为最终调用计数；更正字段、alias/numeric 补表及全函数复核见[有限覆盖对账](20261007-b1-m1-local-consumer-coverage.md)。固定三输入 SHA 逐字节回核，无 foreign code drift。文字清点不推断授权、安全或 native 执行。

PM/MM/Audit bootstrap、permit、health/Ready 的固定 index 属于 Foundation 阶段路由。FirstVU 与当前 MM pre-Ready 已处于 ledger Active，须消费各自原阶段的完整 StartFact/receipt 门；真正 pre-Active 的 Audit materializer 则消费已批准 blueprint 和实际 draft/publication facts。同代 seed terminal/Wait/Close/D90、真实 source/producer/resource/guest 继续各自原子项。

## 因果对照与实际控制

只恢复 fixed bf42 specs helper，唯一桥接为未使用的 ledger 首参，使当前 callers 编译；其他最终源码及测试不变。执行 `entropy_wait_many` 得 2 passed / 1 failed / RC101：原 single 与新 SYSTEM 正例通过，新 NORMAL 不存在 index6 的负例失败。无编译错误。恢复 helper 后逐字节回到最终 runtime。新测试初稿的名字和一项恒真断言由 Root 在所有控制前调整，初稿与 adapter 说明、最终插入区分开保存，不将初稿当最终字节。

| 最终控制 | 结果 | 证明范围 |
| --- | --- | --- |
| stable 1.98.1 formal-m1 lib 串行全 suite | 1175 passed / 0 failed / 4 ignored | host suite |
| stable 默认 lib 串行全 suite | 1060 passed / 0 failed / 4 ignored | 原 single 回归 |
| nightly 2026-07-20 原 JSON RV64 formal-M1 release lib | RC0 | native library，非 kernel ELF/guest |
| scoped rustfmt、git diff-check | 均 RC0 | 格式/空白 |
| 最终归档二进制定向执行 | 20 个均 exact 1 passed / RC0 | 三新 source/spec/shape，17 原分层执行 |
| 红归档二进制 exact NORMAL 负例 | 0 passed / 1 failed / RC101 | 限定旧 helper 因果对照 |

20 个 green 中的新三项是 source/spec/有限 codec shape；旧 17 次涉及原 Entropy/Block、MM、C4、Device 与 IPC provenance。Device SYSTEM fixture 的 User WaitCore/transport 不代签 M1 publication，wire fixture 不证明 live Buffer/custody。两个原 source getter 实际控制各 1 pass，Unhealthy 身份可读性不等于 ordinary 授权。

独立 reviewer 对冻结最终生产/test diff、七项恢复与原 gates 的只读审核为 `23 checks / 0 fail / 0 actual tests`；有效收据 `root-entropy-source-scope.json` 为 8144B、SHA256 `7273b51655f7c31a9c11f1f0395ae0b17579395075a501246c255b8c50c3f258`。初始换行 matcher 假阴性不是产品 red。整个 `2.3.2`、`2.2/2.3/2.5` 和 M1 保持开放。

## 冻结输入与磁盘

runtime 为 919271B，SHA256 `10817e56c541143ba735a172db429c5a713965d1f9ce07eda1c02d53f4dbe90f`。控制前后 656 仓库输入冻结，foreign code 精确 parent。最终 72 raw depfiles 对账 1036 个 target-state 输入（177 repo + 859 外部 hash）；红 49 raw depfiles 对账 521 个（177 repo + 344 外部 hash），missing 均 0。target-state 输入并集包含先后工具链状态，不声称每个文件均被单个最后控制消费；外部 hash-only 内容未内嵌。实际 argv/env、输入快照、depfiles、日志、两 host executable 与 RV64 lib 一并保留。

最终 M1 executable 49852536B / `5b390d6b17b4a4265708ab1dbb9050199a16af49ab674b2f0de1297a0d85a1d7`；默认 41100280B / `6214fe09ee294a3ae6968df093794e8b012a70b058b702207b57053d3671a1eb`；RV64 lib 23012482B / `d532cf7a1be882393946c99268a4a291201d14f6ffb8de0a82d8ad5a681ea941`。

保全后只删除本片 `/tmp/scriptos-b1-m1-entropy-wait-target-20261007`：723 文件、750195085 logical bytes、770523136 allocated bytes（约735MiB）。foreign/reviewer target 保留；APFS snapshot/shared allocation 不保证等量物理回收，清理后盘余约29GiB。

归档 [20261007-b1-m1-entropy-wait-and-index-coverage.tar.xz](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-m1-entropy-wait-and-index-coverage.tar.xz)：31363572B，SHA256 `c1e2e45a71b7f1630f56f60df2dcd6a8613e57389c3c9c68774eb173eb4e256e`；542 regular members / 541 payload files / 204590044 payload bytes。所有成员逐字节回读并核 manifest。两项 strict OpenSpec 与 owned diff-check RC0。
