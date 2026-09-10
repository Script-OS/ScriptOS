# C4 Package Store：发布事实与恢复边界

> 2026-09-09，按用户授权采用推荐方案，临时评审§130。属于tasks 4.4的设计前置。
> 本文固定发布语义及底层约束；journal格式、原raw页级恢复及覆盖审计已完成，临时§135关闭4.4设计门。
> Package Store的职责由[包对象正文](../../../docs/architecture/storage/immutable-package-store.md)定义，
> raw操作唯一协议见[persistent raw store](../../../docs/architecture/storage/persistent-raw-store.md)。

## 三个提交不能混在一起

一个原始ELF已经写入raw store，只能说明bytes存在。Package Store还要核对完整manifest、
所有原始对象、Native语义和当前provenance policy，才能发布对应PackageRevision。
即使PackageRevision已发布，assembler仍须选择并提交自己workspace的AssemblyRevision。
包存储成功不代替后两个提交。

| 持久事实 | 唯一owner及线性点 | 该事实证明什么 |
| --- | --- | --- |
| raw对象及domain claim | raw-store原ObjectPut的durable anchor | exact raw ObjectId/长度及本domain持有关系 |
| PackageRevision发布 | Package Store独占domain中，revision索引Ref首次由缺席CAS到完整发布记录的durable anchor | 完整包及存储映射成为可查询的已发布版本 |
| workspace AssemblyHead | 该workspace的assembler，按自己的expected Head/CAS事务提交 | 当前workspace选择的装配版本 |

Package Store只使用原raw-store的`BeginObjectPut`、`WriteObjectChunk`、`CommitObjectPut`、
`AbortObjectPut`流程，以及
ReadObjectRange、ReadRef、CompareExchangeRef等契约；下文ObjectPut指完整对象提交。
不增加raw层Package操作、跨domain事务、独立签名权威或第二条flush路径。
revision索引由完整PackageRevision派生稳定键；定量编码须域分离，不能截断摘要成运行ID。
该Ref保留在Package Store自己的domain，不向普通caller开放raw索引读写权。

## First-published-wins针对完整revision

发布索引按exact PackageRevision定位，不按logical PackageId或版本字符串覆盖。
相同logical PackageId/version而完整manifest不同，得到不同PackageRevision；是否允许
选择这些候选由当前policy和assembler决定，不能在存储层静默选一个“最新版本”。

首次提交使用raw Ref的缺席条件：expected ObjectId全零、expected sequence为零。
desired是已经durable的完整发布记录raw ObjectId。发布记录至少要绑定完整canonical
manifest的存储位置、每个原始对象的完整存储映射，以及本次准入实际检查的provenance
证据和policy身份；不能只保存一个caller自报PackageRevision。

临时§132将其固定为[package record v1](../../../docs/interfaces/storage-formats/package-record-v1.0.md)：
根记录直接内联完整manifest、全部对象映射和原policy preimage分量，并保存所选证明
集合的映射。最大156,000 bytes可放进一个raw对象，revision索引指向这个exact raw ID。
提交前后沿用同一格式；不另造published wrapper或从磁盘policy快照构造信任。

发布前逐个核对记录指向的内容和domain持有关系，原始对象、manifest、证据及记录自身
全部durable以后，才允许CAS索引。M1串行writer在这段流程保留这些claim，不允许清理
未终结操作仍需的对象。索引成功后仍保留已发布闭包的claim；完整GC/ref回收另行开窗。
raw-store不会解析发布记录里的子对象引用，不能把一条指向记录的Ref当作整包递归pin。

同revision的后到候选不能替换索引。先读取winner并核对完整包和存储映射，再对已认证
caller返回existing结果；同revision下发现不同manifest或原始内容是损坏/身份冲突，
不能用first-published-wins掩盖。不同存储位置或不同合法provenance可以支持同一个包，
它们不会形成新PackageRevision，也不授权后到者改写winner的发布历史。

发布时的provenance记录是历史证据。恢复或后续准入仍核对当前trust policy；旧签名不再
受信时，可以保留“曾发布”的事实，但不能据此返回当前可执行准入成功。追加信任证据的
更新机制另行定义，不能在本切片增加可变attestation注册表或借boot signing key授权普通包。

## 包对象与raw对象分开

manifest中的ObjectHash是`ScriptOS Package Object v1`域的完整原始bytes摘要，raw-store
ObjectId是另一种存储身份。两者不能直接赋值互换。当前manifest最大130,768 bytes，
可以放入单个raw对象；原始ELF/资源的长度没有因此被限制为一个raw对象。

