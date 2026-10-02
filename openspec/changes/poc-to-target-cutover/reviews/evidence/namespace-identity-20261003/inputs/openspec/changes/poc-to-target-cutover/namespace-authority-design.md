# Namespace装配输入与DataGrant撤销

> 2026-09-09，tasks 4.2。按用户授权采用下列设计，取舍记入临时§98。
> 本文补足完整namespace编码的语义前置；尚无VFS运行时、持久grant表或新用户启动证据。

## 固定视图不等于固定授权

`NamespaceRevision`固定挂载关系，DataGrant决定其中的数据目前还能不能访问。
进程拿着旧namespace，不意味着撤销以后仍能打开文件；反过来，撤销也不需要改写每个
进程的namespace。旧binding可以保留，但解析到它时必须经过当前grant检查。

这两件事分别由原来的owner处理：workspace assembler提交namespace选择，数据的VFS
provider持有并检查自己签发的grant。Identity只提供主体/成员事实，不替每次文件访问
在线仲裁；PM不保存第二份数据授权表，也不新增SYSTEM grant service。

本文沿用D108的两种ResolutionRoot：从进程NamespaceHandle发起的解析以固定namespace
为根；直接委托的窄DirectoryHandle以授权子树的synthetic view为根。同一底层对象可以
有两种访问来源，但两种handle不能互换或合并权限。子handle须保留原root，显式收窄
只能取当前已认证可见子树，不能按接收者的ambient namespace扩权。

## 持久选择与本代证明分开

装配不能只写一个任意`DataGrantDigest`，也不能把当前RawHandle写进磁盘。完整选择至少
保留以下字段；字段名表示现有概念的声明，不在这里另建一套runtime object。

| 选择 | 持久装配中保留 | 激活/访问时必须核对 |
| --- | --- | --- |
| grant来源 | 签发provider的稳定部署引用、完整owner域、该来源内不复用的grant名字 | 本代provider、当前grant状态及可信来源 |
| subject | typed PrincipalRef与允许的目标workspace/部署范围，M1只接受direct User | admission绑定的真实UserId、workspace membership与部署关联 |
| resource | File或Directory分型、provider域内稳定对象名字；Directory还含授权子树根 | 当前对象generation、kind、owner和security boundary |
| operations | 对完整文件/目录接口逐项选择rights；read/list/readlink/write等不互相暗示 | 来源grant允许的完整operation集合及实际调用规则 |
| 派生规则 | 是否允许派生目录/文件/流、可委托深度上限和保持/收窄ResolutionRoot规则 | 实际父链、接收者域、剩余深度及当前授权 |
| lifetime | 来源是显式持续授权，还是每次激活必须重新取得的session授权；选择的有限使用时长上限 | 当前ClockEpoch/deadline；持续来源本身仍有效，session来源不得重放 |
| binding | 挂载位置、解析来源、所选访问/派生规则 | 同一namespace与grant的发布重验 |

对象名字由对应VFS provider分配并认证，不是raw-store object offset、inode、path hash、
名字字符串或SealedObjectHandle。后续wire须固定这些typed名字的编码，不能先使用任意
32 bytes占位并把corpus通过当成来源认证。File授权不能被写成目录挂载；文件重定向可以
直接派生窄ByteSource/ByteSink，不要求它出现在namespace中。

grant来源的subject/resource/最大权限不允许原地换成另一份授权。收窄/委托产生来源可追溯
的子授权；扩大或改目标需要新的明确授权选择。revoke使该授权及其派生链失效，之后重新
授权使用新名字，不能清掉旧tombstone或绕回旧epoch。这样旧Assembly即使被rollback选回，
也不能把撤销的名字解释成新grant。

持久装配保存的是选择与限制。grant当前epoch、撤销状态、当前provider/Endpoint generation、
AbsoluteDeadline和本次查证的policy revision属于激活/访问事实，不进入代码实例的持久
相等性。相同装配可以因为当前来源失效而启动失败；不需要为了表示失败再构造一个新实例。
来源允许范围收窄以后，如果已选规则不再满足，整个相关candidate拒绝；不能运行时悄悄
删掉某项rights并继续声称仍是原完整policy。持续授权是原授权记录明示的生命周期，不是
重启时自动续签session grant，也不是从旧ClockEpoch推导新的有效期。

