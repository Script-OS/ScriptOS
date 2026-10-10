# B1 SYSTEM boot raw bindings 固定提交独立审计

固定实现 `1d48287065dbdd41da51e153fc7d847dd88bee3d`，父提交 `7255b3c79d04d7072844abd24df3de767c439b66`。Root 独立冻结 222 份 Git 输入，共 6383929 bytes；90 份 peer 仓库编译输入与固定 Git 全等。同一个原 topology test 在默认与 `boot-handoff` 两配置各执行一次，均 RC=0、1 passed/0 failed/0 ignored；共两次测试执行、一个不同测试函数。可接受原 B1 2.2/2.3 内这项无权威数据投影；未发现需再次修复的产品缺陷。B1 2.2/2.3/2.5 与 M1 runtime 保持开放。

## 按原 task/spec 核对

合同来自 [B1 tasks](../../c5-normal-workspace-runtime/tasks.md)、[实施计划](../../c5-normal-workspace-runtime/implementation-plan.md)、[D139](../../../../docs/decisions/D139-m1-runtime-composition.md)与 [M1 运行组成](../../../../docs/architecture/lifecycle/m1-runtime-composition.md)。

| 原要求 | 固定实现与核对 | 结论与边界 |
|---|---|---|
| SYSTEM 九根、normal 四根的 Foundation/seed roster 与九个逻辑 raw caller 不混为一张角色表。 | 同一 `M1BootTopologyPolicyProfile` 中定位 SYSTEM Audit/Package/Assembler，分别匹配原 `SystemAudit/SystemPackage/SystemAssembler` policy。Identity/Credential 为普通服务，normal 四个 caller 没有 SYSTEM BootRoot 行。 | 三项是 boot 角色授权视图；九个业务 domain 仍来自原 `M1RawStorePolicyProfile`。 |
| 实际身份取自 machine root profile，不从 enum/tag/表位置或 domain 推导。 | `roles()` 只定位语义位置，实际 `u64 root_role_id` 从同一 SYSTEM `roots()` 读取；domain/mask 从同一 raw policy 读取。 | 默认合成画像为 role `[3,8,11]`、domain `[5,1,4]`，这些值不是新 ABI 或真实 provisioning 证明。 |
| 保持原 boot table 的 canonical numeric role order。 | 原 root constructor 只要求 role 非零且唯一，不要求随 roster 单调；新方法以三次 compare/swap 移动完整原 binding。非序数、非单调 role 产生 `[12,55,83]`，独立 domain `[211,731,509]`、mask `[5,3,9]` 一起排序。 | 不独立排序列、不把 ordinal 当身份；原九域唯一性及 mask canonical 检查保证三项子集形状。 |
| 原授权门在业务查找前消费受认证 caller 与 machine policy。 | 投影使用原 `RawStoreBootDomainBinding[3]`。三个 caller 各遍历十个 operation，经原 `authorize_raw_store_boot_request` 对照 mask；原 generation/workspace、direct/current sender、reply、subject/issuer 门未改。 | 30 组决策是同一测试内断言，不是 30 个独立测试。host 构造合法 envelope 不证明实际 kernel Receive、能力授予或 provider 已消费新投影。 |
| normal 与 SYSTEM 相同 local role 仍须 workspace 隔离。 | 合法 envelope 保持已允许 role=11、op=1、subject/issuer generation=5，仅 workspace 从1改为2，先断言 well-formed，再由原 gate 拒绝。 | 已消除 generation 漂移遮蔽 workspace 拒绝的弱 oracle；本片仍不验收跨 VM transport。 |
| ordinary SYSTEM 与 User 不能借 boot 角色获得 raw 权。 | 两负例均保持 SYSTEM workspace；ordinary System 的 role/package instance=8、generation=5，User 也先断言合法形状，再被原 boot gate 拒绝。 | 普通服务的实际 machine grant/issuer、User admission 与 normal 导出授权须在原消费者完成；拒绝 boot 路径不等于普通路径已交付。 |
| 数据投影不引入新 source owner、authority 或持久格式。 | 只增加原 topology 的只读方法及原测试断言，返回已有三行数组；没有新增 profile 字段、第二 domain registry 或 wire/Ready 变化。 | 方法位于 feature gate 外，默认配置实际编译和执行；`boot-handoff` 下原 v3 golden 仍成立，digest preimage 未改。 |
| 无环构建先有局部编译输入，后绑定实际 kernel revision/pair。 | 该方法接收包含最终 kernel approval 字段的完整 topology；类型本身只核结构和 policy 值，不认证真实 ELF。现有 `emit_m1_local_kernel_source` 明确排除最终 revision/pair/topology digest。 | 新投影仅作最终画像的后置对账数据，不能回写为 pre-ELF 依赖。真实生产链仍需同一 provisioning 对实际工件和最终字段逐项核对。 |
| B1 的九 caller、Ready、资源和启动 consumer 必须共同闭合。 | 固定 runtime 仍按 `c4-memory-import` 选择 C3 空表或 C4 四表，并将同一表用于原 authorization、stream metadata 与 Ready；raw package builder 仅接受相应 C3/C4 Ready/staging 形状。 | 此处没有新 M1 consumer。不能仅切常量或把三行投影算完整 B1、raw sink 可用或 ordinary launch。 |

