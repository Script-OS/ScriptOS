# 原 B3 peer Endpoint 准备与 typed 回收

本片父提交为 `5b03eed76ce2823a0c2da707434468c788ad3bab`。仅关闭原3.1.5：receiver-local initial Endpoint 准备、原BootStaged/本侧Start分类与typed回收。原3.1仍开放。signed kind11/subset 与联合source校验沿[前一静态合约](20261007-b3-initial-peer-import-contract.md)。

## 原 owner 与检查门

`EndpointArena` 增加 `M1SystemImport`，复用同一ObjectRef命名空间、revocation/refcount与ObjectAccess。记录原local BootGeneration/root/handle/real draft Process、signed intent/subset/plan digest；不复制完整120B parent身份，不另造provider Process、FIFO、WaitSource、PublicationPermit或registry。factory以原source-owning transaction核同bundle/trust/plan/root/handle/attempt/physical slot/source lease及NORMAL workspace/actual draft context，所有可失败检查先于唯一Arena写入。准备不依赖本侧Live/Frozen或SYSTEM provider Ready。

原materializer将它交给原PreparedBootInitialHandle与本地deadline/grant ceiling，原boot requirements同时计local provider与独立peer对象；resident receipt在原staged journal中核distinct ObjectRef，本地provider/client aliases只计一次。`endpoint_count`仍是原local publication/permit journal。原Start/abandon/PM-loss先核exact identity，再把peer分类为非本地provider；local route/receive/Wait/queue/publication/provider-death仍拒绝peer。

原complete handle cleanup与PM-start-failed child normalization分别核peer的generation/root/handle/owner/plan与完整references，全部fallible preflight先于table/permit消费。typed handback释放末引用后推进slot generation，在实际RawHandle24-bit上限退役。旧local Endpoint按u32MAX退役的审计债务另归原3.1.6，不混入本片。

## 最终来源

每个source-v1/v2/v3/v4各668声明输入完整保留，final5owned Rust逐byte等于source-v4；三项规范文档、tasks与本记录单独固定。最终所有来源map/hash与实际CargoJSON、stdout/stderr/RC均在archive。以下是final5owned Rust；test-only visibility/helper沿原formal fixture复用。

| Repo path | bytes | SHA256 |
|---|---:|---|
| `crates/sos-kernel/src/endpoint.rs` | 171687 | `5a3a2e179cced8e7134350389ad241034fd1b1aef439eba946daa59465c4a963` |
| `crates/sos-kernel/src/boot_generation.rs` | 923609 | `0ab0749cf8f14185ee556f247f4bd49c47bc875c4bf29e517d2d9eb71ee8277d` |
| `crates/sos-kernel/src/boot_materializer.rs` | 506752 | `2bb5244bb7d04ca1b2bd925cbde2f6b4f30a32934bc10ac079389b724145fab5` |
| `crates/sos-kernel/src/formal_bootstrap.rs` | 77796 | `de9670642a5bd43a3ed9eb4dca0687bf2d8ae47dc5611a7d0372060aa3fd53c0` |
| `crates/sos-kernel/src/formal_bootstrap_tests.rs` | 47577 | `c2fd05943a0f2474d912d7ef8111911103435e942793aff6d2f5f3a56e9f68ec` |

原formal fixture扩充签名Root2 local Package-interface provider及Root3 local client alias，同时保留Root3 peer import；它是synthetic NORMAL-shaped host policy/receipt。Root2不是实际NORMAL Audit的生产服务实现，explicit M1-local receipt不证明native HiveBase来源。四根原image每根3 mappings/7 resident pages，实际derive12objects/28pages；import stream1542words=12336B，页对齐4pages，32 resident backing slots来自28+4。没有提高production capacity。

## 实际执行

| Gate | Actual result |
|---|---|
| M1 kernel lib，source-v4 | RC0，1220pass / 0fail / 4ignored |
| Default kernel lib，同source-v4 | RC0，1080pass / 0fail / 4ignored |
| ScriptOS Native RV64 JSON SoS release lib，同source-v4 | RC0，实际fresh=false compiler artifact |
| OpenSpec strict | 最终validate receipt另附 |

所有Cargo由本片owner串行执行，独立target、jobs2/incremental0/offline，项目nightly2026-07-20。没有重复构建未修改的shared/packaging/HiveBase。M1二进制 `kernel-dev-v4-sos_kernel-14dd7214168af4f6`：56698328B，SHA256 `e4e1a4b533bd02590d455fc0313a6003aaaf6b7aed32ef130f0127378ae9c2a1`。

Default二进制 `kernel-default-v4-sos_kernel-957326320654e415`：44391336B，SHA256 `6951c8e7f91b58b5567dbd9cfbb870a2fa94f1949167d079b477b7a64fd2b198`。

实际Native库23326132B，SHA256 `e26c26b9b69839150b9fd79ae233e06147c8281d8ebd9be2af28f0a55c071db5`。保留实际rlib/rmeta/d、Cargo记录及LLVM输出。

