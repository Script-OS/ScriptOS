# MM registry / runtime 覆盖盘点（候选路径）

## 基线与边界

- 当前 HEAD：`97f75de53c3f031a45dcbeb44e1a8cbebe27ac0a`。
- 本文是四份既有报告与当前物理源码的只读覆盖对照，只列尚未在这些报告中具体展开的小路径候选。函数和 `#[test]` 声明行号用于定位，不证明执行、目标构建或完整覆盖；本轮未运行 Cargo/测试。
- 工作区存在并行 M1 OpenSpec 文档修改，本轮没有触碰它们。没有使用空 caller 查询推断全仓无调用。

## 已有报告的覆盖边界

| 报告 | 已有索引主题（本轮不重复扩展） |
|---|---|
| `anonymous-operation-evidence-inventory.md` | 匿名 reserve/preserve/decommit/release operation journal、ACK/high-water、HS workspace lease 与 C4 operation 表。 |
| `fault-dispatch-evidence-inventory.md` | FaultDispatch、SYSTEM MM fault receive/reply policy、匿名 fault target/installed accounting，以及 D90 freeze/PagerDead/D130 reservation。 |
| `vm-mapping-evidence-inventory.md` | VmCore mapping/unmapping/protect/root/ASID，以及 lifecycle AddressSpace D90 reclaim 与 VM host fixtures。 |
| `mm-handoff-evidence-inventory.md` | BootMemoryImport 到 MM Candidate/Active、Start/Armed、temporary import window、Ready composite、boot materializer shadow retire。 |

## 尚未由上述报告具体展开的路径候选

| 候选小路径 | 当前物理入口 / 状态点 | 既有声明测试（均未执行） | 边界说明 |
|---|---|---|---|
| Ready 后普通 SYSTEM MM request 到 runtime reservation 的生产接线 | `crates/system-services/src/bin/memory-manager.rs:283` `serve_system_memory`：Receive 后调用 `authorize_system_memory_request`，按请求分派 Reserve/Release/Pinned DMA/Bulk；`:378` `receive_system_memory_request`；`:632` `handle_reserve`；`:656` `handle_acquire_pinned_dma_window`；`:698` `handle_acquire_bulk_buffer_window`。Registry `crates/system-services/src/mm_registry.rs:653` `authorize_system_memory_request`、`:695` `driver_dma_window_target`、`:715` `bulk_buffer_window_target`。 | `mm_registry.rs:2812` `system_memory_gate_rejects_disallowed_operations_without_reservation_mutation`；`:2860` `system_memory_gate_rejects_identity_drift_only_after_rebinding_both_subject_fields`；`:2929` `system_memory_gate_validates_phase_envelope_and_per_root_policy_shape`；`:2135` `caller_identity_is_derived_from_the_active_boot_root_and_then_bound`。`memory-manager.rs` 此 binary 未定位到相应 host `#[test]`。 | 这条是 post-Ready 的普通 request authorization/dispatch。Handoff 报告覆盖启动导入与 Ready；fault 报告覆盖 fault/匿名路径，不等于该 SYSTEM MM ordinary IPC route 的运行证据。生产入口有 `target_os="scriptos"` 条件，本轮未构建目标 binary。 |
| Device layout reserve/project/replay 与 pinned/bulk publication | Registry `mm_registry.rs:800` `prepare_degraded_device_layout_reservation`、`:948` `prepare_degraded_bulk_buffer_window_reservation`、`:1129` `commit_device_layout_projection`、`:1149` `commit_bulk_buffer_window_publication`、`:1185` `abort_runtime_layout_projection`；生产 `memory-manager.rs:632–653` `handle_reserve`、`:656–695` `handle_acquire_pinned_dma_window`、`:698` 起 `handle_acquire_bulk_buffer_window`，经 `reconcile_or_project` / `invoke_memory_control` 接入 MemoryControl。 | `mm_registry.rs:1940` `runtime_projection_abort_release_and_generation_reuse_are_atomic`；`:2251` `bulk_reservation_uses_provider_layout_and_replays_one_published_buffer`；`:2334` `definitive_bulk_projection_abort_restores_the_exact_owner_request`；`:2366` `runtime_reservation_budget_is_generation_wide`。 | 候选限于 post-Ready 的非匿名 device/bulk runtime ledger 与 kernel projection。匿名操作 journal 和 kernel VM/device PTE transaction 已由其他报告涉及；不把它们合并成同一个路径。 |
| Release observation → kernel ACK → MM 本地记录/usage 回收 | `memory-manager.rs:827–902` `handle_release` 先观察 kernel layout phase；`:905–934` `complete_released_layout` 在 kernel 已 Released 后 `prepare_device_layout_release`，调用 ACK，再 `commit_runtime_layout_release_after_ack`。Registry `mm_registry.rs:1220` prepare、`:1302` commit、`:1334` `runtime_layout_count`、`:1386` `runtime_layout_release_target`；本地 virtual-page usage 的加减位于 `mm_registry.rs:1207–1210,1313–1323`。 | 仍由 `mm_registry.rs:1940` runtime projection/release 流 fixture 为主；`:2251` bulk publish/replay fixture；`:2366` generation-wide reservation budget fixture。MM bin 本身无对应 `#[test]` 声明定位。 | 报告之间已有 anonymous Release/ACK/tombstone 与 bulk teardown 的邻接证据；此候选专指普通 device reservation 的 observe/cancel/release-ack 两侧次序及 MM local accounting 回收。未据相邻 fixture 推断生产二进制路径执行。 |
| D90 后 completion tombstone acknowledgement 与 Process slot 重用 | `crates/sos-kernel/src/lifecycle.rs:19959` `completion_record`、`:19964` `completion_acknowledged`、`:19988` `acknowledge_completion`；`:20000–20027` 验证精确 Process generation/exit，推进 acknowledged bit。D90 AddressSpace reclaim 属 vm-mapping 报告已覆盖范围，本候选只取 Process completion record 生命周期。 | `lifecycle.rs:26155` `completion_ack_gates_reuse_and_is_exactly_idempotent`；`:26287` `acknowledged_completion_requires_exact_vacant_predecessor_for_reuse`；`:26408` `max_generation_completion_ack_retains_retirement`。这些测试名声明覆盖 ACK、slot reuse 与 MAX generation retirement 的 host fixture 状态。 | Fault 报告索引 D90 freeze 与 IPC/device closure；VM 报告索引 AddressSpace reclaim。此处补充的是退出完成记录在 trusted owner ACK 后对 Process 槽复用/永久 retired 的局部路径，不重复前述两类 teardown。 |

