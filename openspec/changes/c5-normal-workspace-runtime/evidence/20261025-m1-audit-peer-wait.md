# M1 Audit peer 等待与首请求接线

2026-10-24/25，沿原 `c5-normal-workspace-runtime` 3.1.13 / B4 主链推进。

- gen215 真实 Guest：NORMAL PM/MM/Audit 三根与 SYSTEM 六根 Ready。实际 Audit ELF ecall/gp 与成功 Ready 回执确认身份；双源 WaitMany 返回 `[7,0,0,0]`（OperationDenied），随后 Audit 以统一状态22/阶段7退出。2757 次公开 Yield 回执均成功。记录：`/tmp/scriptos-m1-d3-gen215-audit-wait-many-wire-stop`；Yield 的独立 SDK 债务保留于 `/tmp/scriptos-m1-audit-yield-debt.patch`。
- 原 peer 路由只选择 WaitOne。现把 Audit 的 Invocation＋AuditStream WaitMany 接回原 peer 预检/提交，复用原 Buffer、StartFact、Audit authority 和 WaitCore 双源原子等待。RV64 release 编译、2 项 M1 形状用例、原混合等待各源一次唤醒用例通过。
- gen216 完整 producer 57 calls、源码输入稳定、原 Native Stack/SP 13 根通过。产物：`/tmp/scriptos-m1-d3-gen216-output`，源码：`/tmp/scriptos-m1-d3-gen216-work`。真实 Guest 在 SYSTEM6 后停止；同一 ELF 控制流复现确认 hardware/frame/stack 全通过，generation 准入与 pair refresh 返回成功，首次 peer 请求在 `preflight_local_workspace_peer_target` 的操作掩码分支被拒绝。最终路标 `target_operation_unsupported`；记录：`/tmp/scriptos-m1-d3-gen216-peer-mask-stop`。仅观察实际控制流、公开 CSR 和 trap metadata，没有读取私有 Rust enum、原始栈或秘密 payload。
- RawStore 的 ProbeReady 为11，原 advertisement 却仍为511（仅1–9）。发布端和 wire 校验现共用当前 peer 掩码；PhysicalHeadroom（12）补入既有无 Buffer 标量形状。仍由原 caller grant、source intent、provider policy 和 Raw domain 授权。原 provider/policy 夹具覆盖两操作，`normal_audit_peer_probe_rejoins_current_raw_provider_and_policy` 从 UnsupportedOperation 转为通过；原14项 pairing wire 用例通过。日志：`/tmp/scriptos-m1-d3-peer-probe-mask-{red,final}.log`、`/tmp/scriptos-m1-d3-peer-advertisement-codec.log`。

gen217 完整 producer 57 calls、源码输入稳定、原13根 Native 栈门通过；签名 raw SHA-256 为 `b1eeb56ba1a384fd5d14ec30979deb4a94b6f9f83ed27189db2e43a26e9e527a`。真实 Guest 的双源 WaitMany 返回 `[0,0,1,4294967296]`，随后 ProbeReady 成功、Raw Session 接受、Audit Head Ref 恢复开始，SYSTEM 由6推进到7根 Ready。两次现场公开 PC 采样位于 NORMAL 运行中 trap / sleep-wait 提交路径；没有观察到原拒绝或新的自然失败。为接入下一段 transport/Raw provider 收发探针，手动结束该诊断运行，成功记录保存于 `/tmp/scriptos-m1-d3-gen217-peer-wait-success`，不是 Guest 失败或完整完成。签名输入镜像保持不变。

同一 gen217 产物继续观察 peer 请求、恢复和调度唤醒。NORMAL4、可信登录与 shell 尚未通过，M1 保持开放。

同代继续观测：NORMAL Audit 的 ReadRef 序号3/4收到 provider=3（Missing）的规范终态，并以成功的48B TakeResult 返回；Assembler 的恢复读取也取得回执。Raw provider 的公开 ReceivedInvocation 元数据确认 Package 根（role8/workspace1）持续 ReadObjectRange，调用代数前进。8条短程样本覆盖6个对象标识，其中同一84344B对象从 offset0/request65536 前进到 offset65536/request18808，随后进入其他对象；收发探针随即关闭，保持原 Guest 继续启动。

单独性能债务：一次公开 PC 现场位于 `BootstrapSupervisorBranchSeal::verify_live -> supervisor_branch_digest`；VM 的当前验证与范围预检会重复核同一 kernel-incarnation 子树。后续在[独立预检去重记录](20261025-m1-supervisor-preflight-dedup.md)中仅合并同一次只读预检的重复哈希；原 drift 用例保留并通过。

当时运行的阶段快照：`/tmp/scriptos-m1-d3-gen217-peer-flow-live-checkpoint`；该快照不是运行终态。

随后 gen217 在 elapsed1788.853s 自然退出，SYSTEM ExitDeclare status6/reason8。全部 SYSTEM ELF 的 ecall/RA 页对齐候选扫描唯一匹配 Package：base `0xbcc12000`，ecall `0x684c`，RA `0x669c` 位于 `fail_with_exhaustion` 的 ready=true 分支（Stage::Receive=8）。状态6既可能是 Kernel 原错误，也可能是 SDK 对非规范回执的映射，尚未据此确定具体调用。终态保存：`/tmp/scriptos-m1-d3-gen217-package-receive-stop`。后续 gen218 采 Package Ready、服务 Clock、首次 Endpoint Wait 的公开回执，不使用私有 Rust 布局探测。

gen218 进一步确认 SYSTEM8 Ready、Package Ready `[0,0,0,0]`、服务 Clock `[0,11560354000,1,10000000]`、首次 Endpoint Wait `[0,0,1,4294967296]`，并到达其 SDK 验证成功分支；随后在 `receive_and_serve` 中以 status6/Receive8退出。gen217 完整终态也已记录 SYSTEM8，先前7是包读取阶段的快照。记录：`/tmp/scriptos-m1-d3-gen218-package-first-wait-stop`。同一 gen218 产物正在补采首个服务事务的公开回执与接收/协议阶段路标，不将此失败归因于已通过的第一轮等待。


gen218 同代首事务公开回执已确定失败位置（elapsed935.371s）：NORMAL Assembler（workspace2/role11）的 DescribeCatalog，Receive 返回 `[0,562949970198536,208,0]`，Envelope revision3/interface3/op1 解码成功，caller policy 授权成功；尚未调用 Buffer Describe 即 status6/Receive8退出。终态保存在 `/tmp/scriptos-m1-d3-gen218-package-service-stop`。实际1994B机器目录有19 actions/19 roots、13 Package nodes；原 `Observation::validate` 错把 action 数限制为 node 数，而原 Catalog/DependencyForest 允许多个 action 共享 node。现仅把该上界改为既有 `bootstrap_catalog::MAX_ACTIONS`，wire、窗口、节点与独立 CatalogBinding 不变，Assembler 后续仍核对实际目录的两种计数与完整节点顺序。

实际机器目录的 `machine_catalog_observation_preserves_actions_sharing_package_nodes` 在旧代码以 `Observation(Observation)` 复现失败，修复后原 Package catalog 17项与共享 wire 14项通过（含 MAX_ACTIONS actions/1 node 往返以及0、MAX_ACTIONS+1拒绝）。日志 `/tmp/scriptos-m1-d3-package-catalog-actions-{red,green}.log`、`/tmp/scriptos-m1-d3-package-catalog-wire.log`。下一步重新生成完整同源机器并继续真实 Guest；这不代签 NORMAL4、登录 shell 或 M1 完成。


gen219 的57个原 producer 调用（两侧根/两个kernel/签名source/HS）全部通过；最后 Native 栈门因旧 `package_catalog_service.rs` 源码指纹拒绝，未生成 completed.json，不算完整成功。审阅确认本次只更换 action_count 的标量上界，没有排序、分配或递归变化；`formal-native-sort-bounds.py` 据此更新该文件指纹，原边界和调用图门保持。原 sort-bound 测试通过。对旧219产物的独立门也按完整source绑定拒绝当前工具源码，故不复用该失败输出签发完成；重新冻结 gen220 完整生成。


沿同一 NORMAL Assembler 的后续确定调用梳理，`prepare_inputs → check_package_graph` 在 catalog 之后还会执行 ReadRecordRange/ReadContentRange/ReadProvenanceRange。当前 machine NORMAL Assembler Package slot2 的 PeerEndpoint mask31、canonical import subset、SYSTEM export mask31、provider规则和typed channel codec都已批准/支持操作1..5，但服务 `CallerPolicy` 仍只接受peer操作1/2。保留原machine workspace/role与kernel generation绑定，仅将peer可读操作接回既有1..5；操作6未接入peer，当前仍拒绝。原夹具扩展三个component正例，以NotAuthorized因果复现，修复后Package catalog17项通过，原七种身份/委派漂移拒绝仍通过。日志 `/tmp/scriptos-m1-d3-package-peer-ranges-{red,final}.log`。这是源码和host回归确认的接线缺口，尚未把它当成真实Guest已经达到的失败。下一完整代包含计数修复与本授权接线，不为已知尚未接通的220代重复运行Guest。


gen220 原完整 producer57 calls、source inputs unchanged、13根 Native Stack/SP 全通过，确认计数修复及原边界指纹已同源闭合。该代未启动 Guest；后续已确认的peer范围接线由gen221完整构建合并，避免为已知未接通的路径重复运行。gen220编译target清理，产物与原proof保留。


gen221 合并两处修复后，原完整producer57 calls、source inputs unchanged、13根Native Stack/SP通过。Package ELF SHA-256 `b31f1689b60fc7f8fe7cf9744d69dfce38dd63f2f8fd0f949147a8a206749994`。真实Guest已启动，后续在成功Package Ready返回处按实际ELF/ecall/gp/代码字节绑定首事务公开回执。该代不复用旧地址推断身份；签名产物位于 `/tmp/scriptos-m1-d3-gen221-output`，编译target清理，M1仍开放。


gen221 首次Guest在SYSTEM6/NORMAL3、elapsed229.122s自然进入kernel `runtime_stop`，尚未到Package服务事务。实际SYSTEM ELF SHA-256 `8be9e596b96806342727e53a9b6412abe5762cf20633cf4b91c73054f469d90f`，RA对应`formal_runtime_dispatch_rust`公共停止调用offset0x1a2e9a之后；该调用汇合33条分支，不能仅凭RA归因为hardware guard。公开CSR/frame metadata与签名磁盘未变事实保存于 `/tmp/scriptos-m1-d3-gen221-system-six-stop`。同代、同产物第二次运行补采实际分支位置，已越过原停止窗口并到SYSTEM7/NORMAL3，Audit ProbeReady/Session/两笔ReadRef的Missing终态和TakeResult全部规范成功；未复现早期停止，不称已修复。随后关闭33个临时分支探针，原Guest继续Package启动校验，不读取私有Rust enum、原始栈或秘密payload。第二次运行仍开放。


gen221 第二轮实际推进：SYSTEM8/Package Ready；NORMAL peer DescribeCatalog 的1064B回复、peer窗口8192B/RW描述及空成功Reply全部通过，ReadCatalogRange取得完整1994B目录；随后还有2216B成功包输入回执。终态elapsed1033.027s为SYSTEM Assembler ReadyFailed22，public digest `e537d0e79d451e6912fdb544d3b26318c73d04810724200ef16be669965e5094`。按原Assembler Failure v1合同逐stage/public detail枚举，唯一匹配Source12、status22、无detail，而不是PackageContent13。终态 `/tmp/scriptos-m1-d3-gen221-package-catalog-progress-stop`；计数修复已获真实目录回复验证，NORMAL4/其余主链仍未完成。

