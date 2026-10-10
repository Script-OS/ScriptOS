# B1/F1 启动画像与 SYSTEM 身份链复审

本轮沿 `c5-normal-workspace-runtime` 的 B1、`c5-native-application-launch` 的 F1，核对 D139、启动格式和实际身份消费者。确认两处 B1 草稿合同需要调整：normal 的物理设备授予限制，以及稳定 machine policy 与逐代启动来源承诺的分层。均交回原 B1 项目处理；Root 没有修改生产源码。普通 SYSTEM 启动、九个 raw domain 和两 VM 消费者仍是未交付的原任务，不能用新画像结构或旧 C4 证据代签。

固定基线为 `7f0d6d1a7cddf5609c92f8c448c0dd691c1b83fc`。实现方并行修改 `crates/shared/src/boot_policy.rs`；本报告区分 Git 基线、草稿快照和最终候选，不把不同时间的 worktree 拼成一次测试输入。冻结文件及验证边界见[独立证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/m1-identity-contract-review-20261005/README.md)。

## 按 task 和 spec 对账

| 项 | 原任务 / 权威 | 实际源码与结论 |
|---|---|---|
| MIP01 | B1 前置；m1-e2e-plan §6 | 六个既有机制修复项目共 33 项任务已勾选，无开放项。该结果来自冻结 tasks 与 Git 清单，未在本轮重新执行它们的产品测试；不再重复立项同一修复，也不据此认定 M1 guest 通过。 |
| MIP02 | B1；D139 的 Foundation/WorkspaceSeed | 目标为 SYSTEM 三 Foundation 加六 seed，normal 三 Foundation 加一 seed；Identity/Credential 和 loader 走普通启动。新角色分类属于 M1 摘要合同，不能映射为旧 RootRoleId 的健康策略。原 `BootServiceSetPolicyProfile` 只验证本地有界 root 集、唯一 PM/MM、向前依赖及对应 grants/内存字段；新分类仍须由签名来源、两 kernel 和 PM 消费。复用字段 `system_workspace_id` 在本有限值层仅检查本 VM 一致性；旧命名本身不阻断 helper，但新签名 schema/consumer 必须明确每 VM 语义并 hard cut。 |
| MIP03 | B1；M1 组成 §1 的设备 owner | 第一份冻结草稿没有拒绝 normal 的 Device publication。底层 root profile 仅禁止 PM/MM 持 Device，合法 Device 可落在 normal Audit/assembler；因此新 roster 本身不能落实 normal 无物理设备权。实施方补了 normal Device/DMA 拒绝及有效底层 profile 的单 Device 变异负例；SYSTEM seed 的 Device class 限定为 block→Block、rng→Entropy。该修正属于值层验证，尚未执行设备授予或 MMIO。 |
| MIP04 | B1；boot-slot v1.1 §§4–6 | 草稿的 `root_input_digest=boot_bundle_digest` 包含完整 bundle 的 `generation_sequence`；`kernel_bootstrap_binding_digest` 又包含 bundle digest。若将它们直接作为静态 machine policy 成分，换代会改变 policy identity，无法沿现有同 policy 的 LastGood/Candidate/control 合同闭合。实现方确认在原 B1 内调整：稳定 kernel revision 与逐 root 批准事实留在 machine policy，本次 bundle/binding 留在 signed generation/source 事实。仍需真实 producer/consumer 的同 policy 双代用例，值层 hash 测试不完成此门。 |
| MIP05 | B1 的内容与实例分离 | Root 最初把 `kernel_binding_digest` 当成纯 kernel 内容摘要，推断不等检查会误拒同构建两 VM；读实际 preimage 后撤回该断言。它还含 bundle 和对象索引。同 kernel image 可以复用，而两套真实 bundle binding 不必相等。opaque digest 的相等用例只证明 constructor 行为，不能证明真实 9/4 条 bundle 可字节相同，也不能代签 source lease 分离。此项不是已确认生产 bug。 |
| MIP06 | F1；普通 SYSTEM launch 授权来源 | 当前 `ExecutionSubject` 仅有 User、BootRoot；`LaunchAuthorityScope::is_well_formed` 只接受 Assembler→User、BootServiceSet→BootRoot。`mint_launch_authority` 先校验该矩阵；public `start_prepare` 只允许 Assembler issuer。不能给 assembler 一个现有 BootServiceSet scope 启动 loader/Identity/Terminal，也不能把普通 SYSTEM 伪装成 User。表示法及批准来源由原 B1/F1 共同规格闭合，本报告不另分配身份 tag 或 launch 路径。 |
| MIP07 | F1/F2；同一 StartPrepare/Commit 和普通 MM | 仅放宽 scope 校验仍不够：StartPrepare 的 pager 矩阵只接受 User+ServicePager 或 exact BootRoot+BootWired，随后 issuer 构造把 assembler 的 BootRoot 分支标为 unreachable。ordinary stage/commit 另拒绝 BootServiceSet issuer，维护旧 boot generation composite 的边界。F1 须同时闭合这些消费者；F2 的常驻代码/栈仍由普通 MM 准备，不重开 materializer 或借 BootWired 逃过普通 layout/owner 合同。 |
| MIP08 | F1；Receive 与 Audit 共同 wire | `SealedCaller::received_identity` 投影后调用 shared well-formed；56-byte `ReceivedCallerIdentity` 同样只接受上述两组 subject/issuer。`InvocationAuditRecord` 校验 origin/current_sender/charge_owner/provider 四份 identity，解码复用同一 parser。仅让 kernel launch 接受新主体，会在 IPC 观察或审计处再次失败。唯一 shared wire、版本与所有生产 match/构造必须一起落地；复制 observation 不产生权限。 |
| MIP09 | B1/A2；九个 raw caller domain | 现有 `authorize_raw_store_boot_request` 要求真实 Receive、非 delegated、origin=current_sender、BootRoot+BootServiceSet、exact boot generation 和 SYSTEM WorkspaceId，再按 role/operation 查 domain。raw-store 的生产 Receive loop 直接调用它。扩充静态 domain 表不会自动授权普通 SYSTEM Identity/Credential、Foundation Audit 或 normal VFS/Env；selector 必须来自密封 service/VM scope 和批准政策。现有只允许旧 boot 调用不是漏洞，迁移消费者未完成。 |
| MIP10 | B1/A2；raw 有界资源 | 通用 binding ceiling 是 16，当前 C4 roster 和 ObjectPut staging slot 均为 4，分别对应 Package/Identity/Credential/assembler；目标九 domain 尚未进入生产 policy。16 不是本轮的数量阻断，但也不能证明九个客户的操作集合、流槽、驻留 staging/维护资源和 Ready digest 已闭合。按实际读写及并发消费者核算，不能简单把旧四域常量改成九或借未交付预算。 |
| MIP11 | B3；normal 调 SYSTEM raw | 当前 raw helper 的 origin/current_sender 相等与 SYSTEM workspace 限制是直连 boot 的合同。跨 VM 应由 B3 的受保护通道验证 generation/origin 并重新铸造本地引用。不能为了连通而删掉现有身份检查、相信 payload role、复制 raw handle，或把 provider 身份当原 caller。此项按原 B3/A2 后续验收，不扩为网络协议项目。 |
| MIP12 | B1/B2/B4；来源、健康与失败 | 当前 machine manifest 的摘要仍绑定单份旧 root-set policy；BootBundle 的 wire/root record 没有新分类的生产解释。host `c3_generation::verify_bundle_semantics`、shared 三类 root-plan parser、kernel `boot_generation` 的语义关联分别承担不同门，单独构造 policy 不替代它们。normal 来源在设备交付前保留、seed 预备不执行、MM 接管后 materializer 退役，以及未执行 seed 的唯一 owner 回收，仍需 B2/B4 的真实证据。 |

