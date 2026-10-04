# data、safe、tmp 与 mnt（原 §2.13.3）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.13.3 data、safe、tmp 与 mnt

`/data` 表达对象所有者，而不是 Unix home：

```text
/data/<username>/     稳定 UserId 所有的数据，经授权后的稀疏视图
/data/@workspace/     WorkspaceId 自身所有的共同数据
```

username 是 Identity Service 当前 login/display alias 在该 workspace namespace 中的投影；它可变且只能用于查找/展示。安全判断、快照、审计和计费绑定稳定 UserId。`@` 前缀保留给系统命名。用户改名只生成新 NamespaceRevision，不改变对象身份和已签发 handle；删除后新建同名用户也得到新的 UserId，不能继承旧目录。未授权用户目录或子树在 lookup/枚举阶段不可见；由某用户启动也不等于应用自动获得该用户完整目录。workspace 成员治理资格或共同 group 对等不等于可以读取彼此数据，跨用户读取仍需所有者或有效 group/DataGrant。

`/safe` 的隐私所有者是 package：

- 默认 `/safe/user` 绑定 `(WorkspaceId, UserId, PackageId, SafeBranch)`；
- 明确声明并获授权的 `/safe/workspace` 绑定 `(WorkspaceId, PackageId, SafeBranch)`；
- 普通 shell、其他包和文件管理器不能浏览或修改内容，但用户可查看占用、备份、清除和决定卸载后的保留策略；
- 新 PackageRevision 从旧 safe revision 建 CoW 分支，迁移成功后与新 AssemblyRevision 原子提交；rollback 同时恢复旧 assembly 和 safe head；
- 同一 safe branch 只有一个 write lease。并行不兼容版本绑定不同分支，不提供通用 state merge。

M1按D139将升级准备与可见性分开：停止旧writer并撤write lease后，VFS创建受限candidate SafeBranch并共享旧root；同schema继承，不兼容schema无exact批准迁移Action时拒绝。新branch先durable，assembler再以一个AssemblyHead CAS发布新代码与StateBinding；VFS不另持全局“当前safe”选择。未发布候选不能被普通lookup取得写权，失败保留旧Assembly/分支；workspace rollback则按[M1选择journal](../lifecycle/m1-runtime-composition.md#8-fork分支选择与rollback)恢复全部参与版本。

StateBinding固定owner/scope、PackageId、branch和schema/迁移选择，普通safe写入只更新
branch head，不要求重建Assembly或代码实例。snapshot分别固定assembly与safe heads；
rollback即使检出相同装配bytes也必须干净重激活、重新认证本代对象并取得write lease，
不能用内容相同恢复旧handle。旧branch的写权回收完成前，新实例不得取得第二份写权。

`/tmp` 属于 PackageInstance activation，退出、withdraw、rollback 或重新激活时清空，永不进入 snapshot/sync。`/mnt` 保留源对象的 owner 与计费归属；grant 只赋予访问，不把外部或其他用户数据变成当前应用所有。

应用生成但希望用户感知、管理和在卸载后保留的图片、视频、项目或文档必须进入用户授权的数据对象，不能依赖 `/safe` 取得用户数据所有权。系统无法仅靠后缀判断语义，但权限 UI、配额、备份和发布策略应把“用户数据”与“应用内部状态”明确分开。
