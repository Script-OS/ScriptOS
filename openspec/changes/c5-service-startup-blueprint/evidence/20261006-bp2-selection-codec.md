# BP2 configuration/selection v1 codec

## 原任务与实施边界

本片交付原 BP2 2.2 已允许先行的无权威字节合同，见[格式规范](../../../../docs/interfaces/storage-formats/blueprint-selection-v1.0.md)。新增 `shared::blueprint_selection`，只有原 assembler 元数据内的配置/选择数据；未新增 Head、Ref key、selection revision、常驻服务、CAS 状态机或 publication owner。

immutable configuration 使用 `SOSBCF01`/version1/header160，绑定 stable WorkspaceId、configuration revision、原112-byte exact ordinary SYSTEM loader Action Reference、严格升序唯一非零 raw dependencies 与 opaque payload。整份 record 不超过原 RawStore 256 KiB Object ceiling；必须包含 loader source ObjectId，但此必要条件不证明完整 package/source/provenance/provider closure。payload 可为空或使用非 DAG 格式；默认 loader 仍另行消费原 DAG v2。

selection 使用 `SOSBSL01`/version1/128 bytes，绑定非零 StoreId、stable WorkspaceId、next-start 配置容器 ObjectId 与可选 last-usable ObjectId，允许两者相同。两个指针表达不同事实；它们不是当前 loader instance、TargetsReady 或持久收据。原 Ref sequence/operation 负责 CAS/recovery，不另造计数。两个 encoder 在输入和容量预检成功后才改输出，parser 无分配、先核长度再索引。

所选配置 ID 指向整个 immutable 容器，既不同于其中 opaque payload 的 raw ID，也不同于 loader Action source ID。受限 RO view 只覆盖已选 exact payload；本片 parser 没有 mint view。runtime WorkspaceGeneration/loader instance 归原 Start/observation，不存入跨启动保留的配置版本。

## review 修正与固定输入

初版 generic Action Reference 被直接用于所选 loader，正例允许 User(42)。它虽通过当时完整 default lib（236 passed），仍违反 [M1 §2.1](../../../../docs/architecture/lifecycle/m1-runtime-composition.md#21-有限自举seed复用一次性物化) 的 ordinary SYSTEM loader 用途约束。review agent 在运行正式验收/提交前指出该 P2；初版源码、规范与日志保全，不计为最终验收或失败执行。

修正仅在本配置 parser/encoder 限定 System realm，拒绝合法 User loader。新增用例先证明 User(42) reference 本身 canonical，再嵌入合法 workspace9/revision3/dependency source/payload 的 record 后拒绝；encoder 面对足够的193-byte output 也拒绝，原 `0xa5` 全部不变。通用 Native Action Reference 和 User DAG target 合同不改，System realm 仍不能代签 machine grant。初轮 Luna QA 只覆盖结构，最终只读 QA 已复核此用途修正及原边界。

源码/最终 capture 基线为 reviewer docs-only `3d101d6e2c6ef53a4e50ebdb32b99de425fa6fc3`，父为本轮 B1 product `1d48287065dbdd41da51e153fc7d847dd88bee3d`。reviewer 在测试期间只发布三份 B1 审计路径，未改变本片测试输入。最终产品源码：

| 文件 | bytes | SHA-256 |
|---|---:|---|
| `crates/shared/src/blueprint_selection.rs` | 27326 | `355430043d91541f877c899d5cbedd439dbe8a1032bb8b44fb9bf822d8fdebfc` |
| `crates/shared/src/lib.rs`（仅一行模块注册） | 21150 | `3c4752890ba2058b1092a91d15c26aaa6a0c757b366e829dec91d38d868cdb58` |
| `crates/shared/tests/blueprint_selection_codec.rs` | 5232 | `28d3dee4d3c1d2ded3e9ccc4f74cad2e8eaa8bbd30fe242fc25f80481f269607` |

## 最终验证

| 命令 | 结果 |
|---|---|
| stable1.98.1，`cargo test --locked --offline -p shared --lib` | RC=0；237 passed、0 failed、0 ignored |
| 同 toolchain，`cargo test --locked --offline -p shared --lib --features boot-handoff` | RC=0；280 passed、0 failed、0 ignored |
| `cargo test --locked --offline -p shared --features package-format --test blueprint_selection_codec` | RC=0；2 passed、0 failed、0 ignored |
| 两新 Rust 文件 scoped rustfmt、BP2/umbrella OpenSpec strict、diff check | RC=0 |

两个完整 lib 配置包含重复用例，不相加为唯一数。lib 原 module-order 格式债务未扩写，本片只注册一个按字母序放置的模块，不声称整份 lib rustfmt 已通过。argv/control env/toolchain/hash 和全部日志保全：matching RUSTC/RUSTDOC、incremental=0、jobs=2、host RUST_MIN_STACK=67108864。

七个 unit 用例覆盖 independent offset golden/re-encode、SYSTEM loader/empty opaque payload、合法 User loader 单条件拒绝、全部主要非 canonical fields/原 reference 内部拒绝、zero/重复/乱序/缺 loader source 的依赖、最大256 KiB record/超限/畸形计数与短输出、selection None/Some/same ID/无效绑定/不改输出。两个 host integration 用实际原 DAG v2 编码/解析联接 config 与 selection，核两 workspace 的完整配置 ObjectId、payload 内原 exact target 与独立 last-usable 指针；另核非 DAG opaque payload 和 workspace 改动纳入整个 record 的原 raw content identity。参考 ID/声明名为结构夹具，不冒充获批准 SOSWSEL2 source 或 signed package。

## 保全与磁盘

归档保存92个实际 compiler depfile/fixture/Cargo 仓库输入（2919891 bytes）、13份 depfile、三份最终及初版源码、初版规范、完整日志/命令/toolchain、四份新规格/进度快照、六份权威来源、tracked diff 和完整新增源码。39个 external compiler/registry 输入只保留 hash；0 missing/generated，test binaries 仅保留 size/hash。固定归档收据列于下方；本外层收据不纳入归档，避免自引用。

[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-service-startup-blueprint/evidence/20261006-bp2-selection-codec.tar.xz) 为861112 bytes，SHA-256 `83467c7bd277366452602ce1449bf44cc6302e519108455fde33ae1619ed052a`；143个文件成员，含142个 indexed payloads（5152606 bytes）及一份成员索引。全成员 size/hash 读回通过，92个 compiler 仓库输入与四份进度/规格快照逐字节核对当前 checkout。

最终独立 Luna archive QA 为0项发现，核全部成员、92个仓库输入、三份最终源码、四份快照、六份权威来源、各命令日志、SYSTEM-only 修正及清理 receipt；初版236结果没有计入最终验收。提交前 HEAD/index CAS 与全部 compiler 仓库输入仍全等。

本轮独占 target 已清理：161 files、70460373 logical bytes、73838592 allocated bytes，删除 receipt 保全。其他 agent/项目 target 未触碰；宿主可用空间现约26 GiB。

## 仍开放

BP2 2.2 未勾选。正式 assembler Head 仍为 preparation record，本片没有切换持久 consumer、离线写盘或当前 loader snapshot。完整来源批准与 closure、durable domain claims/package references、同 owner metadata CAS/operation recovery、exact RO view、初始管理 grant/current session、必需目标和 last-usable 的真实认证/持久提交、retain/release、BP3/BP5 与 guest 均须继续交付。codec 接受选择字节不证明上述事实，也不提供自动 fallback/retry 或第二 writer。