Source诊断：原root-profile selector对SYSTEM30007B/NORMAL15323B源均check_source成功。使用现有shared RawStore verifier与原host mount只读挂载初始签名盘（anchor126）和该失败Guest盘（anchor339），SYSTEM domain4 retentionRef seq123、NORMAL domain6 seq126均存在且指向独立selector期望对象，完整payload与root-profile源逐字相同，selector长度/hash/owner全通过。仅持久元数据与比较结论，无秘密payload；日志 `/tmp/scriptos-m1-d3-gen221-source-{selection,disk}-check.log`。因此补采实际Source读取的公开RPC及Result metadata，不把该失败解释为离线seed缺失。第三次同221 Guest已启动，Source读取探针按实际ELF符号/候选公开GP/当前main代码字节重验身份，原Guest推进门保持。


gen221 第三次运行将Source12失败定位为首个DescribeSession的规范Start暂忙：实际SYSTEM Assembler ELF `f09fb499c555c2dc63c7882a69efe080ce0c13c864408fa79851f7e350e283c6`，公开GP候选在当前main代码64字节比对后确认。Clock与80B Snapshot成功，Raw InvokeStart返回 `[10,0,0,0]`（WouldBlock），descriptor Close返回空成功；未产生Invocation/TakeResult，随后原Source12/22失败。elapsed975.102s终态保存 `/tmp/scriptos-m1-d3-gen221-source-start-wouldblock-stop`。不是Source内容/Ref损坏。

原 `recover_with` 已在同一个request absolute deadline内处理 `StartRefused(WouldBlock)`，关闭descriptor后按既有idle sleep等待；`read_boot_source_with` 缺此接线。现仅把该原循环抽为本模块私有 `call_with_admission_wait`，由恢复和Source读取共用；源请求不重新延长deadline，未知descriptor/Invocation结果仍终止，没有新owner、状态、预算或retry次数。Source现有Fake Clock的频率改为当前ABI要求的非零值，以实际执行此回归。旧产品代码新正例稳定返回StartRefused(WouldBlock)，修复后7项Source与原恢复暂忙等待1项通过，含已证明未Start的暂忙后完整同源读取、关闭未知时无Sleep/Take/重发且输出不变。日志 `/tmp/scriptos-m1-d3-source-start-busy-{red,focused,recover}.log`。

较大模块检查31通过/3失败；3项均在 `assembler_assembly_tests.rs:24` 的 `qemu_system_source_fixture().unwrap()` 构造处返回Fixture，尚未执行当前Raw helper，作为独立Host fixture债务保留，不声称整模块全绿（日志 `/tmp/scriptos-m1-d3-source-start-busy-final.log`）。下一完整机器代验证同一Source读取及后续M1主链。


gen222 在完整普通包生成后由原root-profiles门拒绝旧独立Source选择：8个实际服务ELF已变化。以同轮实际host producer的derive-service-inputs重新派生并更新原机器批准Source/catalog，资源与owner上限保持；SYSTEM/NORMAL Source长度仍30007/15323B，新ObjectId为 `130dcf45afc6565db60e4527d14cb2aebe2c94d79d762b0b38d707ec959f6310` / `692ceb300a9880be63d87393667d71d721856fd8b7d14b599004b6ab37b11896`。派生、批准前后hash与原实际事实见 `/tmp/scriptos-m1-d3-gen222-source-approval-renewal.json`。不将222称为完整成功，下一gen223从新冻结输入完整生成。


gen223 从更新后的独立机器选择完整重建成功：57 calls、source inputs unchanged、原13根 Native Stack/SP PASS。原检查输入稳定，SYSTEM Package ELF SHA-256 `d0bb30e0859270805fdbb4dff0c0dcc04660b320aed2def302b19cb886c4aee6`、SYSTEM kernel `7d8317f0959a67f94c94c760eac4cbb2b900c156dee72bccbc7db2fcb2a48777`、签名 raw `1f03f2f19408972cb1061ad6e0213445fbe693c48b52140a6a09902c613cf6b7`。产物 `/tmp/scriptos-m1-d3-gen223-output`；原 proof 消费完后清理独占 target 3286979670 bytes，产物/日志保留。真实 Guest 已启动，旧 Audit ELF 地址表因实际 hash 改变撤下。Source 探针改从当前 InvokeStart 的公开 ecall/gp 与实际 main executable bytes 确认 SYSTEM Assembler placement，只在确认后观察原 Source helper 的公开 RPC；不读私有Rust布局、原始栈或秘密payload，不以观察时长重启。实际 Source 修复和更后主链仍待本轮 Guest。


后续主链清点（只读代码/合同结论，未据此放宽实现）：NORMAL 的 `run_selected_launch → assembler_catalog::acquire_source` 需要操作6。现有 `assembler_ordinary::deliver_inner_with` 的 SourceMove 只是同一内核 Assembler→MM 的 exact handle transfer；`objects_sealed::Creation/PackageKeeper`、MM SourceFactory 和 Package producer 仍绑定实际本地 Package/MM owner。`local_workspace_channel` 对 Package 只支持1..5的范围/Buffer复制，未定义Source结果。`docs/architecture/kernel/ipc.md` §2.16.11 与本change design的一般跨域合同要求目标侧重验/mint本地引用、原Move escrow唯一提交；没有现成的普通Source跨VM专属路径，也没有允许NORMAL Assembler凭私有checked Assembly或LA自行重建Source的合同。BootNativeSource配置读取及初始bundle loan是另一条机制，不能当此普通Source通道使用。该缺口留待当前Source读取修复的真实执行后，沿B3同一主链处理，不把mask增位或foreign RawHandle透传算作实现。


gen223 运行快照：SYSTEM8/Package Ready 在 elapsed996.547s成功；NORMAL仍3根，目录后完整包输入继续，至elapsed2648.116s共有55次规范成功peer TakeResult。尚无自然失败，当前原Guest继续运行；SYSTEM Source读取尚未取得本轮直接观察，不能仅凭旧失败未出现就称修复已通过。后续从 `/tmp/scriptos-m1-d3-gen223-continuation.json` 接续同一运行，不能把此快照当终态或M1完成。


gen223 于elapsed4122.187s自然停止：NORMAL `ExitDeclare(status22, reason8)`。公开Native GP `0xb4067800` 对应base `0xb4067000`，ecall offset0x6968与RA offset0xb72唯一匹配本轮NORMAL Audit ELF `ae3a834b7ed7829ee5e3dfd023b3a411a343ff9dc1191f5f7b178bb53e4c58bf` 的 `runtime_native::trap::invoke` / `fail_after_ready`。stage8涵盖ReadProgress、BootCheckpoint、prefix选择、preseal及SealPrefix等多条路径，不能据统一状态22归因；权限/角色静态清点没有直接矛盾。终态、原失败盘、metadata/脚本保存在 `/tmp/scriptos-m1-d3-gen223-audit-service-stop`；签名输入盘hash不变，runner/QEMU/GDB均退出。SYSTEM Assembler本轮实际main64字节/GP身份在elapsed2539.286s确认，但Source读取仍无直接完成证据。

NORMAL正文请求公开metadata证明offset依次122880/131072/139264、requested8192、buffer_offset0，接收间隔117.421/117.897秒；不是同一offset空转。原Package每个range仍完整验证当前包，8KiB窗口使大组件重复同一验证多次。现将既有Package/Assembler读窗口扩为64KiB，使用原B3已支持的64KiB bounded copy与原17页帧背板；Assembler原catalog窗口、Package原private staging扩大，不新增cache、Source owner或服务。原验证、deadline、调用计数/角色权限保留，MM ordinary窗口仍8KiB、Raw窗口仍4KiB。page count从WINDOW_BYTES派生16，两个linker与ELF fixtures同步。

64KiB range请求在原实现因Copy拒绝；修复后42项通道、14项Package wire、2项Assembler合同、2项root ELF窗口检查、1项M1 SYSTEM profile和13项原sort-bound测试通过。日志 `/tmp/scriptos-m1-d3-package-window-{red,wire,contract,root-elf,m1-profile,sort}.log`。较大packaging组曾9通过/8失败/3ignored，其中旧page_count=2断言已按本次改动修正并定向通过；其余涉及 `qemu_system_source_fixture` 构造与NORMAL fixture缺少support Source，没有混入窗口改动，不声称整组全绿。原Native源码指纹仅随容量常量/注释更新，排序/递归边界保持。下一完整机器代必须重新派生实际普通制品的独立批准输入并通过原13根栈门；实际提速与Audit stage8仍待真实运行。下一Guest为Audit保留最多64条公开ABI回执的内存ring，在自然停止时落盘，不读取私有Rust enum、原始栈或秘密payload。


gen224 的原 root-profiles 通过，实际普通服务 Source/catalog 仍匹配既有独立批准，无需更新批准输入；完整 producer 在 prepare-kernels 的 NORMAL root_index3 返回 InvalidArtifact，未完成机器生成或 Native13。实际 NORMAL Assembler PT_LOAD 映射从394页变为408页，恰好增加catalog窗口的14页。原 Assembler role 的1492/1248/1488上限包含旧2页窗口，现按 `1490/1246/1486 + catalog_pages` 派生，16页窗口得到1506/1262/1502，保持原有余量，不更改其他role或普通Source上限。同批gen224实际输入经修正后的原host prepare-kernels命令成功（exit0），日志 `/tmp/scriptos-m1-d3-package-window-budget-diagnostic.log`、诊断产物 `/tmp/scriptos-m1-d3-gen224-window-budget-diagnostic`；该定向诊断不能替代完整机器生成。

Audit preseal目前对所有非容量错误立即stage8退出，其中原Raw helper可能在4次尝试后返回已关闭descriptor且未Start的WouldBlock。现仅在prefix尚未Seal的该精确错误上回到原收集循环，记录仍由原collector持有，下一轮重新观察checkpoint/prefix；未知结果和其他失败仍终止。此改动修复独立确认的可恢复路径，不称它是gen223统一stage8的已证实原因，不改尝试次数、Yield策略或deadline。该改动尚未进入gen224冻结输入，需下一完整代编译与实际Guest验证。

生产代码中扩大后的WINDOW_BYTES仅用于原Package静态PEER_OUTPUT及Assembler既有owner窗口，没有新增64KiB栈数组。gen225将从新冻结输入执行原完整57步及Native13，再验证真实Source读取、Audit及后续M1主链；M1仍未完成。


gen225 原完整 producer 已通过 root-profiles、全部13根编译、prepare-kernels、两 kernel、assemble-source 和 HiveBase；原 Native 门在 SYSTEM Audit 的源码指纹核对处停止（尚未完成13根栈证明），未启动Guest。新增preseal控制流遗漏更新bin/audit.rs的独立sort指纹。对比gen224冻结源确认唯一差异为封存前已知关闭Start暂忙返回原collector循环；select_prefix、2048记录guard、排序类型、Rust算法与递归界限均保持。现更新对应完整文件SHA为 `b20022b2b48fbef9a779b87e50f233c849ab56ef19cf7f739dae9d51d90713c8` 并补充审阅注释，13项原sort测试通过。对gen225实际SYSTEM Audit调用图副本运行更新后的原sort与call-depth脚本，得到 `OK _start 27168`，低于原65264门；日志 `/tmp/scriptos-m1-d3-gen225-audit-sort-diagnostic.log`。这是定向诊断，不替代原全13根或完整producer。直接使用新checkout verifier读取旧代因source inventory变化被正确拒绝，没有绕过该门或覆盖旧记录。下一gen226从新冻结输入完整重建，原225记为terminal exit1，M1与Guest仍开放。


