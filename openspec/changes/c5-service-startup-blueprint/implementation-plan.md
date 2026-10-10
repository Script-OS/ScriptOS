# C5 服务启动蓝图 — 实施交接计划

> 此计划把 [D139](../../../docs/decisions/D139-m1-runtime-composition.md) 与 [运行组成正文](../../../docs/architecture/lifecycle/m1-runtime-composition.md) 展开为五个可交接切片。BP1格式无关入口和默认DAG codec已有host证据；BP2–BP5的生产apply、真实资源预算和guest验收仍未完成。

## Scope and ordering

| Slice | 目标 | Depends on | Handoff consumer |
|---|---|---|---|
| BP1 | 格式无关loader接口与默认DAG codec | D139；B1 seed启动上下文语义；无runtime前置，可先交纯codec | BP2、BP3、外部测试loader |
| BP2 | assembler管理的配置对象、next-start选择、last-usable与管理grant | BP1 codec可选；B1 boot seed profile；F1/F2提供exact package/action绑定合同（BP2 codec/host持久记录不等待F2 runtime） | BP3、BP5、D3默认服务图 |
| BP3 | 独立常驻默认loader的有界推进、Ready/失败/退出观察与停止协调 | BP1、BP2、F2 ordinary SYSTEM launch；跨VM节点还需B3本机通道；不得等待B4才交付SYSTEM图 | BP4、I orderly shutdown、服务图owner |
| BP4 | SYSTEM与normal默认服务图、Terminal交互门接线 | BP3；C3 Terminal；D2/D3 Identity/Credential/登录；E2/E3 VFS/Environment；A2/A3 durable Audit；normal部分另需B4 normal runtime 与 B3本机通道 | M1真实登录、shell与关机闭包 |
| BP5 | 显式next-boot恢复与离线host provisioning | BP2选择/last-usable事实；B1 profile/seed；raw/Package现有挂载与验证路径；坏登录图恢复的host输入 | 运维/验收harness、C6 T6恢复 |

BP1、BP2的codec和host级纯逻辑可以先行。BP3必须等F2的真实ordinary SYSTEM launch。BP4分两段：先消费F2/A2/A3/C3/D2/D3接入SYSTEM服务与Terminal登录模块，但SYSTEM-only阶段不宣称`InteractiveGateReady`；normal图在B4/B3与E2/E3闭合、且两侧Audit满足后才可发布默认交互门。BP4不要求B4完成前阻塞SYSTEM-only服务接线。BP5的host工具不成为guest服务，也不引入免认证shell。

## Reference and selective reuse

[zinit评估](zinit-reuse.md)作为设计参考，BP1/BP3按ScriptOS合同直接推进，不要求先移植或使用同一上游核心。删除此前强制裁剪/移植构建的前置。只有独立且适配成本低的局部代码才考虑复用，并随所属切片验证来源、依赖、目标构建和语义；大规模改造不纳入M1。切片数量及原有consumer验收不变。

## BP1 — OS loader interface and default DAG codec

**Dependencies.** D139固定WorkspaceSeed后由各assembler普通launch loader；B1给出实际seed启动输入。BP1只定loader能力/生命周期接口和默认DAG codec，不负责实现seed materialization或普通服务launch。codec可在BP2/BP3 runtime依赖前由host构建与测向量。

**Files.** Existing inputs: `crates/shared/src/startup_abi.rs`, `crates/shared/src/system_boot.rs`, `docs/architecture/lifecycle/m1-runtime-composition.md`。Current host contracts: `docs/interfaces/service-protocols/workspace-loader-v1.0.md`（格式无关入口/能力/状态/停止合同）、`docs/interfaces/storage-formats/service-blueprint-dag-v3.0.md`（仅默认DAG）、`crates/shared/src/native_action.rs`、`crates/shared/src/service_blueprint.rs`、对应共享测试及原 packaging checker/LoadPlan。DAG parser不进入kernel、PM或HiveBase。

**Deliver.** 固定Start上下文的字段语义、只读配置view绑定、最小交接/状态/Stop结果、DAG节点/依赖/目标/资源限制、canonical编码与版本；给定正反向量，覆盖`Requires`与`StartAfter`区别、缺节点/错revision/循环/越权/超预算在副作用前拒绝。OS入口只承载loader合同，不强制所有loader使用DAG格式。

