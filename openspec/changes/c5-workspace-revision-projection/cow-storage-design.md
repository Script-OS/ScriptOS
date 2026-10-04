# M1 持久 CoW：内容共享、可变分支与空间回收

> 2026-10-03。D133确认存储CoW原则，D137确认fork/静止快照及物理回收后置；D139已选定M1内容组织，仍不是已完成wire/实现。
> fork默认父本一致、独立持久可写且不新建身份；物理回收非M1硬门。M1采用路径复制B+树、短内容内联与有界extent，物理回收候选仍后置。D132限定本机VM；本文不设计远程同步。

## 1. 先分清三种成本

用户要避免的是完整硬fork以及小改动导致的大面积重复存储。需要分别控制：

- fork创建成本：已有不可变内容共享，只创建独立branch/root引用与授权事实。
- 修改成本：只写受影响内容和索引路径，不重写整个文件、目录树或workspace镜像。
- 保留成本：仍被snapshot、分支、reader或恢复事务引用的旧内容必须保留；无人引用的内容要有回收出口。

CoW不能独自消除物理碎片。小写会产生新记录和元数据，保留旧snapshot也会保留旧bytes。
所以验收必须同时观察逻辑内容、实际分配、保留对象和可回收空间，不能只测fork延迟。

## 2. 外部机制及借鉴边界

以下均为项目/作者的一手资料，2026-10-03读取。只借鉴机制，不引入Linux文件系统或兼容层。