## 输入 SHA-256

| 读取输入 | SHA-256 |
|---|---|
| `crates/system-services/src/mm_registry.rs` | `a4eb0ac6849453da543c09aa17b5ae052bdcb53db9d2a5d664741ebbb4613344` |
| `crates/system-services/src/bin/memory-manager.rs` | `ee0dba40c1e8871680af214e05ac2526d273e7460df6030ec331b2ce1928a76c` |
| `crates/sos-kernel/src/lifecycle.rs` | `6ed0760758eb861d07e60d391e2477b568b91b7ed231aaf893a330d82aacdc92` |
| `anonymous-operation-evidence-inventory.md` | `9561fb31fe1e7e17f4d7b59833b00951c46eb89cbde8c4e7074779bee59c3709` |
| `fault-dispatch-evidence-inventory.md` | `3d7b81ead3389a719dd0e1264066958399b59a5f52a2c378d6e72218ac754c4d` |
| `vm-mapping-evidence-inventory.md` | `0b6ebf55c757b6a07730d6fe10f591de66af076187fdecb45d745741efb8b784` |
| `mm-handoff-evidence-inventory.md` | `d1a1dad72a2fdfcd0699bf5523ea5249eb55c112651f3cace8c579211ba38dad` |

Atlas 已先 project(open)，再对 `crates/system-services/src` scoped 查询 `MmBootRegistry`（complete local hit）；对 kernel 的 `commit_retire_registry` 查询为 partial closure，仅用于符号导航。上表行号均以本 checkout 的物理源码 `rg`/`nl` 复核。所有 coverage 对照限于列出的四份报告与本轮读取范围，不声称全仓穷尽。
