# C2 ordinary UART source and initial tuple wiring

2026-10-23. C2 remains open: the trusted Device adapter, current approved machine artifacts and guest UART I/O have not been accepted by this receipt.

## Production path

- The original M1 producer builds the real UART ELF with its Native ABI notes, signs its ordinary package with the same external approved builder key, and includes it with loader/reporter/content/provider in the checked source. The initial SYSTEM DAG adds required node 3, exact Action `uart`.
- The checked UART Entry contains ProcessSelf, Namespace, kernel-produced Clock, a foundation MM Endpoint, RX ByteSink and TX ByteSource. Its MM Endpoint is EntrySpecific with the canonical existing InterfaceContract schema for Reserve/ReleaseDeviceLayout; it does not invent a package provider for the foundation MM root.
- Source choices explicitly name the assembler-owned Clock/MM foundation grants and Move the byte endpoints. Before any launch effect, the collector checks all six slots, exact source names, modes, rights and MM contract; the original plan retains four typed extras.
- The actual assembler duplicates its real MM Endpoint under a 32-byte GrantRestriction with INVOKE, plan deadline, budget 1 and depth 0. It creates two channels through its explicitly granted ProcessSelf CreateByteChannel operation. MM Endpoint, RX sink and TX source join the original PM Move with StartPermit and Namespace. The opposite byte endpoints remain on the original started UART node for the later Terminal handoff.
- PM policy keeps the existing pair discriminator 0 and uses the existing fourth dispatch-key byte 9 for the exact UART typed plan. This is not a new wire field or authorization source. The machine policy spells out precisely five Move attachments. Selection derives the discriminator from the canonical complete plan, and the existing IPC proof compares it with the sealed namespace birth plan, permit, table snapshot and actual source objects/grants. Recorded terminal policy checks use that same immutable plan.

## Narrow checks

- Host producer and ordinary package builder check: PASS (`/tmp/scriptos-uart-grants-host-check.log`).
- Actual UART and SYSTEM Assembler RV64 release builds with the original producer command/environment: PASS (`/tmp/scriptos-uart-grants-native-check.log`, `/tmp/scriptos-uart-grants-assembler-check.log`). These checks preceded the final PM policy discriminator change; the next complete producer must cover the final tree.
- Original assembly owner tests: 22 PASS (`/tmp/scriptos-uart-grants-owner-tests.log`).
- `cargo test --offline --locked -p sos-kernel --features formal-m1 --lib pm_uart_policy_selects_only_exact_typed_plan_and_move_tuple`: 1 PASS. It covers exact UART selection and recorded policy, wrong contract, swapped Byte endpoint kind, Borrow substitution, and preservation of the original pair path (`/tmp/scriptos-uart-pm-policy-tests.log`).

The new package/source/catalog identities still require derivation from the complete actual producer and comparison with the independent pre-ELF machine policy. No source approval, Device authority, Terminal consumer, guest Ready or UART input/output is inferred from these compilation and owner checks.


## Ordinary driver → MM production bridge

The formal invocation caller lineage now covers both existing Namespace calls and the narrow ordinary MM Reserve/ReleaseDeviceLayout pair. A System caller must rejoin its actual live content execution. The Start gate requires its current Device capability, exact Device driver Process/lifecycle epoch/AddressSpace/workspace binding, an unborrowed current grant and an MMIO length/write mode covered by the existing machine window. The actual target Endpoint must be the current canonical MM publication. No role string selects ordinary driver authority. Receive, Reply, Invocation Wait/TakeResult/Close retain the original sealed call context, audit binding and provider route; no second invocation owner is introduced.

SYSTEM MM retains the original independently checked image/member/StartupData/Stack placement and guards in its existing AddressSpace layout table before publishing the prepared AddressSpace Move. The original creator `Transferred` fact opens that layout to a sealed ordinary System requester. Assembly revision, PackageInstance, Workspace generation and the real Process generation bind the requester; the request contains no target Process or AddressSpace selector. The memory ceiling comes from the same checked deployment as the original load plan. The original per-request high-water, reservation projection/reconciliation and exact retry paths serve Device layout requests. Initial layouts and runtime Device regions share the same placement owner.

Narrow checks after this bridge:

- Host `sos-kernel --features formal-m1 --lib` compilation: PASS (`/tmp/scriptos-ordinary-mm-kernel-compile.log`).
- `transferred_checked_layout_binds_ordinary_device_request_to_the_original_target`: 1 PASS (`/tmp/scriptos-ordinary-mm-registry-test.log`). This is a service boundary test with actual checked source/placement and a modeled successful creator receipt, not physical creation or a guest receipt. It preserves the old fixture's eight-page refusal before using a private 64-page admitted-target fixture for the positive binding/projection/retry case.
- Existing `mmio_requires_exact_driver_as_window_and_commit_receipt`, extended with the real Device arena's MM layout window check: 1 PASS (`/tmp/scriptos-ordinary-mm-device-test.log`).
- Actual Native MM release rebuild using gen133's original recorded argv/environment/profile: PASS, exit 0 (`/tmp/scriptos-ordinary-mm-rv-build.log`). This build does not replace the frozen gen133 machine ELF or certify the later complete tree.

Follow-up architecture debt: the new ordinary layout metadata currently survives for its AddressSpace generation. Its release after actual D130 and reuse for another activation of the same PackageInstance still needs to consume the original lifecycle terminal fact. This slice adds no polling owner or alternate registry for that work. The trusted ordinary Device adapter and actual guest UART Ready/I/O remain the required next production steps; C2 and M1 remain open.

## Native capability / local I/O dispatch