**Commit/failure.** 本切片是纯codec/interface交付，不产生运行服务或持久选择。非法/超限/非canonical输入返回确定错误，不启动任何图节点；不得把StartCommit或Process Live当作loader交接完成。

**Acceptance.** Host codec对canonical corpus稳定往返；格式无关入口合同不依赖默认DAG字段；默认DAG的静态校验在产生副作用前拒绝无效图。真实不同格式loader的入口验收随BP3运行consumer完成。通过后交BP2作配置对象载荷、交BP3作默认loader输入，并交B1校对seed发起上下文。

BP1已按[实施收据](evidence/20261005-bp1-loader-dag-codec.md)交付独立入口语义、默认DAG v1 canonical bytes与共享无权威parser/encoder。`check_admission`仅消费调用方独立批准的本地workspace/预算和只读节点检查，不能从图声明获得权限；真实Package/Action、grants、启动上下文、服务实例与停止结果仍由BP2/BP3/F1原consumer接通。另一格式的loader不依赖默认DAG模块，尚无实际替代loader guest验收。

**exact target 的当前交接。** [默认 DAG v3](../../../docs/interfaces/storage-formats/service-blueprint-dag-v3.0.md)与[配置 v2](../../../docs/interfaces/storage-formats/blueprint-selection-v2.0.md)共用 F1 的[144-byte TargetReference](../../../docs/interfaces/storage-formats/native-target-reference-v1.0.md)：完整不可变 Assembly record 的原 RawObjectId 加原112-byte Action，后者固定完整 SOSWSEL2 source、realm/声明名。Boot source 选择仍用原112字节，避免发布前循环。原 host resolver核record/source完整ID/长度、独立store/workspace和完整checked composition/owner，最后导出原LoadPlan；纯检查不认证committed eligibility/current trust/publications/grant。实际owner须核获批准的原commit/selection历史，Prepare/Aborted candidate不能作为获批准目标；BP2显式保留record/source和完整Package闭包。Selection仍是独立v1/128字节。来源认证、machine scoped grant/User admission、闭包保留、首launch前联合准入和实际consumer继续沿tasks 2.1a/F1 2.1/BP2开放项完成。历史DAG v2与112-byte host引用验收保留于[原证据](../c5-native-application-launch/evidence/20261006-f1-pinned-action-reference.md)。

## BP2 — assembler-owned configuration and selection

**Dependencies.** B1确认seed/profile给各assembler的启动上下文；F1/F2提供精确PackageRevision/Action绑定合同，但BP2 codec与assembler-owned持久选择不等待F2 runtime已运行。配置codec可先于B4运行。SYSTEM与normal assembler分别是各自workspace的唯一owner；SYSTEM assembler不得改normal运行Head。

**Files.** Existing: `crates/system-services/src/bin/assembler.rs`（现有SYSTEM入口，B/F参数化为两VM各自实例）、`crates/shared/src/raw_store_service.rs`、`crates/shared/src/package_publication.rs`。仅历史参考：`crates/sos-services/src/bin/service_assembler.rs`，不得作为生产配置写入入口。 Planned: `crates/shared/src/blueprint_selection.rs`（配置/选择记录codec及向量）、`crates/packaging/tests/blueprint_selection.rs`（host格式与provisioning corpus）、同一正式assembler的normal部署consumer（复用上述入口及F计划的assembly_runtime模块，不另建normal专用daemon）. 状态提交由各workspace自己的assembler持有；不新增config daemon或共享Head owner。

**Deliver.** 两个workspace各自assembler维护：不可变配置对象、exact loader PackageRevision/Action、配置revision、必要包引用、当前选择和last-usable选择。定义持久操作的输入/输出/权限/单writer CAS与原operation查询；配置view只读、受限且绑定本次版本。host provisioning可预置首次启动所需配置与选择，不要求先注册用户；在线管理编辑consumer及其授权由D2/D3交付。M1初始管理grant绑定真实首次`UserCreatedFact`与当前有效会话；不从配置文本、普通数据权或normal membership推导。更新只影响下一次启动；当前实例继续读固定版本。

**Commit/failure.** 新对象/包引用先满足原owner durable合同，再原子提交next-start选择。last-usable只有在loader报告必需目标全达成后才能另行持久记录，并绑定所需工件引用。回复丢失查询原operation；未知不换ID重发。新选择失败时保留上一个last-usable，但不自动回退本次启动、不恢复旧权限或用户数据。

