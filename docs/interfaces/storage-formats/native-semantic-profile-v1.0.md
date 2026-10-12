# Ordinary Native semantic profile v1.0

C4的普通Native包不能只写几个非零profile值就通过支持检查。当前唯一支持组合由
`shared::native_profile`定义，`packaging::native_profile::check_package`在完整self内容检查
之后逐ELF核对它，并读取真实RISC-V attributes。它不签发包、Action或LoadPlan权威。
C3已冻结的root输入和身份算法不变；目标ISA契约相同不使缺少ordinary notes的root自动准入。

## 既有字段各自表达什么

| 字段 | 当前值和语义 |
| --- | --- |
| target_profile | 复用`system_boot::SCRIPTOS_NATIVE_RV64_SEMANTIC_PROFILE_ID`，即32 bytes的`SOS.Native.RV64IMAC.lp64.v1`加零填充；不是原始target JSON或compiler身份 |
| required_features | 0；当前profile没有分配额外feature bit，任何非零值拒绝 |
| NativeAbiId | 16 bytes的`SOS.RV64.ABI.v2`加末尾NUL；StartupData v2 hard cut，不接受 v1 |
| loader_profile | 32 bytes的`SOS.Native.EagerPic.NoTls.v1`加零填充 |
| abi_requirement | 下述完整平台ABI requirement正文的带域、长度BLAKE3摘要 |
| derived_policy | 32 bytes的`SOS.Native.ClosureCache.v1`加零填充 |
| EntryContractId | 应用入口语义，保持独立；本检查不以一个平台常量替换所有应用契约 |

前三种具名ID与derived policy是固定版本契约的标识，不能改语义后继续沿用v1。它们不承载
compiler、source revision、部署实例或当前可用provider。没有动态profile注册表，也不允许
从包内容加载新的支持规则。后续支持其它格式/特性必须补实现、corpus和新版本契约。

## 目标与Native ABI

目标基线是RV64I、M、A、C、Zicsr、Zifencei，little-endian，LP64 integer calling convention。
代码可只要求其中子集。ELF头仍要求64-bit LE、ET_DYN、EM_RISCV、OSABI/ABIversion 0/0和
RVC flag 1；不能因支持profile而放宽既有头或notes规则。F/D/V/E及其它未列入的ISA要求拒绝。
所有合法运行所需CPU能力必须由后续machine/placement检查满足；本函数不读取宿主CPU并
将其当guest平台。Zicsr存在也不授权用户读写受限CSR，非法操作照常进入硬件故障路径。

Native ABI使用LP64寄存器传参与返回规则，int为32 bit，long和pointer为64 bit，sp保持
16-byte alignment。gp/tp遵循平台保留规则；首次entry按Startup ABI由入口自身建立gp，
当前NoTls loader下tp为0。`a0/a1/a2`传sealed StartupData的VA/exact length/revision，
其余初始寄存器按Native ABI §4.4置零；没有Linux initial stack/auxv、CRT fallback或探测分支。
KernelABIRevision=17、TrapAbiClass=1、StartupAbiRevision=2按共享codec精确检查；Kernel ABI
当前裁决见[kernel ABI v17.1](../kernel-abi/native-abi-v17.1.md)。ABI requirement v4正文也
精确绑定`kernel-abi=17; trap-class=1; startup-abi=2`。StartupData v2改变入口语义，
NativeAbiId及ABI requirement正文/摘要域曾随之同步升至v2；Kernel ABI revision更新后ABI
requirement正文/摘要域曾为v3，绑定kernel-abi=10；v4曾精确绑定13、14、15、16；当前正文精确绑定17，摘要域仍为v4，
拒绝旧requirement digest。NativeAbiId v2 的LP64/StartupData语义独立于KernelABIRevision，
保持不变。
RV64目标、EagerPic.NoTls装载规则和ClosureCache语义没有改变，继续使用各自v1标识。
接受的退出请求不返回；panic、错误Startup及退出意外返回可使用现有非法指令终止路径。

跨包边界使用明确版本化的C-compatible content ABI；Rust内部布局/调用约定只用于同一ELF
静态链接内容。每条content requirement和export仍须绑定完整ContentAbiContract，按真实
symbol name/version/type/size/alignment及定义范围核对。服务仍使用独立的
InterfaceId/revision/完整契约requirements，实际handles由启动与运行期权威安装。

