# M1 protected control：固定实现审计

本轮局部接受 `91ce762effb6522b11b3d6acef9baa0e207cc226` 的 M1 protected control authority 与 source 字节校验前置。Root 从固定 Git 与归档独立重放原源码：两组 host 共60次执行、36个不同测试，失败和忽略均为0；真实 RV64 formal library 构建也通过。没有确认需要修改的局部产品缺陷。

它只推进原 B1 2.3 的 control 前置。B1 2.2/2.3/2.5仍未完成，M1没有进入当前 raw-boot 启动调用链；完整 source backing、两侧借用、实际 kernel pair 与私有 handoff、资源和 guest 须继续验收。登录、shell、普通应用及 `/app`、`/deps`也尚未交付。Root只修改审计和证据。

| 原 task/spec | 固定实现核对 | 验收结果 |
| --- | --- | --- |
| B1 2.2/2.3；source §1/§1.2 | 原BootMachinePolicy仅从已验证完整Manifest明确选择SingleKernel或M1，绑定topology、workspace与两个placement；M1缺memory-import先拒绝。 | 同一机器输入的格式和资源准入前置通过；没有磁盘探测或默认placement。 |
| B1 2.3；source §2 | v2恢复先逐页核当前epoch/digest/Candidate ceiling，再选唯一最高record generation；严格签名header产生私有完整source identity。 | policy过滤、错版本/roster、并列、stale/cross-slot/alias与counter拒绝通过。 |
| B1 2.3；D123/D124 | M1沿原PolicyBoundBootStoreIo的WRITE、retire、same-queue FLUSH及durability receipt推进，原descriptor/request journal仍唯一。 | 原提交状态机的host事实模型和真实库codegen通过；不表示实际磁盘durability。 |
| B1 2.3；source §1 | exact committed InFlight、原资源/完整policy/epoch与签名header核对后，再验source length/digest、canonical双bundle及topology/workspace/sequence。 | 字节view门通过；此返回值不铸造source lease，也不表示actual kernel pair批准。 |
| B1 2.3；source §4 | 当前M1控制前置尚未执行受保护payload读取、immutable parent、两项loan或本地terminal。 | 原task继续开放；普通parser/view不能替代reservation/seal/私有owner。 |
| B1 2.2/2.3/2.5；source §1.1/§4 | 没有启用两个native kernel、完整机器关联、两个成功/rollback closure、seed Ready/失败或durable LastGood promotion。 | 保持原待办，F1/F2/BP3及用户运行闭环也未代签。 |

BootMachinePolicy的格式分支是已验证Manifest的不可变投影。原device admission继续核同一resource、logical block、control/slot范围及capacity；M1的最短payload/上界取原v2常量，旧分支仍按其硬合同处理。两种constructor互拒错composition，原单kernel control authority也拒绝M1。磁盘不能选择分支、key、workspace或placement。依据为 [M1准入](/Users/lordcasser/workspace/projects/ScriptOS/crates/hivebase/src/boot_store.rs:227)。

M1AuthenticatedBootSlot、Prepared、Committed和transaction字段私有。header严格验签后绑定当前next attempt、policy digest/epoch、admitted resource和每个完整source字段。prepare只选择control中逐字段相等的Candidate/LastGood，Candidate ceiling耗尽时回退；两物理槽同payload identity拒绝。attempt不越Native Clock的u32上界，record generation用checked-add，准备失败不修改state。CRC/control parser只提供数据完整性；认证来源仍是同一已准入机器与签名header。依据为 [恢复](/Users/lordcasser/workspace/projects/ScriptOS/crates/hivebase/src/boot_store/m1.rs:176)、[header认证](/Users/lordcasser/workspace/projects/ScriptOS/crates/hivebase/src/boot_store/m1.rs:229)。

prepared digest核base/opposite page、canonical full state与selected绑定，并覆盖domain、resource、完整policy、page/generation/attempt、slot/header字段和全部page字节。原private control writer在受准入的两页范围发WRITE；M1 begin/poll复用原票据和receipt路径，phase enum仅对Committed值参数化，没有复制descriptor状态机或新增生产generic成功注入。Pending、submit/poll/retire失败及错queue回执保持旧authority state。只有exact FLUSH retire与durability preflight全等后，尾段才更新active page/state并构造Committed；完成重试核相同transaction、receipt、state及queue epoch。依据为 [M1提交](/Users/lordcasser/workspace/projects/ScriptOS/crates/hivebase/src/boot_store/m1.rs:368)、[原writer](/Users/lordcasser/workspace/projects/ScriptOS/crates/hivebase/src/boot_store.rs:865)。

committed payload门核state/inflight、resource/完整policy/epoch，再按已认证header取得source policy、exact digest和双bundle结构。它返回借用view，尚无physical reservation epoch、quiesced seal、actual pair批准或source authenticity/loan回执；因此合法的tiny canonical fixture也不能表示批准的SYSTEM9/NORMAL4工件。当前raw-boot仍只走旧SingleKernel入口。后续M1 source读入、容量与allocation token、actual pair及immutable owner必须继续同一Manifest/attempt，不能从此view单独建立权威。依据为 [view门](/Users/lordcasser/workspace/projects/ScriptOS/crates/hivebase/src/boot_store/m1.rs:461)、[原物理source owner](/Users/lordcasser/workspace/projects/ScriptOS/crates/hivebase/src/boot_reservation.rs:778)。

