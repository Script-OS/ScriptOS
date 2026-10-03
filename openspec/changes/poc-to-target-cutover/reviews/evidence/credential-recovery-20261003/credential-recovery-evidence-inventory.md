# Credential C4 恢复证据索引

## 基线和范围

- HEAD：`e20740efc55f5a0ef5e3bed14fcf189632c7a6da`。
- 本索引聚焦 C4 Credential raw Head/journal 恢复、与 Identity 创建事件绑定、Native root Entry/Ready、启动期 raw/Identity/MM consumer contracts 及相关已有测试。Credential 是恢复控制面 consumer，不是本切片中的 authentication/enrollment provider。KDF执行、可信密码采集、verify/attempt journal、认证会话/admission仍属 C5；不把未实现能力判为 C4 缺陷。
- 行号是当前物理文件声明位置；函数/测试名索引本身不是执行证明。本轮没有运行 Cargo/QEMU。源码用于事实对照，不反向成为架构 authority；不从 Atlas 空 caller 结果推出全仓不存在。

## 权威与阶段边界

| 条目 | 定位与事实 |
|---|---|
| IDENTITY-1边界 | `openspec/changes/poc-to-target-cutover/plan.md:8048-8057`（heading实际在8048）仍将完整IDENTITY-1标为ACTIVE；C4恢复控制面、空库保持无用户且不签admission，C5才做可信seat首用户、authentication/admission。此处“ACTIVE”不是认证系统已完成。 |
| C4 task 5.1/5.4 | `openspec/changes/poc-to-target-cutover/tasks.md:466-481`记录C4十一根无用户准备；临时§145（`:480`）记录CredentialRecord/security profile codec完成但KDF/可信输入/认证运行留C5；临时§146（`:481`）记录enrollment单Head、完整history及双domain host crash corpus已做，但当时将当前resolver/raw/MM/stack/四root接线记为待完成。这些是日期快照。 |
| 5.5归属 | `tasks.md:614-615`的5.5是bootstrap assembler准备，不是Credential task。Credential在C4出口对应5.4及5.1合同/服务证据；不要把5.5的assembler门当Credential状态。 |
| 当前C4出口 | `openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md:25-37`将5.4列为严格恢复/关联一致性/Secret清理host证据及真实Identity/Credential root退出，无认证或默认用户；`:41-49`记录 Credential Native QEMU退出运行`exit-10-fixed-qemu-01`（Audit 376/375/1）；`:59-63`保留C5首次登录等边界。该记录是已有验收文件，不是本轮复跑。 |
| 架构决策 | `docs/decisions/D117-identity-and-credentials.md:9`划定 Identity与Credential责任分离、Credential保管verifier/epoch/rate-limit/session；`docs/decisions/D128-interactive-activation.md:9-19`区分机器启动与交互激活，并记C4无用户准备、首次enrollment/auth/admission移至C5。 |

## 源码与消费者映射

