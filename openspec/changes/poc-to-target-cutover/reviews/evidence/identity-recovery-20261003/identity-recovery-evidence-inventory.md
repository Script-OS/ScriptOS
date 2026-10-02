# IDENTITY-1 C4 recovery/control-plane 证据索引

## 基线与边界

- 物理仓库 HEAD：`0694fc2cfc95a65788c031801b1a4e7c557d3f28`。索引针对该提交的当前工作树；下列条目只标识源码声明、调用关系和已有测试声明，不表示本轮执行了测试。
- 本切片覆盖 C4 已实现的 Identity 只读恢复与无用户控制面：严格记录 codec、完整创建历史校验、domain 2 原 Head 恢复、只读 IPC、实际 Identity Native 入口/Ready，以及 assembler 对恢复摘要的只读消费。C5 trusted seat enrollment、Credential/KDF/认证、User admission、membership 的后续变更和普通用户启动不是本索引所称的已实现能力。
- 文档条款是设计/契约 authority；源码只是对照事实，不能反向充当架构 authority。函数和 `#[test]` 声明行仅为可导航索引，不是执行证明。没有据 Atlas 空 caller 结果推断全仓无消费者，也没有作缺陷判定或全仓 absence 声明。

## Authority / task 状态定位

| 主题 | 文档依据（物理位置） | 与当前 C4 边界的对照 |
|---|---|---|
| IDENTITY-1 stage | `openspec/changes/poc-to-target-cutover/plan.md:8046-8057`：ACTIVE 仍是完整 IDENTITY-1；C4 只恢复控制面、空库不建用户、不签 admission；C5 才做 trusted local seat enrollment/auth/admission/初始 membership。 | 任务 ACTIVE 不代表整个 IDENTITY-1 的 C5 Required gates 已实现。 |
| Task 投影/历史记录 | `openspec/changes/poc-to-target-cutover/tasks.md:466-490`：第5节注明 C4 十一根无用户准备窗口完成；§141-144分别记录 UserRecord、创建日志、完整历史检查、Membership codec/创建绑定阶段；§148-150等“临时”记录保留其当时状态。 | 临时记录中的“仍待接线/不勾选”是历史快照；该文件开头声明的 C4 最终出口复核优先于旧投影。 |
| 当前最终 C4 evidence | `openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md:1-3, 11-21, 25-37, 59-63`：记录 C4 phase exit、新盘及同盘重启的两个真实 consumer；104B Identity 响应为 absent Head/sequence 0/users 0，assembler 读取准备输入后 Ready 已提交；5.4 明确没有认证或默认用户；C5 登录、shell、普通 Native 装配等仍未实现。 | 这是最终验收记录本身的陈述。本索引不独立重演 QEMU/验收命令。 |
| Read-only recovery contract | `docs/interfaces/service-protocols/identity-recovery-v1.0.md:1-17, 35-65, 87-122`定义 DescribeRecovery/ResolveCreation，不创建用户、不激活 membership、不认证/签 admission；domain 2完整 Head/history恢复、错误不能变 NotFound，Created计数不等于已认证用户数。 | 合同只定义窄恢复查询；它不是 admission API。 |
| 历史与membership合同 | `docs/interfaces/storage-formats/identity-creation-journal-v1.0.md:9-25, 34-56, 98-136`定义单Head、Prepare/Created/Aborted与唯一提交点、完整历史恢复；`identity-membership-v1.0.md:1-7, 53-71`规定只有Created纳入Head后初始Prepared membership随用户生效，后续变更另属后续设计；`identity-user-record-v1.0.md:10-25, 68-74`规定UserRecord不独立证明用户已提交/可登录。 | 持久历史中的 Created/UserRecord/初始 membership 是历史事实；不能据此宣称当前认证、admission或membership管理已完成。 |
| 旧状态文字的边界 | `docs/interfaces/service-protocols/identity-recovery-v1.0.md:130-157, 197-207`和`docs/architecture/system-services/identity-and-credentials.md:304-307, 334-339`保留临时§148-153等叙述，其中一些明确写实际Endpoint/MM/Entry/Ready或四domain/十一根仍待接线；与当前最终 C4 记录及 `plan.md:8048-8050` 的状态投影存在时态差异。 | 暂不把历史临时段落当当前实现状态；完整记录此语义边界供主审判断是否需要有限的状态文字回填，不提出修复或缺陷结论。明确的无用户/C5待办仍与最终证据相符。 |
| Identity recovery 量化条款对账 | 契约：`identity-recovery-v1.0.md:71`规定 Buffer attachment `operation_budget_ceiling=0`，`:161-166`规定call 2,500,000 ticks、Receive/raw request 1,000,000 ticks，`:191` Ready domain v1。物理声明：`crates/shared/src/identity_service.rs:155`编码 attachment ceiling=1，测试 `crates/shared/tests/identity_service.rs:207`断言1；`crates/shared/src/system_boot.rs:612-616`声明Receive/raw window=100,000,000,000、call deadline=250,000,000,000；`:631` Ready domain v2。 | 作为待统一合同投影的精确差异索引，不判实现缺陷。既有任务记录§310（`tasks.md:701`）记 host ceiling 0→1；§422（`:736`）记仿真等待时间后将授权窗口放大×100000；§438/出口（`:778-780`）将仿真常量定稿移交真机里程碑，并强调不改已授权常量。C4 最终出口见 `post-repair-acceptance.md:1-3, 11-21, 37`。协议规范与 architecture §2.25 的有限修正提案由主代理负责。 |
| 重复审计边界 | `openspec/changes/poc-to-target-cutover/reviews/20261003-namespace-identity.md:39-48`已讨论 assembler Entry/普通用户 activation 的边界及 namespace/assembly identity措辞。 | 本索引不重复审计该 namespace 主题，只引用 C4 Identity 恢复链。 |

