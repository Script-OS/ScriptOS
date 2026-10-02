# 普通 Start 事务证据索引

固定基线 HEAD：`26aa067de78622aa2dd4a8bd7a39d118f4b781ba`。范围限于普通（Assembler issuer）StartPrepare、StartStageHandles、StartCommit 与 StartPermit abort/close；不展开 D90 或 BootGeneration 事务。本文仅建立 authority/task → 当前源码声明、正式路由与测试声明的定位索引，不作缺陷判定。所有测试均只按声明索引，本轮没有运行 Cargo 或测试。

## 读取文件 SHA-256

| 输入 | SHA-256 |
|---|---|
| HEAD commit | `26aa067de78622aa2dd4a8bd7a39d118f4b781ba` |
| `docs/decisions/D113-startcommit-wire.md` | `ada4550ddf0de95501b3b7b333a41b9b7c90def6cdd1490a4f0bdfb5480dd904` |
| `docs/architecture/execution/startup-and-exit.md` | `26ce1cb7e4a8bfbb26bcd5983bff10dedb746e961dd1244f7d1d0d4506cf2e35` |
| `crates/sos-kernel/src/lifecycle.rs` | `6ed0760758eb861d07e60d391e2477b568b91b7ed231aaf893a330d82aacdc92` |
| `crates/sos-kernel/src/capability.rs` | `e396ea60de149df903606b0f26c53e685a6120cc63d96a0e656b363efc962e2e` |
| `crates/sos-kernel/src/trap.rs` | `f2297521b35dd1f47818f8f430a2c1440ce045f8efd2a88dd8c84857e7bc6d56` |
| `crates/sos-kernel/src/proc.rs` | `99e98ee760ee376aa5e1b9ed6f8e47582c9bd5394836641f73caccc48935cce3` |
| `crates/sos-kernel/src/production_runtime.rs` | `c9d71ef72e8f04db9d10f4fc78f7658de84541728b7914dfefd7c8464c321226` |

## Authority/task → 物理机制与测试索引

