# B1 本地 source terminal：原消费链与迁移边界审计

固定基线 `4a538ad6fd9363de1664acd89c1eeb422cf3dbd9`，产品身份实现为父提交 `24e148e85de54dfa558e01271cb11aead9825cd9`。本轮沿 HiveBase source、reservation、mapper/private handoff、platform inventory、device，以及 SoS bootstrap/runtime/generation ledger 检查原 B1 2.3 的消费链。完整局部来源身份已有实现，唯一借用和 M1 本地 terminal 尚未接入生产路径。

本轮新明确的迁移约束是：设备的 operation floor 属于全机一次性提交，现有成功 terminal 每次都提交它。把旧 terminal 复制到两侧，第二次会在 floor preflight 被拒绝。这个约束须与 local inventory outcome 一起沿原 B1 解决。当前 M1 未激活，不能据此称现有 runtime 已发生故障。

本报告给原 B1 增加具体 consumer 验收门，不新建重复项目，不修改实现，不将未交付项当作已复现漏洞。完整启动、登录、shell、普通 `/app` 和 `/deps` 运行仍未验收。

## 按 task/spec 核对现有调用链

| 原要求 | 固定代码事实 | 原 B1 需要完成的消费门 |
|---|---|---|
| source §4：一个认证不可变父来源，两份局部完整身份 | HiveBase `boot_store/m1.rs:774` 从 committed attempt/slot generation 和原 sealed reservation epoch 派生两份 canonical backing。shared `m1_boot_source.rs:100` 已有九元组，mapper preflight/closed fact保存完整capability、physical workspace和root | 九元组是数据与placement fact；原父owner仍须保存各侧唯一Unused/Borrowed/typed Closed状态。重复派生copyable backing不能产生第二次实际借用或发布 |
| B1 2.3、source §4：actual VM/workspace与来源属于同一批准路由 | 原 mapper保存 `WorkspaceResourceIdentity` 与HGATP root；HiveBase `boot_kernel`/`raw_boot` 仍走单SYSTEM profile及v1 source mint。M1Sealed被v1 materialization/aperture API拒绝，v1 presentation也拒绝M1-tagged backing | 本地wire中的kind/logical workspace来自签名parent；native physical workspace/root/VMID必须从原approved execution record取得并合流。字段相同、page digest或caller传入workspace不能代替路由授权 |
| B1 2.3：两侧control/resident与页表互不混用 | `boot_reservation.rs:83` 的原全机authority保存一条source、一条handoff和一条resident reservation；`boot_private_handoff.rs:1052`向唯一静态slot发布composite owner并拒绝replacement | source父owner保持唯一；每侧control/resident/table的原资源owner须能区分approved workspace，原native dispatch须选择相应execution。全机DTB或parent bytes不应复制成第二套owner |
| source §4：完整identity贯穿protected Presented/Bound/terminal | shared `boot_private_handoff.rs:130` 的BindingFacts与v1 Parts保存attempt/slot/epoch、单bundle及policy/inventory摘要；没有M1 kind/logical workspace/outer source digest/local offset。SoS `boot_private_handoff.rs:293`的Bound保存原facts并核完整request/response correlation | 硬切private wire/version/digest domain时须一起更新producer、canonical parser、binding/receipt digest和消费者。完整局部tag必须从Presented一直保留到exact Bound、success/rollback outcome，不能降为旧单bundle事实 |
| source §1.1/§4、B1 2.3：SoS在副作用前核本地批准输入和来源 | `formal_bootstrap.rs:855` 是正式bootstrap函数入口；函数在首个bootstrap PTE前核entry state、私有page、expected machine digest、窗口与kernel pair。`boot_runtime.rs:749` 从同一Presented派生authenticity/lease，:755-797做semantic/source、capacity/layout预检并在:797 begin ledger；`:811` 是 Bind method 入口，其本地preflight和Bind调用在:826-831 | M1 local source、实际bundle/kernel pair和pre-ELF本地批准必须在原副作用前核对。完整Manifest后置签名关联不能重新形成kernel ELF构建前置环；不能只给wire加字段便称此门交付 |
| source §4：本地BootGenerationId与来源不可混用 | `boot_generation.rs:291`保存exact semantic source与v1 lease；`boot_generation_ledger.rs:1655`每ledger保存一代。:2338消耗local generation并要求新source epoch；:2397核Bound与source/blueprint/response，exact retry回读原receipt | 两个kernel各自保有本地ledger；局部source identity要在原semantic source、lease、Bound和关键校验中保留。两个kernel各自raw generation=1不构成全机唯一身份，须与本地完整来源及actual VM scope联合判断 |
| source §4：本地成功只关闭本VM，联合Frozen与local ack | HiveBase `boot_private_handoff.rs:1385`原v1 terminal先核kernel/operation、aperture/source/inventory/resource/memory预检，随后关闭source映射、物理关闭整source、提交全机floor、Frozen和session response | M1须沿原composite提交本侧mapping fence、exact kernel resident operation/root-set、本地Bound→Frozen和local ack。父physical closure不能出现在单侧success提交里；所有可失败预检仍须在提交副作用之前完成 |
| source §4：SoS只凭联合terminal推进RootsMaterialized | `boot_runtime.rs:2519`把pending resident operation/root-set送往private freeze；`boot_generation_ledger.rs:2889`核exact Bound、source release、resident operation与terminal sequence后才推进。裸release receipt不能推进 | 本地success的receipt语义和完整identity必须沿同一链核对。SYSTEM的本地ack/Frozen完成后可以交PM，不等待normal或parent physical release |
| source §4：rollback是Failed，不能冒充Frozen | SoS `boot_runtime.rs:2562`从retired materializer拿cleanup fact，private rollback核generation/bundle/epoch；ledger :6022联合Failed ack后清本地prepublication，保存exact replay tombstone。HiveBase原Failed仍物理关闭整source | 保留原cleanup owner与重试事实，M1 rollback绑定完整本地身份、exact rollback digest、零root-set。只改变本侧ledger/outcome；normal尚Unused时仅整attempt abort可关闭，不伪造Failed或kernel receipt |
| source §4、B1 2.3：本地inventory独立于全机不可变发现 | `platform.rs:2135`一份InventorySlot保存同一immutable PlatformInventory与一条authority；:961仅一套Discovered/Bound/Frozen/Failed状态，:1043绑定第二个不同generation会Conflict | 原DTB发现与resource inventory可共享；原transition owner须承载两份本地绑定及终态，并以实际route选取。不能复制整份PlatformInventory来绕过单slot状态，也不能把一侧Frozen解释为另一侧授权 |
| source §4、B1 2.3：全机device启用不得阻塞第二local terminal | `device.rs:2828`仅一份generation_operation_floor。:2885 candidate、:2932 preflight均在Some时WrongState；:2949 commit断言一次。原success terminal每次调用:1420 preflight和:1443 commit | 明确全机operation namespace/cutover只提交一次，local Frozen/Failed各自独立。第二本地success不得重复提交机器floor；也不能简单删去原floor校验或复制physical device owner。相同数值的普通消息不是全机启用事实 |
| source §4：retained parent与driver接管可同时成立 | `device.rs:2853`的floor watermark允许可信Quiesced；generic lease :3277只允许Unleased或BootstrapSourceClosed，拒绝Quiesced。:3182/3195原source_closed gate仅把exact quiesced binding推进设备owner；旧v1由source物理关闭路径调用 | M1需要原owner的可信immutable-parent/read-DMA-quiesced cutover，在parent仍保留供normal使用时允许相应driver接管。不能为打开旧gate提前scrub/free parent，不能凭wire相同结构直接宣称cutover |
| source §4、B1 2.2/2.3/2.5：父终态、幂等与Candidate验收 | 原M1Sealed没有local outcomes或合法parent close；当前raw_boot不消费它。原tasks 2.2/2.3/2.5均未勾选 | 两侧合法typed outcomes、全部reader/DMA关闭之后，唯一parent owner才释放/scrub。local重试键含完整identity、BootGenerationId、resident operation/root-set或rollback；parent键再联合两closure digest。LastGood还须双侧required Ready、store recovery和durable acceptance，不凭单侧Frozen或parent释放提升 |

