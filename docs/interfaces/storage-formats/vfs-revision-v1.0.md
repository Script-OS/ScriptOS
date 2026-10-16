# M1 VFS Revision v1.0：CoW 节点与分支根

> 状态：E1 的**格式前置子切片**，2026-10-13。目标由[D133](../../decisions/D133-storage-cow-principle.md)、[D137](../../decisions/D137-workspace-persistent-fork.md)、[D139](../../decisions/D139-m1-runtime-composition.md)及[M1运行组成 §7](../../architecture/lifecycle/m1-runtime-composition.md#7-vfsenvironment与持久版本)固定。本文件是此节点和Head的唯一线格式；E1 的树split/path-copy、typed VFS/Env、持久consumer、恢复和实际工件预算仍未完成。

## 作用域与边界

所有整数LE，全部字节按偏移编码；不得序列化Rust `repr`。raw对象的`RawObjectId`仍是`BLAKE3("ScriptOS RawStore Object v1\0" || exact payload)`，raw拥有对象校验、domain claim和durable Ref CAS。这里的`[32]`是原raw对象ID的线级bytes；零值仅表示空root或hole，不引入第二个hash/authority。CRC32C只检出格式破坏，不能代替raw完整对象验证或caller授权。VFS接收node/Head前还要从可信owner绑定`Scope`并由raw确认整个对象。

`Scope`位于每个节点/Head：kind `1=Workspace`、`2=User`、`3=UserPackage`、`4=WorkspacePackage`；`WorkspaceId`必须非零。Workspace要求`UserId=0, PackageId=0`；User要求`UserId≠0, PackageId=0`；UserPackage要求两者非零；WorkspacePackage要求`UserId=0, PackageId≠0`。`PackageId`是既有32-byte logical PackageId，不是PackageRevision。normal `/data`使用Workspace/User，`/safe`使用UserPackage/WorkspacePackage；授权、owner和实例generation均不从payload自报。`BranchId`只在Head，不进入可共享节点。调用方必须提供预期Scope，decode逐字比较；跨scope即使内容相同也拒绝。

FileId为owner内稳定非零u64；本格式不分配、不回收FileId。目录名为1–255 raw bytes，逐字节排序，拒绝NUL、`/`、`.`和`..`，不做Unicode归一化/大小写折叠。Symlink target是FileId对应文件内容，内容及解析受既有TargetText规则；本codec不解析路径，也不因此授予访问。

## 4KiB节点

每个节点恰好4096-byte raw payload，不是磁盘record。`[0,4092)`参与CRC32C，`[4092,4096)`保存u32 checksum。所有未用和reserved bytes必须为零。编码先验证全部输入，失败对输出零写；成功只覆盖前4096 bytes。解码不分配，先完整验证再返回借用视图；view迭代不得在未校验对象上使用。

| offset | bytes | 含义 |
| --- | ---: | --- |
| 0 | 8 | ASCII `SOSVFN01` |
| 8 | 2 | version=1 |
| 10 | 1 | tree kind：1 Directory、2 Inode、3 Extent |
| 11 | 1 | B+树level，0为leaf，最大16；读路径最多17个节点 |
| 12 | 2 | entry count，1..65535且必须适合payload |
| 14 | 2 | entries使用字节数，≤3964 |
| 16 | 1 | Scope kind |
| 17 | 7 | reserved=0 |
| 24 | 8 | WorkspaceId |
| 32 | 8 | UserId |
| 40 | 32 | PackageId |
| 72 | 8 | Extent树的FileId，其他树必须为0 |
| 80 | 32 | internal的最左child RawObjectId非零；leaf全零 |
| 112 | 16 | reserved=0 |
| 128 | used | 连续entries，无padding |
| 128+used | 至4092 | 全零 |
| 4092 | 4 | CRC32C(`[0,4092)`) |

所有非空节点至少一个entry。空树唯一表示为零root ID，不写“空节点”。`level>0`的entries是右子树的最小key与对应child ID；最左child在header。更新、split及跨节点范围校验必须由树owner实施，不能把单节点decode成功当成整树有序。leaf不放next指针，遍历由父路径驱动，避免path-copy后修改未变的前驱叶。

| tree/level | entry编码 | 条件 |
| --- | --- | --- |
| Directory leaf | `name_len:u8, name[name_len], FileId:u64` | name合法，FileId非零，按raw bytes严格升序 |
| Inode leaf | `FileId:u64, kind:u8, reserved:u8, inline_len:u16, size:u64, root:[32], inline[inline_len]` | FileId非零、严格升序；kind 1 File、2 Directory、3 Symlink；inline_len≤256 |
| Extent leaf | `start:u64, hole:u8, reserved:[3], object_offset:u32, len:u32, RawObjectId:[32]` | start升序且区间不重叠；见下方界限 |
| Directory internal | `key_len:u8, key[key_len], right:[32]` | key为合法raw name、严格升序、right非零 |
| Inode/Extent internal | `key_len:u8=8, key:u64_LE, right:[32]` | key非零、数值严格升序、right非零 |

Directory inode的`size=0, inline_len=0`，`root`是其目录树root，可为零。File/Symlink在`size≤256`时必须内联exact `size` bytes且`root=0`；在`size>256`时`inline_len=0`且`root`为非零extent树root。Symlink长度限定1..4096；consumer读出内容后还须验证现有UTF-8 TargetText合同。大小不从extent总和推导：consumer必须检验读区间、hole、尾部和extent闭包，不得通过truncate重新暴露旧尾部。

Extent起点、长度、对象内偏移都按4096对齐，长度为4096..65536；`start+len`不得溢出。非hole的RawObjectId非零，`object_offset+len≤65536`；实际对象长度由raw验证，consumer还须要求该对象payload≤65536且引用范围落在其内。hole必须RawObjectId和object_offset均为零。缺失区间也按零洞解释；consumer要用FileRevision.size截断最后一个4KiB逻辑单元。覆盖一个单元只需新单元对象及受影响的索引路径；左右未改范围仍可引用旧对象的不同aligned offset。codec只固定可表达的wire，树编辑算法和真实小写证据留给E1后续。

## 256-byte分支Head

Head是原VFS owner domain内的一份immutable raw对象。其发布由原Ref CAS/operation receipt完成；本格式本身不发布，也不证明durable。`generation`为owner局部单调非零revision，`branch_id`为本owner内非零分支名字，不是kernel generation。Head选择目录树与inode树根，文件extent根在inode中。两个零root表示空分支。父本fork可复制原root IDs并在新Head使用新BranchId；读路径只走当前根和树高，不读取fork parent链。

| offset | bytes | 含义 |
| --- | ---: | --- |
| 0 | 8 | ASCII `SOSVFH01` |
| 8 | 2 | version=1 |
| 10 | 6 | reserved=0 |
| 16..72 | 56 | 与node同布局的Scope |
| 72 | 8 | BranchId，非零 |
| 80 | 8 | generation，非零 |
| 88 | 32 | Directory root RawObjectId，零表示空 |
| 120 | 32 | Inode root RawObjectId，零表示空 |
| 152 | 100 | reserved=0 |
| 252 | 4 | CRC32C(`[0,252)`) |

## 界限与后续验收

本布局一个节点有3964 bytes entries：255-byte目录名leaf最少可装15项，internal最少13个separator；最大256-byte inline inode最少12项；52-byte extent最多76项。level≤16给单树读深度17节点的线级上限；完整路径预算还必须计入目录分量数及各级inode/extent树。这里是单节点的线格式容量，**不是**tree split策略或已测树高。raw每个对象另有4KiB record header和至少4KiB payload页：node及Head各最少8KiB物理record；4KiB新extent最少8KiB，64KiB extent需4KiB header+64KiB payload=68KiB，仍低于raw 256KiB payload上限且等于raw 64KiB单次读取上限。CRC与scope字段已计入4096-byte node；raw CAS/journal/其他索引路径的实际写放大必须由真实producer测量，不能把上述下界当成功预算。

当前shared `vfs_revision` host codec有Directory/Inode/Extent leaf、internal、Head的正反测试：wrong scope、坏checksum、reserved、长度、无序/重叠、非法extent与encode失败零写。它没有tree split/path-copy、完整子树range/closure校验、真实RawObjectId读取、typed VFS/Env操作、durable Head consumer、同盘恢复或QEMU证据。E1父任务保持开放；E2/E3及H不能把本codec单独作为前置完成。
