# VFS 与 Workspace Environment 逐项审计（2026-10-03）

基线HEAD：`2413650191bdf65e447920196a98489bb3e428b7`。本轮按VFS-1–4、ENV-1及C5 E1–E4，检查可复用backend、路径/open身份、I/O范围、持久边界及环境来源。确认三个限定P2：[RamFS live inode保留](../../ramfs-live-inode-retention/proposal.md)、[完整write offset](../../ramfs-file-offset-integrity/proposal.md)、[FAT可见directory offset](../../fat-directory-visible-offset/proposal.md)，均PROPOSED、未实施。没有修改OS实现、fixture、权威正文或原task勾选。

## Scope and evidence

目标由[D108路径解析](../../../../docs/architecture/system-services/filesystem-and-namespace.md)、[原生七根](../../../../docs/architecture/storage/namespace-layout.md)、[data/safe](../../../../docs/architecture/workspace/app-deps-safe-data.md)、[D116 env](../../../../docs/architecture/system-services/workspace-environment.md)及当前[D139 M1持久版本](../../../../docs/architecture/lifecycle/m1-runtime-composition.md#7-vfsenvironment与持久版本)持有。当前M1部署取D139和正文新增M1段：VFS/Environment是normal VM本地的SYSTEM主体普通服务；旧正文和ENV-1的SYSTEM control workspace措辞不是新的部署证据。本轮记录并行设计交接的当前内容，不修改其文件或替它开启apply。

实际检查范围为`crates/fs`完整Rust树、旧`service_vfs.rs`、shared EnvironmentPolicy/EntryContract/StartupData边界及formal服务bin目录。先前[namespace/装配身份审计](20261003-namespace-identity.md)已检查静态`/app`/`/deps`来源，本轮不重复其82项测试；本轮只复核运行消费者与backend接口，不以局部Atlas空caller结果证明全仓不存在消费者。

原命令、源码SHA、测试名、首轮10项及分页补充5项隔离观察、源码切片、冻结设计上下文及清理事实见[证据清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/vfs-environment-20261003/manifest.json)。D139及M1运行组成当前属于并行未提交设计；其原文/SHA已冻结为审计输入，工作树链接不表示本审计commit单独交付完整M1规范。隔离观察真实链接未修改的fs/fatfs rlib，FAT卷仅在host内存中创建；没有真实磁盘、guest、formal FileHandle、登录或普通应用执行。

## Clause review

| ID | task/spec 条款 | 当前实现与判定 |
| --- | --- | --- |
| V01 | VFS-1–4/ENV-1有真实consumer后才完成 | formal bin目录11项不含VFS/Environment；C5 E1–E4明确planned files和runtime NOT IMPLEMENTED。既有typed handle种类、静态namespace、EnvBlock引用不能证明服务运行。 |
| V02 | backend算法与公共authority分层 | `FileSystem/Inode/FileOps`是内部backend seam，`InodeRef=Rc<dyn Inode>`只适用当前单线程；kernel不导入fs。正式Namespace/Directory/File与grant仍待E2，不把ino或Rc暴露为capability。 |
| V03 | 七根由同一装配选择发布 | 旧STATIC_MOUNTS只有`/tmp`、`/disk`、lorefs `/`。它不是七根producer；默认`/disk`不符合正式`/mnt`授权，沿已有VFS-2/FINAL删除门迁移。 |
| V04 | `/app`完整self、`/deps`直接显式export | 同源静态content描述与RuntimeCode选择分域已由前审计核对。当前backend/旧mount未产生sealed object page投影或NamespaceHandle；实际read、两版本deps和普通Native consumer仍归F4/E2及原C5。 |
| V05 | `/bin` ActionView与文件执行分域 | lore-backed旧`/bin`路径/文件不是ActionHandle来源；D108文件resolver不能产生执行权限。没有用旧FAT executable或lore路径补正式用户启动。 |
| V06 | open绑定exact对象、后续不按路径重选 | **P2/已复现**：RamInode只记idx，unlink立即EMPTY，create复用slot；旧file读replacement并可写坏replacement，旧Dir可变File。新独立change只修保留RamFS，不把旧路径RPC认作formal open。 |
| V07 | unlink去NameBinding、有效旧handle存活至close | RamFS在unlink后旧引用立即读空，已违反对象保留；单加generation/stale拒绝不足以完成D139的close前存活。现有hole-reuse测试仍保留middle引用却仅检查left/right，未覆盖旧middle。 |
| V08 | FAT adapter不能由路径重开替代object binding | `FatInode::read_at/write_at/resize`每次`open_file(rel)`；同名重建后旧inode也读写replacement。源码第4行明确说明此POC设计。该已确认迁移阻断由原C5 E2 exact open/adapter任务处理，不强迫M1保留FAT或另加path-pin manager。 |
| V09 | 名称与metadata不成为授权token | RamFs `ino=idx+1`，旧tmp_write再用`file.ino()-1`写slot；live-retention提案要求同步这个内部consumer。FAT ino由path hash派生；两者都不是formal FileId/grant，也不能在重激活后复活handle。 |
| V10 | 有界范围保留完整offset | **P2/已复现**：FileOps u64经`offset as u32`缩窄。2^32返回Ok(1)、原文件变X；2^32+1命中offset1。8193控制组返回BadPath且内容不变；另立offset修正，不扩容。 |
| V11 | append意图不由截断后整数产生 | Ram helper明确以u32::MAX表示旧append；FileOps把u64::MAX也映成append。旧tmp RPC使用u32且直接helper，未证明其接受4GiB参数。本提案将通用offset与内部append分开，不建立formal兼容wire。 |
| V12 | 普通I/O、失败不损坏原数据 | 当前7项RamFS测试覆盖小写读回、node满、arena满、邻居保持、失败rewrite的bytes/len/mtime；均实际通过。不能据此覆盖live引用和u64偏移，两项发现补独立定向corpus。 |
| V13 | 容量限制是实际backend事实 | fixed64 nodes/8KiB arena只代表POC，不是workspace grant。新content写成功后才换off/len，失败保持原值；现有满arena重写也明确可NoSpace，不借审计扩大容量或宣称物理退款。 |
| V14 | partial I/O与truncate有明确操作边界 | Ram helper和FAT write_at都保留offset0整内容替换/truncate的旧语义；这是旧provider合同，不推导POSIX。正式E1/E2必须固定显式write/truncate、实际durable长度和unknown段；本轮不把旧行为当formal stream一致性。 |
| V15 | provider内路径有界，不合并ambient authority | `walk`仅root_inode+逐lookup，拒绝`.`/`..`及空/尾分量；旧service另限128 bytes。它没有ResolutionRoot/DirectoryHandle/caller/grant epochs，不能当D108完整resolver；正式正常`..`受synthetic root限制。 |
| V16 | symlink Follow/NoFollow、loop和TOCTOU | NodeKind只有File/Dir，无TargetText/ReadLink/follow预算或directory sequence。正式包静态link和D108目标均保留；E1/E2已有实现门，不新建一个只写TODO的重复change。 |
| V17 | NotVisible与当前授权重查 | VfsError::NotFound/BadPath只代表旧内部失败；新Directory/File及派生stream须保留grant lineage并逐操作重查revocation。当前后端没有authority，不能据host read称多用户隔离或撤销完成。 |
| V18 | `/data` owner、`/safe`写lease与CoW | 当前旧lorefs/RamFS不产生稳定User/Package scope、safe candidate/branch Head或AssemblyHead联合选择。E2及F4仍需真实admission、迁移Action、旧writer停止、candidate durable后发布；未用旧branch切换补该事务。 |
| V19 | `/tmp` activation与`/mnt` owner/charge | RamFS global是旧service进程级树，不是每PackageInstance activation独立tmp；static `/disk`无volume grant。退出/withdraw/rollback清理和external charge保持归已有VFS-2/E2，不混入两个backend修正。 |
| V20 | durable file/revision与flush receipt | FAT host remount与sector cache读写5项/3项通过，只有backend机制证据。E2要求新节点/extent先存、branch Head durable CAS后成功；FAT flush callback/旧RAM branch不是D99/RawStore联合durable receipt。 |
| V21 | physical capacity、statfs与回收层级 | `BlkStorage.nsectors`来自显式host/旧guestcaller，不代签可信DEV capacity。正式E4仍需scope隐藏、grant、logical/physical分层；unlink/最后close不承诺raw物理立即退款，物理collector保持后置。 |
| V22 | ENV持久选择只是规则，不是当前view | EnvironmentPolicy只check NoEnvironment/CallerView、EntryContract模式、canonical key子集和1..=256KiB上限。4项真实测试覆盖稀疏/空allowlist、case/重复/order/encoding和容量；不验证EnvView、values、revision或mapping。 |
| V23 | base/session/process三层环境 | 正式Environment仍无bin/runtime；E3规定base CAS、session export、immutable process snapshot。现有record或shell字符串不构成服务；fork只取已commit base、logout不暗写overlay仍待真实consumer。 |
| V24 | EnvBlock引用与payload/authentication分层 | StartupData parser核VA/alignment/bytes/ABI revision/env revision/digest，不解析EnvBlock key/value正文。其5项声明本轮未执行，前STREAM审计保留。EnvBlock payload codec、exact view认证、MM RO content seal属于E1/E3/F3，不能由引用非零证明。 |
| V25 | NoEnvironment自举与环境无授权 | D139把normal本地VFS/Env以SYSTEM身份NoEnvironment启动；配置不依赖完整Env/User。cwd/stdio/identity/secret继续走typed handles；EnvPolicy及StartupData无默认复制父字符串的authority。当前无GetEnv/EnvView运行证据。 |
| V26 | snapshots、故障与后续gate边界 | base CAS冲突、旧process snapshot、服务crash后的已有getenv/新launch拒绝、同cut safe/data/env与rollback干净重激活，均属于E3/H/C5原矩阵。27项host结果不关闭这些门，也不开放第二ActiveBatch。 |
| V27 | 同一FileOps目录offset只数返回的可见项 | **P2/已复现**：FAT子目录raw iterator先skip、后排除点目录项。含a/b/c的静态目录在offset0/1/2均返回a/b/c，offset3返回b/c、offset4返回c，与从offset0可见列表去前N项不符。原test仅offset0，单独立项修正枚举循环；不据此为M1引入FAT或目录cookie。 |

## Confirmed observations and limits

隔离observer输出10条：RamFS live file/neighbor/directory三条，6个offset，以及FAT同名重建一条。旧Ram引用在unlink后读空、重用后读`replacement`，旧write返回`Ok(10)`且replacement变`old-writer`；旧Dir变File。FAT旧引用在unlink后NotFound，重建后重新读写新对象。这里没有并发操作，错误不依赖竞态或整数内存分配。

offset=1控制组产生`oXiginal`；8193明确失败并保留`original`。2^32变`X`、2^32+1变`oXiginal`；u32::MAX与u64::MAX均产生`originalX`。这些是错误现状的成功复现，不是修复测试通过；尚未覆盖empty write、offset+length溢出或完整随机I/O corpus。旧service的RPC没有live-open table或u64 offset入口，本轮不宣称正式用户可达、权限泄漏或正常C4失败。

分页补充在新的observer源码和独立构建目录执行，未覆盖首轮源码/日志。offset0为a/b/c，按其可见顺序offset1应b/c、2应c、3/4应空；实际1/2仍全量、3/4仍有尾部。这五项错误现状观察的build/link/observe均RC0；其中cargo build不是新增测试。未直接观测raw点目录项，但当前迭代/过滤顺序与可见结果已足够确认逻辑offset错位。

三个新change分别处理对象生命周期、写入数字范围和目录逻辑计数，不把symlink、CoW、Environment或normal service实现混进最小修正。FAT重开模式的迁移风险明确交给已有C5 E2；未来若保留它作为正式provider，必须先交付equivalent exact open边界，不能只转发旧`InodeRef`。FAT枚举局部修正也不改变这个限制。

## Validation and preservation

32个真实test声明中，本轮执行27个唯一既有host tests：fs lib启用fatimg的18项、fat32_format的5项、EnvironmentPolicy的4项；三个命令RC0，原stdout/stderr完整保留。StartupData的5项声明未运行，不将其记入通过数。所有fs运行明确`--test-threads=1`，旧global/RefCell安全只在该约束下成立，不能代签多hart/线程安全。metadata环境和成功构建也不代签guest。

24项不可变源码/Cargo输入与基线一致；本轮新增Rust仅为两个审计observer，未改OS的Rust实现。首轮128948KiB专属Cargo缓存与1355240-byte binary、补充36776KiB缓存与1319704-byte binary均已删除并核验不存在；原log、argv/env关键项、首轮执行脚本、rlib SHA及observer源码仍保全。补充命令保存argv/UTC/RC及原source，没有额外执行脚本快照。首轮继承的完整进程环境仅留本地target，不进入Git归档；公开记录保留三个明确Rust/Cargo override。并行M1设计内容保留，C5 runtime与长期task状态不变。
