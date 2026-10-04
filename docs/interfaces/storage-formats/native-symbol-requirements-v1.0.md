# Native symbol requirements v1.0

本格式固定每个Native RuntimeCode slot的真实符号需求摘要，与native-notes v1共同消费。
`packaging::native_dynamic::DynamicSymbols`从原始ELF读取事实，检查直接provider的符号对应。
它不验证完整ABI contract内容、relocations、目标语义或provenance，不产生可执行包事实。

## 不依赖section的读取

复用RV64 ELF carrier header检查，从唯一PT_DYNAMIC读取动态表。表须完整落在一个file-backed
PT_LOAD，且p_offset与虚拟地址转换得到同一原始范围。所有被读取的动态指针也必须唯一落在
一个完整file-backed范围，重叠/部分重叠、跨段或BSS数据不能猜测拼接。

表至多4096项、每项16 bytes；必须DT_NULL/0结尾，后续record全零。DT_NEEDED按出现顺序构成
ordinal，至多64项，名字非空且唯一。当前profile其它dynamic tag为singleton；未知tag内容
不由本符号阶段解释，仍须后续load/relocation profile检查，不能因此认为未知加载行为已支持。

首个symbol profile要求标准DT_HASH，以nchain界定dynsym数量；不从SHT_DYNSYM恢复边界。
producer使用`--hash-style=sysv`或同时生成两种hash，GNU-only不是当前profile。
nbucket/nchain均1–4096，完整hash表必须可读，bucket/chain索引须在nchain内。
这里按名称直接核对符号，未使用bucket链执行查找；这一步不证明hash查找链的完整语义。
DT_SYMENT固定24，dynsym[0]全零。DT_STRTAB/STRSZ限定完整字符串表，1–1048576 bytes、
首尾NUL；每个使用的名字为1–256 bytes并有NUL终止，不做UTF8/大小写/路径normalize。

