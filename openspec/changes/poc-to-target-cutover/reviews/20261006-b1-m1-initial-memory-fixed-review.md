# M1 初始内存预检：固定实现审计

本轮接受 `76b48cfeea1077909460fdc061fa0a7c63e1f6f7` 的初始 root 内存预检。已批准的 M1 source 在输出前检查实际 plan 用量，kernel C4 消费同一共享算法；独立复验22项测试及九份实际plan的编译回读通过，没有确认需要修改的局部产品缺陷。

这片修复补齐原 B1 2.3 的静态拒绝门。它没有核定整代物理容量、动态heap、kernel/页表或handoff，也没有交付完整双VM启动。B1 2.2/2.3/2.5、F1/F2/BP3继续开放；Root只写审计和证据，不直接修改产品实现。

| 原 task/spec | 核对结果 | 验收边界 |
| --- | --- | --- |
| B1 2.3，真实工件资源预检 | 原RootImagePlanView从已验证Wired、对齐且合法的mapping统计三维用量；source端逐根及workspace核同一approved profile的上限。 | 初始plan拒绝门通过；不能代签动态资源、generation freeze或实际reservation/commit。 |
| B1 2.3，kernel与producer口径一致 | 新方法复用原MemoryPageLimits。kernel仍保留immutable/private/zeroed分类计数供物理blueprint使用，C4预算比较改取共享投影。 | 原C4 root/workspace拒绝及BlueprintCapacityExceeded边界保留；C3条件路径未变。 |
| B1 2.2/2.3，同一批准来源 | source校验只取Manifest topology中的已检查BootServiceSet及runtime memory。四个对象摘要核对后解析实际plan，不从未批准caller参数建立预算。 | 没有第二policy、批准缓存或资源账本；实际机器provisioning仍待完整producer。 |
| B1 2.2，拒绝发生在source输出前 | approved encoder重建获准kernel pair、校验SYSTEM/NORMAL两bundle及provenance后，才调用最终serializer。 | 新预算拒绝不会输出已批准source；低层无批准codec仍是纯数据函数。 |
| B1 2.3，ceiling与usage分离 | 子根ceiling可以重叠；workspace只累加实际plan用量，不合计子上限，不扣reserve或发放资源。 | 原独立上限语义保留；本片不签发lease/grant或批准物理容量。 |
| B1 2.5，source/seed/整代生命周期 | 本片没有改变source持有、两侧借用、seed失败或guest回收。 | 持续开放；下一步接原protected source owner与kernel私有机器关联。 |
| F1/F2/BP3及登录/shell/app | 本片没有接普通launch/loader或User admission。 | `/app`、`/deps`与普通应用真实运行仍须后续共同验收。 |

`RootImagePlanView::parse`已经检查Wired flag、record长度、页对齐、mapping kind、源范围与stack guard，合法view的字段私有。新 `memory_page_usage()` 用checked-add逐项统计：virtual是mapped加两端guard，preserve是PrivateImage/ZeroedPrivate/Stack，resident是全部mapped；SealedImage只从preserve中排除。这里使用memory_bytes，不用file/source_bytes，因此BSS、RawStore staging和stack不会漏算，guard也不会误计为resident。它返回原数值类型，不产生reservation或runtime ledger。固定依据为 [共享投影](/Users/lordcasser/workspace/projects/ScriptOS/crates/shared/src/boot_root.rs:286)。

kernel保留原三个分类counter及对应blueprint后续数据。C4取共享投影后，逐根比较semantic.memory_limits，累加实际workspace用量并比较原workspace限额。共享投影CapacityExceeded映射回原BlueprintCapacityExceeded；其他plan错误仍携带root_index。C3没有调用该C4预算路径，分类统计仍执行。原C4需求拒绝用例独立逐mapping计算期望值，不依赖新方法作为唯一oracle，核少一页、实际workspace总和及合法overlapping ceilings。依据为 [kernel消费](/Users/lordcasser/workspace/projects/ScriptOS/crates/sos-kernel/src/boot_generation.rs:2484)、[原需求拒绝测试](/Users/lordcasser/workspace/projects/ScriptOS/crates/sos-kernel/src/boot_generation.rs:4482)。

source端的runtime memory来自原checked BootServiceSet。原constructor已经核root数量、顺序、role与memory rows对应关系，故按root index取limit不会接受短表或错位表。每个root先核四对象kind/digest，再解析plan及统计使用量；每根或workspace超限返回原ApprovalMismatch，aggregate checked-add溢出为SizeOverflow。它只累计实际需求，没有将child ceilings累加成承诺值。低层 `encode_m1_boot_source`没有批准参数，也没有新增权力；生产批准入口才执行这些核对。依据为 [approved入口](/Users/lordcasser/workspace/projects/ScriptOS/crates/packaging/src/m1_boot_source.rs:256)、[预算拒绝门](/Users/lordcasser/workspace/projects/ScriptOS/crates/packaging/src/m1_boot_source.rs:407)。

调用顺序保持原对象/provenance合同：从Manifest取source policy与两侧topology，核kernel object placement，重建并核准两kernel artifact，分别检查两个local bundle，再按Manifest的roster/epoch验每份provenance，最后才调用serializer。本片没有修改source wire、digest域、RootImagePlan编码、MachineMemoryReserves或trust选择。检查成功不是MM容量、父source释放或local loan批准。

