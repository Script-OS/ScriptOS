# Content ABI contract v1.0

本格式是ContentRequirements和Exports中`abi_contract`摘要对应的完整self对象。
RuntimeCode记录版本化符号及调用/数据协议；Resource记录内容格式和解释协议。
它不包含provider版本选择、对象地址、PackageRevision、compiler/build命令或部署授权。
唯一wire实现为`crates/shared/src/content_abi_contract.rs`，默认no_std、无alloc。

## 声明与实现分别证明

不能从dynsym的FUNC和size推出C原型、结构体布局、所有权或初始化规则，所以契约除机器
符号表外，还必须保存全文声明。RuntimeCode固定六栏，Resource固定四栏，不用一个opaque
摘要替代正文。所有字段必须出现；没有对应行为时明确写“无”，不能留空。

RuntimeCode的六栏按下列顺序编码：

1. Definitions：完整导出原型、类型定义、常量和版本对应；不能只有外部头文件路径。
2. CallingConvention：调用约定及目标适用范围、variadic、unwind/异常跨界规则。
3. DataLayout：所有暴露类型的size/alignment/字段offset/endianness，以及指针、TLS约定。
4. Ownership：参数、返回值、借用、内存分配/释放和生命周期。
5. Errors：返回/错误及failure状态语义。
6. ConcurrencyAndInitialization：线程安全、重入、全局/TLS初始化、constructor/destructor。

Resource依次为Format、Compatibility、Interpretation、Errors：包含完整格式定义、演进约束、
导出成员/路径和使用语义、非法输入规则。它可以描述多对象导出，而不是把资源限制成单文件。

decoder核对结构，ELF validator核对实际符号和地址范围；两者都不能证明正文与机器码行为
一致。SDK必须从同一声明生成/使用公开定义，ABI profile及provenance门核对生产路径。
未经验证的Rust布局、未知calling convention不能因“字段有文本”获得运行准入。
这里不建立C/Rust编译器、任意文本解释器或第二套类型推导系统。

## Canonical bytes

整数均little-endian，按byte读取。没有隐式padding或兼容回退。header固定24 bytes：

| offset | bytes | 内容 |
| --- | --- | --- |
| 0 | 8 | `SOSCABI1` |
| 8 | 2 | schema=1 |
| 10 | 2 | header bytes=24 |
| 12 | 4 | total bytes，exact输入长度 |
| 16 | 2 | symbol count，最多256；RuntimeCode至少1，Resource=0 |
| 18 | 1 | kind：RuntimeCode1、Resource2；与内容表共用枚举 |
| 19 | 1 | reserved=0 |
| 20 | 4 | 全部symbol records所占bytes，不含后面的全文栏目 |

每个symbol record为24-byte prefix及紧随其后的name/version bytes：

| offset | bytes | 内容 |
| --- | --- | --- |
| 0 / 2 | 各2 | name length / version length，各1..256 |
| 4 | 1 | ELF symbol kind：OBJECT1、FUNC2、TLS6 |
| 5 | 3 | reserved=0 |
| 8 | 4 | alignment，非零2的幂；FUNC至少2 |
| 12 | 4 | reserved=0 |
| 16 | 8 | size，FUNC=0；OBJECT/TLS非零 |
| 24 | 变长 | name，随后version，均不含NUL |

按`(name bytes, version bytes)`严格递增，不按dynsym index排序；不允许重复。FUNC的size0
表示不绑定实现代码长度，不能由此允许地址越界。数据size无需是alignment的整数倍。
TLS声明可编码不表示当前host load recipe已支持TLS加载。

symbol区后紧接上述全文栏目，每栏为`u32 byte length + UTF-8 bytes`，长度1..8192，禁止NUL。
不转换换行、不trim、不做Unicode normalize；文字或空白改变也会改变契约身份。最后一栏后
禁止任何trailing bytes。整个格式上限186416 bytes；计数、长度、reserved、顺序、kind或UTF-8
不符均拒绝。encoder完整验证符号、全文、容量后才写output，失败零写，成功保留buffer尾部。

沿用内容requirements已固定的摘要域：

```text
BLAKE3("ScriptOS Content ABI Contract v1\0"
       || u64LE(canonical contract byte length)
       || complete canonical contract bytes)
```

它与对象的`ScriptOS Package Object v1`摘要分域。契约是完整内容身份，不截断成InterfaceId、
Native ABI ID或EntryContractId；也不等同于Executable.abi_requirement的整体运行ABI需求。

## 与manifest和ELF的核对

每个Export及ContentRequirement的契约都必须在本包Objects中以AbiContract kind保存，包括
consumer的要求契约和optional Resource依赖。`PackageManifest::check_objects`先重算每个原始
对象hash/length，再解析所有AbiContract对象，按完整contract digest和kind覆盖全部引用。
缺失、kind错配、只填非零摘要、只存到Metadata/Content类对象都拒绝。未被引用的合法契约
可以作为包内容保留；多个路径保存同一契约不产生歧义，因为匹配的是内容而非路径选择。
这些规则不改变manifest wire，也不为旧占位摘要保留成功分支。

RuntimeCode consumer按NEEDED ordinal检查实际使用的每个symbol都属于要求契约，版本/type/
数据size一致。provider必须实现契约的全部符号，即使当前consumer只用子集。provider自身可
有其他导出，但不能借此使consumer使用契约未声明的符号。实际value必须满足alignment，且
ELF的LOAD alignment约束必须足以保证任意合法base也满足该对齐，不能只检查未加base的RVA；
FUNC定义完整位于file-backed RX，数据定义完整位于实际LOAD。具体加载门仍独立验证。
现有host recipe遇TLS仍返回Unsupported，不把TLS值当普通VA。

actual `answer@SOS_TEST_1`测试契约公开`int answer(void)`，返回非负实现相关整数；两个实际
LLVM provider分别返回1/2，均符合这份声明。调用/返回规则引用[RISC-V psABI §2.1/§2.7](https://riscv-non-isa.github.io/riscv-elf-psabi-doc/)。符号检查只验证机器可见部分，不能据此断言
任意同名FUNC都实现该声明。尚未携带ScriptOS notes的fixture继续在声明层失败。

4.2仍需联合target/ABI profile、完整加载语义、真实notes/manifest/provenance及两套合法provider
闭包和身份corpus。本格式落实了契约内容与引用核验，不代签这些门。