| 主题 | 契约与源码定位 | 测试声明及证据层级 |
|---|---|---|
| 普通启动契约与阶段边界 | D113 `D113-startcommit-wire.md:10`：scoped `LaunchAuthority`、Move-only `StartPermit`，StartPrepare派生身份并绑定 sealed-unbound AddressSpace，StartCommit发布 Process/AddressSpace/Thread，重复提交幂等，commit前 Close=abort；同条指向 startup-and-exit §2.18.3 与 ABI §4.3。`startup-and-exit.md:354-378` 列 assembler→MM sealed AS→StartPrepare→StartStageHandles→StartCommit次序及两级（调用deadline与authority ceiling）检查职责；`:599-618` 列 StartCommit重查与唯一发布点；`:627-633` 列 prepare后取消/commit拒绝及 Move/Delegate rollback契约。 | 这些是文档authority/task定位，不是源码或运行证据。 |
| StartPrepare descriptor、authority gate 与 AS Move | `lifecycle.rs:23107` `parse_start_prepare_words`；`:13606-13620` `start_prepare`入口；`:13621-13674` 解码、Assembler issuer、ABI/class、draft budget、authority deadline/revocation epoch上下文与launch唯一性检查；`:13675-13728` exact未借用AddressSpace Move、seal/launch/assembly/pager mode与entry/stack/TLS mapping generation检查；`:13729-13760` Process/Thread/Permit/source table容量预检；`:13805-13874` 之后才调用production launch slot reservation并提交AS所有权、Prepared Process/Created Thread/Prepared permit、caller ProcessHandle与StartPermit，以及budget/high-water。 | `lifecycle.rs:28119` `start_prepare_installs_process_and_permit_handles_and_binds_address_space`；`:28296` `start_prepare_failure_is_atomic_and_restores_address_space_handle`；`:28359` `abi_mismatch_is_rejected_at_prepare_and_leaves_no_state`；`:28421` `launch_operation_id_must_be_unique_in_authority_scope`；`:28455` `ordinary_start_prepare_cannot_mint_a_boot_service_set_permit`；`:36515` `prepare_after_authority_revoke_is_rejected_and_atomic`。均为 lifecycle host fixture（含 NoopPublication/FakeObjects），不是 production运行。 |
| StartStageHandles、coordinator pin 与批次原子性 | `lifecycle.rs:13877-13890` 声明允许 Move/Delegate、拒绝 Borrow、支持分批累积；`:13891-13956` exact prepared permit、coordinator binding、source pin预检、authority generation/resource budget及attachment/slot形状门；`:13957-13981` 调 `capability::prepare_initial_handles_at`，成功后才 pin permit并绑定coordinator/累计staged预算。`capability.rs:618-639` `preflight_pin_start_permit` 检查 source table中唯一可见的 exact permit；`:641-654` commit pin；`:658-672` terminal unpin。 | `lifecycle.rs:28544` `start_stage_handles_rejects_borrow_duplicates_and_bad_slots`；`:28618` `start_stage_handles_accumulates_and_failed_batch_is_atomic`；`:28693` `first_successful_stage_pins_exact_coordinator_until_terminal_abort`。host fixture。 |
| InitialHandle escrow、reservation、发布与 abort helper | `capability.rs:1436-1457` 长期 InitialHandle Move/Delegate规则及普通prepare helper；`:1459-1482` `prepare_initial_handles_at`；`:1491-1500` 共用reservation内部入口；`:1519-1569` StartPermit下Borrow/DelegateExact拒绝、source唯一性与StartPermit移动限制；`:1645-1703` Delegate先retain并支持失败前缀release，随后Move source进入Escrowed、target进入不可见Reserved；`:1706-1740` `abort_initial_handles`/只读 preflight；`:1742-1805` 不可失败 rollback恢复Move原slot/generation、清理target reservation并release Delegate retain；`:2130-2161` `preflight_initial_handles`重查staging对象的revocation/grant/deadline；`:2163-2223` `publish_initial_handles`转target Occupied并消费Move escrow。 | 与上述 staging fixture共享；另有 `lifecycle.rs:28201-28256` 在 `start_commit_publishes_initial_handles_and_goes_live` 中观察Move source与发布target；`:28641-28657` 在失败Delegate retain时核对原有staging与source。host fixture，不是ObjectAuthority production事件。 |
| StartCommit preflight gate | `lifecycle.rs:15345-15359` `start_commit_preflight`契约及入口；`:15360-15429` exact source-table permit、Consumed幂等、ordinary issuer与coordinator pin；`:15430-15527` Prepared process/AS mutation状态、authority generation/revocation/deadline/ABI/class、AddressSpace ownership与layout、production reservation重查，定位permit后的内在失效走terminal abort；`:15528-15558` staged grant全量重查及digest；`:15560-15588` sequence溢出与satp preflight；`:15590-15615` 捕获不可失败提交plan。 | `lifecycle.rs:29202` `permit_commit_after_authority_revoke_is_terminal_abort`；`:29248` `permit_commit_after_revocation_epoch_bump_is_terminal_abort`；`:29265` `permit_commit_after_deadline_is_terminal_abort`；`:39165` `start_commit_recheck_rejects_pager_binding_drift`。host fixture。 |
| StartCommit infallible publish / replay | `lifecycle.rs:15618-15630` `commit_start`接口；`:15631-15680` 接收preflight plan、发布InitialHandles并解除pin、递增commit sequence、构造StartFact；后续 `:15700-15750` 闭合AddressSpace/permit事实并调用Process/Thread publication。`route_start_commit:25217-25263` 检查canonical形状，单一路由内紧接preflight与commit。 | `lifecycle.rs:28191` `start_commit_publishes_initial_handles_and_goes_live`；`:28258` `empty_handles_still_go_live_with_domain_only_digest`；`:28278` `duplicate_commit_returns_original_start_fact`。host lifecycle fixtures。 |
| 显式 Close与terminal abort | `lifecycle.rs:14042-14068` `close_permit`：Prepared调用`abort`，Consumed/Aborted幂等返回；`route_close_start_permit:25265-25310` 在authority处理后关闭caller permit observation，且不走generic close。`:15753-15785` `abort`按Process状态选择Prepared abort；`:15788-15870` preflight核实exact permit、coordinator pin、staging数量/source与AS mutation idle；`:15873-15927` commit rollback恢复Move、unpin、释放launch slots、标记StartFailed和permit Aborted并归还staging预算。Commit重查失效由 `terminal_abort:20266-20285` 进入相同abort路径。 | `lifecycle.rs:29131` `precommit_close_is_idempotent_abort_and_restores_exactly`；`:29189` `postcommit_close_releases_observation_only`；`:36479` `staging_and_commit_on_aborted_permit_are_rejected`；formal route `:38149` `formal_route_close_start_permit_pre_and_post_commit`。host fixtures。 |
| 正式trap路径与production publication表 | 本 checkout 没有 `crates/sos-kernel/src/runtime.rs` 这一物理路径（由 `rg --files` 核对）；实际调用链落在 `trap.rs:541-560` 的 decoded `CapInvoke`→`formal_cap_invoke`路由，`:624-640` 取得caller、exact Process HandleTable及 `proc::life_authority()` 后调用 `dispatch_formal_cap_invoke`。`lifecycle.rs:24936-25000` 按LaunchAuthority/StartPermit operation分发；`:25075-25144` StartPrepare route；`:25146-25215` stage route；`:25217-25263` commit route；`:25265-25310` Close route。`proc.rs:1150-1166` 定义真实容量绑定的 `ProductionLifeAuthority` 与单一访问点，并明确源码注释记载“formal trap 路由已接线”，但普通 production输入源未接入前没有 ScriptOsNative 进程凭旧世界事实铸造；`:1213-1270` `ProductionProcessPublication::reserve_launch_slots`绑定 exact generation的真实Process/Thread槽及reservation；`:1273-1301` commit reservation/WaitCore preflight；`:1303-1380` commit Thread trap frame/ready queue及Process Live；`:1427+` release reservation。`production_runtime.rs:3591` 定义runtime aggregate；`:3684` `lifecycle_ptr`投影其lifecycle authority，由 `proc.rs:1166` 使用。 | `lifecycle.rs:37948` `formal_route_launch_transaction_end_to_end`；`:38063` `formal_route_rejects_noncanonical_start_attempts_before_mutation`；`:38149` `formal_route_close_start_permit_pre_and_post_commit` 使用 `FormalObjects`、`NoopPublication` 等host fixture。它们索引formal typed route/state fixture，不证明此trap/真实scheduler/production输入组合已在硬件运行。 |