`ABI_REQUIREMENT`正文唯一来源为shared常量的UTF-8 bytes，包括末尾LF；摘要为：

```text
BLAKE3("ScriptOS Native ABI Requirement v4\0"
       || u64LE(ABI_REQUIREMENT.len()) || ABI_REQUIREMENT)
```

它绑定上述平台调用/布局/入口和host边界需求，不替代每个函数的ownership、错误、并发或
状态语义正文，也不将应用EntryContractId或服务部署policy混入平台身份。

## RISC-V attributes

必须有且只有一个PT_RISCV_ATTRIBUTES。仅从program header读取，不回退到section name。
该段flags=R、align=1、VA/PA=0、filesz=memsz，非空且至多1024 bytes，文件范围必须完整。
这是当前producer/profile的约束，不声称其它标准ELF布局都无效。

属性载体采用标准'A'格式标记、单一`riscv\0` vendor块、单一Tag_File子块；两层长度精确
覆盖自己的完整范围，不允许尾随字节或第二块。ULEB必须是最短u32编码；属性tag严格递增，
没有重复。当前只接受：

- tag4 stack_align：缺省16，出现时也必须16；它是用户ABI对齐，不是内核栈大小。
- tag5 arch：必须出现；以`rv64i2p1`开始，后续为下划线分隔的非重复扩展token。
- tag6 unaligned_access：缺省0，出现时也必须0；不依赖未对齐访存模拟。

允许的版本token为`m2p0/a2p1/c2p0/zicsr2p0/zifencei2p0`及已包含在这些扩展中的
`zmmul1p0/zaamo1p0/zalrsc1p0/zca1p0`。不按某个LLVM版本输出的整串文本识别ISA；
未知名字/版本、重复扩展、空token拒绝。由于header固定RVC，arch必须包含C或Zca。
其它属性目前拒绝，不能默默跳过可能改变gp、atomic ABI或调用约定的声明。

这些属性的格式、默认stack alignment与arch/unaligned含义来自
[RISC-V psABI §8.1.11](https://docs.riscv.org/reference/abi/v1.0/riscv-elf-object-files.html)。
扩展允许集合及未知项拒绝是本profile支持边界。属性记录最低运行要求，不是机器码行为证明。

## EagerPic.NoTls与派生产物

loader支持集就是[native-load-recipe v1](native-load-recipe-v1.0.md)的段/动态表/符号和重定位
规则，加上完整notes/manifest/ContentAbiContract联合核对。允许Entry、RuntimeCode或两者，
前提是实际入口与export对象引用均合法。它不支持TLS：PT_TLS和TLS relocation已由recipe
拒绝，本profile同时拒绝未被relocation使用的TLS import/export声明。当前不支持REL/RELR、
constructors/destructors、unwind、lazy resolver、隐式interposition或运行期路径搜包。
这不会删掉NATIVE-1后续TLS等要求；它们保持开放，不能以本profile验收全部NATIVE-1。

ClosureCache v1要求原始对象/manifest保持不可变且为持久内容身份。只依赖self的metadata
cache可绑定self revision与validator/schema；任何受provider影响的模板/计划/cache必须绑定
exact closure、ABI/symbol resolution、target/loader/policy及SourceAssemblyRevision，不能
仅用consumer PackageRevision命中。派生bytes不反向形成新的包权威，也不从cache签发执行权。
该ID约束后续生成者；当前函数识别其支持语义，不声称已构建cache或NativeLoadPlan。

## 检查结果的边界

检查的是完整self对象的一致性、平台声明和可支持的ELF/装载条件。无论属性、编译记录还是
签名，都不能证明任意Native机器码遵守所声明的C函数行为、ownership或并发规则；有缺陷的
程序仍可能fault或违反应用协议。内存和capability隔离、W^X、Startup seal、provider选择及
进程生命周期由各自运行期机制强制，而非从二进制声明推导权限。

provenance验签仍有独立的expected revision/epoch/roster输入。普通发布必须联合本检查、
provenance与实际Package Store持久事务，启动再消费完整装配/Action/StartCommit；本API
成功不等于这些门完成。真实corpus的应用EntryContract 77只属于该示例，不是系统通用入口。