gen226 从新冻结输入完整成功：原57步、source_inputs_unchanged=true，原13根 Native Stack/SP PASS。未改变原栈门/排序或递归界限；完整产物 `/tmp/scriptos-m1-d3-gen226-output`，source SHA-256 `ae2f68a181e8184178a086c4719799716793638eab81570c89112da23027c253`、签名raw `b9aebb68160b0789e05a8e860330a01a852f967942a9128f8a9289adfcb20c50`。该代包含64KiB原catalog窗口、精确+14页的Assembler角色预算及Audit封存前已知未Start暂忙返回原循环。真实Guest已启动，继续验证Source读取、NORMAL包范围与Audit，不将静态成功称为M1完成。


gen226 Guest运行中检查点：SYSTEM7在elapsed240.909s、NORMAL3在152.028s成功；NORMAL Audit实际新ELF `0b9482f3693a1c250450221cbdbe024a1da58860e86fcd6e1f5daf2fb8e3b7ed` 的公开ABI ring于152.029s按当前GP/main字节确认后启用。仍无Package Ready8/Source读取完成证据，原Guest继续，不按观察时长重启。

Source6后续独立清点：`BootPrivateHandoffOwner::acknowledge_channel_terminal`（boot_private_handoff.rs2365起）现要求terminal已投递，预检两侧lease清理后清双RX/TX并重置同一pending request/terminal；`submit_channel_terminal`只接受一个关联terminal，协议没有chunk/continue ACK。SoS在原ACK后才release retained Buffer与transport Invocation引用（production_runtime.rs17248/17710起）。本地Source构造的Creation仍由当前MM与实际Package的原Reply复合认证；普通Move本身有原IPC escrow，但不能把外VM Source数值或已结束范围读取当本地Source。该清点仅定位后续实现位置，未放宽policy、factory、Source6 mask或终态附件门，不能计作Source6实现。


gen226 第一轮真实Guest自然停止于elapsed1224.618s的SYSTEM formal_runtime_stop；此前Package Ready8在1119.855s成功，SYSTEM Assembler实际ELF `97577c379a9a1708c7be0b020336cd4f40054f9c45bbae6406d1e54a9bb69fcf` 的GP/main64身份在1126.879s确认。Source reader在1191.822s进入，首个DescribeSession Snapshot成功、InvokeStart返回规范WouldBlock10、descriptor Close空成功，随后Clock Snapshot成功并进入原Sleep；尚未取得完整Source读取成功证据，也未返回Source失败。终态是另一Native的EndpointReceive：GP0x988a1800/base0x988a1000、ecall offset0x9e8唯一匹配本轮SYSTEM Package，kernel base0x590f7000、RA offset0x1a2e8e来自共享stop block0x1a2e86。不能据此把停止归因为Source内容或Audit。SYSTEM8/NORMAL3，终态完整归档 `/tmp/scriptos-m1-d3-gen226-system-eight-stop`；签名输入hash保持，runner/QEMU/GDB均自然退出。

同一实际kernel的该stop block在formal_runtime_dispatch_rust内有32个条件跳入和1个相关fallthrough位置。第二轮沿同一原完整226制品启动，私有观察器仅在当前实际Source helper进入后启用33个代码地址标记，保存最后经过的代码位置，后续自然停止时落盘；没有私有Rust enum、原始栈或秘密payload读取，没有产品策略/预算/调用语义修改。分支表 `/tmp/scriptos-m1-d3-gen226-kernel-stop-branches.json`，绑定实际SYSTEM kernel SHA-256 `d8100642d06aae2e361fd4621c1b1ac9fd39b7442f15d7591756503c64dcefab`。这仍是主链诊断，不算Source读取或M1完成。


gen226 第二轮在elapsed1071.002s自然停于同一SYSTEM shared stop，Package Ready8为1064.695s；同一Package Native EndpointReceive/ecall0x9e8及kernel RA0x1a2e8e，当前Source reader尚未进入，33个Source-entry后标记因而尚未启用。这表明Source Sleep不是此停止的必要前置，不能以第一轮时间邻近归因。终态归档 `/tmp/scriptos-m1-d3-gen226-second-system-eight-stop`，原制品不变。第三轮同制品将标记启用点提前至SYSTEM5，覆盖既有SYSTEM6与8停止；仅记录代码路径与当前kernel上下文，无产品改动，继续原主链定位。


64KiB目标接收局部覆盖补齐：现有 `ipc_core::tests::peer_receive_buffer_uses_bounded_receive_without_local_bulk_loan` 原用64字节，现仅将原binding长度改为原channel的MAX_COPY_BYTES=65536，不新增测试owner或fixture。真实ObjectAuthority/IPC/HandleTable路径的prepare enqueue、创建PeerReceive Buffer、reserve/publish Borrow、bounded Receive重验/交付、Reply与最后释放，以及原stale invocation/provider/AS、错误rights/terminal disposition控制全部通过（原单测试内5个case）。日志 `/tmp/scriptos-m1-d3-peer-receive-window64k.log`。该控制排除了此受控路径的单纯长度上限拒绝；不代签实际M1当前policy/资源/调度，也不称已修复SYSTEM stop。第三轮Guest已在SYSTEM5（elapsed169.638s）实际启用33个代码路径标记，继续同一运行。


第三轮观察范围收敛：SYSTEM5启用的代码标记在Package Ready前已记到约103822次dispatcher路径检查，调试开销明显。elapsed1412.454s通过原GDB live-probe入口暂停配置并继续同一QEMU，将33标记暂关，改在SYSTEM8 Ready回执后立即启用，仍覆盖同轮前两次实际8后停止；未重启、未改运行输入/产品状态。仅保留PC/符号地址及既有ABI/CSR元数据，不落原始栈或秘密payload。未来私有观察器文件也同步SYS8启用。此为减少观察开销，不是产品性能修复或停止原因结论。


gen226 第三轮在elapsed2139.977s自然停止。SYSTEM8为1899.541s；33个代码标记在其后重新启用，实际最后经过的分支为kernel offset0x1a3176，正是 `progress_formal_local_workspace_request` 错误返回进入共享stop的检查。硬件/栈/continuation、binding refresh分支此前均通过；本轮Native是同一实际Package的Clock读取（ecall0x798），并不限于前两次EndpointReceive。因此已将停止定位到全局peer请求进展入口，而不是某个Native方法或Source Sleep。原输入签名raw hash不变，终态及失败盘归档 `/tmp/scriptos-m1-d3-gen226-third-ingress-stop`；具体准入status尚未取得，不能据此声称某一资源耗尽。

修复原入口的失败传播：仅在原 IPC prepare/rollback 完成、尚无已发布业务的门内，把WouldBlock/AuditUnavailable/ResourceExhausted/HandleTableFull延后，保留同一未ACK帧；当前binding暂缺也不消费帧。其余规范准入拒绝记在同一boot peer-call槽的 `Result<ObjectRef,KernelStatus>`，通过原terminal回传transport error，不创建假Invocation。消费者只接受Ok(actualInvocation)，ACK后的回收只release真实Invocation；copy借用预留失败仍先release Receiver Buffer再abort，commit/publish与受保护协议错误仍保持原fatal invariant。无新registry/重试次数/预算，原caller deadline不重设。此修复针对已观测入口错误的传播，实际拒绝原因与主链效果仍待新Guest。

Host IPC peer定向组2通过/1失败，失败的source-submit测试在未修改gen226冻结输入上同样返回InvalidDescriptor（期望WouldBlock）；其测试及对应IPC submission产品代码未由本次修改，不混入该fixture债务修复，也不称整组全绿。64KiB target Borrow接收和peer caller/reply控制通过；原transport/provider失败copy-free wire测试通过；当前formal-m1实际RV64 lib检查通过，日志 `/tmp/scriptos-m1-d3-peer-{admission-ipc,admission-source-baseline,admission-rv,refusal-wire}.log`。窄对抗性复查确认分类路径均未发布或已回滚，拒绝无假对象释放，已发布的invariant错误未被降级。下一完整gen227冻结并沿原57步/Native13验收。


gen227 完整原producer成功：57步、source_inputs_unchanged=true、原13根Native Stack/SP PASS；独立Source批准未更新，root-profiles通过。source SHA-256 `262621351a4fb38d46e4e06d69d49b8c10aacb58b949909318d863bb3fe0b288`，签名raw `2a4e83c34453e6b4b282d10e787c18708f7e9714f09fbb36acc81c8f8247d102`，产物 `/tmp/scriptos-m1-d3-gen227-output`。新Guest启动前私有观察器因 `submit_local_workspace_terminal` 已被优化内联、无独立符号而停止（尚未启动QEMU）；该仅用于诊断的提交点改为可缺省，实际Native peer TakeResult公开envelope与原所有运行验收条件保留。`--prepare-only` 已按新实际ELF事实通过，旧gen226 Kernel的33点表已归档，随后启动新Guest。具体拒绝原因与实际主链尚待运行，不称M1完成。


gen227 本轮运行检查点：SYSTEM8在elapsed1000.041s成功，NORMAL3为146.919s。SYSTEM Assembler实际main64/GP身份在1005.892s确认；Source reader在1060.896s进入，首个Snapshot80B成功、Start返回WouldBlock10、descriptor Close空成功、Clock成功，1061.018s进入原Sleep。当前尚无该Sleep返回或完整Source读取证据。NORMAL侧规范成功peer TakeResult持续推进，最近至elapsed2110.941s；这些回执未按当前调用方GP/代码重新认证为具体业务进度，不据长度猜测Source或包读取完成。原runner/QEMU/GDB继续运行，无自然终态，保留同一Guest；M1/B3仍开放。


沿当前Source Sleep检查发现独立的deadline进展缺口：正式dispatcher的active ecall入口仅投影已完成Wait；`WaitCore::expire_due`的生产调用都在resumable idle。只要其它root继续运行和发起syscall，已到期Sleep可能一直未进入Ready。隔离复现旧投影行为时，原Publication/WaitCore中的零spec Sleep在到期20/epoch1后仍为Waiting，回归以Waiting!=Ready失败（`/tmp/scriptos-m1-d3-active-wait-red.log`）。这证明局部接线缺口，不把它直接认作gen227当前尚未返回Sleep的唯一原因。

现仅在已认证的active user-ecall入口读取原BootMonotonic，复用同一WaitCore的`expire_due`，再走原`project_completed_waits`。四类TerminalOnly路由保留原投影、不新增expiry，idle的原计时/唤醒流程保持；没有第二wake队列、新owner、deadline延长或Native异步抢占。窄对抗审查未发现重复terminal/消费或越过TerminalOnly的问题。回归确认未到期保持Waiting、到期/epoch变化按原status完成、同一wait token已消费、重复推进不重放、running thread/context/satp/kernel-stack tuple保持，下一原Yield可选该Ready线程。新增回归1项、原idle2项、Yield1项及future/timer blocked候选1项通过；当前formal-m1实际RV64 lib check通过，`git diff --check`通过。日志 `/tmp/scriptos-m1-d3-active-wait-{green,idle,yield,availability,rv}.log`。

以上deadline接线与独立B3测试夹具校正在gen227冻结之后，不改变该运行的输入或Guest内存。下一gen228以新冻结输入执行原完整producer与13根栈门；当前gen227继续同一运行，不按时长重启，Source6/NORMAL4及M1仍开放。


