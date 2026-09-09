# C4 ordinary manifest：完整内容声明与装配身份

> 2026-09-09设计稿，属于tasks 4.2。内容/服务requirements子表已有定量规范，本文固定完整
> manifest的字段归属与验证次序；外层wire现由[package-manifest v2.0](../../../docs/interfaces/storage-formats/package-manifest-v2.0.md)固定，
> 临时§136已完成Native note/符号投影、内容ABI声明、联合self及完整静态identity corpus，
> 不能作为promote成功或C4 runtime开窗的证据。未决按用户授权推荐，记录见临时§78。

## 一个包，多个内容特征

manifest描述一个logical PackageId的一个PackageVersion及其完整不可变内容，不能用包类型枚举
把它压成“应用/服务/资源”三选一。以下是同一manifest的表，不是新的服务或授权对象：

| 表 | 必须固定的自身事实 | 不由本表决定 |
| --- | --- | --- |
| Package | logical PackageId、三元组PackageVersion、manifest schema | 已验证发布者、trust epoch、部署主体 |
| Objects | 包内路径、原始内容hash与byte length、内容分类；相同bytes可有多个路径 | raw-store object number、cache位置、设备地址 |
| Executable variants | self object、Native/WASM格式、目标语义/required features、entry/ABI/runtime-loader要求、derived-artifact policy | 本次选中variant、实际runtime provider、VA/stack/resources |
| Entrypoints | 包内entry name、EntryContractId、候选variant集合、可选Ready contract | `/bin` alias、ActionHandle、ProcessId、授权 |
| Exports | 包内export name、RuntimeCode/Resource种类、ABI contract、exact self成员或variant集合 | 哪个consumer获权、`/deps` alias及传递依赖可见性 |
| ProvidedInterfaces | InterfaceId、exact revision、完整interface contract、提供该接口的entry | Endpoint、registry key、effective invocation policy |
| ContentRequirements | 已固定的slot/PackageId/version/ABI/symbol/optional/pin表，以及slot到consumer-local alias的声明 | exact provider/export |
| ServiceRequirements | 已固定的InterfaceId/exact revision/whole contract表 | provider instance、realm、授予的operation集合 |
| State declarations | safe scope、schema对象及迁移entry要求 | UserId、实际SafeBranch、write lease、迁移提交 |

Metadata、license、图标等作为分类明确的普通Objects，字节和路径仍进入revision；不建立能
静默影响语义的额外JSON manifest。包内路径保留生态布局，系统不得靠路径后缀猜可执行性。
Objects中hash/length绑定原始ELF/WASM bytes；ELF metadata、load-ready image与预重定位页不替代
原始对象，也不写回manifest形成循环。

同一对象可具有多个已声明的内容特征，例如一个ELF既有入口又提供RuntimeCode export；具体
loader profile必须允许对应角色。不能因“Export”或read权限就允许执行，RX映射仍由已锁定
Action/LoadPlan决定。一个export可以选择同一契约的目标variant；选型必须在装配阶段唯一，
歧义直接拒绝。Resource export应能表达多对象子树；不能为C4只需少量数据而把完整manifest
缩成单文件资源格式。

## 三种名字不合并

Objects的包内路径、Entrypoints的entry name、Exports的export name分别由各自表解释。
ContentRequirements.slot在同一包内标识约束，consumer-local alias只用于`/deps`投影；
ELF DtNeededOrdinal和SONAME只是单个ELF的链接索引与名字。它们必须有明确交叉引用，
不能以字符串相同自动等同。ServiceRequirements则按InterfaceId匹配，不借用这些名字。

所有表的排序、重复项、路径编码、引用范围、不可达对象/表项规则必须由外层wire固定，
不能让producer自行决定是否normalize。禁止外部路径、`..`、环境变量、宿主路径或文件系统
枚举顺序进入内容解释。manifest只引用自己的Objects和requirements，不内嵌可跟随的provider图。

## 接口契约必须与部署预算分开

现有`InvocationPolicyRuleProfile`是完整effective规则；其304-byte编码包含资源预算与deadline。
直接将该编码作为ProvidedInterface会使资源调配改变PackageRevision，违反IPC §2.16。
本轮不修改C3/kernel已有规则，也不通过填零budget制造“接口专用profile”。

完整interface contract现由[interface-contract v1.0](../../../docs/interfaces/storage-formats/interface-contract-v1.0.md)
和shared codec固定：机器operation表与每操作十个length-bounded UTF8栏目共同进入摘要。
固定栏目避免丢失业务声明，但格式检查不证明文本与实际provider行为一致，也不解释授权表达式。
它包括两层事实：

1. 可机械核对的transport结构：InterfaceId/revision，按operation/mode/call-kind排序的完整操作集，
   request/reply形状、inline/descriptor边界、逐位置HandleType、transfer与结构grant上限。
2. versioned业务协议：字段/错误语义、operation units的解释、deadline/cancel和幂等/重放行为、
   stream credits、required rights与审计分类。没有stream的协议明确声明无stream；Send不能被
   偷换成有Reply的操作。完整bytes需有固定schema，不能仅有一个未经核对的任意digest。

