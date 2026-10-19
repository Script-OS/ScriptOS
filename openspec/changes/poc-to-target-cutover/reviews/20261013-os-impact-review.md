# OS 影响测试与扩散性 review（2026-10-13）

## Scope

固定输入为 `a01c8102cc292c41fb25ccb87862ab192694785e`。从最近的完整 provenance
集合校验和 assembler 完整输入保留改动，沿 Package → assembler → Native SDK →
SYSTEM MM → kernel Source/回收 → HiveBase/设备核心检查影响。本轮未确认需要新增
proposal 的产品缺陷；已把结果与 coding 聊天「完成 M1 阶段实现」同步。

当前仍为唯一 `C5-FIRST-USER-ACTIVATION`。本轮只新增 review 和索引，不修改产品、
架构、ABI、债务 baseline、任务勾选或原预算；不将本轮 Host/库编译结果升级为
普通启动、用户登录、C5 exit 或 M1 完成。

权威依据：`openspec/dev/implementation-guidelines.md`、`openspec/dev/testing.md`、
`docs/architecture/storage/immutable-package-store.md`、
`docs/architecture/execution/native-elf.md`、
`docs/architecture/system-services/memory-service.md`、D113/D130，以及
`docs/interfaces/storage-formats/package-record-v1.0.md` 和当前 Source wire codec。

## Review

| 检查点 | 当前结论与边界 |
| --- | --- |
| 完整证明集合 | `package-native-core/src/native_elf.rs` 的集合入口检查非空/整份512-byte边界、完整bytes严格顺序、每份的同revision/current epoch/独立roster/签名。`DependencyBindings::check_forest` 沿整图入口重验，未看到只验第一份或从历史policy取得信任的路径。真实full/stripped图的既有正反回归通过。 |
| verified winner 的私有寿命 | `system-services/src/assembler_catalog.rs` 保留原完整PackageRecord、catalog、所有objects/provenance；manifest借用该唯一record。候选只有在原final Clock/epoch和MM outer clear成功后返回。完整输入、forest revision关联、Clock/clear失败回归通过，未看到owner-window借用逃逸。 |
| 内容事实与运行权限 | checked graph/CollectedAssembly不铸造Source或普通AS权限；Source观察/全文读取和runtime target关联仍经原SDK及owner。内容合法不代替当前grant、实际MM custody、Namespace或StartCommit。 |
| MM公平恢复 | `mm_registry_source.rs:228` 已轮询所有未结算或未known-ACK记录，包含known Building/Sealed；unknown birth按原exact tuple Cancel。cursor只调度，不保存第二份权威。`bin/memory-manager.rs:446` 已在实际Receive循环接线；本轮通知coding避免重复实现该已有机制。 |
| 费用与ACK | `mm_registry_source.rs:440` 只在实际MemoryControl观察Closed/Unallocated时单次退款；unknown/Closing保持原费用。业务ACK未知保留原record，known ACK之前阻止后续覆盖。相关完整services/kernel Host回归通过。 |
| 物理关闭与引用 | `objects_sealed.rs:1042` 的Closing且refs>0返回WouldBlock；最后引用后仍需原cache/virtual实际closure、HS ACK和RP消费或exact absence证明，才推进PhysicallyClosed。不能把keeper死亡、普通Close或超时当成退款。 |
| 代际与退休 | `objects_sealed.rs:374` 及原MM journal在后续admission完整预检后才退休已ACK旧owner；容量拒绝、generation耗尽及stale identity不复活旧对象。未确认重mint、旧代污染或重复结算缺陷。 |
| ABI/SDK/内存/设备扩散 | shared、runtime-native、mem、security、layout-core、entropy-core、virtio-block-core、virtio-mmio-core的Host库回归通过；另独立kernel formal-m1与SYSTEM services整库通过。它们未实际驱动guest、DMA或HS物理ACK。 |
| Native证明边界 | pinned nightly的源码指纹/递归界10项通过；两个库custom ScriptOS RV64 check及HiveBase none-elf库check通过。本轮未生成或验收root/kernel ELF、Stack/SP proof、signed machine/raw或QEMU。HiveBase的none-elf目标不用于ScriptOS Native root。 |

Source链由独立subagent只读复核；执行计数由另一subagent复核。主线程保留失败尝试，
自行核对原日志及最终计数，不依赖子报告代替测试结果。

## Validation

原始日志/退出收据/输入清单临时保留于
`target/evidence/os-review-20261013/`，不提交原始产物。
`inputs.json` 对冻结Git输入逐文件保存SHA-256；1,926份文件与冻结输入一致。
Host使用stable `rustc 1.99.0 (b940084d7 2026-09-28)`；cross使用项目固定
`nightly-2026-07-20`，使用自有Cargo home/target，不改coding的缓存或live资源。
收口后清理本run自有源码副本、Cargo home和Host/cross缓存；保留19份原日志、
退出收据、输入SHA清单及`review-receipt.json`，可从上述Git输入重建。
共享工作树后续coding修改不属于本轮冻结范围。

`openspec validate poc-to-target-cutover --strict`（使用bundled Node）RC0，
限定review/index的空白与相对链接检查通过；未提交或清理coding的并行产品变更。

| 门 | 结果 |
| --- | --- |
| `cargo test --locked -p packaging` | RC0，36个suite汇总，429 passed / 26 ignored，包括完整integration，不过滤native_notes或provenance负例。 |
| `cargo test --locked -p package-native-core` | RC0，11项库test + 1项compile-fail doctest。 |
| `cargo test --locked -p scriptos-system-services --lib --features c4-memory-import,package-verification` | RC0，414 passed / 0 ignored。 |
| `RUST_MIN_STACK=67108864 cargo test --locked -p sos-kernel --lib --features formal-m1` | 第二轮RC0，1351 passed / 5 ignored；ignored要求实际Native M1输入，本轮未提供。 |
| 八个支撑库Host门 | RC0，513 passed / 0 ignored；原Host栈设置64MiB，未改变任何目标OS栈。 |
| Python验证器/harness | 六组60 passed：SYSTEM restart21、C4 verdict15、C3 harness3、process ownership8、terminal wait3、Native sort bounds10；全部为宿主或合成测试。 |
| custom ScriptOS RV64库check | 第二轮RC0，package-native-core及SYSTEM services，`c4-memory-import,package-verification`；不包含m1-boot producer输入或真实Entry/ELF验收。 |
| HiveBase RV64库check | RC0，`--features c4-memory-import --target riscv64gc-unknown-none-elf`；仅编译。 |
| 债务默认/zero门 | 两条实际命令均RC1；PID/Message808/800、raw HPA/GPA627/610；zero门另拒绝其他已有非零债务。 |

成功完整套件合计：Rust **2819 passed / 31 ignored**，Python **60 passed**；
这是执行计数，非去重后的unique测试数。失败/未执行尝试如下，不能合并成全绿：

- kernel首轮漏设项目已有Host线程栈，启动1356项后在
  `anonymous_commit_publishes_with_ready_mm_then_captures_exact_fault` stack overflow/SIGABRT，
  RC101，无完整测试汇总。失败日志保留；按原formal入口64MiB Host设置复跑通过。
- 首轮custom RV64 `--offline`缺`rustc-literal-escaper`，RC101，未开始产品编译；
  同样`--locked`联网补齐依赖后的第二轮通过。
- 首轮把HiveBase加入x86 Host库门，`sbi-rt`的RISC-V寄存器在x86拒绝，RC101，未执行测试；
  后续八个Host库独立执行，HiveBase用其实际RV64目标check，不用stub冒充HS运行。
- HS stack测试缺actual ELF/readelf/objdump输入，CLI RC2；未执行HS stack测试，也没有guest证据。

支撑库复现命令：

```sh
RUST_MIN_STACK=67108864 cargo +stable test --locked --lib \
  -p shared -p runtime-native -p mem -p security -p layout-core -p entropy-core \
  -p virtio-block-core -p virtio-mmio-core \
  --features shared/c4-memory-import,runtime-native/c4-memory-import
cargo +nightly-2026-07-20 check --locked --lib \
  -p package-native-core -p scriptos-system-services \
  --features scriptos-system-services/c4-memory-import,scriptos-system-services/package-verification \
  --target targets/scriptos-rv64.json -Z json-target-spec \
  -Z build-std=core,alloc,compiler_builtins -Z build-std-features=compiler-builtins-mem
cargo +nightly-2026-07-20 check --locked -p hivebase --lib \
  --features c4-memory-import --target riscv64gc-unknown-none-elf
sh crates/boot/check-architecture-debt.sh
sh crates/boot/check-architecture-debt.sh --expect-zero
```

## OpenSpec Disposition

没有确认新产品缺陷，不新增重复proposal。真实Package keeper death → physical close →
MM单次退款 → business ACK、全部Sources、ordinary MM/AS/Start及实际 `/app`/`/deps`
继续归原 [C5 Native launch](../../c5-native-application-launch/tasks.md) 的
`2.1y.3a`及其producer/death/unknown子门。本轮不勾选这些任务。

默认/zero债务失败已存在于原umbrella和C7删除门，继续阻止完整formal/M1验收；
不抬baseline或过滤命中。当前未安装QEMU、未提供本轮signed producer输入，真实guest及
ELF/预算联合门仍开放。后续coding交付新切片后，应冻结新输入并按其实际caller、Source、
failure/death和目标预算复审；本轮结论不能代签新输入。

## Follow-up: Current C5 Changes

本节是同日后续输入的独立审查，不覆盖上文a01c810基线的历史结果。
主线程从基点加当前working tree冻结1936份文件；完整SHA-256/长度与命令收据
在`target/evidence/os-review-followup-20261013/`。仅面向功能、生命周期、
资源预算和软件工程；不新增runtime owner、registry或框架。

### Results

| 范围 | 本次证据 | 边界 |
| --- | --- | --- |
| publication Source修正 | 冻结源码services全套417/0/0；正式Native-first接受/权限漂移拒绝回归通过。 | 原失败E0603保全；Package publication/IPC仍是fixture。 |
| Native扩散 | 同源实际SYSTEM assembler ELF构建、原VU形状门、原131072B静态栈门通过，最大119776B；排序证明10/10。 | 不代签完整machine/SP、其他root、Guest或普通Start。 |
| VFS单节点codec | 独立7/7：原3项+4项边界测试，24552次修复checksum的节点单字节变异、252次Head变异；接受值均安全迭代并byte-exact reencode。实际shared文档测试2/2。 | 隔离harness使用同版codec与本地CRC32C适配，非全链fuzz；无tree editor、raw/Head CAS、Guest或重启。 |
| Source/keeper/MM扩散 | 只读live源码前后五文件hash一致；sealed15、assembler28、MM source5全部首次通过，合48次执行。 | 不是全仓冻结副本；与417套件有重叠，不累加成unique数量。 |

VFS固定输入SHA-256为
`b0eb8421f4f5e00ce9dae8eacb307d3bee92195a8dadf585465775c7b42e8816`；
独立harness使用host rustc1.88.0，主线程Cargo/文档测试用stable1.99.0，
Native用nightly-2026-07-20。独立命令、代码和日志分别保留于
`target/evidence/os-review-vfs-20261013/`与
`target/evidence/os-review-source-lifecycle-20261013/`；其结果不冒称同一目标工具链或Guest。

### Engineering Review

- 原publication coverage复用同一PackageRecord/Source列表，code projection继续由
  checked LoadPlan独立给出；没有为coverage建立第二个映射owner。
- 新VFS视图字段私有且只能从完整decode产生，iterator消费原不可变bytes；
  encode先完整预检，拒绝时保持输出未变。未发现应增加通用抽象或registry的需求。
- MM恢复保留原pending Source journal、轮询cursor和typed物理Close/业务ACK；
  新Host joint没有另造费用账本。unknown状态仍不等同Closed/退款。
- 新joint直接构造caller/creation并直接关闭keeper，回调没有执行生产RV64
  `dispatch_source_memory_control_inner`、实际D90/Receive或IPC Move。coverage测试
  也未提供完整non-code dependency的selector→AcquireSource→MM零映射链。
  这些是原3a开放门，不能把Host通过当成其关闭依据。

本次未确认新的功能缺陷，不重复立项。已更新
[publication Source修复收据](../../assembler-publication-source-permission-integrity/evidence.md)
及其正式回归切片；完整预算/Guest继续开放。VFS当前只有codec/module导出消费者，
E1 tree/runtime、snapshot/fork/rollback验收沿既有任务，不把缺失实现伪称本片回归。
固件构建可复现性由coding在`firmware-build-path-reproducibility`单独立项，
本节未执行或接纳该修复。

本轮收口：两项OpenSpec strict、`git diff --check`与本轮相对链接检查通过；
测试后Cargo/crates/machines/targets输入与冻结manifest无漂移。已删除本轮专属
Host/Native编译缓存，保留源码快照、输入SHA、命令、失败/成功日志和实际ELF
（`target/evidence/os-review-followup-20261013/native/scriptos-assembler.elf`）；
清理收据在同run的`cleanup.json`，未清理coding或其他run的资源。

## Follow-up: Native Machine and Build Publication

原完整producer `native-candidate-v2`已完成20次调用。独立核对671份冻结源码
及731项保留输入/ELF/dep-info/raw/proof事实，并在新目录实际重跑原
`verify-formal-m1-native-stacks.py`：SYSTEM9/NORMAL4共13根全部通过
Native形状、原调用深度与canonical最低SP投影。SYSTEM assembler为
119776/131072B；Package余量最小，127712/130800B（3088B）。输入为独立
Native17 test generation，公开test trust roster已按自建密钥配置；正在编辑的
ordinary MM/Native18实现不属于此输入，不继承结果。完整记录见
[原修复收据](../../assembler-publication-source-permission-integrity/evidence.md)。

本次确认一项构建功能P2：原固件脚本最终mv失败仍打印就绪/exit0。
已在[现有固件change](../../firmware-build-path-reproducibility/review-20261013.md)
登记并交coding修复，未重复立项。两份候选固件逐字节相同支持同host路径独立
构建结论，但平台、boot/Guest与原期望摘要替换分别仍开放。

ordinary MM联合实现前做了12项跨层合同核对，矩阵在
`target/evidence/os-review-ordinary-mm-contract-20261013/review-matrix.json`。
已同步coding两个实施约束：ACK物理lease退休不能立即丢掉exact terminal/key，
否则lost ACK后无法取得known ACK；exact重放应先查原retained operation，
再决定调用首次创建preflight（已有同LA/launch时其返回AlreadyCompleted）。
这两点是待实施合同/接线检查项，没有把尚未完成的实现宣称为现有bug。

实际HS ELF后续复验：同一candidate-v2的`boot-formal-m1.elf`
（SHA-256 `068d2d04aa8f3525a341d23f9c16c318cc5eb75e244cd7c2b85039af41d5c9f6`）
按冻结源码原`verify-formal-abi.sh:512`调用原HS checker/test，首次均RC0。
`_start`为123552/131072B、余7520B，bootstrap trap深度0；exact assembly
contract及13项辅助回归通过。九份输入前后hash一致，未修改预算/源码或重建。
命令、工具与结果在`target/evidence/os-review-hs-20261013/`。这仍只证明
静态HS执行栈与汇编合同，不证明Guest启动、中断压力或运行时生命周期。

两份actual M1 kernel原静态片段随后首次通过：从冻结
`verify-formal-abi.sh:580–1271`逐字执行，保留原64KiB bootstrap与全部符号/
边界/递归/预算检查。SYSTEM/NORMAL各51条runtime roots通过，最深
`formal_progress_generation_exit_rust`为236800/507904B；bootstrap
`_start`为65344/65536B，余192B，restore前缀0/0。输入hash前后不变。
本份M1输入未复现历史C4 D130超限，不能反向覆盖另一输入的失败或代签
完整ABI脚本；新ordinary存储/初始化合入后必须重跑同源门，不能借本次
余量声明未来可用。完整命令/原报告见
`target/evidence/os-review-kernel-budget-20261013/`。

SYSTEM9 Ready实际运行的限定收据亦经独立只读复核：
`/tmp/scriptos-m1-20261013-system9-candidate-first`的原strict parent validator通过，
21个事件严格包含9个exact Ready request/reply及额外restore/finish，manifest
预期role/digest集合全等；88项实际watched输入重新hash匹配，12文件完整、
前后输入相等、observer为原模板。QEMU为512MiB/1hart，本轮review未另跑
Guest/重启；候选固件仍是test输入，harness退出不是orderly shutdown，
不证明NORMAL、ordinary Start或完整固件平台矩阵。审查脚本开发中曾误比较
raw JSON摘要与canonical JSON摘要、以及tuple与JSON array，修正本地checker
后使用原validator通过；没有修改运行收据或重试产品运行。命令/结果在
`target/evidence/os-review-machine-20261013/ready-observation-review.json`。

固件P2最终已修正并复验：mv失败和目录目标均明确非0/不报就绪，正常
发布字节全等，摘要拒绝仍有效；关闭原firmware change 1.3a。完整平台门
及固件摘要更新仍开放，详见其[最终发布复核](../../firmware-build-path-reproducibility/review-20261013.md)。

## Follow-up: Firmware Platform and Ordinary Owner Admission

候选固件平台覆盖已推进。reviewer 实际另跑保留的 standalone probe ELF，六项
startup/getchar/HS-VS illegal instruction/timer/SRST 观察精确通过；发布 bin 与产品
期望摘要、先前双路径候选完全一致，已核原完整构建发布日志。首次 reviewer
QEMU 启动因缺动态库路径在 loader 退出127，补齐环境后通过，原失败保留；
未把 probe 扩称 ScriptOS 生产 scheduler/普通应用覆盖。OpenSpec strict 使用已有
bundled Node RC0。详见[固件后续复核](../../firmware-build-path-reproducibility/review-20261013.md)
及 `target/evidence/os-review-firmware-platform-20261013/`。

新 ordinary retained creator 静态复核确认 ACK 保存 acknowledged terminal/key，
exact replay 与 first-allocation duplicate scan 分离，回应上一节两个约束。
仍需澄清已 ACK 记录的后继回收合同：实现要求旧 child LA generation 已退休；
同一 live child LA 的不同 LaunchOperation 即使逐项 NoCreator/ACK，仍保留每项槽。
原设计要求连续取消超过槽数，但未明确每次取消必须 Close child LA。
已向 coding 提交该具体容量行为，等待业务身份约束及实际入口测试，不先把
未接线范围或合同歧义登记为确认缺陷。当前源码快照/后续分析保存在
`target/evidence/os-review-ordinary-new-20261013/`；上一版 Native 栈结果不覆盖本次新增存储。

RAM 门 `106→110` 已独立核实为新增服务镜像保留区的4个 extent：六区间不重叠、
边界对齐，FrameLedger 对重复/包含保留原因只计一次。512M/1024M 实际日志与
独立区间核算分别得到256/110/146和512/110/402；原失败日志也已是110。
没有放宽帧预算，接受该过期断言修正。详见上述固件 review 及
`target/evidence/os-review-ram-20261013/`；有限 resource matrix 不替代普通启动验收。

## Follow-up: Same-disk SYSTEM9 Restart

`/tmp/scriptos-m1-20261013-system9-candidate-restart` 已终结为 PASS：九组 exact
Ready request/reply，额外 restore 和 finish，共21事件；802.7676秒、无 timeout、
QEMU/GDB RC0。独立只读运行原 strict validator 分别核 restart 与 parent，重新
hash 100项事实；两次运行各12个文件集合、原observer和manifest roots全等。
首次运行停止磁盘与restart before均为
`70d65e22d6c6bfa930bd43d9e3dcc69b74e0a8bd3decbe8e9dcb92a6db1dd592`，
不同于producer seed，证实使用保留磁盘而非重新格式化。parent全文件在restart
前后不变。review脚本首次通过，结果见
`target/evidence/os-review-machine-20261013/restart-observation-review.json`。
这接纳实际同盘SYSTEM9 Ready重启观察；reviewer未另跑第二台Guest，未证明NORMAL、
ordinary Start或orderly shutdown，也不把磁盘摘要变化单独当成业务持久化验收。

ordinary owner的11文件独立快照审查现已收口，确认新缺陷0、执行测试0。
除同live LA取消回收条件外，全局oldest前缀遇不同assembler即停止回收；在多
assembler接线前还须明确退出/后继进展合同。两个机械行为已同步coding，分别
标记合同/验收缺口；未借静态推导冒充实际满槽回归。精确重放、ACK丢回复、
原lease清理和独立checker未发现确定失配。三份live源码已漂移，快照结果不能
覆盖其后修改。机器记录为 `target/evidence/os-review-ordinary-new-20261013/review-result.json`。

## Follow-up: v3 Native Prerequisite Budget

coding 的 `native-candidate-v3` 完成20次 producer调用后，因 PATH 缺少 LLVM
工具在原 Stack/SP 入口失败，未生成 `completed.json`。该失败并非预算超限。
reviewer 对原冻结输入及保留ELF使用原 checker、新输出目录和已有LLVM工具
绝对入口独立执行：13根 Native shape/call-depth/canonical最低SP门全通过，
输入稳定。SYSTEM assembler为119680/131072B，Package仍为127712/130800B；
全部根数字、精确命令和原报告索引见
`target/evidence/os-review-v3-proof-20261013/review-summary.json`。
原producer失败保持，独立proof不会补写其completed状态。

reviewer首次误假定sysroot含`llvm-readelf`同名文件，preflight失败；原始记录保留，
后续使用已存在的`llvm-readelf → llvm-readobj`工具入口，在另一新目录通过。
原10项sort-bound辅助测试以同一v3源码、July20 `FORMAL_RUSTC_BIN`全部通过；
原源码pin新增仅既有1MiB格式上限从子模块移到父模块，无sort/recursion变化。
已清理本次专属25.8MB Host helper，保留所有源码、命令、输入hash和报告。
此片仍是未接入ordinary consumer之前的Native静态前置；MM完整输入checker尚未
形成实际wire调用路径，不能据此承诺接线后的栈/heap容量或Guest成功。

同一v3实际SYSTEM/NORMAL kernel随后按原gate首跑均RC0：各51个runtime roots，
最深generation exit仍为236800/507904B；bootstrap `_start`为65344/65536B，
restore前缀0/0。新增16槽的MemoryControl原位初始化没有增加本次启动路径的栈峰值。
`FORMAL_RUNTIME_STORAGE`从v2的`0x1bec000`增至v3的`0x1bed000`，增加4096B
属于对齐后的持久存储；不能将其当作栈增长或单槽sizeof。对应kernel SHA分别为
`e5d13a09a6667024b6182b0538c12f4337e27e607974bbffb5073da923ed7486`和
`90a7c472f25fe9c95f22d9365c21fdcaa316142c979120ee0e4f470b5e20971b`。

v3实际HS ELF（SHA `3ca49e9b13486ba11b1b6d545ba677082ec5b05248224dc5b18952584a102431`）
的原checker及13辅助测试也首次通过，`_start`为123552/131072B、bootstrap trap0。
未重建任何kernel/HS、未调整预算；完整输入、逐次命令和报告见
`target/evidence/os-review-creator-budget-20261013/`。v3冻结早于最终旧fixture entry的
`cfg(test)`收窄，输入边界明确保留；后续v4已生成不同ELF，不能自动继承以上预算结论。

## Follow-up: v4 Actual Input Acceptance

v4原producer已生成completed：20调用、672份编译输入、13根Native proof PASS，
`runtime_admission=false`。独立只读audit重验732项源码/include/实际保留ELF/dep-info/
raw/proof事实全部匹配；另外核原proof的332项实际输入输出、前后集合全等及15次
原checker调用RC0。没有重复构建或重复执行13根检查；本轮接纳的是原v4完整收据，
不是给v3原失败补写成功。v3→v4编译输入唯一差异为
`lifecycle_ordinary_creator.rs`将两个旧直接创建入口收窄到`cfg(test)`，完整diff身份
已保存。审计脚本和结果见 `target/evidence/os-review-v4-machine-20261013/`。
当前普通MM接线仍不在这份Native proof中，Guest结果仍需绑定实际新输入。

v4 actual SYSTEM/NORMAL kernel与HS原gate也分别首跑通过；两kernel各51 runtime
roots、bootstrap65344/65536B，HS123552/131072B、trap0，exact assembly通过。
三份实际ELF和原源码末尾hash稳定，报告与v3逐字节相同；本轮确实重验了新ELF，
没有仅引用旧结果。辅助checker/test及其domain同hash，13项helper tests沿用v3
已通过收据。输入、原命令和结果见 `target/evidence/os-review-v4-budget-20261013/`。

