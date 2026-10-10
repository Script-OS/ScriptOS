# BP1 loader 接口与默认 DAG codec 独立审计

固定实现提交 `f2a1a40ba8a7628975aa8a4eb96ffaa33c6ed27c`，按原 BP1 task 2.1、D139 和既有 ordinary resource policy 核对。提交前确认一项 P2 规格冲突：初稿将全部节点的 `ResourceLimits` ceiling 相加，错误拒绝允许重叠的子额度。实现方已在原 BP1 内修正代码、规范与语料；本次结构解析和静态资源比较复验通过。PackageRevision/Entry 尚不足以固定持久 Action 的实际 deployment，该规格缺口另行记录，不回写本次冻结输入。BP1 的目标合同、BP2–BP5、普通 launch 和 guest 验收仍开放。

## 逐项核对

| 项 | 原要求与实际实现 | 结论及验证边界 |
|---|---|---|
| BP01 | D139、格式无关 loader 入口；配置由本地 assembler 选定，能力与 instance/generation 绑定。 | 新接口保留 assembler/PM 的 launch、停止与清理 owner，没有新 daemon、kernel opcode 或 handle tag。其它 loader 格式无需依赖默认 DAG；尚无实际替代 loader consumer。 |
| BP02 | loader 最小交接、必需目标与 last-usable 分开。 | 接口不将 StartCommit、Live、最小交接或状态报告当业务 Ready/持久收据；死亡子树仍由原 PM/owner 处理。这里是语义交接，调用 wire、状态推进与 Stop 归 BP3。 |
| BP03 | `service_blueprint.rs:8–15,113–196`，32-byte header、136-byte node、12-byte edge；64 nodes/2016 edges。 | exact 最大字节数 32928。借用 parser 与 caller-buffer encoder 不分配图存储；格式上限不充当机器资源批准，也未实测 RV64 栈预算。 |
| BP04 | node 非零有序 ID、非零 exact PackageRevision、Entry ordinal、至少一个 required target 和既有 ResourceLimits。 | ID 是图内引用；PackageRevision/Entry 不足以固定所选 provider、namespace 等实际 deployment，持久目标合同须另行闭合。callback 拒绝 fixture 不代替真实 Package/grant consumer。零 stock ceiling 仍是资源禁止，实际 Native 最低需求另由原 owner 检查。 |
| BP05 | `parse`/`dependency` 校验保留位、长度、顺序、重复、缺失引用及两种 edge kind。 | 同一节点对不能重复，也不能以另一 kind 重复。Requires 表达 Ready/失败传播；StartAfter 只表达先发起顺序。codec 保留 kind，没有伪称已执行这些生命周期。 |
| BP06 | `check_acyclic:277–302` 对两种边统一运行 Kahn 检查。 | Root 独立 Warshall oracle 枚举四节点的全部 4096 个无自边有向图：543 个无环图接受，其余返回 Cycle。这是 4096 个输入向量、一个 scratch test，不是 4096 个产品测试。 |
| BP07 | caller-buffer `encode_into:306–340` 回读同一 parser；最大 ID、密集图及截断。 | 独立接受 64 节点/2016 边、末节点 ID=u32::MAX 的完整图；32928 个严格 prefix 与尾随字节均拒绝。没有第二套 encoder 接受规则。 |
| BP08 | 原 resource-policy-design“层次只是共同的上限”与 `ResourceLimits::fits_within` 明确 child ceilings 可以重叠。 | **已修正 P2 冲突**：删除初稿的整图 ceiling sum，当前 `check_admission:245–270` 逐节点比较同 period 的父额度。Root 的超和、甚至求和会溢出的向量均通过静态比较；单节点超额在 callback 前拒绝。原冲突由提交前源码静态确认；Root 首次冻结已是修正代码，没有执行或归档“原版失败”。 |
| BP09 | 解析与预算要求三类页 ceiling 的字节数可表示；callback 读取独立批准来源。 | 非法页数、错 workspace、单节点超额和 callback 的 revision/provider/grant/exclusive 拒绝保持。通过只得到无权威数据结论；整图已知最低实际需求、真实 reservation 和父级当前用量须在实际副作用前由 assembler/MM/PM 共同核对。 |
| BP10 | 原 task 2.1 host codec 与后续 BP2–BP5。 | 接受结构解析与静态 ceiling 比较的 host 证据，不以此闭合持久 Action 目标。callback fixture 和 4 个 host cases 均不能证明实际授权、loader、Ready、同盘选择或 M1 出口；B1/F1/其它 runtime 门不因本次通过。 |

## 独立执行与输入

Root 在修正中的 worktree 冻结了 91 个实际 shared 构建/测试输入；随后逐 Git blob、SHA-256、字节数与 mode 核对，全部与固定 f2a1a40b 相同。最终八份权威/接口/task/收据另按该提交冻结。中间 worktree 文档快照保留其阶段，不作为最终规范；源码执行前后未变。

Root 用真实完整 `shared/src/lib.rs` 的 default 配置直接运行 rustc，构建 library 并编译、执行原 `shared/tests/service_blueprint.rs`，4/4 通过；独立 scratch oracle 另为 3/3。这里没有 Cargo/build-script、全 shared suite 或 boot-handoff 复跑。实现方的 default lib 223/223、boot-handoff lib 265/265 与其它 targets 只按其原收据归属，不加进 Root 次数。

[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/bp1-loader-codec-20261005.tar.gz)保存实际源码、最终文档、原命令/stdout/stderr、oracle 与输入清单；[校验清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/bp1-loader-codec-20261005-manifest.json)区分固定 Git、执行范围和中间快照。没有改产品代码、新增产品测试或读取私钥；没有签名/raw、QEMU、Ready/Stop、登录、shell 或 `/app`、`/deps` 的 guest 结果。
