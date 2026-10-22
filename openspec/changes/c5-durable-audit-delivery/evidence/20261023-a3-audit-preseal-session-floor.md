# A3：复用 DescribeSession 的 Audit Seal 前物理下限（有限切片）

旧同盘压力反例在第二次重启时仍可能先 Seal 99 条，再由 Audit `CommitObjectPut` 返回 `ResourceExhausted`。RawStore 已在非 Audit 写入的拟发布 anchor 保留完整 Audit ObjectPut＋Head CAS 的 112/158 页下限，并在 Audit ObjectPut 后保留 Head CAS 的 39/62 页下限；这些门没有让 Audit 在 Seal 前知道当前 anchor 是否还能容纳下一批。此前额外调用 `DescribePhysicalHeadroom` 的候选曾使严格首启回归失败，已撤回；不能沿用其验收结论。

本片把现有每批必需的 `DescribeSession` 移到 Seal 前，避免增加一次 Raw 请求。其 observation hard cut 为 `SOSRSES2`、revision 2、264 字节，offset 256 附上当前 anchor 的 `remaining_allocatable_bytes`。Audit 与 RawStore 复用同一 allocation-tree/整批页数函数；低于完整 99 条 ObjectPut＋Head CAS 保守上界时，Audit 在 Seal 前以原 fail-stop 出口 reason 11 停止。成功时沿用该 session 的 store、session、anchor 身份继续原 Put/CAS/Ref/ack 链。余量只是观测，不是预约；Audit 自身连续批次可继续消耗它，kernel 创建序窗口也尚未预约。

严格 Completion reducer 同时补齐原客户端已经存在的 effect-free `Start=WouldBlock` 四次尝试合同：只有规范 `[10,0,0,0]`、旧 descriptor 已成功关闭、重试的 endpoint/operation/inline/descriptor bytes 完全相同且最终成功，才承认这条原始调用。拒绝其它状态、变更的请求或未关闭 descriptor；未放宽 provider 错误和未知效果。第一次同盘重启实际出现一次这种拒绝，原 verifier 将其错判为失败。

## 验证

- Host：`scriptos-system-services` lib 的 `m1-audit-durable package-verification` 组合 523 通过、1 ignored；RawStore bin 的 `m1-boot c4-memory-import` 组合 2 通过；shared session codec 定向测试 1 通过；Audit sort 12 通过；严格 Guest verifier 79 通过，含 WouldBlock 正反向量。低于下限的 fake Raw 会话只发生一次 `DescribeSession`，没有对象和 Head 写入。`git diff --check` 通过。
- 使用用户授权的既有 Ed25519 测试密钥，generation 88 正式 producer 28 步、13 根/双 kernel、Native Stack/SP 全部通过，`source_inputs_unchanged=true`。`completed.json` SHA-256 `45cc62868c3ec4a2584205acabae4b02eefa67b522dc7d731a8f13666a633478`；source SHA-256 `bfce18ebd4ca82e4d10d11923e5f4728ec671fc63d625dfb4884b9ecb1a63773`；Stack/SP receipt SHA-256 `3b8a181cee6fe905615574a45655aac6a3ff516421e7126d2e1e6d163369f83b`。工件在 `/private/tmp/scriptos-m1-a3-preseal-generation88-20261023-output`。
- 同源严格 `--native-namespace-mainline --ordinary-completion-consume` 首启 **PASS**：九 Ready、Namespace 与 Completion，1519 事件，1039.814 秒，QEMU/GDB 0，输入稳定。receipt SHA-256 `d2fad8c4c7c66a49782be76f57abd7ca25272b19390b7de02d7ce1ac1d0573d4`，盘在 `/private/tmp/scriptos-m1-a3-preseal-generation88-20261023-guest-completion-v2`。
- 从该 PASS 盘严格同盘首次重启 **PASS**：九 Ready、Namespace 与 Completion，1482 事件，1049.398 秒，QEMU/GDB 0，输入稳定。receipt SHA-256 `383fa5873c7e79efc40ba66c937369414a595566987bb9ab3a2ec36466cf63c0`，盘在 `/private/tmp/scriptos-m1-a3-preseal-generation88-20261023-guest-restart1-v2`。
- 从首次重启 PASS 盘严格第二次重启 **FAIL**：八 Ready、17 事件，1800.412 秒超时，输入稳定，QEMU 0；receipt SHA-256 `7c5b6da932e62691ce41d88fedb029a7cafeb22155568ef426b15acb1f8a61ba`，盘在 `/private/tmp/scriptos-m1-a3-preseal-generation88-20261023-guest-restart2-v2`。停止盘两份 Raw anchor 的 magic、commit marker、CRC32C 均有效；最新 generation 967、session 4 的可分配余量为 91 页，低于 112 页下限。严格收据本身没有定位退出分支。
- 对相同首次重启 PASS 盘的独立副本作只读 GDB 诊断，677.009 秒捕获 Audit 根 `ProcessExitDeclare(status=22 WrongState, reason=11)`。源码中 reason 11 唯一来自 Seal 前 `PhysicalCapacity`；退出前最后的会话查询/结果领取后没有新的 Seal、ObjectPut 或 Head CAS。诊断盘两份 anchor 的 magic、marker、CRC32C 有效，最新 generation 967、session 4 余 81 页。诊断事件 SHA-256 `58a814c0c2d84eff54c7ecd6943fd7534f70185eb4ab702104fe638e862ea49f`，保留在 `/private/tmp/scriptos-m1-a3-preseal-generation88-20261023-diagnostic-restart2-audit`。诊断不是严格运行 PASS，也不代替前述失败收据。

本片只证明低余量批次在 Seal 前有界停止，并保持首启与首次重启主链可运行。第二次同盘重启未完成；A3 的父调用成本、创建序全局预留、高低水位恢复、连续批次净额度、NORMAL 侧和 M1 均继续开放。下一门按[准入预留复审](../reviews/20261022-a3-admission-reserve.md)在业务效果前建立可验证的在途预约，不能靠单次余量观测宣称持续恢复。
