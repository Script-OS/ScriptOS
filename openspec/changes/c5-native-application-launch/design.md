# C5 普通用户的包发布、装配与 Native 执行 — 设计

## Status

PARTIAL IMPLEMENTATION；现有权威继续有效。[tasks 2.2](tasks.md) 已交付普通 SYSTEM 的共同 kernel/wire 身份机制；完整 F1/F5 和实际生产授权/启动消费者仍开放，证据边界见[实施方案](implementation-plan.md)。

## Context
输入：[Native执行](../../../docs/architecture/execution/native-elf.md)、[启动退出](../../../docs/architecture/execution/startup-and-exit.md)、[包发布](../poc-to-target-cutover/package-publication-design.md)、[装配身份](../poc-to-target-cutover/assembly-identity-design.md)、[Action](../poc-to-target-cutover/native-action-design.md)。
F1/F2先交普通SYSTEM公用启动，不依赖User；F3以后才依赖A–E的用户消费者出口。start-stack-binding-integrity、request-deadline-boundary-integrity及Native version/layout合同冲突必须在受影响consumer前单独关闭。

## Decisions
1. 先交付普通SYSTEM launch，由本地assembler初始scoped grant和machine service policy授权；供loader/VFS/Env等自举。User纵切随后消费已验证初始包及D真实认证/admission，两者共用密封launch机制，kernel重验、PM消费permit。再接用户staging/Promote，不用catalog-only替代安装验收。
2. staging是workspace获授权内容，不等于可执行包。Promote复用原完整manifest/object/provenance/current-trust验证、publication journal和first-published-wins；普通请求经正确DelegatedCall/charge进入SYSTEM，provider不能借自身raw权限洗白未授权输入。
3. PackageRevision是内容身份；PackageInstance/AssemblyRevision是exact选择；raw对象/CAS成功和Package发布/Assembly激活是三个提交点。Promote成功但Head未改须显示“已安装未激活”，不能伪装全事务回滚。
4. 持久Assembly外层wire固定同源Actions/Content/Service/State/Capability/InteractiveProfile，引用全闭包先durable，再由唯一writer CAS Head。safe新分支先由VFS准备/持久，StateBinding与新AssemblyHead同一CAS变得可见；旧writer已停且lease撤销，不兼容schema无exact迁移Action拒绝。新lookup取新Head，旧Action与运行进程固定旧revision；失败/reply-loss按原operation恢复，禁止按同名最新provider重解。
5. 单次Launch固定Action、Namespace、EnvView、InitialHandles、NativeCodeClosure及MM布局。所有映射/escrow/资源在Draft/Prepared完成，StartCommit内无策略、分配或provider IPC；commit后不得补身份/stdio。
6. loader消费actual ET_DYN、exact direct binding和真实symbol/relocation corpus；W+NX写窗口只在Draft，完成后关闭、RELRO、W^X、fence.i，初始栈kind/pager/population必须机械核验。未知ABI/note/version/relocation稳定拒绝。
7. 真实多member至少包含一个非纯R_RISCV_RELATIVE依赖调用和两个合法版本选择；相同consumer PackageRevision配不同provider必须产生不同closure/instance/assembly，程序结果证明执行了被选版本。
8. ordinary heap/stack沿已定MM/commitment/pager路径，不照搬BootRoot grants；D122单Threadconsumer仍保留page-local结构/隔离/unknown/quarantine/D90要求，不因单Thread删安全收尾。
9. /app和/deps是目标进程自己的exact投影，读取bytes不授load权；/bin Action不能被文件或symlink替代。readonly借用首个实际consumer必须完成D130来源/attachment闭包。
10. pre-Start失败撤准备/escrow且不发布进程；post-Start失败通过D90完成CompletionRecord和资源reclaim。旧revision保留到所有引用退出，M1不实现全局GC，容量不足拒绝而不删live内容。

## Interface Gate
补完整Assembly/Head格式、用户Promote服务操作、Action lookup/launch接口、权限来源、EntryContract固定slots、ordinary MM loader/receipt边界。复用当前正式Native ABI与StartupData，任何变化按版本策略hard cut。

## Validation
从SDK clean build真实包；登录后single-member运行、资源与CompletionRecord；Promote/Head每持久点恢复；多版本deps调用、旧Action pin；ASLR/guard/W^X、heap合法fault/unknown/D90；wrongUser/namespace/EnvView/handle和过期deadline拒绝。host与ELF通过不代签VU first-entry。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出F1, F2, F3, F4, F5的前置、模块、提交/失败和验收。Target语义已闭合；wire字节布局/实际profile数值在首个规格/工件切片产出，当前没有运行完成证据。
