# Ordinary package manifest v2.0

> 2026-09-09，按用户授权采用推荐方案。语义归属为Package Store §2.12与Native §2.18。
> 唯一wire实现：`crates/shared/src/package_manifest.rs`。
> 本规范固定完整外层、自身身份及结构引用；Native/WASM/ABI/state的深层语义验证仍须对应
> validator，不能从manifest合法推导promote成功。C3 root v2独立，未作兼容分支。

## 布局与自身身份

所有整数LE，固定表顺序，没有offset、TLV或扩展tail：header、Objects、Executables、Entries、
Exports、ProvidedInterfaces、States、ContentAliases、canonical ContentRequirements、canonical
ServiceRequirements。最后两表使用各自现有v1 codec，连完整header纳入本manifest。

| header offset | bytes | 值 |
| --- | --- | --- |
| 0 | 8 | ASCII `SOSPKG02` |
| 8 | 2 | schema=2 |
| 10 | 2 | header bytes=128 |
| 12 | 4 | total bytes，必须与完整布局及输入全长相等 |
| 16 | 32 | 非零logical PackageId |
| 48 | 12 | PackageVersion major/minor/patch，三个u32 |
| 60 | 4 | reserved=0 |
| 64 | 14 | 七表count，各u16，顺序同上述Objects到ContentAliases |
| 78 | 2 | reserved=0 |
| 80 | 4 | ContentRequirements完整byte length |
| 84 | 4 | ServiceRequirements完整byte length |
| 88 | 40 | reserved=0 |

七表record bytes依次304、208、128、136、64、16、72；count上界依次256、64、64、64、64、2、64。
Objects至少一项，其余可空。末两表即使没有requirements也各有24-byte header。最大总长130,768。
包内表索引从0起，mask的bit i表示对应表第i项；超出实际count的bit拒绝，不从digest截断索引。

```text
ObjectHash = BLAKE3("ScriptOS Package Object v1\0" || u64LE(raw byte length) || raw bytes)
PackageRevision = BLAKE3("ScriptOS Ordinary PackageRevision v2\0"
                        || u64LE(manifest byte length) || canonical complete manifest bytes)
```

ObjectHash不是raw-store内部分页/索引ObjectId。原始内容必须逐个重算，原始ELF/WASM不被派生
image/cache替代。PackageId、version、路径/分类和全部声明都影响自身revision；provenance、
机器generation、selected provider、runtime instance/handles、部署资源与VA不在任何表中。

## Objects：304 bytes

| offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 2 | path byte length，1–256 |
| 2 | 2 | ObjectKind |
| 4 | 4 | reserved=0 |
| 8 | 8 | raw byte length |
| 16 | 32 | 非零ObjectHash |
| 48 | 256 | path bytes后全零 |

ObjectKind：1=Content、2=Metadata、3=NativeElf、4=WasmComponent、5=WasmCore、6=InterfaceContract、
7=AbiContract、8=StateSchema、9=Symlink。它描述一个原始对象的内容类别，不是包类型。运行/入口/导出特征
由后续表组合，不能因kind或普通read权限授予RX。只有Content/Metadata允许零长度。

path为包内相对UTF8路径，按原bytes严格递增；禁止绝对路径、尾斜线、空分量、`.`/`..`分量、
反斜线、NUL/ASCII控制符/DEL；不做Unicode、大小写或宿主路径normalize。文件与目录前缀冲突
（同时有`a`和`a/b`）拒绝。其他生态布局保留；同bytes可位于多个path，但每path唯一。

Symlink原始对象就是完整TargetText，长度由Object.byte_length编码，不加header或NUL结尾。
按D108和临时§94固定为1–4096 UTF-8 bytes，拒绝NUL和非法编码；外层parser/encoder先拒绝
零长度或超上限声明，check_objects核对实际长度/hash后检查全部link正文，包括未导出的link。
`symlink_target`提供同一无分配文本检查。link自身path仍遵守上述包内路径规则；TargetText
可以相对或绝对，可以含`.`/`..`、重复或尾斜线，不做路径/Unicode normalize，不预查目标。
自环、互环和dangling目标作为包内容合法，实际follow由VFS的ResolutionRoot与预算约束。