C01容量观察现已由实际owner测试确认：同live LA16次NoCreator/ACK后第17次
新准入ResourceExhausted，旧exact重放不变；Close/re-Narrow后key17准入、旧key
Query/ACK为StalePermit，AS pool无变化。1个针对性测试通过，没有将其当作修复。
完整范围及后继合同已登记到原3a开放任务，见
[实际容量review](../../c5-native-application-launch/evidence/20261013-retained-creator-capacity-review.md)。
首次review测试enum路径编译错误保留；限定路径后首次执行通过，1945份冻结输入
稳定、自有360.5MiB编译缓存已清理。多assembler prefix阻挡仍为静态待验项。

2026-10-14 接续复核：上段多 assembler 待验项已由保留的 C02 实际 owner 测试
确认。A key1 终态 ACK、child 退休后空闲；B keys2–16 每次终态 ACK 并退休，
B 第16轮仍耗尽。只有 A 自己的新准入先释放 key1，B 后继才释放自身15条记录。
这证明全局 oldest 选择带来跨 caller 进展依赖；不等同于真实 wire 或死亡路径验收。
首跑1 passed，1944份非测试输入稳定；原命令、完整测试和六项工件 hash 此次复核
全部匹配，容量证据及原3a开放项已更新，未改变产品实现或增加槽数。

本次环境恢复后的可用性核对也确认：v4 历史收据引用的732个 `/tmp` 文件现均
缺失，原候选源码、Native 工件及 v2 restart 目录不可用；工作区内审计脚本和收据
仍在。保留历史执行结论，但不能据这些收据宣称现在仍可重验原工件，也不能将其
用于新 joint 输入的验收。缺失清单见
`target/evidence/os-review-resume-20261014/v4-availability.json`；coding 已收到
持久目录保留和绑定新输入重新验收的要求。

同日 MM heap 最小实验确认两个独立 P2：候选把 FullyMapped 的零编码字段
committed_size 误判为2MiB；修正此条件后，全表按 GVA 查找仍将其他 root 的合法
同址对象误拒。真实 parser/stage 与四种 selector 对照 RC0，763份输入稳定，
原依赖失败及两次被证伪的测试预期保留。两项已登记原3a并同步 coding，见
[heap import review](../../c5-native-application-launch/evidence/20261014-mm-heap-import-review.md)。
这只是 Host 上的候选判断对照，实际生产修复和 Native/Guest 启动尚未验收。

持久候选随后修正两项 heap 判断并提取唯一 `approve_boot_wired_heap`，Native
初始化调用同一函数。独立 attempt5 逐字编译该函数，异GVA及跨AS同GVA合法流
均通过，非零 FullyMapped 字段控制仍拒绝；768份输入无漂移。有限修复验收已回填，
实际 Native 地址计算、allocator 与 Ready、总 resident/import峰值和栈预算仍开放。

ordinary wire codec 有限审查也完成：冻结114份 shared 文件，5项独立 Host 测试
通过，Header 1856次单bit变异中943项可规范往返、913项拒绝；另核七phase、
Query/Cancel、附件形状、整数/长度边界、control selector与序列化envelope。
没有新增确定 codec 缺陷。两目标codec hash未漂移，执行期间另外四份policy/
system_boot文件的并行变化已单列；不据此接纳后续新接口整代。原始证据见
`target/evidence/os-review-wire-20261014/result.json`，实际IPC、完整Header重放owner、
chunk累计游标、Native和Guest不在本次范围。

进一步扩散到真实机器规则表后确认 P2 集成阻断：七phase加入后共22条，原单set
上限仍16，实际 initial MM Endpoint profile 被原 checker 拒绝。逐条往返、顺序和
七phase子集均通过；原全表失败保留。总池又由sets乘单set上限推导，修复须避免
无意使256 pooled翻倍，详见[阶段容量review](../../c5-native-application-launch/evidence/20261014-ordinary-phase-capacity-review.md)。

同轮 MM 原方法 Host 模型确认无key明确拒绝记录耗尽32槽、旧ACK漏选新Source
清理两项P2；静态另定位key0 Cancel使用Query selector的调用类型不一致。
2 tests通过只证明反例，实际trap效果为模型输入；coding已开始修复且源码漂移，
新修复未由旧测试代签。已在原3a登记[进展review](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md)，
完整IPC、资源收尾及Guest仍开放。

后续修复复验：P01连续97次仅Header拒绝及P02 ACK后Source先Close未知再成功
均有限通过；provider Query→同key Cancel通过但实际consumer未验。新P04由实际
方法确认：后继Header在分配容量失败前删旧ACK记录，返回拒绝却破坏旧查询，
须把退休移到成功准入提交。12项测试包含该反例断言，不等于全部修复通过。

单set22且保留pooled256的容量修复也通过真实kernel安装/幂等/不足零效果；242条
已装后再装22拒绝且原seal保持。机器工厂超集7个Endpoint共47条。但同轮实际
全Endpoint检查暴露旧Entropy Fill被新budget0 Buffer分类误拒；原codec接受相同
bytes，新kernel安装返回InvalidSet。两项新问题已回填原3a并同步coding，最新
实时修复尚未纳入冻结证据；Native/Guest和整代预算不由Host结果代签。

新冻结修复有限验收：P04首跑2项通过，覆盖三种旧记录的分配拒绝零效果、原
Header重放、正常后继才退休及unknown保留。Entropy修复最终6项通过，机器
7个Endpoint/47条规则恢复，实际default-feature kernel编译、Entropy2+MM22安装
与幂等、七phase精确形状通过。首轮reviewer旧phase预期失败保留，仅修测试预期；
未变的256池饱和测试沿用原收据。原反例不删除，真实IPC与consumer仍开放。

独立MM Native原命令构建通过，735文件稳定、135 dep输入留档；实际ELF
SHA e5b34c077e6a8544105a2c0dbd55bd8e3df946750d1525bfb5d484d684f78f78，
独立2MiB/zero-file/RW/32KiB对齐堆段通过。原静态门RC1停在sort证明输入
指纹失效，尚无调用链栈预算结论；要求重审闭包后恢复原门，不能直接刷新hash。
详细事实见[heap Native预验](../../c5-native-application-launch/evidence/20261014-mm-heap-import-review.md)。
完整Native13、canonical Stack/SP投影、整代启动及Guest继续开放；原3a任务已更新。

继续扩散到provider/kernel实际分派后确认P05静态集成阻断：MM为全部Begin phase
先发Validate，而kernel仅接受Header/SourceMove的Validate；四种Chunk与Finalize
无法进入实际业务分支。已保留双方源码快照并同步coding、登记原3a，实际IPC
仍待回归。此前codec/policy绿灯未被扩大成完整调用链验收。

同轮frontend只读复核未发现新增确定缺陷：已知失败待Invocation Close成功才释放
pending，SourceMove未知结果冻结原请求而不自动重发。现有generic测试不足以
代签Ordinary专项；coding正补测试。MM新增source_selection初始化参数晚于此前
Native冻结，不继承旧ELF结论。

P06实际registry方法与逐字handler guard的Host反例确认：错误ordinal的SourceMove
被拒、Close未知后，fresh Move把拒绝引用计入已接受数量；后台随后关闭新接受
引用，却留下原拒绝引用并丢失pending。最终attempt2首跑1项通过证明缺陷，
checked/Validate/Close结果为明示夹具，不跨P05代签完整wire。最初deadline模型
可达性已撤销并保留原日志。发现已同步coding，登记原3a进展review。

资源扩散复验未发现新产品反例：原packaging测试核第三窗口SYSTEM-only及三类
页账各+2、MM heap单次计费通过；旧两窗口断言失败已登记测试维护，独立三窗口
完整对照通过。最终Native ELF、整代import与物理预算仍开放。

新增profile emitter P2已实际复现：原生成器对机器manifest profile输出29条规则，
遗漏ordinary_phase，同冻结shared实编译29个E0063。33项packaging失败已逐项分诊，
多数在旧MM fixture准备阶段失败；不据此声称覆盖已恢复，也不把测试维护债务
扩成独立产品bug。证据与原3a规则任务已更新，coding收到实际失败产物。

生命周期全链路复核另确认：assembler为WorkspaceSeed，死亡不会自动触发仅
非Active整代下运行的MM死亡收尾。原MM死亡路径存在；活MM的pre-Finalize
已知key收尾仍须实际seed死亡/expiry驱动。design旧全代重启假设不能代签此门，
已保持原3a范围登记，未用人工死亡模型声称Guest验收。

新heap SourceSelection参数的原定向测试在当前fixture构造失败，前置
AbiRequirement摘要不一致（虽数字ABI18），尚未触及新增检查。两次失败和
诊断保留，旧Host/Native结果不外推。coding已获具体digest和依赖闭包要求。

SourceSelection后续有限复验通过：新740文件冻结稳定，三个原定向测试通过，
额外workspace单轴错配拒绝，原producer实际输出plan/image/selection字节保留
并核hash。输入为机器独立pre-ELF批准与原测试ELF，因此闭合新增scope判断
的Host门，不代签完整content fixture、实际Native或Guest。旧ABI失配快照的
失败没有覆盖，新Native日志仍缺全输入绑定；原3a对应任务已更新。

P06后续修复有限通过：740文件冻结、原新增test与独立控制首跑2pass；拒绝尾
连续性保持，0/1 accepted prefix下新引用不当业务接受，Close逐项恢复且ordinal
不受污染。Finalize仅静态确认，实际IPC仍待验。相同快照P05仍无条件Validate，
保留开放；不将Host库绿灯外推到RV64 handler或当前Native。

真实MM ELF→RootImage有限验收新增：独立保留eb3a5800…ELF，原ignored测试
实跑1pass/0ignored，SYSTEM/NORMAL/Some三组输出经原Shared再次解码。
每组唯一512页堆、1页StartupData；测试64KiB栈profile下virtual928/preserve785/
resident926页，八项工件hash已核。此项不代签完整machine预算、原ELF编译输入
代际或Native栈门，详细边界写入heap evidence及原3a。

Emitter修复有限验收通过：原29条规则及置入实际MM22后的43条profile均经生成、
编译、执行，分别8816/13072 canonical bytes全等，七个非零phase完整保留。
后者是序列化隔离构造，不代签真实整代artifact批准；旧失败及12项新工件hash
保留。原3a任务已整理为当前剩余门并链接完整历史证据，未删减验收范围。

新consumer独立Host核验：741输入冻结，原owner/NativeHeap/consumer的1项6场景
通过，确认P03首次Header明确拒绝后缺Query恢复，以及P07已得key后Chunk尚未
Start即确定到期却直接fatal、缺held取消。已同步coding并登记原3a；已知key后的
业务拒绝取消/本地Source及LA关闭控制通过。trap是夹具，未声称Guest泄漏或D90
完成；三次review夹具失败与后续通过均保留。

双Borrow原选择器/独立实际Chunk编码与生命周期、Reply及四项旧路径回归通过。
新的phase校验已修改，旧P05谓词问题不再当当前源码；pending/preview/revalidation
实际Receive仍须联合验证。证据及版本漂移在ordinary-progress evidence登记，
未以局部helper通过关闭完整IPC/Native/Guest门。

P05后续执行原bounded Receive入口，双Borrow Start成功入队后被单附件门拒绝，
期望成功测试RC101；原single-bulk对照RC0，诊断断言错误的RC0不当交付通过。
生产调用顺序确认此门早于新hook；SourceMove双附件同门静态受阻。冻结源码与
所有失败/诊断日志保留，已同步coding并登记原3a，不外推Guest。

Native18 fixture迁移后新741源完整packaging lib首跑166/32/22；assembler第三
窗口测试恢复且exact mapping/负向控制保持。27项旧MM fixture提前失败仍遮蔽
原测试意图，其余5项分类已登记phase evidence。生成源码oracle只差29处格式，
两边phase字段齐全，不重报emitter缺字段。原失败与新结果并存，完整producer
覆盖门仍开放。

P03/P07新consumer有限修复通过：741冻结输入，1项8场景加4原runtime测试首跑
RC0。原Query恢复key再Cancel、未Start确定到期退休后held Cancel均通过；未知
Start/descriptor Close不清未决，持续Query拒绝不制造终态。主树3a状态已更新，
旧反例保留，原方法/Host回调不代签kernel故障注入、IPC/Finalize、D90或Guest。

known-key Reserved扫描修复亦有限通过：743输入、独立2项及原新增1项首跑RC0，
实际cursor下公平轮转及ACK后拒绝尾清理保持。原kernel owner不变未重复测试；
key0 unknown后caller退出仍开放。Receive本轮又实证SourceMove选择失败及双附件
commit旧断言panic，已纳入P05，coding后续修改须新冻结验收。

955a033a新冻结Receive有限复验通过：SourceMove原实际对象交付、四Chunk真实
journal与独立完整envelope/commit、SourceMove交付前expiry custody，以及原
single/control和非ordinary负控均通过。两处原test import须在evidence修正才
编译，失败历史保留；不代签PTE/bulk返还、实际MM provider、Native/Guest。
随后publication接口识别/default cfg发生产品修改，已另排复验，未继承旧绿灯。

packaging v3完整742源回归178/20/22：旧32中26转绿，27项旧MM fixture前置
全部解除，23项实际通过。新增14项M1 fixture因新machine roster不同步提前
UnknownSigningKey，其余6项具体分类入phase evidence。原Shared实读两代catalog
确认两个Action及完整2节点依赖边未缩减；C4逐phase合同断言保持。结束已有9项
输入漂移，完整覆盖门仍开放，不把冻结失败当最新源码结论。

Receive新增publication识别/default cfg复验8项通过：原ordinary测试无需修改，
同op14非MM/不同revision的generic single保持、dual拒绝，无c4原single/control
构建与测试通过。结束变化只在test区，production段逐字相同；P05此有限层更新
通过，未扩大到真实MM provider、bulk映射返还或Guest。

SYSTEM/NORMAL合同4原定向测试通过：SYSTEM新增14–16，NORMAL/旧C4 assembler
保持4–8，Ready/slot及SYSTEM-only两页窗口有原测试控制。C4词表断言疑点经实读
方法及执行撤回，13是退休词表输入，不表示每行必须含>13操作。无新finding，
细节/版本归属已入phase evidence。

packaging v4覆盖恢复：同743输入default与实际joint C4配置各198/0/22，原220测试
名称及22 ignored集合完全不变，旧20失败全部通过；身份fixture/exact ABI与golden
迁移保留原断言。结束无漂移，主树3a此有限门更新，Native/环境ignored及Guest
不在本轮结论。另静态核七phase调用链一致，现有ordinary caller test只测root选择，
完整Header/Reply/LA/bulk联合认证和真实MM dispatch仍是下一集成门。

当前key0来源追踪11份稳定源确认：首次Validate非canonical错误已改为MM fatal，
业务Header Reply丢失发生在MM保存known-key之后；未找到正常生产路径留下存活
key0 unknown。历史分支保留，当前归入实际MM死亡/D90联合门，不据假设新增协议。

Native18 machine-a的MM编译来源独立闭合：685项原producer输入无漂移，136项
dep-info匹配，新编译SYSTEM与复用NORMAL同ELF0db3d829…49d8a；2MiB独立heap
布局及arena外control通过。13根编译RC0，但prepare-kernels以InvalidArtifactProfile
失败，尚无post-ELF/Stack-SP/完整整代或Guest；主树heap项只更新有限来源门。

C01/C02当前范围收紧：19份稳定源证明bin只执行一次launch/取消/LA Close后sleep，
不同VM单assembler且MM表独立。历史owner容量限制保留，但未证明当前wire容量回归；
连续重试/多incarnation门按实际交付范围验，当前先验真实关闭和unknown收束。
Header联合fixture预检16份稳定源确认缺完整九根producer source/digest/manifest；
已定位原owner最小连接，未构造替代输入或把已有leaf通过当联合测试执行。

新整代失败分诊：13根实际ELF布局/receipt核对通过，既有同输入目录诊断保留
原页账门，SYSTEM resident3925超3584页341页，各根单独未超；诊断缺执行时
逐ELF hash，不当正式producer通过。NORMAL携带相同MM heap/registry，是资源
扩散但未证功能故障；裁NORMAL不解决SYSTEM超额，最小改动须基于SYSTEM实际
owner存活期，不能直接扩预算。

新增Host日志kernel1367/0/5原RC0、Shared552/0/0已核；kernel未编译caller-host
且缺完整源冻结，不能补签当前全量同源/七phase。pending auth测试静态无确定
旁路，但Header mint/bulk mapping/Source birth为有限Host seam，每phase独立，
尚未执行；建议精确负控status，避免与实际MM连续执行或Guest混报。

MM heap容量依据静态核验：2MiB是四处精确绑定的当前profile而非allocator硬
最小值；314份相关源零漂移、35日志未见原MM有限heap峰值回执。Host checker
成功不证明缩容，须保留完整输入与真实辅助结构共存/碎片及Capacity/OOM/D90
验收。3584是当前批准预算，不是新增永久架构禁令；正式profile变更若有需求/
代价依据，须原OpenSpec明确并统一重验全部资源门，不能只改断言补签旧代。

容量文档发现确定陈旧当前值：四份架构正文仍写C4 8MiB/2048或混入通用4MiB，
main/candidate实现均14MiB/3584；18文件零漂移，沿原3a新增同步待办，保留C3及
历史回执。另414源容量依赖图确认quota/physical/VM/HS单位独立，import精确
P+ceil(8*(38+22R+55O+27P+19B)/4096)须同时受physical与leaf约束；producer
3925不能直接当semantic P。正式profile选择须同步派生数组、GPA后继及双workspace
frame账，并重验原Native/stack/restore门，未选择新数字或代签通过。

coding选择候选16MiB resident、保留Preserve3584/per-root1024/栈/quota；代码与
决策矩阵尚未落地。公式预检给4096slots/8frames、dynamic base0xC5200000及
最大import963632B/236页；原P+T边界与next-fail负控迁移期望已同步。page-record
单项预计新增20页，不能继承旧MM943页结果。PREIMPLEMENTATION receipt保留，
无新构建或正式容量门通过。

16MiB实际743源冻结有限复验9项首次RC0：kernel joint2/C3原2、Shared容量/
codec5，P+T比较器未改，new-boundary/nextfail/fullsemantic+transport负控通过。
自有688MB cache清理，source无漂移；未签新MM1024页根、Native整代或Guest。
四架构正文已正确区分main14/candidate16，原陈旧数字待办有限关闭。新矩阵
C01当前scope及P05引用需更正（12/default10真实但来自joint-resume），历史
packaging/Host证据仍留原代际，未升级成新profile通过。

新full kernel原32MiB Host复跑1367/0/5，Shared显式raw-store等C4配置650/0/0
（default仅lib319）；原工具RC已核，默认stack失败保留。VM71/gateway38的
64MiB子集全部同时在32MiB全kernel绿灯中，不影响产品栈。完整当时源冻结未
绑定，不能代签新Native/Guest。原HS harness来源正当，但model输入非B/七phase；
实际caller-host接B assembled inputs且不调用旧tracked manifest，无需local-kernel
profile env，仍待完整B产物后执行。

矩阵C01/P05/key0更正已有限关闭。F2新增两次AS Move合同歧义沿原3a立待办：
仅取消/死亡在StartPrepare成功消费前走creator detach/scrub/root-ASID，MM→
assembler export不提前移除creator custody；成功StartPrepare Move后才归permit。
现有接线未实现，非已观测runtime故障。B已13根/prepare-kernels RC0、685输入
匹配，正在kernel；新MM ELF已独立保留，不能复用A或提前签整代。旧HS恢复
harness为依赖/编译接口失败，测试未运行，失败日志保留，不迁就产品。

B MM有限根预算独立闭合：685源/136dep、原库与prepared三digest强等，实际
两侧965/821/963页<=1024，唯一2MiB heap512页单计；792保留文件hash父复核。
B两kernel/prepare均RC0，assembly ApprovalMismatch仍阻断HS/stack/整代。
第三MM窗口旧generic排除冲突已确定，SYSTEM专用arm default/joint原定向各
1pass、1960源/88Native输入无漂移；初始NORMAL fixture失败、0tests日志保留。
完整source与新全库143/55/23覆盖恢复仍开。F2 export/StartPrepare两次Move
文档已更正，有限关闭歧义，不等于实际物化/交付通过。

## 2026-10-14：候选历史夹具与公共 manifest 扩散回归

独立分类新packaging 143/55/23：55项均由同policy equality panic中止，但
可能已执行部分业务断言。原220测试保留、8项改名historical、无原测试新增
ignore；default历史夹具首轮198/1/23，C4留存首轮尚无terminal result。
逐root精确memory Eq在夹具拆分时遗漏，已要求恢复原11根limits比较。

另用1960冻结源执行原nonignored machine_provenance integration，原32MiB
栈、offline/locked，编译成功而RC101/1fail：公共生产manifest以generated
3584对比独立4096必然panic。当前文档支持的C4十一根build-c3-*、raw-image及
formal HS/kernel同入口存在静态扩散链；新M1独立new_m1未受此gate影响。
期待production panic的lib测试不能代签当前入口继续可用。此候选接纳前P1
及测试覆盖P2沿原c5 3a开放，保留equality，先闭合支持范围/实际生成输入再验
原入口；不认定C3物理4MiB失效。详见c5容量review对应新节，父核2043hash
全匹配，原失败/source/RC保留；完整source、Native、HS/stack及Guest未闭合。

## 2026-10-14：C真实source消费门与有限修复复验

旧公共manifest回归有限关闭：M1专用配额与legacy C4分离，严格equality及
完整root Eq恢复，历史绕开helper/期待panic测试撤回；独立原integration
2pass/RC0。原220测试名字/ignore恢复，coding两配置lib各199/0/23。
C完整source组装RC0，原20calls含HS均通过；自动Native栈门缺rg失败，另跑
原Native13通过仍不产生completed/完整producer或Guest结论。

真实C generation10交原caller Host，9项全在SYSTEM root8的root-plan bulk
门拒绝；NORMAL root3独立诊断也拒。前者是MM第三窗未接kernel专用门，后者
是两个peer M1SystemEndpointClient被local-only helper拒绝。原3a登记两侧
功能阻断，修复后新冻结验原source/Native/Guest，不能泛化或删窗过关。
实际初始Wired/import辅助页账SYSTEM3083、NORMAL1698均在原budget门内，
不与A含两动态floor的3925口径混算，也不代签运行期峰值或真实物化。

ordinary observer的PhysicalClosed后回退漏检已由原fixture复现，修正版
独立32 Host方法通过，原反例现拒绝；只关闭trace checker，非实际产品回退
或Guest成功。证据与边界已入c5两份review，父7211留存hash核验通过。

## 2026-10-15：修复 Host 通过，D 原 bootstrap 预算阻断

独立新冻结以C generation10实际Source通过两侧原root-plan→blueprint→
admission/resident预算，初始P+T为SYSTEM3083、NORMAL1698页。原九caller
方法/期望和32MiB不变，9pass/0fail，七phase有限Host已执行；Header primitive
mint、bulk/resident/Source birth seam及fresh Runtime边界保留，不代签continuous
MM。父4042留存hash复核通过，旧两侧语义拒绝和错误filter历史保留。

D generation11原20calls与自动Native13通过并有completed，13根ELF/plan/image
及generated approval与C逐字相同。原额外kernel静态门SYSTEM _start66256>
65536、NORMAL66112>65536，各超720/576，均RC1、输入稳定。每侧51 runtime
根、HS原栈及13负例通过不抵消bootstrap失败。原c5 2.1y.3a登记P1并保持原
预算修复；Guest尚未启动，完整Native/Guest和运行期heap/D90门保持开放。

E generation12已通过自身原20calls/Native13、两kernel原静态门与HS/13负例，
原预算不变：SYSTEM bootstrap65344、NORMAL65200≤65536，D栈P1有限关闭，
失败历史保留。686源/366交付稳定，父1105hash复核；scratch复用静态22源
核验未见新缺陷，已有Host focused2/formal1368/default1148零失败日志只按原
命令（无--locked、无原完整compile冻结）接纳，不重跑或追认源冻结。实际E
caller仍在coding验收，尚无Guest结果。原ordinary observer完成只强制LA后
额外restore，不自动等于Clock；完整ordinary运行、heap/D90/F1/F2/M1继续开放。

