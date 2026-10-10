# BP2 configuration/selection codec 固定提交独立审计

固定实现 `3980e6bf9661e649d04c1264e660a8e8798fd2ea`，父提交 `3d101d6e2c6ef53a4e50ebdb32b99de425fa6fc3`。Root 按原 BP2 2.2、D139 与 M1 运行组成核对 12 项合同，冻结 227 份 Git 输入，共 6358801 bytes；92 份 peer repository 编译输入与固定 Git 全等。独立执行新模块 7 项 unit 和现有 2 项 DAG/config/selection integration，共 9 个不同测试，全部 RC=0、0 failed/ignored；另一个 `--no-default-features` check 为 RC=0。可接受本片无权威 codec；初版允许 User loader 的 P2 已在原 BP2 范围修复，未发现本片仍须修正的产品缺陷。原 BP2 2.2、BP3–BP5 与实际启动/登录/shell/app-deps 继续开放。

## 按原 task/spec 核对

合同来自 [原 BP2 tasks](../../c5-service-startup-blueprint/tasks.md)、[实施计划](../../c5-service-startup-blueprint/implementation-plan.md)、[新配置/选择格式](../../../../docs/interfaces/storage-formats/blueprint-selection-v1.0.md)、[loader 入口](../../../../docs/interfaces/service-protocols/workspace-loader-v1.0.md)、[D139](../../../../docs/decisions/D139-m1-runtime-composition.md)与 [M1 运行组成](../../../../docs/architecture/lifecycle/m1-runtime-composition.md)。

| 原要求 | 固定实现与核对 | 结论与边界 |
|---|---|---|
| 不可变配置 canonical 且受原 Object ceiling 限制。 | `SOSBCF01` v1/header160；先核160–256KiB及 exact total，再以 checked count×32/header+dependencies+payload 算边界，reserved 必须为0，无尾随字节。 | 原256KiB ceiling，不分配或读取越界；最大/超限/畸形计数原测试通过。 |
| 所选 loader 在 User admission 前使用 ordinary SYSTEM launch。 | 同一112-byte Native Action Reference 加本用途 System-only parser/encoder 门；合法 User(42) 本身先往返成功，再嵌入其他条件合法的193-byte record被拒绝。 | 修复初版 P2；encoder 面对足够193-byte输出仍拒绝且全部保持 `0xa5`。System声明仍不是machine grant。 |
| 通用 Action 引用与 User DAG 目标不受该用途约束扩写。 | 原 `native_action.rs` 与 `service_blueprint.rs` 固定 Git 与父提交全等。 | User服务仍由原Identity admission批准；不通过选loader回写泛用realm语义。 |
| exact loader 输入不可用派生摘要或host序号替代。 | config复用 source ObjectId/realm/声明名，稳定WorkspaceId与config revision均非零。 | 容器没有复制PackageRevision或instance ordinal；完整SOSWSEL2来源、原checked composition与LoadPlan批准仍归原owner。 |
| 必要依赖结构 canonical。 | 非零、严格字节升序、唯一32-byte raw IDs；必须包含loader source，object_at先核parsed count。 | 声明列表是必要结构，不证明完整source/package/provenance/provider闭包或递归retain。 |
| loader格式无关且只读入口受限。 | opaque payload可为空，原integration分别往返DAG v2及非DAG配置。 | parser不铸造Buffer view；实际只读映射、摘要/长度/revision与instance绑定仍由BP2/BP3 owner完成。 |
| next-start指向整个不可变config容器。 | integration使用原Raw Object digest domain计算整个record ID，分别与payload raw ID、loader source ID、旧config ID区分。 | 两workspace均覆盖；结构夹具不是获批准source或实际durable ObjectPut。 |
| 同owner分别保存next-start与last-usable。 | `SOSBSL01` v1固定128B；nonzero next ID、可选last ID，零last为None，允许相同；reserved为零。 | 没有新Head/Ref key/selection revision/daemon/publisher或自动fallback；真实同owner CAS尚未实现。 |
| 持久作用域与运行代际不混淆。 | selection绑定nonzero StoreId/stable WorkspaceId，config绑定stable WorkspaceId/revision。 | 使用前仍须核实际session Store、独立批准workspace、所选config raw ID/workspace；generation/instance/report sequence归Start/observation。 |
| 输入错误不得留下部分输出。 | 两encoder的语义、依赖、长度与输出容量预检均在fill/copy前；parser最小长度先于header索引，依赖/载荷算法checked。 | 原短输入/短输出/overflow/zero/排序/引用形状负例实际通过；selection Some(zero)编码拒绝，解析全零last代表None。 |
| durable claims、管理、目标事实和release依原owner。 | 新格式/任务明确原ObjectPut domain claim、完整闭包、Ref CAS/operation recovery、管理grant/current session、exact loader必需目标报告与last-usable提交条件。 | 本片不执行这些权威操作；ReleaseObject不扫描嵌套record依赖，真实owner须显式保留配置/选择/live/readers所需闭包。 |
| 当前preparation Head不能算BP2运行选择。 | 原正式assembler入口、prepare与raw恢复/持久路径固定Git全等；仍返回PersistedPreparation，完成pre-Ready preparation后发布旧Ready/idle。 | 只交付共享codec/module注册/现有integration及规格计划/证据；tasks2.2仍未勾选，未接真实loader launch或RO view。 |

