# Symlink 与 capability-scoped 路径解析（原 §2.13.5）

> **M1后端（D139）**：normal本地VFS持有data/safe/tmp与File/Directory对象，assembler持有namespace和Actions。持久目录、inode和extent采用不可变路径复制B+树，4KiB节点payload、≤256-byte内联内容、≤64KiB extent、4KiB部分更新单元；write/rename/unlink成功须Head durable，旧打开handle保持原branch/FileId。原理、失败与空间边界见[M1持久版本合同](../lifecycle/m1-runtime-composition.md#7-vfsenvironment与持久版本)。这些是待实现格式选择，不是已测性能；raw不解释树，物理回收后置。

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.13.5 Symlink 与 capability-scoped 路径解析（D108）

ScriptOS Native v1 正式支持 symbolic link。用户会在项目目录、配置、资源布局和工具链中使用 symlink，不能为了规避路径安全问题就删掉这个语义；但是 symlink 必须只是名称重定向，绝不能变成一种隐藏 capability。

正式定义是：

```text
SymlinkEntry {
  TargetText,          # 相对或绝对 UTF-8 路径文本
  LinkGeneration,
  OwnerAndCharge,
  Metadata
}
```

`TargetText` 不是 `FileObjectId`、handle、ActionHandle、EndpointHandle 或 sealed-object reference。创建 symlink 只创建一个目录项，不证明目标存在，也不授予目标权限，不 pin 目标 revision，更不能把一个不可见对象“借链接暴露”给调用者。目标 rename/unlink、DataGrant 变化或 namespace 重装配以后，link 可以自然成为 dangling link。

### ResolutionRoot：解析权来自哪个视图

每次路径解析都必须从显式 handle 取得不可扩大的 `ResolutionRoot`，不能临时改用调用进程拥有的更宽 ambient namespace：

```text
ResolutionContext
├── exact NamespaceRevision / synthetic grant view
├── CurrentDirectory
├── ResolutionRoot
├── caller identity + handle rights
└── relevant namespace / grant / directory epochs
```

- 从进程 `NamespaceHandle` 或正常 `WorkingDirectory` 派生的 `DirectoryHandle`，ResolutionRoot 是该进程固定 NamespaceRevision 的 `/`，因此绝对 symlink 可以访问该进程本来就可见的 `/app`、`/deps`、`/data` 等投影。
- 文件选择器、DataGrant 或跨进程委托直接签发的窄 `DirectoryHandle` 使用一个 synthetic single-binding view：授权子树就是它的 `/`。其中的绝对 symlink 也只能从这个合成根解析，不能跳回接收者完整 namespace。
- `Delegate` 只能保留或收窄 ResolutionRoot，不能因为接收者持有更宽 NamespaceHandle 就自动扩大。使用哪个 handle 发起解析，就使用哪个 handle 的 root；两种 authority 不能隐式合并。
- `..` 在可见 namespace 图中正常向上；到达 ResolutionRoot 后，root 的 parent 仍是 root。跨 mount root 返回 namespace 中可见的父节点，绝不进入 backing object 未授权的真实父目录。
- VFS operation 不能只有裸 `PathText`；请求必须同时携带发起解析的 namespace/directory handle 和解析意图。受托服务不得把调用者给出的相对或绝对路径放进服务自身的 working directory、完整 namespace 或 host/backing filesystem 中解析，否则就是 confused-deputy 越权。

也就是说，把 `/data/alice/project` 的窄 DirectoryHandle 交给应用以后，即使项目中存在 `escape -> /data/alice/private`、`escape -> ../../../private`，它们也只能在 synthetic root 内求值，不会借应用可能拥有的其他 handle 越权。

### 相对、绝对和跨投影解析

相对 symlink 从 link 所在目录开始；绝对 symlink 从当前 ResolutionRoot 开始。路径中的每一个普通分量、`..`、mount crossing 和 symlink expansion 都由 workspace Namespace/VFS provider 在同一个解析 operation 中处理，并在每一步检查：

1. 当前 DirectoryHandle/NamespaceHandle generation 仍有效；
2. exact NamespaceRevision、binding 和 grant epoch 没有失效；
3. 当前 caller 对下一分量有 lookup/traverse 权；
4. 目标节点在当前 view 中可见；
5. backend 没有跨越其声明的 security/ownership boundary。

未授权目标与不存在目标对普通调用者统一表现为 `NotVisible`。如果 link entry 本身可见，持有 `ReadLink` right 的主体可以读取它存储的 TargetText；这只暴露 link owner 已经写入的字符串，不证明字符串指向的目标存在。follow 仍要重新做目标权限检查。

symlink 可以跨 `/app`、`/deps`、`/data`、`/safe`、`/tmp` 或 `/mnt` 投影，但只能跨到当前 ResolutionRoot 已经包含且调用者可见的 binding。一个包在 `/app` 中写 `../deps/render/lib` 不会自动创建依赖；只有 assembler 已经给该 PackageInstance 装配了 exact `/deps/render` export 时才可解析。link 不能让 runtime 搜索未声明 package、其他版本或传递依赖。

### 对外操作与 final-component 规则

不为 symlink 增加公共 `SymlinkHandle`。它是目录中的一种 entry，使用父 `DirectoryHandle` 和显式 follow mode 操作：

```text
CreateSymlink(parent, name, target_text)
ReadLink(directory, path)
Metadata(path, FollowFinal | NoFollowFinal)
Open(path, FollowFinal | NoFollowFinal)
Unlink(parent, name)                 # 不跟随 final symlink
Rename(parent, old, dst, new)        # 移动 link entry 本身
```

- 普通 `Open` 默认 `FollowFinal`；`lstat` 等价于 `Metadata(NoFollowFinal)`。
- `ReadLink` 读取 final symlink 自身，不 follow；对非 symlink 返回 `WrongObjectKind`。
- follow 一个可见 link 不要求 `ReadLink` right；`ReadLink` 只控制是否能直接取得 `TargetText`，follow 是否成功仍完全取决于后续逐分量 traverse/lookup 权限。
- `Unlink`、`Rename`、替换 entry 和读取 link metadata 不 follow final component；中间分量中的 symlink 正常展开。
- `CreateSymlink` 需要父目录的 create-entry/create-symlink right，但不要求调用者拥有目标权限，也不要求目标已经存在。名称已经被任意 entry 占用时返回 `AlreadyExists`。
- `OpenOrCreate(FollowFinal)` 遇到 dangling final symlink 时，可以沿 target 定位最终父目录并创建目标，但必须在同一个 operation 中校验目标父目录的 create right、ResolutionRoot 和全部 epochs；它不能退化为“先 readlink、再拿字符串另发 create”。若调用方要创建/替换 symlink entry 本身，必须显式使用 `CreateSymlink`/entry mutation，而不是依赖含糊 open flags。
- 一个已经成功的 open 返回绑定 exact object/generation/rights 的 handle；之后的 I/O 不再反复按原路径解析。攻击者在 open 后替换 symlink，只影响下一次 lookup，不会把现有 handle 偷换到新目标。

这些 operation 由 Namespace/VFS provider 实现，微内核只校验 typed handle、CallerContext、transfer 和生命周期。backend `Inode`/path hash 仍是 provider 内部机制，不能暴露为调用者可拼接的 capability。

### 一致性、TOCTOU 与并发 mutation

“每个分量都检查权限”仍不够。如果 provider 先逐段查路径、最后再按缓存的 inode/path 签发 handle，另一个线程可以在中间 rename 或替换 symlink。正式 open/metadata 必须具有一个线性化结果：要么返回依据一组一致目录 revisions 解析出的 exact handle/metadata，要么明确失败。

允许的实现方式是：

- 不可变 `/app`、`/deps` 直接固定 PackageRevision/NamespaceRevision；
- lore-backed tree 在一次 resolution 中固定一个 tree/branch head revision；
- ramfs 等 mutable backend 为每个相关 directory 使用 mutation sequence/lock，发布结果前重新验证；
- 外部 filesystem adapter 必须提供等价的 resolve/open 原子边界或由 provider 持有有界锁；无法证明时返回 `NamespaceChanged/BackendRace`，不能继续使用旧 path tuple。

发生并发 mutation 时，provider 可以在调用 budget 内有界重启；超过 attempt/deadline 返回 `NamespaceChanged`。DataGrant revoke 与 handle publish 同样在线性化门竞争：revoke 先提交时本次 follow 不能发布新 target handle，open 先提交时返回的 handle 进入独立 DataGrant handle-revocation 契约，symlink 本身不提供 grandfathering 或额外 pin。已有handle的后续撤销语义已于2026-09-09按用户授权固定：Directory/File及派生文件流保留
来源lineage，每次操作重查当前grant；撤销关闭新准入，完成屏障还要等待旧事务及typed
映射回收。已接受的业务effect不回滚，未知结果不冒充完成；持久撤销独立于workspace
snapshot。完整分界及待实现验收见[namespace授权设计](../../../openspec/changes/poc-to-target-cutover/namespace-authority-design.md)。

### 循环、长度和资源耗尽

symlink expansion 必须有公开、可测试的上限：最大 follow 次数、累计展开字节、路径分量数、单 target 长度和一次 operation 的 directory reads 都受 ABI ceiling 与 caller budget 约束。具体数值在 `docs/architecture/index.md` §5 的 VFS ABI 规格中确定，语义固定为：

- 自环、互环、超过 follow ceiling 都返回 `LinkLoop`；
- assembler 构造 NamespaceRevision 时必须拒绝静态 mount/binding cycle；backend 若仍返回循环目录图，也受同一 operation budget 约束，不能靠“它不是 symlink”绕过有界解析；
- 超过文本/分量 ceiling 返回 `NameTooLong/PathTooLong`；
- 解析占用的 CPU、buffer、backend read 和重试计入初始调用者，不从 SYSTEM recovery reserve 无限补充；
- 错误不得暴露循环中不可见节点的身份；重复攻击可以按 metadata 聚合审计，但默认不记录完整用户路径或 target text。

TargetText 必须是长度编码的合法 UTF-8 路径文本，拒绝 NUL 和非法编码；它不执行环境变量、`~` 展开、shell substitution、URI、`proc/self/fd`、object-id escape 或“magic link”。这些属于调用者 shell/libOS 的字符串预处理，不进入 VFS resolver。

ordinary包不可变link的单TargetText上限已在[manifest v2.0](../../interfaces/storage-formats/package-manifest-v2.0.md)
固定为4096 UTF-8 bytes，正文至少1 byte，复用Object的长度/hash而不增加link header。该上限
不是一次解析的累计展开预算；follow次数、累计文本/分量和directory reads仍须在VFS ABI门
固定并验收。看似shell/URI的文本不执行特殊解释，不因这些字面字符串自行增加授权。

### 各目录和执行边界

| 位置 | Native v1 symlink 规则 |
|---|---|
| `/data` | 有对应目录 mutation rights 时可创建；target follow 仍按 DataGrant/ResolutionRoot |
| `/safe` | package 只能在自己的 safe binding 内创建 entry；link 指向外部不产生新权限 |
| `/tmp` | activation 内可创建；activation withdraw 后与其他 tmp entry 一起失效 |
| `/mnt` | 由外部 backend 声明是否支持；不支持时返回 `NotSupported`，不得用 sidecar 伪造语义 |
| `/app`、`/deps` | 可以包含 PackageRevision 中经语法/边界校验的 immutable symlink；运行时不可改，dangling link 合法 |
| `/bin` | 不使用 symlink；每个名字仍是 assembler `ActionView` entry，命令别名也由装配图表达 |

Package Store 在 promote 时只验证 link entry 类型、TargetText 编码/上限和对象边界，不因 target 字符串自行添加 package dependency。assembler 可以在激活时报告当前装配下的 broken link，但不能因为一个 symlink 临时改选版本或 provider。

symlink 不授予 execute/load。即使 `/data/tool -> /app/bin/tool` 能被普通 file open 解析，执行仍必须经过 `/bin` ActionHandle、exact PackageInstance 和 NativeLoadPlan/WASM entry contract；`mmap(PROT_EXEC)` 也继续服从 D92/W^X/sealed executable grant。普通 link 不能伪造 `/bin` action、PackageRevision 或 loader input。

link entry 的存储、metadata 和 snapshot 计入 link owner；访问目标的 I/O/commit 仍按目标 owner、caller 和 provider 契约计费。snapshot/rollback 只恢复 TargetText 与 entry metadata，不保存“当时解析到了谁”；恢复后重新 follow 可能成功、dangling 或 NotVisible，这是名称引用本来的语义。

### 对抗性与失败矩阵

| 情况 | 必须发生的结果 |
|---|---|
| 窄 DataGrant 中 `x -> /private` | 从 synthetic ResolutionRoot 解析，不能借调用者完整 namespace 越权 |
| DirectoryHandle 委托给拥有更多 grants 的进程 | root 不扩大；同一 handle 的解析结果不因接收者 ambient authority 变宽 |
| symlink 指向不可见或已撤销目标 | follow 返回 NotVisible/Revoked；readlink 至多返回 link owner 写入的 TargetText |
| target 不存在 | link 可以存在；普通 follow 返回 `NotVisible`，显式 OpenOrCreate 只有具备目标父目录 create right 才能创建；特权 assembler 诊断可以报告 broken link，但不能把该差异变成普通调用者的存在性 oracle |
| 解析中 link 被 rename/replaced | directory revision/sequence 校验失败并有界重试；不能把检查旧 link、打开新 target 混成成功 |
| `a -> b`、`b -> a` 或超长 expansion | 在 ceiling 内终止为 LinkLoop/PathTooLong，资源计入 caller |
| package link 指向未声明 `/deps/x` | 当前 NamespaceRevision 没有 binding，NotVisible；assembler 不补依赖、不运行时求解 |
| user link 指向 `/bin/foo` 并请求执行 | file resolver不能产生 ActionHandle；执行请求仍由 assembler action lookup决定 |
| workspace rollback/restart 后重放旧解析结果 | NamespaceRevision/directory/handle generation不匹配，旧 result不能命中新 generation |
| 外部 backend 不支持 symlink | 明确 NotSupported；不能静默复制目标内容或创建含义不同的普通文件 |

Native v1 仍不支持 hardlink 和普通应用动态 mount。hardlink 涉及同一对象的多 NameBinding、owner/charge、unlink 后存活、safe/data 边界和 snapshot identity，需要独立决策；动态 mount 涉及运行中 NamespaceRevision 更新、现有 DirectoryHandle 视图和撤销事务，也不能借 symlink 一并引入。symlink 解决的是用户需要的名称重定向，不改变这两个边界。

当前 POC 仍保留路径 IPC、“权限层未齐时默认可见”和固定 `/disk` mount，并且没有正式 symlink 契约；这些实现事实中与 D69/D70/D76/D80/D108 冲突的部分不再约束目标实现。权威 PLAN 已在 2026-08-20 重写；VFS-1/FINAL-2 必须按本手册原子重构相关实现与说明，旧实现不能反向覆盖本节。

> 资源接口原则（原 §2.14）已迁至 [`foundations/system-invariants.md`](../foundations/system-invariants.md)。


## 2026-10-19：首个 SYSTEM Native immutable content view（有限规范候选）

首个 SYSTEM ordinary Native consumer 的只读 view 由当前已检查的 Namespace/content bindings 和 exact retained assembly 形成。此有限 profile 延续原 Namespace capability 与 D139 immutable package identity；它不宣称普通 VFS 的 symlink、mutable state/data、dynamic mount 或 general path operations 已接通。对应 ABI/protocol 候选为 [Native 26.0](../../interfaces/kernel-abi/native-abi-v26.0.md) 与 [Namespace Interface 1.1](../../interfaces/service-protocols/namespace-v1.1.md)。

Namespace 视图按七个标准根表达：`/app`、`/deps`、`/safe`、`/data`、`/mnt`、`/tmp`、`/bin`。首 profile 保持空 `/safe`、`/data`、`/mnt`、`/tmp` 目录可见；`/bin` 继续为 ActionView，不由 Read 返回可执行授权。`/app` 是 exact selected self package 的所有 manifest objects；`/deps` 是 direct content edge 选中 export 的全部对象种类与原 object indexes。node ordinal 只用于同次已检查图的内部定位，不成为持久 authority。初始 catalog adapter 保留原 publication/revision 解析，在同次受检 ordered PackageInput 中捕获原 OwnedPackage index，并保留独立 source node ordinal；Namespace provider/checked view 回转阶段禁止按 revision 首查相等 package，只用该已捕获 locator。也不能以代码 closure Source 集合代替 Namespace content view。

进入此首 profile 前，checked source/profile 必须确认所选内容可由 immutable resolver 完整读取：所有可见 symlink、非空 state/data/mount 与 nonzero tmp policy 均在任何 MM/StartPrepare effect 前拒绝为 unsupported。这里不把普通 symlink 语义改写成永久“不支持”；拒绝只限此首 SYSTEM profile，以便不接收运行时无法完整解释的 Namespace。

Read path 必须为 1..=480 bytes 的 absolute UTF-8、无 NUL。327-byte 合法 `/deps/<alias>/<object>` 路径应完整支持。resolver 对每个 component 先检查当前 node 为目录，再解释 `.` 或 `..`；禁止词法预折叠导致跳过 regular file。`/regular_file/.` 与 `/regular_file/..` 是 InvalidRequest。namespace root 上 `..` clamp 到 root；mount root 的 parent 是 namespace 中可见 parent，不能越过 backing root。hidden、未选择 export、transitive dependency、其他 package instance 与 current head 内容均 NotVisible，不回退到搜索或 resolver。读取使用 exact node ordinal、instance 和原 manifest object index，按 object byte range 返回；不复制对象或按 ELF magic 猜 identity。

这份有限服务的 path descriptor 与 Namespace view 必须和真实 Kernel binding 精确关联。Kernel 的 DescribeBinding 只从 pending Read 的实际 BorrowScope 返回原 operation selector、assembly revision 与 package instance；selector 是 provider 对 retained assembly/factory memo 的关联字段，不独自授权。Assembler 关闭 `RuntimeLaunch` 并清 authority 后，provider仍能从原 RuntimeAssemblyOwner retained assembly 中命中精确 revision/instance，不能为了服务而延长 LaunchAuthority/LA。原 view 仍指向原 retained assembly，不随新的 currentHead 或后续 launch 重解释。

上述有限 profile、resolver 与 service 都是**实现候选/待验证**；本节不记录 build、运行或验收通过，也不改变 symlink general contract 的现有边界。