E随后已完成原九caller，并实际启动ordinary和独立strict SYSTEM9 Guest。
两串口均停在HS protected-store启动FAILED，零events、未到kernel/Ready，
新P1沿c5原3a登记。当前无Guest成功结论，保留实际request/config/raw/日志及
最终进程回执，不由Host/Native绿灯掩盖这个前置阻断。

四个后续exact E诊断已确定PLIC收尾条件：设备ISR0、源pending2、threshold7，
原临时priority1后生产claim0触发WrongState/InterruptClosureFailed→BootIoFailed。
修法留在原bootstrap owner，保存/临时清/恢复threshold，原隔离/回读/终结门
保持；Mock默认扩散已以v2有限修正，原runtime两方法/expect不改。carrier8
closure PASS仅有限接纳，直接HiveBase Host架构编译RC101和首carrier RC1均保留。
F13自身20calls/Native13及同输入原kernel/HS attempt2通过；首轮目录准备失败
不认作产品超栈。实际F Guest及完整ordinary/F1/F2/M1仍开放，证据见c5 progress。


F最终资源审计cb917357…035bc经父1221个文件hash复核；原runtime LIMIT507904、
51根/max238512保持，旧派生262144只更正审计元数据并保留原报告。当前coding
已启动两F Guest并报告进入kernel，仍属进行中，最终回执/九根Ready与ordinary
取消链由独立审计另验；不以进度关闭启动P1或完整运行联合门。见c5 progress。


F原九caller Host另经独立审计9pass/RC0及父744hash，实际只物化SYSTEM9，NORMAL
仅Source结构解析。F Guest初始快照已越过E故障、分别7/9与8/9 Ready，但均无
最终receipt，父787冻结hash只签该PARTIAL快照，运行盘终态未取。启动P1和
ordinary全运行联合门保持开放，未以有限Host替代，详见c5 progress。


F strict SYSTEM9随后原终态PASS/外层RC0，21events及canonical roles[1,2,3,4,5,6,7,8,11]
完整Ready、后续restore/finish通过；686源/67producer输入稳定，独立22d23f84…902fa8
报告经父814冻结hash与九对原event字段复核。有限关闭PLIC前置启动P1，保留E
失败；ordinary取消链仍按自身原回执待验，不代签NORMAL/F1/F2/M1。见c5 progress。


F ordinary随后原终态FAIL：九根canonical Ready后observer MemoryError，20events、
零ordinary_call，GDB1/非timeout，67producer及686源稳定，独立b82fa203…7b4c0报告
经父845冻结hash保全。原reducer因RC1未运行，verdict_error空不代表通过。新P2
登记Snapshot入口raw读用户VA与生产uaccess/SUM路径不等价的观察缺口，实际失败
CSR/PTE未留，不直接判MM回归；原strict PASS保持。按原完整ordinary门修正后
另验，细节/有限模型及官方QEMU来源见progress。F2独立7项namespace/69源MM增量
只作静态review，父692/82hash，未执行新门、不代签实际mapped路径。


Snapshot修正已独立acee0960…f017d核查：默认literal与两个reducer保持，原uaccess
成功后的kernel副本绑定原Snapshot回复，两版35 Host原RC0；父36文件/AST复核。
库预检RC2及v1仅placement后opcode校验RC1均保留，v2后移同一校验时机，actual
新Guest待验，P2不关闭。F2 owner-1另冻687源/父693hash，定位中间Prepared token
取消与预留HS ID被其他owner越过两条接线前缺口，3a已列原机制联合门；快照
新owner无caller、不称已部署回归，新增state的Native资源门不继承F。见progress。

同F/c462重试随后按原1800秒窗口超时：原外层exec-c06bce60…984fc实际RC124，
elapsed1800.245549秒，GDB RC=null、QEMU0为finally清理。19events仅placement+
完整九Ready、零ordinary_call，原reducer跳过，未取得post-nine PC/callback/copy
正证，不能判定业务未执行或区分产品/observer根因。独立f638dc58…f566报告及原
receipt经父799冻结hash、686源与67/4/3终态复核；退出后raw稳定保全。P2及
完整ordinary门继续开放，不延长原timeout、不覆盖先前失败，strict PASS保持。

F2候选另以03:16同片687源/13docs核Native19/MemoryControl7、Shared action6、
实际RV64 dispatcher及MM snapshot/3word consumer静态一致，父838hash；原C3/C4
数值policy、完整Eq与exact拒绝旧major断言保持，未继承F Native资源/Guest。
同片HS专项有限接受exact Prepare ResourceExhausted absence与五原准入方法，
同时保留旧片Source创建重放错误期望及PhysicalClosed待HS ACK的死亡遗漏。
后续只冻四核心文件加一helper，已有限静态接受两处修正：创建重放保持原
AlreadyCompleted/Query合同，death选择与consume共用待ACK谓词，unknown保原
request、无新journal。原strong replay及formal1377/default1148的Host分版保留，
不追绑为本次全源执行；新fixture/catalog、真实HS集成、Native资源和mapped取消
Guest仍各自验收。具体冻结片与父19文件核查见c5 progress。

原HS FrameLedger/WorkspaceMemory完整模块另有20+50项Host原RC0，123输入
run前后稳定；旧69项方法/断言保持、只新增guard3计费，父147文件hash及70
方法名/原日志核符。carrier含完整原生产实现，原测试data-plane doubles仍在，
故只有限接受两模块合同，不代签kernel action6集成、真实VS scrub或Guest。

Native19 G另有自身687稳定源、原20call外层RC0和原Native13栈门通过，新18个
fixture ELF实际note19及catalog原生成链有限核符；Host449/433/433分版与ignored
保留，父1325hash。四静态子门原RC0：BSS各增12KiB、bootstrap65344/65200、
runtime静态最大241728/507904、HS123552/131072及13negative，预算未变；静态
outer工具引用未取得，不从child回执反推outer。新observer已强制action6成功，
旧35方法保持、原first36失败及second36通过分开留证。实际mapped取消、真正
运行资源与完整F1/F2/M1继续开放，原F失败不覆盖，细节见c5 progress。

同G原九caller Host随后9pass/RC0/1382filtered，687完整源run前后等G；原方法、
五typed bulk helper和精确断言保持。实际Host仍只物化SYSTEM9，NORMAL仅Source
结构/digest。G strict自身原RC0/680.706秒、九canonical Ready/21events与restore/
finish通过，父独立核digest/frame/PC+4、完整before/after及停止raw；Source/
Native/slot0均generation14。两门新增56冻结文件、共享687核符；原Host ELF无
run前pin边界保留。不从strict推ordinary/action6/mapped/Clock/NORMAL通过，G
实际取消继续按原新运行验收，旧F失败保留，Snapshot P2及父3a继续开放。

G四静态门缺原outer引用现已增量补齐：父从原historical_fixture会话取得
exec-c74fa6d8…completed/RC0/22507ms，非从child反推，未重跑。前次PARTIAL报告与
536文件映射保持，addendum-1的8a3686cd…1aa63a只关闭引用缺口；G自身静态门有限
通过，实际运行资源及Guest仍由各自原门验收。

H generation15另只改supervisor页表摘要输入：小端借用原512个u64的4096B页，
成功preimage全同；没有新4KiB scratch/owner/ABI，非法叶仍None但错误路径计算
时序不等同。原11测试不变，新增固定preimage golden；完整Host1378/1149、原
20calls/Native13及四静态门均原RC0、687源稳定。实际kernel门正向覆盖批量摘要，
bootstrap65344/65200、runtime最大241728、摘要帧2176B及两kernel BSS均不增，HS
123552和13negative通过，原预算不变。父1050hash核H资源与G新旧证据，资源报告
cc3b05fc…8c48990、算法报告68b03029…b88877af；未发现新的可证明功能缺陷。
这不证明QEMU加速或解释G/F停滞，也不代签H Guest，完整3a/F1/F2/M1仍开放，见c5 progress。

G ordinary原运行随后自然timeout1800.237736秒，原outer exec-a46669a2…RC124；
GDBnull/QEMU0为原timeout/finally路径，reducer未执行，verdict_error空不算PASS。
仅19events九canonical Ready，无ordinary_call；78watch/687源及停止raw保全，父22
新增文件/26metadata路径独立核。新13cd6c9e…b3af14报告不关闭action6/取消链或
Snapshot P2。MM provider的Package-only旧谓词另已静态确认会拒绝批准的assembler
key3/2页窗，BULK-PROVIDER-01/P2沿c5原3a立项；未证明G/H实际走到它，不归因超时。

新DOC-CUSTODY-01/P2捕获旧export保MM cancel至StartPrepare文字与新首次Reply
Move转AS-private的合同冲突；plan和tasks已同步两次线性转交，父11文件/10G源码及
修后3doc有限核符。只关闭文档矛盾，AS typed result预检、abandoned D130、Transferred
wire及真实dispatcher/caller仍是未交付前置；不另造owner registry或认作现有G回归。

F独立有界诊断另已核实际postnine活动：同frame80B Snapshot copy/status0/PC+4及55
Source dispatch尝试，实际停止PC落在BLAKE3 compress。父49文件/686源和ELF指令核符；
240秒主动SIGINT、内层刻意FAIL、独立observer版本，非原ordinary PASS，不证明读取
成功/瓶颈或F/G超时与H加速因果。

H自身原strict RC0/258.637秒/21events九Ready与restore-finish、原九caller9pass/RC0
已另核，78watch/687复合源及366producer/5tools/2authority全符、父50新增文件。实际
Source与停止盘slot0为generation15；Host binary仅事后pin、NORMAL结构/原fixture
边界保持。审计compact JSON派生false已另correction按原编码核true，旧报告不覆盖；
不以这两门代签H ordinary，原运行仍按自己1800窗口验action6与取消链，见c5 progress。

I隔离修法的97aa冻结687源已有限静态复审：精确MC Package/assembler两分支、原
Audit/preReady回退与五处原请求key重验，无新表/预算；完整原Host1383/1150pass、
RV64 check原RC0另列（后者无独立687 run前后pin），父35文件/687源核符。其后两
生产文件另改preReady key3拒绝及Receive revalidate，稳定delta单留，不继承旧Host
结果。BULK-PROVIDER-01和最终源Native/资源/Guest仍开放，见c5 progress。

H ordinary随后也按原1800窗口自然timeout：原exec-ebde091a…RC124，elapsed
1800.237190秒、19events九Ready/零ordinary；GDBnull/QEMU0及空verdict_error仍是
timeout跳过reducer的失败路径。父22新增文件/26metadata、78watch/687复合源及
退出后停止盘独立核符，slot0为15。新e784dd87…08bd7c终态及3dd49a30…639495总
报告保留全部旧报告/correction；actual action6与取消链未获证，不以strict/Host
通过抵消，也不由静态拒绝点或单次PC采样直接归因，所有完整运行联合门继续开放。

I后片Ready/Receive两生产接点另有有限静态接纳：保Package/Audit/key1/2、明确
assembler key3 preReady新拒绝，原IPC重验后读私有scratch并在有效发布前校验；
原revision0暂存copyout仍可先发生，不声称用户bytes零写。e4ca新完整Host1383/1150
及精确方法1pass已原工具/687前后pin复核，父21静态及40动态文件核符。该方法
使用H15 fixture，在通用IPC Receive提交后调用共享validator；不代签Native Receive
拒绝或failed Reply零effect、完整bulk及I Guest。ed38编译失败与97aa旧通过保留，
BULK-PROVIDER-01仍开放，见c5 progress。


I最终e4ca generation16自身原producer20/Native13及四静态门已独立父核：139生产文件、
39资源成员/733输入，53根/HS原预算保持，BSS不增；两runtime根各增736仍在预算。
自身strict原RC0/247.105秒/21events有限通过，ordinary原RC1/409.111秒非timeout，
27events/7调用后entered stop；Header/Catalog已观测、MC终态ConsumedNoCreator，
尚无action6或完整取消链。父22原metadata成员、78watch/687源和gen16停止盘核符；
旧G/H timeout及I派生phase collector修正另留。新增MM-CONSUMER-ROUTE-01/P2：原
Ready-MM缺Buffer.DescribeLocalWindow入口且旧ordinary helper排MM，实际Catalog
consumer必经此调用；Source读/Close原入口另核，不新增旁路/owner/预算。原trace未采
Describe回执，不将静态缺口声称为完整stop因果；完整十caller和后续修法按自身
原源/工具验收，BULK-PROVIDER-01、Snapshot P2、ordinary及M1仍开放，见c5 progress。


I自身完整十caller随后原exec-aed46247…RC0/724.328秒，10pass/0fail/0ignored，
687源及366artifact/5tool/4authority稳定，旧九方法体保留；父原工具及7metadata加
driver核符（i-caller-route-parent-check.json ee218aec…01b0ba）。新方法实际词法序
第4，原HS/Source fixture与SYSTEM9范围保持；该门未覆盖Ready-MM RV64 Describe trap，
不抵消ordinary失败。MM路由静态17文件/687引用已另核，修后Guest继续开放。


J final3617由I加九份冻结delta绑定完整687；后端7文件及MM成对cfg已分别静态接纳，
默认RV64旧Describe行为恢复，未见新确定缺陷。自身Shared319/406、kernel1384/1150、
HS v3完整74和kernel RV64库check原工具通过；父initial/v2 76metadata、final43metadata
及687源核符，原三组首失败保留。HS仅137输入/原doubles，旧1b639生产字节缺口保留；
HS后的metadata失败与实际测试分开，不把后置全源记录当执行前pin。不代签真实HS
写入、PTE、运行期资源、MM Describe/Guest或完整loader，详见c5 progress。


J generation17自身原20calls/实际15次Native proof执行（compile+projection+13门）及四
原资源门已分别父核，424自有文件匹配；687源3617前后稳定，不继承I结果。完整
53根/原预算保持，bootstrap65344/65200、runtime最大241728、HS123552/131072及13
负例通过。实际六I/J ELF section核两kernel BSS不增，HS2985776→2996016，增加
10240字节；新增每槽状态并非零成本。仅接纳实际静态资源，不签运行期压力、
private初始化/PTE/Source/取消闭包或完整M1，实际Guest各自原门另验，见c5 progress。


J strict原RC0/263.882秒/21events及自身完整十caller10pass已各自父核，78watch/687
3617/gen17与停止盘、caller366+5+4均相符。ordinary原RC1/524.825秒非timeout，
28events/8calls/RecordChunk Start WouldBlock10后stop，整链仍失败。实际后继Record
结合同源caller/MM控制流有限证明前Catalog typed成功，MM Describe确定拒绝P2仅
该接点关闭；另立ORDINARY-RECORD-START-01/P2运行验收阻断，现场触发分支待定位，
保原known-no-start收尾与预算，不盲重试或扩容量。完整mapped/Source/取消和M1继续
开放，局部修复不覆盖I/J原FAIL，证据见c5 progress。

K ordinary Start背压恢复有限静态、Host19/449、独立Runtime72和RV64 check通过；
独立72执行前后完整687源同b8、actual binary同81815ca0…f76f210，不追补旧72的
事后pin。generation18原20calls/Native13 RC0已父核124 metadata/17产物及193/139；
K资源/Guest明确未执行。跨层另确认Yield的AS mutation preflight也可canonical
WouldBlock；K原错误收尾保留custody，按已接受有限恢复合同另立
ORDINARY-YIELD-PROGRESS-01/P2。L有限静态只对ordinary明确WB留原Yield，仍64poll，
成功后才Clock重验旧end；没有实际推进或J因果证明。L后续门独立验收，Record阻断/
3a/M1保持开放，见c5 progress。

L generation19自身原20calls/Native13及四原资源门已分别核符；源687同1c3e，原
预算保持、三份BSS等J。observer新增ORDINARY-OBSERVER-RETRY-01/P2：wire反序与
拒合法retry修正后，独立原方法另证新分支会接受换epoch或超Header end，红控制
原片保留；修后两红拒绝、合法retry及MM自身fresh服务期限ACK接受，独立全41
方法前后两Python pin通过。只是验收器/静态资源有限门，旧Guest失败不改判，
完整ordinary/Source清理、Record运行阻断与M1继续开放，详见c5 progress。

L终态：strict原RC0/234.842秒/21events通过，ordinary原RC1/330.184秒/57events
失败；两组原tool/各三PID退出后停止盘、78watch/687L1c3e/gen19分别父核。仅有限
闭合Record第三阶段不进展和client Yield WB覆盖缺口；seq37→45同请求恢复及
后继phase4/5提供正证，不认内核具体背压原因或实际命中Yield-WB。新增两P2：
SourceMove合法Header Borrow+Source Move双附件被NoBulk live early门拒绝，5按
冻结ABI为UnsupportedOperation（非22 WrongState）；observer把entry序与跨服务
完成序混淆，六个倒转不是重复call ID。旧Host七phase helper SourceMove走legacy
invoke_start而非实际RV64 direct入口，修法需补真实入口覆盖。原L整轮不因改
observer而改PASS；SourceMove/order/完整取消/3a/M1继续开放，详见c5 progress。

M eb5 generation20的NoBulk修复仅移除附件数过早拒绝，保原typed/policy；真实
direct-output独立3项、原完整kernel formal1387/default1150及RV64 lib check通过。
原20calls/Native13与四静态门自身通过，SYS/NORMAL首轮缺目录失败保留、v2仅修
接线重跑原门；原预算、53根和BSS保持，两Kernel局部grant digest frame各+32B。
observer新entry/return因果校验原全48通过，旧41 AST及capture/default不变，有限
关闭ORDINARY-OBSERVER-ORDER-01；L57events新预检只过顺序，仍拒SourceMove5，
原L FAIL不改。M自身strict21events通过，普通Guest新67events/非timeout FAIL与
完整caller10另审，SourceMove/完整取消和3a/M1不由静态或Host代签，详见c5 progress。

M actual终态独立核各78watch/完整687eb5/gen20停止盘，父50证据。ordinary新47calls
显示两SourceMove成功且后继Finalize/Building/action6成功，仅关闭旧NoBulk早门
SourceMoveP2；strict21events通过，普通原67events/464.384秒/GDB1/QEMU0 FAIL保留。
新ORDINARY-BUILDING-CANCEL-01/P2：同key1/AS Building及action6后，三次合法held
Cancel均OperationDenied7，最终entered stop；首个内部拒绝指令尚未捕获。无
PhysicalClosed/非空SourceClose/ACK/LAcleanup，不认不同raw Source的底层同一性，
完整mapped取消/loader/3a/M1仍开放，见c5 progress。

M完整十caller Host另由原exec-aaca8473…RC0/772484ms通过：十原方法/期望保持，
687eb5与366/5/4稳定、真实generation20输入及NoBulk helper已核，父20文件。
实际测试ELF只有中途→终态pin，不追补原运行前；Source/HS/Host fixture边界保持，
不改变M ordinary Cancel7失败或完整M1开放状态，见c5 progress。

新静态ORDINARY-FINALIZE-CLEANUP-01/P2：正式Native有限cancel probe返回Closing/
Settled，而assembler仅接受Building；已知Reply且Invocation Close后pending=None，
错误分支提前返回，跳过Header/held cleanup/local Source/LA close。不是对完整
loader未实现的重复立项，也不是Cancel7首拒已定位；修法保unknown custody，不把
Closing当成功。本次Guest无Take/Close捕获，不认定实际stop指令，详见c5 progress。

N8843候选的global mixed-root修复保target strict/owned及后续Resident闭包，原
old-call反证与kernel3项通过；Finalize原合法Closing红→新三状态绿，原0..14场景
未放松，原helper执行held/LA清理。无新增owner/数组，实际成本仍待自身资源门。
完整Host1390/1151/449与两RV64 check通过，六份687同8843；借M profile及原缺少
编译器/测试ELF历史pin范围保留。仅Host/静态方向，两P2及N实际取消/3a/M1继续
开放，不继承M Native/Guest或称实际M首拒PC已捕获，详见c5 progress。

N generation21自身原20calls/Native13、四原静态资源门随后通过，6878843与733
输入稳定，预算未放宽；两Kernel53根/三BSS对M保持，局部两个640/1200遍历器
实例替换且同名frame不变。只签自身静态预算，实际Guest/两新P2与完整M1仍另验，
不将数值相同当零运行成本或抹M对L+32历史，详见c5 progress。

N实际strict原PASS21；ordinary原FAIL71/50calls、GDB0/QEMU0，已观察同key Cancel→
PhysicalClosed、两Source Close/ACK/后继终态Query/LAcleanup，父59证据/6878843/
gen21核符。两个产品P2仅有限关闭，新observer因ACK后合法Query141误拒另立
ORDINARY-OBSERVER-TERMINAL-QUERY-01，N原FAIL不改；不跨namespace按raw断言
物理Source同一性或代签full loader/退款/3a/M1，详见c5 progress。

N2 fresh普通门实际原PASS335.619秒/71events50calls/GDB0QEMU0，父41证据核
6878843/78watch/driver ef3b+tests a54与gen21新停止盘；action6/PhysicalClosed/两
MM SourceClose/ACK/terminalQuery/LAcleanup齐，有限关闭Query observer P2。原N FAIL
与旧失败保持，未重复N producer/strict，也不签私有Source/Init/PTE/退款账、
完整loader/3a/M1，详见c5 progress。

N2后primary新代码观测为688项，对N有3改1新增且hash仍变化；只记录后续范围，
不判合回错误，也不将冻结N687的Host/Native/预算/Guest结论套给当前full-loader
代码。新范围另验，完整M1保持开放，见c5 progress。

按冻结N8843/N2实际后继控制流，另有限关闭批准assembler第三bulk窗接纳P2及
Snapshot userVA观察机械缺口：typed key3/8192B后完整phase/Building/action6与48
唯一exact Snapshot/全部清理门实际通过。旧失败及timeout/CSR/PTE未获证保留，
不签wrong-profile真实失败效果、Source私有物理账或full-loader/M1，见c5 progress。

primary688/d2fc完整checked geometry原services451、MM RV64、sort11通过，独立冻结
688文件全符；全部Source先Begin、完整projection/窗口及一次closure+Stack placement
有限静态符合，16含Stack匹配kernel ceiling。原exec-79113f7e…RC0；不继承N Native/
Guest，16边界/真实ZeroedPrivate及新Native成本未验。新增ORDINARY-LAYOUT-CAPACITY-01：
Begin前明确Capacity在actual Finalize被统一误报InvalidRequest，应保原CapacityExceeded；
未将cap本身或未完成loader重复立项。coding已确认正修，暂开放；父原分支报告
ff4c5f0f…，详见c5 progress。后继689 cache/owner WIP独立，不用本片结果代签。

ORDINARY-LAYOUT-CAPACITY-01随后有限关闭：actual bin只加Capacity→CapacityExceeded
两行，父核其余全部字节（含generic/Cancel）等原688，实际MM RV64原exec-9d182745…
RC0及正确toolhome sort11通过；首次1.88环境sort失败保留，无OOM/超窗Guest或新
Native预算结论。Source15/新Output3 focused原门通过，内部Output共用原SealedObjects
容量/cache但不产生Source身份，原代/replay/unknown/ACK/retire机制有限可接受。
新阶段无完整源/ELF历史pair，不追填后690观察；Live/D130、private Init、实际namespace/
MM wire/full loader/M1保持开放，详见c5 progress。

新690/cb190原完整Host formal1394/default1151及两RV64/sort11通过，旧roster/ignore/
should-panic保持，仅formal新增4个Output；双向六冲突实测，合法并存/满额仍缺测试。
新Kernel两侧原资源53门通过，首runner缺rg失败保留；派生comparison却因第二role
循环沿用normal输入，误报SYS65344→65200，新增ORDINARY-RESOURCE-COMPARE-ROLE-01
待新版纠正。实际SYS仍65344（余192）、NORMAL65200，原门不改，不签新whole producer/
MM/HS/Guest；nm方法symbol差不代表Rust类型layout已测，详见c5 progress。

