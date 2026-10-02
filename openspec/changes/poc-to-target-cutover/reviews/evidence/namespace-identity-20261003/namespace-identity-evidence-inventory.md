# Namespace projection 与 Native deployment identity 证据索引

固定基线 HEAD：`cfb45d76c48f7c13fb74a3d49e68c9b71e065908`。本文只索引当前静态 checked namespace projection、NativeDeploymentBindings selection/action identity 与实际 source consumers/test declarations。行号以本 checkout 物理文件为准；函数和 `#[test]` 声明不证明测试已执行或完整运行语义。未运行 Cargo/test。

## Authority / design → 当前静态机制

| 契约/主题 | 物理声明与路径 | 既有测试声明（名称与行） |
|---|---|---|
| AssemblyRevision、ActionHandle 与装配选择权威 | `docs/architecture/foundations/authority-and-trust.md:66-96` 描述 AssemblyRevision 含 Actions、PackageInstances、Content/Service/State bindings、CapabilityPolicy；ContentBindings是dependency graph选择权威，ActionHandle引用结果；`/bin` 是 assembler 发布的 action view。D108 的决议条款在 `docs/decisions/D066-ipc-and-original-design.md:52`。 | 这是架构/ADR文字，不是实现或测试证据。 |
| Namespace输入和host静态边界 | `openspec/changes/poc-to-target-cutover/namespace-input-design.md:74-80,115-157` 说明投影是host input component，不是独立manifest；来源认证、外层Assembly、发布尚未完成；同文 `:120-153` 描述 `NamespaceProjection::parse/check` 重建并逐字节比较。`namespace-authority-design.md` 记录 D108 ResolutionRoot 与持久binding输入约束（例如 `:16-30,88-106`）。 | 这些是设计范围声明。未将尚未实现能力当作当前机制。 |
| Checked full namespace projection | `namespace_bindings.rs:87-216` `NamespaceBindings::check` 核对 workspace/user、key/order/capacity、content/state来源、alias、owner/path/overlap/recipient 和 external target；`:219-243` 提供 full 与 related projection；`:247-269` 将 initial source 和 node/workspace/user/deployment/content choices 关联；`:272+` 编码。 | `namespace_bindings.rs` 测试：`seven_roots_use_the_same_checked_content_and_state_with_independent_bytes`（`namespace_bindings.rs:145`）；`namespace_projection_rebuilds_content_and_checks_outer_domain`（`:224`）；`namespace_projection_rebinds_external_views_by_exact_source_and_revision`（`:309`）；`explicit_display_alias_changes_only_full_namespace_but_grant_and_path_changes_both`（`:476`）；`bin_visibility_tmp_limits_and_charge_are_identity_inputs`（`:693`）；`mount_requires_the_complete_selected_external_view`（`:804`）。 |
| Projection parser 与重建入口 | `namespace_projection.rs:32-44` `NamespaceProjection`；`:47-140` `parse`：v1/display=1、边界/UTF-8/count/完整消费；`:152-190` `check` 以外层 node/deployment 重建 NamespaceBindings 并核对 full projection 原字节。 | 同上 parser tests；此外 `namespace_bindings.rs:1093` `initial_capability_namespace_and_code_join_preserves_node_reordering`、`:1164` `initial_capability_rejects_namespace_from_other_content_choice_or_deployment`。 |
| 依赖和状态原始来源 | `dependency_bindings.rs:490-515` `native_code_closure` 从 checked RuntimeCode choices形成Native code closure；`state_bindings.rs:86-103` `check_projections` 仍把投影作为选择见证，再走原检查；`external_views.rs:64-104,114-145` 核验view来源/唯一性、计算revision、将view target按source/revision解析，而不持久化host ordinal。 | `namespace_state_bindings.rs:235` `real_user_and_workspace_state_choices_change_namespace_and_related_projection`；`dependency_bindings.rs:145` `actual_provider_choices_bind_imported_assembly_action_and_load_cache`。 |
| NativeDeploymentBindings与Action identity | `native_deployment_bindings.rs:100-130` 定义/入口；`:135-149` 以 `(workspace,user,name)` canonical排序校验Action target；`:308-347` 提供selection、owner selection、headless assembly content digest、related digest；`:350-400` action binding projection/digest将source content、workspace/user/action/deployment、related selection与完整namespace串联；注释明确这些静态bytes不是完整Assembly identity、ActionHandle、publication authority或launch permit。 | `dependency_resources_services.rs:2883` `native_identity_digests_use_canonical_selection_and_action_bytes`；`:3035` `same_action_name_is_resolved_by_workspace_and_user_domain`；`:5228` `action_aliases_are_retained_for_checked_instances`；`:5285` `action_aliases_require_valid_targets_order_and_capacity`；`:6060` `workspace_assembler_must_match_each_native_namespace`。 |
| Selection bytes import/recheck | `native_selection_import.rs:73-100,147-170` 声明workspace/native projection parsing；`:342-357` `with_checked` 声明需要原graph/package/profile/provenance与namespace check；`:358-469` 重建forest、namespace、code、capability/deployment，并比较canonical selection bytes后才执行借用callback。 | `dependency_resources_services.rs:3920` `complete_native_selection_import_rebuilds_all_checked_inputs_before_callback`；`dependency_resources_services.rs:2532` `workspace_selection_projection_is_owner_scoped_and_canonical`。 |
| Native source/load-plan consumer | `native_load_plan.rs:60-68` `NativeLoadPlan::check` 从已checked deployment/owner/instance派生；`:78-84` 纳入assembly content与related digest；`:154-161` 保存source、target、related、namespace与code projection。仓库内可见静态consumer包括该构造器本身的tests及 `native_code_closure_corpus.rs:254` 示例调用；selection import消费者见上一行。 | `dependency_bindings.rs:145` 的端到端选择/Action/LoadPlan测试；`native_code_closure_corpus.rs:254` 是example调用点，不是测试声明。 |

