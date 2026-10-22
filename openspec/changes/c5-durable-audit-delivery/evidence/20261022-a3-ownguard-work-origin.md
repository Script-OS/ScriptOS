# A3：OwnGuard 工作来源传递（有限接线）

## 已交付边界

`InvocationAuthority` 在创建时保存一个由密封 `BootRoot` 身份导出的工作根角色。普通首跳取当前 caller 的角色；Delegated 与 OwnGuard 子调用从已核准的 live parent 继承。OwnGuard 的 Reply capability 仍由 IPC 核 `REPLY_USE`、exact received Pending parent、provider 身份与 deadline；创建时在 Audit 序号预检前再核一次 parent。子调用本身仍是 Own Start，原 `CallContext.origin`、delegation、charge owner、audit trace 与审计记录不改。父调用后续终结时，子调用保存的角色不依赖父对象继续存活。

这只建立普通 Raw/Block 与 Audit Raw/Block 后继可区分的内核因果事实。`work_root_role` 尚未参与准入、额度、ACK 或高低水位，不能用它把 caller role 当作维修授权，也不能代签 A3 的创建序预约。

## 验证

- Host `RUST_MIN_STACK=33554432 cargo test --offline -p sos-kernel --lib --features formal-m1 --quiet`：1,596 通过、5 忽略、0 失败。新增聚焦用例核 BootRoot role 3 经两层 OwnGuard 继承，伪造 provider 对同一 parent 被效果自由拒绝，Own context 的 origin 与 delegation 未改。默认 host 测试线程栈在既存 `boot_materializer_mints_one_object_per_mapping_in_canonical_commit_order` 溢出，故本次完整 host 门显式使用 32 MiB 测试线程栈。
- 同一次测试发现原 `m1_system_audit_raw_sink_routes_use_the_original_bounded_subset` 仍预期 9 项，而已批准的 `DescribePhysicalHeadroom` 使固定授权集合为 10 项；该旧断言单独在 `14f34d44` 修正，完整 host 门随后通过，不混入工作来源代码提交。
- 用户授权的既有 Ed25519 测试密钥用于正式 generation 81。`build-m1-machine.py` 28 步全部通过，`source_inputs_unchanged=true`，source SHA-256 `617eb4fa4de039e019361b2adb1a002b61819d80d40a29435ac20f1846d920b2`；`completed.json` SHA-256 `db07bc852085d18edf929992e0dc1e4985f28054969274808bd9a46cfce15a44`。Native Stack/SP 收据 returncode 0、verifier 前后 SHA-256 相同，收据 SHA-256 `7e0fec6058ae488adc676aba3f4463c2253ed94bbc400c5b2748e39796836d58`。工件在 `/private/tmp/scriptos-m1-a3-work-lineage-generation81-20261022-output`。前一次 generation 80 在冻结源码期间发生测试格式调整，被生产器以 `scoped source changed during build` 正确拒绝；没有采用其工件。
- 同源严格 `--native-namespace-mainline --ordinary-completion-consume` Guest **PASS**：九个规范 Ready、Namespace mainline complete/finish 与 ordinary completion consume complete/finish；1,518 个公开事件、1,101.125 秒，QEMU/GDB 返回 0、无超时、`inputs_stable=true`。收据 SHA-256 `2372c8cade3b8528dfa29a6bce44b7d6ae5a26bcb4c8826f573624e3ec03dc29`，停止盘和事件保留 `/private/tmp/scriptos-m1-a3-work-lineage-generation81-20261022-guest-completion`。Guest 证明现有主链没有因该内部字段回归，不直接观测尚未实施的预约或维修分类行为。

## 后续门

仍需在同一 Audit 创建序 owner 中给已准入根调用和子工作建立有限成本预约，并以可信工作来源区分普通与 Audit 维护链。当前 2,048 窗口无法同时全额预约现有最坏普通 Raw Commit 与 99-record Audit 批次；须交付可验证的串行/背压调度和真实 ACK、物理余量恢复门。2.3d、2.3r、A3 与 M1 继续开放。
