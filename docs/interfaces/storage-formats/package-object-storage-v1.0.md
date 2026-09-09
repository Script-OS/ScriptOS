# Package object storage v1.0

> 2026-09-09，C4 tasks 4.4，临时§131。唯一wire实现为
> `crates/shared/src/package_object_storage.rs`，属于无权威存储映射codec。
> 发布语义见[Package Store设计](../../../openspec/changes/poc-to-target-cutover/package-publication-design.md)。
> 该格式不证明raw domain claim、持久化、包发布、provenance或当前执行准入。

## 原始对象分片

一个原始对象按原始字节偏移切成连续256 KiB片段，最后一片取实际余长，没有零填充。
空对象没有片段。片段数量为`ceil(byte_length / 262144)`，长度是u64，不因主机usize
或单raw对象上限另加包格式限制。所有除法、取整和偏移计算必须避免溢出。

每片独立存入原raw-store ObjectPut。raw ObjectId使用原域：
`BLAKE3("ScriptOS RawStore Object v1\0" || exact fragment bytes)`，没有长度前缀。
完整包ObjectHash仍是
`BLAKE3("ScriptOS Package Object v1\0" || u64LE(byte_length) || original bytes)`。
两者不能互换；相同片段可复用raw ObjectId，但必须保留每次出现的顺序和长度。

[Package record v1](package-record-v1.0.md)也用此映射保存所选provenance集合的完整bytes。
辅助集合不因此成为manifest Objects行，不改变PackageRevision；其角色和成员顺序由
引用它的record格式定义，这里的长度/hash/分片规则保持相同。

## 根描述：96 bytes

整数LE；无tail。该描述可以作为发布记录的字段或独立raw对象，其raw存储位置不影响
manifest或PackageRevision。除下表字段外均为零。

| offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 8 | `SOSPOBJ1` |
| 8 | 2 | revision=1 |
| 10 | 2 | bytes=96 |
| 12 | 4 | reserved=0 |
| 16 | 8 | 完整原始byte_length |
| 24 | 32 | 非零Package ObjectHash |
| 56 | 32 | 第一张索引页的raw ObjectId；仅空对象为零 |
| 88 | 8 | reserved=0 |

根描述parse只检查结构，不证明ObjectHash或索引内容。校验入口另收expected原始长度/
ObjectHash，与manifest的同一Object声明逐项匹配；不能先从根描述回填expected值。
空对象也必须重算原始ObjectHash，不能把任意非零摘要视为空对象成功。

## 索引页：4096 bytes

每页固定64-byte header和126个32-byte片段raw ObjectId槽。选择4 KiB以匹配既有raw页和
有界读取；每页覆盖最多31.5 MiB原始内容。它是普通raw对象payload，不是raw B+tree页，
不直接写盘页header、offset或页digest。

| offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 8 | `SOSPIDX1` |
| 8 | 2 | revision=1 |
| 10 | 2 | header bytes=64 |
| 12 | 4 | 本页片段数，1–126 |
| 16 | 8 | 本页第一片的全对象ordinal，0起，必须是126的倍数 |
| 24 | 32 | 下一索引页raw ObjectId；末页为零 |
| 56 | 8 | reserved=0 |
| 64 | 4032 | 有序片段raw ObjectId；有效槽非零，未用槽全零 |

索引ordinal和有效片段范围不得超过u64长度能表示的最大片段数量。非末页必须满126项；
末页可以恰满。没有空页、跳页、重复页或自环的特殊解释；不另存冗余total length/count。
校验器从根描述的总长派生每页expected ordinal/count及是否应有next，逐页严格核对。
因此只满足单页结构不能证明完整覆盖；next指向旧页时会在下一次ordinal核对失败，
不能依赖递归解析或维护无限visited集合处理环。

## 有界顺序校验

`ObjectVerifier`只保留一页片段ID及两份增量hash状态。`next_read`给出exact raw ObjectId、
对象内offset、本次长度和expected完整raw对象长度：索引固定4096 bytes，内容每次最多
64 KiB。consumer先按原request解码typed raw reply；`accept_read`核对其中的完整对象长度
及该次exact bytes长度，先核对索引raw ObjectId/结构/覆盖，再顺序吸收内容片段；每片读完核对
raw ObjectId。最后`finish`消费校验器，要求全部片段完成且完整ObjectHash等于expected。

每次调用有界，无按声明总长分配、递归、自动I/O或按缺失页继续扫描。格式支持大对象
不表示调用者已获得对应容量或无限CPU预算；I/O、deadline、配额、claim和调度由consumer
负责，读取失败不能用零字节补齐。任何输入错误使本校验器失效，不能换一份输入续接。

接受部分bytes不表示它们已经验证；finish成功前不能发布、执行或对外返回已验证内容。
finish只证明这一遍提供的原始bytes与映射相符，不铸造存储/发布权限，不为随后变化的
可写缓冲区背书；后续读取仍须来自相同immutable raw对象或重新核验。

编码器先校验全部字段，错误不改输出；零padding由编码器生成，parser拒绝非canonical
padding、未知revision、截断与尾随。expected来源错配、页/片hash错误、缺页、错误顺序/
count/next、额外输入和提前finish必须失败。

## 验收与后续

本切片用独立布局/hash golden、逐截断和字段变异、零长度/边界片段/跨索引页、u64极限
首步有界请求，以及真实full/stripped Native ELF验证格式。它不闭合整个包的发布记录、
operation journal或持久恢复；这些继续由tasks 4.4完成。此链式索引先满足顺序完整核验，
随机访问优化与完整GC不在本格式中增加新树或缓存权威。