TargetText中看似环境变量、`~`、命令替换、URI或magic-link的字符串仍是字面路径文本，
不引入这些语法的解释器。包内容检查不补dependency、不pin目标revision，也不借链接扩大
export对象集。Resource export可以显式包含Symlink，namespace须保留其entry类型；不能
把TargetText作为普通文件内容投影或在装配时复制其目标。Executable/RuntimeCode variant
必须仍引用对应执行对象，不能经link取代；`/bin`继续只接受Action声明。

不可变link的身份与生命周期由exact PackageRevision和entry path限定，不新增可变
LinkGeneration或owner记录；包归属/计费沿既有包对象，正文仍只存TargetText。可变backend
的SymlinkEntry metadata、实际VFS解析和累计展开预算在VFS门实现，不由此格式代签。

## Executables：208 bytes

| offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 4 | self object index，严格递增且唯一 |
| 4 | 1 | format：1 NativeElf、2 WasmComponent、3 WasmCore |
| 5 | 1 | role bits：bit0 Entry、bit1 RuntimeCode；至少一位，其余0 |
| 6 | 2 | reserved=0 |
| 8 | 32 | 非零TargetSemanticProfileId |
| 40 | 8 | required feature bits；由target validator解释，结构parser不宣称ISA可用 |
| 48 | 16 | NativeAbiId；Native非零，WASM全零 |
| 64 | 4 | KernelABIRevision；Native=6，WASM=0 |
| 68 | 2 | TrapAbiClass；Native=1，WASM=0 |
| 70 | 2 | StartupAbiRevision=1 |
| 72 | 16 | EntryContractId；Entry role存在时非零，否则全零 |
| 88 | 32 | 非零loader/runtime semantic profile requirement |
| 120 | 32 | 非零ABI requirement digest（Native调用/布局或WIT等对应契约） |
| 152 | 32 | 非零derived-artifact policy semantic id |
| 184 | 8 | content requirement ordinal mask；每bit只能引用RuntimeCode项 |
| 192 | 8 | service requirement ordinal mask |
| 200 | 8 | reserved=0 |

format必须与Objects kind一致，所有Native/WASM Objects恰有一条Executable。profile是声明的
语义约束，不是当前selected runtime provider。进程内runtime引用现有RuntimeCode slot，进程外
runtime/service引用现有InterfaceId requirement；可以同时存在，不新增runtime provider注册表。
系统内建loader只需profile要求，不能仅因叫loader就捏造进程外ServiceRequirement。

两个mask的bit都是canonical requirement表的record ordinal，不是slot值或InterfaceId的数值；
例如唯一content record的slot=9时仍用bit0。Native imports mask还须与真实ELF note/动态依赖逐一核对；本parser只检查引用和种类。未知target/
ABI/loader/derived profile及未支持WASM不能promote，不能降级为Resource后又允许执行。

## Entries：128 bytes

name byte length u16@0、reserved0 u16@2、EntryContract object index u32@4、
Executable variant mask u64@8、EntryContractId[16]@16、
optional ReadyContractDigest[32]@32（全零=无声明）、name[64]@64（尾部全零）。

mask非空且引用Entry role；全部候选的EntryContract与本组相等。每个Entry role必须被至少一个
Entry引用；同object可用不同entry name公开同一启动契约。按name bytes严格排序。Ready声明
不含StartAfter/timeout或bootstrap authority；无声明不自动获得任意service启动时序保证。

每个Entry的contract_object必须指向同self的Metadata，声明长度在64..6272内，完整内容
再由[EntryContract v1](../../../openspec/changes/poc-to-target-cutover/entry-contract-design.md)解析，
核对描述ID与Entry相等。相同ID的各Entry引用对象须有相同ObjectHash/byte length；允许不同
路径保存相同描述，拒绝同名契约的冲突内容。所有variant仍须匹配同一ID，不能只用16-byte
名字掩盖完整描述的差异。跨包同ID冲突及真实初始授权继续由Assembly联合检查。

check_objects在原有逐对象读取中检查被明确引用的Metadata，不再次调用内容callback，也
不扫描其它Metadata的magic。未引用元数据保持普通内容身份；格式通过不证明ProcessSelf、
Namespace或服务CAP已实际授予。schema v1不再接受，旧包须由生产者重新生成manifest及
对应provenance；没有自动迁移或隐式契约。