gen228 原完整producer成功：57 calls、source_inputs_unchanged=true、原13根Native Stack/SP PASS（static only，runtime_admission仍false）。独立批准Source未变化，root-profiles通过；新source SHA-256 `33fe421760354f143e4150c39f393e18802888cc084c91cc6a557cccc25cf5e1`，签名raw `a96127a00cfc2fad381f38e1a58b779c721154f7038f8a814dc49c27c5c92620`，完整输出 `/tmp/scriptos-m1-d3-gen228-output`。为验证已独立复现/修复的active deadline接线，gen227按产品换代主动中断，最后观测SYSTEM8/NORMAL3、peer成功至elapsed2745.990s、Source未完成；不是自然失败或成功，也不以观察时长作为失败依据。旧runner完成QEMU清理，原签名raw未变。

该轮归档存在证据损失：目录重命名后，同一shell的cwd仍指向新归档目录；随后prepare-only误清理旧events/GDB/QEMU等文本观察日志，并用228元数据覆盖旧symbols/observe。未启动额外Guest。`/tmp/scriptos-m1-d3-gen227-superseded-active-wait/controlled-interruption.json`和完整run.raw保留，私有盘SHA-256 `d4c985baa6f2ffe1bebba48c67fe2979d7cdded012ade927377e5542d8b11b2f`与误操作前实际读取回执一致；缺失清单及限制见同目录`evidence-loss.json`。本文早前检查点及对话中的公开读取只是部分证据，不宣称恢复了完整旧轨迹。

新228 Guest已在独立exec中以实际228 ELF完成prepare-only并启动，继续原SYSTEM9/NORMAL4、UART/Terminal/trusted交互门；不是复用旧内存运行。原13根proof消费者完成后清理独占target3286981236B（receipt `/tmp/scriptos-m1-d3-gen228-target-cleanup.json`），产物/日志保留。当前Source读取和M1运行完成仍待该新Guest直接证明；Source6仍开放。


gen228 Guest自然停止于elapsed192.935s的SYSTEM RawStore ReadyFailed：SYSTEM5/NORMAL3，实际RawStore ELF `6f2db84c0f48a2eab143ad762b476edd251bfd27ab8f0e5fafd4f604f9ecba6b`，公开GP/base0x80379800/0x80379000、ecall0x1887a及RA0x484a对应实际`fail_before_ready`。按原RawStore Failure v1 domain、stage/status小端编码枚举1..32，公开digest `acacd2ccd46acbda354d4d5100e1ecbe19a2692d057a4eff52669fad3192eb99`唯一匹配ReservedPrefixRead8/status10 WouldBlock；计算依据见 `/tmp/scriptos-m1-d3-gen228-failure-stage.json`。本轮未进入Source reader，不把该失败当作Source读取/active Sleep修复的运行验收。终态完整归档 `/tmp/scriptos-m1-d3-gen228-system-five-stop`，全部进程退出；签名输入保持，私有失败盘hash `781b45b08974fd7e0e8ff977cd8b8593c8fc7a3a255c597be52450240da9f958`。

同一page-read控制已拥有typed `RawStoreBlockCallError::StartRefused`，但bootstrap在重试分类前擦为普通Kernel错误，从而把规范Start暂忙当fatal。现仅在`read_page_into_owner_buffer`保留精确`StartRefused(WouldBlock)`并返回原retry循环的None；其它转换与路径保持。`start_block_invocation`只有Start拒绝且descriptor Close成功才保留该variant；关闭未知及已接受Invocation后的Wait/Take/Reply错误仍不匹配。仍共用原四次尝试/三次Yield，不加一层retry或预算。窄对抗复查无明确问题。原runtime Block三项与bootstrap retry三项控制通过，日志 `/tmp/scriptos-m1-d3-raw-bootstrap-{start-refusal-controls,retry-controls}.log`；这些Host机制控制不编译Native-only page read，实际新接线由下一完整gen229原Native构建/Guest验证。`git diff --check`通过。


gen229 从新冻结输入完整通过原57步，source_inputs_unchanged=true，13根Native Stack/SP PASS，root-profiles匹配原独立批准，未重签批准Source。source SHA-256 `f4f660343f64c1fc7027e444748fa192b22f4b2de8aeba35170d866a60485793`，签名raw `e0b32aca378231d9c5a9e5597e272653bb71d24c663daa0707fe62ba8c89d455`；完整输出 `/tmp/scriptos-m1-d3-gen229-output`。实际ELF prepare-only独立执行成功后，已启动新Guest验证RawStore bootstrap精确Start拒绝重试和后续主链。该静态成功不代签运行；M1仍开放。原proof消费结束后清理独占target3286981237B，产物/日志保留。


gen229 真实运行已越过前代实际失败：SYSTEM RawStore在elapsed190.470s提交原第6根Ready，status0、PC前进、空residue；实际RawStore ELF SHA-256 `2714d2093b359185ed4b9c8dbc21028bf7e9f23697de737f5d068f3b8ed27427`。这直接证明bootstrap页读取已完成此前ReservedPrefixRead失败点并完成本轮mount/Ready。NORMAL3亦已成功。原Guest继续验证后续Source/完整M1，尚无Source读完或NORMAL4证据，不据此关闭M1。


gen229 于elapsed714.731s自然返回SYSTEM Package ReadyFailed，SYSTEM7/NORMAL3，public status10、digest `d19cd9b18bbc14df056c2a5123a00c47965f298a130ab35388deaff02b4c9959`。按实际Package ELF的ecall0x6834与RA0x681a/GP/base0x85ddb800/0x85ddb000确认Package；原Package Failure v1 digest唯一匹配Heap9/WouldBlock10、无额外exhaustion字段（`/tmp/scriptos-m1-d3-gen229-failure-stage.json`）。后续按实际函数尺寸复核，RA属于共用`fail_with_exhaustion`（0x664a,size0x20e），不在`acquire_source_window`（0x6858,size0x468）内；此前Source-window调用点的解释撤回。该轨迹不提供具体heap caller/MM phase，也不能证明完整winner检查通过；尚未Package Ready或Source reader。本轮完整终态/文本/私有盘已归档 `/tmp/scriptos-m1-d3-gen229-system-seven-stop`，全部进程退出，签名输入未变，私有盘hash `660d91d89c13938556c4d1b7b945418d00ca32d7ad21ed5fcebe928d53d52723`。

原MM client只对Ordinary请求的规范Start WouldBlock关闭descriptor并进入原Yield；BulkWindow落入普通错误，可使Package的finish_pending报告Heap10。该代码缺口由Host独立复现，旧Guest Heap9未提供具体caller。Yield本身的规范暂忙也仅为Ordinary保留phase。现去除这两处请求类型限制，所有现有MM请求复用相同已知无效应分支，原请求ID、outer deadline、descriptor/Invocation关闭规则及驱动64次上限保持。未知结果及非规范成功仍Poison、不重放。统一合同的静态缺口及Host复现已确认；旧Guest统一Heap10不含MM phase，尚不声称实际只经过Start或Yield的某一条。

原start-backpressure测试扩入与Package相同的无guard BulkWindow；FakeMm Clock原先返回零频率，已仅在测试中按当前ABI改为非零，避免在Clock阶段提前拒绝。合法夹具在旧产品代码明确得到BulkWindow `(snapshot,close,yield)=(0,0,0)`、期望`(0,0,3)`；修复后34项memory client测试全部通过，包含原Ordinary/SourceMove、BulkWindow、未知Close/结果、原deadline/请求ID与有限进展控制。日志 `/tmp/scriptos-m1-d3-bulk-start-backpressure-{red,green}.log`，窄对抗审查无明确问题，`git diff --check`通过。实际Native与后续启动由新完整机器验证。

Source6数据帧原型尚未测试或接入owner，已单独保留 `/tmp/scriptos-m1-source-chunk-prototype.patch`及说明JSON；当前共享wire文件恢复为gen229冻结版本，没有将该未完成协议混入本轮SDK修复，也不称Source6已实现。


gen230 原producer完成新SDK下实际普通服务制品后，在原root-profiles门拒绝旧独立Source选择，exit1；无completed、Native13或Guest，不记作完整成功。同轮原host producer的`derive-service-inputs`已从其实际输入重新派生SYSTEM/NORMAL Source与catalog。逐制品对比12个ELF/app，credential、terminal、vfs三个改变，9个保持；原Source长度30007/15323B、owner limits和部署instance顺序全部保持。现仅更新原机器两侧Source ObjectId/complete SelectionId及catalog ObjectId/commitment/原catalog bytes；不改信任、Source长度、owner/resource limits或部署序。新SYSTEM/NORMAL Source ID为 `9bde45b8317aa11952abf3a047e5564f2f3398d7c84f47d9410267e5c46a6820` / `df43b3c9441344a452044b85058e8a046e908e964b19291b2cd629c808068202`，catalog仍1994B且store不变。依据、原前后hash、实际派生和对比见 `/tmp/scriptos-m1-d3-gen230-source-approval-renewal.json`、`/tmp/scriptos-m1-d3-gen230-derived-inputs-review.json`。下一gen231从新冻结输入执行原完整producer，不续跑或签发失败230；M1仍开放。


gen231 从新批准输入完整通过原57步、source_inputs_unchanged=true及原13根Native Stack/SP PASS；root-profiles通过。source SHA-256 `de3e2abd2a9a03175cb5aa19ffd9f4d36b8b3c6cdaf2c00afe8539273368ea8d`，签名raw `c5f4ab8f586d9177f9b5ab537ab4059347cd7bf42554d3b4e4ffb4ca21c4d42e`，产物 `/tmp/scriptos-m1-d3-gen231-output`。实际ELF prepare-only独立执行成功后已启动新Guest，验证SDK规范BulkWindow暂忙等待及后续主链；静态proof不代签运行。清理原proof消费者用完的独占target3286979836B，产物/日志保留。

等待期间，Root中的Source数据帧切片取代前述未测原型：AcquireSource无Borrow请求形状、SourceChunk编码/解码与原terminal关联共用字段已实现，416B header+64KiB数据落在原66000B/17页背板中，encode_prefix可直接向TX后缀复制真实Source页。没有foreign Source handle或Native结果/能力铸造；AcquireSource空成功terminal被拒绝，规范失败保持原typed decoder。新增三项场景及原42项通道控制共45项通过，包含部分/整块/多块末尾、TX直接分段写入、binding/对象/range漂移和非认证payload区别；日志 `/tmp/scriptos-m1-d3-source-chunk-wire-final.log`，窄对抗审查无明确问题。源码切片见 `/tmp/scriptos-m1-source-chunk-wire-tested.patch` 与接口文档Source数据帧节。此切片在gen231冻结之后，未进入该Guest；HS continuation、实际Source escrow、目标MM import/seal/local cap与最终ACK尚未接通，mask仍31，Source6和M1继续开放。


gen231 在elapsed766.388s自然返回SYSTEM Package ReadyFailed；SYSTEM7/NORMAL3，公开digest `c09058f7f62f3ec44180fa5af0d5f5d83313ba17a291176ff08e6db402040a86`唯一匹配Catalog6/WrongState22、无exhaustion字段。ecall0x6834/RA0x681a仍来自实际Package共用失败helper，不提供具体catalog阶段或内部错误类别；不能把该终态归因为Source-window或新的Source帧切片（该切片不在冻结231内）。完整终态/文本/私有盘归档 `/tmp/scriptos-m1-d3-gen231-system-seven-stop`，所有进程退出，签名输入hash保持；私有失败盘hash `27ea2747ff5c620cab350ee36431114b036a8d40c969c9fb2f6af6361b46af84`。诊断 `/tmp/scriptos-m1-d3-gen231-failure-stage.json`。

