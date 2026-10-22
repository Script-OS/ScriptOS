# A3：Audit ObjectPut 后保留 Head CAS 空间

RawStore 先前只在非 SYSTEM Audit 的 durable generation 前保留一整个 99-record Audit ObjectPut + Head CAS 上界。Audit 自域可以连续消耗这段空间；若 ObjectPut 已发布 anchor 而随后的 Head CAS 物理空间不足，Seal 后的批次无法得到 durable Head 和 exact ack。本片沿同一个 `commit_generation_plan` 写前门，对 SYSTEM Audit `CommitObjectPut` 的拟发布 anchor 再核一次后续 CAS 的完整上界；不足时在第一笔设备 Write 前返回 `ResourceExhausted`，交给既有的 effect-free 恢复。Audit CAS 本身仍可使用预留空间，其它 Audit 操作不新增门。非 Audit generation 继续保留原整批上界。

按已挂载容量计算 Allocation tree，CAS 上界为 Receipt COW 17 页、Ref COW 17 页、Allocation tree 3/26 页、transaction 与至多一个 segment header 2 页：63/1023 segment 分别为 **39/62 页**。该界是已提交 ObjectPut 后的下一代完整 CAS；原非 Audit 的整批下限仍为 **112/158 页**。RawStore 单线程串行提交，因此对同一挂载盘，拟发布 anchor 的写前检查与本次写之间没有其它 Raw 物理提交。

## 验证与边界

- `cargo test --offline -p scriptos-system-services --bin scriptos-raw-store --features m1-boot --quiet`：2 通过，0 失败；覆盖两种容量的 39/62 页、原 112/158 页和非法容量拒绝。`git diff --check` 通过。
- 用户授权的既有 Ed25519 测试密钥用于 generation 83。正式 `build-m1-machine.py` 28 个调用通过，`source_inputs_unchanged=true`，source SHA-256 `754b9606163ee5284f31c563a8edba5ae996dc62b69df2b39405831e439c9f28`；`completed.json` SHA-256 `24c8d40a2bd6572945302772e462d76e5684702656f5db37517ccebeafdbb461`。Native Stack/SP proof PASS、13 roots、输入稳定，收据 SHA-256 `c1582089b7cba3f19330e2ee8dd161ad640c892e067c0aa35da5c6be32325530`。正式工件在 `/private/tmp/scriptos-m1-a3-audit-cas-floor-generation83-20261022-output`。
- 同源严格 `--native-namespace-mainline --ordinary-completion-consume` Guest 首启 **PASS**：九个规范 Ready，Namespace 与普通 Completion 消费完成；1519 事件、1020.287 秒，QEMU/GDB 0、无超时、输入稳定。收据 SHA-256 `f7f5045f4cd829a4beeca3116824a962bd0698dd40ceb6b68d0a0dcf84f7ea50`，停止盘在 `/private/tmp/scriptos-m1-a3-audit-cas-floor-generation83-20261022-guest-completion`。
- 同盘首次重启 **PASS**：九 Ready、Namespace 与 Completion 完成；1478 事件、1081.620 秒，QEMU/GDB 0、输入稳定。收据 SHA-256 `6617a4856fb0b560e4082490aedee2e2dfceccc6153ba245e2b95de48598caad`，停止盘在 `/private/tmp/scriptos-m1-a3-audit-cas-floor-generation83-20261022-restart1`。
- 从首次重启 PASS 盘独立复制后作严格第二次重启，**FAIL**：1800.417 秒超时，八个 Ready / 17 事件、输入稳定；收据 SHA-256 `d1a3b516b686a54e47af67bef50caf392a541e9889aaaec826b3be6841878aae`，停止盘在 `/private/tmp/scriptos-m1-a3-audit-cas-floor-generation83-20261022-restart2b`。停止盘的两份 Raw anchor 均有合法 CRC/marker；最新 generation 971、session 4、cursor 65,859,584 B，按 `remaining_allocatable_bytes` 扣除下一个 segment header 后约余 **48 页**。严格观察器只证明第九个 Ready 未发生，不能从此收据判定 Raw 内部拒绝分支。
- 对同一首次重启 PASS 盘的另一份独立副本作只读 GDB 诊断，647.467 秒在 Audit 原 `ProcessExitDeclare(status=22 WrongState, reason=9)` 停止。退出前同一 Audit `CommitObjectPut` Invocation 的 48 B `TakeResult` 有 canonical `transport=Success`、`provider=ResourceExhausted(6)`、`delivery=Success`，随后 exact Close 成功。诊断事件 SHA-256 `65e14653a7236c985a2cef45fa8e3b539bc68f18b268202e4a0892c1ee4ab577`，保留 `/private/tmp/scriptos-m1-a3-audit-cas-floor-generation83-20261022-debug-restart2-audit-result`。这是独立定位，不是严格运行 PASS；单凭 provider 状态不能区分 Raw 的物理 plan 耗尽、nested Block 工作预算或本片余量门。

该门只保护一笔已准入 Audit ObjectPut 后的 CAS，不提前给未 Seal 的批次预约空间，也不约束连续批次的净增长。第二次同盘重启仍失败，因此 2.3d、2.3r、A3 与完整 M1 继续开放；不得把首启和首次重启 PASS 当成持续满盘恢复或维护预留验收。
