# `/app`、`/deps` 与装配身份逐项审计（2026-10-03）

审计输入 HEAD：`cfb45d76c48f7c13fb74a3d49e68c9b71e065908`。按 task 4.2 已完成的静态 schema/canonical corpus，以及 ASM-1、NATIVE-1、VFS-1–3 的运行期要求，核对同源 namespace、完整/相关选择、Action 和 LoadPlan 身份及实际消费者。本轮未确认新的实现缺陷，不新增没有具体修正对象的 change；没有修改 Rust、权威规范、fixture 或启动产物。

## Scope and evidence

权威由 [D71/D92/D108](../../../../docs/decisions/D066-ipc-and-original-design.md)、[装配与检视](../../../../docs/architecture/foundations/authority-and-trust.md#2112-assemblyrevision-与检视语义)、[原生 namespace](../../../../docs/architecture/storage/namespace-layout.md)及 [safe/data](../../../../docs/architecture/workspace/app-deps-safe-data.md)定义。定量静态输入见 [namespace 设计](../namespace-input-design.md)、[外部 view/授权设计](../namespace-authority-design.md)、[Native Action](../native-action-design.md)和 [装配身份设计当前 §136](../assembly-identity-design.md#42静态设计门验收临时136)。task 4.2 的完成只指 Native-only/headless v1 静态选择；ASM-1 的真实 AssemblyHead、ActionHandle 和激活门仍保留。

实际实现位于 `crates/packaging/src/`。下面的“符合”是对列明源码及现有测试的有限结论；未运行全部 OS 测试，也没有 guest、RV64、用户登录、目录访问或旧 ActionHandle 存活实测。没有以 Atlas 局部空结果证明全仓消费者不存在。

## Clause review

| ID | task/spec 条款 | 实现与本轮判定 |
| --- | --- | --- |
| N01 | PackageRevision 固定 self/requirements，不固定 resolved provider | `DependencyBindings::check` 从原 manifest/对象/profile/current provenance 核对每个输入，再核 provider PackageId、版本、pin、export ABI 和 variant。两个合法 provider 的测试保持 consumer self/provenance 不变；符合静态分域。 |
| N02 | `/app` 是当前实例完整 self | `dependency_bindings.rs:611` 从 checked root 的完整 manifest objects 生成 `/app`，保留 index/kind/path/length/hash，未知 root 拒绝；没有安装列表或路径选镜像。 |
| N03 | `/deps` 只含直接 consumer 的显式 export | `content_mounts` 仅遍历 `consumer == root` 的 ContentBindings，以 manifest alias ordinal 对应 export mask；最后只按路径排序。Service、传递依赖不进入该视图，optional None 不生成 alias。 |
| N04 | 可读 bytes 不自动授予 load/execute | export 描述保留全部已导出对象，包括未选 RuntimeCode variant；`native_code_closure` 则只沿 selected executable 的 RuntimeCode 位展开。Resource、symlink 和 service provider 不变成代码成员；符合两种选择分域。 |
| N05 | 不可变 symlink 不隐式补依赖 | mount 派生保留原 Symlink 类型及 TargetText 对象，不跟随文本寻找 provider。本条以源码和既有 resource/link 测试声明核对，该专项测试本轮未执行；D108 的运行期逐分量解析仍未由此实现。 |
| N06 | 依赖图保留环与共享，原 node 不是身份 | `dependency_forest` 先按语义 anchors 固定引用，再以 Content slot/Service InterfaceId 顺序 BFS，编码 canonical back-reference。重编号、重复 roots、同 revision 的不同 nodes 及 service cycle 测试覆盖；依赖摘要没有被当完整实例身份。 |
| N07 | content/state 来自同一 self 与部署域 | `NamespaceBindings::check` 以同 node 的 self revision、workspace/optional user 核对 `StateBindings::check_binding_source`，包括空 state 节点；不是仅比较 PackageId/数量。错域、错 root 和重编号来源测试覆盖。 |
| N08 | ordinary initial source 核对同一 `/deps` 选择 | `check_initial_source` 重验 node/workspace/user/deployment 及同 graph 派生的完整 content mounts。另一个合法 provider 的 namespace 不能混入相同 consumer/entry 的初始能力；符合联合来源约束。 |
| N09 | 七根固定、data/mnt 默认不开放 | schema 没有替换 `/app`、`/deps`、`/safe` 或添加 `/disk` 的输入。空 data/mnt 编码空选择；tmp 额度为同时非零或同时零，Action visibility 有 AllAuthorized/有序 Named 两型。符合静态输入形态，不证明根已运行。 |
| N10 | `/bin` 绑定来源和可见性，避免身份递归 | namespace 编码 assembler declaration key 与 visibility，未嵌当前 AssemblyHead、全部 Action 表或 entry。NativeDeploymentBindings 再核每个 namespace 来源等于所属 WorkspacePolicy；名字相等仅是静态关联。 |
| N11 | display rename 与 typed owner 分开 | full namespace 保留 User owner→alias 表；related 只去掉显式显示 alias，data 仍按完整 typed owner/相对 path 排序。alias-only 改变 full、不改变 related；owner、grant、path 改变均进入相关选择。 |
| N12 | DataGrant 直接接收者和挂载位置恰匹配 | data 核 grant.owner 与 typed owner、subject 与声明 User、target workspace/deployment；mnt 同样核接收者。workspace owner 仅对应本 workspace `@workspace`，User alias 不可用 `@` 前缀。错 recipient、错 alias、越界输入测试覆盖。 |
| N13 | 不做 shadow/覆盖/union 权限 | data 检查同 owner 全部先前路径的相等/祖先/后代 overlap；external view 同样检查全部 earlier binding，非相邻 shadow 不漏。mnt 单组件名严格排序唯一；失败不返回半组 checked namespace。 |
| N14 | 外部 view 有完整 source/child revision，允许 DAG、拒绝 cycle | `external_views.rs:65/173` 核来源名字唯一、完整容量/路径/owner/charge，再逐边递归重算 revision；三色状态拒绝 cycle，完成节点可共享。View target 须 Directory 且 source/object/owner/charge 匹配 child。Object 真实类别认证仍在 provider。 |
| N15 | 外部 ordinal 不持久化、无关 view 不失效实例 | target 编码完整 grant/charge/child digest；parse 按 source workspace/key/object 在 checked views 中唯一重绑，再核全文 child revision。表重排保持字节，缺失/改 body/改 charge 拒绝；未引用 view 不进入本 namespace。 |
| N16 | namespace 导入重建事实，不能信 blob 内容表 | `NamespaceProjection::parse/check` 限制 version/full tag、各字段容量/UTF-8、全部消费；content 段只限界扫描。check 从同 checked graph/state/external 重建原 NamespaceBindings，整份 bytes 相等才返回；另一合法 provider、截断和变字节测试覆盖。 |
| N17 | state 投影保留选择、排除 mutable heads/leases | `state_bindings.rs:91/169/306` 重建原 checker，核 manifest 全对象、scope owner、schema、migration entry/variant、coverage/order，再核原 96-byte record 全文。branch/access/migration presence 进入身份，运行 head/lease 无输入字段。 |
| N18 | 候选单写不能用独立 StateBindings 绕过 | NativeCapabilityBindings 对所有 namespace 保留的 ReadWrite BranchRef 联合比较，不只相信每个局部 state checker。源码拒绝相同分支两个 writer，跨实例专项测试本轮未执行；本轮 StateBindings 局部 writer corpus 通过不代签该联合运行事务。显式 read-only 不等于当前 lease/schema/branch 已认证。 |
| N19 | 完整 selection 固定 graph/policy，确定重编号 | `native_selection.rs` 以 workspace/deployment 声明键排序、canonical forest/member/provider 引用编码，保留 realm、完整 CAP/ENV/资源和原候选规则。effective 相同不抹去原选择；完整 graph 保留跨根共享。 |
| N20 | related 只沿 forward provider，复用另需对应证明 | rooted related 遍历实际 provider slots，保留 shared effective policy、相关父域/namespace，排除 Action 表、显示 alias、无关反向 clients。`native_correspondence.rs` 先裁不匹配 Native，再在同 eligible snapshot 比较跨根 package sharing，最后传播失配；静态 pair 不是运行复用许可。 |
| N21 | 每 workspace 的完整选择独立于联合检查窗口 | SOSWSEL1 固定 owner policy、本地完整 namespace/Actions、forward remote related witnesses；远端 Action/display 与无关反向输入不嵌本地 source。外部目标核验从本 workspace 实际 boundary providers 派生 union roots，完整 checked evidence 核 exact 声明/相关选择及 sharing；不以 remote final blob 自证聚合。 |
| N22 | Action 名称分域、只引用已选目标 | NativeAction 为 name+本组合 instance；校验实际目标的 `(workspace,user,name)`、严格排序/唯一、合法键/有界容量。同名跨 User/workspace 合法；entry/variant/User 没有第二份可漂移字段。Named visibility 不要求当前 Action 表恰覆盖。 |
| N23 | Assembly→Action/LoadPlan 单向绑定 | `native_deployment_bindings.rs:332/355` 用域分离完整32-byte内容摘要；SOSNACT1 固定 source、实际 Action/目标 key、related 及完整 namespace。NativeLoadPlan 只从同 checked graph 取 ELF/member/直接 edges，并固定 source/target/related/namespace/code；source 改变不复用旧计划身份。 |
| N24 | 完整导入成功前不交付消费者 | SOSNSEL1 `with_checked` 重建 forest/code/namespace、initial/联合 provider policies、realm/resource/action，再全文 re-encode，最后才 callback。SOSWSEL1 只对 expected owner+完整 checked composition 逐 byte 比较，没有 standalone 权威恢复入口；错误闭包不能进入 callback。 |
| N25 | 当前 assembler Entry 与普通 activation 分开 | 真实 `bin/assembler.rs` 在 Ready 前消费 selector、Identity recovery、catalog/domain-4 preparation并释放 heap，Ready 后 sleep。`BootstrapPreparationRecord` 是 catalog preparation，不能当 User AssemblyRevision、Action lookup、NamespaceHandle producer 或普通 StartCommit。这里只读核验现有 Entry，未重复执行 C4。 |
| N26 | 静态内容身份不代签 ASM/NATIVE/VFS 运行门 | 本轮消费者为 checked import callback、host NativeLoadPlan/corpus；未取得普通 User AssemblyHead journal/CAS、old ActionHandle pin、VFS lookup/read/D108、current source authorization、真实 MM seal及用户执行的新证据。沿原 ASM-1/NATIVE-1/VFS-1/C5 要求继续，不把缺失运行能力升级为当前静态实现 bug。 |

## Identity and consumer boundaries

对同一个 consumer 的原始 self 与签名，仅改合法 exact provider：`actual_provider_choices_bind_imported_assembly_action_and_load_cache` 同时检查 full/sectionless 两套真实 ELF，related、owner Assembly、source-bound Action、LoadPlan/cache digest 和正文均改变，另一分支的 persisted choices 在当前 graph 上拒绝。测试没有取得内核 PackageInstanceId、ActionHandle 或执行权限；上述身份是完整 canonical 静态选择。

共享变更需要整图证明。两个 rooted related digest 单独相同，仍可能由“两个 consumer 共用一个 Runtime node”变成“各用一个相同内容 node”；完整 owner selection/source 必须改变，correspondence 也拒绝受影响组并保留独立根。新 Action 表改变完整 source 和 Action/LoadPlan，原实例 related 可保持；这支持增量装配，不能直接据相等结果复用旧运行进程或覆盖其 namespace。

namespace 设计中的“外层 Assembly/身份 corpus 继续验收”是较早静态切片的范围说明；后续装配身份 §136 明确关闭 task 4.2 schema/corpus，同时保留实际发布/认证/运行门。`namespace-layout` 也明确当前 host 组合、尚无运行 VFS。按此层次没有确认需要修正的矛盾，没有为措辞宽泛单独新增项目。ASM-1/NATIVE-1 的旧 C4 状态投影已经由[既有 phase 同步提案](../../phase-current-evidence-reconciliation/proposal.md)持有，本轮不重复立项。

## Validation and preservation

测试数量、准确名称、命令 argv/env、UTC 起止/RC、原 stdout/stderr及专属 Cargo target 的初始不存在/清理证据见 [运行记录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/namespace-identity-20261003/test-summary.json)。首轮9命令69个唯一既有测试均通过；补集7命令13项补齐 Action 分域、related/external target/sharing 条款的漏选用例，与首轮无重叠，共82个唯一测试。所有测试为现有 host tests，无新 test patch 或隔离实现观察。`RUST_MIN_STACK=67108864` 是既有 host 配置，不能写成 guest 栈预算；既有 `package_recovery::records` dead_code warning 保留，stderr 无 panic。

[证据清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/namespace-identity-20261003/manifest.json)、[验证脚本](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/namespace-identity-20261003/verify-evidence.py)保存输入 HEAD/源码和 fixture SHA、权威/任务原字节、两轮 runner/机器检查与原日志。保全输入与基线 Git 字节对应；报告/索引之外没有主线代码或 normative 改动。两个独占 target 清理前分别为506088/534072KiB，均已删除并核验不存在；本轮没有新 worktree、签名密钥、镜像、QEMU 或 cross 构建。C5 唯一设计门和 apply 状态、未实施的已有修正提案均保持。
