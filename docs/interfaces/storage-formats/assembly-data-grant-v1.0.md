# Ordinary Assembly DataGrant选择分量 v1.0

> 2026-09-09，4.2；依据[namespace授权设计](../../../openspec/changes/poc-to-target-cutover/namespace-authority-design.md)。
> 当前是完整装配的无权威输入分量，不是DataGrant记录、capability、VFS IPC或独立持久manifest。

## 输入与来源

一条选择明确引用签发provider的稳定`(WorkspaceId, deployment key)`、其内不复用的grant
名字和对象名字。对象Kind只能是File或Directory。owner为`User(workspace,user)`或
`Workspace(workspace)`；subject是`PrincipalRef::User/Group`，目标另绑定workspace与
exact deployment key。对象与grant名字均为非零u64，不复用；provider key是部署声明键，
不是PID、Endpoint、包名或运行代际。source与target workspace允许不同，跨域授权仍须认证。

选择保留完整有效目录/文件权限、派生流权限、delegation ceiling和lifetime。Directory
选择的file rights只限制从其可见子树派生文件后的权限，不能直接用DirectoryHandle执行
File操作；继续派生子目录时，两类rights都只能保留或收窄，ResolutionRoot保持或显式
收窄。实际子树关系必须由VFS解析证明，codec不接收调用者自报的ancestry bool。
File选择要求directory rights为零。owner不因为grant而改成subject，Group形状不代表M1
允许group授权，当前激活仍只接受已认证direct User。

v1的派生许可由已有字段唯一确定：Directory的Lookup允许在原授权域内派生子Directory；
非零file rights允许派生具有该ceiling的子File；非零stream rights允许对应的流派生。
没有另一个独立的“允许Lookup但禁止返回等权限窄子目录”开关。局部解析取得子handle不
等于跨主体/目标委托；后者另受delegation depth、来源及接收者域检查。每种子handle仍
保留原授权lineage。ResolutionRoot规则固定为保持来源根或显式收窄到已认证子树，不是
可选择放宽的策略位；进程namespace或窄synthetic view来源由外层binding明确固定。

本分量不含source grant完整授权记录或当前签发proof。激活必须认证来源、逐字段核对
subject/object/owner/target范围及权限/期限求交；本地decoder的Ok不产生授权事实。
来源必须覆盖已选rights及委托深度，否则整条拒绝，不能悄悄删掉权限后继续使用原装配身份。
本代deadline同时受来源有效期限和所选max ticks约束。
来源授权扩张/改目标不得原地重用旧名字，当前epoch、tombstone、Endpoint及AbsoluteDeadline
不写入本分量。扩大请求或换对象会改变选择bytes，并要求重新批准，不因编码合法而放行。

## 固定208-byte编码

所有整数LE，无padding含义或原生repr序列化，无magic/独立digest域。完整Assembly格式
负责版本、记录条数和本分量的排序/引用；本分量不能单独从磁盘成为policy。decode要求
恰好208 bytes；encode先完整检查，失败不写output，成功只写208 bytes并保留尾部。
新增字段、tag或right须随外层Assembly schema明确升级，不能占用reserved并由旧decoder忽略。

| offset | bytes | 字段 |
| --- | --- | --- |
| 0 | 8 | source workspace，非零 |
| 8 | 8 | source grant名字，非零 |
| 16 | 8 | owner workspace，非零 |
| 24 | 8 | owner UserId；Workspace owner时必须零 |
| 32 | 8 | subject UserId或GroupId，非零 |
| 40 | 8 | target workspace，非零 |
| 48 | 8 | source provider域内对象名字，非零 |
| 56 | 8 | 每次激活选择的最大使用时长，非零ticks |
| 64 / 66 | 2 / 2 | source/target deployment key长度，各1–64 UTF-8 bytes |
| 68 | 1 | OwnerKind：User=1，Workspace=2 |
| 69 | 1 | PrincipalKind：User=1，Group=2 |
| 70 | 1 | ObjectKind：File=1，Directory=2 |
| 71 | 1 | Lifetime：Session=1，ContinuousSource=2 |
| 72 / 74 | 2 / 2 | directory/file rights，各自闭集，见下 |
| 76 | 1 | derived stream rights，见下 |
| 77 | 1 | 最大后续委托深度，0–8；这是本装配profile上限，不改kernel全局上限 |
| 78 | 2 | reserved=0 |
| 80 | 64 | source deployment key，未用尾部为零 |
| 144 | 64 | target deployment key，未用尾部为零 |

声明键按UTF-8原bytes识别，拒绝空值、`.`、`..`、`/`、`\\`、ASCII控制字节和DEL；
大小写/Unicode组合形式不折叠，不trim空格，不把key当路径或owner显示alias。

Session要求本次激活重新获得有效session来源，不能回放之前的会话。ContinuousSource
要求来源的原持续授权记录仍有效；它只允许本次申请有限时长，不能复原旧deadline。
max ticks沿当前machine单调时钟量纲，取得本代deadline时必须在来源约束内换算和检查
溢出。不同clock域/跨machine不得直接复制数值当作新授权。

## 分型rights与静态联合检查

directory u16 bits：0 Lookup、1 List、2 Metadata、3 ReadLink、4 CreateFile、5 CreateDirectory、
6 CreateSymlink、7 Unlink、8 RenameSource、9 RenameDestination；其余bits拒绝。File u16
bits：0 Read、1 Write、2 Append、3 Truncate、4 Metadata、5 Flush、6 MapRead；其余拒绝。
这些是VFS选择的本地权限集合，不是kernel HandleRights，不复用某个全局u32权限表。

File必须选择至少一项file right且directory rights为零。Directory至少一项directory right；
选择任何descendant file right时须同时允许Lookup。对目录自身的Metadata/List/Create等
rights不暗示Lookup或其它rights。ReadLink独立于follow，follow仍按D108逐分量Lookup。
Unlink/CreateSymlink是父目录entry操作，不授予target访问。Rename须同时满足source及
destination两侧授权和原子协议；其中一bit不能替代另一侧的handle。

MapRead要求Read，不能产生MapWrite/execute或越过MM映射支持gate。文件read允许逐次
copy，不默认授予mapping；普通数据不能通过MapRead进入Native执行闭包。

stream u8 bits：0 ByteSource、1 ByteSink，其余拒绝。ByteSource要求File Read；ByteSink
要求Write或Append。选择派生流不是立即发布handle，派生时继续绑定原授权lineage和
实际对象；Close/查询已有终态只承担清理，不作为可扩大数据访问的rights。Write与Append
分开，Append-only sink不能进行任意offset Write；具体ByteSink wire仍须实现对应语义。

codec只检查这组分型/依赖/范围，不实现provider行为、完整interface operation预算或来源
授权。所有rights变化都改变canonical bytes；不根据unknown bit或缺项悄悄降权继续执行。

## 验证与剩余边界

独立拼接208 bytes对账；File/Directory、两种owner/subject/lifetime正反覆盖；拒绝未知tag/
rights、非零reserved/文本尾部、非法UTF-8、截断/额外bytes、零名字/时长、超深委托及所有
联合权限冲突。encode失败零写入、成功尾部不变；合法字段变化进入bytes，分型与权限按
合法组合验证，不能用一个本来就违规的形状代测另一条限制。

不在这里编码grant epoch、revocation journal、File/Directory公共handle或独立digest。完整
namespace/realm/initial CAP及Assembly/Action/LoadPlan身份仍须一次联合接线，4.2未完成。
