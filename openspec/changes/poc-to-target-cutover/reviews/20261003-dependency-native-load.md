# 依赖森林、Native 装配与 `/app`、`/deps` 审计（2026-10-03）

源码基线 `b855a8840a3a16889e3d8a00dafc90b0dd4d443a`，承接 [namespace/装配身份](20261003-namespace-identity.md)及 [Native host 加载路径](20261003-native-load-path.md)，按 tasks 4.1/4.2、Native ELF §2.18.6–2.18.9、代码闭包及静态 NativeLoadPlan 设计逐项核对。**本轮没有确认新的实现缺陷**；102 项既有 host tests 通过。结论限于显式选择的检查、内容投影和 host 物化，不能证明普通用户的运行期 `/app`、`/deps` 已可用。

| ID | task/spec 不变量 | 实现证据与边界 |
|---|---|---|
| N01 | 4.1/4.2 是普通包 schema/corpus 门 | 当前 tasks 两项已勾选，分别明确不实现 solver/runtime、用两个合法 provider closure 区分完整装配身份。带日期的旧进度保留当时状态。本轮不改勾选，不把 schema 完成解释为普通应用可启动。 |
| N02 | forest 有界、规范、只含可达节点 | `shared/dependency_forest.rs:61` 按 root 次序和首次发现编号扫描，检查 count、refs、slot/InterfaceId 顺序、reserved、absence 零字段、截断及尾随。独立 golden、全截断、不可达节点和容量负例均通过；revision bytes 在这层只是结构声明。 |
| N03 | 重复根、共享、环与独立等值节点保持原拓扑 | `dependency_bindings.rs:653` 从明确 roots 派生 BFS forest，保留重复 roots；checker 不按 revision/object 相等 intern 节点。shared 4 项及 packaging 的 forest/import/permutation 测试通过，不提供运行期实例寿命。 |
| N04 | 导入 forest 必须重验原包及 current trust | `:199` check_forest 重建 choices，调用整图 check，并逐节点核 actual revision。`:277` 起检查所有输入的完整 self/profile/provenance，包括当前 root 不可达的输入；相关 trust、错 revision、错 binding 测试通过。 |
| N05 | choices 全覆盖、唯一，绝不隐式找 provider | `:247` 对内容与服务分别要求规范顺序，逐 requirement 消费且拒绝多余项；只允许 optional Resource 明确 None。RuntimeCode 必须有 exact provider/variant。缺失、重复、extra、越界与 optional 分型测试通过；这不是候选搜索或版本求解器。 |
| N06 | PackageId/version/pin/kind/whole ABI 同时成立 | `:327` 起对 exact provider 校验 package ID、版本范围、revision pin、export kind 和完整 AbiContract；符号检查另见 N12。资源测试覆盖 0.9.9/1.0.1 不满足 exact 1.0.0、错 pin/契约/kind，不能仅凭 provider 自身合法接入。 |
| N07 | `/app` 是完整 self，`/deps/<alias>` 只含 direct export | `:611` 从同图生成 `/app` 与直接 ContentBinding 的 export mask，alias 按 requirement ordinal 取得后按路径排序；optional absent、transitive、Service 不加入。真实包、资源 mask 多字边界、alias 排序及 immutable symlink 不跟随测试通过；结果是描述，不是 VFS mount。 |
| N08 | 可读内容不等于可执行成员 | `:795` 按 export mask 保留原 object kind；未选 RuntimeCode variant 可以属于可读 export。代码加载另由选中的 executable 与其 RuntimeCode 位决定，不把 Resource/Service 或其他可读对象映射为进程代码。对应分域测试通过。 |
| N09 | 代码成员键为 `(node, executable)` | `:493/:752` 从 exact Entry/variant 开始 BFS，成员保留原 manifest object/hash；同键共享，不同 node/variant 即使原 bytes 相等仍分开。双 import 实际 ELF 与独立 variant fixture 通过。后者有显式合成 metadata/签名，不是新编译运行结果。 |
| N10 | RuntimeCode 环有限，Service use 单列 | `:493` 用 4096 项有界 seen 表复用已发现成员；selected Service use 保留原 binding，独立于代码 BFS。实际 CE→CA→CB→CA full/stripped ELF 在六种节点重编号下派生和物化通过；服务环不被加载成进程内代码。 |
| N11 | code projection 不能恢复或铸造权威 | `:588` 只取 entry/executable 选型参数，沿已检查图重新派生并逐 byte 比较；Service uses 仍来自该图。任意变字节、错 closure、nonzero selectors 与重编号测试通过；它不是完整 Assembly decoder 或 launch authorization。 |
| N12 | undefined 符号按 exact direct edge 绑定 | `crates/packaging/src/native_load_plan.rs:96` 将实际 ImportsNote ordinal→slot→code edge 固定为 member；所有 recipes 建好后再调用 `crates/package-native-core/src/native_load.rs:433`。后者对每个 exact provider 核 name/version/type/OBJECT size，并对定义地址/addend 核范围；local/RELATIVE 指回本成员。没有全进程 SONAME 搜索，循环不需要递归 placeholder。 |
| N13 | NativeLoadPlan 内容绑定完整同源装配 | `native_load_plan.rs:64/:180` 从同一 checked deployment/owner/instance 派生 source、target、related、namespace/code、AbiNote、段/RELRO、provider 和相对重定位；actual bases 不进入内容摘要。真实两种 provider 的身份/cache 对照、topology 区分和重编号稳定测试通过；内容 source digest 本身不认证 AssemblyHead。 |
| N14 | placement 检查整个闭包，错误不写 output | `:255` 先核 base 数量、member、所有 alignment/加法与整 image 两两不重叠，再调用原 recipe。实际测试拒绝独立相同 ELF 成员重叠、错 alignment/overflow/count/member/output，并检查 sentinel 不变；连当前成员无直接边的第三成员也参与全局检查。输出仍未 seal。 |
| N15 | SOSNLDP1 parse 只是有界未验证视图 | `:351` 限全部 blob/count、非零 target/member、full namespace marker、AbiNote、entry presence、refs、segment count、截断和尾随；`:445` 沿 independently derived expected plan 全文比较。实际 `actual_provider_choices_bind_imported_assembly_action_and_load_cache` 组合测试覆盖全截断、尾随、越界 framing、独立预期 bytes，以及合法 framing 内的错 source/geometry/provider/relocation 被 check 拒绝；parse 成功不能跳过同源重验。 |
| N16 | 多节点/variant 与多版本同时运行分开验收 | 实际双 import corpus 使用同一个 P self 的两个节点或 variants；native-content 的 provider1/provider2 是同 PackageId 的 1.0.0/1.0.1 两次替代选择。它们证明 exact 边和身份敏感性，未证明两个 PackageVersion 在一个普通进程内并存。准确 manifest/fixture 范围见证据；真实多版本调用沿已有 C5 Native launch task 1.5，不为已知运行门重复立项。 |
| N17 | host/preparation consumer 不代签 ordinary runtime | 限定 `packaging/src`、`shared/src`、`system-services/src` 的调用者盘点可见 bootstrap catalog、Native selection import 和 namespace description；system-services 中没有本轮查询符号的物理命中。C4 preparation 证据保留原范围。发布来源、MM layout/seal、普通 StartCommit、运行期 VFS/Env 仍分别由已有 C5 Native launch/VFS 任务关闭，不推断全仓绝无实现。 |
| N18 | 执行数由原命令与 test binary 确定 | 两条 `--locked --offline` 命令 RC=0，实际五个 binary 分别 15/75/7/1/4 项，共 102 passed，0 failed/ignored/filtered，无零选。27 个声明的 inventory 是较窄只读盘点，不计为执行。runner 初版从 stdout 找 Cargo Running 行导致派生 metadata 缺 binary；原 stdout/stderr 不变，初版、修正及原因均保全。 |

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/dependency-native-load-20261003/README.md)保存两条实际命令、完整原日志、逐 binary/test 名称、Git 输入与 fixture SHA、工作树任务快照及只读核验器。源码、五个实际测试文件和 Cargo.lock 没有本轮修改；没有新增测试补丁、签名/raw 镜像或 QEMU 运行。

Native version header/aux 的规范冲突以及当前 ABI/4.2 状态描述的旧副本，继续归已有 [version-chain 提案](../../native-version-chain-contract/proposal.md)与 [interface-state 提案](../../native-interface-state-reconciliation/proposal.md)，均不在本轮直接修改。普通用户、shell、真实 `/app`/`/deps` 的支持缺口沿现有 C5 项目推进；本轮没有新增修正提案或打开 apply。

本轮只增审计、证据及限定索引，保留并排除并行 M1 文档/提案。独占 Cargo target 清理结果见证据；C4 出口、长期 task VERIFIED 与 M1 完成状态均不由这组 host 结果改变。