bulk terminal disposition虽然现在存放在effective decision中，也影响buffer custody的协议语义，
因此须在接口契约内固定并要求最终规则相同，不能允许部署策略任意改变归还/撤销行为。
CPU/内存/I/O、outstanding、实际call deadline、系统级delegation ceiling和初始授权属于Assembly。
接口的grant结构上限只限制可表达集合，不能要求assembler扩大调用者现有权限。

ServiceRequirements v1采用mandatory、exact revision与whole contract，不引入operation子集或
optional服务的缺席协议。同一InterfaceId/revision但不同canonical contract属于不匹配，不能
凭版本号相同通过。签名/发布者信任由provenance及policy独立核对；纯parser不产生verified事实。

## Native声明的闭合

每个Native对象独立携带ABI和imports note，并与manifest的同一对象记录/包级slot交叉校验。
同一个包有多个ELF时，局部DtNeededOrdinal不必相同；复用slot必须核心record逐字相等。
Package Store核对raw ELF、PT_NOTE及dynamic facts，不能相信producer预填的symbol摘要。

最终外层必须能承载Native主程序与RuntimeCode的完整需求：目标/ISA、Native/Kernel/Startup ABI、
link/load policy、entry/Ready contract、imports和derived-artifact policy。WASM保持独立format/
runtime profile；尚不支持的profile必须拒绝，不能退化为Resource后又允许Action执行。
C3 frozen root载体不因此自动成为ordinary Native ABI v1。临时§81修订专用OSABI方案：固定
0/0头，以必需的NT_SOS_ABI/IMPORTS和manifest核对区分ordinary契约；不为标记维护LLVM分支。
custom target/linker、notes、producer及validator仍须按NATIVE-1同一契约闭合，不接受0/3双口径。

必须补齐的符号规则包括无版本undefined symbol如何关联直接依赖、重复直接定义的歧义处理、
weak undefined/hidden version、symbol type/size/TLS及relocation用途约束，以及没有imports时的
canonical空集合。不能只hashDT_NEEDED字符串或拿host构造的非零值代替真实ELF解析证据。

## 自身身份与已选择闭包

ordinary PackageRevision现由package-manifest v2.0的唯一canonical manifest承诺全部self facts：

```text
BLAKE3("ScriptOS Ordinary PackageRevision v2\0"
       || u64LE(manifest byte length)
       || canonical complete manifest bytes)
```

manifest内的每个ObjectHash/byte length必须在promote时对实际原始bytes重算；v1固定BLAKE3、
`ScriptOS Package Object v1\0`域、u64长度及完整raw bytes，不能由producer选择算法或复用
raw-store的分页ObjectId。manifest里的完整interface/ABI/state contract若以对象
引用存放，必须是self Objects中的exact内容，并由其专用schema验证。这样无需再次把全部大
对象bytes复制进revision preimage，也不能只核对manifest摘要就把缺失对象标为ready。

logical PackageId、PackageVersion、路径/分类、entry/export/runtime语义、声明式revision pin和
requirements都进入自身身份。BuildProvenance attestation、构建路径、compiler命令、signing key、
trust epoch、chosen provider、workspace/用户、grant/resource、BootGeneration不进入。
不同provenance可以支持同一self revision；信任结论变化不改变原始bytes或revision。

装配图使用本地节点引用表达已选择的provider；它不能把live PackageInstanceId、ActionHandle或
Endpoint值写进PackageRevision。PackageInstanceId仍由exact workspace/subject authority本地分配，
不截断任何digest，也不能从磁盘读到一个整数就恢复其授权意义。实际kernel的
`lifecycle::AssemblyRevision`同样是非零u64局部名字，不是下文持久图的完整摘要；activation必须
维护已提交图与exact generation内局部名字的认证关联，不能新增disk整数直接admit的旁路。

AssemblyRevision的canonical输入固定PackageRevision节点、全部Content/Service/RuntimeBindings、
entry variant选择、state/namespace及capability/resource/realm策略。它不含自身摘要，也不含反过来
引用SourceAssemblyRevision的派生NativeLoadPlan或live ActionHandle。Action声明可以按本地节点/
entry/选择引用编码；已签发ActionHandle只消费已提交装配，不能反向决定装配的hash。

增量reconciliation要求不相关子图不因整幅AssemblyHash变化而重新建立PackageInstance。
因此instance的相等性核对其实际相关exact closure及策略投影，不能简单hash整个AssemblyRevision。
canonical图的节点命名、闭包投影及服务循环处理仍须连同外层identity corpus定稿；不以递归
“hash provider instance，再hash consumer instance”实现可能有环的图，也不为hash方便禁止
原本合法的相互ServiceRequirements。ServiceBindings有环与启动Ready顺序是不同问题；
需要互等Ready的循环必须由明确startup contract处理，不能从“图可编码”推导“任意启动环可运行”。

### 当前实现的依赖投影

