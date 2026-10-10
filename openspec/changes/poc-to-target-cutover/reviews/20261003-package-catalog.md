# Package Store 与 catalog 逐项审计（2026-10-03）

审计输入 HEAD：`df308280d5d9e5c08e8d55580a9713a83f95dcde`。按 PKG-1、task4.1–4.5/5.1/5.3 和 record/object-storage/journal/catalog specs核对26项，未确认新的实现缺陷。descriptor 与 Ready 数值、当前状态说明的确定冲突归[限定同步项目](../../package-catalog-contract-reconciliation/proposal.md)，PROPOSED，未实施。

## Scope and evidence

权威为 [D92](../../../../docs/decisions/D066-ipc-and-original-design.md)、[D125](../../../../docs/decisions/D125-machine-generation-manifest.md)、[包存储架构](../../../../docs/architecture/storage/immutable-package-store.md)、[record](../../../../docs/interfaces/storage-formats/package-record-v1.0.md)、[object storage](../../../../docs/interfaces/storage-formats/package-object-storage-v1.0.md)、[publication journal](../../../../docs/interfaces/storage-formats/package-publication-journal-v1.0.md)、[bootstrap catalog](../../../../docs/interfaces/storage-formats/bootstrap-package-catalog-v1.0.md)与[catalog 服务](../../../../docs/interfaces/service-protocols/package-catalog-v1.0.md)。[C4 历史闭包修复](../../c4-package-history-closure/tasks.md)和[最终出口](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)已完成，本轮复核当前实现及既有 host corpus，不重跑 guest。task4.2的完整 ordinary identity/namespace另见前轮审计；本轮不把 package catalog 当作完整用户装配验证。

当前源码与既有声明见[库存](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/package-catalog-20261003/package-catalog-evidence-inventory.md)。Atlas scoped查询后逐项核对物理文件；空或旧缓存结果不用于不存在证明。baseline Git blob、原文片段和原测试日志由[输入索引](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/package-catalog-20261003/input-index.json)绑定。

## Clause review