原boot-block的REG_QUEUE_NOTIFY导入修复仅在test cfg，从实际定义它的mmio core导入；生产处理不变。HiveBase只增加已锁定ed25519-dalek3的dev dependency及Cargo.lock的hivebase dependency entry，没有升级外部包。仓库内共有9个新M1 test：feature下8个、缺feature时1个。payload unit直接构造Committed/内存state，只检拒绝门。独立standalone harness另有3个scripted adapter用例，直接path编译原boot-store/boot-block，并执行生产begin/poll：Pending→WRITE retire→FLUSH→Committed、opposite LBA、重复完成、第二提交/不同policy，以及7类submit/poll/retire失败和错queue。completion是脚本事实；物理allocation、read、quiesce/closure协作者仍panic。原boot-block12项使用原fake registers/queue，不能补成DMA、CSR或盘验收。

| Root独立控制 | 结果 |
| --- | --- |
| frozen standalone host，c4-memory-import | RC0，35 passed＝24原用例＋8新M1＋3scripted transaction |
| 同一host，no-default-features | RC0，25 passed＝24原用例＋1缺feature拒绝 |
| fixed HiveBase release lib，formal-boot+c4-memory-import，RV64 none-elf | RC0，真实生产库编译/codegen；没有链接boot/kernel ELF或执行guest |

三条Cargo控制全部使用固定stable1.98.1、locked/offline、jobs2/incremental0与67108864B host stack，清除继承SCRIPTOS/profile/target/flags环境。host的Cargo.toml和src/lib.rs只将绝对仓库prefix替换为Root固定源码目录，Cargo.lock逐字节保持peer版本；原产品文件没有替换实现。每条命令前后核263份输入及host harness指纹。60是执行次数，原24用例在两种feature下各执行一次，36才是不同测试数。本轮没有Root Cargo失败。formal-boot库构建不等于完整verify-formal-abi脚本，原PID/裸地址债务阈值没有提高。

peer固定归档1015976B，SHA256 `00adb20a14f2ab2833869e53a405754735dee41dc058491413cea34476e94145`，342普通成员/341payload/7350320payload B。Root逐项成员hash，并将130份compiler-reported仓库输入与固定Git全等对账。peer的14条历史Cargo包含早期错误与后续控制，单独保留，没有计入Root三条或用最终成功覆盖错误。初次直接host的SBI寄存器错误、harness编译错误和31/1 fixture attempt14/13错误均留在原历史；后者是正确StaleTransition，fixture按下一attempt修正，没有放宽生产门。

Root263份固定输入8143140B，覆盖完整HiveBase/shared/VirtIO及原task/spec和周边owner。Root实际61份raw depfiles形成101个repository joins、251个external hash-only、1个直接compiler-reported host generated src/lib.rs、0target generated、0unresolved；standalone相对src/lib.rs按其实际m1_control_host depfile owner解引用。两test binary、RV64 library及rustc共4项只保留hash，外部toolchain/cache没有保全内容，不宣称hermetic。WIP观察及Atlas仅用于定位和准备，固定验收以本轮Git snapshot和实际编译输入为准。

Root首次metadata probe误认为peer tar无顶层prefix，KeyError已保留；按实际`scriptos-b1-m1-control-evidence-20261006/`重做全员readback。Luna初轮pre-cleanup QA把target_generated映射当整数的误报也保留，按实际schema更正后15项检查、failure_count0。它只核输入/control/log/harness/清理计划，没有第二次Cargo、ELF、lease或guest执行。

[Root固定归档](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/poc-to-target-cutover/evidence/b1-m1-control-authority-fixed-20261006.tar.gz)：3546602B，SHA256 `3cbd91677b29e4cbbde75236b67322d60ebb537f5d8b8637ddf84a3b5e9f1058`；718普通成员/717indexed payloads/16790788payload B，逐项大小与SHA全等。清理前先保存并全成员回读中间版本：3546111B/SHA `42bc53ce2a0299abf6a6bff8af6fb62c0a1d1f21949a1ad1046be53372dd0cea`，717/716/16789916B；核806个自有inode、路径、大小及allocated B后，仅删除本轮唯一Root/tmp，释放163252418logical/165429248allocated B（约158MiB），其中Cargo logical155087340B。清理receipt加入后形成上述最终归档，两版本分开保留身份。protected key访问与foreign target删除均为0。

[外部审计清单](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/poc-to-target-cutover/evidence/b1-m1-control-authority-fixed-20261006-manifest.json)联结fixed source、peer对账、Root执行、编译依赖及cleanup。固定tar不索引自己的payload-manifest，不含外部report/manifest；最终QA、publisher和goal-progress在归档后生成，另存scratch。

下一项仍是原B1：从同一committed identity执行受保护exact source读取，绑定物理reservation epoch，隔离末块tail，之后按完整Manifest核actual kernel pairs、建立唯一immutable parent和两个VM本地借用。两侧success/rollback/unused-abort与父释放须沿typed closure，私有handoff不能由普通同值payload替代。完整OS审计目标保持active。