**Acceptance.** 双assembler独立写入边界；host预置选择可供首次启动读取而不依赖用户注册；错workspace/越权/same-name替换/旧revision/并发CAS拒绝；next-start发布不改变当前实例；提交各崩溃点后可读回唯一选择；未全达成不得写last-usable；last-usable提交失败不得假报可恢复且不得失去旧引用。在线编辑授权按D2/D3 consumer合同验收。交BP3配置读取与BP5离线恢复。

原 BP2 的 [v1 configuration/selection codec](../../../docs/interfaces/storage-formats/blueprint-selection-v1.0.md)仅固定两种 canonical 数据记录，未分配第二个 Head、Ref key、revision counter 或 publication owner。config 复用原 Native Action Reference，按 M1 §2.1 限所选 loader 为 ordinary SYSTEM，拒绝合法 User loader；opaque payload 与声明 raw dependencies 保留。选择 record 同时保存不同的 next-start/last-usable 事实，以 stable WorkspaceId 和 StoreId 绑定持久作用域。运行代际/instance 仍归 Start/observation，不把 durable record 变成 grant 或 TargetsReady proof。局部 host 验证见[证据](evidence/20261006-bp2-selection-codec.md)，不完成上述 durable claims/完整闭包、CAS/operation recovery、管理/RO view 或 BP3/BP5 consumer；原正式 assembler Head 仍是 preparation record，2.2 继续开放。

## BP3 — resident loader progress, observation and stop

**Dependencies.** BP1 interface+DAG codec、BP2配置选择/readonly view、F2普通SYSTEM launch。先完成SYSTEM单VM图，不等待B4 normal runtime；任何跨VM依赖再要求B3通道与目标侧局部引用。

**Files.** Existing launch owners: `crates/system-services/src/bin/assembler.rs`、`crates/system-services/src/bin/process-manager.rs`。Planned: `crates/system-services/src/bin/service-loader.rs`（默认loader普通服务入口）、`crates/system-services/src/service_loader.rs`（有界推进状态）、`crates/system-services/src/service_loader_tests.rs`。Start/stop仍由assembler/PM执行；资源release、业务事务、Identity状态由原owner负责。

**Deliver.** 按D139实现最小有界服务状态与依赖推进，可参考zinit且不要求复用其源码；loader消费选定配置，完成DAG静态验证/绑定后按拓扑调用原assembler launch；assembler密封每个由loader启动的普通服务的`BoundToLauncher=loader`关系。loader观察exact实例epoch的typed Ready、失败和退出；有界维护一个运行图状态；停止失效服务的后续依赖launch并通过原owner协调D90/Close；Stop参与有序关机。若loader死亡，本地PM依据既有死亡事实停止其`BoundToLauncher`子树，不依赖已死loader推进；WorkspaceSeed不属于该子树，跨VM容器由HiveBase持有。状态区分最小交接、图推进、必需目标完成、可用记录持久、失败和停止。实际retry只遵守原operation结果，未知非幂等操作不自动重发。

**Commit/failure.** 服务Start/业务提交仍由原operation owner线性化；loader不得代签。节点失败停止受影响依赖、保留诊断并等待显式恢复；无自动重启循环、无自动选last-usable、无在线loader替换。loader死亡时由原PM/endpoint事实识别，受影响图进入停止/诊断路径；自身观察接口与超时须有有界失败出口。

**Acceptance.** 以F2真实普通SYSTEM service验证Ready≠Live、服务死亡传播、依赖停止、重复/错代观察拒绝、unknown operation不重发、停止时owner收据消费完、诊断保留与显式恢复。Host模拟只覆盖codec/state machine；ELF/guest证明实际ordinary launch与resident观察。交BP4 SYSTEM图和I关机消费者。

## BP4 — default service graphs and Terminal gate

**Dependencies.** BP1–BP3。先交SYSTEM内的服务图：F2普通SYSTEM launch、A2/A3 durable Audit与D2/D3 Identity/Credential/Login接入；再接normal图，依赖B4 normal runtime、B3本机通道、C3 Terminal、E2/E3 VFS/Environment。D128认证/admission/StartCommit/ControllerReady/attach次序保持。