## 能力边界分类

当前有具体源码声明的能力是packaging host侧的有界静态核对与canonical bytes：NamespaceBindings构造、full NamespaceProjection parse/check、ExternalViews source/revision重绑、State/Dependency选择重检、NativeDeploymentBindings selection/related/action content identity、NativeSelectionProjection完整重建，以及NativeLoadPlan静态派生。`native_selection.rs:14-27,151-154` 编码 SOSNSEL1 与 owner selection格式；`native_deployment_bindings.rs:328-336` 明确 `assembly_content_digest` 是 Native-only/headless v1、SOSWSEL1固定 InteractiveProfile absent，而非完整AssemblyRevision ID。

对“已完成/待完成”的文档边界复核：`assembly-identity-design.md:773-787` 的当前结论列出4.2静态schema/canonical corpus证据，包括 `actual_provider_choices_bind_imported_assembly_action_and_load_cache`；`:789-795` 明确Native/headless v1不要求交互profile，但真实发布来源、聚合参与者认证、当前授权/可用性、旧Action pin、lease回收、MM安装/seal及持久cache消费仍属后续实施，4.5仍继续。相对地，`namespace-layout.md:39-51` 先说明七根host静态组合已接入，再说“来源认证、完整Assembly外层wire与VFS运行验收仍待完成”；`namespace-input-design.md:76-80,115-116,155-157` 将其projection定位为host input，并称完整外层Assembly/来源运行认证等尚未完成。按上述分层，这些句子可指完整运行Assembly和发布/认证，而不与SOSWSEL1 Native-only静态schema/corpus完成相冲突。个别旧段落仍用宽泛的“身份/Action/LoadPlan corpus仍须联合验收”措辞（namespace-input-design `:76-80`），与后续 `assembly-identity-design` §136列举的4.2静态corpus完成项范围不同；本索引记录其范围/时间层次差异，不将它提升成实现矛盾或缺陷。

仍未由这些静态入口完成的边界包括实际运行期 VFS/NamespaceHandle 解析、真实用户当前 AssemblyHead/source authorization、AssemblyRevision完整持久发布、实时 ActionHandle查找/执行与admission时来源及对象可用性认证。`NativeDeploymentBindings` 与 `NativeLoadPlan` 源码注释也明确静态projection/digest不等于完整Assembly身份、publication authority或launch authority。这里把它们记作未实现/另有门槛的能力；不把它们表述为已观察到的具体实现矛盾。

本索引可直接定位的消费者是 packaging 的 checked selection import / NativeLoadPlan 和 corpus example；它们消费 checked static inputs，不等于真实 User AssemblyHead 或 runtime VFS consumer。此范围不扩到 C4 bootstrap preparation。没有使用Atlas局部空caller结论推断全仓不存在调用方。

## 建议的定向测试命令（本轮未运行）

```sh
cargo test -p packaging --test namespace_bindings namespace_projection_rebuilds_content_and_checks_outer_domain
cargo test -p packaging --test namespace_bindings namespace_projection_rebinds_external_views_by_exact_source_and_revision
cargo test -p packaging --test namespace_state_bindings real_user_and_workspace_state_choices_change_namespace_and_related_projection
cargo test -p packaging --test dependency_bindings actual_provider_choices_bind_imported_assembly_action_and_load_cache
cargo test -p packaging --test dependency_resources_services native_identity_digests_use_canonical_selection_and_action_bytes
cargo test -p packaging --test dependency_resources_services same_action_name_is_resolved_by_workspace_and_user_domain
cargo test -p packaging --test dependency_resources_services complete_native_selection_import_rebuilds_all_checked_inputs_before_callback
```

