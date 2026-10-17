# 2026-10-17：同一 Runtime 的 ordinary 物理释放尾

基底 `79633b6b1405aab32294b92a8f0c6e2be36515a0`。仅扩展两个 test 源，补 handoff 第 7 项的同 owner namespace 机制；M1 和真实 PM completion 交付仍未完成。

## 同一原 owner 的执行链

原 `build_runtime_ordinary_child_for_test` 返回 FnOnce() 保持原类型。闭包只捕获原 stable raw target、原 fact/key/AS/五页与原两个 Rc/HS adapter，实际调用才重新短投影 Life/MC/resident/objects；builder 的 mut 引用不跨越后续 D90/IPC/D130。原 raw guard 在 init 前 into_raw、成功后才运行原 Storage Drop 的合同保持。调用须 allocation 存活、独占 inactive gate、同 process/exit/AS 的真实 D130 已绑定；旧调用者只 drop 闭包时仍仅释放有限 Host adapter ownership。

扩展原两个 Runtime 测试的尾部，原 roster/ignored 不变：

- IPC sticky 零 Endpoint 与真实 pending Invocation 两场景，延续前片真实 typed IPC receipt→D130；Device 场景延续受控 HS 输入经原 install/D90/typed Driver receipt→D130。三场景都调用原同一闭包，未拼接另一 World。
- 原 D130 cursor 恰好给出五个原 page。Output0–1 用原 cache Release receipt→cursor commit→Close/owner retire；Private2–4 用原 cleanup transaction/Preserve Released proof→cursor commit→terminal/ACK→owner finish。原 producer 读取同 Runtime 原 lease/objects/resident；没有新 owner 表、替代 backing 或合成成功 receipt。
- 真实 HS adapter 成功处理一次 Acknowledge 后丢弃回复；原 lease 的 transaction/exit/progress 保持，exact request 重试取得原 typed receipt，所有 Private Preserve/virtual operation 最终 Acknowledged。
- 闭包仅释放 backing，仍要求 MC retirement-ready=false、CompletionRecord 不存在。随后实际调用原 dynamic AS driver；它执行原 PublishedD90 finalizer、记录原 closure 并退役同 MC lease。三个实际 CompletionRecord 均精确匹配 termination/process/exit/PublishedD90，原 finalizer exact replay返回相同事实，driver 无剩余进度。
- 保持 CompletionPendingAck，原 completion_acknowledged=false，实际 allocate_draft 跳过该槽，原 CompletionRecord 仍可读；未手工 ACK，未代替 PM 写 DeathJournal。

本片实际调用同 Runtime 的原 typed backing producers 与 dynamic finalizer。有限 Host 两套 HS adapter 仍绕过 BootRuntime 固定 production transport 的实际发送；受控 Device grant 不签真实 Begin/Quiesce/Release/硬件成功。完整 PM read/DeathJournal/typed ACK、原 Boot/Device production transport、完整机器资源/Guest/typed Ready/F1/F2/M1继续开放。

## 最终同源验证

600 个原公开输入：2 变、598 与基底相同；仅 `lifecycle_ordinary_transfer_tests.rs` 与 `formal_runtime.rs` 的 test 代码/unsafe fixture说明变化。
source-final-v1.json 97046B，SHA256 `0b01696d929c2f635fab459c0004f85a01cc45a4f083ab021cdc1ca26d6efa54`；patch 11566B，SHA256 `b0db33f185d0efd45241204549f7119bb94da7d58a8085ccf62e07699bf6ab93`。

收据目录 `target/evidence/m1-20261017/ordinary-runtime-reclaim-closure-v1/`。五份 request 归一同 600 最终输入，source_stable/RC0，见 final-source-join-v1.json。

| 最终运行 | 结果 | receipt SHA256 |
| --- | --- | --- |
| `host-v1` | formal1548/0fail/5原ignored/0filtered | `4d2fd8e8a7394e083b2b1119387d26b42f5b9168d6babaf3c13936400936e67f` |
| `host-default-v1` | default1170/0fail/4原ignored/0filtered | `83b557f9954c61cb3de627c9bdc7b3dfe562da8a197c7142742ffa08e373efa6` |
| `host-c4-v1` | 无test C4 lib check RC0 | `0c65421c810468161e6a141efb866a58133928e06666a84884a46448159f29a1` |
| `rv64-check-v1` | pinned nightly生产lib check RC0 | `3d85c8bd3411798e052a17196d9bfa6fcb6e94e7c43daafbbc6ebcd038fabf80` |
| `rv64-codegen-v1` | pinned nightly release lib ASM/LLVM RC0 | `87231072c438d09e330c86b7e56480a1705916527e69d2e35f6635dfea15330c` |

首轮 Host 即通过；无本片失败运行被替换或隐藏。沿原 stable/offline/locked、32MiB Host 栈、jobs2/incremental0，无测试过滤、无容量/profile/ABI改动。RV64沿原 nightly-2026-07-20、custom target/build-std。
- `host-v1` 实际工件 69451840B，SHA256 `ed4a87ab6929deab51a3e27d043f7714342a7f1a0573dfcc0643790d6fd60fd9`，fresh=false。
- `host-default-v1` 实际工件 44346352B，SHA256 `1a20cefb9b3d9932d08b6e2f266f4328140211d2634ae438431c441cd1df6fe9`，fresh=false。
- `rv64-check-v1` 实际工件 10792904B，SHA256 `c6ead3f33f8f18ec9608bd5d27d754d5e3e3b4c4a607d60e079d5fbbcbd86a75`，fresh=false。

## 本轮实际 emitted 与边界

实际 ASM 17361275B，SHA256 `0f02bb64cc50b8304b4dca8a733a19a9d4eaf382d50c288b78e1aef8e8022287`，与前片实际 ASM 逐字节相同。
实际 LLVM 58047150B，SHA256 `282d475fc815e2104128f28afca8e0a1cbc97aae6f1441cc275bdb8246d1ef7d`；与前片仅 6 个以 `!` 开头的 metadata 行不同，实测差分保留 llvm-difference-v1.json。
重新解码本轮实际 2593 条 .stack_sizes ULEB、13 个 exact symbols 与实际 5 类布局，report SHA256 `87b749d5f9b072091401a517ff5340360dea2f73afa54f8da39e5de3105dcce5`。
selector5360B、IPC14512B、Device2896B、dynamic AS方法2592B（另迭代closure48B）、inactive24496B、caller32B；Dynamic18704、MM/enum20336、scratch25584/align16、Storage30896128/align4096。这是本轮 lib 局部测量，不相加代签全图、linked BSS/栈或 SYSTEM/NORMAL53 门。

生产代码、原 transport、容量和 ABI 没有扩展。Host 不执行 CSR/硬件切栈/Guest，32MiB 测试栈不是 Native 预算。原三根 fixture 的 policy/issuer/FakeHS/direct owned commit 等边界保持；PM journal 满/丢 ACK 回复等生产交付仍由 [ORDINARY-DYNAMIC-COMPLETION-ACK-01](../tasks.md) 跟踪，不能按 BootRoot coordinator 例外自动 ACK。

未读取或 hash opaque Source、private key、raw disk 或 private handoff；仅原公开代码、有限 HS typed inputs 与实际编译执行证据。

## 磁盘清理

本轮两次 lsof 均无打开文件，保留实际执行/编译工件、C4 metadata、541 项依赖/指纹后，仅删除 `target/m1-f2-host`、`target/m1-f2-kernel`。原缓存 allocated 毛量 708075520B，不是保留证据副本后的净增量；回执 `cache-cleanup-v1/receipt.json`，未清理其他项目缓存。