本轮同时更正gen229的RA解释：实际函数范围表明它是共用失败helper，不能用前置local label猜作`acquire_source_window`。正文及原诊断JSON已修正；Heap9/status10事实保持，SDK规范暂忙处理依其独立red/green控制成立，实际具体MM phase未获该旧轨迹证明。下一同制品诊断只记录当前实际Package phase代码命中与最后64条公开Native ABI/InvocationResultEnvelope元数据，保持原运行/完成门，不读Rust enum、descriptor/payload或原始栈。


同一原完整231制品第二轮已启动，第一轮为上述已归档自然终态。新私有观察器从本轮实际Package ELF派生四个phase代码地址，基于公开GP/sepc/ecall与当前main64代码确认Native placement；阶段命中后仅保留最后64条公开ABI/结果envelope元数据。TakeResult读取严格受call kind/type/op、成功状态、返回长度48..112和原capacity约束；原gates不变。准备检查独立执行exit0，探针使用每个ecall固定一组request/return BP，不随调用数分配新BP。该轮用于定位Catalog6，尚不能从未收集到的phase/回执推断原因；继续同一Guest。


gen231第二轮在elapsed1210.859s自然返回同一Catalog6/WrongState22；SYSTEM7/NORMAL3。实际Package main64代码、GP与hgatp匹配后，phase先后命中bind_published_catalog、verify_history_records、verify_winner_records；未进入acquire_source_window。最后64条公开回执主要为MM DecommitAnonymous（op7），Pending4随后同request成功，不能误解释为RawStore Conflict；该有限ring不足以保留最后Raw业务调用。完整归档 `/tmp/scriptos-m1-d3-gen231-second-system-seven-stop`，终态 `/tmp/scriptos-m1-d3-gen231-second-terminal.json`。原producer已在Host对实际普通包执行同一Native profile门，但不证明Guest中的数据读取/验证成功。第三次观察器因缺少私有JSON元数据而在加载时exit1，原目录保留 `/tmp/scriptos-m1-d3-gen231-third-harness-load-error`，不称新Guest终态或产品失败；修正后第四轮同签名制品已启动，增加实际验证函数代码点计数及独立32条Raw业务回执ring，不读私有Rust布局/栈/payload，仍保留原完成条件。

Root继续实现Source传输的原owner状态转换：同BootPrivateHandoffOwner保存已ACK的完整ContentBinding/下一offset，中间块ACK仅清NORMAL RX及SYSTEM响应暂存，两份原请求和单在途状态保留；末块或原规范失败terminal ACK才完整清理。使用原17页/66000B背板及原三项响应doorbell，不新建owner/队列/序列；实际MM结果未知时不得ACK的规则由后续目标MM接线落实，当前尚未启用。重复/跳块、完整binding七类漂移与两块成功控制和原45项通道用例共46项通过，日志 `/tmp/scriptos-m1-d3-source-chunk-continuation-test.log`；实际RV64 HiveBase formal-boot/c4-memory-import库编译通过，日志 `/tmp/scriptos-m1-d3-source-chunk-owner-rv.log`；窄对抗审查无明确问题。直接macOS HiveBase测试在既有sbi-rt43个RISC-V寄存器错误处失败，日志 `/tmp/scriptos-m1-d3-source-chunk-owner-test.log`，不计测试通过。生产ACK清理分支编译验证不等于实际Guest分块/MM/Source交付；mask仍31，Source6与M1继续开放。


额外同输入对照仅用于当前Catalog失败：原gen231 inputs/ordinary的13个真实manifest/object逐包复制到现有NativeHeap，在保留1994B catalog、原record/mapping scratch的Entry近似live下界下，调用同一`native_profile::check_package`，13项均Ok，临时单测1/1通过，日志 `/tmp/scriptos-m1-d3-native-corpus-replay.log`。此对照不读取实际Guest内存，也不重放RawStore/证明验证，不能据此排除Guest读取/存储或实际硬件MM生命周期问题。私有单测/runner保留在 `/tmp/scriptos-m1-d3-native-corpus-replay-{test.rs,run.py}`；结束已恢复两个原测试文件且前后SHA一致，receipt `/tmp/scriptos-m1-d3-native-corpus-replay-source-restored.json`。开发时两次夹具编译错误（ToOwned trait/type inference）及首次分配abort日志各自保留；abort来自既有CatalogHeapMm FakeClock返回frequency=0、未进入产品分配，不称实际产品反例。仅临时把该夹具频率改为1完成合法对照后恢复，测试夹具债务与当前产品改动分开。后续不重复扩大Host门，等待当前Guest的实际代码路径回执。


Source帧的SoS原响应入口已补齐：`BootResidentGatewayAdapter::with_local_workspace_response`复用原transport及quarantine/current-pair方向检查，callback不得保留RX引用或隐式ACK；原typed Terminal路径改用该共同入口，仍执行原Terminal严格解码。原响应doorbell读/写长度可承载65952B SourceChunk；分段提交只接受原264B Terminal或416B Source header和各自总长上限。原TX输出暂存统一为`stage_local_workspace_response_output(header_bytes, bytes, fill)`，原普通结果唯一调用仍指定264B，后续Source调用可指定416B，不加另一套Source transport方法、背板、owner、grant或mask。原gateway单测扩入最大Source帧可读/不ACK、错currentpair/quarantine拒绝，Luna定向单测1/1通过（命令`rustup run nightly-2026-07-20 cargo test -p sos-kernel --lib --features c4-memory-import protected_request_and_terminal_rx_are_decoded_without_acknowledging`，CARGO_TARGET_DIR为原integration-target，exit0；原始输出在工具转录，未另存日志）。Root复查代码并完成实际JSON RV64 formal-m1/package-verification库check，最终日志 `/tmp/scriptos-m1-d3-source-response-rv-final.log`；`git diff --check`通过。该切片仍在冻结231之外；没有声称实际Source producer/目标MM/原Invocation本地Source结果已经接通。


同第四轮Guest在elapsed1551.324s通过原GDB live-probe循环读取已采集的有限metadata后立即恢复，未换Guest、未重启。该时刻已进入第9次Native profile/contents检查，前8次到达attributes检查，attestation accept18次；已返回4565次公开kernel call均status0，最近RawStore ReadObjectRange的171256B末尾、4096B index与512B证明读取均成功且Invocation关闭。该证据说明本轮仍在实际验证中，不能用前两轮终态时间推定停滞或复现失败。仅收集寄存器/代码位置及已有公开ring元数据，不读Rust布局、descriptor/payload或原始栈；完整事件保留于当前Guest events。继续同一轮直至原Ready/失败事实。


第四轮gen231现已自然终止并完整归档 `/tmp/scriptos-m1-d3-gen231-fourth-system-eight-stop`（receipt `/tmp/scriptos-m1-d3-gen231-fourth-terminal.json`）。Package本轮完成13个winner的Native profile/contents/attributes，2058.527s进入实际source-window取得阶段，2059.091s成功接受SYSTEM第8个Ready；这是同一原签名制品的真实运行通过，不归因于冻结之后的SourceChunk/HS/gateway切片。SYSTEM Assembler取得目录并进入实际Source reader；Raw Start WouldBlock的descriptor关闭成功，Sleep26/31/43均返回DeadlineExceeded8后继续原请求，后续Raw读取成功，补上active-wait expiry/同end重试的实际运行证据。

本轮最终elapsed2696.700s的SYSTEM Assembler ReadyFailed status14/digest `f0edaa588b876245f9b906c15de8b5b1bd04251372b18b8597e2ddba83d5eee4`，按原domain/LEu32枚举唯一匹配PackageContent13、Kernel14；并非Source12。实际公开调用134为Package ReadCatalogRange Start→ResourceExhausted14，135 descriptor Close→0，随后136报告失败；请求未接受。原签名raw保持`c5f4ab8f586d9177f9b5ab537ab4059347cd7bf42554d3b4e4ffb4ca21c4d42e`，私有终态盘`f1950c797229887cddc24e1ef52d2c6dfad288cda94c288b84ccb8b31c925a12`。精确阶段计算 `/tmp/scriptos-m1-d3-gen231-fourth-failure-stage.json`。本回执不唯一证明Kernel内ResourceExhausted分支；当前Endpoint满队列明确按合同返回该状态，而Package queueunits=1，两Assembler可并发准入。

最小修复仅扩展Assembler现有Package准入等待：规范Start ResourceExhausted且原descriptor Close成功，与WouldBlock共用原descriptor、同一absolute end、epoch检查及Sleep；已接受Invocation、未知/非规范结果、close失败、provider/Take/Wait错误不进入新Start。没有新counter、deadline、queue、owner或policy/grant。合法FakeClock频率由0改1，原readiness用例扩入Describe/ReadRange两个Resource14及已接受/未知close对照；旧产品red在Resource14被立即返回，修复后定向1/1绿，日志 `/tmp/scriptos-m1-d3-catalog-admission-resource-{red,green}.log`。窄对抗复查无明确问题。模块扩测14通过/18失败，均在旧Fixture/Contract/Manifest构造处提前失败，见 `/tmp/scriptos-m1-d3-catalog-admission-resource-module.log`；本片不修旧普通包fixture，不称全套通过。实际新机器仍消费原producer新建普通包。只复核/更新assembler_catalog原sort输入pin为 `da6184e547d802d0754bf475e1609fc4374143eaced4fa54021b2cbc4b29363e`，新分支不改sort element/key/count或递归边，原sort13控制通过（`/tmp/scriptos-m1-d3-catalog-admission-sort.log`）。下一完整gen232从新冻结Root构建，M1继续开放。


gen232原producer在生成新实际普通包后由root-profiles拒绝旧独立Source身份，exit1；没有completed/Native13/Guest通过。原同版本host producer derive-service-inputs重新派生后，比对13个ELF-magic输入（包含无后缀app与provider1 `.so`），12个改变，provider1 shared object保持；SYSTEM/NORMAL Source长度30007/15323、owner limits、deployment顺序及catalog store/1994B长度均不变。现仅更新原六项独立批准身份数组与catalog bytes，不改limits/grants/trust。SYSTEM Source/selection为`582f05a42230f3329cb715dcec2271a0786201ec97ab912e1e460d0f467fae49` / `933a47d5afd2d36f6389e3ab51d80241e33a3fcc484f7ec88c3b7a67bc63d149`；NORMAL为`8ffdfbc9d6643fbaeb12f1456767dc370cf70e3316057739cb15c0c50c11c81c` / `841c407ca313c0fe661ce3246b100bf2ed55f1474be3ef859e08c2b94f9aae2e`。依据 `/tmp/scriptos-m1-d3-gen232-{derived-inputs-review,source-approval-renewal}.json`。232独占target1620693834B已清，输出/日志/冻结输入保持；下一原完整gen233重新冻结构建，不续签失败232。


gen233已从更新批准身份的新冻结输入通过原完整57步，source_inputs_unchanged=true；原Native Stack/SP proof为PASS13、inputs_stable=true。source SHA `ed47414363455a94182aaa2c01ebc8403db472756d9800f2bd8780e521b0e54c`，签名raw `8730729b1493e99165c40c12999bc5d60e78cf5cbd0d5ceda9d0d43cd70f3ae7`，输出 `/tmp/scriptos-m1-d3-gen233-output`。为新增HS分块ACK实际代码另跑原HS stack proof，`_start=124016`、`_boot_kernel_trap_entry=99936`，均在原131072B上限；原日志 `/tmp/scriptos-m1-d3-gen233-hs-stack.log`，proof artifacts目录 `/tmp/scriptos-m1-d3-gen233-hs-stack.txt`。所有proof消费者完成后清理独占target3288105406B；输出、proof、日志、冻结源码保留。