资源comparison-v2经106分侧记录/路径与30pins独立核符，有限关闭ROLE-01；实际SYS/
NORMAL bootstrap仍65344/65200，runtime max241760(+32)、restore0、BSS各30662656。
原rg失败和v1错表保留，不是新MM/HS/Guest门。3b9后继4项Output正控也验合法两类
并存与共享满额/预约rollback；只改testfile且不在Native deps，不称新Native执行。
新增ORDINARY-PREPARE-RETRY-01：page scratch预留失败前已存Some layout，导致后继
合法新ID Finalize由Capacity变InvalidRequest、Query仍Checked。同ID旧Stale及当前
assembler主动Cancel不算回归；待local预留后commit窄修复有限验收，无实际OOM/泄漏
声称，详见c5 progress。

分页prepare重试P2随后有限关闭：4c3f只移local4KiB预留到metadata提交前，原9b409
失败链/同ID旧Stale/当前helper主动Cancel边界保留，未OOM注入。e879原services451及
native_load/corpus13pass/1旧ignore、MM RV64通过，4c3f只重验原ordinary17/MMcheck/
sort11，不冒称最终全suite或独立core unit/doctest。实际9页/2RELRO/6输出窗hash与
whole oracle、invalid未写/unknown原metadata均核符，纯零/gap专夹具仍缺。新page
生产单4KiB缓冲/一次placement/按页二分reloc，无wholeimage分配；Native/MM预算与
actual Seal/PTE/Prepared/Guest仍未验，后继691 kernel owner joint另版，详见c5 progress。

后继691/71527已独立复核自身Host/source pair：formal1397/0/5、default1151/0/4、
Kernel/MM RV64、closure corpus7/native_load6与sort11通过。原lease只留canonical16个
Output ID/scope，cache owner仍保唯一请求；共享namespace的unknown Prepare屏障及
Source NoOwner保留/恢复核符。同lease单调closing拒新Output/Stack，原Close/双HS ACK/
retire后才放行AS终态；Source不按此closing拒绝。三个组合fixture新增覆盖不等于
实际creating dispatch/Guest；旧Stack取消后prepare断言有意改WrongState并保前像。

691自身两Kernel原53门各RC0，原outer b24e090a…/33598ms，710输入前后稳定；
N21 profiles/HS仍显式借用，无新producer/Native13/MM/HS预算或Guest。bootstrap
65344/65200不变，每侧runtime max241792（对cb190+32、对N+64），BSS30670848
（各+8192），原预算未放宽。generation-exit的总深度增加不等于自身frame增长，
restore-prefix栈0不等于完整反汇编字节相等；未发射creating方法成本仍未验。
当前未安装Output的关闭顺序不代签未来Live/D130，实际创建、Init/PTE/wire/Prepared/
Move/Start及完整M1继续开放；未发现新确定P2，原失败保留，详见c5 progress。

D130后继WIP1另冻692/e9e77，10增改+682复用，无删除；只审原槽promotion/typed proof/
unattached回退与原cache Close分段。slot/gen/GPA保持、generic install/DMA/Bulk/scrub
拒Output；close(false)保原Release终态但不ACK，完整ACK先核原request全部CacheClosed。
target/promotion均无调用点，readonly PTE/attached detach/D130计数核平仍未交付；原
先Close再detach的WB接点按WIP记录，不重复立P2。旧creator测试全文prefix保留，只
增未promotion单页proof。实际Source15与proof1原轮通过，但无原全源/tool/ELF历史pair，
不追绑本692；无新资源/Guest通过声明，联合体成本最终另测，详见c5 progress。

WIP2另冻692/6df254（对WIP1七增量/685复用），类型化Released proof接原D130
cursor/count/digest，两侧预检后连续提交RP CacheClosed与原进度，仍无生产attached
caller/PTE取消闭环。新两页promotion仅unattached，后两轮focused5通过不等于typed
D130已执行，且原source/tool/testELF pair未录。新增engineering项REQUEST-HASH-01：
同代每个Output RP槽先重建/hash同一4096B请求再比较op/object，无关Source也受影响；
改为廉价比较和scan局部一次完整digest，无新常驻状态。未证runtime/deadline问题，
不定P2；待最终差分与旧Source/generic回归。原generic D130/Stack复用的新planner须
完整Kernel回归，不以Output focused替代，详见c5 progress。

Oct16 WIP3/e355（692/12增量）已写typed canonical view安装及原cursor取消顺序。
首自身完整formal1399/1/5因旧Origin sizeof约束失败，新增ORIGIN-LAYOUT-01工程项；
未据此推定Native超预算，必须保Boot投影并核新有界布局/实际BSS与原栈门，不能仅删
assert。后继v2是Stack WrongState/WouldBlock断言失败，另留原件；v3六命令全RC0却
源码前后漂移，outer正确RC1，不能签同源完整PASS。HASH-01 cache七scan已局部一次，
promotion已index优先，仅typed install同模式仍open，Source-only eager一次成本保留。
真实Host fixture已执行两页PTE/D130子链，但自动runtime/Guest/全loader仍未验，详见c5 progress。

Oct16最终692/8fff4独立冻结并验自身v4六门：formal1400/default1151、两RV64、原
corpus13+1旧ignore/sort11均RC0。两Kernel各原53门通过，692源/711输入稳定，BSS各
30769152（对691+98304），最深路径243856（+2064），bootstrap65344/65200与原栈
预算不变；2064不是单函数frame增长。HASH-01最终局部lazy一次且Source-only不添
helper hash，Origin明确保默认旧Boot guard/c4新Host<=64与投影控制；两个工程项
有限关闭，原失败/漂移不覆盖。Stack gate后移到纯namespace预检后，旧WouldBlock
expect逐字保持。父核逐role318原记录/40pins及三路最终报告，不签完整normalized同字节、
未来未发射creating成本或实际Guest；全image/Init/wire/Prepared Move/Start与M1仍开放，
详见c5 progress。

整幅image WIP1另冻693/4ae619（7增量/686复用），尚无新layout API实际caller/新fixture。
已立OUTPUT-SET-01工程项：保留布局后仍可同lease新增Output，取消对全outputs要求
retained mapping却遇新slot Vacant，机械prefix撤回提前WrongState。父与独立review
静态同证，待原AS集合边界与真实fixture；不称Guest实发P2或继承8fff4资源，详见c5 progress。

后继693/3bd476以原AS record门固定Output集合、保exact replay和namespace pending，
真实双对象四页及三页到期prefix夹具实际通过，有限关闭OUTPUT-SET-01；尚无实际creating
dispatcher。四新方法实际ok，完整formal1404/default1151等六门、两自有Kernel各原53
通过，693/712 pair稳定。BSS各30769152对8fff4无增，最深静态路径244432/+576，
bootstrap/原栈预算不变；576不是单函数frame。首eae2新VM精确错误码预期失败保留，
修正未改生产walker或旧断言。父核完整旧roster、424 role记录、40comparison pins及
8+68manifest；actual IPC/late VM容量失败退款/PrivateInit/ASMove/Start/自动runtime死亡/
任意跨对象逐页交错与Guest/M1仍开放，新consumer成本不得借本片，详见c5 progress。

PrivateImage WIP1另冻695/a9ae（11增量/684复用），原16个typed backing槽与单页
4KiB intent已落wrapper；真正Gateway/RP materialize/InitAck与私有cleanup/mixed
layout/consumer尚未齐。只记WIP，不据编译缺口定P2，也不签OwnedInitialized或借
3bd资源。新增EMPTY-ASSERT-01保统一槽为空语义；晚第4页真实VM table耗尽及原
prefix零PTE/取消退款fixture已落盘但未见执行回执，详见c5 progress。

WIP1三路与父静态复核完成，未确认新可达P2；不签未齐的Private回执链/清理或695
编译。EMPTY-ASSERT-01后继仅一处恢复统一initial_backings槽None判定，有限源码关闭，
无新helper/执行背书；695 frozen refs与8+12manifest核符。晚页capacity原运行、实际
PrivateInit/混合layout/取消及自身资源/Guest/M1继续开放，详见c5 progress。

Private WIP2另冻696/f8fd（9增量/687复用），typed InitAck后绑定与unpublished页
Closing→双HS终局ACK→原RP退款已补静态。OVERLAP-01工程项保原a9ae不同槽重叠
准入前像，新factory复用原validator拒绝，尚不签公开PTE/Guest或混合layout。原
compile1仅E0308未测试，compile2仅two_output三方法通过，其中晚页真实table耗尽
现有一次实际PASS；无完整历史pair，不追绑f8fd，也不是新Private两方法或完整门。
实际creating/新资源/Private混合安装/Guest与M1继续开放，详见c5 progress。

最终另冻696/f0c2（4增量/692复用f8fd），生产实质仅原chunk常量RV64引用修复，
另含测试fixture修正与新增PTE权限漂移精确拒绝。自身原六门通过：formal1408/0/5、
default1151/0/4、两RV64、corpus与sort；第七whole HiveBase Host因sbi-rt架构编译
RC101保留，独立原HS两模块74/0/0不替代整crate/Guest。两个Private已apply后丢回复
夹具实际执行，内嵌重叠准入精确拒绝/无效果/合法后继，OVERLAP-01有限关闭。
自身715输入稳定，两Kernel各原53资源门通过；BSS每角色30,896,128B（对693+124KiB），
最坏运行图244,784B（+352），Begin自身frame18,512B（+15,360）。SYSTEM/NORMAL
bootstrap65,392/65,232B，原65,536预算余144/304B；原运行图507,904预算余263,120B。
不据nm推字段布局，不把restore零帧通过写成normalized逐字相同。未发射的Private
创建/组合seal及实际MM/HS/Native/Guest预算和M1仍开放，原失败与有限边界见c5 progress。

后继mixed中间片另冻696/d507（1delta/695复用f0c2）、81fc（4/692）、71dc（5/691），
尚不继承f0c2执行/资源。Private Released证明转同gen/identity的closing tombstone，
原ACK尾才退款；seal candidate已纠正只含原seal合同，Entry/SP/TLS仍归Start。
发现新P2 ORDINARY-PRIVATE-D130-STACK-ROUTE-01：runtime把所有Anonymous Detached
都截入Private；原mapped singleton Stack同origin，纯Stack无Private slot使StalePermit，
原Stack Release分支不可达。静态合法路径，非Guest失败声明；已立项交coding修复，
需要实际分支回归。新creator测试仅34B签名调整，无新installed-Private/joint夹具；
首PTE联合门、混合回收接线和后继自身预算仍开放，详见c5 progress。

后继696/d04另冻4delta/692复用71dc，自身Host六门RC0：formal1411/0/5、default
1152/0/4、两RV64、corpus和sort；原Stack同生产Private selector返回None与完整旧
Release/ACK、两个installed-Private真HostVM/RP/D130方法实际通过，STACK-ROUTE-01
有限关闭。HS仍有限transport模型，不签完整Runtime/IPC/混合consumer或Guest。
本轮715 inputs稳定，两角色各原53门通过；BSS30,896,128B对f0c2不增，bootstrap
SYSTEM65,360/NORMAL65,200B（各-32），原预算余176/336B；最坏运行图244,928B
（+144）、原预算余262,976B，Begin自身18,512B不变。新prospective负例首FAIL及
精确状态更正、早期WIP编译失败保留；不改原validator、不借上轮HS74/Native13。
纯seal候选已有自身泛型测试，实际混合首PTE前联合consumer与未来成本仍开放。

统一layout另冻696/727（8delta/688复用d04）、696/e079（6/690）；727未编译WIP，
e079自身六门formal1413/default1152等通过，生产seal必在firstPTE前核全records/views/
RP/VM及原pure seal，零seal wrapper仅test。两新五窗口mixed API方法实际覆盖成功
seal与LA过期prefix abort，未知仍旧独立fixtures，不签mixed unknown/实际wire。
自身两角色53门/715 inputs稳定，BSS30,904,320B（d04+8192），bootstrap65360/65200
余176/336，max244688（-240）余263216，Begin19280（+768）、cancel3120不变。
actual mixedcaller未发射，不借此签未来成本。MM旧15image+Stack尚未加入StartupData，
14image+Startup+Stack上限仍待原consumer落实，未扩16槽。新工程项
ORDINARY-MIXED-PRIVATE-CAPACITY-01追最后Private页VM耗尽后的RP补偿实测；原晚页
Output负例不代签该新分支，无实际FAIL/P2声明。原编译FAIL和精确错误码变化保留。

2026-10-16后继fa87补足Private晚页真实VM容量失败：4页prefix保留，末页slot3
ZeroedPrivate需新L0，原alloc_root占满table池；两次精确ResourceExhausted后同RP
install回Idle，同identity/backing/epoch、0PTE及prefix不变。压力roots留至取消与
原Release/ACK、creator ACK后才释放，池与handles恢复。root自身696/528a pair
稳定、原test源同fa87，实际1/0/0、1418filtered，工程项
ORDINARY-MIXED-PRIVATE-CAPACITY-01有限关闭；非Stack末页专项或实际HS/Guest。
MM后继已将原16槽落实为最多14个合并image窗口+独立StartupData+Stack，原4096
页上限不变；原projection/member/RELRO及一次place保留。root自身696/bc8 pair
稳定，两项focused MM各1/0/0、451filtered，覆盖容量与完整布局元数据。实际bin
仍未消费新metadata/统一创建入口；完整wire、Move/StartReady和新caller自身原
资源门继续开放，不沿用e079资源结果签新成本。详细回执与边界见c5 progress。

后继825a共享单页intent/单HS Provision仍在制，静态核仍共用原4096B body、原
custody/RP及Close，无第二buffer/写cursor；unknown保首次内容，消费Write/精确
retire后才清。新增测试原FakeHS fail-before-apply不代签已apply丢回复；执行后
复核失败及新caller成本另待自身回执，本片不签编译/执行或Guest。

后继d035自身Host前8门通过：formal1416/default1152、两RV64、corpus13+1ignore、
MM452及Startup shared6/Packaging5；新Prepare/Commit/Materialize postgate拒绝后
同请求重放和原Close实际通过，Write仍before-apply。首新fixture步骤错误FAIL及
v2 sort11的1FAIL/2ERROR保留，v2 outer仍RC1。重审不放宽排序类型/递归/计数，root
独立sort11通过并另保67项工具/源码pairs；产品696不含sort scripts，不能替代。
自身d035/715资源v2两角色各原53通过，BSS30904320、bootstrap65360/65200、max
244688、Begin19280/cancel3120对e079均不变，原余量176/336及263216保持。未发射
actual MM/creating/AS Move/Start/Guest成本不代签；无新增确定P2，详见c5 progress。


### 2026-10-17 rootless D90 Host 执行证据接续

独立核验原766ff730上新增的8项rootless组合执行测试：同一真实AS-owned owner、
EndpointArena与WaitCore覆盖失败零效果、SourceReserved缺覆盖、provider Closing/
WaitEvent、漂移拒绝和原D130/IPC receipt/published finalizer回收。完整formal-m1为
1532pass/0fail/5原ignored/0filtered；600公开输入精等冻结，仅测试文件变化，原16项
transfer测试保留，统一diff可独立逆向恢复原源码。v1/v2/v3失败仍保留，未放宽产品门。
本轮有限接纳Host测试，不关闭实际动态调度/current/终端栈、MM死亡后的inactive动态
freeze、Native资源、13根机器产物或Guest。登录/shell、`/app`/`/deps`与完整F1/F2/M1
仍待原联合主线交付；精确收据和边界见[C5独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-17-rootless-d90-组合执行测试独立复核)。


### 2026-10-17 Runtime 物理 owner 的有限接续

独立复核handoff第1项：原MC保留lease+Life Live证明联结captured control/MM身份，
Active完整fact及Revoking历史fact合同保持，fresh MC操作仍ProviderDead。Permit Close、
LA撤销/MM D90不抹除存活child物理身份，child自身终止/lease退休后拒绝。无新owner表、
generation字段或identity编码；四文件diff可精确逆向恢复a227基线，其他596公开输入不变。

审查指出仅破坏expected不能隔离新增lineage比较，已补两种真实激活异control的负控：
self/expected一致、Life证明成功、仅captured身份不同，在Active/Revoking均拒绝并还原
原journal。原24项测试保留并新增1项；最终同600输入formal1533/default1166、0fail/
0filtered、原ignored5/4，固定nightly生产RV64 lib check RC0。失败历史保留。

只接纳MC+Life机制执行及Runtime wrapper编译；wrapper尚无caller，World无真实ledger
组合，不能视为已接通动态调度、current/return、终端栈或MM死亡后的inactive动态freeze。
下一片沿handoff第2/3项补generation健康/PM barrier/prospective loss、publication及VM
联合证明，再验实际Native成本与Guest。登录/shell、`/app`/`/deps`及完整F1/F2/M1仍
开放。精确证据与边界见[C5独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-17-runtime-物理-owner-与-lineage-联结独立复核)。


### 2026-10-17 动态 System Runtime 的有限接线复核

从a1df接续的handoff第2–5项已有限接纳：scheduler/current/return共用真实subject与原
generation/PM barrier，Dynamic显式路由与rootless D90复用原terminal scratch。PM不可用
依赖位不等于真实死亡，Active仍须原MMReady/Committed/Live/MC Active，Unhealthy只供
终止；原BootRoot角色检查、typed应用Ready和User边界保持。8源80hunk独立逆向精等
原base，600公开输入同源、592未改；原测试保留，新增6项，旧RootReady结构断言仅随
新Dynamic route将stop3→4，未删原角色/leaf。

独立审查发现新增Host夹具在自引用初始化后移动/重借用Box，已修为init前into_raw、仅
raw投影及末尾按init标记回收，成功路径保原resident/boot析构；原v14 PASS及v15错误
无Drop断言4FAIL保留。最终formal1539/default1166、0fail/0filtered、原ignored5/4，C4/
RV64检查与release lib代码生成均通过。4项真实Runtime机制覆盖Permit Close/LA撤销、
System generic current、Yield/Wait VM预检、idle真wake、Dynamic终端successor/idle及
真正MM D90后的Revoking身份。Roots中段只签Life exact tuple，FakeHS/policy/issuer/
transport及direct owned commit均是有限输入，不签完整PM/MM trap或生产PM typed Permit。

实际PM D90测试仍保留Live child：user scheduler被ProcessExiting阻断，physical identity
仍成立；因此下一项必须是handoff6的inactive动态freeze，再接7的原动态reclaim候选。
lib实测单函数frame/类型和原global scratch直接写入不代签最终linked机器53门、硬件或
Guest；第8项完整Native producer与SYSTEM/NORMAL资源仍开放。登录/shell、`/app`/
`/deps`、typed应用Ready和完整F1/F2/M1均未关闭。详见[C5独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-17-动态-system-调度与终端接线独立复核)。


### 2026-10-17 PM D90 后 inactive 动态冻结的有限复核

从efc0接续handoff第6项。实际PM D90后，inactive kernel从原Life Live槽完整验证并
联结原Root或非Root System AS-owned/MC身份，逐项复用原rootless D90冻结。不存在
第二owner表/global scratch，也不恢复用户。unavailable PM位不替代真正死亡，MM
kernel selector等待Live child冻结；原未terminal+ACK的lease仍以preflight_retire
WouldBlock阻止MM retirement，未把ExitPending等同完整资源回收。

六源12hunk独立逆向精确恢复efc0，600最终公开输入同源、594未改，新增3测试且旧
roster/ignored不变。真实Ready/Waiting、MM Revoking、PM仍Live/Running拒绝、实际
wake令旧冻结计划失效而fresh prepare成功，以及原MC retirement barrier均已执行。
最终formal1542/default1168、0fail/0filtered、原ignored5/4，C4/RV64检查及release lib
实际代码生成通过。五门实际工件/日志/request链已核，失败历史保留。

emitted发现future3728B临时后沿原into修正，最终inactive frame24496B、caller32B，
实际仅两196B copy；局部frame/type不代表完整linked栈/BSS/53门。Host未执行CSR、
汇编idle栈重置或Guest，有限三根夹具与原PM typed Permit/Root trap边界仍在。

第6项机制有限接纳，下一项为原动态IPC/Device候选和物理回收尾；第8项完整Native20
producer与SYSTEM/NORMAL资源/Guest、typed应用Ready、登录/shell、`/app`/`/deps`和
完整F1/F2/M1保持开放。详见[C5独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-17-pm-d90-后-inactive-动态冻结独立复核)。


### 2026-10-17 动态 IPC 与 Device 回收候选有限复核

独立复核handoff第7项候选接入。原Life bound exit全表验证与Runtime actual Root身份
双向联结，非Root System沿AS-owned/MC/MM退出事实，保原Root eligibility与D90门；
IPC/Device/dynamic AS共享原验证，不建新owner表、游标或scratch。BootRoot早过滤、
context/AS缺失仍requiresAS被漏过、新StartFailed漏同Process关联均已修正并补隔离反例。

另确认原动态尾无条件kernel completion ACK违反D130-K：普通PM须先写有界DeathJournal
再exact ACK，不能借BootRoot ledger例外。现删除提前ACK并保PendingAck/allocator背压；
ORDINARY-DYNAMIC-COMPLETION-ACK-01独立追真实PM completion交付/日志/typed ACK，
仍保持开放。World手工ACK只签原机械机制，不代表PM已接受死亡事实。

7源23hunk逆向精等db7b，600最终公开输入同源、593未变；新增6测试，原roster/
ignored保留。formal1548/default1170均0fail/0filtered、原ignored5/4，C4/RV64 check
及release lib代码生成通过，实际工件/日志/request链及2593项stack records已独立核。
同Runtime实际IPC/受控Device typed receipt推进D130；另同World原五页Release/ACK到
PublishedD90 closure/MC退役/PendingAck是另一namespace，不能拼接签完整生产资源释放。

本片有限接纳，完整第7项的同Runtime物理尾/真实HS成功与PM交付仍待交付；第8完整
Native20 13根producer、SYSTEM/NORMAL53门、硬件/Guest、typed应用Ready、登录/
shell、`/app`/`/deps`和F1/F2/M1继续开放。局部lib frame/type不代签完整机器预算。
精确证据与范围见[C5独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-17-动态进程回收与-completion-ack-独立复核)。


### 2026-10-17 第7项同 Runtime 物理尾的有限接续

同一原FormalRuntimeStorage/AS-owned lease/五页及两套原Host HS adapters已独立复核。
两个既有Runtime测试扩展为IPC sticky、IPC pending Invocation、Device三个场景：
原typed receipt→真实D130→五页Output/Private Release/ACK→实际dynamic driver提交
PublishedD90 finalizer/closure/MC lease退役。一次真实ACK成功回复丢失后，原request/
exit/cursor保持并exact重试；callback只捕获raw target及原owned状态，不把builder字段
mut引用跨越D90。原raw allocation guard和inactive gate合同保持，无新生产owner表。

物理关闭后仍保持CompletionPendingAck、completion_acknowledged=false，实际allocator
跳过原槽，原completion exact replay可读；本片没有手工ACK或代替PM写DeathJournal。
只关闭同Runtime原typed owner机制的证据缺口；ORDINARY-AS-MOVE-PUBLISH-01父项与
ORDINARY-DYNAMIC-COMPLETION-ACK-01保持开放，普通进程不得套BootRoot ACK例外。

600公开源/2变598同、两文件patch精确可逆；原roster/ignored不变，原两测试body扩展
如实记录。五request同最终输入，实际formal1548/default1170均0fail/0filtered、原5/4
ignored，C4/RV64 check与release ASM/LLVM均通过。actual ASM与前片逐字节相同，LLVM仅
6条metadata不同，重核2593 stack records/13 exact symbols和5类布局，不代签完整预算。

有限Host两套HS transport仍绕过Boot固定生产发送；受控Device receipt不证明硬件Stop。
真实PM completion读取/有界DeathJournal/typed ACK、完整生产transport、Native20完整
13根producer、SYSTEM/NORMAL53门/硬件/Guest、第8项、User/typed Ready、登录/shell、
/app与/deps、F1/F2/M1继续开放。精确证据见[C5独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-17-同-runtime-物理释放尾独立复核)。


### 2026-10-18 PM 空 Receive 的回收前进条件

独立审查确认：PM空Receive后的Yield可在无其他Ready时恢复自身，资源pipeline实际只有
resumable idle/terminal idle两个生产caller，不能据此证明健康PM下资源回收会前进。
当前最小修复让PM保存原Endpoint sequence，fresh deadline原WaitOne；formal健康PM
One/Endpoint复用原exact provider/grant/source/health/MM/handoff/VM/scheduler联合叶。
原machine grant已有WaitReceive，不增Native ABI/权利/容量/owner表或回收游标；
原StartPermit unknown custody和bootstrap waits保持。

