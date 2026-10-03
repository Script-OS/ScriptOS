# MM BootMemoryHandoff / import window / Ready 证据索引

基线按 root 给定为 `1d2d4685bdfa3e247ba9655633e3e24a280a23a6`；本轮未运行 Git/Cargo/test，也未修改 tracked source/docs/OpenSpec。索引只记录物理函数和测试声明，不代表其执行结果；Rust 源码不是架构 authority。

## Authority 与边界

- 当前规范边界见 `docs/architecture/kernel/address-space-and-memory.md:70–88`：MM Ready 时 handoff 接管 registry/accounting、materializer bootstrap shadow 退役；import window 是只映射给 exact MM 的 RO+NX transport projection，关闭需 PTE 与 resident-hart fence，失败后保持机械关闭并作 exact-idempotent 重试。
- `docs/architecture/execution/startup-and-exit.md` §2.18.5（标题行 1069；handoff/import window 细节集中在 1889–2003）定义 opaque boot state、MM StartCommit 后 Armed binding、temporary import stream、whole-window close/scrub/recycle 及 final Ready gate。
- `docs/architecture/system-services/memory-service.md:1246–1318` 明确 `BootMemoryHandoff` 是一次所有权转移；它在 StartCommit 前绑定 generation/MM/handle-table snapshot/registry digest，真实 StartFact commit 才 Armed。MM 私有 registry prepare 后，整窗 PTE/fence close、exact backing scrub/recycle 完成，最终不可失败 gate 才提交 registry ownership、materializer retire、handoff consume、MemoryControl activate、ledger fact 和 MM Ready。
- D127 定义 `MemoryControl` 是 Ready 后独立的运行期 capability，并引用 D115 联合 Ready gate（`docs/decisions/D127-memory-control-authority.md:45–63`）。MM-2/D115 相关 OpenSpec 计划记载在 `openspec/changes/poc-to-target-cutover/plan.md:3422–3429,3473–3479,4549–4569`；其中临时日期 checkpoint 与当前规范/实现分开阅读。该切片不据 plan 旧 checkpoint 推断当前执行。

## 主题映射（11 项）