依据：[gABI dynamic section与hash table](https://gabi.xinuos.com/elf/08-dynamic.html)。
这些限制是当前ScriptOS profile的容量/编码规则，不是对所有合法ELF的支持声明。

## 版本归属与符号类别

DT_VERSYM按相同dynsym index索引；VERNEED/NUM、VERDEF/NUM成对存在且count非零，出现任一
版本链时必须有VERSYM。每类链至多4096个header/aux访问；版本映射总数至多4096。
record revision固定1。header的next字段只定位同类链中的下一个header，不限定当前header的
auxiliary chain范围；首个aux由当前header的aux偏移定位，后续aux由aux记录自己的next偏移
逐项定位。每个header与aux的完整字节范围都必须唯一落在file-backed PT_LOAD内；VERNEED与
VERDEF的全部范围合并后，任意重叠或别名均拒绝。非零next为相对当前记录起点的前向偏移，
至少跨过自身记录且按4-byte对齐；header/aux计数及各链末记录next=0必须精确一致。版本字符串
的标准ELF hash必须一致，index不能重复。

VERNEED.vn_file唯一对应当前ELF的一条DT_NEEDED，每个needed ordinal最多一条VERNEED。
每个aux给出非保留version index、非空version name；不接受weak/未知flag或隐藏需求index。
VERDEF保留BASE/index1，普通定义index至少2；允许标准parent aux，但符号匹配只取本定义名，
不以版本继承链进行模糊fallback。版本需求索引与定义索引不能混用。

跨包undefined必须STB_GLOBAL、STV_DEFAULT、value0并带版本需求。weak、无版本及未知type
拒绝。支持的声明类型为FUNC、OBJECT、TLS：FUNC需求size必须0（实现代码长度不构成函数ABI），
OBJECT/TLS需求size必须非零且与provider声明精确相等。数据布局语义仍需完整AbiContract验证。
每个undefined保留原dynsym index供后续relocation核对，但只归属一个直接needed ordinal。

跨包导出必须是具有VERDEF的GLOBAL定义，type属于上述三类，非保留section index，可见性为
DEFAULT或PROTECTED；弱导出、STV_HIDDEN、STV_INTERNAL、未知st_other位不属于当前profile。
相同name/version重复导出或同edge相同name/version重复导入拒绝；相同name不同version可共存。
未版本化自身定义不成为跨包export，本阶段不处理其self relocation。

**VERSYM_HIDDEN与STV_HIDDEN不同。** 前者在定义上表示非默认版本，如`answer@SOS_TEST_1`，
仍能满足显式相同版本的引用；后者表示符号可见性，不允许跨对象导出。本profile所有imports
均显式版本化，因此不会要求provider使用默认`@@`版本，也不会进行无版本的默认版本搜索。
版本结构依据：[LSB symbol versioning](https://refspecs.linuxfoundation.org/LSB_5.0.0/LSB-Core-generic/LSB-Core-generic/symversion.html)；
这仅复用ELF格式，不引入Linux启动或全局interposition语义。

## canonical投影

先按本slot的name原始bytes、version原始bytes字典序排列全部undefined符号。
per-slot投影由u32LE count及以下变长records连续组成，所有长度均为byte长度：

| 字段 | 编码 |
| --- | --- |
| symbol name | u16LE长度 + raw bytes，不含NUL |
| required version name | u16LE长度 + raw bytes，不含NUL |
| ELF symbol type | u8：OBJECT1/FUNC2/TLS6 |
| reserved | 7个零bytes |
| declared size | u64LE；FUNC0，OBJECT/TLS非零 |

```text
symbol_version_set_digest = BLAKE3("ScriptOS Native Symbol Requirements v1\0"
                           || u64LE(projection length) || complete projection)
```

空slot仍编码count0的4 bytes并hash，不使用零摘要。投影不含dynsym/VERSYM局部index、
DtNeededOrdinal、slot号、SONAME、地址、provider选择或实现函数长度；这些不能改变相同slot
跨ELF复用时的核心符号契约。type、数据size或符号/版本名变化必须改变摘要。

check_imports_note要求note count等于实际DT_NEEDED数量，对每个note ordinal重算以上摘要并
核对其核心requirement。note本身已验证ordinal permutation；manifest阶段核对同slot全等，
动态阶段补齐ordinal到真实符号集合的关联。NativeElfDeclarations.check_dynamic_symbols
始终使用该对象自己的raw bytes和notes，避免调用者把其它ELF的note混入这个联合步骤。

check_provider_symbols只检查显式传入的direct provider上name/version/type/size的对应。
不遍历传递provider、不搜索全进程、不凭SONAME选择包。PackageId/version/AbiContract/pin、
service/runtime/policy以及exact instance/Assembly仍由其它步骤决定；符号匹配不代签这些条件。

## 证据与剩余门

native-symbols fixture由LLVM22.1.8真实汇编/链接生成：consumer引用answer@SOS_TEST_1，
两个provider公开同一非默认版本、实际指令分别返回1/2；consumer具有真实JUMP_SLOT。
无版本negative真实链接未版本化provider，不依赖忽略unresolved errors。
三份positive ELF另剥离全部section headers，结果的imports/projection/provider符号匹配不变。
无ScriptOS notes、完整manifest或provenance，不称为两份合法普通包闭包。

测试还覆盖指针overflow/alias、表长/count/终止、版本链/hash/flag/index、弱/无版本导入、
跨对象visibility与非默认版本、准确版本及type/size错配、独立摘要preimage、note摘要不符和
file-backed范围内所有截断。OBJECT/TLS测试使用合成symbol变异，只证明字段规则，不证明TLS
布局/模型或数据加载。上一轮note与manifest相符但缺DT_NEEDED的样本，现被动态联合步骤拒绝。

后续host前置层已见[native-load-recipe-v1.0](native-load-recipe-v1.0.md)：检查段权限、RELRO和
64/RELATIVE/JUMP_SLOT三种重定位，不是完整LoadPlan或实际MM封页。
契约schema和self对象引用现见[content-abi-contract v1.0](content-abi-contract-v1.0.md)。
当前host C4前置验收已闭合：完整self/profile/provenance联合核验、两个provider closure及
source-bound unsealed LoadPlan/identity corpus均有证据，tasks 4.2/4.3已完成。剩余门是实际MM
映射/安装/封页、ordinary StartCommit与初始handles、Namespace/VFS/login/shell及`/app`/`/deps`
运行期；C5 Audit、D130和身份准入前置条件仍适用。此处host corpus不代表guest执行或超出当前
NATIVE-1支持profile的语义已经实现。
