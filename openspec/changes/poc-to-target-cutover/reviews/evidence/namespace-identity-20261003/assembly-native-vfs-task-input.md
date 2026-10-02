### ASM-1 AssemblyRevision、NamespaceRevision 与 ActionHandle

- **Status**：`ACTIVE`（仅C4无用户装配输入准备；C5用户Head/启动尚未开窗）
- **Depends on**：PKG-1、LIFE-1、IPC-1；normal 用户 launch integration 另依赖 IDENTITY-1。
- **Goal**：实现 Actions、PackageInstances、ContentBindings、ServiceBindings、StateBindings、CapabilityPolicy、AssemblyHead journal/CAS 和增量 reconciliation。
- **Required gates**：T1–T6；多版本 direct binding、同一PackageRevision在两个合法exact closure下产生不同PackageInstance/AssemblyRevision/ActionHandle、old ActionHandle pin、provider death/rebind、HeadCommitted 前后 crash、single writer、inspect 脱敏、assembler recovery/death journal replay。
- **Deferred（D71，2026-09-07）**：无需包装二进制的直接 RPC action 保留为长期目标；
  参数/结果、stdio、取消/completion 与授权契约先设计，再开 M1 后 consumer 切片，不计入当前 ASM-1 M1 出口。
- **Deletes**：平面四字节注册名、运行期同名 lookup、PM `/bin`/provider 策略、路径选镜像。

### NATIVE-1 ScriptOS Native ELF、NativeLoadPlan 与 Rust custom target

C4 只构建/验证普通 Native artifact、依赖 corpus 与装配输入；首次普通用户 StartCommit/执行
在 C5 的真实 admission 路径验收。C4 的 host/ELF checkpoint 不代签此运行证据。

- **Status**：`ACTIVE`（仅C4普通工件/catalog消费；C5用户装载/执行尚未开窗）
- **Depends on**：ABI-5、MM-2、PKG-1、ASM-1、LIFE-1；正式 Native runtime heap 依赖 MEM-HEAP-1 的 M1 切片（D122），纯 target/ELF codec 不因此等待 heap runtime。
- **Goal**：提供 Rust custom target、linker policy、CRT/`_start`、panic/allocator、StartupData/EnvBlock parser、最小 libOS 和 package builder；输出真实 `ET_DYN` PIE/PIC、`NT_SOS_ABI/IMPORTS`、content/runtime-semantic PackageRevision inputs与detached signed BuildProvenanceAttestation，先跑通 single-member LoadPlan，再以真实 `/deps` 多 ELF corpus 完成 edge-bound eager relocation、GOT/PLT、TLS/RELRO；StartCommit 前 exact ABI/InitialThreadPlan 核对。
- **Required gates**：T1–T5；hello/coreutils 由 SDK 从零构建、malformed ELF corpus、segment/relocation overflow、ASLR 多次启动、W^X/text relocation、unknown note、dependency/version/symbol mismatch、两个版本并存、同一PackageRevision在两个合法exact closure下得到不同NativeLoadPlan/closure digest/cache entry、至少一个超出纯 `R_RISCV_RELATIVE` 的真实依赖调用、old kernel revision拒绝、无 runtime path/SONAME 搜索。
- **Native identification gate**：临时§81按授权修订：ordinary v1固定OSABI/ABIVERSION=0/0，
  以必需`NT_SOS_ABI/IMPORTS`与manifest全等核对表达ScriptOS身份，不为header标记维护LLVM分支。
  C3仍是缺少ordinary notes/promote的pre-v1输入。custom target/linker、producer、完整Native
  semantic profile与正反corpus必须按同一契约闭合；不接受0/3双值、GNU retain漂移或签名后改头。
- **Deletes**：`--oformat=binary` flat app、固定 VA image、PM copy image、QEMU loader app source。

### WASM-1 Core bring-up 与 Component/WIT 正式路径

