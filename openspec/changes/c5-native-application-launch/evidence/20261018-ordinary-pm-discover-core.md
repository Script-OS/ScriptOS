# 2026-10-18：按原物理槽发现回收目标的 Core

## 范围和不变量

接 [PM-current 授权联合前置](20261018-ordinary-pm-current-foundation.md)，base `b169bf631879617aa29d7fa0ac6b1ea6e8648a79`。只交付 `ORDINARY-PM-DISCOVER-CORE-01`：原 Life ProcessSlot/SlotTombstone 的逐槽投影与本地 canonical Coord 缓存/申请。Native21、PM server、完整 B、健康代主动 progress、DeathJournal/ACK 和 Assembler 持久消费仍待接线；没有新 ABI、owner 表、持久 plan 或全局 cursor。

修改前登记 `target/evidence/m1-20261018/ordinary-pm-discover-core-v1/before.json`，121721B SHA256 `2dab8a587164101e9fc0fb5b733ef0048ad74d7845b9d75a477072907e74ea60`。713 份公开源只变 capability、lifecycle_ordinary_reclaim 及原两份 lifecycle 测试，其他 709 相同。最终源码冻结 `source-final-v1.json` 为 118452B SHA256 `bb0e4edbfff602c8888c8f17d135dc3af58e1a10dd1ac81f7aefbac6e6186658`，patch 为 25607B SHA256 `8343fce4eb46ba92703e332669d63505f0de130786163391ba8a149467b253b4`；与 v2 实测候选逐字相同。agent 不读/hash opaque Source、raw、私钥或 private handoff。

### 原槽投影

`reclaim_termination_at` 只看给定原物理 index 和对应 tombstone，返回 checked 的下一 index/结束和借用原 Term。越界（含 usize::MAX）明确拒绝，不用压缩 iterator.nth；后面槽的漂移不影响当前空槽。Root 保持可见，不能先按 subject 把 actual membership 漂移隐藏。

候选是实际 ExitPending/Reclaiming 中自洽的 Term，或原 finalizer 产生、尚未 ACK 的完整 Completion tombstone。后者核原 Process/Exit/context/AS、槽代次及 Vacant g+1 或 max-generation Retired，并核 finalized、HandleTable/AS closure 和可选 IPC/Device closure 的原身份。ACK 旧 tombstone 保留可读，却不再候选；原后继 Live 占槽也不复活它。bare StartFailed 没有 Term，要经原 declare_exit 后才可选。不复制 1144B CompletionRecord，不另建 frozen phase。

共享 `bound_termination` 从原校验抽出借用版本；旧全表 iterator 仍以原顺序校验并 copied 返回。它改变了已有 reachable caller 的生成结果，因此本轮补了当前 linked Kernel 原资源门。

### 授权与缓存顺序

`acquire_discovered_reclaim_target` 从原 Live caller 取事实，先在同一原物理槽重新投影并比对完整 Term，随后核完整 WorkspaceGeneration 和本地非 BootRoot subject，再进入原 caller publication 表。Term 合法转成同一 exact unACK Completion 可重放；ACK、generation/context 漂移即便已缓存也拒绝。

typed lookup 只认 exact ProcessRef、完整 canonical GrantCeiling 且非 borrow 的 CoordinateReclaim。普通 Process observations 可以共存，不是缓存或 corruption；重复 Coord、额外 rights、deadline/budget/depth/revocation 或 borrow 漂移零效果拒绝。合法缓存返回在容量检查之前；没有缓存才沿原 HandleTable issue。Close 后 unACK 目标可再获得新槽代次的 Coord，但 Discover 不写原 Permit witness，旧 Permit 不被重铸。

这是纯 Life/core 权限边界。后继 Runtime 必须在任何 grant effect 前把 sealed/current PM、actual Root membership ↔ subject、完整 workspace generation 和阶段对应的原物理身份放在同一短 mutation gate 联合校验。ExitPending/Reclaiming 沿原 owner/lease；unACK Completion 的 AS/MC 可能已合法退役，应沿 kernel-minted closure/tombstone 识别终态，不能要求不存在的 live owner，也不能重建 owner registry。本片没有宣称这些实际 Runtime join 已实现。