真实IPC两个交错：空Receive后Wait前入队得Immediate、Waiting后入队得exact wake，
最后same call Receive/Reply/Close通过；PM mock-trap server涵盖两profile/状态矩阵与
sequence-only序号保存，route validator正负控通过。这是分层Host证据，没有同一实际
PM-current Runtime的Wait→VM→idle物理回收全链，不代签硬件/Guest。

600公开输入4变596同、22368B patch可逆，Kernel新增两测试；PM旧emptyReceive测试
按新行为重命名扩展，其他同名body/ignored未变。九门最终同源：formal1550/default1171、
0fail/0filtered、原ignored5/4，PM C3/C4/M1为18/18/11，C4/RVcheck与Kernel/PM实际
代码生成通过。Kernel实际17 exact symbols/2593 stack records及五类布局、PM actual ELF
和binary-crate六个frame已核；局部帧/sections不代完整Native或SYSTEM/NORMAL53门预算。
7b formal_runtime旧库存98漏should_panic test，现纠正为99，不改实际harness历史。

有限接纳空Receive生产调用/路由窄修；新ORDINARY-LIVE-PM-RECLAIM-PROGRESS-01仍
追其他Ready负载下主动bounded progress/真实Exit观察。ORDINARY-DYNAMIC-COMPLETION-ACK-01
继续追PM exact target权限、read/有界DeathJournal/ACK与背压；两项及M1父项保持[ ]。
完整生产Boot/Device transport、Native13根producer、机器/Guest、User/typed Ready、
登录/shell、/app与/deps、F1/F2/M1均未完成。精确证据见[C5独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-pm-空-receive-与-endpoint-wait-独立复核)。


### 2026-10-18 PM 目标协调能力的有限交付

本片按C5 handoff第7项，有限接纳Native21原Permit派生exact目标Process的CoordinateReclaim-only观察、原槽cached replay及typed Close。依据[D130-K](../../../../docs/decisions/D130-address-space-reclaim.md)和[Native21](../../../../docs/interfaces/kernel-abi/native-abi-v21.0.md)，真实PM身份/current/workspace与原owned Permit/AS/MC共同授权；不是PID、所有Root的Self权或新的owner表。原Self mask3不变，通用复制/收窄/转移拒绝，Close不保活、不release目标lifetime、不ACK。

独立核core表满零效果、foreign workspace/uncached terminal拒绝、关闭后不补发，以及World原typed Permit Move后Acquire，跨真实Published或StartFailed五页Release/ACK、对应closure、MC退休和同Process槽复用的exact replay。World provider仍是MM actor；未执行真实PM-current/Unhealthy同Runtime行为、新cap与nonempty Device联合、ecall丢回复或PM Unknown状态机。既有same-Runtime IPC/Device物理尾证据仍按原有限范围保留，不与本片拼成生产全链。

原600输入补公开wire及受影响Native fixtures/catalog后为692；final-v5 99变化含3个旧adapter记录删除、593未变，patch233843B/SHA256 `cd0d969bfd1d8f413f22d413bcbf43e3fdf025bfc9254dd6e43326b0f7264808`，40text与59binary双向恢复原base。Native21遗漏的golden/descriptor、旧corpus与catalog helper错误均保留失败并沿原producer修正；83产物和17对等source/content记录已独立核。最终18命令17RC0，单C4原cfg编译失败单列；141个保留工件/日志/request join同692源。原roster/ignored保留、无filtered，不称全部门通过或Guest完成。

新增开放工程债`ORDINARY-SYSTEM-SERVICES-C4-TEST-CFG-01`：模块需c4+package-verification、include tests只需c4，原单C4组合六处E0433。正式双feature456PASS不能覆盖它，本片不混修。

实际emitted20符号/7类布局已独立核：Acquire224B、typed Close112B、PM caller1776B（原1728）；PermitSlot增加24B。aggregate storage对齐数相同不是linked BSS/整机成本结论，完整SYSTEM/NORMAL53门及Guest另验。详见[C5逐项复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-pm-target-capability-与-native21-独立复核)和[局部成本](../../c5-native-application-launch/evidence/20261014-ordinary-phase-capacity-review.md#2026-10-18-pm-target-capability-的布局与局部-emitted-成本)。

`ORDINARY-DYNAMIC-COMPLETION-ACK-01`与`ORDINARY-LIVE-PM-RECLAIM-PROGRESS-01`继续开放：PM server尚未消费新cap，没有实际完整CompletionRecord→有界DeathJournal→exact ACK或健康代主动progress；uncached失败目标的交付仍需后继。生产Boot/Device transport、完整第7/8、F1/F2/M1以及启动后登录、shell、普通应用和/app /deps不由本片证明。


### 2026-10-18 单 C4 测试配置窄修复核

独立核对689公开输入与唯一cfg hunk，完整default332/single-C4 433/dual456通过且无过滤；原default/dual测试名单保持，原失败记录保留。仅关闭ORDINARY-SYSTEM-SERVICES-C4-TEST-CFG-01；第7/8项、PM completion/DeathJournal/exact ACK/主动ProgressReclaim及M1继续开放。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-单-c4-测试配置独立复核)。


### 2026-10-18 完整 completion 观察格式复核

有限接受ORDINARY-COMPLETION-OBSERVATION-01：1280B无损历史格式与Kernel单向encoder经独立offset/真实closure投影及同源Shared444/689、Kernel1174/1555、RV64检查；原Kernel roster/ignored保留。Device receipt为有限字段投影，Native21无正式读取接口。真实PM Discover/长期custody、主动目标回收、完整DeathJournal→exact ACK、Assembler持久消费及生产transport、第7/8、M1仍开放。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-完整-completion-观察格式独立复核)。


### 2026-10-18 当前 Native21 输入前置 WIP 复核

有限接纳单文件测试签名材料的实现范围，M1-TEST-BOOT-SIGNER-REFRESH-01仍待联合验收：710输入仅机器公开key/id及说明变化，原20calls与17actual及旧Boot拒绝经独立核对，packaging完整lib203/23原ignored、原名单保持。v2最终因原sort source fingerprint门RC1，只有PM Stack/SP通过，MM在栈预算验证前拒绝、另外11根未执行，无completed且source-caller未跑。另立M1-NATIVE-SORT-CLOSURE-REAUDIT-01核5个漂移源码与新增completion闭包，保原全部限额和拒绝条件；不以签名成功改写整机FAIL。

第7项后续仍须actual PM-current、真实Prepared Permit移交、目标IPC/Device/物理释放、有界DeathJournal→exact ACK及Assembler持久消费联合验证。当前输入parent、第7/8、生产transport、Guest及M1均开放。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-当前-native21-测试签名材料与原-sort-gate-独立复核)。


### 2026-10-18 当前输入两个前置联合验收

有限关闭M1-NATIVE-SORT-CLOSURE-REAUDIT-01及M1-TEST-BOOT-SIGNER-REFRESH-01：五旧pin前像与新增completion闭包逐项审计，712输入仅两py变化，原sort/递归/拒绝门与预算保持、完整12 unittest通过。fresh原producer20calls/13根SP成功并生成自身completed；17actual与21原receipt绑定。显式当前输入的完整source-caller-host为1565pass/5原ignored/0filtered，原formal1560名单/结果保留、10既有caller通过；原同710输入packaging203/23与旧Boot拒绝补齐签名联合验收。原v1/v2失败和40817d3d WIP历史不改写。

本次caller仍是原Noop publication，13SP仍是静态证明。第7项后继另立ORDINARY-PM-CURRENT-FOUNDATION-01验证真实SYSTEM9/current tuple、Prepared Permit与Assembler→PM typed Move/Receive；健康PM目标主动回收、完整DeathJournal先写→exact ACK、Assembler持久消费、生产Device transport与物理设备事实、完整53资源/Guest、第7/8及M1保持开放。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-原-sort-闭包与当前输入联合验收独立复核)。

### 2026-10-18 PM endpoint 退休 journal 有限关闭

ORDINARY-PM-ENDPOINT-RETIRED-JOURNAL-01为真实正常MM Ready后fresh PM Move和retained cleanup误读已退休Boot journal。独立五源修复保原退休权威；fresh沿当前canonical provider/route，历史沿原Invocation不可变来源与typed外层门。原SYSTEM9 typed Move/Cancel/deadline/受控Endpoint death及Endpoint释放复用后的历史关闭已实际回归，负控保持九表/Wait零效果；没有把Endpoint death当PM D90或Noop caller当actual-current。

final-v2同源default1174/4ignored、formal1555/5ignored、whole1567/5ignored均0过滤，旧完整roster保留、仅2新增；fresh原20calls/13SP和两侧53原门通过。joint提取引入的+16000B局部栈回退已消除，残余+16B及原失败历史明示。v7清理后68份host依赖只能核原before/after记录，公开actual复读117项、opaque3只metadata，不冒称全输入实际复读。

仅关闭这项IPC生命周期阻断。Foundation actual PM current、Discover/长期target custody、健康代单目标主动回收、D130-K full DeathJournal→exact ACK、Assembler持久consume、生产Device/物理transport、完整第7/8、Guest与M1仍开放。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-pm-endpoint-退休-journal-独立复核)。

### 2026-10-18 真实 PM-current 前置有限关闭

ORDINARY-PM-CURRENT-FOUNDATION-01在bcd后独立四源联验：真实SYSTEM9/stable Formal publication、原Prepared Wait/Permit、canonical Assembler→PM typed core Move/Receive及原resume/VM/publication的实际PM current成立。原Acquire/Close leaf只以Host observer替rdtime，原校验和顺序不变；满表无witness、满表缓存重放、Close后原槽复用且有容量仍不重铸均实际执行。上游attempt9走原Presented/Bind/Freeze，Boot journal退休None与live PM表均作真实前提，历史失败不改写。

713冻结4改709同、patch可逆；default1174/4ignored、formal1555/5ignored、freshv8 whole1568/5ignored均0过滤，旧全roster保留、仅1新case，原20calls/13SP及两侧53门通过。185公开input与139输出在清理前完整独立核对，3opaque仅metadata；codegen所列25方法/7布局与bcd相同，非ASM字节相同或Guest证明。

本片只补实际current授权前提。PM server长期custody、Discover的物理槽/Root双向join/完整workspace、健康代单目标主动回收、D130-K完整DeathJournal→exact ACK、Assembler持久消费、Device与物理transport、完整第7/8和M1仍开放。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-真实-pm-current-授权联合前置独立复核)。

### 2026-10-18 Discover Core 有限关闭

ORDINARY-PM-DISCOVER-CORE-01在b169后独立四源完成逐原物理槽Term/unACK Completion投影及本地canonical非borrow Coord缓存/申请：Root保持可见，bare StartFailed/ACK旧tombstone排除，max-generation Retired可发现；完整Term与workspace generation在缓存前复验，合法普通observer可共存，满表缓存重放和Close→Discover不刷新旧Permit witness均执行。World原D90/D130/finalizer生成真实completion，正向未手填；该Host seam不能代签实际PM/五页physical transport。

713源4改709同、patch精确可逆；完整default1182/4原ignored、formal1563/5原ignored均0过滤，全部旧名单/属性/三should-panic保留，仅各增八PASS；单C4 Host/RV64与actual release代码生成通过。原两个reachable caller局部各减32B，其余23指标/7布局保持，新三方法无caller未发射，不能记零成本。当前双Kernel沿原v8公开inputs重编，原两侧53静态门全部名/值同Foundation，30checker与resolved工具/actualELF已核；不声称fresh producer、Source/SP、Guest或M1。Rootdoc误填资源receipt pin已在独立复核退回修正后重冻。

仅关闭有限Core。actual Runtime sealed/current PM、Root membership↔subject/full workspace及阶段owner同gate授权、Native22真实operation/caller、长期target custody/Unknown重试、健康PM主动bounded progress、D130-K完整DeathJournal先接收→exact ACK、Assembler持久consume、生产Device/Boot transport、完整第7/8和M1仍开放。终态completion的AS/MC可能已合法退役，后继必须沿原closure/tombstone识别，不重建owner表。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-discover-core-独立有限复核)。

### 2026-10-18 Discover Runtime 授权联合有限关闭

ORDINARY-PM-DISCOVER-RUNTIME-01在522f7993后独立三源完成实际Active健康PM/current五元组、sealed coordinator、Root membership↔subject、完整workspace及阶段物理身份的同gate联合。Term用retained AS-owned lease；unACK Completion用原kernel closure/tombstone，允许AS/ordinary MC payload合法退役后首次Discover。权限在缓存/容量前，outer拒绝不授权next，只有inner满表known-noeffect保next；不建新owner/phase表或复制整个Completion。

真实同Runtime child D90回健康PM，原Wait park/inactive driver、五页typed Release/ACK及一次lost-reply exact重试、PublishedD90 finalizer/MC retirement后恢复实际PM，首次未缓存completion可发现；fixture exact ACK后排除，不代签PM DeathJournal/typed ACK。真实RNG非Foundation死亡仍Active/Root skip，Audit Foundation死亡后valid cursor和MAX返回原health错误；v4误选RNG的完整失败保留，未改生产健康策略。v2历史AS断言失败、v5旧header修改边界也明示。

713源3改710同/patch精确可逆；whole-v5 1578PASS/5原ignored/0filter，完整1583事件精等已通过Foundation1573+Core8+Runtime2，旧名单/结果/ignored原因/三should-panic保持。实际binary71160480B/b7aeb8c0aff1d9022f553a6eda46ecee5e5b0c7bbfe738ba8605882f2802bccc与Cargo artifact精等，fresh=true为完整缓存产物重执行；default/formal完整1186/1568等Core，C4亦缓存复用。713源/21公开retained inputs实际核对，opaque未读/hash。release RV64实际重发射，全部2598旧函数及frames/calls精等Core，仅17 panic源码位置line+59；新四方法未发射、成本未测，本片没有current linked53/fresh producer/SP/Guest结论。

仅关闭有限Runtime前置，Native22真实operation/SDK/caller、PM长期custody/Unknown exact协议/健康代主动bounded progress、完整有界DeathJournal先接收→typed exact ACK、Assembler持久consume、生产Device/Boot transport、第7/8及M1继续开放。新增独立开放M1-ROOT-HEALTH-DOCS-01统一旧required-root宽泛健康描述与D139 Foundation/WorkspaceSeed合同，不混入当前生产策略或架构正文修订。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-discover-runtime-授权联合独立有限复核)。

### 2026-10-18 M1 Root 健康文档债务有限关闭

M1-ROOT-HEALTH-DOCS-01在24a93f0后独立以两正文17hunk统一D139既定Foundation PM/MM/Audit、WorkspaceSeed及普通服务的健康归因；StartFailed/Close/death/terminal Ready与generic D90 router均不再泛称所有root失败使整代Unhealthy。每Root exact终态幂等与整代首因分开，already-Unhealthy单调；M1一个Assembler，无BootRoleLease热接管。v1 router漏句已独立退回后修正，历史保留。

713公开输入及两权威精等原pin，原PM §2.15.5完整journal先收→typed ACK/持久确认回收/满日志背压健康升级逐字不变；不改生产代码或策略。Root4、反向恢复、42links与strict2实际证据已核，diff为实施方记录；没有新增运行门、profile迁移或机器验收。只关闭文档债务；真实PM Acquire/custody/Unknown协议、主动progress/full journal→exact ACK、Assembler持久consume、生产Device/Boot transport、第7/8与M1仍开放。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-m1-root-健康文档债务独立关闭)。

### 2026-10-18 PM target custody consumer 有限关闭

ORDINARY-PM-TARGET-CUSTODY-01在32f53f37后只改PM原single Pending/serve及测试：Wait后先Acquire既有Native21目标，SDK规范raw/epoch保存到Receive外32项cache后才Commit；跨Permit Close/Reply/下一请求保留。Unknown先exact原call/phase/pair重试，canonical attempt no-effect不抹旧unknown，cache/Receive满表背压。仅此前Terminal加两种canonical nofresh拒绝可转typed失败；无cap Started保持unresolved。无新ABI/SDK/Kernel权限、owner表或容量，尚无target Close/槽回收。

713源1改712同、最终map/patch等v3且精确逆向恢复；v3只修旧M1 mock11行，生产同v2。五组完整PM Host22/22/22/15/15，原30name/属性保留、13body改与四新common mock范围明确，原v1编译/v2 M1失败完整保留。fresh v9原20calls/13SP通过，17actual/185public proof inputs/139outputs逐份核；各fresh旗标、三个system Cargo覆写后保留副本绑定、producer711与audit713的两sort.py差异均如实记载。

actual两个PM ELF64192B，serve frame+624而完整graph depth仍11728≤65264，未测Option布局；两当前Kernel原53全名/值同Core，bootstrap65456/65296、runtime最大248400、restore0、.bss30904320。当前新v9Manifest/Source/seq1 whole1578PASS/5原ignored/0filter，actual新binary71160480B/d8d63b6172b8a1a71742026c557e82deffab08cb54ff53f3484bdad1fc85e5a4/fresh=false，完整1583Counter等Runtime-v5含ignored原因/should-panic。有限PM mock与Kernel内部链分别验证，不能拼成实际Native PM trap-return或Guest。

对抗审查未确认Active内外部abort已Receive/PM-owned Prepared的生产入口，不为假设扩大当前状态机。原Foundation loss后Acquire ProcessExiting、Wait Active-only和未提交Commit非Active拒绝，仍持Pending的PM如何有界整代收口未证明，已明确留开放AS-MOVE-PUBLISH/2.1y.3及handoff6/8；健康代主动progress与历史cutover2.4 PM-loss证据不能代签。只有限关闭custody；Native22真实Discover operation/SDK/caller、active bounded progress/full DeathJournal先收→typed exact ACK、Assembler持久consume/target Close、生产Device/Boot transport、完整第7/8/F1/F2/Guest/M1仍开放。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-pm-target-custody-独立有限复核)。

### 2026-10-18 Native22 PM Discover wire 有限关闭

ORDINARY-PM-DISCOVER-WIRE-01在33fb137c后同片交付真实CurrentExecution subop6、SDK无损checked-next/inner-full解码、原PM单槽consumer与Native22 positive重建。actual Active/current PM与sealed授权、完整Root/workspace/阶段owner先于effect/cache，当前普通目标仅System。unknown保exact call/cursor先于容量/Clock，target先存原32 cache才前移；仅新exact Discover canonical ProcessExiting可请求PM exit，不ACK/Close/recycle、不判旧unknown grant absent，不扩大旧Pending终止例外。原独立revision/容量/预算保持，无新owner/control表。

最终713源93改620同/完整patch，17Host完整6209PASS/63原ignored/0filter；current whole-v7 1580PASS/5原ignored/0filter，旧1583完整Counter+2PASS、ignored full reasons/should-panic保留，actual71227296B/28ea46a840531bd3fb6fec4da14f0540755584d6894a6ff0e855dba82ac3d5ea fresh=false，与fresh v13公开输入同源。真实Acquire→Start/child D90→wire发现原raw/epoch、AS/MC退休后首次completion均为有限Host Kernel内链，不与PM mock拼称Native trap-return/Guest。旧失败及v6 compile101保持。

fresh v13原20calls/13SP与两Kernel原53通过；PM64896B、serve+208B、完整depth11728≤65264，未测cache layout/动态峰值。原51 roots不达旧PM capability/新Discover；当前Wire另用最终完整graph/原AWK证明新Discover19552B，actual prefix1008B/总20560B和两类负控保持原496KiB+16KiB预算。v9 sidecar补正51实际root解析；长期enforced coverage债仍[ ]，下一独立change先处理，不声称原53已覆盖这两分支。

只关闭有限发现/custody wire，健康PM bounded active progress/真实ExitOperationId观察、full DeathJournal先收→exact ACK、Assembler持久consume/typed target Close、原Unhealthy+ordinary Pending有界整代收口、生产Device/Boot transport、完整第7/8/F1/F2/Guest/M1仍开放；旧cutover2.4历史PM-loss证据不扩签。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-native22-pm-discover-wire-独立有限复核)。

### 2026-10-18 PM 静态根覆盖债有限关闭

M1-PM-STATIC-ROOT-COVERAGE-01接c0e6ae20独立将旧PM capability和直接Discover纳入原enforced runtime ROOT，新增53total/两alias各exact1守卫。原53项全部保留、新两项后各55门；713产品输入与Rust/ABI/profile/容量不变，原预算/5boundary/递归/fixtures/失败门保持，无checker体系重构或新增重复实体。

在未变v13 actual-linked两Kernel/Boot上重新执行新完整checker：capability98240B/Discover19552B，旧53项逐名逐值保持，移去新2ROOT后原graph逐字同。实际原compiler receipts/dep-info仍有保存副本，旧Cargo已清，无fresh build/producer/Host/Guest的新结论。共同actual prefix1008B仍在原16384域、各runtime仍在507904域。24 actual全图控制4正向/20负控覆盖平衡53的newexact1、oldroot总数与两route深层missing-size/UNKNOWN拒绝。

只关闭静态覆盖债，原缺口未确认产品失败或栈越界。健康代单目标progress/真实ExitOperationId观察、完整DeathJournal先收→exact ACK、Assembler持久consume/typed target Close、Unhealthy+ordinary Pending有界整代尾、生产Device/Boot transport、完整第7/8/F1/F2/Guest/M1继续开放。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-pm-静态根覆盖独立关闭)。

### 2026-10-18 ordinary reclaim observation Core 有限关闭

ORDINARY-PM-RECLAIM-OBSERVATION-CORE-01 接bf5c5f46仅补原Lifecycle真实阶段/ExitOperationId短借用，exact canonical nonborrow Coord raw/local generation/System同workspace，ACK历史completion先于新occupant。无新owner/phase/cursor、整份Completion拷贝或ABI22/容量/ACK/Close/回收阶段变化。actual current/sealed PM/Root双向/各阶段MC-AS物理join明确留Runtime，不能把Core当permit或从epoch/PID猜exit。

原World14保持+7新对抗执行，完整default1190/4原ignored、formal1571/5、SourceCaller1587/5/0filtered，保全旧结果/reason/multiplicity/3should-panic。当前SourceCaller506.979s/实际Mach-O arm64，22公开fresh producer inputs与713/711/opaque stat稳定，opaque仅原compiled Rust parser消费。全新原producer20calls/Native13与当前双Kernel55静态门通过，预算/roots/boundary/失败门未放宽。共享bound_completion实际发射/Discover可达节点81→82，closure19552与prefix1008保持；Kernel文件+296/+304、Boot text+48，不把整体叫零成本或图字节同。新reader无保存inventory生产符号，成本未测。

只关闭原事实读取Core前置。World MM/BootRoot+Host scrub seam与旧SourceCaller当前PM路径不能拼成新Runtime reader/主动progress/Guest。后继阶段physical join、active bulk VM合同/wakes/bounded step/Unknown原lease/sequence、完整journal→exact ACK/持久consume/typedClose、Unhealthy+ordinary Pending整代尾、生产transport/Device、第7/8/F1/F2/Guest/M1继续开放。见[实施证据](../../c5-native-application-launch/evidence/20261018-ordinary-pm-reclaim-observation-core.md)。

### 2026-10-18 ordinary reclaim observation Runtime 有限关闭

ORDINARY-PM-RECLAIM-OBSERVATION-RUNTIME-01 接df74bf83，仅三源补actual Active/current/sealed PM、canonical Coord target、Root membership↔普通System/完整workspace和原MC-AS阶段physical join；原permit派生、exactProcess/独立epoch/seal，Live/Term不依赖关闭的permit、Completion历史不重建退休资源。三小字段同gate短投影，无owner/phase/cursor/wire/SDK/server/active step/ABI22/profile/容量变化，不从epoch/PID猜exit。bareStartFailed只是原typedFailurePending同gate中间态，生产立刻转Term。

最终candidate5完整default1190/4原ignored、formal1571/5、sourcecaller1590/5/0filtered，仅sourcecaller增加三项，旧name/result/reason/multiplicity/3should-panic保持；实际Mach-O arm64/本次重编译，713/711/22public inputs/opaque stat稳定，仅原compiled Rust parser读opaque。fresh原producer20calls/Native13与当前双Kernel55完整静态门通过，预算/roots/fixtures不放宽，旧55值保持；Kernel文件各+48而text/rodata/data bytes+SHA同Core、BSS大小同，Boot text-88/rodata同size异hash。新helper已存inventory不见发射符号，未来成本未测。v3编译E0502/v4child1准备失败/producer-v2旧target拒绝均保留；v5 filtered3/3只是准备，单字段负控不代签双真实owner绕过。

