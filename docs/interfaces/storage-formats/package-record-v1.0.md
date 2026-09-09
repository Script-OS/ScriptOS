# Package record v1.0

> 2026-09-09，C4 tasks 4.4，临时§132。唯一codec为`shared::package_record`。
> 同一份immutable record在索引提交前是候选，提交后是索引指向的包记录，不增加第二种
> published格式。字节解析不证明它已发布；发布点仍见[Package Store设计](../../../openspec/changes/poc-to-target-cutover/package-publication-design.md)。

## 完整根记录

根记录包含canonical manifest全文、按manifest Objects顺序排列的全部存储映射、当次
provenance policy的完整preimage分量，以及所选证明集合的存储映射。manifest最多
130,768 bytes，Objects最多256项，policy最多528 bytes；根记录最大156,000 bytes，
可直接存为一个原raw对象。revision索引的desired ObjectId就是这份完整根记录的raw ID。
不存在独立可覆盖的manifest指针或在发布后补齐对象表的阶段。

Header为32 bytes，整数LE，body顺序固定，无padding/tail：manifest、Objects映射表、
policy分量、证明集合的一个96-byte映射。

| offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 8 | `SOSPKR01` |
| 8 | 2 | revision=1 |
| 10 | 2 | header bytes=32 |
| 12 | 4 | canonical manifest byte length |
| 16 | 2 | object mapping count，必须等于manifest Objects数量 |
| 18 | 2 | policy分量byte length，80–528，等于16+64×N，N为1–8 |
| 20 | 4 | 所选attestation数量，1–u32::MAX |
| 24 | 8 | 完整record byte length，必须与输入和所有分量长度之和相等 |

没有额外PackageRevision字段：它从完整manifest按原公式重算，并与lookup或candidate
请求中的expected revision核对。raw根记录ID另用原raw payload域计算，不能拿manifest
revision充当raw地址。同一包可有不同的合法证明集合/发布记录而保持PackageRevision相同。

每个Objects映射使用[package object storage v1](package-object-storage-v1.0.md)的完整
96-byte RootDescriptor。映射总长及Package ObjectHash必须分别等于对应manifest Object，
不可漏项、补项、按path重新排序或只保留可执行对象。相同原始bytes的不同path仍各有
自己的对应行，可以引用同一immutable raw片段。

## Policy快照不提供信任

policy bytes完整复制当次`ProvenanceTrustPolicy::write_preimage_component`输出，格式仍由
machine generation唯一解释，record codec只检查分量长度。读取记录不能从这些bytes
构造新trust policy或选择验签公钥。检查候选时，从当前machine manifest取得已检查的
policy，重新编码并与记录逐字比较，再用该policy验证证明。

这是一份历史快照：当前epoch/roster不同会使当前候选检查失败，但不因此删除旧发布
记录或否定曾经提交的事实。读取已发布记录时，`check_native_record_current`不要求快照
等于当前policy，仍用独立machine policy对记录中的全部证明重新验签，并执行同一套
Native/profile和全部存储映射核对。roster增加且原key/epoch仍可信可以通过；撤销原key
或改变epoch仍失败。它不能从旧快照恢复信任，也不能拿另一份合法证明替换已存集合。
原发布结果查询与当前准入仍由上层协议分别表达；本格式
不把旧签名、PackageRevision或policy快照当成执行capability。

## 所选证明集合

证明集合的原始bytes是N份完整512-byte BuildProvenanceAttestation直接串接，没有额外
header或第二份count。按每份完整512-byte原bytes的字典序严格递增，拒绝重复和重排。
同一key可以有多个不同build history，不把trusted key数量误当成attestation数量上限。
这是当次候选选择的有限证据集合，不承诺归档该PackageRevision的所有历史证明。

根记录末尾的RootDescriptor必须声明总长`N × 512`；完整集合按已有Package ObjectHash
域计算byte-sequence摘要，再用已有256KiB分片/4KiB索引承载。这里复用相同字节存储映射，
不会把证明集合加入包的manifest Objects或改变PackageRevision。即使集合超过单raw对象，
根记录也不增长；字段宽度只限制可表达数量，实际接收仍需caller/服务资源预算。

完整候选检查要求每份证明都通过原strict parser及当前policy对同一重算PackageRevision
的验签；不能遇到一份合法证明就跳过其余bytes。原证明payload里的构建事实仍是已签名
声明，其真实性不由存储或Ed25519校验自动证明。

## Host联合检查与存储边界

`packaging::package_record::check_native_candidate`接受解析后的记录、独立expected revision、
同一候选的完整原始对象slice、原证明slice集合、当前machine policy及有界raw读取回调。
先检查revision/当前policy/对象与证明数量，复用现有Native full-self/profile检查和原
provenance verifier；然后逐个用ObjectVerifier核对所有对象映射及证明集合映射。
原始slice和存储读取共同匹配同一套完整长度/hash，不能用一份输入验签后换另一份装载。

回调只提供原ReadObjectRange的完整raw对象长度和本次bytes；ObjectVerifier继续核对
exact raw ID、offset/长度、每页覆盖与完整摘要。回调失败终止整次检查，没有自动I/O、
空数据补齐或部分成功返回。host helper返回unit一致性结果，不铸造PublishedPackage、
claim或运行ID；原始slice的大小和生命周期仍由调用方持有。

这个接口不证明根记录本身来自revision索引、raw claim或durable anchor。发布adapter
必须从受认证的索引取得根raw ID，核对原raw返回的完整根bytes/长度/ID，再消费此检查；
本地encode/parse或构造一个非零expected值不能跳过这一入口。raw不解析子引用，所以
原始对象和证明集合的所有索引/片段claim必须由Package Store保留至相应清理闭包。

## 验收与未完成项

验证固定header/全文golden、count/长度/类型/尾随/映射错配、编码失败零写入；真实
full/stripped Native候选消费其manifest Objects与signed provenance。反例覆盖缺失对象、
坏profile、不同包证明、签名篡改、当前epoch/roster漂移、证明重复/重排、原始slice或raw
映射被替换、缺失存储页及超过256KiB的证明集合。

临时§135已完成4.4的格式/语义与host页级恢复设计门。不同合法provenance的同revision
候选保留原winner；roster增补、撤销和epoch变化分别验证当前检查与历史结果。原raw计划
606个Write/Flush前缀逐个执行RecoverOpen并重查，不代表target服务已经接入。本格式
不启动Package Store root，不改变C3运行基线。