| ID | task/spec 条款 | 实现与本轮判定 |
| --- | --- | --- |
| P01 | D92 self 身份与装配选择分开 | manifest revision固定自身内容、运行语义与requirements；record raw ID、存储位置、证明集合、exact provider closure均不成为consumer self revision。两个合法证明可生成不同record而同revision，current检查不将后到record替换winner。相关record/publication corpus通过；普通完整身份沿原设计。 |
| P02 | 4.1–4.2内容与服务依赖分域 | catalog复用checked DependencyBindings/forest，Content的slot/RuntimeCode/Resource与Service的InterfaceId不合并；host import重跑真实self/profile/provenance与逐action closure。consumer两合法provider不合并图节点。相关catalog5项通过，未重跑所有requirements或普通Assembly corpus。 |
| P03 | record v1 canonical root和全部映射 | shared parse核32B header、exact全文、manifest object count、policy长度与proof count；每个96B mapping须等于该manifest对象hash/长度，proof映射长度=N×512。最大156000B、错误encode先预检零写入；codec成功不证明claim/索引。 |
| P04 | 原policy快照与独立当前输入 | candidate要求当前policy preimage全文相等；已发布record允许原快照不同，仍用独立machine selector的epoch/完整roster逐proof验签。stored policy不能提供当前authority；新增可信key不单因快照不同而否定旧record，撤销/改epoch拒绝当前准入。 |
| P05 | 全部证明与完整Native内容 | current winner流式解析每个512B SOSPROV1，核revision/epoch/key/严格Ed25519及全文严格递增，不在第一条有效签名处停止；同一record的全部对象通过原mapping核验后才传完整Native profile/self verifier。坏签名、诚实重hash坏ELF/note和8-slot页宽证明测试通过。 |
| P06 | 对象分片不改变内容身份 | 原ObjectHash域含完整长度，raw ID另域；256KiB片段、4KiB索引126ID、64KiB verifier read与一页IPC中转互不混用。跨片/索引、重复片、空对象和全文拼接检查保持，不从catalog/文件后缀猜Executable。 |
| P07 | 完整覆盖与失败不可复用 | ObjectVerifier核index raw ID、ordinal/expected count/next与片段exact长度、raw hash和最终ObjectHash；循环或旧索引不能通过递增范围。accept失败设置failed，finish不授authority；adapter映射短读、错total/hash/缺页全部失败。mapping7项与service相关负例通过。 |
| P08 | 4.4 publication durable线性点 | 原ObjectPut/claim与revision expected-absent RefCAS分开；后到candidate观察实际winner，不覆盖first publication。606个原raw Write/Flush快照完整mount并RecoverOpen，涵盖same/different candidate Existing及lost terminal。该host盘模型不证明运行期Promote Endpoint或物理掉电。 |
| P09 | caller/token和完整原始candidate | 持久caller是稳定User+Workspace或BootServiceSet role，不保存BootGeneration/slot作为跨代身份；token不提供授权。journal绑定candidate raw ID/长度/recomputed revision，owner recovery逐全部Prepare核exact caller/token复用，查询仅返回历史metadata。 |
| P10 | journal序号、anchor与容量 | 256B链Prepare/Terminal交替，genesis和checked successor、store/raw hash均核；ordinal与raw anchor generation不同。Head/索引seq须受anchor及先后关系约束，最多64条全链；找到匹配也不截断剩余prefix。64/65、预算/缺前缀及重载撤销测试通过。 |
| P11 | 只有current Head reconcile | Prepare保留原winner缺席/已有观察，可区分同candidate Published与既有Existing；current缺席索引不能反改历史NotPublished。current Prepare观察Published时索引须晚于Prepare Head CAS；observed_phase不授权terminal写入或新业务。 |
| P12 | 5.3成功历史不限catalog集合 | 当前verify_history_records_with遍历所有recovered records；Published/Existing及current Prepare的成功observation均核candidate/winner、claim和全部原object/proof mapping。失败invalidate全部history，Native在Ready前调用；完整B catalog不能遮住非catalog A缺claim。原修复的7项history单测及2项durable组合本轮通过。 |
| P13 | Existing candidate和winner分别核 | Existing先读exact原candidate root、长度/revision，再按observed winner读完整闭包；Published绑定candidate长度，不能拿后到candidate替winner。current Prepare Existing/Published同样检查；pending/NotPublished不读取不要求已发布的children。 |
| P14 | 历史完整性不等于当前准入 | historical walk只核原完整bytes/claims、canonical proofs与revision，原key撤销不抹掉历史；catalog winner另走independent current trust+Native gate。historical/current对照通过；不把旧成功恢复成用户执行权。 |
| P15 | actual raw source、Ref与absence | adapter先DescribeSession取得原store/anchor，再读独占domain1的Head/对象/revision Refs。NotFound只在Ref读形成None，源失败/对象缺页不是absence。catalog expected与observed store独立，空journal不否认offline publication。 |
| P16 | 原Invocation custody与Close | raw/client从原sealed handles和MM owner mapping取数；Start后close snapshot，take_terminal/close同一Invocation成功才借页copy。timeout只cancel/reap原调用，late Success不成为成功观察；unknown/Close错误交fail-stop，不能换号继续或触不明owner窗口。脚本化terminal错误通过。 |
| P17 | 一页中转与scratch生命周期 | record从首reply发现有界真实total，逐页copy并核完整raw ID；mapping每次按verifier request装配private MAX_READ_BYTES scratch，再accept/finish。无跨IPC owner-page reference；current对象仅在一record核验期间保留，历史walk不按总对象长分配完整heap。 |
| P18 | 独立CatalogBinding及revision Ref | machine StartupData交付store/ObjectId/长度/commitment，Package不从incoming bytes补expected；catalog全文canonical+双摘要匹配才逐forest node读independent Ref。非零winner/有效Refseq按forest顺序保留；catalog不接受journal terminal充作publication。 |
| P19 | provider当前来源先于业务/output | CallerPolicy核well-formed direct BootRoot/BootServiceSet、boot/issuer revision、SYSTEM workspace和唯一assembler role，delegate/origin drift拒绝；provider先authorize才lookup/Describe Buffer/copy。WorkspaceGeneration及exact Endpoint绑定沿原kernel/initial policy，本核心不靠payload推导。14项catalog核心与10项runtime通过。 |
| P20 | 两operation精确shape/错误语义 | Describe0inline/1word/1Buffer，Range0inline/3words/1Buffer；长度/offset溢出、未知operation/revision和额外字段拒绝。Describe8192窗口/200..4736整行receipt，Range1..8192且total/copied规范，回复无attachment，错误[0,0]。Unavailable不作Success或NotFound。shared10项通过。 |
| P21 | assembler完整receipt/正文联合消费 | describe后rebind独立expected；Range全文重核长度/raw ID/commitment；prepare_with再核action/node数与forest顺序revision，才encode/persist；恢复旧Head也重查当前服务。catalog client8项通过；prepare核心仅源码复核，未计本轮passed，实际消费沿原C4最终出口。 |
| P22 | actual Entry Ready前置与工件 | bin/package依次核Entry/argv0/NoEnvironment、own role/MM页/heap、recover、bind、全历史闭包、current winner；scratch收尾后Ready再Receive。producer用同一selector/contract/handle plan与mapping生成工件。package_boot4及root4项通过，formal ELF1 ignored；本轮未产新ELF或QEMU。 |
| P23 | Buffer operation预算的唯一合同 | **[P2] 确认文档冲突**：catalog:61 ceiling0，package_catalog_service:199为1，system_boot provider rule:1162同为1，package_runtime:435先DescribeLocalWindow。§310已裁定0→1；descriptor corpus实际断言1。depth/reserved继续0，不修改kernel收费/实现，仅归PROPOSED文档同步。 |
| P24 | Package/assembler Ready与grant独立版本 | **[P2] 确认文档冲突**：catalog:13/23写Package4、assembler5；shared:1088/1114为Package5，:1313/1360为assembler6，producer与Ready消费同一来源。§256/§258已有接线依据；接口/receipt/catalog wire仍为1，不能一起升版本。 |
| P25 | 当前状态与历史证据分开 | **[P3] 确认过期当前说明**：catalog:25否认C4出口、architecture开头与§2.12.2及bootstrapcatalog当前段仍写服务/输入未接，plan PKG-1 Status也写runtime未实现。仅限定同步当前入口，历史§139/§135等保持日期含义；ACTIVE不升VERIFIED。 |
| P26 | 首用户与普通/app/deps仍有后置门 | C4 catalog/preparation无User、realm/state/namespace/grants/已激活Assembly；现provider仅Describe/Range，不提供用户Promote。登录、可信终端/enrollment/authentication/admission、ordinary Native映射与完整/app/deps消费属C5，durable Audit/D130门及apply状态不变。 |

## Validation and preservation

[测试摘要](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/package-catalog-20261003/test-summary.json)：14条命令、142个唯一既有host tests通过，0失败，1个formal Package ELF case ignored（requires SCRIPTOS_FORMAL_PACKAGE_ELF），不计passed。shared14、system-services89、packaging39通过；package_raw的48项含2个durable remount组合。publication durable两项中的原stderr明确记录606次raw Write/Flush快照与RecoverOpen；它们不等于606次服务重试或guest运行。

原runner、argv/allowlist环境、UTC/RC/stdout/stderr、actual test names/declared位置、baseline SHA与清理记录由[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/package-catalog-20261003/manifest.json)与[只读验证器](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/package-catalog-20261003/verify-evidence.py)保全。没有新增测试或对主线实现作错误现状proof。专属target初始不存在，清理前702280KiB，已删除；C4 fixture、密钥和其他缓存未动。

本轮没有Rust/权威正文/签名链/ELF/QEMU/cross/worktree修改。原C4 guest出口证明无用户启动/同盘准备，不代签本轮非空Promote历史的guest或普通应用执行。整个OS审计仍继续，PKG-1仍ACTIVE，C5 apply未开。
