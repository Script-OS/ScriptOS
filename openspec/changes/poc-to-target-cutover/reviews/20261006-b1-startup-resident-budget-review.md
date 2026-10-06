# B1 启动后 heap 与原 resident 预算审计

固定源码：`b2f620b3cc0459c35ad75afe58c9bc30b0004f2f`。本片继续原 B1 2.3 资源 freeze 审计，只读取固定 Git 源码与已发布九根制品中的 plan/facts，没有产品修改、Cargo、guest 或私钥读取。当前 compiler 工作树不作为本片证据。

原 initial-root 预检正确计算了静态用量，但它不能代替启动到 Ready 的预算。新增确定结论是：在此前实际 Package plan 下，即使 catalog 很小，原 256 页 per-root resident fixture 也不足以完成 Package 的三块必需分配。这个结论补充现有资源项；不能将其描述成已经批准的完整 M1 机器发生 guest 故障。

Package 原入口先保留 catalog，再同时分配 156000B winner record 与 65536B mapping scratch，之后才释放两块 scratch、发布 Ready。allocator 页为 64KiB；这三块至少分别需要 1、3、1 个独占 allocator 页，折合 80 个 4KiB Preserve 页。catalog 所在小对象页不能装入两个 large spans。此前实际 Package plan 已占 177 resident 页，因此最低 demand 是 `177 + 80 = 257`。MM 原 Commit gate 使用 `boot_resident + runtime_preserve + requested_pages` 核 child resident limit，256 会拒绝这个需求；其他隐含分配只会使下界更高。若无其他分配，第三块 mapping scratch 的 Commit 将从 241 推到 257，Ready 尚未发生。旧256只来自[测试 emitter fixture](/Users/lordcasser/workspace/projects/ScriptOS/crates/packaging/src/m1_system_boot_tests.rs:444)，本片没有把它当成最终机器批准值。

依据为 [Package 分配顺序](/Users/lordcasser/workspace/projects/ScriptOS/crates/system-services/src/bin/package.rs:254)、[scratch 同时存活](/Users/lordcasser/workspace/projects/ScriptOS/crates/system-services/src/bin/package.rs:301)、[large span](/Users/lordcasser/workspace/projects/ScriptOS/crates/mem/src/lib.rs:675)、[MM child demand gate](/Users/lordcasser/workspace/projects/ScriptOS/crates/system-services/src/mm_registry_anonymous.rs:434)。行号与全文均按固定 Git 保存；以后工作树变更不改变本片证据。

原 NativeHeap 的 2MiB 是虚拟 arena 容量。ReserveAnonymous 不提交全部 backing；首次 allocation 不足时才以 allocator 页为单位发送 CommitAnonymous，完成后才暴露指针。Package 释放 scratch 只调用 dealloc，没有 entry 中的显式 Decommit，因此已提交的空页继续供这个 heap 重用。Assembler 使用 3 个 allocator 页，最大 catalog scratch 154532B 正好需要这 3 页；其原成功路径在 Ready 前依次 dealloc、Decommit(0,3)、Release 并确认 released。因此不能把 Package 的完整 512 页虚拟容量直接加到初始 resident，也不能把 Assembler 的 48 页当作永久使用量。

依据为 [NativeHeap reserve/commit](/Users/lordcasser/workspace/projects/ScriptOS/crates/runtime-native/src/heap.rs:105)、[页粒度转换](/Users/lordcasser/workspace/projects/ScriptOS/crates/runtime-native/src/heap.rs:296)、[Assembler 释放路径](/Users/lordcasser/workspace/projects/ScriptOS/crates/system-services/src/bin/assembler.rs:193)。Package D90 与后续 verifier/request 分配的完整峰值仍需原资源项共同验收。

独立 LE 回读九份 plan 再次得到 1908 virtual、1606 Preserve、1890 resident 页。原 materializer 逐 root、mapping、page 预留唯一 resident slot，D115 明确不做 boot object dedup；这部分不能通过猜测 image sharing 减少。九份 plan 共 54 mappings，对应 54 个 MM MemoryObjects；这不是 source bundle 的 36 个对象。制品 facts 中有 6 个 BulkWindow profiles。按原 C4 import schema：

`(38 + 9×22 + 54×55 + 1890×27 + 6×19)×8 = 434800B`

临时 transport 为 107 页，初始 semantic+transport 为 1997 页，低于原 2048-slot arena。这个计算仅证明相同制品的容量投影，未执行实际 materialization/import，也没有批准真实物理机器资源。

