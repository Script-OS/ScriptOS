# F5 host Native placement 修复独立复验

固定产品提交：`3f6dfe8b5f7f8511f755d74fd2ae6d4593fa8739`。本轮通过局部 API/失败边界/实际 checked ELF corpus 复验，未确认新增产品缺陷。[原立方扫描发现](20261005-native-closure-geometry-review.md)的 host API 部分已修复；[F5 tasks 3.1](../../c5-native-application-launch/tasks.md)仍开放，实际 ordinary loader、MM Prepared、guest 和资源/截止时间合同尚未验收。

本轮仅新增 review、[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f5-native-placement-20261005-manifest.json)与[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f5-native-placement-20261005.tar.gz)。固定规格与实现方证据为 [recipe 合同](../../../../docs/interfaces/storage-formats/native-load-recipe-v1.0.md)、[implementation plan](../../c5-native-application-launch/implementation-plan.md)、[共同 assembly/launch 设计](../assembly-identity-design.md)和[局部交付](../../c5-native-application-launch/evidence/20261005-f5-native-placement.md)。不改产品、不引入新 owner/cache/quota，也不勾选 runtime 任务。

## 逐项核对

| 原 3.1 要求/边界 | 固定实现及周边代码 | 本轮核验 |
|---|---|---|
| 在任何成员输出前检查同一完整 closure/bases | `packaging/src/native_load_plan.rs:257–283` 的 `place` 核完整数量、所有 checked end/LOAD alignment 及全部区间对 | 六种地址顺序的 exact 相邻区间均接受；empty/short/long、每成员 misalignment、已对齐 end overflow、所有有序成员对的重叠均拒绝，输出不变 |
| 后续成员不能换 plan 或 bases，避免删掉重复检查后接受不同布局 | `NativeLoadPlacement` 私有字段借用 exact `NativeLoadPlan` 和 `&[u64]`；没有复制另一份表、公开构造或旧 API fallback | 指针核对同一对象/数组；两份不同 bases 的同时视图分别正确物化，原 projection/digest 不变；实际 doctest 因借用冲突 E0502 拒绝修改 bases |
| 保留 recipe/provider/binding/relocation 与 output 失败边界 | 新视图 `materialize` 仅选成员、按既有 provider ordinal 收集 recipes/bases，调用原 recipe；`package-native-core/src/native_load.rs:480–537` 未修改 | recipe 的 provider 数量、容量、direct placement、symbol binding 和 relocation 加法仍先于写入。所有既有 Native closure corpus 通过，Root 每成员短输出/非法 member 后复验同一视图 |
| 与实际 immutable closure/布局共同核对，保留循环和字节相同但身份不同的成员语义 | `NativeLoadPlan::check` 从 checked deployment 固定 recipes/provider/relocation；其字段私有，placement 借用同一 plan | 实际签名 fixture admission、Dependency/Namespace/Capability/Deployment checker 和 relocation oracle 全链 host corpus；相同 ELF 的不同 member 仍拒绝 overlap，已有 cycle/relabel 语料通过 |
| 消除逐 member 的完整闭包扫描，用实际规模观测，而不削减 quota | 整组扫描移至每批一次 `place`，member 方法没有完整 members 的扫描；原 direct-provider 局部检查和 Vec 分配仍保留 | 整组区间比较为 `N(N−1)/2`，不再是每批 `N²(N−1)/2`。4/8/16/32/64 实际闭包逐字对照及含每批 place 的观测通过 |
| 实际 ordinary loader/MM Prepared 的资源、提交、回收与截止时间验收 | 本片仅更改 host plan API 和对应 corpus | 尚未交付；不能由 API 借用或 host 时间证明 runtime authority、安装/seal/StartCommit 或 4096 成员可部署 |

借用视图没有扩大权限或产生缓存有效性来源。`source_assembly_content`、target、related selection、namespace/code/relocation projection 仍由原 checked plan 固定；place 不改变 `SOSNLDP1` 或其 content digest。静态库代码通过 Rust 不可变借用保持 plan/bases，运行时 immutable Assembly 授权来源仍须由原 consumer 闭合。

## 独立执行与拒绝语料

从固定 Git 提取 639 个源码/构建输入，只有 integration corpus 文件末尾追加一个 Root test。三条命令前后核全部 bytes/Git mode 与该 exact overlay；生产实现不替换。命令均 `--locked --offline`，独占 Cargo target、`CARGO_INCREMENTAL=0`、test debug info 为 0、`RUST_MIN_STACK=33554432`。这些是 host 测试配置，不是 guest 栈预算。

