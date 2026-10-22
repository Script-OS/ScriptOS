# Package Source Move Reply 失败时的选中 allocation 保留

## 缺口与修复

`produce_source_with` 成功后，Package 的 `receive_with` 才执行 Source Move Reply。原 `finish_query_custody` 对任何返回结果都先 Drop 同次完整 winner checker 选中的 `VerifiedPackageObject`，再清 NativeHeap query guard。若 Source Move Reply 或其 descriptor Close 结果未知，`receive_with` 返回错误、Entry 随后进入 fatal/D90，但该 allocation 和 query guard 已被提前释放；这与原 producer 未知结果必须保留同次来源的合同不符。

当前改动在 checker 返回后立即把原 `checked.object` 移入既有 `verified_source` 槽；Source factory 返回有效 handle 后标记 `source_created`。此后 `receive_with` 若返回错误，`finish_query_custody` 保留这份原 allocation 和 query guard，把原错误交给 Entry 的既有 fatal/D90 路径。成功的 Source Move Reply 仍在原 query 内先 Drop allocation、再清 guard；普通 content read 和 factory 前错误也沿原释放顺序。没有新增 owner、Source、请求流、重试或权限。

有限 Host 回归：新增 `source_reply_unknown_keeps_original_query_guard_for_fatal_cleanup` 1 passed；原 `checked_source_entry_drop_stays_inside_the_original_native_heap_query` 与 `source_producer_preserves_native_allocation_and_pending_custody` 各 1 passed，均使用 `c4-memory-import,package-verification`。目标架构的 `scriptos-package` release `cargo check` 通过。Host 新例验证错误返回时不清 query guard；它不注入真实 kernel Reply 或证明物理 D90 结算。

## 同源正式工件与 Guest 边界

使用用户授权的外部测试密钥，generation 84 的原 `build-m1-machine.py` 完成 28 calls，`source_inputs_unchanged=true`，source SHA-256 `f6702ac05cc3d7bcf06c5f5f3b244720bdb1fd85406c8a3aa2c3492a09a7b895`；`completed.json` SHA-256 `cccd0de9ebb024cbc480c5dca4665f2cd379a712021941b5d58d0a1a52c573af`。原 Native Stack/SP 13 root 证明 PASS、输入稳定，收据 SHA-256 `5f2dda67497e9756bb38610c2b821cd2afe0d627bad42c07cbb482a60226d5f9`。工件在 `/private/tmp/scriptos-m1-package-source-custody-generation84b-20261022-output/`。

同源 `--native-namespace-mainline --ordinary-completion-consume` 严格 Guest **PASS**：1519 events、1015.839 秒、GDB/QEMU 均 0、无超时、输入稳定；收据 SHA-256 `0f7c4d1d0e93f5e136d70d3cb398173a4d12ed916b335eb7955234b1e9314b0a`，原件 `/private/tmp/scriptos-m1-package-source-custody-generation84b-20261022-guest-completion/`。该门证明现有 Namespace/Completion 主链未受此改动破坏，不触发 Source Move Reply 未知故障，也不代签完整 Begin→Write→Seal→Move→Close→assembler retain、Package keeper death 或业务 ACK。

以该 PASS 轮的原停止盘和 mandatory 收据 SHA 为输入，沿同一 producer/ELF/firmware/tools 和原 observer 再运行严格同盘重启，**PASS**：1478 events、九个 canonical Ready、`post_nine_restore`、`ordinary_completion_consume_complete`、`namespace_mainline_finish` 与 `ordinary_completion_consume_finish` 均出现；1047.946 秒，GDB/QEMU 均 0、无超时、`inputs_stable=true`。重启收据 SHA-256 `d53a59584324283d00c6c02aad4ed553244bec977d484ff385a494850cfe7ca6`，原件 `/private/tmp/scriptos-m1-package-source-custody-generation84b-20261022-guest-restart/`；父收据重新哈希仍为上述 `0f7c4d1d…`。这只增加当前修复源码的同盘正常恢复证据，不证明未知 Reply 后的物理结算、无限持续维护或 M1 完成。

首次 generation 84 构建误复用上一代已签 Blueprint，`assemble-source` 以 `bootstrap catalog provisioning rejected: Input` 拒绝；失败原件 `/private/tmp/scriptos-m1-package-source-custody-generation84-20261022-output/` 保留。后继构建由原 producer 依据本代输入重新 seed Blueprint，未放宽校验。此片只关闭 Source 已创建后错误返回的 allocation/query guard 过早释放缺口；Source producer 父项、actual Guest 故障注入、ordinary MM/3a 和 M1 保持开放。