## 全机 floor 与本地 Frozen 的具体冲突

当前 `PhysicalDeviceAuthority` 只允许 `None -> Some(floor)` 一次。旧成功terminal会先preflight floor，再关闭source和提交Frozen。第一份local success如果照搬此链，将floor置Some；第二份local success再次preflight会返回WrongState。平台inventory本身也仍只有一条generation transition。因此更改source identity字段并不能自行解决双VM terminal。

需要沿原owner明确机器启用与本地outcome的关系。SYSTEM的本地终态和设备cutover必须允许PM继续推进，而normal随后完成自身Frozen/Failed时不能再次铸造机器namespace。如何选择和回读原机器事实属于这条原B1 consumer改动；本报告不引入另一device registry或第二parent回收owner。

原generic lease拒绝Quiesced也有现成原因：v1以source物理关闭作为设备接管前置。M1父source保留期间若仍沿用这个前置，会等待normal物化，和SYSTEM先启动PM的要求冲突。这里应消费可信immutable/read-DMA-quiesced事实，保留exact resource/queue/attempt/lease关联，最终parent释放另在双方合法终态后执行。

## 本次迁移的验收语料

以下语料对应原B1 consumer，不是本轮已执行测试：

- 重复使用同一局部placement事实尝试第二次map/borrow，在发布前被原唯一borrow状态拒绝；prepublication失败不能留下另一live owner。
- 保持attempt/slot/source epoch、local bytes/digest相同，替换VM kind、logical workspace、outer digest或bounds；Presented、Bound、local terminal和exact retry都拒绝串用。native另以实际workspace/root/VMID拒绝错route。
- SYSTEM合法success只撤本侧source映射，normal字节和映射保留；SYSTEM取得local ack/Frozen后交PM。normal随后成功或回滚不重复提交全机floor，不改变SYSTEM的local outcome。
- 本侧rollback只产生Failed与rollback ack，root-set为零；cleanup失败保留原owner可重试。尚Unused normal仅整attempt失败时abort，不伪造kernel终态。
- parent close在两合法outcomes及reader/DMA closure之前拒绝，重复close查询同一结果；不能由SYSTEM单侧receipt或普通same-value IPC释放normal来源。
- 第二local Bound/Frozen有自己的exact状态与回执，同时共享同一immutable platform discovery。全机floor与device cutover不由第二local terminal重复铸造。
- retained-parent driver cutover、双方真实kernel/source/private entry、资源不足、grants/Ready/seed失败、durable acceptance及双guest须用实际producer/运行证据验收，不能用wire roundtrip或stub替代。