`packaging::dependency_bindings`先核对全部输入的完整self对象、当前Native支持profile及显式
epoch/roster下的provenance，再核对调用方给出的全部Content/Service选择。它不搜索provider，
也不产生PackageInstance或执行授权。每个Content slot、Service InterfaceId恰有一条选择，
分别按`(consumer node, slot)`和`(consumer node, InterfaceId数值对)`严格排序。
optional Resource也必须显式记录absence；缺一条record不表示缺席。

Content选择绑定exact provider节点与export，核对logical PackageId、版本区间、非零revision
pin、种类及完整ABI contract摘要。RuntimeCode还必须选择export集合中的一个Runtime executable，
逐consumer executable的局部DtNeededOrdinal检查真实直接provider符号；Resource绑定整个
export object集合，不允许再指定一个executable或隐藏地裁成单文件。Service选择核对exact
InterfaceId/revision/whole contract以及ProvidedInterface所指entry中的executable variant。
服务节点可以互相依赖；是否实现了声明的操作、如何完成Ready和实际授权仍需后续运行机制。

从指定root做BFS，按Content slot在前、Service InterfaceId在后的边顺序分配局部序号。
同一节点第二次到达只写引用，保留服务环和共享关系；原始输入node序号不进入投影。
无关节点不进入root投影，但输入中任何包或选择无效仍使整个check失败。相同revision的两个
显式节点不自动合并；该层不能判断它们的部署policy是否允许共用一个实例。

依赖preimage使用小端整数：先写u16可达节点数，各BFS节点写32-byte PackageRevision、
u16 Content条数、u16 Service条数；随后依次写两类边。Content边为u32 slot加8 bytes选择：
absence全零；present为`u8=1, u8=0, u16 provider局部序号, u16 export, u16 executable`，
Resource的executable哨兵为65535。Service边为InterfaceId的两个u64、u16 provider局部序号、
u16 ProvidedInterface索引、u16 executable、u16保留零。当前host检查上限64节点，每类最多
4096条边；不是ordinary系统总包数限制。它是检查后产生的preimage，无外部导入/解码路径，
不另建一种持久Assembly格式。

`dependency_digest`为BLAKE3(`ScriptOS Dependency Projection v1\0`、u64 preimage长度、
完整preimage)。**它只是依赖分量**。ordinary NamespaceRevision、resolved StateBinding、
realm、完整initial grants/resource policy及entry/action选择尚无联合canonical输入，现有304-byte
单条InvocationPolicyRuleProfile不能替代这些内容。后续须把真实输入纳入完整identity corpus；
不能拿该digest直接作PackageInstanceId、AssemblyRevision、Action、LoadPlan或cache key。
相同self的第二份合法provenance不改变依赖投影，但每次验证仍消费当前epoch/roster。

完整policy分域、`/bin`当前视图与旧Action pin、safe head和branch分离、节点声明键及实例
reconciliation约束见[assembly-identity-design](assembly-identity-design.md)与临时§90。
这些设计继续指导完整codec/corpus，依赖投影不因此升级为完整身份。

## 4.2 验收怎样证明

完整corpus至少包含一个真实Native consumer、两个满足同一声明的合法provider闭包、可验证的
self objects/manifest/ELF notes，以及支持同一consumer revision的detached provenance。
两次选择保留consumer self revision/provenance，改变exact binding，并核对instance投影、
AssemblyRevision、已签发Action所引用的闭包、NativeLoadPlan和binding-sensitive cache key。
不能给任意随机hash分别拼两遍就声称两个closure合法，也不能把manifest parser当resolver。

同时覆盖资源、服务、state、entry/export/runtime多特征包，引用缺失/重复/交叉不一致、provider
版本/ABI/symbol/pin不满足、服务contract错配、部署预算变化不改self revision、self契约变化
必改revision、无关subgraph不替换现有instance，以及选型失败不执行Native/WASM fallback。
外层规范/codec、interface contract、Native投影、身份图与这些corpus全部闭合后才能勾4.2。

## EntryContract完整描述引用（2026-09-09，临时§104）

外层manifest已升级v2，每Entry的contract_object指向同self Metadata，完整对象hash/length
和描述ID在现有check_objects路径核对；同ID多Entry须相同描述，未引用Metadata不扫描。
具体规则见[EntryContract设计](entry-contract-design.md)及manifest v2 Entries表。
Native notes/StartupData的16-byte ID保持命名作用，不能替代描述原始bytes或Assembly实际授权。

## 4.2当前完成边界（临时§136）

4.2的manifest/requirements/self和canonical身份链设计门已完成。真实full/stripped
consumer各自保持同一manifest/ELF/provenance，两份合法provider选择从完整checked图
一路导入SOSNSEL1/SOSWSEL1，再重派生Action与SOSNLDP1/cache；跨provider混用另一份
合法记录也会拒绝。字段、图关系与证据矩阵见[装配身份设计](assembly-identity-design.md)。

这里核对的是已签发Action将引用的静态source/目标选择，不是实际签发或启动证明。
4.5仍须联合投影十一根实施窗口，真实Package服务、Assembly发布/activation、当前source
授权及用户Action/StartCommit在原后续阶段实现，不从磁盘摘要恢复kernel局部名字。