## Deadline 边界观察

源码物理比较为：调用级 `validate_start_operation_request:25075-25088` 在 request clock epoch不匹配或 `request.deadline.ticks < now.ticks` 时拒绝；LaunchAuthority本身在 `start_prepare:13659-13664` 与 `recheck_authority_scope:20288-20324` 以 `now.ticks > scope.deadline.ticks` 拒绝。因此等号边界在这些比较里被允许。当前 formal route host fixture的 `cap_invoke_request:37888-37911` 设 deadline为 `(50,3)`，`formal_route_launch_transaction_end_to_end:37948-37979` 用 `now=(50,3)`成功；`formal_route_rejects_noncanonical_start_attempts_before_mutation:38063-38145` 覆盖更早ticks和错误epoch。该authority fixture的 LaunchAuthority ceiling 则是 `fixture_scope:25718-25733` 的 `(100,3)`，不是等号测试。`openspec/changes/poc-to-target-cutover/plan.md:4416-4420` 明确记录 2026-08-31 的 absolute-deadline 等号边界 Architecture debt：WaitCore 使用 `now >= deadline`，kernel-local StartPrepare/StartCommit 等 launch request gate 使用 `deadline < now`；后续独立机械切片要把所有 request-side “尚未到期”统一为 `now < deadline` 并补等号测试，且不能只改 formal dispatcher 而遗漏 generic launch。此处仅索引既有计划文字，不作本轮实现/缺陷裁决。formal route fixture 的 `(50,3)` 等号成功观察是 request deadline；LaunchAuthority ceiling `(100,3)` 是另一字段/机制，并非该等号 fixture。

## Atlas 与证据层级说明

已先 `project(open)`，再对 `lifecycle.rs` 中 StartPrepare/StartStageHandles/StartCommit/abort及 `crates/sos-kernel/src` 做限定scope search。Atlas命中lifecycle声明，但宽 `src` 搜索因 closure boundary返回 partial、Start abort及 pinned/escrow scoped query没有返回相关事实；随后用物理 `rg`/`nl`核对实际位置、consumer和行号。这里按实际路径解析调用链为 `trap.rs`→`proc.rs`→`lifecycle.rs`，并引用 `production_runtime.rs` 的aggregate投影；不使用Atlas empty caller/search推断没有production consumer，也不把不存在的 `runtime.rs` 路径替换成猜测文件。

本 inventory只索引普通Start切片与测试声明。没有运行Cargo/test；host fixture、正式trap源码接线和production publication实现是不同证据层级，不据声明索引作执行证明。只新增本ignored inventory文件，不stage/commit，不修改源码、规范或OpenSpec。


## 有限边界索引：版本常量与 request deadline gate

以下是本轮追加的有限物理定位；“冲突”只描述不同输入的字面/实现版本值，不裁决应改哪一方。