## 对抗性执行

原两份测试中新增共 8 项，原测试体/ignored/容量均保留：

- canonical cache 与普通 observers 共存，7 类 malformed/duplicate Coord 零效果拒绝，满表仍可精确返回缓存。
- 真实物理 cursor、越界和后续槽漂移；actual StartPrepare→abort 的 bare StartFailed 排除，再经原 declare_exit 得 Term。
- 完整 workspace generation/context 在缓存前复验；Close 后 Discover 新 grant 不刷新旧 Permit witness，且留空余容量排除满表掩盖拒绝。
- 原 World BootRoot freeze 保持 Root 可见，本地 grant 拒绝；原 World child freeze→D130→原 published finalizer 生成真实 unACK Completion，允许 Term→Completion exact cache replay。
- 同一真实 completion 的 10 类身份/计数/tombstone/closure 负控均先于缓存拒绝；原 ACK 后排除、原 allocator 跳过 unACK 并在 ACK 后递增代次复用。
- 原 max-generation process 创建/commit/finalize 到 Retired，unACK 可发现，ACK 后拒绝旧缓存；没有手写正向 Completion。
- 真实两个 target 和原满表，known HandleTableFull 零效果后用 next physical index 到下一已缓存 target；同一 exact 重试仍返回原缓存。这里只证明无状态 core replay，不冒称 PM Unknown 协议执行。

World 仍是原 NoopPublication、Host Objects 与 ScrubbedResidentReceipt seam，未变成实际 Formal PM/current、五页 AS-owned/MC lease 或生产 HS transport。原 Permit fixture 中受控表移交也不宣称执行真实 IPC 或 PM 角色。

## 同源完整验证

所有源码在各运行前后冻结。Host 固定 `RUST_MIN_STACK=33554432`、`CARGO_INCREMENTAL=0`、jobs2、test debug0、test-threads2，无测试过滤。

| 门 | 当前 v2 终态 | 实际保留产物 |
| --- | --- | --- |
| default 完整 lib | 1182 pass、4 原 ignored、0 filtered；16.266s | 44653872B / `c4f432ece5f6556a1f372a198ddc416e45006ac4311fe80402863c9d1aec8dfd` |
| formal-m1 完整 lib | 1563 pass、5 原 ignored、0 filtered；31.724s | 69764528B / `7108d5f85c63ed35de278dbf40ddd6a85955de6b48af386ab1ec299e9ea3dc38` |
| Host 单 C4 no-test | RC0；6.412s | rmeta 9797864B / `3e20cc6cee2970d051d10f8265e874b6dee376b042a3b59d4aa178b7bd9ec03a` |
| pinned nightly 单 C4 RV64 no-test | RC0；10.000s | rmeta 10363269B / `f522e8487d7fc1970bd6e1acdb92444b3d706db7d319e09e757fc9badc8f380f` |
| pinned nightly formal RV64 release lib | RC0；32.371s | 实际 ASM/LLVM 与 stack_sizes/type layouts |

Luna 独立完整 Counter 核 Foundation 的 default1178/formal1560 条旧名单（含完整 ignored reason、3 should-panic 和多重性）全部保留，各恰增 8 条 PASS、删除 0；报告 `inventory-luna-v2.json` 为 14057B SHA256 `4068e4417d335199ccd908e9a91897ba31b38bef11b035b44cf22d7e855565bf`。原 request/receipt/log/actual binary 的 bytes/SHA 及 713 source map 精等。两组 v2 actual 均 Cargo fresh=false；不把只编译或过滤运行当验收。Host C4 原 receipt 不带 exe，另沿实际 stdout 的 compiler-artifact 保留 rmeta 与 `actual-metadata.json` 映射，原 receipt 未改。

v1 完整 default1182/4、formal1563/5 和 RV64 codegen 均已先收终态；随后对抗审查发现可选 IPC/Device closure 身份还应校验，补 v2 与 foreign IPC 负控后重跑上述最终同源门。v1 保留为历史，不与 v2 混用。