raw-store现有单对象上限为256 KiB，单次传输上限64 KiB。包存储映射必须能把一个原始
对象表示为有序raw对象片段，核对完整覆盖、每片长度、总长及拼接后的原始ObjectHash。
分片位置、raw ObjectId与传输chunk边界都不进入PackageRevision，也不能把ELF每片分别
当成可加载对象。空Content/Metadata仍按manifest原语义处理。

临时§131已固定[package object storage v1](../../../docs/interfaces/storage-formats/package-object-storage-v1.0.md)：
96-byte根描述绑定原始总长/ObjectHash及索引首raw ID；4KiB页按序存126个256KiB片段ID，
末片只保存实际余长。shared codec及最多64KiB一读的完整流式校验已实现，支持跨索引页
和重复片段，错误使本次校验失效。它不按声明总长分配内存，不追加manifest长度上限。
发布记录同样受单raw对象限制：所有对象映射最多24,576 bytes，现已内联根记录；较大的
provenance正文使用同一分片映射。完整核验与claim保留覆盖所有子对象，原始内容不因
根记录已durable而自动被递归pin。证明集合摘要只固定所选完整bytes，不进入PackageRevision。

## 原raw回执不能代替发布journal

Package Store拥有独占、串行的raw domain。每笔raw mutation从最近可信session或durable
terminal reply中的anchor generation checked加一取号；不能从PackageRevision、上层
operation或步骤序号hash出child id，不能预留一段号码。

raw层每domain只保存最新terminal receipt。一次逻辑Promote包含多次ObjectPut与发布RefCAS；
每个raw mutation独立提交一个durable generation，各自完成两次Flush，不是跨步骤原子事务。
所以较早步骤的receipt会自然被后续步骤替换。上层operation/candidate identity和恢复
位置必须由Package Store自己的canonical journal表达，不能承诺重放任意旧raw operation。
同上层operation的candidate字段变化必须拒绝；staging Buffer/handle、传输chunk边界及
新boot的易失句柄不能作为跨代candidate identity。其authenticated caller域、retention和
terminal查询格式与journal一并固定，不能先实现一个裸operation整数表。

临时§133固定[publication journal v1](../../../docs/interfaces/storage-formats/package-publication-journal-v1.0.md)：
单个已知Head Ref指向256-byte不可变链，Prepare/Terminal交替，M1同时只接受一个未终结
Promote。caller从当前授权关联到稳定User/workspace或BootServiceSet role namespace，
发送前持久保存32-byte重试token；token和磁盘namespace均不提供权限。Prepare固定
完整candidate record raw ID/长度/revision及当时已有winner或缺席，避免相同candidate
在reply-loss后无法区分本次Published和此前Existing。新操作前查完整历史，预算耗尽
不能当缺席；M1保留全部历史/claims，空间不足拒绝新操作，不另建operation索引或GC。
先持久根metadata再Prepare，子对象可以随后补齐，但完整闭包durable/claim/当前验证
仍是publication CAS的前置。原staging不可恢复且索引缺席时可终结NotPublished；已提交
索引不能因取消回滚。同一套字节/链关系与索引检查已接入原raw计划和完整mount的host恢复corpus；target adapter仍待实施。

同root incarnation的raw效果未知仍按原契约fail-stop，禁止换号继续写。下代mount成功后，
先核对上层journal、已发布索引及其闭包，再从新session取号。旧raw id缺失或Stale不能证明
旧操作没发生；RAM进度、旧Buffer和写出日志都不能成为恢复事实。

## 持久点的恢复裁决

下表是journal/恢复corpus覆盖的语义结果；target服务恢复接线仍待实施。
其中“已提交”均指原raw-store的完整durable anchor，不指某个Write或第一次Flush成功。

| 崩溃位置/可验证事实 | 恢复要求 |
| --- | --- |
| 仅Begin/Chunk，尚无durable对象 | 易失进度不算安装；从持久candidate来源恢复或要求重交原内容 |
| 部分或全部原始对象durable，revision索引仍缺席 | 仍未发布；根据journal核对/复用已存在对象，禁止返回ready |
| 完整发布记录durable，revision索引仍缺席 | 仍未发布；重新验证当前policy及闭包后才可尝试原revision的缺席CAS |
| revision索引CAS成功，Package回复尚未送达 | 包已经发布；恢复原operation的terminal结果，不撤索引、不重复提升 |
| CAS Conflict，索引已有同revision winner | 核对winner后形成existing结果；不能把冲突一律当损坏或覆盖winner |
| journal显示成功，但索引/闭包缺失或不符 | 恢复失败；不能由journal补造发布事实或静默重新选择对象 |
| anchor已恢复，但原raw terminal receipt被后续步骤替换 | 依据journal与对象/索引恢复；不能猜旧raw receipt内容 |
| bytes仍完整，当前trust policy已撤销原证据 | 保留历史发布事实；当前准入失败，不以旧成功结果恢复执行权 |

