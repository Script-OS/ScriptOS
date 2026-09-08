# Package content requirements v1.0

> Versioned normative specification，2026-09-09依据用户授权采用推荐取舍。
> 语义归属：D92-B、`architecture/storage/immutable-package-store.md` §2.12及
> `architecture/execution/native-elf.md` §2.18.7。本规范只固定ordinary package的内容依赖表；
> 完整manifest、服务requirement、PackageRevision preimage及ELF note外层仍由C4后续设计门完成。
> 唯一wire实现：`crates/shared/src/package_requirements.rs`，供host producer与VU parser共用。

## 表达什么

一个record声明consumer可接受什么内容，不能决定本次选择哪个provider。`slot`是包内非零
`u32`，全表严格递增，同一逻辑provider可以出现在多个slot。它不是全局名字、capability或
runtime handle。assembler把满足约束的exact PackageRevision/export写入ContentBindings，
Package Store和loader不能据此临时搜索另一个provider。

`provider_package_id`是逻辑PackageId的32-byte非零opaque编码，跨该包版本保持稳定。它既非
内容hash、PackageRevision、签名key，也不表示已验证发布者身份。输入提供者声明这个值；
发布者/provenance信任、可选candidate集合与workspace策略仍由各自验证门决定，不能仅凭
PackageId相同授予能力。此格式不定义PackageId生成服务、全局注册或从字符串猜ID的规则。

`abi_contract`是32-byte非零契约摘要：RuntimeCode表示调用/数据布局/export契约，Resource
表示内容格式/export契约。其规范输入由对应contract格式固定，摘要域为
`ScriptOS Content ABI Contract v1\0`，随后是`u64 LE canonical-contract-byte-length`和完整
canonical contract bytes。它不截断或替代EntryContractId、InterfaceId、OperationId；parser
只检查字段结构，promote必须核对实际契约，不能把“非零”当成校验过契约。
完整self契约现由[content-abi-contract v1.0](content-abi-contract-v1.0.md)固定，包含机器符号字段
和全文调用/数据或资源协议；consumer要求和provider导出都必须保存实际契约对象并核对摘要。

只定义两种kind：1=RuntimeCode，2=Resource。进程外ServiceRequirements以InterfaceId为键，
独立属于完整manifest；值3及其他kind在本版本拒绝，不把服务身份压进内容slot。

RuntimeCode必须存在binding；其OPTIONAL flag非法，因为DT_NEEDED表示实际装载边。Resource
可声明OPTIONAL，未选择时在装配结果中明确缺席；是否允许缺席由workspace policy判断，不能
运行期补选。修改optional声明会修改包身份，同一声明下选择/缺席只修改装配身份。

## VersionRange

本版本PackageVersion是三个`u32`：major、minor、patch，按字典序比较。范围为
`[minimum, exclusive_maximum)`，也可无上界。禁止空/反向范围；不支持prerelease、build metadata、
通配符或表达式字符串，不把未知输入静默转换为版本0。

精确版本v表示`[v, successor(v))`。successor先递增patch，溢出时将patch清零并进位minor，
再进位major；最大三元组的精确范围为`[MAX, +∞)`。`[0,0,0; +∞)`表示所有合法版本。
`upper_present=0`时三个upper字段必须全零；1表示exclusive upper，其他值拒绝。
是否pin某个构建与版本范围独立，pin非空时必须同时满足两者。

## Canonical wire

全部整数为little-endian。解析按byte读取，不借用可能未对齐的Rust struct。没有隐式padding、
TLV、扩展字段或兼容回退。最多64个record，最多10,264 bytes；这是v1内容表parser的输入上界，
不是运行期分配/依赖求解配额。超界结构化拒绝，不能截断。

header固定24 bytes：

| offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 8 | magic，ASCII `SOSCREQ1` |
| 8 | 2 | schema major，1 |
| 10 | 2 | header bytes，24 |
| 12 | 4 | total bytes，必须等于24 + count × 160且等于输入长度 |
| 16 | 4 | record count，0–64 |
| 20 | 2 | record bytes，160 |
| 22 | 2 | reserved，0 |

每个record固定160 bytes，无尾部附加数据：

| offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 4 | slot，非零，严格大于前一个record |
| 4 | 1 | kind，1=RuntimeCode，2=Resource |
| 5 | 1 | flags，bit0=OPTIONAL；其他位必须0；RuntimeCode必须0 |
| 6 | 1 | upper_present，0或1 |
| 7 | 1 | reserved，0 |
| 8 | 32 | provider_package_id，非零 |
| 40 | 12 | minimum，依次major/minor/patch |
| 52 | 12 | exclusive_maximum；无上界时全零 |
| 64 | 32 | abi_contract，非零 |
| 96 | 32 | symbol_version_set_digest；RuntimeCode非零，Resource全零 |
| 128 | 32 | optional_revision_pin；全零=无pin，非零=exact PackageRevision约束 |

空表也必须有完整24-byte header。拒绝旧revision、重复/乱序/零slot、未知kind/flag、非零reserved、
错误upper标志/范围、非canonical无上界、错误symbol字段、截断及任何trailing bytes。
encoder必须先验证所有record、排序及目标容量，失败不得改写output；成功只写返回长度内的prefix。

## 与ELF和包身份的关系

同一ELF的DtNeededOrdinal只关联它自己的DT_NEEDED条目；它不属于包级record，也不作为全包
slot排序键。未来NT_SOS_IMPORTS外层以`DtNeededOrdinal + slot + 同一核心record`表达对应关系，
必须逐一覆盖该ELF的native依赖且与manifest字节相等。一个包多个ELF复用slot时，核心record
必须全等；需求不同就声明不同slot，禁止偷偷求交或覆盖。精确note外层编码仍待Native格式门。

symbol_version_set_digest由promote时ELF验证器重算。它绑定该slot的直接动态符号需求，不能
代替逐符号存在性检查。其canonical投影、symbol/版本字符串规则及ELF负向corpus须与完整
Native格式门一并固定；本parser把它作为opaque非零约束字段，不声称已经验证ELF。空symbol
set也需该投影的非零摘要，不能用全零表示未检查。

完整ordinary PackageRevision必须包含这张canonical表的完整bytes及其所属schema，不能把
exact chosen provider/export写进来。`optional_revision_pin`是作者声明的约束，故进入自身身份；
被选择的provider事实另属于PackageInstance/AssemblyRevision。完整preimage、ServiceRequirements
及两种合法provider closure的identity corpus仍是4.2设计门，本切片不提前宣称完成。

C3 SYSTEM root package v2使用已固定的空requirements计数及独立root preimage；本规范没有
改变该输入，也不为复用新表而重生已冻结C3工件。普通包不能借用C3 root loader或身份旁路。

## 本切片的验收

独立二进制fixture包含slot1 RuntimeCode `[1.3.0,2.0.0)`与slot9 optional Resource
`[0.0.0,+∞)`，后者有pin。fixture中的重复字节摘要只是wire测试数据，不作为真实contract/ELF
或已验签PackageRevision的证明。测试必须逐字段核对fixture，而非仅encoder/decoder roundtrip。

另外覆盖空表、边界版本、最大精确版本、重复/乱序slot、所有未知/保留字段、零identity、
非法optional/symbol形状、上下界、64/65容量、截断/trailing和encoder失败零写入。host和
`riscv64gc-unknown-none-elf` no_std编译通过只证明本表格式，不代签promote、完整manifest或QEMU。
