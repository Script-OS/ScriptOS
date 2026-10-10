# fs 全局状态逐项补查（2026-10-04）

基线 `277a3248960d096c3879dc2218e7be61021d2a3c`。本轮在既有 [VFS/Environment 审计](20261003-vfs-environment.md)之后，仅补查 FS-VFS/FS-RAM 的 Rust 全局状态、初始化和实际消费链；不重复其 inode 生命周期、宽 offset 与 FAT 目录 offset 三个项目，也不将旧 backend 当作正式 VFS。727个仓库物理输入在执行前冻结，包含34项其他工作持有的 tracked 设计修改；实际编译的19个本地 dep-info 路径全部已冻结，没有测试后补取源码。工具链、stdlib和外部 registry 源码的全部字节不在快照内，不声称完整可重现构建环境。

**确认一项 P2，修复未实施：公开 safe 的 fs 全局可变状态未表达线程和借用 owner。** 原 `RamFs::new()` 受 Rc/RefCell 的语言约束，公开无参 global 却允许不同 safe 调用线程重新取得同一状态。registry 同样依赖隐含单写者，并允许发布、跨线程重新取得非 Sync descriptor。统一归 [filesystem-instance-state-ownership](../../filesystem-instance-state-ownership/proposal.md)，4项任务均未勾选。提案优先使用已有 RamFs 实例、删除未消费的可变注册支架，没有新建 registry 或状态 authority。

## Task/spec 和实际检查