所有64-byte name/alias为1–64-byte UTF8单个路径分量，沿用path分量禁则；名字不等于Action alias。
variant的目标兼容性与唯一选型仍由assembler完成，并锁入Assembly；启动失败无隐式fallback。

## Exports：136 bytes

name length u16@0、kind u8@2（RuntimeCode1/Resource2）、reserved0@3..8、Object mask[4×u64]@8、
非零AbiContract digest[32]@40、name[64]@72（尾部零）。按name bytes严格递增，mask非空。

Resource导出任意显式self对象子集，保留原包内相对路径，不自动导出其余兄弟或传递依赖；
读取Native bytes仍不授权执行。RuntimeCode成员必须有对应Executable RuntimeCode role，允许
按target选择候选；实际选择不得歧义。每个RuntimeCode role须由至少一个RuntimeCode export引用。
AbiContract由[content-abi-contract v1.0](content-abi-contract-v1.0.md)核对。每个export和content
requirement的digest都必须有self AbiContract对象，完整摘要与kind必须相符；非零检查不证明ABI兼容。

## ProvidedInterfaces：64 bytes

InterfaceId word0/word1 u64@0/8，revision u32@16、InterfaceContract object index u32@20、
Entry index u32@24、reserved0 u32@28、非零whole interface contract digest[32]@32。
按InterfaceId数值pair严格递增，ID/revision非零，object kind必须InterfaceContract。

对原始self object重算ObjectHash后，再用interface-contract v1 codec核对其ID/revision及完整
摘要与本记录相等。entry是Entries表ordinal，必须存在且其variant mask通过Entry-role/契约检查；声明仍不发布
Endpoint、registry key或initial grant。
未被ProvidedInterface引用的self contract对象也可以存在，例如consumer保存自己的要求契约。

## States：16 bytes

scope u8@0（User1、Workspace2），migration_present u8@1（0/1），reserved0 u16@2，
StateSchema object index u32@4、migration Entry index u32@8、reserved0 u32@12。
按scope递增，最多每scope一项；未声明migration时index必须0（即使Entry0存在）。

schema object必须在Objects范围内且kind=StateSchema；所有该kind的实际对象均按
[StateSchema v1.0](state-schema-v1.0.md)解析完整声明，即使未被State表引用。
该检查验证声明格式/内容身份，不解释实际safe数据或证明迁移实现。
迁移entry是Entries表ordinal，必须引用本包有效Entry。
这里不绑定UserId、SafeBranch、write lease或现有state head，不执行迁移或授予safe权限。

## ContentAliases：72 bytes

slot u32@0、name length u16@4、reserved0 u16@6、name[64]@8（尾部零）。
count必须等于ContentRequirements count，第i条slot必须等于该表第i项slot，alias name不可重复。
它只将作者的slot关联到consumer-local `/deps`名字；provider/export仍由assembler确定。
ServiceRequirements继续使用InterfaceId，不在本表占位。Executable masks只表达该variant直接
使用的runtime/service子集；包级requirements本身仍全部属于声明，不能因mask未引用而静默删除。

## 校验和完成边界

共享decoder必须拒绝非零reserved/tail、错误类别/mask/索引、乱序/重复、空组、丢失Executable、
Entry/RuntimeCode role无对应公开声明、entry contract漂移、别名错配及所有截断/尾随。
encoder先验证全部结构和引用再写output，失败零写入；不能用一个未校验的外层包裹内部有效表。

`revision_digest`只重算已canonical manifest的声明身份。对象内容核对必须覆盖每个self对象的
原始长度/hash，并对InterfaceContract和AbiContract使用各自codec交叉校验全部引用；这仍不证明
ELF/WASM实际行为符合ABI全文，也不解释state业务语义。被Entry引用的Metadata、StateSchema及Symlink还需通过上述
完整声明/目标文本检查；Symlink合法不证明目标可见或可解析。没有任何parser/hash成功能代替深层
promote、来源验签、持久发布或运行期授权。

临时§136已完成C4 tasks 4.2的静态schema/身份corpus：实际完整Native self、签名和两个
合法provider选择贯穿选择重建、workspace内容、Action及LoadPlan/cache。证明细项见
[装配身份设计](../../../openspec/changes/poc-to-target-cutover/assembly-identity-design.md)。
该设计门完成不改变上述权限边界，实际服务发布/安装与普通用户启动仍待后续实施。