新增unit对SYSTEM9和NORMAL4的每根每维少一页拒绝，共39项；两侧workspace每维少一页共6项拒绝。原fixture、精确用量与overlapping child ceiling各两侧接受，共6项正例。它直接检验原private local-bundle validator，public approved encoder的先后顺序由固定源码核对；没有把该用例说成真实完整机器source运行。

Root独立运行6条Cargo控制，全部RC0：完整 `m1_boot_source::tests::` 19项、原shared canonical plan golden1项、原kernel C4 memory policy/initial demand两项，共22个不同测试，0失败/0忽略；随后独立proof先offline生成自身lock，再locked编译运行。所有控制使用固定stable1.98.1、自有target、locked/offline、jobs2/incremental0，清除了继承的SCRIPTOS及跨目标flags。proof manifest明确有自身workspace，未改仓库Cargo.toml或Cargo.lock。本轮没有Root Cargo失败，也没有运行新的RV64 ELF或完整formal脚本。

实际输入来自上一轮已发布Root审计 `c97c9c50029c4fc5f2b6560dbf81b5f491fc2004` 的固定归档，SHA256 `7e59a7fa166bec9634857dce00ba8cc223a374b8add8ae6597399f441bd205c5`。九个plan逐字节等于本片peer归档的actual-plans及之前实际九ELF producer输出。本轮独立LE wire算法重算memory/guard/kind，新共享API另经host编译对照，包含全部四种mapping kind。每份plan的精确usage作为ceiling都接受，27个单维少一页都拒绝；旧1024/512/256 fixture继续拒绝Audit和RawStore。

| 实际初始用量，4KiB页 | virtual | preserve | resident |
| --- | ---: | ---: | ---: |
| Audit | 354 | 344 | 352 |
| RawStore | 952 | 850 | 950 |
| SYSTEM九根总和 | 1908 | 1606 | 1890 |

总resident1890页即7741440B，virtual多18guard页。RawStore576页staging、两driver各2页DMA和所有stack已在mapped中，不能重复加。完整九行事实见 [九根审计](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/poc-to-target-cutover/reviews/20261006-b1-m1-system9-producer-fixed-review.md)。额外Package持续2MiB heap、Assembler Ready前192KiB临时heap，以及kernel、页表、HiveBase、私有handoff和NORMAL侧未计入此表；不能把调高fixture数字当成物理容量或唯一provisioning批准。

peer归档2181384B，SHA256 `e6a32ce4a8ee4e061293153337bd10bcc99f1ef89ac12d5ae0f8ec73df52757a`，385普通成员/384payload/20206034payload B。Root逐项成员hash回读，并将223个compiler-reported repository inputs与固定Git blob逐字节对账。peer的packaging167/16ignored、shared240/356、kernel1048/1144和九条历史Cargo另行保留，没有加到Root的22个测试中，也未声称所有ignored执行。

Root固定输入534份、20962505B，包含原task/spec、三owner与完整kernel/shared周边源码。58份raw depfiles保存194个repository joins、344个external hash-only、10个Root generated compiler输入、0target generated、0unresolved；typed proof的相对src/main.rs按实际crate owner解引用，九个include_bytes plan也被捕获。5个test/compiler binary只保留hash；外部缓存和toolchain没有保全内容，不宣称环境hermetic。Luna inventory只核peer metadata/schema，主prepare完成全成员hash及Git joins；后续pre-cleanup QA独立核control/log/输入与实际plan bytes，不冒称第二次ELF或guest执行。

归档与清理：[固定归档](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/poc-to-target-cutover/evidence/b1-m1-initial-memory-fixed-20261006.tar.gz)：5134716B，SHA256 `c0dc99f96aa7f233e515359ec10fe634bd647d9deede4f1cc272de75d1ebe7d2`，743普通成员/742indexed payloads/27030794payload B，逐项大小/SHA全等。删除前先保存并全成员回读中间版本：5134329B/SHA `9a772be772bed060a2b8482a020d2c5d5ec1808c2d54e026ce5fed8b6dc9e218`、742/741/27029929B；按1153个自有inode、路径、大小与allocated B核对后，仅删除本轮唯一/tmp目录，释放470016201logical/475078656allocated B（约453MiB），其中Cargo logical449053696B。清理收据加入后重包为本处最终版本，两版本不混同。payload清单不索引自己，也不包含外部report/manifest。Root产品修改、protected key访问及foreign target删除均为0。

[外部审计清单](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/poc-to-target-cutover/evidence/b1-m1-initial-memory-fixed-20261006-manifest.json)联结固定输入、peer归档、Root控制、实际plan/proof与清理。最终QA、publication与goal-progress在固定归档之后生成，另在scratch保存，不声称已位于本tar内。

下一步仍按原B1审查受保护source owner的同Manifest/v2 control与durable WRITE+FLUSH，以及从已验证immutable source建立两项local loans的owner/terminal闭包；不能从普通caller的control state或parser结果直接mint lease。之后接pre-kernel local facts、私有机器关联与两native kernel，再完成真实资源freeze、seed failure和guest。前序formal PID/裸地址债务仍须单独修复，阈值未提高。整个OS审计目标保持active。
