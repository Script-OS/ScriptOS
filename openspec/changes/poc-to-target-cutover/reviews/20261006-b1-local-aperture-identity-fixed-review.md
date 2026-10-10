# B1 local source 身份与 mapper 关闭事实：固定输入审计

固定产品提交 `24e148e85de54dfa558e01271cb11aead9825cd9`，父提交 `64fdcf582e0040de3053afae3bfbc2591459cae4`。完整局部来源身份、mapper 关闭预检/结果的实际映射身份，以及旧 v1 presentation 的 M1 拒绝门通过源码审查、独立 host/shared 复验和真实 RV64 库构建。没有确认需要另外修复的产品缺陷。Root 未修改产品实现，原 B1 2.2、2.3、2.5 保持开放。

这次交付是原 source capability 与 mapper fact 的身份闭环。完整 M1 还需要唯一借用、本地 typed success/rollback terminal、批准的 native 两 VM 路由和父 source 最终释放。下面按原 task/spec 分开核对，继续在原 B1 中实施。

## 逐项核对 task 和 spec

| 原要求 | 固定实现与周边代码 | 结论 |
|---|---|---|
| source §4、B1 2.3：本地借用九元组不可混用 | shared `M1LocalSourceIdentity` 私有字段保存 attempt、physical slot generation、source lease epoch、outer source digest、VM kind、logical workspace ID、local offset/bytes/digest。原 canonical view 按固定 SYSTEM/normal 顺序投影 workspace、bounds 与摘要；attempt/slot/epoch 必须非零 | 数据形状与投影通过；这个 public copyable 值不能铸造 authenticity、loan 或 closure authority |
| source §1/§4：完整来源从唯一 authenticated immutable parent 派生 | `M1BootSourceBufferSeal::local_aperture_backings:774` 从 committed selected 取得真实 attempt/slot generation，核保留 epoch并从 seal 重parse；原 `BootSourceReservation::m1_local_aperture_backings:691` 保留 sealed authority、FrameLedger、parent pointer/length、exact canonical bounds检查，把该身份附在原 opaque backing | production wrapper 的原 host 集成路径通过。lower helper 中的整数是 trusted placement data；它本身不作 machine authentication |
| source §4：关闭事实不能仅靠相同 parent epoch/长度混用 | `PreparedBootPrivateSourceClose` 捕获完整 source capability、physical `WorkspaceResourceIdentity` 和 HGATP root。`commit_close_source` 在首个 PTE store 前比较全部三项，再复核所有 live PTE | foreign token、同 HPA/length/epoch/local digest 下替换 semantic tag、分别替换 physical workspace/root 均 fail-stop且无页表副作用；这是 trusted infallible commit 的断言门 |
| D123/source §4：本地 source revoke/fence 必须保留另一 VM | 原 source L1/L0撤销、release fence/hfence顺序保留；closed fact保存同一完整capability、physical workspace和root，control/resident继续存在 | host 两套 aligned 页表验证 SYSTEM close不改变normal任何表项，然后normal可合法关闭。host hfence为no-op；没有证明实际双guest/TLB行为 |
| source §4：logical workspace与实际VM实例必须沿批准路由对齐 | local identity 的 workspace ID来自source manifest；mapper的workspace slot/generation来自原table owner，root来自实际表 | 两种身份均携带；批准的 native logical→physical workspace/root/VMID关联尚未接入。这是原B1 consumer开放项 |
| source §4：M1不能借旧整source terminal提前释放父 backing | `BootPrivatePresentation::new:546` 在发布前拒绝M1-tagged mapping。原M1Sealed仍拒绝v1 current presentation、kernel source、whole aperture及source close preflight。现有v1 terminal仅能消费Leased state | 拒绝路径通过；mapper closed fact不能成为父释放凭据。原source commit函数不直接消费mapper fact，现有composite owner才是两者连接处 |
| source §4：Unused→Borrowed至多一次→typed Closed | 当前copyable backing仍只是placement fact；mapper close仅有SourceLive→SourceClosed，没有本地BootGenerationId/resident或rollback outcome | 未完成，原source owner必须继续承载唯一状态、exact retry与合法outcome；不把更多字段当作贷款生命周期 |
| source §4、B1 2.3/2.5：本地成功/失败联合terminal、unused abort、双终态后父释放 | 本地成功须joint aperture fence、Bound→Frozen和exact release ack；失败须rollback/zero root-set、Failed及ack；Unused normal仅整attempt失败时abort。父释放须两合法typed outcomes及全部reader/DMA关闭 | 未完成；仍禁止单侧success清理整个parent，也不补造第二Frozen。SYSTEM PM不等待normal或parent释放 |
| B1 2.2/2.3/2.5：producer、双kernel、grants/Ready/资源/guest/acceptance | raw_boot仍走原v1 acquire/mint与单SYSTEM native profile；这片没有接入M1启动消费者 | 三项不勾选，不能作为完整OS启动、登录、shell或普通 `/app`、`/deps`运行验收 |