正式 Native selector 现把 Endpoint 的 Duplicate/Restrict/Close 送入原 HandleTable + IPC object router，GrantRestriction 仍由原不可变 Control Buffer 解码。`genuine_current_endpoint_duplicate_uses_original_reference_owner` 使用真实 current、EndpointAuthority 与 Buffer：复制后指向同一对象且预算收窄到5，先关原句柄不销毁对象，关最后副本后对象销毁。定向 host 1 PASS，日志 `/tmp/scriptos-m1-endpoint-meta-host.log`。

SYSTEM Assembler 的 machine-approved ProcessSelf 单独增加 CreateByteChannel bit3；其余根/default mask 保持原值，SYSTEM Ready digest绑定该精确权限。ProcessSelf形状解析接受已定义的supported mask，权限签发仍取机器批准的实际intent。

普通 System 的 Device MapMmio/AcknowledgeInterrupt 已接原 DeviceGenerationOwner。实际 current、Device绑定的Process/lifecycle epoch/workspace/AddressSpace和grant仍由原 owner校验；动态allowlist只开放这两个已有操作。Device与Byte混合WaitMany，以及普通System的Device WaitOne，复用原WaitCore/AS切换/调度提交；注册前逐项重查Device归属，无第二wake队列。这段尚待最终RV producer和真实Device activation/guest验证，不能据此关闭C2。

## Ordinary machine Device policy

UART资源策略复用`MachineDevicePolicyProfile`，以optional字段进入原`BootServiceSetPolicyProfile`及其policy digest，再由原pre-ELF local include和post-ELF Manifest emitter保留。SYSTEM显式选择UART，NORMAL拒绝该optional策略。语义验证将同一已批准字段保留到原BootGenerationBlueprint，runtime只从Active ledger读取；不是未绑定的全局常量。

用正式harness相同QEMU virt/RV64/512MiB/单hart/两VirtIO设备导出实际DTB，核`ns16550a`、reg=`0x10000000/0x100`、PLIC=`0x0c000000/0x600000`、IRQ10，再由原canonical platform-resource digest计算选择。复用原MMIO aperture和Map|Control=5，无DMA权。DTB及文本为`/tmp/scriptos-m1-uart-policy.{dtb,dts}`。Host producer check通过；`ordinary_uart_policy_is_explicit_and_digest_bound`1PASS，覆盖默认None、显式策略与digest绑定/资源漂移、拒绝额外DMA位。完整generated Manifest roundtrip正在执行，尚不等同于实际设备lease或guest。

原`final_m1_manifest_source_round_trips_full_approved_values`已在SYSTEM profile实际带UART optional策略时通过（1PASS，6.95秒）；生成Rust重新编译后完整Manifest/typed Debug事实与批准值全等，包含新策略。日志`/tmp/scriptos-uart-private-policy-generated-test.log`。

## Ordinary post-StartCommit Device activation owner

普通UART以真实Live StartFact、原AddressSpace creator/MemoryControl owner、原Namespace birth及SystemLaunchParent关联资源策略。激活许可仍由原`DeviceGenerationOwner`内的`DeviceActivationPermitArena`持有，操作号仍从同代原`DeviceGatewayOperationAuthority`铸造；没有新的公共激活操作或可传入的整数permit。初始六句柄提交后，Device安装精确预留slot6/generation1及原WaitCore source容量；HS成功后同门安装Device与WaitSource。提交完成后的首次尝试及后续Device Wait使用同一许可和操作。

首次PrepareLease回复不确定也保留原reconciliation operation。原D90 Device pipeline在driver或资源principal失效后恢复该操作并AbortLease；Abort未确认时保留原permit和requiresDevice义务。已确认未发布任何Device的终态许可，结合DeviceAuthority的无该driver设备事实，解除该activation产生的原生命周期义务，不伪造Device回收receipt。已经发布的Device仍必须走原Stop/Revoke/MMIO detach/lease release/Device receipt。

`cargo test -p sos-kernel --lib --features formal-m1 lifecycle::tests::activation_`：3 PASS，0.02秒（`/tmp/scriptos-uart-activation-d90.log`）。正常composite确认WaitSource已安装，容量不足仍在HS之前失败；新增用例确认unknown Prepare→D90 required→dead principal→同operation Abort失败重试→已知零effect解除。较早`activation_`过滤19 PASS（`/tmp/scriptos-uart-activation-targeted.log`）；没有运行广泛套件。Host生产链编译通过（`/tmp/scriptos-uart-activation-compile3.log`）。

机器批准的checked源条目与动态assembly/package的精确关联正通过原Namespace factory/birth补齐；旧gen133没有该UART策略与批准源，不以其普通c3 fixture冒充UART授权。实际owned UART激活、RV最终树与guest验收仍待新原producer。

设备目标另以原profile的可选checked source ObjectId+实例ordinal绑定并纳入独立domain摘要；普通assembly/package运行名仍由原owner动态签发，不硬编码(1,4)。同一SOURCE选择的UART为deployment instance3，runtime将实际factory弱回执与该目标比对。扩展后的policy定向1PASS、原完整generated Manifest回读1PASS（5.74秒），日志`/tmp/scriptos-uart-private-policy-target-{test,generated-test}.log`。

Factory/birth现已保留机器批准的`(SourceObjectId, checked deployment instance)`；UART必须有该事实且精确等于Active ledger原profile值，adapter再次比较。动态assembly/package仍从该permit的实际StartFact/NamespaceBinding取得，未写死运行期ID。原gen133命令/环境的最终Native kernel RV64 release编译PASS，31.25秒（`/tmp/scriptos-uart-final-rv-build.log`），未替换immutable机器输出。完整source-caller-host fixture编译暂由PeerReceive签名迁移的四个旧测试调用阻断；此时adapter/factory本片无新增编译错误。