## 实际声明与入口索引

| 主题 | 物理声明/调用点 | 可复核事实范围 |
|---|---|---|
| UserRecord严格记录 | `crates/shared/src/identity_user_record.rs:17-47, 53, 106, 131, 153`；parse/encode/successor/validate。 | wire与相邻修订约束；codec本身不产生认证或admission。 |
| Creation事件与完整历史 | `crates/shared/src/identity_creation.rs:13-68, 74, 122, 165, 203-271, 358`；`CreationRecord::check_user_record`、`HistoryEntry`、`check_history`。 | history checker接受完整 entries 和独立 expected store/Head等输入进行语义关联；不是磁盘reader。 |
| 初始 membership | `crates/shared/src/identity_membership.rs:6-62, 68, 116, 141`；解析/编码/结构验证。 | 144-byte记录及 rights/state 形状；被创建历史绑定时才体现初始创建候选。 |
| Recovery IPC wire | `crates/shared/src/identity_service.rs:11-34, 41-83, 118, 169-195, 227, 260-328`；Query/Request decode与canonicality、Reply encode/decode、Observation encode/parse。 | 两项 query 描述、104B header/max observation和 transport envelope；shared wire parser不认证 endpoint或证明Head。 |
| Machine合同投影 | `crates/shared/src/system_boot.rs:86-105`列C3/C4 root数和C3 MM operation mapping；Identity boot constants/profile/ready digest相关声明须以物理位置检索（当前文件SHA列于下方）。 | 作为静态machine projection/boot合同索引；不单独证明运行中的实际来源验证。 |
| Recovery核心与caller policy | `crates/system-services/src/identity_recovery.rs:64, 76, 90, 157, 161, 202, 209, 233, 265`；`RecoveredHistory::recover/summary/reply`、`CallerPolicy::new/authorize`、接收请求reply函数；`reply_to_recovered_history:284`。 | `recover`接收独立的实际Head观察与`read_object`回调，沿Head反向读取原journal、UserRecord及可选membership bytes，再按旧到新交给`check_history`完整检查；CallerPolicy按绑定来源/角色授权，query reply在本地history上构造窄响应。 |
| 原store恢复adapter | `crates/system-services/src/identity_raw.rs:33, 49, 55, 131`；`recover`/`recover_with`及失败投影。`identity_runtime.rs:25-96`有原raw window获取入口。 | 从本代原raw domain/session/Head和claimed对象构成history；会话/Head/读取错误使旧恢复状态失效，不作为空库。这里索引的是代码声明，不是重新验证硬件来源。 |
| 实际Identity service entry | `crates/system-services/src/bin/identity.rs:49-133`；`identity_main`校验启动上下文、恢复后Ready、再进入Receive循环。模块接线见 `crates/system-services/src/lib.rs:32-35`（身份模块声明）。 | 当前生产bin入口的源码调用顺序；受最终C4实际验收文档另行报告。 |
| Receive/copy/reply生命周期 | `crates/system-services/src/identity_runtime.rs:98-209`；`receive_and_serve`、`receive_with`、`commit`。Receive后先授权caller，再在本地history/output数组中查询并编码；仅Success结果才调用当前`DescribeLocalWindow`，验证窗口后copy。NotFound及其它错误状态不触及mapped output，之后沿已接收调用提交reply。 | provider adapter 的当前源码路径；不能只由host fixture等同于目标机执行。 |
| assembler只读消费者 | `crates/system-services/src/assembler_identity.rs:49-203`；`describe_recovery`/内部调用、query/窗口验证及Invocation收尾。 | 只读取DescribeRecovery摘要；不调用ResolveCreation、不创建User、不授予LaunchAuthority。真实C4 consumer观测另见出口记录。 |
| Identity工件构造 | `crates/packaging/src/identity_root.rs:35-88, 193+`；`build_identity_root_artifact`及machine boot profile输出。 | 构造身份root工件与静态profile；不能据此推断用户激活。 |