周边审查覆盖 shared canonical parser及私有view、原source reservation状态/实际FrameLedger ownership、M1 durable committed attempt和seal constructor、retain与拒绝v1 gates、mapper prepare/commit/Drop和physical table ownership、原serialized handoff owner/session/terminal提交顺序。v1 terminal先预检aperture/source/inventory/resource/memory，trusted提交随后清本地映射、执行原whole-source closure并写Frozen/Failed及回执；新增guard使M1不能沿这条单source路径发布。

source和slot/control字节协议未改变，也没有新增父owner。单bundle仍按4KiB/64MiB映射，原32个source L0和最坏175页/512页页表预算未提高。identity新增的是固定大小数据；完整两VM资源freeze仍须原生产consumer验证。

## 独立复验

Root从固定Git取得264份输入，共8,246,259B，核每条Git blob/mode、长度和SHA256。peer归档的136份repository compiler inputs共4,813,597B全部逐项等于该提交。保留的standalone `m1-source-identity-host`只将原repo绝对前缀改为冻结目录，Cargo.lock保持原字节；Root另写ORIGIN说明host边界，不改产品或注入生产通用IO。

| Root完整执行，均locked/offline | 结果 |
|---|---|
| 原host模块，c4-memory-import，lib/test-threads=1 | 143 passed / 0 failed / 0 ignored |
| 同host默认features，lib/test-threads=1 | 129 passed / 0 failed / 0 ignored |
| 原shared machine-generation，m1_boot_source::tests:: filter | 2 passed / 0 failed / 0 ignored / 307 filtered out |
| 实际HiveBase RV64 formal-boot+c4-memory-import release库 | RC0 |
| 实际HiveBase RV64默认features库check | RC0 |

五条命令全部RC0。共274次执行、146个按package scope去重的测试；host union144、交集128，另shared scope两项。两种host配置的重复执行不计新case；shared filter不声称执行其余307项。全部argv/env、10份stdout/stderr、test-name集合及summary保留。

仓库新增两个测试名：shared的 `equal_local_bytes_cannot_substitute_vm_workspace_or_attempt_identity` 和mapper的 `m1_identity_and_mapping_provenance_reject_foreign_close_without_effects`。原reservation unit和retained原owner集成测试增加断言，并不另算新增case。

shared用byte-identical两bundle核完整slice/bounds、source/local digest、kind/workspace及attempt/slot/epoch区别与零值拒绝。原reservation测试核每侧identity等于同parent view投影、零context拒绝、whole backing无local tag；既有Prepared/foreign/stale authority拒绝、zero tails、repeat无claim和Drop quarantine继续回归。