- **Status**：`TODO`
- **Depends on**：ASM-1、LIFE-1、IPC-1、PAGER-1。
- **Goal**：先用真实 Rust Core target 验证一进程一实例，再固定 Component Model/WIT/`wasm32-wasip2` profile；adapter 只映射当前 Process 已持有 handles。
- **Required gates**：T1–T5；validator corpus、start/instantiate side effect 后 trap进入 D90、host-call wait/cancel、memory.grow commitment、WASI random/stdio/clock 无 ambient fallback、Native/WASM EntryContract 等价选择且不静默换轨。
- **Deletes**：手写 131-byte fixture 作为正式 ABI、import 直接绑定旧 syscall、共享 runtime 进程承载互不信任应用。

## 10. P4：VFS、namespace 与持久数据语义

### VFS-1 typed file/directory/object handle

- **Status**：`TODO`
- **Depends on**：IPC-1、AUTH-1、ASM-1、PAGER-1。
- **Goal**：保留现有 `FileSystem/Inode` backend 价值，但公共接口改为 NamespaceHandle/DirectoryHandle/FileHandle；open 一次绑定 exact object/generation/rights，后续 I/O 不重复路径鉴权。
- **Required gates**：T1–T5；NotVisible、handle revoke、rename/open 竞态、provider crash、partial I/O、read-only FileRevision mapping、无 PID/HPA/path ambient authority。

### VFS-2 原生 namespace 与 data/safe/tmp/mnt

- **Status**：`TODO`
- **Depends on**：VFS-1、ASM-1、PKG-1。
- **Goal**：assembler 构造 `/bin ActionView`、package-local `/app`、direct `/deps`、`/data/<username>`/`@workspace`、package-private `/safe`、activation `/tmp`、capability `/mnt`。
- **Required gates**：T1–T6；多用户不可见、DataGrant synthetic view、safe CoW migration+rollback、tmp 清理、mnt owner/charge不转移、普通应用不能遍历 Assembly/Package Store。

### VFS-3 capability-scoped symlink

- **Status**：`TODO`
- **Depends on**：VFS-1、VFS-2。
- **Goal**：实现 D108 `TargetText + ResolutionRoot`、Follow/NoFollow、readlink、bounded expansion、directory revision validation。
- **Required gates**：T1–T5；绝对/`..` 逃逸、窄 grant 委托、link swap TOCTOU、自环/互环/超长、dangling、package undeclared `/deps`、`/bin` action伪造、backend NotSupported。
- **Deferred**：hardlink、普通应用动态 mount、shared-writable file mapping。

### VFS-4 容量、revision 与 durable file boundary

- **Status**：`TODO`
- **Depends on**：STORE-1、VFS-1/2。
- **Goal**：消费 DEV-1/STORE-1 的可信 physical capacity fact，实现 thin-provisioned
  quota/reservation、system/others/own 脱敏统计、statfs 可再分配量、file/data/safe
  revision commit、D99 所需 flush receipt。M1 只要求识别容量和报告当前 grant；向用户
  提供 workspace 扩容选择及修改 grant 的事务后置。
- **Required gates**：T1–T6；quota 并发、共享包逻辑/物理计费、other workspace隐藏、write crash points、rollback、flush unsupported/failed。

## 11. P5：workspace env、stdio、terminal、focus 与 shell

C5 的 M1 交互闭包只接受一条顺序：

```text
InteractiveGateReady
  -> trusted login -> authentication -> exact workspace admission
  -> assembly/namespace/env prepared -> detached TerminalSession
  -> shell StartCommit -> ControllerReady -> local seat attach
```

这不是新的 task 或服务，而是 IDENTITY-1、ASM-1、ENV-1、STREAM-1、TERM-1 与 SHELL-1
共同交付的集成事务。PM 直启 shell、默认 UserId、raw getchar、shell Live 后直接抢 UART、
以及 shell exit 推导 machine shutdown，都必须在 C5/C7 对应删除门归零。