| 主题 | authority / task 对照 | 当前物理实现声明与路由 | 可定位的既有测试声明 |
|---|---|---|---|
| 1. one-shot handoff 对象、Prepared 与 handle-table binding | §2.18.5；MM-2/D115 计划 3473–3479 | `BootMemoryHandoffAuthority::mint` 250、`commit_initial_table_binding` 303；materializer `prepare_boot_memory_handoff_handle` 3372 起；`HandoffSlot` / phase 定义 29 起。Boot initial table producer 将专属 source kind 路由到专属 authority（`boot_materializer.rs:3697–3911`）。 | `boot_memory_handoff.rs:1197` `unarmed_and_wrong_binding_are_rejected_without_mutation`；`retain_is_denied_and_exact_release_advances_generation` 1302。均为 `#[cfg(test)]` 状态 fixture 声明。 |
| 2. exact StartFact 才 Armed | §2.18.5 handoff auxiliary gate；D115 joint activation | `preflight_arm` 383、`commit_arm` 427；`armed_fact` 475。`BootGenerationMaterialization::start_mm` 5355，`finish_mm_start` 5528 起负责 MM start 流；actual `StartFact` 与 permit 绑定后再推进 handoff。 | `actual_start_fact_sequence_is_bound_only_by_commit` 1221；`production_pm_ready_then_mm_start_arms_handoff_without_activating_memory_control` (`boot_generation.rs:18441`)。后者是 host production-shaped authority fixture，不是硬件运行。 |
| 3. bounded canonical import stream 与 temporary window 构建 | `address-space-and-memory.md:80–88`；`memory-service.md:1280–1294`；MM-2 plan | `BootMemorySubstrateStream`/`materialize_next_import_window` (`boot_materializer.rs:2661–2705` 起)；`BootImportWindowAuthority` phase enum `boot_import_window.rs:59–80`；`begin` 402、`reserve_next_page` 427、`bind_reserved_page_backing` 504、`resume_page_vm_binding` 568、`publish_bound_page` 615、`seal` 673。该路径将 transport page、AddressSpace/GVA 与 binding digest 交给既有 VM/resident authority。 | `boot_import_window.rs:1880` `sealed_window_is_ro_nx_late_bound_and_closed_before_recycle`，单一长 host fixture 声明，包含 PagesLive/Sealed/Armed/Closing/Closed 阶段观测。 |
| 4. ImportWindowDescribe 只提供 exact MM 的只读描述 | `memory-service.md:1304–1310`；§2.18.5 handoff IPC 段 | Production dispatch `production_runtime.rs:7241` → `BootRuntime::dispatch_import_window_describe` 2259；内部 exact operation/shape、current BootRoot identity、type-32 HandleTable resolution 与 grant/revocation 检查在 `boot_runtime.rs:2427–2471`；window 描述还重验 Armed object/StartFact（`boot_import_window.rs:766–783`）。实际 MM `mm_main` 调 `import_window_description` 并映射 described RO range (`memory-manager.rs:129–154,208–214`)。 | 此 inventory 未将单独 dispatcher 的 source search 结果当作 route 执行证明；直接相关的 window binding 状态覆盖在 `sealed_window_is_ro_nx_late_bound_and_closed_before_recycle`。 |
| 5. MM 独立解析并持有 Candidate registry | `memory-service.md:1254–1277,1308–1318`；D127/D115 ownership 分界 | `memory-manager.rs` 中唯一 `static REGISTRY: RegistryCell` 84；`mm_main` describe→verify→`registry.stage`→Ready 循环→`mark_ready`→`serve_system_memory` 129–198；`private_registry` 202–204。`MmBootRegistry::stage` 482–597 做容量/记录/layout extraction 后写入 owned arrays，最后相位成为 `Candidate`；`mark_ready` 601–610 将 Candidate 变 Active。Registry phase enum `mm_registry.rs:60–64` 只有 Vacant/Candidate/Active；与 kernel window 的 Closing/Closed 不同。 | `mm_registry.rs:1866` `candidate_owns_records_and_activation_is_monotonic`；`capacity_failure_is_effect_free_and_final_registry_is_not_a_stream_shadow` 1913；`runtime_projection_abort_release_and_generation_reuse_are_atomic` 1940。均是文件内 host unit fixture 声明。 |
| 6. 带 exact identity 的 import prepare/retry | `memory-service.md:1254–1277`；§2.18.5 joint Ready gate | `commit_boot_memory_handoff_and_mm_ready_outcome` 5872–5938 先形成 admission/ledger preflight，再进入 `prepare_mm_ready_until_closed` 6035。首次 `prepare_import` 后保持 typed plan；重试 request 必须与保存的 exact request 相等（6070–6095）；gateway retry 也逐项比较同一 request（6075–6089）。 | `production_mm_ready_activates_root_pinned_memory_control` (`boot_generation.rs:18628`)；测试通过 kernel fixture 的 production-shaped MM Ready 路径，不是实际 MM bin/guest执行记录。 |
| 7. Armed→ClosePrepared 的整窗关闭预检和 abort | `address-space-and-memory.md:82–88`；`memory-service.md:1266–1302` | `BootImportWindowAuthority::prepare_close` 1053 起为整个页面前缀准备 lifecycle close gate、resident retire、每页 `PreparedPageUnmap`；准备失败由 `abort_prepared_close` 1474 恢复 reservation/Live 相位，成功后 `commit_close` 1515。`commit_root_detach` 1315 是 root-detach 分支入口。 | `sealed_window_is_ro_nx_late_bound_and_closed_before_recycle` 的 ClosePrepared、abort/commit 断言（fixture 主体 1880 起，阶段断言约 2150–2238）。 |
| 8. PTE clear、translation fence、resident attachment detach | `address-space-and-memory.md:80–88`；`memory-service.md:1292–1302` | `commit_close` 1545–1573 对每页消费 unmap token 并调用 `commit_boot_import_window_page_unmap`，保存 closure fact；随后整窗 close，才 `commit_boot_transport_detach`，相位转为 `Closing`。注释把 exact resident-hart translation closure 放在 scrub 前。 | 同上 window state-machine fixture；它不是 hart/QEMU 实际 shootdown测量。 |
| 9. Closing 中 exact scrub/recycle，Uncertain 只接原请求 | `memory-service.md:1268–1302`；`address-space-and-memory.md:86–88` | `prepare_mm_ready_until_closed` 6122–6159 只遍历 Closing pages，使用 `scrub_request(index)`；resident scrub Retry 必须保留 `retry.request()==request`（6131–6145），然后 exact receipt 做 `prepare_recycle_page`/`commit_recycle_page`。window 的 scrub request 1577、recycle prepare 1594、commit 1624：每页 recycled 后整窗才 Closed。Import gateway Retry 同样要求 `retry.request()==request`（6079–6089）。 | `sealed_window_is_ro_nx_late_bound_and_closed_before_recycle`；这是状态 fixture 的声明，不等同于未测 transport/HS 行为。 |
| 10. Closed-only Ready tail：registry、shadow、handoff、ledger、Ready | `memory-service.md:1254–1302`；D115 计划 3473–3479 | `commit_mm_ready_after_closed` 6166 起创建最后 ledger plan；不可失败 `commit_mm_ready_tail` 6217–6246 按顺序 `gateway.commit_import`、`commit_retire_registry`、`handoff.commit_import`、MemoryControl activation、`ledger.commit_mm_handoff_ready_into`。生产调用链 `production_runtime.rs:11350–11400` → `BootRuntime::commit_production_mm_ready_outcome` (`boot_runtime.rs:1550–1617`)。 | `boot_memory_handoff.rs:1257` `import_operation_is_authority_derived_and_commit_permanently_stales_object`；`production_mm_ready_activates_root_pinned_memory_control` (`boot_generation.rs:18628`)；`production_mm_ready_wakes_exact_pm_wait_once` (`boot_generation.rs:19024`)。均为 host fixture 声明。 |
| 11. kernel shadow retire 与终止 Candidate retirement | `address-space-and-memory.md:70–78`；`memory-service.md:1271–1277`；D127 terminal lifecycle | 正常 tail 的 `commit_retire_registry` 6692–6799 清理 BootRootMaterializer mappings/pages/objects/window 等 shadow。MM terminal 路径另有 `prepare_terminal_registry_retirement` 6535、`prepare_start_failed_registry_retirement` 6602、`commit_terminal_registry_retirement` 6661–6688；已存在的 private import candidate 走 `gateway.retire_import(candidate)` 后再清 kernel shadow。 | 相关状态测试可复核 handoff terminal/ready tests 及上述 production MM fixture；未将它们概括为 terminal全图/真实服务故障注入覆盖。 |

