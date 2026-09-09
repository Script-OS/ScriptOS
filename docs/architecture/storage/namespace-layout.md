# 原生 namespace（原 §2.13.2）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.13.2 原生 namespace

原生 PackageInstance 的 root 是 assembler 构造的只读虚拟 mount namespace，不是 persistent raw store 的 lorefs 根：

```text
/
├── bin/       当前 workspace AssemblyRevision 的 action view
├── app/       当前 PackageInstance 的 sealed 自身内容
├── deps/      当前 consumer 的 exact direct content exports
├── data/      获 DataGrant 授权的用户/workspace 数据视图
├── safe/      package-private、版本化持久状态
├── tmp/       当前 package activation 的 tmpfs
└── mnt/       外部卷与跨 workspace share 的显式绑定
```

映射原则：

- `/app` 和 `/deps` 是由 assembler 控制、对用户和应用不可写也不可伪造的运行时投影；映射真实 sealed object pages，而不是复制文件。
- `/app` 是“当前包实例的 self root”，不是已安装应用列表。shell 的 `/app` 是 shell，自 shell exec 出的新程序拥有自己的 `/app`。
- `/deps/<alias>` 只暴露 consumer 直接声明且 provider 显式 export 的内容；传递依赖属于其直接 consumer 的私有实现。service dependency 走 InterfaceId，不进入文件树。
- `/deps` 的 read 不自动授予 execute/load。被允许载入进程内的 RuntimeCode 成为宿主信任闭包；需要隔离的插件必须是 provider process。
- `/app`、`/deps` 可以投影 PackageRevision 中的 immutable symlink，但 link 只在当前 PackageInstance 的 exact namespace 中按 D108 解析，不能补出未声明依赖或另一个版本。
- `/bin` 只发布 action，不提供二进制字节来源，也不接受 symlink entry。用户检视环境通过 assembler inspect，而不是从 `/app`/`/deps` 反推全局安装状态。
  NamespaceRevision固定到该workspace ActionView的binding与访问规则，不把整张当前action表
  递归嵌入PackageInstance身份。新lookup读取当前已提交AssemblyHead，返回的ActionHandle再
  固定该版本；旧进程的新lookup可以看到更新，已有ActionHandle及其`/app`/`/deps`不变。
- `/mnt/<binding>` 只来自明确的 volume/share capability；不存在所有进程默认可见的 `/disk`。
- `/data/<username>` 中的 username 是稳定 UserId 的可读投影，不是 owner。Identity Service 改名、禁用或 tombstone 用户时，VFS 仍以 UserId/PrincipalRef 判断既有对象；同名新用户不能接管旧对象。credential、members/group 数据库不投影进任何原生目录。

原生 root 不提供 `/usr`、`/lib`、`/etc`、`/var`、`/home`、`/dev`、`/proc`、`/sys`、`/boot` 或 `/packages` 作为权威接口。设备、进程、网络、workspace、包和内存使用 typed service/cap handles；只读诊断投影按需提供。Linux/POSIX 兼容环境可由 libOS 在其 sandbox 内合成 FHS、`/dev`、`/proc` 和 overlay，但不能改变原生安全模型。

交互终端同样不通过原生 `/dev/tty` 表达。进程从 `InitialHandleTable` 获得 exact `ByteSourceHandle`、`ByteSinkHandle`、`TerminalControl` 或 `TerminalEvents`；兼容层可以在自身 namespace 中合成 `/dev/tty`，但路径不能扩展 controller、workspace focus 或 physical seat 权限。

当前host装配检查已能从同一checked ContentBindings派生`/app`与`/deps`的只读内容描述：
完整self与完整显式export集合，保留原相对路径和entry类型，缺省optional不生成alias。
RuntimeCode export的可读成员集合不因executable选型而缩小；读取未选variant的bytes仍不
授权载入它。该派生不产生NamespaceHandle或执行权。七根的host静态组合已接入完整
Content/State来源核对、ActionView可见性、私有tmp额度、DataGrant和完整外部view检查；
当前尚无运行VFS或NamespaceHandle发布，见[输入设计](../../../openspec/changes/poc-to-target-cutover/namespace-input-design.md)。

namespace持久输入与DataGrant撤销的完整前置见[namespace授权设计](../../../openspec/changes/poc-to-target-cutover/namespace-authority-design.md)。
七根由同一checked选择派生，data/mnt不得隐式开放owner整树、合并权限或用子mount覆盖
已有授权目标。持久binding path按UTF-8原bytes比较，无大小写/Unicode规范化；显示owner
alias必须显式标记，完整Namespace保留显示投影，相关实例投影仍保留稳定owner与授权边界。
静态view closure已按完整有界描述检查cycle与mount遮挡，并重算每条child revision；
来源认证、完整Assembly外层wire与VFS运行验收仍待完成。