## 既有测试声明（均未在本轮运行）

这些位置的 `#[test]` 声明提供不同层级的可用回归入口。测试名只索引其fixture/source断言主题，不能据名字推断覆盖真实Native状态机或QEMU行为。

| 分组/层级 | 测试声明（精确名与物理行） |
|---|---|
| Shared格式与历史逻辑（Rust host fixture） | `crates/shared/tests/identity_user_record.rs:106 independent_golden_decodes_and_round_trips_exactly`；`:352 successor_checks_the_complete_four_by_four_state_matrix`；`:381 successor_requires_strict_increment_and_immutable_creation_provenance`。`identity_membership.rs:101 independent_golden_decodes_and_preserves_exact_wire_image`；`:189 both_principal_shapes_and_all_states_are_structurally_valid`；`:211 rights_require_known_bits_and_at_least_one_grant`。 |
| Shared creation history（Rust host fixture） | `crates/shared/tests/identity_creation_history.rs:166 complete_abort_then_bootstrap_and_managed_creation_history`；`:190 head_prefix_order_and_budget_are_independently_required`；`:257 bootstrap_token_cannot_be_reused_after_abort`；`:272 managed_token_is_bound_to_creator_user_but_not_process_or_workspace`；`:303 bootstrap_after_managed_abort_is_rejected_by_complete_history`；`:325 creator_must_be_created_and_names_are_only_reserved_by_created_users`；`:414 initial_membership_must_match_the_exact_creation_candidate`。 |
| Shared recovery wire/boot projection（Rust host fixture） | `crates/shared/tests/identity_service.rs:93 request_operations_have_exact_receive_shapes_and_direct_sender`；`:143 request_canonicality_rejects_buffer_event_offset_and_trailing_words`；`:174 descriptor_wire_shape_and_output_atomicity_are_strict`；`:261 reply_success_lengths_and_provider_errors_are_canonical`；`:313 reply_transport_delivery_and_attachment_shapes_are_strict`。`identity_boot.rs:24 identity_boot_contract_has_five_dense_fresh_typed_handles_and_exact_rights`；`:68 identity_raw_read_operations_are_exactly_the_three_read_only_operations`；`:84 identity_invocation_rules_round_trip_the_exact_canonical_profiles`；`:159 identity_ready_digest_matches_an_independent_complete_preimage`。 |
| System service adapter（host scripted fixtures） | `crates/system-services/src/identity_runtime_tests.rs:125 provider_copies_only_encoded_prefix_after_current_window_check`；`:152 authorization_precedes_history_and_mapping_and_missing_event_never_writes`；`:176 rejected_windows_do_not_write_and_late_reply_cancellation_is_terminal`；MM helper `:333 mm_pending_retries_same_request_and_deadline_but_close_failure_prevents_retry`、`:366 mm_rejects_wrong_owner_window_and_provider_denial_after_closing_invocation`。 |
| 原raw recovery adapter（host scripted fixtures） | `crates/system-services/src/identity_raw_tests.rs:232 successful_call_uses_exact_descriptor_and_one_invocation`；`:250 timeout_reaps_original_invocation_and_discards_late_success`；`:320 failed_take_and_failed_cleanup_wait_never_read_owner_or_keep_previous_history`；`:352 missing_head_is_empty_but_session_and_head_errors_invalidate_recovery`；`:415 body_echo_and_complete_object_binding_reject_partial_or_corrupt_output`；`:466 native_reader_fetches_original_history_and_never_turns_missing_or_bad_object_into_absence`。 |
| Assembler消费者（host scripted fixtures） | `crates/system-services/src/assembler_identity_tests.rs:259 unaligned_owner_or_zero_ticks_stops_before_any_call`；`:299 empty_library_is_rebound_to_the_independent_expected_store`；`:339 occupied_library_is_observed_without_resolve_or_user_creation`；`:359 unavailable_is_not_an_empty_library_even_when_the_window_holds_a_header`；`:377 not_authorized_does_not_parse_the_owner_window`；`:394 timeout_reaps_the_same_invocation_and_does_not_parse_the_owner`。 |
| Packaging（host artifact fixture） | `crates/packaging/src/identity_root_tests.rs:44 identity_artifact_rechecks_four_object_digests_and_exact_machine_shape`；`:128 deployment_metadata_changes_do_not_change_package_identity`；`:146 malformed_policy_and_inconsistent_artifact_facts_are_rejected`；`:202 formal_identity_elf_is_checked_when_explicitly_supplied`。 |
| 非测试声明的独立运行证据 | `post-repair-acceptance.md:11-21`叙述 clean final gate、新盘与同盘重启 consumer；此为文档记录的真实验收，不由上述host测试替代，也不是本轮执行。 |