## 当前生产层与证据层级

- kernel 侧 `ProductionBootMemoryImportGateway` 是 kernel-private token adapter：`boot_runtime.rs:3257–3292`。其 `prepare_import` 检查 nonzero digests/counts 后构造 move-only `PreparedBootMemoryImport`；`commit_import`/`retire_import` 消费 token。它不复制用户态 registry；用户态 MM 的 actual private registry 是 `memory-manager.rs` 的静态 `REGISTRY`，在 MM Ready 成功回复后调用 `mark_ready`。
- Shared parser 与界限 helper 在 `crates/shared/src/boot_memory_import.rs` 及 `crates/system-services/src/lib.rs:177–215`；后者的 shape/error tests 是 parser/helper host tests，不是生产 ELF。
- 既有测试声明层级：kernel handoff/window 和 `boot_generation.rs` 项目测试是 host state fixture；`mm_registry.rs`/shared decoder 测试是 host parser/registry fixture。它们均没有由本轮执行。`memory-manager.rs` 的 `#[cfg(target_os = "scriptos")] mm_main` 是源代码调用路径定位，本轮未编译/运行目标 bin。没有 ELF、raw image、QEMU 或硬件 evidence。
- Atlas 操作按 skill 先 open，再限范围 search。精确单文件查询 `BootMemoryHandoffAuthority`、`BootImportWindowAuthority`、`MmBootRegistry` 返回 complete local structural hits，分别在物理文件约 218、332、432 行；`BootMemoryImport` 范围查询返回 partial closure。先前宽范围 query pending/过期无结果，故这里依赖物理 `rg`/`nl` 行号；不把空 caller 或 partial search 当作全仓 absence。
- 本切片只索引给定源码/文档及相关测试声明；不推定全仓没有其他调用者、不重开 boot-precontent backing cleanup、VM、StartStack 或 C5 durable-audit 议题，也不作架构裁决。

## 输入 SHA-256