最终Package terminal记录必须能区分原operation结果与本次查询的当前授权结果。响应丢失
不能触发撤销已经成功的publication；caller取消也不能回滚它。尚未发布候选的取消和
claim清理由同一journal收尾，不能删除别的操作或已发布版本持有的对象。

## 与Assembly证据的接缝

Package Store的ready reference供assembler验证所选exact包可用，不能证明外部provider
的Assembly已经获授权发布，更不能证明聚合输入覆盖全部参与client。后者沿
[Assembly设计](assembly-identity-design.md)的每workspace Head和完整联合输入闭合。
内容摘要、已发布包、当前信任、WorkspaceAdmission和LaunchAuthority继续分别核验。

## 4.4设计门验收与后续实施

临时§135按tasks 4.4原要求核对；完成的是发布格式、语义及原raw计划恢复corpus，
不是Package Store运行服务。每个正反结果仍沿原验证路径，不建立第二个持久协议。

| 4.4要求 | 已核对证据 |
| --- | --- |
| exact operation/candidate identity、journal/receipt格式 | [journal v1](../../../docs/interfaces/storage-formats/package-publication-journal-v1.0.md)固定caller/token、完整record及交替终局；`package_publication.rs` corpus核对完整链、复用、字段漂移与查询预算。终局历史保存在同一journal记录，不另建持久receipt格式。 |
| durable object与revision publication线性点 | [完整记录](../../../docs/interfaces/storage-formats/package-record-v1.0.md)与[分片映射](../../../docs/interfaces/storage-formats/package-object-storage-v1.0.md)闭合原始内容；原ObjectPut、Head CAS和revision首次缺席CAS各自经过write-set/transaction、Flush、anchor、Flush。 |
| raw取号、冲突、未知效果 | 原`fresh_mutation_operation_id_is_generation_bounded_and_domain_local`与`mutation_admission_is_fresh_replay_or_stale_from_current_receipt`测试覆盖边界。测试adapter每次从实际anchor checked加一；不同合法record的缺席CAS产生原Conflict receipt且精确重放。原[raw契约](../../../docs/architecture/storage/persistent-raw-store.md)与生产`write_runtime_page`/`flush_runtime_block`规定效果未知为Fatal，不产生伪terminal。 |
| reply loss与下代恢复、每个声明持久点 | `package_publication_durable.rs`的606个完整页Write/Flush前缀都完整mount，再执行原RecoverOpen并重查。覆盖metadata/部分内容未发布、NotPublished后重提、索引提交丢回复、两类Existing、终局丢回复、latest raw receipt替换及历史保留；坏payload/索引sequence漂移拒绝。 |
| first-published-wins及当前trust | 两份不同合法构建证明生成不同record但同revision；当前Head绑定后到candidate，索引及完整读取仍指向原winner。roster增补且原证明仍可信通过当前检查；撤销或epoch变化使当前检查失败，历史Published/Existing与索引保持。 |

已发布记录读取使用`check_native_record_current`；新候选仍用`check_native_candidate`
严格绑定当前policy快照。两入口复用完整Native、全部证明与存储映射检查，不能用后来
候选的合法证明为原winner补签。整个corpus只在host模拟完整4KiB页前缀及Flush边界，
没有运行target Endpoint、实际设备、用户/BootRoot授权或任意sector撕裂/写入重排。

临时§166将这两个入口及其原ELF/dynamic/load/profile依赖整体迁入`package-native-core`，
host与Native共用no_std+alloc实现。storage回调填充调用方的64KiB可复用scratch并返回原
total/copy长度，不能返回跨下一次IPC复用的窗口借用。完整对象与证明仍需immutable输入，
独立current policy仍由machine交付；该库不持有raw claim、allocator或发布authority。
真实Package服务的heap/资源、Endpoint、journal恢复与catalog消费继续5.3/5.6。

后续C4 Package adapter实施必须接入当前Receive授权与独占domain，按原操作序列执行
实际Endpoint I/O，并验证未知结果后同incarnation停止、下代先恢复journal再从新session
取号。容量不足且Terminal ObjectPut/Head CAS未durable时仍保留Prepare，不能靠RAM
终局放行下一笔；实际资源耗尽和设备故障注入也在该实施窗口验收。这里引用原raw规则，
不凭空增加一个host假服务状态机来代签target行为。

4.4关闭不放行C4运行窗口：4.2的完整装配/身份链与4.5联合门仍开放。Package Store root、
exact十一根投影、当前admission和D130首个只读借用消费者仍受原开窗条件约束。
全历史压缩/GC单独设计，C3七根基线与已定内核栈不变。
