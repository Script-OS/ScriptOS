# B1 PM 完整本地工件独立审计

固定实现提交：`4b0b97a0adf9d3b5b6f23783c7828c019a5bf09b`。本次只审计 B1 2.2
新增的 PM 本地工件 producer、profile projection 及机器输入。未确认本片有需要
新增立项的实现缺陷；原 B1 2.2/2.3/2.5 继续开放，不能将本片验收等同于启动闭环。

## 逐项核对

| task/spec 合同 | 固定实现与验证 | 结论 |
|---|---|---|
| B1 2.2：同一 PM ELF 生成两个局部窗口 | `build_m1_pm_root_artifact` 沿用现有 `C3SystemRootArtifact`，生成 plan/image/context/grants/provenance；SYSTEM/normal 分别为 10/5 handles，permit 指向本地 index，clock 位于 9/4 | 本地 producer 通过；整组双 VM producer 仍待接线 |
| source v2 §3：唯一启动参数与局部 image index | producer 限定 image object 3；projection 重新验证 StartupData 的唯一 `system`/`normal` argv、NoEnvironment、无 provisioning、PM Entry/Ready | 同一真实 ELF 的两侧正例及 canonical 参数变更、反侧 plan/image 混用均通过预期拒绝 |
| machine 权限来自 typed 输入 | `machines/qemu-virt-m1-c3.rs` 明确 revision 4、launch window `120000000000` ticks、每 handle deadline `u64::MAX / 2`；ProcessSelf/clock budget 均为 1，只有 clock 发布既有 facet | 更改预算、permit 目标、revision、每个 deadline 或 publication 后拒绝；grant 字节变更重算 digest 并重绑 policy，避免仅触发旧 digest 不匹配 |
| profile/context/provenance 语义一致 | projection 校验 PM role/genesis、无依赖、非 MM recipient、Entry/Ready、plan ABI、context/package、provenance/package 及 exact machine records | canonical plan/context 变更和 artifact 元数据变更均拒绝；输出 profile 从 actual 字节和 context 派生事实，本身不签发运行权限 |
| 引入 M1 门后的既有 PM projection | C4 PM 复用内部检查函数，但继续使用独立旧表/revision；M1 工件不进入 C3/C4 profile | 现有模块测试通过；两侧共 4 项旧 profile 拒绝检查通过 |
| machine 文件的正式 `no_std` 使用 | 新表为 const array/static slice，逐条 machine policy 无 allocator；正式 boot/kernel 均 include 同一机器文件 | 实现方 C4 formal feature 的两次交叉编译有日志完成标记及 receipt exit 0；Root 本次未重跑交叉编译，不据此声称 M1 双 VM kernel/guest 已完成 |

Root 正例使用不同的局部身份：SYSTEM workspace/generation 为 `9/7`，normal 为
`17/13`；projection 输出与调用方提供的合法 context 一致，两侧 package revision
相同，image、grant plan、context 均不同。它验证局部构建可以承载独立身份；最终
workspace、generation 和整组摘要仍须由 machine manifest/source admission 批准。
不能要求一个 authority-free profile 推导器拒绝所有合法新身份或任意新代码摘要，
也不能因它能推导 profile 就宣称未经批准的工件可以启动。

## 独立执行证据

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-pm-full-artifact-20261005-manifest.json) 与
[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-pm-full-artifact-20261005.tar.gz) 保存固定源码、scratch-only
测试插入、精确命令、原始 stdout/stderr、观测行、派生工件和实现方证据快照。

- Root 从固定 Git 提交提取并核对 639 个输入文件的字节和 mode，实际产品文件未改。
  独立测试只插入私有 scratch 副本中的既有测试模块。
- actual PM ELF 为实现方保留的 43648-byte RV64 输出，SHA-256 为
  `27a5ca7132fe752e158a68709b3bbdb827a8ef01dfc50fb1111c272a76a265ea`。
  Root 复制并核对该 ELF，再在 host 上独立调用生产构建和 projection。
- PM profile 模块：21 passed、3 ignored、133 filtered；其中 20 个现有函数、
  1 个独立函数。原 actual ELF ignored test 随后单独运行：1 passed、156 filtered。
  合计 22 个通过的测试函数；未执行另外两个 formal driver ELF ignored cases。
- 独立函数包含 2 行本地工件正例、69 行 canonical M1 拒绝语料，另有 4 项 C3/C4
  profile 拒绝断言。每行 M1 变更都先通过通用 plan/image、context、handle plan 和
  provenance parser，再断言局部 profile 拒绝。69 是语料行数，不是测试函数数。
  `mode` 表示接受检查的 profile 模式；反侧模式行因此与原 artifact 模式相反。
- 两侧派生 plan 均为 384 bytes、image 均为 32768 bytes；归档保存其五类对象及摘要。
  provenance 使用公开确定性 fixture key/字段，未读取测试启动私钥，也未验收生产
  签名链、完整 slot/source、页/槽/栈总预算或 guest。
- 实现方 [报告](../../c5-normal-workspace-runtime/evidence/20261005-b1-pm-root-artifact.md)、
  [receipt](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261005-b1-pm-root-artifact-receipt.json)
  和归档经只读 QA：主测试 147 passed/9 ignored、实际 ELF 测试 1 passed/155 filtered
  均有输出支持；交叉编译日志有 release 完成标记，exit 0 来自 receipt 记录。
  Root 新增 scratch 函数后 filtered 数多 1，两者不是证据冲突。

## 未完成范围仍归现有项目

[B1 tasks 2.2/2.3/2.5](../../c5-normal-workspace-runtime/tasks.md) 仍负责完整双 VM
machine producer、MM/Audit/seed、实际 kernel 批准及 source lease、失败分类与 D90
回收、九 raw domains 和真实资源/guest 验收。只生成 PM 本地工件不能替代这些消费者。

下一片 MM 应从受验证的本地 roster 选择 exact role/op/endpoint 合同。机器语义
assembler RootRoleId 为 `11`，SYSTEM/normal 本地 index 为 `8/3`；不能将 M1 role
enum 值当作 RootRoleId，或截旧数组后赋予旧 Identity/Block 的权限。具体前置见
[MM/Audit 消费者审计](20261005-b1-mm-audit-consumer-review.md)，继续沿原 B1 拆分交付。
启动后登录、shell、普通应用及真实 `/app /deps` 运行尚未由本片证据验证。