| 读取输入 | SHA-256 |
|---|---|
| `docs/architecture/execution/startup-and-exit.md` | `26ce1cb7e4a8bfbb26bcd5983bff10dedb746e961dd1244f7d1d0d4506cf2e35` |
| `docs/architecture/kernel/address-space-and-memory.md` | `2530b010fb942ca9be47ae93de5c6b8c7cec99ee5b048fe2633560cfac8f7acb` |
| `docs/architecture/system-services/memory-service.md` | `5681df668b914208c7c071eddb045d74de41a688e81661f80eeab5e3e795c5d7` |
| `docs/decisions/D127-memory-control-authority.md` | `54348e2ae57fb8d840c4864d226d2e6cbc918caeece9d329ab3042b7995b42ae` |
| `openspec/changes/poc-to-target-cutover/plan.md` | `710f571cccb304c3769cffb89adc511853d2ff45ca92cee00df67949b6b85a96` |
| `openspec/changes/poc-to-target-cutover/tasks.md` | `dfcac6da43b9304e567359896acc1bb3f4153ce96422708b35dada4d5777cb74` |
| `crates/sos-kernel/src/boot_materializer.rs` | `c034470556a15d14ce27f31f1c702b5a6846ca29667e882422040c8c1bb9e32c` |
| `crates/sos-kernel/src/boot_import_window.rs` | `50261f0905658025209973c9163771e82ef37382bf22a96007118ce35dacc20a` |
| `crates/sos-kernel/src/boot_memory_handoff.rs` | `117a9f1617e4701a3cb1e969cef265618e1d555af6c555b6f0924f6cb6ae51ba` |
| `crates/sos-kernel/src/boot_runtime.rs` | `2956cbffb3774ffc2bbde01c106d5d15e9e9b6320492310d764082fd02a604f1` |
| `crates/sos-kernel/src/production_runtime.rs` | `c9d71ef72e8f04db9d10f4fc78f7658de84541728b7914dfefd7c8464c321226` |
| `crates/sos-kernel/src/formal_runtime.rs` | `87e0f85c54d8baaea5242ee486de31ad733c36200da4980e148d684f72d37a65` |
| `crates/sos-kernel/src/boot_generation.rs` | `93a869bba92c0b178baafe52b40104c497c91f3cf54d8e7dffeec39fdf5d780f` |
| `crates/sos-kernel/src/boot_generation_ledger.rs` | `e5ee533089256e5d770497428dd3e2fb1f9f9908798c8e4455b2709908d88bdd` |
| `crates/system-services/src/mm_registry.rs` | `a4eb0ac6849453da543c09aa17b5ae052bdcb53db9d2a5d664741ebbb4613344` |
| `crates/system-services/src/bin/memory-manager.rs` | `ee0dba40c1e8871680af214e05ac2526d273e7460df6030ec331b2ce1928a76c` |
| `crates/system-services/src/lib.rs` | `5d4d6b49bcc8b65bce9bc1c7ede22f46b3029bf0894348226fbfe03608b329ae` |
| `crates/shared/src/boot_memory_import.rs` | `791f20f1bcdb2657633410ca7148fcc70cac152b7cc5fce3dce7eb8784a52f8a` |

## 补充：profile 数值与顺序条款的物理对账定位

以下是给后续规范对账使用的并列索引，不构成架构裁决或缺陷判定。

- `crates/shared/src/boot_memory_import.rs:20–47` 按构建 feature 选择 import revision/domain：`c4-memory-import` 选择 revision 6 / `SOSMMI6`、header 38 words、root payload 19 words；未启用该 feature 的 profile 选择 revision 5 / `SOSMMI5`、header 24 words、root payload 16 words。record header 3、object/page/bulk payload 52/24/16 words 为共用常量。这里是编译配置选择，不是运行时 fallback。
- `crates/shared/src/system_boot.rs:3070–3079` 的 profile 条件断言给出最大值：未启用 C4 为 37,448 words / 299,584 bytes；启用 C4 为 65,158 words / 521,264 bytes。该 C4 数值使用当前 profile 的 2,048 resident-page ceiling；不应沿用 C3 的 1,024 页上限推算。此处索引的是源码断言声明，未执行测试。
- 文档对照：`memory-service.md:1320–1354` 仍把“当前唯一 storage revision”写为 SOSMMI5，并按 1,024 页给出 37,448 words / 299,584 bytes 上限（详见 SHA 表）。与当前 C4 profile 数值的差异交由独立规范对账处理；本 inventory 不裁定哪一 profile 应作为文档上下文，也不把文档漂移判作实现缺陷。D113 `docs/decisions/D113-startcommit-wire.md:63–67` 明确要求在全部 exact scrub receipts 核对后才推进 resident generation。
- 顺序定位：`memory-service.md:1296–1302` 同样规定整窗 PTE/translation 先关闭，全部 receipt 只读预检通过后统一消费 attachment 并推进 generation。当前源码可定位到 `boot_materializer.rs:6122–6153` 的逐页 scrub→prepare recycle→commit recycle 循环，以及 `boot_import_window.rs:1622–1644` 的单页 commit 和“全部页 Recycled 才 Closed”状态更新。此处只并列记录规范与实现的位置，保留给独立对账，不推论执行效果或架构结论。

补充读取 SHA-256：

| 读取输入 | SHA-256 |
|---|---|
| `crates/shared/src/boot_memory_import.rs` | `791f20f1bcdb2657633410ca7148fcc70cac152b7cc5fce3dce7eb8784a52f8a` |
| `crates/shared/src/system_boot.rs` | `ce217221606418270a860ba1bc3ae7c5087fe0ad8e3f86a8574cc5ea364c8869` |
| `docs/decisions/D113-startcommit-wire.md` | `ada4550ddf0de95501b3b7b333a41b9b7c90def6cdd1490a4f0bdfb5480dd904` |