### RV64 当前成本边界

ASM 17415773B SHA256 `944cfb72260f28ddad2946e9a5497fa6a95bd87c395aa4af1c31ed331d69a928`；LLVM 58274611B SHA256 `5df19f9aab41b8a0707fb95e715c4594b5dab559de1b06cccd800dfcd637c4ef`。原方法符号 exact pairing 25 个：dynamic AS frame2592→2560、calls29→27、copies4不变；generation_resource_terminations frame5360→5328、calls35→32、copies14不变；其他23事实与原7类 layout 精确相同。stack_sizes records2599→2598。对比 `emitted-comparison-v2.json` 为 3594B SHA256 `2e5d60e9fa43c629ee4afaa6c7c3725ebaa13cdad9c659e1edd9698a79ddc611`。

三个新 Core 方法没有 RV64 caller，实际 ASM/LLVM 未发射；不能记为零成本，后继接线要按真实 caller 重新测量。本局部报告不替代完整调用图或未来 B 成本。

### 当前双 Kernel 原静态资源门

只重编当前 SYSTEM/NORMAL Kernel。原 v8 两侧编译 argv/environment 完整重放，仅 CARGO_TARGET_DIR 换成本机已有 owned cache；实际 dep-info 含原 local profile。原 v8 711 source 与当前恰四源变化，Native/共享依赖源未变；原 13 Native Root ELF、两 local profile 和 Boot ELF 逐份核对原编译 receipt，运行前后稳定。没有重跑完整 producer、Native SP、Source/Manifest/raw 构造，也没有新造 completed。保留输入仍来源 v8，不能称本轮 fresh 整机。

当前 SYSTEM actual3183344B SHA256 `4c9729dfea63004fbb7d1b3ec56b2307d080e7a224a95dca20dd0b7909d30f4d`，25.160s；NORMAL3167776B SHA256 `c23cf14e522f74093cf1374a11ec9f9f86fdd343833b6f8e292a8ddedf88de29`，2.101s；均 fresh=false，SYSTEM 在 NORMAL 覆盖原路径前独立保留。`linked-kernels-v2/receipt.json` 为 12832B SHA256 `07a12009fc26148f598f4cd9d7a9aa62a2a872364ab945901f85f516015af230`。

对上述实际双 Kernel 与未变 v8 Boot 执行 `verify-formal-abi.sh` 完整原580–2456块：原 AWK 正负 fixtures、51 runtime roots、64KiB bootstrap、zero-frame restore、原 linked assembly 断言均通过；checker 输入和工具 resolved 正规目标前后稳定。`resources-v2/receipt.json` 为 8768B SHA256 `4a80e3360a6c2efb1bd076e961c5c08880a021cdb2785be7ff472b83f14fd47c`。两侧全部53名字/数值与 Foundation 精等：bootstrap65456/65296、runtime max248400/507904、restore0、BSS30904320。`resource-comparison-v2.json` 为 667B SHA256 `b002706e5c3d25c4de7e9587e0c3c2e1709d0e867955a139302597d642c75c52`。这里只签当前静态子集，Guest、硬件 Device/Boot/Source transport、F1/F2/M1仍开放。

## 交接与磁盘

源码四文件与本证据、[handoff](../handoff-20261017.md) 构成 Root 六文件冻结，review 四账本按独立 CAS 更新。完成本子项后单独 commit/push。后继先接实际 Runtime B：阶段正确的身份来源、单 gate 授权与 Root 双向 join；新 operation/SDK/真实 caller 就绪再 Native22 硬切。长期 PM custody、Unknown exact retry、健康代 bounded progress、完整 DeathJournal 先接收再 exact ACK、Assembler 持久 consume 各保留原合同。

当前 owned Host/Kernel cache 约488/578MiB、可用约1.4TiB。actual binary/ASM/LLVM、依赖与原 receipts 先保留；测试与 review 结束后仅清理不再使用的 owned Cargo 残留。保留 v8 原产物和 opaque/私钥，不清 active Atlas DB，不宣称编译缓存的 gross 分配量等于净释放。