| 条目 | 当前物理声明/调用 | 实际索引范围 |
|---|---|---|
| CredentialRecord wire | `crates/shared/src/credential_record.rs:4-15, 20-74, 75, 136, 172, 217, 246`；256-byte record，parse/identity-creation关联、encode、同代successor及validate。 | 固定verifier字段/状态与跨Identity创建引用检查；codec不执行KDF、不签发session。 |
| Credential enrollment journal | `crates/shared/src/credential_enrollment.rs:8-46, 52, 90, 108, 114-210, 269`；160-byte journal、Head域、HistoryEntry和完整`check_history`。 | Prepared/Activated/Aborted历史及CredentialRecord、Identity CreationRecord关联；summary是enrollment链事实，不等于CryptoReady/session/bootstrap许可（契约见`credential-enrollment-journal-v1.0.md:62-83`）。 |
| Machine root/Handle/Ready合同 | `crates/shared/src/system_boot.rs:187-197, 242-250, 408-455, 505-526, 633-669, 738-769, 771-887`。Credential root index 9/role 10，StartAfter mask依赖Entropy与Identity；exclusive raw domain=3；C4 raw operation binding；入口`SOS.CRD.BOOT.v1!`，五槽ProcessSelf/Clock/raw client/MM client/Identity client，grant revision 1；raw与Identity profile key 1/2、各1页、operation budget 1、WriteTransferred/RW、terminal ReturnOnAnyTerminal，State 24页SystemSecret；ReadyContract domain实际为`ScriptOS Credential Recovery ReadyContract v2\0`。 | 五槽没有Credential provider Endpoint；调用资源为三服务client。源码Ready digest绑定角色/初始handles/rights/interfaces/operation sets、预算、记录尺寸、Head域、secret state页和两类window。 |
| 静态ELF producer | `crates/packaging/src/credential_root.rs:36-139, 195-260`；`build_credential_root_artifact`组装Ready digest、root ELF policy、credential mapping indices、bulk profiles及initial handle policies，之后重验工件。 | 离线产物profile producer；不能单凭producer断言运行入口完成。 |
| Kernel MM分类/Provider gate与C4 route | `crates/sos-kernel/src/memory_control.rs:1087-1120` `exact_credential_bulk_owner`按Credential root/role/Entry、两个profile key/client slot、page/mode/budget/deadline及owner mapping class选SystemSecret raw或Ordinary Identity；`:1123-1155` `exact_credential_bulk_provider`要求匹配raw-store或Identity provider root/role/Entry/interface/revision/opset；`:1258-1285`在映射派生前执行此精确gate；内嵌测试`:4369`。`crates/sos-kernel/src/boot_generation.rs:2162-2219` `credential_secret_bulk_windows_match_root`再核五槽初始意图、rights、两类profile及Credential存储mapping；内嵌测试`:5574 credential_secret_bulk_gate_requires_exact_raw_and_identity_inputs`。`production_runtime_c4.rs:9-68`选择Credential→raw/Identity client和两份operation子集；调用接线在`production_runtime.rs:1262, 1303-1304, 1605-1606, 3079-3080, 8096+`。 | kernel gate、route helper及已有host测试声明是源码/fixture证据；C4目标root退出另由下方C4 acceptance记录，均不证明C5登录/KDF。 |
| Native root Entry→recover→Ready | `crates/system-services/src/bin/credential.rs:49-131`；`credential_main`验证Entry/argv/NoEnvironment/absence provisioning及Process root role，取MM windows，构造SystemSecret历史状态，调用`credential_runtime::recover`，成功后才`boot_root_ready(credential_ready_contract_digest())`，然后idle SleepUntil。 | Entry是实际Credential root bin入口；源码没有Credential provider Receive loop。当前C4 guest根出口另见最终acceptance引用。 |
| 双源/MM恢复接线 | `crates/system-services/src/credential_runtime.rs:41-126, 128-157, 159-301, 303-318, 331-429, 431-457`；先独立Acquire key1 SystemSecret raw页、key2 Ordinary Identity页（MM请求ID 1/2；Pending原请求有界重试）；读取raw session及Credential Head，再由`RecoveredHistory::recover`顺Head读取Credential journal/record并通过当前Identity endpoint Describe/Resolve创建事件；比较整个恢复期间Identity Head/sequence/count；使用前有terminal/custody检查并zeroize各已归还页；Start描述符从Ordinary页Snapshot，调用后Take/Close。 | 这是C4恢复consumer接线；Identity只是resolver，raw-store domain 3提供本域对象，MM提供两类页。这里不实现Credential的入站认证服务。 |
| History核心 | `crates/system-services/src/credential_recovery.rs:12-13, 24-66, 69-115, 137-227, 229-255`；有界owned `RecoveredHistory`存储、失败invalidate/zeroize、按实际Credential Head回溯，在加载secret CredentialRecord前Resolve对应Identity事件，最后`journal::check_history`。 | 核心校验无法自证Endpoint来源；其Native adapter从raw实际Head和当代Identity endpoint提供source bytes。没有旧generation/缺失/坏hash/超预算转成空历史。 |
| C4 contracts | `docs/interfaces/service-protocols/credential-security-v1.0.md:72-116`定义Credential Entry、5 handles、domain 3、两类MM页、Pending retry与secret storage；`docs/interfaces/storage-formats/credential-record-v1.0.md:1-6, 48-85`与`credential-enrollment-journal-v1.0.md:1-32, 53-84`定义存储authority及其明确证据边界。 | 两份credential格式文档本文行数请按当前文件物理文本定位；本表精确关键章节见上述已读取行号。 |