MM Ready composite 必须先完成整个 transport 的 PTE close、fence、scrub 与 recycle，再激活 MemoryControl、发布 Ready。Package 的原直接依赖是 Audit/Raw，二者均有 MM Ready 祖先；Assembler 依赖 Package。因此后来 heap 不与这 107 页 import transport同时承诺。PTE 关闭而尚未 scrub 的 transport 仍保留 slot，不能提前当作空闲。依据为 [原 MM Ready composite](/Users/lordcasser/workspace/projects/ScriptOS/crates/sos-kernel/src/boot_materializer.rs:6098)、[closed 后才发布](/Users/lordcasser/workspace/projects/ScriptOS/crates/sos-kernel/src/boot_materializer.rs:6250)、[StartAfter gate](/Users/lordcasser/workspace/projects/ScriptOS/crates/sos-kernel/src/boot_generation_ledger.rs:3681)。

在同一静态 plan 基线下，以下只是显式分配的条件下界，未计完整服务内部/后续请求分配，也未证明这些 catalog 已获得最终机器批准：

| Catalog 长度 | Package 必需 heap 提交页 | Package 初始+heap | SYSTEM 初始+Package+Assembler48 | 对2048-slot余量 |
| --- | ---: | ---: | ---: | ---: |
| 146B 测试 binding | 80 | 257 | 2018 | 30 |
| 268B 长度示例 | 80 | 257 | 2018 | 30 |
| codec 最大154532B | 112 | 289 | 2050 | -2 |

146B 来自九根测试中的 CatalogBinding。Luna metadata inventory 另找到归档内268B catalog成员，但成员长度不证明它是上述工件实际绑定的 catalog；本片把268B明确作为长度示例。最大 codec 下界2050说明正式 provisioning 必须明确 catalog/恢复输入、同时存活 demand 与 admitted allocator容量，不能仅修 per-root static plan 上限后宣告物理预算通过。

内核原 Preserve Prepare 先实际预留 resident slots 与 VM leaf metadata，任一页失败会回退已预留前缀，再返回容量错误；它不是靠 free-count snapshot承诺，尚未发现“Commit成功后普通fault再缺metadata”的缺陷。依据为 [原 Preserve preflight](/Users/lordcasser/workspace/projects/ScriptOS/crates/sos-kernel/src/lifecycle_anonymous.rs:373)。长期容量核定须继续包含 boot Wired、page tables/kernel、workspace/frame extent、未关闭 lease、quarantine与恢复成本；本片只精化当前可确定的 child/arena需求。

OpenSpec 交付仍属于原 B1 2.3：正式唯一 provisioning 应从实际9/4制品、Catalog/恢复上界、allocator粒度与原 Ready生命周期推导 startup需求；同时闭合 child ceiling、workspace/physical预算和原 resident arena保证。验收应覆盖静态 plan可容纳而 Package第三块 scratch不够的反例、精确startup边界、最大已批准输入、MM transport已回收/未完成 scrub、Assembler尚存活/已释放，以及余量供普通 app 的 Commit/释放。不能盲提高数组/fixture上限、累加所有 child ceilings或新增 resident owner；当前 local-compiler slice与完整2.2/2.3/2.5均不因此勾选。

证据：Root [固定事实与推导](/Users/lordcasser/workspace/projects/ScriptOS/target/os-review-20261006/b1-resident-runtime-budget-review/root-fixed-facts.json)含19份固定源码的 Git blob、全文 hash和行文本，共2624196B；只读脚本 [read-fixed-facts.py](/Users/lordcasser/workspace/projects/ScriptOS/target/os-review-20261006/b1-resident-runtime-budget-review/read-fixed-facts.py)保留解码与算术。选取的18个 plan/facts payload逐项与原归档payload manifest核大小/hash；原归档6343220B，SHA256 `7e59a7fa166bec9634857dce00ba8cc223a374b8add8ae6597399f441bd205c5`。没有新 ELF 构建或全归档运行复验。

Luna [独立QA](/Users/lordcasser/workspace/projects/ScriptOS/target/os-review-20261006/b1-resident-runtime-budget-review/luna-inventory/root-budget-qa.json)13项全部通过，重新核十九源/Git、引用、九plan、schema算术与推导边界；首次checker的两项措辞/token期望错误记录在最终JSON，不是产品测试失败。实现线程已将 `2.3-resource-startup` 登记为原B1 Pending；当前compiler修复不包含资源实现。

[固定证据包](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/poc-to-target-cutover/evidence/b1-startup-resident-budget-20261006.tar.gz)508996B，SHA256 `7129ae56c6d662a31a1c5a0412219539c53497d7958231bc82ec3d41d244e2ec`；44普通成员、43indexed payload、2769100 payload B，打包后全部成员逐字节回读相等。包只索引本片固定源码、选取的plan/facts、脚本、事实与QA，payload清单不自索引；不含report/外部清单、ELF/raw、Cargo target或key。Root没有产生新的Cargo残留，无需清理他人的构建目录。