| 本轮执行 | 结果 |
|---|---|
| `packaging --test native_code_closure_corpus -- --nocapture` | 8 passed、1 ignored、0 filtered |
| 同 test target 的 scaled actual closure，`--ignored --exact --nocapture` | 1 passed、8 filtered |
| `packaging --doc NativeLoadPlacement -- --nocapture` | 1 compile-fail case passed；stderr 明确为 E0502 |

共 9 个 integration test 函数和 1 个 doctest case；其中 Root 新增 1 个函数，既有 7 个 corpus 函数、1 个 scale 函数及 doctest 各执行一次。没有 full suite、release、cross/signing 或 QEMU；实现方执行数独立核验，不混入本轮计数。

Root 语料以现有 E/P/P 签名 ELF fixtures 经过实际 checker 构建三成员 plan：

- 6 行正向：遍历全部成员地址顺序，按各自 image bytes 紧邻放置，不插 padding；每行全部三成员通过 relocation oracle、recipe 字节对照和尾部 sentinel。
- 15 行 geometry 拒绝：3 个数量错误、每成员各 1 个 misalignment 与 1 个已对齐 checked end overflow、6 个有序 distinct-member overlap。只请求 member 0 的输出，证明后续未请求成员仍在整组 gate 中核对。两份 P ELF 字节相同，仍按不同 member 拒绝重叠。
- 8 行 member 拒绝：各成员 zero/size−1 output 共 6 行，加 member 3/u16::MAX 两行。失败 buffer 与初始值全等；每次随后用同一视图复验全部三成员，包括原失败 member。
- 1 行稳定性：同一 plan 的两份不同 immutable bases 视图同时使用，各自 relocation 正确；plan projection 与 content digest 前后相同。

这些是 host unsealed templates，未映射或执行 native bytes。成员失败的 buffer 不变及视图可继续使用，不能代替真实 MM Prepared/Start 事务的回滚或资源证明。

## 实际规模观测

重跑实现方新增的 scale test，以现有 CE/CA/CB 签名 ELF fixtures 构造 checked 4–64 成员闭包并含依赖环。先逐 member 对照 recipe、relocation oracle 和 sentinel；每规模三次，每次 100 批，每批重新 place 一次，再物化所有成员。以下中位数来自本轮无优化 host test profile；时间不设断言。

| members | image bytes | 原整组比较/批 | 当前整组比较/批 | 本轮 μs/批 |
|---:|---:|---:|---:|---:|
| 4 | 53248 | 24 | 6 | 4.513 |
| 8 | 102400 | 224 | 28 | 8.275 |
| 16 | 200704 | 1920 | 120 | 16.807 |
| 32 | 397312 | 15872 | 496 | 34.078 |
| 64 | 790528 | 129024 | 2016 | 71.651 |

比较次数按实际调用边界和源码扫描推导，不是机器指令采样。总成本还包括 recipe/provider/relocation 局部比较、Vec 构造和字节物化。本轮没有同时执行旧 API，不能从不同执行/配置的历史时间计算精确收益；`MAX_CODE_MEMBERS=4096` 仍只是结构上限，本轮最多检查 64，不证明 runtime 页/槽/栈/CPU/deadline 预算。

## 证据与剩余门

实现方 79988-byte 归档 SHA-256 `70170c84ac949c4cd727456d990eea6d185767286022c0fcc10c9d477018dee5` 的 18 个成员、54 个固定 Git 输入、执行日志与 receipt 已独立核验。其完整 packaging 32 targets/367 passed/12 ignored、doc 1、scale debug/release 各 1 属实现方执行。它保留了一次缺少参数分隔的命令失败（0 tests），并未归为产品问题；本轮三命令均首次通过。已有 warnings 原样保留。

为避免再次复制相同依赖源码，归档复用已发布 [MM 固定源码归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-mm-local-contract-20261005.tar.gz) 中的 637 个不变文件，只另存本提交两个 Rust delta 和本轮固定 spec/证据。manifest 固定父归档 SHA 和逐文件来源，并对重建后的全部 639 文件与本提交 Git bytes/mode 对账；保留 scratch overlay、原始 stdout/stderr、逐行观察、时序及验证脚本。

原 F5 3.1 的实际 consumer 必须从同一 immutable closure 和 MM Prepared layout 生成这批 bases，在成员物化、安装/seal、StartCommit、失败回收和预算门共同核对；本次视图不是其 runtime authority。F1/F2 的 ordinary SYSTEM 主体、assembler 主链、B1 完整 machine/kernel/handoff、登录/shell/`/app`/`/deps` guest 验收都仍按各自原任务推进。本轮无新增确认缺陷，不拆出重复项目。

独占 frozen/target 在归档读回、最终 QA 及发布核验后清理；小证据保留，共享和其它 agent 目录不动。