mapper用实际aligned host root/L1/L0数组、synthetic HPA。合法peer token互换，以及保持HPA/length/parent epoch/local digest仅替换semantic tag、分别替换workspace/root，均在修改页表前触发trusted断言；catch_unwind之后两侧全部表字节仍原样。随后SYSTEM合法关闭，核closed完整identity/workspace/root，control/resident保留且normal所有表项不变；normal再关闭产生独立fact。M1-tagged mapping发布v1 presentation在前置门拒绝。

retained standalone集成沿原scripted WRITE/FLUSH/read/retire/quiesce、签名synthetic9/4 source与synthetic approved kernel pair、实际aligned parent/FrameLedger进入原M1 seal。断言逐字段核committed attempt/slot/source epoch→两份局部backing，wrong owner retain返回原seal，原owner retain后capability全等。它没有mint唯一VM loan或发布native mapping，也没有提交M1 local terminal或释放parent。

原boot-store/reservation/FrameLedger/frames/platform/workspace-memory/private aperture模块直接编译冻结源码。设备与quiesce仍scripted，三个boot_kernel类型仅host shape stubs；native allocator/prepare/finalize/entry没有host执行。实际native本轮仅交叉编译库，不证明真实disk持久性、硬件DMA/TLB、双kernel ELF、资源freeze、M1私有guest或QEMU启动。

受控stable1.98.1、incremental=0、jobs=2、host stack64MiB。清除继承SCRIPTOS/flags/wrapper/profile变量，Cargo target和TMPDIR均Root独占。本轮Root与peer该片均无Cargo失败。peer早期metadata checker误把progress路径当compiler input、短语拼写匹配误报属于checker错误；其保留记录不作为产品缺陷。

## 证据边界和下一项

Root实际保留107份raw `.d`，核108份repository compiler joins、302份external hash-only、1份standalone generated source；target-generated=0、unresolved=0，5项test binary/RV64 rlib/rustc只保留hash。relative src/lib.rs按实际m1_source_identity_host depfile owner解析。selected输入、peer joins与Root实际compiler joins是不同集合；外部缓存没有完全冻结，不宣称hermetic。

WIP盘点和固定Git验收各自保留。四源码WIP reviewed bytes已全部join固定Git。Atlas已有结构索引跳过fresh extraction，wrapper lookup未返回、mapper行号过时；源码存在性与调用边界由actual fixed Git bytes确认，未运行whole-repo indexing。Luna固定metadata QA的13项全部通过，执行前后输入hash稳定。 首轮checker将unresolved空数组误比为数值0，并要求ORIGIN出现literal“scripted”而误报两项；修正metadata oracle后通过，首轮JSON与说明保留。没有再次执行Cargo或改产品。

下一闭环继续原B1 source owner：每侧唯一Unused/Borrowed/typed Closed，完整local identity加BootGenerationId和exact resident operation/root-set或rollback/zero root-set的幂等键，实际native批准路由和本地inventory/kernel联合terminal。mapper fact必须与这些原owner事实合流后才成为local outcome；parent另在双方合法outcomes及reader/DMA关闭后统一清理。普通device cutover不能靠提前free retained parent打开旧门。

完整producer、两kernel/private handoff、grants/Ready/seed failure、durable acceptance与guest随后按原task验收。整个OS审计以及启动后登录、shell、普通 `/app`和`/deps`运行目标继续active。

## 归档与清理

[固定证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-local-aperture-identity-fixed-20261006.tar.gz)：3,632,415B，SHA256 `0d25d22830ebebb5048c2179991c24757746b29058cdda8bea7f38abf5332737`；725个普通成员、724项payload、17,478,477B。所有成员与scratch长度/hash逐项回读；先durable archive再清理，随后final archive纳入cleanup receipt。

只删除Root独占 `/tmp/scriptos-root-b1-local-aperture-identity-review-20261006-24e148e85de5`，删除前核1215个unique file inode；logical 273,344,430B、allocated 276,754,432B，其中Cargo logical 265,057,016B。保留冻结源码、日志、清单与收据，不清理其他线程target，不读取私钥。final report/QA/publication控制元数据位于本固定tar之外。