## 七根必须由同一份选择派生

| 根 | 唯一来源 | 进入完整namespace的内容 |
| --- | --- | --- |
| `/app` | checked PackageRevision self | 完整对象集合、路径和entry类型 |
| `/deps` | checked直接ContentBindings | alias与完整所选export；optional None不产生alias |
| `/bin` | 本workspace assembler的ActionView | 稳定binding与完整可见性规则；不嵌入当前AssemblyHead |
| `/data` | 显式DataGrant选择 | owner、窄子树、位置、rights/派生/解析根与来源选择 |
| `/safe` | 同一节点checked StateBindings | `/safe/user`及`/safe/workspace`的owner/branch/schema/访问与迁移选择 |
| `/tmp` | 本实例activation临时视图规则 | 私有范围、明确容量/entry额度及访问规则；无当前tmp对象 |
| `/mnt` | 显式volume/share授权与视图binding | 原owner/计费域、完整授权边界与解析根；不能出现默认disk |

即使某根没有子项，七个虚拟目录仍存在；“空/data”不能表示用户的完整数据树。
`/app`、`/deps`、`/safe`必须从既有checked输入导出，不接收第二份provider、branch或alias
表。`/bin`只返回ActionHandle，不成为可读ELF来源；它的可见性规则必须说明完整允许集合
或已经裁决的规则语义，不能用未知digest代替。新lookup按原协议读取当前AssemblyHead，
返回handle随后pin exact版本；静态namespace不能反向引用自身所在Assembly摘要。

`/data`是稀疏视图。例如只授权某个project目录时，其上层目录只是只读的合成结构，不能
据此枚举owner未授权的其它内容。多个grant映射到同一位置必须拒绝；不做union权限合并、
“后出现的覆盖前一个”或靠路径最长前缀偷偷选择来源。不同位置可以引用同一对象，仍需
保留各自的来源、限制与ResolutionRoot，不因对象相同合并capability。

挂载path中的祖先容器与真正的mount分开。外部view组成图按显式binding边检查，DAG共享
可以保留，自环/互环及更深的静态cycle全部拒绝；ServiceBindings中的合法环不参与此检查。
已发布外部view若被引用，必须提供与其认证revision对应的完整有界closure供静态检查，
不能拿一个opaque view名跳过检查，也不能在检查后把其中一条边改指另一个view。
provider数据目录中的symlink文本不作为静态边；dangling/cyclic symlink留给有界D108解析。

同一candidate内不能以子mount遮挡另一项已挂载授权子树。上层合成目录可以容纳多个不重叠
子binding，真正mount下的内部目录由该mount目标负责。需要不同权限的稀疏子树时显式列出
这些子树及合成祖先，不先授权父树再试图在namespace中减权限。`/app`及`/deps/<alias>`内
尤其不能插入外部mount，避免把PackageRevision宣称的内容变成另一个目标。

## 名称与显示投影

持久binding路径使用长度编码的UTF-8 bytes，区分大小写，不做Unicode normalization、
case-folding、locale比较、反斜线转义或percent/URI decode。每个分量非空，拒绝`.`、`..`、
斜线、反斜线、ASCII控制字节与DEL；路径从`/`开始，无重复或末尾斜线。排序及相等性用
原bytes，parser不把不同输入悄悄规范成同一名称。Unicode组合/分解形式可以是不同名字；
前端可以提示视觉混淆，不能改变内核或provider判定的对象身份。

这些是持久binding的规范形态，不是运行期PathText预处理。D108中的`.`、`..`、相对/绝对
symlink仍必须逐分量解析，尤其不能先折叠`link/..`再查对象。TargetText原文继续遵守既有
4096-byte上限；有效link文本不保证目标名称存在或能被当前backend表示。

`/data/<username>`的显示名用显式`UserId -> alias`投影表替换，不能靠parser猜某段path
是用户名。`@workspace`是固定系统分量，普通用户alias不能使用`@`前缀；同一parent内alias
冲突直接拒绝。alias与稳定owner对应关系进入完整NamespaceRevision/Assembly；相关代码
实例投影把这一个被明确标记的显示段替换成typed owner，而其它path、binding、rights和
ResolutionRoot仍全部保留。只改显示alias可以复用实例，改owner/授权子树不能复用。

