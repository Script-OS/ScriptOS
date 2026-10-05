# Native load recipe v1.0（host前置检查）

`packaging::native_load::NativeLoadRecipe`从同一份不可变ELF读取段、动态符号和RELA，
给定显式direct provider及地址后生成宿主字节模板。它没有持久化wire格式，也不是
NativeLoadPlan：没有AssemblyRevision、完整包/ABI/profile/provenance准入、传递闭包，
没有MM映射或封页。调用成功不能作为ordinary StartCommit的依据。

临时§128的`NativeLoadPlan`在此recipe之上接入同一checked装配来源和完整代码成员，
NEEDED表由实际note slot/checked边派生，复用本层的相对重定位解析，再编码静态计划。
详见[LoadPlan内容设计](../../../openspec/changes/poc-to-target-cutover/assembly-identity-design.md#nativeloadplan静态内容与实际地址临时128)。
recipe原有显式provider接口仍是无权威的底层几何接口；source-bound消费方使用plan。

source-bound host plan 先调用 `NativeLoadPlan::place(&bases)`，在任何成员输出前核对
完整闭包的数量、alignment、加法和两两不重叠，返回借用同一 plan 与不可变 bases 的
`NativeLoadPlacement`。批次内调用该视图的 `materialize(member, output)`，不能换入
另一份 plan 或 bases，也不重复扫描完整闭包；改变布局须在旧借用结束后重新 place。
recipe 的 direct provider、relocation 和 buffer 检查仍在每个成员写入前执行，任意成员
返回 Err 时其 buffer 不变，其余成员仍可沿同一不可变布局物化。这个 host 数据视图不
分配 guest 地址、不 seal，也不代表 ordinary MM Prepared 事务已经接线。

本阶段复用[native-symbol-requirements-v1.0](native-symbol-requirements-v1.0.md)的header、
dynamic和版本符号解析，不从section headers补救。ScriptOS notes/manifest仍由
NativeElfDeclarations单独核对；本recipe本身不证明这些声明存在或相符。

## 段与最终权限

- PT_LOAD按虚拟地址排序，首段所在页为0；非空，filesz不大于memsz，文件范围完整。
  对齐至少4096且为2的幂，vaddr和offset模alignment相等。只接受R、RX、RW；
  按4096向外取整后不允许任何LOAD页重叠，地址加法全部检查溢出。
- 正好一个非执行GNU_STACK，flags=RW，filesz=memsz=0。此字段只约束ELF声明形状，
  不分配kernel stack，也不决定Native VU栈容量；Thread/idle stack与runtime budget
  由对应代际的[kernel runtime policy](../../architecture/kernel/process-thread-and-scheduling.md)决定。
- 正好一个非空GNU_RELRO，flags=R，起点等于某个RW LOAD起点；其memsz范围完整
  落在该LOAD中，结束页对齐。文件offset与该LOAD一致，filesz不超过该LOAD文件部分。
  最终该区间向下取整的所有页为R，其余LOAD页保留原权限；段外没有映射请求。
- DF_1_PIE对象的entry必须2字节对齐，至少2字节落入file-backed RX；其他对象entry=0。
  这里只区分ELF入口几何，不据此判定manifest角色或启动ABI。
- 允许NULL/DYNAMIC/PHDR/NOTE/RISC-V ATTRIBUTES；TLS、INTERP、GNU_EH_FRAME等其余
  program header暂拒绝。允许的辅助header不代表其内容已经被本层语义验证。

这些是当前ScriptOS producer profile约束，不是“所有有效RV64 ELF”的定义。RELRO必须
作为独立RW段的前缀并补齐末页，避免封页时把后面的可写数据一起降成R。最终权限接口
只报告请求；实际MM必须先完成私有写入并撤销写权限，再公开RX/R映射。

## Eager relocation

要求DT_BIND_NOW、DF_BIND_NOW、DF_1_NOW至少一项。动态tag只接受本阶段明确使用的
symbol/version/string/hash、SONAME、RELA/PLT及零值DEBUG信息；FLAGS/FLAGS_1只允许
NOW和PIE。REL、RELR、TEXTREL、constructors、RPATH以及未知行为拒绝，不提供lazy binder。
GNU_HASH可与必需的DT_HASH共存，但本层不执行GNU hash查找或证明其链的语义。

RELA和RELASZ必须成对，JMPREL和PLTRELSZ必须成对，每表非空且长度是24的倍数，合计
不超过4096条；两个表的文件承载通过唯一file-backed LOAD解析，虚拟范围不得重叠。
RELAENT如出现必须24，普通RELA表存在时必需。PLTREL与PLT表同时存在且必须为RELA。
RELACOUNT不能超过普通表数量，其指定的前缀必须全为RELATIVE。

| 类型 | 写入值 | 当前profile附加约束 |
| --- | --- | --- |
| R_RISCV_64（2） | S+A | 普通RELA表；符号有效；FUNC的A=0，OBJECT的A在0..size内 |
| R_RISCV_RELATIVE（3） | B+A | 普通RELA表；symbol=0，A非负，指向自身实际段或恰好段尾 |
| R_RISCV_JUMP_SLOT（5） | S | PLT表；FUNC且A=0；目标为完整RELRO中的GOT.PLT槽 |

S是显式选定的自身或provider符号的加载地址，B是当前对象的加载基址。
计算公式来自[RISC-V psABI §9.4](https://riscv-non-isa.github.io/riscv-elf-psabi-doc/)。
JUMP_SLOT的标准公式不使用A；要求记录里的A=0是本profile的canonical约束。
FUNC/OBJECT addend限制、8字节写入对齐和one-past许可也属于本profile。

每个目标必须8字节对齐，完整8字节位于RW LOAD内，可在BSS中；全表拒绝重复写入目标。
PLT存在时，DT_PLTGOT必需，16字节保留前缀及每条PLT对应的8字节槽完整位于RW及RELRO。
JUMP_SLOT只可写前缀之后的槽，数量与唯一目标共同保证全部槽被eager解析。
本层不使用保留前缀来构造resolver，也不提供lazy执行路径。

undefined符号按原dynsym index及NEEDED ordinal选择唯一显式provider；exact name/version/
type/数据size核对后，再验证实际definition范围。FUNC必须偶地址且完整位于file-backed RX
（size0仍至少2字节）；OBJECT必须非空且完整落在实际段内。自身定义允许LOCAL/GLOBAL和
普通section index，不接受特殊绝对/COMMON定义；自身FUNC也可用于JUMP_SLOT。
TLS符号的写入和其他relocation类型未支持。one-past仅允许形成指针，不允许向段外写8字节。

## 宿主materialize与证据边界

provider数组长度必须等于NEEDED条数，顺序就是NEEDED ordinal，不能按SONAME全局搜索。
每个base必须满足所属LOAD的alignment，base+完整image页范围不得溢出。所有对象的页范围
包含间隙，必须互不重叠；同一base上逐字相同ELF允许显式复用。这不是PackageInstance相等
规则，也不判定realm/policy或完整closure成员身份。

先检查目标buffer容量、placement、provider兼容和全部写入值，完成后才清零整个image范围、
复制LOAD文件部分并写LE64结果。BSS与页间padding为零，buffer尾部保持原样；任何返回Err
的路径都不修改buffer。只有调用者提供的宿主buffer被写入，不分配guest地址空间，也不递归
加载provider。provider自身传递依赖及最终加载状态仍须由后续完整plan检查。

真实LLVM22.1.8 corpus见`crates/packaging/tests/fixtures/native-relocations/README.md`。
同一PIE包含三种真实relocation、RELRO GOT、独立可写数据和BSS；两个既有provider都可显式
绑定。去掉全部section headers后地址、写入和最终权限仍相同；raw ELF header及对象hash
会改变，不能声称整份materialized bytes或PackageRevision不变。

AbiContract正文与符号集合的核对见[content-abi-contract v1.0](content-abi-contract-v1.0.md)。
§88已固定[ordinary semantic profile v1](native-semantic-profile-v1.0.md)，把本recipe与完整self
检查、已知声明和PT_RISCV_ATTRIBUTES联合核对；支持NoTls/eager子集，不代签全部NATIVE-1。
host C4前置验收现已完成：完整self/profile/provenance联合核验、两个provider closure与
source-bound unsealed LoadPlan/identity corpus均有结果；这不表示plan已在guest MM中安装或封页。
剩余门是实际MM映射/安装/封页、ordinary StartCommit与初始handles、Namespace/VFS/login/shell
及`/app`/`/deps`运行期；C5 Audit、D130与身份准入前置条件仍适用，当前profile也不代签全部
NATIVE-1语义。OpenSpec tasks 4.2/4.3已完成。