新增Host真实current原Acquire/Start/D90/inactiveD130/backings/Completion/fixtureACK/原LA正常Close和reuse链、typed StartFailed/Term与Root/health负控不代签Native PM trap/Assem完整consume/生产HS或Guest；空IPC无Device。只关闭Runtime联合前置，active bulk current-peer/frozen-target VM/wakes、单target bounded step/原lease Unknown/sequence、full journal先收→exact ACK/持久consume/typed target Close、原LA-Close完整任务/Unhealthy+Pending尾/生产transport/Device、第7/8/F1/F2/Guest/M1继续开放。见[实施证据](../../c5-native-application-launch/evidence/20261018-ordinary-pm-reclaim-observation-runtime.md)。

### 2026-10-18 terminal bulk execution 有限关闭

ORDINARY-TERMINAL-BULK-EXECUTION-01 接ff0561d6，仅原Lifecycle bulk execution/terminal mapping、原formal-runtime联合测试及原child测试helper；短Terminal projection由同gate actual非Copy五元组+原exact Term构造，绑定Process generation/真实exit/epoch/AS，不增持久owner/phase/cursor或整份Term/Completion拷贝。current peer仅Live exact单hart、Frozen仅selected target且active0；第三方current保两参与AS inactive。prepare/revalidate同核原identity/phase/active及原execution引用。普通Current/is_current_space及Published-only terminal/publication不放Frozen，新mode在view lookup前拒旧入口；全局inactive driver/current位不改。原phase-exact views/digest/RP/VM逐页reservation/dual-AS lease/逆序abort/shootdown保留，无新receipt mint或survivor-wake caller。本地effect前仅prepare/revalidate/rollback，不消除外部HS Unknown。仅startup-and-exit D90原局部合同同步为新terminal-only例外，authority5精等，ABI22/profile/容量/checker预算/roots/fixtures不改。

同一次原genuine Runtime current/Publication/VM/Lifecycle+actual FaultDispatch views+双页RP/custody，12组合=2share×owner/provider target×currentpeer/第三方otherLiveinactive/双Frozen；各组合独立新allocation、原Buffer Cancel终态prepare/revalidate/abort/retry/commit，不是IpcAuthority ProviderDead winner/完整Pending消费。负控实际执行Process/exit/epoch/AS/view/digest、supplied与actual frame/stack、active集合/VM pool压力回滚及旧入口零view lookup。provider-target是同实例原nonFoundation Root typedD90，只验generic Life VM，不授普通PM Root权限；原provider BootWired准入guard保持，不代签ServicePager动态provider准入。第三项独立无bulk测试真实六页D90/inactiveD130/backing callback/全部page先闭合再window ACK/CompletionPendingAck，不能拼成同实例完整IPC→D130物理尾。有限Host MMbinding/Invocation publication、HS/SATP/backing seams明确，无真实MM profile请求/FIFO/BorrowScope/wakes consumer/生产transport/Guest。

最终candidate-v5三源变710同/713公共source，producer711及22publicinputs/opaque stat稳定，仅原producer和compiled Rust parser消费opaque。完整default1190P4原ignored、formal1574P5原ignored、SourceCaller1593P5原ignored/0fail/0filtered（Source 539.121090s），旧全Counter/name/result/完整ignored reason/3shouldpanic/多重度保留，仅formal与Source各加三项。actual saved Mach-O与Cargo fresh=false/Compiling绑定。v1有限/v2第二window overlap导致负控前caseFAIL/v3filtered3P只作准备；v4 default testcrate E0433编译FAIL，0binary/0harness，不叫caseFAIL；v5仅收紧6helper C4 test cfg后跑新门。原v4 producer不代签v5。producer-v2 request audit_candidate陈旧字段不参与wrapper build/assert，原request/receipt保留，immutable binding correction核当前candidate/source/21receipts/17compiler saved output及17saved dep-info；candidate_source/patch与actual713/711正确，不称原错误字段正确或为metadata重跑。成本author首版曾仅覆写自己的v5报告再按打印恢复，无逐字备份不称原报告immutable；未写产品/producer receipts或saved ELF/.d，Root实核63public pins全同，以另建v5-v2/incident更正，不沿mutable cache路径冒认system saved输出。

全新原producer-v2 20calls/Native13与当前两Kernel完整55门/原fixtures通过，55 name/value/multiplicity精等已提交Runtime-v5（53runtime ROOT+bootstrap+restore，不叫55runtime roots），runtime max248400、capability98240/Discover19552、bootstrap65456/65296/restore0；原507904+16384预算/5boundary/递归/失败门保持。SYSTEM实际ELF3195192/5a926fdd…比Runtime-v5+5024B，NORMAL3179632/af988fac…+5032B；两Kernel .text各+2096B，rodata/data逐字同、BSS size30904320同（NOBITS无SHA）。Boot总size991248/text size511800保持而text/rodata SHA变化，data逐字同、BSS同；PM64896/8880a05a…逐字同。共同validate_terminal_bulk_execution在两Kernel已实际发射FUNC text804B/frame224B（非closure depth），bulk_terminal_views text294B与permits_frozen text146B也已发射，.stack_sizes各+40B，原完整CALL图14个原runtime ROOT可达共同validator且已由53根覆盖，不增root/预签未来caller；新prepare_for_reclaim/revalidate_reclaim/terminal_projection/target_identity独立名称未见只限inventory、不排除inline/改名，旧路径成本已变化，不能称整片零成本；不外推未来PMcaller/Rust布局/runtime峰值/Guest。

只关闭terminal execution/VM前置。actual PM单target bounded step/原lease Unknown exact retry/真实sequence、survivor-wake caller、caller-owner死亡且provider Live/Pending bulk的独立typed终态责任、full journal先收→exact ACK/Assembler持久consume/typedClose、Unhealthy+Pending尾、生产HS-HiveBase/PLIC/DMA联合执行/Device、原第7/8/F1/F2/Guest/M1继续开放。见[实施证据](../../c5-native-application-launch/evidence/20261018-ordinary-terminal-bulk-execution.md)。

### 2026-10-18 terminal bulk 两处规范同步

ORDINARY-TERMINAL-BULK-CONTRACT-SYNC-01 接4b5b7d，仅修上片规范同步漏项：IPC三入口/第三AS全拒与ASMemory“有且仅有三种”原排他表述限域普通Current/原Quiescent，并链接已有startup D90 terminal-only例外。currentpeer仍Live/exact单hart、selectedFrozen active0，第三方两参与AS inactive；普通Current拒Frozen，原全局inactive driver/IPC provider-death step3、lease/PTE/RP/custody/wake提交序保持。没有新IPC coordinator/survivor-wake caller/SMP或运行失败主张。两段old/new/full before-after/prefix-suffix精确冻结，713公开输入/原authority6/ABI22/profile/容量/checker精等；本片docs-only，无新编译/producer/执行测试或缓存，原4b5b完整门仅既有同源记录，按links/2strict/diff/exact CAS/tree验。仅DocSync关闭，healthy/owner-client/progress-sequence/wakes/Device-HS/fulljournal先收→ACK/持久consume/typedClose/Unhealthy+Pending/第7/8/Guest/M1仍开放。见[同步证据](../../c5-native-application-launch/evidence/20261018-terminal-bulk-contract-sync.md)。

### 2026-10-18 active PM 单目标非 bulk provider IPC 阶段

ORDINARY-ACTIVE-PROVIDER-IPC-STEP-01 接9a2cdd9e，仅3Rust/713中710精保、authority8/ABI22/policy/profile/容量/checker冻结。复用sealed/current PM五元组、canonical Coord target handle、非Root System/workspace/原MC-AS-Term验证，再借原Observation只准ExitPending/Reclaiming+exactexit；全provider残留bulk先UnsupportedOperation（仅源码顺序核验，无actual Published分支执行），不回Quiescent。无bulk才复用原Life leaf一份ProviderDead/request reservation或BorrowScope，再同gate即时WaitCore/Formal Ready；PM current/VMactive不清，原final FIFO/opaque receipt与重试保持。新2methods仅SourceCaller，主method实际未Receive/已Receive两状态；Endpoint/sticky/Live handle/policy及SATP为Host输入，不签生产发布joint/新Native caller。拒绝断言只查Term/table/Pending/wait/IPCclosure/current等选定不变量，非全Runtime快照；FIFO单元素非排序矩阵。完整default1190P4I/formal1574P5I/freshSource1595P5I均0filter，旧名单/理由/3shouldpanic/多重度保持、Source仅+2；新原producer20calls/Native13、双55通过，17compiler→saved/17.d与63public绑定。13Native逐字同，双Kernel指定section字节同、SYSTEM file+8；Boot.text+88/selfmanifest+48如实保留，737physical/732raw与有损demangled字典722区分；新两入口未发射，未来caller成本未测。cost旧4b5标签由独立erratum排除并绑定actual9a2+candidate6，不覆原报告。诊断1命令拒绝/2–4编译FAIL无binary；5/6各1P1F保原raw+binary，5误用非joint Permit Close、6误把lower D130 prepare当Runtime IPC barrier；7filtered2P只准备，完整门另签。D130替代断言只签active旧physical gate WrongState，不能归因IPC receipt或拼active物理全闭环；原inactive receipt test独立保留。仅本非bulk provider阶段关闭，healthy/wire/真sequence/公平、生产Endpoint-sticky note、dynamic bulk admission note、owner-client、Device/HS/PLIC/DMA、active D130/backings/fulljournal先收→ACK/持久consume/typedClose/Unhealthy+Pending/第7/8/Guest/M1全部开放。见[实施证据](../../c5-native-application-launch/evidence/20261018-active-provider-ipc-step.md)。

### 2026-10-18 Native23 active reclaim wire 有限关闭

ORDINARY-PM-ACTIVE-RECLAIM-WIRE-01 以11f827cd为基底完成有限审查。Native23的正式decoder/SDK/formal PM路由与实际PM client同时接线，仍核sealed/current PM、canonical Coord4和非Root System/workspace/原MC-AS-Term。Progress先核exact exit，再核expected sequence；旧expected与Completed只读。计数留在原ExitRecord/SlotTombstone，沿原IPC/Device closure、D130、Output/Private、typed page与finalizer提交点确认，不建第二owner/journal；unknown或sequence不变不能推出底层无效果。只对支持cohort每次确认至多一单位，原idle全局inactive门保持。

同一genuine Source Runtime的新Native route用例实际完成provider Pending Invocation/BorrowScope/FIFO/WaitCore与Ready wake，另一个无Device用例经active D130、原Output/Private Release/ACK、逐页闭合和MC retirement到CompletionPendingAck，保PM current与实际Ready survivor；HS lost response和旧expected replay按原identity保留。真实PM client全量测试与SDK→formal同Runtime测试是分层证据，不拼接为实际Native PM binary与Kernel动态联跑。

13个完整Host profiles及fresh Native23 Source全库均RC0/0filtered，旧名称、状态、多重度、ignored理由和3个should-panic保持；default1193P4I、formal1582P5I、Source1605P5I。原producer-v4完成20calls/21public receipts，17保存objects/17.d和Native13实物匹配。双Kernel各保旧55加一个共用outer dispatcher，总56根；bootstrap SYSTEM64224B/NORMAL64064B，runtime最深248432B。原64KiB bootstrap、507904B runtime和16KiB prefix预算及拒绝fixtures未放宽，outer16B/with_clock672B与双PM调用链实际发射。

本片真实SYSTEM bootstrap曾65584B超过65536B，完整失败谱系保留；只读preflight改借原ExitRecord的两行修复经最终双门复验。实际16组ELF成本核实：双Kernel .text各+15020B/.rodata+42B/.bss+4096B，双PM .text各+3002B/BSS不变，Boot .text-48B。737 physical/725 raw distinct/722 demangled是本次保存Boot实物重算；旧732摘要无法复现，不作为本片依据。raw records、显示名与有损字典不混用，不由缺名推零成本或函数删除。

冻结v2索引453392B/9a15445b53146294170742671835516ed5a48a297f0b0d557c464b5a96466e39的133当前blobs、131旧preimages、713输入、authority6与全部证据匹配；纯内存逆patch重建原tree7735e9948c78679d9962378539b39ce602eb004e，未扩产品范围。Source保存.d的13412B/fd9cebaf3248c02604d97a8ab2ff7a73d36a05258327ce0b26e20cef2cfc266a为最终索引后补绑定，不改原receipt。外部Source/raw/私钥/private handoff未读或hash，原producer/compiled Rust消费与agent stat分开。

只关闭本WIRE有限child。Device现为新wire静态真实责任门，未完成者Unsupported；原typed Device阳性仍是inactive driver+controlled HS grants，没有active Native23 Device阳性或硬件闭环。生产provider/sticky、owner/client、ordinary bulk、full Completion→PM DeathJournal先收→exact ACK→Assembler持久consume→typed Close、日志满Unhealthy和Unhealthy+Pending全代尾、父7/8/Guest/M1及FORMAL-DEFAULT-KERNEL-ABI-PIN-01继续开放。 见[实施与失败谱系](../../c5-native-application-launch/evidence/20261018-ordinary-pm-active-reclaim-wire.md)。

### 2026-10-18 默认 Kernel ABI metadata 有限关闭

FORMAL-DEFAULT-KERNEL-ABI-PIN-01 以dff4b4ab为基底完成独立有限复核。产品仅将verify-formal-abi.sh默认ELF metadata中的literal12换为现有awk读取Shared唯一decimal const、count==1后格式化16位hex并交原expect_absolute_symbol；其余七项metadata和脚本全部其他字节不变，Shared/main.rs/entry.S及预算不变。3文件冻结补丁在内存逆向后重建原tree815bee0344574226200add8fee56baa1770b692d，原2文件前像精等。

原fresh stable默认producer按原riscv64gc/default features/linker/panic参数RC0，保存ELF1493592B/42538a43aafb36c17f2510ff3b7523b0ed83346eb34a61982686bc7d6f5e5b55和.d10385B/ee8e132fa94ea8b059eea48cf3878d48a338d95d9e807fe461514eae6174b0de。reviewer直接解析该ELF64/RISC-V的符号表，八项唯一绝对符号为23/1/0/1/2/24/24/32，与实际nm及原完整八符号检查段一致。正向RC0；同nm仅改revision为22、12或缺失均RC1，Shared声明缺失/重复均RC1，六份wrapper与原段的控制差异逐字核实；ELF未patch，syntax RC0。

冻结索引146118B/16930afc6e77055e10575f8e066978185e63e8088d8115b509c4614df7e5de50绑定713当前输入、authority7、review4前像和51份公开证据，均核验匹配；两项strict与diffcheck既存日志RC0。只关闭本既有checker子项，不代签完整verify脚本、C3/C4资源、默认Kernel运行、Guest/M1；第7项healthy/provider、owner-client、bulk、active Device、full Completion→DeathJournal先收→exact ACK→Assembler持久consume→typed Close及Unhealthy尾仍开放。见[实施证据](../../c5-native-application-launch/evidence/20261018-default-kernel-abi-pin.md)。

### 2026-10-18 PM Completion custody 有限分片登记（实施未开始）

在既有未勾ORDINARY-DYNAMIC-COMPLETION-ACK-01下登记ORDINARY-PM-COMPLETION-CUSTODY-01；父项、Assembler持久consume/typedClose、provider/owner-client/bulk/active Device、Unhealthy整代尾与第7/8/Guest/M1继续开放。本片目标是同一原Coord4 Process入口Native24 full1280 read→PM原32targets row接受完整DeathJournal事实→原exact ACK；记录与cap在未来Assembler持久确认消费前不删除/覆盖/Close，不造kernel death log或第二owner表。

设计v1在实施前被审查发现通用current-user-range只允许480B，原1280方案不可用；v2改fixed typed completion permit复用private bounded proof，不抬generic480/Audit656。Read三word[1280,ObjectRef slot,gen]与完整DTO/exactexit/缓存原lifecycle epoch核等，local RawHandle不作ObjectRef。ACK明确区分Acknowledged与strict-newer bound Completion的HistoryReplaced只读stale分类；后者不证明旧exit或ACK成功，只能被已有完整旧journal、同cap/exit且ACK-pending的client接受，不吞普通StaleHandle。两原生产mint链与samegate当前五元组/local canonical grant/clock/publication证明保持，不另存context副本。

复用原单static输出窗并固定VA/storage address跨unknown，Host copy与decoder看到同一独占窗。32row正文40960B按同一local owner的MaybeUninit body bank原位保留，不by-value整数组拷贝；实际双PM64KiB/SP65264及原页/Native13/双Kernel56门与成本必须通过，不增预算。最后一row接受后即Full/noACK→原PM自身ExitDeclare；profile HTable先满与client满日志/PM退出机制分层，不拼为实际32日志满联跑。PM RAM held custody不是跨PM重启持久恢复，无同代PM热接管。

实施基底34d9a925。本地不可变设计design-v2.md13763B/e4e54efe11e37b88781c8301fe829e5f99bf1a3034f465ccaeba0c2b2f69c357及scope-v1.json155594B/0ff2e2187cdc86a7e7c8b9857480061d740a2a4906b160975d62b534f917538b位于target/evidence/m1-20261018/ordinary-completion-delivery-design-v1/。scope117原前像+3新路径，原D130/Native23/verify/AWK/预算冻结。完整旧Host/Source rosters、真实同Runtime共享client、原producer20call/Native13/dual56、fresh default24八符号段与实际成本是后续验收条件；本登记不签实现或资源通过。

### 2026-10-18 Native24 PM Completion custody 有限完成

仅关闭ORDINARY-PM-COMPLETION-CUSTODY-01。实际原Process Coord4上的full1280 Read→同一个PM32target row先接受完整事实/checked序号→后继turn exact ACK已接线；unknown Read保持原VA/storage及deadline后的独占窗口，最后行Full/noACK，原PM自身ExitDeclare/Unhealthy屏障分层执行。HistoryReplaced只接受actual bound strictly-newer Completion的只读分类，仅原完整旧journal+同cap/exit ACK-pending可消费，绝非ACK/absence/Close成功；记录和cap继续保留。无新grant来源/owner表/kernel journal，无heap/global body bank，原MaybeUninit local bank逐行原位保管。

最终714输入freeze b1a344324092ad7047c3dc5a0bb5e753f75a510fd489e37af6ea2747ce166e4b，117原路径+3新路径严格scope。原13完整Host profiles全RC0/0filtered；packaging两个完整36harness各437P27I采用修正已有离线source配置后的重跑，首次3失败保留。新增PM共享lib335P全通过。完整Source caller1609P/0F/5原I/0filtered，原1610行Counter/ignored理由/3shouldpanic/多重度全保留，新增4项。五PM profiles唯一获准旧名替换保留原32个Completed夹具与64 Observe/Progress，加32Read+31ACK=127call，最后Full不ACK/Close；不是所有旧名不变。旧Pending夹具方案被拒、timeout窗修复与Runtime夹具失败保留。

fresh原producer20calls/21公开stage/17实际compiled objects+.d，712source/714audit同源稳定，request658810f5及其仅描述性metadata correction92f6c08b分别保存。Native13原15执行全通过，双PM实际depth53824<=65264、映射65536不变。原双Kernel54runtime+bootstrap+restore各56门全通过：bootstrap64224/64064，outer109504，runtime最大248432；完整原ROOT/预算/fixtures不动。同批16对公开ELF相对Native23 A4逐section/符号/stack核实，Kernel每侧.text+9288/.rodata+8，PM每侧.text+18298/.rodata+8/.bss+880；新inner实际self1776但不增ROOT。默认Native24 fresh Kernel原准确8符号metadata与全部负控/syntax通过，不宣称完整verify脚本或runtime。public fixtures/goldens/catalog均沿原producer/独立序列化重建，sort仅获准精确pins和新module登记。

完整scope/当前714/117preimages+3new/root staged patch/registration差分、task-spec map、全部原日志/二进制/.d、失败谱系和两OpenSpec strict/diffcheck/链接审计由target/evidence/m1-20261018/ordinary-completion-delivery-design-v1/final-candidate-v1/index.json（564359B/454c3f3802c94ef06c6cc138d644161d7df965e24c9b80d29ef922d9b20fad8d）绑定。成本report882697B/1a73c9891c4810032ea4cd2e218e4766594ad820a2390e67a3b2d3616d4b058c；Source receipt f4d64e1e、roster ec6f4d56。原cost首轮拒绝源于上一独立ABI-pin commit，精确新旧verifier的原82503B linkedblock逐字节相同，保留失败而不改门。

Assembler持久consume/确认→typedClose/行回收、PM跨死亡持久恢复、active Device、provider/sticky publication、owner-client/bulk、完整Unhealthy+Pending尾仍未完成；DYNAMIC父项、第7/8、Guest/M1均保持未勾。PM client与genuine Runtime是分层证据，未动态联跑真实Native PM binary/Kernel，不声称实际profile32日志满。agent未读取/hash外部Source/raw/key/private handoff，Native13三项opaque仅stat；清理只限push后已结束owned cache，保存公开证据和人类备份。

实施细节与精确边界见[Native24 Completion custody](../../c5-native-application-launch/evidence/20261018-ordinary-pm-completion-custody.md)。

### 2026-10-18 Creating Output Prepare屏障：已有同源机制有限完成

只关闭既有ORDINARY-CREATING-OUTPUT-BARRIER-01；旧445c漏settle已在551修正，当前生产每次单步Provision后、传播结果前settle。本片只做同源证据映射/文档归档，无产品/测试/ABI/机器输入/预算变化，无新build、测试、producer或缓存；不把旧漏调用称当前仍缺或Guest失败。

当前714份输入逐项精等原C/final-host-matrix-v1/source-freeze.json（b1a34432），原formal1583P/0F/5原I/0filtered和完整Source1609P/0F/5原I/0filtered均实际完成；原request的基底/时间/命令/环境保持不变，不重标为fresh c316运行。现有四方法各在两原完整stdout恰一个OK，保存原binary/.d/roster与前后稳定回执。连续窗口方法实际注入首VirtualPrepare unknown，unknown期拒Output1，same-operation Prepare重放2次后Output0→Output1→Private materialize/init，原三backing cleanup/creatorcancel/终局ACK恢复pool/table/reservation；另批量fixture分别Virtual/CachePrepare unknown，四原admission拒绝、Release/两ACK unknown保owner；SourceNoOwner fixture保exact原tag穿pending/settle/retire并有3个identity负控。单步recheck/Prepare/Commit/materialize重放为第四独立方法。

两custody中的Prepare始终保留屏障；Unsent只在未进入Closing/PhysicallyClosed时阻挡，已关闭未发送项无需等Prepare。可结算时只清Prepare门并恢复原SourceNoOwner tag，Commit/materialize/Close/ACK仍留原owner，这是原代码静态性质。没有在unknown期直接尝试Private，也没有将unknownCommit/materialize和新birth专门联跑，不能把四fixture拼成此类证据。controlled HS transports不是实际FrameLedger/hardware，机制测试不经RV64 current-MM dispatcher。完整creating/MM wire、实际dispatcher/HS/Guest及父项继续开放。

文档基底c3167b5e；冻结候选target/evidence/m1-20261018/ordinary-creating-output-barrier-design-v1/final-candidate-v2/index.json（21275B/74994f42a1030bc75c2e1ded3c30a940194ef37209121d344781e1387528fd9e）绑定2份root文档、精确scope/714同源/只读代码合同、原执行map4da238f4、两strict/diff/link结果。首份文案漏写Unsent阶段例外，review发现后仅纠正design/evidence/append，原v1候选与未消费grant保留并撤销。上一CUSTODY grant已消费，本次只准新的v2 exact-once四账本CAS；其他checkbox与父项不变，不新增清理、不动原产物/opaque/两个原pyc。

具体实施/边界见[Creating Output Prepare有限机制验收](../../c5-native-application-launch/evidence/20261018-ordinary-creating-output-barrier.md)。

### 2026-10-18 F2 MM instance 标识域阻断登记

在既有 F2 / 2.1y.3a 下登记 ORDINARY-MM-RUNTIME-INSTANCE-DOMAIN-01，保持未勾。文档基底为 03ebb9de518257a7b27d030259cc94b6ccae7483。本次处理最早普通 SYSTEM launch 的实际交付阻断，不扩大到新的身份表、ABI、argv 或业务 Ready。

