# Native ELF notes v1.0

本格式固定普通包ELF的ABI与imports声明，属于C4 tasks 4.2。它不授予执行权限，不选择provider，
也不证明target/loader profile、ABI contract内容、dynamic symbols或relocations合法。
唯一descriptor codec为`shared::native_notes`；host声明读取为`packaging::native_elf`。
完整promote仍须在这些检查之后完成Native语义、provenance与持久发布门。
当前ordinary支持集合与实际attributes检查见[native-semantic-profile v1](native-semantic-profile-v1.0.md)。
descriptor codec继续接受未知非零身份作为声明；能否支持由该独立gate判断。

## ELF载体与note envelope

当前RV64载体固定ELF64 little-endian、ET_DYN、EM_RISCV、e_flags=EF_RISCV_RVC(1)、
EI_OSABI=0、EI_ABIVERSION=0、e_version=1；ident padding全零。头长64，program record长56，
1–256个program headers，phoff至少64且8-byte对齐。拒绝依赖section0的extended phnum。
0/0不识别ScriptOS，不表示Linux兼容；必须同时存在且核对以下两种note。

沿用LLVM/binutils的ELF note envelope：三个u32LE字段namesz/descsz/type，接owner原始bytes，
补零到4-byte，再接descriptor及4-byte补零。ScriptOS owner精确为9 bytes的`ScriptOS\0`；
同名缺NUL、多NUL或其它拼写不等价。type在这个owner内解释：1为NT_SOS_ABI，2为NT_SOS_IMPORTS。
通用readelf可能把数字1/2显示成其它通用note名字，不改变ScriptOS owner内的解释。

两种note在全部PT_NOTE中各出现一次，先后顺序不构成语义。拒绝重复（即使bytes相等）、
缺项、未知ScriptOS type、非零padding及不足一个完整record的尾部。每个PT_NOTE必须非空、
p_align=4、p_offset为4的倍数、p_filesz=p_memsz、p_flags=R；累计note bytes至多65536。
v1额外只允许owner `GNU\0`/type3的非空build-id诊断note；其它owner/type暂不属于当前profile。
GNU property不能当普通诊断跳过。未来optional扩展需明确规则，不能由本parser猜测重要性。

只从PT_NOTE读取，不以SHT_NOTE或section name补救缺失。删除全部section headers后的原始ELF
仍可读取声明；strip改变原始bytes，因此ObjectHash/PackageRevision必须按最终bytes重算。
发布或签名后不得变更原始对象。编译、链接、允许的strip阶段均在对象hash/签名之前结束。

声明读取器识别标准LOAD/DYNAMIC/PHDR/TLS、GNU EH_FRAME/STACK/RELRO和RISC-V ATTRIBUTES类型，
拒绝INTERP、SHLIB与未知program type。识别类型不等于验证其装载语义；后续Native validator
必须核对段范围/重叠/权限、TLS、动态表与relocation，不可从本步骤直接产生LoadPlan。

## NT_SOS_ABI descriptor

固定256 bytes，多字节整数均little-endian，无optional字段或trailing bytes。

| Offset | Bytes | 字段 |
| --- | --- | --- |
| 0 | 8 | magic `SOSNABI1` |
| 8 | 2 | schema=1 |
| 10 | 2 | descriptor bytes=256 |
| 12 | 1 | roles：bit0 Entry，bit1 RuntimeCode；至少一个，不接受其它bit |
| 13 | 1 | link model=1，EagerPic；不允许lazy binding或隐式interposition |
| 14 | 2 | reserved=0 |
| 16 | 32 | target_profile，非零 |
| 48 | 8 | required_features，由target validator解释，不由codec认可未知feature |
| 56 | 16 | NativeAbiId，非零opaque身份，具体可支持集合由Native validator固定 |
| 72 | 4 | KernelABIRevision requirement，当前 exact13；见[kernel ABI v13.0](../kernel-abi/native-abi-v13.0.md) |
| 76 | 2 | TrapAbiClass，当前ScriptOsNative=1 |
| 78 | 2 | StartupAbiRevision，当前2 |
| 80 | 16 | EntryContractId；且仅当有Entry role时非零 |
| 96 | 32 | loader_profile，非零 |
| 128 | 32 | abi_requirement，非零；既有manifest SDK/host ABI语义要求 |
| 160 | 32 | derived_policy，非零 |
| 192 | 32 | imports_digest，非零，按下节重算 |
| 224 | 32 | service_requirements_digest，非零，按下节重算 |

同名字段必须与manifest对应Executable逐字相等。对象索引、format、包级mask不复制进note：
它们是外层引用；note由当前raw ELF对象定位。Ready contract仍在manifest Entry表，因为同一个
ELF可被多个命名entry引用。所需host服务集合绑定每ELF选中服务子表；不记录实际服务实例。
roles=3只是声明两种用途，实际loader profile必须支持它，不能因为codec接受就允许该用途。

## NT_SOS_IMPORTS descriptor

由24-byte header、count个4-byte ordinal及完整package-content-requirements v1表组成。

| Offset | Bytes | 字段 |
| --- | --- | --- |
| 0 | 8 | magic `SOSNIMP1` |
| 8 | 2 | schema=1 |
| 10 | 2 | header bytes=24 |
| 12 | 4 | exact total bytes |
| 16 | 4 | count，0–64 |
| 20 | 2 | ordinal record bytes=4 |
| 22 | 2 | reserved=0 |
| 24 | 4×count | DtNeededOrdinal数组 |
| 24+4×count | 24+160×count | 完整既有content requirements表 |