旧Action固定原NamespaceRevision，因此Identity rename不会偷偷修改已签发的Action。
新的装配可以选择新的显示投影；同名新UserId也必须建立新的owner/授权关联。用户名、
workspace显示名和host目录名都不能承担持久grant/object/deployment名字。

## revoke的线性化点与完成屏障

采用“禁止后续操作并回收访问路径”的语义，不采用“只禁止新lookup、已打开文件永久可用”。
一次revoke有两个要分开的事实：来源权威已拒绝后续授权，以及原访问路径已经全部收回。
它们复用现有operation完成/回收机制，不引入公开的另一类撤销管理服务。

1. 来源owner在同一grant mutation gate关闭新的操作准入和handle派生/发布。revoke与Open、
   Restrict、Duplicate、Delegate、stream派生共同重验父grant及epoch；不能先检查再离开gate
   发布不再有效的子handle。授权收窄也不能脱离原祖先revocation lineage。
2. Directory/File以及从它派生的ByteSource/ByteSink之后的新操作返回typed `GrantRevoked`，
   不能因为对象仍存在而继续读写。旧handle仍可Close并查询既有operation终态，不允许这些
   清理/完成查询附带新的目录枚举、文件内容或额外授权。终态查询只返回状态/count/receipt；
   原操作的结果数据交付仍归下面的屏障内事务，不通过这个查询旁路继续读取。
3. 尚未产生effect的pending解析、read/write/poll等待进入terminal revoked并唤醒等待者。
   已经线性化接受的操作保留真实结果：accepted bytes、已创建/截断文件和已提交写入不倒放。
   对部分I/O，报告已接受的count与未接受部分的撤销；不能伪称整个操作都没有effect。
4. Revoke完成屏障等待所有旧访问事务的结果交付/放弃、borrow/credit/buffer附件回收，以及
   映射撤销完成。屏障之前可能仍有已接受操作的copyback或最终业务提交；完成之后不能再
   通过该lineage产生读取、写入或新结果数据。结果只能有限保留并计费，不能无限挂住完成。

这里的“已接受”必须是相应文件操作协议公开的effect/commit线性化点，不是收到IPC、入队、
Begin返回或缓存过一次grant检查。多阶段持久写若已经进入不可撤销提交阶段，就按原
operation identity查询最后结果；超时、provider失联或reply丢失只能报Pending/Unknown等
已有分类，不能宣称revoke或写入已成功回滚。单次调用返回状态/accepted count与何时达到
业务durability属于完整VFS wire的后续联合门；不能把整个revoke屏障简化成一个epoch加一。

`GrantRevoked`在本文是待实现的VFS/文件流业务终态名，当前kernel ABI没有该错误码。
完整VFS、ByteSource/ByteSink reply schema须明确映射；不得私占kernel status编号，或把
ProviderDead、StaleHandle与授权撤销混成同一持久结果。现有raw-close/terminal观察接口
也不因为这个设计就自动获得文件grant语义。

已读到进程私有内存中的bytes不能被撤回，已被另一独立有效授权访问的同一对象也不受
此lineage的revoke影响。grant撤销收回今后的访问能力，不承诺销毁应用此前获得的信息。
不会因此把所有相关进程直接杀掉；如果调用者需要RequestStop，仍须持有原ProcessHandle。

## 映射、故障与来源重启

epoch检查只能拦住provider操作，不能阻止CPU继续读取现有PTE。凡DataGrant导出的文件
映射，都须保持grant lineage到原typed mapping/view attachments的关联。revoke先使新fault、
page publish和映射扩展失效，再由MM沿原MappingRecord/View、Retiring、PTE失效和all-hart
shootdown证明收回；所有in-flight fault/pager结果必须在安装时重验。最后才能释放attachment
或允许同页复用，不能从一个VA和grant ID直接清PTE，也不由VFS接管MM页表权威。
仍有其它合法ReadBorrowed attachment的页必须保留，不能擦掉独立授权仍在用的bytes；
最后引用释放时必须取得实际scrub/recycle证据后才可复用。实际D90路径继续严格采用
`RetainedShared`或`ScrubbedAndRecycled`分型及其原claims/attachment核对。
选择性DataGrant映射撤销复用这些机械约束，但不能因此铸造整个AddressSpace的D130 receipt，
不能把仍存活进程标记Reclaimed/Completed，也不在这个设计中另建一份resident权威。