独立静态链已核：assembler_catalog::CollectedLaunch.instance 是选中 Action 的 graph-local u16 index；CheckedInputs.instance() 原样透传它。原 RuntimeAssemblyOwner::target 先按该 index 找 InstanceBinding，再取从 1 开始 checked 递增的独立 name；begin_launch 在域内核 selected.instance==binding.index，并把 runtime name 保存在 launch，ordinary_inputs 将其写入 Header.package_instance。complete_checked_layout_with 却把 graph index cast 成 u64 与 runtime name 数值比较；没有该相等合同。修复只删除这一项错误比较，保留完整 checked target/projection/startup/AS/stack 及 Kernel current-MM、原 retained creator 和 LA/MemoryControl 每 effect 的 runtime 名字认证。

当前 Native24 Guest diagnostic v3 观察到 376 events、160 call/reply pairs：真实 Begin(action2) 返回 Building，随后 Cancel(action4) 返回 PhysicalClosed，再 ACK/Query 与 LA Close；所有观察到的 Snapshot 均 canonical Success，未观察到首个 Window Snapshot。原 executor RC1/FAIL 是预定 diagnostic early stop，非启动 PASS、非 timeout；它缩小取消边界，不能单独解码私有 Rust Error 或证明该比较是 Guest 唯一原因。

新增原 fixture 回归 checked_layout_completion_keeps_runtime_instance_names_distinct_from_graph_indices 已在未修复比较时实测红：0 passed / 1 failed / 459 filtered，snapshot_count 0 而期望 1。最终 red-v2 receipt 为 120320B / fd8d698e31384c6b848e2df1f19a738209218000e0f92280ea8fbc979a7a2231，保存实际 libtest binary/.d、两实际源与日志；早期 red-v1 和去掉新增测试中冗余 unsafe 的谱系分别保留。fixture 运行原 Source 检查和 prepare/placement，Begin 是受控 Observation，首 Window Snapshot 预期用 ResourceExhausted 拒绝，只验证 client 边界和原 cancel_requested，不宣称 Kernel 或完整创建成功。

冻结设计为 target/evidence/m1-20261018/ordinary-runtime-instance-domain-v1/design-frozen-v1.md，2270B / 83656f3d7c6b60b7c77c8302da8c4c30858b0ea919f415c0277daea6fa796c5e。完成前按本项冻结的必要矩阵分别提交同 exact 红绿、受影响 Host、fresh 同源 Native/原预算与 Guest 有限推进证据；不重标旧结果，不删除旧测试或扩大预算。此登记不关闭任何现有 checkbox，完整 F2/typed business Ready、真实 ordinary identity/资源尾及 M1 保持开放。已确认的 startup argc=0 与 consumer 要求 argc=1 缺口另列，不混入本项原因或修复。

### 2026-10-18 MM instance 标识域修复独立有限验收

仅 ORDINARY-MM-RUNTIME-INSTANCE-DOMAIN-01 有限完成：3 源/2 root文档的冻结候选与 714 源/520 公开证据独立核等；原一条跨域比较删除、2850B cfg(test) 回归与两 sort hash/注释重绑，原算法/权限/预算保持。exact 红绿、受影响完整服务库460P、fresh原20calls/Native13、双Kernel原54+bootstrap+restore、实际 MM/ELF 成本及 strict SYSTEM9 通过。同源诊断保留真实 FAIL/GDB1/QEMU0：333 call/reply 全同frame/PC+4，9 Window Success + SealLayout Success 越原取消点，随后 Assembler Snapshot160→Assembly14/InvalidDescriptor11→stop；不签 LA StartPrepare、PM Start、ordinary身份/typed Ready 或 F2/M1。SDK StartPrepare 的 Start/Blocking 模式冲突与 argv 缺口均单独后继，本片不修它们。第7项的 active IPC/Device/生产transport、Assembler持久consume/typedClose、Unhealthy整代尾、DYNAMIC父项、第7/8、/app /deps实际运行与M1继续开放。详见[独立有限复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-mm-instance-标识域修复独立有限验收)及[实施与证据](../../c5-native-application-launch/evidence/20261018-ordinary-mm-runtime-instance-domain.md)。

### 2026-10-18 F2 StartPrepare SDK mode 合同冲突登记

在 54e246804fd854b84a8e1e8eeef936112bccf604 的原 F2 / 2.1y.3a 下登记 ORDINARY-START-PREPARE-MODE-01，保持未勾。原 MM instance child 继续仅有限完成；本问题不混入 argv、typed Ready 或动态回收机制。

独立源码链确认：TrapCall::start_prepare 固定使用 InvokeMode::Start(1)，但其 cap_invoke 经 validate_round_trip 调用正式 shared decode_request；LA START_PREPARE op1 的正式合同要求 Blocking(0)、0 inline、1 attachment、finite deadline 和 descriptor Buffer。即便 typed LA/Buffer/deadline 合法，SDK 也会在 ecall 前本地 InvalidDescriptor。修复仅该 SDK 一值，不放宽 Shared/Kernel decoder 或改变 ABI、descriptor、权限、checker、预算。

原 Assembler consume_prepared_with 在160B descriptor Snapshot成功后调用此 helper，Error::Kernel 经 fail_ordinary 报 StageAssembly14。前片 Guest 在 Snapshot160 Success 后确见 mapped role11 ProcessExitDeclare(status11, reason14)→原 stop，尚无 LA StartPrepare hook；与静态冲突一致，但未直接观察私有内部 Error，不写 Guest 唯一因果或启动 PASS。

冻结设计为 ordinary-start-prepare-mode-v1/design-frozen-v1.md（1722B/a32ad4fb4ff9e850b450916bf1e37d9b673603cbf7ab675e7f58b7dece2e5480）。同 SDK 新增30行/1151B typed roundtrip 回归；删去该唯一测试块可精确恢复原整文件52ced6d6e9135a889bf6952738876a24d7c66a1f9f862bf26fbb7cab2640267a。实际红0P/1F/23filtered，在 constructor 的 InvalidDescriptor 失败；同 exact 绿1P/0F/23filtered。两实际源仅 Start→Blocking 三字节增长，binary/.d/request/receipt/log均保留，714输入只有该源差异。回归实际走 helper 与正式共享 decoder，验证完整 canonical请求；只签SDK envelope，不代签Kernel descriptor/owner/effect。原测试体/oracle/ignored保持。

必要矩阵为完整 SDK default+c4、受影响 services c4-memory-import + package-verification 原完整460、fresh原20-call producer/Native13、双Kernel原54runtime+bootstrap+restore及公开ELF实际成本、原strict SYSTEM9与现只读diagnostic-v3。trap.rs未列原sort固定fingerprint，不改证明；无关Shared/PM/packaging/完整SourceCaller不机械重跑，旧结果不换基底重标。完整受影响门和新Guest推进未审查前不关闭本child；所有失败和未知边界保留。

空 argv 与原consumer要求 argc=1 仍独立跟踪。精确 ordinary身份/实际VU/typed Ready、active caller/bulk/provider责任、Device/HS transport、Assembler持久consume/typedClose/行回收、Unhealthy整代尾、DYNAMIC completion父项、第7/8、/app /deps实际执行、F2/M1继续开放。此登记不授予本scope外实现。

### 2026-10-18 StartPrepare SDK mode 独立有限验收

仅ORDINARY-START-PREPARE-MODE-01有限完成：冻结index09bff48…的714源/3产品root文档/4账本/543公开pins核等；SDK只改Start→Blocking并新增1151B typed回归，完整原文件可逆、713其他源不变。actual红0P1F23filtered→绿1P0F23filtered，完整SDK24P/80P、services460P保全部旧名单/status/执行次数；fresh原20calls/Native13、双Kernel原54+bootstrap+restore、16ELF成本及strictSYSTEM9独立通过，原预算保持。诊断原FAIL保留：334pairs同frame/PC+4，实际LA StartPrepare mode0/op1/attachment1与前Snapshot160的Buffer/deadline精确联结，规范回复OperationDenied7→Assembly14退出。只签SDK规范请求到达Kernel，拒绝门/owner因果未知，独立后继定位；不签Kernel接纳/Start成功、PM/VU/typedReady。argv、动态IPC/Device生产全链、持久consume/typedClose、Unhealthy整代尾、DYNAMIC父项、第7/8、/app /deps与F2/M1开放。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-startprepare-sdk-mode-独立有限验收)和[实施证据](../../c5-native-application-launch/evidence/20261018-ordinary-start-prepare-mode.md)。

### 2026-10-18 F2 child LA intrinsic 与 generic grant 域冲突登记

以77d1c7a877608e25ec3cc2dad28ba4f08c808b4e为基底，在既有F2 / 2.1y.3a登记ORDINARY-LA-INTRINSIC-GRANT-DOMAIN-01，保持未勾。旧MM与SDK仅保持各自有限完成；本v2替代未授权的registration-proposal-v1，旧提案保留但不得应用。

确定静态合同冲突已独立确认：真实NarrowSystem child经install_kernel_handle以NONE/deadline0/0/budget0/depth0/stamp0/0的intrinsic观察handle安装，授权属于typed/meta层。call-preflight在完整typed creator与identity==lease之后，重复resolve并将该中性grant送入generic permits，强制与child对象非零撤销域比较。permits先比较stamp且无NONE/零budget豁免，必Revoked→OperationDenied7；deadline0亦非此generic域。生产仅删这四行335B，3ac768…→3df0aa…，不改neutral mint、generic Grant规则、其它Narrow父grant路径、权限/ABI或预算。AS-owned/nonclosing、原11words解析、actual local LA resolve/nonborrow/Occupied scope/issuer/workspace/deadline/epoch/parent revocation+charge、完整identity==lease/custody及outercurrent-MM/physical joint全保留。

冻结design3056B/70fbcd9b3f43d25b08ca46306b724c844ca679b4d27e2405fc48aee9aca84322与validation-addendum1486B/19a1a5bc2bad2e5abdf0006d01906285bfbfd3c9178697fa6a948e1b2a5f4ccf共同约束本片。复用原genuine derived child→MC seal→MM Reply pair Move的AS-owned接点，在原StartPrepare前补16行1131B prefix；另在既有真实TypedPermitAdmissionRevoked分支、旧early return之前补9行590B，确认原lease仍AS-owned/nonclosing并重进同prefix拒StaleHandle，原table snapshot不变。最终仅扩既有helper净25行1721B；旧方法/ignored/后继StartPrepare/StartCommit/reclaim oracle保持，不能说旧helper逐字不变。无新fixture/enum/callback，不手工铸造替代grant或恢复撤销状态。

初步red-v1源和失败独立保留。最终测试字节af39cb22c1e3b529d2cad01b6a45c373f1ef414b79918eadcb9849cae0f72397在red-v2与green-v1完全相同；同exact既有Started方法实际0P/1F→1P/0F、1587filtered，红合法prefix Err(OperationDenied)而期望Ok，错MM-as-assembler拒7、错launch拒StalePermit均先通过。actual binary/.d/log/request及两实际源独立核等，红绿714只有production四行删除这一源差异。red-v2 receipt996B/3f784cf5a5021b165fb4a8825d91e389e3b6a5680e8ded7f451bbe8c3cccf698；green receipt994B/3aa41d0d87a36f7eeb653301df0ae7d6938eb9caa638d5902fe4787c695c7ef3。Started exact不执行撤销分支，真实撤销负控须由完整formal旧方法实际执行后分别验收，不能拼称exact已覆盖。

旧同产物v4命中诊断保原FAIL/GDB1/QEMU0、820events/334pairs、source/输入稳定：仅seq334装7hooks→dispatch/rebind/call-preflight/creator/charge五入口命中→规范reply7→全部disable→Assembly14退出。所有PC联结实际ELF，未见custody或StartPrepare-core命中；入口不等于检查返回成功，未直接观察私有Error/charge返回，不签Guest唯一因果。新静态错误由真实红绿和后继fresh Guest分别建立证据。

最终必要矩阵为完整受影响Kernel formal-m1、fresh原20-call producer/Native13与双Kernel原54runtime+bootstrap+restore及16ELF成本、fresh原SourceCaller完整source-caller-host、同源原strict SYSTEM9与原v3只读ordinary诊断。完整roster/status/ignored reason/shouldpanic/执行多重度及旧失败须保持。layout叶仅c4 cfg，default=[]不编本leaf；曾提出的default补充gate已在执行前依cfg核对撤回，未执行/不声明通过，无关SDK/services/packaging也不机械重跑。SourceCaller/Guest只由原工具内部消费Source/raw，agent仅读公开源码/ELF/日志/metadata和opaque stat。

完整矩阵、新Guest及最终freeze独立审查前本child不勾。Kernel StartPrepare/PMStart、精确ordinary身份/VU/业务Ready、argv、active IPC caller/bulk/provider责任、Device/真实HS transport、Assembler持久consume/typedClose、Unhealthy整代尾、DYNAMIC completion父项、第7/8、/app /deps实际运行与F2/M1仍开放。此登记不授予reviewer产品/构建/Git权，不扩大其它实现。

### 2026-10-18 child LA intrinsic grant 域修复独立有限验收

仅ORDINARY-LA-INTRINSIC-GRANT-DOMAIN-01有限完成：冻结index1c4703…的714源/4产品root文档/4账本/552公开pins全核，5opaque仅stat；生产只删误用generic grant的四行335B，原typed身份/撤销/charge/lease/custody/物理门、mint/ABI/预算保持。原helper扩25行1721B，actual同test红0P1F→绿1P0F1587filtered，完整formal1583P5原I及fresh SourceCaller1609P5原I均0过滤、完整旧名单/reason/shouldpanic/次数保持，真实revoke负控实际通过。fresh20calls/Native13/双Kernel原54+bootstrap+restore/16ELF成本和strictSYSTEM9独立通过。新v3保原FAIL：335pairs同frame/PC+4，LA334规范Success并返回Process/Permit本地raw，已越旧7拒绝；后继Snapshot72 Success再role11 StaleHandle3/Assembly14退出，具体未观测调用未知，不签普通启动PASS。PMStart/ordinary身份/VU/typedReady/argv、动态IPC/Device生产全链、持久consume/typedClose、Unhealthy整代、DYNAMIC父项、第7/8和F2/M1仍开放。见[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-child-la-intrinsic-grant-域修复独立有限验收)及[实施证据](../../c5-native-application-launch/evidence/20261018-ordinary-la-intrinsic-grant-domain.md)。

### 2026-10-18 F2 child PM caller Endpoint 域错误登记

在4abcdb78e10300b1e65af1c59f9fe1224e0ddb1b基底，既有F2 / 2.1y.3a登记未勾子项ORDINARY-PM-CALLER-ENDPOINT-DOMAIN-01。前片intrinsic有限完成保持；本片不扩大父项范围。

原v5 Guest的824events/339pairs已独立联结同frame/sepc/PC+4；LA334 Success，335关闭160B Buffer、336 Clock、337 Snapshot72均成功。338实际Endpoint Start target为type1/slot10/gen1，精等bin按SYSTEM root_count9构造的PM provider-local selector；结果为StaleHandle3。339关闭descriptor成功，随后role11以Stale3/Assembly14进入原stop。保留原FAIL/GDB1/QEMU0、非timeout、输入metadata exact及714源稳定。原seq2另观测同一Assembler slot10的LA为type17/gen108；不将RawHandle推为ObjectRef，不推断private内部返回点。

正文要求permit沿机器批准的本地PM Endpoint移交。现有assembler_pm_start_handle为Assembler slot6/gen1，与Kernel caller映射及真实pm_start_reserved调用一致；PM provider helper仅属PM自己的表。冻结设计3032B/ccf07b745e04b41adc6d7461a00ce731652890afbd7242f9ab03f31e357853d5。候选仅bin原接点用existing assembler_pm_start_handle替换root_count/provider/fallible分支，净减708B；不加helper/ABI/表/预算，不改Kernel授权、PM provider helper、72B Move、deadline、Invocation保留/Wait/TakeResult/Close及LA生命周期。

本片验收为fresh原20calls/Native13、双Kernel原54runtime+bootstrap+restore完整资源门、16ELF成本对比、同源原strict SYSTEM9和同v5诊断的actual caller-local EndpointStart红绿。该bin接点只在target_os=scriptos执行，Host默认main不覆盖；不新增source-text assert或替代fixture，不机械重跑无关Host。原预算保持，NOBITS只核尺寸，不能代签运行峰值。

新矩阵和最终冻结独立复核前本child不勾。后继失败另行记录；PM StartCommit、精确ordinary身份/VU/typed业务Ready/argv、动态IPC/Device生产回收、物理Release/ACK与D90闭环、Assembler持久consume/typedClose、Unhealthy整代尾、第7/8、DYNAMIC父项、F2/M1及/app /deps实际运行继续开放。

### 2026-10-18 PM caller Endpoint 域修复独立有限验收

仅ORDINARY-PM-CALLER-ENDPOINT-DOMAIN-01有限完成。冻结index180d5a…的714源、4产品/root文档、4登记after、755公开pins独立核等，13opaque仅stat。原binary接点14行换1行、净减708B，改用existing assembler_pm_start_handle；另外仅proof checker两行说明和唯一fingerprint校准，归一化后AST不变、整文件逆向还原旧pin。最终714相较4abc只有bin+checker两份不同，登记时1源差异保留为历史。首轮20构建后Native旧指纹FAIL和无completed事实保留；原12项sort测试及负控通过，第二轮用全新output/target完整20calls/Native13通过，无预算放宽。双Kernel各原54runtime+bootstrap+restore与16实际ELF成本独立核等；static深度原值保持，不签运行/HS峰值。该接点仅target_os=scriptos编译，无新增Host/SourceCaller门，旧结果不重标fresh。

原strict SYSTEM9通过21events/9canonical role-digest pairs、同frame/sepc/PC+4与restore/finish，原observer逐字、输入metadata exact、714稳定。same-v5新Guest830events/342pairs保原FAIL/GDB1/QEMU0、非timeout；121MM proof、9Window成功/50WouldBlock及Seal保持，LA334成功。338实际EndpointStart改为Assembler-local type1/slot6/gen1并成功返回Invocation，随后descriptorClose、同Invocation TakeResult48及Close成功，越过原slot10/gen1的StaleHandle。其后mapped role11以OperationDenied7/StageLaunchAuthority15进入原stop，辅助post-terminal frame读取错误照实保留。未捕TakeResult payload/PM Receive或Reply，不能推定具体provider拒绝、PM admission/Acquire/Commit、ordinary执行或typed Ready；selected PM calls=0也不证明PM从未运行。

完整第7项按原typed IPC/Device receipt→D130→实际Output/Private Release/页账/ACK→真实AS closure/MC retirement→PM完整journal先接收再exact ACK合同继续验收；本次只复核这些源码门保持，不拼称生产资源闭环。后继7/Stage15边界单独定位；argv、精确ordinary身份/VU/业务Ready、生产IPC owner/client/bulk/Device、HS/PLIC/DMA、Assembler持久consume/typedClose/行回收、完整Unhealthy尾、第7/8、DYNAMIC父项与F2/M1及/app /deps仍开放。

见[实施证据](../../c5-native-application-launch/evidence/20261018-ordinary-pm-caller-endpoint-domain.md)与[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-18-pm-caller-endpoint-域修复独立有限验收)。

### 2026-10-19 F2 child PM Receive Endpoint 对象域错误登记

在00bafb036bb007a9fa4cb7d663479c932198e71e基底，既有F2 / 2.1y.3a新增未勾子项ORDINARY-PM-RECEIVE-ENDPOINT-DOMAIN-01。前片caller-local selector有限完成保持，本项不关闭父项。

原v8公开诊断已独立核844events/347同frame/sepc/PC+4，原FAIL/GDB1/QEMU0、非timeout及714源/输入metadata稳定。PM339 Receive的规范200B/rev3信封写出actual Endpoint ObjectRef0/gen1/epoch1，但PM调用目标为provider-local slot10/gen1。合法直接Assembler身份、origin==sender、零inline/descriptor/delegation和唯一kind9附件均保持。340 Close该Permit handle成功，341同Reply以provider0/inline2回复；ASM346同Invocation读到规范48B/rev1/allstatuses0/inline[2,0]，347 Close后Exit7/Stage15。两公开头逐4/body/4 entry-success及最终Native Success联结，观察204/52B不混编码200/48B；辅助poststop frame读错误保留，未证明PM Acquire/Commit或ordinary运行。Permit handle Close不代签target owner/lease或物理回收。

确定合同冲突：kernel_abi明确Endpoint字段是ObjectRef，ipc_core由实际Endpoint对象编码；Shared decoder却与provider-local RawHandle槽/代比较，首门WrongEndpoint误拒合法信封并生成InvalidRequest2。Kernel C4为错误API把ObjectRef数字再包装成RawHandle自比较。最小修复删除无用endpoint参数、WrongEndpoint variant/比较及C4重解释；PM binary与Shared测试适配arity。保原Kernel exact Receive/route/current/table、allows/shape/revalidate及业务合同、直接批准Assembler身份、typed StartPermit检查；不建映射表/查询接口/兼容wrapper，不改ABI、mint、预算。

冻结design3968B/f4e9db…与addendum949B/fd3c7e…共同约束。只扩原genuine Move/Receive fixture：真实commit及PM table exact permit proof后，确认header等于resolved Endpoint ObjectRef且不同于local provider，再走PM decoder。实际旧API红0P1F1613filtered/WrongEndpoint，新API绿1P0F1613filtered；两实际fixture仅调用arity不同，原oracle保持。最初formal-m1 exact实际0test/1588filtered是runner selection error，原记录保留，不当OS红绿；该fixture仅source-caller-host编译。红绿使用原保留A2 Source，由原Rust内部消费，仅签机制接点；不能冒充当前fresh PM binary/Guest。当前714相较基底仅Shared、PMbin、Kernel C4和原fixture四源变化。

完整必要矩阵为Shared allfeatures lib、PM bin host、Kernel default/formal完整lib，fresh原20calls/Native13、双Kernel原54runtime+bootstrap+restore/16ELF成本、fresh SourceCaller完整原roster、同源strict SYSTEM9与same-v8原600s诊断。保持原名单/reason/shouldpanic/次数与失败历史；必要proofpin只按原checker真实拒绝复核，不隐式重试或抬预算。完整矩阵和最终冻结独立审查前本child不勾。F2/M1、argv/精确ordinary身份/VU/typed业务Ready、第7/8、DYNAMIC、生产IPC/Device/HS及物理Release/ACK、持久consume/typedClose/Unhealthy整代尾继续开放。

### 2026-10-19 PM Receive Endpoint 域修复独立有限验收

仅 ORDINARY-PM-RECEIVE-ENDPOINT-DOMAIN-01 有限完成。冻结 v2 index 37a81489… 的714源、6产品/root文档、4登记after、638公开pins独立核等，8 opaque仅stat。最终714相较00bafb03仅Shared process_service、PM binary、production_runtime_c4与原真实Move/Receive fixture四源不同，产品/测试17增17删，全部patch逆向恢复基底Git blob。只删除ObjectRef与provider-local RawHandle的跨域比较、无用参数/错误variant和C4伪造RawHandle的自比较；原Kernel exact Receive/route/epoch、allows/身份/table/revalidate、请求shape/直接批准Assembler身份/typed StartPermit不变，无映射表、新helper、ABI、grant、checker或预算调整。

同一真实Move/Receive commit/table proof后的原fixture先WrongEndpoint红、后同oracle绿；red-v1原formal-m1选中0测试是runner selection error，完整保留并不计OS红绿。red-v2/green使用上一片实际producer的原manifest/Source，fresh完整SourceCaller则消费本片新producer。Shared530、PM27、Kernel default1194P4I/formal1583P5I、fresh SourceCaller1609P5I全部0filtered，原formal与Source完整Counter/status/reasons/3shouldpanic/次数保持；actual binary/.d、fresh manifest/22公开inputs/2opaque stat/714稳定。fresh原20calls、Native13的15executions通过，13实际ROOT/LIMIT/depth与上片一致；双Kernel各原54runtime+bootstrap+restore全门、40公开pin及16ELF逐节成本独立核等。max248432≤507904，bootstrap64224/64064≤65536、restore0，预算未抬；同尺寸与同内容区分，NOBITS仅尺寸，不签运行/HS峰值。

