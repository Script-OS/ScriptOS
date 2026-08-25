# 启动文件系统与启动交接（原 §2.13 主干）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.13 启动文件系统、运行时 namespace 与容量

### 2.13.1 启动交接

启动文件系统采用分阶段交接：

1. 只读 bootfs/initramfs 只包含启动 SoS kernel、BootServiceSet、PM、block driver、persistent store client、bootstrap Package Store/assembler，以及该 generation 声明的 Identity/Credential/Entropy roots 所需的最小对象；
2. boot handoff 验证 authenticated generation/BootServiceSet；kernel-private
   `BootRootMaterializer` 在 source lease 仍存活时占住全代真实 authority slots：每条 mapping
   的 Prepared lifecycle slot、每页 Resident slot、exact page-table path 和 VM leaf-ledger slot。
   reservation token 原地保存在唯一 materializer 的 fixed-capacity journal 中，不以 free-count
   回执代替；随后为每个 RootImageMapping 铸造一个 MemoryObject，令 resident page 依次经过
   `Reserved -> Materializing -> Live`，消费 typed zero/copy/verify/seal receipt，再 prepare
   resident attachment、PTE、InitialLayoutSeal 与全部 unpublished StartPermit；
3. 所有 root resident receipt 联合提交后，ledger 只进入 `SourceReleasePending`；HiveBase 按
   exact root-set digest 持久幂等撤销 source lease/boot reader并返回 release receipt 后，才进入
   `RootsMaterialized`。失败回滚则必须改用 materializer cleanup digest 对应的 source rollback
   receipt，不能无回执清账；随后只先 StartCommit PM，PM 按 RootProcessSpec DAG 启动 SYSTEM MM
   到 `StartedNotReady`；
4. SYSTEM MM 以 sealed initial table 中唯一 `BootMemoryHandoff` permit 导入 boot registry/
   namespace high-water/layout/resident accounting；kernel 联合提交 ownership transfer、
   materializer retirement 与 MM Ready。失败时保持 MM not Ready并使 generation rollback/
   unhealthy，不能先 Ready 后补账；
5. PM 在 MM Ready 后继续按 DAG 启动其余 bootstrap roots；block 服务建立唯一受控的数据面，挂载并验证 persistent raw store；
6. SYSTEM Package Store 恢复对象索引、引用账本与 sealed cache；Identity/Credential Service 恢复各自 SYSTEM-reserved store并发布 ready epoch；Entropy Service 恢复时不得重放旧 DRBG state，只有 approved source 通过 health policy 后才发布 CryptoReady；
7. 对需登录的 normal workspace，Identity Service 验证认证会话与 membership并签发 WorkspaceAdmissionHandle；bootstrap assembler 读取目标 workspace 的 AssemblyHead/AssemblyRevision，构造最终 NamespaceRevision；
8. 对最终 root 执行原子 pivot；bootfs 从普通 namespace 隐藏并在不再被 bootstrap 引用时回收，`/tmp` 重新建立而不是继承 bootfs 内容。

不得把 bootfs、FAT `/disk` 或临时 RAM store 当作 NORMAL 环境的持久根。恢复环境必须明确展示失败原因，并且不能把不完整环境发布成当前 AssemblyRevision。