## 文档与当前声明的确定性差异（仅索引，不裁决）

| 契约文字 | 当前实现声明/旁证 | 已有状态语境 |
|---|---|---|
| Ready domain版本 | `credential-security-v1.0.md:74-75`写 ReadyContract v1；源码`system_boot.rs:747-748`为 ReadyContract v2。该文档内部`:98`已称“Ready v2额外绑定”control staging key和480-byte snapshot上限，形成同文件版本投影不一致。 | 记录为协议文档与当前shared合同的版本差异，供主审统一文档投影。 |
| Credential业务调用期限 | `credential-security-v1.0.md:90-92`写业务call/cleanup grace各1,000,000 ticks；当前`system_boot.rs:652-654`为`CREDENTIAL_CALL_DEADLINE_TICKS=100,000,000,000`、idle sleep=1,000,000 ticks。故idle数值一致，调用期限不同；此处只比较 Credential 主调合同。 | `tasks.md:736`临时§422记MM阻塞/仿真驻留后获授权将窗口放大×100000；`:778-780`联合出口将仿真缩放常量定稿移交真机里程碑并以当前出口复核为准。C4 final acceptance明确C4出口，而不授权改动常量。不是据此判实现缺陷。 |
| Credential→raw与十一根接线状态 | `credential-security-v1.0.md:112-116`称完整generation准入仍待接线、SystemSecret bulk联合门只支持Entropy→rng、Credential→raw绑定/owner mapping/D90及十一根实际启动仍待5.6–5.8；`identity-and-credentials.md:112-115`称Credential journal/raw恢复仍接线；CredentialRecord格式`:3-6`也称真实服务恢复继续5.1/5.4。与本HEAD中`system_boot.rs:420, 429-455, 505-526, 633-669, 747-887`的domain3/role10/operation mask、Credential实际5-slot合同/secret+ordinary页/Ready v2，`memory_control.rs:1087-1155, 1258-1285`及`boot_generation.rs:2162-2219`的owner/provider双向精确class gate，`production_runtime_c4.rs:9-68`与`production_runtime.rs:1262, 1303-1304, 1605-1606, 3079-3080`的真实C4服务route，`credential_runtime.rs:52-69, 159-301`的双窗口/双source恢复consumer，以及C4最终出口`:30, 41-49`的Credential root QEMU退出记录存在当前接线状态差异。 | 仅标出这些“待接线”语句需按其段落语义与最终C4记录校准；架构文档建议范围限Credential段§2.25.3（`identity-and-credentials.md:86-115`），不复制为新的Identity §2.25.2/2.25.7条目。C4 root-death/D90出口已由最终验收`:41-49`记录；本索引未重演。剩余边界指真实非空verifier payload及C5 KDF/用户登录/verify/admission路径，不重新开启已完成的C4 death出口。 |
| provider/Entropy role | security profile `:76-84`称Credential无provider endpoint/无Entropy client，消费raw读取、Identity查询及MM bulk；当前五槽`:641-646`及ready preimage `:796-844`结构吻合，StartAfter mask `:247-248`另有Entropy/Identity依赖。 | 该条是边界交叉验证，不构成冲突：StartAfter对Entropy排序不等于持有Entropy调用handle或完成KDF。 |

## 既有测试声明与层级（本轮未执行）

