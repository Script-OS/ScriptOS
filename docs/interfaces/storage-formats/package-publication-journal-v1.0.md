# Package publication journal v1.0

> C4 tasks 4.4，临时§133。本文固定恢复记录的字节与关系，不授予caller或raw写权限。
> 发布线性点仍是[revision索引的首次CAS](../../../openspec/changes/poc-to-target-cutover/package-publication-design.md)。

## 一条链、一个未终结操作

M1 Package Store在自己的独占raw domain中串行处理Promote。一个固定journal Head Ref
指向最新256-byte immutable记录；每条记录保存前一条raw ID和连续journal sequence。
它与raw Ref sequence分开：原RefCAS把Ref sequence设为实际提交的anchor generation，
不是业务计数器。第一条为Prepare、journal sequence=1、previous=0；以后严格交替
Prepare、Terminal。新操作只有在上一条Terminal的Head CAS已经durable后才能开始。
每次先ObjectPut新记录，再对Head的exact旧ID/sequence做CAS。单独写出的记录不是日志事实。

Head固定键为BLAKE3(`ScriptOS Package Publication Journal Head v1\0`)；revision索引键为
BLAKE3(`ScriptOS Package Revision Ref v1\0` || 完整32-byte PackageRevision)。两个键域
都在Package Store自身raw domain中解释，不截断摘要、不把摘要作为运行ID。

M1保留完整链及所有相关raw claims，不另建operation索引、checkpoint或回收协议。恢复
先读取受认证Head，再核对逐条raw ID、长度、sequence、前驱关系和同操作字段；前驱只能
使sequence减一，不能以循环或缺失页结束扫描。RAM索引可以加速，缺失结论只能来自
完整链。扫描按有界读取推进；资源或deadline耗尽返回未完成，不能当作operation不存在。
空间不足拒绝接受新操作，不能先删除历史。全历史保留的空间代价随操作数增长，完整GC
仍另行设计；这不把raw层“最新一项Receipt”改成全历史。

若Prepare以后才遇到raw容量不足，且Terminal的ObjectPut或Head CAS尚未durable，操作
仍是未终结，不能在RAM里补一条终局来放行下一笔。已提交的revision索引仍有效。容量
观测不等于持久预留；本格式不保证磁盘耗尽时还能写终局，后续adapter须保留原Prepare
并报告未完成/资源不足，等待原存储容量条件改善。Prepare前孤立metadata同样占用容量。

## Operation与candidate

操作键是本store内的`(caller namespace, operation token)`。token是caller持久保存的
非零32-byte不透明重试名字，不是Raw Store operation id、运行句柄或权限。caller必须在
发送前保存它，Package Store对已接受的同键操作只允许同一candidate record ID、长度和
PackageRevision；字段变化拒绝，不能因最新raw Receipt被替换而重新接受。跨操作去重
仍按PackageRevision，token本身不改变包身份。

caller namespace有两种：User使用稳定WorkspaceId和UserId；BootServiceSet使用稳定
RootRoleId，workspace字段为零。三个名字都来自各自权威记录的关联，不是payload自报
整数。服务每次仍须先验证当前Receive origin、issuer、generation、workspace及本次
操作授权，再映射到持久namespace；BootGeneration、进程槽、WorkspaceGeneration和
PackageInstance不持久化成操作所有者。跨boot相同role只允许当前machine明确授权的
服务重新查询，不由磁盘role或token恢复权限。User namespace共享的是该workspace内
该User的操作历史；没有跨workspace枚举或只凭全局token查询的入口。

candidate采用[完整package record](package-record-v1.0.md)的exact raw ID和长度，同时
保存请求的完整PackageRevision供恢复定位；两者必须通过根记录全文重新核对。采用
exact record而非只用PackageRevision，是因为所选证明、policy快照和存储映射也必须
在同一操作中固定。重试沿用原记录；当前policy漂移不允许用同token改写候选，需要新
操作。传输chunk和易失Buffer不是候选字段。当前固定分片映射由原bytes确定，换传输
批次不产生新candidate。

先读取staging并验证完整候选，计算存储映射和完整record，然后持久化record本身；
record引用的子对象此时可以尚未durable，因为raw不递归解释引用。随后持久Prepare，
才接受操作并继续写子对象。Prepare前崩溃只留下孤立metadata，不存在已接受操作；
不能向caller报告accepted。Prepare后逐个核对/补齐所有对象和claim，重新检查当前
policy，通过后才能发布。没有原staging时，尚未发布的操作可终结为NotPublished；
重新上传使用新token。此结果不声称清除了孤立对象。