本规则不开放D94尚未允许的跨域可写共享、不放宽D130共享读页，也不把DataGrant状态灌进
包的sealed代码页身份。没有映射回收证据的backend/profile不得发布这种grant-derived mapping；
原文件read/copy仍可以在自己的协议下工作，不能以该限制代签最终file mapping验收。

持续授权的撤销记录必须落在来源权威的持久域，独立于可rollback的workspace data/safe/
Assembly snapshot。owner必须先关闭准入再提交撤销记录，结果不确定时保持不可用，恢复
确认之前不能重新开放；只有取得durable撤销事实后，才可对外声称持久revoke成功。
实际journal/receipt与reply-loss算法随4.4/VFS持久操作设计，不使用host文件操作代签。
来源provider死亡时旧provider epoch下的访问路径进入失效/回收，已提交effect据原持久
operation查询；重启后的新provider不能把磁盘grant ID直接复原成旧handles。

D90仍负责进程自身持有的handle/stream/mapping附件终结，不把一次进程退出解释成撤销
owner给其它主体的独立grant。safe write lease仍按原branch owner与reclaim receipt处理，
/tmp仍随activation退出清空；二者不混入DataGrant的权限表。

## 下一步实现与验收

七根的host静态输入与canonical投影已按[完整输入设计](namespace-input-design.md)接入
（临时§100）：Content/State先核对同一self与部署域，data按typed owner保留相对路径，
显示alias单列；bin/tmp/mnt明确规则和容量。外部view携带完整有界挂载表，逐边核对来源
和完整child revision，拒绝cycle、缺边及任意mount shadow。结构成功仍不认证来源。

DataGrant选择分量已按[208-byte v1.0编码](../../../docs/interfaces/storage-formats/assembly-data-grant-v1.0.md)
落地（临时§99）：明确provider部署域、非复用对象/grant名字、owner/subject/target、分型rights、
委托深度与有限使用时长。结构检查不认证来源；挂载位置和两种解析来源由完整namespace
绑定，不能把这一个分量当成NamespaceRevision或运行授权。
v1派生许可由Kind/Lookup/file rights/stream rights组合确定，不另加重复许可开关；局部
解析取得子handle保留lineage，跨主体/目标委托另受深度和来源检查。Root规则固定为保持
原来源或显式收窄到认证子树，不能选择扩大；两种解析来源仍由外层binding声明。

下一步完整装配codec须把这些已checked namespace输入与realm/initial CAP/资源及相关实例/
完整Assembly两种canonical身份联合接线，不新增“未来再解释”的digest字段。DataGrant与
namespace投影字段/容量已固定；完整Assembly外层wire、完整VFS操作wire及其它policy分量
仍须共同收口。未收口前不新增虚构grant认证fact或运行期authority。

验收至少同时覆盖：

- 未授权data默认不可见；file不能挂载成directory；无声明的app/deps/safe重绑定拒绝。
- namespace静态cycle拒绝、合法DAG共享保持、Service环独立；授权子树不被shadow/union扩大。
- node重编号不改变相关投影；alias-only rename改变Namespace/Assembly但保留相关代码实例；
  owner、grant来源、target root或rights变化改变相关实例；旧Action仍pin原namespace。
- revoke与Open/Delegate/stream派生、pending/partial I/O及已接受业务effect的两种先后次序。
- 持有文件流的child、read-only mapping、in-flight fault均不能在revoke完成后继续获得数据；
  已读私有副本和独立授权不误回收，失败/Unknown不冒充完成。
- persistent revoke不被workspace rollback复活；provider重启、旧ClockEpoch和旧handle拒绝，
  session授权不得自动续期；D90与revoke重复推进仍只消费原一次回收事实。

这些是待完成的实现验收，不是本设计文档的运行结论。4.2保持开放，4.4及C5原门不变。