固定实现九路径：新共享模块、一行lib注册、新shared integration、格式文档、BP2 tasks/plan、umbrella plan及peer收据/归档。没有新增第二owner或把架构债务混入codec；不存在后向兼容分支。

## 固定输入与执行

完整shared crate、原workspace manifests/metadata targets、全部92份peer repository inputs及原BP2/runtime合同均从固定Git取出；不改Cargo manifests，不用stub替代真实target。每个声明输入保存mode/blob/bytes/SHA，执行前后全部不变。peer仓库输入2919891 bytes，逐项与归档 `inputs/<repository_path>` 和固定Git对照；3份final-tested源码、4份新规格/计划snapshots另作fixed回读。

stable aarch64-apple-darwin 1.98.1，matching RUSTC/RUSTDOC、locked/offline、incremental=0、jobs=2、64MiB host stack；去除继承SCRIPTOS_*及wrapper/flags/target覆盖。实际Root命令：

```text
cargo test -p shared --locked --offline --lib blueprint_selection::tests:: -- --nocapture
cargo test -p shared --locked --offline --features package-format --test blueprint_selection_codec -- --nocapture
cargo check -p shared --locked --offline --no-default-features
```

前两命令各7、2 passed；9个不同test function，不把table loop断言算成测试。check证明此固定crate在host、非test、无默认feature下的no_std编译，未证明ScriptOS ELF或真实运行。Root不新增测试或修改产品，受保护启动私钥访问0；本片Root正式cross/formal/QEMU、签名/raw写入均0。

peer [最终收据](../../c5-service-startup-blueprint/evidence/20261006-bp2-selection-codec.md)记录完整default lib237、boot-handoff lib280、integration2，均RC=0/0failed/ignored。两lib集合有重复，不相加为唯一数；初版default236单独保留，不加入最终计数。scoped两新Rust文件rustfmt、BP2/umbrella OpenSpec strict、diff四门RC=0，不冒称整份lib格式债务已修复或formal通过。

## 审计发现、证据和消费者边界

Root在正式验收/提交前发现初版使用泛用Action引用并明确允许User loader，违反M1 §2.1启动前ordinary SYSTEM用途。先在原BP2 spec/tasks记录System-only约束，再由实施方只修改本用途的parser/encoder和负例。Root保存初版4文件与原权威M1来源；实施方另保存初版源码/规范及实际通过的default236日志。该缺陷是已确认源码/spec冲突，没有实际失败测试；Root没有执行初版。修复后测试的合法User引用、workspace9/revision3/source依赖/payload和输出容量都保持合法，拒绝只由所选loader realm产生。

peer归档861112 bytes，SHA-256 `83467c7bd277366452602ce1449bf44cc6302e519108455fde33ae1619ed052a`；143普通成员、142 indexed payloads/5152606 bytes。独立QA核安全路径、每成员bytes/hash、13depfiles、实际命令stdout/RC、snapshot及初版/最终分隔。首轮RootQA明确是provisional worktree，随后全部92repository及3final源码/4spec-plan项与fixedGit回读，未把WIP当固定提交。39external compiler/registry inputs为hash-only、generated-retained=0、missing列表为空；不据此声称全闭包hermetic。test-binaries只有元数据，没有保存/读取二进制内容。

限定8文件消费者盘点来自父提交，已与fixedGit逐项核mode/bytes/hash全等；加原DAG文件共9条限定路径。原RawStore claim路径核exact domain-local object key，不能从嵌套配置解析完整closure。现有assembler恢复/写入Head仍是PreparationRecord，具体入口没有消费blueprint_selection。只对这几个文件成立，不推断全仓无consumer或完整call graph。Atlas scoped locator的prepare_inputs仍为旧line202/3窗口signature；当前Git为line196/2窗口，只用其定位，不用陈旧结构结果代替当前source事实。

输入、原日志/argv、12行核对、历史P2、消费者盘点和清理收据见[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/bp2-selection-codec-fixed-20261006-manifest.json)与[证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/bp2-selection-codec-fixed-20261006.tar.gz)。先归档回读，再仅删除Root本次独占temp/Cargo；不碰peer或共享缓存。peer自己161files/70460373logicalB清理按其原收据核对。

## 继续原BP2与启动闭环

继续原BP2同一assembler的实际选择恢复/发布、独立checked source和完整闭包、durable原domain claims/package引用、同owner CAS/原operation恢复、受限RO view与管理grant；以exact loader instance/必需目标原Ready事实提交last-usable并保持旧可用/live/readers引用。F1批准来源与F2真实ordinary SYSTEM launch、B1真实seed和B3/B4双VM接线随后交原BP3–BP5。codec通过不关闭这些任务，也不能宣称OS已可登录、进入shell或运行exact `/app`/direct `/deps` 多版本普通应用。
