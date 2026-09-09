# Ordinary EntryContract：结构先于授权

> 2026-09-09，4.2；推荐裁决按用户授权记录到临时§103。
> 普通EntryContract结构、manifest v2引用和ServiceClient装配检查已实现；完整initial CAP联合门仍须接线。

## 权威与输入

Native ABI §4.4已规定EntryContract静态固定每个必需(target_slot, HandleType/interface)，
但当前StartupData只带非零16-byte ID，C3的固定root槽表不适用于普通程序。本次定义
无分配的shared EntryContract v1 codec，复用现有HandleType/Startup ABI。没有新registry、
runtime handle或跨库全局服务查找表。

EntryContract是包的启动结构声明，包含ID、槽位/类型/用途/可缺席性、Endpoint完整接口
身份和env key allowlist；不包含provider选择、实际rights、operation budget、deadline、
delegation、charge或grant来源。后者仍由Assembly及激活时的当前授权决定。不能从一个
已签名package或一个合法EntryContract推导任何启动权限。

ID仍是16-byte契约名字，不是截断的内容授权摘要；完整bytes由自身manifest对象hash及
Assembly引用承诺。同一ID的冲突描述在完整装配中必须拒绝，不能让ID相同掩盖槽位差异。
manifest v2复用Metadata作为immutable carrier，以明确的entry→对象引用检查同一self；
不能扫描magic、按文件顺序或猜路径找描述。schema升级和实际样本迁移见后文§104，
描述格式与self通过不表示通过初始CAP门。

## 槽位与服务

每份契约最多32条槽位描述，按target_slot严格递增且不重复。slot只受既有24-bit raw
slot编码约束；当前目标HandleTable实际容量还要由admission核对，声明不预留物理容量。

用途枚举固定：ProcessSelf=1、Namespace=2、StandardInput=3、StandardOutput=4、
StandardError=5、WorkingDirectory=6、ServiceClient=7、ServiceProvider=8、EntrySpecific=9。
前六种用途每种至多一次，类型分别必须为Process、Namespace、ByteSource、ByteSink、
ByteSink、Directory。ProcessSelf与Namespace各恰一条且必需，保留七根namespace和自控制
句柄的统一启动结构；stdio/cwd可以没有声明或声明为可缺席。

ServiceClient/ServiceProvider必须为Endpoint且必需，可有多个相同接口的不同槽；由Assembly
显式绑定来源，绝不按InterfaceId自动合并。EntrySpecific可声明其它已定义的HandleType，
其真实可转移性和授权仍由initial grant gate检查，格式合法不豁免一次性/系统专用限制。
所有Endpoint槽必须携带非零InterfaceId、exact revision和whole contract digest；其它type
这三项必须全零，类型自身的操作schema继续由当前Kernel ABI唯一规定。

Assembly须将所选NativeCodeClosure的每个Service use显式关联到匹配的初始槽。多个use
共用槽必须证明同一provider/完整effective policy/来源授权；不得把不同grant做union。
每个mandatory use都需覆盖，未选Service不会因为包里存在声明而获得初始CAP。
RuntimeCode没有私有HandleTable；entry实现按其ABI显式把宿主handle传给库。不能在装载时
注入另一个provider进程的CAP，也不增加隐式GetInterface或可变slot resolver。

## Environment

模式NoEnvironment=1时key表必须为空；Keys=2表示需要Environment Service产生的EnvBlock，
可选择空allowlist（它仍与NoEnvironment不同）。最多64个key，每key 1..64 bytes，ASCII
`[A-Za-z_][A-Za-z0-9_]*`，按bytes严格递增，无case-fold/normalize/trim。这里固定的是
可见键集合，值和当前revision不进入包契约。EnvBlock/provider实际来源、key投影、大小和
seal须由原ENV/Startup gate核对，codec不替代它们。

临时§109将ENV持久规则接入Native组合：每个部署显式选择NoEnvironment，或CallerView
及canonical可见key子集、1..=256KiB EnvBlock上限。两种模式必须与EntryContract一致，
空key子集仍要求ENV服务；key是允许范围而非必填配置。实际EnvView、generation、revision、
values和mapping只属于本次Launch及seal，不嵌入Assembly身份。旧Action可以接收新Launch
显式提供的view，但继续使用旧key/容量约束；同Launch重试不能偷偷重读新base。完整EnvBlock
内容codec、服务签发/撤销、MM seal及ENV-1仍待运行接线，不拿静态策略代签它们。

## v1 canonical bytes