| 资料 | 可借鉴机制 | 对ScriptOS的约束 |
|---|---|---|
| [Btrfs design](https://btrfs.readthedocs.io/en/stable/dev/dev-btrfs-design.html) | snapshot共享树root；extent可用旧范围/新范围拼接；小文件可内联；释放分步进行 | 修改粒度与文件大小分离；树节点和data都需保留证明，不复制其整套extent/backref实现 |
| [Btrfs subvolumes](https://btrfs.readthedocs.io/en/latest/Subvolumes.html) | snapshot可以共享初始数据；分离子树需显式协调快照；删除可有延后清理 | 多owner snapshot不能逐项读latest；发布与回收分开 |
| [OpenZFS block cloning](https://openzfs.github.io/openzfs-docs/Basic%20Concepts/Data%20Storage/Block%20Cloning.html) | 显式clone共享既有块，后写产生私有块；与每次写入查重的dedup不同 | 已知共同来源时直接共享，不把全盘内容查重作为clone前置 |
| [OSTree formats](https://ostreedev.github.io/ostree/formats/) | 内容对象独立管理；建议将大而少改的数据与小而频改内容分开 | immutable包、safe、data按语义和写入频度分别组织，不用一层整盘差分表示全部变化 |
| [composefs README](https://github.com/composefs/composefs/blob/main/README.md) | 不可变目录metadata与content分离，两者均可验证；多个树共享内容 | Assembly/namespace选择与Package bytes分离；metadata完整性也须验证，不因共用bytes共用权限 |
| [FastCDC论文](https://www.usenix.org/conference/atc16/technical-sessions/presentation/xia) | 内容定义分块面向去重，扫描内容形成边界 | 延续仓内lore/FastCDC方向，但在线随机写的有界成本需要独立证明 |

以下M1选择来自D139与本仓约束；外部机制只是参考，不是上述系统的实现说明。

## 3. 本仓已有边界与必须面对的成本

1. [lore方向](../../../docs/architecture/storage/hivebase-layout.md)已选择内容寻址/Merkle修订和FastCDC语义子集；系统内不嵌入完整host lore。
2. [Package storage v1](../../../docs/interfaces/storage-formats/package-object-storage-v1.0.md)当前按256KiB固定片段保存原始包对象；这是已定映射，不因讨论CDC就静默替换或改变PackageRevision。
3. [raw-store](../../../docs/architecture/storage/persistent-raw-store.md)保存opaque immutable bytes和domain Ref CAS，不解释上层树。对象最大256KiB；一个record有4KiB header及至少一个4KiB payload页。100字节文件若各自直接成为raw对象，单内容record就需至少8KiB，未计索引与事务。
4. raw `ReadObjectRange`当前即使读取局部也会验证整个对象，最大返回64KiB。因此把热小数据塞入最大pack会增加读放大；较大的pack不是无条件更好。
5. raw只维护direct claim，不递归解析payload中的子引用。上层owner必须保全snapshot/tree完整闭包，不能只保留根对象claim就释放children。
6. [raw格式§8](../../../docs/interfaces/storage-formats/raw-store-v1.1.md)当前允许M1不做cleaning。ReleaseObject只释放domain claim，不证明物理空间归还。已有Package publication journal还保留历史与claims，不能借data回收任务改变包的保留策略。

上层CoW树与raw回收是两个交付面；D137明确M1先完成前者并承认满盘边界，后者后置。VFS不能复用磁盘offset绕过raw。

## 4. 已选的M1内容组织

| 内容 | 已有owner | fork/snapshot动作 | 后续写入 |
|---|---|---|---|
| 软件code/resource、不可变PackageRevision | Package Store | 保留exact已授权引用；多个Assembly共享bytes | 发布新revision，旧引用继续有效 |
| Assembly选择、namespace投影 | assembler | 固定不可变选择；运行期handles重新建立 | 新Assembly及独立Head发布，不重写所引用的包 |
| `/safe` | 原VFS/state owner，按workspace/User/Package/branch隔离 | 共享旧状态root；保持schema和引用闭包 | 新分支独立write lease；迁移成功后才与Assembly激活 |
| `/data` | 原VFS owner，按UserId/Workspace owner隔离 | 共享已授权的immutable数据/metadata子树 | 修改独立branch，CAS自身Head |
| env base | Environment Service | 固定exact WorkspaceEnvRevision | 原Env CAS；session overlay不进入持久snapshot |
| `/tmp`、进程页、live handles、身份/凭据/membership | 各原owner | 排除 | 依各自生命周期，不能由restore复活 |

M1每个原owner用不可变的路径复制有序B+树表达名称、文件元数据与extent映射。复用已有File/Directory对象概念；
树节点不是新公共capability，也不增加存储协调服务。分支引用树root，写入只产生叶节点及祖先路径。
目录rename更新名称关系，不搬文件内容；同owner的rename在同一Head CAS提交，跨owner rename仍拒绝。

每个分支的root能独立解析整棵当前树，不依赖“先读父fork，再层层套补丁”。因此读路径长度受树高约束，
不会随fork次数增加。历史parent用于lineage，不是强制读取链；retention是否保留parent bytes必须显式决定。
共享节点不能把每个BranchId都编码进自身身份，否则创建新branch就会迫使整树重写；branch权限由root引用及
provider绑定，节点只承载其适用的稳定存储/安全scope。旧handle仍绑定原branch/对象generation。

## 5. 大文件、小文件和热写分别处理

**大文件**建议使用有序extent映射：`逻辑区间 -> (RawObjectId, object内offset, length)`。
这些是owner内部数据引用，不是对caller的读取授权。覆盖一个区间时保留旧对象的左右未改范围，只插入
新数据及必要索引路径。shared raw对象永不原地改写；零洞显式编码，truncate不能暴露旧尾部。

在线写入采用有界的修改单元与写合并窗口，不能每次小写重新扫描整个大文件。顺序新写可合并进入较大
immutable对象；部分覆盖只新写受影响单元，必要时读取该单元的旧边缘。D139固定4KiB部分更新单元、最大64KiB extent；元数据节点4KiB payload、≤256-byte内容内联。格式codec验证raw额外header/事务成本，M1不另加pack。

例如一个大文件的内容已在多个对象中：改中间一小段后，新revision可以引用“旧前缀、新区间、旧后缀”。
原snapshot仍指旧root。成本包括新数据、树路径和raw事务；不能宣称修改4KiB就只会占4KiB物理空间。

**小文件**优先在有界metadata叶内内联短内容；同安全scope、同类更新频度的有界immutable pack作为另一候选。
M1先用内联闭合小文件场景，不把独立pack格式/索引作为必要前置；只有测量证明需要才另行确认。
不为每个100字节文件单独承担raw最小8KiB。热小状态与冷资源分开；修改pack内一项时发布新的小项/叶，
未改项继续引用原位置，不整体复制workspace。不能跨不相关用户或safe Package scope混pack。

pack也有retention amplification：一个仍存活的小slice会保留整个raw对象。后续compaction可以把存活slice
重写为更紧凑的对象并CAS owner树，然后才释放旧claim；必须承认它消耗I/O、暂存空间并可能减少共享，
不能把defrag当作免费操作。profile应同时限制单次工作量、读放大和保留放大。

**CDC适用位置**：FastCDC适合不可变导入、生成离线内容与后续显式整理；在完整新内容可见时寻找共享范围。
在线随机写先按已知旧范围复用，仅处理本次修改。是否引入有界局部rechunk须有最坏扫描界限，不能假定CDC
边界很快重新对齐。Package从当前固定片段转CDC/packing须单独版本化存储映射，保持原始ObjectHash与
PackageRevision含义，不能混入当前VFS写路径。M1不以前置完成这种包存储优化为条件。

## 6. 共享范围、权限和计费

已知同一授权来源的fork直接共享引用，不要求扫描全机找相同bytes。Package的公开不可变对象可按原
Package Store政策共享；private data/safe不得因为内容碰巧相等获得跨用户、跨包访问权。

建议private payload编码绑定稳定的storage sharing scope，复用同scope的历史/branch可共享；不使用
runtime generation或新BranchId破坏正常CoW；scope从已有owner/domain及适用User/Package边界导出，不新增独立registry。跨scope共享需显式授权和引用转移协议。raw的全局内容hash
保持原语，但它不能成为绕过scope的可查询命名服务。不存在/已存在的结果、时序和logical charge仍需
按既有隐私边界核对，不把去重当作新的信息通道。

M1在同owner/domain内复制root最容易保持低成本：子对象direct claim已由该owner持有。未来跨domain
fork要为完整闭包建立目标侧持有权，现有raw没有“给一棵树授权”的原语，所以不能承诺它也只需一次CAS。
D137的fork不产生新WorkspaceId；未来clone等新workspace语义另定，创建仍遵循D119。

统计至少区分：逻辑内容量、当前branch独占量、已授权范围内的共享量、snapshot保留量、已释放claim但
尚未物理回收量、metadata/恢复reserve。共享内容的物理占用只能记一次，具体owner遵循D75；删branch
不立即给出等量free-space退款，也不能向caller暴露其它owner的明细。

## 7. 原子snapshot与恢复

snapshot先停止用户writer并收尾写入，再取得各owner同一静止边界的exact revisions，先durable并保留闭包，再发布不可变
snapshot manifest。CoW降低复制量，不使跨owner提交自动原子。

rollback先关闭旧激活及mutation准入，完成D90和writer lease撤销，再由既有assembler operation journal
记录选定tuple与单向恢复决定。各owner按同一operation推进Head，全部一致才解除激活屏障；崩溃后按
原决定继续，不读各域latest拼接。新激活重新建立authority，identity/credential/membership保持当前值。
静止快照和干净rollback已由D137确认；D139固定上述单向journal及全部owner一致才开准入；H1/H3负责唯一格式、操作和崩溃点consumer。

## 8. 后置的物理回收候选

D137已决定物理回收不作为M1硬门，接受反复改写最终耗尽append空间时明确拒写。以下保留
为后续回收设计输入，区分原owner的业务可达性与raw的物理回收，不随fork实现开窗。

owner回收的root集来自active Heads、保留snapshot/branch、operation journal未终结候选、读者/映射pin及
safe lease等已有authority。只有完整证明这些root都不再到达某对象，才调用ReleaseObject；不能让raw
解析上层payload，也不能从“删除了一个名字”推导对象已死。

必须在格式中区分强保留边和只用于历史关联的digest：若每条永久journal都强引用完整旧root，所有旧数据
都会永久存活。VFS/branch终结记录可保留幂等结果摘要，但其旧内容何时退出恢复保护须明确写入合同；
不能由collector自行把遇到的所有hash都当强边，也不能擅自把Package既有publication历史降成弱边。

后续回收建议先支持scope暂停mutation/关闭或保留现存reader后的有界维护：锁定root集，按树流式遍历，分片推进，
只有完整closure后才释放claim。维护途中崩溃，下代从持久Heads/journal重建，未完整证明时保留对象。
不先做任意并发的online tracing collector；若要边写边回收，write barrier/新root保留协议另立。

raw cleaner只依其Object/Ref/Allocation事实确定所有domain均无claim且无current/base/in-flight引用，
迁移仍live的record并生成新COW roots。新anchor durable后，后续reclaim transaction才使旧segment
可复用；reader、transaction或旧恢复root仍引用它时不能回收。预留维护空间必须能完成这一步，满盘时
不能让“腾空间”自身也无法分配。此项由[c5-raw-store-space-reclamation](../c5-raw-store-space-reclamation/proposal.md)独立承接。

M1不顺带改变Package/Audit/Identity的保留政策，不按“没有普通文件名”自动GC它们的历史。

## 9. 实施分解与验收

| 切片 | 交付与关键反例 | 归属 |
|---|---|---|
| 持久树与文件revision | 名称/对象/extent单一格式；小写不改整树；rename不改内容；读深度不随fork次数增加 | E：VFS/Environment |
| sharing scope及引用闭包 | 同owner结构共享；跨owner授权拒绝；root保留children；branch删除不破坏仍live的reader | E/H |
| 小文件/热写布局 | 短内容≤256-byte内联；4KiB partial写/≤64KiB extent；实际raw header/验证/事务成本有账 | E |
| snapshot/fork/restore | 多owner同cut；独立写；所有提交点掉电；恢复后内容与authority分别正确 | H |
| owner释放及raw回收 | 删除引用→释放claim→clean/reclaim；未结束reader/current/base页不得复用；维护reserve可达 | 后置H扩展及独立raw change |
| 包内容优化 | FastCDC/packing改变存储表示时单独立项与hard cut，不改PackageRevision语义 | 后续优化，非当前M1前置 |

后续完整存储验证候选包含：大量小文件、较大文件的随机小覆盖、顺序追加、rename密集、safe迁移、多层fork后独立写、
保留snapshot时删除源、删除最后引用后回收、空间紧张时的维护以及每个durable边界掉电。记录初始/fork后/
修改后/删除后/回收后的bytes，分开报告content、metadata、journal、保留与物理charged量。
M1只取D137要求的初始一致、独立写、共享、恢复和满盘边界；物理回收相关实验后置。本设计稿没有运行这些实验。

## 10. 实施交接

已定：fork命名与默认父本一致、静止快照/干净rollback、物理回收后置，详见[D137](../../../docs/decisions/D137-workspace-persistent-fork.md)。clone留给未来其他语义，不与当前fork混用。

E1/E2落实D139选定树和写成功持久边界；H1–H3落实原assembler目录、同cut及选择journal，H4测实际共享/放大/满盘。逐步任务见[H实施计划](implementation-plan.md)和[E实施计划](../c5-workspace-vfs-environment/implementation-plan.md)。wire与真实资源数字在这些切片产出，不重新询问已确认范围，也不将后置collector作为前置。