**Files.** Existing service owners/consumers: `crates/system-services/src/bin/audit.rs`、`crates/system-services/src/bin/identity.rs`、`crates/system-services/src/bin/credential.rs`、`crates/system-services/src/bin/assembler.rs`、`docs/decisions/D128-interactive-activation.md`。Historical reference only: `crates/sos-services/src/bin/service_vfs.rs` is a legacy VFS, not the production normal-workspace VFS/Environment consumer. Planned/current owner changes: E2/E3 normal VFS/Environment integration and C3 Terminal/stream implementation. This change fixes loader graph binding and actual Ready consumers; it adds no Terminal service or login daemon.

**Deliver.** 以配置声明默认SYSTEM/normal服务节点、exact revisions、`Requires`/`StartAfter`、权限/资源边界及必需目标。SYSTEM服务先接Audit持久sink/启动cut、Identity/Credential、UART/Terminal交互前置；Terminal内由C/D交付的login-control模块是门发布者并运行typed D128流程。normal的VFS/Environment通过B3局部引用接入自己的assembler/loader图，不共享AssemblyHead或Audit source。SYSTEM-only阶段只验收其服务自身Ready，不宣称`InteractiveGateReady`；默认交互门还需normal支持Ready及SYSTEM/normal两侧Audit。可用记录需等待该配置声明的必需目标全达成，不等待用户登录。

**Commit/failure.** loader只记录owner报告的事实；Audit durable、Identity admission、VFS/Env Head各由原owner提交。图中一项失败只停该项受影响依赖并保留诊断；基础PM/MM/Audit仍遵各自root合同。Terminal故障不自动Unhealthy整OS、不自动重启循环、不把登录步骤重排。已提交业务不因图停止而回滚。

**Acceptance.** SYSTEM-only阶段证明SYSTEM图中各服务自身Ready与默认必需目标；不能在normal VM未接入时宣称`InteractiveGateReady`。随后用真实normal VM和B3验证normal目标服务Ready、local refs及两侧Audit后，才验收默认交互门。登录需真实enroll/verify/admission、StartCommit、ControllerReady后seat attach。无登录也可记录完整默认图可用；错caller/错VM/错epoch、缺任一侧Audit durability、Terminal未Ready和normal依赖死亡按各自失败边界拒绝。交shell及I。

## BP5 — explicit next-boot recovery and offline host provisioning

**Dependencies.** BP2 next-start/last-usable单writer语义、B1精确seed profile、raw/Package mount与原receipt/recovery；host provisioning仅在VM停止时执行。BP3/BP4为损坏默认登录图提供失败观察，但host工具不依赖guest login服务。

**Files.** Existing provisioning/mount owners: `crates/packaging/src/bin/provision-raw-store.rs`、`crates/packaging/src/raw_store_mount.rs`、`crates/shared/src/raw_store.rs`、`crates/packaging/src/package_publication.rs`。Planned: `crates/packaging/src/bin/provision-startup-blueprint.rs`、`crates/packaging/tests/startup_blueprint_provisioning.rs`、`crates/boot/test-startup-blueprint-provisioning.py`。

**Deliver.** Host工具停止VM后验证同盘raw选择、last-usable和loader/config/包引用，展示可选恢复对象；仅经显式受信操作者输入提交同一assembler-owned next-start选择，不更改凭据、membership或用户数据。若盘或签名/引用无法验证，拒绝修改并保留诊断。坏配置不自动回退；last-usable可被用户显式选为下一次输入并重新验证。

**Commit/failure.** 复用原raw operation/receipt；回复丢失查询原operation。不得在VM运行时写入、绕过raw授权、写新Head owner、恢复旧session或将恢复解释为数据rollback。未知盘状态失败关闭。

**Acceptance.** host provisioning对有效/损坏/unknown raw、缺包引用/错revision、未授权修改、各提交点中断进行可重放测试；同盘恢复后启动所选版本，历史用户数据与身份事实保持不变。交C6 T6及运行手册。

## Completion contract

BP1–BP5全部完成仍只表示D3交付了真实consumer和其证据；C5整体还需其他A–I适用change闭合。每个切片记录输入commit、确切文件、命令/结果、失败/恢复路径和消费者。格式或资源数值未由codec/工件证明前保持待定；不得勾选任务或用文档状态代签wire、budget、guest或M1完成。