当前Root仅进一步校正准入等待单测的时间模型：FakeSleep推进至其wake tick，正例用实际Assembler请求窗口，确保Sleep返回后仍在原end之前，而不是短窗口到期后的假成功；频率仍按当前ABI非零。新定向绿1/1见同一green日志，早期green保留为`-green-v1.log`；生产修复与gen233冻结代码一致，仅cfg(test)夹具在冻结之后调整。新Guest已在独立prepare-only exit0后运行（session58628，原pids5902/5950/5992），仅保留原完成条件与有限Assembler启动回执；不再启用Package逐syscall ring，已有13次验证/Ready8证据由前一实际轮保留。Source回执最多200次并在SYSTEM9 Ready后退出范围。当前仍待实际新ReadCatalogRange/后续运行结果，Static PASS不代签M1完成。


gen233第一轮在elapsed792.733s自然返回Package Catalog6/WrongState22（同digest `c09058f7f62f3ec44180fa5af0d5f5d83313ba17a291176ff08e6db402040a86`），SYSTEM7/NORMAL3。原准入Resource14修复尚未走到，当前有限观察不提供Catalog内部原因，不归因于冻结之后的Source代码。完整现场归档 `/tmp/scriptos-m1-d3-gen233-system-seven-stop`，receipt `/tmp/scriptos-m1-d3-gen233-terminal.json`；三进程已退出，原签名盘保持`8730729b1493e99165c40c12999bc5d60e78cf5cbd0d5ceda9d0d43cd70f3ae7`，私有终态盘`086896313d22cc51b89a3aaedce9981d187cf08187141a1c59840859ff8c28ff`。

自然终态后，第二轮同签名233由显式repo cwd独立prepare-only exit0后启动（session13154，runner18540/QEMU18556/GDB18559）。保留原完成门，仅增加最后32条RawStore业务回执与Package phase/validation计数；只对实际Raw accepted Invocation读规范成功TakeResult envelope，不读MM envelope、descriptor或payload。原动态探针已在elapsed342.425s凭实际GP/sepc/hgatp与ELF main64 bytes自行绑定Package，344.236s进入bind_published_catalog，378.871/378.872s进入history/winner验证。Root先前因尚未看到新事件提交了原GDB live-probe请求；elapsed370.760s同Guest短暂停机自动记录寄存器及仅指令地址/符号的回溯，不输出参数或栈字节。处理该请求时探针已bound，候选补丁没有安装新BP或重绑，随后同Guest恢复；后续public sample已改为仅寄存器，不再展开回溯。该观察不改变原gates，不计一次重启或终态。

Root同时接入Source6的SYSTEM源端代码：原Package成功peer Reply的typed composite核actual Source/原current-MM producer、keeper、revision/index与grant；原IPC预览只保留exact capability证据，成功ProviderReply才在统一commit门`consume_without_release`并交原BootRuntime单在途记录，不制造本地caller/HandleTable。原Source cache/resident backing逐页直接填入同一TX suffix；Submit WouldBlock不推进offset，成功才推进，末块提交不释放引用，原HS最终ACK清除/替换request后才释放一次；已Move的引用不恢复给Package，确定读取/交付失败用原失败terminal。没有另一个broker、背板、队列或64KiB临时数组。原本地Package→Assembler Source校验只提取共同事实核对，原条件保留。

新增peer Source Reply预览/abort/Deadline无Move proof用例与原scalar peer Reply用例各1通过、exit0，日志 `/tmp/scriptos-m1-d3-peer-source-reply-test.log`（开发中descriptor夹具错误的失败输出未当作产品反例；当前日志为修正后两个green）。实际JSON RV64 formal-m1/package-verification库check通过，日志 `/tmp/scriptos-m1-d3-peer-source-output-rv.log`，独占target147347853B已清，receipt `/tmp/scriptos-m1-d3-peer-source-output-rv-cleanup.json`。Luna对照233冻结的三个runtime文件窄对抗复查无确定缺陷，`git diff --check`通过。这仅是未启用的源端代码切片；目标MM真实本地cache import/seal、local Source结果/引用、取消/peer death/D90仍待接通，mask保持31，B3/B4/M1不勾选。新源端代码不在当前运行的冻结233内。


第二轮gen233现自然终止，elapsed1571.790s SYSTEM7/NORMAL3，仍是Package Catalog6/22；现场完整归档 `/tmp/scriptos-m1-d3-gen233-second-system-seven-stop`，receipt `/tmp/scriptos-m1-d3-gen233-second-terminal.json`。实际phase进入winner验证，Native profile/contents/attributes各6次、attestation accept12次。Raw-only有限ring保留最后实际ReadObjectRange Start `a0=281474993487875`、operation2、snapshot `1688858416644101`，返回规范WouldBlock10且无Invocation；前一84344B对象两次读取65536/18808及此前读均success/已close。该ring未选择snapshot Close，不能据此声称这个Close的实际status为0；rawStartRefused类型只在产品helper确认Close成功时产生。总3823个回执3821 success/2 WouldBlock；完整有限数据 `/tmp/scriptos-m1-d3-gen233-second-rpc-summary.json`。原签名输入保持，私有终态盘`7581d9d2451272f13a3db244c8121e8abab347d5a0791be194466ab00a8a94d2`，所有进程退出。

最小产品修复复用Assembler已有准入等待，把其同end helper提到boot_invocation，Assembler原wrapper直传原handles/grace/idle；Package的原四处启动读取入口与no-budget Raw query选择该helper，一次计算原absolute end。只在typed StartRefused(WouldBlock)（意味着无Invocation且snapshot Close已知成功）等待并重试原请求；accepted调用、未知Close、其他status/provider/验证失败不重试，Some(ContentQueryBudget)四attempt/三Yield与实际Start计费保持。未扩Resource14、队列、deadline或新增重试counter。共享helper的窄对抗审查另发现sleep被clip至end/晚恢复时会多尝试一次过期Start，已补同Clock在Sleep后重核epoch/end，拒绝已到期的重试；没有新deadline。

定向新测试对照原one-shot helper在StartWB+Close0返回StartRefused，新bootstrap则在同end等待后成功；同时覆盖未知Close、已接受后WaitWB不再Start，以及sleep clamp到end后Start仍为1。FakeClock频率改1、独立ticks单调推进，FakeSleep推进wake。新case、原Some-budget控制与原Assembler Source admission控制通过，修复sleep后再跑新case与Assembler控制均exit0，日志 `/tmp/scriptos-m1-d3-package-bootstrap-admission-test.log`。Rust RV formal-m1/package-verification库检查通过的log为`/tmp/scriptos-m1-d3-package-bootstrap-admission-rv.log`（其编译在最后sleep边界补丁之前；最新sleep由host精确用例核，新的完整234将消费全部最终源码）。当前新冻结234已从原producer启动（session24371/pid44284），尚不称完整构建或Guest通过。

Source目标侧推进了真实current-MM只读入口与内部账簿：同SourceFactory gate提取原words校验；旧action1..6编码/认证保持，7 Observe只从原pending Source6/实际sealed本地Assembler及started root读取protected chunk元数据，不mint/ACK；scalar完成路径遇SourceChunk保留RX与原Invocation。8 Import DTO已定但明确Unsupported，用户MM循环/物理导入/封存/本地cap结果与D90尚未接通，mask31不变。MM SourceFactoryOperation新增peer sequence元数据并复用原Begin分配和virtual/resident charge，取已由真实MM操作绑定的layout.requester，不造caller；peer请求不推进客户端high-water，未定peer不被原generic phaseNone恢复误Cancel。cache creation共用原current-MM数据投影，birth仍由原namespace/真实MM table控制。

Source wire codec的原observation及两新增用例共3通过，日志 `/tmp/scriptos-m1-d3-peer-source-control-wire.log`；原Source准入反例1通过、窄复查无确定问题，日志 `/tmp/scriptos-m1-d3-peer-source-observe-admission-test.log`，首次默认host测试栈overflow不计产品反例，改RUST_MIN_STACK后绿。Source peer账簿模型和原namespace模型各1通过，日志 `/tmp/scriptos-m1-d3-peer-source-journal-test.log`；开发中一次宽source_过滤意外跑到无关分配abort，不当作产品反例，随后仅精确两case，不扩大验证。Source Observe最终RV log `/tmp/scriptos-m1-d3-peer-source-observe-rv-final.log` exit0，独占RV target已清，receipt `/tmp/scriptos-m1-d3-peer-source-observe-rv-cleanup.json`。以上为未启用Source6代码切片，不勾选B3/B4/M1。


新的完整234在产出实际普通包后由root-profiles独立Source批准门拒绝，exit1，没有completed/Native13/Guest通过。原同版本host derive-service-inputs成功；233→234 ELFmagic遍历13项（含无后缀app及.so）8 changed/5 unchanged；232批准对应derived→234的Source30007/15323B、owner limits、部署顺序、normal environment instance=0及catalog store/1994B长度均保持，仅原Source/selection两侧四摘要和catalog object/commitment两摘要需要续准。receipt `/tmp/scriptos-m1-d3-gen234-derived-inputs-review.json`。Root仅更新原六身份和catalog bytes，renewal `/tmp/scriptos-m1-d3-gen234-source-approval-renewal.json`；未改limits/grants/trust。首次const-only替换只匹配3/6，在任何Root写入前assert停止；同shell后续曾生成未批准的初步235 freeze，无producer消费。正确匹配全部六个原literal后已重新冻结235；未用freeze仅保留receipt并清除46MB副本。该准备失误不计产品失败或成功。

234独占target1622341409B在producer/derive终止后已清，work/output/derive/log保留。fresh235已由原完整producer运行（session23798、pid46686），root-profiles通过、SYSTEM九服务构建通过，正在NORMAL制品；当前未称completed/Native/Guest通过。下一Guest私有harness已另建，仅脚本和必要JSON，原完成门不变；Raw-only有限ring增加其实际snapshot descriptor Close status，避免从失败Start误推Close事实。完整继续点 `/tmp/scriptos-m1-d3-gen235-continuation.json`。M1仍开放。


完整235已由原producer自然exit1：SYSTEM9/NORMAL4服务、两kernel、source组装与HiveBase构建均通过，但Native proof在SYSTEM MM的sort-source fingerprint guard停止，尚未得出栈超限，不称235 completed/Native13/Guest。实际stderr为shared/memory_control_source.rs旧指纹；所有漂移只三项：该codec文件、mm_registry.rs（test-only增量）、mm_registry_source.rs（原Source journal metadata/共用Begin/有限扫描）。Root及Luna对照233复核无sort element/key/count、归约上界或递归边变化，只续原三pin，原排序证明控制13项通过，log `/tmp/scriptos-m1-d3-gen235-sort-renewal-test.log`。为区分真实栈问题，保留235实际SYSTEM MM ELF，用更新pin的原单MM gate、原130800B上限在独立目录 `/tmp/scriptos-m1-d3-gen235-system-mm-audited-pin-proof`运行exit0，`_start=125392`。这只是实际MM局部静态诊断，不覆盖原235的输入稳定性/13根完成；原失败回执保持，未续跑235或伪造completed。

235独占target3291267359B在producer及唯一局部proof消费者退出后已清，保留work/output/log/proof，receipt `/tmp/scriptos-m1-d3-gen235-target-cleanup.json`。Root另行新冻结236（只比235生产输入增加已复核proof pin变更），原完整producer已运行（session79806/pid57557），当前无Guest。继续点 `/tmp/scriptos-m1-d3-gen236-continuation.json`。后续只有完整236的原57步/输入稳定及原Native13全部成功后才准备下一实际Guest，仍保留原M1全部完成门。