ordinal数组的第i项关联后附表第i个slot。后附表仍按slot严格递增；ordinals必须恰好是
0..count-1的排列，不能要求它同时递增。例如slot9、slot20分别对应DT_NEEDED序号1、0合法。
后附表count必须相等，所有记录只允许mandatory RuntimeCode，不能包含Resource或optional。
最小空descriptor为48 bytes，最大10544 bytes。使用现有content codec，不重写核心record。

后附表必须精确等于manifest当前Executable.content_requirements mask选中的子表，按原slot序；
既不能遗漏，也不能添加或静默求交。相同slot的PackageId/version/ABI/symbol digest/pin逐字相等。
mask按包级表ordinal解释，slot9也可以处在bit0。note的DtNeededOrdinal是ELF局部顺序，
manifest不重复存它；不同ELF可给同一包级slot使用不同DtNeededOrdinal。

promote的后续dynamic阶段必须核对DT_NEEDED数量/顺序与全部ordinal，并将真实符号投影归属
到该edge；只通过permutation和core equality不证明这层关系。当前note codec不解析dynamic。

## 摘要与manifest交叉核对

```text
imports_digest = BLAKE3("ScriptOS Native Imports v1\0"
                        || u64LE(descriptor bytes) || complete NT_SOS_IMPORTS descriptor)
service_requirements_digest = BLAKE3("ScriptOS Native Service Requirements v1\0"
                        || u64LE(table bytes) || complete selected service requirements table)
```

service表是当前Executable.service_requirements mask选中的既有canonical子表，重新编码其
count/total，保留原InterfaceId排序；没有选择时仍hash合法24-byte空表，不能填零。
它约束SDK/host接口声明，不包含provider、Endpoint或部署budget。包级其它未选中requirements
仍属于PackageRevision，不因当前ELF不用而被删掉。

host `check_manifest`先核对所指对象的raw length/ObjectHash，再核对Executable字段、imports
子表和service子表摘要。它只检查这一个ELF，不代替manifest.check_objects检查其它对象，
不产生verified类型。读取结果的raw/declarations保持私有且不可替换，getter只返回值/只读借用，
避免调用方修改已解析字段后继续沿用原raw hash。

两种空集合的独立摘要向量：

```text
imports: e55812ebbbc1019d40bbbe0b2f13b331dca47b45c2a04c684bd5749fb0887684
services: ebbd52a281be4671003699a3b61e04637ea14c49e15d45aee21cca63868e61cd
```

## 符号门的下一步

本次固定的是notes声明，不以非零symbol_version_set_digest完成符号验证。临时§81采用最小
明确边界：首个跨包Native符号profile要求undefined imports具有标准symbol version，并由
VERNEED.vn_file唯一对应一条DT_NEEDED；不允许重复DT_NEEDED名、无版本跨包undefined或weak
undefined通过全进程搜索补齐。单个ELF自身符号仍按自身定义处理，不强制内部静态符号版本化。

这使标准ELF已有信息足以确定直接edge，不新增符号到slot的第二份字符串映射。若真实consumer
需要unversioned/weak导入，应另行固定其明确语义；当前保持拒绝。逐符号canonical投影与
dynamic/version/type/size/visibility字段核对现见[native-symbol-requirements v1](native-symbol-requirements-v1.0.md)。
host三种relocation前置检查和[AbiContract内容schema](content-abi-contract-v1.0.md)已分别落地；
完整relocation语义、TLS布局及实际ABI/profile准入仍开放，符号字段匹配不代签这些门。

## 同一包的联合self内容核验

`packaging::native_elf::check_package_contents(manifest, objects)`将上述读取器与symbol、load recipe、
content ABI检查组合起来。objects必须是按manifest Objects ordinal排序的完整不可变slice，
数量必须exact；多给对象也拒绝。先检查全部raw对象hash/length及interface/ABI self契约，再
逐Executable取其object ordinal，从同一raw bytes读取notes和load recipe，不允许调用者分别
传入来自不同ELF的已解析片段。

每个对象必须通过：note/manifest字段与requirements全等、实际dynamic symbol摘要与imports
note全等、当前host load recipe几何/重定位检查、Entry role与PIE entry存在性相符。要求契约
按note中完整ABI digest从self AbiContract对象取出，实际imports使用其原DtNeededOrdinal，
不能拿note列表位置或DependencySlotId当ordinal。每个RuntimeCode export的每个masked成员
都必须实现该export的契约全集；Resource不进入Native符号检查。

该入口只处理所有executable variants均为Native的包，遇到WASM返回UnsupportedFormat，
没有省略检查或fallback。合法的多格式包以后必须由完整quarantine dispatcher逐格式检查；
当前helper不改变Native/WASM一等公民的架构约定，也不允许先跳过一个variant就promote整包。

返回Ok只表示这些self事实一致。unknown非零target/Native/loader/ABI/derived profile依旧只是
声明；完整profile/ABI实现、provenance验签、provider图选择和实际MM封页均未由它证明。
它没有verified-package类型、PackageRevision发布或NativeLoadPlan权威。

`tests/fixtures/native-content`包含一个真实consumer、两个provider及全部section headers
剥离后的版本，每个都有自身manifest和同一完整answer.contract。notes在最终链接前加入，
不是修改已生成ELF header。测试覆盖协调修改note、manifest与raw hash仍被实际symbol/entry/
export检查拒绝的情况。完整样本与重生命令见该目录README。

真实corpus入口为packaging/tests/fixtures/native-notes/build.py：用LLVM 22.1.8的assembler/linker
生成RV64 ET_DYN carrier，再用llvm-objcopy --strip-sections生成无section headers版本。
carrier只有ret和人工profile声明，不遵守完整应用启动契约，不是SDK程序或合法provider闭包。
测试验证真实链接输出的note位置、strip、截断/保留位/重复/缺失、对象hash与manifest声明对应；
带人工非空imports但缺动态表的变异样本只用于声明层测试，后续dynamic gate必须拒绝。