固定提交共六路径：一个 Rust 产品/测试文件、三份进度文档及 peer 收据/归档；未扩大 B1 scope 或勾选原开放任务。

## 固定输入与执行

Root 从固定 Git 取得完整 shared crate、真实 workspace manifests/metadata target paths、全部 90 份 peer repository inputs 与原任务/架构合同；未改写 Cargo manifest 或用 stub 替代原 target。每个声明输入保存 Git blob/mode/bytes/SHA，归一化 `100644/100755` 为 `0644/0755`，执行前后全部不变。90 份 peer 输入合计 2887304 bytes，逐项从 peer `inputs/<repository_path>` 与固定 Git 对照。

stable aarch64-apple-darwin 1.98.1，matching RUSTC/RUSTDOC、`--locked --offline`、incremental=0、jobs=2、64 MiB host test stack；去除继承 `SCRIPTOS_*` 与可能覆盖指定编译配置的 wrapper/flags/target 环境。实际命令为：

```text
cargo test -p shared --locked --offline --lib boot_policy::tests::m1_boot_topology_validates_stages_and_kernel_revisions -- --exact --nocapture
cargo test -p shared --locked --offline --lib --features boot-handoff boot_policy::tests::m1_boot_topology_validates_stages_and_kernel_revisions -- --exact --nocapture
```

两次各 1 passed，分别 229/272 filtered out；Root 没有执行其他 lib 用例或全 shared targets。合成 root profile、kernel digest 与 envelope 用于 host 值层/门行为测试，没有真实 M1 raw ELF、签名/raw 写入、cross、formal 或 QEMU 执行。Root 产品编辑与受保护启动私钥访问均为0。

实施方[固定收据](../../c5-normal-workspace-runtime/evidence/20261006-b1-system-boot-raw-bindings.md)对应最终两套完整 **lib** 测试：默认230 passed、`boot-handoff`273 passed，均0 failed/ignored、RC=0。两配置重复部分用例，不相加为唯一测试数；preliminary 两次通过也不加入最终计数。scoped rustfmt、B1/umbrella strict、tracked diff 四门为 RC=0，不能推称全仓格式或 formal 通过。

## 证据与失败边界

初始 WIP 与收紧负例后的 WIP 分开保留。Root 先发现 normal 负例同时改变 workspace 与 generation，原 gate 可能先因 generation 拒绝；修改测试 oracle 后才作本次固定执行。产品授权门本身未发现错误，Root 未执行旧 oracle。peer 则保留 preliminary/final 四次实际 RC=0、各自源码和完整日志；没有把旧输入与最终输入混作一次测试。

peer 归档802688 bytes，SHA-256 `48f79612d164d3d0f1f5da16b205e66a4b43bdead949cccf2881f7df39095622`，127 普通成员、126 payload 共5012391 bytes。实际索引是 `members.json` 与 `input-index.json`，无声明 mode；全成员安全路径/bytes/hash、90 fixed Git joins、最终 Rust snapshot 和三份进度快照核对。Root 最初元数据探测沿用前包的索引名称得到 KeyError，随后按本包实际 schema 修正，发生在 fixed runner 执行前，不计作 Cargo 或产品失败。QA 规则的初轮误报与修正也分开保留。39 条 external compiler/registry inputs 仅保留 hash，generated-retained=0、missing 列表为空；这些事实不证明完整 hermetic 编译闭包或外部源码 bytes。

Root 另外保留前一固定提交的九路径消费者盘点，并将其中六个 runtime/product 源与本次固定 Git 再次核对全等；两份原 B1 进度文档的变化单独记录。盘点只说明这些具体入口，不能推断全仓消费者缺失或完整调用图。

原日志、输入、逐项核对、历史 oracle、消费者接点及清理收据见[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-system-boot-raw-bindings-fixed-20261006-manifest.json)与[证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-system-boot-raw-bindings-fixed-20261006.tar.gz)。先归档回读再删除本轮 Root 独占 temp/Cargo，未清理 peer 或共享缓存；peer 自己的130文件、46015353 logical bytes 清理按原收据核对。

## 继续原 B1

现有 `RawStoreObjectPutStreamTable::new` 从 boot binding 取 domain，并要求 binding count 不超过 SLOTS；原服务 owner 同时持有对应 staging。后续只将三项接给 boot authorizer，仍不足以给 Identity/Credential 与 normal 四域建立业务状态。原九域机器策略必须统一驱动实际业务域槽、操作批准与实测 staging/页数预算，不能再造第二 registry 或伪 BootRoot role。

继续同一 provisioning 的 pre-ELF 机器值、实际 raw ELF/初始 grants/Ready、完整九/四根和两 kernel、最终 topology/source/provenance 对账，再由原 HiveBase/local kernel 消费 source lease/private handoff、Foundation/seed 分类及失败回收。ordinary/normal caller 的实际 grant/transport 与 F1 source 批准/强保留随后共同闭合，沿原 F2/BP3 消费者验收普通 loader、登录、shell 和 exact `/app`/direct `/deps` 多版本运行及退出资源对账。当前不新增平行项目，也不提高旧 formal 债务基线。
