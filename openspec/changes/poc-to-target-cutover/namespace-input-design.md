# Namespace完整静态输入

> 2026-09-09，4.2；补足namespace-authority-design与DataGrant v1的定量选择。
> 按用户授权采用推荐方案，取舍记入临时§100。运行期VFS、来源认证与撤销仍走原门。

## 同一份输入

每个普通namespace由同一checked DependencyBindings节点和StateBindings节点派生。组合时
核对完整self revision与workspace/optional user，而不仅比较PackageId或节点数量；没有
State的节点也须核对部署域。原始node序号只用于输入引用，不进入canonical namespace。
自身deployment声明键也只作组合与grant target核对，完整Assembly的表键另行承诺；不能
仅靠改声明名产生新的执行realm。真正作为grant target/source或ActionView来源的声明键
仍留在各自的完整binding中。workspace/user域始终保留，不能靠改名复制权限或资源账本。

根固定为app、bin、data、deps、mnt、safe、tmp七个只读虚拟目录，不允许增减或替换。app与
直接deps从content_mounts派生，safe从同一StateBindings派生。剩余输入是稳定部署声明键、
ActionView选择、DataGrant挂载、tmp额度和外部view完整描述；不接收另一张app/deps/safe表。

/bin保存当前workspace assembler的稳定部署声明键。visibility明确选择AllAuthorized或
有序的有限action声明键集合（空集合即不可见）；声明名按namespace所绑定的workspace/User
域解析，不搜索其它User的同名项。Named名称不要求存在于某一固定版Action表，具体见
[Native Action设计](native-action-design.md)。每次lookup仍受当前授权，并读取当前
AssemblyHead。名称集合可以包含当前尚未发布的action，它是可见性上限，不是Action表。
不编码action entry/provider或当前AssemblyHead，避免把动态目录反向嵌入实例身份。

/tmp规则在本profile固定为activation-private、可读写、支持目录/文件/symlink、NX；不新增
可配置的权限矩阵。显式max_bytes与max_entries均非零，或均零表示空只读根。字节额度是
文件logical length与symlink TargetText之和，目录及文件/link节点消耗entry额度；底层
metadata/实际resident内存另受同一部署资源预算，不能靠logical quota向SYSTEM借资源。
增长/创建先预留额度，缩小/unlink仅在原对象及in-flight引用终结后回收；退出清理由原
activation lifecycle完成。这些运行期事务尚未实现，静态输入仅检查额度的规范形态。

/data输入用typed owner与owner下的相对路径表示位置，显示alias是另一份显式owner映射。
Workspace owner仅对应当前workspace的@workspace；User owner通过完整(workspace,user)
映射到唯一alias，alias不能以@开头。完整Namespace包含alias，相关实例投影用typed owner
代替该显示段，保留其它路径、grant与权限。未使用alias不进入当前namespace选择。
文件grant可成为文件binding，不能宣称目录；data/mnt不默认为owner整树。

/mnt输入明确单个binding名称、原owner/charge及grant。外部volume和share统一从原VFS
provider取得窄File/Directory访问授权，不新建kernel VolumeHandle。来源实际是volume/
share的事实必须由provider认证，静态名字和DataGrant合法性不证明其存在或许可。owner与
charge保持原来源，接收者不因挂载变成owner。全部原授权、权限、lifetime进入选择。

## 外部view的完整描述

本profile的导出view是VFS provider发布的静态grant-backed挂载视图。每个view声明稳定
provider workspace/key、非复用的view object名字、owner与charge，并提供全部静态挂载。
一个挂载是规范绝对path与Object或View目标：Object保留完整DataGrant和charge；View
还固定所选子view revision，并指向输入中完整子描述。view目标的DataGrant必须是Directory，
其source/object/owner/charge与子描述一致。目录的动态entry和symlink文本不是静态view边。