## 256-byte记录

所有整数LE，输入必须恰好256 bytes；未列出的保留区全零。

| offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 8 | `SOSPPJ01` |
| 8 | 2 | revision=1 |
| 10 | 2 | bytes=256 |
| 12 | 1 | phase：1 Prepare，2 Published，3 Existing，4 NotPublished |
| 13 | 1 | caller kind：1 User，2 BootServiceSet |
| 14 | 2 | reserved=0 |
| 16 | 8 | journal sequence，1..u64::MAX-1 |
| 24 | 32 | previous record raw ID；仅sequence=1时为零 |
| 56 | 32 | 非零原raw store ID |
| 88 | 8 | User的稳定WorkspaceId；BootServiceSet为零 |
| 96 | 8 | User的稳定UserId或BootServiceSet的RootRoleId，非零 |
| 104 | 32 | 非零operation token |
| 136 | 32 | 非零candidate record raw ID |
| 168 | 32 | 非零expected PackageRevision |
| 200 | 8 | candidate record byte length，受原record HEADER_BYTES..MAX_BYTES约束 |
| 208 | 32 | Prepare前观察的winner raw ID；当时索引缺席则全零 |
| 240 | 8 | Prepare前观察的winner Ref sequence；winner缺席时为零 |
| 248 | 8 | 终局publication Ref sequence；Prepare/NotPublished为零 |

奇数sequence必须Prepare，偶数必须Terminal。Prepare允许winner为零或非零；Published
和NotPublished要求原winner为零，Existing要求非零。winner ID与其sequence同时缺席
或同时非零，sequence禁止u64::MAX。Terminal复制Prepare，改变phase、journal sequence、
previous并写入publication sequence：Published取本次索引CAS的实际sequence；Existing
逐字复制原winner sequence；NotPublished为零。Prepare后禁止换caller/token/candidate/
revision/长度/原winner及其sequence。相邻记录的store ID一致，previous必须等于前一条
完整bytes的原raw ID。Published的publication sequence必须非零且不是u64::MAX。
零/最大sequence、错误phase、非canonical namespace及保留字节都拒绝。编码先做全部
输入和容量检查，失败不改变输出。

## 从当前Head恢复

Prepare必须在读到当前revision索引后、任何publication CAS前持久化。原索引不可变，
存在时sequence是该索引首次CAS的实际anchor generation，必须非零、非u64::MAX且
不超过当前受认证anchor。记录原winner解决两次exact相同候选的归属歧义：

| 当前Head的原winner | 当前受认证revision索引 | 历史结果/下一步 |
| --- | --- | --- |
| 零 | 缺席 | 未发布；补齐并重验后可首次CAS，或写NotPublished终局 |
| 零 | candidate record ID，canonical实际sequence | 本操作已经Published，核对闭包后写Published终局并保存该sequence |
| 非零 | exact原winner及其原sequence | Existing，核对winner及本候选关系后写Existing终局 |
| 任意 | 其余组合 | 完整性失败，不猜测、不覆盖索引 |

Prepare为缺席的操作在本独占串行writer下不可能被另一个Package操作抢先发布；如索引
出现另一record，不能掩盖为正常冲突。正常后到候选在Prepare前已观察winner，走Existing。
raw CAS Conflict仍须重新读索引验证，不凭Conflict状态构造winner。

该表同样检查最新Terminal是否与索引一致，包括publication sequence逐字相同，不能
把同ID被重新CAS得到的新sequence当作原publication。NotPublished只证明该操作结束时没有发布；
若它已是历史记录，后续操作可以发布同revision，因此不能用“现在索引存在”否定旧
NotPublished。当前Head恢复与历史查询是不同入口，禁止把任意旧记录冒充当前Head。

Published/Existing的历史结果必须绑定已验证索引、根记录和全部闭包，日志phase本身
不能补造发布事实。当前policy或caller权限撤销不回滚历史发布，也不能由历史成功恢复
当前ready/执行权限。NotPublished可用于取消或无法恢复staging；一旦索引已提交，取消
仍须记录Published。同root中raw效果未知继续fail-stop，不能写终局绕过；下代mount
及上述语义恢复完成后才从可信anchor checked加一取得新raw operation id。