全部整数LE，header64 bytes：magic `SOSECTR1` @0，schema u16=1 @8，header u16=64 @10，
exact total u32 @12，contract ID16 @16，KernelABI u32 @32，StartupABI u16 @36，slot count
u16 @38，slot record bytes u16=64 @40，env mode u8 @42，reserved u8=0 @43，env key count
u16 @44，reserved u16=0 @46，key table byte count u32 @48，reserved12=0 @52。
KernelABI与StartupABI必须等于现有shared常量，不另设协商或fallback。

随后每slot64 bytes：target_slot u32 @0、HandleType u16 @4、purpose u8 @6、presence u8
@7（Required=1、Optional=2）；InterfaceId两u64 @8/@16，revision u32 @24，reserved4=0
@28，contract digest32 @32。全部槽后是env keys，每项u8 length后跟exact ASCII bytes，
无padding，必须用完声明key bytes。最大64+32×64+64×65=6,272 bytes。

unknown tags、非零保留字段、零ID、越界slot、重复用途/slot/key、非法type/purpose组合、
Endpoint缺失完整接口身份、非Endpoint携带接口身份、长度/计数不一致全部拒绝。
encode先预检，失败零写入、成功不改尾部。parser只借用原bytes；没有独立内容hash域或
第二份运行时handle vector。Startup header结构核对只检查契约ID与env模式，不代签CAP、
env key内容或MM seal。

## 接线门

包内明确引用和完整self校验已由manifest v2实现，跨self冲突及ServiceClient覆盖见下文
§105。下一步必须补来源grant、其余槽位、realm和资源的联合授权，再接实际InitialHandleTable
staging及Startup/Env消费。未知描述或引用不完整不能用户启动。host检查不关闭4.2，也不
更新C3 root协议或已冻结工件。

## Manifest v2明确引用（临时§104）

ordinary manifest升级为`SOSPKG02`、schema=2，PackageRevision域同步为v2；不保留v1
fallback。Entry固定128-byte记录保留布局，在原reserved的offset4加入u32
`contract_object`，offset2..4仍须为零。引用必须指向同self的Metadata对象，长度在
EntryContract codec范围内；每个Entry都有显式引用，包括共用Executable的多个入口。
所有variant的16-byte ID仍须与Entry相同，完整对象内容检查再核对描述ID。

同一self内，相同ID的Entry必须引用相同ObjectHash/byte_length（可以是不同路径的相同
原始bytes），不得给同名契约不同描述。跨self检查由下文§105接入已验证依赖图。
完整self检查对每个被引用Metadata执行EntryContract::parse，核对ID、原始长度/hash；
未引用Metadata仍是普通元数据，不扫描magic、不赋予隐式含义。内容callback只按原有
对象遍历读取一次，不二次读取可变来源。此检查自动被Native profile/provenance现有
same-object-slice路径消费，不增加可绕开的平行准入函数。

迁移同时更新所有ordinary生产者、独立golden和真实Native样本及detached provenance。
Native ABI note/StartupData ABI本身不变，库包无Entry时不凭空增加启动描述；C3格式和
冻结工件不属于ordinary manifest迁移。测试样本的描述只声明真实使用的结构，不能把
格式检查声称为entry实现按槽消费或kernel授予CAP的运行证据。

## ServiceClient装配检查（临时§105）

[Native服务绑定设计](native-service-bindings-design.md)将完整描述接入同一已验证依赖图。
图内所有Entry的相同ID必须对应相同原始hash/length，包括未选入口；描述仍从明确对象
引用读取。所选Native代码闭包的每个Service use恰好映射一个ServiceClient槽，每个此类
槽至少有一个use，独立委托Endpoint由EntrySpecific表达。

共享槽要求相同provider节点、ProvidedInterface和executable选择；完整接口三元组及全部
operation候选/资源上限均核对，保留原始输入与effective规则。此检查不满足ProcessSelf、
Namespace、ServiceProvider或EntrySpecific授权，也不证明共享来源grant允许这些use。
这些输入仍须在完整Assembly与activation中核对，不能直接拿检查结果安装初始CAP。

临时§106进一步要求客户端显式选择provider接收槽：从选定ProvidedInterface.entry的
EntryContract核对该target_slot的ServiceProvider用途及完整接口，不能借用另一入口的
声明或把record ordinal当slot。这个来源选择不创建Endpoint、不授予Invoke，也不代替
完整provider授权规则；其它初始来源及运行接线见[来源设计](initial-capability-source-design.md)。

临时§107已将全部槽选择与同图服务/namespace组合：Required不可禁用，Optional允许显式
禁用；core、provider/client、调用者转交和持久grant的来源类型分别检查，命名对象须匹配
完整type/interface。Deployment明确普通User域，source名字不作授权证明；真实producer、
来源授权和InitialHandleTable安装仍按[来源设计](initial-capability-source-design.md)推进。