review agent NoCargo/NoRustc直接运行上述final M1二进制，9新控制+6既有对照共15distinct exact，每项RC0、1pass/0fail/0ignored，声明668输入与5owned Rust前后稳定、streams逐hash验证。final exact结果JSON SHA256 `4b17cb50085ec05fe38b344207d55dfeadb2f96fd842f9f9346f029fc8dd00bf`；最终独立报告固定后存archive。

新增9项：

- `endpoint::tests::boot_peer_import_stages_and_aborts_with_no_provider_or_wait_capacity`
- `endpoint::tests::boot_peer_import_cannot_enter_local_route_receive_publication_or_provider_death`
- `endpoint::tests::boot_peer_import_rejects_foreign_draft_and_reference_drift_before_handback`
- `endpoint::tests::boot_peer_import_last_generation_retires_and_reference_overflow_is_effect_free`
- `boot_generation::tests::four_root_peer_producers_stage_then_normalize_and_rollback_before_any_start`
- `boot_generation::tests::four_root_peer_provider_and_import_are_reclaimed_after_pm_start_failure`
- `boot_generation::tests::four_root_peer_import_starts_after_original_provider_ready_but_remains_unroutable`
- `boot_generation::tests::four_root_unstarted_peer_import_can_be_abandoned_after_mm_ready`
- `boot_generation::tests::four_root_pending_peer_import_is_swept_by_pm_termination`

四根两normalization控制都先retain peer制造hidden reference，整批回收在消费provider permit/table前拒绝且健康/journals/stamps保持，再释放extra reference并完成typed回收。staged case实际跨resident receipt而停在SourceReleasePending，随后原D130归还12objects/28pages；PM failurecase实际Frozen ack后deadline拒绝，原非PM provider+peer normalization/D130保持Unhealthy。post-MM三个控制实际PM Ready、MM handoff/adoption/Ready、Root2 provider Start/Ready，再做Root3 Start、abandon或PM pending child sweep。PM loss保留已Live provider的原D90责任，不能声称它被pending-child cleanup关闭。

既有6项对照：

- `endpoint::tests::boot_publication_permit_is_sealed_from_exact_unpublished_draft_and_abortable`
- `capability::tests::boot_staging_needs_no_source_table_and_aborts_or_publishes_exactly`
- `boot_generation::tests::production_resident_commit_and_freeze_reach_roots_materialized`
- `boot_generation::tests::pm_start_recheck_failure_is_terminal_and_publishes_no_auxiliary_authority`
- `boot_generation::tests::post_mm_root_start_uses_ledger_and_authority_owned_producer_sets`
- `boot_generation_ledger::runtime_gate_tests::pm_termination_after_mm_start_failed_still_sees_exact_pm_and_cleans_pending_child`

## 失败记录与测量边界

- v1实际编译RC101：新增test缺extern std、Rights没有BitOr；保留源/diagnostics，没有testexe通过事实。
- v2实际suite1216pass/1fail/4ignored：扩充fixture后Root3 slot1已是有效local EndpointClient，peer门实际OperationDenied；旧反例预期StalePermit，后段reference-drift未执行。独立dev exact诊断5pass/1fail同样保留。
- v3实际RC101：新增Start fixture的PM Ready沿用旧Ready digest，原exact gate返回InvalidReadyReceipt；unwinding再次触发原live materializer Drop保护，suite中止。v4改读同blueprint四个exact ReadyContract，复用原host live-fixture ManuallyDrop习惯并在实际MM commit后正常Drop。生产Ready/Drop门没有放宽。
- 首次Native命令误带HiveBase-only formal-boot feature，Cargo编译前RC101；正确SoS features formal-m1,c4-memory-import重跑RC0。首次独立size probe误将Cargo-only -Zjson-target-spec传rustc，RC1；修正后两probe均RC0。v2解码器遗漏IR printable ASCII `<`，production size0是后处理错误；原IR未改，v3另立完整8byte解码结果。

实际RV64编译库的size constants读回：父5b03与final均ProductionEndpoints15360B、queue1 slot208B、queue64 slot960B，IR完全一致，未增加原Arena容量。LLVM实际单函数frames：bootstrap2144/2016/2016、source/ledger initial approval448/320、is_boot_provider0均与父库相同。generic materializer/factory没有单独emit frame，不能以库编译或上述数值代签完整kernel ELF/call-chain/startup stack/BSS/9+4物理resource freeze；仍归原2.3资源总项。

本片不产生Wired payload、runtime export/admission、foreign SealedCaller、目的端Invocation/Buffer mint或双端RPC。operation subset/initial Invoke ceiling不代签Live provider policy、caller/charge/Audit/budget、Raw domain、cancel/unknown/peer-death/D90。原B3后续、实际NORMAL4 producer、唯一kernel pair/source、resource freeze与两guest保持开放。

## 归档与磁盘

archive与manifest将按每个实际member的bytes/hash/mode及内部hardlink验证，保留以上失败输入、最终binary/Native artifacts、实际logs和独立review。归档完成后，仅删除本片 `/tmp/scriptos-b3-peer-endpoint-target-20261007`，验证evidence与target无inode交叠，逐项核evidence删除前后不变。foreign WIP/index/target与前片frozen evidence不归本片清理。最终archive SHA/清理receipt在外部checkpoint记录，避免向已冻结archive追加内容。