完整236原producer exit0，completed含57 calls/source_inputs_unchanged=true，原Native receipt PASS/root_count13/inputs_stable=true；签名raw `f1232c49521b92fadbfb53fbe07111fc7fc2ceaa7b2c09cbcd6c0f6a70189fc1`。同代Guest在elapsed230.588s自然终止，SYSTEM7/NORMAL3；NORMAL Audit公开ProcessExitDeclare status22/reason7。最后实际ReadRef op1四次Start WouldBlock10均无Invocation，四次snapshot Close均status0，之后退出；此前ProbeReady反复WouldBlock并等待，不能由这些公开数据唯一判定kernel内部哪项准入拒绝。现场 `/tmp/scriptos-m1-d3-gen236-normal-audit-stop`，terminal receipt `/tmp/scriptos-m1-d3-gen236-terminal.json`，最后Audit公开ABI `/tmp/scriptos-m1-d3-gen236-normal-audit-public-abi.json`。原签名盘保持，私有终态盘 `96198d4b2ff778bcf55a00c30208c6afc80bbbfe59ccbc295ee3a7bdcf4d3149`；三进程退出后归档。未到Package最终Ready、登录或Shell，不称M1完成。

实际恢复闭环改动仅把Audit recover读取接到已有同end admission wait：StartRefused(WouldBlock)且descriptor Close已知成功才Sleep并重试，沿一次原absolute end与既有idle/grace；接受后不重放，未知Close不重试。invoke_collecting对该pre-Start Sleep也先drain unused tail，prefix/preseal/persist仍用原四attempt/三Yield，不把持有sealed prefix的路径改成无次数上限等待。新增host脚本精确第五次Start成功、五次同end/descriptor、四Sleep、未知Close零Sleep，以及Sleep前tail Drain/sentinel通过，log `/tmp/scriptos-m1-d3-audit-recovery-admission-test.log`。开发脚本将ReadRef descriptor误写128B，已改用原encode实际112B后绿，不当作产品失败。原四attempt控制因旧FakeClock frequency=0先返回NonCanonical，单独修为1后与原typed refusal latch控制各1通过，log `/tmp/scriptos-m1-d3-audit-recovery-controls.log`。Luna对三个文件相对236窄只读复查无确定问题；这些不是新Guest成功证据。

236冻结之后的Source目标代码已从Observe推进到实际Import8：原current-MM namespace birth/4KiB逐页写入、整对象hash与原Seal、真实MM table到原caller result reservation的Move和原Invocation terminal；缓存创建前或中途取消/peer failure复用原absence/physical Close，在已确认关闭后才放行失败terminal/丢弃剩余Source frame。boot中只留原单在途的非拥有SourceId选择项，不另建缓存owner。用户MM在原Receive循环推进一个原journal peer记录，未知结果保留同tuple/charge，Sealed后的Query/Closed/ACK仍走原恢复路径。新增journal模型覆盖unknown→Building→unknown→Closed及一次退款/ACK，原同一bound Assembler用例通过，log `/tmp/scriptos-m1-d3-peer-source-progress-test.log`；实际formal-m1 RV库check exit0 `/tmp/scriptos-m1-d3-peer-source-import-final-rv.log`，实际Native MM ELF构建exit0 `/tmp/scriptos-m1-d3-peer-source-native-build.log`。mask仍31，Source6仍未启用；目标实物跨VM/源错误后的完整恢复、peer death/D90及最终资源证据仍待实际接通复核，不勾B3/B4/M1。

原sort guard仅续五个已复核源码pin：MM registry test-only、固定journal单次选择和bin Receive调用，Audit recovery-only等待与bin recover接线；sort element/key/count、2048-record guard、有限registry容量与递归边均未变。原Python控制13项通过 `/tmp/scriptos-m1-d3-gen237-sort-controls.log`，pin收据 `/tmp/scriptos-m1-d3-gen237-sort-pin-renewal.json`；未改任何stack limit。新冻结237由原完整producer启动session75734/pid73905，当前构建中，尚不称57/Native13或Guest。其独立Source批准可能因Native Audit/MM制品变化要求续准，仍由原root-profiles门处理，不续跑失败代。236 target已释放3291267360B，两个Source检查target及Native target分别释放147377298/147378818/211772585B；保留work/output/log与各cleanup receipt，仓库target未动。


237原producer现exit0：57 calls/source_inputs_unchanged=true，原Native receipt PASS13/inputs_stable=true；SYSTEM MM原上限内`_start=125328`。签名raw `e2c7d0b9bc4e7ae267a842fee16dc9174fd7ca197f2faf22bfd9b9db453bf716`。原独立Source批准门通过，无需再换六身份。显式repo cwd的prepare-only成功后，独立启动同237 Guest（session70557，runner83927/QEMU83943/GDB84027）；保留原完成门，不设时间重启。本代仍为mask31的Audit恢复修复运行验证，未把后续工作树Source63代码混入该签名盘。

工作树后续最小Source6接线已统一原六操作mask63：同一shared常量由原机器peer initial policy、boot import subset、SYSTEM advertisement及protected binding消费，未扩展到op7；原subset31仍合法，op6/完整63允许，未知64仍拒绝。Source目标补上出生后确定InvalidDescriptor/OperationDenied/WrongState/StalePermit的原Invocation失败，再由原MM记录Close；unknown物理结果保持原intent/WouldBlock。取消发生在MM观察/缓存出生前时，原transport gate只在没有本导入选择项且原Invocation已非pending的事实下丢弃Source块，不伪造MM absence/refund；已经记录的MM业务保留通过其原精确absence事务结算。缓存出生与非拥有选择项登记在同一runtime gate，登记先于物理IO。

shared protected-channel原46项及机器subset控制1项通过 `/tmp/scriptos-m1-d3-peer-source-enable-controls.log`；实际Endpoint advertisement原控制1项通过 `/tmp/scriptos-m1-d3-peer-source-advertisement-test.log`；最终formal-m1 RV库check exit0 `/tmp/scriptos-m1-d3-peer-source-enable-final-rv.log`，包含取消前出生补丁和mask63；sort原13控制通过 `/tmp/scriptos-m1-d3-source-enable-sort-controls.log`。memory_control_source仅过期注释改为当前Import说明，原codec和sort规则不变，对应pin收据 `/tmp/scriptos-m1-d3-source-enable-comment-pin.json`。这些是代码/有限模型证据，不称实际Source交付、D90或M1闭合。

fresh238已冻结并由原producer启动session54101/pid84060，work/output/log分别 `/tmp/scriptos-m1-d3-gen238-work`、`/tmp/scriptos-m1-d3-gen238-output`、`/tmp/scriptos-m1-d3-gen238-producer.log`。238包含最终Source6接线及Audit修复，237 Guest保持运行；只有238原57/输入稳定与Native13实际通过才可用其产物启动后续Guest，不能覆盖正在运行的237 harness。完整继续点 `/tmp/scriptos-m1-d3-gen238-continuation.json`。所有B3/B4/M1总项仍开放。


238原producer已exit0：completed57/source_inputs_unchanged=true，原Native receipt PASS13/inputs_stable=true；root-profiles批准门通过，六个普通Source身份无需变更。签名raw `bc9f3a0ab0d6066c99c557bef0d442cd0a943174333a3475edf3ca67d5240ec9`。使用本代实际boot ELF独立HS栈门通过，`_start124016`、trap99936均小于原131072，没有提高栈上限；proof `/tmp/scriptos-m1-d3-gen238-hs-stack-proof`，log `/tmp/scriptos-m1-d3-gen238-hs-stack.log`。独立目录 `/tmp/scriptos-m1-d3-gen238-guest` 经单独prepare-only成功后启动同代Guest，session46083，runner90879/QEMU90899/GDB90910，独立port24834/私有盘；没有重启或覆盖仍运行的237（原port24833）。两Guest完成门保持。

237已越过236 NORMAL Audit在230.588s退出的位置，SYSTEM7/NORMAL3后继续取得RawStore合法回执并进入Package阶段；仅据此说明原失败点未复现，不推断完整恢复、最终Ready或M1成功。238刚启动，尚无Source6实际交付证明。238 target在原producer、全部proof消费者退出后释放3292522826B，work/output/log/HSproof/两Guest及原签名盘保留，receipt `/tmp/scriptos-m1-d3-gen238-target-cleanup.json`。最新继续点 `/tmp/scriptos-m1-d3-gen238-continuation.json` 已更新为两个live Guest、完整238 producer成功与下一行动；M1保持active。


237同Guest在elapsed1577.514s的第二次公开cache取样由1630→3193个已观察回执，均status0；Native profile/contents/attributes由2→5，attestation accept10，末两Raw read/descriptor Close均success。取样只读已存在的公开ABI cache与寄存器，自动恢复原Guest，没有Rust布局/栈/私有payload或MM envelope读取；receipt `/tmp/scriptos-m1-d3-gen237-public-runtime-checkpoint-1577.json`。这说明验证在推进，不代表最终Catalog/Ready或全部后续回执成功。237/238仍未出现新的终态。

检查新Source6 consumer的原MM Receive顺序，确认一条正常连续加载也可走到的调度缺口：progress_pending_source可在本轮将旧Sealed Source Query/Close成Closed，但其Acknowledge留待后续一轮；同轮progress_peer_source随后可能看到下个Source offer。prepare_peer_source_import复用原require_no_pending_anonymous，因旧Source awaits_terminal_ack返回WrongPhase；新driver原先把该值当NonCanonicalSuccess，bin随后entry_contract_failure。现仅将这个已有journal忙状态映射为既有WouldBlock/defer，保留其它错误、原offer/账簿、费用与transport custody；下一轮仍先由原恢复driver推进ACK，没有新queue、重试counter、deadline或owner。

Luna仅在原bound Assembler peer journal用例中加入Closed→新seq92 offer→原seq91不变/费用不变/只Observe而不Import的控制。未修产品时原exact test exit101/NonCanonicalSuccess，log `/tmp/scriptos-m1-d3-peer-source-ack-defer-red.log`；加入单match arm后同exact test exit0，log `/tmp/scriptos-m1-d3-peer-source-ack-defer-green.log`。这是host journal调度模型的真实代码red/green，不称实物关闭/Guest故障已复现，也不归因为237/238当前运行。只续mm_registry(test-only)/mm_registry_source两sort pin，原element/key/count、有限表容量、递归与stack limit未变，收据 `/tmp/scriptos-m1-d3-gen239-sort-pin-renewal.json`。


fresh239已从最终MM journal defer源码冻结，原producer session49538/pid18299正在运行，work/output/log分别 `/tmp/scriptos-m1-d3-gen239-work`、`/tmp/scriptos-m1-d3-gen239-output`、`/tmp/scriptos-m1-d3-gen239-producer.log`。这项待ACK指原SourceFactory业务Acknowledge，Closed本身已是物理backing关闭事实，不能把账簿暂缓解释成尚可复用未知physical owner。239尚无完整构建/Native/Guest成功声明。237/238继续原运行，M1未完成。最新继续点 `/tmp/scriptos-m1-d3-gen239-continuation.json`。