## 审计证据范围

本轮只读固定Git代码。Luna盘点原16份source/spec输入和身份字段/owner调用表；Root另核实际SoS bootstrap/runtime及device三个consumer，共19个固定路径。四处原owner提交次序、exact source/provenance和global floor条件均按实际代码逐项读过。

Atlas用于结构定位，已有full index的部分行号过时、跨文件callee仍有unresolved，incoming scoped query也没有显示实际boot_runtime调用；实际fixed Git代码和直接调用位置作为结论依据。四条不存在的filename/directory lookup只记录为检索错误，不作产品失败。没有whole-repo indexing。

本轮未运行Cargo、ELF生产、QEMU或硬件验证，没有修改产品、读取私钥或创建编译target。这里的metadata checks证明固定输入和记录可回读，不证明M1 runtime已完成。上一轮identity/mapper的274次执行与五条RC0仍仅具有上一轮报告说明的范围。

实施线程的后续WIP与本固定基线分开。后续wire/receipt修复将按自己的fixed commit与实际consumer验证再审，不以本报告替代实现验收。原B1三项、整个OS审计及启动后的登录/shell/app/deps目标继续active。

## 固定基线材料与可回读附件

固定 Git 基线为 `4a538ad6fd9363de1664acd89c1eeb422cf3dbd9`；本包纳入19个固定路径、共2,802,807字节，路径、Git blob、大小与SHA清单见[外层manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-local-terminal-consumer-baseline-20261006-manifest.json)。

Root metadata QA 有 10 项检查，`success=true`、`failure_count=0`；16输入 consumer inventory 有 12 项通过检查。首轮 QA checker 误报保留为独立记录，原因与前后QA SHA列于manifest。

Rootless tar.gz 有 31 个普通成员（含payload-manifest），有效payload 30 个、2893425字节；归档大小 452709 字节，SHA-256 `4dbd4c08458d624bbe97ac9e55dc555dad131cf4deae41c555a3066ba0cdc178`。文件位于[baseline bundle](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-local-terminal-consumer-baseline-20261006.tar.gz)。

本包记录固定输入与审计文档的可回读性；不认证生产runtime。没有本轮Cargo运行。peer后续WIP与本固定基线分开。