MIP03 和 MIP04 在已有 B1 中修订，没有新建重复项目。MIP06–MIP12 是原有交付依赖的具体消费者清单，不是把目标缺失算成现有 C4 的运行缺陷。F1 继续消费 B1 的真实批准来源；A2 与 C1 的受权启动输入也不能靠裸 handle 或 codec 补齐。

## 验证及交接边界

Root 的源码复审冻结了 34 份基线输入、一份中间草稿及最终候选。六个前置项目的清单只证明仓库中的任务状态与证据路径存在；`start-stack-binding-integrity` 没有本地 tracked `evidence/` 目录，不据此推定测试缺失或失败。agent 的检索笔记是导航清单，不当作完整调用图或逐命令重放收据。

最终 `boot_policy.rs` SHA256 为 `73c63b8e74641cf3710f7724004c3f27db3802a0f0ba111c44b3ba9f11f65bfb`。独立冻结基线全部 86 个 tracked shared 输入，仅 overlay 此文件；以 rustc 1.98.1、edition 2021、default features 直接编译真实原 shared test target，编译 RC0。222 是列出的测试数；实际运行 `boot_policy::` 的 11 项，11 通过、211 未运行，RC0。23 条编译警告完整保留，不当成产品失败。未新造产品测试，也未重复成功运行。

实施方另报告 Cargo default 11/11 和 boot-handoff 12/12、exit 0；Root 复制并独立校验两份原日志 SHA，但没有执行这些 Cargo 命令。该 feature 的摘要路径属于 owner 证据，不能写成 Root 独立验证。Root 的 default 验证确认 MIP03 的拒绝用例及 roster/依赖/revision 校验；MIP04 的实际 A/B 生产出口仍开放。

已在原 F1 implementation-plan 补齐真实 kernel/shared 消费者及共同闭合要求，不分配新 tag 或修改实现。B1 的 2.2/2.3、B2–B4 和 F1/F2 运行交付保持开放；新值层合同不是完整 parser、签名或 M1 启动验收。当前没有 Root 的 boot-handoff 编译、真实 signed profile、RV64 ELF/栈、QEMU、source lease/设备移交、普通 SYSTEM/normal、登录、shell 或 `/app`、`/deps` 执行证据。已有 C4 启动及之前 C1 codec 验证的结论保持原范围。

## 发布核对

实施方提交 `c0d28054198c4f48c985821021df3fbdad603551` 的直接父提交为 7f0，恰有六条路径：一份 `boot_policy.rs` 与原 B1 的 proposal/design/tasks/implementation-plan/局部收据。独立 Git QA 确认 86 个 host 输入全部与该 published tree 相同，源码 SHA 匹配上述候选，live origin/main 指向该提交；B1 2.2/2.3 仍开放，Root 的 F1 文档和报告没有混入实施提交。

B1、F1 与 umbrella 三个 change 的 OpenSpec strict 校验均 RC0。此校验只核 change 格式；Git 发布只核身份和路径，均不扩大 host 或 guest 结论。Root 的文档与独立证据另行提交。