[fs README](../../../../crates/fs/README.md)持有原 FS-VFS/FS-RAM/FS-LORE/FS-FAT 机制边界。原模块选择 `Rc<dyn Inode>` 并注释单 hart，合法局部实例不因此需要支持跨线程。本轮依据 Rust 的 safe 抽象义务核对全局旁路；[UnsafeCell 文档](https://doc.rust-lang.org/stable/core/cell/struct.UnsafeCell.html)明确内部可变性不解除 `&mut` 独占义务，也不自动同步线程访问；[Send/Sync 文档](https://doc.rust-lang.org/stable/nomicon/send-and-sync.html)说明非 Sync 类型不能由 safe 抽象绕过共享约束。

原命令 `rustup run stable cargo test --locked --offline -p fs --lib -- --test-threads=1`，默认 features、专属 target、incremental/debug关闭，**15个唯一原测试一次通过，0 failed/ignored/filtered**。初始只读 inventory限定所请求的文件、列出14项；完整 stdout 多出 `vfs::walk::tests::strip_tmp_prefix`，Root回溯到执行前已冻结的 walk.rs，完整 census补齐15项，没有新增测试或重跑。FAT feature-only tests 本轮未运行。随后原库 build单独成功，不计作测试。

三份 `#![forbid(unsafe_code)]` consumer 链接原 fs rlib、仅生成 metadata：两个线程各自调用 RamFS global、registry 发布含 Cell 的 descriptor并让另一个线程重新取得，以及首个 RamFS 引用跨第二次 global 仍存活，均编译接受。第四份局部 RamFs 移入线程的控制代码以 E0277按预期拒绝。**这四项检查全部没有执行其中函数、没有启动线程，不是15项原测试或修复后结果。** 源码与语言规则据此确认接口缺口；没有实际并发、UB、guest故障或用户可达性运行观察。

Luna扫描407个已跟踪 Rust 文件，记录全部直接入口与生产调用；Root复核物理源码和 dispatch。Atlas遵循 project(open)与局部查询，global缓存行号362与物理363不同，以下采用冻结物理行号；局部查询的空结果不证明全仓无调用。

首次提案 strict 校验因尚缺 `.openspec.yaml` 的机器可读 skip_specs 标记失败；正文已有同一范围说明。补齐配置后重验新提案和umbrella，原失败日志、初版prepare和修正记录保留。这是审计交付配置修正，不是OS测试失败；原测试和编译检查均未重跑。

## 逐项核对

`ram` 指 `crates/fs/src/fs_impls/ramfs/mod.rs`，`reg` 指 `crates/fs/src/vfs/registry.rs`，`svc` 指 `crates/sos-services/src/bin/service_vfs.rs`。

| ID | 原任务/语言合同 | 实现、结论与证据界限 |
|---|---|---|
| GF01 | 原 FS backend 与 C5 正式 VFS 分期 | fs README:24–32、原 VFS 审计 V01/V19和C5 handoff/implementation-plan区分旧机制与formal服务。本项修正旧库所有权，不重开 C5，不认定 `/app`/`/deps` 已运行。 |
| GF02 | 实例由真实存储持有 | ram:103–125的 RamFs持 Rc<RefCell<Inner>>，new建立真实独立状态，set_clock受动态借用检查。原7项RamFS tests均使用new；跨线程move对照E0277，合法的单线程实例设计成立。 |
| GF03 | safe API不能隐藏并发前提 | ram:359–371将含非 Sync 实例的 Option包为 unsafe Sync，全局safe函数不接收owner。仅编译的双线程无捕获调用被接受，确认P2；没有执行竞争。 |
| GF04 | UnsafeCell不解除独占借用 | ram:366每次重新形成 &mut Option，即使已经初始化；此前返回的共享RamFs引用可跨下一次调用使用。仅编译alias consumer被接受，结合原unsafe块确认借用前提缺口；不声称运行时检测到UB。 |
| GF05 | 公开入口覆盖初始化旁路 | fs/lib:16–19、vfs/mod:30–32、fs_impls/mod:10–15、tmpfs:7–9分别把公开fs init引入registry reset和RamFS global；RamFS init也公开。只隐藏global名称或给初始化增加注释不能闭合所有入口。 |
| GF06 | registry写者与发布必须有owner | reg:49–73为static mut TABLE加Relaxed atomic LEN；init先reset LEN后写表，register做查重、load、slot写、LEN发布。atomic LEN不保护非atomic TABLE访问。safe线程入口仅编译被接受，与GF03同归一个owner项目。 |
| GF07 | descriptor共享不能绕过非Sync | reg:25–47两个trait都没有Sync约束，register接受static dyn，look_up在任意线程返回同一对象。含Cell的safe consumer被接受；只锁表或加强LEN ordering仍不能保证返回对象的共享合法性。 |
| GF08 | registry查找的当前范围 | reg:77–86按LEN读取表并调用descriptor.name；全部已跟踪源码只在register查重调用look_up，无外部生产查询。未执行registry竞争，未把潜在callback重入另列确认缺陷。 |
| GF09 | 初始化与真实服务存续 | svc:164、998–1001、1004–1034在GO后进入tmp init、fs init及两次注册，随后原IPC请求循环。本轮是静态接线核对，没有新guest或GO运行验收；safe库不能依赖唯一实际bin消费者替所有调用者证明前提。 |
| GF10 | 全部RamFS实际消费者 | svc:795提供tmp root，1523/1926更新时间，1936 walk，1970调用原write_bytes；Root对账全部5处。修复应沿同一实例借用，不在每次请求new，也不把静态返回换成另一个隐含global。 |
| GF11 | 最小状态与真实查询需求 | svc:788–839的TmpMount/root及backend_fs、1275–1335的请求dispatch实际以match选择backend；注册表的create未被生产路径消费。优先删除未消费注册支架，不为了移表新增owner实体；纯metadata和原mount描述按真实消费保留。 |
| GF12 | 不可变/纯helper不扩大范围 | mounts.rs静态表不可变，planned_names返回新BTreeMap，walk只消费借入FileSystem。本轮原mount/walk/defaults tests通过；没有把这些helper列为全局可变状态问题。 |
| GF13 | 原测试证据边界 | 15项完整stdout与冻结#[test]、函数物理行、模块全名逐一对齐；原init双调用test只证明顺序调用未panic，不证明多线程或live borrow。registry无专门原test，本轮也没有执行thread consumer。 |
| GF14 | 与已有backend修复分开 | 原 VFS V06/V07 inode复用、V10/V11 offset缩窄、V27 FAT目录offset已有三个提案；arena满时copy-on-write NoSpace是原显式合同。均不重复立项；tmp write交界在新design列出协调要求。 |
| GF15 | 不把host模型当formal服务 | C5 E1–E4的VFS wire、namespace/data/safe、symlink、Environment consumer仍待实施。没有修改权威正文、formal格式、capacity/grant或原task勾选，也没有C5 apply/登录/shell/普通应用运行证据。 |
| GF16 | 审计交付与输入保全 | 测试前后727输入与34foreign字节一致，3个metadata检查和1个预期拒绝均原库consumer；完整stdout/stderr、源码slice、manifest、严格验证和独占缓存清理另存。导航暂存使用HEAD加本轮插入，其他工作保持。 |

## 交付与复验

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/filesystem-state-20261004/manifest.json)保存冻结输入、原执行日志、15项census、源行切片、编译接受/拒绝以及发布与清理记录。只读验证命令：

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/filesystem-state-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/filesystem-state-20261004/verify.py --current
```

本轮只交付审计和一个PROPOSED项目；不修改OS实现，不用safe接口的编译证据推断guest已经损坏，也不用原串行测试通过否定源码已确认的语言合同缺口。