| 测试文件/层级 | 可用声明（物理行） |
|---|---|
| Shared CredentialRecord wire/状态（Rust host单元） | `crates/shared/tests/credential_record.rs:57 independently_assembled_golden_record_parses`；`:107 encode_round_trip_and_empty_window_are_canonical`；`:205 window_boundaries_and_state_rules_are_enforced`；`:322 successor_state_matrix_and_immutable_revision_rules`。 |
| Shared journal codec（Rust host单元） | `crates/shared/tests/credential_enrollment.rs:30 independent_golden_round_trip_and_wire_bounds`；`:75 framing_tags_reserved_bytes_and_required_values_are_rejected`；`:101 phase_sequence_and_genesis_rules_are_enforced`。 |
| Identity交叉绑定（Rust host单元） | `crates/shared/tests/credential_identity_binding.rs:99 creation_phases_constrain_credential_association_without_activating_it`；`:126 exact_store_candidate_operation_and_created_tuple_are_all_required`。 |
| Boot合同与Ready digest（Rust host单元） | `crates/shared/tests/credential_boot.rs:12 credential_boot_contract_has_exact_five_handles_and_profiles`；`:48 credential_ready_digest_matches_independent_canonical_preimage`。 |
| Kernel Credential MM/profile gate（Rust host fixtures） | `crates/sos-kernel/src/memory_control.rs:4369 credential_bulk_gate_binds_raw_secret_and_identity_ordinary_profiles`；`crates/sos-kernel/src/boot_generation.rs:5574 credential_secret_bulk_gate_requires_exact_raw_and_identity_inputs`。这些host fixture断言owner/provider/profile组合门。 |
| Credential恢复核心（Rust host fixtures） | `crates/system-services/src/credential_recovery_tests.rs:218 complete_prefix_preserves_pending_terminal_and_capacity`；`:240 every_source_failure_erases_old_and_partially_written_secret_state`；`:305 head_budget_is_enforced_before_child_reads_and_never_returns_empty`；`:357 identity_store_event_and_snapshot_must_match_every_reply`；`:399 wrong_object_hash_lengths_and_corrupt_credential_fail_closed`。 |
| Runtime raw/Identity/MM adapter（scripted host fixtures） | `crates/system-services/src/credential_runtime_tests.rs:462 actual_descriptors_restore_empty_and_prepared_histories_and_erase_both_pages`；`:498 credential_raw_hash_and_identity_observation_errors_cannot_publish_recovery`；`:541 identity_timeout_and_close_errors_reap_same_invocation_and_reject_late_success`；`:585 failed_terminal_never_reads_or_scrubs_unknown_raw_owner`；`:717 mm_pending_is_bounded_same_request_and_each_window_has_distinct_binding`；`:763 failed_snapshot_erases_owned_control_metadata_without_starting_a_provider`。 |
| Artifact/profile（Rust host工件测试） | `crates/packaging/src/credential_root_tests.rs:47 credential_objects_bind_the_five_slot_consumer_and_both_classified_windows`；`:192 deployment_and_build_history_preserve_package_identity_but_bind_their_own_facts`；`:250 canonical_but_wrong_classes_and_profile_routes_fail_revalidation`；`:331 invalid_policy_and_inconsistent_original_objects_are_rejected`；`:377 formal_credential_elf_builds_the_complete_original_root_artifact`。 |
| 双domain durable模拟（host mount/raw-store fixture） | `crates/packaging/tests/credential_enrollment_durable.rs:317 both_heads_control_enrollment_abort_and_activation_across_all_credential_commits`；相应接口格式文档`:81-83`记64个Credential Head CAS中断快照以及Identity Head外的合法Created/Activated拒绝。该fixture不是QEMU真实磁盘测试。 |
| 目标机验收来源（非本轮运行） | `post-repair-acceptance.md:30, 41-49`将真实Native Credential root退出与C4 no-user消费列入出口矩阵；它不证明C5 KDF/登录。 |

## Atlas与复核说明

已按 Atlas skill 先 `project(open)` 当前工程，再限定到`credential_record.rs`、`credential_enrollment.rs`、`credential_recovery.rs`、`credential_runtime.rs`、`bin/credential.rs`、`system_boot.rs`、`credential_root.rs`逐文件 scoped search。多条查询返回空结果并带“focus file inventory”或“Full structural index already present”警告；仅`credential_main`和工件builder等有命中。所有行号、精确数值与函数关系均已用当前物理文件复核；Atlas旧/空结果不作为调用缺失证据，未执行全仓index。

## 输入 SHA-256