本索引仅定位既有测试声明；本轮没有执行测试。独立执行清单与运行日志由主审另行保全。

## Atlas与物理复核方法

Atlas 已先对项目执行 `project(open)`，随后限定到 Identity 相关文件进行 scoped search；其结果出现旧结构缓存（例如 `identity_recovery.rs` 的 `reply_to_recovered_history` 显示旧行16）以及“Full structural index already present”提示。故本表行号以当前checkout的物理 `rg`/`nl` 结果为准；Atlas空结果只表示该次scoped索引未返回，不代表源码无调用者。未触发全仓索引。

## SHA-256 清单

下列哈希是当前HEAD对应工作树中逐个读取输入的 SHA-256。清单共30个输入文件；不包含本库存自身。

| 输入 | SHA-256 |
|---|---|
| `openspec/changes/poc-to-target-cutover/plan.md` | `d50cefe8ff09373785a0686f99545955f1524a70390e12e6223f14e284b1794d` |
| `openspec/changes/poc-to-target-cutover/tasks.md` | `dfcac6da43b9304e567359896acc1bb3f4153ce96422708b35dada4d5777cb74` |
| `openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md` | `e0dd4ce2f4538de8239b745fb84d6f988eee08fb392054a4f320281fd2c6fbe6` |
| `openspec/changes/poc-to-target-cutover/reviews/20261003-namespace-identity.md` | `9cebe54a5529b4ed1e3752532be536b668da8f0e3fad6f5af89377d6d926ce7b` |
| `docs/architecture/system-services/identity-and-credentials.md` | `aa256091aa3e816412fd6c38d3af198582386066da488b3151535aeca45faf1b` |
| `docs/interfaces/service-protocols/identity-recovery-v1.0.md` | `fa7d13b6ca9a353a5f5dbe0f6ec24aebe31967016ff444ce943a1149f422a314` |
| `docs/interfaces/storage-formats/identity-user-record-v1.0.md` | `7d0dba57da8db23c2e8dc2a60d8753608f4aaf57bd23c0c308dac23330e6edf2` |
| `docs/interfaces/storage-formats/identity-creation-journal-v1.0.md` | `492176da06d68dee375505da32981b36721ed4cfb8a722d5cefe48f0143c9b8f` |
| `docs/interfaces/storage-formats/identity-membership-v1.0.md` | `a83bfb444004dfc8e849a5249ef5cd75530dc3d543350ff09a2b7eeb52c7370a` |
| `docs/decisions/D117-identity-and-credentials.md` | `f23e599bca59e0a72c28c0da414b4c53d153c4b886ed3d54393809f7b0223c77` |
| `crates/shared/src/identity_user_record.rs` | `ddd985bacec144f8ae4d2938dc3105499add26cc98984c095e70360c62009497` |
| `crates/shared/src/identity_creation.rs` | `a4b9c0a20d1efddebab003922eb88cb5a0c18ee52c0f8af03f25b174793e3fe7` |
| `crates/shared/src/identity_membership.rs` | `dd1cacf724fd98f1e6bfb9fd449bd114b358a2da34da1acf77ff0c83cf78745a` |
| `crates/shared/src/identity_service.rs` | `97bc10acb816d3cb648dcb2bdf6a6314aef747255253a37c60565d2caee5cf12` |
| `crates/shared/src/system_boot.rs` | `ce217221606418270a860ba1bc3ae7c5087fe0ad8e3f86a8574cc5ea364c8869` |
| `crates/system-services/src/identity_recovery.rs` | `dff1865eb1e32f2207923cc30d8bd35f0d18ee76de3d4749c1dd841dfba2341f` |
| `crates/system-services/src/identity_runtime.rs` | `b29fd81aa21b2fe7934a7e1d7394b97afcd135752cee6aed9f3e3b81db956a68` |
| `crates/system-services/src/identity_raw.rs` | `e126344574becc2991ac40627133ec4a2a0a0d61b30942af02ca71da06016675` |
| `crates/system-services/src/bin/identity.rs` | `ba84cef28d5bcaffc05483f2d3bdda8dd9d954d59bd9771e8c6bf2289ad38d4c` |
| `crates/system-services/src/assembler_identity.rs` | `3ce73067f65bbc7c3679947c3d5f873559fbab158d3b47d651a08182f7dbd692` |
| `crates/system-services/src/identity_runtime_tests.rs` | `40df6130bb505d152e5766681310a7e2da1ea5ab541902de6499f07ca37ec294` |
| `crates/system-services/src/identity_raw_tests.rs` | `84a9e8c732cb078f5ed51a4d433937c80c14838d95c2b1465a625a66f06a53a5` |
| `crates/system-services/src/assembler_identity_tests.rs` | `603518c966b1ad02ba2c70c3c7e0c68db1605b730e00cb2c6934657a7ea5c9a3` |
| `crates/packaging/src/identity_root.rs` | `fdb727d13e876d7c3375ae04a7f608c23013afd62497b58815120f78d9451f54` |
| `crates/packaging/src/identity_root_tests.rs` | `f87c9071a157525072bb206d97255131368b48481dd0ea1025d76c597e89824f` |
| `crates/shared/tests/identity_creation_history.rs` | `696fba8cca100a41d289d3588873911bb3bc8c1f7c3a15b14d206ade2369e745` |
| `crates/shared/tests/identity_user_record.rs` | `def59194b688c10e9929c671ae889cc6ad922a1a73f60fd3863649c9c26be7da` |
| `crates/shared/tests/identity_membership.rs` | `6bb11b0e7c8ed146cef013fc538aff4cf51c1e6ab58ff25e5b6ced432726364f` |
| `crates/shared/tests/identity_service.rs` | `e4e99c6c394b36296e24a7579fea65ad31ce468218ed8070795ad9deed296291` |
| `crates/shared/tests/identity_boot.rs` | `e504e0ec7e86a2df1e7517238a75bca36fcd79600a28a47c82202c894900ef1c` |