| 主题 | 契约/源码物理定位 | 证据类别 |
|---|---|---|
| LayoutMappingSet 版本 | D125 `D125-machine-generation-manifest.md:548-550,582-584` 与 `boot-bundle-v1.1.md:408-412` 写 v6/class；当前 `lifecycle.rs:23524,23540-23552` 的 `layout_mapping_digest` 实际哈希域为 `ScriptOS LayoutMappingSet v6\0` 并编码 security class。Native ABI v8.1 `native-abi-v8.1.md:881,909-916` 与 v9.1 `native-abi-v9.1.md:881,909-917` 写 v7 且称唯一实现格式；ABI v10.0 `native-abi-v10.0.md:7-11` 对未列章节引用 v9.1。以上定位呈现版本常量不一致，不在此决定修复方向。 | 规范文字与当前源码常量；不是执行证据。 |
| Startup ABI revision | `startup-and-exit.md:620-624` 写首次 entry 的 Startup ABI revision 1；`crates/shared/src/startup_abi.rs:11` 定义 `STARTUP_ABI_REVISION: u16 = 2`；Native ABI v9.1 `native-abi-v9.1.md:1405-1417` 写寄存器 `a2` low 32 为 revision 2。这里仅记录文档与共享常量/另一规范条款的值差异。 | 文档文字与常量声明；不是启动执行证明。 |
| request-side launch gate | `lifecycle.rs:25075-25088` `validate_start_operation_request` 比较 request deadline clock epoch 与 now，并在 `request.deadline.ticks < now.ticks` 返回 `DeadlineExceeded`；普通 StartPrepare/Stage/Commit 路由共用该 request 校验。`lifecycle.rs:16452-16477` `describe_boot_process_context` 是另一 kernel-local request gate，使用 `requested_deadline.ticks < now.ticks`。 | 函数声明/物理比较位置；非测试执行证据。 |
| production MM 与 post-MM StartCommit gates | `production_runtime.rs:11494` `dispatch_formal_post_mm_start_commit`，其请求过期比较在 `:11514-11519`；`production_runtime.rs:11636` `dispatch_formal_mm_start_commit`，其比较在 `:11656-11661`。两处 request-side 条件均为 `request.deadline.ticks < now.ticks`。 | production 路由函数与门控源码声明；本索引未运行硬件路径。 |
| 与 authority ceiling、status 类别分层 | 普通 Start request gate 产生 `ClockEpochMismatch`/`DeadlineExceeded`（`lifecycle.rs:25082-25087`）；独立 LaunchAuthority ceiling 在 `start_prepare:13659-13664`、`recheck_authority_scope:20288-20318` 以 `now.ticks > scope.deadline.ticks` 检查。request deadline、authority scope deadline 与返回 status 是不同字段/机制类别，不以一种比较代替另一种。WaitCore类的 `now >= deadline` 不属于这里列出的 `< now` launch request gate。 | 代码路径与状态名分类；不等于完整调用图或覆盖证明。 |

`formal_route_launch_transaction_end_to_end` 的既有 host fixture 声明位于 `lifecycle.rs:37948`，对应调用级 request deadline 等号观察 `:37948-37979`；authority ceiling `(100,3)` 的 fixture 初始化为 `:25718-25733`。这些是 fixture 中的输入/断言声明，不代表生产运行或硬件执行。

## 追加输入 SHA-256

| 输入 | SHA-256 |
|---|---|
| `openspec/changes/poc-to-target-cutover/plan.md` | `45e0395d2ea3fde2989dd22fc183240541e4be521786020b48176ff96c55f86d` |
| `docs/decisions/D125-machine-generation-manifest.md` | `4f9d00fb38977276b31e5ef16b672fc8539f91dafec97f36dcd9d89c24f9ec5e` |
| `docs/interfaces/storage-formats/boot-bundle-v1.1.md` | `3ab93df703f378bb487ccc1260f636c4e136deb977ba979281422ac86ac90db3` |
| `crates/sos-kernel/src/lifecycle.rs` | `6ed0760758eb861d07e60d391e2477b568b91b7ed231aaf893a330d82aacdc92` |
| `docs/interfaces/kernel-abi/native-abi-v8.1.md` | `6b6b356268a8c5d103d5116ff8bd875aab4c5b3ce8ac5139ef07b79790b0cf06` |
| `docs/interfaces/kernel-abi/native-abi-v9.1.md` | `a1ff18d8565324dd963b9056e552c928c6c74cce3a8da869716337e052467b82` |
| `docs/interfaces/kernel-abi/native-abi-v10.0.md` | `2e7503e2649a07f8ac6caf3b29f4c2a5ef3ff89e04783b6cdcc9eee9329e03ae` |
| `docs/architecture/execution/startup-and-exit.md` | `26ce1cb7e4a8bfbb26bcd5983b3ff10dedb746e961dd1244f7d1d0d4506cf2e35` |
| `crates/shared/src/startup_abi.rs` | `5d94ee4f6b2d3adfd141df9bc2c295510f7bc4f9bdddcdefe7f6061e6f9f724f` |
| `crates/sos-kernel/src/production_runtime.rs` | `c9d71ef72e8f04db9d10f4fc78f7658de84541728b7914dfefd7c8464c321226` |