Object表示由来源管理数据entry的叶目录/文件，不允许把具有未披露静态mount的对象伪装
成叶；激活时provider必须核对真实对象类型、view类别和完整revision。本地tag仅是选择，
不是caller自报的认证事实。View内部授权仍由各自来源处理，不能从描述中抽出另一个
subject/target的grant安装进当前进程；整个访问路径受每层grant ceiling及ResolutionRoot
约束，不能将父子rights作union。

表最多64个view、总计256个binding，单path至多1024 UTF-8 bytes、每分量至多64 bytes、
至多32个分量。沿用原bytes、无dot/dotdot/重复或末尾斜线/ASCII控制/DEL/反斜线的规则。
view内path严格bytes排序，拒绝重复和mount遮挡；空view合法。provider/key/object唯一，
索引仅供输入引用。允许DAG共享，任意cycle与缺失目标拒绝；Service环仍是另一张图。

每个view revision从完整本节点字段和所有有序mount计算：View边包含经相同算法计算并
核对的子revision，Object包含完整DataGrant bytes；按DAG从叶到根验证。摘要域固定为
`ScriptOS External Grant View v1\0`，长度编码避免拼接歧义。它是完整内容承诺，激活还须
由该provider认证，不能单凭host digest铸造授权；输入中任意expected digest必须与完整
子描述匹配。原始表序号不参与编码，静态源身份保留共享关系；同一source不可重复定义。

完整root namespace消费同一个checked外部view集合，并核对直接授权的subject/目标部署。
外部view的内部grant不是当前进程的initial CAP，不能据此跨域取权。完整namespace与相关
投影必须包含本节点实际引用的全部选择；没有引用的外部view不影响本节点实例。完整
Assembly仍需认证并承诺整张装配图，不能仅用这些投影替代realm/initial CAP/资源输入。

## 实现与验证边界

host静态检查及canonical投影不发布NamespaceHandle、view object、grant或Action。完整
namespace外层wire、身份/Action/LoadPlan corpus、当前来源认证与持久发布仍须联合验收。
本设计不代签4.2。需验证：同源组合、七根覆盖、owner alias-only变化、无grant默认不可见、
file/dir分型、path冲突、完整child revision、cycle/DAG、表重编号、owner/charge/rights变化
进入投影，以及未知/失效来源不能由host成功恢复运行权威。

## Canonical投影布局

这是host输入分量，§122增加原字节的重验入口，仍不是独立磁盘manifest；完整Assembly outer schema负责
承载和版本。所有整数LE、字符串为u16 byte length加原UTF-8，无原生repr或索引截断。
Owner占17 bytes：User=1或Workspace=2的u8 tag、workspace u64、user u64；Workspace时user为0。

External View本节点body顺序为source workspace u64、source deployment字符串、object u64、
owner17、charge17、binding count u16；每条binding为path字符串和target。Object target为
`tag=1 + DataGrant208 + charge17`；View target为`tag=2 + DataGrant208 + charge17 + child32`。
child32须等于完整子描述计算的revision，不编码输入view ordinal。view摘要为上述域字符串、
body长度u64、body的BLAKE3。空表可用于没有外部挂载的namespace，不表示任何已授权来源。

Root namespace body依次编码：

1. schema u16=1、display u8（完整=1、相关=0）；workspace u64、user presence u8及user u64。
2. assembler deployment字符串、visibility u8（AllAuthorized=1；Named=2后接count u16及
   有序名称字符串）；没有独立Action表、当前head或caller声明的授权摘要。
3. tmp max bytes u64、max entries u32；UserAlias count u16与逐项Owner17及alias字符串。
   相关投影的alias count恒为0；data后文始终按完整owner和相对path排序，不按显示名重排。
4. content mount count u16；每项mount path字符串、PackageRevision32、object count u16；
   每对象为manifest index u16、kind u8、原path字符串、byte length u64、原hash32。
   同一checked self/直接export的完整成员保留，read不隐含execute。
5. state projection byte length u32与原StateBindings投影全文；scope规则固定映射safe两支。
6. data count u16；每项Owner17、owner-relative path字符串、完整target。绑定整个显式owner
   根时relative path为空；根之外不允许空分量。owner必须与target grant owner相同。