原strict SYSTEM9独立通过21events/9canonical role-digest pairs、sameframe/sepc/PC4、post_nine_restore/finish、observer精等原版及输入metadata/714稳定。same-v8 Guest原诊断FAIL/GDB1/QEMU0、非timeout保持，实际observer与上一红态逐字相等；849events、351calls/350same-role/frame/sepc/PC4 pairs，唯一pending为PM Reply348，不能据此判失败。原MM121proof、9Window成功/50WouldBlock和SealLayout保持。339仍是合法Endpoint ObjectRef0/gen1/epoch1与PM-local10/gen1不同的canonical200B信封；同receivedPermit342AcquireTargetProcess成功、344StartCommit返回Started1，349同Assembler Invocation的canonical48B Result全statuses0/inline[0,0]，350Invocation Close、351LA Close成功。两header均按4/body/4成功与最终revision/NativeSuccess核实，观测204/52B不混作编码长度。

第7项实际新边界为：345同Process Observe是ExitPending、pending AddressSpace|Backing、exit1/seq0；347对同Process/exactexit1/expectedseq0的Progress返回Reclaiming、仍pending AddressSpace|Backing、seq1。只证明一次active D130前进，未观察backing Release/ACK/Completion。新frame的dynamic_terminal scause2尚无exact ordinary身份/实际ELF/StartupData联合，记录为后续诊断，不归因argv或擅改fixture。原first_LA_Close_after_MC_PhysicalClosed_diagnostic_only停点不代签动态child物理回收。完整typed IPC/Device receipt→D130→实际Output/Private Release/页账/ACK→真实AS closure/MC retirement→完整PM journal先收再exactACK合同仍逐项验收；生产IPC provider/owner-client/bulk/active Device/HS/PLIC/DMA、Assembler持久consume→typedClose/行回收、日志满/完整Unhealthy、argv输入合同、精确ordinary执行/typed业务Ready、第7/8、DYNAMIC父项、F2/M1及/app /deps继续开放。

见[实施证据](../../c5-native-application-launch/evidence/20261019-ordinary-pm-receive-endpoint-domain.md)与[独立复核](../../c5-native-application-launch/evidence/20261014-ordinary-progress-review.md#2026-10-19-pm-receive-endpoint-域修复独立有限验收)。

### 2026-10-19 F2 逐 launch argv 输入合同登记（未实现）

在0d0fc31ae95e7dbb25ff1173ccbe1791e1ad0d97基底，既有F2/2.1y.3a的argv输入欠项拆为ORDINARY-LAUNCH-ARGV-INPUT-01，保持未勾。当前v12只读证据为实际VU规范128B/argc0后Fault，不断言唯一consumer谓词；0d0fc31a另次已验单Fault Completion/PMACK不代签本项或生产IPC/Device。

合同权威为design.md的Oct19逐launch显式argv节，对应ignored argv-contract-draft-v4及formal-design-section-v1。调用方逐次显式给完整参数序列，不推导argv0；Runtime首acquisition前reserve/复制canonical Startup2 bytes，原LaunchOperation不可变保管。MM原inputs四Vec扩五Vec且全程唯一留存，layout仅metadata短借；exact accept_frame/append双层重放/unknown/Source custody保持，不在fallible prepare取空或clone第二64KiB。Header硬切rev2/264B，word10为startup_bytes并追加32B现有content digest，仅固定输入无授权；StartupChunk8沿原Endpoint/两页ReadBorrowed窗口byte0与request/end。Shared、sender、MM、Kernel production_runtime_source exact长度/phase/bound联合切换，current/LA/Reply/Invocation/bulk/owner门保持。

仅typed独立M1 System Assembler+sourceSome的一次bootstrap可从其已签Root自身argv显式转入该selected action；producer、Root ELF机械门、Assembler profile与Entry同步核实际ELF/profile/typedsource，旧ordinary bool不足。C4/Normal/sourceNone和其它Root原规则保持，Root startup含provision仍<=4096B；ordinary v2仍256/4096/65536，NoEnvironment不等于argc0。原一个StartupData OutputRO window按真实页数place/hash/Fill/Seal并尾部补零，唯一4KiB staging、原16槽/页/stack/owner预算不变；Kernel原sealed mapping/Start a0a1a2路径，不加payload copy/新操作/权限。

内容错误只保证在Begin/Window/映射前拒绝，保先前Validate/Reserved及原Cancel/Source费用闭合，不称全部Kernel零effect。必要验收含codec/不可变Runtime、Header/双层重放/unknown/真实Kernel bulk接点、跨页/padding/页账/Seal/a1、Root窄例外及完整旧Host rosters，fresh原20calls/Native13/双Kernel完整linked门/16ELF/strictSYSTEM9；实际未改consumer参数检查→versioned provider→ExitDeclared/ProcessSelf/预期status→完整Completion→exactPMACK。任何后继独立定位，不改consumer绕过、预松proofpin或抬预算。

完整矩阵/最终同源冻结独立核前本child不勾；不签required初始capability/Namespace完整交付、typed业务Ready、生产IPC provider/owner-client/bulk、activeDevice、持续Ready公平前进、满journal/Unhealthy、持久consume/typedClose/行回收、父7/8、DYNAMIC、F2/M1。无执行记录可从设计推导。

### 2026-10-19 逐 launch argv 输入有限验收

`ORDINARY-LAUNCH-ARGV-INPUT-01` 按0d0fc31a基底的已审v4产品交付：逐次显式参数由原RuntimeLaunch唯一固定，Header rev2/264B+StartupChunk8走原borrow/control/replay/SourceMove/Finalize；MM五Vec同owner，完整checker/真实EntryContract重查，一个StartupData RO window按实际页数密封、唯一4KiB staging。独立typed M1 SYSTEM/sourceSome bootstrap一次Root argv例外，NORMAL/C4/sourceNone保持argc0；Root4096B/ordinary65536B、原16mapping槽/页/stack/owner/Kernel16集合256总rule pool不变。阶段规则每集合23只修原表示容量。

完整同714的Shared697、Services M1/C4各465P1新I/default337、Packaging438P27原I、SDK80、Kernel1196P4I/formal1585P5I及SourceCaller1611P5I均0失败/0过滤，原roster/status/ignore reason/shouldpanic/次数全保，仅两已审Shared rename和明确新增fixture；Linux实际1/2/16页完整MM方法另PASS。原Python56+12、producer20/Native13、双Kernel各54runtime+bootstrap+restore原门、16publicELF成本和strictSYSTEM9均通过，原预算未抬。E0061、首次producer root8的min_startup argc0遗漏、原sort源码拒绝及重审、macOS Host高VA失败均保留，未绕过旧门。

同次v14原diagnostic仍FAIL/GDB1/QEMU0/nonTimeout，929events/381calls381同frame-PC4 pairs无pending；实际VU公有header150B/argc1/contract77/NoEnv，无prov/display，argv/env/prov payload零读取。同frame实际ExitDeclare(status1,reason0)，完整公有1280B Completion记录Process9/1 exit1/epoch10、ExitDeclared/ProcessSelf/status1，AS9/1 Reclaimed→gen2、11leaf/11scrub/0retained、无remainingattachment/owner，Read378后exactACK381 Acknowledged。仅固定header128B和原copy8+1272+8；PM私有journal未读，持久consume未签。原公有SATP反解ASID10/rootGPA1392082944与同DTO精等，关联实际frame执行AS和Process；producer/checker精确selection/public fixture及entry/exit位置另记受限来源链，不称直接Guest executable byte身份测量。

只关闭本argv engineering child。业务Ready、实际ProcessSelf/Namespace初始slot交付、父7/8、DYNAMIC/生产IPC/Device/满journal与Unhealthy整代、Assembler持久consume/typedClose/slot复用、F2/M1继续开放。见[逐launch argv实施证据](../../c5-native-application-launch/evidence/20261019-ordinary-launch-argv-input.md)。

## 2026-10-19 Prepared local AS标识域：剩余执行验收有限关闭

8560e927基底，仅两个cfg(test)外部文件补现有ORDINARY-PREPARED-HANDLE-IDENTITY-01验收。Services原consumer实际执行十case：local AS(3,8)与schema arena(901,17)不同仍经Read/Close/Snapshot/SDK StartPrepare/retain/descriptor Close，四identity漂移+reserved在Start前拒绝，三个canonical拒绝和retain后Close拒绝核清理。Kernel同一真实World/MC/creator/seal/原表核local slot≠actual arena与真实resolve，ABI/package/launch/assembly漂移和staleAS/staleLA保持table/custody/child与parent usage/freepages，原external-table拒绝及成功Move全保。两Host层分开，不称MM/Assembler或生产descriptor动态联跑。最终v2完整Services M1+C4+package及C4各466P1原I，原两bin各0；Kernel default1196P4原I、formal1585P5原I，全部0F0filtered、旧rosters/reasons/属性/多重性保持，仅Services增1方法。714同v2稳定，其他712逐字等前片v4；E0433局部std遗漏、未用到错filter与v1缺两类assert后v2重跑的原件保留。只关173有限child；174/unknown custody、required ProcessSelf/Namespace、生产provider/sticky/owner-client/bulk/Device、持久consume/typedClose、满journal/Unhealthy、父7/8/F2/DYNAMIC/M1仍开放。不改产品/ABI/fixture/consumer/预算，不新跑或冒称新Native/Guest。见[实施记录](../../c5-native-application-launch/evidence/20261019-ordinary-prepared-handle-identity.md)。

## 2026-10-19 Prepared LA Close：剩余执行验收有限关闭

70ebc687基底，仅两cfg(test)文件补ORDINARY-PREPARED-LA-CLOSE-01剩余验收。Services十五case实际执行原PM continuation与status gate：Start未知不假造Invocation/不重发，Wait/Take/Close未知保原phase与owner，ResultTaken后重入仅同Invocation Close；第二success是Host输入，不称真实Kernel已提交丢回复重放或bin自动重试。LA Close未知/规范拒绝保原LA/key，成功才ordinary_closed。Kernel原两个owned路径实际Prepared Close拒绝且table/child-parent usage不变，真实Consumed/replay或FailurePending→Term后同LA Close成功、Live/Term与旧物理tail保持；provider仍是MM actor的Host机制，与Services reply输入分层，非PM binary联跑。完整两Services各467P1原I、原两bin各0；Kernel default1196P4原I/formal1585P5原I，全0F0filtered，旧rosters/reasons/属性/次数保留，仅Services增1。714同v1，其他712等173 final；对argv/B2累计3test差异按cfg(test)+18原.d限域复用，未新Native/Guest。错误exact filter0row只编译、不签执行，corrected各1P，新runner有exact1row门。仅关174；未知StartPrepare、required ProcessSelf/Namespace、provider159/owner-client/bulk/Device、持久consume/typedClose/fulljournal/Unhealthy、父7/8/F2/DYNAMIC/M1继续开放。结束且lsof空后清316079501B自有cache，binary/.d/日志/receipt保留，不改产品/ABI/fixture/consumer/预算。见[实施记录](../../c5-native-application-launch/evidence/20261019-ordinary-prepared-la-close.md)。

## 2026-10-19 初始staging与PM custody的既有合同缺口

现有Assembler先initial staging再typed Move到PM不能直接组合：成功stage会pin原permit并绑定coordinator，typed Move与ordinary PM owned commit均限fresh/zero-staging；通用StartCommit的source/escrow支持不能代签actual PM lane。后继须在既有2.1/F2 initial-capability与第7 provider159范围定义真实typed source、coordinator/source table/escrow、终局回滚与同gate sticky，不预设一定搬pin、改Kernel或依赖完整Namespace；不松现有guard或伪造grant。这是静态交付缺口，不是已复现生产bug，不新增ID或完成勾选。见[接口组合记录](../../c5-native-application-launch/evidence/20261019-initial-staging-pm-custody-gap.md)。


## 2026-10-19：ORDINARY-PM-COMMIT-DEADLINE-01 有限验收

2026-10-19 有限执行验收：146b5d27基底，生产Commit原body共享，仅替Clock来源与同Shared常量限定名，原身份/形状/attempt/permit/source/缓存/Unhealthy/LA次序不变；新2个genuine current-PM方法经原typed Move和真实park/wake，核attempt零效果、wire↔实际StartFact/Term、独立LA过期typed terminal与Unhealthy缓存/拒fresh。parent四字段由原World实测+body顺序分层，不称同Runtime直接采样。完整11 Host profiles旧Counter/reasons/次数精等0F0filtered，fresh fullSourceCaller1613P5原I仅增2。新20calls/Native13、双Kernel各54+1+1门、16ELF成本与SYSTEM9九Ready均过；预算不改/BSS不增。保E0425编译FAIL、真实idle调度夹具FAIL及所有产物；旧B2 exact不代签fresh门。仅关175，不称PM binary+硬件trap/lost reply联合证明；183/184其余物理/PM/Guest门、staging/coordinator/source escrow、provider159/owner-client/bulk/Device、父7/8/F2/DYNAMIC/M1保持开放。Native已删68历史rlib/rmeta只保metadata，117保留公开input重hash、3opaque stat-only，不追称188全部由agent重hash。见[实施记录](../../c5-native-application-launch/evidence/20261019-ordinary-pm-commit-deadline.md)。


## 2026-10-19：ORDINARY-PERMIT-REVOKED-CLEANUP-01 有限验收

2026-10-19有限验收：9e063bd8基底，actual Reserved Cancel后首PM Progress以原AS-owned/closing=false被拒，保完整实际反例；原creator-only owner不适配DraftBound另作静态后继原因。复用exact StartFailed witness及原单调closing trigger，原idle pipeline先typed dynamic后generic cleanup，通用guard/预算不松。新2方法含epoch-only/revoke×ACK前/后晚Close四world，真实current/park/idle第二Output与typed detach/wake/原wire、十原request各Release+ACK/lost exact、同MC lease与D130/Completion custody、LA与Process同槽nextgen及parent四字段一次结算、caller Close/Receive末ref均过。十一Host原全Counter/0F0filtered保留，仅未编译17B回退经实际77exe/107.d与runtime/五childCargo域独立重绑定；不冒称fresh-v2或重建已删child临时源。最终fresh fullSourceCaller1615P5原I/0F0filtered、原1618+新2，source714稳定；新20calls/Native13、双Kernel各54+1+1门/16ELF成本/SYSTEM9九Ready均过，BSS与预算不增。185公开Native inputs经root及review实际核后才清约1.91GiB自有cache，68原cache现历史，117公开/3opaque stat与全部产物保留。仅关183有限Host联合尾；实际PM binary/hardware trap/外部HS/fullGuest、184 Reply尾、159 source/coordinator/escrow、provider/owner-client/bulk/Device/Unhealthy/persistent journal、父7/8/F2/DYNAMIC/M1仍开放。见[实施记录](../../c5-native-application-launch/evidence/20261019-ordinary-permit-revoked-cleanup.md)。


## 2026-10-19：ORDINARY-PM-REPLY-TERMINAL-01 有限Host执行

2026-10-19有限执行：cbaa2022基底，当前已有CloseExpiredReply/SDK/生产Close，不把旧活锁当缺API。四Kernel源仅原Reply body共享Clock/cfg、旧MM leaf cfg+11B与新test append；原MM/Package等body与Clock顺序、旧192795B test前缀和预算保持。两个genuine current Runtime方法含Started/实际StartFailed×D−1/D/D+1/HostforeignEpoch八world；D保transport DeadlineExceeded而Native AlreadyCompleted，D+1仍Available，原productionClose引用3→2且Invocation Pending/target/parent不变。canonical空Receive为WouldBlock；独立generic core Endpoint的真实Invoke/Receive得PM-local Reply同槽nextgen，oldRaw Stale不污染newbinding/context，不称第二canonicalStart。原官方PM全server测试保unknown exact/仅close阶段规范StaleHandle消费、清pending后再次canonicalReceive，输入仍WouldBlock。十一Host原5353P38I/全Counter和77exe核符；fresh fullSourceCaller1617P5原I/0F0filtered，原1620+新2，714稳定。fresh20calls/Native13、双Kernel各54+1+1原门/16ELF成本/strictSYSTEM9九Ready均过；13Native全同、两Kernel.text各+66B/Boot+20B、rodata/data/BSS大小及预算不增。保7编译错、emptyReceive错误oracle及generic错policyDigest的实际FAIL；临时origin上限无必要已在执行前恢复最小值，未放宽产品policy。185公开Native inputs经双方实际核后才清2052308112B自有cache，68已核cache现历史，117公开/3opaque stat和全部产品保留。本片只收有限Host三层执行；184整体第二canonicalStart/PM binary+HW/实际Guest、159 source/coordinator/escrow、provider/owner-client/bulk/Device/Unhealthy/persistent journal、父7/8/F2/DYNAMIC/M1继续开放。见[实施记录](../../c5-native-application-launch/evidence/20261019-ordinary-pm-reply-terminal.md)。


## 2026-10-19：PM initial coordinator合同与原PM-loss实际Host反例（未修复）

2026-10-19 source/coordinator合同有限冻结及原PM-loss反例登记：0f62c953基底，选原fresh Move→Receive→AcquireTarget→PM首stage；Assembler仍选槽/来源/ceilings，ProcessSelf沿exact target intrinsic，PM不另mint self或默认授权。原pin/source/escrow、LA与parent staged账和generation保留；Namespace真实producer/来源传播、provider合法producer与同gate sticky、新stage生产入口均未交付。原PM退出链在Life Boot门拒PM持有ordinary Prepared，post-Term/inactive idle Close不能替首次门前收口；本次单新test的独立matching genuine worlds中，真实MCtarget已Prepared但Permit留Asm的actualPM control预检Ok，真实typed Move→Receive→Acquire后同正式预检实际OperationDenied，三表/LA用量/phase/current/无Term及Prepared/pin/witness有界复核不变。实际RC101、0P1F1622filtered，失败计划不读/不commit；完整旧215832B prefix/713其它源码保持，临时append后已恢复714原base。22公开输入hash稳定、opaque2仅stat，无新Native/Guest或完整回归PASS。只冻结合同并登记未修复缺口，归原AS-MOVE-PUBLISH/2.1y.3与PM死亡/F2，不新增ID/checkbox；先审whole-preflight/Boot beforeafter/joint commit最小修复，Consumed/Live不rollback、ordinary不混BootPrepared列表。所有原勾选和required全槽/159、第7/8/F2/M1未完成状态保持。见[合同与实际反例](../../c5-native-application-launch/evidence/20261019-initial-capability-owned-staging-contract.md)。


## 2026-10-19：fresh ordinary Prepared PM-loss组合有限验收

2026-10-19 fresh ordinary Prepared PM-loss前置有限验收：ebca9ab9基底，六源candidate-v3仅四产品+两cfg追加；原两prefix/8961红例保持。Life短期proof核真实PM owned全集、fresh MC/AS custody及Permit→Wait token，Boot默认门仍拒无proof的ordinary，全部前置/Wait先核；providerClosing→ordinary真实StartFailed/Kernel/ProviderDead→原Boot child/PM Term/wholeWait/ledger，不Close observations、不退draft、不启staging，ConsumedLive不rollback。原2world red→green、7actual Runtime custody、3whole拒绝及17Core机制/jointWait通过；有限Host10Release/ACK含首Uncertain→exact retry、真实Completion/parent Vacant(nextgen)与lateClose无再退款，不称占用新incarnation或formal全资源/Guest。原11Host5355P38I/77exe及fresh SourceCaller1622P5I/0F0filtered精保旧Counter/reasons/shouldpanic/次数；fresh20/Native13/双Kernel原54+1+1门/16ELF成本/strictSYSTEM9九Ready通过，预算不抬。P2另记现有F2/rootteardown/2.5.5/父7：formal terminal caller将合法资源WouldBlock转stop，Active lane已有pending处理；源码+Host leaf确认、未修且无Guest复现。下一片先独立修该pending接点，再owned staging；Namespace/provider159、生产HS/Device/完整物理/持久journal、父7/8/F2/DYNAMIC/M1保持开放，原142勾选保持，不新增ID。见[实施与边界](../../c5-native-application-launch/evidence/20261019-ordinary-prepared-pm-loss.md)。


## 2026-10-19：formal terminal resource pending有限修复

2026-10-19 formal terminal resource pending有限修复：c7a1b5ab基底，仅formal_runtime与原cfg测试两源。private无状态classifier仅WouldBlock→继续原kernel-only activation，其他Result/错误保持；原共用资源body/顺序、Active lane、IRQ/current/SATP/asm与预算不变。原实际Host叶子首次Uncertain的WouldBlock送同一生产classifier，原同Page retry/10ACK/Completion/parent一次结算及lateClose保持，另核false idle与WrongState不归一化。旧v9失败于Host unwrap且c7已手动重试green，不称terminal匹配red→green。三个完整Kernel profiles4405P14原I/3exe/0F0filtered，精保c7全部Counter/reasons/shouldpanic/次数；fresh20calls/Native13/双Kernel原54+1+1及14项原fixture（8正向+6拒绝）/16ELF/strictSYSTEM9九Ready均过。本片只修源码分类接点及有限Host组合，实际terminal CSR/完整资源/RootDevice/HS/Guest仍开放；原P2历史不删。下一片按原合同先核PM owned staging的source-table及stage/commit/Close/death整组。Required Namespace/provider159、父7/8/F2/DYNAMIC/M1保持开放，142勾选不改、不新增ID。见[实施与边界](../../c5-native-application-launch/evidence/20261019-formal-terminal-resource-pending.md)。


## 2026-10-19：publication-owned staging机械前置

2026-10-19 publication-owned staging机械前置有限验收：9b8445db基底，7源复用原Self/Move/Delegate stage、pair publish和coordinator abort，真实Objects处理Close/Commit失效回滚；旧fresh retained selector仍固定None，Runtime PM pinned/Move/首Acquire/c7 Boot整组门未开放。3完整Kernel profiles4411P14原I/3exe/0F0filtered，旧Counter/reasons/shouldpanic/次数全保、仅formal/SC各3个固定Core新方法；default-v1按实际cfg有界复用，formal/SC最终实际全跑。fresh20calls/Native13、双Kernel原54+1+1及14fixture/16ELF、strictSYSTEM9九Ready均过。原formal编译/新测试oracle失败及provenance/非空cache拒绝完整保留，未改生产generic gate/checker；Core closure rollback之后单独unstaged D90，不称原子staged D90或实际PM/MC/Guest。下一片直接贯通真实PM Stage+Commit admission+source after/附件/MC/Wait/Boot联合death，再接provider和Guest，不另修非阻塞generic局部债务。父7/8/F2/DYNAMIC/M1与142勾选保持开放，不新增ID。见[实施边界](../../c5-native-application-launch/evidence/20261019-publication-owned-staging-mechanics.md)。


## 2026-10-19：actual PM staging与联合death

2026-10-19 actual PM staging与联合death有限验收：18b1e546基底12源接真实canonical PM StageSelf/Handles、Commit admission及ordinary+Boot整组staged死亡；首effect前重核原Acquire/owner/MC/AS/Wait/provider/ledger/source，原Slot投影恢复Move与unpin，真实Objects rollback后核source after，再PM freeze/Term/joint Wait，不新增附件表或真值owner。完整Kernel profiles4413P14原I/3exe/0F0filtered，旧Counter/reasons/shouldpanic/次数保持，仅SC新增2实际PM方法；default-v3/formal-v4按实际cfg/.d有界投影，SC在最终v5与freshNative-v4实际全跑。fresh20calls/Native13、dual原54+1+1/14fixtures/16ELF、strictSYSTEM9九Ready均过，失败谱系保留。仅签Host actual PM与ordinary child原物理尾，PM source/whole-generation物理、真实Native consumer/Namespace/provider/ordinary Guest未闭合。动态ordinary当前CapInvoke/Wait正式入口尚未开放，仍须沿原F2/2.1/第7healthy/owner-client接实际current/typed table/uaccess与terminal责任；下一步直接接原Assembler/MM/StartPrepare→Native PM Receive/Acquire/Stage/Commit及可用只读Namespace→首SYSTEM Guest退出/D90，不穿插非阻塞局部修复。父7/8/F2/DYNAMIC/M1与142勾选保持开放，无新ID。见[实施边界](../../c5-native-application-launch/evidence/20261019-actual-pm-staging-and-death.md)。