| 输入文件 | SHA-256 |
|---|---|
| `openspec/changes/poc-to-target-cutover/plan.md` | `bce78a9a0d663ba1bb4f757ac9b62ec694f005a146607b0c0c1fb7bab597975d` |
| `openspec/changes/poc-to-target-cutover/tasks.md` | `dfcac6da43b9304e567359896acc1bb3f4153ce96422708b35dada4d5777cb74` |
| `openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md` | `e0dd4ce2f4538de8239b745fb84d6f988eee08fb392054a4f320281fd2c6fbe6` |
| `docs/architecture/system-services/identity-and-credentials.md` | `aa256091aa3e816412fd6c38d3af198582386066da488b3151535aeca45faf1b` |
| `docs/decisions/D117-identity-and-credentials.md` | `f23e599bca59e0a72c28c0da414b4c53d153c4b886ed3d54393809f7b0223c77` |
| `docs/decisions/D128-interactive-activation.md` | `1b75aaf962d0b0d17db638911c7fcb3f07f3aaa04edfe24045e0d1b0d85a5c53` |
| `docs/interfaces/service-protocols/credential-security-v1.0.md` | `a0ef860f7133e13af4eefec94d2342483197992414b3d3e3c3752de57f36c368` |
| `docs/interfaces/storage-formats/credential-record-v1.0.md` | `f7a6e685d8b6af330104240024d729981c53e8042b76b259860bd51945d627f8` |
| `docs/interfaces/storage-formats/credential-enrollment-journal-v1.0.md` | `3aa04262a872cbd8a8092eea5cfc5d01f226e5aa3e7ca27bd6aa0c07bfea40ed` |
| `crates/shared/src/credential_record.rs` | `2d8789f503649a227999f08852d8d9e70589c6249c010d64f736d512c93d2033` |
| `crates/shared/src/credential_enrollment.rs` | `a0d423b9044a81d2400de45a0a4f6adf8c0bb28a1f030efd94d6898a615ed4bd` |
| `crates/shared/src/system_boot.rs` | `ce217221606418270a860ba1bc3ae7c5087fe0ad8e3f86a8574cc5ea364c8869` |
| `crates/system-services/src/credential_recovery.rs` | `04cae1982f3911dfabeb7d7f2d833d9609b1b20fcf73e5e3129f68bbe7d62073` |
| `crates/system-services/src/credential_runtime.rs` | `36171b7683bde0fd6b20ece0926156f17ff99003a6474f2b3990309e1e7d28d9` |
| `crates/system-services/src/bin/credential.rs` | `cdcc3de7decaa32d70a55808c54e4b6175cb53997a68695af28a96f61c3398c2` |
| `crates/packaging/src/credential_root.rs` | `67b70b922f7446e29a592977bc7f85fc65f0f2ac52b1d44215108d7b2ed1d15a` |
| `crates/shared/tests/credential_record.rs` | `92add02a63bffce5d16cafc1b2153d3d810b1d10a84c8187fe5733ba17809839` |
| `crates/shared/tests/credential_enrollment.rs` | `1303d3317b34a28d17099cccd16fa0d134d7a82bbac284227c5afd90ebab529c` |
| `crates/shared/tests/credential_identity_binding.rs` | `2c3d6f100215b00a6baf8a769d540b52a32470faf6f27c3fffe281f7b3f78db5` |
| `crates/shared/tests/credential_boot.rs` | `98ca973142e0b3c86a6394996687ea0d8df21bbb066f75545c417dd64618008d` |
| `crates/system-services/src/credential_recovery_tests.rs` | `3b91ca019d228e86950044d5e71bc88ebb6a655837eca4914f2b94e847e83ef4` |
| `crates/system-services/src/credential_runtime_tests.rs` | `ea5f1c4df504d677c542d2620e086e9d00486e0cf4906b52f40d1df1c8cd274a` |
| `crates/packaging/src/credential_root_tests.rs` | `0864ed0a9954600492527c09748e00d84c4025333754ecbaa166951827e6acb1` |
| `crates/packaging/tests/credential_enrollment_durable.rs` | `d4f374e64ad5af5244306803a32f8b389e94db6313ccf40db27ec9f569bd352f` |
| `crates/sos-kernel/src/memory_control.rs` | `8b28e227a9fff96cf6f34ac7a4e5b3a0459edbce9c86ee7b48afee7fa52d0b94` |
| `crates/sos-kernel/src/boot_generation.rs` | `93a869bba92c0b178baafe52b40104c497c91f3cf54d8e7dffeec39fdf5d780f` |
| `crates/sos-kernel/src/production_runtime.rs` | `c9d71ef72e8f04db9d10f4fc78f7658de84541728b7914dfefd7c8464c321226` |
| `crates/sos-kernel/src/production_runtime_c4.rs` | `e0b7dd4961e60a36c109b714a71f8582914f1be27b46f7b8054889c1d920ded7` |