命令仅据现存integration test target及精确函数名给出建议；不表示本轮执行或通过。上列 host tests 不证明真实用户Head、runtime VFS、来源认证、持久发布或硬件执行。

## 输入文件 SHA-256

| 输入 | SHA-256 |
|---|---|
| `crates/packaging/src/namespace_bindings.rs` | `4f273c222e5b4261cb96bf5b6181f95daa4a42efee26b9d7f42e327ef4c5b142` |
| `crates/packaging/src/namespace_projection.rs` | `25a0f8a5554e3fe4d08bbd0740b9090183ea5b8bec1c93f4b5ad0c0da1f1fdbd` |
| `crates/packaging/src/native_deployment_bindings.rs` | `0bc2fe982a6f7fa215f5cf3883e002fdd30aba3325b3eb121bd119afb443db8f` |
| `crates/packaging/src/dependency_bindings.rs` | `20e3ab7da17ee7ac4196bdcb6794d4b28ebe88bd0432f4967300ee11ca3deebf` |
| `crates/packaging/src/state_bindings.rs` | `e6e34d511169cff5f27b5ce0e4e72e1cb2302996030315b93477c58d1dff7482` |
| `crates/packaging/src/external_views.rs` | `07ba14703640cd17bf7d6bf645950603b281af57c9a3a0a3e3cfc7d534f53baf` |
| `crates/packaging/src/native_selection.rs` | `5710e1522eb01abbc8ddd6b7e277e8a768bf150b813d06e46d71d478c5f6c304` |
| `crates/packaging/src/native_selection_import.rs` | `3a892e82059662ff3a9d26f2723b692b9b6d89be6899078077f2f752d3c58717` |
| `crates/packaging/src/native_load_plan.rs` | `6c9c25d4d9236720118957778dded9d17dcd0fb8886e860c45a150baf798fa69` |
| `crates/packaging/src/initial_capability_bindings.rs` | `374fa0e34ccf3a3279f6b49e47017ff74b8224d79f009d8fe4b5607471eb5c15` |
| `crates/packaging/tests/namespace_bindings.rs` | `c1f43627eee1f24a814169e6859adae4b501377dabe9dc5d31f867334bffea87` |
| `crates/packaging/tests/namespace_state_bindings.rs` | `51f308d538e50899b204ca97ff353b3b0af274078182fff231cfa493a645d219` |
| `crates/packaging/tests/dependency_resources_services.rs` | `143df3b8bafa91ecbc778bf4687573208ac01c14f164c3ea2010c6f70df5437e` |
| `crates/packaging/tests/dependency_bindings.rs` | `a49e4a98a20ffde1031eecd5acdd24e2413bed82f8c0953003765419e144e417` |
| `crates/packaging/tests/native_code_closure_corpus.rs` | `799e2b7b3f5ca59aaa9f78b397e38e1656a80f75d5a66b907e749233f3db7d36` |
| `docs/architecture/foundations/authority-and-trust.md` | `a4274881fbf5a378ed1cd162093b262aba4d2766db3c02e0768c69a2037aead5` |
| `docs/architecture/storage/namespace-layout.md` | `b241ba226a55659af60b6412c0d4eb3844ea6a93b9bfc02b68c5c4f25d3e9fb8` |
| `openspec/changes/poc-to-target-cutover/namespace-input-design.md` | `be4ff3939516ad826d74a725a867bc8555cd48d96a4e9d043e69a1cf6d4d477b` |
| `openspec/changes/poc-to-target-cutover/namespace-authority-design.md` | `31bb06a5cb8593d4e904c803214dbb27b0ad766eddf37069b668c2ce336475a4` |
| `openspec/changes/poc-to-target-cutover/assembly-identity-design.md` | `18ba367e8a1017e4b9a243bbc91d058478404389bcba3f5e58e555ef0bb69511` |
| `openspec/changes/poc-to-target-cutover/native-action-design.md` | `dcd3c495b7b38757cba4d9392461cbcb82836f7a187fb8e178ebd6e4750e4f0a` |
| `docs/decisions/D066-ipc-and-original-design.md`（含 D108 条款） | `38884f1b6726ea6c435184c81a6b2a30235b2c8bf49a68515f44dc63a359722b` |
| `docs/decisions/D117-identity-and-credentials.md`（稳定 UserId / admission 边界） | `f23e599bca59e0a72c28c0da414b4c53d153c4b886ed3d54393809f7b0223c77` |

本轮先通过 Atlas `project(open)` 打开该checkout，再对六个指定 packaging 源文件作 file-scoped symbol search；Atlas结果限定于本地scope，物理路径/行号、消费者和SHA均以当前源码 `rg`/`nl`/`sha256sum`复核。仅写此ignored inventory；未运行 Cargo/test，未修改源码、权威文档、OpenSpec 或 Git。