239原producer已exit0，completed57/source_inputs_unchanged=true，原Native receipt PASS13/inputs_stable=true，签名raw `dfea8916fde16458a36b0642443d5028cab06941c4a1ed82008d3abf3bde0f8d`。该代不启动Guest：继续沿Source6结果链核实际consumer时，发现NORMAL peer TakeResult的三个生产点仍调用零附件prepare/commit；原IPC core明确在result.attachment_count!=0时UnsupportedOperation，immutable table的scalar commit也断言0。目标MM虽已把本地Source置入原caller result escrow，这个旧入口尚不能把它交付给Native Assembler。因此只将peer prepare、复验、commit换为既有attachment-aware delivery API，commit取原实际mutable caller table与原ObjectAuthority；无新owner/codec/权限、结果保持object-level一次性，原scalar亦由同一delivery API的零附件分支处理。

既有真实Source/IPC owner的race用例仅case0补对照：scalar prepare必须Unsupported，delivery preview见1个Source但handle不可解析，abort后仍不可解析；重新prepare编码相同，commit后唯一handle/grant匹配且再次take AlreadyCompleted，原lost/cancel/引用控制保持。exact test exit0 `/tmp/scriptos-m1-d3-peer-source-take-delivery-test.log`；该fixture为local caller+scripted content/HS，只证明共享Core交付，不能冒充peer/Guest。实际formal-m1 RV库check exit0 `/tmp/scriptos-m1-d3-peer-source-take-rv.log`，覆盖生产peer handler调用与mutable commit签名。239 target3292527117B与该RV target147380701B已在所有消费者退出后清理，work/output/log及两运行Guest保留。


fresh240已由原producer启动session4113/pid26726，冻结包含peer Source TakeResult实际consumer修复与239的journal defer。独立root-profiles批准门已通过，尚未称完整57/Native13成功。与此同时238在elapsed2547.630s取得SYSTEM第8个canonical Ready success，Package验证阶段完成；NORMAL仍3。随后SYSTEM Assembler已进入原boot_source读取，实际ReadObjectRange Start WouldBlock10、同snapshot Close0，并在elapsed2613.280s进入既有同end Sleep；没有把该未Start的拒绝记作accepted/完成，也未重启该Guest。完整最新继续点 `/tmp/scriptos-m1-d3-gen240-continuation.json`。Source6实际本地cap交付与其后交互/数据恢复/正式切换仍未验收，M1保持active。


240原producer完整exit0：57/source_inputs_unchanged，Native PASS13/inputs_stable，raw `ff3c25368599db4a1eadb795a023abe15efc250d797d9e4185501c6f26fd4055`；Guest第一轮session83284以独立port24835启动。240 target3292534311B已在消费者退出后清理，receipt `/tmp/scriptos-m1-d3-gen240-target-cleanup.json`。

原237作为mask31旧实验由主代理基于已确认的Source6缺口SIGINT停止（session70557 exit130），保留SYSTEM8/NORMAL3与原公开取样，不计自然失败/成功/clean；archive `/tmp/scriptos-m1-d3-gen237-superseded-stop`，receipt `/tmp/scriptos-m1-d3-gen237-terminal.json`。238清理意图写下时其runner已自然退出，os.kill返回ProcessLookupError，没有SIGINT送达；意图文件已明确执行失败，不能据此把它当人为停止。实际238 elapsed2956.664s SYSTEM8/NORMAL3在SYSTEM runtime_stop自然终止，saved public request为Package Endpoint WaitOne expectedseq19；完整归档 `/tmp/scriptos-m1-d3-gen238-system-runtime-stop`，receipt `/tmp/scriptos-m1-d3-gen238-terminal.json`。240第一轮也在elapsed241.008s SYSTEM7/NORMAL3自然runtime_stop，saved public request为Buffer Describe，archive `/tmp/scriptos-m1-d3-gen240-system-runtime-stop`，receipt `/tmp/scriptos-m1-d3-gen240-terminal.json`。三份原签名盘均保持，私有终盘hash分别 `5e9095bdb9067783d147b4c2c04a089dfae56359299081872c5ad2d055a996d0`、`16883c5571edeb6eb46a13b9a22f95688c62e88a2f52ac79631455854ee98f0d`、`c15e5255cea10fa983ccdfb1adb4491d37fb734ed48637b6a5de6ab5c905e0e0`。

静态实际ELF核240 SYSTEMbase `0x50ae9000`+RAoffset `0x1a5c9e`=`0x50c8ec9e`，238为base `0x4493e000`+`0x1a5d06`；均在formal_runtime_dispatch_rust首次formal_trap_hardware_matches共同stop分支。可见CSRs与published NativeTrapFrame元数据尚不足以判定SATP、SP范围等哪项实际拒绝，未归因为Source6/TakeResult，也未放宽guard或栈上限。

为取明确分支证据，复用完整240签名产物，单独新目录fresh copy/prepare-only成功后启动第二轮Guest，session8230，runner49835/QEMU49851/GDB49862，port24835，目录 `/tmp/scriptos-m1-d3-gen240-second-guest`。仅外部harness增加13个该ELF静态guard指令到达检查点+成功后位置，维护一个最近阶段，不改Guest代码/控制流；不读Rust enum/layout/栈字节，SATP与栈界仅寄存器中的架构元数据。字面0x13位移为19（512KiB），原静态JSON说明与harness不用于新generation偏移猜测。尚无新产品补丁或新Guest成功；当前诊断运行中。最新继续点 `/tmp/scriptos-m1-d3-gen240-guard-continuation.json`。

第二轮240在elapsed602.431s通过原live-probe暂停/自动恢复，读取已采集的有限guard checkpoint：43328次完整检查通过、563264个条件位置经过；最近一次SATP实际值与预期寄存器均为`0x8000300000050e0c`，SP`0x546cb550`位于本线程`[0x5464f2c0,0x546cf2c0)`且对齐。仍未复现自然停止；这些只是当时经过的成功检查，不证明旧停止原因已修复。继续同一Guest，无重启/产品改动；只读寄存器和现有metadata cache。继续点已收敛为 `/tmp/scriptos-m1-d3-gen240-guard-continuation.json`，删除其过期live状态投影。

第二轮240 elapsed994.283s现场仅读现有公开cache后自动恢复：Package winner校验进入第1个Native profile/contents，attestation accept2；已返回531次观察到的kernel调用均status0。硬件入口累计65486次完整通过，仍无自然失败。正式HS的 `boot_kernel_entry.S` 已按本执行记录保存/恢复vscause、vstval；legacy `hs_entry.S` 不属于当前运行，不以其缺字段推断当前原因。Source peer TakeResult现有consumer使用attachment-aware交付，有限复核未发现新的直接缺口；没有因此新增产品改动/测试或降低门。继续原session8230/pids49835、49851、49862；新failure-only比较操作数探针在elapsed744.329s已启用，仅于guard实际失败时读架构寄存器。此快照不能证明其后Ready/Source/M1完成。

### 2026-10-26：Source import 的 MM 进度唤醒

第二轮240原Guest持续存活，SYSTEM8在elapsed5538.477s成功；Package本轮13个Native profile/contents/attributes全部经过，26次attestation accept，6942次已观察kernel回执均status0。SYSTEM Assembler进入Source reader/read_ref/read_object/check_source（分别5675.267/5675.706/5690.468/6786.131s）；后续公开trace在200次范围结束，不能据此证明完整Source读取或普通launch完成。NORMAL最后已观察包输入回执在9258.612s，尚无Source附件交付、NORMAL4、登录或Shell证据。硬件入口共用guard本轮未复现停止，不能称其已修复。

MM真实公开frame在elapsed13155.003s：GP `0xa0d88800`、sepc `0xa0de4290`，相对0x5c290为本轮normal/mm.elf `serve_system_memory` 内ecall0x5c28c后的指令，PM/Audit可执行段均不覆盖该offset。保存request `[4,153943501850,1,281474993487876,3,62,0,1]` 是原MM Endpoint WaitOne，硬件time `0x119a521286`；原provider polling窗口100000000000 ticks未改。receipt `/tmp/scriptos-m1-d3-gen240-mm-provider-wait-public.json`。只读公开NativeTrapFrame/架构寄存器及磁盘ELF，不读descriptor、Rust私有enum/布局或原始栈。首次试用另一进程SATP读取MM入口代码未命中，没有据此推断MM不存在；后续以本轮ELF精确ecall与公开GP/sepc定位。当前尚未观察SourceChunk到达，故不把长wait唯一归因为这段实际停顿；源码已确认新peer Source consumer没有唤醒原MM provider wait，收到chunk后会依赖该长poll窗口，必须在本次Source交付前接通。

修复复用既有WaitCore：只在NORMAL原AcquireSource未提交且已有受保护SourceChunk（codec验证）或已有import等待失败关闭时，派生同代Ready MM原receipt/start/thread与原provider Endpoint wait source。formal active/idle路径只取消该MM匹配source/interests的单源Waiting项，投影同一WaitCore完成结果；MM收到原Cancelled状态后重回既有Receive循环推进原journal。没有新source/queue/owner/ABI、没有发布伪造Endpoint readiness、没有缩短通用poll或更改业务deadline。原语定向 `source_cancel_only_interrupts_the_exact_single_source_wait` PASS1，覆盖其他thread/source/interests和multi-source不动、exact一次Cancelled/registration清理及stale WaitId；日志 `/tmp/scriptos-m1-d3-peer-source-mm-wake-host.log`。首轮测试把已take后的WaitId误期望false，按原stale语义修正夹具后通过。最终RV check exit0 `/tmp/scriptos-m1-d3-peer-source-mm-wake-rv-final.log`；有限Luna对抗复核未见确定缺陷。仅bin/MM排序分析源码pin按实际hash更新，未改sort/stack limit，receipt `/tmp/scriptos-m1-d3-gen241-mm-wake-sort-pin-renewal.json`。owned RV target退出后释放147383443B。

修复冻结于 `/tmp/scriptos-m1-d3-gen241-work`，原完整producer session48344正在运行；此处不预签57 calls/Native13或实际Guest完成。240仍是原存活Guest，未因时间重启。M1保持active，下一步直接用241完整签名产物验证Source交付→普通launch→登录/Shell。

241原producer完整完成57 calls/source_inputs_unchanged=true，原Native receipt PASS/root_count13/inputs_stable=true；签名raw `b2611f22cf907b3794dc6faa54ead0634a95c0a1c92bc64d1f574ed687b7313f`。独立prepare-only exit0后已启动同一新Guest session48541/pids3326、3342、3343，SYSTEM base0x422f8000、NORMAL base0x50aa3000。仅实际241 ELF导出的13个guard分支用于失败条件；passing predicate改由GDB原生条件表达式判断，除初始marker外不再逐项触发Python，失配时记录实际分支/架构寄存器；不读取私有init enum值，不修改产品代码/完成门。Source6只追加一次公开header提交entry路标，仍须原ABI接受与本地Source使用证据。当前还没有该新运行的Source/登录/Shell通过事实。新generation target在producer/proof消费者退出后释放3292566534B，所有work/output/proof保留。

旧240第二轮因缺少本次MM进度唤醒，在241成功构建并启动后由主代理SIGINT runner停止，session8230 exit130；完整归档 `/tmp/scriptos-m1-d3-gen240-second-superseded-stop`，receipt `/tmp/scriptos-m1-d3-gen240-second-terminal.json`。这是superseded agent-stop，不是自然失败、验收成功或machine clean；SYSTEM8/NORMAL3，原签名raw未变，私有终盘hash `5061ed580bc6b6fcf79dc5caefe20bd1065fe5a1b945f26392e0235c2a2c1530`。旧轮新增SourceChunk decoder entry未观察到，不能把其所有运行时延唯一归因于MM wait；接口接线缺口由真实MM长wait与源码共同证明为后续Source consumer的必要修复。继续点 `/tmp/scriptos-m1-d3-gen241-continuation.json`；M1 active。