codec、链关系与Head/索引关系检查只给字节一致性结果。实际journal来源、raw claims、
Native完整验证、持久写入和每个Write/Flush崩溃点仍须由原raw adapter和恢复corpus证明。

当前`shared::package_publication`实现codec、相邻关系与当前Head/索引组合检查；
`packaging::package_publication::inspect_operation`用caller给定的读取预算逐条核对整链，
对指定caller/token拒绝跨操作复用，完成以后才返回该操作最新metadata或缺席。它不
验证所有其他caller的token唯一性，新操作接受前必须查自己的exact key。返回的Phase
是历史字段，不能作为成功回复；`check_candidate_binding`另外核对完整根记录的原raw
ID、长度和重算PackageRevision，仍不替代Native和闭包检查。现有入口不持有current
Receive或raw domain authority，来源认证与实际写入留给下一步adapter。

临时§167增加`system-services::package_recovery`的owned恢复核心。它保留最多64条原始
记录，完整链及所有Prepare的caller/token唯一性核对成功后才允许查询；超出容量返回
未完成，不能截断为缺席，失败重载先撤销旧观察。Published/Existing逐条核对同revision
不可替换的原winner及publication sequence，历史NotPublished仍保留原终局。只有当前
Head执行reconcile，Prepare得到的观察结果不改变持久phase，也不授权terminal写入。

Ref sequence仍是原raw提交的anchor generation：记录中已保存的winner/publication
sequence必须早于当前Head CAS，journal ordinal不能超过Head的generation。若当前Head
为原winner缺席的Prepare，后来出现的candidate索引必须晚于该Head CAS。所有当前Ref
仍受本次可信anchor约束；这些大小关系不把业务ordinal当成raw operation取号器。
调用方独占Package domain，恢复期间不写入，逐次从原raw session认证Head、Ref和对象
claim并复制完整bytes。其它domain推进anchor不改变本domain的记录。空Head只表示没有
Promote历史，不否认离线catalog已发布的包；完整包/当前trust和真实IPC custody继续由
原验证与adapter完成，本核心不产生服务Ready或成功准入。

临时§134增加原raw计划的页级恢复corpus：真实Native候选通过原ObjectPut/RefCAS的
Receipt admission、路径下降与COW author生成Write/Flush序列，随后从每个中断点的
镜像重新完成全量mount。464个中断/未Flush写入落盘组合都再执行原RecoverOpen，核对
session、generation和恢复计数，并重查日志、索引及完整对象/claim。覆盖NotPublished
后新token重提、Published回复丢失、同record的Existing和持久Conflict回执重放。
旧NotPublished历史不因后来发布而改变；同ID被重新CAS得到不同sequence仍拒绝。

这是host块持久化模型：Flush以前的已提交Write前缀可丢失或落盘，Flush以后保留；
每次Write使用完整4KiB页。它没有运行target Endpoint、实际设备、用户授权或任意sector
撕裂/写入重排测试，不能据此宣布C4 root已就绪。模型不提前promote内存owner：生成
提案后丢弃owner，恢复事实只从实际生成的镜像bytes和原公共verifier重建。

临时§135将恢复corpus扩展到606组合：后到record使用不同合法构建证明，但同一完整
PackageRevision仍得到Existing，原winner ID/sequence不变；失败CAS绑定后到record的
exact desired，并重放原Conflict receipt。当前Head的candidate从磁盘记录读取，winner
从实际revision索引另读，不能把后到candidate当成原winner。roster增补仍可重验原证明；
撤销key或epoch变化后当前检查失败，RecoverOpen后的旧Published/Existing历史仍保留。
4.4设计门已按原要求核对完成；实际服务授权、未知效果停机和容量不足接线仍待C4实施。

临时§168增加`system-services::package_raw`的Native读取路径。它从原DescribeSession、
ReadRef和ReadObjectRange逐次恢复上述原bytes，复用Identity已有的Snapshot/Start和terminal
收尾；只有成功TakeResult及必要Close以后才复制MM owner窗口，任何失败撤销旧观察。
超时只回收同一invocation，不能消费迟到成功继续恢复。当前入口要求调用方先建立真实
Package initial handles、MM Ordinary独占窗口和raw domain授权；该Entry/profile尚待接线，
不由此读取函数或scripted executor产生权限、完整包准入或Ready。