7. mnt count u16；每项单binding名称字符串与完整target。data+mnt合计最多256项；显示alias
   最多64项，Named action visibility最多64项。原顺序必须canonical，不默默排序修复坏输入。

七根名称与/tmp私有RW+NX、/bin Action-only、/app/deps只读及data/mnt来源根规则由schema
固定；不提供可重绑定字段。直接data/mnt的subject须为本次声明user、target须为本workspace/
deployment；user=None可构造无DataGrant的workspace namespace，不发明Workspace principal
或默认group授权。静态检查中的user声明仍须由实际admission绑定，不能自报UserId取权。

当前实现为packaging::namespace_bindings与external_views；StateBindings保留已checked来源
摘要及域用于组合核对。来源/view/object generation/epoch的运行认证和外层Assembly尚未完成。

## 从完整投影重新构造namespace（临时§122）

`NamespaceProjection::parse(bytes, external)`只接收既有v1、display=1的完整投影。相关
投影缺少显示选择，不能充当导入格式。每个字符串先核对长度和UTF-8，计数在分配前
受原容量限制；全部字段完整消费，未知tag、截断和尾随bytes拒绝。按现有各字段上限
推得总长最多5,358,429 bytes，不改变任何单项容量，也不复制原始对象内容。

导入分两类字段。ActionView、tmp、alias、DataGrant、data/mnt位置是实际选择，要恢复
到原typed输入；content mount/object段则只作有界结构读取，不能根据其中的hash、path
或对象序号建立包对象。`check`从同一个checked DependencyBindings重新派生这些字段，
最后整份namespace投影须与输入逐byte相等，原alias/order/overlap/recipient检查全保留。

View target没有持久host序号。parser按DataGrant的source workspace、source deployment
和object，在已检查ExternalViews中找唯一来源，再走原target_projection检查完整child
revision及owner/charge。外部描述重排后重新解析可以得到另一host index，但同一选择
字节不变；缺失、同名不同body、错误owner/charge仍拒绝。Object仍保留File/Directory
类型和完整授权选择，不因导入而把view隐藏为叶。真实provider仍须在admission认证类别。

状态投影从`state_projection()`原样取出。`StateBindings::check_projections`接收与实际
PackageInput逐node对应的完整投影表，按原`count:u16 + count*96`恢复选择，保留User/
Workspace、只读/可写、branch/schema和migration presence。仍调用原联合`check`核对
manifest对象、owner、schema、迁移entry/variant及重复写者，再比较全部canonical字节；
派生migration entry不能被blob替换，None也不能藏一个非零executable。

临时§124中NamespaceBindings保留实际root的checked StateBinding及派生migration entry，
替代原内部state blob；输出仍调用同一个96-byte记录encoder。NativeCapabilityBindings
在单项namespace来源核对后，联合比较全部实例的ReadWrite BranchRef，不允许分别构造
StateBindings来绕过单写约束。不同namespace可来自不同部署域的状态检查，包graph无需
为了这个核对复制node；同node的不同entry也按实际branch计数。没有新状态对象、共享
证明或持久格式。只读共享不等于schema兼容、branch认证或实际lease，后者仍由激活事务核对。

`NamespaceProjection::check`面向ordinary Native，显式接收外层node与既有Deployment，
要求workspace/user与blob相符，再用外层key构造原输入；这不是由namespace自报执行域。
自身key原本就不在该投影里，仍由外层声明绑定，真正出现于grant target的key必须一致。
通用workspace namespace的user=None形态保持原构造器语义，不通过这个Native入口执行。
返回值借用解析对象及其原bytes，不能在bytes释放后留下悬空名字。

外部view的完整描述与包原始对象仍须另行取得并核验；这一步没有生成NamespaceHandle、
branch lease或grant权限。完整Native初始CAP/realm/资源字段导入、每workspace Assembly
外层及发布来源认证继续接线，不以这两个分量的导入成功代签4.2。
